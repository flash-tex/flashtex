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
/// - The active document: one grouped pending edit (one ⌘Z), the caret kept
///   where it was — exactly as Rename Symbol applies a rename.
/// - Another open document: its buffer replaced (as Rename Symbol), saved by
///   autosave; the editor registers one undo step when the tab is shown, and
///   Live Share's reconcile sends the change to the session.
/// - A file that is not open: rewritten on disk (atomically) after reading it
///   again, as Move File rewrites references in closed files (ProjectMove.swift).
///   During a Live Share session it opens as a tab instead, so the change
///   reaches the session through its buffer.
///
/// A file is never overwritten when it no longer holds the text the plan
/// was made on (edited since, or changed on disk): it is skipped and named.
/// A Live Share viewer edits nothing; a read-only package file is skipped.
struct ProjectEditOutcome: Equatable {
    /// Files changed (a buffer or the disk).
    var changed: [String] = []
    /// Of those, the ones written on disk (not open; no ⌘Z).
    var onDisk: [String] = []
    /// Edits applied across `changed`.
    var edits = 0
    /// "path (why)" for every file left alone.
    var skipped: [String] = []

    func summary(_ label: String) -> String {
        var s = "\(label): \(edits) change\(edits == 1 ? "" : "s") in \(changed.count) file\(changed.count == 1 ? "" : "s")"
        if !onDisk.isEmpty {
            s += " (\(onDisk.count) not open, rewritten on disk: \(onDisk.joined(separator: ", ")))"
        }
        s += "."
        if !skipped.isEmpty { s += " Skipped: " + skipped.joined(separator: "; ") + "." }
        return s
    }
}

extension ShellModel {
    /// Applies `plans` (see the type comment for the routes and refusals).
    func applyProjectEdits(_ plans: [ProjectSearch.FileEdits]) async -> ProjectEditOutcome {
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
                    if let why = rewriteOnDisk(plan) {
                        out.skipped.append("\(plan.path) (\(why))")
                    } else {
                        out.changed.append(plan.path)
                        out.onDisk.append(plan.path)
                        out.edits += plan.edits.count
                    }
                    continue
                }
            }
            guard let i = documents.firstIndex(where: { $0.path == plan.path }) else {
                out.skipped.append("\(plan.path) (could not be opened)")
                continue
            }
            if let why = project.readOnlyNote(for: plan.path) {
                out.skipped.append("\(plan.path) (\(why))")
                continue
            }
            guard documents[i].text.sameBytes(as: plan.text) else {
                out.skipped.append("\(plan.path) (changed since the search)")
                continue
            }
            if plan.path == activePath {
                guard pendingEdit == nil, let g = plan.grouped() else {
                    out.skipped.append("\(plan.path) (another edit is still being applied; try again)")
                    continue
                }
                pendingEdit = .init(path: activePath, nsRange: g.range, text: g.text, token: nextEditToken(), revision: editorRevision,
                                    caretAfter: plan.caretAfter(caretUTF16))
            } else {
                documents[i].text = plan.applied() // an open non-active buffer (the next compile sends it)
                scheduleAutosave() // `updateActiveText` does this for the active buffer only
            }
            out.changed.append(plan.path)
            out.edits += plan.edits.count
        }
        return out
    }

    /// Rewrites a file that is not open, only if it still holds `plan.text`
    /// byte for byte. Nil when written, else why not.
    private func rewriteOnDisk(_ plan: ProjectSearch.FileEdits) -> String? {
        guard let root = project.projectRoot else { return "the entry document is not saved, so there is no project root" }
        guard case .file(let url) = ProjectDocuments.rootedFile(plan.path, under: root) else { return "not a file under the project root" }
        guard let data = try? Data(contentsOf: url), let text = String(exactUTF8: data) else { return "no longer readable as UTF-8" }
        guard text.sameBytes(as: plan.text) else { return "changed on disk since the search" }
        // No ⌘Z for a file that is not open: the text before and after are
        // kept as versions (VersionHistorySheet.swift).
        noteVersion(url: url, text: text)
        do {
            let new = plan.applied()
            try new.write(to: url, atomically: true, encoding: .utf8)
            noteVersion(url: url, text: new)
        } catch {
            return "could not be written: \(error.localizedDescription)"
        }
        FlashTeXLog.write("project edits: rewrote \(plan.path) on disk (\(plan.edits.count) edits)")
        return nil
    }

    // MARK: Find in Project › Replace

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
        let excluded = state.excluded
        let plans = ProjectSearch.replacements(in: results, template: state.replacement, isChosen: { !excluded.contains($0.id) })
        guard !plans.isEmpty else {
            state.note = "Nothing to replace: the ticked matches already read that way."
            return
        }
        let outcome = await applyProjectEdits(plans)
        let summary = outcome.summary("Replaced “\(results.query.text)” with “\(state.replacement)”")
        state.recordReplace(summary)
        navigationNote = summary
        FlashTeXLog.write("find in project: " + summary)
        state.scheduleSearch()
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
        let outcome = await model.applyProjectEdits(plan.files)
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
            Text("Rename citation key \(state.oldKey)").font(.headline)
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
                            Text("\(file.edits.count) occurrence\(file.edits.count == 1 ? "" : "s")").foregroundStyle(.secondary)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
                .frame(minHeight: DS.Layout.diagnosticsListMinHeight, maxHeight: DS.Layout.sheetListMaxHeight)
                .accessibilityLabel("Rename plan: \(plan.summary)")
            }
            Text(state.status).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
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
