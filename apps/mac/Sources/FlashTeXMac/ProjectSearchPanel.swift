import AppKit
import ObjectiveC
import Observation
import SwiftUI
import FlashTeXEditorCore
import FlashTeXProtocol

/// Edit › Find › Find in Project… (⇧⌘F, also in the command palette): one
/// query (Match Case, Whole Word, Regular Expression) over the project's
/// text sources, results grouped by file with the line and its text, and
/// Replace for every match or the ticked ones, each change previewed in its
/// row. The search and every rule it follows live in FlashTeXEditorCore
/// (`ProjectSearch`, tested headlessly); this file collects the sources,
/// runs the search off the main thread and shows it.
///
/// Sources: the open documents as their buffers hold them (unsaved text
/// included), then every other file under the project root with a source
/// extension (`ProjectSearch.sourceExtensions`: `.tex`, `.bib`, `.sty`,
/// `.cls`, …; generated `.bbl`/`.aux` are not sources), skipping hidden
/// folders and `build/`, `out/`, `output/`, `node_modules/` as Live Share's
/// file set does. A file that is not UTF-8 or over the 8 MB document limit is
/// listed as not searched, never silently dropped.
///
/// Replace (ShellModel+ProjectEdits.swift) goes through the same paths as
/// Rename Symbol: one undoable edit per open document, files that are not
/// open rewritten on disk only if they still hold the searched text. Undo
/// Replace takes the last one back in all of them.
@Observable
@MainActor
final class ProjectSearchState {
    var shown = false
    var query = ""
    var matchCase = false
    var wholeWord = false
    var isRegex = false
    var replaceShown = false
    var replacement = ""
    private(set) var results: ProjectSearch.Results?
    /// Why the query cannot run (an invalid regular expression), shown in place of results.
    private(set) var problem: String?
    private(set) var searching = false
    /// Files with a source extension that could not be read as UTF-8 text
    /// or are over the document size limit.
    private(set) var unreadable: [String] = []
    /// The walk stopped at `ProjectSearchSources.maxFiles`.
    private(set) var fileCapReached = false
    /// Matches of the current results left out of a replace (unticked), by
    /// `ProjectSearch.Hit.id`.
    private(set) var excluded: Set<String> = []
    /// The places unticked, by path, in the text they were found in. They
    /// stay unticked when a search runs again, or for another query that
    /// matches there.
    @ObservationIgnored private var unticked: [String: (text: String, places: [NSRange])] = [:]
    /// What Undo Replace takes back.
    struct Replaced: Equatable {
        /// The edits made, each on the text before them.
        var files: [ProjectSearch.FileEdits]
        var root: URL?
    }
    private(set) var lastReplace: Replaced?
    var undoing = false
    /// The highlighted result row (`ProjectSearch.Hit.id`).
    var selected: String?
    /// The outcome of the last replace.
    var note: String? { didSet { noteDetails = "" } }
    /// The files behind `note`, shown when the pointer rests on it.
    private(set) var noteDetails = ""
    /// Replaces applied, as their summaries (tests).
    private(set) var replacesApplied: [String] = []

    /// Matches kept per search; beyond it the list says "first N shown".
    static let maxHits = 2_000

    @ObservationIgnored private var job: ProjectSearchJob?
    @ObservationIgnored private var pendingSearch: Task<Void, Never>?
    @ObservationIgnored private unowned let model: ShellModel

    init(model: ShellModel) { self.model = model }

    var currentQuery: ProjectSearch.Query {
        ProjectSearch.Query(text: query, matchCase: matchCase, wholeWord: wholeWord, isRegex: isRegex)
    }

    /// Every hit of the current results, in list order.
    var hits: [ProjectSearch.Hit] { results?.files.flatMap(\.hits) ?? [] }

    var chosenCount: Int { hits.filter { !excluded.contains($0.id) }.count }

    var replaceButtonTitle: String {
        let chosen = chosenCount
        if chosen != hits.count { return "Replace \(chosen) Ticked" }
        // A capped list is not every match: more are found after the replace.
        return results?.truncated == true ? "Replace These \(chosen)" : "Replace All"
    }

    func isChosen(_ hit: ProjectSearch.Hit) -> Bool { !excluded.contains(hit.id) }

    func setChosen(_ hit: ProjectSearch.Hit, _ chosen: Bool) {
        guard let file = results?.files.first(where: { $0.path == hit.path }) else { return }
        setChosen([hit], in: file, chosen)
    }

    func setChosen(file: ProjectSearch.FileResult, _ chosen: Bool) { setChosen(file.hits, in: file, chosen) }

    private func setChosen(_ hits: [ProjectSearch.Hit], in file: ProjectSearch.FileResult, _ chosen: Bool) {
        var places = unticked[file.path]?.places ?? []
        if chosen {
            excluded.subtract(hits.map(\.id))
            places.removeAll { place in hits.contains { Self.meet(place, $0.range) } }
        } else {
            excluded.formUnion(hits.map(\.id))
            places += hits.map(\.range)
        }
        unticked[file.path] = places.isEmpty ? nil : (file.text, places)
    }

    private static func meet(_ a: NSRange, _ b: NSRange) -> Bool { a == b || NSIntersectionRange(a, b).length > 0 }

    /// The unticked places follow the edits the app made itself.
    func carryUnticked(through edits: [ProjectSearch.FileEdits]) {
        for edit in edits {
            guard let old = unticked[edit.path], old.text.sameBytes(as: edit.text) else { continue }
            unticked[edit.path] = (edit.applied(), old.places.map { NSRange(location: edit.caretAfter($0.location), length: $0.length) })
        }
    }

    /// Unticks the matches of `found` that are at an unticked place. In a
    /// file changed since, places inside the change are forgotten.
    private func keepUnticked(in found: ProjectSearch.Results) {
        excluded = []
        for file in found.files {
            guard var old = unticked[file.path] else { continue }
            if !old.text.sameBytes(as: file.text), let change = VersionHistory.edit(from: old.text, to: file.text) {
                let shift = (change.text as NSString).length - change.range.length
                old = (file.text, old.places.compactMap { place in
                    if NSMaxRange(place) <= change.range.location { return place }
                    return place.location >= NSMaxRange(change.range) ? NSRange(location: place.location + shift, length: place.length) : nil
                })
                unticked[file.path] = old.places.isEmpty ? nil : old
            }
            for hit in file.hits where old.places.contains(where: { Self.meet($0, hit.range) }) { excluded.insert(hit.id) }
        }
    }

    /// The menu / palette command: opens the sheet, prefilled with a
    /// one-line selection of the active document, and searches.
    func present() {
        guard model.mayOpenSheet() else { return } // TextCommands.swift
        let text = model.activeText as NSString
        let location = min(model.caretUTF16, text.length)
        let length = min(model.caretLengthUTF16, text.length - location)
        if length > 0, length <= 200 {
            let selected = text.substring(with: NSRange(location: location, length: length))
            if !selected.contains("\n"), !selected.contains("\r") {
                let new = isRegex ? NSRegularExpression.escapedPattern(for: selected) : selected
                if new != query { unticked = [:] }
                query = new
            }
        }
        note = nil
        shown = true
        scheduleSearch(afterNanoseconds: 0)
    }

    /// Re-runs the search a moment after the query or an option changed
    /// (typing does not start a search per keystroke).
    func scheduleSearch(afterNanoseconds delay: UInt64 = 200_000_000) {
        pendingSearch?.cancel()
        job?.cancel()
        pendingSearch = Task { [weak self] in
            if delay > 0 { try? await Task.sleep(nanoseconds: delay) }
            guard !Task.isCancelled, let self else { return }
            await self.searchNow()
        }
    }

    /// Searches now (off the main thread) and publishes the results unless
    /// a newer search superseded this one. Returns them (tests).
    @discardableResult
    func searchNow() async -> ProjectSearch.Results? {
        job?.cancel()
        let q = currentQuery
        if q.text.isEmpty {
            results = nil
            problem = nil
            searching = false
            return nil
        }
        if case .failure(let p) = ProjectSearch.Matcher.make(q) {
            results = nil
            problem = p.message
            searching = false
            return nil
        }
        problem = nil
        let job = ProjectSearchJob()
        self.job = job
        searching = true
        let open = model.projectSearchOpenSources()
        let root = model.project.projectRoot
        let limits = ProjectSearch.Limits(maxHits: Self.maxHits)
        let outcome = await ProjectSearchSources.searchOffMain(query: q, open: open, root: root, limits: limits, job: job)
        guard self.job === job, !job.isCancelled else { return nil }
        searching = false
        results = outcome.results
        unreadable = outcome.unreadable
        fileCapReached = outcome.fileCapReached
        keepUnticked(in: outcome.results)
        let ids = Set(outcome.results.files.flatMap(\.hits).map(\.id))
        if selected == nil || !ids.contains(selected ?? "") { selected = outcome.results.files.first?.hits.first?.id }
        return outcome.results
    }

    /// Whether `results` are the current query's, searched for now when the
    /// typing pause before a search has not passed yet.
    func bringUpToDate() async -> Bool {
        if results?.query != currentQuery || searching {
            pendingSearch?.cancel()
            await searchNow()
        }
        return results?.query == currentQuery
    }

    /// ↑/↓ in the query field: the previous / next result row (wrapping).
    func moveSelection(_ delta: Int) {
        let all = hits
        guard !all.isEmpty else { return }
        let i = all.firstIndex { $0.id == selected } ?? (delta > 0 ? -1 : 0)
        selected = all[(i + delta + all.count) % all.count].id
    }

    var selectedHit: ProjectSearch.Hit? {
        let all = hits
        return all.first { $0.id == selected } ?? all.first
    }

    /// The status line under the results.
    var statusLine: String {
        if let problem { return problem }
        if query.isEmpty { return "Type to search the project's .tex, .bib, .sty and .cls files and every open document." }
        if searching && results == nil { return "Searching…" }
        guard let results else { return "" }
        var parts = [results.summary + "."]
        if results.searchedFiles > 0 { parts.append("\(results.searchedFiles) file\(results.searchedFiles == 1 ? "" : "s") searched.") }
        if !unreadable.isEmpty {
            parts.append("Not searched (not UTF-8 text or over 8 MB): " + unreadable.prefix(5).joined(separator: ", ") + (unreadable.count > 5 ? " and \(unreadable.count - 5) more." : "."))
        }
        if fileCapReached { parts.append("Only the first \(ProjectSearchSources.maxFiles) files were searched.") }
        return parts.joined(separator: " ")
    }

    func recordReplace(_ summary: String, outcome: ProjectEditOutcome, changed: [ProjectSearch.FileEdits], root: URL?) {
        replacesApplied.append(summary)
        note = outcome.brief
        noteDetails = outcome.details
        carryUnticked(through: changed)
        if !changed.isEmpty { lastReplace = Replaced(files: changed, root: root) }
    }

    func setLastReplace(_ replace: Replaced?) { lastReplace = replace }
}

/// The cancellation flag a running search polls.
final class ProjectSearchJob: @unchecked Sendable {
    private let lock = NSLock()
    private var cancelled = false

    var isCancelled: Bool {
        lock.lock()
        defer { lock.unlock() }
        return cancelled
    }

    func cancel() {
        lock.lock()
        cancelled = true
        lock.unlock()
    }
}

/// The project's searchable sources, read off the main thread.
enum ProjectSearchSources {
    /// Files read from disk per search, at most.
    static let maxFiles = 5_000
    /// Top-level folders that hold build output, not sources (as Live Share's file set).
    static let skippedTopFolders: Set<String> = ["build", "out", "output", "node_modules"]

    struct Collected: Sendable {
        var sources: [ProjectSearch.Source] = []
        var unreadable: [String] = []
        var fileCapReached = false
    }

    struct Outcome: Sendable {
        var results: ProjectSearch.Results
        var unreadable: [String]
        var fileCapReached: Bool
    }

    /// One path spelling per file whatever its case or normalization (APFS).
    static func foldedKey(_ path: String) -> String {
        path.precomposedStringWithCanonicalMapping.folding(options: [.caseInsensitive], locale: nil)
    }

    /// `open` first (as given: buffers win over the disk), then every other
    /// source file under `root` in path order.
    static func collect(root: URL?, open: [ProjectSearch.Source], isCancelled: () -> Bool = { false }) -> Collected {
        var out = Collected()
        var seen = Set<String>()
        for doc in open where seen.insert(foldedKey(doc.path)).inserted {
            out.sources.append(doc)
        }
        guard let root else { return out }
        let fm = FileManager.default
        guard let e = fm.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey],
                                    options: [.skipsHiddenFiles, .skipsPackageDescendants]) else { return out }
        let rootPath = root.resolvingSymlinksInPath().path
        var found: [String] = []
        for case let url as URL in e {
            if isCancelled() { return out }
            let full = url.resolvingSymlinksInPath().path
            guard full.hasPrefix(rootPath + "/") else { continue }
            let rel = String(full.dropFirst(rootPath.count + 1))
            if skippedTopFolders.contains(rel.split(separator: "/").first.map(String.init) ?? "") {
                e.skipDescendants()
                continue
            }
            guard ProjectSearch.isSearchedSource(rel), !seen.contains(foldedKey(rel)),
                  let values = try? url.resourceValues(forKeys: [.isRegularFileKey]), values.isRegularFile == true else { continue }
            found.append(rel)
        }
        found.sort()
        for rel in found {
            if isCancelled() { return out }
            if out.sources.count >= open.count + maxFiles {
                out.fileCapReached = true
                break
            }
            guard seen.insert(foldedKey(rel)).inserted else { continue }
            guard case .file(let url) = ProjectDocuments.rootedFile(rel, under: root),
                  let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
                  (attrs[.size] as? Int ?? 0) <= ProjectIncludes.maxDocumentBytes,
                  let data = try? Data(contentsOf: url), let text = String(exactUTF8: data) else {
                out.unreadable.append(rel)
                continue
            }
            out.sources.append(ProjectSearch.Source(path: rel, text: text))
        }
        return out
    }

    /// Collects and searches synchronously (call off the main thread).
    static func search(query: ProjectSearch.Query, open: [ProjectSearch.Source], root: URL?, limits: ProjectSearch.Limits,
                       job: ProjectSearchJob) -> Outcome {
        let collected = collect(root: root, open: open, isCancelled: { job.isCancelled })
        guard case .success(let matcher) = ProjectSearch.Matcher.make(query) else {
            return Outcome(results: ProjectSearch.Results(query: query), unreadable: collected.unreadable, fileCapReached: collected.fileCapReached)
        }
        let results = ProjectSearch.search(collected.sources, matcher: matcher, limits: limits, isCancelled: { job.isCancelled })
        return Outcome(results: results, unreadable: collected.unreadable, fileCapReached: collected.fileCapReached)
    }

    static func searchOffMain(query: ProjectSearch.Query, open: [ProjectSearch.Source], root: URL?, limits: ProjectSearch.Limits,
                              job: ProjectSearchJob) async -> Outcome {
        await withCheckedContinuation { c in
            DispatchQueue.global(qos: .userInitiated).async {
                c.resume(returning: search(query: query, open: open, root: root, limits: limits, job: job))
            }
        }
    }

    /// Every project source, open buffers first (Rename Symbol on a citation
    /// reads the whole project, not only the include tree).
    static func collectOffMain(root: URL?, open: [ProjectSearch.Source]) async -> Collected {
        await withCheckedContinuation { c in
            DispatchQueue.global(qos: .userInitiated).async {
                c.resume(returning: collect(root: root, open: open))
            }
        }
    }
}

// MARK: - model attachment

extension ShellModel {
    private static var projectSearchKey = 0
    /// The Find in Project sheet's state (see `ProjectSearchState`).
    var projectSearch: ProjectSearchState {
        if let existing = objc_getAssociatedObject(self, &Self.projectSearchKey) as? ProjectSearchState { return existing }
        let state = ProjectSearchState(model: self)
        objc_setAssociatedObject(self, &Self.projectSearchKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    /// The open documents as the search reads them: the active one first,
    /// then the others in tab order, each with its unsaved text.
    func projectSearchOpenSources() -> [ProjectSearch.Source] {
        let active = documents.filter { $0.path == activePath }
        let others = documents.filter { $0.path != activePath }
        return (active + others).map { ProjectSearch.Source(path: $0.path, text: $0.text) }
    }

    /// Opens `hit`'s file (switching to it, or opening it as a tab) and
    /// selects the match; the sheet closes.
    func openSearchHit(_ hit: ProjectSearch.Hit) {
        projectSearch.shown = false
        if documents.contains(where: { $0.path == hit.path }) {
            revealSearchHit(hit)
            return
        }
        Task { @MainActor [weak self] in
            guard let self else { return }
            let opened = await self.openAndSwitch(hit.path, role: .opened) { self.navigationNote = $0 }
            guard opened, self.activePath == hit.path else { return }
            self.revealSearchHit(hit)
        }
    }

    /// Return in the sheet: the highlighted row, else the first. Pressed
    /// before the typed query was searched for, it waits for that search:
    /// the rows still shown are the last query's.
    @discardableResult
    func openSelectedSearchHit() -> Task<Void, Never>? {
        let state = projectSearch
        if state.results?.query == state.currentQuery, !state.searching {
            if let hit = state.selectedHit { openSearchHit(hit) }
            return nil
        }
        return Task {
            guard await state.bringUpToDate(), state.shown, let hit = state.selectedHit else { return }
            openSearchHit(hit)
        }
    }

    private func revealSearchHit(_ hit: ProjectSearch.Hit) {
        let length = documents.first(where: { $0.path == hit.path }).map { ($0.text as NSString).length } ?? 0
        let location = min(hit.location, length)
        let range = NSRange(location: location, length: min(hit.length, length - location))
        selectInEditor(range, path: hit.path, selects: true)
        if activePath == hit.path { navigationNote = "\(hit.path):\(hit.line):\(hit.column)" }
    }
}

// MARK: - the sheet

struct ProjectSearchSheet: View {
    @Environment(ShellModel.self) var model
    @FocusState private var focus: Field?
    /// The replace asked about, because it changes files that are not open.
    @State private var asked = ReplaceScope(matches: 0, files: 0, closed: 0)
    @State private var asking = false
    static let identifier = "project.search"

    enum Field: Hashable { case query, replacement }

    var body: some View {
        @Bindable var state = model.projectSearch
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: DS.Space.m) {
                Image(systemName: "magnifyingglass").foregroundStyle(DS.Colors.textSecondary).accessibilityHidden(true)
                TextField("Find in project", text: $state.query)
                    .textFieldStyle(.plain).font(DS.Fonts.field)
                    .focused($focus, equals: .query)
                    .accessibilityLabel("Find in project")
                    .accessibilityIdentifier(Self.identifier + ".query")
                    .onKeyPress(.downArrow) { state.moveSelection(1); return .handled }
                    .onKeyPress(.upArrow) { state.moveSelection(-1); return .handled }
                    .onKeyPress(.escape) { state.shown = false; return .handled }
                    .onSubmit { model.openSelectedSearchHit() }
                Toggle(isOn: $state.matchCase) { Text("Aa") }
                    .toggleStyle(.button)
                    .help("Match Case")
                    .accessibilityLabel("Match case")
                Toggle(isOn: $state.wholeWord) { Text("W").underline() }
                    .toggleStyle(.button)
                    .help("Whole Word")
                    .accessibilityLabel("Whole word")
                Toggle(isOn: $state.isRegex) { Text(".*").font(DS.Fonts.mono) }
                    .toggleStyle(.button)
                    .help("Regular Expression ($1 in the replacement is group 1)")
                    .accessibilityLabel("Regular expression")
                Toggle(isOn: $state.replaceShown) { Text(Image(systemName: "arrow.2.squarepath")) } // as tall as the others
                    .toggleStyle(.button)
                    .help("Replace")
                    .accessibilityLabel("Show replace")
            }
            .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.m)
            if state.replaceShown {
                HStack(spacing: DS.Space.m) {
                    Image(systemName: "arrow.turn.down.right").foregroundStyle(DS.Colors.textSecondary).accessibilityHidden(true)
                    TextField(state.isRegex ? "Replace with ($1, $& for the match)" : "Replace with", text: $state.replacement)
                        .textFieldStyle(.plain).font(DS.Fonts.field)
                        .focused($focus, equals: .replacement)
                        .accessibilityLabel("Replace with")
                        .accessibilityIdentifier(Self.identifier + ".replacement")
                        .onKeyPress(.escape) { state.shown = false; return .handled }
                    Button(state.replaceButtonTitle) {
                        if let scope = model.replaceToConfirm { asked = scope; asking = true } else { Task { await model.replaceInProject() } }
                    }
                    .keyboardShortcut(.return, modifiers: [.command])
                    .disabled(state.chosenCount == 0 || state.searching || state.undoing)
                    .help("Replace the selected matches (⌘Return)")
                    .accessibilityIdentifier(Self.identifier + ".replace")
                    .confirmationDialog(asked.title, isPresented: $asking) {
                        Button(asked.action) { Task { await model.replaceInProject() } }
                    } message: {
                        Text(asked.message)
                    }
                }
                .padding(.horizontal, DS.Space.l).padding(.bottom, DS.Space.m)
            }
            Divider()
            resultsList(state)
            Divider()
            HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
                Text(state.note ?? state.statusLine)
                    .font(DS.Fonts.secondary)
                    .foregroundStyle(state.problem == nil ? DS.Colors.textSecondary : DS.Colors.severityWarning)
                    .fixedSize(horizontal: false, vertical: true)
                    .help(state.note == nil ? "" : state.noteDetails)
                    .accessibilityIdentifier(Self.identifier + ".status")
                Spacer()
                if state.searching { ProgressView().controlSize(.small).accessibilityLabel("Searching") }
                if let last = state.lastReplace, last.root == model.project.projectRoot {
                    Button("Undo Replace") { Task { await model.undoProjectReplace() } }
                        .disabled(state.undoing || state.searching)
                        .help("Put back the text the last Replace changed in \(last.files.count) file\(last.files.count == 1 ? "" : "s"), open or not")
                        .accessibilityIdentifier(Self.identifier + ".undo")
                }
                Button("Close") { state.shown = false }.keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.m)
        }
        .frame(minWidth: DS.Layout.searchWindowMinWidth, idealWidth: DS.Layout.pickerWindowSize.width,
               minHeight: DS.Layout.searchWindowMinHeight, idealHeight: DS.Layout.pickerWindowSize.height)
        .onAppear { focus = .query }
        .onChange(of: state.query) { _, _ in state.note = nil; state.scheduleSearch() }
        .onChange(of: state.matchCase) { _, _ in state.scheduleSearch(afterNanoseconds: 0) }
        .onChange(of: state.wholeWord) { _, _ in state.scheduleSearch(afterNanoseconds: 0) }
        .onChange(of: state.isRegex) { _, _ in state.scheduleSearch(afterNanoseconds: 0) }
        .accessibilityIdentifier(Self.identifier)
    }

    @ViewBuilder
    private func resultsList(_ state: ProjectSearchState) -> some View {
        if let results = state.results, !results.files.isEmpty {
            List(selection: Binding(get: { state.selected }, set: { state.selected = $0 })) {
                ForEach(results.files) { file in
                    Section {
                        ForEach(Array(file.hits.enumerated()), id: \.element.id) { i, hit in
                            ProjectSearchRow(hit: hit,
                                             showsLine: ProjectSearchRow.showsLine(i, of: file.hits),
                                             replacement: state.replaceShown && state.isChosen(hit)
                                                ? hit.replacement(for: state.replacement, isRegex: results.query.isRegex) : nil,
                                             replaceShown: state.replaceShown,
                                             chosen: Binding(get: { state.isChosen(hit) }, set: { state.setChosen(hit, $0) }),
                                             open: { model.openSearchHit(hit) })
                                .tag(hit.id)
                                .listRowSeparator(.hidden)
                        }
                    } header: {
                        HStack(spacing: DS.Space.s) {
                            if state.replaceShown {
                                // Two values that differ draw the box half ticked: some of the file's matches are.
                                Toggle("", sources: [Binding(get: { file.hits.allSatisfy { state.isChosen($0) } },
                                                             set: { state.setChosen(file: file, $0) }),
                                                     Binding(get: { file.hits.contains { state.isChosen($0) } }, set: { _ in })],
                                       isOn: \.self)
                                    .toggleStyle(.checkbox).labelsHidden()
                                    .accessibilityLabel("Replace in \(file.path)")
                            }
                            Text(file.path).font(DS.Fonts.header).foregroundStyle(DS.Colors.textPrimary)
                            Text("\(file.hits.count)").font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textTertiary)
                        }
                        .accessibilityElement(children: state.replaceShown ? .contain : .combine) // the tick box stays reachable
                    }
                }
            }
            .listStyle(.plain)
            .onKeyPress(.return) { model.openSelectedSearchHit(); return .handled }
            .onKeyPress(.space) {
                guard state.replaceShown, let hit = state.selectedHit else { return .ignored }
                state.setChosen(hit, !state.isChosen(hit))
                return .handled
            }
            .accessibilityLabel("Find in project results: \(results.summary)")
            .accessibilityIdentifier(Self.identifier + ".results")
        } else {
            VStack {
                Spacer()
                if state.searching {
                    ProgressView().controlSize(.small)
                } else if state.results != nil {
                    Text("No matches").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                }
                Spacer()
            }
            .frame(maxWidth: .infinity, minHeight: DS.Layout.searchPreviewMinHeight)
        }
    }
}

/// One result: the line number, the line with the match highlighted, and in
/// replace mode a checkbox and what the match becomes ("main → central").
struct ProjectSearchRow: View {
    let hit: ProjectSearch.Hit
    /// Off for a further match in the line above's.
    let showsLine: Bool
    let replacement: String?
    let replaceShown: Bool
    @Binding var chosen: Bool
    let open: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
            if replaceShown {
                Toggle("", isOn: $chosen)
                    .toggleStyle(.checkbox).labelsHidden()
                    .accessibilityLabel("Replace line \(hit.line) of \(hit.path)")
            }
            HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
                Text("\(hit.line)")
                    .font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textTertiary)
                    .opacity(showsLine ? 1 : 0)
                    .frame(minWidth: DS.Space.xxxl, alignment: .trailing)
                    .accessibilityHidden(true)
                Text(Self.preview(hit, replacement: replacement))
                    .font(DS.Fonts.mono)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .contentShape(Rectangle())
            .onTapGesture { open() }
        }
        .accessibilityElement(children: replaceShown ? .contain : .ignore)
        .accessibilityLabel(Self.spoken(hit, replacement: replacement))
        .accessibilityAddTraits(replaceShown ? [] : .isButton)
        .accessibilityAction(named: "Open") { open() }
    }

    /// Whether row `i` of a file prints its line number: a wrapped paragraph
    /// is one line, and its number stands at its first match.
    static func showsLine(_ i: Int, of hits: [ProjectSearch.Hit]) -> Bool { i == 0 || hits[i - 1].line != hits[i].line }

    /// The line with the match on the selection tint; with a replacement,
    /// the match struck through, an arrow and the new text, so old and new
    /// are told apart without their tints too.
    static func preview(_ hit: ProjectSearch.Hit, replacement: String?) -> AttributedString {
        let ns = hit.preview as NSString
        let location = min(max(0, hit.previewMatchLocation), ns.length)
        let length = min(max(0, hit.previewMatchLength), ns.length - location)
        var out = AttributedString(ns.substring(to: location))
        out.foregroundColor = DS.Colors.textSecondary
        var match = AttributedString(ns.substring(with: NSRange(location: location, length: length)))
        match.foregroundColor = DS.Colors.textPrimary
        let matchTint: Color = replacement == nil ? DS.Colors.selectionFocused : DS.Colors.severityError.opacity(0.25)
        match.backgroundColor = matchTint
        out += match
        if let replacement {
            out[out.index(out.endIndex, offsetByCharacters: -match.characters.count) ..< out.endIndex].strikethroughStyle = .single
            if !replacement.isEmpty {
                var arrow = AttributedString(" → ")
                arrow.foregroundColor = DS.Colors.textSecondary
                out += arrow
            }
            var new = AttributedString(replacement)
            new.foregroundColor = DS.Colors.textPrimary
            let newTint: Color = DS.Colors.severitySuccess.opacity(0.25)
            new.backgroundColor = newTint
            out += new
        }
        var after = AttributedString(ns.substring(from: location + length))
        after.foregroundColor = DS.Colors.textSecondary
        out += after
        return out
    }

    static func spoken(_ hit: ProjectSearch.Hit, replacement: String?) -> String {
        var s = "\(hit.path), line \(hit.line): \(hit.preview)"
        if let replacement { s += "; “\(hit.matchedText)” becomes “\(replacement)”" }
        return s
    }
}
