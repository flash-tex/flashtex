import Foundation
import FlashTeXEditorCore
import FlashTeXProtocol

/// Moving a project file to another folder — by drag-and-drop in the project
/// tree (SidebarTree.swift → WorkspaceSidebar.swift) or through the "Move
/// to…" sheet (ProjectScaffoldViews.swift) — with every literal file
/// reference that pointed at it rewritten to the new rooted path.
///
/// Rename… (ProjectScaffold.swift) is the template: the same rooted-path
/// checks, the same refusals (entry document, unsaved edits, an existing
/// destination, a referencing document with unsaved edits), the same
/// `FileManager.moveItem` route (there is no helper request for renames or
/// moves; the durable ledger follows through `retarget`), and the same
/// edits in open documents (by `applyProjectEdits`, Replace in Project's
/// route). ⌘Z takes a move back whole (ProjectMoveUndo.swift). What is new: the reference scan covers the
/// file-taking commands (`FileReferences.commands`), so figures,
/// bibliographies, packages and classes move too, and documents on disk that
/// are in the include closure, or are the project's packages, but not open are rewritten on disk: named before the move, kept in Version
/// History before and after. A move that cannot finish puts
/// back everything it changed.

// MARK: - file references (pure)

/// A bounded lexical scan of the commands that take a project file, with
/// the UTF-8 byte span of each argument. Shares `ProjectIncludes.scan`'s
/// rules — `%` comments, `\verb` and verbatim environments are skipped, a
/// command name is the maximal run of ASCII letters — and adds an optional
/// `[…]` argument that may span lines (`\includegraphics[width=…,\n…]`)
/// and the comma-separated lists of `\bibliography{a,b}` and
/// `\usepackage{a,b}` (one reference per item, comments between them skipped).
enum FileReferences {
    static let commands: Set<String> = ["input", "include", "includegraphics", "bibliography", "addbibresource", "lstinputlisting"]
    /// The commands that load a package or a class: they name it without its
    /// extension, which can be no other.
    static let packageCommands = ["usepackage": "sty", "RequirePackage": "sty", "RequirePackageWithOptions": "sty",
                                  "documentclass": "cls", "LoadClass": "cls", "LoadClassWithOptions": "cls"]
    /// The commands with which a package or class file gives its own name.
    static let nameCommands = ["ProvidesPackage": "sty", "ProvidesExplPackage": "sty", "ProvidesClass": "cls", "ProvidesExplClass": "cls"]
    private static let listCommands: Set<String> = ["bibliography", "usepackage", "RequirePackage", "RequirePackageWithOptions"]

    struct Reference: Equatable {
        var command: String
        /// The argument as written, whitespace-trimmed.
        var argument: String
        /// Span of `argument` itself (zero-based, end-exclusive UTF-8 bytes).
        var argumentStartByte: Int
        var argumentEndByte: Int
        /// False when the argument contains `\` or `#` and would need expansion.
        var literal: Bool
    }

    /// An optional argument longer than this is not one (an unclosed `[`).
    static let maxOptionalArgumentBytes = 1024

    static func scan(_ text: String, limit: Int = .max) -> [Reference] {
        var scanner = Scanner(bytes: Array(text.utf8), limit: max(0, limit))
        scanner.run()
        return scanner.out
    }

    /// What `argument` becomes when the file at rooted `oldPath` now lives at
    /// rooted `newPath`, or nil when it does not resolve to that file.
    /// Resolution is TeX's: against the project root, `./` allowed, the
    /// extension optional (`\input{sections/a}` → `sections/a.tex`,
    /// `\includegraphics{fig/plot}` → `fig/plot.pdf`). A spelling without the
    /// extension stays without it; a `./` prefix is kept.
    static func rewrite(argument: String, oldPath: String, newPath: String) -> String? {
        guard let normalized = try? ProjectIncludes.normalize(argument) else { return nil }
        let prefix = argument.hasPrefix("./") ? "./" : ""
        if normalized == oldPath { return prefix + newPath }
        let ext = (oldPath as NSString).pathExtension
        if !ext.isEmpty, normalized + "." + ext == oldPath {
            let newExt = (newPath as NSString).pathExtension
            return prefix + (newExt == ext ? String(newPath.dropLast(ext.count + 1)) : newPath)
        }
        if normalized.hasPrefix(oldPath + "/") { return prefix + newPath + normalized.dropFirst(oldPath.count) }
        return nil
    }

    /// Where a package or class is looked for by its name alone: the project
    /// root, then flashtex.toml's `texinputs` folders inside it.
    struct PackageFolders {
        var folders: [String] = []
        var isFile: (String) -> Bool = { _ in false }

        /// The project's file that `name` (with its extension) loads.
        func path(of name: String) -> String? {
            ([""] + folders.map { $0 + "/" }).map { $0 + name }.first(where: isFile)
        }
    }

    /// What the name a package or class gives itself becomes with its file:
    /// only a name that is exactly the file's. Nil when it stays the same.
    static func rename(command: String, argument: String, oldPath: String, newPath: String) -> String? {
        guard let ext = nameCommands[command], (oldPath as NSString).pathExtension == ext, (newPath as NSString).pathExtension == ext else { return nil }
        let new: String
        switch argument {
        case PackageTemplate.name(of: oldPath): new = PackageTemplate.name(of: newPath)
        case String(oldPath.dropLast(ext.count + 1)): new = String(newPath.dropLast(ext.count + 1))
        default: return nil
        }
        return new == argument ? nil : new
    }

    /// `rewrite` for `\command{argument}`. A package or class line counts only
    /// when it loads this very file, not one TeX has of the same name; and
    /// `\input{refs}` is refs.tex, never refs.sty.
    static func rewrite(command: String, argument: String, oldPath: String, newPath: String, packages: PackageFolders) -> String? {
        guard let ext = packageCommands[command] else {
            if PackageTemplate.kind(of: oldPath) != nil, (argument as NSString).pathExtension != (oldPath as NSString).pathExtension { return nil }
            return rewrite(argument: argument, oldPath: oldPath, newPath: newPath)
        }
        guard (oldPath as NSString).pathExtension == ext, (newPath as NSString).pathExtension == ext,
              let name = (try? ProjectIncludes.normalize(argument)).map({ $0 + "." + ext }) else { return nil }
        if name == oldPath { return rewrite(argument: argument, oldPath: oldPath, newPath: newPath) }
        guard !argument.hasPrefix("./"), packages.path(of: name) == oldPath else { return nil }
        // Found in a `texinputs` folder: by its name alone again, while it is in one.
        let folder = packages.folders.first { newPath.hasPrefix($0 + "/") }
        return String((folder.map { String(newPath.dropFirst($0.count + 1)) } ?? newPath).dropLast(ext.count + 1))
    }

    private static let verbatimEnvironments: Set<String> = ["verbatim", "verbatim*", "comment", "lstlisting", "minted", "Verbatim"]

    private struct Scanner {
        let bytes: [UInt8]
        let limit: Int
        var pos = 0
        var out: [Reference] = []

        init(bytes: [UInt8], limit: Int) { self.bytes = bytes; self.limit = limit }

        mutating func run() {
            while pos < bytes.count, out.count < limit {
                switch bytes[pos] {
                case UInt8(ascii: "%"): skipLine()
                case UInt8(ascii: "\\"): command()
                default: pos += 1
                }
            }
        }

        private func isAlpha(_ b: UInt8) -> Bool { (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A) }
        private func isSpace(_ b: UInt8) -> Bool { b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D || b == 0x0C }

        private func charLen(at i: Int) -> Int {
            let b = bytes[i]
            if b < 0x80 { return 1 }
            if b & 0xE0 == 0xC0 { return 2 }
            if b & 0xF0 == 0xE0 { return 3 }
            if b & 0xF8 == 0xF0 { return 4 }
            return 1
        }

        private func slice(_ start: Int, _ end: Int) -> String { String(decoding: bytes[start..<end], as: UTF8.self) }

        private mutating func skipLine() {
            while pos < bytes.count, bytes[pos] != UInt8(ascii: "\n") { pos += 1 }
        }

        private mutating func skipWhitespace() {
            while pos < bytes.count, isSpace(bytes[pos]) { pos += 1 }
        }

        private mutating func command() {
            let start = pos
            pos += 1
            let nameStart = pos
            while pos < bytes.count, isAlpha(bytes[pos]) { pos += 1 }
            if pos == nameStart {
                if pos < bytes.count { pos += charLen(at: pos) } // control symbol
                return
            }
            let name = slice(nameStart, pos)
            switch name {
            case "verb": skipVerb()
            case "begin": maybeSkipVerbatimEnvironment()
            default: if FileReferences.commands.contains(name) || FileReferences.packageCommands[name] != nil || FileReferences.nameCommands[name] != nil { reference(name, start: start) }
            }
        }

        private mutating func skipVerb() {
            if pos < bytes.count, bytes[pos] == UInt8(ascii: "*") { pos += 1 }
            guard pos < bytes.count else { return }
            let delimLen = charLen(at: pos)
            let delim = Array(bytes[pos..<min(pos + delimLen, bytes.count)])
            pos += delimLen
            if let off = find(delim, from: pos) { pos = off + delimLen } else { pos = bytes.count }
        }

        private mutating func maybeSkipVerbatimEnvironment() {
            let save = pos
            skipWhitespace()
            guard let inner = bracedSpan() else { pos = save; return }
            let env = slice(inner.start, inner.end).trimmingCharacters(in: .whitespacesAndNewlines)
            guard verbatimEnvironments.contains(env) else { pos = save; return }
            let marker = Array("\\end{\(env)}".utf8)
            if let off = find(marker, from: pos) { pos = off + marker.count } else { pos = bytes.count }
        }

        private func find(_ needle: [UInt8], from: Int) -> Int? {
            guard !needle.isEmpty, needle.count <= bytes.count - from else { return nil }
            var i = from
            while i + needle.count <= bytes.count {
                if bytes[i] == needle[0], Array(bytes[i..<i + needle.count]) == needle { return i }
                i += 1
            }
            return nil
        }

        private mutating func bracedSpan() -> (start: Int, end: Int)? {
            guard pos < bytes.count, bytes[pos] == UInt8(ascii: "{") else { return nil }
            let innerStart = pos + 1
            var depth = 0
            var i = pos
            while i < bytes.count {
                switch bytes[i] {
                case UInt8(ascii: "\\"):
                    i += 1
                    if i < bytes.count { i += charLen(at: i) }
                    continue
                case UInt8(ascii: "{"): depth += 1
                case UInt8(ascii: "}"):
                    depth -= 1
                    if depth == 0 { pos = i + 1; return (innerStart, i) }
                default: break
                }
                i += 1
            }
            pos = bytes.count
            return nil
        }

        /// `[…]` may span lines (graphics keys); an unclosed or overlong one is
        /// left alone so the scan never eats the rest of the document.
        private mutating func skipOptionalArgument() {
            guard pos < bytes.count, bytes[pos] == UInt8(ascii: "[") else { return }
            var i = pos
            let end = min(bytes.count, pos + FileReferences.maxOptionalArgumentBytes)
            var depth = 0 // `[a={x]}]`
            while i < end, depth > 0 || bytes[i] != UInt8(ascii: "]") {
                if bytes[i] == UInt8(ascii: "{") { depth += 1 } else if bytes[i] == UInt8(ascii: "}") { depth -= 1 }
                i += 1
            }
            if i < end { pos = i + 1 }
        }

        private mutating func reference(_ command: String, start: Int) {
            let afterName = pos
            if pos < bytes.count, bytes[pos] == UInt8(ascii: "*") { pos += 1 }
            skipWhitespace()
            skipOptionalArgument()
            skipWhitespace()
            if let inner = bracedSpan() {
                if FileReferences.listCommands.contains(command) {
                    list(command, inner.start, inner.end)
                } else {
                    push(command, argStart: inner.start, argEnd: inner.end)
                }
                return
            }
            if command == "input" { // bare `\input name` (TeX primitive form)
                let nameStart = pos
                while pos < bytes.count {
                    let b = bytes[pos]
                    if isSpace(b) || b == UInt8(ascii: "\\") || b == UInt8(ascii: "%") || b == UInt8(ascii: "{") || b == UInt8(ascii: "}") { break }
                    pos += charLen(at: pos)
                }
                if pos > nameStart { push(command, argStart: nameStart, argEnd: pos); return }
            }
            pos = afterName
        }

        private mutating func list(_ command: String, _ start: Int, _ end: Int) {
            var i = start, itemStart = start
            while i < end {
                switch bytes[i] {
                case UInt8(ascii: ","):
                    push(command, argStart: itemStart, argEnd: i)
                    itemStart = i + 1
                case UInt8(ascii: "%"): // to the end of its line; the item is before it, or after
                    push(command, argStart: itemStart, argEnd: i)
                    while i < end, bytes[i] != UInt8(ascii: "\n") { i += 1 }
                    itemStart = i
                default: break
                }
                i += 1
            }
            if itemStart < end { push(command, argStart: itemStart, argEnd: end) }
        }

        private mutating func push(_ command: String, argStart: Int, argEnd: Int) {
            var a = argStart, b = argEnd
            while a < b, isSpace(bytes[a]) { a += 1 }
            while b > a, isSpace(bytes[b - 1]) { b -= 1 }
            guard a < b, out.count < limit else { return }
            let argument = slice(a, b)
            out.append(Reference(command: command, argument: argument, argumentStartByte: a, argumentEndByte: b,
                                 literal: !argument.contains("\\") && !argument.contains("#")))
        }
    }
}

// MARK: - move: reference rewrite plan

extension ReferenceRewrite {
    /// Edits for moving the file at rooted `oldPath` to rooted `newPath`:
    /// one grouped replacement per document, covering every literal
    /// reference (every command of `FileReferences`) that resolves to the moved file.
    static func planMove(oldPath: String, newPath: String, documents: [RuntimeV1.Document],
                         packages: FileReferences.PackageFolders = .init()) -> [DocumentEdit] {
        var out: [DocumentEdit] = []
        for doc in documents {
            let hits: [(start: Int, end: Int, text: String)] = FileReferences.scan(doc.text).compactMap { ref in
                guard ref.literal else { return nil }
                let new = FileReferences.nameCommands[ref.command] == nil
                    ? FileReferences.rewrite(command: ref.command, argument: ref.argument, oldPath: oldPath, newPath: newPath, packages: packages)
                    : doc.path == oldPath ? FileReferences.rename(command: ref.command, argument: ref.argument, oldPath: oldPath, newPath: newPath) : nil
                guard let text = new else { return nil }
                return (ref.argumentStartByte, ref.argumentEndByte, text)
            }
            guard let first = hits.first, let last = hits.last else { continue }
            let bytes = Array(doc.text.utf8)
            let lo = first.start, hi = last.end
            var text = ""
            var cursor = lo
            for hit in hits {
                text += String(decoding: bytes[cursor..<hit.start], as: UTF8.self)
                text += hit.text
                cursor = hit.end
            }
            text += String(decoding: bytes[cursor..<hi], as: UTF8.self)
            guard let r = doc.text.rangeOfUTF8(start: lo, end: hi) else { continue }
            out.append(DocumentEdit(path: doc.path, byteRange: lo..<hi, nsRange: NSRange(r, in: doc.text),
                                    before: String(doc.text[r]), text: text, count: hits.count))
        }
        return out
    }
}

// MARK: - move target (pure)

/// Where a move lands and why it may not: the destination is `folder` (a
/// rooted folder path; empty = the project root) plus the file's own name.
enum MoveTarget {
    enum Failure: Error, Equatable {
        case invalid(String)
        case ontoSelf
        case intoDescendant
        case sameFolder
        case isEntry

        var text: String {
            switch self {
            case .invalid(let why): why
            case .ontoSelf: "cannot move a file into itself"
            case .intoDescendant: "cannot move a file into a folder under it"
            case .sameFolder: "it is already in that folder"
            case .isEntry: "\(ProjectTemplate.entryPath) is the entry document's name"
            }
        }
    }

    /// The rooted path `path` has after moving into `rawFolder`.
    static func resolve(path: String, intoFolder rawFolder: String) -> Result<String, Failure> {
        let trimmed = rawFolder.trimmingCharacters(in: .whitespacesAndNewlines)
        let folder: String
        if trimmed.isEmpty || trimmed == "." || trimmed == "./" {
            folder = ""
        } else {
            do { folder = try ProjectIncludes.normalize(trimmed) } catch { return .failure(.invalid("\(error)")) }
        }
        if folder == path { return .failure(.ontoSelf) }
        if folder.hasPrefix(path + "/") { return .failure(.intoDescendant) }
        if folder == Self.folder(of: path) { return .failure(.sameFolder) }
        let name = path.split(separator: "/").last.map(String.init) ?? path
        let newPath = folder.isEmpty ? name : folder + "/" + name
        if newPath == ProjectTemplate.entryPath { return .failure(.isEntry) }
        return .success(newPath)
    }

    /// The rooted folder `path` lives in ("" at the root).
    static func folder(of path: String) -> String {
        path.split(separator: "/").dropLast().joined(separator: "/")
    }
}

/// How the project tree's rows map to drag sources and drop targets. In the
/// flat list (WorkspaceSidebar.swift) there are no folder rows, so a
/// file row stands in for the folder it lives in — dropping on
/// `chapters/b.tex` moves into `chapters/`; dropping on the tree's empty
/// space moves to the project root.
enum ProjectTreeMove {
    /// The file a row stands for: open members by path, closed includes by
    /// their resolved path; nil for missing-file, caption and outline rows.
    static func path(forRowID id: String) -> String? {
        if id.hasPrefix("missing:") || id.hasPrefix("outline:") || id.hasPrefix(ProjectFileTree.folderPrefix)
            || id.hasPrefix("packages:") || id.hasPrefix("bib:") || id.hasPrefix(ProjectFolderFiles.idPrefix) { return nil }
        if id.hasPrefix("closed:") { return String(id.dropFirst("closed:".count)) }
        return id
    }

    /// The folder a drop on row `id` lands in (nil id: the background, i.e.
    /// the root); nil when the row is not a target.
    static func dropFolder(rowID: String?) -> String? {
        guard let rowID else { return "" }
        // Tree mode's folder rows (ProjectFileTree.swift) are their folder.
        if rowID.hasPrefix(ProjectFileTree.folderPrefix) { return String(rowID.dropFirst(ProjectFileTree.folderPrefix.count)) }
        guard let path = path(forRowID: rowID) else { return nil }
        return MoveTarget.folder(of: path)
    }
}

// MARK: - model operation

extension ProjectDocuments {
    /// The files that refer to a file, so change when it moves or is renamed.
    struct MoveReferences: Equatable {
        /// Open documents (an undoable edit each).
        var open: [String] = []
        /// Files that are not open (rewritten on disk).
        var closed: [String] = []
        /// "path (why)" of files that are not open and keep the old name:
        /// Version History could not keep an exact copy of them.
        var skipped: [String] = []
        var isEmpty: Bool { open.isEmpty && closed.isEmpty && skipped.isEmpty }

        func without(_ path: String) -> MoveReferences {
            .init(open: open.filter { $0 != path }, closed: closed.filter { $0 != path }, skipped: skipped)
        }

        /// The end of the sheets' "Moves the file to …".
        @MainActor var sentence: String { sentence(undoneTogether: false) }

        /// `undoneTogether`: a move, which ⌘Z takes back whole (`FileMove`);
        /// after a rename it takes back a document's own edit only.
        @MainActor func sentence(undoneTogether: Bool) -> String {
            guard !isEmpty else { return undoneTogether ? "; no other file refers to it. ⌘Z moves it back." : "; no other file refers to it." }
            var parts: [String] = []
            if !open.isEmpty { parts.append(open.joined(separator: ", ") + (undoneTogether ? "" : " (open; ⌘Z undoes the edit there)")) }
            if !closed.isEmpty, undoneTogether {
                parts.append("\(closed.joined(separator: ", ")) (not open; changed on disk)")
            } else if !closed.isEmpty {
                let earlier = VersionHistoryRecorder.shared.enabled ? "with the earlier text kept in Version History" : "which ⌘Z does not undo"
                parts.append("\(closed.joined(separator: ", ")) (not open; changed on disk, \(earlier))")
            }
            return (parts.isEmpty ? "" : " and updates the references to it in " + parts.joined(separator: " and ")) + "."
                + (undoneTogether ? " ⌘Z takes all of it back." : "")
                + (skipped.isEmpty ? "" : " Not updated: \(skipped.joined(separator: ", ")). Change the name there yourself.")
        }
    }

    /// The files that name `path`. With `changing`, the file itself is one
    /// when the name it gives itself (`\ProvidesPackage`) would change too.
    func references(to path: String, changing: PathChange? = nil) -> MoveReferences {
        let packages = packageFolders
        let newPath = changing?.example(for: path) ?? path
        func naming(_ documents: [RuntimeV1.Document]) -> [String] {
            ReferenceRewrite.planMove(oldPath: path, newPath: newPath, documents: documents, packages: packages).map(\.path)
        }
        let closed = closedDocuments(naming: path, packages: packages)
        return .init(open: naming(model.documents), closed: naming(closed.documents), skipped: closed.skipped)
    }

    /// What the sheet is about to change, before the new path is known.
    enum PathChange {
        case name, folder

        func example(for path: String) -> String {
            let file = path as NSString
            return self == .folder ? "\u{0}/" + file.lastPathComponent : "\u{0}." + file.pathExtension
        }
    }

    /// What a move or a rename did to the references: results, not the plan.
    struct Relocated: Equatable {
        /// The files whose references were updated.
        var updated = MoveReferences()
        /// References updated in them.
        var count = 0
        /// "path (why)" for every file that still has the old name in it.
        var failed: [String] = []
        /// The folders of captures that could not be read and did not go along.
        var capturesLeft: [String] = []
        /// A move: ⌘Z takes back the file with them (`FileMove`).
        var undoneTogether = false

        /// The end of the status line, for Move and Rename.
        var summary: String {
            var line = ""
            if count > 0 {
                line += "; \(count) reference\(count == 1 ? "" : "s") updated"
                if !updated.open.isEmpty { line += " in \(updated.open.joined(separator: ", "))" + (undoneTogether ? "" : " (⌘Z reverts the edit in each document; the file itself stays moved)") }
                if !updated.closed.isEmpty { line += (updated.open.isEmpty ? " " : "; ") + "on disk in \(updated.closed.joined(separator: ", "))" }
            } else if failed.isEmpty {
                line += "; no references to update"
            }
            if !failed.isEmpty { line += "; NOT updated, still the old name: \(failed.joined(separator: ", "))" }
            if !capturesLeft.isEmpty { line += "; captures that could not be read stay in \(capturesLeft.joined(separator: ", "))" }
            return line
        }
    }

    enum MoveOutcome: Equatable {
        /// `open`: documents whose buffers got an undoable edit;
        /// `onDisk`: closed closure documents rewritten in place.
        case moved(from: String, to: String, references: Int, open: [String], onDisk: [String])
        case refused(String)
    }

    /// Move (drag-and-drop / Move to…): relocates the file into `folder`
    /// (rooted; empty = root), rewrites closed documents of the include closure
    /// that reference it on disk, retargets the open member if it is one, and
    /// makes one undoable reference edit per open document that references
    /// it. The steps that can fail (the disk) come first, and a failure puts
    /// back what they changed. `reviewed`: the files the user was shown;
    /// refused when others would change. Refused
    /// on the rename rules (entry, unsaved edits, existing destination, a
    /// referencing buffer with unsaved edits, an edit still pending), onto
    /// itself, into a folder under it, or into the folder it is already in.
    func moveDocument(_ path: String, intoFolder folder: String, reviewed: MoveReferences? = nil, leavingCaptures: Bool = false) async -> MoveOutcome {
        unreadableCaptures = false
        if let why = changeRefusal(for: path) { return noteMove(.refused("cannot move \(path): \(why)")) }
        let newPath: String
        switch MoveTarget.resolve(path: path, intoFolder: folder) {
        case .success(let p): newPath = p
        case .failure(let f): return noteMove(.refused("cannot move \(path): \(f.text)"))
        }
        let move = projectRoot.map { FileMove(from: path, to: newPath, root: $0, project: self) }
        switch await relocate(path, to: newPath, reviewed: reviewed, leavingCaptures: leavingCaptures, move: move) {
        case .success(let r):
            if let move { offerUndo(of: move) }
            return noteMove(.moved(from: path, to: newPath, references: r.count, open: r.updated.open, onDisk: r.updated.closed), r)
        case .failure(let refusal): return noteMove(.refused("cannot move \(path): \(refusal.why)"))
        }
    }

    /// What Rename and Move both do once the new path is known: the file and
    /// every reference to it change, or nothing does. All of it is planned
    /// and checked first; then the disk, which can fail and is put back; then
    /// the buffers, which cannot. `move`: the documents' edits are undone
    /// together with it; a move being undone does not mind their unsaved edits.
    func relocate(_ path: String, to newPath: String, reviewed: MoveReferences?, leavingCaptures: Bool, move: FileMove? = nil) async -> Result<Relocated, Refusal> {
        func refuse(_ why: String) -> Result<Relocated, Refusal> { .failure(Refusal(why: why)) }
        if isOpen(newPath) { return refuse("\(newPath) is open") }
        // A capture waiting for the file goes with it, or neither moves (#3208).
        let ledgers: (moves: [ShellModel.LedgerMove], left: [URL])
        do { ledgers = try await model.ledgerMoves(ofMember: path, to: newPath, leavingUnreadable: leavingCaptures) } catch {
            unreadableCaptures = (error as? Refusal)?.unreadableCaptures ?? false
            return refuse((error as? Refusal)?.why ?? error.localizedDescription)
        }
        guard let root = projectRoot else { return refuse("no project root") }
        let from: URL, to: URL
        switch (Self.rootedFile(path, under: root), newFileURL(newPath)) {
        case (.file(let f), .success(let t)): from = f; to = t
        case (.refused(let why), _): return refuse(why)
        case (_, .failure(let r)): return refuse(r.why)
        }
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: from.path, isDirectory: &isDirectory) else { return refuse("no such file under the project root") }
        if isDirectory.boolValue { return refuse("it is a folder") }
        if FileManager.default.fileExists(atPath: to.path) { return refuse("\(newPath) already exists") }
        // Closed documents are read before the move: the moved file may be one of them.
        let packages = packageFolders
        let (closed, skipped) = closedDocuments(naming: path, packages: packages)
        let edits = ReferenceRewrite.planMove(oldPath: path, newPath: newPath, documents: model.documents, packages: packages)
        let diskEdits = ReferenceRewrite.planMove(oldPath: path, newPath: newPath, documents: closed, packages: packages)
        if move?.isReplay != true, let dirty = edits.first(where: { $0.path != entryPath && isDirty($0.path) }) ?? edits.first(where: { $0.path == entryPath && isDirty($0.path) }) {
            return refuse("\(dirty.path) references it and has unsaved edits; save it first")
        }
        if let locked = edits.first(where: { readOnlyNote(for: $0.path) != nil }) { return refuse("\(locked.path) references it and is read-only") }
        if !edits.isEmpty, !model.liveShare.canEdit { return refuse("a Live Share viewer cannot edit \(edits[0].path), which references it") }
        if model.pendingEdit != nil { return refuse("an edit is still pending in the editor") }
        for edit in edits {
            if let why = model.refusalToEdit(edit.path) { return refuse("\(edit.path) references it: \(why)") }
        }
        let files = MoveReferences(open: edits.map(\.path), closed: diskEdits.map(\.path), skipped: skipped)
        if PackageTemplate.kind(of: path) != nil, PackageTemplate.kind(of: newPath) != PackageTemplate.kind(of: path) {
            let users = references(to: path)
            if users != files { return refuse("it is loaded as a package or class by \((users.open + users.closed).joined(separator: ", ")), which needs the .\((path as NSString).pathExtension) extension") }
        }
        // (the file itself aside: whether its own name for itself changes depends on the new path)
        if let reviewed, reviewed.without(path) != files.without(path) { return refuse("the files that refer to it have changed; check the list, then try again") }
        // A file that names itself is at its new path by the time its buffer is edited.
        let openPlans = edits.compactMap { $0.fileEdits(in: model.documents, at: $0.path == path ? newPath : $0.path) }
        let diskPlans = diskEdits.compactMap { $0.fileEdits(in: closed, at: $0.path == path ? newPath : $0.path) }
        guard openPlans.count == edits.count, diskPlans.count == diskEdits.count else { return refuse("the references to it could not be worked out") }

        let putBack: () -> Void
        do { putBack = try model.carryLedgers(ledgers.moves) } catch {
            return refuse("a capture is waiting for it and could not be moved with it (\(error.localizedDescription))")
        }
        moving(path)
        if let why = relocateOnDisk(from: from, to: to, rewriting: diskPlans, under: root) {
            moveEnded(path, moved: false)
            putBack()
            return refuse(why)
        }
        // The open member follows its file (same text, same baseline, same document ID).
        if let i = model.documents.firstIndex(where: { $0.path == path }) {
            model.documents[i].path = newPath
            if model.activePath == path { model.activePath = newPath }
            retarget(path, to: newPath)
        }
        // The buffers hold what is on disk (checked above): kept as versions before the edit.
        for plan in openPlans {
            if case .file(let url) = Self.rootedFile(plan.path, under: root) { model.noteVersion(url: url, text: plan.text) }
        }
        let outcome = await model.applyProjectEdits(openPlans, actionName: move?.actionName ?? "Update References", move: move)
        moveEnded(path, moved: true)
        if PackageTemplate.kind(of: path) != nil || PackageTemplate.kind(of: newPath) != nil { model.manifest.refreshInBackground() } // the tree's list of packages
        // The edit's own compile may have looked for the new name in the
        // engine's copy of the project before the file was there.
        if model.autoCompile { model.implicitFilesChanged() }
        let landed = zip(openPlans, edits).filter { outcome.changed.contains($0.0.path) }
        return .success(.init(updated: .init(open: landed.map(\.0.path), closed: diskPlans.map(\.path)),
                              count: (landed.map(\.1) + diskEdits).reduce(0) { $0 + $1.count }, failed: outcome.skipped + skipped,
                              capturesLeft: ledgers.left.map(\.path), undoneTogether: move != nil))
    }

    /// The disk half: the file, then `plans` (each kept in Version History
    /// before and after). Nil when all of it is done; else why not, with
    /// everything put back.
    private func relocateOnDisk(from: URL, to: URL, rewriting plans: [ProjectSearch.FileEdits], under root: URL) -> String? {
        let files = FileManager.default
        var newFolders: [URL] = [] // deepest first
        var folder = to.deletingLastPathComponent()
        while folder.path.count > root.path.count, !files.fileExists(atPath: folder.path) {
            newFolders.append(folder)
            folder.deleteLastPathComponent()
        }
        func removeNewFolders() { for f in newFolders { rmdir(f.path) } } // leaves one that is not empty
        do {
            try files.createDirectory(at: to.deletingLastPathComponent(), withIntermediateDirectories: true)
            try files.moveItem(at: from, to: to)
        } catch {
            removeNewFolders()
            return error.localizedDescription
        }
        var done: [ProjectSearch.FileEdits] = []
        for plan in plans {
            guard let why = model.rewriteOnDisk(plan) else { done.append(plan); continue }
            var stuck: [String] = []
            for d in done.reversed() {
                if let still = model.rewriteOnDisk(d.inverse) { stuck.append("\(d.path) (\(still))") }
            }
            do { try files.moveItem(at: to, to: from); removeNewFolders() } catch { stuck.append("the file itself (\(error.localizedDescription))") }
            return "the reference in \(plan.path), line \(plan.firstLine), could not be updated (\(why)); "
                + (stuck.isEmpty ? "everything is as it was" : "not put back: \(stuck.joined(separator: ", "))")
        }
        return nil
    }

    /// Where the project's own packages and classes are found by name.
    var packageFolders: FileReferences.PackageFolders {
        guard let root = projectRoot else { return .init() }
        let folders = (model.manifest.currentSnapshot?.texinputs ?? []).filter { $0.location == "inside" }.compactMap(\.dir).filter { !$0.isEmpty && $0 != "." }
        return .init(folders: folders) { path in
            if case .file(let url) = Self.rootedFile(path, under: root) { return FileManager.default.fileExists(atPath: url.path) }
            return false
        }
    }

    /// Documents of the include closure and the project's packages and
    /// classes that are on disk but not open (the sidebar's dimmed rows), read
    /// directly under the project root. `skipped`: those that name `path`, or
    /// may, and cannot be rewritten with an exact copy kept, each with why.
    private func closedDocuments(naming path: String, packages: FileReferences.PackageFolders) -> (documents: [RuntimeV1.Document], skipped: [String]) {
        guard let root = projectRoot else { return ([], []) }
        var seen: Set<String> = []
        var out: [RuntimeV1.Document] = [], skipped: [String] = []
        let included = discoverClosure().nodes.filter { $0.state == .available }.compactMap(\.resolvedPath)
        let own = ([""] + packages.folders).flatMap { folder in
            ((try? FileManager.default.contentsOfDirectory(atPath: root.appendingPathComponent(folder).path)) ?? []).sorted()
                .filter { PackageTemplate.kind(of: $0) != nil }.map { folder.isEmpty ? $0 : folder + "/" + $0 }
        }
        for p in included + own {
            guard p != path || PackageTemplate.kind(of: p) != nil, !isOpen(p), seen.insert(p).inserted, case .file(let url) = Self.rootedFile(p, under: root) else { continue }
            guard let size = (try? FileManager.default.attributesOfItem(atPath: url.path))?[.size] as? Int, size <= ProjectIncludes.maxDocumentBytes,
                  let data = try? Data(contentsOf: url) else {
                skipped.append("\(p) (could not be read, so it may name it)")
                continue
            }
            if let text = String(exactUTF8: data) { out.append(.init(path: p, text: text)); continue }
            // One byte a character finds the name in any encoding that has ASCII in it.
            if data.starts(with: [0xFF, 0xFE]) || data.starts(with: [0xFE, 0xFF]) {
                skipped.append("\(p) (saved as UTF-16, so it may name it)")
            } else if let text = String(data: data, encoding: .isoLatin1),
                      !ReferenceRewrite.planMove(oldPath: path, newPath: path, documents: [.init(path: p, text: text)], packages: packages).isEmpty {
                skipped.append("\(p) (not saved as UTF-8)")
            }
        }
        return (out, skipped)
    }

    private func noteMove(_ o: MoveOutcome, _ done: Relocated = .init()) -> MoveOutcome {
        switch o {
        case .moved(let f, let t, _, _, _): noteStatus("moved \(f) → \(t)" + done.summary + ". ⌘Z takes the move back.")
        case .refused(let why): noteStatus(why)
        }
        return o
    }
}

extension ReferenceRewrite.DocumentEdit {
    /// The edit as `applyProjectEdits` takes it, on the text it was planned on.
    func fileEdits(in documents: [RuntimeV1.Document], at newPath: String) -> ProjectSearch.FileEdits? {
        guard let text = documents.first(where: { $0.path == path })?.text else { return nil }
        return .make(path: newPath, text: text, edits: [.init(location: nsRange.location, length: nsRange.length, text: self.text)])
    }
}

private extension ProjectSearch.FileEdits {
    /// 1-based line of the first edit.
    var firstLine: Int {
        (text as NSString).substring(to: edits.first?.location ?? 0).utf16.reduce(1) { $1 == 0x0A ? $0 + 1 : $0 }
    }
}
