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

extension ShellModel {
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
            self.editRefused(edit, reason: "\(edit.path) is no longer the file shown")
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
