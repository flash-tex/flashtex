import Foundation
#if canImport(FoundationXML)
import FoundationXML // XMLParser on Linux (the headless test run); part of Foundation on Apple platforms
#endif

/// Editor › Add Citation… as pure logic: recognising a DOI, an arXiv
/// identifier or a pasted BibTeX entry, the HTTPS request to make for it (as
/// plain values: this module does no networking), and turning what the
/// service answers into ONE clean BibTeX entry that is safe to put in the
/// user's `.bib`. The app (AddCitation.swift) sends the request behind a
/// small protocol, so every rule here is tested with canned answers
/// (Tests/EditorCoreSearchTests/CitationLookupTests.swift).
///
/// What comes back is untrusted text. It is parsed strictly as exactly one
/// entry (no `@string`, `@preamble`, `@comment`, no second entry, no text
/// around it, balanced braces), only known fields are kept, and every text
/// field is rewritten so that it holds no TeX that does anything:
///
/// - control words are kept only from a fixed list of accents, letters,
///   text styles and math symbols; `\input`, `\write`, `\csname`,
///   `\catcode`, `\def` and their kind refuse the whole entry, and any other
///   command is written out as text (`\textbackslash{}name`);
/// - TeX's `^^` notation (which can spell a backslash) refuses the entry;
/// - `&`, `%`, `#`, and outside math `_`, `^`, `<`, `>`, `|` become their
///   escaped forms; `$…$` math is kept only when it is balanced, inside one
///   brace group, and uses only listed commands, otherwise every `$` is `\$`;
/// - HTML the providers put in titles is converted (`<i>` → `\emph{…}`,
///   `<sub>` → `\textsubscript{…}`, …), entities decoded (`&amp;` → `\&`),
///   MathML reduced to its text, and any other tag dropped;
/// - capitals inside a title word (`DNA`, `LaTeX`, `COVID-19`) are protected
///   with braces so a bibliography style does not lower-case them.
///
/// Unicode text (author names with accents, en dashes) is kept as UTF-8, as
/// the providers send it: LaTeX reads its files as UTF-8 by default, the
/// project's bibtex accepts 8-bit input and biber is Unicode throughout.
/// Offsets are not used here; see CitationAdd.swift for the project side.
public enum CitationLookup {
    // MARK: what the user pasted

    public enum Identifier: Equatable, Hashable, Sendable {
        /// A DOI as written (`10.1145/3313831.3376147`); DOIs compare case-insensitively.
        case doi(String)
        /// An arXiv identifier without its version: `2101.00001` or `hep-th/9901001`.
        case arxiv(String)

        public var display: String {
            switch self {
            case .doi(let d): return "DOI \(d)"
            case .arxiv(let a): return "arXiv:\(a)"
            }
        }
    }

    public enum Input: Equatable, Sendable {
        case identifier(Identifier)
        /// Text that starts like a BibTeX entry (parsed, strictly, on Look Up).
        case bibtex(String)
    }

    /// The input the text holds as a whole, or nil: a DOI (`10.1145/…`,
    /// `doi:…`, `https://doi.org/…`, a publisher link with the DOI in its
    /// path), an arXiv identifier or link (`arXiv:2101.00001v2`,
    /// `https://arxiv.org/abs/…`, `/pdf/….pdf`, `hep-th/9901001`), or a
    /// BibTeX entry (text starting with `@type{` or `@type(`). A sentence
    /// that merely contains an identifier is not recognised.
    public static func recognize(_ text: String) -> Input? {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return nil }
        if t.hasPrefix("@") {
            guard t.utf8.count <= maxEntryBytes else { return nil }
            let after = t.dropFirst().prefix { $0.isASCII && $0.isLetter }
            guard !after.isEmpty else { return nil }
            let rest = t.dropFirst(1 + after.count).drop { $0 == " " || $0 == "\t" || $0 == "\n" || $0 == "\r" }
            guard let first = rest.first, first == "{" || first == "(" else { return nil }
            return .bibtex(t)
        }
        guard t.utf8.count <= 2048 else { return nil }
        return identifier(in: t).map(Input.identifier)
    }

    /// The identifier `token` is (see `recognize`).
    public static func identifier(in token: String) -> Identifier? {
        var s = token
        // `doi: 10.…` and `arXiv: 2101.…` may have a space after the colon; nothing else may.
        for prefix in ["doi:", "arxiv:"] where s.lowercased().hasPrefix(prefix) {
            let rest = s.dropFirst(prefix.count).trimmingCharacters(in: .whitespaces)
            s = String(s.prefix(prefix.count)) + rest
        }
        guard !s.contains(where: { $0.isWhitespace }) else { return nil }
        s = trimmedPunctuation(s)
        let lower = s.lowercased()
        if lower.hasPrefix("doi:") { return doi(String(s.dropFirst(4))) }
        if lower.hasPrefix("arxiv:") { return arxiv(String(s.dropFirst(6))).map(Identifier.arxiv) }
        if let url = urlParts(s) { return identifier(inURL: url) }
        if lower.hasPrefix("10.") { return doi(s) }
        return arxiv(s).map(Identifier.arxiv)
    }

    /// Trailing sentence punctuation and quotes around a pasted token; a
    /// closing parenthesis only when it has no opening one in the token.
    static func trimmedPunctuation(_ s: String) -> String {
        var t = Substring(s)
        while let first = t.first, "\"'<“‘«([".contains(first) { t = t.dropFirst() }
        while let last = t.last {
            if ".,;:\"'>”’»".contains(last) { t = t.dropLast(); continue }
            if last == ")", t.filter({ $0 == "(" }).count < t.filter({ $0 == ")" }).count { t = t.dropLast(); continue }
            break
        }
        return String(t)
    }

    struct URLParts {
        var host: String
        /// Percent-decoded, without the query and the fragment.
        var path: String
    }

    /// The host and decoded path of an http(s) link (a bare `doi.org/…`,
    /// `arxiv.org/…` or `www.…` link counts as one); nil for anything else.
    static func urlParts(_ s: String) -> URLParts? {
        var rest = Substring(s)
        let lower = s.lowercased()
        if lower.hasPrefix("https://") { rest = rest.dropFirst(8) }
        else if lower.hasPrefix("http://") { rest = rest.dropFirst(7) }
        else if lower.contains("://") { return nil }
        else if !(lower.hasPrefix("doi.org/") || lower.hasPrefix("dx.doi.org/") || lower.hasPrefix("arxiv.org/") || lower.hasPrefix("www.")) {
            return nil
        }
        if let cut = rest.firstIndex(where: { $0 == "?" || $0 == "#" }) { rest = rest[..<cut] }
        guard let slash = rest.firstIndex(of: "/") else { return nil }
        var host = rest[..<slash].lowercased()
        if let at = host.lastIndex(of: "@") { host = String(host[host.index(after: at)...]) }
        if let colon = host.firstIndex(of: ":") { host = String(host[..<colon]) }
        let rawPath = String(rest[slash...])
        guard !host.isEmpty, let path = rawPath.removingPercentEncoding else { return nil }
        return URLParts(host: host, path: path)
    }

    static func identifier(inURL url: URLParts) -> Identifier? {
        if url.host == "arxiv.org" || url.host.hasSuffix(".arxiv.org") {
            // /abs/<id>, /pdf/<id>[.pdf], /html/<id>, /format/<id>
            let parts = url.path.split(separator: "/", omittingEmptySubsequences: true)
            guard parts.count >= 2, ["abs", "pdf", "html", "format", "ps"].contains(parts[0].lowercased()) else { return nil }
            var id = parts.dropFirst().joined(separator: "/")
            if id.lowercased().hasSuffix(".pdf") { id = String(id.dropLast(4)) }
            return arxiv(id).map(Identifier.arxiv)
        }
        if url.host == "doi.org" || url.host == "dx.doi.org" || url.host == "www.doi.org" {
            return doi(String(url.path.dropFirst()))
        }
        // A publisher link: the DOI is the rest of the path from `10.NNNN/`.
        guard let r = url.path.range(of: "10\\.[0-9]{4,9}/", options: .regularExpression) else { return nil }
        var candidate = String(url.path[r.lowerBound...])
        var changed = true
        while changed {
            changed = false
            for suffix in ["/full", "/abstract", "/abs", "/pdf", "/epdf", "/pdfft", "/html", "/fulltext", "/meta", "/references",
                           "/figures", "/citedby", "/summary", "/info", ".pdf", "/"] where candidate.lowercased().hasSuffix(suffix) {
                candidate = String(candidate.dropLast(suffix.count))
                changed = true
            }
        }
        return doi(candidate)
    }

    /// The characters a DOI may hold here: Crossref's recommended pattern
    /// (`-._;()/:` with letters and digits) plus `<>` for the old SICI DOIs.
    static let doiPattern = "^10\\.[0-9]{4,9}/[-._;()/:<>A-Za-z0-9]+$"

    /// `candidate` as a DOI, or an arXiv identifier when it is one of
    /// arXiv's own DOIs (`10.48550/arXiv.2101.00001`); nil when invalid.
    static func doi(_ candidate: String) -> Identifier? {
        let d = trimmedPunctuation(candidate)
        guard d.range(of: doiPattern, options: .regularExpression) != nil else { return nil }
        let lower = d.lowercased()
        if lower.hasPrefix("10.48550/arxiv."), let id = arxiv(String(d.dropFirst("10.48550/arxiv.".count))) { return .arxiv(id) }
        return .doi(d)
    }

    /// `candidate` without its version as an arXiv identifier: new style
    /// `YYMM.NNNN(N)` or old style `archive(.SC)/YYMMNNN`; nil otherwise.
    public static func arxiv(_ candidate: String) -> String? {
        var s = candidate
        if let r = s.range(of: "v[0-9]+$", options: .regularExpression) { s.removeSubrange(r) }
        if s.range(of: "^[0-9]{4}\\.[0-9]{4,5}$", options: .regularExpression) != nil {
            let month = Int(s.dropFirst(2).prefix(2)) ?? 0
            return (1...12).contains(month) ? s : nil
        }
        guard s.range(of: "^[A-Za-z]+(-[A-Za-z]+)*(\\.[A-Za-z]{2})?/[0-9]{7}$", options: .regularExpression) != nil,
              let slash = s.firstIndex(of: "/") else { return nil }
        let archive = s[..<slash]
        if let dot = archive.firstIndex(of: ".") {
            return archive[..<dot].lowercased() + "." + archive[archive.index(after: dot)...].uppercased() + s[slash...]
        }
        return archive.lowercased() + s[slash...]
    }

    // MARK: the request

    /// One HTTPS GET, as plain values. Only the identifier is in it: no
    /// cookies, no account, no e-mail address, a generic User-Agent.
    public struct Request: Equatable, Sendable {
        public var url: String
        public var accept: String
        /// The service, for messages ("doi.org", "arXiv").
        public var service: String

        public var headers: [String: String] {
            ["Accept": accept, "User-Agent": CitationLookup.userAgent, "Accept-Language": "en"]
        }
    }

    public static let userAgent = "FlashTeX (citation lookup)"
    /// Seconds before a lookup gives up.
    public static let timeout: TimeInterval = 15
    /// The most bytes read from an answer; a BibTeX entry is a few hundred.
    public static let maxResponseBytes = 262_144
    /// The longest pasted entry accepted.
    public static let maxEntryBytes = 65_536

    /// doi.org content negotiation for a DOI (`Accept: application/x-bibtex`,
    /// answered by the DOI's registration agency, Crossref or DataCite);
    /// arXiv's API (`export.arxiv.org/api/query?id_list=`) for an arXiv id.
    public static func request(for identifier: Identifier) -> Request {
        switch identifier {
        case .doi(let d):
            let allowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~/:;()")
            let path = d.addingPercentEncoding(withAllowedCharacters: allowed) ?? d
            return Request(url: "https://doi.org/" + path, accept: "application/x-bibtex", service: "doi.org")
        case .arxiv(let id):
            return Request(url: "https://export.arxiv.org/api/query?id_list=" + id + "&max_results=1",
                           accept: "application/atom+xml", service: "arXiv")
        }
    }

    // MARK: the answer

    /// What the service answered: the HTTP status, its content type, and
    /// the body (the app stops reading past `maxResponseBytes`).
    public struct Reply: Equatable, Sendable {
        public var status: Int
        public var contentType: String?
        public var body: Data

        public init(status: Int, contentType: String? = nil, body: Data) {
            self.status = status
            self.contentType = contentType
            self.body = body
        }
    }

    public enum Problem: Error, Equatable, Sendable {
        case notRecognized
        case notFound(String)
        case rateLimited(String)
        case noBibTeX(String)
        case http(Int, String)
        case tooLarge
        case unreadable(String)
        case unsafe(String)
        case offline
        case timedOut(String)
        case unreachable(String)
        case insecure

        public var message: String {
            switch self {
            case .notRecognized: return "Not a DOI, an arXiv identifier or link, or a BibTeX entry."
            case .notFound(let what): return "\(what) was not found."
            case .rateLimited(let service): return "\(service) is busy or limiting requests; try again in a minute."
            case .noBibTeX(let what): return "No BibTeX is available for \(what)."
            case .http(let status, let service): return "\(service) answered HTTP \(status)."
            case .tooLarge: return "The answer was larger than \(maxResponseBytes / 1024) KB, so it was not read."
            case .unreadable(let why): return "The entry could not be read: \(why)."
            case .unsafe(let why): return "Refused: \(why)."
            case .offline: return "You appear to be offline."
            case .timedOut(let service): return "\(service) did not answer within \(Int(timeout)) seconds."
            case .unreachable(let service): return "Could not reach \(service)."
            case .insecure: return "Refused: the service redirected to a link that is not HTTPS."
            }
        }
    }

    /// The clean entry `reply` holds for `identifier`.
    public static func entry(from reply: Reply, for identifier: Identifier) -> Swift.Result<Entry, Problem> {
        let service = request(for: identifier).service
        switch reply.status {
        case 200..<300: break
        case 404, 410: return .failure(.notFound(identifier.display))
        case 406, 415: return .failure(.noBibTeX(identifier.display))
        case 429, 503: return .failure(.rateLimited(service))
        default: return .failure(.http(reply.status, service))
        }
        guard reply.body.count <= maxResponseBytes else { return .failure(.tooLarge) }
        guard let text = String(data: reply.body, encoding: .utf8) else { return .failure(.unreadable("the answer is not UTF-8 text")) }
        switch identifier {
        case .doi(let d):
            if reply.contentType?.lowercased().contains("html") == true { return .failure(.noBibTeX(identifier.display)) }
            switch parse(bibtex: text) {
            case .failure(let p): return .failure(p)
            case .success(var entry):
                entry.key = nil // a provider's key (`Knuth_1984`, a URL) is never used
                // The DOI asked for, when the answer has none or another.
                if entry.doi?.lowercased() != d.lowercased() { entry.set("doi", d) }
                if let url = entry.value("url"), url.lowercased().contains("doi.org/") { entry.remove("url") }
                return .success(entry)
            }
        case .arxiv(let id):
            return arxivEntry(fromAtom: reply.body, id: id)
        }
    }

    // MARK: entries

    public struct Field: Equatable, Sendable {
        public var name: String
        public var value: String
        /// Written without braces (the `month` macros `jan` … `dec`).
        public var bare: Bool

        public init(name: String, value: String, bare: Bool = false) {
            self.name = name
            self.value = value
            self.bare = bare
        }
    }

    /// One clean entry: a known type, the kept fields in a fixed order,
    /// and what was changed or left out on the way.
    public struct Entry: Equatable, Sendable {
        public var type: String
        /// A pasted entry's own key, when it is a plain key; nil for a lookup.
        public var key: String?
        public var fields: [Field]
        /// Fields not kept (`abstract`, `keywords`, `file`, …), lower-cased.
        public var leftOut: [String] = []
        /// Commands written out as text instead of run, by name.
        public var neutralized: [String] = []

        public func value(_ name: String) -> String? { fields.first { $0.name == name }?.value }

        public mutating func set(_ name: String, _ value: String) {
            if let i = fields.firstIndex(where: { $0.name == name }) { fields[i].value = value; fields[i].bare = false }
            else { fields.append(Field(name: name, value: value)) }
            fields.sort { CitationLookup.fieldRank($0.name) < CitationLookup.fieldRank($1.name) }
        }

        public mutating func remove(_ name: String) { fields.removeAll { $0.name == name } }

        public var doi: String? { value("doi") }

        /// The arXiv identifier the entry names (`eprint` with an arXiv
        /// prefix or class, or an arXiv DOI), without its version.
        public var arxivID: String? {
            if let e = value("eprint"), let id = CitationLookup.arxiv(e.hasPrefix("arXiv:") ? String(e.dropFirst(6)) : e),
               value("archiveprefix")?.lowercased() == "arxiv" || value("eprinttype")?.lowercased() == "arxiv" || value("primaryclass") != nil {
                return id
            }
            if let d = doi, case .arxiv(let id)? = CitationLookup.doi(d) { return id }
            return nil
        }

        /// The entry as BibTeX under `key`, every field on its own line.
        public func bibtex(key: String, indent: String = "  ", newline: String = "\n") -> String {
            var lines = ["@\(type){\(key),"]
            for (i, f) in fields.enumerated() {
                let value = f.bare ? f.value : "{" + f.value + "}"
                lines.append(indent + f.name + " = " + value + (i == fields.count - 1 ? "" : ","))
            }
            lines.append("}")
            return lines.joined(separator: newline)
        }
    }

    /// The entry types kept as they are; any other becomes `misc` (classic
    /// BibTeX styles know only these).
    public static let entryTypes: Set<String> = [
        "article", "book", "booklet", "inbook", "incollection", "inproceedings", "conference", "manual", "mastersthesis",
        "phdthesis", "misc", "techreport", "unpublished", "proceedings",
    ]

    /// The fields kept, in the order they are written.
    public static let keptFields: [String] = [
        "author", "editor", "title", "journal", "journaltitle", "booktitle", "series", "edition", "volume", "number", "issue",
        "chapter", "pages", "publisher", "organization", "institution", "school", "address", "location", "howpublished",
        "type", "year", "month", "date", "note", "isbn", "issn", "doi", "url", "eprint", "archiveprefix", "primaryclass",
        "eprinttype", "eprintclass",
    ]

    static func fieldRank(_ name: String) -> Int { keptFields.firstIndex(of: name) ?? keptFields.count }

    /// Parses `text` as exactly one BibTeX entry and cleans it (the type
    /// comment above). A pasted entry keeps its key when it is a plain one.
    public static func parse(bibtex text: String) -> Swift.Result<Entry, Problem> {
        guard text.utf8.count <= maxEntryBytes else { return .failure(.unreadable("it is longer than \(maxEntryBytes / 1024) KB")) }
        let s = Array(text.unicodeScalars)
        var i = 0
        skipSpace(s, &i)
        let raw: RawEntry
        do {
            raw = try parseEntry(s, &i)
        } catch let e as ParseError {
            return .failure(.unreadable(e.why))
        } catch {
            return .failure(.unreadable("unexpected text"))
        }
        skipSpace(s, &i)
        if i < s.count {
            return .failure(.unreadable(s[i] == "@" ? "there is more than one entry; add one at a time" : "there is text after the entry"))
        }
        return clean(raw)
    }

    // MARK: strict parser

    struct ParseError: Error { var why: String }

    enum RawPart: Equatable {
        case braced(String)
        case quoted(String)
        case number(String)
        case macro(String)
    }

    struct RawField: Equatable {
        var name: String
        var parts: [RawPart]
    }

    struct RawEntry: Equatable {
        var type: String
        var key: String
        var fields: [RawField]
        /// Scalar offsets of the `@` and one past the closing delimiter.
        var start: Int
        var end: Int
    }

    static func isSpace(_ c: Unicode.Scalar) -> Bool { c == " " || c == "\t" || c == "\n" || c == "\r" }
    static func isASCIILetter(_ c: Unicode.Scalar) -> Bool { (c >= "a" && c <= "z") || (c >= "A" && c <= "Z") }
    static func isDigit(_ c: Unicode.Scalar) -> Bool { c >= "0" && c <= "9" }

    static func skipSpace(_ s: [Unicode.Scalar], _ i: inout Int) {
        while i < s.count, isSpace(s[i]) { i += 1 }
    }

    static func string(_ s: [Unicode.Scalar], _ from: Int, _ to: Int) -> String {
        var v = String.UnicodeScalarView()
        v.append(contentsOf: s[from..<to])
        return String(v)
    }

    /// One `@type{key, name = value, …}` (or `(…)`) at `i`, which must be
    /// the `@`. `@string`, `@preamble` and `@comment` are refused.
    static func parseEntry(_ s: [Unicode.Scalar], _ i: inout Int) throws -> RawEntry {
        let start = i
        guard i < s.count, s[i] == "@" else { throw ParseError(why: "it does not start with @") }
        i += 1
        let typeStart = i
        while i < s.count, isASCIILetter(s[i]) { i += 1 }
        let type = string(s, typeStart, i).lowercased()
        guard !type.isEmpty else { throw ParseError(why: "there is no entry type after @") }
        if ["string", "preamble", "comment"].contains(type) {
            throw ParseError(why: "@\(type) is not a reference (only one entry such as @article is accepted)")
        }
        skipSpace(s, &i)
        guard i < s.count, s[i] == "{" || s[i] == "(" else { throw ParseError(why: "@\(type) is not followed by { or (") }
        let closer: Unicode.Scalar = s[i] == "{" ? "}" : ")"
        i += 1
        skipSpace(s, &i)
        let keyStart = i
        while i < s.count, s[i] != ",", s[i] != closer, !isSpace(s[i]) {
            if s[i] == "{" || s[i] == "}" || s[i] == "\"" || s[i] == "=" { throw ParseError(why: "the citation key holds \(s[i])") }
            i += 1
        }
        let key = string(s, keyStart, i)
        skipSpace(s, &i)
        var fields: [RawField] = []
        while true {
            guard i < s.count else { throw ParseError(why: "the entry is not closed (unbalanced braces?)") }
            if s[i] == closer { i += 1; break }
            guard s[i] == "," else { throw ParseError(why: "expected a comma between fields") }
            i += 1
            skipSpace(s, &i)
            guard i < s.count else { throw ParseError(why: "the entry is not closed (unbalanced braces?)") }
            if s[i] == closer { i += 1; break } // a trailing comma
            let nameStart = i
            while i < s.count, isASCIILetter(s[i]) || isDigit(s[i]) || "_-:.".unicodeScalars.contains(s[i]) { i += 1 }
            let name = string(s, nameStart, i).lowercased()
            guard !name.isEmpty, isASCIILetter(s[nameStart]) else { throw ParseError(why: "a field has no name") }
            skipSpace(s, &i)
            guard i < s.count, s[i] == "=" else { throw ParseError(why: "field \(name) has no = after its name") }
            i += 1
            var parts: [RawPart] = []
            while true {
                skipSpace(s, &i)
                guard i < s.count else { throw ParseError(why: "field \(name) has no value") }
                let c = s[i]
                if c == "{" {
                    var depth = 0
                    let from = i + 1
                    repeat {
                        if s[i] == "{" { depth += 1 } else if s[i] == "}" { depth -= 1 }
                        i += 1
                    } while i < s.count && depth > 0
                    guard depth == 0 else { throw ParseError(why: "field \(name) has unbalanced braces") }
                    parts.append(.braced(string(s, from, i - 1)))
                } else if c == "\"" {
                    i += 1
                    let from = i
                    var depth = 0
                    while i < s.count, !(s[i] == "\"" && depth == 0) {
                        if s[i] == "{" { depth += 1 } else if s[i] == "}" { depth -= 1; if depth < 0 { break } }
                        i += 1
                    }
                    guard i < s.count, s[i] == "\"", depth == 0 else { throw ParseError(why: "field \(name) has unbalanced braces or quotes") }
                    parts.append(.quoted(string(s, from, i)))
                    i += 1
                } else if isDigit(c) {
                    let from = i
                    while i < s.count, isDigit(s[i]) { i += 1 }
                    parts.append(.number(string(s, from, i)))
                } else if isASCIILetter(c) {
                    let from = i
                    while i < s.count, isASCIILetter(s[i]) || isDigit(s[i]) || "_-:.".unicodeScalars.contains(s[i]) { i += 1 }
                    parts.append(.macro(string(s, from, i)))
                } else {
                    throw ParseError(why: "field \(name) has no value")
                }
                skipSpace(s, &i)
                if i < s.count, s[i] == "#" { i += 1; continue }
                break
            }
            fields.append(RawField(name: name, parts: parts))
            skipSpace(s, &i)
        }
        return RawEntry(type: type, key: key, fields: fields, start: start, end: i)
    }

    // MARK: cleaning

    static let monthMacros = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]

    /// The kept, cleaned fields of `raw` (see the type comment).
    static func clean(_ raw: RawEntry) -> Swift.Result<Entry, Problem> {
        var entry = Entry(type: entryTypes.contains(raw.type) ? raw.type : "misc", key: nil, fields: [])
        if raw.key.range(of: "^[A-Za-z0-9_:.+/-]+$", options: .regularExpression) != nil, CitationKeys.keyProblem(raw.key) == nil {
            entry.key = raw.key
        }
        var seen = Set<String>()
        var leftOut: [String] = []
        for field in raw.fields {
            guard seen.insert(field.name).inserted else { continue } // BibTeX keeps the first, as here
            guard keptFields.contains(field.name) else { leftOut.append(field.name); continue }
            if field.name == "month" {
                if let m = month(field.parts) { entry.fields.append(Field(name: "month", value: m, bare: true)) } else { leftOut.append("month") }
                continue
            }
            // A value is one braced, quoted or numeric part; macros (`@string`
            // names) and `#` concatenation are not followed.
            guard field.parts.count == 1 else { leftOut.append(field.name); continue }
            let rawValue: String
            switch field.parts[0] {
            case .braced(let v), .quoted(let v), .number(let v): rawValue = v
            case .macro: leftOut.append(field.name); continue
            }
            do {
                if let value = try cleanField(field.name, rawValue, neutralized: &entry.neutralized), !value.isEmpty {
                    entry.fields.append(Field(name: field.name, value: value))
                } else {
                    leftOut.append(field.name)
                }
            } catch let refusal as Refusal {
                return .failure(.unsafe("field \(field.name) \(refusal.why)"))
            } catch {
                return .failure(.unsafe("field \(field.name) could not be checked"))
            }
        }
        if entry.value("year") == nil, let date = entry.value("date") { entry.fields.append(Field(name: "year", value: String(date.prefix(4)))) }
        entry.fields.sort { fieldRank($0.name) < fieldRank($1.name) }
        entry.leftOut = leftOut
        guard entry.value("title") != nil || entry.value("author") != nil || entry.value("editor") != nil else {
            return .failure(.unreadable("it has no title, author or editor"))
        }
        return .success(entry)
    }

    static func month(_ parts: [RawPart]) -> String? {
        guard parts.count == 1 else { return nil }
        let v: String
        switch parts[0] {
        case .macro(let m), .braced(let m), .quoted(let m), .number(let m): v = m.trimmingCharacters(in: .whitespaces).lowercased()
        }
        if let n = Int(v), (1...12).contains(n) { return monthMacros[n - 1] }
        guard v.count >= 3, v.allSatisfy({ $0.isASCII && $0.isLetter }) else { return nil }
        let m = String(v.prefix(3))
        return monthMacros.contains(m) ? m : nil
    }

    struct Refusal: Error { var why: String }

    /// One field's cleaned value, nil when it is left out.
    static func cleanField(_ name: String, _ raw: String, neutralized: inout [String]) throws -> String? {
        let collapsed = collapseSpace(raw)
        switch name {
        case "doi":
            var d = collapsed
            for prefix in ["https://doi.org/", "http://doi.org/", "https://dx.doi.org/", "http://dx.doi.org/", "doi:"] where d.lowercased().hasPrefix(prefix) {
                d = String(d.dropFirst(prefix.count))
            }
            d = d.replacingOccurrences(of: "\\_", with: "_")
            return d.range(of: doiPattern, options: .regularExpression) != nil ? d : nil
        case "url":
            let u = collapsed
            guard u.lowercased().hasPrefix("https://") || u.lowercased().hasPrefix("http://"),
                  u.range(of: "^[A-Za-z0-9\\-._~:/?=+,;@!$*()']+$", options: .regularExpression) != nil else { return nil }
            return u
        case "eprint":
            let e = collapsed.hasPrefix("arXiv:") ? String(collapsed.dropFirst(6)) : collapsed
            return e.range(of: "^[A-Za-z0-9.\\-/]+$", options: .regularExpression) != nil ? e : nil
        case "archiveprefix", "eprinttype":
            if collapsed.lowercased() == "arxiv" { return "arXiv" }
            return collapsed.range(of: "^[A-Za-z]+$", options: .regularExpression) != nil ? collapsed : nil
        case "primaryclass", "eprintclass":
            return collapsed.range(of: "^[A-Za-z\\-]+(\\.[A-Za-z\\-]+)?$", options: .regularExpression) != nil ? collapsed : nil
        case "isbn", "issn":
            return collapsed.range(of: "^[0-9Xx ,\\-]+$", options: .regularExpression) != nil ? collapsed : nil
        case "year":
            if collapsed.range(of: "^[0-9]{4}$", options: .regularExpression) != nil { return collapsed }
            guard let r = collapsed.range(of: "(1[5-9]|20)[0-9]{2}", options: .regularExpression) else { return nil }
            return String(collapsed[r])
        case "date":
            return collapsed.range(of: "^[0-9]{4}(-[0-9]{2}(-[0-9]{2})?)?$", options: .regularExpression) != nil ? collapsed : nil
        case "pages":
            let text = try cleanText(collapsed, protectCase: false, neutralized: &neutralized)
            return text.replacingOccurrences(of: "\\s*(--|[–—−‐‑-])\\s*", with: "--", options: .regularExpression)
        default:
            return try cleanText(collapsed, protectCase: name == "title", neutralized: &neutralized)
        }
    }

    /// Runs of whitespace (line breaks included) as one space; control
    /// characters dropped; trimmed; NFC.
    static func collapseSpace(_ s: String) -> String {
        var out = String.UnicodeScalarView()
        var pendingSpace = false
        for c in s.precomposedStringWithCanonicalMapping.unicodeScalars {
            if c.properties.isWhitespace || c == "\u{0}" {
                pendingSpace = !out.isEmpty
                continue
            }
            if c.properties.generalCategory == .control || c.properties.generalCategory == .format { continue }
            if pendingSpace { out.append(" "); pendingSpace = false }
            out.append(c)
        }
        return String(out)
    }

    // MARK: text fields

    /// Control words that refuse the whole entry: they read or write files,
    /// run programs, define or redefine commands, or change how TeX reads.
    public static let forbiddenCommands: Set<String> = [
        // files and programs
        "input", "include", "includeonly", "InputIfFileExists", "IfFileExists", "endinput", "write", "immediate",
        "openout", "closeout", "openin", "closein", "read", "readline", "special", "directlua", "latelua", "luaexec",
        "luadirect", "ShellEscape", "pdfshellescape", "shellescape", "pdffiledump", "pdfmdfivesum", "pdffilesize",
        "pdffilemoddate", "filemodtime", "pdfobj", "pdfliteral", "pdfximage", "pdfcatalog", "pdfinfo", "pdfnames",
        "pdftrailer", "pdfannot", "pdfstartlink", "usepackage", "RequirePackage", "documentclass", "addbibresource",
        "bibliography", "bibliographystyle",
        // definitions and how TeX reads
        "csname", "endcsname", "catcode", "lccode", "uccode", "sfcode", "mathcode", "delcode", "endlinechar",
        "newlinechar", "escapechar", "def", "gdef", "edef", "xdef", "let", "futurelet", "global", "long", "outer",
        "protected", "newcommand", "renewcommand", "providecommand", "DeclareRobustCommand", "NewDocumentCommand",
        "RenewDocumentCommand", "ProvideDocumentCommand", "DeclareDocumentCommand", "newenvironment", "renewenvironment",
        "expandafter", "noexpand", "primitive", "pdfprimitive", "scantokens", "makeatletter", "makeatother",
        "afterassignment", "aftergroup", "everypar", "everymath", "everydisplay", "everyhbox", "everyvbox", "everyjob",
        "everycr", "output", "begin", "end", "verb", "lstinline", "detokenize", "unexpanded", "uppercase", "lowercase",
        "begingroup", "endgroup", "batchmode", "nonstopmode", "scrollmode", "errorstopmode", "dump",
    ]

    /// Control words kept in text (accents, letters, text styles, symbols).
    public static let textCommands: Set<String> = [
        "u", "v", "H", "c", "d", "b", "r", "k", "t", "ss", "SS", "o", "O", "ae", "AE", "oe", "OE", "aa", "AA", "l", "L", "i",
        "j", "dh", "DH", "dj", "DJ", "th", "TH", "ng", "NG", "emph", "textit", "textbf", "textsc", "textsl", "textrm",
        "textsf", "texttt", "textup", "textmd", "textnormal", "textsubscript", "textsuperscript", "mbox", "textendash",
        "textemdash", "textquoteleft", "textquoteright", "textquotedblleft", "textquotedblright", "textless",
        "textgreater", "textbar", "textasciicircum", "textasciitilde", "textbackslash", "textunderscore", "textregistered",
        "texttrademark", "textcopyright", "textdegree", "textperiodcentered", "textbullet", "dag", "ddag", "S", "P",
        "pounds", "copyright", "ldots", "dots", "textellipsis", "TeX", "LaTeX", "LaTeXe", "slash", "nobreakspace",
        "guillemotleft", "guillemotright", "quad", "qquad", "enspace", "thinspace", "textdollar", "textsterling",
        "texteuro", "textmu", "textohm", "textordfeminine", "textordmasculine", "textexclamdown", "textquestiondown",
    ]

    /// Control words kept inside `$…$` (with `textCommands`): letters,
    /// operators, relations, arrows, accents and fonts. `\mathbb`,
    /// `\mathfrak`, `\text`, `\operatorname` and `\boldsymbol` need amsmath
    /// or amssymb in the document; without them TeX stops with an undefined
    /// command, which is visible and harmless.
    public static let mathCommands: Set<String> = [
        "alpha", "beta", "gamma", "delta", "epsilon", "varepsilon", "zeta", "eta", "theta", "vartheta", "iota", "kappa",
        "lambda", "mu", "nu", "xi", "pi", "varpi", "rho", "varrho", "sigma", "varsigma", "tau", "upsilon", "phi", "varphi",
        "chi", "psi", "omega", "Gamma", "Delta", "Theta", "Lambda", "Xi", "Pi", "Sigma", "Upsilon", "Phi", "Psi", "Omega",
        "sum", "prod", "coprod", "int", "oint", "partial", "nabla", "infty", "pm", "mp", "times", "div", "cdot", "circ",
        "ast", "star", "bullet", "le", "leq", "ge", "geq", "ll", "gg", "neq", "ne", "approx", "sim", "simeq", "cong", "equiv",
        "propto", "in", "notin", "ni", "subset", "subseteq", "supset", "supseteq", "cup", "cap", "setminus", "emptyset",
        "varnothing", "forall", "exists", "neg", "lnot", "wedge", "vee", "land", "lor", "to", "rightarrow", "leftarrow",
        "leftrightarrow", "Rightarrow", "Leftarrow", "Leftrightarrow", "longrightarrow", "longleftarrow", "mapsto",
        "uparrow", "downarrow", "langle", "rangle", "lfloor", "rfloor", "lceil", "rceil", "ell", "hbar", "Re", "Im",
        "aleph", "prime", "dagger", "cdots", "vdots", "ddots", "log", "ln", "exp", "sin", "cos", "tan", "cot", "sec", "csc",
        "sinh", "cosh", "tanh", "arcsin", "arccos", "arctan", "lim", "limsup", "liminf", "sup", "inf", "max", "min", "det",
        "dim", "ker", "deg", "gcd", "Pr", "arg", "mod", "bmod", "pmod", "sqrt", "frac", "overline", "underline", "hat",
        "tilde", "bar", "vec", "dot", "ddot", "check", "breve", "acute", "grave", "widehat", "widetilde", "mathrm",
        "mathbf", "mathit", "mathsf", "mathtt", "mathcal", "mathbb", "mathfrak", "mathscr", "boldsymbol", "text",
        "operatorname", "binom", "tfrac", "dfrac", "lesssim", "gtrsim", "leqslant", "geqslant", "left", "right", "big",
        "Big", "bigg", "Bigg", "bigl", "bigr", "Bigl", "Bigr", "colon", "vert", "Vert", "mid", "parallel", "perp", "angle",
        "triangle", "odot", "oplus", "otimes", "ominus", "wp", "imath", "jmath", "lbrace", "rbrace", "backslash", "top",
        "bot", "vdash", "models", "prec", "succ", "preceq", "succeq", "subsetneq", "sqcup", "sqcap", "uplus", "bigcup",
        "bigcap", "bigoplus", "bigotimes", "displaystyle", "textstyle", "scriptstyle",
    ]

    /// Control symbols kept in text: accents, escaped specials, spacing.
    static let textSymbols: Set<Unicode.Scalar> = ["'", "`", "^", "\"", "~", "=", ".", "&", "%", "$", "#", "_", "{", "}", ",", "/", "-", "@", " "]
    /// … and additionally inside math.
    static let mathSymbols: Set<Unicode.Scalar> = [";", ":", "!", "|"]

    enum Token: Equatable {
        case word(String)       // `\name`
        case symbol(Unicode.Scalar) // `\x`
        case open, close, dollar
        case char(Unicode.Scalar)
    }

    static func tokens(_ text: String) -> [Token] {
        let s = Array(text.unicodeScalars)
        var out: [Token] = []
        var i = 0
        while i < s.count {
            let c = s[i]
            if c == "\\" {
                guard i + 1 < s.count else { out.append(.char("\\")); i += 1; continue }
                var j = i + 1
                while j < s.count, isASCIILetter(s[j]) { j += 1 }
                if j > i + 1 { out.append(.word(string(s, i + 1, j))); i = j } else { out.append(.symbol(s[i + 1])); i += 2 }
                continue
            }
            switch c {
            case "{": out.append(.open)
            case "}": out.append(.close)
            case "$": out.append(.dollar)
            default: out.append(.char(c))
            }
            i += 1
        }
        return out
    }

    /// A text field rewritten so it holds no TeX that does anything (the
    /// type comment), with capitals protected in a title.
    static func cleanText(_ input: String, protectCase: Bool, neutralized: inout [String]) throws -> String {
        var text = input
        // Crossref sometimes escapes the `&` of `&amp;` but not the rest.
        for broken in ["{\\&}amp;", "\\&amp;"] { text = text.replacingOccurrences(of: broken, with: "\\&") }
        text = html(text)
        text = collapseSpace(text)
        if text.contains("^^") { throw Refusal(why: "uses TeX's ^^ notation, which can spell any character") }
        let toks = tokens(text)
        for case .word(let w) in toks where forbiddenCommands.contains(w) {
            throw Refusal(why: "contains \\\(w), which could run commands or read files")
        }
        // Braces must balance as TeX counts them (`\{` is not a brace there).
        var depth = 0
        for t in toks {
            if t == .open { depth += 1 } else if t == .close { depth -= 1; if depth < 0 { break } }
        }
        guard depth == 0 else { throw Refusal(why: "has unbalanced braces") }
        let mathOK = mathIsWellFormed(toks)
        let alreadyProtected = hasProtectingBraces(toks)
        var out = ""
        var inMath = false
        for t in toks {
            switch t {
            case .word(let w):
                if textCommands.contains(w) || (inMath && mathCommands.contains(w)) {
                    out += "\\" + w
                } else {
                    if !neutralized.contains(w) { neutralized.append(w) }
                    out += "\\textbackslash{}" + w
                }
            case .symbol(let c):
                if c == "\\" { out += " "; continue } // `\\` (a line break) is a space in a reference
                if textSymbols.contains(c) || (inMath && mathSymbols.contains(c)) {
                    out += "\\" + String(c)
                } else {
                    out += "\\textbackslash{}" + escapedText(c, inMath: false)
                }
            case .open: out += "{"
            case .close: out += "}"
            case .dollar:
                if mathOK { out += "$"; inMath.toggle() } else { out += "\\$" }
            case .char(let c): out += escapedText(c, inMath: inMath)
            }
        }
        out = collapseSpace(out)
        if protectCase, !alreadyProtected { out = protectCapitals(out) }
        return out
    }

    /// Whether the text braces anything itself (outside math, not as a
    /// command's argument): a provider that protects capitals is trusted.
    static func hasProtectingBraces(_ toks: [Token]) -> Bool {
        var inMath = false
        var previous: Token?
        for t in toks {
            if t == .dollar { inMath.toggle() }
            if t == .open, !inMath {
                if case .word? = previous {} else if previous != .close { return true }
            }
            previous = t
        }
        return false
    }

    /// `c` as it may stand in a `.bib` value: TeX's specials escaped.
    static func escapedText(_ c: Unicode.Scalar, inMath: Bool) -> String {
        switch c {
        case "&": return "\\&"
        case "%": return "\\%"
        case "#": return "\\#"
        case "\\": return "\\textbackslash{}"
        case "_": return inMath ? "_" : "\\_"
        case "^": return inMath ? "^" : "\\textasciicircum{}"
        case "<": return inMath ? "<" : "\\textless{}"
        case ">": return inMath ? ">" : "\\textgreater{}"
        case "|": return inMath ? "|" : "\\textbar{}"
        default: return String(c)
        }
    }

    /// Whether every `$` pairs up inside one brace group, no `$$` display
    /// math, and every command between a pair is a listed one.
    static func mathIsWellFormed(_ toks: [Token]) -> Bool {
        var depth = 0
        var openDepth: Int?
        var previousWasDollar = false
        for t in toks {
            switch t {
            case .open: depth += 1
            case .close:
                depth -= 1
                if let o = openDepth, depth < o { return false }
            case .dollar:
                if previousWasDollar { return false }
                if let o = openDepth {
                    if o != depth { return false }
                    openDepth = nil
                } else {
                    openDepth = depth
                }
            case .word(let w):
                if openDepth != nil, !mathCommands.contains(w), !textCommands.contains(w) { return false }
            case .symbol(let c):
                if openDepth != nil, !textSymbols.contains(c), !mathSymbols.contains(c) { return false }
            case .char: break
            }
            previousWasDollar = t == .dollar
        }
        return openDepth == nil
    }

    /// Title words with a capital after their first letter (`DNA`,
    /// `LaTeX`, `iPhone`, `COVID-19`, `3D`) wrapped in braces, outside math
    /// and braces. A title in capitals throughout is left alone.
    static func protectCapitals(_ title: String) -> String {
        let words = title.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
        let lettered = words.filter { $0.unicodeScalars.filter { $0.properties.isAlphabetic }.count >= 2 }
        let shouting = lettered.filter { w in !w.unicodeScalars.contains { $0.properties.isLowercase } }
        if lettered.count >= 3, shouting.count * 2 > lettered.count { return title }
        var out: [String] = []
        var depth = 0
        var inMath = false
        for w in words {
            let free = depth == 0 && !inMath
            var plain = true
            for t in tokens(w) {
                switch t {
                case .open: depth += 1; plain = false
                case .close: depth -= 1; plain = false
                case .dollar: inMath.toggle(); plain = false
                case .word: plain = false
                case .symbol(let c): if !"&%#_$".unicodeScalars.contains(c) { plain = false }
                case .char: break
                }
            }
            if free, plain, needsProtection(w) { out.append("{" + w + "}") } else { out.append(w) }
        }
        return out.joined(separator: " ")
    }

    static func needsProtection(_ word: String) -> Bool {
        var seenAlnum = false
        for c in word.unicodeScalars {
            if c.properties.isUppercase, seenAlnum { return true }
            if c.properties.isAlphabetic || (c >= "0" && c <= "9") { seenAlnum = true }
        }
        return false
    }

    // MARK: HTML in titles

    /// Tags converted to commands; any other tag is dropped, its text kept.
    static let htmlCommands: [String: String] = [
        "i": "\\emph{", "em": "\\emph{", "b": "\\textbf{", "strong": "\\textbf{", "sub": "\\textsubscript{",
        "sup": "\\textsuperscript{", "scp": "\\textsc{", "sc": "\\textsc{", "tt": "\\texttt{", "code": "\\texttt{",
    ]

    /// `text` with HTML tags converted or dropped (MathML reduced to its
    /// text), then entities decoded.
    static func html(_ text: String) -> String {
        guard text.contains("<") || text.contains("&") else { return text }
        let s = Array(text.unicodeScalars)
        var out = String.UnicodeScalarView()
        var stack: [String] = [] // open converted tags
        var mathDepth = 0
        var i = 0
        while i < s.count {
            if s[i] == "<", let (name, closing, selfClosing, end) = tag(s, at: i) {
                let local = name.split(separator: ":").last.map { $0.lowercased() } ?? name.lowercased()
                if local == "math" {
                    if selfClosing {} else if closing { mathDepth = max(0, mathDepth - 1) } else { mathDepth += 1 }
                } else if mathDepth == 0, let command = htmlCommands[local], !selfClosing {
                    if closing {
                        if let k = stack.lastIndex(of: local) {
                            for _ in k..<stack.count { out.append("}") }
                            stack.removeSubrange(k...)
                        }
                    } else {
                        out.append(contentsOf: command.unicodeScalars)
                        stack.append(local)
                    }
                }
                i = end
                continue
            }
            out.append(s[i])
            i += 1
        }
        for _ in stack { out.append("}") }
        return decodeEntities(String(out))
    }

    /// The tag at `i` (`<name …>`, `</name>`, `<name/>`): its name, whether
    /// it closes, whether it is self-closing, and the offset after `>`.
    static func tag(_ s: [Unicode.Scalar], at i: Int) -> (String, Bool, Bool, Int)? {
        var j = i + 1
        var closing = false
        if j < s.count, s[j] == "/" { closing = true; j += 1 }
        let nameStart = j
        while j < s.count, isASCIILetter(s[j]) || isDigit(s[j]) || s[j] == ":" || s[j] == "-" || s[j] == "." { j += 1 }
        guard j > nameStart, isASCIILetter(s[nameStart]) else { return nil }
        let name = string(s, nameStart, j)
        guard j < s.count, s[j] == ">" || s[j] == "/" || isSpace(s[j]) else { return nil }
        var quote: Unicode.Scalar?
        while j < s.count {
            let c = s[j]
            if let q = quote { if c == q { quote = nil } }
            else if c == "\"" || c == "'" { quote = c }
            else if c == "<" { return nil }
            else if c == ">" { break }
            j += 1
        }
        guard j < s.count else { return nil }
        let selfClosing = j > i && s[j - 1] == "/"
        return (name, closing, selfClosing, j + 1)
    }

    static let namedEntities: [String: String] = [
        "amp": "&", "lt": "<", "gt": ">", "quot": "\"", "apos": "'", "nbsp": "\u{00A0}", "ndash": "–", "mdash": "—",
        "hellip": "…", "lsquo": "‘", "rsquo": "’", "ldquo": "“", "rdquo": "”",
    ]

    /// `&amp;`, `&lt;`, `&#233;`, `&#xE9;`, … decoded; unknown ones kept.
    static func decodeEntities(_ text: String) -> String {
        guard text.contains("&") else { return text }
        var out = ""
        var rest = Substring(text)
        while let amp = rest.firstIndex(of: "&") {
            out += rest[..<amp]
            let after = rest[rest.index(after: amp)...]
            if let semi = after.prefix(12).firstIndex(of: ";") {
                let name = String(after[..<semi])
                var decoded: String?
                if name.hasPrefix("#x") || name.hasPrefix("#X"), let v = UInt32(name.dropFirst(2), radix: 16), let u = Unicode.Scalar(v) {
                    decoded = String(u)
                } else if name.hasPrefix("#"), let v = UInt32(name.dropFirst()), let u = Unicode.Scalar(v) {
                    decoded = String(u)
                } else {
                    decoded = namedEntities[name]
                }
                if let decoded {
                    out += decoded
                    rest = after[after.index(after: semi)...]
                    continue
                }
            }
            out += "&"
            rest = after
        }
        out += rest
        return out
    }

    // MARK: arXiv

    /// The entry for arXiv `id` from the API's Atom feed: `@misc` with the
    /// authors, title, year, `eprint`/`archiveprefix`/`primaryclass` as
    /// arXiv's own BibTeX export writes them, the DOI when arXiv knows one,
    /// and the abstract page as `url`.
    public static func arxivEntry(fromAtom data: Data, id: String) -> Swift.Result<Entry, Problem> {
        let reader = AtomReader()
        let parser = XMLParser(data: data)
        parser.shouldResolveExternalEntities = false
        parser.shouldProcessNamespaces = false
        parser.delegate = reader
        guard parser.parse(), reader.finished else { return .failure(.unreadable("arXiv's answer is not valid XML")) }
        guard let atom = reader.entries.first, reader.totalResults != 0 else { return .failure(.notFound("arXiv:\(id)")) }
        let atomID = atom.id ?? ""
        if atomID.contains("/api/errors") || (atom.title ?? "").trimmingCharacters(in: .whitespaces) == "Error" {
            return .failure(.notFound("arXiv:\(id)"))
        }
        // The abstract link names the paper: it must be the one asked for.
        let returned = atomID.range(of: "/abs/").map { String(atomID[$0.upperBound...]) }.flatMap { arxiv($0) }
        guard returned?.lowercased() == id.lowercased(), let rawTitle = atom.title, !collapseSpace(rawTitle).isEmpty else {
            return .failure(.notFound("arXiv:\(id)"))
        }
        var entry = Entry(type: "misc", key: nil, fields: [])
        do {
            let names = try atom.authors.map { try cleanText(collapseSpace($0), protectCase: false, neutralized: &entry.neutralized) }
                .filter { !$0.isEmpty }
            if !names.isEmpty { entry.fields.append(Field(name: "author", value: names.joined(separator: " and "))) }
            let title = try cleanText(collapseSpace(rawTitle), protectCase: true, neutralized: &entry.neutralized)
            entry.fields.append(Field(name: "title", value: title))
        } catch let refusal as Refusal {
            return .failure(.unsafe("the arXiv record \(refusal.why)"))
        } catch {
            return .failure(.unsafe("the arXiv record could not be checked"))
        }
        if let published = atom.published, published.range(of: "^[0-9]{4}", options: .regularExpression) != nil {
            entry.fields.append(Field(name: "year", value: String(published.prefix(4))))
        }
        entry.fields.append(Field(name: "eprint", value: id))
        entry.fields.append(Field(name: "archiveprefix", value: "arXiv"))
        if let c = atom.primaryCategory, c.range(of: "^[A-Za-z\\-]+(\\.[A-Za-z\\-]+)?$", options: .regularExpression) != nil {
            entry.fields.append(Field(name: "primaryclass", value: c))
        }
        if let d = atom.doi.map(collapseSpace), d.range(of: doiPattern, options: .regularExpression) != nil {
            entry.fields.append(Field(name: "doi", value: d))
        }
        entry.fields.append(Field(name: "url", value: "https://arxiv.org/abs/" + id))
        entry.fields.sort { fieldRank($0.name) < fieldRank($1.name) }
        return .success(entry)
    }

    /// Reads the entries of an arXiv API Atom feed.
    final class AtomReader: NSObject, XMLParserDelegate {
        struct AtomEntry {
            var id: String?
            var title: String?
            var published: String?
            var authors: [String] = []
            var doi: String?
            var primaryCategory: String?
        }

        var entries: [AtomEntry] = []
        var totalResults: Int?
        /// The feed element was closed (a cut-off answer is not read).
        var finished = false
        private var current: AtomEntry?
        private var path: [String] = []
        private var text = ""

        private static func local(_ name: String) -> String { name.split(separator: ":").last.map(String.init) ?? name }

        func parser(_ parser: XMLParser, didStartElement elementName: String, namespaceURI: String?, qualifiedName qName: String?,
                    attributes attributeDict: [String: String] = [:]) {
            let name = Self.local(elementName)
            path.append(name)
            text = ""
            if name == "entry" { current = AtomEntry() }
            if name == "primary_category", current != nil { current?.primaryCategory = attributeDict["term"] }
        }

        func parser(_ parser: XMLParser, foundCharacters string: String) { text += string }

        func parser(_ parser: XMLParser, didEndElement elementName: String, namespaceURI: String?, qualifiedName qName: String?) {
            let name = Self.local(elementName)
            let parent = path.count >= 2 ? path[path.count - 2] : ""
            if current != nil {
                switch (name, parent) {
                case ("id", "entry"): current?.id = text.trimmingCharacters(in: .whitespacesAndNewlines)
                case ("title", "entry"): current?.title = text
                case ("published", "entry"): current?.published = text.trimmingCharacters(in: .whitespacesAndNewlines)
                case ("name", "author"): current?.authors.append(text)
                case ("doi", "entry"): current?.doi = text.trimmingCharacters(in: .whitespacesAndNewlines)
                case ("entry", _):
                    if let c = current { entries.append(c) }
                    current = nil
                default: break
                }
            } else if name == "feed" {
                finished = true
            } else if name == "totalResults" {
                totalResults = Int(text.trimmingCharacters(in: .whitespacesAndNewlines))
            }
            if !path.isEmpty { path.removeLast() }
            text = ""
        }
    }
}
