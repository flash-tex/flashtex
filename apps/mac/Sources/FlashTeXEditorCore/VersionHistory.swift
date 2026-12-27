import Foundation

/// File › Version History…: earlier saved texts of one file, kept as plain
/// files in a folder of the app's own (never in the project).
///
/// One folder a file, one file a version, named by the time it was saved
/// (`<milliseconds since 1970>.txt`): there is no index to go stale or be
/// damaged, and thinning out is deleting files. Foundation only, tested
/// headlessly (Tests/EditorCoreHistoryTests); the Mac app says where the
/// folder is and draws the sheet (VersionHistorySheet.swift).
public struct VersionHistory: Sendable {
    public struct Version: Equatable, Hashable, Sendable, Identifiable {
        /// Milliseconds since 1970: the file's name.
        public var id: Int64
        public var bytes: Int
        /// What a rewrite replaced: thinning never takes it, however soon
        /// the next version came (`<id>.keep` beside its text).
        public var pinned: Bool
        public var date: Date { Date(timeIntervalSince1970: Double(id) / 1000) }
        public init(id: Int64, bytes: Int, pinned: Bool = false) { self.id = id; self.bytes = bytes; self.pinned = pinned }
    }

    public let folder: URL
    /// The most one file's versions may take; the oldest go first.
    public var maxBytes: Int
    /// A longer text is not kept.
    public static let maxTextBytes = 8 * 1024 * 1024

    public init(folder: URL, maxBytes: Int = 64 * 1024 * 1024) {
        self.folder = folder
        self.maxBytes = maxBytes
    }

    // MARK: which versions stay

    /// How long a span of a version's age one version stands for: the last
    /// hour in two-minute steps, the last day by the quarter hour, the last
    /// month by the hour... then by the day, and by the week after a year.
    static func step(age: Double) -> Int64 {
        switch age {
        case ..<3600: return 120
        case ..<86_400: return 900
        case ..<(30 * 86_400): return 3600
        case ..<(365 * 86_400): return 86_400
        default: return 7 * 86_400
        }
    }

    /// The versions to delete: of those in one step the last stays (what the
    /// text was at its end); the newest, the first ever and the pinned stay; then
    /// the oldest go until what is left fits `maxBytes`.
    public static func surplus(_ versions: [Version], now: Date, maxBytes: Int) -> [Version] {
        let all = versions.sorted { $0.id < $1.id }
        guard all.count > 1 else { return [] }
        var kept: [Version] = [], gone: [Version] = []
        for (i, v) in all.enumerated() {
            if i > 0, i + 1 < all.count, !v.pinned {
                let step = step(age: now.timeIntervalSince1970 - Double(v.id) / 1000) * 1000
                if v.id / step == all[i + 1].id / step { gone.append(v); continue }
            }
            kept.append(v)
        }
        var total = kept.reduce(0) { $0 + $1.bytes }
        while total > maxBytes, kept.count > 1 {
            let v = kept.removeFirst()
            total -= v.bytes
            gone.append(v)
        }
        return gone
    }

    // MARK: the folder

    private func file(_ v: Version) -> URL { folder.appendingPathComponent("\(v.id).txt") }
    private func pin(_ v: Version) -> URL { folder.appendingPathComponent("\(v.id).keep") }

    private func remove(_ v: Version) throws {
        try FileManager.default.removeItem(at: file(v))
        try? FileManager.default.removeItem(at: pin(v))
    }

    /// Every version, the newest first. Other files in the folder are ignored.
    public func versions() -> [Version] {
        let fm = FileManager.default
        guard let names = try? fm.contentsOfDirectory(atPath: folder.path) else { return [] }
        let pins = Set(names.filter { $0.hasSuffix(".keep") })
        return names.compactMap { name -> Version? in
            guard name.hasSuffix(".txt"), let id = Int64(name.dropLast(4)), id > 0, "\(id).txt" == name,
                  let a = try? fm.attributesOfItem(atPath: folder.appendingPathComponent(name).path),
                  a[.type] as? FileAttributeType == .typeRegular else { return nil }
            return Version(id: id, bytes: (a[.size] as? NSNumber)?.intValue ?? 0, pinned: pins.contains("\(id).keep"))
        }.sorted { $0.id > $1.id }
    }

    /// A version's text; nil when it is gone or no longer readable.
    public func text(_ v: Version) -> String? {
        guard let d = try? Data(contentsOf: file(v)), d.count <= Self.maxTextBytes else { return nil }
        return String(validatingUTF8Bytes: d)
    }

    /// Keeps `text`, saved at `date` in the file `path`, unless it is what
    /// the newest version already holds; then thins the rest out. `pin`: it is
    /// about to be replaced, and stays (`Version.pinned`). Returns whether
    /// it was kept anew.
    @discardableResult
    public func record(_ text: String, of path: String? = nil, at date: Date = Date(), pin: Bool = false) throws -> Bool {
        let data = Data(text.utf8)
        guard data.count <= Self.maxTextBytes else { return false }
        let fm = FileManager.default
        let before = versions()
        if let last = before.first, last.bytes == data.count, (try? Data(contentsOf: file(last))) == data {
            if pin, !last.pinned { try Data().write(to: self.pin(last)) }
            return false
        }
        // (0700 and 0600: a paper before it is out is nobody else's)
        try fm.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        if let path {
            let whose = folder.appendingPathComponent(Self.pathFile).path
            if !fm.fileExists(atPath: whose) {
                _ = fm.createFile(atPath: whose, contents: Data(path.utf8), attributes: [.posixPermissions: 0o600])
            }
        }
        // Later than the newest one, whatever the clock did.
        let id = max(Int64(date.timeIntervalSince1970 * 1000), (before.first?.id ?? 0) + 1)
        let v = Version(id: id, bytes: data.count, pinned: pin)
        let part = folder.appendingPathComponent("\(id).part")
        guard fm.createFile(atPath: part.path, contents: data, attributes: [.posixPermissions: 0o600]) else {
            throw CocoaError(.fileWriteUnknown)
        }
        do {
            try fm.moveItem(at: part, to: file(v))
        } catch {
            try? fm.removeItem(at: part)
            throw error
        }
        if pin { try Data().write(to: self.pin(v)) }
        for old in Self.surplus([v] + before, now: date, maxBytes: maxBytes) { try? remove(old) }
        return true
    }

    /// Forgets every version of this file.
    public func clear() throws {
        for v in versions() { try remove(v) }
        try? FileManager.default.removeItem(at: folder)
    }

    // MARK: a project's files together

    /// The file that says whose versions a folder holds.
    static let pathFile = "path"

    /// A file of a project and its versions.
    public struct Kept: Sendable {
        /// Relative to the project's folder.
        public var path: String
        public var history: VersionHistory
        /// The newest first.
        public var versions: [Version]
    }

    /// The files under the folder `root` with versions in `directory` (which
    /// holds one folder a file), by path.
    public static func kept(in directory: URL, under root: String) -> [Kept] {
        let prefix = root.hasSuffix("/") ? root : root + "/"
        guard let names = try? FileManager.default.contentsOfDirectory(atPath: directory.path) else { return [] }
        return names.compactMap { name -> Kept? in
            let h = VersionHistory(folder: directory.appendingPathComponent(name, isDirectory: true))
            guard let d = try? Data(contentsOf: h.folder.appendingPathComponent(pathFile)),
                  let path = String(validatingUTF8Bytes: d), path.utf8.starts(with: prefix.utf8) else { return nil }
            let versions = h.versions()
            return versions.isEmpty ? nil : Kept(path: String(decoding: path.utf8.dropFirst(prefix.utf8.count), as: UTF8.self), history: h, versions: versions)
        }.sorted { $0.path < $1.path }
    }

    /// A time one of the project's files was saved.
    public struct Moment: Equatable, Hashable, Sendable, Identifiable {
        public var path: String
        public var version: Version
        public var id: String { "\(version.id) \(path)" }
    }

    /// Every such time, the newest first.
    public static func moments(_ kept: [Kept]) -> [Moment] {
        kept.flatMap { k in k.versions.map { Moment(path: k.path, version: $0) } }
            .sorted { $0.version.id != $1.version.id ? $0.version.id > $1.version.id : $0.path < $1.path }
    }

    /// Each file's version as of `time` (a version's id): the last one no
    /// later, else its first (what it was when versions began to be kept).
    public static func asOf(_ time: Int64, _ kept: [Kept]) -> [(kept: Kept, version: Version)] {
        kept.compactMap { k in
            (k.versions.first { $0.id <= time } ?? k.versions.last).map { (k, $0) }
        }
    }

    // MARK: the difference

    /// One line of a comparison.
    public struct Row: Equatable, Sendable, Identifiable {
        public enum Kind: Equatable, Sendable {
            /// In both.
            case same
            /// In the earlier version only.
            case removed
            /// In the later one only.
            case added
            /// Unchanged lines left out: how many.
            case skipped(Int)
        }
        public var id: Int
        public var kind: Kind
        public var text: String
        /// Its number in the later text (in the earlier one, if removed), from 1.
        public var line: Int
        /// The words of `text` the other side does not have, in UTF-8
        /// offsets. Empty when the line has too little in common with the
        /// other side to point at words: all of it changed.
        public var changed: [Range<Int>] = []
    }

    /// The lines of `text`, without their ends.
    static func lines(_ text: String) -> [[UInt8]] {
        var out = text.utf8.split(separator: 10, omittingEmptySubsequences: false).map { l -> [UInt8] in
            l.last == 13 ? Array(l.dropLast()) : Array(l)
        }
        if out.last?.isEmpty == true { out.removeLast() }
        return out
    }

    /// What `new` changed of `old`, line by line: the changed lines with
    /// `context` unchanged ones around them (nil: all of them). Lines are
    /// compared by their bytes, but not by how they end.
    public static func rows(old: String, new: String, context: Int? = 3) -> [Row] {
        let a = lines(old), b = lines(new)
        var head = 0
        while head < a.count, head < b.count, a[head] == b[head] { head += 1 }
        var tail = 0
        while tail < a.count - head, tail < b.count - head, a[a.count - 1 - tail] == b[b.count - 1 - tail] { tail += 1 }
        // (true: also in the other text)
        var keepA = [Bool](repeating: true, count: a.count), keepB = [Bool](repeating: true, count: b.count)
        let aMid = Array(a[head ..< (a.count - tail)]), bMid = Array(b[head ..< (b.count - tail)])
        let common = Self.common(aMid, bMid)
        for i in aMid.indices { keepA[head + i] = false }
        for i in bMid.indices { keepB[head + i] = false }
        for (i, j) in common { keepA[head + i] = true; keepB[head + j] = true }

        var all: [Row] = []
        func add(_ k: Row.Kind, _ l: [UInt8], _ n: Int) {
            all.append(Row(id: all.count, kind: k, text: String(decoding: l, as: UTF8.self), line: n))
        }
        var i = 0, j = 0
        while i < a.count || j < b.count {
            if i < a.count, !keepA[i] { add(.removed, a[i], i + 1); i += 1 }
            else if j < b.count, !keepB[j] { add(.added, b[j], j + 1); j += 1 }
            else { add(.same, b[j], j + 1); i += 1; j += 1 }
        }
        markWords(&all)
        guard let context else { return all }
        // Lines near a change stay; a run of others is one row.
        var near = [Bool](repeating: false, count: all.count)
        for (k, r) in all.enumerated() where r.kind != .same {
            for n in max(0, k - context) ... min(all.count - 1, k + context) { near[n] = true }
        }
        var out: [Row] = []
        var run = 0
        func skip(at k: Int) {
            if run == 1 { out.append(all[k - 1]) } // (one line takes no more room than saying so)
            else if run > 1 { out.append(Row(id: all[k - 1].id, kind: .skipped(run), text: "", line: 0)) }
            run = 0
        }
        for (k, r) in all.enumerated() {
            if near[k] { skip(at: k); out.append(r) } else { run += 1 }
        }
        if out.isEmpty { return [] }
        skip(at: all.count)
        return out
    }

    // MARK: the words that changed

    /// Marks the changed words of each stretch of removed lines followed by
    /// added ones. The stretch is compared as a whole, so a word that only
    /// moved to the next line when the paragraph was wrapped again is no change.
    static func markWords(_ rows: inout [Row]) {
        var i = 0
        while i < rows.count {
            guard rows[i].kind == .removed else { i += 1; continue }
            var mid = i
            while mid < rows.count, rows[mid].kind == .removed { mid += 1 }
            var end = mid
            while end < rows.count, rows[end].kind == .added { end += 1 }
            if end > mid, end - i <= 400 { markWords(&rows, i ..< mid, mid ..< end) } // (more is a rewrite)
            i = end
        }
    }

    private static func markWords(_ rows: inout [Row], _ old: Range<Int>, _ new: Range<Int>) {
        func words(_ lines: Range<Int>) -> [(row: Int, range: Range<Int>, bytes: [UInt8])] {
            lines.flatMap { r in Self.words(rows[r].text).map { (r, $0.range, $0.bytes) } }
        }
        let a = words(old), b = words(new)
        guard a.count + b.count <= 20_000 else { return }
        let same = common(a.map(\.bytes), b.map(\.bytes), limit: 1000)
        // Too little in common: marking nearly everything would show nothing.
        guard same.count * 3 >= max(a.count, b.count) else { return }
        for (words, kept) in [(a, Set(same.map(\.0))), (b, Set(same.map(\.1)))] {
            var last: Int? // the word before, if it changed too
            for (k, w) in words.enumerated() {
                guard !kept.contains(k) else { last = nil; continue }
                if let l = last, words[l].row == w.row { // one stretch, the space between them included
                    let n = rows[w.row].changed.count - 1
                    rows[w.row].changed[n] = rows[w.row].changed[n].lowerBound ..< w.range.upperBound
                } else {
                    rows[w.row].changed.append(w.range)
                }
                last = k
            }
        }
    }

    /// The words of a line: letters and digits together (a TeX command with
    /// its backslash), any other character by itself, spaces left out.
    static func words(_ line: String) -> [(range: Range<Int>, bytes: [UInt8])] {
        var out: [(range: Range<Int>, bytes: [UInt8])] = []
        var at = 0
        var open = false // whether the last word can go on
        for c in line {
            let bytes = Array(String(c).utf8)
            let letter = c.isLetter || c.isNumber
            if letter, open {
                out[out.count - 1].range = out[out.count - 1].range.lowerBound ..< at + bytes.count
                out[out.count - 1].bytes += bytes
            } else if !c.isWhitespace {
                out.append((at ..< at + bytes.count, bytes))
                open = letter || c == "\\"
            } else {
                open = false
            }
            at += bytes.count
        }
        return out
    }

    /// A longest common subsequence of `a` and `b` as index pairs (Myers'
    /// O(ND) algorithm), or none when they differ in more than `limit`
    /// lines: then all of it is shown as replaced, at once.
    static func common(_ a: [[UInt8]], _ b: [[UInt8]], limit: Int = 2000) -> [(Int, Int)] {
        if a.isEmpty || b.isEmpty { return [] }
        // Lines as numbers: compared many times.
        var ids: [[UInt8]: Int32] = [:]
        func number(_ l: [UInt8]) -> Int32 {
            if let n = ids[l] { return n }
            let n = Int32(ids.count)
            ids[l] = n
            return n
        }
        let x = a.map(number), y = b.map(number)
        let n = x.count, m = y.count, cap = min(limit, n + m)
        var v = [Int](repeating: 0, count: 2 * cap + 3)
        var trace: [[Int]] = []
        let mid = cap + 1
        for d in 0 ... cap {
            // (only -d ... d of `v` can have changed since the last step)
            trace.append(Array(v[(mid - d) ... (mid + d)]))
            for k in stride(from: -d, through: d, by: 2) {
                var i = k == -d || (k != d && v[mid + k - 1] < v[mid + k + 1]) ? v[mid + k + 1] : v[mid + k - 1] + 1
                var j = i - k
                while i < n, j < m, x[i] == y[j] { i += 1; j += 1 }
                v[mid + k] = i
                if i >= n, j >= m { return walk(trace, n, m, d) }
            }
        }
        return []
    }

    /// The matches on the path `common` found, `trace[d]` being `v` before step d.
    private static func walk(_ trace: [[Int]], _ n: Int, _ m: Int, _ steps: Int) -> [(Int, Int)] {
        var out: [(Int, Int)] = []
        var i = n, j = m
        for d in stride(from: steps, through: 0, by: -1) {
            func v(_ k: Int) -> Int { abs(k) <= d ? trace[d][k + d] : 0 }
            let k = i - j
            let from = d == 0 ? 0 : (k == -d || (k != d && v(k - 1) < v(k + 1)) ? k + 1 : k - 1)
            let pi = d == 0 ? 0 : v(from)
            let pj = pi - from
            while i > pi, j > pj, i > 0, j > 0 { i -= 1; j -= 1; out.append((i, j)) }
            i = pi
            j = pj
        }
        return out.reversed()
    }

    /// "+12 −3 lines", "No changes": what `rows` amount to.
    public static func summary(_ rows: [Row]) -> String {
        let added = rows.filter { $0.kind == .added }.count, removed = rows.filter { $0.kind == .removed }.count
        if added == 0, removed == 0 { return "No changes" }
        return "+\(added) −\(removed) line\(added + removed == 1 ? "" : "s")"
    }

    /// The one edit that turns `text` into `wanted`: the stretch between
    /// their common start and end, in UTF-16 units, never through a
    /// surrogate pair. Nil when they are the same bytes.
    public static func edit(from text: String, to wanted: String) -> (range: NSRange, text: String)? {
        let a = Array(text.utf16), b = Array(wanted.utf16)
        if a == b { return nil }
        var s = 0
        while s < a.count, s < b.count, a[s] == b[s] { s += 1 }
        if s > 0, UTF16.isLeadSurrogate(a[s - 1]) { s -= 1 }
        var e = 0
        while e < a.count - s, e < b.count - s, a[a.count - 1 - e] == b[b.count - 1 - e] { e += 1 }
        if e > 0, UTF16.isTrailSurrogate(a[a.count - e]) { e -= 1 }
        return (NSRange(location: s, length: a.count - e - s), String(decoding: b[s ..< (b.count - e)], as: UTF16.self))
    }
}

extension String {
    /// `d` as UTF-8, or nil when it is not.
    fileprivate init?(validatingUTF8Bytes d: Data) {
        let s = String(decoding: d, as: UTF8.self)
        guard s.utf8.count == d.count, s.utf8.elementsEqual(d) else { return nil }
        self = s
    }
}
