import AppKit
import ObjectiveC
import Observation
import SwiftUI
import FlashTeXEditorCore

/// File › Version History… (also in the command palette): the earlier saved
/// texts of the active file or another of the project's, which words the
/// text now changed of each, and one button to have one back.
///
/// A version is kept whenever a file is opened or saved (autosaves too),
/// outside the project: Application Support/FlashTeX/version-history, one
/// folder a file. `VersionHistory` (FlashTeXEditorCore, tested headlessly)
/// says which stay as they age, compares and restores; this file says when
/// to keep one and draws the sheet. Restoring is an ordinary edit of the
/// buffer (`applyProjectEdits`): undoable, saved like any other, and refused
/// where editing is.

// MARK: - keeping versions

/// Writes versions off the main thread, in order. Best effort: a history
/// that cannot be written is logged and never gets in the way of a save.
@MainActor
final class VersionHistoryRecorder {
    static let shared = VersionHistoryRecorder()
    static let defaultsKey = "FlashTeX.versionHistory"

    let queue = DispatchQueue(label: "tech.flashtex.version-history", qos: .utility)
    /// Tests: another place for the histories.
    var directoryOverride: URL?

    /// On unless the user turned it off (the sheet's checkbox).
    var enabled: Bool {
        get { EngineV3.defaults.object(forKey: Self.defaultsKey) as? Bool ?? true }
        set { EngineV3.defaults.set(newValue, forKey: Self.defaultsKey) }
    }

    var directory: URL {
        if let directoryOverride { return directoryOverride }
        if let env = ProcessInfo.processInfo.environment["FLASHTEX_VERSION_HISTORY"], !env.isEmpty {
            return URL(fileURLWithPath: env, isDirectory: true)
        }
        if EngineV3.underTest {
            return FileManager.default.temporaryDirectory.appendingPathComponent("flashtex-version-history-xctest-\(getpid())", isDirectory: true)
        }
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("FlashTeX/version-history", isDirectory: true)
    }

    func history(for url: URL) -> VersionHistory {
        VersionHistory(folder: directory.appendingPathComponent(DirtySnapshotStore.key(for: url), isDirectory: true))
    }

    /// Keeps `text`, what `url` holds now. `replacing`: it is about to be
    /// replaced, so it stays however soon the next version comes.
    func note(_ url: URL, _ text: String, replacing: Bool = false) {
        guard enabled else { return }
        let history = history(for: url)
        let name = url.lastPathComponent, path = url.standardizedFileURL.path
        queue.async {
            do {
                try history.record(text, of: path, pin: replacing)
            } catch {
                FlashTeXLog.write("version history: \(name) was not kept: \(error.localizedDescription)")
            }
        }
    }

    /// The versions kept of the files under `root`, once written.
    func kept(under root: URL) async -> [VersionHistory.Kept] {
        let directory = directory, root = root.standardizedFileURL.path
        return await after { VersionHistory.kept(in: directory, under: root) }
    }

    /// `work` after every version noted so far is written.
    func after<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
        await withCheckedContinuation { c in queue.async { c.resume(returning: work()) } }
    }
}

// MARK: - the sheet's state

@Observable
@MainActor
final class VersionHistoryState {
    var shown = false
    /// The file, as the project names it.
    private(set) var path = ""
    /// The project's files with versions, and the one shown.
    private(set) var files: [String] = []
    private(set) var versions: [VersionHistory.Version] = []
    /// What each version changed of the one before it ("+3 −1 lines"), by
    /// its id; filled in once the list is up.
    private(set) var changes: [Int64: String] = [:]
    private(set) var loading = false
    /// The chosen version, by its id.
    var selected: Int64? {
        didSet { if selected != oldValue { refreshRows() } }
    }
    /// All of the text, not only what is near a change.
    var showAll = false {
        didSet { if showAll != oldValue { refreshRows() } }
    }
    private(set) var rows: [VersionHistory.Row] = []
    private(set) var summary = ""
    var note: String?
    var keepVersions = true {
        didSet { VersionHistoryRecorder.shared.enabled = keepVersions }
    }

    @ObservationIgnored private weak var model: ShellModel?
    @ObservationIgnored private var history: VersionHistory?
    /// The open document the versions are of (`EditorDocumentIDs`), nil for a
    /// file that is not open. Not `path`: another file can take that name
    /// while the sheet is up.
    @ObservationIgnored private var document: String?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var reading: Task<Void, Never>?
    @ObservationIgnored private var comparing: Task<Void, Never>?
    @ObservationIgnored private var summing: Task<Void, Never>?
    @ObservationIgnored private var listing: Task<Void, Never>?
    /// The text of `path` when it is not open in the editor.
    @ObservationIgnored private var closedText: String?

    init(model: ShellModel) { self.model = model }

    /// File › Version History…: the active file's versions, the newest that
    /// is not simply the text on screen chosen.
    func open() {
        guard let model, let url = model.historyURL else { return }
        keepVersions = VersionHistoryRecorder.shared.enabled
        showAll = false
        shown = true
        files = [model.activePath]
        show(model.activePath, at: url)
        guard let root = model.project.projectRoot else { return }
        listing = Task {
            let kept = await VersionHistoryRecorder.shared.kept(under: root).map(\.path)
            guard !Task.isCancelled else { return }
            // (a file that is gone has nothing to be compared with)
            files = Set(kept).union([path]).filter { $0 == path || self.url($0) != nil }.sorted()
        }
    }

    /// The sheet's file menu: another of the project's files.
    func choose(_ file: String) {
        guard file != path, let url = url(file) else { return }
        show(file, at: url)
    }

    private func show(_ file: String, at url: URL) {
        path = file
        document = model?.openDocumentID(file)
        history = VersionHistoryRecorder.shared.history(for: url)
        closedText = nil
        note = nil
        selected = nil
        rows = []
        summary = ""
        versions = []
        changes = [:]
        summing?.cancel()
        reading = Task { await load() }
    }

    /// Where the project's file `file` is, if it is there.
    private func url(_ file: String) -> URL? {
        guard let model else { return nil }
        if file == model.activePath { return model.historyURL }
        guard model.project.readOnlyNote(for: file) == nil, let root = model.project.projectRoot,
              case .file(let there) = ProjectDocuments.rootedFile(file, under: root),
              FileManager.default.fileExists(atPath: there.path) else { return nil }
        return root.appendingPathComponent(file) // (as saves name it: `historyURL`)
    }

    func close() {
        shown = false
        generation += 1
        comparing?.cancel()
        summing?.cancel()
        listing?.cancel()
        versions = []
        changes = [:]
        rows = []
        selected = nil
        closedText = nil
    }

    /// Once the files and the versions are listed, the chosen version
    /// compared and each one's changes counted (tests).
    func loaded() async {
        await listing?.value
        await reading?.value
        await summing?.value
    }

    /// Reads the list.
    private func load() async {
        guard let history else { return }
        generation += 1
        let mine = generation
        loading = true
        if document == nil, let url = url(path) {
            let read = await Task.detached { (try? Data(contentsOf: url)).flatMap { String(exactUTF8: $0) } }.value
            guard mine == generation else { return }
            closedText = read
        }
        guard let current = text else {
            loading = false
            note = "\(path) could not be read."
            return
        }
        let (list, first) = await VersionHistoryRecorder.shared.after { () -> ([VersionHistory.Version], Int64?) in
            let list = history.versions()
            let other = list.first { v in
                v.bytes != current.utf8.count || history.text(v).map { !$0.utf8.elementsEqual(current.utf8) } ?? false
            }
            return (list, (other ?? list.first)?.id)
        }
        guard mine == generation else { return }
        loading = false
        versions = list
        selected = first
        summing = Task { [weak self] in
            for (v, before) in zip(list, list.dropFirst()) {
                let line = await Task.detached(priority: .utility) { () -> String? in
                    guard let old = history.text(before), let new = history.text(v) else { return nil }
                    return VersionHistory.summary(VersionHistory.rows(old: old, new: new))
                }.value
                guard let self, !Task.isCancelled, mine == self.generation else { return }
                changes[v.id] = line
            }
        }
        await comparing?.value
    }

    /// The file's text now: the open document's, under whatever name it has,
    /// or the file's if it is not open.
    private var text: String? {
        guard let model, let document else { return closedText }
        guard let path = model.editorDocumentIDs.path(of: document) else { return nil }
        return model.documents.first { $0.path == path }?.text
    }

    private func refreshRows() {
        comparing?.cancel()
        guard let history, let current = text, let v = versions.first(where: { $0.id == selected }) else {
            rows = []
            summary = ""
            return
        }
        let context = showAll ? nil : 3
        comparing = Task { [weak self] in
            let found = await Task.detached(priority: .userInitiated) { () -> (rows: [VersionHistory.Row], summary: String)? in
                guard let old = history.text(v) else { return nil }
                let rows = VersionHistory.rows(old: old, new: current, context: context)
                return (rows, VersionHistory.summary(rows))
            }.value
            guard let self, !Task.isCancelled, self.selected == v.id else { return }
            rows = found?.rows ?? []
            summary = found?.summary ?? "This version can no longer be read"
        }
    }

    /// Whether the chosen version is another text than the editor's.
    var canRestore: Bool { rows.contains { $0.kind == .added || $0.kind == .removed } }

    /// Puts the chosen version into the editor, as one edit. The text it
    /// replaces is kept as a version first.
    func restore() async {
        guard let model, let history, let v = versions.first(where: { $0.id == selected }) else { return }
        guard let current = text else { note = "Not restored: \(path) is no longer open."; return }
        if let document, let now = model.editorDocumentIDs.path(of: document), now != path { // renamed since it was chosen
            path = now
            if !files.contains(now) { files = (files + [now]).sorted() }
        }
        guard let old = history.text(v) else { note = "This version can no longer be read."; return }
        guard let e = VersionHistory.edit(from: current, to: old),
              let plan = ProjectSearch.FileEdits.make(path: path, text: current,
                                                      edits: [.init(location: e.range.location, length: e.range.length, text: e.text)])
        else { return }
        if document == nil, !VersionHistoryRecorder.shared.enabled {
            // Nothing would keep the text it replaces: the file opens, so ⌘Z does.
            _ = await model.project.openDocument(path)
            guard model.openDocumentID(path) != nil else { note = "Not restored: \(path) could not be opened."; return }
        }
        if let url = url(path) { VersionHistoryRecorder.shared.note(url, current, replacing: true) }
        let outcome = await model.applyProjectEdits([plan], actionName: "Restore Version")
        if let why = outcome.skipped.first {
            note = "Not restored: \(why)."
        } else {
            let back = !outcome.onDisk.isEmpty ? "The text it replaced is in Version History."
                : path == model.activePath ? "⌘Z takes it back." : "⌘Z in that file takes it back."
            // Gone once the caret moves, as ⌘Z does: then it may no longer be true.
            model.navigationNote = "Restored \(path) as it was \(Self.when(v.date)). \(back)"
            close()
        }
    }

    /// Deletes every version of this file (the file itself is untouched).
    func forget() async {
        guard let history else { return }
        let failed = await VersionHistoryRecorder.shared.after { () -> String? in
            do { try history.clear(); return nil } catch { return error.localizedDescription }
        }
        selected = nil
        versions = []
        changes = [:]
        summing?.cancel()
        note = failed.map { "Not all versions could be deleted: \($0)" } ?? "Every version of \(path) was deleted."
    }

    static func when(_ d: Date) -> String {
        "\(dayFormatter.string(from: d)) at \(timeFormatter.string(from: d))"
    }

    static let dayFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .medium
        f.timeStyle = .none
        f.doesRelativeDateFormatting = true // "Today", "Yesterday"
        return f
    }()
    static let timeFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .none
        f.timeStyle = .short
        return f
    }()

    /// What was saved on one day (`id` is its start).
    struct Day<T>: Identifiable {
        var id: Date
        var items: [T]
    }

    /// The versions by day, the newest first.
    var days: [Day<VersionHistory.Version>] { Self.byDay(versions) { $0.date } }

    /// `items`, in the order of their dates, cut where the day changes.
    static func byDay<T>(_ items: [T], _ date: (T) -> Date) -> [Day<T>] {
        var out: [Day<T>] = []
        for v in items {
            let day = Calendar.current.startOfDay(for: date(v))
            if out.last?.id == day { out[out.count - 1].items.append(v) } else { out.append(Day(id: day, items: [v])) }
        }
        return out
    }
}

// MARK: - model attachment

extension ShellModel {
    private static var versionHistoryKey = 0
    /// The Version History… sheet's state (see `VersionHistoryState`).
    var versionHistory: VersionHistoryState {
        if let existing = objc_getAssociatedObject(self, &Self.versionHistoryKey) as? VersionHistoryState { return existing }
        let state = VersionHistoryState(model: self)
        objc_setAssociatedObject(self, &Self.versionHistoryKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    /// The active document's file, when it has one of the project's own.
    var historyURL: URL? {
        guard let entry = documentURL else { return nil }
        if activePath == project.entryPath { return entry }
        guard project.readOnlyNote(for: activePath) == nil else { return nil }
        return project.projectRoot?.appendingPathComponent(activePath)
    }

    func showVersionHistory() { versionHistory.open() }

    /// `url` now holds `text`: keep it (a save, a file opened). Not for a
    /// Live Share guest: those files are the session's own copies.
    func noteVersion(url: URL, text: String, replacing: Bool = false) {
        guard liveShare.guest == nil else { return }
        VersionHistoryRecorder.shared.note(url, text, replacing: replacing)
    }
}

// MARK: - the sheet

struct VersionHistorySheet: View {
    @Environment(ShellModel.self) var model
    @State private var confirmingForget = false
    static let identifier = "history"

    var body: some View {
        @Bindable var state = model.versionHistory
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                list(state).frame(width: DS.Layout.historyListWidth)
                Divider()
                detail(state).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            Divider()
            HStack(spacing: DS.Space.m) {
                Toggle("Keep versions when files are opened and saved", isOn: $state.keepVersions)
                    .font(DS.Fonts.secondary)
                    .help("Versions are kept on this Mac only, outside the project; fewer as they get older.")
                    .accessibilityIdentifier(Self.identifier + ".keep")
                Button("Delete Versions…") { confirmingForget = true }
                    .disabled(state.versions.isEmpty)
                Spacer()
                Button("Done") { state.close() }.keyboardShortcut(.cancelAction)
                Button("Restore This Version") { Task { await state.restore() } }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!state.canRestore)
                    .accessibilityIdentifier(Self.identifier + ".restore")
            }
            .padding(DS.Space.l)
        }
        .frame(minWidth: DS.Layout.compareWindowMinWidth, idealWidth: DS.Layout.compareWindowIdealWidth,
               minHeight: DS.Layout.compareWindowMinHeight, idealHeight: DS.Layout.compareWindowIdealHeight)
        .confirmationDialog("Delete every kept version of \(state.path)?", isPresented: $confirmingForget) {
            Button("Delete Versions", role: .destructive) { Task { await state.forget() } }
        } message: {
            Text("The file itself stays as it is. This cannot be undone.")
        }
        .accessibilityIdentifier(Self.identifier)
    }

    private func list(_ state: VersionHistoryState) -> some View {
        VStack(spacing: 0) {
            Picker("File", selection: Binding(get: { state.path }, set: { state.choose($0) })) {
                ForEach(state.files, id: \.self) { Text($0).tag($0) }
            }
            .labelsHidden()
            .disabled(state.files.count < 2)
            .padding(DS.Space.m)
            .accessibilityLabel("File")
            .accessibilityIdentifier(Self.identifier + ".file")
            Divider()
            versionList(state)
        }
    }

    private func versionList(_ state: VersionHistoryState) -> some View {
        @Bindable var state = state
        return List(selection: $state.selected) {
            ForEach(state.days) { day in
                Section {
                    ForEach(day.items) { v in // selected by its id
                        HStack {
                            Text(VersionHistoryState.timeFormatter.string(from: v.date))
                            Spacer()
                            Text(state.changes[v.id] ?? (v.id == state.versions.last?.id ? "First kept" : ""))
                                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                        }
                        .accessibilityElement(children: .combine)
                    }
                } header: {
                    Text(VersionHistoryState.dayFormatter.string(from: day.id)).font(DS.Fonts.header).foregroundStyle(DS.Colors.textSecondary)
                }
            }
        }
        .listStyle(.plain)
        .accessibilityLabel("Versions of \(state.path)")
        .accessibilityIdentifier(Self.identifier + ".versions")
    }

    @ViewBuilder
    private func detail(_ state: VersionHistoryState) -> some View {
        @Bindable var state = state
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: DS.Space.m) {
                VStack(alignment: .leading, spacing: DS.Space.xxs) {
                    Text(state.path).font(DS.Fonts.header).lineLimit(1).truncationMode(.middle)
                    Text(state.note ?? (state.summary.isEmpty ? "" : "Since this version: \(state.summary)"))
                        .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                }
                Spacer()
                Toggle("Whole text", isOn: $state.showAll).disabled(state.selected == nil)
            }
            .padding(DS.Space.l)
            Divider()
            if state.versions.isEmpty {
                Text(state.loading ? "" : "No versions yet. One is kept each time the file is saved.")
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(state.rows) { VersionHistoryRow(row: $0) }
                    }
                }
                .accessibilityLabel("What changed since this version")
                .accessibilityIdentifier(Self.identifier + ".changes")
            }
        }
    }
}

/// A line of the comparison: − only in the version, + only in the text now,
/// the words that changed in a stronger tint.
struct VersionHistoryRow: View {
    let row: VersionHistory.Row

    var body: some View {
        if case .skipped(let n) = row.kind {
            Text("\(n) unchanged lines")
                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textTertiary)
                .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.s)
        } else {
            HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
                Text("\(row.line)").foregroundStyle(DS.Colors.textTertiary)
                    .frame(width: DS.Layout.historyLineNumberWidth, alignment: .trailing)
                Text(mark).foregroundStyle(colour)
                Text(Self.marked(row, colour.opacity(0.3)))
                    .foregroundStyle(row.kind == .same ? DS.Colors.textSecondary : DS.Colors.textPrimary)
                    .textSelection(.enabled)
                Spacer(minLength: 0)
            }
            .font(DS.Fonts.monoSecondary)
            .padding(.horizontal, DS.Space.l)
            .background(row.kind == .same ? Color.clear : colour.opacity(0.12))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(spoken)line \(row.line): \(row.text)")
        }
    }

    /// The line with its changed words on `tint`.
    static func marked(_ row: VersionHistory.Row, _ tint: Color) -> AttributedString {
        if row.text.isEmpty { return AttributedString(" ") }
        var out = AttributedString()
        var at = 0
        let utf8 = Array(row.text.utf8)
        for r in row.changed {
            out += AttributedString(String(decoding: utf8[at ..< r.lowerBound], as: UTF8.self))
            var word = AttributedString(String(decoding: utf8[r], as: UTF8.self))
            word.backgroundColor = tint
            out += word
            at = r.upperBound
        }
        return out + AttributedString(String(decoding: utf8[at...], as: UTF8.self))
    }

    private var mark: String {
        switch row.kind {
        case .added: return "+"
        case .removed: return "−"
        case .same, .skipped: return " "
        }
    }

    private var spoken: String {
        switch row.kind {
        case .added: return "Added, "
        case .removed: return "Removed, "
        case .same, .skipped: return ""
        }
    }

    private var colour: Color {
        switch row.kind {
        case .added: return DS.Colors.severitySuccess
        case .removed: return DS.Colors.severityError
        case .same, .skipped: return DS.Colors.textTertiary
        }
    }
}
