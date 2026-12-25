import Foundation

/// File › Compare With… as pure logic: what the open document is compared
/// with (the last commit, another commit, the texts kept at an earlier time,
/// another file or folder), the
/// Git and `flashtex diff` command lines, the overlay list that carries the
/// editor's unsaved text, and reading the answer (its change list, its
/// stage lines, its error). Foundation only: the Mac's window
/// (CompareVersions.swift) runs the processes and shows the PDF; everything
/// decided here is tested headlessly (Tests/EditorCoreCompareTests).
///
/// Every process is started with an argument array, never through a
/// shell. A revision passed on is `HEAD` or a full commit id read from
/// `git log`; paths come after `--`. Git runs with the repository's
/// code-running settings off (`Git.hardening`) and without the caller's
/// `GIT_*` variables (`Git.environment`).
public enum VersionCompare {
    // MARK: what to compare with

    /// A commit from `git log`.
    public struct Commit: Equatable, Hashable, Sendable, Identifiable {
        /// The full id (40 or 64 hexadecimal digits).
        public var hash: String
        public var shortHash: String
        public var date: Date
        /// The subject line, as Git gives it (control characters made spaces).
        public var subject: String
        public var id: String { hash }

        public init(hash: String, shortHash: String, date: Date, subject: String) {
            self.hash = hash
            self.shortHash = shortHash
            self.date = date
            self.subject = subject
        }
    }

    /// The version the document is compared with (the OLD side).
    public enum Baseline: Equatable, Hashable, Sendable {
        /// The last commit (`HEAD`).
        case lastCommit
        case commit(Commit)
        /// Another file or folder (an absolute path).
        case path(String)
        /// The project's own files as they were kept at an earlier time
        /// (VersionHistory), said in words ("Yesterday at 18:04").
        case earlier(String)

        public var title: String {
            switch self {
            case .lastCommit: return "the last commit"
            case .commit(let c): return "commit \(c.shortHash)"
            case .path(let p): return (p as NSString).lastPathComponent
            case .earlier(let when): return when
            }
        }

        public var usesGit: Bool {
            switch self {
            case .lastCommit, .commit: return true
            case .path, .earlier: return false
            }
        }
    }

    /// The OLD side for a chosen file or folder: a folder that holds a file
    /// at the open document's own path (`chapters/main.tex`) gives that
    /// file, so two copies of a project compare main file to main file;
    /// else the folder itself (the command line picks its main file).
    public static func oldTarget(chosen: String, isDirectory: Bool, mainRelative: String,
                                 fileExists: (String) -> Bool) -> String {
        guard isDirectory, let rel = overlayPath(mainRelative) else { return chosen }
        let candidate = (chosen as NSString).appendingPathComponent(rel)
        return fileExists(candidate) ? candidate : chosen
    }

    // MARK: Git

    public enum Git {
        /// Where Git is looked for, in order, after `FLASHTEX_GIT`: Homebrew's,
        /// then the Command Line Tools' and Xcode's own binaries. Never
        /// `/usr/bin/git`, the stub that offers to install the tools when they
        /// are missing (a dialog for a menu command that only wanted a list).
        public static let candidates = [
            "/opt/homebrew/bin/git",
            "/usr/local/bin/git",
            "/Library/Developer/CommandLineTools/usr/bin/git",
            "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
        ]

        /// The Git to run, or nil (then the Git choices say Git is missing).
        /// `FLASHTEX_GIT` names one (`none`: none, for tests).
        public static func locate(environment: [String: String], isExecutable: (String) -> Bool) -> String? {
            if let env = environment["FLASHTEX_GIT"], !env.isEmpty {
                return env == "none" ? nil : (isExecutable(env) ? env : nil)
            }
            return candidates.first(where: isExecutable)
        }

        /// Settings that would run a program from the repository's own
        /// configuration while `log` and `rev-parse` read it, turned off:
        /// `log.showSignature` runs `gpg.program`, `core.fsmonitor` runs a
        /// hook, a pager or colour would garble the output, `log.follow`
        /// changes what one pathspec means. `rev-parse`, `log` and the
        /// command line's `ls-tree`/`cat-file` run no hooks and no filters.
        public static let hardening = [
            "-c", "core.fsmonitor=false",
            "-c", "log.showSignature=false",
            "-c", "log.follow=false",
            "-c", "color.ui=false",
            "-c", "i18n.logOutputEncoding=UTF-8",
            "--no-pager",
        ]

        /// The environment Git (and the command line, which runs Git) gets:
        /// the caller's without any `GIT_*` variable (a `GIT_DIR`, an
        /// `GIT_EXTERNAL_DIFF` or `GIT_CONFIG_PARAMETERS` would change what
        /// runs), with no prompt, no optional locks, and `gitDirectory`
        /// first on `PATH` so the command line finds the same Git.
        public static func environment(base: [String: String], gitDirectory: String?) -> [String: String] {
            var env = base.filter { !$0.key.hasPrefix("GIT_") }
            env["GIT_TERMINAL_PROMPT"] = "0"
            env["GIT_OPTIONAL_LOCKS"] = "0"
            if let gitDirectory {
                let path = env["PATH"].map { gitDirectory + ":" + $0 } ?? gitDirectory + ":/usr/bin:/bin"
                env["PATH"] = path
            }
            return env
        }

        /// `git -C dir … rev-parse --show-toplevel`: the repository holding
        /// `directory` (exit 0), or none.
        public static func topLevelArguments(directory: String) -> [String] {
            ["-C", directory] + hardening + ["rev-parse", "--show-toplevel"]
        }

        /// The format of `logArguments`: id, short id, commit time and
        /// subject, each ended by NUL; records end with a newline.
        public static let logFormat = "--format=%H%x00%h%x00%ct%x00%s%x00"

        /// `git -C dir … log`: the last `limit` commits that touched
        /// `directory` (the project folder), newest first.
        public static func logArguments(directory: String, limit: Int = 30) -> [String] {
            ["-C", directory] + hardening
                + ["log", "--no-color", "--no-show-signature", "--max-count=\(max(1, limit))", logFormat, "--", "."]
        }

        /// A full commit id: 40 (SHA-1) or 64 (SHA-256) hexadecimal digits.
        public static func isFullHash(_ s: String) -> Bool {
            (s.utf8.count == 40 || s.utf8.count == 64) && s.utf8.allSatisfy(isHex)
        }

        private static func isHex(_ b: UInt8) -> Bool {
            (b >= 0x30 && b <= 0x39) || (b >= 0x61 && b <= 0x66) || (b >= 0x41 && b <= 0x46)
        }

        /// The commits in `logArguments`' output. A record that does not
        /// read as one (a hostile subject cannot hold a NUL, but output is
        /// never trusted) is skipped up to the next field that is a commit id.
        public static func parseLog(_ data: Data) -> [Commit] {
            let fields = data.split(separator: 0, omittingEmptySubsequences: false).map { field -> String in
                var s = String(decoding: field, as: UTF8.self)
                if s.hasPrefix("\n") { s.removeFirst() }
                return s
            }
            var out: [Commit] = []
            var i = 0
            while i + 3 < fields.count {
                let (hash, short, time, subject) = (fields[i], fields[i + 1], fields[i + 2], fields[i + 3])
                if isFullHash(hash), !short.isEmpty, short.utf8.allSatisfy(isHex), hash.hasPrefix(short),
                   !time.isEmpty, time.utf8.allSatisfy({ $0 >= 0x30 && $0 <= 0x39 }), let t = TimeInterval(time) {
                    out.append(Commit(hash: hash.lowercased(), shortHash: short.lowercased(),
                                      date: Date(timeIntervalSince1970: t), subject: display(subject)))
                    i += 4
                } else {
                    i += 1
                }
            }
            return out
        }
    }

    // MARK: the overlay (the editor's unsaved text)

    /// `path` as the command line accepts it in an overlay list: relative,
    /// `/`-separated, no `..`, no `.git`, `./` dropped; nil when it is none.
    public static func overlayPath(_ path: String) -> String? {
        guard !path.isEmpty, !path.hasPrefix("/"), !path.contains("\0") else { return nil }
        var parts: [Substring] = []
        for p in path.split(separator: "/", omittingEmptySubsequences: true) {
            if p == "." { continue }
            if p == ".." || p == ".git" { return nil }
            parts.append(p)
        }
        return parts.isEmpty ? nil : parts.joined(separator: "/")
    }

    /// `path` (relative to the editor's project folder) as the command line
    /// names it: relative to `directory`, the main file's folder (relative to
    /// the same project folder; "" for the project folder itself), which is
    /// the command line's project. Nil for a file outside that folder (it is
    /// compared as saved) or a path `overlayPath` refuses.
    public static func path(_ path: String, under directory: String) -> String? {
        guard let p = overlayPath(path) else { return nil }
        guard !directory.isEmpty, directory != "." else { return p }
        guard let d = overlayPath(directory) else { return nil }
        guard p.hasPrefix(d + "/") else { return nil }
        return String(p.dropFirst(d.count + 1))
    }

    /// One overlaid file: its project path and the file that holds its text.
    public struct OverlayEntry: Equatable, Sendable {
        public var path: String
        public var file: String
        public init(path: String, file: String) {
            self.path = path
            self.file = file
        }
    }

    /// The `--overlay` list: each path, then its file, each ended by NUL.
    /// Entries whose path the command line would refuse are left out (their
    /// files are compared as saved), and a path given twice is kept once.
    public static func overlayList(_ entries: [OverlayEntry]) -> Data {
        var data = Data()
        var seen = Set<String>()
        for e in entries {
            guard let path = overlayPath(e.path), !e.file.isEmpty, !e.file.contains("\0"),
                  seen.insert(path).inserted else { continue }
            data.append(contentsOf: Array(path.utf8))
            data.append(0)
            data.append(contentsOf: Array(e.file.utf8))
            data.append(0)
        }
        return data
    }

    // MARK: the command line

    /// `flashtex diff …` for `baseline` against `newMain` (the open
    /// document's main file, as the editor holds it through `overlayList`).
    /// `--json` and `--progress` always; `-o` into the private directory.
    /// `oldOverlayList`: the earlier texts, for `.earlier`.
    public static func diffArguments(baseline: Baseline, oldTarget: String? = nil, newMain: String, oldOverlayList: String? = nil,
                                     overlayList: String?, output: String, mode: String?, host: String?,
                                     tools: Bool) -> [String] {
        var a = ["diff"]
        switch baseline {
        case .lastCommit: a += ["--git", "HEAD"]
        case .commit(let c): a += ["--git", Git.isFullHash(c.hash) ? c.hash : "HEAD"]
        case .path: break
        case .earlier: if let oldOverlayList { a += ["--old-overlay", oldOverlayList] }
        }
        if let overlayList { a += ["--overlay", overlayList] }
        a += ["-o", output, "--json", "--progress"]
        if let mode { a += ["--mode", mode] }
        if let host { a += ["--host", host] }
        if !tools { a.append("--no-tools") }
        a.append("--")
        switch baseline {
        case .lastCommit, .commit: break
        case .path(let p): a.append(oldTarget ?? p)
        case .earlier: a.append(newMain)
        }
        a.append(newMain)
        return a
    }

    // MARK: the answer

    public enum Kind: String, Equatable, Sendable, CaseIterable {
        case added, removed, changed, renumbered, moved
        case figureAdded = "figure added"
        case figureRemoved = "figure removed"
        case figureChanged = "figure changed"

        /// How a list row names it.
        public var title: String {
            switch self {
            case .added: return "Added"
            case .removed: return "Removed"
            case .changed: return "Changed"
            case .renumbered: return "Renumbered"
            case .moved: return "Moved"
            case .figureAdded: return "Figure added"
            case .figureRemoved: return "Figure removed"
            case .figureChanged: return "Figure changed"
            }
        }

        /// Shown lighter and grouped apart: a number moved on, a passage moved.
        public var isSecondary: Bool { self == .renumbered || self == .moved }
        public var isFigure: Bool { self == .figureAdded || self == .figureRemoved || self == .figureChanged }
    }

    /// One mark on a page, in PDF points (y up), its page 1-based.
    public struct Box: Equatable, Sendable {
        public var page: Int
        public var x0: Double, y0: Double, x1: Double, y1: Double
        public init(page: Int, x0: Double, y0: Double, x1: Double, y1: Double) {
            self.page = page
            self.x0 = x0; self.y0 = y0; self.x1 = x1; self.y1 = y1
        }
        public var width: Double { x1 - x0 }
        public var height: Double { y1 - y0 }
    }

    /// One change, as `flashtex diff --json` gives it.
    public struct Change: Equatable, Sendable, Identifiable {
        /// Its place in the command line's list.
        public var id: Int
        public var kind: Kind
        /// The new version's page (1-based) where it is (or, removed, where it was).
        public var page: Int
        public var boxes: [Box]
        public var old: String
        public var new: String
        public var oldPage: Int?
        /// The new version's file, from the main file's folder, and the line
        /// in it (from 1); nil for what a class or a tool made.
        public var file: String?
        public var line: Int?

        public init(id: Int, kind: Kind, page: Int, boxes: [Box], old: String, new: String, oldPage: Int? = nil,
                    file: String? = nil, line: Int? = nil) {
            self.id = id; self.kind = kind; self.page = page; self.boxes = boxes
            self.old = old; self.new = new; self.oldPage = oldPage
            self.file = file; self.line = line
        }

        /// The place in the sources, as one of `Proofread`'s findings (which
        /// the editor goes to); nil without one.
        public var finding: Proofread.Finding? {
            guard let file, let line else { return nil }
            return Proofread.Finding(id: id, kind: kind.rawValue, message: "\(kind.title): \(detail)", file: file, line: line)
        }

        /// What changed, on one line: `old → new`, the added or the removed text.
        public var detail: String {
            let o = shorten(old), n = shorten(new)
            switch kind {
            case .changed, .renumbered: return "\(o) → \(n)"
            case .figureChanged: return old == new || old.isEmpty ? n : "\(o) → \(n)"
            case .added, .moved, .figureAdded: return n
            case .removed, .figureRemoved: return o
            }
        }

        /// "Page 3", or "Page 3 (was 2)" when the old version had it elsewhere.
        public var pageLabel: String {
            if let oldPage, oldPage != page { return "Page \(page) (was \(oldPage))" }
            return "Page \(page)"
        }

        /// What VoiceOver reads for the row.
        public var accessibilityLabel: String {
            let what: String
            switch kind {
            case .changed, .renumbered: what = "\(display(old)) changed to \(display(new))"
            case .figureChanged: what = display(new.isEmpty ? old : new)
            case .added, .moved, .figureAdded: what = display(new)
            case .removed, .figureRemoved: what = display(old)
            }
            return "\(kind.title), \(pageLabel.lowercased()): \(what)"
        }
    }

    /// The changes in `flashtex diff --json`'s output, one object a line;
    /// a line that is not one (or of a kind this version does not know) is
    /// skipped.
    public static func parseChanges(_ data: Data) -> [Change] {
        var out: [Change] = []
        for line in data.split(separator: 0x0A) where !line.isEmpty {
            guard let obj = try? JSONSerialization.jsonObject(with: Data(line)) as? [String: Any],
                  let kindName = obj["kind"] as? String, let kind = Kind(rawValue: kindName),
                  let page = int(obj["page"]) else { continue }
            var boxes: [Box] = []
            for b in obj["boxes"] as? [Any] ?? [] {
                guard let d = b as? [String: Any], let p = int(d["page"]), let r = d["rect"] as? [Any], r.count == 4 else { continue }
                let v = r.compactMap(double)
                guard v.count == 4, v.allSatisfy(\.isFinite) else { continue }
                boxes.append(Box(page: p, x0: min(v[0], v[2]), y0: min(v[1], v[3]), x1: max(v[0], v[2]), y1: max(v[1], v[3])))
            }
            out.append(Change(id: out.count, kind: kind, page: page, boxes: boxes,
                              old: obj["old"] as? String ?? "", new: obj["new"] as? String ?? "",
                              oldPage: int(obj["old_page"]), file: obj["file"] as? String, line: int(obj["line"])))
        }
        return out
    }

    private static func int(_ v: Any?) -> Int? {
        if let n = v as? NSNumber { let d = n.doubleValue; return d.isFinite && d == d.rounded() && abs(d) < 1e9 ? Int(d) : nil }
        return nil
    }

    private static func double(_ v: Any?) -> Double? { (v as? NSNumber)?.doubleValue }

    /// How a run ended.
    public enum Outcome: Equatable, Sendable {
        /// Exit 0: the two typeset the same.
        case same
        /// Exit 1: the changes (only `moved` ones possible too).
        case different([Change])
        /// Exit 2 or anything else: the command line's message.
        case failed(String)
    }

    /// The outcome of `flashtex diff` from its exit status and output.
    public static func outcome(status: Int32, stdout: Data, stderr: Data) -> Outcome {
        switch status {
        case 0: return .same
        case 1:
            let changes = parseChanges(stdout)
            return changes.isEmpty ? .failed("flashtex diff reported differences but listed none.") : .different(changes)
        default:
            return .failed(message(stderr: stderr, status: status))
        }
    }

    /// The error lines of the command line's stderr (`flashtex: …`, not its
    /// stage lines, warnings, usage or the engine hosts' own lines), its
    /// prefix dropped; else its last lines; else the exit status.
    public static func message(stderr: Data, status: Int32) -> String {
        let lines = String(decoding: stderr, as: UTF8.self).split(whereSeparator: \.isNewline).map(String.init)
        let errors = lines.compactMap { l -> String? in
            guard l.hasPrefix("flashtex: "), !l.hasPrefix("flashtex: diff: "), !l.hasPrefix("flashtex: warning: "),
                  !l.hasPrefix("flashtex: wrote ") else { return nil }
            return display(String(l.dropFirst("flashtex: ".count)))
        }
        if !errors.isEmpty { return errors.suffix(8).joined(separator: "\n") }
        let tail = lines.map(display).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.suffix(5)
        if !tail.isEmpty { return tail.joined(separator: "\n") }
        return "flashtex diff stopped (exit status \(status))."
    }

    /// The warnings the command line gave (`flashtex: warning: …`).
    public static func warnings(stderr: Data) -> [String] {
        String(decoding: stderr, as: UTF8.self).split(whereSeparator: \.isNewline).compactMap { l in
            l.hasPrefix("flashtex: warning: ") ? display(String(l.dropFirst("flashtex: warning: ".count))) : nil
        }
    }

    // MARK: progress

    /// Where a run is, from its `--progress` lines.
    public struct Progress: Equatable, Sendable {
        public var fraction: Double = 0
        public var text = "Starting…"
        private var typeset = 0

        public init() {}

        /// Reads one stderr line; true when it moved the progress on.
        @discardableResult
        public mutating func read(_ line: String) -> Bool {
            guard line.hasPrefix("flashtex: diff: ") else { return false }
            switch String(line.dropFirst("flashtex: diff: ".count)).trimmingCharacters(in: .whitespacesAndNewlines) {
            case "preparing": set(0.05, "Preparing the versions…")
            case "typesetting": set(0.1, "Typesetting both versions…")
            case "typeset OLD", "typeset NEW":
                typeset = min(2, typeset + 1)
                set(0.1 + 0.35 * Double(typeset), typeset == 2 ? "Both versions typeset" : "Typesetting both versions (one is done)…")
            case "comparing": set(0.85, "Comparing the pages…")
            case "marking": set(0.95, "Marking the changes on the PDF…")
            default: return false
            }
            return true
        }

        private mutating func set(_ f: Double, _ t: String) {
            fraction = max(fraction, f)
            text = t
        }
    }

    // MARK: the list

    /// A section of the list: the changes, then (lighter) the renumberings
    /// and the moved passages.
    public struct Group: Equatable, Sendable, Identifiable {
        public var id: String
        public var title: String
        public var changes: [Change]
        public var secondary: Bool
    }

    public static func groups(_ changes: [Change]) -> [Group] {
        let byPage = { (cs: [Change]) in cs.sorted { ($0.page, $0.id) < ($1.page, $1.id) } }
        var out: [Group] = []
        let main = byPage(changes.filter { !$0.kind.isSecondary })
        if !main.isEmpty { out.append(Group(id: "changes", title: "Changes", changes: main, secondary: false)) }
        let renumbered = byPage(changes.filter { $0.kind == .renumbered })
        if !renumbered.isEmpty {
            out.append(Group(id: "renumbered", title: "Renumbered (\(renumbered.count))", changes: renumbered, secondary: true))
        }
        let moved = byPage(changes.filter { $0.kind == .moved })
        if !moved.isEmpty {
            out.append(Group(id: "moved", title: "Moved, not marked (\(moved.count))", changes: moved, secondary: true))
        }
        return out
    }

    /// One line over the list: "3 changes: 2 changed, 1 added; 4 renumbered".
    public static func summary(_ changes: [Change]) -> String {
        let main = changes.filter { !$0.kind.isSecondary }
        let renumbered = changes.filter { $0.kind == .renumbered }.count
        let moved = changes.filter { $0.kind == .moved }.count
        func plural(_ n: Int, _ word: String) -> String { "\(n) \(word)\(n == 1 ? "" : "s")" }
        var parts: [String] = []
        if !main.isEmpty {
            let counts = Kind.allCases.filter { !$0.isSecondary }.compactMap { k -> String? in
                let n = main.filter { $0.kind == k }.count
                return n == 0 ? nil : "\(n) \(k.title.lowercased())"
            }
            parts.append("\(plural(main.count, "change")): \(counts.joined(separator: ", "))")
        }
        if renumbered > 0 { parts.append("\(renumbered) renumbered") }
        if moved > 0 { parts.append("\(plural(moved, "passage")) moved") }
        if main.isEmpty, renumbered == 0 { return moved > 0 ? "No differences in the text; \(parts.joined())" : "No differences" }
        return parts.joined(separator: "; ")
    }

    // MARK: text

    /// `s` on one line: control characters (newlines included) and runs of
    /// white space made one space.
    public static func display(_ s: String) -> String {
        var out = ""
        var space = false
        for u in s.unicodeScalars {
            let blank = u.properties.isWhitespace || (u.value < 0x20) || (u.value >= 0x7F && u.value < 0xA0)
                || u.value == 0x2028 || u.value == 0x2029
            if blank {
                space = !out.isEmpty
            } else {
                if space { out.append(" "); space = false }
                out.unicodeScalars.append(u)
            }
        }
        return out
    }

    /// `s` on one line, cut to `max` characters with an ellipsis.
    public static func shorten(_ s: String, max: Int = 80) -> String {
        let d = display(s)
        guard d.count > max else { return d }
        return String(d.prefix(Swift.max(1, max - 1))) + "…"
    }
}
