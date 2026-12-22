import Foundation

/// The texts of the include tree's files that are not open (#2741), kept
/// between lookups. Go to Definition, a reference jump, the hover, Go to
/// Symbol and the command palette read them; each used to walk the tree and
/// read every unopened file again on the main thread (the review of #2749:
/// 60–255 ms per lookup on a 1,152-page book).
///
/// A file is read again only when its stat (modification date, size,
/// inode) changed, so a warm lookup costs one stat per file. Entries are
/// dropped when their file leaves the tree or is opened as a tab, and all of
/// them when the project changes (`key`). The symlink, size and UTF-8 checks
/// are the ones the lookups made before (`ProjectDocuments.rootedFile`,
/// `ProjectIncludes.maxDocumentBytes`, `String(exactUTF8:)`).
///
/// Thread-safe: the main actor and the background fills share it; the lock
/// guards the table only, never a file read.
final class UnopenedTreeCache: @unchecked Sendable {
    /// A file's stat when its text was read.
    struct Stamp: Equatable, Sendable {
        var modified: Date
        var size: Int
        var inode: Int
    }

    /// One unopened file and its text.
    struct Document: Equatable, Sendable {
        var path: String
        var text: String
    }

    /// A lookup's answer: the texts in the tree's order, and how many files
    /// were not cached yet and not read (`coldReads` false).
    struct Lookup: Sendable {
        var documents: [Document]
        var missed: Int
    }

    /// Reads a file's bytes. Tests replace it to count reads (and where they happen).
    typealias Reader = @Sendable (URL) -> Data?

    private struct Entry {
        var url: URL
        var stamp: Stamp
        /// Nil: a file the lookups skip (over the size bound, or not UTF-8).
        var text: String?
    }

    private let lock = NSLock()
    private var key: String?
    private var entries: [String: Entry] = [:]
    private var lastPaths: [String] = []
    private var readCount = 0
    private var filling = false
    private var reader: Reader = { (url: URL) -> Data? in try? Data(contentsOf: url) }

    /// Files read (or tried: a changed or new file) so far (tests).
    var reads: Int { lock.withLock { () -> Int in readCount } }

    /// The paths cached now (tests).
    var cachedPaths: Set<String> { lock.withLock { () -> Set<String> in Set(entries.keys) } }

    func setReader(_ r: @escaping Reader) { lock.withLock { reader = r } }

    /// Whether the cache holds the project `key`'s tree as of `paths` (the
    /// last lookup was made over them).
    func isCurrent(key: String, paths: [String]) -> Bool {
        lock.withLock { () -> Bool in self.key == key && lastPaths == paths }
    }

    /// Whether the cache was used for the project `key`.
    func holds(key: String) -> Bool { lock.withLock { () -> Bool in self.key == key } }

    /// One background fill at a time: false when one is running.
    func beginFill() -> Bool {
        lock.withLock { () -> Bool in
            if filling { return false }
            filling = true
            return true
        }
    }

    func endFill() { lock.withLock { filling = false } }

    /// The cached texts of project `key` that are not `open`, without any
    /// stat or read (in path order: the tree's order is not known here).
    func cachedDocuments(key: String, open: Set<String>) -> [Document] {
        lock.withLock { () -> [Document] in
            guard self.key == key else { return [] }
            var out: [Document] = []
            for path in entries.keys.sorted() where !open.contains(path) {
                if let text = entries[path]?.text { out.append(Document(path: path, text: text)) }
            }
            return out
        }
    }

    /// The texts of the files of `paths` (the include tree, in its order)
    /// that are not `open`, under `root`, for the project `key`. A cached
    /// file whose stat is unchanged is not read; a changed one is read again;
    /// a file not cached yet is read when `coldReads`, else counted in
    /// `missed`. Entries for paths outside `paths`, or open, are dropped.
    func documents(paths: [String], root: URL, key: String, open: Set<String>, coldReads: Bool) -> Lookup {
        // The table, for this project, pruned to the tree's unopened files.
        var wanted: [String] = []
        var seen: Set<String> = open
        for path in paths where seen.insert(path).inserted { wanted.append(path) }
        let keep: Set<String> = Set(wanted)
        let snapshot: [String: Entry] = lock.withLock { () -> [String: Entry] in
            if self.key != key {
                self.key = key
                entries = [:]
            }
            for path in Array(entries.keys) where !keep.contains(path) { entries.removeValue(forKey: path) }
            lastPaths = paths
            return entries
        }
        let read: Reader = lock.withLock { () -> Reader in reader }

        var out: [Document] = []
        var missed = 0
        var updated: [String: Entry] = [:]
        var gone: [String] = []
        var readHere = 0
        for path in wanted {
            var entry: Entry? = snapshot[path]
            if let cached = entry {
                let now: Stamp? = Self.stamp(of: cached.url)
                if now != cached.stamp {
                    // Changed (or gone, or replaced): read it again with every check.
                    entry = Self.load(path, root: root, read: read)
                    readHere += 1
                    if let fresh = entry { updated[path] = fresh } else { gone.append(path) }
                }
            } else if coldReads {
                entry = Self.load(path, root: root, read: read)
                readHere += 1
                if let fresh = entry { updated[path] = fresh }
            } else {
                missed += 1
            }
            if let text = entry?.text { out.append(Document(path: path, text: text)) }
        }
        lock.withLock { () -> Void in
            readCount += readHere
            // A lookup for another project since: what was read here is not kept.
            guard self.key == key else { return }
            for (path, entry) in updated { entries[path] = entry }
            for path in gone { entries.removeValue(forKey: path) }
        }
        return Lookup(documents: out, missed: missed)
    }

    /// `path`'s stat and text, with the lookups' checks: rooted under
    /// `root` and through no symbolic link, within the size bound, UTF-8.
    /// Nil when the file cannot be used at all (refused, missing, unreadable).
    private static func load(_ path: String, root: URL, read: Reader) -> Entry? {
        guard case .file(let url) = ProjectDocuments.rootedFile(path, under: root),
              let st: Stamp = Self.stamp(of: url) else { return nil }
        guard st.size <= ProjectIncludes.maxDocumentBytes else { return Entry(url: url, stamp: st, text: nil) }
        guard let data: Data = read(url) else { return nil }
        return Entry(url: url, stamp: st, text: String(exactUTF8: data))
    }

    /// The stat a cached text is checked against: one `attributesOfItem`
    /// (an lstat: a file replaced by a symbolic link changes its inode).
    static func stamp(of url: URL) -> Stamp? {
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path) else { return nil }
        let size: Int = attrs[.size] as? Int ?? 0
        let modified: Date = attrs[.modificationDate] as? Date ?? .distantPast
        let inode: Int = attrs[.systemFileNumber] as? Int ?? 0
        return Stamp(modified: modified, size: size, inode: inode)
    }
}
