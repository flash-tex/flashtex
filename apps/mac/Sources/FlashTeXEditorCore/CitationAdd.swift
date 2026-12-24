import Foundation

/// Editor › Add Citation…, the project side: which `.bib` the entry goes
/// to, the key it gets (readable, in the project's own style when that is
/// clear, unique case-insensitively), whether the project already has the
/// work (same DOI or arXiv id: cite that key instead), the append to the
/// `.bib` (its line-ending and blank-line style kept, nothing else
/// touched) and the `\cite{key}` at the caret. Every edit is a
/// `ProjectSearch.FileEdits` the app applies with `applyProjectEdits`, so
/// open documents get an undoable edit and closed files are rewritten only
/// if unchanged since they were read. Offsets are UTF-16.
public enum CitationAdd {
    // MARK: what the project holds

    /// One entry of a `.bib` in the project: its key, path and the fields
    /// that identify a work.
    public struct Existing: Equatable, Sendable {
        public var key: String
        public var path: String
        public var doi: String?
        public var arxivID: String?

        public init(key: String, path: String, doi: String? = nil, arxivID: String? = nil) {
            self.key = key
            self.path = path
            self.doi = doi
            self.arxivID = arxivID
        }
    }

    /// Every entry of the `.bib` sources, read leniently (an entry that does
    /// not parse is skipped; `@string` values are not followed).
    public static func existingEntries(in sources: [ProjectSearch.Source]) -> [Existing] {
        var out: [Existing] = []
        for source in sources where CitationKeys.isBibFile(source.path) {
            let s = Array(source.text.unicodeScalars)
            var i = 0
            while i < s.count {
                guard s[i] == "@" else { i += 1; continue }
                var j = i
                guard let raw = try? CitationLookup.parseEntry(s, &j) else { i += 1; continue }
                i = j
                var fields: [String: String] = [:]
                for f in raw.fields where fields[f.name] == nil && f.parts.count == 1 {
                    switch f.parts[0] {
                    case .braced(let v), .quoted(let v), .number(let v): fields[f.name] = v.trimmingCharacters(in: .whitespacesAndNewlines)
                    case .macro: break
                    }
                }
                guard !raw.key.isEmpty else { continue }
                out.append(Existing(key: raw.key, path: source.path, doi: fields["doi"].flatMap(normalizedDOI),
                                    arxivID: arxivID(fields: fields)))
            }
        }
        return out
    }

    /// A DOI as compared: lower-cased, without a `doi:` or doi.org prefix.
    public static func normalizedDOI(_ value: String) -> String? {
        var d = value.trimmingCharacters(in: .whitespacesAndNewlines)
        if let decoded = d.removingPercentEncoding { d = decoded }
        for prefix in ["https://doi.org/", "http://doi.org/", "https://dx.doi.org/", "http://dx.doi.org/", "doi:", "doi.org/"]
            where d.lowercased().hasPrefix(prefix) {
            d = String(d.dropFirst(prefix.count))
        }
        d = d.replacingOccurrences(of: "\\_", with: "_")
        guard d.hasPrefix("10.") else { return nil }
        return d.lowercased()
    }

    /// The arXiv id a stored entry names: `eprint` (`2101.00001v2`,
    /// `arXiv:…`), an arXiv DOI, or an arxiv.org link.
    static func arxivID(fields: [String: String]) -> String? {
        if let e = fields["eprint"] {
            let bare = e.lowercased().hasPrefix("arxiv:") ? String(e.dropFirst(6)) : e
            if let id = CitationLookup.arxiv(bare) { return id.lowercased() }
        }
        if let d = fields["doi"].flatMap(normalizedDOI), d.hasPrefix("10.48550/arxiv."),
           let id = CitationLookup.arxiv(String(d.dropFirst("10.48550/arxiv.".count))) {
            return id.lowercased()
        }
        for name in ["url", "howpublished", "note"] {
            guard let u = fields[name], let r = u.range(of: "arxiv.org/(abs|pdf)/", options: [.regularExpression, .caseInsensitive]) else { continue }
            var rest = String(u[r.upperBound...])
            if let end = rest.firstIndex(where: { $0 == "}" || $0 == " " || $0 == "?" || $0 == "#" }) { rest = String(rest[..<end]) }
            if rest.lowercased().hasSuffix(".pdf") { rest = String(rest.dropLast(4)) }
            if let id = CitationLookup.arxiv(rest) { return id.lowercased() }
        }
        return nil
    }

    /// The entry of `existing` that is the same work as `identifier`.
    public static func duplicate(of identifier: CitationLookup.Identifier, in existing: [Existing]) -> Existing? {
        switch identifier {
        case .doi(let d):
            let n = normalizedDOI(d)
            return existing.first { $0.doi != nil && $0.doi == n }
        case .arxiv(let id):
            return existing.first { $0.arxivID == id.lowercased() }
        }
    }

    /// The entry of `existing` that is the same work as `entry` (its DOI or arXiv id).
    public static func duplicate(of entry: CitationLookup.Entry, in existing: [Existing]) -> Existing? {
        if let d = entry.doi, let hit = duplicate(of: .doi(d), in: existing) { return hit }
        if let a = entry.arxivID, let hit = duplicate(of: .arxiv(a), in: existing) { return hit }
        return nil
    }

    // MARK: which .bib

    /// Where the entry can go: the `.bib` files the documents name
    /// (`\bibliography{refs}`, `\addbibresource{refs.bib}`) that exist,
    /// then the other `.bib` files of the project; a named one that does not
    /// exist yet is offered for creation, as is `refs.bib` when there is no
    /// `.bib` at all.
    public struct Targets: Equatable, Sendable {
        /// Existing `.bib` files, the declared ones first.
        public var files: [String]
        /// Which of `files` a document names.
        public var declared: [String]
        /// A file to create when `files` is empty.
        public var toCreate: String?
        /// Whether a document already names `toCreate` (else the document
        /// needs a `\bibliography` or `\addbibresource` line).
        public var toCreateIsDeclared: Bool

        public init(files: [String], declared: [String], toCreate: String?, toCreateIsDeclared: Bool) {
            self.files = files
            self.declared = declared
            self.toCreate = toCreate
            self.toCreateIsDeclared = toCreateIsDeclared
        }

        /// The file chosen by default.
        public var preferred: String? { files.first }
    }

    public static func targets(in sources: [ProjectSearch.Source]) -> Targets {
        var declared: [String] = []
        for source in sources where !CitationKeys.isBibFile(source.path) {
            for path in declaredBibliographies(in: source.text) where !declared.contains(path) { declared.append(path) }
        }
        let bibs = sources.map(\.path).filter(CitationKeys.isBibFile)
        let fold = { (p: String) in p.precomposedStringWithCanonicalMapping.lowercased() }
        let existingDeclared = declared.compactMap { d in bibs.first { fold($0) == fold(d) } }
        let others = bibs.filter { b in !existingDeclared.contains(b) }.sorted()
        let files = existingDeclared + others
        if !files.isEmpty { return Targets(files: files, declared: existingDeclared, toCreate: nil, toCreateIsDeclared: false) }
        if let first = declared.first(where: isCreatable) {
            return Targets(files: [], declared: [], toCreate: first, toCreateIsDeclared: true)
        }
        return Targets(files: [], declared: [], toCreate: "refs.bib", toCreateIsDeclared: false)
    }

    /// A project-relative path a new file may be created at: no absolute
    /// path, no `..`, no hidden component.
    static func isCreatable(_ path: String) -> Bool {
        !path.hasPrefix("/") && !path.hasPrefix("~") && !path.split(separator: "/").contains { $0 == ".." || $0.hasPrefix(".") }
    }

    /// The `.bib` paths `text` names, outside comments and verbatim:
    /// `\bibliography{refs,more}` (`.bib` added when missing) and
    /// `\addbibresource[opts]{refs.bib}`; `./` dropped.
    public static func declaredBibliographies(in text: String) -> [String] {
        let ns = NSString(string: text)
        var out: [String] = []
        for use in LaTeXScan.uses(in: ns) where use.name == "bibliography" || use.name == "addbibresource" {
            let p = use.range.location + 1 + (use.name as NSString).length
            guard let after = CitationKeys.skipOptionals(ns, p, max: 1), let q = CitationKeys.skipSpace(ns, after), q < ns.length,
                  ns.character(at: q) == 0x7B,
                  let close = CitationKeys.closing(ns, from: q, open: 0x7B, close: 0x7D) else { continue }
            let arg = ns.substring(with: NSRange(location: q + 1, length: close - q - 1))
            for raw in arg.split(separator: ",") {
                var name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
                while name.hasPrefix("./") { name.removeFirst(2) }
                guard !name.isEmpty else { continue }
                if !CitationKeys.isBibFile(name) { name += ".bib" }
                if !out.contains(name) { out.append(name) }
            }
        }
        return out
    }

    /// What a document needs to print entries from `path`, in words.
    public static func declarationAdvice(for path: String) -> String {
        let stem = (path as NSString).deletingPathExtension
        return "The document does not name \(path) yet: add \\bibliographystyle{plain} and \\bibliography{\(stem)} where the "
            + "references should appear (BibTeX), or \\addbibresource{\(path)} in the preamble and \\printbibliography (biblatex)."
    }

    // MARK: keys

    public enum KeyStyle: Equatable, Sendable {
        /// `knuth1984literate`: name, year, first title word (the default).
        case nameYearWord
        /// `knuth1984`, `Knuth1984`, `Knuth:1984`, `knuth84`, `Knuth_1984`.
        case nameYear(capitalized: Bool, separator: String, twoDigitYear: Bool)
    }

    /// The style most of `keys` follow when at least three of them and over
    /// half fit one; `nameYearWord` otherwise.
    public static func keyStyle(of keys: [String]) -> KeyStyle {
        var counts: [String: (KeyStyle, Int)] = [:]
        for key in keys {
            guard let style = style(of: key) else { continue }
            let id = "\(style)"
            counts[id] = (style, (counts[id]?.1 ?? 0) + 1)
        }
        guard let best = counts.values.max(by: { $0.1 < $1.1 }), best.1 >= 3, best.1 * 2 > keys.count else { return .nameYearWord }
        return best.0
    }

    static func style(of key: String) -> KeyStyle? {
        let s = Array(key.unicodeScalars)
        var i = 0
        while i < s.count, CitationLookup.isASCIILetter(s[i]) { i += 1 }
        guard i >= 2 else { return nil }
        let name = s[0..<i]
        let capitalized = s[0].properties.isUppercase
        // A name in capitals throughout, or with capitals inside, is no style this knows.
        if name.dropFirst().contains(where: { $0.properties.isUppercase }) { return nil }
        var separator = ""
        if i < s.count, s[i] == ":" || s[i] == "_" || s[i] == "-" { separator = String(s[i]); i += 1 }
        let digitsStart = i
        while i < s.count, CitationLookup.isDigit(s[i]) { i += 1 }
        let digits = i - digitsStart
        guard digits == 4 || digits == 2 else { return nil }
        let rest = s[i...]
        guard rest.allSatisfy({ $0 >= "a" && $0 <= "z" }) else { return nil }
        if rest.count >= 2 {
            return separator.isEmpty && digits == 4 && !capitalized ? .nameYearWord : nil
        }
        return .nameYear(capitalized: capitalized, separator: separator, twoDigitYear: digits == 2)
    }

    /// Words a key never takes from a title.
    static let stopWords: Set<String> = [
        "a", "an", "the", "on", "of", "in", "for", "and", "to", "with", "from", "by", "at", "as", "is", "are", "via", "into",
        "towards", "toward", "about", "over", "under", "its", "it", "or", "be", "do", "does", "what", "how", "why", "when",
        "can", "we", "our", "using", "der", "die", "das", "le", "la", "les", "un", "une", "el", "los", "de", "du", "des",
    ]

    /// `entry`'s key in `style`, unique among `taken` (compared
    /// case-insensitively, as BibTeX does): `b`, `c`, … appended on a clash.
    public static func makeKey(for entry: CitationLookup.Entry, style: KeyStyle, taken: Set<String>) -> String {
        let folded = Set(taken.map { $0.lowercased() })
        let name = lastName(entry.value("author") ?? entry.value("editor") ?? "")
        let titleWords = asciiWords(plainText(entry.value("title") ?? ""))
        let word = titleWords.first { !stopWords.contains($0) && $0.count > 1 } ?? titleWords.first ?? ""
        let year = entry.value("year") ?? ""
        var base: String
        switch style {
        case .nameYearWord:
            base = name.isEmpty && word.isEmpty ? "ref" + year : (name.isEmpty ? word : name) + year + (name.isEmpty ? "" : word)
        case .nameYear(let capitalized, let separator, let twoDigit):
            let n = name.isEmpty ? (word.isEmpty ? "ref" : word) : name
            let shown = capitalized ? n.prefix(1).uppercased() + n.dropFirst() : n
            let y = twoDigit ? String(year.suffix(2)) : year
            base = shown + (y.isEmpty ? "" : separator + y)
        }
        if !folded.contains(base.lowercased()) { return base }
        for suffix in "bcdefghijklmnopqrstuvwxyz" where !folded.contains((base + String(suffix)).lowercased()) {
            return base + String(suffix)
        }
        var n = 2
        while folded.contains((base + "-\(n)").lowercased()) { n += 1 }
        return base + "-\(n)"
    }

    /// The first author's family name as a key part: `Knuth, Donald E.`
    /// and `Donald E. Knuth` both give `knuth`; accents folded, letters only.
    static func lastName(_ authors: String) -> String {
        let first = authors.components(separatedBy: " and ").first ?? ""
        let plain = plainText(first)
        let family: String
        if let comma = plain.firstIndex(of: ",") {
            family = String(plain[..<comma])
        } else {
            let words = plain.split(separator: " ").map(String.init).filter { !["Jr.", "Jr", "Sr.", "III", "II"].contains($0) }
            family = words.last ?? ""
        }
        return asciiWords(family).last ?? ""
    }

    /// TeX markup reduced to its letters: accent commands dropped (their
    /// letter kept), `\ss`/`\o`/`\ae`/… spelled out, braces and math signs gone.
    static func plainText(_ tex: String) -> String {
        let letters: [String: String] = ["ss": "ss", "o": "o", "O": "O", "ae": "ae", "AE": "AE", "oe": "oe", "OE": "OE", "aa": "a",
                                         "AA": "A", "l": "l", "L": "L", "i": "i", "j": "j", "th": "th", "TH": "Th", "dh": "d", "DH": "D"]
        var out = ""
        for t in CitationLookup.tokens(tex) {
            switch t {
            case .word(let w):
                if let l = letters[w] { out += l } else if w.hasPrefix("text") || ["emph", "mbox"].contains(w) { continue } else { out += " " }
            case .symbol(let c): if "&_%#$".unicodeScalars.contains(c) { out += String(c) }
            case .open, .close, .dollar: continue
            case .char(let c): out.unicodeScalars.append(c)
            }
        }
        return out
    }

    /// Lower-case ASCII words of `text` (diacritics and ligature letters folded).
    static func asciiWords(_ text: String) -> [String] {
        let map: [Character: String] = ["ß": "ss", "ø": "o", "Ø": "o", "æ": "ae", "Æ": "ae", "œ": "oe", "Œ": "oe", "ł": "l", "Ł": "l",
                                        "đ": "d", "Đ": "d", "þ": "th", "Þ": "th", "ð": "d", "ı": "i"]
        var mapped = ""
        for c in text { mapped += map[c] ?? String(c) }
        let folded = mapped.folding(options: [.diacriticInsensitive, .caseInsensitive, .widthInsensitive], locale: nil).lowercased()
        var words: [String] = []
        var current = ""
        for c in folded.unicodeScalars {
            if (c >= "a" && c <= "z") || (c >= "0" && c <= "9") { current.unicodeScalars.append(c) }
            else if c == "'" || c == "’" { continue } // "Euler's" is one word
            else if !current.isEmpty { words.append(current); current = "" }
        }
        if !current.isEmpty { words.append(current) }
        return words
    }

    /// Every citation key the project uses or defines (`.bib` entries,
    /// `\bibitem`s, cite commands), for uniqueness.
    public static func takenKeys(in sources: [ProjectSearch.Source]) -> Set<String> {
        var out = Set<String>()
        for source in sources {
            for o in CitationKeys.occurrences(in: source.text, path: source.path) { out.insert(o.key) }
        }
        return out
    }

    /// The keys of the project's `.bib` entries, for the style guess.
    public static func entryKeys(in sources: [ProjectSearch.Source]) -> [String] {
        sources.filter { CitationKeys.isBibFile($0.path) }.flatMap { source in
            CitationKeys.occurrences(in: source.text, path: source.path).filter { $0.role == .entry }.map(\.key)
        }
    }

    /// Why `key` cannot be the new entry's key, or nil.
    public static func keyProblem(_ key: String, taken: Set<String>) -> String? {
        if let why = CitationKeys.keyProblem(key) { return why.replacingOccurrences(of: "the new key", with: "the key") }
        if let clash = taken.first(where: { $0.lowercased() == key.lowercased() }) {
            return "“\(clash)” is already a citation key in the project"
        }
        return nil
    }

    // MARK: the edits

    /// The edit appending `entry` (rendered with LF) to the `.bib` `text`:
    /// in the file's line ending (that of its last line break) after one
    /// blank line, ending with a line break; nothing else changes.
    public static func appendEdits(path: String, text: String, entry: String) -> ProjectSearch.FileEdits? {
        // The line ending of the file's last line break (CRLF files stay CRLF).
        let u = Array(text.utf16)
        let lastBreak = u.lastIndex(of: 0x0A)
        let newline = lastBreak.map { $0 > 0 && u[$0 - 1] == 0x0D } == true ? "\r\n" : "\n"
        let body = entry.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\n", with: newline)
        let insertion: String
        if text.allSatisfy({ $0.isWhitespace }) {
            insertion = body + newline // nothing (or only blank lines) before it
        } else if text.hasSuffix(newline + newline) {
            insertion = body + newline
        } else if text.hasSuffix(newline) {
            insertion = newline + body + newline
        } else {
            insertion = newline + newline + body + newline
        }
        let length = (text as NSString).length
        return ProjectSearch.FileEdits.make(path: path, text: text, edits: [ProjectSearch.Edit(location: length, length: 0, text: insertion)])
    }

    /// The indentation the `.bib` uses for fields (its first indented
    /// field line), two spaces when it has none.
    public static func fieldIndent(of text: String) -> String {
        for line in text.split(omittingEmptySubsequences: true, whereSeparator: { $0 == "\n" || $0 == "\r" }) {
            let indent = line.prefix { $0 == " " || $0 == "\t" }
            guard !indent.isEmpty, line.dropFirst(indent.count).first?.isLetter == true,
                  line.contains("=") else { continue }
            return String(indent)
        }
        return "  "
    }

    /// Where `\cite{key}` goes for a caret at `caret` (UTF-16) in `text`.
    public struct CiteInsertion: Equatable, Sendable {
        /// The edit; nil when the key is already in the list the caret is in.
        public var edit: ProjectSearch.Edit?
        /// The caret was inside a cite command's key list.
        public var intoExistingList: Bool
    }

    /// `\cite{key}` at the caret, or, when the caret is inside the key list
    /// of a cite command (`\citep[p.~2]{a,|b}`, `\cites{a}{|}`, an unclosed
    /// `\cite{`), just the key with the commas it needs, after the key the
    /// caret is in.
    public static func citeInsertion(key: String, in text: String, caret rawCaret: Int) -> CiteInsertion {
        let ns = NSString(string: text)
        let caret = max(0, min(rawCaret, ns.length))
        if let list = keyList(around: caret, in: ns) {
            let keys = CitationKeys.keys(in: ns, from: list.location, to: NSMaxRange(list), role: .cite)
            if keys.contains(where: { $0.key == key }) { return CiteInsertion(edit: nil, intoExistingList: true) }
            var p = caret
            if let inKey = keys.first(where: { $0.location < caret && caret <= $0.location + $0.length }) { p = inKey.location + inKey.length }
            func isSpace(_ c: unichar) -> Bool { c == 0x20 || c == 0x09 || c == 0x0A || c == 0x0D }
            var b = p - 1
            while b >= list.location, isSpace(ns.character(at: b)) { b -= 1 }
            var a = p
            while a < NSMaxRange(list), isSpace(ns.character(at: a)) { a += 1 }
            let separator = ns.substring(with: list).contains(", ") ? ", " : ","
            let before = b < list.location || ns.character(at: b) == 0x2C ? "" : separator
            let after = a >= NSMaxRange(list) || ns.character(at: a) == 0x2C ? "" : separator
            return CiteInsertion(edit: ProjectSearch.Edit(location: p, length: 0, text: before + key + after), intoExistingList: true)
        }
        return CiteInsertion(edit: ProjectSearch.Edit(location: caret, length: 0, text: "\\cite{" + key + "}"), intoExistingList: false)
    }

    /// The key list (inside the braces) of the cite command holding
    /// `caret`; an unclosed list runs to the end of its line.
    static func keyList(around caret: Int, in ns: NSString) -> NSRange? {
        let n = ns.length
        func list(at q: Int) -> NSRange {
            if let close = CitationKeys.closing(ns, from: q, open: 0x7B, close: 0x7D) { return NSRange(location: q + 1, length: close - q - 1) }
            var e = q + 1
            while e < n, ns.character(at: e) != 0x0A, ns.character(at: e) != 0x0D { e += 1 }
            return NSRange(location: q + 1, length: e - q - 1)
        }
        for use in LaTeXScan.uses(in: ns) {
            guard use.range.location < caret else { break }
            let isStarred = use.name.hasSuffix("*")
            let name = isStarred ? String(use.name.dropLast()) : use.name
            let isMulti = CitationKeys.multiciteCommands.contains(name)
            guard isMulti || CitationKeys.citeCommands.contains(name) else { continue }
            var p = use.range.location + 1 + (use.name as NSString).length
            if isMulti {
                var parens = 0
                while parens < 2, let q = CitationKeys.skipSpace(ns, p), q < n, ns.character(at: q) == 0x28,
                      let close = CitationKeys.closing(ns, from: q, open: 0x28, close: 0x29) {
                    p = close + 1
                    parens += 1
                }
                while let after = CitationKeys.skipOptionals(ns, p, max: 2), let q = CitationKeys.skipSpace(ns, after), q < n,
                      ns.character(at: q) == 0x7B {
                    let r = list(at: q)
                    if caret >= r.location, caret <= NSMaxRange(r) { return r }
                    guard NSMaxRange(r) < n, ns.character(at: NSMaxRange(r)) == 0x7D else { break }
                    p = NSMaxRange(r) + 1
                }
                continue
            }
            guard let after = CitationKeys.skipOptionals(ns, p, max: 2), let q = CitationKeys.skipSpace(ns, after), q < n,
                  ns.character(at: q) == 0x7B else { continue }
            let r = list(at: q)
            if caret >= r.location, caret <= NSMaxRange(r) { return r }
        }
        return nil
    }
}
