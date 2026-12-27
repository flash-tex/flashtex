import Foundation
import FlashTeXEditorCore

/// One move of a file, as the undo steps hold it. Undo has to bring back the
/// file together with every line that names it, wherever ⌘Z is pressed:
///
/// - In a document whose lines were rewritten, the move is part of that text
///   step (`SourceEditorView.Coordinator.registerResetUndo`).
/// - The moved file's own text did not change, nor did the tree's window, so
///   there the move is a step by itself (`register`).
///
/// A step says where the file belongs once it is undone or redone. One that
/// finds the file there already does nothing, so the documents' separate
/// stacks cannot pull it apart.
@MainActor
final class FileMove {
    let from: String, to: String
    let root: URL
    /// The user's move, when this is it being undone or redone.
    private let origin: FileMove?
    private weak var project: ProjectDocuments?
    /// Where the file belongs after the last step replayed (on the first move).
    private var wanted: String?
    private var replaying: Task<Void, Never>?
    /// The stacks with a step of their own for this move.
    private var stacks: [Stack] = []
    private struct Stack { weak var undo: UndoManager? }
    /// Undone once: a document shown only now gets no step for it.
    private(set) var replayed = false

    init(from: String, to: String, root: URL, project: ProjectDocuments, origin: FileMove? = nil) {
        (self.from, self.to, self.root, self.project) = (from, to, root, project)
        self.origin = origin?.first
    }

    fileprivate var first: FileMove { origin ?? self }
    var isReplay: Bool { origin != nil }
    var actionName: String { "Move of \((first.to as NSString).lastPathComponent)" }

    /// A step of its own on `undo`.
    func register(on undo: UndoManager, undoes: Bool = true) {
        let ownGroup = undo.groupingLevel == 0 && !undo.isUndoing && !undo.isRedoing, byEvent = undo.groupsByEvent
        if ownGroup { undo.groupsByEvent = false; undo.beginUndoGrouping() }
        defer { if ownGroup { undo.endUndoGrouping(); undo.groupsByEvent = byEvent } }
        undo.registerUndo(withTarget: self) { [self, weak undo] _ in // (the manager does not keep its target)
            guard let undo else { return }
            register(on: undo, undoes: !undoes)
            replay(undone: undoes, on: undo)
        }
        undo.setActionName(actionName)
        if !stacks.contains(where: { $0.undo === undo }) { stacks.append(.init(undo: undo)) }
    }

    /// The step was undone or redone; `undo` is the stack when the step was
    /// the move's own, nil when a document's text went back with it.
    func replay(undone: Bool, on undo: UndoManager? = nil) {
        let place = undone ? from : to, other = undone ? to : from
        let first = first, before = first.replaying
        for stack in first.stacks where stack.undo !== undo { stack.undo?.removeAllActions(withTarget: first) }
        first.stacks.removeAll { $0.undo !== undo }
        first.replayed = true
        first.wanted = place
        first.replaying = Task { [weak project] in
            await before?.value
            guard first.wanted == place, let project, project.projectRoot == first.root else { return }
            if await !project.bringBack(other, to: place, after: first, inText: undo == nil), let undo, undone {
                undo.removeAllActions(withTarget: first) // its redo
                first.register(on: undo)
            }
        }
    }
}

extension FileMove: Equatable {
    nonisolated static func == (a: FileMove, b: FileMove) -> Bool { a === b }
}

extension ProjectDocuments {
    /// Puts the moved file's own steps on its document's stack and the
    /// window's (⌘Z while the tree has the keyboard).
    func offerUndo(of move: FileMove) {
        model.registerMove(move, in: move.to)
        (model.scaffold.undoManager ?? model.windows?.entry(for: model)?.window?.undoManager).map { move.register(on: $0) }
    }

    /// Moves `path` to `place` because the move `first` was undone or redone.
    /// `inText`: a document names `place` again already; when the file cannot
    /// follow, that document goes back to naming `path`, so none is left with
    /// a name that has no file. Returns whether the file is at `place`.
    func bringBack(_ path: String, to place: String, after first: FileMove, inText: Bool) async -> Bool {
        func isThere(_ p: String) -> Bool {
            if case .file(let url) = Self.rootedFile(p, under: first.root) { return FileManager.default.fileExists(atPath: url.path) }
            return false
        }
        if isThere(place), !isThere(path) { return true }
        // What autosave was about to write; a file with unsaved edits does not move.
        if isDirty(path), EditorPreferences.shared.autosave { _ = saveDocumentNow(path) }
        unreadableCaptures = false
        var why = changeRefusal(for: path)
        if why == nil {
            switch await relocate(path, to: place, reviewed: nil, leavingCaptures: false,
                                  move: FileMove(from: path, to: place, root: first.root, project: self, origin: first)) {
            case .success(let done):
                noteStatus("moved \(path) → \(place)" + done.summary)
                model.navigationNote = status
                return true
            case .failure(let refusal): why = refusal.why
            }
        }
        if inText, isThere(path) {
            let plans = ReferenceRewrite.planMove(oldPath: place, newPath: path, documents: model.documents, packages: packageFolders)
                .compactMap { $0.fileEdits(in: model.documents, at: $0.path) }
            _ = await model.applyProjectEdits(plans, actionName: first.actionName,
                                              move: FileMove(from: place, to: path, root: first.root, project: self, origin: first))
        }
        noteStatus("\(path) stays where it is: \(why ?? "it could not be moved")")
        model.navigationNote = status
        return false
    }
}
