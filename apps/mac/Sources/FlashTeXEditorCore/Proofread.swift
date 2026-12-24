import Foundation

/// File › Check Before Submitting… as pure logic: `flashtex proofread`'s
/// command line, reading what it found (one JSON object a line on stdout)
/// and grouping it for the sheet. Foundation only: the Mac's sheet
/// (ProofreadSheet.swift) runs the process; everything decided here is
/// tested headlessly (Tests/EditorCoreCompareTests).
public enum Proofread {
    /// One thing to look at.
    public struct Finding: Equatable, Sendable, Identifiable {
        /// Its place in the list.
        public var id: Int
        public var kind: String
        public var message: String
        /// The file, from the main file's folder, and the line in it (from 1).
        public var file: String?
        public var line: Int?
        /// The PDF's page (from 1).
        public var page: Int?

        public init(id: Int, kind: String, message: String, file: String? = nil, line: Int? = nil, page: Int? = nil) {
            self.id = id; self.kind = kind; self.message = message
            self.file = file; self.line = line; self.page = page
        }

        /// "sections/intro.tex, line 4" or "Page 3".
        public var place: String {
            if let file { return line.map { "\(file), line \($0)" } ?? file }
            return page.map { "Page \($0)" } ?? ""
        }
    }

    /// Findings of one kind, under one heading.
    public struct Group: Equatable, Sendable, Identifiable {
        public var title: String
        public var findings: [Finding]
        public var id: String { title }
    }

    /// The headings, in the order they are shown: what must be put right
    /// first, matters of taste last.
    static let titles: [(kind: String, title: String)] = [
        ("error", "Errors"),
        ("undefined", "References and citations that print as ?"),
        ("label-twice", "Labels defined more than once"),
        ("label-before-caption", "Labels before their caption"),
        ("leftover", "Notes and filler left in"),
        ("repeated-word", "Words written twice"),
        ("unmentioned", "Figures and tables the text does not refer to"),
        ("bibliography", "The bibliography"),
        ("quotation-mark", "Quotation marks the wrong way round"),
        ("in-the-margin", "Lines sticking out into the margin"),
        ("font-not-embedded", "Fonts that are not embedded"),
        ("type-3-font", "Type 3 fonts"),
        ("low-resolution", "Pictures with too few pixels for their size"),
    ]

    /// `findings` under their headings; a kind this version does not know
    /// comes last, as "Other".
    public static func groups(_ findings: [Finding]) -> [Group] {
        groups(findings, titles: titles)
    }

    static func groups(_ findings: [Finding], titles: [(kind: String, title: String)]) -> [Group] {
        var out = titles.compactMap { t -> Group? in
            let of = findings.filter { $0.kind == t.kind }
            return of.isEmpty ? nil : Group(title: t.title, findings: of)
        }
        let other = findings.filter { f in !titles.contains { $0.kind == f.kind } }
        if !other.isEmpty { out.append(Group(title: "Other", findings: other)) }
        return out
    }

    /// "Nothing to look at" or "7 things to look at".
    public static func summary(_ findings: [Finding]) -> String {
        switch findings.count {
        case 0: return "Nothing to look at"
        case 1: return "1 thing to look at"
        default: return "\(findings.count) things to look at"
        }
    }

    /// `flashtex proofread …`: an argument array (never a shell), the paper
    /// last, as a path that cannot be read as an option (it is absolute).
    public static func arguments(main: String, overlayList: String?, mode: String, host: String) -> [String] {
        var a = ["proofread", "--json", "--progress", "--mode", mode, "--host", host]
        if let overlayList { a += ["--overlay", overlayList] }
        a.append(main)
        return a
    }

    /// The findings on stdout; nil when a line is not one.
    public static func findings(stdout: Data) -> [Finding]? {
        var out: [Finding] = []
        for line in stdout.split(separator: 0x0A) {
            guard let o = (try? JSONSerialization.jsonObject(with: Data(line))) as? [String: Any],
                  let kind = o["kind"] as? String, let message = o["message"] as? String else { return nil }
            func int(_ key: String) -> Int? { (o[key] as? NSNumber)?.intValue }
            out.append(Finding(id: out.count, kind: kind, message: sentence(VersionCompare.display(message)),
                               file: o["file"] as? String, line: int("line"), page: int("page")))
        }
        return out
    }

    /// The first letter in upper case, but a file's name or a command as
    /// it is ("plot.pdf: …").
    static func sentence(_ s: String) -> String {
        let first = s.prefix { !$0.isWhitespace }
        guard first.allSatisfy(\.isLetter) else { return s }
        return s.prefix(1).uppercased() + s.dropFirst()
    }

    /// What a run is doing, from a `--progress` line; nil for another line.
    public static func stage(_ line: String) -> String? {
        switch line.trimmingCharacters(in: .whitespacesAndNewlines) {
        case "flashtex: proofread: typesetting": return "Typesetting the paper…"
        case "flashtex: proofread: reading": return "Reading the source and the PDF…"
        default: return nil
        }
    }

    /// A file named from the main file's folder, as the project names it.
    /// nil: outside the project.
    public static func projectPath(_ file: String, mainDirectory: String) -> String? {
        guard !file.hasPrefix("/") else { return nil }
        var parts = mainDirectory.split(separator: "/").filter { $0 != "." }.map(String.init)
        for p in file.split(separator: "/") where p != "." {
            if p == ".." {
                guard !parts.isEmpty else { return nil }
                parts.removeLast()
            } else {
                parts.append(String(p))
            }
        }
        return parts.isEmpty ? nil : parts.joined(separator: "/")
    }

    /// Where line `n` of `old` is in `new`, the text after some edits: a
    /// line that is still there, else the place where it was.
    public static func line(_ n: Int, of old: String, in new: String) -> Int {
        guard old != new else { return n }
        var i = 0, j = 0
        for r in VersionHistory.rows(old: old, new: new, context: nil) {
            switch r.kind {
            case .added: j += 1
            case .removed:
                i += 1
                if i == n { return j + 1 }
            default:
                i += 1; j += 1
                if i == n { return j }
            }
        }
        return max(1, j)
    }

    /// The UTF-16 range of line `n` (from 1) without its end; past the last
    /// line, the text's end.
    public static func range(ofLine n: Int, in text: String) -> NSRange {
        let ns = text as NSString
        var start = 0
        for _ in 1 ..< max(1, n) {
            let next = NSMaxRange(ns.lineRange(for: NSRange(location: start, length: 0)))
            if next >= ns.length { return NSRange(location: ns.length, length: 0) }
            start = next
        }
        var end = 0
        ns.getLineStart(nil, end: nil, contentsEnd: &end, for: NSRange(location: start, length: 0))
        return NSRange(location: start, length: end - start)
    }
}
