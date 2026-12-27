import Foundation
import Observation
import FlashTeXProtocol

/// The words of a LaTeX source, by what they are part of, and its formulas,
/// read from the source alone. Pure and synchronous — callers that scan on
/// every keystroke (`WordCountModel` below) do so off the main thread and
/// debounced; this type itself has no threading opinion.
///
/// The rules are `flashtex count`'s (`docs/user/compiler.md`, "Counting
/// words"): what prints as prose counts. The preamble, comments, listings,
/// drawings, the bibliography, formulas (counted as such) and what a command
/// only sets (`\label`, `[htbp]`, `{lcc}`, `\textcolor{red}`) do not. A command
/// not known here is taken to print its arguments, but not its options; user
/// macros are not expanded. Included files count where they are read.
enum DocumentStatistics {
    /// Word/block totals. `totalWords` is what the status bar shows.
    struct Counts: Equatable, Sendable {
        /// In the text, outside tables, headings, captions and footnotes.
        var bodyWords = 0
        var tableWords = 0
        var headerWords = 0
        var captionWords = 0
        var footnoteWords = 0
        var inlineMath = 0
        var displayMath = 0
        var totalWords: Int { bodyWords + tableWords + headerWords + captionWords + footnoteWords }
    }

    /// One heading's span: everything from its title to the next heading (of
    /// any level) in the same document. `documentPath` is set only when the
    /// aggregate covers more than one open document (see `analyze(documents:)`).
    struct SectionBreakdown: Equatable, Sendable {
        var documentPath: String?
        /// `part`/`chapter` 0 … `paragraph`/`subparagraph` 4/5 (`DocumentOutline.sectionLevels`).
        var level: Int
        var title: String
        var counts: Counts
        /// Where the heading's command starts in its document, in UTF-8.
        var offset = 0
    }

    /// Result of scanning one document.
    struct Result: Equatable, Sendable {
        var counts: Counts
        var sections: [SectionBreakdown]
        /// True when the document exceeded `maxScannedBytes` and was not scanned (counts are all zero).
        var truncated: Bool = false
    }

    /// Result of scanning the open document set (`analyze(documents:)`).
    struct AggregateResult: Equatable, Sendable {
        var total: Counts
        var sections: [SectionBreakdown]
        var documentCount: Int
        var truncated: Bool = false
    }

    /// Documents longer than this are not scanned (mirrors `DocumentOutline.maxScannedUTF16`'s
    /// guard against a pathological rescan); the bench in docs/evidence covers up to 500 KB.
    static let maxScannedBytes = 4 * 1024 * 1024

    /// Scans one document's full text.
    static func analyze(_ text: String) -> Result {
        guard text.utf8.count <= maxScannedBytes else { return Result(counts: Counts(), sections: [], truncated: true) }
        let scanner = Scanner(files: [:])
        scanner.run("", text)
        return Result(counts: scanner.total, sections: scanner.sections)
    }

    /// Scans the first document, with each of the others where it is read
    /// (`\input`, `\include`, `\subfile`). Those that nothing reads are
    /// scanned after it, unless the documents are a project's (`isProject`):
    /// what the preamble or a comment names there is not text. Section titles
    /// are tagged with their owning path only when there is more than one
    /// document, so a single-file project's popover stays unlabeled.
    static func analyze(documents: [(path: String, text: String)], isProject: Bool = false) -> AggregateResult {
        let small = documents.filter { $0.text.utf8.count <= maxScannedBytes }
        let scanner = Scanner(files: Dictionary(small.map { ($0.path, $0.text) }, uniquingKeysWith: { first, _ in first }))
        for (n, document) in small.enumerated() where !scanner.read.contains(document.path) {
            if isProject, n > 0 || document.path != documents[0].path { break }
            scanner.run(document.path, document.text)
        }
        var sections = scanner.sections
        if documents.count == 1 { for i in sections.indices { sections[i].documentPath = nil } }
        return AggregateResult(total: scanner.total, sections: sections, documentCount: documents.count,
                               truncated: small.count < documents.count)
    }

    /// Word count of one UTF-16 range of `text` (the editor selection), using
    /// the same scan — so a selection that happens to contain, say, a whole
    /// math block is excluded the same way the full-document count excludes it.
    static func wordCount(inSelection text: String, utf16Range: NSRange) -> Int {
        guard utf16Range.length > 0 else { return 0 }
        let ns = text as NSString
        guard utf16Range.location >= 0, utf16Range.location + utf16Range.length <= ns.length else { return 0 }
        return analyze(ns.substring(with: utf16Range)).counts.totalWords
    }

    // MARK: - Scanner

    /// What a command does with its arguments, one letter each: `x` it does
    /// not print, `w` prints as one word, `h` is a heading, `c` a caption,
    /// `f` a footnote, `t` text. Options in between do not print.
    private static let arguments: [String: String] = {
        let kinds: [(String, String)] = [
            ("x", """
            label ref eqref pageref cref Cref cpageref vref Vref vpageref autoref nameref subref labelcref url path \
            nolinkurl includegraphics includepdf includesvg includestandalone bibliography addbibresource \
            bibliographystyle printbibliography bibitem bibentry usepackage RequirePackage documentclass pagestyle \
            thispagestyle pagenumbering graphicspath hypersetup geometry usetikzlibrary usepgfplotslibrary pgfplotsset \
            tikzset tcbset tcbuselibrary lstset captionsetup sisetup hspace vspace phantom hphantom vphantom color \
            pagecolor rowcolor columncolor cellcolor theoremstyle selectlanguage newcounter stepcounter refstepcounter \
            newlength newsavebox usebox value linespread setstretch enlargethispage todo missingfigure index glossary \
            hyphenation cline cmidrule includeonly newif lstinputlisting verbatiminput pdfbookmark setmainfont \
            setsansfont setmonofont setmathfont special directlua usetheme usecolortheme usefonttheme arabic roman \
            Roman alph Alph bookmarksetup setlist ccsdesc
            """),
            ("xx", """
            setlength addtolength setcounter addtocounter settowidth settoheight rule sbox savebox addtocontents \
            fontsize colorlet newcommand renewcommand providecommand DeclareRobustCommand DeclareMathOperator \
            newcolumntype newtheorem newglossaryentry nomenclature inputminted pgfmathsetmacro setbeamertemplate \
            setbeamercolor setbeamerfont setbeamersize
            """),
            ("xxx", """
            newenvironment renewenvironment definecolor addcontentsline newacronym NewDocumentCommand \
            RenewDocumentCommand ProvideDocumentCommand DeclareDocumentCommand DeclarePairedDelimiter
            """),
            ("xxxx", "NewDocumentEnvironment RenewDocumentEnvironment"),
            ("xt", """
            href hyperlink hypertarget textcolor colorbox foreignlanguage parbox raisebox scalebox rotatebox adjustbox \
            ifthenelse
            """),
            ("xxt", "fcolorbox resizebox multicolumn multirow"),
            ("tx", "texorpdfstring"),
            ("w", "gls Gls glspl Glspl acrshort acrlong acrfull ac Ac acs acl acf acp num si unit ang"),
            ("wx", "SI qty numrange"),
            ("wxx", "SIrange qtyrange"),
            ("f", "footnote footnotetext thanks endnote marginpar marginnote sidenote"),
            ("c", "caption subcaption"),
            ("xc", "captionof"),
            ("ct", "subcaptionbox"),
            ("h", "title subtitle frametitle framesubtitle"),
        ]
        var out: [String: String] = [:]
        for (kind, names) in kinds { for name in names.split(separator: " ") { out[String(name)] = kind } }
        return out
    }()
    private static func set(_ names: String) -> Set<String> { Set(names.split(separator: " ").map(String.init)) }
    private static let verbatimEnvironments = set("""
    verbatim Verbatim BVerbatim LVerbatim SaveVerbatim VerbatimOut alltt lstlisting minted tcblisting filecontents \
    luacode asy comment
    """)
    /// Drawings, lists of works, a program's.
    private static let passedOver = set("""
    tikzpicture pgfpicture tikzcd circuitikz picture pspicture forest axis thebibliography CCSXML
    """)
    private static let mathEnvironments = set("""
    equation align alignat flalign gather multline eqnarray IEEEeqnarray displaymath dmath xalignat math
    """)
    /// How many arguments an environment starts with that do not print.
    private static let settings: [String: Int] = {
        var out: [String: Int] = [:]
        for name in set("""
        tabular longtable tabu tblr longtblr minipage multicols multicols* adjustbox spacing subfigure subtable column \
        otherlanguage otherlanguage* varwidth turn rotate supertabular mpsupertabular xtabular savenotes textblock
        """) { out[name] = 1 }
        for name in set("tabular* tabularx tabulary wrapfigure wraptable list adjustwidth xltabular CJK CJK*") { out[name] = 2 }
        return out
    }()
    /// Environments of cells.
    private static let tables = set("""
    tabular tabularx tabulary tabu tblr longtable longtblr xltabular xtabular supertabular mpsupertabular NiceTabular
    """)
    /// Commands that change how a word looks, and accents: neither ends it.
    private static let inWord = set("""
    textbf textit textsl textsc texttt textsf textrm textmd textup textnormal textsuperscript textsubscript emph \
    underline uline uppercase lowercase MakeUppercase MakeLowercase mbox text bf it em sl sc tt rm sf bfseries itshape \
    slshape scshape ttfamily sffamily rmfamily normalfont c v H u k r b d t G U
    """)
    /// Commands that are a letter, or a name of letters, and how they read.
    static let letters: [String: String] = [
        "ss": "ß", "ae": "æ", "AE": "Æ", "oe": "œ", "OE": "Œ", "aa": "å", "AA": "Å", "o": "ø", "O": "Ø", "l": "ł",
        "L": "Ł", "i": "i", "j": "j", "dh": "ð", "DH": "Ð", "th": "þ", "TH": "Þ", "dj": "đ", "DJ": "Đ", "ng": "ŋ",
        "NG": "Ŋ", "TeX": "TeX", "LaTeX": "LaTeX", "LaTeXe": "LaTeX2e", "BibTeX": "BibTeX", "XeTeX": "XeTeX",
        "XeLaTeX": "XeLaTeX", "LuaTeX": "LuaTeX", "LuaLaTeX": "LuaLaTeX", "pdfTeX": "pdfTeX", "pdfLaTeX": "pdfLaTeX",
        "TikZ": "TikZ",
    ]
    /// The accents as characters that go on the letter before.
    static let accents: [String: String] = [
        "'": "\u{301}", "`": "\u{300}", "\"": "\u{308}", "^": "\u{302}", "~": "\u{303}", "=": "\u{304}", ".": "\u{307}",
        "c": "\u{327}", "v": "\u{30C}", "H": "\u{30B}", "u": "\u{306}", "k": "\u{328}", "r": "\u{30A}", "b": "\u{331}",
        "d": "\u{323}",
    ]

    /// A port of `crates/flashtex-build/src/count/scan.rs`, whose rules these
    /// are: the two are held together by the cases in
    /// `crates/flashtex-build/tests/word-count.json`.
    private final class Scanner {
        private enum Part { case text, heading, caption, footnote }
        private struct Group { var before: Part; var skip: Int; var level: Int? }

        private let files: [String: String]
        private var bytes: [UInt8] = []
        private var idx = 0
        private var part: Part = .text
        private var groups: [Group] = []
        /// In a word; a mark that may be in one came after its last letter.
        private var word = false
        private var mark: UInt32?
        private var lastIsDigit = false
        private var over = false
        /// How many tables are open.
        private var inTables = 0
        private var inside: [String] = []
        /// The heading being read, and an accent for its next letter.
        private var title: String?
        private var accent: String?
        private(set) var total = Counts()
        private(set) var sections: [SectionBreakdown] = []
        private(set) var read: Set<String> = []

        /// `files`: what `\input` and `\include` find, by path.
        init(files: [String: String]) { self.files = files }

        func run(_ path: String, _ text: String) {
            let (outerBytes, outerIdx, depth) = (bytes, idx, groups.count)
            if inside.isEmpty { endWord(); (over, inTables) = (false, 0) }
            read.insert(path)
            inside.append(path)
            bytes = Array(text.utf8)
            idx = textStart()
            scan()
            inside.removeLast()
            // (`\subfile`'s files have an `\end{document}` of their own)
            if !inside.isEmpty { over = false }
            // (a group left open is the file's)
            if groups.count > depth {
                part = groups[depth].before
                groups.removeSubrange(depth...)
                finishTitle(level: 1)
            }
            (bytes, idx) = (outerBytes, outerIdx)
        }

        /// After the `\begin{document}` that no comment has; 0 without one.
        private func textStart() -> Int {
            let begin = Array("\\begin{document}".utf8)
            var from = 0
            while let at = find(begin, from: from) {
                var start = at
                while start > 0, bytes[start - 1] != 0x0A { start -= 1 }
                var slash = false, comment = false
                for b in bytes[start..<at] {
                    if b == 0x25, !slash { comment = true }
                    slash = b == 0x5C && !slash
                }
                if !comment { return at + begin.count }
                from = at + begin.count
            }
            return 0
        }

        private func scan() {
            while idx < bytes.count, !over {
                let b = bytes[idx]
                switch b {
                case 0x5C: command()
                case 0x25: // %: the line's end is in the comment, and what the next line starts with is no space
                    skipLine()
                    if idx < bytes.count { idx += 1 }
                    while idx < bytes.count, bytes[idx] == 0x20 || bytes[idx] == 0x09 { idx += 1 }
                case 0x24:
                    if idx + 1 < bytes.count, bytes[idx + 1] == 0x24 { formula(displayed: true); idx += 2; past([0x24, 0x24]) }
                    else { formula(displayed: false); idx += 1; past([0x24]) }
                case 0x7B:
                    if idx > 0, bytes[idx - 1] == 0x7D { endWord() } // two arguments are not one word
                    open(part)
                    idx += 1
                case 0x7D:
                    idx += 1
                    guard let group = groups.popLast() else { break }
                    if group.before != part { endWord() }
                    part = group.before
                    if let level = group.level { finishTitle(level: level) }
                    for _ in 0..<group.skip { skipArgument() }
                case ..<0x80:
                    if isLetter(b) { letters(); continue }
                    character(UInt32(b))
                    idx += 1
                default:
                    if let (scalar, length) = scalar(at: idx) { character(scalar); idx += length } else { letter(0xFFFD); idx += 1 }
                }
            }
        }

        // MARK: characters

        private func isLetter(_ b: UInt8) -> Bool { (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A) }
        private func isSpace(_ b: UInt8) -> Bool { b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D }

        private func scalar(at k: Int) -> (UInt32, Int)? {
            let b = bytes[k]
            let length = b >= 0xF0 ? 4 : b >= 0xE0 ? 3 : 2
            guard b >= 0xC2, b < 0xF8, k + length <= bytes.count else { return nil }
            var value = UInt32(b) & (length == 4 ? 0x07 : length == 3 ? 0x0F : 0x1F)
            for j in 1..<length {
                let c = bytes[k + j]
                guard c & 0xC0 == 0x80 else { return nil }
                value = value << 6 | UInt32(c & 0x3F)
            }
            return (value, length)
        }

        /// Characters that are a word each: Han, kana, hangul and the CJK
        /// symbols, as `texcount -utf8` has them (#2701).
        private static func isAlone(_ v: UInt32) -> Bool {
            switch v {
            case 0x1100...0x11FF, 0x3130...0x318F, 0xA960...0xA97F, 0xAC00...0xD7FF, 0x3001...0x303F, 0x3040...0x30FF,
                 0x31F0...0x31FF, 0xFF66...0xFF9F, 0x3400...0x4DBF, 0x4E00...0x9FFF, 0xF900...0xFAFF, 0x20000...0x3FFFF: true
            default: false
            }
        }

        private static func isCombining(_ v: UInt32) -> Bool {
            switch v {
            case 0x300...0x36F, 0x483...0x487, 0x591...0x5C7, 0x610...0x61A, 0x64B...0x65F, 0x900...0x903, 0x93A...0x94F,
                 0x200C...0x200D, 0xFE00...0xFE0F: true
            default: false
            }
        }

        private static func isAlphanumeric(_ v: UInt32) -> Bool {
            if v < 0x80 { return (v >= 0x30 && v <= 0x39) || (v >= 0x41 && v <= 0x5A) || (v >= 0x61 && v <= 0x7A) }
            guard let s = Unicode.Scalar(v) else { return false }
            if s.properties.isAlphabetic { return true }
            switch s.properties.generalCategory {
            case .decimalNumber, .letterNumber, .otherNumber: return true
            default: return false
            }
        }

        private func character(_ v: UInt32) {
            if title != nil, let s = Unicode.Scalar(v) { append(String(s)) }
            if Self.isAlone(v) {
                endWord()
                oneWord()
            } else if Self.isAlphanumeric(v) {
                letter(v)
            } else if Self.isCombining(v) {
                return
            } else if word, mark == nil, Self.marks.contains(v) || (v == 0x2C && lastIsDigit) {
                mark = v
            } else {
                endWord()
            }
        }

        /// ' ’ - ‐ ‑ _ . @
        private static let marks: Set<UInt32> = [0x27, 0x2019, 0x2D, 0x2010, 0x2011, 0x5F, 0x2E, 0x40]

        private func letter(_ v: UInt32) {
            let digit = v >= 0x30 && v <= 0x39
            if !(word && (mark != 0x2C || digit)) { oneWord() }
            (word, mark, lastIsDigit) = (true, nil, digit)
        }

        /// The ASCII letters from here on: most of any text.
        private func letters() {
            let bytes = bytes, start = idx
            var i = idx + 1
            while i < bytes.count, (bytes[i] | 0x20) &- 0x61 < 26 { i += 1 }
            letter(UInt32(bytes[start]))
            idx = i
            if title != nil {
                // (an accent is the first letter's)
                append(String(Unicode.Scalar(bytes[start])))
                append(string((start + 1)..<i))
            }
        }

        private func endWord() { word = false; mark = nil }

        private func each(_ change: (inout Counts) -> Void) {
            change(&total)
            if !sections.isEmpty { change(&sections[sections.count - 1].counts) }
        }

        private func oneWord() {
            each {
                switch part {
                case .text: if inTables > 0 { $0.tableWords += 1 } else { $0.bodyWords += 1 }
                case .heading: $0.headerWords += 1
                case .caption: $0.captionWords += 1
                case .footnote: $0.footnoteWords += 1
                }
            }
        }

        private func formula(displayed: Bool) {
            endWord()
            each { if displayed { $0.displayMath += 1 } else { $0.inlineMath += 1 } }
        }

        private func append(_ s: String) {
            title? += s
            if let a = accent, let first = s.unicodeScalars.first, first.properties.isAlphabetic { title? += a; accent = nil }
        }

        private func finishTitle(level: Int) {
            guard let read = title else { return }
            title = nil
            accent = nil
            let words = read.precomposedStringWithCanonicalMapping.split(whereSeparator: \.isWhitespace).joined(separator: " ")
            sections[sections.count - 1].level = level
            sections[sections.count - 1].title = words.isEmpty ? "(untitled)" : words
        }

        private func open(_ next: Part, skip: Int = 0, level: Int? = nil) {
            groups.append(Group(before: part, skip: skip, level: level))
            part = next
        }

        // MARK: passing over

        private func find(_ pattern: [UInt8], from: Int) -> Int? {
            guard pattern.count <= bytes.count, let first = pattern.first else { return nil }
            var i = from
            while i <= bytes.count - pattern.count {
                if bytes[i] == first, bytes[i..<(i + pattern.count)].elementsEqual(pattern) { return i }
                i += 1
            }
            return nil
        }

        private func toPast(_ pattern: [UInt8]) { idx = find(pattern, from: idx).map { $0 + pattern.count } ?? bytes.count }

        /// Past `pattern`, that no backslash is before.
        private func past(_ pattern: [UInt8]) {
            while idx < bytes.count {
                if bytes[idx] == pattern[0], idx + pattern.count <= bytes.count,
                   bytes[idx..<(idx + pattern.count)].elementsEqual(pattern) {
                    idx += pattern.count
                    return
                }
                idx += bytes[idx] == 0x5C ? 2 : 1
            }
            idx = min(idx, bytes.count)
        }

        private func skipLine() { while idx < bytes.count, bytes[idx] != 0x0A { idx += 1 } }
        private func skipBlanks() { while idx < bytes.count, bytes[idx] == 0x20 { idx += 1 } }

        /// Goes to `what` if only spaces are before it, and no empty line.
        private func next(is what: UInt8) -> Bool {
            var i = idx, lines = 0
            while i < bytes.count, isSpace(bytes[i]) { if bytes[i] == 0x0A { lines += 1 }; i += 1 }
            guard lines < 2, i < bytes.count, bytes[i] == what else { return false }
            idx = i
            return true
        }

        /// Past the option that `[` starts here.
        private func skipOption() {
            var depth = 0
            idx += 1
            while idx < bytes.count {
                switch bytes[idx] {
                case 0x5C: idx += 1
                case 0x7B: depth += 1
                case 0x7D: if depth == 0 { return }; depth -= 1
                case 0x5D where depth == 0: idx += 1; return
                default: break
                }
                idx += 1
            }
            idx = min(idx, bytes.count)
        }

        private func skipOptions() { while next(is: 0x5B) { skipOption() } }

        /// The group that `{` starts here: what is in it.
        private func group() -> Range<Int> {
            let start = idx + 1
            var depth = 0
            while idx < bytes.count {
                switch bytes[idx] {
                case 0x5C: idx += 1
                case 0x7B: depth += 1
                case 0x7D:
                    depth -= 1
                    if depth == 0 { idx += 1; return start..<(idx - 1) }
                default: break
                }
                idx += 1
            }
            idx = bytes.count
            return min(start, idx)..<idx
        }

        /// Past a group or a command's name, if one is next.
        private func skipArgument() {
            if next(is: 0x7B) { _ = group() } else if next(is: 0x5C) {
                idx += 1
                if readName().isEmpty { idx = min(idx + 1, bytes.count) }
            }
        }

        private func readName() -> String {
            let start = idx
            while idx < bytes.count, isLetter(bytes[idx]) || bytes[idx] == 0x40 { idx += 1 }
            return string(start..<idx)
        }

        private func string(_ range: Range<Int>) -> String { String(decoding: bytes[range], as: UTF8.self) }

        /// Past the `\fi` of the `\iffalse` before, or its `\else`.
        private func skipCondition() {
            var depth = 0
            while idx < bytes.count {
                if bytes[idx] == 0x25 { skipLine(); continue }
                guard bytes[idx] == 0x5C else { idx += 1; continue }
                idx += 1
                let name = readName()
                if name.isEmpty { idx = min(idx + 1, bytes.count); continue }
                if name == "fi" || name == "else" {
                    if depth == 0 { return }
                    if name == "fi" { depth -= 1 }
                } else if name.hasPrefix("if"), name != "iff", name != "ifthenelse" {
                    let at = idx
                    if !next(is: 0x7B) { depth += 1 } // (etoolbox's take arguments)
                    idx = at
                }
            }
        }

        /// Past a length: ` 3pt plus 1fil`.
        private func skipLength() {
            skipBlanks()
            while true {
                while idx < bytes.count, (bytes[idx] >= 0x30 && bytes[idx] <= 0x39) || [0x2D, 0x2B, 0x2E, 0x2C].contains(bytes[idx]) { idx += 1 }
                let unit = idx
                while idx < bytes.count, isLetter(bytes[idx]), idx - unit < 4 { idx += 1 }
                if idx < bytes.count, bytes[idx] == 0x5C { idx += 1; _ = readName() }
                let more = [" plus ", " minus ", " plus", " minus"].map { Array($0.utf8) }
                    .first { idx + $0.count <= bytes.count && bytes[idx..<(idx + $0.count)].elementsEqual($0) }
                guard let more else { return }
                idx += more.count
            }
        }

        // MARK: commands

        private func command() {
            let start = idx
            idx += 1
            let name = readName()
            if name.isEmpty { symbol(); return }
            if DocumentStatistics.inWord.contains(name) {
                if title != nil { accent = DocumentStatistics.accents[name] ?? accent }
                skipBlanks() // the space after a command's name is not one
                return
            }
            if let reads = DocumentStatistics.letters[name] {
                letter(0x61)
                if title != nil { append(reads) }
                if idx + 1 < bytes.count, bytes[idx] == 0x7B, bytes[idx + 1] == 0x7D { idx += 2 } else { skipBlanks() }
                return
            }
            endWord()
            if idx < bytes.count, bytes[idx] == 0x2A { idx += 1 }
            // (Beamer's `<2->`)
            if idx < bytes.count, bytes[idx] == 0x3C, let end = bytes[idx..<min(idx + 24, bytes.count)].firstIndex(of: 0x3E) { idx = end + 1 }
            if let level = DocumentOutline.sectionLevels[name] {
                let at = idx
                skipOptions()
                guard next(is: 0x7B) else { idx = at; return }
                finishTitle(level: level)
                sections.append(SectionBreakdown(documentPath: inside.last, level: level, title: "", counts: Counts(), offset: start))
                title = ""
                open(.heading, level: level)
                idx += 1
                return
            }
            switch name {
            case "begin": begin(); return
            case "end":
                guard next(is: 0x7B) else { return }
                let env = string(group())
                if env == "document" { over = true }
                if isTable(env) { inTables = max(0, inTables - 1) }
                return
            case "endinput": idx = bytes.count; return
            // (`\else`: what is left of a condition that held)
            case "iffalse", "else": skipCondition(); return
            case "verb", "Verb", "lstinline", "mintinline": verb(name); return
            case "ensuremath": formula(displayed: false); skipArgument(); return
            case "tikz":
                skipOptions()
                if next(is: 0x7B) { _ = group() } else { past([0x3B]) }
                return
            case "def", "gdef", "edef", "xdef":
                if let at = bytes[idx...].firstIndex(of: 0x7B) { idx = at; _ = group() }
                return
            case "let":
                skipArgument()
                if idx < bytes.count, bytes[idx] == 0x3D { idx += 1 }
                skipArgument()
                return
            case "hskip", "vskip", "kern", "hrule", "vrule": skipLength(); return
            case "input", "include", "subfile", "subfileinclude": another(); return
            case "import", "subimport": skipArgument(); skipArgument(); return
            case "cmidrule": if idx < bytes.count, bytes[idx] == 0x28 { past([0x29]) }
            default: break
            }
            if idx < bytes.count, bytes[idx] == 0x3D { idx += 1; skipLength(); return } // `\parindent=0pt`
            guard let how = DocumentStatistics.arguments[name]
                    ?? (name != "citetext" && name.lowercased().contains("cite") ? "x" : nil) else {
                // (what `\item[…]` has in brackets is printed)
                if name != "item", idx < bytes.count, bytes[idx] == 0x5B { skipOption() }
                return
            }
            for (n, kind) in how.enumerated() {
                skipOptions()
                let into: Part
                switch kind {
                case "x": skipArgument(); continue
                case "w":
                    let at = idx
                    skipArgument()
                    if idx > at { oneWord() }
                    continue
                case "h": into = .heading
                case "c": into = .caption
                case "f": into = .footnote
                default: into = part
                }
                if next(is: 0x7B) { open(into, skip: how.dropFirst(n + 1).filter { $0 == "x" }.count); idx += 1 }
                return
            }
            if name == "newtheorem" || name == "bibitem" { skipOptions() } // `\newtheorem{lemma}{Lemma}[section]`
        }

        /// `\` and one character that is no letter.
        private func symbol() {
            guard idx < bytes.count else { return }
            let b = bytes[idx]
            guard b < 0x80 else { return }
            idx += 1
            switch b {
            case 0x28: formula(displayed: false); toPast([0x5C, 0x29])
            case 0x5B: formula(displayed: true); toPast([0x5C, 0x5D])
            case 0x5C:
                endWord()
                if title != nil { append(" ") }
                if idx < bytes.count, bytes[idx] == 0x2A { idx += 1 }
                if idx < bytes.count, bytes[idx] == 0x5B { skipOption() } // `\\[2pt]`
            case 0x27, 0x60, 0x22, 0x5E, 0x7E, 0x3D, 0x2E: // accents
                if title != nil { accent = DocumentStatistics.accents[String(Unicode.Scalar(b))] }
            case 0x2D, 0x2F: break // `\-`, `\/`
            case 0x5F: character(0x5F)
            // `2\,300`, and `R\&D`
            case 0x2C where word && mark == nil && lastIsDigit: mark = 0x2C
            case 0x26 where word && mark == nil:
                mark = 0x26
                if title != nil { append("&") }
            default:
                endWord()
                if title != nil { append(b == 0x2C || b == 0x3B || b == 0x3A ? " " : String(Unicode.Scalar(b))) }
            }
        }

        private func isTable(_ env: String) -> Bool {
            DocumentStatistics.tables.contains(env.hasSuffix("*") ? String(env.dropLast()) : env)
        }

        private func begin() {
            guard next(is: 0x7B) else { return }
            let env = string(group())
            let plain = env.hasSuffix("*") ? String(env.dropLast()) : env
            let end = Array("\\end{\(env)}".utf8)
            if DocumentStatistics.verbatimEnvironments.contains(plain) || DocumentStatistics.passedOver.contains(env) { toPast(end); return }
            if DocumentStatistics.mathEnvironments.contains(plain) { formula(displayed: env != "math"); toPast(end); return }
            if env == "frame", idx < bytes.count, bytes[idx] == 0x3C { past([0x3E]) }
            if isTable(env) { inTables += 1 }
            skipOptions()
            for _ in 0..<(DocumentStatistics.settings[env] ?? 0) { skipArgument(); skipOptions() }
            if env == "frame", next(is: 0x7B) { open(.heading); idx += 1 }
        }

        /// `\verb|…|`, `\lstinline[…]{…}`, `\mintinline{python}|…|`.
        private func verb(_ name: String) {
            let at = idx
            if name != "verb" { skipBlanks(); if next(is: 0x5B) { skipOption() }; skipBlanks() }
            if name == "mintinline", next(is: 0x7B) { _ = group(); skipBlanks() }
            guard idx < bytes.count else { return }
            let open = bytes[idx]
            if open == 0x7B, name != "verb" { _ = group(); return }
            guard !isLetter(open), !(open >= 0x30 && open <= 0x39), !isSpace(open) else { idx = at; return }
            var end = idx + 1
            while end < bytes.count, bytes[end] != open, bytes[end] != 0x0A { end += 1 }
            idx = end < bytes.count && bytes[end] == open ? end + 1 : at
        }

        /// `\input` and its like: counts the file here, if it is known.
        private func another() {
            let name: String
            if next(is: 0x7B) { name = string(group()) } else {
                skipBlanks()
                let start = idx
                while idx < bytes.count, !isSpace(bytes[idx]), ![0x5C, 0x25, 0x7B, 0x7D].contains(bytes[idx]) { idx += 1 }
                name = string(start..<idx)
            }
            let argument = name.trimmingCharacters(in: CharacterSet(charactersIn: "\" \t\r\n"))
            guard inside.count < 16, let found = (try? ProjectIncludes.candidates(for: argument))?.first(where: { files[$0] != nil }),
                  !inside.contains(found), let text = files[found] else { return }
            // (drawings and bibliographies are no text)
            let kind = found.split(separator: ".").last.map { $0.lowercased() } ?? ""
            guard !["tikz", "pgf", "pdf_tex", "pdf_t", "eps_tex", "pstex_t", "bbl", "sty", "cls"].contains(kind) else {
                read.insert(found)
                return
            }
            run(found, text)
            endWord()
        }
    }
}

// MARK: - ShellModel integration (debounced, off-main-thread)

/// Owns the last computed `DocumentStatistics` for the project — the entry
/// document and every file it includes, open or not (#2797) — and
/// recomputes it in the background, coalescing bursts of edits with a
/// debounce: a keystroke calls `scheduleUpdate`, which cancels
/// any pending timer and starts a new one; only the timer that survives
/// `debounceInterval` (default 300 ms) actually scans, and it scans on
/// `DispatchQueue.global`, never the main thread the editor is typing on.
@MainActor
@Observable
final class WordCountModel {
    private(set) var total: DocumentStatistics.Counts?
    private(set) var sections: [DocumentStatistics.SectionBreakdown] = []
    /// How many files the last published count covers (the entry plus its includes).
    private(set) var documentCount: Int?
    /// Wall time of the last background scan, in milliseconds (perf evidence / manual QA only).
    private(set) var lastScanMs: Double?

    @ObservationIgnored private var debounce: DispatchWorkItem?
    @ObservationIgnored private var generation = 0

    /// Scheduling seam: production debounces via
    /// `DispatchQueue.main.asyncAfter` (the default below). Tests inject
    /// `{ _, item in item.perform() }` for deterministic, immediate
    /// execution with no real wall-clock delay. Takes the
    /// `DispatchWorkItem` itself — not a bare closure — so
    /// `debounce?.cancel()` still keeps a superseded scan from running.
    @ObservationIgnored var scheduleDebounce: (TimeInterval, DispatchWorkItem) -> Void = { delay, item in
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: item)
    }

    /// Background-execution seam: production scans on a real background queue
    /// (the default below). `DocumentStatistics.analyze` on real documents is
    /// slow enough that running it on the main thread in production would be
    /// a typing-latency regression, so the default must stay off-main. Tests
    /// inject `{ work in work() }` to run the scan inline, which — paired
    /// with a synchronous `scheduleDebounce` above and an `await`-based drain
    /// of the `Task { @MainActor }` publish in `recompute` — makes the whole
    /// schedule→scan→publish pipeline deterministic with no wall-clock wait.
    @ObservationIgnored var recomputeExecutor: (@Sendable @escaping () -> Void) -> Void = { work in
        DispatchQueue.global(qos: .userInitiated).async(execute: work)
    }

    static let debounceInterval: TimeInterval = {
        if let s = ProcessInfo.processInfo.environment["FLASHTEX_WORDCOUNT_DEBOUNCE_MS"], let ms = Double(s) { return max(0, ms) / 1000 }
        return 0.3
    }()

    // MARK: the selection's count

    /// Selections up to this many UTF-16 units are counted where the status
    /// item is drawn (under 1 ms in a debug build); longer ones in the
    /// background. Select All in a 3 MB book was 270 ms of main thread on
    /// every body evaluation, and Shift-arrow paid it again per key.
    static let inlineSelectionUTF16 = 16_384

    /// A background count and exactly what it counted.
    struct SelectionCount: Equatable {
        var path: String
        var range: NSRange
        var revision: Int
        var words: Int
    }

    /// The last background selection count (see `selectionWords`).
    private(set) var selection: SelectionCount?
    @ObservationIgnored private var selectionDebounce: DispatchWorkItem?
    @ObservationIgnored private var selectionGeneration = 0
    /// Selections counted on the calling (main) thread by `selectionWords` (tests).
    @ObservationIgnored private(set) var selectionCountsInline = 0

    /// The word count of `range` of `text` for the status item: counted now
    /// when it is short, else the background count for exactly this
    /// selection of this revision (nil until `scheduleSelectionCount` lands it).
    func selectionWords(text: String, path: String, range: NSRange, revision: Int) -> Int? {
        guard range.length > 0 else { return nil }
        if range.length <= Self.inlineSelectionUTF16 {
            selectionCountsInline += 1
            return DocumentStatistics.wordCount(inSelection: text, utf16Range: range)
        }
        guard let s = selection, s.path == path, s.revision == revision, NSEqualRanges(s.range, range) else { return nil }
        return s.words
    }

    /// The selection changed: a long one is counted off the main thread after
    /// `debounceInterval`, replacing any count not yet started; a stale
    /// result (a newer selection was scheduled meanwhile) is dropped.
    func scheduleSelectionCount(text: String, path: String, range: NSRange, revision: Int) {
        selectionDebounce?.cancel()
        selectionDebounce = nil
        selectionGeneration += 1
        guard range.length > Self.inlineSelectionUTF16 else { return }
        if let s = selection, s.path == path, s.revision == revision, NSEqualRanges(s.range, range) { return }
        let gen = selectionGeneration
        let item = DispatchWorkItem { [weak self] in
            self?.recomputeExecutor { [weak self] in
                let words = DocumentStatistics.wordCount(inSelection: text, utf16Range: range)
                Task { @MainActor [weak self] in
                    defer { self?.onRecomputeSettled?() }
                    guard let self, gen == self.selectionGeneration else { return }
                    self.selection = SelectionCount(path: path, range: range, revision: revision, words: words)
                }
            }
        }
        selectionDebounce = item
        if Self.debounceInterval == 0 { item.perform() } else { scheduleDebounce(Self.debounceInterval, item) }
    }

    /// Schedules a rescan of `documents` after `debounceInterval`, replacing any not-yet-run scan.
    func scheduleUpdate(documents: [RuntimeV1.Document]) {
        schedule {
            let snapshot = documents.map { (path: $0.path, text: $0.text) }
            return { snapshot }
        }
    }

    /// Schedules a rescan of the project `inputs` describes when the debounce
    /// fires (nil: nothing to scan): the entry and its whole include closure
    /// (`ProjectDocuments.closureTexts`), so the count is the compiled
    /// document's and does not depend on which tabs are open. The closure is
    /// found and unopened files are read in the background scan.
    func scheduleUpdate(project inputs: @escaping @MainActor () -> ProjectDocuments.DiscoveryInputs?) {
        schedule(isProject: true) {
            guard let project = inputs() else { return nil }
            return { ProjectDocuments.closureTexts(project) }
        }
    }

    /// Replaces any not-yet-run scan with one of what `source` gives when the
    /// debounce fires. The texts are read then, not now: a scheduled scan
    /// held each text it was given until it ran or was replaced, and the
    /// dispatch queue keeps a cancelled item until its deadline, so while
    /// typing every scheduled text stayed alive for 300 ms. The editor reuses
    /// a text a few keys old as the next one's buffer
    /// (`EditorTextShadow.Spares`) only if nothing else holds it: each held
    /// text cost a copy of the whole buffer on a later key.
    private func schedule(isProject: Bool = false, _ source: @escaping @MainActor () -> (@Sendable () -> [(path: String, text: String)])?) {
        debounce?.cancel()
        generation += 1
        let gen = generation
        let item = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let load = source() else { return }
                self?.recompute(loading: load, isProject: isProject, generation: gen)
            }
        }
        debounce = item
        if Self.debounceInterval == 0 {
            item.perform()
        } else {
            scheduleDebounce(Self.debounceInterval, item)
        }
    }

    /// Fires on the main actor after every `recompute` cycle reaches its
    /// publish decision — whether it actually published or was superseded.
    /// Production leaves this `nil` (no cost, no behavior change). Tests use
    /// it to wait on the real publication itself instead of assuming
    /// unstructured `Task { @MainActor }` jobs run in enqueue order, which
    /// is not a documented Swift concurrency guarantee.
    @ObservationIgnored var onRecomputeSettled: (() -> Void)?

    /// `internal`, not `private`: `@testable import` lets tests call this
    /// directly with a stale `gen` to exercise the guard below without
    /// going through `DispatchWorkItem`, whose `cancel()`/`perform()` would
    /// otherwise make a superseded call a no-op before it ever gets here.
    func recompute(_ documents: [(path: String, text: String)], generation gen: Int) {
        recompute(loading: { documents }, generation: gen)
    }

    func recompute(loading load: @escaping @Sendable () -> [(path: String, text: String)], isProject: Bool = false, generation gen: Int) {
        recomputeExecutor { [weak self] in
            let start = DispatchTime.now()
            let result = DocumentStatistics.analyze(documents: load(), isProject: isProject)
            let ms = Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1_000_000
            Task { @MainActor [weak self] in
                defer { self?.onRecomputeSettled?() }
                guard let self, gen == self.generation else { return } // superseded by a later edit
                self.total = result.total
                self.sections = result.sections
                if self.documentCount != result.documentCount { self.documentCount = result.documentCount }
                self.lastScanMs = ms
            }
        }
    }
}
