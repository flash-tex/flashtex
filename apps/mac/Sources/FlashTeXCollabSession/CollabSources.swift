import FlashTeXCollabCore
import Foundation
#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

/// The project's text sources in a session: which files they are, what the
/// host's folder holds now, and what of that changed since the last look
/// (collab-v1 §7.8). Platform-free; every path is walked without following
/// a link (`CollabBlobFiles`).
public enum CollabSources {
    /// Sources shared in a session. Never `.toml`: `flashtex.toml` decides
    /// package sources and fetching, fonts and the engine, and is the
    /// host's own for the session (a guest must not make the host fetch
    /// code); `texpand.toml` is per user too.
    public static let extensions: Set<String> = ["tex", "sty", "cls", "bib", "bst", "txt", "ltx", "dtx", "ins", "cfg", "def", "clo",
                                                 "bbx", "cbx", "lbx"]

    /// The segments of `path` when its text may name a shared source:
    /// `FileMap.isValidPath`, no segment starting with `.`, a text-source
    /// extension. Nil otherwise.
    public static func safeParts(_ path: String) -> [String]? {
        guard FileMap.isValidPath(path) else { return nil }
        let parts = path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard !parts.contains(where: { $0.hasPrefix(".") }), extensions.contains(CollabBlobs.pathExtension(path)) else { return nil }
        return parts
    }

    /// A source in the host's folder.
    public struct Seen: Equatable, Sendable {
        public var path: String
        public var identity: CollabBlobFiles.Identity
        /// Its text; nil when it is the file `previous` had there, or cannot
        /// be read as UTF-8 within the size limit.
        public var text: String?

        public init(path: String, identity: CollabBlobFiles.Identity, text: String?) {
            self.path = path; self.identity = identity; self.text = text
        }
    }

    public struct Scan: Equatable, Sendable {
        public var files: [Seen] = []
        /// The walk did not reach everything: what it did not see may be there.
        public var truncated = false

        public init(files: [Seen] = [], truncated: Bool = false) { self.files = files; self.truncated = truncated }
    }

    /// The sources under `rootFD`, in path order, and those `known` (shared
    /// already) that the walk does not reach: a shared file is only missing
    /// when it is not at its path. Only files that are not what `previous`
    /// says are read. Off the main thread.
    public static func scan(rootFD: Int32, known: [String] = [], previous: [String: CollabBlobFiles.Identity] = [:],
                            limits: CollabBlobs.Limits = .init(), maxFileBytes: Int = CollabLimits.maxDocumentBytes) -> Scan {
        var out = Scan()
        var keys = Set<String>()
        func see(_ path: String, _ st: stat) {
            guard let parts = safeParts(path) else { return }
            keys.insert(CollabBlobs.foldedKey(path))
            let identity = CollabBlobFiles.Identity(st)
            guard previous[path] != identity,
                  let (bytes, now) = CollabBlobFiles.readWhole(rootFD: rootFD, parts: parts, maxBytes: maxFileBytes) else {
                out.files.append(Seen(path: path, identity: identity, text: nil))
                return
            }
            let text = String(decoding: bytes, as: UTF8.self)
            out.files.append(Seen(path: path, identity: now, text: text.utf8.elementsEqual(bytes) ? text : nil))
        }
        out.truncated = CollabBlobFiles.walk(rootFD: rootFD, limits: limits, found: see)
        // Not one whose name now differs in case alone: that is a rename.
        for path in known where !keys.contains(CollabBlobs.foldedKey(path)) {
            guard let parts = safeParts(path), let (fd, st) = CollabBlobFiles.openRegular(rootFD, parts) else { continue }
            close(fd)
            see(path, st)
        }
        out.files.sort { Array($0.path.utf8).lexicographicallyPrecedes(Array($1.path.utf8)) }
        return out
    }

    /// What is at `path` now, or nil: no regular file reached without a link.
    public static func identity(rootFD: Int32, path: String) -> CollabBlobFiles.Identity? {
        guard let parts = safeParts(path), let (fd, st) = CollabBlobFiles.openRegular(rootFD, parts) else { return nil }
        close(fd)
        return CollabBlobFiles.Identity(st)
    }

    /// Removes the source at `path` (a guest's copy) if it is a regular file
    /// reached without a link. True if it is gone.
    @discardableResult
    public static func remove(rootFD: Int32, path: String) -> Bool {
        guard let parts = safeParts(path), let name = parts.last else { return false }
        guard let dir = try? CollabBlobFiles.folder(rootFD, parts, create: false) else { return true }
        defer { close(dir) }
        var st = stat()
        guard fstatat(dir, name, &st, AT_SYMLINK_NOFOLLOW) == 0 else { return errno == ENOENT }
        guard CollabBlobFiles.kind(st) == CollabBlobFiles.regular else { return false }
        return unlinkat(dir, name, 0) == 0
    }

    /// Renames sources (a guest's copy) all at once, so that two files can
    /// swap names: each goes to a hidden name in its folder first. Nothing
    /// is replaced: a file whose new name is taken, is not a source's or is
    /// reached through a link goes back. Returns the ones that moved, by
    /// their place in `moves`.
    public static func rename(rootFD: Int32, _ moves: [(from: String, to: String)]) -> Set<Int> {
        var waiting: [(index: Int, dir: Int32, temp: String, name: String)] = []
        defer { for w in waiting { close(w.dir) } }
        for (i, move) in moves.enumerated() {
            guard let parts = safeParts(move.from), let name = parts.last, safeParts(move.to) != nil,
                  let dir = try? CollabBlobFiles.folder(rootFD, parts, create: false) else { continue }
            var st = stat()
            let temp = ".\(name).liveshare-\(UUID().uuidString)"
            guard fstatat(dir, name, &st, AT_SYMLINK_NOFOLLOW) == 0, CollabBlobFiles.kind(st) == CollabBlobFiles.regular,
                  renameat(dir, name, dir, temp) == 0 else { close(dir); continue }
            waiting.append((i, dir, temp, name))
        }
        var done = Set<Int>()
        for w in waiting {
            var st = stat()
            if let parts = safeParts(moves[w.index].to), let name = parts.last,
               let dir = try? CollabBlobFiles.folder(rootFD, parts, create: true) {
                defer { close(dir) }
                if fstatat(dir, name, &st, AT_SYMLINK_NOFOLLOW) != 0, errno == ENOENT, renameat(w.dir, w.temp, dir, name) == 0 {
                    done.insert(w.index)
                    continue
                }
            }
            if fstatat(w.dir, w.name, &st, AT_SYMLINK_NOFOLLOW) != 0, errno == ENOENT { renameat(w.dir, w.temp, w.dir, w.name) }
        }
        return done
    }
}

/// What the host's folder holds against what its session shares: told a
/// scan, it says what the session must do to follow (§7.8). Pure.
public struct CollabSourceTracker {
    public enum Change: Equatable {
        case renamed(FileID, to: String)
        case removed(FileID)
        case added(path: String, text: String)
        /// Shared before at this path, and there again.
        case restored(FileID, path: String, text: String)
        /// Written by something else than the session.
        case edited(FileID, text: String)
    }

    /// Many programs save by removing the file and writing another: one is
    /// only taken for deleted once it has been missing this long (seconds).
    public static let settle: TimeInterval = 1

    private struct File {
        var path: String
        var identity: CollabBlobFiles.Identity?
    }

    private var files: [FileID: File] = [:]
    private var gone: [String: FileID] = [:]
    /// Shared files the last scan did not find, and since when.
    private var missing: [FileID: TimeInterval] = [:]
    /// An open file seems renamed and the app has not said so yet.
    private var awaitingApp = false
    private var leftOut: Set<String> = []

    public init(_ shared: [FileID: String] = [:]) { files = shared.mapValues { File(path: $0, identity: nil) } }

    /// The paths shared now.
    public var paths: [String] { files.values.map(\.path) }

    /// The files at their paths, as the last scan saw them.
    public var identities: [String: CollabBlobFiles.Identity] {
        Dictionary(files.values.compactMap { f in f.identity.map { (f.path, $0) } }, uniquingKeysWith: { a, _ in a })
    }

    /// Whether time alone can change the answer: something is missing that
    /// was not missing long enough to say what became of it.
    public func isUnsettled(open: Set<FileID>) -> Bool { awaitingApp || missing.keys.contains { !open.contains($0) } }

    /// The app itself renamed a shared file.
    public mutating func renamed(_ file: FileID, to path: String) {
        files[file]?.path = path
        missing[file] = nil
    }

    /// The session stopped sharing `file`, whatever the disk says.
    public mutating func forget(_ file: FileID) {
        files[file] = nil
        missing[file] = nil
    }

    /// `added`'s file now has an id.
    public mutating func shared(_ file: FileID, path: String, identity: CollabBlobFiles.Identity?) {
        files[file] = File(path: path, identity: identity)
        gone = gone.filter { $0.value != file }
    }

    /// `added`'s file cannot be shared: it is not offered again. True the
    /// first time.
    public mutating func leaveOut(_ path: String) -> Bool { leftOut.insert(path).inserted }

    /// What happened, in the order to follow it. `text`: the session's text
    /// of a file. `open`: files whose buffer is open in the editor or that
    /// have a write waiting. Their text on disk, their renames and their
    /// deletion are the app's business; it says so with `renamed`. `now`:
    /// seconds on any steady clock.
    public mutating func follow(_ scan: CollabSources.Scan, open: Set<FileID>, now: TimeInterval, text: (FileID) -> String?) -> [Change] {
        // Byte for byte: String's == takes two normalisations for equal.
        func differs(_ t: String, _ id: FileID) -> Bool { !(text(id).map { $0.utf8.elementsEqual(t.utf8) } ?? false) }
        var edits: [Change] = [], renames: [Change] = [], removals: [Change] = [], additions: [Change] = []
        var unseen = scan.files
        func take(_ match: (CollabSources.Seen) -> Bool) -> CollabSources.Seen? {
            unseen.firstIndex(where: match).map { unseen.remove(at: $0) }
        }
        var lost: [FileID] = []
        for id in files.keys.sorted() {
            guard let f = files[id] else { continue }
            guard let s = take({ $0.path == f.path }) else { lost.append(id); continue }
            if s.identity != f.identity, !open.contains(id) {
                if let t = s.text, differs(t, id) { edits.append(.edited(id, text: t)) }
                files[id]?.identity = s.identity
            }
        }
        // Renamed: the same file under another name, or its only copy.
        awaitingApp = false
        var still: [FileID: TimeInterval] = [:]
        for id in lost {
            guard let f = files[id] else { continue }
            let since = missing[id] ?? now
            func isSame(_ s: CollabSources.Seen) -> Bool {
                f.identity.map { $0.device == s.identity.device && $0.inode == s.identity.inode } ?? false
            }
            if open.contains(id) {
                still[id] = since
                // Its tab follows in a moment; until then the new name is
                // not another file.
                if now - since < Self.settle, take(isSame) != nil { awaitingApp = true }
                continue
            }
            var to = take(isSame)
            if to == nil, let t = text(id), !t.isEmpty {
                func isCopy(_ s: CollabSources.Seen) -> Bool { s.text.map { $0.utf8.elementsEqual(t.utf8) } ?? false }
                if unseen.filter(isCopy).count == 1 { to = take(isCopy) }
            }
            if let to {
                files[id] = File(path: to.path, identity: to.identity)
                renames.append(.renamed(id, to: to.path))
                if let t = to.text, differs(t, id) { edits.append(.edited(id, text: t)) }
            } else if now - since >= Self.settle {
                removals.append(.removed(id))
                files[id] = nil
                gone[f.path] = id
            } else {
                still[id] = since
            }
        }
        missing = still
        leftOut.formIntersection(scan.files.map(\.path))
        // A name that differs from a shared one only in case or
        // normalisation is one file with it on a guest's disk.
        var keys = Set(files.values.map { CollabBlobs.foldedKey($0.path) })
        for s in unseen where !leftOut.contains(s.path) {
            guard let t = s.text, keys.insert(CollabBlobs.foldedKey(s.path)).inserted else { continue }
            additions.append(gone[s.path].map { .restored($0, path: s.path, text: t) } ?? .added(path: s.path, text: t))
        }
        return renames + removals + edits + additions
    }
}
