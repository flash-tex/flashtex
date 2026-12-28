import FlashTeXDisplayListV3
import FlashTeXProtocol
import Foundation

/// Where the mistake behind a TeX message is, when that is not where TeX
/// noticed it. TeX reports an unclosed `$` at the blank line after it, a
/// missing `\end` at `\end{document}`, a wrong font name at the command on the
/// next line, and a problem in the bibliography inside the `.bbl` it made.
/// The row then goes to the text to look at, with words for what is wrong
/// there. Decided from TeX's message and the texts the compile read; with any
/// doubt the row stays where TeX put it. Pure.
enum EngineV3Mistake {
    /// What the texts say about one row.
    struct Found {
        /// The text to look at; nil: TeX's place is right.
        var source: RuntimeV1.SourceRange?
        /// The first note, in place of `EngineV3Explain.explanation`; nil keeps that one.
        var note: String?
    }

    /// `row` moved to the mistake behind it. `row` has its explanation and fix
    /// already (`EngineV3Explain.apply`), made at TeX's place. `text`: a project
    /// file's text by path; `project`: the open texts and the chapters they
    /// input, asked for only by a message that names no file.
    static func apply(_ row: RuntimeV1.Diagnostic, code: String, message: String, detail: String? = nil,
                      text: (String) -> String?, project: () -> [String: String]) -> RuntimeV1.Diagnostic {
        guard let found = find(row, code: code, message: message, detail: detail, text: text, project: project) else { return row }
        var d = row
        if let source = found.source {
            d.source = source
            if let i = d.labels?.firstIndex(where: \.primary) { d.labels?[i].source = source }
        }
        if let note = found.note {
            if let old = EngineV3Explain.explanation(code: code, message: message), d.notes?.first == old { d.notes?.removeFirst() }
            d.notes = [note] + (d.notes ?? [])
            if d.help?.replacement == nil { d.help = nil } // (TeX's own words for it)
        }
        return d
    }

    private static func find(_ row: RuntimeV1.Diagnostic, code: String, message: String, detail: String?,
                             text: (String) -> String?, project: () -> [String: String]) -> Found? {
        if code == "latex/environment-mismatch" { return mismatch(row, message: message, text: text, project: project) }
        if code.hasPrefix("latex/unused-global-option") { return unusedOption(message, project: project) }
        if code == "tex/emergency-stop", row.source == nil { return noEnd(row, project: project) }
        guard let at = row.source, let source = text(at.path) else { return nil }
        let marked = source.utf8Slice(at.startByte, at.endByte) ?? ""
        if code.hasPrefix("tex/"), let dollar = dollarInFormula(marked, at: at, in: source) { return dollar }
        switch code {
        case "tex/missing-dollar", "tex/display-math-should-end-with-dollars":
            return math(marked, at: at, in: source)
        case "tex/paragraph-ended-before-argument-complete":
            let open = openAtEnd(of: source, from: paragraphStart(source, before: at.startByte), to: at.startByte)
            guard let brace = open.brace else { return open.math == nil ? nil : math(marked, at: at, in: source) }
            return Found(source: .init(path: at.path, startByte: brace, endByte: brace + 1), note: unclosedBrace(source, at: brace))
        case "tex/file-ended-while-scanning":
            return marked == "{" ? Found(note: unclosedBrace(source, at: at.startByte)) : nil
        case "latex/lonely-item":
            // TeX has read on to the letter after `\item`.
            let before = Array(source.utf8.prefix(at.startByte)), item = Array("\\item".utf8)
            let end = (before.lastIndex { $0 != 0x20 && $0 != 0x0A && $0 != 0x0D && $0 != 0x09 } ?? -1) + 1
            guard before[..<end].suffix(item.count).elementsEqual(item) else { return nil }
            return Found(source: .init(path: at.path, startByte: end - item.count, endByte: end))
        case "latex/command-invalid-in-math-mode":
            return openAtEnd(of: source, from: paragraphStart(source, before: at.startByte), to: at.startByte).math == nil ? nil : math(marked, at: at, in: source)
        case "tex/misplaced" where message.contains("\\noalign") && marked.hasPrefix("\\") && !marked.hasPrefix("\\end"):
            return Found(note: "\(marked) has to come right after the \\\\ that ends a row. Add \\\\ before it.")
        case "latex/missing-item":
            // Text before the list's first \item, which LaTeX reports at its \end.
            guard let body = body(endedBy: marked, at: at.startByte, in: source), let inside = source.utf8Slice(body.lowerBound, body.upperBound) else { return nil }
            let lead = inside.prefix { $0.isWhitespace }, first = inside[lead.endIndex...].prefix { !$0.isNewline }
            guard !first.isEmpty, !first.hasPrefix("\\"), !first.hasPrefix("%"), !first.hasPrefix("[") else { return nil }
            let start = body.lowerBound + lead.utf8.count
            return Found(source: .init(path: at.path, startByte: start, endByte: start + first.utf8.count))
        case "latex/option-clash":
            return optionClash(message, at: at, in: source)
        case "tex/cannot-use-in-this-mode" where marked.hasSuffix("#"):
            return Found(note: "# has a meaning only inside a definition. To print it, write \\#.")
        case _ where code.hasPrefix("package/fontspec/"):
            guard let name = missingFont(message + " " + (detail ?? "")) else { return nil }
            var d = Found(note: "No font of this name is installed or in the project. Check its spelling, or choose another.")
            // (fontspec writes a font file's name in brackets, without its extension)
            d.source = last(name.trimmingCharacters(in: CharacterSet(charactersIn: "[]")), in: source, path: at.path, before: at.endByte)
            return d
        default:
            return nil
        }
    }

    // MARK: Math

    /// What `Missing $` at `at` is about: the `$` or `\[` that is never
    /// closed, a blank line inside a formula, or a character that only works in math.
    private static func math(_ marked: String, at: RuntimeV1.SourceRange, in source: String) -> Found? {
        let start = paragraphStart(source, before: at.startByte)
        if let open = openAtEnd(of: source, from: start, to: at.startByte).math {
            let opener = source.utf8Slice(open.lowerBound, open.upperBound) ?? ""
            let closer = closer(of: opener)
            let to = RuntimeV1.SourceRange(path: at.path, startByte: open.lowerBound, endByte: open.upperBound)
            if marked.isEmpty, opener != "$", closes(opener, closer, in: source, after: at.startByte) {
                return Found(note: "There is a blank line inside the formula that \(opener) opens, and a formula cannot go on past one. Take the blank line out.")
            }
            guard marked != closer else { return nil }
            return Found(source: to, note: "This \(opener) is never closed: there is no \(closer) for it before the paragraph ends.")
        }
        switch marked {
        case "_": return Found(note: "An underscore works only in math, where it makes a subscript. To print one, write \\_. For math, put the formula between $ signs.")
        case "^": return Found(note: "^ works only in math, where it makes a superscript. Put the formula between $ signs.")
        case "":
            // The end of a paragraph with no `$` of its own open: TeX closes the one it added.
            guard let first = mathOnly(source, from: start, to: at.startByte) else { return nil }
            let what = source.utf8Slice(first.lowerBound, first.upperBound) ?? ""
            return Found(source: .init(path: at.path, startByte: first.lowerBound, endByte: first.upperBound),
                         note: "This comes from the \(what) outside math too: TeX typeset the rest of the paragraph as a formula.")
        default:
            guard marked.hasPrefix("\\"), marked.dropFirst().allSatisfy({ $0.isASCII && $0.isLetter }) else { return nil }
            return Found(note: "\(marked) works only in math: write $\(marked)$, or put the whole formula between $ signs.")
        }
    }

    /// The bytes between `\begin{X}` and the `\end{X}` (`end`) at byte `at`.
    private static func body(endedBy end: String, at: Int, in source: String) -> Range<Int>? {
        guard end.hasPrefix("\\end{"), let head = source.utf8Slice(0, at),
              let r = head.range(of: end.replacingOccurrences(of: "\\end", with: "\\begin"), options: .backwards) else { return nil }
        return head[..<r.upperBound].utf8.count ..< at
    }

    /// TeX's errors at the `\end{align}` of a formula with a `$` in it.
    private static func dollarInFormula(_ marked: String, at: RuntimeV1.SourceRange, in source: String) -> Found? {
        guard marked.hasPrefix("\\end{"), mathEnvironments.contains(String(marked.dropFirst(5).dropLast())),
              let body = body(endedBy: marked, at: at.startByte, in: source) else { return nil }
        // (one in the text of \text{…} or \mbox{…} is right)
        var depth = 0, dollar: Range<Int>?
        scan(source, from: body.lowerBound, to: body.upperBound) { token, range in
            if token == "{" { depth += 1 } else if token == "}" { depth -= 1 }
            if token == "$" || token == "$$", depth == 0, dollar == nil { dollar = range }
        }
        guard let dollar else { return nil }
        return Found(source: .init(path: at.path, startByte: dollar.lowerBound, endByte: dollar.upperBound),
                     note: "What \(marked.replacingOccurrences(of: "\\end", with: "\\begin")) holds is a formula already. Take the $ signs out of it.")
    }

    private static func closer(of opener: String) -> String {
        switch opener {
        case "\\[": return "\\]"
        case "\\(": return "\\)"
        case "$", "$$": return opener
        default: return opener.replacingOccurrences(of: "\\begin", with: "\\end")
        }
    }

    /// Whether `closer` comes after byte `from` before `opener` does again.
    private static func closes(_ opener: String, _ closer: String, in source: String, after from: Int) -> Bool {
        guard let rest = source.utf8Slice(from, source.utf8.count), let end = rest.range(of: closer) else { return false }
        guard let again = rest.range(of: opener) else { return true }
        return end.lowerBound < again.lowerBound || opener == closer
    }

    /// Environments whose body is a formula.
    private static let mathEnvironments: Set<String> = [
        "math", "displaymath", "equation", "equation*", "eqnarray", "eqnarray*", "align", "align*", "gather", "gather*",
        "multline", "multline*", "flalign", "flalign*", "alignat", "alignat*",
    ]

    /// The byte after the last blank line before `end` (0: there is none).
    static func paragraphStart(_ source: String, before end: Int) -> Int {
        let b = Array(source.utf8.prefix(end))
        // (the line `end` is on may itself be the blank one)
        var i = b.lastIndex(of: 0x0A) ?? 0
        while i > 0 {
            guard let previous = b[..<i].lastIndex(of: 0x0A) else { return 0 }
            if b[previous ..< i].allSatisfy({ $0 == 0x20 || $0 == 0x09 || $0 == 0x0D || $0 == 0x0A }) { return i + 1 }
            i = previous
        }
        return 0
    }

    /// The `{` and the start of math still open where bytes `from ..< to` end, reading them as TeX does.
    static func openAtEnd(of source: String, from: Int, to: Int) -> (brace: Int?, math: Range<Int>?) {
        var braces: [Int] = [], math: Range<Int>?
        scan(source, from: from, to: to) { token, range in
            switch token {
            case "{": braces.append(range.lowerBound)
            case "}": _ = braces.popLast()
            case "$", "$$": math = math == nil ? range : nil
            case "\\[", "\\(": math = range
            case "\\]", "\\)": math = nil
            default:
                if token.hasPrefix("\\begin{"), mathEnvironments.contains(String(token.dropFirst(7).dropLast())) { math = range }
                if token.hasPrefix("\\end{"), mathEnvironments.contains(String(token.dropFirst(5).dropLast())) { math = nil }
            }
        }
        return (braces.last, math)
    }

    /// The first `_`, `^` or math symbol outside math in bytes `from ..< to`.
    private static func mathOnly(_ source: String, from: Int, to: Int) -> Range<Int>? {
        var inMath = false, found: Range<Int>?
        scan(source, from: from, to: to) { token, range in
            if ["$", "$$", "\\(", "\\)", "\\[", "\\]"].contains(token) { inMath.toggle() }
            guard found == nil, !inMath else { return }
            if token == "_" || token == "^" || (token.hasPrefix("\\") && symbols.contains(String(token.dropFirst()))) { found = range }
        }
        return found
    }

    /// The commands people most often type outside math.
    private static let symbols: Set<String> = [
        "alpha", "beta", "gamma", "delta", "epsilon", "varepsilon", "zeta", "eta", "theta", "iota", "kappa", "lambda", "mu", "nu", "xi",
        "pi", "rho", "sigma", "tau", "phi", "varphi", "chi", "psi", "omega", "Gamma", "Delta", "Theta", "Lambda", "Xi", "Pi", "Sigma",
        "Phi", "Psi", "Omega", "frac", "sqrt", "sum", "prod", "int", "lim", "infty", "partial", "nabla", "le", "leq", "ge", "geq", "ne", "neq",
        "approx", "sim", "equiv", "times", "cdot", "pm", "in", "notin", "subset", "subseteq", "cup", "cap", "forall", "exists", "to",
        "rightarrow", "leftarrow", "Rightarrow", "Leftrightarrow", "mapsto", "circ", "bar", "hat", "vec", "tilde", "dot",
    ]

    /// Each brace, math mark, `_`, `^` and command of bytes `from ..< to`;
    /// a comment and what `\verb` holds are passed over.
    private static func scan(_ source: String, from: Int, to: Int, _ body: (String, Range<Int>) -> Void) {
        guard from <= to, let part = source.utf8Slice(from, to) else { return }
        let b = Array(part.utf8)
        func letter(_ c: UInt8) -> Bool { UInt8(ascii: "a") ... UInt8(ascii: "z") ~= c | 0x20 }
        func give(_ i: Int, _ j: Int) { body(String(decoding: b[i ..< j], as: UTF8.self), from + i ..< from + j) }
        var i = 0
        while i < b.count {
            switch b[i] {
            case UInt8(ascii: "%"):
                while i < b.count, b[i] != 0x0A { i += 1 }
            case UInt8(ascii: "\\"):
                var j = i + 1
                while j < b.count, letter(b[j]) { j += 1 }
                if j == i + 1 { j = min(i + 2, b.count) }
                let name = String(decoding: b[(i + 1) ..< j], as: UTF8.self)
                if name == "verb" {
                    if j < b.count, b[j] == UInt8(ascii: "*") { j += 1 }
                    if j < b.count, let end = b[(j + 1)...].firstIndex(of: b[j]) { j = end + 1 }
                } else {
                    if name == "begin" || name == "end", j < b.count, b[j] == UInt8(ascii: "{"), let end = b[j...].firstIndex(of: UInt8(ascii: "}")) { j = end + 1 }
                    give(i, j)
                }
                i = j
            case UInt8(ascii: "$"):
                let j = i + 1 < b.count && b[i + 1] == b[i] ? i + 2 : i + 1
                give(i, j)
                i = j
            case UInt8(ascii: "{"), UInt8(ascii: "}"), UInt8(ascii: "_"), UInt8(ascii: "^"):
                give(i, i + 1)
                i += 1
            default: i += 1
            }
        }
    }

    // MARK: Braces

    /// Words for the `{` at byte `at`, which nothing closes: they name the command it belongs to.
    private static func unclosedBrace(_ source: String, at: Int) -> String {
        let bytes = Array(source.utf8), before = bytes[..<at]
        // A % on its line hides the } behind it.
        var k = at, comment = false
        while k < bytes.count, bytes[k] != 0x0A, !comment {
            if bytes[k] == UInt8(ascii: "\\") { k += 1 } else { comment = bytes[k] == UInt8(ascii: "%") }
            k += 1
        }
        if comment, bytes[min(k, bytes.count)...].prefix(while: { $0 != 0x0A }).contains(UInt8(ascii: "}")) {
            return "The % after this { starts a comment, which hides the }. To print a percent sign, write \\%."
        }
        var i = before.count
        // back over the arguments before it: \frac{1}{
        while i > 0, before[i - 1] == UInt8(ascii: "}") || before[i - 1] == UInt8(ascii: "]") {
            let close = before[i - 1], open = close == UInt8(ascii: "}") ? UInt8(ascii: "{") : UInt8(ascii: "[")
            var depth = 0, j = i
            repeat {
                j -= 1
                if before[j] == close { depth += 1 } else if before[j] == open { depth -= 1 }
            } while j > 0 && depth > 0
            guard depth == 0 else { break }
            i = j
        }
        if i > 0, before[i - 1] == UInt8(ascii: "*") { i -= 1 }
        let end = i
        while i > 0, UInt8(ascii: "a") ... UInt8(ascii: "z") ~= before[i - 1] | 0x20 { i -= 1 }
        let name = i < end && i > 0 && before[i - 1] == UInt8(ascii: "\\") ? String(decoding: before[(i - 1)...], as: UTF8.self) : nil
        return "This { \(name.map { "after \($0) " } ?? "")is never closed. Add the missing }."
    }

    // MARK: Environments

    /// `\begin{A} … ended by \end{B}`.
    private static func mismatch(_ row: RuntimeV1.Diagnostic, message: String, text: (String) -> String?, project: () -> [String: String]) -> Found? {
        guard let (begun, ended) = EngineV3Explain.mismatch(message) else { return nil }
        if begun == "document" {
            return Found(note: "No \\begin{\(ended)} is open here: it is missing, or its name is misspelt.")
        }
        guard let line = EngineV3Explain.openedLine(message) else { return nil }
        // The line has no file: this row's, else the one text that has the \begin there.
        func site(_ path: String, _ source: String) -> RuntimeV1.SourceRange? {
            var lines = EngineV3LineIndexes()
            guard let range = lines.range(path, source, line: line), let whole = source.utf8Slice(range.lowerBound, range.upperBound),
                  let r = whole.range(of: "\\begin{\(begun)}", options: .backwards)
                    ?? (begun == "equation*" ? whole.range(of: "\\[", options: .backwards) : nil) else { return nil } // (amsmath's \[)
            let start = range.lowerBound + whole[..<r.lowerBound].utf8.count
            return .init(path: path, startByte: start, endByte: start + whole[r].utf8.count)
        }
        var open = row.source.flatMap { at in text(at.path).flatMap { site(at.path, $0) } }
        if open == nil {
            let all = project().compactMap { site($0.key, $0.value) }
            open = all.count == 1 ? all[0] : nil
        }
        guard let open else { return nil }
        // Never closed: the author looks from the \begin on. Closed by another \end: that one is the mistake.
        if ended == "document" {
            let bracket = text(open.path)?.utf8Slice(open.startByte, open.endByte) == "\\["
            let (begin, end) = bracket ? ("\\[", "\\]") : ("\\begin{\(begun)}", "\\end{\(begun)}")
            return Found(source: open, note: "This \(begin) is never closed. Add \(end) where it should end.")
        }
        return Found(note: "The \\begin{\(begun)} on line \(line) is still open here, so \\end{\(begun)} has to come first.")
    }

    /// The document ended with no `\end{document}` in it: the end of its text.
    private static func noEnd(_ row: RuntimeV1.Diagnostic, project: () -> [String: String]) -> Found? {
        guard row.message.contains("before \\end{document}") else { return nil }
        let texts = project(), mains = EngineV3DiagPresent.matches(#"\\begin\s*\{document\}"#, in: texts)
        guard mains.count == 1, EngineV3DiagPresent.matches(#"\\end\s*\{document\}"#, in: texts).isEmpty, let main = texts[mains[0].path] else { return nil }
        let end = main.utf8.count - main.reversed().prefix { $0.isWhitespace }.reduce(0) { $0 + $1.utf8.count }
        let start = main.utf8Slice(0, end).map { $0.utf8.count - ($0.split(separator: "\n", omittingEmptySubsequences: false).last?.utf8.count ?? 0) } ?? end
        return Found(source: .init(path: mains[0].path, startByte: start, endByte: end), note: "Add \\end{document} as the last line.")
    }

    // MARK: Names

    /// "Option clash for package graphicx": the second `\usepackage` of it, at or before TeX's place.
    private static func optionClash(_ message: String, at: RuntimeV1.SourceRange, in source: String) -> Found? {
        guard let r = message.range(of: "for package ") else { return nil }
        let name = message[r.upperBound...].prefix { !$0.isWhitespace && $0 != "." }
        let sites = EngineV3DiagPresent.matches(#"\\(?:usepackage|RequirePackage)\s*(?:\[[^\]]*\]\s*)?\{[^{}]*\}"#, in: [at.path: source])
            .filter { $0.start <= at.endByte }
            .filter { site in EngineV3DiagPresent.text(of: site, in: [at.path: source])?.split(whereSeparator: { "{},".contains($0) || $0.isWhitespace }).contains(name) == true }
        guard let second = sites.last else { return nil }
        let first = sites.count > 1 ? "on line \(sites[0].line)" : "before (by another package or the class)"
        return Found(source: second.source, note: "\(name) is already loaded \(first), with other options. Load it once, with all the options there.")
    }

    /// "Unused global option(s): [12ptt]": the option of `\documentclass`.
    private static func unusedOption(_ message: String, project: () -> [String: String]) -> Found? {
        guard let open = message.firstIndex(of: "["), let close = message[open...].firstIndex(of: "]") else { return nil }
        let names = message[message.index(after: open) ..< close].split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }
        let note = "Neither the class nor a package knows \(names.count == 1 ? "the option \(names[0])" : "the options \(names.joined(separator: ", "))"), so nothing uses \(names.count == 1 ? "it" : "them"). Check the spelling."
        let texts = project()
        guard let name = names.first, let site = EngineV3DiagPresent.matches(#"\\documentclass\s*\[[^\]]*\]"#, in: texts).first,
              let whole = EngineV3DiagPresent.text(of: site, in: texts), let r = whole.range(of: name) else { return Found(note: note) }
        let start = site.start + whole[..<r.lowerBound].utf8.count
        return Found(source: .init(path: site.path, startByte: start, endByte: start + name.utf8.count), note: note)
    }

    /// `The font "X" cannot be found` -> X.
    static func missingFont(_ s: String) -> String? {
        guard let a = s.range(of: "The font \""), let b = s[a.upperBound...].firstIndex(of: "\"") else { return nil }
        return String(s[a.upperBound ..< b])
    }

    /// The last `name` before byte `end`.
    private static func last(_ name: String, in source: String, path: String, before end: Int) -> RuntimeV1.SourceRange? {
        guard !name.isEmpty, let head = source.utf8Slice(0, end), let r = head.range(of: name, options: .backwards) else { return nil }
        let start = head[..<r.lowerBound].utf8.count
        return .init(path: path, startByte: start, endByte: start + name.utf8.count)
    }

    // MARK: Files the project does not hold

    /// What TeX's own words after an error say when they come from that error:
    /// a misplaced \hline is also "Missing number" and "Illegal unit" there.
    static let consequence = "This comes from the problem before it at the same place. Fix that one first."
    static let consequences: Set<String> = [
        "tex/cannot-use-in-this-mode", "tex/missing-number", "tex/illegal-unit", "tex/missing-dollar", "tex/display-math-should-end-with-dollars",
        "tex/missing-right-brace", "tex/missing-left-brace", "tex/extra-right-brace-or-forgotten-dollar", "tex/extra-right-brace-or-forgotten-endgroup",
        "tex/extra", "tex/missing-inserted", "tex/argument-of-has-an-extra", "tex/paragraph-ended-before-argument-complete",
    ]

    /// Whether `d` is TeX going on after `first`, the first error at the very same text.
    static func follows(_ d: DL3Diag, _ first: DL3Diag) -> Bool { d.code != first.code && consequences.contains(d.code) }

    /// The place in the project for a message from a file outside it: the
    /// command that loads the package, or the line that read the file (the
    /// `\bibliography` of a `.bbl`, the `\tableofcontents` of a `.toc`).
    static func outside(_ d: DL3Diag, file: String, frames: [(file: String, line: Int, col: Int?)], texts: [String: String],
                        text: (String) -> String?, range: (String, String, Int) -> Range<Int>?) -> (source: RuntimeV1.SourceRange, note: String)? {
        let name = (file as NSString).lastPathComponent, line = d.line.map { ", line \($0)" } ?? ""
        let made = ["bbl": "made from your bibliography files", "toc": "made from your headings", "lof": "made from your figure captions",
                    "lot": "made from your table captions", "ind": "made from your index entries"]
        if ProjectManifest.isPackagePath(file) {
            if let site = EngineV3PackageSite.site(of: file, in: texts, near: frames.map { ($0.file, $0.line) }) {
                return (site.source, "\(name)\(line) reports this.")
            }
        }
        // (TeX names the file it reads alone, not the command that asked for it)
        let reader = ["bbl": #"\\(?:bibliography\s*\{[^{}]*\}|printbibliography)"#, "toc": #"\\tableofcontents"#, "lof": #"\\listoffigures"#,
                      "lot": #"\\listoftables"#, "ind": #"\\printindex"#]
        if let made = made[(name as NSString).pathExtension.lowercased()], let pattern = reader[(name as NSString).pathExtension.lowercased()] {
            let sites = EngineV3DiagPresent.matches(pattern + "(?![A-Za-z])", in: texts)
            if sites.count == 1 {
                return (sites[0].source, d.severity == "error" ? "The mistake is in \(name)\(line), which is \(made). Correct it there."
                    : "\(name)\(line) reports this; it is \(made).")
            }
        }
        guard let f = frames.first(where: { $0.file != file && text($0.file) != nil }), let source = text(f.file), let r = range(f.file, source, f.line),
              let whole = source.utf8Slice(r.lowerBound, r.upperBound) else { return nil }
        // The command TeX was in: the last one it had begun on the line.
        let read = whole.utf8Slice(0, min(f.col ?? whole.utf8.count, whole.utf8.count)) ?? whole
        let from = read.range(of: #"\\[A-Za-z]+[^\\]*$"#, options: .regularExpression).map { read[..<$0.lowerBound].utf8.count } ?? read.prefix { $0 == " " || $0 == "\t" }.utf8.count
        let end = max(from, read.utf8.count)
        return (.init(path: f.file, startByte: r.lowerBound + from, endByte: r.lowerBound + end), "\(name)\(line) reports this.")
    }

    /// The character of "There is no 中 (U+4E2D) in font …"; nil for the one
    /// that stands for a byte that is not UTF-8 (no text has it).
    static func missingCharacter(_ message: String) -> String? {
        guard let hex = message.range(of: #"(?<=\(U\+)[0-9A-Fa-f]+(?=\) in font)"#, options: .regularExpression),
              let code = UInt32(message[hex], radix: 16), code != 0xFFFD, let c = Unicode.Scalar(code) else { return nil }
        return String(c)
    }

    /// The first `character` in the texts that is not in a comment.
    static func first(_ character: String, in texts: [String: String]) -> RuntimeV1.SourceRange? {
        EngineV3DiagPresent.matches(NSRegularExpression.escapedPattern(for: character), in: texts).first?.source
    }

    /// Whether a message of this code may read the project's chapters (`withChapters`).
    static func readsChapters(_ code: String) -> Bool {
        code == "latex/environment-mismatch" || code == "tex/emergency-stop" || code == "tex/missing-character" || code.hasPrefix("latex/unused-global-option")
    }

    /// The chapters `texts` input, and theirs, read from the project's copy (`text`), with `texts` themselves.
    static func withChapters(_ texts: [String: String], text: (String) -> String?) -> [String: String] {
        var all = texts, new = texts
        while !new.isEmpty, all.count < 200 {
            var next: [String: String] = [:]
            for s in EngineV3DiagPresent.matches(#"\\(?:include|input|subfile)\s*\{\s*([^{}]+?)\s*\}"#, in: new, group: 1) {
                guard let name = EngineV3DiagPresent.text(of: s, in: new) else { continue }
                for path in [name, name + ".tex"] where all[path] == nil && next[path] == nil {
                    if let t = text(path) { next[path] = t; break }
                }
            }
            all.merge(next) { a, _ in a }
            new = next
        }
        return all
    }
}

/// The status bar's note about bibtex, biber and makeindex.
enum EngineV3ToolNote {
    /// The status bar's words for a program that did not run. The two hosts
    /// word a missing `.bib` "not found: /p/refs.bib" and "refs.bib not found".
    static func notRun(_ tool: String, because reason: String) -> String {
        let names = reason.hasPrefix("not found: ") ? reason.dropFirst("not found: ".count) : reason.hasSuffix(" not found") ? reason.dropLast(" not found".count) : ""
        guard !names.isEmpty else { return "\(tool) not run: \(reason)" }
        let files = names.components(separatedBy: ", ").map { ($0 as NSString).lastPathComponent }
        return "No bibliography was made: \(files.formatted(.list(type: .and).locale(Locale(identifier: "en")))) \(files.count == 1 ? "was" : "were") not found."
    }

    /// What is left of `note` when a compile's programs are done: neither
    /// "Running …" nor, once the host says that it skips none (`skipped`,
    /// nil from an older host), why one did not run (`skip`).
    static func settled(_ note: String?, skip: String?, skipped: Int64?) -> String? {
        note?.hasPrefix("Running ") == true || (note == skip && skipped == 0) ? nil : note
    }
}
