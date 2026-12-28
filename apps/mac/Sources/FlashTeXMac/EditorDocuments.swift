import SwiftUI

/// Which document is which, for the editor: every open document has an ID of
/// its own, given when it opens and never used again. Undo history, the text
/// kept while another tab is shown and what the editor writes back all go by
/// it, so none of them can reach another file.
///
/// The ID is not the path (a new file can take the path of one that was
/// renamed or deleted) and is never guessed from the text (two empty files
/// are two files). A rename or Save As moves it explicitly; a tab closed and
/// opened again is a new document.
struct EditorDocumentIDs {
    private var ids: [String: String] = [:]
    private var last = 0

    /// The ID of the open document at `path` (given on first use).
    mutating func id(for path: String) -> String {
        if let id = ids[path] { return id }
        last += 1
        ids[path] = String(last)
        return String(last)
    }

    /// Where the document `id` is now; nil once it is closed.
    func path(of id: String) -> String? { ids.first { $0.value == id }?.key }

    /// The document at `path` is at `newPath` now.
    mutating func move(_ path: String, to newPath: String) {
        guard path != newPath else { return }
        ids[newPath] = ids.removeValue(forKey: path)
    }

    mutating func close(_ path: String) { ids[path] = nil }

    /// Another project: every document is new, except the entry when it is
    /// the same file read again (`entry` moves to `newEntry`).
    mutating func replaceAll(keeping entry: String?, as newEntry: String) {
        let kept = entry.flatMap { ids[$0] }
        ids = [:]
        if let kept { ids[newEntry] = kept }
    }
}

/// The model's way to the editor on screen, and what it changed in documents
/// the editor was not showing.
@MainActor
final class EditorLink {
    /// Set by the view when it is made.
    weak var editor: SourceEditorView.Coordinator?
    /// The last navigation (`ShellModel.Selection.token`) an editor of this
    /// model took: a recreated editor does not replay it, and the first one
    /// still shows a place asked for before there was an editor.
    var appliedSelection = 0
    /// Another project: its tokens start again at 1, and the first is new.
    @MainActor func forgetSelections() {
        appliedSelection = 0
        editor?.appliedToken = 0
    }

    /// One edit of a hidden document: an undo step when it is shown next.
    struct HiddenEdit: Equatable {
        var before: String
        var after: String
        var places: CompletingTextView.MultiPlaceStep
        var name: String
        /// The file move this is part of; all of it when the text is the same.
        var move: FileMove? = nil
    }
    /// By document ID, oldest first.
    private var hidden: [String: [HiddenEdit]] = [:]

    func record(_ edit: HiddenEdit, in document: String) { hidden[document, default: []].append(edit) }

    /// The edits `document` had while hidden; the editor asks once, when it shows it.
    func takeHiddenEdits(of document: String?) -> [HiddenEdit] {
        guard let document else { return [] }
        return hidden.removeValue(forKey: document) ?? []
    }

    /// Forgets the documents closed since.
    func prune(keeping isOpen: (String) -> Bool) { hidden = hidden.filter { isOpen($0.key) } }
}

extension ShellModel {
    /// Changes an open document's text now, whether the editor shows it or
    /// not, as one undo step of that document. The tab on screen and the
    /// caret's place in the text stay. Every edit across the project's files
    /// goes through here: nothing is posted, so nothing can be applied to the
    /// wrong document or counted before it is done. Returns why not, and then
    /// nothing was changed; nil when it was.
    func editOpenDocument(_ plan: ProjectSearch.FileEdits, actionName: String, move: FileMove? = nil) -> String? {
        if let why = refusalToEdit(plan.path) { return why }
        guard let id = openDocumentID(plan.path), let i = documents.firstIndex(where: { $0.path == plan.path }) else { return "it is not open" }
        guard documents[i].text.sameBytes(as: plan.text) else { return "changed since the search" }
        // The view can lag the model by an update (a reload): then it shows
        // the edited text at that update, as for a hidden document.
        if let editor = editorLink.editor, editor.lastDocumentID == id, editor.lastKnownText.sameBytes(as: plan.text) {
            return editor.apply(plan, actionName: actionName, move: move)
        }
        let new = plan.applied()
        editorLink.record(.init(before: plan.text, after: new, places: .init(plan.edits), name: actionName, move: move), in: id)
        if id == editorDocumentIdentity {
            updateActiveText(new)
        } else {
            documents[i].text = new
            scheduleAutosave() // `updateActiveText` does this for the active document
            // And a compile: the preview kept the old text of a tab not shown
            // (a rename's other files) until the next key.
            // One for all the tabs a rename changes (`recompileSoon`).
            if autoCompile, canCompile { project.recompileSoon() }
        }
        liveShare.reconcile() // to the peers now; nothing outside a session
        return nil
    }

    /// `move` as an undo step of the document at `path`, whose text it did
    /// not change: now when the editor shows it, else when it does.
    func registerMove(_ move: FileMove, in path: String) {
        guard let id = openDocumentID(path), let text = documents.first(where: { $0.path == path })?.text else { return }
        if let editor = editorLink.editor, editor.lastDocumentID == id {
            editor.register(move)
        } else {
            editorLink.record(.init(before: text, after: text, places: .init([]), name: move.actionName, move: move), in: id)
        }
    }

    /// Why the open document at `path` cannot be edited now; nil when it can.
    func refusalToEdit(_ path: String) -> String? {
        guard let id = openDocumentID(path) else { return "it is not open" }
        if !liveShare.canEdit { return "a Live Share viewer cannot edit" }
        if let why = project.readOnlyNote(for: path) { return why }
        if isComposing(path) { return "a character is still being composed in it; finish it, then try again" }
        if pendingEdit?.document == id || (editorLink.editor?.lastDocumentID == id && editorLink.editor?.awaitingEditDelivery == true) {
            return "another edit is still being applied; try again"
        }
        return nil
    }

    /// Whether an input method has text half typed in the document at `path`.
    /// The model does not have that text yet, so the document counts as edited.
    func isComposing(_ path: String) -> Bool {
        guard let editor = editorLink.editor, editor.composing, let id = openDocumentID(path) else { return false }
        return editor.lastDocumentID == id
    }

    /// Before a document goes away: what an input method has half typed in the
    /// editor is typed, as the editor shows it, so it counts as an edit.
    func commitComposition() {
        guard let tv = editorLink.editor?.textView, tv.hasMarkedText() else { return }
        tv.unmarkText()
        tv.inputContext?.discardMarkedText()
    }

    /// Runs `action` once nothing is being composed in the document at `path`.
    func afterComposition(in path: String, _ action: @escaping @MainActor () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in
            guard let self else { return }
            if self.isComposing(path) { self.afterComposition(in: path, action) } else { action() }
        }
    }

    /// The ID of the document the editor shows (`EditorDocumentIDs`).
    var editorDocumentIdentity: String { editorDocumentIDs.id(for: activePath) }

    /// The ID of the document open at `path`; nil when none is.
    func openDocumentID(_ path: String) -> String? {
        documents.contains { $0.path == path } ? editorDocumentIDs.id(for: path) : nil
    }

    /// A jump made another document active while an edit was still posted:
    /// the editor will not show the edit's document, so the edit is refused.
    /// On the next turn, after the delivery of an edit already applied.
    func refuseEditOfHiddenDocument() {
        DispatchQueue.main.async { [weak self] in
            guard let self, let edit = self.pendingEdit, edit.document != self.editorDocumentIdentity else { return }
            self.editRefused(edit, reason: "it is no longer the file shown")
        }
    }

    /// The text of the document `id`, for the editor showing it. Not "the
    /// active tab's text": the view can be updated with the ID it was made
    /// for after the active tab changed, and then took the new tab's text
    /// under the old ID, or the other way round.
    func editorTextBinding(of id: String) -> Binding<String> {
        Binding(get: { self.editorText(of: id) },
                set: { t in PerfSignposts.interval("modelUpdate") { self.updateEditorText(t, of: id) } })
    }

    /// The text of the document `id` ("" once it is closed).
    func editorText(of id: String) -> String {
        if id == editorDocumentIdentity { return activeText }
        guard let path = editorDocumentIDs.path(of: id) else { return "" }
        return documents.first { $0.path == path }?.text ?? ""
    }

    /// The editor's text of the document `id` changed. It is that document's
    /// text whatever the active tab is by now (a key or an input method's
    /// commit can arrive between a switch and the editor showing the new tab).
    func updateEditorText(_ text: String, of id: String) {
        if id == editorDocumentIdentity { updateActiveText(text); return }
        guard let path = editorDocumentIDs.path(of: id), let i = documents.firstIndex(where: { $0.path == path }),
              !documents[i].text.sameBytes(as: text) else { return }
        documents[i].text = text
        scheduleAutosave()
        implicitFilesChanged()
    }
}

extension SourceEditorView.Coordinator {
    /// The caret's line and column, from the highlighter's line table (no
    /// walk of the text); nil while the table has not caught up with it.
    @MainActor var caretPlace: ShellChrome.CaretPlace? {
        let table = syntax.highlighter
        guard let tv = textView, let text = tv.textStorage?.mutableString, table.length == text.length else { return nil }
        let caret = min(tv.selectedRange().location, text.length)
        let line = table.line(at: caret), start = table.lineStarts[line]
        // Characters as people count them; a line of a megabyte is not copied.
        let column = caret - start > 10_000 ? caret - start : text.substring(with: NSRange(location: start, length: caret - start)).count
        return .init(line: line + 1, column: column + 1)
    }
}
