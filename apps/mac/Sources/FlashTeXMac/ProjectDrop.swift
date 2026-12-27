import AppKit

// Files dropped from Finder on the project tree (SidebarTree.swift): copied
// into the folder they are dropped on. No file is replaced without asking, a
// copy that fails changes nothing, and ⌘Z in the tree takes it back.

enum ProjectDrop {
    struct Failure: LocalizedError {
        var why: String
        var errorDescription: String? { why }
    }

    /// Which files are at a place, with their sizes and times: whether
    /// something changed there, without reading it.
    struct State: Equatable {
        private struct Item: Equatable { var size: Int?, modified: Date? }
        private var items: [String: Item] = [:]

        /// Nil when nothing is there.
        init?(_ url: URL) {
            let fm = FileManager.default
            guard let own = try? fm.attributesOfItem(atPath: url.path) else { return nil }
            add("", own)
            guard own[.type] as? FileAttributeType == .typeDirectory, let inside = fm.enumerator(atPath: url.path) else { return }
            for case let path as String in inside where (path as NSString).lastPathComponent != ".DS_Store" { // (Finder's, for looking at it)
                add(path, inside.fileAttributes ?? [:])
            }
        }

        private mutating func add(_ path: String, _ found: [FileAttributeKey: Any]) {
            let folder = found[.type] as? FileAttributeType == .typeDirectory // (what is in it says whether it changed)
            items[path] = folder ? Item() : Item(size: found[.size] as? Int, modified: found[.modificationDate] as? Date)
        }
    }

    /// One copied file or folder. What undo takes away and what the copy
    /// replaced go to the Trash, so nothing is lost either way.
    struct Copied {
        let at: URL
        /// In the Trash: what is at `at` once this is undone, or redone.
        var other: URL?
        /// The file it was to replace, which changed first and was kept.
        let spared: String?
        /// `at` as this left it.
        private var state: State?

        init(at: URL, other: URL?, spared: String?) {
            (self.at, self.other, self.spared, state) = (at, other, spared, State(at))
        }

        /// Undoes the copy, or does it again. What changed since stays.
        mutating func swap(trash: (URL) throws -> URL) throws {
            if let now = State(at), now != state { throw Failure(why: "\(at.lastPathComponent) has changed since.") }
            let out = ProjectDrop.exists(at) ? try trash(at) : nil
            if let other {
                do { try FileManager.default.moveItem(at: other, to: at) } catch {
                    if let out { try? FileManager.default.moveItem(at: out, to: at) }
                    throw error
                }
            }
            other = out
            state = State(at)
        }
    }

    static func trash(_ url: URL) throws -> URL {
        var out: NSURL?
        try FileManager.default.trashItem(at: url, resultingItemURL: &out)
        guard let out else { throw Failure(why: "\(url.lastPathComponent) could not be moved to the Trash") }
        return out as URL
    }

    /// (A link whose file is gone is there too.)
    static func exists(_ url: URL) -> Bool { (try? FileManager.default.attributesOfItem(atPath: url.path)) != nil }

    /// The name in `folder` that `name` would replace: spelt as it is on disk,
    /// where capitals may differ ("Plot.pdf" is plot.pdf on most Macs).
    static func taken(_ name: String, in folder: URL) -> String? {
        guard exists(folder.appendingPathComponent(name)) else { return nil }
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        return names.first { $0 == name } ?? names.first { $0.caseInsensitiveCompare(name) == .orderedSame } ?? name
    }

    /// "plot-2.pdf" when plot.pdf is taken (no space: TeX reads the name).
    static func freeName(_ name: String, in folder: URL, besides used: Set<String>) -> String {
        func isFree(_ s: String) -> Bool { !used.contains(s.lowercased()) && !exists(folder.appendingPathComponent(s)) }
        if isFree(name) { return name }
        let ext = (name as NSString).pathExtension, stem = (name as NSString).deletingPathExtension
        return (2...).lazy.map { "\(stem)-\($0)" + (ext.isEmpty ? "" : "." + ext) }.first(where: isFree)!
    }

    /// Copies all of `sources` into `folder`, or none. `replacing`: the names
    /// the user said to replace, as those files were then; one that changed
    /// since, or that `mayReplace` keeps, and any other that is taken stays,
    /// and the copy gets a free name.
    static func copy(_ sources: [URL], into folder: URL, replacing: [String: State], mayReplace: @Sendable (URL) async -> Bool,
                     trash: @Sendable (URL) throws -> URL) async throws -> [Copied] {
        let fm = FileManager.default, target = folder.resolvingSymlinksInPath().path
        for source in sources {
            let path = source.resolvingSymlinksInPath().path
            if target == path || target.hasPrefix(path + "/") { throw Failure(why: "\(source.lastPathComponent) cannot be copied into itself") }
        }
        // Beside the project first: a copy that stops half-way leaves nothing in it.
        let staging = try fm.url(for: .itemReplacementDirectory, in: .userDomainMask, appropriateFor: folder, create: true)
        defer { try? fm.removeItem(at: staging) }
        for (n, source) in sources.enumerated() {
            try fm.copyItem(at: source.resolvingSymlinksInPath(), to: staging.appendingPathComponent(String(n)))
        }
        var done: [Copied] = [], used = Set<String>()
        do {
            for (n, source) in sources.enumerated() {
                var replaced = taken(source.lastPathComponent, in: folder).flatMap { replacing[$0] != nil && !used.contains($0.lowercased()) ? $0 : nil }
                var spared: String?
                if let name = replaced {
                    let at = folder.appendingPathComponent(name)
                    if await !mayReplace(at) || State(at) != replacing[name] { (replaced, spared) = (nil, name) }
                }
                let name = replaced ?? freeName(source.lastPathComponent, in: folder, besides: used)
                used.insert(name.lowercased())
                let at = folder.appendingPathComponent(name)
                let old = replaced == nil ? nil : try trash(at)
                do { try fm.moveItem(at: staging.appendingPathComponent(String(n)), to: at) } catch {
                    if let old { try? fm.moveItem(at: old, to: at) }
                    throw error
                }
                done.append(Copied(at: at, other: old, spared: spared))
            }
        } catch {
            for copy in done.reversed() {
                try? fm.removeItem(at: copy.at)
                if let old = copy.other { try? fm.moveItem(at: old, to: copy.at) }
            }
            throw error
        }
        return done
    }
}

private extension ShellModel {
    /// The documents open in any window that are the file `url`, or in that folder.
    func openDocuments(at url: URL) -> [(model: ShellModel, path: String, isEdited: Bool)] {
        func place(_ url: URL) -> String { url.standardizedFileURL.resolvingSymlinksInPath().path.lowercased() }
        let wanted = place(url), others = (windows?.entries.map(\.model) ?? []).filter { $0 !== self }
        return ([self] + others).flatMap { model in
            model.project.listing.compactMap { doc in
                guard let file = model.fileURL(of: doc).map(place), file == wanted || file.hasPrefix(wanted + "/") else { return nil }
                return (model, doc.path, doc.isDirty || model.isComposing(doc.path))
            }
        }
    }
}

extension ProjectScaffoldState {
    /// What to do about names that are taken in the folder.
    enum Taken { case keepBoth, replace, cancel }

    func dropFiles(_ urls: [URL], intoFolder folder: String) async {
        let model = model
        guard let root = model.project.projectRoot else { return }
        func say(_ s: String) { model.project.noteStatus(s); model.navigationNote = s }
        let target: URL
        switch ProjectDocuments.rootedFile(folder, under: root) {
        case .file(let url): target = url
        case .refused(let why): return say("Nothing was copied: \(why).")
        }
        let place = folder.isEmpty ? "the project folder" : folder
        // (Dragged from a Finder window of this very folder.)
        let urls = urls.filter { !Self.sameItem($0, target.appendingPathComponent($0.lastPathComponent)) }
        guard !urls.isEmpty else { return say("That is already in \(place).") }

        let taken = urls.compactMap { ProjectDrop.taken($0.lastPathComponent, in: target) }
        var replacing: [String: ProjectDrop.State] = [:]
        if !taken.isEmpty {
            let refusal = taken.compactMap { name in
                Self.isFolder(target.appendingPathComponent(name)) ? "\(name) is a folder"
                    : model.project.changeRefusal(for: folder.isEmpty ? name : folder + "/" + name)
                    ?? model.openDocuments(at: target.appendingPathComponent(name)).first(where: \.isEdited).map { "\($0.path) has unsaved edits in another window" }
            }.first
            switch askTaken(taken, in: place, refusal: refusal) {
            case .keepBoth: break
            case .replace: for name in taken { replacing[name] = ProjectDrop.State(target.appendingPathComponent(name)) }
            case .cancel: return say("Nothing was copied.")
            }
        }
        let what = urls.count == 1 ? urls[0].lastPathComponent : "\(urls.count) items"
        model.navigationNote = "Copying \(what)…"
        do {
            let done = try await ProjectDrop.copy(urls, into: target, replacing: replacing, mayReplace: { file in
                await MainActor.run { !model.openDocuments(at: file).contains(where: \.isEdited) } // typed in since
            }, trash: trash)
            let step = ProjectDropStep(done, root: root, model: model)
            (undoManager ?? model.windows?.entry(for: model)?.window?.undoManager).map { step.register(on: $0) }
            let spared = done.compactMap(\.spared)
            say("Copied \(done.count == 1 ? done[0].at.lastPathComponent : what) into \(place). "
                + (spared.isEmpty ? "" : "\(spared.joined(separator: ", ")) changed meanwhile, so \(spared.count == 1 ? "it was" : "they were") not replaced. ")
                + "⌘Z in the project tree takes it back.")
        } catch {
            say("Nothing was copied: \(error.localizedDescription)")
        }
    }

    private static func isFolder(_ url: URL) -> Bool { (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true }

    /// `refusal`: why one of them can't be replaced, which leaves Keep Both.
    private func askTaken(_ names: [String], in place: String, refusal: String?) -> Taken {
        if let confirmTaken { return confirmTaken(names, refusal) }
        let alert = NSAlert()
        let one = names.count == 1
        alert.messageText = one ? "\(names[0]) is already in \(place)" : "\(names.count) of these names are already in \(place)"
        alert.informativeText = (one ? "" : names.prefix(10).joined(separator: ", ") + (names.count > 10 ? ", …" : "") + "\n\n")
            + "Keep Both gives \(one ? "the copy" : "each copy") a number."
            + (refusal.map { " Replacing is not possible: \($0)." } ?? " Replace moves the old \(one ? "file" : "files") to the Trash.")
        alert.addButton(withTitle: "Keep Both")
        if refusal == nil {
            let replace = alert.addButton(withTitle: "Replace")
            replace.hasDestructiveAction = true
        }
        alert.addButton(withTitle: "Cancel")
        switch alert.runModal() {
        case .alertFirstButtonReturn: return .keepBoth
        case .alertSecondButtonReturn where refusal == nil: return .replace
        default: return .cancel
        }
    }
}

/// The undo step of one drop.
@MainActor
final class ProjectDropStep {
    private var copied: [ProjectDrop.Copied]
    private let root: URL
    private weak var model: ShellModel?
    private var replaying: Task<Void, Never>?
    /// Only its place in the undo list is being put right (`putBack`).
    private var isMoving = false

    init(_ copied: [ProjectDrop.Copied], root: URL, model: ShellModel) {
        (self.copied, self.root, self.model) = (copied, root, model)
    }

    func register(on undo: UndoManager, undoes: Bool = true) {
        undo.inOwnGroup {
            undo.registerUndo(withTarget: self) { [self, weak undo] _ in // (the manager does not keep its target)
                guard let undo else { return }
                register(on: undo, undoes: !undoes)
                if !isMoving { replay(undone: undoes, on: undo) }
            }
            undo.setActionName(copied.count == 1 ? "Copy of \(copied[0].at.lastPathComponent)" : "Copy of \(copied.count) Items")
        }
    }

    private func replay(undone: Bool, on undo: UndoManager) {
        let before = replaying
        replaying = Task { [weak undo] in
            await before?.value
            guard let model, model.project.projectRoot == root else { return }
            let what = copied.count == 1 ? copied[0].at.lastPathComponent : "\(copied.count) items"
            var why = refusal(model)
            if why == nil {
                let trash = model.scaffold.trash, now = copied
                let (after, error) = await Task.detached(priority: .userInitiated) { () -> ([ProjectDrop.Copied], String?) in
                    var after = now
                    for i in after.indices {
                        do { try after[i].swap(trash: trash) } catch {
                            for j in after.indices where j < i { try? after[j].swap(trash: trash) } // all or none
                            return (after, error.localizedDescription)
                        }
                    }
                    return (after, nil)
                }.value
                copied = after
                why = error
            }
            let line = why.map { "\(what) stayed as \(copied.count == 1 ? "it was" : "they were"): \($0)" }
                ?? (undone ? "Took back the copy of \(what)." : "Copied \(what) again.")
            model.project.noteStatus(line)
            model.navigationNote = line
            if why != nil, let undo { putBack(undone ? .undo : .redo, on: undo) }
        }
    }

    private enum Side { case undo, redo }

    /// The step could not be undone, or redone: it is the next to undo, or to
    /// redo, once more.
    private func putBack(_ side: Side, on undo: UndoManager) {
        undo.removeAllActions(withTarget: self)
        if side == .redo, undo.groupingLevel > 0 { return } // (another change is being registered: `undo()` would take it)
        register(on: undo)
        guard side == .redo else { return }
        isMoving = true
        undo.undo()
        isMoving = false
    }

    /// A document open in some window whose file would go.
    private func refusal(_ model: ShellModel) -> String? {
        for copy in copied {
            guard let open = model.openDocuments(at: copy.at).first else { continue }
            return open.model === model ? "\(open.path) is open. Close its tab first."
                : "\(open.path) is open in another window. Close it there first."
        }
        return nil
    }
}
