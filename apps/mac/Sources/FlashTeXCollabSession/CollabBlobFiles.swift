import FlashTeXCollabCore
import Foundation
#if canImport(Darwin)
import Darwin
private let posixWrite = Darwin.write
#else
import Glibc
private let posixWrite = Glibc.write
#endif

/// The figures' file system side, link-free by construction: every path is
/// walked from an open folder descriptor one segment at a time with
/// `O_NOFOLLOW | O_DIRECTORY`, so no symbolic link anywhere on the path is
/// followed and nothing swapped in after a check redirects the operation
/// (the pattern of P1's `writeConfined`). POSIX only (Darwin and Glibc).
public enum CollabBlobFiles {
    /// What a figure was when it was hashed: a read serves it only while the
    /// file is still the same (no rename over it, no write since).
    public struct Identity: Equatable, Sendable {
        public var device: UInt64
        public var inode: UInt64
        public var size: Int64
        public var mtimeSeconds: Int64
        public var mtimeNanoseconds: Int64

        init(_ st: stat) {
            device = UInt64(truncatingIfNeeded: Int64(st.st_dev))
            inode = UInt64(st.st_ino)
            size = Int64(st.st_size)
            #if canImport(Darwin)
            mtimeSeconds = Int64(st.st_mtimespec.tv_sec)
            mtimeNanoseconds = Int64(st.st_mtimespec.tv_nsec)
            #else
            mtimeSeconds = Int64(st.st_mtim.tv_sec)
            mtimeNanoseconds = Int64(st.st_mtim.tv_nsec)
            #endif
        }

        public init(device: UInt64, inode: UInt64, size: Int64, mtimeSeconds: Int64, mtimeNanoseconds: Int64) {
            self.device = device; self.inode = inode; self.size = size
            self.mtimeSeconds = mtimeSeconds; self.mtimeNanoseconds = mtimeNanoseconds
        }
    }

    static let typeMask: UInt32 = 0o170000
    static let regular: UInt32 = 0o100000
    static let directory: UInt32 = 0o040000

    static func kind(_ st: stat) -> UInt32 { UInt32(st.st_mode) & typeMask }

    static func failure() -> POSIXError { POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }

    /// Opens `url`'s folder (resolved once, now) for the descriptors below.
    public static func openRoot(_ url: URL) -> Int32 {
        open(url.resolvingSymlinksInPath().path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
    }

    /// A new descriptor for the same folder (closed by the caller).
    static func dupFolder(_ fd: Int32) -> Int32 { openat(fd, ".", O_RDONLY | O_DIRECTORY | O_CLOEXEC) }

    /// The folder holding the last of `parts`, opened link-free from
    /// `rootFD` (made with `mkdirat` when `create`). Nil when a segment is a
    /// link, not a folder, or (without `create`) missing.
    static func folder(_ rootFD: Int32, _ parts: [String], create: Bool) throws -> Int32? {
        var dir = dupFolder(rootFD)
        guard dir >= 0 else { throw failure() }
        for part in parts.dropLast() {
            var next = openat(dir, part, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
            if next < 0, errno == ENOENT, create {
                guard mkdirat(dir, part, 0o755) == 0 || errno == EEXIST else {
                    let e = failure()
                    close(dir)
                    throw e
                }
                next = openat(dir, part, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
            }
            close(dir)
            guard next >= 0 else { return nil } // ELOOP (a link), ENOTDIR (a file), ENOENT
            dir = next
        }
        return dir
    }

    /// Opens a figure for reading: regular, reached without a link.
    static func openFigure(_ rootFD: Int32, _ path: String) -> (fd: Int32, stat: stat)? {
        CollabBlobs.safeParts(path).flatMap { openRegular(rootFD, $0) }
    }

    /// Opens the regular file at `parts` for reading, reached without a link.
    static func openRegular(_ rootFD: Int32, _ parts: [String]) -> (fd: Int32, stat: stat)? {
        guard let name = parts.last,
              let dir = try? folder(rootFD, parts, create: false) else { return nil }
        defer { close(dir) }
        // O_NONBLOCK: a FIFO swapped in never blocks the open.
        let fd = openat(dir, name, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
        guard fd >= 0 else { return nil }
        var st = stat()
        guard fstat(fd, &st) == 0, kind(st) == regular else { close(fd); return nil }
        return (fd, st)
    }

    static func readFully(_ fd: Int32, offset: Int, count: Int) -> [UInt8]? {
        var out = [UInt8](repeating: 0, count: count)
        var done = 0
        while done < count {
            let n = out.withUnsafeMutableBytes { b in pread(fd, b.baseAddress! + done, count - done, off_t(offset + done)) }
            if n < 0, errno == EINTR { continue }
            guard n > 0 else { return nil }
            done += n
        }
        return out
    }

    public enum ReadResult: Equatable, Sendable {
        case data([UInt8])
        /// Not the file that was hashed any more (changed, replaced,
        /// removed, a link or a non-file now): not served.
        case changed
    }

    /// Reads `length` bytes at `offset` of the figure at `path`, re-checked
    /// now: still a regular file inside the root, no link on its path, and
    /// still `expect` (same file, size and modification time).
    public static func read(rootFD: Int32, path: String, offset: Int, length: Int, expect: Identity) -> ReadResult {
        guard offset >= 0, length > 0, let (fd, st) = openFigure(rootFD, path) else { return .changed }
        defer { close(fd) }
        guard Identity(st) == expect, Int64(offset) + Int64(length) <= expect.size,
              let data = readFully(fd, offset: offset, count: length) else { return .changed }
        var after = stat()
        guard fstat(fd, &after) == 0, Identity(after) == expect else { return .changed }
        return .data(data)
    }

    /// The whole figure and what it was while read, or nil (not a regular
    /// link-free file, over `maxBytes`, or changing while read).
    public static func readWhole(rootFD: Int32, path: String, maxBytes: Int) -> (bytes: [UInt8], identity: Identity)? {
        CollabBlobs.safeParts(path).flatMap { readWhole(rootFD: rootFD, parts: $0, maxBytes: maxBytes) }
    }

    static func readWhole(rootFD: Int32, parts: [String], maxBytes: Int) -> (bytes: [UInt8], identity: Identity)? {
        guard let (fd, st) = openRegular(rootFD, parts) else { return nil }
        defer { close(fd) }
        let before = Identity(st)
        guard before.size >= 0, before.size <= Int64(maxBytes),
              let data = before.size == 0 ? [] : readFully(fd, offset: 0, count: Int(before.size)) else { return nil }
        var after = stat()
        guard fstat(fd, &after) == 0, Identity(after) == before else { return nil }
        return (data, before)
    }

    /// Writes a received figure at `path` under the root (a guest's session
    /// copy): through a new temporary file (`O_CREAT | O_EXCL | O_NOFOLLOW`,
    /// mode 0644, never executable) in the link-free folder, renamed over
    /// the target there, so the figure appears whole or not at all. Returns
    /// false, writing nothing, when `path` breaks the figure rules or the
    /// target is a link or not a regular file. `prepare` runs on the
    /// temporary file before the rename (the app's received mark).
    @discardableResult
    public static func write(_ data: [UInt8], rootFD: Int32, path: String, prepare: ((Int32) -> Bool)? = nil) throws -> Bool {
        guard let parts = CollabBlobs.safeParts(path), let name = parts.last,
              let dir = try folder(rootFD, parts, create: true) else { return false }
        defer { close(dir) }
        var st = stat()
        if fstatat(dir, name, &st, AT_SYMLINK_NOFOLLOW) == 0 {
            guard kind(st) == regular else { return false }
        } else if errno != ENOENT {
            throw failure()
        }
        let temp = ".\(name).liveshare-\(UUID().uuidString)"
        let fd = openat(dir, temp, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o644)
        guard fd >= 0 else { throw failure() }
        var renamed = false
        defer { if !renamed { unlinkat(dir, temp, 0) } }
        var done = 0
        while done < data.count {
            let n = data.withUnsafeBytes { b in posixWrite(fd, b.baseAddress! + done, data.count - done) }
            if n < 0, errno == EINTR { continue }
            guard n > 0 else { let e = failure(); close(fd); throw e }
            done += n
        }
        if let prepare, !prepare(fd) { let e = failure(); close(fd); throw e }
        guard close(fd) == 0 else { throw failure() }
        guard renameat(dir, temp, dir, name) == 0 else { throw failure() }
        renamed = true
        return true
    }

    /// Removes the figure at `path` if it is a regular file reached without
    /// a link (never a folder, never a link's target). True if gone.
    @discardableResult
    public static func remove(rootFD: Int32, path: String) -> Bool {
        guard let parts = CollabBlobs.safeParts(path), let name = parts.last else { return false }
        guard let dir = try? folder(rootFD, parts, create: false) else { return true }
        defer { close(dir) }
        var st = stat()
        guard fstatat(dir, name, &st, AT_SYMLINK_NOFOLLOW) == 0 else { return errno == ENOENT }
        guard kind(st) == regular else { return false }
        return unlinkat(dir, name, 0) == 0
    }

    /// Every regular file a session may look at: a walk from `rootFD` that
    /// never enters a dotfile or a link (file or folder) and skips the
    /// top-level build and dependency folders and bundles. True when it
    /// stopped at `scanMaxEntries` or `scanMaxDepth`.
    static func walk(rootFD: Int32, limits: CollabBlobs.Limits, found: (String, stat) -> Void) -> Bool {
        var truncated = false
        var visited = 0
        func walk(_ dir: Int32, _ prefix: String, _ depth: Int) {
            guard depth <= limits.scanMaxDepth else { truncated = true; return }
            let d = dupFolder(dir)
            guard d >= 0, let stream = fdopendir(d) else { if d >= 0 { close(d) }; return }
            defer { closedir(stream) }
            var names: [String] = []
            while let entry = readdir(stream) {
                var raw = entry.pointee.d_name
                let bytes = withUnsafeBytes(of: &raw) { Array($0.prefix { $0 != 0 }) }
                // Hidden names (and "." and ".."), and names that are not UTF-8, are never shared.
                guard let first = bytes.first, first != UInt8(ascii: ".") else { continue }
                let name = String(decoding: bytes, as: UTF8.self)
                guard name.utf8.elementsEqual(bytes) else { continue }
                names.append(name)
            }
            names.sort { Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }
            for name in names {
                visited += 1
                guard visited <= limits.scanMaxEntries else { truncated = true; return }
                var st = stat()
                guard fstatat(dir, name, &st, AT_SYMLINK_NOFOLLOW) == 0 else { continue }
                let path = prefix.isEmpty ? name : prefix + "/" + name
                switch kind(st) {
                case directory:
                    if prefix.isEmpty, CollabBlobs.skippedTopFolders.contains(name) { continue }
                    if CollabBlobs.packageExtensions.contains(CollabBlobs.pathExtension(name)) { continue }
                    let sub = openat(dir, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
                    guard sub >= 0 else { continue }
                    walk(sub, path, depth + 1)
                    close(sub)
                case regular:
                    found(path, st)
                default:
                    continue // links, FIFOs, sockets, devices
                }
            }
        }
        walk(rootFD, "", 0)
        return truncated
    }

    // MARK: The host's scan

    /// A figure the host shares.
    public struct Found: Equatable, Sendable {
        public var path: String
        public var sha256: [UInt8]
        public var bytes: Int
        public var mediaType: String
        public var identity: Identity
    }

    /// A figure the host does not share, and why.
    public struct LeftOut: Equatable, Sendable {
        public enum Reason: Equatable, Sendable {
            /// Over `maxFileBytes` (its size).
            case tooLarge(Int)
            /// Past `maxFiles`.
            case tooMany
            /// Past `maxTotalBytes`.
            case overTotal
            /// Another file's name differs only in case or normalisation.
            case twin(String)
            /// Could not be read whole (changing, or unreadable).
            case unreadable
        }
        public var path: String
        public var reason: Reason

        /// "fig.pdf (60 MB, over the 50 MB limit)" and the like.
        public var description: String {
            func mb(_ n: Int) -> String { "\((n + (1 << 20) - 1) >> 20) MB" }
            let limits = CollabBlobs.Limits()
            switch reason {
            case let .tooLarge(n): return "\(path) (\(mb(n)), over the \(mb(limits.maxFileBytes)) limit per figure)"
            case .tooMany: return "\(path) (over \(limits.maxFiles) figures)"
            case .overTotal: return "\(path) (over \(mb(limits.maxTotalBytes)) of figures in all)"
            case let .twin(other): return "\(path) (same name as \(other) but for case)"
            case .unreadable: return "\(path) (could not be read)"
            }
        }
    }

    public struct Scan: Equatable, Sendable {
        public var files: [Found] = []
        public var leftOut: [LeftOut] = []
        /// The walk stopped at `scanMaxEntries` or `scanMaxDepth`.
        public var truncated = false

        /// Nothing found yet.
        public init() {}
    }

    /// The project's figures, found as its text sources are: a walk from
    /// `rootFD` that never enters a dotfile or a link (file or folder),
    /// skips the top-level build and dependency folders and bundles, and
    /// takes regular files with an image extension and a valid path. The
    /// main document's own PDF is build output, not a figure. Names whose
    /// folded key is in `reserved` (the shared text sources) or that twin
    /// an earlier one are left out; then the caps apply in path order.
    /// A file whose identity matches `previous` keeps its hash; any other
    /// is read whole and hashed with `hash` (SHA-256).
    public static func scan(rootFD: Int32, main: String, jobName: String?, reserved: Set<String> = [],
                            previous: [String: Found] = [:], limits: CollabBlobs.Limits = .init(),
                            hash: ([UInt8]) -> [UInt8]) -> Scan {
        var out = Scan()
        var candidates: [(path: String, size: Int)] = []
        out.truncated = walk(rootFD: rootFD, limits: limits) { path, st in
            guard CollabBlobs.safeParts(path) != nil, !CollabBlobs.isBuildOutput(path, main: main, jobName: jobName) else { return }
            candidates.append((path, Int(st.st_size)))
        }
        func hashed(_ path: String) -> Found? {
            guard let (bytes, identity) = readWhole(rootFD: rootFD, path: path, maxBytes: limits.maxFileBytes), !bytes.isEmpty,
                  let type = CollabBlobs.mediaType(forPath: path) else { return nil }
            return Found(path: path, sha256: hash(bytes), bytes: bytes.count, mediaType: type, identity: identity)
        }
        candidates.sort { Array($0.path.utf8).lexicographicallyPrecedes(Array($1.path.utf8)) }
        var keys: [String: String] = [:]
        for f in reserved { keys[f] = f }
        var total = 0
        for c in candidates {
            let key = CollabBlobs.foldedKey(c.path)
            if let other = keys[key] { out.leftOut.append(.init(path: c.path, reason: .twin(other))); continue }
            keys[key] = c.path
            guard c.size > 0 else { continue } // an empty file is no figure
            guard c.size <= limits.maxFileBytes else { out.leftOut.append(.init(path: c.path, reason: .tooLarge(c.size))); continue }
            guard out.files.count < limits.maxFiles else { out.leftOut.append(.init(path: c.path, reason: .tooMany)); continue }
            guard total + c.size <= limits.maxTotalBytes else { out.leftOut.append(.init(path: c.path, reason: .overTotal)); continue }
            let found: Found
            if let old = previous[c.path], let (fd, st) = openFigure(rootFD, c.path) {
                close(fd)
                if Identity(st) == old.identity {
                    found = old
                } else if let f = hashed(c.path) {
                    found = f
                } else {
                    out.leftOut.append(.init(path: c.path, reason: .unreadable)); continue
                }
            } else if let f = hashed(c.path) {
                found = f
            } else {
                out.leftOut.append(.init(path: c.path, reason: .unreadable)); continue
            }
            guard found.bytes <= limits.maxFileBytes, total + found.bytes <= limits.maxTotalBytes else {
                out.leftOut.append(.init(path: c.path, reason: found.bytes > limits.maxFileBytes ? .tooLarge(found.bytes) : .overTotal))
                continue
            }
            total += found.bytes
            out.files.append(found)
        }
        return out
    }
}
