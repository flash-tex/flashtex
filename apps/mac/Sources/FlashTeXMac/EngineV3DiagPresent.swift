import Foundation
import FlashTeXDisplayListV3
import FlashTeXProtocol

/// How the new engine's diagnostics read in the Problems panel and the error
/// lens (lane DIAG-PARITY): a short headline, rows that say the same thing
/// once, box warnings on the exact text of their line, and the definition
/// of the macro an error happened in. All of it is presentation of what the
/// host sent and the texts the compile read: the engine's output (and the
/// DIAGs themselves) are untouched. Pure.
enum EngineV3DiagPresent {
    // MARK: Quotes

    /// `s` with TeX's quoting (`name' and ``name'') as ordinary quotation
    /// marks, for the screen and VoiceOver only: matching, search and Copy
    /// keep TeX's text. A backquote that quotes nothing (\catcode`\@, \`e)
    /// stays. Bytes, not a regular expression: the inline messages ask at every key.
    static func plainQuotes(_ s: String) -> String {
        let open = UInt8(ascii: "`"), close = UInt8(ascii: "'")
        guard s.utf8.contains(open) else { return s }
        let b = Array(s.utf8)
        func isWord(_ i: Int) -> Bool {
            guard b.indices.contains(i) else { return false }
            return UInt8(ascii: "a") ... UInt8(ascii: "z") ~= b[i] | 0x20 || UInt8(ascii: "0") ... UInt8(ascii: "9") ~= b[i]
        }
        var out: [UInt8] = []
        var i = 0
        while i < b.count {
            let width = b[i] == open ? (i + 1 < b.count && b[i + 1] == open ? 2 : 1) : 0
            if width > 0, !isWord(i - 1), i == 0 || b[i - 1] != UInt8(ascii: "\\") {
                // The first closing quote that is not an apostrophe, on this line.
                var end = i + width
                while end < b.count, b[end] != open, b[end] != UInt8(ascii: "\n"),
                      b[end] != close || isWord(end + width) || (width == 2 && !(end + 1 < b.count && b[end + 1] == close)) { end += 1 }
                if end < b.count, b[end] == close, end > i + width {
                    out += "\u{201C}".utf8
                    out += b[(i + width) ..< end]
                    out += "\u{201D}".utf8
                    i = end + width
                    continue
                }
            }
            out.append(b[i])
            i += 1
        }
        return String(decoding: out, as: UTF8.self)
    }

    // MARK: Headline

    /// The row's headline: TeX's message without the parts the row already
    /// shows (the "LaTeX Warning:" family prefix, "on input line N", the
    /// final period). A box warning is its kind alone ("Overfull \hbox"), so
    /// fifty of them group into one row; its amount is a note (`boxNote`).
    static func headline(code: String, message: String) -> String {
        if let kind = boxKind(code) { return kind }
        var s = message
        for p in ["LaTeX Error: ", "LaTeX3 Error: ", "LaTeX Warning: ", "LaTeX Font Warning: "] where s.hasPrefix(p) {
            s.removeFirst(p.count)
            break
        }
        // "Package hyperref Warning: x" / "Class beamer Error: x" -> "hyperref: x"
        // (Each regular expression only where its text can match: a long
        // book's thousands of rows made these most of a compile's reply, EDITOR-FREEZE.)
        if s.hasPrefix("Package ") || s.hasPrefix("Class "),
           let r = s.range(of: #"^(Package|Class) [^ ]+ (Warning|Error): "#, options: .regularExpression) {
            let name = s[r].split(separator: " ")[1]
            s = "\(name): " + s[r.upperBound...]
        }
        if s.contains("on input line") {
            s = s.replacingOccurrences(of: #"\s*on input line \d+"#, with: "", options: .regularExpression)
        }
        if Self.mayCollapseSpace(s) { s = s.replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression) }
        s = trimmedEnd(s)
        return s.isEmpty ? message : s
    }

    /// The headline of a package's message that starts on its second line, as
    /// fontspec's do ("Package fontspec Error: " and the text below it), which
    /// was "fontspec" alone: the package and the first sentence. nil for any other.
    static func packageHeadline(_ headline: String, code: String, detail: String?) -> String? {
        guard code.hasPrefix("package/") || code.hasPrefix("class/"), !headline.contains(" "),
              let text = detail.flatMap(EngineV3Explain.plainDetail)?.split(whereSeparator: \.isWhitespace).joined(separator: " "), !text.isEmpty else { return nil }
        let end = [";", ". "].compactMap { text.range(of: $0)?.lowerBound }.min() ?? text.endIndex
        return "\(headline): \(trimmedEnd(String(text[..<end])))"
    }

    /// `s` without the full stop or colon it ends in: a row is a title, and
    /// LaTeX puts a colon before a second line the row does not show ("The
    /// font size command \normalsize is not defined:"). One that belongs to a
    /// command stays (`\right.`, expl3's `\group_begin:`).
    static func trimmedEnd(_ s: String) -> String {
        var s = s
        while let last = s.last, last == "." || last == ":" || last == " ", !s.hasSuffix("..."), !s.hasSuffix("\\right.") {
            if last == ":", s[(s.lastIndex(of: " ") ?? s.startIndex)...].contains("\\") { break }
            s.removeLast()
        }
        return s
    }

    /// The headline of TeX's "Undefined control sequence": the command, so
    /// that two misspelt commands are two rows, each with its own places.
    static func undefinedHeadline(_ name: String?) -> String { name.map { "Undefined command \($0)" } ?? "Undefined command" }

    /// Whether `\s+` → " " could change `s`: a white space other than a lone
    /// " " (Unicode's White_Space, a superset of the expression's `\s`).
    static func mayCollapseSpace(_ s: String) -> Bool {
        var previous = false
        for u in s.unicodeScalars {
            let space = u.properties.isWhitespace
            if space, u != " " || previous { return true }
            previous = space
        }
        return false
    }

    /// "Overfull \hbox" for `tex/overfull-hbox` (and the other three), else nil.
    static func boxKind(_ code: String) -> String? {
        switch code {
        case "tex/overfull-hbox": return "Overfull \\hbox"
        case "tex/underfull-hbox": return "Underfull \\hbox"
        case "tex/overfull-vbox": return "Overfull \\vbox"
        case "tex/underfull-vbox": return "Underfull \\vbox"
        default: return nil
        }
    }

    /// "Overfull \hbox (7.77853pt too wide) in paragraph at lines 7--8" ->
    /// "7.78pt too wide, in the paragraph at lines 7–8".
    static func boxNote(_ message: String) -> String? {
        guard let open = message.firstIndex(of: "("), let close = message[open...].firstIndex(of: ")") else { return nil }
        var amount = String(message[message.index(after: open) ..< close])
        if let r = amount.range(of: #"^-?[0-9]+\.[0-9]+"#, options: .regularExpression), let v = Double(amount[r]) {
            amount = String(format: "%.2f", v) + amount[r.upperBound...]
        }
        let rest = message[message.index(after: close)...].trimmingCharacters(in: .whitespaces)
            .replacingOccurrences(of: "--", with: "–")
            .replacingOccurrences(of: "in paragraph", with: "in the paragraph")
            .replacingOccurrences(of: "in alignment", with: "in the alignment")
            .replacingOccurrences(of: "has occurred while \\output is active", with: "while a page was being output")
        return rest.isEmpty ? amount : "\(amount), \(rest)"
    }

    // MARK: Rows that say the same thing once

    /// Rows that fold into another row (index -> the row it folds into):
    /// * LaTeX's end-of-run summaries ("There were undefined references")
    ///   when a row of their kind is listed;
    /// * the stop reports ("Emergency stop", "==> Fatal error occurred")
    ///   into the error that caused them (the nearest earlier row that stays
    ///   an error), which gains the explanation that pdfLaTeX stops there;
    ///   with no such cause, the second stop report into the first;
    /// * a missing image's warning into its error: graphicx reports the
    ///   file twice at the same line, once from LaTeX and once from the driver;
    /// * a warning identical to an earlier one (same code, message and
    ///   place). An error never does: pdfLaTeX reports each one.
    /// `kept`: the errors that stay errors (EngineV3ErrorPolicy).
    static func folds(_ diags: [DL3Diag], kept: Set<Int>) -> [Int: Int] {
        let summaries: [String: [String]] = [
            "latex/there-were-undefined-references": ["latex/undefined-reference", "latex/undefined-citation"],
            "package/natbib/there-were-undefined-citations": ["package/natbib/undefined-citation"],
            "latex/there-were-multiply-defined-labels": ["latex/multiply-defined-label"],
            "latex-font/some-font-shapes-were-not-available-defaults-substituted": ["latex-font/font-shape-undefined"],
        ]
        // Same severity, code, message and place: a struct key, not a joined
        // string (one allocation per diagnostic: most of a DONE's recount
        // for a long book's warnings).
        struct Key: Hashable { var severity: String?, code: String, message: String, file: String?, line: Int?, col: Int? }
        var into: [Int: Int] = [:]
        var seen: [Key: Int] = [:]
        struct Missing: Hashable { var name: String, file: String?, line: Int? }
        var missing: [Missing: Int] = [:]
        var firstStop: Int?
        for (i, d) in diags.enumerated() {
            if let kinds = summaries[d.code], let t = diags.indices.first(where: { kinds.contains(diags[$0].code) }) {
                into[i] = t
                continue
            }
            if isStop(d.code) {
                if let cause = (0 ..< i).reversed().first(where: { into[$0] == nil && kept.contains($0) && diags[$0].severity == "error" && !isStop(diags[$0].code) }) {
                    into[i] = cause
                    continue
                }
                if let f = firstStop { into[i] = f; continue }
                firstStop = i
            }
            if d.code.contains("not-found"), let name = EngineV3Explain.missingFile(d.message) {
                let key = Missing(name: name, file: d.file, line: d.line)
                if let f = missing[key], diags[f].severity != d.severity {
                    let (error, warning) = d.severity == "error" ? (i, f) : (f, i)
                    into[warning] = error
                    missing[key] = error
                    if warning == i { continue }
                } else if missing[key] == nil { missing[key] = i }
            }
            let key = Key(severity: d.severity ?? "", code: d.code, message: d.message, file: d.file ?? "",
                          line: d.line, col: d.col)
            if let f = seen[key] {
                if d.severity != "error" { into[i] = f }
            } else { seen[key] = i }
        }
        // A folded warning that others had folded into takes them along.
        for (i, target) in into {
            var root = target
            while let next = into[root] { root = next }
            into[i] = root
        }
        return into
    }

    /// An emergency stop because the file ended: TeX says so only in the
    /// stop's help, "*** (job aborted, no legal \end found)".
    static func endedEarly(_ d: DL3Diag) -> Bool {
        d.code == "tex/emergency-stop" && (d.help + [d.detail ?? ""]).contains { $0.contains("no legal \\end found") }
    }

    static func isStop(_ code: String) -> Bool { code == "tex/emergency-stop" || code == "tex/fatal-error-no-output" }

    // MARK: Lexical facts of the project (the texts the compile read)

    /// A place in one of the texts.
    struct Site: Equatable {
        var path: String
        var start: Int, end: Int
        var line: Int
        var source: RuntimeV1.SourceRange { .init(path: path, startByte: start, endByte: end) }
        var label: String { "\(path):\(line)" }
    }

    /// Every match of `pattern` in `texts` (paths in order), as sites of the
    /// whole match or of `group`.
    static func matches(_ pattern: String, in texts: [String: String], group: Int = 0) -> [Site] {
        guard let re = try? NSRegularExpression(pattern: pattern) else { return [] }
        var out: [Site] = []
        for path in texts.keys.sorted() {
            guard let text = texts[path] else { continue }
            let ns = text as NSString
            // Matches come in order: bytes and lines are counted from the last one.
            var at = 0, bytes = 0, line = 1
            for m in re.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
                let r = m.range(at: group)
                guard r.location != NSNotFound, r.location >= at, !inComment(ns, at: r.location) else { continue }
                let gap = ns.substring(with: NSRange(location: at, length: r.location - at))
                bytes += gap.utf8.count
                line += gap.utf8.reduce(0) { $1 == 0x0A ? $0 + 1 : $0 }
                at = r.location
                let len = ns.substring(with: r).utf8.count
                out.append(Site(path: path, start: bytes, end: bytes + len, line: line))
            }
        }
        return out
    }

    /// Whether UTF-16 offset `at` is after an unescaped `%` on its line.
    static func inComment(_ ns: NSString, at: Int) -> Bool {
        var i = at - 1
        while i >= 0 {
            let c = ns.character(at: i)
            if c == 0x0A { return false }
            if c == 0x25 { // %
                var k = i - 1, slashes = 0
                while k >= 0, ns.character(at: k) == 0x5C { slashes += 1; k -= 1 }
                if slashes % 2 == 0 { return true }
            }
            i -= 1
        }
        return false
    }

    /// The keys of every `\label{…}` in the texts.
    static func labels(in texts: [String: String]) -> [String] {
        Array(Set(matches(#"\\label\s*\{([^{}\s]+)\}"#, in: texts, group: 1).compactMap { text(of: $0, in: texts) })).sorted()
    }

    /// Every `\label{key}` of the texts by key, each site the whole command,
    /// in the order `matches` gives: for a key without `}`, the sites
    /// `matches(#"\\label\s*\{"# + key + #"\}"#, in: texts)` finds, from one
    /// search of the texts for all keys.
    static func labelSites(in texts: [String: String]) -> [String: [Site]] {
        var out: [String: [Site]] = [:]
        for s in matches(#"\\label\s*\{[^}]*\}"#, in: texts) {
            guard let whole = text(of: s, in: texts), let open = whole.firstIndex(of: "{") else { continue }
            out[String(whole[whole.index(after: open) ..< whole.index(before: whole.endIndex)]), default: []].append(s)
        }
        return out
    }

    /// The citation keys of the texts: `\bibitem{…}` and `.bib` entries.
    static func citeKeys(in texts: [String: String]) -> [String] {
        let items = matches(#"\\bibitem\s*(?:\[[^\]]*\])?\s*\{([^{}\s]+)\}"#, in: texts, group: 1)
        let bib = matches(#"@[A-Za-z]+\s*[{(]\s*([^,\s{}()]+)\s*,"#, in: texts.filter { $0.key.hasSuffix(".bib") }, group: 1)
        return Array(Set((items + bib).compactMap { text(of: $0, in: texts) })).sorted()
    }

    static func text(of s: Site, in texts: [String: String]) -> String? { texts[s.path]?.utf8Slice(s.start, s.end) }

    /// `\X` where `name` (as TeX prints a macro: `\note`, `\note `) is
    /// defined in the project: one `\newcommand`-family, `\def`-family or
    /// xparse definition of it, or (for an environment's `\X` / `\endX`) one
    /// `\newenvironment{X}`. Nil when there is none or more than one.
    ///
    /// `near`: where the engine says the definition was made (the trace's
    /// `def`: the file and the line TeX was reading, #1593). Then the
    /// definition is the last one of `name` in that file starting on or
    /// before that line (a `\newcommand` is made when its arguments have
    /// been read, so the line may be its last), however many the project
    /// has; nil when that file has none there.
    static func definition(of name: String, in texts: [String: String],
                           near: (path: String, line: Int)? = nil) -> (site: Site, body: Range<Int>?)? {
        if let near {
            guard let text = texts[near.path] else { return nil }
            return definitions(of: name, in: [near.path: text])
                .filter { $0.site.line <= near.line }
                .max { $0.site.start < $1.site.start }
                .map { ($0.site, body(in: text, after: $0.site.end, groups: $0.environment ? 2 : 1)) }
        }
        let all = definitions(of: name, in: texts)
        guard all.count == 1, let one = all.first, let text = texts[one.site.path] else { return nil }
        return (one.site, body(in: text, after: one.site.end, groups: one.environment ? 2 : 1))
    }

    /// Every project definition of `name` (see `definition(of:in:near:)`):
    /// commands and `\def`s, else environments.
    private static func definitions(of name: String, in texts: [String: String]) -> [(site: Site, environment: Bool)] {
        let cs = name.trimmingCharacters(in: .whitespaces)
        guard cs.hasPrefix("\\"), cs.count > 1, !cs.contains("@") else { return [] }
        let bare = NSRegularExpression.escapedPattern(for: String(cs.dropFirst()))
        let command = #"\\(?:(?:re)?newcommand|providecommand|DeclareRobustCommand|(?:New|Renew|Provide|Declare)DocumentCommand)\*?\s*\{?\s*(\\"# + bare + #")(?![A-Za-z@])"#
        let def = #"\\[gex]?def\s*(\\"# + bare + #")(?![A-Za-z@])"#
        let sites = matches(command, in: texts, group: 1) + matches(def, in: texts, group: 1)
        if !sites.isEmpty { return sites.map { ($0, false) } }
        let env = cs.hasPrefix("\\end") && cs.count > 4 ? String(cs.dropFirst(4)) : String(cs.dropFirst())
        let pattern = #"\\(?:(?:re)?newenvironment|(?:New|Renew|Provide)DocumentEnvironment)\*?\s*\{("# + NSRegularExpression.escapedPattern(for: env) + #")\}"#
        return matches(pattern, in: texts, group: 1).map { ($0, true) }
    }

    /// The byte range of a definition's body after `from`: optional `[…]`
    /// arguments and a `\def`'s parameter text skipped, then `groups`
    /// balanced `{…}` groups (an environment has two). Nil when unbalanced.
    static func body(in text: String, after from: Int, groups: Int) -> Range<Int>? {
        let b = Array(text.utf8)
        var i = from
        if i < b.count, b[i] == UInt8(ascii: "}") { i += 1 } // `\newcommand{\x}`
        func skipSpace() { while i < b.count, b[i] == 0x20 || b[i] == 0x0A || b[i] == 0x09 || b[i] == 0x0D { i += 1 } }
        func group() -> Range<Int>? {
            guard i < b.count, b[i] == UInt8(ascii: "{") else { return nil }
            let start = i
            var depth = 0
            while i < b.count {
                switch b[i] {
                case UInt8(ascii: "\\"): i += 1
                case UInt8(ascii: "{"): depth += 1
                case UInt8(ascii: "}"):
                    depth -= 1
                    if depth == 0 { i += 1; return start ..< i }
                default: break
                }
                i += 1
            }
            return nil
        }
        skipSpace()
        while i < b.count, b[i] == UInt8(ascii: "[") {
            guard let close = b[i...].firstIndex(of: UInt8(ascii: "]")) else { return nil }
            i = close + 1
            skipSpace()
        }
        // A `\def`'s parameter text (`#1#2`, delimiters) up to its body, within the line.
        while i < b.count, b[i] != UInt8(ascii: "{"), b[i] != 0x0A { i += 1 }
        guard let first = group() else { return nil }
        var range = first
        for _ in 1 ..< max(groups, 1) {
            skipSpace()
            guard let next = group() else { break }
            range = range.lowerBound ..< next.upperBound
        }
        return range
    }

    /// The last control word of `before` (what TeX had read of a level): the
    /// name TeX reports as undefined when that level is the innermost.
    static func lastControlWord(_ before: String) -> String? {
        let t = before.trimmingCharacters(in: .whitespaces)
        guard let slash = t.lastIndex(of: "\\") else { return nil }
        let cs = String(t[slash...])
        guard cs.count > 1, cs.dropFirst().allSatisfy({ $0.isASCII && $0.isLetter }) else { return nil }
        return cs
    }

    /// The one occurrence of control word `cs` in `range` of `path`'s text.
    static func occurrence(of cs: String, in range: Range<Int>, path: String, texts: [String: String]) -> Site? {
        guard let text = texts[path], let slice = text.utf8Slice(range.lowerBound, range.upperBound) else { return nil }
        let found = matches(NSRegularExpression.escapedPattern(for: cs) + "(?![A-Za-z])", in: [path: slice])
        guard found.count == 1, let f = found.first else { return nil }
        let before = text.utf8Slice(0, range.lowerBound + f.start) ?? ""
        return Site(path: path, start: range.lowerBound + f.start, end: range.lowerBound + f.end,
                    line: before.reduce(1) { $1 == "\n" ? $0 + 1 : $0 })
    }

    /// Where `\usepackage{…}` goes: the start of the `\begin{document}` line
    /// of the text that has one (the row's own first).
    static func preambleEnd(prefer path: String?, texts: [String: String]) -> (path: String, at: Int, eol: String)? {
        let sites = matches(#"(?m)^[ \t]*\\begin\s*\{document\}"#, in: texts)
        guard let s = sites.first(where: { $0.path == path }) ?? (sites.count == 1 ? sites.first : nil), let text = texts[s.path] else { return nil }
        return (s.path, s.start, text.contains("\r\n") ? "\r\n" : "\n")
    }
}
