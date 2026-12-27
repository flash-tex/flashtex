import Foundation

/// File › Export › Export Accessible PDF… as pure logic: `flashtex accessible`'s
/// command line and what it leaves for the author to do, which are findings
/// as `Proofread` has them. Foundation only: the Mac's sheet
/// (AccessiblePDFSheet.swift) runs the process; everything decided here is
/// tested headlessly (Tests/EditorCoreCompareTests).
public enum AccessiblePDF {
    /// The PDF's suggested name: `my paper.tex` → `my paper-accessible.pdf`.
    public static func fileName(main: String) -> String {
        let job = ((main as NSString).lastPathComponent as NSString).deletingPathExtension
        return "\(job.isEmpty ? "document" : job)-accessible.pdf"
    }

    /// What the author says of the paper; nothing said is left to the paper.
    public struct Choices: Equatable, Sendable {
        public var title = ""
        /// A language tag, like en-GB.
        public var language = ""
        /// How many rows at the top of every table are its headings.
        public var headerRows = 0
        public init(title: String = "", language: String = "", headerRows: Int = 0) {
            self.title = title; self.language = language; self.headerRows = headerRows
        }
    }

    /// `flashtex accessible …`: an argument array (never a shell), the paper
    /// last, as a path that cannot be read as an option (it is absolute).
    public static func arguments(main: String, output: String, choices: Choices, overlayList: String?,
                                 mode: String, host: String) -> [String] {
        var a = ["accessible", "--json", "--progress", "--mode", mode, "--host", host, "-o", output]
        let title = trimmed(choices.title), language = trimmed(choices.language)
        if !title.isEmpty { a += ["--title", title] }
        if !language.isEmpty { a += ["--lang", language] }
        if choices.headerRows > 0 { a += ["--header-rows", String(choices.headerRows)] }
        if let overlayList { a += ["--overlay", overlayList] }
        a.append(main)
        return a
    }

    static func trimmed(_ s: String) -> String {
        s.components(separatedBy: .newlines).joined(separator: " ").trimmingCharacters(in: .whitespaces)
    }

    /// Whether the command line takes `text` for a language: nothing (the
    /// paper's own), or letters and digits in parts of up to eight, with
    /// hyphens between.
    public static func isLanguage(_ text: String) -> Bool {
        let t = trimmed(text)
        return t.isEmpty || t.count >= 2 && t.split(separator: "-", omittingEmptySubsequences: false).allSatisfy { p in
            (1 ... 8).contains(p.count) && p.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber) }
        }
    }

    /// Whether the paper opens with a `\DocumentMetadata` of its own: that
    /// says what `Choices` would, and the command line then takes none.
    public static func saysItself(_ main: String) -> Bool {
        main.split(whereSeparator: \.isNewline).contains { line in
            guard let at = line.range(of: "\\DocumentMetadata") else { return false }
            return !line[..<at.lowerBound].contains("%")
        }
    }

    static let titles: [(kind: String, title: String)] = [
        ("error", "Errors"),
        ("no-title", "The title"),
        ("no-description", "Pictures without a description"),
        ("heading-level", "Headings that skip a level"),
        ("table-headings", "Tables without headings"),
        ("untagged", "Text or drawings left without a tag"),
        ("font-not-embedded", "Fonts that are not embedded"),
        ("font-without-text", "Fonts that do not say which characters they have"),
        ("low-contrast", "Text that is hard to read against what is behind it"),
    ]

    /// What is left to do under its headings, in the order it is shown.
    public static func groups(_ findings: [Proofread.Finding]) -> [Proofread.Group] {
        Proofread.groups(findings, titles: titles)
    }

    public static func summary(_ findings: [Proofread.Finding]) -> String {
        switch findings.count {
        case 0: return "Nothing left to do that a program can tell"
        case 1: return "1 thing left for you to do"
        default: return "\(findings.count) things left for you to do"
        }
    }

    /// What a run is doing, from a `--progress` line; nil for another line.
    public static func stage(_ line: String) -> String? {
        switch line.trimmingCharacters(in: .whitespacesAndNewlines) {
        case "flashtex: accessible: typesetting": return "Typesetting the paper with its structure…"
        case "flashtex: accessible: reading": return "Reading the PDF…"
        default: return nil
        }
    }
}
