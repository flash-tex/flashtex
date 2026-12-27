import Foundation
import FlashTeXEditorCore
import FlashTeXProtocol

/// One move or rename of a file, as the undo steps hold it. Undo has to bring back the
/// file together with every line that names it, wherever ⌘Z is pressed:
///
/// - In a document whose lines were rewritten, the move is part of that text
///   step (`SourceEditorView.Coordinator.registerResetUndo`).
/// - Where no text changed (the tree's window, and the moved file unless it
///   names itself), the move is a step by itself (`register`).
///
/// A step says where the file belongs once it is undone or redone. One that
/// finds the file there already does nothing, so the documents' separate
/// stacks cannot pull it apart. When the move is undone in one file, the
/// others take their own step for it along (`ownStep`), so their next ⌘Z goes
/// on to what was changed before the move.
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
    /// The name changed, not only the folder.
    var isRename: Bool { (first.from as NSString).lastPathComponent != (first.to as NSString).lastPathComponent }
    var actionName: String {
        let name = (first.to as NSString).lastPathComponent
        return isRename ? "Rename to \(name)" : "Move of \(name)"
    }

    /// What a document's step for a move holds, readable on the stack.
    private struct TextStep { let move: FileMove, text: String }

    /// Marks the step just registered on `undo` as this move's, putting back `text`.
    func mark(_ undo: UndoManager, restoring text: String) {
        guard #available(macOS 15, *) else { return }
        undo.setActionUserInfoValue(TextStep(move: first, text: text), forKey: .init(rawValue: "flashtex.fileMove"))
    }

    /// `undo`'s next step back or forward, when it is this move's and puts
    /// back `text`. Nil when something was typed since, and on macOS 14, which
    /// cannot tell: the change is then a new step, and undoing that one moves
    /// the file again.
    func ownStep(on undo: UndoManager, restoring text: String) -> (() -> Void)? {
        guard #available(macOS 15, *), undo.groupingLevel == 0 else { return nil }
        func isOwn(_ step: Any?) -> Bool { (step as? TextStep).map { $0.move === first && $0.text.sameBytes(as: text) } ?? false }
        let key = UndoManager.UserInfoKey(rawValue: "flashtex.fileMove")
        if undo.canUndo, isOwn(undo.undoActionUserInfoValue(forKey: key)) { return { undo.undo() } }
        if undo.canRedo, isOwn(undo.redoActionUserInfoValue(forKey: key)) { return { undo.redo() } }
        return nil
    }

    /// A step of its own on `undo`.
    func register(on undo: UndoManager, undoes: Bool = true) {
        undo.inOwnGroup {
            undo.registerUndo(withTarget: self) { [self, weak undo] _ in // (the manager does not keep its target)
                guard let undo else { return }
                register(on: undo, undoes: !undoes)
                replay(undone: undoes, on: undo)
            }
            undo.setActionName(actionName)
        }
        if !stacks.contains(where: { $0.undo === undo }) { stacks.append(.init(undo: undo)) }
    }

    /// The step was undone or redone; `undo` is the stack when the step was
    /// the move's own, `document` the ID of the one whose text went back with it.
    func replay(undone: Bool, on undo: UndoManager? = nil, document: String? = nil) {
        let place = undone ? from : to, other = undone ? to : from
        let first = first, before = first.replaying
        for stack in first.stacks where stack.undo !== undo { stack.undo?.removeAllActions(withTarget: first) }
        first.stacks.removeAll { $0.undo !== undo }
        first.replayed = true
        first.wanted = place
        first.replaying = Task { [weak project] in
            await before?.value
            guard first.wanted == place, let project, project.projectRoot == first.root else { return }
            if await !project.bringBack(other, to: place, after: first, document: document), let undo, undone {
                undo.removeAllActions(withTarget: first) // its redo
                first.register(on: undo)
            }
        }
    }
}

extension UndoManager {
    /// Registers what `body` does as one step, whatever else the event does.
    func inOwnGroup(_ body: () -> Void) {
        let ownGroup = groupingLevel == 0 && !isUndoing && !isRedoing, byEvent = groupsByEvent
        if ownGroup { groupsByEvent = false; beginUndoGrouping() }
        defer { if ownGroup { endUndoGrouping(); groupsByEvent = byEvent } }
        body()
    }
}

extension FileMove: Equatable {
    nonisolated static func == (a: FileMove, b: FileMove) -> Bool { a === b }
}

extension ProjectDocuments {
    /// Puts the moved file's own steps on its document's stack and the
    /// window's (⌘Z while the tree has the keyboard). `edited`: the documents
    /// that have a step for it with their text already.
    func offerUndo(of move: FileMove, edited: [String]) {
        if !edited.contains(move.to) { model.registerMove(move, in: move.to) }
        (model.scaffold.undoManager ?? model.windows?.entry(for: model)?.window?.undoManager).map { move.register(on: $0) }
    }

    /// Moves `path` to `place` because the move `first` was undone or redone.
    /// `document` (its ID) names `place` again already; when the file cannot
    /// follow, it goes back to naming `path`, so that it is not left with
    /// a name that has no file. Returns whether the file is at `place`.
    func bringBack(_ path: String, to place: String, after first: FileMove, document: String?) async -> Bool {
        func isThere(_ p: String) -> Bool {
            if case .file(let url) = Self.rootedFile(p, under: first.root) { return FileManager.default.fileExists(atPath: url.path) }
            return false
        }
        if isThere(place), !isThere(path) { return true }
        // What autosave was about to write; a file with unsaved edits does not move.
        if isDirty(path), EditorPreferences.shared.autosave { _ = saveDocumentNow(path) }
        unreadableCaptures = false
        var why = changeRefusal(for: path, unsavedIsFine: differsOnlyInItsName(path, renamedTo: place))
        if why == nil {
            switch await relocate(path, to: place, reviewed: nil, leavingCaptures: false,
                                  move: FileMove(from: path, to: place, root: first.root, project: self, origin: first)) {
            case .success(let done):
                noteStatus((first.isRename ? "renamed \(path) to \(place)" : "moved \(path) → \(place)") + (done.updated.isEmpty ? "" : done.summary))
                model.navigationNote = status
                return true
            case .failure(let refusal): why = refusal.why
            }
        }
        if let open = model.documents.first(where: { document != nil && model.openDocumentID($0.path) == document }), isThere(path) {
            // The file's own name for itself is planned as if it had gone back.
            let there = [RuntimeV1.Document(path: open.path == path ? place : open.path, text: open.text)]
            var packages = packageFolders
            packages.isFile = { [isFile = packages.isFile] in $0 == place || isFile($0) }
            let plans = ReferenceRewrite.planMove(oldPath: place, newPath: path, documents: there, packages: packages)
                .compactMap { $0.fileEdits(in: there, at: open.path) }
            _ = await model.applyProjectEdits(plans, actionName: first.actionName,
                                              move: FileMove(from: place, to: path, root: first.root, project: self, origin: first))
        }
        noteStatus("\(path) \(first.isRename ? "keeps its name" : "stays where it is"): \(why ?? "it could not be moved")")
        model.navigationNote = status
        return false
    }

    /// The unsaved change in `path` is only the name it gives itself
    /// (`\ProvidesPackage`), which the rename to `place` puts right.
    private func differsOnlyInItsName(_ path: String, renamedTo place: String) -> Bool {
        guard PackageTemplate.kind(of: path) != nil, let root = projectRoot, case .file(let url) = Self.rootedFile(path, under: root),
              let open = model.documents.first(where: { $0.path == path }),
              let data = try? Data(contentsOf: url), let saved = String(exactUTF8: data) else { return false }
        func renamed(_ text: String) -> String {
            let document = [RuntimeV1.Document(path: path, text: text)]
            return ReferenceRewrite.planMove(oldPath: path, newPath: place, documents: document).first?
                .fileEdits(in: document, at: path)?.applied() ?? text
        }
        return renamed(open.text).sameBytes(as: renamed(saved))
    }
}
