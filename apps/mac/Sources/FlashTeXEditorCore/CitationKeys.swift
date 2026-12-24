import Foundation

/// Citation keys across a project, for Rename Symbol on a citation and Go to
/// Definition on a `\cite` key: every key used by a natbib/biblatex cite
/// command (optional arguments, several keys, multicite `\cites`), every
/// `\bibitem` key, every `.bib` entry key and the keys named by the entry
/// fields that point at other entries (`crossref`, `xref`, `xdata`,
/// `related`, `entryset`).
///
/// LaTeX sources are read with `LaTeXScan`'s rules: a key inside a `%`
/// comment, `\verb` or a verbatim environment is not a use and is never
/// renamed (as Rename Symbol treats `\label`/`\ref`). In a `.bib` file `%`
/// is not a comment (BibTeX has none inside an entry); `@comment`,
/// `@preamble` and `@string` are skipped whole. All offsets are UTF-16.
public enum CitationKeys {
    public enum Role: String, Equatable, Sendable {
        /// A key in a cite command's key list.
        case cite
        /// `\bibitem[label]{key}` in a `thebibliography` (defines the key).
        case bibitem
        /// The key of a `.bib` entry (defines the key).
        case entry
        /// A `crossref`/`xref`/`xdata`/`related`/`entryset` value naming another entry.
        case entryReference
    }

    public struct Occurrence: Equatable, Sendable {
        public var key: String
        public var location: Int
        public var length: Int
        public var role: Role

        public init(key: String, location: Int, length: Int, role: Role) {
            self.key = key
            self.location = location
            self.length = length
            self.role = role
        }

        public var range: NSRange { NSRange(location: location, length: length) }
        public var isDefinition: Bool { role == .bibitem || role == .entry }
    }

    // MARK: commands

    /// Cite commands whose argument list is `[opt][opt]{keys}` (a trailing
    /// `*` is allowed on any of them): LaTeX, natbib, biblatex, apacite.
    public static let citeCommands: Set<String> = [
        "cite", "nocite", "citep", "citet", "citealt", "citealp", "citeauthor", "citefullauthor", "citeyear", "citeyearpar",
        "citenum", "citetalias", "citepalias", "defcitealias", "Citet", "Citep", "Citealt", "Citealp", "Citeauthor",
        "Cite", "parencite", "Parencite", "footcite", "Footcite", "footcitetext", "textcite", "Textcite", "smartcite",
        "Smartcite", "autocite", "Autocite", "supercite", "citetitle", "Citetitle", "citedate", "citeurl", "citename",
        "citelist", "citefield", "fullcite", "footfullcite", "notecite", "Notecite", "pnotecite", "Pnotecite", "fnotecite",
        "citeA", "citeNP", "citeyearNP", "citeauthorNP", "bibentry",
    ]

    /// biblatex multicite commands: `(pre)(post)` then repeated `[pre][post]{keys}`.
    public static let multiciteCommands: Set<String> = [
        "cites", "Cites", "parencites", "Parencites", "footcites", "footcitetexts", "textcites", "Textcites", "smartcites",
        "Smartcites", "autocites", "Autocites", "supercites",
    ]

    /// Entry fields whose value names other entries (comma-separated).
    public static let referenceFields: Set<String> = ["crossref", "xref", "xdata", "related", "entryset"]

    public static func isBibFile(_ path: String) -> Bool { (path as NSString).pathExtension.lowercased() == "bib" }

    // MARK: occurrences

    /// Every occurrence in `text`, read as BibTeX for a `.bib` path and as
    /// LaTeX otherwise, in text order.
    public static func occurrences(in text: String, path: String) -> [Occurrence] {
        let ns = NSString(string: text)
        return isBibFile(path) ? bibOccurrences(in: ns) : latexOccurrences(in: ns)
    }

    /// The occurrence whose key holds `utf16` (the caret may also sit just
    /// after the key's last character).
    public static func occurrence(at utf16: Int, in text: String, path: String) -> Occurrence? {
        occurrences(in: text, path: path).first { utf16 >= $0.location && utf16 <= $0.location + $0.length }
    }

    /// Cite-command keys and `\bibitem` keys outside comments and verbatim.
    public static func latexOccurrences(in text: NSString) -> [Occurrence] {
        var out: [Occurrence] = []
        let n = text.length
        for use in LaTeXScan.uses(in: text) {
            let isStarred = use.name.hasSuffix("*")
            let name = isStarred ? String(use.name.dropLast()) : use.name
            let isMulti = multiciteCommands.contains(name)
            guard isMulti || citeCommands.contains(name) || name == "bibitem" else { continue }
            var p = use.range.location + 1 + (use.name as NSString).length
            if isMulti {
                var parens = 0
                while parens < 2, let q = skipSpace(text, p), q < n, text.character(at: q) == 0x28, // `(`
                      let close = closing(text, from: q, open: 0x28, close: 0x29) {
                    p = close + 1
                    parens += 1
                }
                // One or more `[..][..]{keys}` groups.
                while true {
                    guard let after = skipOptionals(text, p, max: 2), let q = skipSpace(text, after), q < n,
                          text.character(at: q) == 0x7B, let close = closing(text, from: q, open: 0x7B, close: 0x7D) else { break }
                    out += keys(in: text, from: q + 1, to: close, role: .cite)
                    p = close + 1
                }
                continue
            }
            guard let after = skipOptionals(text, p, max: name == "bibitem" ? 1 : 2), let q = skipSpace(text, after), q < n,
                  text.character(at: q) == 0x7B, let close = closing(text, from: q, open: 0x7B, close: 0x7D) else { continue }
            let found = keys(in: text, from: q + 1, to: close, role: name == "bibitem" ? .bibitem : .cite)
            out += name == "bibitem" ? Array(found.prefix(1)) : found
        }
        return out
    }

    /// Spaces, tabs and at most one line break (TeX's own skip after a
    /// command name; a blank line ends the command).
    static func skipSpace(_ text: NSString, _ from: Int) -> Int? {
        var i = from
        var breaks = 0
        while i < text.length {
            let c = text.character(at: i)
            if c == 0x20 || c == 0x09 { i += 1; continue }
            if c == 0x0A || c == 0x0D {
                if c == 0x0D, i + 1 < text.length, text.character(at: i + 1) == 0x0A { i += 1 }
                breaks += 1
                if breaks > 1 { return nil }
                i += 1
                continue
            }
            break
        }
        return i
    }

    /// Past up to `max` `[…]` optional arguments (braces inside honoured).
    static func skipOptionals(_ text: NSString, _ from: Int, max: Int) -> Int? {
        var p = from
        var count = 0
        while count < max {
            guard let q = skipSpace(text, p), q < text.length, text.character(at: q) == 0x5B else { break } // `[`
            guard let close = closing(text, from: q, open: 0x5B, close: 0x5D) else { return nil }
            p = close + 1
            count += 1
        }
        return p
    }

    /// The offset of the delimiter closing the one at `from`, counting
    /// braces (a `]` inside `{…}` does not close `[`), skipping escaped
    /// characters and `%` comments. Nil when unclosed or a blank line comes first.
    static func closing(_ text: NSString, from: Int, open: unichar, close: unichar) -> Int? {
        var i = from + 1
        var braces = 0
        var depth = 1
        var previousNewline = false
        while i < text.length {
            let c = text.character(at: i)
            if c == 0x5C { i += 2; previousNewline = false; continue } // `\x`
            if c == 0x25 { // `%` to the line end
                while i < text.length, text.character(at: i) != 0x0A, text.character(at: i) != 0x0D { i += 1 }
                continue
            }
            if c == 0x0A || c == 0x0D {
                if c == 0x0D, i + 1 < text.length, text.character(at: i + 1) == 0x0A { i += 1 }
                if previousNewline { return nil }
                previousNewline = true
                i += 1
                continue
            }
            if c != 0x20, c != 0x09 { previousNewline = false }
            if open != 0x7B {
                if c == 0x7B { braces += 1 } else if c == 0x7D { braces = Swift.max(0, braces - 1) }
                if braces == 0 {
                    if c == open { depth += 1 } else if c == close { depth -= 1; if depth == 0 { return i } }
                }
            } else {
                if c == 0x7B { depth += 1 } else if c == 0x7D { depth -= 1; if depth == 0 { return i } }
            }
            i += 1
        }
        return nil
    }

    /// The comma-separated keys between `from` and `to` (exclusive): each
    /// part trimmed of spaces, line breaks and `%` comments. A part that is
    /// not one plain token — empty, `*` (`\nocite{*}`), holding a space, a
    /// brace or a backslash — names no key.
    static func keys(in text: NSString, from: Int, to: Int, role: Role) -> [Occurrence] {
        var out: [Occurrence] = []
        var i = from
        var tokenStart = -1
        var tokenEnd = -1
        var tokens = 0
        var plain = true
        func finishPart() {
            if tokens == 1, plain, tokenEnd > tokenStart {
                let key = text.substring(with: NSRange(location: tokenStart, length: tokenEnd - tokenStart))
                if key != "*" { out.append(Occurrence(key: key, location: tokenStart, length: tokenEnd - tokenStart, role: role)) }
            }
            tokenStart = -1
            tokenEnd = -1
            tokens = 0
            plain = true
        }
        var inToken = false
        while i < to {
            let c = text.character(at: i)
            if c == 0x2C { inToken = false; finishPart(); i += 1; continue } // `,`
            if c == 0x25 { // `%` comment to the line end
                inToken = false
                while i < to, text.character(at: i) != 0x0A, text.character(at: i) != 0x0D { i += 1 }
                continue
            }
            if c == 0x20 || c == 0x09 || c == 0x0A || c == 0x0D { inToken = false; i += 1; continue }
            if c == 0x7B || c == 0x7D || c == 0x5C { plain = false }
            if !inToken {
                inToken = true
                tokens += 1
                tokenStart = i
            }
            tokenEnd = i + 1
            i += 1
        }
        finishPart()
        return out
    }

    // MARK: .bib

    /// Entry keys and the keys named by reference fields, in text order.
    public static func bibOccurrences(in text: NSString) -> [Occurrence] {
        var out: [Occurrence] = []
        let n = text.length
        var i = 0
        while i < n {
            guard text.character(at: i) == 0x40 else { i += 1; continue } // `@`
            var j = i + 1
            while j < n, isLetter(text.character(at: j)) { j += 1 }
            let type = text.substring(with: NSRange(location: i + 1, length: j - i - 1)).lowercased()
            while j < n, isSpace(text.character(at: j)) { j += 1 }
            guard !type.isEmpty, j < n else { i += 1; continue }
            let opener = text.character(at: j)
            guard opener == 0x7B || opener == 0x28 else { i += 1; continue } // `{` or `(`
            let closer: unichar = opener == 0x7B ? 0x7D : 0x29
            guard let end = bibClosing(text, from: j, open: opener, close: closer) else { i += 1; continue }
            if type == "comment" || type == "preamble" || type == "string" { i = end + 1; continue }
            var k = j + 1
            while k < end, isSpace(text.character(at: k)) { k += 1 }
            let keyStart = k
            while k < end {
                let c = text.character(at: k)
                if c == 0x2C || isSpace(c) { break }
                k += 1
            }
            if k > keyStart {
                out.append(Occurrence(key: text.substring(with: NSRange(location: keyStart, length: k - keyStart)),
                                      location: keyStart, length: k - keyStart, role: .entry))
            }
            while k < end, text.character(at: k) != 0x2C { k += 1 }
            out += referenceOccurrences(in: text, from: k + 1, to: end)
            i = end + 1
        }
        return out
    }

    /// The closing `}` / `)` of an entry: braces nest; a `)` entry ends at
    /// the first `)` outside braces.
    static func bibClosing(_ text: NSString, from: Int, open: unichar, close: unichar) -> Int? {
        var i = from + 1
        var braces = 0
        while i < text.length {
            let c = text.character(at: i)
            if c == 0x7B { braces += 1 }
            else if c == 0x7D {
                if open == 0x7B, braces == 0 { return i }
                braces -= 1
                if braces < 0 { return nil }
            } else if c == close, open != 0x7B, braces == 0 { return i }
            i += 1
        }
        return nil
    }

    /// `name = value` fields between `from` and `to`; the keys of the
    /// reference fields whose value is one braced or quoted part.
    static func referenceOccurrences(in text: NSString, from: Int, to: Int) -> [Occurrence] {
        var out: [Occurrence] = []
        var i = from
        while i < to {
            while i < to, isSpace(text.character(at: i)) || text.character(at: i) == 0x2C { i += 1 }
            let nameStart = i
            while i < to, isFieldNameCharacter(text.character(at: i)) { i += 1 }
            let name = text.substring(with: NSRange(location: nameStart, length: i - nameStart)).lowercased()
            while i < to, isSpace(text.character(at: i)) { i += 1 }
            guard !name.isEmpty, i < to, text.character(at: i) == 0x3D else { // `=`
                // Not a field: resynchronise at the next comma outside braces.
                i = nextComma(text, from: max(i, nameStart + 1), to: to)
                continue
            }
            i += 1
            var parts: [NSRange] = [] // inner ranges of braced/quoted parts
            var bare = false
            while i < to {
                while i < to, isSpace(text.character(at: i)) { i += 1 }
                guard i < to else { break }
                let c = text.character(at: i)
                if c == 0x7B, let close = innerClose(text, from: i, to: to, quote: false) {
                    parts.append(NSRange(location: i + 1, length: close - i - 1))
                    i = close + 1
                } else if c == 0x22, let close = innerClose(text, from: i, to: to, quote: true) { // `"`
                    parts.append(NSRange(location: i + 1, length: close - i - 1))
                    i = close + 1
                } else {
                    bare = true
                    while i < to, text.character(at: i) != 0x2C, text.character(at: i) != 0x23, !isSpace(text.character(at: i)) { i += 1 }
                }
                while i < to, isSpace(text.character(at: i)) { i += 1 }
                if i < to, text.character(at: i) == 0x23 { i += 1; continue } // `#` concatenation
                break
            }
            if referenceFields.contains(name), !bare, parts.count == 1, let part = parts.first {
                out += keys(in: text, from: part.location, to: NSMaxRange(part), role: .entryReference)
            }
            i = nextComma(text, from: i, to: to)
        }
        return out
    }

    /// The offset of the `}` or `"` closing the part opened at `from`.
    static func innerClose(_ text: NSString, from: Int, to: Int, quote: Bool) -> Int? {
        var i = from + 1
        var depth = 0
        while i < to {
            let c = text.character(at: i)
            if c == 0x7B { depth += 1 }
            else if c == 0x7D {
                if !quote, depth == 0 { return i }
                depth -= 1
            } else if quote, c == 0x22, depth == 0 { return i }
            i += 1
        }
        return nil
    }

    static func nextComma(_ text: NSString, from: Int, to: Int) -> Int {
        var i = from
        var depth = 0
        while i < to {
            let c = text.character(at: i)
            if c == 0x7B { depth += 1 } else if c == 0x7D { depth -= 1 } else if c == 0x2C, depth <= 0 { return i }
            i += 1
        }
        return to
    }

    static func isLetter(_ c: unichar) -> Bool { (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A) }
    static func isSpace(_ c: unichar) -> Bool { c == 0x20 || c == 0x09 || c == 0x0A || c == 0x0D }
    static func isFieldNameCharacter(_ c: unichar) -> Bool {
        isLetter(c) || (c >= 0x30 && c <= 0x39) || c == 0x5F || c == 0x2D || c == 0x2E || c == 0x3A // `_ - . :`
    }

    // MARK: rename

    /// Why `key` cannot be a BibTeX citation key: empty, or holding
    /// whitespace, a control character, or one of `" # % ' ( ) , = { } \`
    /// (BibTeX's and biber's key rules, plus `%`, which would comment out
    /// the rest of a `\cite`).
    public static func keyProblem(_ key: String) -> String? {
        if key.isEmpty { return "the new key is empty" }
        for scalar in key.unicodeScalars {
            if scalar.properties.isWhitespace || scalar.properties.generalCategory == .control {
                return "the new key contains whitespace or a control character"
            }
            if "\"#%'(),={}\\".unicodeScalars.contains(scalar) {
                return "the new key contains “\(Character(scalar))”, which BibTeX does not allow in a key"
            }
        }
        return nil
    }

    public struct RenamePlan: Equatable, Sendable {
        public var oldKey: String
        public var newKey: String
        public var files: [ProjectSearch.FileEdits]
        /// Entries and `\bibitem`s renamed.
        public var definitions: Int
        /// Every occurrence renamed.
        public var count: Int
        /// Places that spell the old key but are left alone, as "path:line":
        /// comments, verbatim, prose, and commands not known to cite (a
        /// `\newcommand` of the project's own, say), which the writer must check.
        public var leftAlone: [String]

        /// The sentence naming `leftAlone`, or nil when there is none.
        public var leftAloneNote: String? {
            guard !leftAlone.isEmpty else { return nil }
            let n = leftAlone.count
            let shown = leftAlone.prefix(5).joined(separator: ", ") + (n > 5 ? " and \(n - 5) more" : "")
            return "“\(oldKey)” also appears where it is not a known citation and is not changed: \(shown)."
        }

        public var summary: String {
            let f = files.count
            return "\(count) occurrence\(count == 1 ? "" : "s") in \(f) file\(f == 1 ? "" : "s")"
                + (definitions == 0 ? " (no .bib entry or \\bibitem for \(oldKey) was found: only its uses change)" : "")
        }
    }

    public enum RenameProblem: Error, Equatable, Sendable {
        case invalidKey(String)
        case unchanged
        /// The new key is already in use (case-insensitively, as BibTeX
        /// compares keys), with the first file naming it.
        case exists(key: String, path: String)
        case notFound(String)

        public var message: String {
            switch self {
            case .invalidKey(let why): return why
            case .unchanged: return "the new key is the old key"
            case .exists(let key, let path): return "“\(key)” is already a citation key (in \(path))"
            case .notFound(let key): return "no use or entry of “\(key)” was found in the project"
            }
        }
    }

    /// Renames every occurrence of `oldKey` (exactly; keys that differ only
    /// in case are other spellings BibTeX would warn about and are left
    /// alone) across `sources`. Refuses an invalid new key and one any
    /// source already uses or defines, compared case-insensitively.
    public static func plan(renaming oldKey: String, to newKey: String, in sources: [ProjectSearch.Source]) -> Swift.Result<RenamePlan, RenameProblem> {
        if let why = keyProblem(newKey) { return .failure(.invalidKey(why)) }
        if newKey == oldKey { return .failure(.unchanged) }
        let folded = newKey.lowercased()
        var files: [ProjectSearch.FileEdits] = []
        var definitions = 0
        var count = 0
        var leftAlone: [String] = []
        for source in sources {
            let found = occurrences(in: source.text, path: source.path)
            if let clash = found.first(where: { $0.key != oldKey && $0.key.lowercased() == folded }) {
                return .failure(.exists(key: clash.key, path: source.path))
            }
            let mine = found.filter { $0.key == oldKey }
            leftAlone += otherMentions(of: oldKey, in: source, besides: mine)
            guard !mine.isEmpty else { continue }
            let edits = mine.map { ProjectSearch.Edit(location: $0.location, length: $0.length, text: newKey) }
            guard let planned = ProjectSearch.FileEdits.make(path: source.path, text: source.text, edits: edits) else { continue }
            files.append(planned)
            definitions += mine.filter(\.isDefinition).count
            count += mine.count
        }
        guard count > 0 else { return .failure(.notFound(oldKey)) }
        return .success(RenamePlan(oldKey: oldKey, newKey: newKey, files: files, definitions: definitions, count: count, leftAlone: leftAlone))
    }

    /// Where `key` stands as a whole key in `source` outside `renamed`, as "path:line".
    static func otherMentions(of key: String, in source: ProjectSearch.Source, besides renamed: [Occurrence]) -> [String] {
        let ns = NSString(string: source.text)
        let length = (key as NSString).length
        let known = Set(renamed.map(\.location))
        var out: [String] = []
        var starts: [Int]?
        var from = 0
        while from < ns.length {
            let r = ns.range(of: key, options: [.literal], range: NSRange(location: from, length: ns.length - from))
            guard r.location != NSNotFound, length > 0 else { break }
            from = NSMaxRange(r)
            if known.contains(r.location) { continue }
            if r.location > 0, continuesKey(ns, at: r.location - 1, towards: -1) { continue }
            if from < ns.length, continuesKey(ns, at: from, towards: 1) { continue }
            let lines = starts ?? ProjectSearch.lineStarts(of: source.text)
            starts = lines
            out.append("\(source.path):\(ProjectSearch.lineIndex(of: r.location, in: lines) + 1)")
        }
        return out
    }

    /// Whether the character at `i`, beside a spelling of a key, makes it part
    /// of a longer key: a letter, a digit or `_`, or one of `- : . / + &`
    /// with a letter or digit beyond it ("knuth-b", but not "knuth.").
    private static func continuesKey(_ text: NSString, at i: Int, towards step: Int) -> Bool {
        func isWord(_ c: unichar) -> Bool {
            guard let scalar = Unicode.Scalar(c) else { return true } // half a pair: part of a word, as far as this check goes
            return CharacterSet.alphanumerics.contains(scalar) || c == 0x5F
        }
        let c = text.character(at: i)
        if isWord(c) { return true }
        guard "-:./+&".utf16.contains(c) else { return false }
        let beyond = i + step
        return beyond >= 0 && beyond < text.length && isWord(text.character(at: beyond))
    }
}
