import Foundation

/// Edit › Find in Project… (⇧⌘F) as pure logic: the query (match case,
/// whole word, regular expression), the search over a set of sources with a
/// cap and cancellation, each hit's line and preview, `$1` replacement
/// templates, and the validated, non-overlapping edits a Replace applies.
/// Foundation only: the Mac's panel (ProjectSearchPanel.swift) collects the
/// sources (open buffers first, then the project's text files on disk) and
/// applies the edits; everything decided here is tested headlessly
/// (Tests/EditorCoreSearchTests).
///
/// Every offset is UTF-16, as `NSString`, `NSRange` and the editor use.
/// Lines end at LF, CRLF or a lone CR (the editor's own line count).
public enum ProjectSearch {
    // MARK: query

    public struct Query: Equatable, Sendable {
        public var text: String
        public var matchCase: Bool
        public var wholeWord: Bool
        public var isRegex: Bool

        public init(text: String, matchCase: Bool = false, wholeWord: Bool = false, isRegex: Bool = false) {
            self.text = text
            self.matchCase = matchCase
            self.wholeWord = wholeWord
            self.isRegex = isRegex
        }
    }

    public enum QueryProblem: Error, Equatable, Sendable {
        /// Nothing to search for.
        case empty
        /// The regular expression does not compile; the reason as ICU gives it.
        case invalidPattern(String)

        public var message: String {
            switch self {
            case .empty: return "Type something to search for."
            case .invalidPattern(let why): return "Not a valid regular expression: \(why)"
            }
        }
    }

    /// Letters, marks, digits and `_` (Unicode-aware): what a whole-word
    /// match may not continue into.
    static let wordClass = "[\\p{L}\\p{M}\\p{N}_]"
    static let nonWordClass = "[^\\p{L}\\p{M}\\p{N}_]"

    /// A compiled query. Literal text is escaped, so it is always valid; a
    /// regular expression is compiled as typed first, so an error is the
    /// user's own and never one introduced by the whole-word wrapper.
    public struct Matcher {
        public let query: Query
        public let expression: NSRegularExpression

        public static func make(_ query: Query) -> Swift.Result<Matcher, QueryProblem> {
            guard !query.text.isEmpty else { return .failure(.empty) }
            var options: NSRegularExpression.Options = [.anchorsMatchLines]
            if !query.matchCase { options.insert(.caseInsensitive) }
            var core = query.isRegex ? query.text : NSRegularExpression.escapedPattern(for: query.text)
            if query.isRegex {
                do {
                    _ = try NSRegularExpression(pattern: core, options: options)
                } catch {
                    return .failure(.invalidPattern((error as NSError).localizedDescription))
                }
                // `\Q…` with no `\E` quotes to the end of the pattern, which
                // would swallow the wrapper below.
                if ProjectSearch.endsInsideQuote(core) { core += "\\E" }
            }
            let pattern = query.wholeWord ? ProjectSearch.wholeWordPattern(core) : core
            do {
                let expression = try NSRegularExpression(pattern: pattern, options: options)
                return .success(Matcher(query: query, expression: expression))
            } catch {
                return .failure(.invalidPattern((error as NSError).localizedDescription))
            }
        }
    }

    /// `core` matched only as a whole word: a match that starts with a word
    /// character may not follow one, and one that ends with a word character
    /// may not be followed by one (VS Code's rule, so `\label` and `{x}`
    /// still match). Non-capturing, so `$1` keeps meaning the user's group 1.
    static func wholeWordPattern(_ core: String) -> String {
        "(?:(?<!\(wordClass))|(?=\(nonWordClass)))(?:\(core))(?:(?!\(wordClass))|(?<=\(nonWordClass)))"
    }

    /// Whether `pattern` ends inside an unterminated `\Q` quote.
    static func endsInsideQuote(_ pattern: String) -> Bool {
        let u = Array(pattern.utf16)
        var i = 0
        var quoted = false
        while i < u.count {
            if u[i] == 0x5C, i + 1 < u.count { // `\`
                let next = u[i + 1]
                if quoted {
                    if next == 0x45 { quoted = false; i += 2; continue } // `\E`
                    i += 1
                    continue
                }
                if next == 0x51 { quoted = true } // `\Q`
                i += 2
                continue
            }
            i += 1
        }
        return quoted
    }

    // MARK: sources and results

    /// One text to search: an open buffer or a file read from disk.
    public struct Source: Equatable, Sendable {
        /// Project-relative path, as the app names documents.
        public var path: String
        public var text: String

        public init(path: String, text: String) {
            self.path = path
            self.text = text
        }
    }

    public struct Limits: Equatable, Sendable {
        /// Hits kept across all files; the search stops at the next one and
        /// says the list is truncated.
        public var maxHits: Int
        /// UTF-16 units of a line shown around a hit before it is elided.
        public var previewUTF16: Int

        public init(maxHits: Int = 2_000, previewUTF16: Int = 160) {
            self.maxHits = max(1, maxHits)
            self.previewUTF16 = max(16, previewUTF16)
        }
    }

    public struct Hit: Equatable, Hashable, Sendable, Identifiable {
        public var path: String
        /// The match, UTF-16 in the searched text.
        public var location: Int
        public var length: Int
        /// 1-based line of the match's start, and 1-based UTF-16 column.
        public var line: Int
        public var column: Int
        /// The line (elided with `…` when long) and the match inside it.
        public var preview: String
        public var previewMatchLocation: Int
        public var previewMatchLength: Int
        /// The whole match (index 0) and each capture group; nil for a group
        /// that did not take part. A replacement template expands from these.
        public var groups: [String?]

        public init(path: String, location: Int, length: Int, line: Int, column: Int, preview: String,
                    previewMatchLocation: Int, previewMatchLength: Int, groups: [String?]) {
            self.path = path
            self.location = location
            self.length = length
            self.line = line
            self.column = column
            self.preview = preview
            self.previewMatchLocation = previewMatchLocation
            self.previewMatchLength = previewMatchLength
            self.groups = groups
        }

        public var id: String { "\(path)#\(location):\(length)" }
        public var range: NSRange { NSRange(location: location, length: length) }
        public var matchedText: String { (groups.first ?? nil) ?? "" }

        /// What this hit becomes under `template`: the text itself in a
        /// literal search, `$1`/`$&` expanded in a regular-expression one.
        public func replacement(for template: String, isRegex: Bool) -> String {
            isRegex ? ProjectSearch.expand(template: template, groups: groups) : template
        }
    }

    public struct FileResult: Equatable, Sendable, Identifiable {
        public var path: String
        /// The text the hits were found in; a replace applies only to this
        /// exact text and skips the file when it has changed since.
        public var text: String
        public var hits: [Hit]

        public init(path: String, text: String, hits: [Hit]) {
            self.path = path
            self.text = text
            self.hits = hits
        }

        public var id: String { path }
    }

    public struct Results: Equatable, Sendable {
        public var query: Query
        /// Files with at least one hit, in source order.
        public var files: [FileResult]
        /// Sources searched (with or without hits).
        public var searchedFiles: Int
        /// More matches exist than the cap kept.
        public var truncated: Bool
        /// The search was cancelled before it finished.
        public var cancelled: Bool

        public init(query: Query, files: [FileResult] = [], searchedFiles: Int = 0, truncated: Bool = false, cancelled: Bool = false) {
            self.query = query
            self.files = files
            self.searchedFiles = searchedFiles
            self.truncated = truncated
            self.cancelled = cancelled
        }

        public var hitCount: Int { files.reduce(0) { $0 + $1.hits.count } }

        /// "12 matches in 3 files", with "first N shown" when capped.
        public var summary: String {
            let n = hitCount
            let f = files.count
            var s = n == 0 ? "No matches" : "\(n) match\(n == 1 ? "" : "es") in \(f) file\(f == 1 ? "" : "s")"
            if truncated { s = "First \(n) matches shown (more not listed) in \(f) file\(f == 1 ? "" : "s")" }
            if cancelled { s += " (search stopped)" }
            return s
        }
    }

    // MARK: search

    /// Searches `sources` in order. Stops at `limits.maxHits` (setting
    /// `truncated` only when a further match exists) or when `isCancelled`
    /// returns true; it is polled between files and while a file is matched.
    public static func search(_ sources: [Source], matcher: Matcher, limits: Limits = Limits(),
                              isCancelled: @escaping () -> Bool = { false }) -> Results {
        var results = Results(query: matcher.query)
        var kept = 0
        for source in sources {
            if isCancelled() { results.cancelled = true; break }
            if results.truncated { break }
            results.searchedFiles += 1
            let ns = NSString(string: source.text)
            var hits: [Hit] = []
            var starts: [Int]?
            var stopped = false
            var full = false
            matcher.expression.enumerateMatches(in: ns as String, options: [.reportProgress],
                                                range: NSRange(location: 0, length: ns.length)) { match, _, stop in
                if isCancelled() { stopped = true; stop.pointee = true; return }
                guard let match else { return }
                if kept >= limits.maxHits { full = true; stop.pointee = true; return }
                let lineStarts = starts ?? ProjectSearch.lineStarts(of: source.text)
                starts = lineStarts
                hits.append(ProjectSearch.hit(path: source.path, match: match, in: ns, lineStarts: lineStarts, limits: limits))
                kept += 1
            }
            if !hits.isEmpty { results.files.append(FileResult(path: source.path, text: source.text, hits: hits)) }
            if full { results.truncated = true }
            if stopped { results.cancelled = true; break }
        }
        return results
    }

    static func hit(path: String, match: NSTextCheckingResult, in ns: NSString, lineStarts: [Int], limits: Limits) -> Hit {
        let r = match.range
        var groups: [String?] = []
        for k in 0..<match.numberOfRanges {
            let g = match.range(at: k)
            groups.append(g.location == NSNotFound ? nil : ns.substring(with: g))
        }
        let lineIndex = ProjectSearch.lineIndex(of: r.location, in: lineStarts)
        let lineStart = lineStarts[lineIndex]
        let lineEnd = ProjectSearch.lineContentEnd(lineIndex: lineIndex, lineStarts: lineStarts, in: ns)
        let p = ProjectSearch.preview(of: r, lineStart: lineStart, lineEnd: lineEnd, in: ns, budget: limits.previewUTF16)
        return Hit(path: path, location: r.location, length: r.length, line: lineIndex + 1, column: r.location - lineStart + 1,
                   preview: p.text, previewMatchLocation: p.match.location, previewMatchLength: p.match.length, groups: groups)
    }

    // MARK: lines and previews

    /// UTF-16 offset of every line start: 0, then after each LF, CRLF or lone CR.
    public static func lineStarts(of text: String) -> [Int] {
        var starts = [0]
        var i = 0
        var previousCR = false
        for u in text.utf16 {
            if u == 0x0A {
                starts.append(i + 1)
                previousCR = false
            } else {
                if previousCR { starts.append(i) }
                previousCR = u == 0x0D
            }
            i += 1
        }
        if previousCR { starts.append(i) }
        return starts
    }

    /// Index into `lineStarts` of the line holding `utf16` (binary search).
    public static func lineIndex(of utf16: Int, in lineStarts: [Int]) -> Int {
        var lo = 0
        var hi = lineStarts.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if lineStarts[mid] <= utf16 { lo = mid + 1 } else { hi = mid }
        }
        return max(0, lo - 1)
    }

    /// Where line `lineIndex`'s text ends, before its terminator.
    static func lineContentEnd(lineIndex: Int, lineStarts: [Int], in ns: NSString) -> Int {
        let start = lineStarts[lineIndex]
        var end = lineIndex + 1 < lineStarts.count ? lineStarts[lineIndex + 1] : ns.length
        while end > start {
            let c = ns.character(at: end - 1)
            guard c == 0x0A || c == 0x0D else { break }
            end -= 1
        }
        return end
    }

    /// The line around `match`, at most about `budget` units, cut on
    /// composed-character boundaries and marked with `…` where cut, with
    /// leading indentation dropped; the match's place in it (clipped to the
    /// line: a match that runs into the next line shows its first part).
    static func preview(of match: NSRange, lineStart: Int, lineEnd: Int, in ns: NSString, budget: Int) -> (text: String, match: NSRange) {
        let matchStart = min(max(match.location, lineStart), lineEnd)
        let matchEnd = min(max(NSMaxRange(match), matchStart), lineEnd)
        var start = lineStart
        var end = lineEnd
        if lineEnd - lineStart > budget {
            start = max(lineStart, matchStart - budget / 4)
            end = min(lineEnd, max(start + budget, matchEnd))
            if end - start > budget { end = min(lineEnd, start + budget) }
            if end > start {
                let whole = ns.rangeOfComposedCharacterSequences(for: NSRange(location: start, length: end - start))
                start = max(lineStart, whole.location)
                end = min(lineEnd, NSMaxRange(whole))
            }
        }
        // Indentation before the match is noise in a result row.
        while start < matchStart {
            let c = ns.character(at: start)
            guard c == 0x20 || c == 0x09 else { break }
            start += 1
        }
        let prefix = start > lineStart && !isBlank(ns, from: lineStart, to: start) ? "…" : ""
        let suffix = end < lineEnd ? "…" : ""
        let body = ns.substring(with: NSRange(location: start, length: max(0, end - start)))
        let shownStart = min(max(matchStart, start), end)
        let shownEnd = min(max(matchEnd, shownStart), end)
        let offset = (prefix as NSString).length
        return (prefix + body + suffix, NSRange(location: shownStart - start + offset, length: shownEnd - shownStart))
    }

    private static func isBlank(_ ns: NSString, from: Int, to: Int) -> Bool {
        var i = from
        while i < to {
            let c = ns.character(at: i)
            if c != 0x20 && c != 0x09 { return false }
            i += 1
        }
        return true
    }

    // MARK: replacement templates

    /// Expands a replacement template against a match's groups (JavaScript /
    /// VS Code rules): `$$` is `$`, `$&` and `$0` the whole match, `$n` /
    /// `$nn` capture group n (two digits when that group exists, else one);
    /// a group that did not take part is empty. Any other `$`, and every
    /// backslash, is literal — LaTeX replacements are full of backslashes.
    public static func expand(template: String, groups: [String?]) -> String {
        let s = Array(template.unicodeScalars)
        var out = String.UnicodeScalarView()
        func append(_ text: String?) { if let text { out.append(contentsOf: text.unicodeScalars) } }
        func digit(_ c: Unicode.Scalar) -> Int? {
            let v = Int(c.value)
            return v >= 0x30 && v <= 0x39 ? v - 0x30 : nil
        }
        var i = 0
        while i < s.count {
            let c = s[i]
            if c == "$", i + 1 < s.count {
                let next = s[i + 1]
                if next == "$" { out.append("$"); i += 2; continue }
                if next == "&" { append(groups.first ?? nil); i += 2; continue }
                if let d1 = digit(next) {
                    if i + 2 < s.count, let d2 = digit(s[i + 2]), d1 * 10 + d2 < groups.count {
                        append(groups[d1 * 10 + d2])
                        i += 3
                        continue
                    }
                    if d1 < groups.count {
                        append(groups[d1])
                        i += 2
                        continue
                    }
                }
            }
            out.append(c)
            i += 1
        }
        return String(out)
    }

    // MARK: edits

    /// One replacement in a text: `length` UTF-16 units at `location` become `text`.
    public struct Edit: Equatable, Hashable, Sendable {
        public var location: Int
        public var length: Int
        public var text: String

        public init(location: Int, length: Int, text: String) {
            self.location = location
            self.length = length
            self.text = text
        }

        public var range: NSRange { NSRange(location: location, length: length) }
    }

    /// The edits of one file, planned on `text`. Built through `make`, so
    /// the edits are sorted, inside the text, never overlapping (two
    /// insertions at one place are refused too) and never split a
    /// surrogate pair.
    public struct FileEdits: Equatable, Sendable {
        public var path: String
        public var text: String
        public private(set) var edits: [Edit]

        /// Nil when an edit is out of bounds, overlaps another or cuts a
        /// surrogate pair in half.
        public static func make(path: String, text: String, edits: [Edit]) -> FileEdits? {
            let ns = NSString(string: text)
            let sorted = edits.sorted { $0.location != $1.location ? $0.location < $1.location : $0.length < $1.length }
            var previousEnd = 0
            var previousWasInsertionAt: Int?
            for e in sorted {
                guard e.location >= 0, e.length >= 0, e.location + e.length <= ns.length else { return nil }
                guard e.location >= previousEnd else { return nil }
                if e.length == 0 {
                    if previousWasInsertionAt == e.location { return nil }
                    previousWasInsertionAt = e.location
                } else {
                    previousWasInsertionAt = nil
                }
                if splitsSurrogatePair(ns, at: e.location) || splitsSurrogatePair(ns, at: e.location + e.length) { return nil }
                previousEnd = e.location + e.length
            }
            return FileEdits(path: path, text: text, edits: sorted)
        }

        private init(path: String, text: String, edits: [Edit]) {
            self.path = path
            self.text = text
            self.edits = edits
        }

        /// The single grouped edit (first edit through last) that applies
        /// every edit as one undoable replacement of `text`.
        public func grouped() -> (range: NSRange, text: String)? {
            guard let first = edits.first, let last = edits.last else { return nil }
            let ns = NSString(string: text)
            let spanEnd = last.location + last.length
            var out = ""
            var cursor = first.location
            for e in edits {
                out += ns.substring(with: NSRange(location: cursor, length: e.location - cursor))
                out += e.text
                cursor = e.location + e.length
            }
            return (NSRange(location: first.location, length: spanEnd - first.location), out)
        }

        /// The edits that turn `applied()` back into `text`. Replacements
        /// that touch are one edit in it (two deletions side by side would
        /// be two insertions at one place).
        public var inverse: FileEdits {
            let ns = text as NSString
            var out: [Edit] = [], shift = 0
            for e in edits {
                let old = ns.substring(with: e.range), at = e.location + shift, length = (e.text as NSString).length
                if let last = out.last, last.location + last.length == at {
                    out[out.count - 1] = Edit(location: last.location, length: last.length + length, text: last.text + old)
                } else {
                    out.append(Edit(location: at, length: length, text: old))
                }
                shift += length - e.length
            }
            return FileEdits(path: path, text: applied(), edits: out)
        }

        /// `text` with every edit applied.
        public func applied() -> String {
            guard let g = grouped() else { return text }
            return NSString(string: text).replacingCharacters(in: g.range, with: g.text)
        }

        /// `caret` (UTF-16, before the edits) afterwards: moved by the length
        /// change of each edit before it; inside a replaced span, at the same
        /// offset in the new text (clamped); at an insertion, after it.
        public func caretAfter(_ caret: Int) -> Int {
            var shift = 0
            for e in edits {
                let newLength = (e.text as NSString).length
                if caret < e.location { break }
                if e.length > 0, caret < e.location + e.length {
                    return e.location + shift + min(caret - e.location, newLength)
                }
                shift += newLength - e.length
            }
            return caret + shift
        }
    }

    static func splitsSurrogatePair(_ ns: NSString, at offset: Int) -> Bool {
        guard offset > 0, offset < ns.length else { return false }
        let before = ns.character(at: offset - 1)
        let after = ns.character(at: offset)
        return (0xD800...0xDBFF).contains(before) && (0xDC00...0xDFFF).contains(after)
    }

    /// The Replace plan: for every file with a chosen hit, the edits turning
    /// each chosen hit into its replacement. A hit whose replacement equals
    /// its text is left out (no edit, no undo step); a file left with no
    /// edits is left out.
    public static func replacements(in results: Results, template: String, isChosen: (Hit) -> Bool) -> [FileEdits] {
        var out: [FileEdits] = []
        for file in results.files {
            var edits: [Edit] = []
            for hit in file.hits where isChosen(hit) {
                let new = hit.replacement(for: template, isRegex: results.query.isRegex)
                if new.utf16.elementsEqual(hit.matchedText.utf16) { continue } // exact, not canonical equivalence
                edits.append(Edit(location: hit.location, length: hit.length, text: new))
            }
            guard !edits.isEmpty, let planned = FileEdits.make(path: file.path, text: file.text, edits: edits) else { continue }
            out.append(planned)
        }
        return out
    }

    // MARK: which files

    /// Extensions searched on disk: TeX sources, class/package files and
    /// bibliography sources. Generated files (`.aux`, `.bbl`, `.log`, …)
    /// are not sources; an open document is searched whatever its extension.
    public static let sourceExtensions: Set<String> = [
        "tex", "ltx", "sty", "cls", "clo", "def", "cfg", "fd", "dtx", "ins", "bib", "bst", "bbx", "cbx", "lbx", "dbx",
    ]

    /// Whether `path`'s extension (case-insensitively) is a searched source.
    public static func isSearchedSource(_ path: String) -> Bool {
        sourceExtensions.contains((path as NSString).pathExtension.lowercased())
    }
}
