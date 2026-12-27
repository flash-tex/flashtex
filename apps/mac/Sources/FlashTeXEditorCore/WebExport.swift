import Foundation

/// File › Export › Export as Web Page or E-Book… as pure logic: `flashtex web`'s
/// command line and what it says of the file it wrote. Foundation only: the
/// Mac's sheet (WebExportSheet.swift) runs the process; everything decided
/// here is tested headlessly (Tests/EditorCoreCompareTests).
public enum WebExport {
    public enum Format: String, CaseIterable, Sendable {
        /// Text that fits the screen it is read on.
        case reading
        case ebook
        /// The pages as they are in the PDF.
        case pages

        public var title: String {
            switch self {
            case .reading: return "Web page, as text that fits the screen"
            case .ebook: return "E-book (EPUB)"
            case .pages: return "Web page, with the pages as in the PDF"
            }
        }

        public var explanation: String {
            switch self {
            case .reading:
                return "The text fills any screen, a phone's too, light or dark; formulas and pictures are drawn as in the PDF. One file that needs nothing else."
            case .ebook:
                return "For an e-reader, or a books app on a phone, a tablet or a computer, with a file for each chapter or section."
            case .pages:
                return "Every page looks as in the PDF, with text to select and links that work. Slides can be shown from it, full screen. One file that needs nothing else."
            }
        }

        public var fileExtension: String { self == .ebook ? "epub" : "html" }

        /// Typeset with LaTeX's tags, which say what each part is; so not
        /// for Beamer, and slower.
        public var usesTags: Bool { self != .pages }
    }

    public struct Choices: Equatable, Sendable {
        public var format = Format.reading
        /// Nothing said: the paper's own.
        public var title = ""
        /// A language tag, like en-GB; not for pages, nor for a paper that
        /// says it in a `\DocumentMetadata` of its own.
        public var language = ""
        /// The `\note`s of slides go into the page (pages only): whoever has
        /// the file can read them.
        public var speakerNotes = false
        public init(format: Format = .reading, title: String = "", language: String = "", speakerNotes: Bool = false) {
            self.format = format; self.title = title; self.language = language; self.speakerNotes = speakerNotes
        }
    }

    /// The file's suggested name: `my paper.tex` → `my paper.epub`.
    public static func fileName(main: String, format: Format) -> String {
        let job = ((main as NSString).lastPathComponent as NSString).deletingPathExtension
        return "\(job.isEmpty ? "document" : job).\(format.fileExtension)"
    }

    /// `flashtex web …`: an argument array (never a shell), the paper last,
    /// as a path that cannot be read as an option (it is absolute). `output`
    /// ends in the format's extension, by which an e-book is known.
    public static func arguments(main: String, output: String, choices: Choices, saysItself: Bool, overlayList: String?,
                                 mode: String, host: String) -> [String] {
        var a = ["web", "--progress", "--mode", mode, "--host", host, "-o", output]
        let title = AccessiblePDF.trimmed(choices.title), language = AccessiblePDF.trimmed(choices.language)
        if choices.format == .reading { a.append("--reflow") }
        if !title.isEmpty { a += ["--title", title] }
        if choices.format.usesTags, !saysItself, !language.isEmpty { a += ["--lang", language] }
        if choices.format == .pages, choices.speakerNotes { a.append("--notes") }
        if let overlayList { a += ["--overlay", overlayList] }
        a.append(main)
        return a
    }

    /// Whether the paper is Beamer slides, which LaTeX cannot tag: the
    /// format is then `.pages`, whatever was last chosen.
    public static func isBeamer(_ main: String) -> Bool {
        for line in main.split(whereSeparator: \.isNewline) {
            let code = line.prefix { $0 != "%" }
            guard let at = code.range(of: "\\documentclass") else { continue }
            var rest = code[at.upperBound...]
            if rest.first == "[", let end = rest.firstIndex(of: "]") { rest = rest[rest.index(after: end)...] }
            return rest.hasPrefix("{beamer}")
        }
        return false
    }

    /// What a run is doing, from a `--progress` line; nil for another line.
    public static func stage(_ line: String, format: Format) -> String? {
        switch line.trimmingCharacters(in: .whitespacesAndNewlines) {
        case "flashtex: web: typesetting":
            return format.usesTags ? "Typesetting the paper with its structure…" : "Typesetting the paper…"
        case "flashtex: web: reading": return format == .ebook ? "Making the e-book…" : "Making the page…"
        default: return nil
        }
    }

    /// What the command line says of the file it wrote, for the user: LaTeX's
    /// errors, and what is not in it. (Those of the pages come as `build`
    /// prints them, before the file; else all is said after it.)
    public static func remarks(stderr: Data) -> [String] {
        var out: [String] = [], wrote = false
        for l in lines(stderr) {
            guard l.hasPrefix("flashtex: ") else {
                if !wrote, l.contains(": error: ") { out.append(VersionCompare.display(l)) }
                continue
            }
            let s = VersionCompare.display(String(l.dropFirst("flashtex: ".count)))
            if s.hasPrefix("wrote ") { wrote = true; continue }
            guard wrote else { continue }
            if s.contains("(--notes puts them there)") {
                // (its options are the sheet's here)
                out.append("The notes for the speaker are not in it.")
            } else if s.hasPrefix("not in it: ") || s.hasPrefix("no slide has ") {
                out.append(s.prefix(1).uppercased() + s.dropFirst())
            } else {
                out.append(s) // (a file's name stays as it is)
            }
        }
        return out
    }

    /// Why there is no file: the command line's own words, less the mode it
    /// says it has.
    public static func failure(stderr: Data, status: Int32) -> String {
        let said = lines(stderr).filter { !$0.hasPrefix("flashtex: classic mode (") && !$0.hasPrefix("flashtex: unicode mode (") }
        return SubmissionPack.message(stderr: Data(said.joined(separator: "\n").utf8), status: status, command: "web")
    }

    private static func lines(_ stderr: Data) -> [String] {
        String(decoding: stderr, as: UTF8.self).split(whereSeparator: \.isNewline).map(String.init)
    }
}
