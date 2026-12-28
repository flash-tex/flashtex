import AppKit
import ObjectiveC
import Observation
import SwiftUI
import FlashTeXEditorCore
import FlashTeXProtocol

/// Edits across the project's files, for Find in Project's Replace and for
/// Rename Symbol on a citation key: the two plan with FlashTeXEditorCore
/// (`ProjectSearch.FileEdits`, built on the exact text they searched) and
/// apply here, by the routes the app already has.
///
/// - An open document, shown or not: `editOpenDocument` (EditorDocuments.swift),
///   one ⌘Z in that document, no tab switch, saved by autosave. Live Share's
///   reconcile sends the change of a hidden one to the session.
/// - A file that is not open: rewritten on disk (atomically) after reading it
///   again, as Move File rewrites references in closed files (ProjectMove.swift).
///   Replace All asks first, and Undo Replace takes all of it back.
///   During a Live Share session it opens as a tab instead, so the change
///   reaches the session through its buffer.
///
/// A file is never overwritten when it no longer holds the text the plan
/// was made on (edited since, or changed on disk): it is skipped and named.
/// A Live Share viewer edits nothing; a read-only package file is skipped.
struct ProjectEditOutcome: Equatable {
    /// Files changed (a buffer or the disk).
    var changed: [String] = []
    /// Of those, the ones written on disk (not open).
    var onDisk: [String] = []
    /// Edits applied across `changed`.
    var edits = 0
    /// "path (why)" for every file left alone.
    var skipped: [String] = []

    private var counts: String { "\(edits) change\(edits == 1 ? "" : "s") in \(changed.count) file\(changed.count == 1 ? "" : "s")" }

    func summary(_ label: String) -> String {
        var s = "\(label): \(counts)"
        if !onDisk.isEmpty {
            s += " (\(onDisk.count) not open, rewritten on disk: \(onDisk.joined(separator: ", ")))"
        }
        s += "."
        if !skipped.isEmpty { s += " Skipped: " + skipped.joined(separator: "; ") + "." }
        return s
    }

    /// The counts, and the first files left alone; `details` names the rest.
    var brief: String {
        var s = counts + "."
        if !skipped.isEmpty {
            s += " Skipped: " + skipped.prefix(2).joined(separator: "; ") + (skipped.count > 2 ? "; and \(skipped.count - 2) more" : "") + "."
        }
        return s
    }

    /// Every file, one per line, for the tooltip over `brief`.
    var details: String {
        let lines = changed.map { onDisk.contains($0) ? "\($0) (not open, saved to disk)" : $0 } + skipped.map { "Skipped: \($0)" }
        return (lines.prefix(Self.maxDetailLines) + (lines.count > Self.maxDetailLines ? ["and \(lines.count - Self.maxDetailLines) more"] : []))
            .joined(separator: "\n")
    }

    static let maxDetailLines = 30
}

extension ShellModel {
    /// Applies `plans` (see the type comment for the routes and refusals).
    /// `actionName` is the Edit menu's undo title in each open document;
    /// undoing the edit there also undoes `move`.
    func applyProjectEdits(_ plans: [ProjectSearch.FileEdits], actionName: String, move: FileMove? = nil) async -> ProjectEditOutcome {
        var out = ProjectEditOutcome()
        if !liveShare.canEdit {
            out.skipped = plans.map { "\($0.path) (a Live Share viewer cannot edit)" }
            return out
        }
        let inSession = liveShare.isActive || liveShare.guest != nil
        for plan in plans {
            if !documents.contains(where: { $0.path == plan.path }) {
                if inSession {
                    _ = await project.openDocument(plan.path, role: .opened)
                } else {
                    if let why = await rewriteClosedFile(plan) {
                        out.skipped.append("\(plan.path) (\(why))")
                    } else {
                        out.changed.append(plan.path)
                        out.onDisk.append(plan.path)
                        out.edits += plan.edits.count
                    }
                    continue
                }
            }
            guard documents.contains(where: { $0.path == plan.path }) else {
                out.skipped.append("\(plan.path) (could not be opened)")
                continue
            }
            if let why = editOpenDocument(plan, actionName: actionName, move: move) {
                out.skipped.append("\(plan.path) (\(why))")
                continue
            }
            if plan.path == activePath { revealEditor() } // EditorVisibility.swift: an edit the user confirmed shows its text
            out.changed.append(plan.path)
            out.edits += plan.edits.count
        }
        return out
    }

    /// Rewrites a file that is not open, only if it still holds `plan.text`
    /// byte for byte. Nil when written, else why not.
    func rewriteOnDisk(_ plan: ProjectSearch.FileEdits) -> String? {
        guard let root = project.projectRoot else { return Self.noProjectFolder }
        return noteRewrite(of: plan, Self.rewrite(plan, under: root))
    }

    /// `rewriteOnDisk`, with the reading and writing off the main thread.
    private func rewriteClosedFile(_ plan: ProjectSearch.FileEdits) async -> String? {
        guard let root = project.projectRoot else { return Self.noProjectFolder }
        return noteRewrite(of: plan, await Task.detached(priority: .userInitiated) { Self.rewrite(plan, under: root) }.value)
    }

    private static let noProjectFolder = "the main file is not saved yet, so there is no project folder"

    private enum Rewrite: Sendable { case written(URL, String), refused(String) }

    private nonisolated static func rewrite(_ plan: ProjectSearch.FileEdits, under root: URL) -> Rewrite {
        guard case .file(let url) = ProjectDocuments.rootedFile(plan.path, under: root) else { return .refused("not a file under the project folder") }
        guard let data = try? Data(contentsOf: url), let text = String(exactUTF8: data) else { return .refused("no longer readable as UTF-8") }
        guard text.sameBytes(as: plan.text) else { return .refused("changed on disk since the search") }
        // An atomic write puts a new file in its place, whatever the old one allowed.
        guard FileManager.default.isWritableFile(atPath: url.path) else { return .refused("it is read-only") }
        let new = plan.applied()
        do { try new.write(to: url, atomically: true, encoding: .utf8) } catch {
            return .refused("could not be written: \(error.localizedDescription)")
        }
        return .written(url, new)
    }

    /// The text before and after a rewrite are kept as versions
    /// (VersionHistorySheet.swift): ⌘Z does not reach a file that is not open.
    private func noteRewrite(of plan: ProjectSearch.FileEdits, _ done: Rewrite) -> String? {
        switch done {
        case .refused(let why): return why
        case .written(let url, let new):
            noteVersion(url: url, text: plan.text, replacing: true)
            noteVersion(url: url, text: new)
            FlashTeXLog.write("project edits: rewrote \(plan.path) on disk (\(plan.edits.count) edits)")
            return nil
        }
    }

    // MARK: Find in Project › Replace

    /// The edits Replace would make now.
    private var replacePlans: [ProjectSearch.FileEdits] {
        let state = projectSearch
        guard let results = state.results else { return [] }
        let excluded = state.excluded
        return ProjectSearch.replacements(in: results, template: state.replacement, isChosen: { !excluded.contains($0.id) })
    }

    /// What Replace asks about first: it would change files that are not
    /// open. Nil when it would not (a Live Share session opens them), or
    /// when the search has to run again anyway.
    var replaceToConfirm: ReplaceScope? {
        guard projectSearch.results?.query == projectSearch.currentQuery, !liveShare.isActive, liveShare.guest == nil else { return nil }
        let plans = replacePlans
        let closed = plans.filter { openDocumentID($0.path) == nil }.count
        return closed == 0 ? nil : .init(matches: plans.reduce(0) { $0 + $1.edits.count }, files: plans.count, closed: closed,
                                       deletes: projectSearch.replacement.isEmpty)
    }

    /// Replaces the ticked matches of the current results with the
    /// replacement (a template in regular-expression mode), then searches again.
    func replaceInProject() async {
        let state = projectSearch
        guard let results = state.results, !state.searching else { return }
        // Until the search for a query just edited has run, the list still
        // shows the matches of the one before.
        guard results.query == state.currentQuery else {
            state.note = "The search changed: check the new matches, then replace."
            state.scheduleSearch(afterNanoseconds: 0)
            return
        }
        let plans = replacePlans
        guard !plans.isEmpty else {
            state.note = "Nothing to replace: the selected matches already read that way."
            return
        }
        let outcome = await applyProjectEdits(plans, actionName: "Replace All")
        let summary = outcome.summary("Replaced “\(results.query.text)” with “\(state.replacement)”")
        state.recordReplace(summary, outcome: outcome, changed: plans.filter { outcome.changed.contains($0.path) }, root: project.projectRoot)
        navigationNote = summary
        FlashTeXLog.write("find in project: " + summary)
        state.scheduleSearch()
    }

    /// Takes the last Replace back in every file it changed, open or not: in
    /// an open document as one more edit (⌘Z works on it), in the others on
    /// disk. A file edited since is left alone and named, and can be tried
    /// again.
    func undoProjectReplace() async {
        let state = projectSearch
        guard let last = state.lastReplace, !state.undoing else { return }
        guard last.root == project.projectRoot else { return } // another project's files
        state.undoing = true
        defer { state.undoing = false }
        // One already taken back with ⌘Z is done.
        let left = last.files.filter { file in !documents.contains { $0.path == file.path && $0.text.sameBytes(as: file.text) } }
        let outcome = await applyProjectEdits(left.map(\.inverse), actionName: "Restore Replaced Text")
        state.carryUnticked(through: left.map(\.inverse).filter { outcome.changed.contains($0.path) })
        let stuck = left.filter { !outcome.changed.contains($0.path) }
        state.setLastReplace(stuck.isEmpty ? nil : .init(files: stuck, root: last.root))
        let back = last.files.count - stuck.count
        var note = "Put back \(back) of \(last.files.count) file\(last.files.count == 1 ? "" : "s")."
        if stuck.isEmpty { note = "The replacement was undone in \(back == 1 ? "1 file" : "all \(back) files")." }
        if !outcome.skipped.isEmpty { note += " Still replaced: " + outcome.skipped.joined(separator: "; ").replacingOccurrences(of: "since the search", with: "since") + "." }
        state.note = note
        navigationNote = note
        FlashTeXLog.write("find in project: undo: " + note)
        state.scheduleSearch()
    }
}

/// What a Replace is about to change, for the question before it.
struct ReplaceScope: Equatable {
    var matches: Int, files: Int, closed: Int
    /// The replacement is empty.
    var deletes = false

    var action: String { deletes ? "Delete" : "Replace" }

    var title: String { "\(action) \(matches) match\(matches == 1 ? "" : "es") in \(files) file\(files == 1 ? "" : "s")?" }

    var message: String {
        let which = files == closed ? (files == 1 ? "This file isn't open, so it is" : "These files aren't open, so they are")
            : closed == 1 ? "1 of them isn't open, so it is" : "\(closed) of them aren't open, so they are"
        return (deletes ? "The replacement is empty, so the matches will be deleted. " : "") + which + " saved to disk at once. Undo Replace in this window puts every file back, until you replace again or quit."
    }
}

// MARK: - Rename Symbol on a citation key

/// The citation-key rename sheet's state: Rename Symbol (⌘⇧R) with the caret
/// on a key of a cite command (`\cite`, `\citep`, `\parencite`, `\cites`, …,
/// `\nocite` included) or on a `.bib` entry's key opens it instead of the
/// label/command rename. Plan reads every source of the project (open
/// buffers first, the rest from disk) and lists the files; Apply renames the
/// entry, its `crossref`/`xdata`/… mentions and every use, by the routes of
/// `applyProjectEdits`. Keys in comments and verbatim are not renamed, as
/// with labels.
@Observable
@MainActor
final class CitationRenameState {
    var shown = false
    var oldKey = ""
    var newKey = ""
    private(set) var plan: CitationKeys.RenamePlan?
    var status = ""
    private(set) var planning = false
    /// Renames applied, as their summaries (tests).
    private(set) var applied: [String] = []

    @ObservationIgnored private unowned let model: ShellModel

    init(model: ShellModel) { self.model = model }

    /// A plan exists and was made for the key now in the field.
    var planIsCurrent: Bool { plan?.newKey == newKey.trimmingCharacters(in: .whitespaces) }

    func present(key: String) {
        oldKey = key
        newKey = key
        plan = nil
        status = ""
        shown = true
    }

    /// Plans the rename over the whole project (nothing is changed).
    func makePlan() async {
        let new = newKey.trimmingCharacters(in: .whitespaces)
        if let why = CitationKeys.keyProblem(new) {
            plan = nil
            status = "Refused: \(why)."
            return
        }
        planning = true
        let collected = await ProjectSearchSources.collectOffMain(root: model.project.projectRoot, open: model.projectSearchOpenSources())
        planning = false
        switch CitationKeys.plan(renaming: oldKey, to: new, in: collected.sources) {
        case .success(let p):
            plan = p
            let open = Set(model.documents.map(\.path))
            let closed = p.files.map(\.path).filter { !open.contains($0) }
            let disk = closed.isEmpty ? "" : "; \(closed.count) of the files \(closed.count == 1 ? "is" : "are") not open and will be rewritten on disk (\(closed.joined(separator: ", ")))"
            var parts = ["Proposal: \(p.summary) — one undoable edit per open document\(disk). Nothing is changed until you click Apply."]
            if let note = p.leftAloneNote { parts.append(note) }
            if !collected.unreadable.isEmpty {
                parts.append("Not read (not UTF-8 text or over 8 MB), so not changed: " + collected.unreadable.joined(separator: ", ") + ".")
            }
            if collected.fileCapReached { parts.append("Only the first \(ProjectSearchSources.maxFiles) files were read.") }
            status = parts.joined(separator: " ")
        case .failure(let problem):
            plan = nil
            status = problem == .unchanged ? "The new key is the current key." : "Refused: \(problem.message)."
        }
    }

    func apply() async {
        guard planIsCurrent, let plan else { return }
        let outcome = await model.applyProjectEdits(plan.files, actionName: "Rename Citation")
        let summary = outcome.summary("Rename citation \(plan.oldKey) to \(plan.newKey)")
        applied.append(summary)
        status = summary
        model.navigationNote = summary
        FlashTeXLog.write("citation rename: " + summary)
        self.plan = nil
        shown = false
    }
}

extension ShellModel {
    private static var citationRenameKey = 0
    /// The citation rename sheet's state (see `CitationRenameState`).
    var citationRename: CitationRenameState {
        if let existing = objc_getAssociatedObject(self, &Self.citationRenameKey) as? CitationRenameState { return existing }
        let state = CitationRenameState(model: self)
        objc_setAssociatedObject(self, &Self.citationRenameKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    /// The citation key under the caret of the active document: a cite
    /// command's key, a `\bibitem` key, or in a `.bib` an entry key or a
    /// `crossref`-style mention.
    func citationKeyAtCaret() -> CitationKeys.Occurrence? {
        let text = activeText
        let caret = min(caretUTF16, (text as NSString).length)
        return CitationKeys.occurrence(at: caret, in: text, path: activePath)
    }
}

/// Rename Symbol on a citation key: the old key, the new one, Plan (per-file
/// counts) and Apply — the label/command rename sheet's layout.
struct CitationRenameSheet: View {
    @Environment(ShellModel.self) var model
    @FocusState private var focused: Bool
    static let identifier = "rename.citation"

    var body: some View {
        @Bindable var state = model.citationRename
        VStack(alignment: .leading, spacing: DS.Space.m) {
            Text("Rename Citation Key \(state.oldKey)").font(.title2.bold()).lineLimit(2).truncationMode(.middle)
            TextField("New key", text: $state.newKey)
                .textFieldStyle(.roundedBorder).font(.body.monospaced())
                .focused($focused)
                .accessibilityLabel("New citation key")
                .onSubmit { Task { if state.planIsCurrent { await state.apply() } else { await state.makePlan() } } }
                .onKeyPress(.escape) { state.shown = false; return .handled }
                .onChange(of: state.newKey) { _, _ in if state.plan != nil { state.status = "The key changed: plan again." } }
            if let plan = state.plan {
                List {
                    ForEach(plan.files, id: \.path) { file in
                        HStack {
                            Text(file.path).font(.body.monospaced())
                            Spacer()
                            Text("\(file.edits.count) occurrence\(file.edits.count == 1 ? "" : "s")").foregroundStyle(DS.Colors.textSecondary)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
                .frame(minHeight: DS.Layout.diagnosticsListMinHeight, maxHeight: DS.Layout.sheetListMaxHeight)
                .accessibilityLabel("Rename plan: \(plan.summary)")
            }
            Text(state.status).font(.caption).foregroundStyle(DS.Colors.textSecondary).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier(Self.identifier + ".status")
            HStack {
                if state.planning { ProgressView().controlSize(.small).accessibilityLabel("Planning") }
                Spacer()
                Button("Cancel") { state.shown = false }.keyboardShortcut(.cancelAction)
                Button("Plan Rename") { Task { await state.makePlan() } }
                    .disabled(state.planning)
                Button("Apply") { Task { await state.apply() } }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!state.planIsCurrent)
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.sheetWidth)
        .onAppear { focused = true }
        .accessibilityIdentifier(Self.identifier)
    }
}
