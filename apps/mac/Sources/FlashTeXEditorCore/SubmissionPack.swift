import Foundation

/// File › Export › Package for Submission… as pure logic: `flashtex pack`'s command
/// line and reading its answer (one JSON object on stdout, stage lines and
/// warnings on stderr). Foundation only: the Mac's sheet
/// (PackageSubmission.swift) runs the process; everything decided here is
/// tested headlessly (Tests/EditorCoreCompareTests).
///
/// The command line proves the archive before it writes it (the files in
/// it, typeset by themselves, give the paper's pages), so an answer here is
/// an archive that builds.
public enum SubmissionPack {
    public enum Format: String, CaseIterable, Sendable, Identifiable {
        case zip = "zip"
        case tarGz = "tar.gz"
        public var id: String { rawValue }
        public var title: String {
            switch self {
            case .zip: return "ZIP (.zip)"
            case .tarGz: return "Gzipped tar (.tar.gz)"
            }
        }
    }

    /// The archive's suggested name: `my paper.tex` → `my paper-source.zip`.
    public static func fileName(main: String, format: Format) -> String {
        let job = ((main as NSString).lastPathComponent as NSString).deletingPathExtension
        return "\(job.isEmpty ? "document" : job)-source.\(format.rawValue)"
    }

    /// `flashtex pack …`: an argument array (never a shell), the paper last,
    /// as a path that cannot be read as an option (it is absolute).
    public static func arguments(main: String, output: String, stripComments: Bool, overlayList: String?,
                                 mode: String, host: String) -> [String] {
        var a = ["pack", "--json", "--progress", "--mode", mode, "--host", host, "-o", output]
        if stripComments { a.append("--strip-comments") }
        if let overlayList { a += ["--overlay", overlayList] }
        a.append(main)
        return a
    }

    /// Where a packed file came from.
    public enum Origin: String, Sendable {
        case project, tool, tree, added
        /// Said after the file's name (nil: the project's own).
        public var note: String? {
            switch self {
            case .project, .added: return nil
            case .tool: return "made by a tool"
            case .tree: return "from your own TeX tree"
            }
        }
    }

    public struct File: Equatable, Sendable, Identifiable {
        public var path: String
        public var bytes: Int
        public var origin: Origin
        public var id: String { path }
        public init(path: String, bytes: Int, origin: Origin) {
            self.path = path; self.bytes = bytes; self.origin = origin
        }
    }

    public struct Answer: Equatable, Sendable {
        public var files: [File]
        /// The project's files the paper does not use.
        public var leftOut: [String]
        public var warnings: [String]
        public var pages: Int
        public var comments: Int
        public var commentsRemoved: Bool

        /// "12 files, 34 pages; 56 comments removed".
        public var summary: String {
            func plural(_ n: Int, _ word: String) -> String { "\(n) \(word)\(n == 1 ? "" : "s")" }
            var s = "\(plural(files.count, "file")). Typeset again from these files alone: the same \(plural(pages, "page"))."
            if commentsRemoved { s += " \(plural(comments, "comment")) removed." }
            return s
        }
    }

    /// The archive's description from stdout; nil when it is not one.
    public static func answer(stdout: Data) -> Answer? {
        guard let o = (try? JSONSerialization.jsonObject(with: stdout)) as? [String: Any],
              let list = o["files"] as? [[String: Any]] else { return nil }
        func texts(_ key: String) -> [String] { (o[key] as? [String] ?? []).map(VersionCompare.display) }
        func int(_ v: Any?) -> Int { (v as? NSNumber)?.intValue ?? 0 }
        return Answer(
            files: list.compactMap { f in
                guard let path = f["path"] as? String else { return nil }
                return File(path: VersionCompare.display(path), bytes: int(f["bytes"]),
                            origin: (f["from"] as? String).flatMap(Origin.init) ?? .project)
            },
            leftOut: texts("left_out"), warnings: texts("warnings"), pages: int(o["pages"]),
            comments: int(o["comments"]), commentsRemoved: (o["comments_removed"] as? Bool) ?? false)
    }

    /// Why nothing was packed (or `command`'s failure): the command line's own message (`flashtex: …`
    /// that is no stage line or warning), else its last lines.
    public static func message(stderr: Data, status: Int32, command: String = "pack") -> String {
        let lines = String(decoding: stderr, as: UTF8.self).split(whereSeparator: \.isNewline).map(String.init)
        let errors = lines.compactMap { l -> String? in
            guard l.hasPrefix("flashtex: "), !l.hasPrefix("flashtex: \(command): "), !l.hasPrefix("flashtex: warning: ") else { return nil }
            let s = VersionCompare.display(String(l.dropFirst("flashtex: ".count)))
            return s.prefix(1).uppercased() + s.dropFirst()
        }
        if !errors.isEmpty { return errors.suffix(8).joined(separator: "\n") }
        let tail = lines.map(VersionCompare.display).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }.suffix(5)
        if !tail.isEmpty { return tail.joined(separator: "\n") }
        return "flashtex \(command) stopped (exit status \(status))."
    }

    /// What a run is doing, from a `--progress` line; nil for another line.
    public static func stage(_ line: String) -> String? {
        switch line.trimmingCharacters(in: .whitespacesAndNewlines) {
        case "flashtex: pack: typesetting": return "Typesetting the paper to see which files it reads…"
        case "flashtex: pack: checking": return "Typesetting the packed files by themselves, to check them…"
        default: return nil
        }
    }
}
