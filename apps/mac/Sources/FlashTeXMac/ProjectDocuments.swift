import AppKit
import ObjectiveC
import Observation
import FlashTeXProtocol

/// Multi-file LaTeX projects in the shell (lane `mac-multifile`).
///
/// `ShellModel.documents` is the project membership the compiler sees: the
/// entry document first, then every document opened into the session, in a
/// stable open order. This file adds the model layer around it:
///
/// - `ProjectIncludes`: a bounded lexical scan of `\input{…}` / `\include{…}`
///   in a document (a port of `crates/project-files/src/scan.rs`, restricted
///   to the two source-including commands) with runtime-v1 UTF-8 byte spans,
///   and rooted-path normalization mirroring `ProjectPath::normalize`. This is
///   not macro expansion; `\input{\jobname}` is reported as non-literal.
/// - `ProjectDocuments`: opens a discovered (or any rooted) document by
///   reading it directly under the rooted project directory (no absolute
///   paths, no `..` escape, no symlink component) into `ShellModel.documents`;
///   detaches explicitly; and
///   switches the editor between documents while preserving each document's
///   caret/selection. A switch never loses text: every keystroke is already in
///   `documents[i].text`, and a switch is refused while a capture insertion is
///   still pending in the editor (it would land in the wrong document).
///
/// Attached to the model as an associated object (`model.project`), the same
/// way `DocumentFilesState` is, so ShellModel.swift stays untouched.

// MARK: - lexical include discovery

enum ProjectIncludes {
    enum Kind: String, Equatable { case input, include }

    /// One `\input`/`\include` found in a source text. Spans are zero-based,
    /// end-exclusive UTF-8 byte ranges (runtime-v1 `source` convention).
    struct Reference: Equatable {
        var kind: Kind
        /// The referenced name as written (whitespace-trimmed).
        var argument: String
        /// From the backslash through the closing brace (or the bare name).
        var startByte: Int
        var endByte: Int
        /// Span of `argument` itself.
        var argumentStartByte: Int
        var argumentEndByte: Int
        /// False when the argument contains `\` or `#` and would need expansion.
        var literal: Bool

        var sourceRange: RuntimeV1.SourceRange {
            .init(path: "", startByte: startByte, endByte: endByte)
        }
    }

    /// Upper bound on references reported per document (discovery is bounded;
    /// the scan stops once the limit is reached).
    static let maxReferences = 64
    /// Direct reads are bounded (8 MiB per document).
    static let maxDocumentBytes = 8 * 1024 * 1024

    private static let verbatimEnvironments: Set<String> = ["verbatim", "verbatim*", "comment", "lstlisting", "minted", "Verbatim"]

    /// Scans `text` for `\input`/`\include` in source order, skipping `%`
    /// comments, `\verb` and verbatim-like environments. A command name is the
    /// maximal run of ASCII letters (`\inputfoo` never matches `\input`).
    static func scan(_ text: String, limit: Int = maxReferences) -> [Reference] {
        var scanner = Scanner(bytes: Array(text.utf8), limit: max(0, limit))
        scanner.run()
        return scanner.out
    }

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

        /// Length of the UTF-8 scalar starting at `i` (1 for a continuation byte).
        private func charLen(at i: Int) -> Int {
            let b = bytes[i]
            if b < 0x80 { return 1 }
            if b & 0xE0 == 0xC0 { return 2 }
            if b & 0xF0 == 0xE0 { return 3 }
            if b & 0xF8 == 0xF0 { return 4 }
            return 1
        }

        private func slice(_ start: Int, _ end: Int) -> String {
            String(decoding: bytes[start..<end], as: UTF8.self)
        }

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
                // Control symbol (`\%`, `\\`, `\{`): skip the symbol character.
                if pos < bytes.count { pos += charLen(at: pos) }
                return
            }
            let name = slice(nameStart, pos)
            switch name {
            case "verb": skipVerb()
            case "begin": maybeSkipVerbatimEnvironment()
            case "input": reference(.input, start: start)
            case "include": reference(.include, start: start)
            default: break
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

        /// If the next byte is `{`, consumes through the matching `}` and
        /// returns the inner span. Braces nest; a backslash escapes the next char.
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
            pos = bytes.count // unbalanced: consume to the end
            return nil
        }

        private mutating func skipOptionalArgument() {
            guard pos < bytes.count, bytes[pos] == UInt8(ascii: "[") else { return }
            var i = pos
            while i < bytes.count, bytes[i] != UInt8(ascii: "]"), bytes[i] != UInt8(ascii: "\n") { i += 1 }
            if i < bytes.count, bytes[i] == UInt8(ascii: "]") { pos = i + 1 }
        }

        private mutating func reference(_ kind: Kind, start: Int) {
            let afterName = pos
            skipWhitespace()
            skipOptionalArgument()
            skipWhitespace()
            if let inner = bracedSpan() {
                push(kind, argStart: inner.start, argEnd: inner.end, start: start, end: pos)
                return
            }
            // Bare `\input name` (TeX primitive form); `\include` requires braces.
            if kind == .input {
                let nameStart = pos
                while pos < bytes.count {
                    let b = bytes[pos]
                    if isSpace(b) || b == UInt8(ascii: "\\") || b == UInt8(ascii: "%") || b == UInt8(ascii: "{") || b == UInt8(ascii: "}") { break }
                    pos += charLen(at: pos)
                }
                if pos > nameStart { push(kind, argStart: nameStart, argEnd: pos, start: start, end: pos); return }
            }
            pos = afterName
        }

        private mutating func push(_ kind: Kind, argStart: Int, argEnd: Int, start: Int, end: Int) {
            var a = argStart, b = argEnd
            while a < b, isSpace(bytes[a]) { a += 1 }
            while b > a, isSpace(bytes[b - 1]) { b -= 1 }
            guard a < b else { return }
            let argument = slice(a, b)
            out.append(Reference(kind: kind, argument: argument, startByte: start, endByte: end,
                                 argumentStartByte: a, argumentEndByte: b,
                                 literal: !argument.contains("\\") && !argument.contains("#")))
        }
    }

    // MARK: rooted paths (mirror of crates/project-files ProjectPath::normalize)

    enum PathError: Error, Equatable, CustomStringConvertible {
        case empty, absolute, escapesRoot, forbiddenCharacter(Character)
        var description: String {
            switch self {
            case .empty: "the name is empty"
            case .absolute: "a path here starts in the project folder, not with / or ~"
            case .escapesRoot: "that is outside the project folder"
            case .forbiddenCharacter(let c): "a file name cannot hold \(String(reflecting: c))"
            }
        }
    }

    /// Normalizes a project-relative path: forward slashes, no `.`/empty
    /// segments, `..` pops (an error when nothing is left), no backslash,
    /// colon, NUL or control characters, no leading `/` or `~`.
    static func normalize(_ raw: String) throws -> String {
        if let c = raw.first(where: { $0 == "\\" || $0 == ":" || $0 == "\0" || $0.unicodeScalars.contains { $0.properties.generalCategory == .control } }) {
            throw PathError.forbiddenCharacter(c)
        }
        if raw.hasPrefix("/") || raw.hasPrefix("~") { throw PathError.absolute }
        var segments: [Substring] = []
        for seg in raw.split(separator: "/", omittingEmptySubsequences: false) {
            switch seg {
            case "", ".": continue
            case "..": if segments.popLast() == nil { throw PathError.escapesRoot }
            default: segments.append(seg)
            }
        }
        if segments.isEmpty { throw PathError.empty }
        return segments.joined(separator: "/")
    }

    /// Rooted candidates for an `\input`/`\include` argument, in TeX's order:
    /// `name.tex` first, then the literal name (a name ending in `.tex` is
    /// tried as written). References resolve against the project root, not
    /// the referencing file's directory (TeX working-directory rule).
    static func candidates(for argument: String) throws -> [String] {
        let base = try normalize(argument)
        let name = base.split(separator: "/").last.map(String.init) ?? base
        if name.hasSuffix(".tex"), name.count > 4 { return [base] }
        return [base + ".tex", base]
    }
}

// MARK: - project membership

/// One member of the project as the shell sees it.
struct ProjectDocument: Equatable, Identifiable {
    enum Role: Equatable {
        case entry
        /// Opened because `from` references it (`\input`/`\include`).
        case included(from: String)
        /// Opened explicitly by path.
        case opened
    }
    enum Origin: Equatable {
        /// Text came with the fixture/buffer (no file behind it that this lane read).
        case buffer
        /// Read directly under the rooted project directory.
        case disk
        /// A package input shown from a virtual path (`texinputs/<i>/…` for
        /// a manifest directory outside the root, `packages/<name>/…` for a
        /// resolved package), with where it really comes from. Read-only:
        /// never saved, renamed, moved or deleted; the compiler reads the
        /// same text (ProjectDocuments.implicitClosureDocuments).
        case virtual(source: String)
    }
    var path: String
    var role: Role
    var origin: Origin
    /// Whether the buffer differs from the text it was opened with (entry: its saved text).
    var isDirty: Bool
    var id: String { path }
}

@MainActor
@Observable
final class ProjectDocuments {
    /// One `\input`/`\include` in the entry document and what it resolves to.
    struct Discovered: Equatable {
        enum State: Equatable {
            /// Already a project member under `resolvedPath`.
            case open
            /// Resolvable and not open yet (direct mode: exists on disk).
            case available
            /// Cannot be resolved: not literal, not rooted, or missing.
            case unresolvable(String)
        }
        var reference: ProjectIncludes.Reference
        /// The rooted candidate paths tried, in order.
        var candidates: [String]
        var resolvedPath: String?
        var state: State
    }

    enum OpenOutcome: Equatable {
        case opened(path: String)
        case alreadyOpen(path: String)
        case refused(String)
    }

    /// What a detach means today: there is no project file to record an
    /// exclusion in, so a detach lasts for this session only.
    static let detachScopeNote = "this session only: includes are found again from the main file"

    enum DetachOutcome: Equatable {
        case detached(path: String)
        case refused(String)
    }

    enum SaveOutcome: Equatable {
        case saved(path: String, sha256: String)
        case conflict(DocumentConflict)
        case failed(String)
    }

    enum SwitchOutcome: Equatable {
        case switched(to: String, restoredCaret: NSRange)
        case unchanged
        case refused(String)
    }

    /// Human-readable state of the last membership operation.
    private(set) var status = "no project operation yet"
    /// Text of a detached document that still had unsaved edits (recoverable this session).
    private(set) var detachedBuffers: [String: String] = [:]

    @ObservationIgnored unowned let model: ShellModel // read by ProjectScaffold.swift (New File / Rename / Delete)
    @ObservationIgnored private var roles: [String: ProjectDocument.Role] = [:]
    @ObservationIgnored private var origins: [String: ProjectDocument.Origin] = [:]
    /// Text each non-entry document had when this lane opened it (dirty baseline).
    @ObservationIgnored private var baselines: [String: String] = [:]
    /// SHA-256 of the disk file each non-entry document was opened from (nil:
    /// no file seen), the mandatory expectation of a rooted save.
    @ObservationIgnored private var diskBaselines: [String: String?] = [:]
    /// The text of each member's last save, until its outcome is known: found on
    /// disk, it is our own write and not an outside change (`memberChangedOnDisk`).
    @ObservationIgnored private var saving: [String: String] = [:]
    /// Explicit conflict of each member's last save, by member path (nil once
    /// resolved by a later save of that member): conflicts on two members never
    /// overwrite each other (#789).
    private(set) var saveConflicts: [String: DocumentConflict] = [:]

    func saveConflict(for path: String) -> DocumentConflict? { saveConflicts[path] }

    /// A replaced project inherits no member conflicts (`replaceProject`).
    func clearSaveConflicts() { if !saveConflicts.isEmpty { saveConflicts = [:] } }
    /// Caret/selection (UTF-16) last seen in each document.
    @ObservationIgnored private(set) var carets: [String: NSRange] = [:]
    @ObservationIgnored private var armed = false

    init(model: ShellModel) {
        self.model = model
        armActivePathTracking()
        // Demo/automation hook (like FLASHTEX_SEED_FILE): open the entry
        // document's includes at launch and optionally start in one of them.
        let env = ProcessInfo.processInfo.environment
        if env["FLASHTEX_OPEN_INCLUDES"] == "1" {
            Task { @MainActor [weak self] in
                guard let self else { return }
                _ = await self.openDiscoveredIncludes()
                if let path = env["FLASHTEX_ACTIVE_PATH"] { self.switchDocument(to: path) }
            }
        }
    }

    /// Drops metadata for paths no longer in `ShellModel.documents`
    /// (`replaceProject`, fixtures) so a later project cannot inherit them.
    private func prune() {
        let open = Set(model.documents.map(\.path))
        for key in roles.keys where !open.contains(key) { roles.removeValue(forKey: key) }
        for key in origins.keys where !open.contains(key) { origins.removeValue(forKey: key) }
        for key in baselines.keys where !open.contains(key) { baselines.removeValue(forKey: key) }
        for key in carets.keys where !open.contains(key) { carets.removeValue(forKey: key) }
        for key in diskBaselines.keys where !open.contains(key) { diskBaselines.removeValue(forKey: key) }
        for key in saving.keys where !open.contains(key) { saving.removeValue(forKey: key) }
        for key in saveConflicts.keys where !open.contains(key) { saveConflicts.removeValue(forKey: key) }
    }

    /// The old path of a file being moved or renamed, and for a moment after:
    /// until the references to it are rewritten and read again, the Project
    /// tree would list it as missing.
    private(set) var movedAway: Set<String> = []
    func moving(_ path: String) { movedAway.insert(path) }
    func moveEnded(_ path: String, moved: Bool) {
        guard moved else { movedAway.remove(path); return }
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(2)) // the include tree is read again within one
            self?.movedAway.remove(path)
        }
    }

    /// Status line from another file's operation (ProjectScaffold.swift).
    func noteStatus(_ line: String) { status = line; FlashTeXLog.write("project: " + line) }

    /// The entry's file has another name now (Save As, a rename outside the
    /// app): its tab follows, the same document with its ID and undo history.
    func retargetEntry(to newPath: String) {
        let entry = entryPath
        guard newPath != entry, let i = model.documents.firstIndex(where: { $0.path == entry }),
              !model.documents.contains(where: { $0.path != entry && $0.path.caseInsensitiveCompare(newPath) == .orderedSame }) else { return }
        model.documents[i].path = newPath
        if model.activePath == entry { model.activePath = newPath }
        retarget(entry, to: newPath)
    }

    /// Moves a member's metadata to its new path after a rename (ProjectScaffold.swift).
    func retarget(_ path: String, to newPath: String) {
        if model.anchor?.path == path { model.anchor?.path = newPath } // the pinned capture destination, as the UI names it
        model.bridge?.destinationRenamed(path, to: newPath) // and the one the companion sees
        model.editorDocumentIDs.move(path, to: newPath) // its undo history goes with it
        roles[newPath] = roles.removeValue(forKey: path)
        origins[newPath] = origins.removeValue(forKey: path)
        baselines[newPath] = baselines.removeValue(forKey: path)
        if let disk = diskBaselines.removeValue(forKey: path) { diskBaselines[newPath] = disk }
        carets[newPath] = carets.removeValue(forKey: path)
        saving[newPath] = saving.removeValue(forKey: path)
        saveConflicts[newPath] = saveConflicts.removeValue(forKey: path)
        model.liveShareRenamed(path, to: newPath)
        model.engineV3.documentRenamed(from: path)
    }

    /// The open member `path` is `newPath` now, on disk already: its tab,
    /// caret and unsaved edits go with it. No reference is rewritten.
    func followRename(_ path: String, to newPath: String) {
        guard let i = model.documents.firstIndex(where: { $0.path == path }) else { return }
        model.documents[i].path = newPath
        if model.activePath == path { model.activePath = newPath }
        retarget(path, to: newPath)
        model.bridgeMemberRenamed(path, to: newPath)
        if saveConflicts[newPath]?.kind == .deletedExternally { saveConflicts[newPath] = nil } // it was not deleted: it moved
        armMemberWatchers()
    }

    /// Save As: the tab `path` goes on as `newPath`, just written with `text`
    /// (`sha256`). `path` stays on disk and in the project, unopened.
    func continueMember(_ path: String, as newPath: String, text: String, sha256: String) {
        guard let i = model.documents.firstIndex(where: { $0.path == path }) else { return }
        if let root = projectRoot { model.dirtySnapshots.removeRunning(for: root.appendingPathComponent(path)) } // its text is in `newPath` now
        model.documents[i].path = newPath
        if model.activePath == path { model.activePath = newPath }
        retarget(path, to: newPath)
        roles[newPath] = .opened // nothing includes it yet
        baselines[newPath] = text
        diskBaselines[newPath] = sha256
        saveConflicts[newPath] = nil
        armMemberWatchers()
        armImplicitWatchers()
        model.implicitFilesChanged() // the engine reads `path` from disk again
    }

    // MARK: membership view

    /// The entry document: first in `ShellModel.documents` (the order this
    /// lane maintains; `replaceProject`/fixtures also put the entry first).
    var entryPath: String { model.documents.first?.path ?? model.activePath }

    /// The `\documentclass` the entry document declares
    /// (`Completion.documentClass(in:)` over `ShellModel.entryText`), or nil
    /// when it declares none. Completion gates beamer's and letter's commands
    /// on it in an included file that declares no class of its own — the
    /// chapter or slide file of a multi-file project, which is where
    /// `\frametitle` is actually typed. Read on the main thread per list
    /// request and cached by `ShellModel.documentsRevision`, which every
    /// buffer edit, disk reload and project swap advances; the scan itself
    /// stops at the entry's first `\begin`, so a miss costs the preamble.
    var entryDocumentClass: String? {
        let key = EntryClassKey(revision: model.documentsRevision, path: entryPath)
        if let cached = entryClassCache, cached.key == key { return cached.value }
        let value = Completion.documentClass(in: model.entryText)
        entryClassCache = (key, value)
        return value
    }
    private struct EntryClassKey: Equatable { var revision: Int; var path: String }
    @ObservationIgnored private var entryClassCache: (key: EntryClassKey, value: String?)?

    /// Project members in `ShellModel.documents` order (entry first), with
    /// this lane's metadata per path.
    var listing: [ProjectDocument] {
        model.documents.enumerated().map { i, doc in
            ProjectDocument(path: doc.path,
                            role: i == 0 ? .entry : roles[doc.path] ?? .opened,
                            origin: i == 0 ? (model.documentURL == nil ? .buffer : .disk) : origins[doc.path] ?? .buffer,
                            isDirty: isDirty(doc.path))
        }
    }

    func isOpen(_ path: String) -> Bool { model.documents.contains { $0.path == path } }

    /// Whether `path`'s buffer differs from the text this lane opened it with.
    /// The entry document's dirtiness is `ShellModel.isDirty` (saved text).
    func isDirty(_ path: String) -> Bool {
        guard let doc = model.documents.first(where: { $0.path == path }) else { return false }
        if path == entryPath {
            // `ShellModel.isDirty` compares the saved text with the *active*
            // buffer; compare it with the entry buffer whichever document is active.
            if let saved = model.savedText { return !saved.sameBytes(as: doc.text) }
            // A file URL with no saved text: no file holds it (`ShellModel.isDirty`).
            return (model.documentURL != nil || model.editorRevision > 1) && !doc.text.isEmpty
        }
        guard let baseline = baselines[path] else { return false }
        return !baseline.sameBytes(as: doc.text)
    }

    /// Any member with unsaved edits (quit/open flows).
    var anyDirty: Bool { listing.contains { $0.isDirty } }

    /// The rooted project directory: the entry document's directory (nil for
    /// an unsaved buffer — nothing can be resolved against it).
    var projectRoot: URL? { model.documentURL?.deletingLastPathComponent().standardizedFileURL }

    // MARK: discovery

    /// `\input`/`\include` targets of the entry document (or `path`), each
    /// with its rooted resolution: open, available, or why not. Bounded to
    /// `ProjectIncludes.maxReferences`.
    func discoverIncludes(in path: String? = nil) -> [Discovered] {
        prune()
        let from = path ?? entryPath
        guard let text = model.documents.first(where: { $0.path == from })?.text else { return [] }
        return resolve(ProjectIncludes.scan(text))
    }

    // MARK: transitive discovery

    /// Nesting bound for the include closure (entry = depth 0).
    nonisolated static let maxIncludeDepth = 8
    /// Total documents the closure may name (the project bound).
    nonisolated static let maxClosureDocuments = 256

    /// One reference in the include closure of the entry document.
    struct ClosureNode: Equatable {
        var reference: ProjectIncludes.Reference
        /// Document the reference was found in.
        var from: String
        /// 1 for the entry's own includes, up to `maxIncludeDepth`.
        var depth: Int
        var candidates: [String]
        var resolvedPath: String?
        var state: Discovered.State
        /// A diamond: the path was already reached through another reference
        /// (not scanned again, not a cycle).
        var duplicate = false
        /// The file a missing reference names: `\input{one}` and `\input{one.tex}` are one.
        var missingPath: String { MissingIncludeFix.path(for: reference.argument) ?? reference.argument }
    }

    struct Closure: Equatable {
        /// Nodes in stable depth-first source order.
        var nodes: [ClosureNode]
        /// Resolved paths in first-reached order (entry excluded).
        var paths: [String]
        var truncated = false
        /// The `.bib` files the entry and its include tree declare
        /// (`\bibliography{a,b}`, `\addbibresource{x.bib}`) that exist under
        /// the root, in first-declared order (#3055: the Project list showed
        /// none of them).
        var bibliographies: [String] = []
        /// The project's own packages and classes that the document loads, by
        /// name with the extension, also through one another.
        var packages: [String] = []
        /// The references to project files that don't exist.
        var missing: [ClosureNode] { nodes.filter { if case .unresolvable(let why) = $0.state { why.hasPrefix("no such file") } else { false } } }
        var unresolvable: [ClosureNode] { nodes.filter { if case .unresolvable = $0.state { true } else { false } } }
    }

    /// What discovery reads, copied on the main thread (the texts are
    /// copy-on-write, so this is O(documents)): the closure can then be made
    /// on any thread (`ShellChrome` makes it off the main thread: it reads
    /// every unopened include from disk, 144 ms for a 1,152-page book).
    struct DiscoveryInputs: @unchecked Sendable {
        var entryPath: String
        /// The open documents' buffers by path (the first document of a path).
        var texts: [String: String]
        var root: URL?
        func isOpen(_ path: String) -> Bool { texts[path] != nil }
    }

    /// Which project an include closure belongs to: its root and entry
    /// (`ShellChrome.closureKey`, `UnopenedTreeCache`).
    nonisolated static func closureKey(root: URL?, entryPath: String) -> String {
        (root?.path ?? "") + "\u{0}" + entryPath
    }

    func discoveryInputs() -> DiscoveryInputs {
        var texts: [String: String] = [:]
        for doc in model.documents where texts[doc.path] == nil { texts[doc.path] = doc.text }
        return DiscoveryInputs(entryPath: entryPath, texts: texts, root: projectRoot)
    }

    /// Text a document contributes to discovery: the open buffer, else the
    /// rooted disk file. Nil when the text is not available.
    nonisolated static func discoveryText(for path: String, _ inputs: DiscoveryInputs) -> String? {
        if let text = inputs.texts[path] { return text }
        guard let root = inputs.root, case .file(let url) = Self.rootedFile(path, under: root),
              let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
              (attrs[.size] as? Int ?? 0) <= ProjectIncludes.maxDocumentBytes,
              let data = try? Data(contentsOf: url) else { return nil }
        return String(exactUTF8: data)
    }

    /// The transitive `\input`/`\include` closure of the entry document
    /// (chapter → section → …), depth-first in source order, bounded by
    /// `maxIncludeDepth` and `maxClosureDocuments`. A reference back to a
    /// document on the current include chain is refused as a cycle; a
    /// document reached twice through different parents is listed once as
    /// `duplicate`. Lexical only: no macro expansion.
    func discoverClosure(maxDepth: Int = ProjectDocuments.maxIncludeDepth) -> Closure {
        Self.discoverClosure(closureInputs(), maxDepth: maxDepth)
    }

    /// The inputs of `discoverClosure()` (stale metadata pruned first, as it does).
    func closureInputs() -> DiscoveryInputs {
        prune()
        return discoveryInputs()
    }

    /// `discoverClosure()` over a snapshot of its inputs, on any thread.
    nonisolated static func discoverClosure(_ inputs: DiscoveryInputs, maxDepth: Int = ProjectDocuments.maxIncludeDepth) -> Closure {
        let entryPath = inputs.entryPath
        var closure = Closure(nodes: [], paths: [])
        var reached: Set<String> = [entryPath]
        var chain: [String] = [entryPath]
        func noteBibliographies(in text: String) {
            guard let root = inputs.root else { return }
            for name in BibScanner.declaredBibliographies(in: text) {
                guard let bib = try? ProjectIncludes.normalize(name), !closure.bibliographies.contains(bib),
                      case .file(let url) = Self.rootedFile(bib, under: root),
                      (try? url.resourceValues(forKeys: [.isRegularFileKey]))?.isRegularFile == true else { continue }
                closure.bibliographies.append(bib)
            }
        }
        /// The project's own packages and classes, also those they load.
        func notePackages(in text: String) {
            guard ["\\usepackage", "\\RequirePackage", "\\documentclass", "\\LoadClass"].contains(where: text.contains) else { return }
            for r in FileReferences.scan(text) {
                guard r.literal, let ext = FileReferences.packageCommands[r.command],
                      let name = try? ProjectIncludes.normalize(r.argument + "." + ext), !closure.packages.contains(name),
                      let loaded = discoveryText(for: name, inputs) else { continue }
                closure.packages.append(name)
                notePackages(in: loaded)
            }
        }
        func visit(_ path: String, depth: Int) {
            guard depth <= maxDepth, let text = discoveryText(for: path, inputs) else { return }
            noteBibliographies(in: text)
            notePackages(in: text)
            for d in resolve(ProjectIncludes.scan(text), inputs) {
                var node = ClosureNode(reference: d.reference, from: path, depth: depth, candidates: d.candidates,
                                       resolvedPath: d.resolvedPath, state: d.state)
                if let resolved = d.resolvedPath ?? d.candidates.first(where: reached.contains) {
                    if chain.contains(resolved) {
                        node.resolvedPath = resolved
                        node.state = .unresolvable("\\\(d.reference.kind.rawValue){\(d.reference.argument)} closes an include cycle: "
                                                   + (chain + [resolved]).joined(separator: " → "))
                        closure.nodes.append(node)
                        continue
                    }
                    if reached.contains(resolved) {
                        node.resolvedPath = resolved
                        node.duplicate = true
                        node.state = inputs.isOpen(resolved) ? .open : .available
                        closure.nodes.append(node)
                        continue
                    }
                }
                if node.resolvedPath != nil, depth + 1 > maxDepth {
                    node.state = .unresolvable("nested deeper than \(maxDepth) levels; not discovered")
                }
                closure.nodes.append(node)
                guard let resolved = node.resolvedPath else { continue }
                if case .unresolvable = node.state { continue }
                guard closure.paths.count < Self.maxClosureDocuments else { closure.truncated = true; continue }
                reached.insert(resolved)
                closure.paths.append(resolved)
                chain.append(resolved)
                visit(resolved, depth: depth + 1)
                chain.removeLast()
            }
        }
        visit(entryPath, depth: 0)
        return closure
    }

    /// The texts of the document the compile reads, in reading order: the
    /// entry, then every file of its include closure (`discoverClosure`,
    /// depth-first in source order) whether open or not — an open buffer as
    /// edited, an unopened file as on disk. Open documents outside the
    /// closure are not part of it. On any thread (it reads from disk).
    nonisolated static func closureTexts(_ inputs: DiscoveryInputs) -> [(path: String, text: String)] {
        var out: [(path: String, text: String)] = []
        if let entry = inputs.texts[inputs.entryPath] { out.append((inputs.entryPath, entry)) }
        for path in discoverClosure(inputs).paths {
            if let text = discoveryText(for: path, inputs) { out.append((path, text)) }
        }
        return out
    }

    // MARK: implicit include-closure documents

    /// One document in the include closure that is not an open project
    /// member: a rooted path and the text last read from disk for it. Role
    /// `.implicit` — never a project member (`ShellModel.documents` never
    /// gets it), never written. Exists only for the compile request and this lane's file
    /// watchers; opening it the ordinary way (a click on its sidebar row,
    /// `openDocument`) promotes it to a real member and it stops being
    /// reported here, and detaching it reverts it to implicit on the next
    /// `discoverClosure()` — there is no separate state to update either way.
    struct ImplicitDocument: Equatable { var path: String; var text: String }

    @ObservationIgnored private var implicitWatchers: [String: DocumentWatcher] = [:]

    /// The compile request's documents beyond the open project members:
    /// every `discoverClosure()` path that is not already open, read fresh
    /// through the same rooted reader `openDirectly` uses (no symlink on any
    /// path component, `ProjectIncludes.maxDocumentBytes` bound, valid
    /// UTF-8). A path that cannot be read this way right now (raced away
    /// since discovery, grew past the bound, not UTF-8) is left out rather
    /// than fabricated: the compiler then reports its ordinary "referenced
    /// but missing" diagnostic for that include, exactly as for an unopened
    /// include today.
    ///
    /// Also rearms this lane's per-path `DocumentWatcher`s to exactly the
    /// current implicit set, so an on-disk edit to one of them schedules a
    /// recompile — never the entry's own watcher.
    ///
    /// `armImplicitWatchers` watches the unopened files of the include
    /// closure without reading them (the engine host reads them itself,
    /// through the project copy's links), so an outside change recompiles
    /// the preview.
    ///
    /// The files are found on `ShellChrome.closureQueue`: finding them reads
    /// and scans every unopened chapter, which froze the window at each open,
    /// ⌘B, closed tab and outside change of a book. One pass runs at a time;
    /// asked for meanwhile, it runs once more with what is open then.
    func armImplicitWatchers() {
        armMemberWatchers()
        guard projectRoot != nil else { stopImplicitWatchers(); return }
        implicitPassWanted = true
        startImplicitPass()
    }

    @ObservationIgnored private var implicitPassWanted = false
    @ObservationIgnored private var implicitPassRunning = false
    /// Changes when the watchers are stopped: a pass still out changes nothing.
    @ObservationIgnored private var implicitPassGeneration = 0
    /// Whether a pass that finds the files to watch is out (tests).
    var findingImplicitFiles: Bool { implicitPassRunning }

    private func startImplicitPass() {
        guard implicitPassWanted, !implicitPassRunning else { return }
        implicitPassWanted = false
        implicitPassRunning = true
        let inputs = closureInputs(), generation = implicitPassGeneration, asked = Date()
        ShellChrome.closureQueue.async { [weak self] in
            let urls = Self.implicitFiles(inputs)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.implicitPassRunning = false
                    if generation == self.implicitPassGeneration, inputs.root == self.projectRoot, inputs.entryPath == self.entryPath {
                        let added = self.rearmImplicitWatchers(urls.filter { !self.isOpen($0.key) })
                        self.recompileIfChanged(added, since: asked)
                    }
                    self.startImplicitPass()
                }
            }
        }
    }

    /// The unopened files to watch: the include closure and the
    /// bibliographies the open documents declare. Any thread.
    nonisolated private static func implicitFiles(_ inputs: DiscoveryInputs) -> [String: URL] {
        guard let root = inputs.root else { return [:] }
        var urls: [String: URL] = [:]
        for path in discoverClosure(inputs).paths where !inputs.isOpen(path) {
            if case .file(let url) = rootedFile(path, under: root) { urls[path] = url }
        }
        addBibliographies(declaredIn: Array(inputs.texts.values), open: Set(inputs.texts.keys), root: root, to: &urls)
        return urls
    }

    /// A file written after its watcher was asked for and before it was
    /// watching: the compile may have read the old text.
    private func recompileIfChanged(_ urls: [URL], since asked: Date) {
        guard !urls.isEmpty else { return }
        let generation = implicitPassGeneration
        ShellChrome.closureQueue.async { [weak self] in
            let changed = urls.contains {
                ((try? FileManager.default.attributesOfItem(atPath: $0.path))?[.modificationDate] as? Date).map { $0 > asked } ?? false
            }
            guard changed else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self, generation == self.implicitPassGeneration else { return }
                    self.scheduleImplicitRecompile()
                }
            }
        }
    }

    private func stopImplicitWatchers() {
        implicitPassGeneration &+= 1
        implicitPassWanted = false
        rearmImplicitWatchers([:], keepMissing: false)
    }

    /// The `.bib` files `texts` declare (`\bibliography{refs}`,
    /// `\addbibresource{refs.bib}`) that are not open, for the watchers
    /// (#2716): an outside edit of the bibliography recompiles, and the
    /// host reruns bibtex, as an edit of an unopened include does. Only
    /// the include tree was watched, so a changed `.bib` waited for ⌘B.
    nonisolated private static func addBibliographies(declaredIn texts: [String], open: Set<String>, root: URL, to urls: inout [String: URL]) {
        for text in texts {
            for name in BibScanner.declaredBibliographies(in: text) {
                guard let path = try? ProjectIncludes.normalize(name), !open.contains(path), urls[path] == nil,
                      case .file(let url) = rootedFile(path, under: root) else { continue }
                urls[path] = url
            }
        }
    }

    /// The paths the implicit watchers watch now (tests).
    var implicitWatchedPaths: [String] { implicitWatchers.keys.sorted() }
    /// The watched paths that are missing and waited for on their folder (tests).
    var implicitWaitingPaths: [String] { implicitWatchers.filter { $0.value.isWaitingForTheFile }.keys.sorted() }

    func implicitClosureDocuments() -> [ImplicitDocument] {
        guard let root = projectRoot else { stopImplicitWatchers(); return [] }
        let closure = discoverClosure()
        let open = Set(model.documents.map(\.path))
        var out: [ImplicitDocument] = []
        var urls: [String: URL] = [:]
        for path in closure.paths where !open.contains(path) {
            guard case .file(let url) = Self.rootedFile(path, under: root) else { continue }
            urls[path] = url
            guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
                  (attrs[.size] as? Int ?? 0) <= ProjectIncludes.maxDocumentBytes,
                  let data = try? Data(contentsOf: url),
                  let text = String(exactUTF8: data) else { continue }
            out.append(ImplicitDocument(path: path, text: text))
        }
        Self.addBibliographies(declaredIn: model.documents.map(\.text) + out.map(\.text), open: open, root: root, to: &urls)
        rearmImplicitWatchers(urls)
        // The package inputs (ProjectManifest.swift): the root's own
        // `.sty`/`.cls` files and the manifest's `texinputs`, after the
        // closure, as the helper last read them — the compiler's
        // `\usepackage` resolver finds `name.sty` here by path.
        let listed = Set(out.map(\.path))
        for input in model.manifest.packageInputs() where !open.contains(input.path) && !listed.contains(input.path) {
            out.append(input)
        }
        // Resolved packages (ProjectPackages.swift): a local library's or
        // the package cache's files at packages/<name>/<file>, last, so a
        // project file of the same name still wins.
        let taken = Set(out.map(\.path)).union(open)
        for doc in model.projectPackages.documents() where !taken.contains(doc.path) {
            out.append(doc)
        }
        return out
    }

    /// The window closed (#2717): no unopened include, no open member, and
    /// no image the engine read (#2828), is watched any more.
    func stopWatching() {
        stopImplicitWatchers()
        armMemberWatchers()
        watchGraphics([])
    }

    /// The unopened includes watched now (tests).
    var implicitWatcherCount: Int { implicitWatchers.count }

    /// Keeps exactly one `DocumentWatcher` per path the last
    /// `implicitClosureDocuments()` pass considered (including one whose read
    /// failed — a symlink or size violation a later edit might fix, or a file
    /// about to reappear): stops watchers for paths no longer implicit (now
    /// open, or no longer in the closure), starts one for each new path.
    ///
    /// A watcher whose file is missing right now (between the two halves of
    /// a `git checkout`, or deleted) is kept while `keepMissing`: discovery
    /// leaves a missing file out of the closure, and dropping its watcher
    /// also dropped the folder wait that notices the file's return, so the
    /// preview kept the compile's "file not found" error and ignored later
    /// edits of that file until ⌘B (#2815). It recompiles when the file
    /// comes back, and the next pass after that keeps it or stops it.
    /// The files newly watched.
    @discardableResult
    private func rearmImplicitWatchers(_ current: [String: URL], keepMissing: Bool = true) -> [URL] {
        var added: [URL] = []
        for path in implicitWatchers.keys where current[path] == nil {
            if keepMissing, implicitWatchers[path]?.isWaitingForTheFile == true { continue }
            implicitWatchers.removeValue(forKey: path)?.stop()
        }
        for (path, url) in current where implicitWatchers[path]?.url != url {
            let watcher = implicitWatchers[path] ?? DocumentWatcher()
            watcher.onChange = { [weak self] in
                // Opened since, it is the member watcher's: its first autosave
                // is no outside change.
                guard let self, !isOpen(path) else { return }
                scheduleImplicitRecompile()
            }
            watcher.watch(url)
            implicitWatchers[path] = watcher
            added.append(url)
        }
        return added
    }

    /// An implicit document changed on disk: recompile.
    private func scheduleImplicitRecompile() {
        guard model.autoCompile, model.canCompile else { return }
        recompileSoon()
    }

    /// A `git checkout` changes many files, each reported by its own
    /// watcher: one compile starts for all that are reported within
    /// `recompileDelay`. (One per file read the project's folder again each time.)
    private func recompileSoon() {
        guard !recompileScheduled else { return }
        recompileScheduled = true
        let generation = implicitPassGeneration
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.recompileDelay) { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.recompileScheduled = false
                if generation == self.implicitPassGeneration { self.model.implicitFilesChanged() }
            }
        }
    }

    @ObservationIgnored private var recompileScheduled = false
    private static let recompileDelay = 0.05

    // MARK: image files the engine read (#2828)

    @ObservationIgnored private var graphicsWatchers: [String: DocumentWatcher] = [:]

    /// The image files the engine's runs read (project-relative, from its
    /// IMAGE messages) are watched like unopened includes: an outside change
    /// (a re-exported plot, written in place or replaced) recompiles. Only
    /// the include tree was watched, so the preview kept the old layout and
    /// painted the new pixels into it until ⌘B.
    func watchGraphics(_ paths: Set<String>) {
        model.folderFiles.use(paths) // the Project tree dims the figures no page shows
        let root = projectRoot
        for path in graphicsWatchers.keys where !paths.contains(path) || root == nil {
            graphicsWatchers.removeValue(forKey: path)?.stop()
        }
        guard let root else { return }
        for path in paths where graphicsWatchers[path] == nil {
            guard case .file(let url) = Self.rootedFile(path, under: root) else { continue }
            let watcher = DocumentWatcher()
            watcher.onChange = { [weak self] in
                self?.graphicsChanges += 1
                self?.scheduleImplicitRecompile()
            }
            watcher.watch(url)
            graphicsWatchers[path] = watcher
        }
    }

    /// Changes the image watchers delivered (tests).
    @ObservationIgnored private(set) var graphicsChanges = 0

    /// The image files watched now.
    var graphicsWatchedSet: Set<String> { Set(graphicsWatchers.keys) }

    /// Resolves scanned references like `discoverIncludes` does.
    private func resolve(_ refs: [ProjectIncludes.Reference]) -> [Discovered] {
        Self.resolve(refs, discoveryInputs())
    }

    nonisolated private static func resolve(_ refs: [ProjectIncludes.Reference], _ inputs: DiscoveryInputs) -> [Discovered] {
        let projectRoot = inputs.root
        return refs.map { ref in
            guard ref.literal else {
                return Discovered(reference: ref, candidates: [], resolvedPath: nil, state: .unresolvable("argument needs macro expansion"))
            }
            let candidates: [String]
            do { candidates = try ProjectIncludes.candidates(for: ref.argument) }
            catch { return Discovered(reference: ref, candidates: [], resolvedPath: nil, state: .unresolvable("\(error)")) }
            if let open = candidates.first(where: inputs.isOpen) {
                return Discovered(reference: ref, candidates: candidates, resolvedPath: open, state: .open)
            }
            guard let root = projectRoot else {
                return Discovered(reference: ref, candidates: candidates, resolvedPath: nil, state: .unresolvable("no project folder (the main file is not saved yet)"))
            }
            for candidate in candidates {
                switch Self.rootedFile(candidate, under: root) {
                case .file(let url) where FileManager.default.fileExists(atPath: url.path):
                    return Discovered(reference: ref, candidates: candidates, resolvedPath: candidate, state: .available)
                case .refused(let why):
                    return Discovered(reference: ref, candidates: candidates, resolvedPath: nil, state: .unresolvable(why))
                default: continue
                }
            }
            return Discovered(reference: ref, candidates: candidates, resolvedPath: nil, state: .unresolvable("no such file under the project folder"))
        }
    }

    /// Result of the last `openDiscoveredIncludes` ("Open All Includes").
    struct OpenReport: Equatable {
        var opened: [String] = []
        var alreadyOpen: [String] = []
        var refused: [String] = []
        /// `"\input{x} in main.tex: why"` for each unresolvable reference.
        var unresolvable: [String] = []
        var truncated = false
        var summary: String {
            var parts: [String] = []
            parts.append("opened \(opened.count)" + (opened.isEmpty ? "" : " (" + opened.joined(separator: ", ") + ")"))
            if !alreadyOpen.isEmpty { parts.append("\(alreadyOpen.count) already open") }
            if !refused.isEmpty { parts.append("refused: " + refused.joined(separator: "; ")) }
            if !unresolvable.isEmpty { parts.append("unresolvable: " + unresolvable.joined(separator: "; ")) }
            if truncated { parts.append("closure truncated at \(ProjectDocuments.maxClosureDocuments) documents") }
            return parts.joined(separator: "; ")
        }
    }
    private(set) var lastOpenReport: OpenReport?

    /// Opens the entry document's include closure in stable depth-first
    /// source order (chapter.tex before the sections it includes) and
    /// reports what could not be resolved (`lastOpenReport`, `status`).
    /// Rediscovers after each open so an opened document contributes its
    /// own includes.
    @discardableResult
    func openDiscoveredIncludes() async -> [OpenOutcome] {
        let model = model // unowned: its window may close while the disk is read
        var outcomes: [OpenOutcome] = []
        var report = OpenReport()
        var attempted: Set<String> = []
        var progress = true
        while progress {
            progress = false
            let closure = discoverClosure()
            report.truncated = closure.truncated
            for node in closure.nodes where node.state == .available && !node.duplicate {
                guard let path = node.resolvedPath, !attempted.contains(path) else { continue }
                attempted.insert(path)
                let outcome = await openDocument(path, role: .included(from: node.from))
                outcomes.append(outcome)
                switch outcome {
                case .opened(let p): report.opened.append(p); progress = true
                case .alreadyOpen(let p): report.alreadyOpen.append(p)
                case .refused(let why): report.refused.append(why)
                }
            }
        }
        let closure = discoverClosure()
        report.unresolvable = closure.unresolvable.map {
            "\\\($0.reference.kind.rawValue){\($0.reference.argument)} in \($0.from): " + { if case .unresolvable(let why) = $0.state { why } else { "" } }($0)
        }
        report.truncated = report.truncated || closure.truncated
        lastOpenReport = report
        status = "open all includes: " + report.summary
        FlashTeXLog.write("project: " + status)
        return outcomes
    }

    // MARK: open

    /// Opens the document an `\input`/`\include` argument refers to, trying
    /// the rooted candidates in TeX order (`name.tex`, then `name`): an open
    /// member wins, else the first candidate that exists.
    func openInclude(_ argument: String, role: ProjectDocument.Role? = nil) async -> OpenOutcome {
        let model = model // unowned: its window may close while the disk is read
        let candidates: [String]
        do { candidates = try ProjectIncludes.candidates(for: argument) }
        catch { return note(.refused("\(argument): \(error)")) }
        if let open = candidates.first(where: isOpen) { return .alreadyOpen(path: open) }
        let role = role ?? .included(from: entryPath)
        var last: OpenOutcome = .refused("\(argument): no candidate")
        for candidate in candidates {
            if let root = projectRoot, case .file(let url) = Self.rootedFile(candidate, under: root),
               !FileManager.default.fileExists(atPath: url.path) {
                last = .refused("cannot open \(candidate): no such file under the project folder")
                continue
            }
            last = await openDocument(candidate, role: role)
            if case .refused = last { continue }
            return last
        }
        return note(last)
    }

    /// Opens a rooted document into the project from disk under the project
    /// root. Appends to `ShellModel.documents` (entry stays
    /// first; open order is stable) and records the dirty baseline.
    func openDocument(_ rawPath: String, role: ProjectDocument.Role = .opened) async -> OpenOutcome {
        let model = model // unowned: its window may close while the disk is read
        prune()
        let path: String
        do { path = try ProjectIncludes.normalize(rawPath) }
        catch { return note(.refused("\(rawPath): \(error)")) }
        if isOpen(path) { return .alreadyOpen(path: path) }
        guard let root = projectRoot else {
            return note(.refused("cannot open \(path): the main file is not saved yet, so there is no project folder"))
        }
        // Read off the main thread (FileWork.swift); nothing changes until it is here.
        let generation = model.projectGeneration
        let read = await model.fileWork.run("Opening \((path as NSString).lastPathComponent)…", helper: model.files.helperCommand) { _ in
            Self.memberOnDisk(path, under: root)
        }
        guard let read else { return note(.refused("stopped opening \(path)")) }
        guard model.projectGeneration == generation, projectRoot == root else { return note(.refused("cannot open \(path): the project was closed")) }
        if isOpen(path) { return .alreadyOpen(path: path) } // asked for twice
        switch read {
        case .success(let file):
            insert(path: path, text: file.text, role: role, origin: .disk, diskSHA256: file.sha256)
            return note(.opened(path: path))
        case .failure(let f): return note(.refused("cannot open \(path): \(f.why)"))
        }
    }

    /// Opens a package input that has no file under the project root — a
    /// `texinputs/<i>/…` mount of a manifest directory outside the root, or
    /// a `packages/<name>/…` file resolved from a library or the cache —
    /// as a read-only member showing `text`, `source` saying where it
    /// really lives (`readOnlyNote(for:)`; the editor refuses typing). Go
    /// to Definition into such a file and a Problems row pointing into it
    /// land here (ShellModel+PackageNavigation.swift).
    func openVirtual(_ path: String, text: String, source: String) -> OpenOutcome {
        prune()
        if isOpen(path) { return .alreadyOpen(path: path) }
        insert(path: path, text: text, role: .opened, origin: .virtual(source: source), diskSHA256: nil)
        return note(.opened(path: path))
    }

    /// Why `path` cannot be edited: it is a virtual package input
    /// (`Origin.virtual`), with where it comes from. Nil for every ordinary
    /// member.
    func readOnlyNote(for path: String) -> String? {
        guard case .virtual(let source)? = origins[path] else { return nil }
        return "\(ProjectManifest.packageDisplayName(path)) comes from \(source) — shown read-only; the compiler reads it from there"
    }

    /// The project file `path`, when it is one that can be opened.
    nonisolated private static func memberOnDisk(_ path: String, under root: URL) -> Result<(text: String, sha256: String), ProjectManifest.Failure> {
        let url: URL
        switch rootedFile(path, under: root) {
        case .file(let u): url = u
        case .refused(let why): return .failure(.init(why))
        }
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path) else {
            return .failure(.init("no such file under \(root.path)"))
        }
        if let size = attrs[.size] as? Int, size > ProjectIncludes.maxDocumentBytes {
            return .failure(.init("\(size) bytes exceeds the \(ProjectIncludes.maxDocumentBytes)-byte document limit"))
        }
        guard let data = try? Data(contentsOf: url), let text = String(exactUTF8: data) else {
            return .failure(.init("not readable as UTF-8"))
        }
        return .success((text, SourceDigest.sha256Hex(text)))
    }

    private func insert(path: String, text: String, role: ProjectDocument.Role, origin: ProjectDocument.Origin, diskSHA256: String?) {
        model.documents.append(.init(path: path, text: text))
        roles[path] = role
        origins[path] = origin
        baselines[path] = text
        diskBaselines[path] = diskSHA256
        saving[path] = nil
        saveConflicts[path] = nil // a fresh disk baseline supersedes it
        if origin == .disk, carets[path] == nil, let root = projectRoot, let place = model.windows?.places?[root.appendingPathComponent(path)] {
            carets[path] = NSRange(location: place.caret(in: text), length: 0) // where you left it (ReadingPlaces.swift)
        }
        detachedBuffers.removeValue(forKey: path)
        model.log("project: opened \(path) (\(text.utf8.count) bytes, \(origin)) — \(model.documents.count) documents")
        // Unsaved text kept for this member by an earlier session or detach is
        // offered (DirtySnapshots.swift), never applied over the opened text.
        if let root = projectRoot, let offered = model.offerDirtySnapshot(for: root.appendingPathComponent(path), currentText: text) {
            status = "opened \(path); unsaved text from before is available (\(offered.reason))"
        }
        // What it was before any edit made here (VersionHistorySheet.swift).
        if origin == .disk, let root = projectRoot, readOnlyNote(for: path) == nil {
            model.noteVersion(url: root.appendingPathComponent(path), text: text)
        }
        armMemberWatchers()
    }

    // MARK: open members changed on disk (#2754)

    /// One watcher per open member file (the entry has its own, in
    /// DocumentFiles): a clean member reloads in place when its file changes
    /// on disk, as the entry does. Members had none, so a `git checkout` or
    /// another editor left their tabs, and the compile, on the old text.
    /// The last rename or move stopped only for captures it could not read.
    @ObservationIgnored var unreadableCaptures = false
    @ObservationIgnored private var memberWatchers: [String: DocumentWatcher] = [:]
    /// `path`'s text on disk, when it is a readable UTF-8 file of the project.
    func diskText(of path: String) -> String? {
        guard let root = projectRoot, case .file(let url) = Self.rootedFile(path, under: root),
              let data = try? Data(contentsOf: url) else { return nil }
        return String(exactUTF8: data)
    }

    /// Paths an open member watcher covers (tests).
    var memberWatchedPaths: Set<String> { Set(memberWatchers.keys) }

    func armMemberWatchers() {
        var current: [String: URL] = [:]
        if let root = projectRoot, !model.engineV3.ended {
            for doc in model.documents where doc.path != entryPath && readOnlyNote(for: doc.path) == nil {
                if case .file(let url) = Self.rootedFile(doc.path, under: root) { current[doc.path] = url }
            }
        }
        for path in memberWatchers.keys where current[path] == nil { memberWatchers.removeValue(forKey: path)?.stop() }
        for (path, url) in current where memberWatchers[path]?.url != url {
            let watcher = memberWatchers[path] ?? DocumentWatcher()
            watcher.onChange = { [weak self] in self?.memberChangedOnDisk(path) }
            watcher.onRenamed = { [weak self] to in self?.memberRenamedOnDisk(path, to: to) }
            watcher.watch(url)
            memberWatchers[path] = watcher
        }
    }

    /// `path`'s file was renamed outside the app (`mv c.tex c2.tex`) to
    /// `to`, still under the project root: the tab follows it, as the entry
    /// does (#2772: it was reported deleted and autosave paused), unsaved
    /// edits and all. Every open document's `\input`/`\include` of it is
    /// rewritten (one undoable edit each, no tab switch); one that cannot be
    /// is named in the note as including a missing file.
    @discardableResult
    func memberRenamedOnDisk(_ path: String, to: URL) -> Bool {
        guard path != entryPath, let root = projectRoot, isOpen(path) else { return false }
        let prefix = root.resolvingSymlinksInPath().standardizedFileURL.path + "/"
        let target = to.resolvingSymlinksInPath().standardizedFileURL.path
        guard target.hasPrefix(prefix) else { return false } // moved out of the project: reported as gone
        let newPath = String(target.dropFirst(prefix.count))
        guard newPath != path, !isOpen(newPath), case .file = Self.rootedFile(newPath, under: root) else { return false }
        followRename(path, to: newPath)
        let edits = ReferenceRewrite.plan(oldPath: path, newPath: newPath, documents: model.documents)
        let here = edits.filter { edit in
            guard let plan = edit.fileEdits(in: model.documents, at: edit.path) else { return false }
            return model.editOpenDocument(plan, actionName: "Update References") == nil
        }.map(\.path)
        let elsewhere = Set(edits.map(\.path)).subtracting(here).sorted()
        status = "\(path) was renamed to \(newPath) on disk; its tab follows it"
            + (here.isEmpty ? "" : "; the reference in \(here.joined(separator: ", ")) is updated")
            + (elsewhere.isEmpty ? "" : "; \(elsewhere.joined(separator: ", ")) still include\(elsewhere.count == 1 ? "s" : "") \(path), now a missing file")
        model.captureNote = status.prefix(1).uppercased() + status.dropFirst() + "."
        FlashTeXLog.write("project: " + status)
        return true
    }

    /// `path`'s file changed on disk: with no unsaved edits its buffer and
    /// baseline become the disk text (no tab switch) and the engine compiles;
    /// with unsaved edits nothing changes here (saving it reports the
    /// conflict). True when the buffer was replaced.
    @discardableResult
    func memberChangedOnDisk(_ path: String) -> Bool {
        if model.isComposing(path) { // edited, if it is not cancelled
            model.afterComposition(in: path) { [weak self] in self?.memberChangedOnDisk(path) }
            return false
        }
        guard path != entryPath, !isDirty(path), readOnlyNote(for: path) == nil, let root = projectRoot,
              let i = model.documents.firstIndex(where: { $0.path == path }),
              case .file(let url) = Self.rootedFile(path, under: root),
              memberWatchers[path]?.url == url, // a watcher from a project replaced since does nothing
              let size = (try? FileManager.default.attributesOfItem(atPath: url.path))?[.size] as? Int,
              size <= ProjectIncludes.maxDocumentBytes,
              let data = try? Data(contentsOf: url), let disk = String(exactUTF8: data) else { return false }
        let ours = saving.removeValue(forKey: path)?.sameBytes(as: disk) == true
        diskBaselines[path] = SourceDigest.sha256Hex(data)
        // By bytes: the same letters composed differently are another file.
        guard !disk.sameBytes(as: model.documents[i].text) else { return false } // our own save, or a touch
        baselines[path] = disk
        saveConflicts[path] = nil
        if ours { // a save still out; its edit was undone since, which is the newer text
            model.scheduleAutosave()
            return false
        }
        if model.activePath == path { model.updateActiveText(disk) } else { model.documents[i].text = disk }
        status = "reloaded \(path): it changed on disk and had no unsaved edits"
        model.captureNote = "Reloaded \(path): it changed on disk and had no unsaved edits."
        FlashTeXLog.write("project: " + status)
        if model.activePath != path { recompileSoon() } // the active one compiles as an edit
        return true
    }

    // MARK: detach

    /// The tab that shows when `path`'s closes: the one after it, else the one before.
    private func neighbour(of path: String) -> String {
        let paths = model.documents.map(\.path)
        guard let i = paths.firstIndex(of: path) else { return entryPath }
        return paths.indices.contains(i + 1) ? paths[i + 1] : i > 0 ? paths[i - 1] : entryPath
    }

    /// Removes a non-entry document from the project. Unsaved edits are kept
    /// in `detachedBuffers` (never lost silently) but the detach is refused
    /// unless `discardingEdits` says so.
    func detachDocument(_ path: String, discardingEdits: Bool = false) async -> DetachOutcome {
        let model = model // unowned: its window may close while the disk is read
        prune()
        guard path != entryPath else { return note(.refused("cannot detach the main file \(path)")) }
        guard let doc = model.documents.first(where: { $0.path == path }) else { return note(.refused("\(path) is not open")) }
        if isDirty(path), !discardingEdits {
            return note(.refused("\(path) has unsaved edits; save or discard them before closing it"))
        }
        if model.activePath == path, case .refused(let why) = switchDocument(to: neighbour(of: path), passive: true) {
            return note(.refused("cannot detach \(path): \(why)"))
        }
        if isDirty(path) {
            detachedBuffers[path] = doc.text
            // Session memory plus a durable snapshot.
            if let url = projectRoot?.appendingPathComponent(path),
               model.preserveDirtyText(doc.text, at: url, reason: "detached from the project with unsaved edits") != nil {
                model.dirtySnapshots.removeRunning(for: url) // an older state of the same text
            }
        }
        model.windows?.places?.noteClosing(path, text: doc.text, in: model)
        model.documents.removeAll { $0.path == path }
        model.editorDocumentIDs.close(path)
        armMemberWatchers()
        roles.removeValue(forKey: path); origins.removeValue(forKey: path); baselines.removeValue(forKey: path)
        carets.removeValue(forKey: path); diskBaselines.removeValue(forKey: path); saving.removeValue(forKey: path)
        if model.anchor?.path == path { model.anchor = nil }
        model.log("project: detached \(path) — \(model.documents.count) documents")
        // The file is an unopened input now: watched like one, and the engine
        // reads it from disk again (a compile walks and relinks it; #2738).
        armImplicitWatchers()
        model.implicitFilesChanged()
        return note(.detached(path: path), extra: " (" + Self.detachScopeNote + ")")
    }

    // MARK: editor switch

    /// Makes `path` the editor document. The outgoing document's caret and
    /// selection are remembered; the incoming one's are restored (clamped to
    /// its current text, on a scalar boundary), via `ShellModel.selection` so
    /// the editor applies them once its text is swapped. Refused while a
    /// capture insertion is still pending in the editor: it carries no
    /// document check and would be applied to the wrong buffer. Shows a hidden
    /// editor, unless the app switches by itself (`passive`: a save or reload
    /// passing through another file, a closed tab).
    @discardableResult
    func switchDocument(to path: String, passive: Bool = false, keepsKeyboard: Bool = false) -> SwitchOutcome {
        prune()
        guard path != model.activePath else {
            if !passive { model.revealEditor(keyboard: !keepsKeyboard) }
            return .unchanged
        }
        guard isOpen(path) else { return .refused("\(path) is not open") }
        if let pending = model.pendingEdit {
            return .refused("a capture insertion into \(pending.path) is still pending; try again in a moment")
        }
        let outgoing = model.activePath
        rememberCaret(for: outgoing)
        model.activePath = path
        let text = model.activeText
        let restored = Self.clamp(carets[path] ?? NSRange(location: 0, length: 0), to: text)
        model.caretUTF16 = restored.location
        model.caretLengthUTF16 = restored.length
        model.selection = .init(path: path, nsRange: restored, token: (model.selection?.token ?? 0) + 1, restores: true, passive: passive, keepsKeyboard: keepsKeyboard)
        status = "editing \(path)"
        return .switched(to: path, restoredCaret: restored)
    }

    /// Records the caret/selection currently shown for `path`.
    func rememberCaret(for path: String) {
        guard isOpen(path) else { return }
        carets[path] = NSRange(location: model.caretUTF16, length: model.caretLengthUTF16)
    }

    /// `activePath` is also switched directly by navigation (a span in another
    /// document, ⌘⇧D, diagnostics stepping). Observation fires before the
    /// change, while the caret still belongs to the outgoing document: record
    /// it so a later user switch back restores it.
    private func armActivePathTracking() {
        guard !armed else { return }
        armed = true
        withObservationTracking { [weak self] in
            guard let self else { return }
            _ = self.model.activePath
        } onChange: { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.armed = false
                self.rememberCaret(for: self.model.activePath)
                self.armActivePathTracking()
            }
        }
    }

    /// Clamps a remembered UTF-16 range to `text` and moves its ends off a
    /// surrogate split; the caret alone when the range no longer fits.
    static func clamp(_ range: NSRange, to text: String) -> NSRange {
        let ns = text as NSString
        func boundary(_ i: Int) -> Int {
            var i = min(max(0, i), ns.length)
            if i > 0, i < ns.length, UTF16.isTrailSurrogate(ns.character(at: i)), UTF16.isLeadSurrogate(ns.character(at: i - 1)) { i -= 1 }
            return i
        }
        let start = boundary(range.location)
        let end = boundary(range.location + range.length)
        return end > start ? NSRange(location: start, length: end - start) : NSRange(location: start, length: 0)
    }

    // MARK: save (non-entry documents)

    /// Saves a non-entry member to its rooted file through the file layer's
    /// compare-and-replace (bounded helper wait inside); the entry document
    /// keeps `ShellModel.saveTex`. Nothing is written on a conflict; the
    /// buffer and baseline are kept. Synchronous, so flows that cannot
    /// suspend (quit) use it as well as Save.
    @discardableResult
    func saveDocumentNow(_ path: String) -> SaveOutcome {
        prune()
        model.files.settleBackgroundSaves() // an autosave in flight may be about to move the baseline
        guard path != entryPath else { return .failed("\(path) is the main file; choose File › Save") }
        if let why = readOnlyNote(for: path) { return .failed(why) }
        guard let doc = model.documents.first(where: { $0.path == path }) else { return .failed("\(path) is not open") }
        guard let root = projectRoot else { return .failed("no project folder") }
        let url = root.appendingPathComponent(path)
        let text = doc.text
        let expectedDisk = diskBaselines[path] ?? nil
        let expected: ProjectFilesV1.Expected = expectedDisk.map { .hash($0) } ?? .newFile
        saving[path] = text
        return applySave(model.files.save(url, text: text, expected: expected, force: false, recordsState: false), path: path, url: url, text: text)
    }

    /// The timed autosave of a member: `saveDocumentNow`, made off the main
    /// thread (`DocumentFilesState.saveInBackground`); the outcome is
    /// applied on main when it comes, unless the member was closed or
    /// renamed, or another project opened, meanwhile. Returns whether a save
    /// was started; `completion` gets the outcome once applied (nil: not applied).
    @discardableResult
    func saveDocumentInBackground(_ path: String, completion: @escaping @MainActor (SaveOutcome?) -> Void = { _ in }) -> Bool {
        prune()
        guard path != entryPath, readOnlyNote(for: path) == nil, let doc = model.documents.first(where: { $0.path == path }),
              let root = projectRoot else { return false }
        let url = root.appendingPathComponent(path)
        guard !model.files.backgroundSaveInFlight(for: url) else { return false }
        let text = doc.text
        let expectedDisk = diskBaselines[path] ?? nil
        let expected: ProjectFilesV1.Expected = expectedDisk.map { .hash($0) } ?? .newFile
        let generation = model.projectGeneration
        saving[path] = text
        model.files.saveInBackground(url, text: text, expectation: { expected }, recordsState: false) { [weak self] result in
            guard let self, model.projectGeneration == generation, projectRoot == root, isOpen(path) else { return completion(nil) }
            completion(applySave(result, path: path, url: url, text: text))
        }
        return true
    }

    /// What a save of member `path`'s `text` to `url` did (`saveDocumentNow`, the background autosave).
    private func applySave(_ result: DocumentFilesState.SaveResult, path: String, url: URL, text: String) -> SaveOutcome {
        switch result {
        case .saved(let sha):
            saving[path] = nil
            baselines[path] = text
            diskBaselines[path] = sha
            saveConflicts[path] = nil
            model.snapshotSaved(url: url, text: text)
            return noteSave(.saved(path: path, sha256: sha))
        case .conflict(let c):
            saving[path] = nil
            saveConflicts[path] = c
            // The buffer now (a background save's `text` may be older: typed on while it was out).
            let current = model.documents.first(where: { $0.path == path })?.text ?? text
            model.preserveDirtyText(current, at: url, reason: "save refused: file changed on disk", stillOpen: true)
            return noteSave(.conflict(c))
        case .failed(let why):
            model.keepUnsavedText(model.documents.first(where: { $0.path == path })?.text ?? text, at: url)
            return noteSave(.failed(why))
        }
    }

    /// Resolves `path`'s on-disk conflict by writing its buffer over whatever
    /// the file holds now (the entry's `overwriteOnDisk`, per member). Only
    /// after an explicit user decision; never called automatically.
    @discardableResult
    func overwriteDocumentOnDisk(_ path: String) -> SaveOutcome {
        prune()
        guard path != entryPath else { return .failed("\(path) is the main file; choose File › Resolve On-Disk Conflict…") }
        if let why = readOnlyNote(for: path) { return .failed(why) }
        guard let doc = model.documents.first(where: { $0.path == path }) else { return .failed("\(path) is not open") }
        guard let root = projectRoot else { return .failed("no project folder") }
        let url = root.appendingPathComponent(path)
        switch model.files.save(url, text: doc.text, expected: .any, force: true, recordsState: false) {
        case .saved(let sha):
            baselines[path] = doc.text
            diskBaselines[path] = sha
            saveConflicts[path] = nil
            model.snapshotSaved(url: url, text: doc.text)
            return noteSave(.saved(path: path, sha256: sha))
        case .conflict(let c):
            saveConflicts[path] = c
            return noteSave(.conflict(c))
        case .failed(let why):
            return noteSave(.failed(why))
        }
    }

    /// Resolves `path`'s on-disk conflict the other way: the buffer becomes
    /// the file's text and baseline. Unsaved edits are kept durably first
    /// (File > Restore Unsaved Snapshot…); when they cannot be kept nothing
    /// is replaced. Switches to `path` (the editor shows the reloaded text).
    /// Returns nil on success, else why nothing was reloaded.
    /// `found`: what is on disk, read already (`reloadDocumentInBackground`).
    func reloadDocumentFromDisk(_ path: String, found: (text: String, sha256: String)? = nil) -> String? {
        prune()
        guard path != entryPath else { return "\(path) is the main file; choose File › Reload from Disk…" }
        if let why = readOnlyNote(for: path) { return why }
        // Committed after the reload, it would bring the old text back with it.
        if model.isComposing(path) { return "a character is still being composed in it; finish it, then reload" }
        guard let doc = model.documents.first(where: { $0.path == path }) else { return "\(path) is not open" }
        guard let root = projectRoot else { return "no project folder" }
        let url: URL
        switch Self.rootedFile(path, under: root) {
        case .file(let u): url = u
        case .refused(let why): return "cannot reload \(path): \(why)"
        }
        let disk: String, sha256: String
        switch found.map(Result.success) ?? Self.memberOnDisk(path, under: root) {
        case .success(let file): (disk, sha256) = file
        case .failure(let f): return "cannot reload \(path): \(f.why)"
        }
        let wasDirty = isDirty(path)
        if wasDirty, case .failed(let why) = model.preserveDiscardedText(doc.text, at: url, reason: "discarded by a reload of \(path) from disk") {
            return "not reloaded: the unsaved edits to \(path) could not be kept (\(why))"
        }
        if wasDirty { model.dirtySnapshots.removeRunning(for: url) } // an older state of the text just kept
        if model.activePath != path, case .refused(let why) = switchDocument(to: path, passive: true) { return "cannot reload \(path): \(why)" }
        // The baseline first: the buffer that arrives is then clean.
        baselines[path] = disk
        diskBaselines[path] = sha256
        saveConflicts[path] = nil
        model.updateActiveText(disk)
        // A member has no session buffer to restore (the entry's Edit ›
        // Restore Discarded Text): its discarded edits are offered right
        // away, so File › Restore Unsaved Snapshot… brings them back (#2786).
        if wasDirty { model.offerDirtySnapshot(for: url, currentText: disk) }
        status = "reloaded \(path) from disk (\(disk.utf8.count) bytes)"
        FlashTeXLog.write("project: " + status)
        return nil
    }

    /// `reloadDocumentFromDisk`, with the file read off the main thread
    /// (FileWork.swift), and read again once `ask` has shown what would
    /// change. What is typed meanwhile is never replaced.
    func reloadDocumentInBackground(_ path: String, ask: ((_ disk: String) -> Bool)? = nil) async {
        let model = model // unowned: its window may close while the disk is read
        guard let root = projectRoot, !model.fileWork.isReloading else { return }
        model.fileWork.isReloading = true
        // An autosave due meanwhile would write over the version asked for.
        defer { model.fileWork.isReloading = false; model.autosaveWhatIsLeft() }
        let name = (path as NSString).lastPathComponent
        func read() async -> (text: String, sha256: String)? {
            let revision = model.editorRevision, generation = model.projectGeneration
            await model.saveSettled(of: path)
            let found = await model.fileWork.run("Reading \(name) from disk…", helper: model.files.helperCommand) { _ in Self.memberOnDisk(path, under: root) }
            guard let found else { model.captureNote = "Stopped reloading \(name)."; return nil }
            guard model.projectGeneration == generation, isOpen(path), !model.engineV3.ended else { return nil }
            guard model.activePath == path, model.editorRevision == revision else {
                model.captureNote = "\(name) was not reloaded: the text here changed, or you went to another tab, while it was being read."
                return nil
            }
            switch found {
            case .success(let file): return file
            case .failure(let f): model.captureNote = "Reload of \(path) refused: \(f.why)"; return nil
            }
        }
        if ask == nil { model.cancelPendingAutosave() }
        guard var file = await read() else { return }
        if let ask {
            guard ask(file.text) else { return }
            model.cancelPendingAutosave()
            guard let again = await read() else { return }
            guard again.sha256 == file.sha256 else { model.captureNote = "\(name) changed again on disk, so it was not reloaded. Reload it to see the change."; return }
            file = again
        }
        model.captureNote = reloadDocumentFromDisk(path, found: file).map { "Reload of \(path) refused: \($0)" } ?? "Reloaded \(path) from disk"
    }

    private func noteSave(_ outcome: SaveOutcome) -> SaveOutcome {
        status = switch outcome {
        case .saved(let p, let sha): "saved \(p) (sha256 \(sha.prefix(12)))"
        case .conflict(let c): c.summary
        case .failed(let why): "save failed: \(why)"
        }
        FlashTeXLog.write("project: " + status)
        return outcome
    }

    // MARK: rooted files

    enum Rooted: Equatable { case file(URL), refused(String) }

    /// `<root>/<path>` when every component stays under `root` with no
    /// symlink on the way (the same refusal the rooted helper applies).
    nonisolated static func rootedFile(_ path: String, under root: URL) -> Rooted {
        let rootResolved = root.resolvingSymlinksInPath().standardizedFileURL
        var url = rootResolved
        let fm = FileManager.default
        for segment in path.split(separator: "/") {
            url.appendPathComponent(String(segment))
            if let type = (try? fm.attributesOfItem(atPath: url.path))?[.type] as? FileAttributeType, type == .typeSymbolicLink {
                return .refused("\(url.lastPathComponent) is a symbolic link")
            }
        }
        let resolved = url.resolvingSymlinksInPath().standardizedFileURL
        guard resolved.path == rootResolved.path || resolved.path.hasPrefix(rootResolved.path + "/") else {
            return .refused("\(path) resolves outside the project folder")
        }
        return .file(url)
    }

    // MARK: status

    @discardableResult
    private func note<T>(_ outcome: T, extra: String = "") -> T {
        let line: String = switch outcome {
        case let o as OpenOutcome:
            switch o {
            case .opened(let p): "opened \(p)\(extra)"
            case .alreadyOpen(let p): "\(p) is already open"
            case .refused(let why): why
            }
        case let o as DetachOutcome:
            switch o {
            case .detached(let p): "detached \(p)\(extra)"
            case .refused(let why): why
            }
        default: "\(outcome)"
        }
        status = line
        FlashTeXLog.write("project: " + line)
        return outcome
    }
}

// MARK: - model attachment

extension ShellModel {
    private static var projectKey = 0
    /// Multi-file project state (see `ProjectDocuments`).
    var project: ProjectDocuments {
        if let existing = objc_getAssociatedObject(self, &Self.projectKey) as? ProjectDocuments { return existing }
        let state = ProjectDocuments(model: self)
        objc_setAssociatedObject(self, &Self.projectKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }
}
