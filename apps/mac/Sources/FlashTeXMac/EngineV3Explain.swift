import Foundation
import FlashTeXProtocol

/// Plain-language explanations and mechanical quick fixes for TeX's
/// diagnostics under the new engine (lane ERROR-RECOVERY gap 5; DESIGN §10
/// app parity B9/B10). The old engine's messages were sentences ("inline
/// math is missing its closing '$'", "unmatched '}' — no group is open
/// here", "\end{enumerate} does not match \begin{itemize}"); TeX's are
/// terse ("Missing $ inserted."). Each row keeps TeX's message (it is what
/// pdfLaTeX prints) and gains the explanation as its first note, keyed by
/// the stable diag-v1 code; TeX's own help text stays a note.
///
/// A fix (`help.replacement`, the Problems panel's "Fix…" and Tab at the
/// caret) is attached only where it is mechanical and checked against the
/// text the compile read: the row's range must be exactly the text the fix
/// replaces. Pure.
enum EngineV3Explain {
    /// The row with its explanation and, where safe, its fix. `message` is
    /// TeX's message (not the row's, which may carry the recovered mark).
    /// `labelSites`: every `\label` of `texts` by key (`EngineV3DiagPresent.labelSites`),
    /// made once for a compile's rows; nil searches the texts for this row's key.
    static func apply(_ row: RuntimeV1.Diagnostic, code reported: String, message: String, texts: [String: String]?,
                      undefinedName: String? = nil, labelSites: [String: [EngineV3DiagPresent.Site]]? = nil) -> RuntimeV1.Diagnostic {
        // natbib says the same as LaTeX under its own name.
        let code = reported == "package/natbib/undefined-citation" ? "latex/undefined-citation" : reported
        var d = row
        if let image = missingImage(row, code: code, message: message, texts: texts) { return image }
        // What a known package defines: that is the explanation, loading it the fix.
        if let hint = packageHint(code: code, message: message, name: undefinedName) {
            d.notes = ["\(hint.what) is defined by the \(hint.package) package, which is not loaded."] + (d.notes ?? [])
            if let at = EngineV3DiagPresent.preambleEnd(prefer: row.source?.path, texts: texts ?? [:]) {
                if let tex = d.help?.message, !tex.isEmpty { d.notes = (d.notes ?? []) + [tex] }
                d.help = .init(message: "add \\usepackage{\(hint.package)}",
                               replacement: .init(startByte: at.at, endByte: at.at, text: "\\usepackage{\(hint.package)}" + at.eol, path: at.path))
            }
            return d
        }
        guard let text = explanation(code: code, message: message) else { return row }
        if code == "latex/file-not-found", let at = missingFileSource(row, message: message, texts: texts) { d.source = at }
        if code == "latex/no-file", d.source == nil, let at = includeSource(message, texts: texts) { d.source = at }
        if code == "latex/multiply-defined-label", let texts { relocateDuplicateLabel(&d, message: message, texts: texts, sites: labelSites) }
        d.notes = [text] + (d.notes ?? [])
        if let fix = fix(d, code: code, message: message, texts: texts) {
            if let tex = d.help?.message, !tex.isEmpty { d.notes = (d.notes ?? []) + [tex] }
            d.help = fix
        }
        return d
    }

    /// The code of a missing image's row (`MissingImage`, ProblemImageFix.swift).
    static let missingImageCode = "latex/image-not-found"

    /// The row of an image graphicx did not find: one plain sentence that
    /// names the file, marked on the name inside `\includegraphics{…}`.
    private static func missingImage(_ row: RuntimeV1.Diagnostic, code: String, message: String, texts: [String: String]?) -> RuntimeV1.Diagnostic? {
        guard code.contains("not-found"), let name = missingFile(message) else { return nil }
        let marked = row.source.flatMap { s in texts?[s.path]?.utf8Slice(s.startByte, s.endByte) }
        guard code.hasPrefix("package/pdftex.def/") || marked?.contains("\\includegraphics") == true else { return nil }
        var d = row
        d.code = missingImageCode
        d.message = "Image \(name) not found"
        d.notes = ["The image is not in the project, or its name or folder is misspelt. The page shows an empty box in its place."]
        d.help = nil
        if let marked, let source = row.source, let at = keyRange(name, in: marked) {
            d.source = .init(path: source.path, startByte: source.startByte + at.lowerBound, endByte: source.startByte + at.upperBound)
        }
        return d
    }

    /// TeX's own help for an error, without what only its terminal can do
    /// ("type `I' and the correct spelling", "I'll forget about whatever was
    /// undefined"). nil when nothing is left, or when `explanation` already
    /// says it in plain words.
    static func plainHelp(_ help: [String], code: String, message: String) -> String? {
        guard !help.isEmpty, explanation(code: code, message: message) == nil else { return nil }
        let text = help.joined(separator: " ")
        var kept: [Substring] = []
        text.enumerateSubstrings(in: text.startIndex..., options: .bySentences) { _, range, _, _ in
            let sentence = text[range]
            let lower = sentence.lowercased()
            if !terminalPhrases.contains(where: { lower.contains($0) }) { kept.append(sentence) }
        }
        let plain = kept.joined().trimmingCharacters(in: .whitespacesAndNewlines)
        return plain.isEmpty ? nil : plain
    }

    /// An error's detail without the question TeX asks in a terminal ("Type
    /// X to quit or <RETURN> to proceed, or enter new name."); nil when
    /// that is all there is.
    static func plainDetail(_ detail: String) -> String? {
        let kept = detail.split(separator: "\n", omittingEmptySubsequences: false).map(withoutPackageMargin).filter { line in
            let lower = line.lowercased()
            return !lower.contains("<return>") && !lower.trimmingCharacters(in: .whitespaces).hasPrefix("or enter new name")
                && !manuals.contains { lower.contains($0) }
        }
        let plain = kept.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        return plain.isEmpty ? nil : plain
    }

    /// "(fontspec)      is a typo in the font name" -> "is a typo in the font
    /// name": LaTeX starts each further line of a package's message with its name.
    private static func withoutPackageMargin(_ line: Substring) -> Substring {
        guard line.hasPrefix("("), let r = line.range(of: #"^\([A-Za-z0-9@.-]+\)\s{2,}"#, options: .regularExpression) else { return line }
        return line[r.upperBound...]
    }

    /// Lines that only name a manual, the same under every error of LaTeX or of a package.
    private static let manuals = ["see the latex manual", "package documentation for explanation", "of the manual.",
                                  "not set up for use with latex"]

    private static let terminalPhrases = ["type ", "typing ", "<return>", "just continue", "proceed", "fingers crossed", "texbook",
                                          "latex companion", "immediate help", "i'll ", "i've ", "i'm ", "you're in trouble here",
                                          "your command was ignored", "things are pretty mixed up", "ask someone for help",
                                          "does not know anything more about this error"]

    /// A bibliography tool's row that names a file the author never sees
    /// (the `.aux`), or none, placed on the command it is about: the `\cite`
    /// of the entry that is missing or whose key has a space in it, or the
    /// `\bibliography` of a file that is. As it is when the texts do not say.
    static func placingToolRow(_ row: RuntimeV1.Diagnostic, texts: [String: String]) -> RuntimeV1.Diagnostic {
        guard row.source == nil else { return row }
        var d = row
        // "main.aux:5: bibtex: …" (EngineV3Session.problems, a file without a text)
        if let r = d.message.range(of: #"^[^ ]+\.aux(:\d+)?: "#, options: .regularExpression) { d.message.removeSubrange(r) }
        let cite = #"\\[A-Za-z]*(?:cite|nocite)[A-Za-z]*\*?\s*(?:\[[^\]]*\]\s*)*\{([^{}]*)\}"#
        let entry: (String) -> Bool
        if let key = missingEntry(d.message) {
            entry = { $0 == key }
        } else if d.message.contains("White space in argument") {
            entry = { $0.contains(where: \.isWhitespace) }
        } else if let r = d.message.range(of: "couldn't open database file ") {
            let file = d.message[r.upperBound...].prefix { !$0.isWhitespace }
            let stem = NSRegularExpression.escapedPattern(for: (String(file) as NSString).deletingPathExtension)
            d.source = EngineV3DiagPresent.matches(#"\\(?:bibliography|addbibresource)\s*\{[^{}]*"# + stem + #"[^{}]*\}"#, in: texts).first?.source
            return d
        } else { return d }
        for site in EngineV3DiagPresent.matches(cite, in: texts, group: 1) {
            guard let keys = EngineV3DiagPresent.text(of: site, in: texts) else { continue }
            var start = site.start
            for part in keys.split(separator: ",", omittingEmptySubsequences: false) {
                let key = part.trimmingCharacters(in: .whitespacesAndNewlines)
                if entry(key) {
                    let lead = part.prefix { $0.isWhitespace }.utf8.count
                    d.source = .init(path: site.path, startByte: start + lead, endByte: start + lead + key.utf8.count)
                    return d
                }
                start += part.utf8.count + 1
            }
        }
        return d
    }

    /// "I didn't find a database entry for "a"" (bibtex; biber quotes with ') -> "a".
    private static func missingEntry(_ message: String) -> String? {
        guard let r = message.range(of: "database entry for ") else { return nil }
        let rest = message[r.upperBound...]
        guard let quote = rest.first, quote == "\"" || quote == "'", let end = rest.dropFirst().firstIndex(of: quote) else { return nil }
        return String(rest[rest.index(after: rest.startIndex) ..< end])
    }

    /// Commands and environments of common packages, each defined by that
    /// package alone (a name several packages define is left out).
    static let packageOf: [String: String] = [
        "\\mathbb": "amssymb", "\\mathfrak": "amssymb", "\\checkmark": "amssymb", "\\varnothing": "amssymb",
        "\\eqref": "amsmath", "\\text": "amsmath", "\\DeclareMathOperator": "amsmath", "\\dfrac": "amsmath", "\\tfrac": "amsmath",
        "\\binom": "amsmath", "\\iint": "amsmath", "\\numberwithin": "amsmath", "\\boldsymbol": "amsmath", "\\operatorname": "amsmath",
        "\\includegraphics": "graphicx", "\\rotatebox": "graphicx", "\\scalebox": "graphicx", "\\resizebox": "graphicx",
        "\\textcolor": "xcolor", "\\color": "xcolor", "\\colorbox": "xcolor", "\\definecolor": "xcolor",
        "\\url": "url", "\\href": "hyperref", "\\hypersetup": "hyperref", "\\autoref": "hyperref",
        "\\toprule": "booktabs", "\\midrule": "booktabs", "\\bottomrule": "booktabs", "\\cmidrule": "booktabs",
        "\\SI": "siunitx", "\\si": "siunitx", "\\num": "siunitx", "\\qty": "siunitx", "\\unit": "siunitx",
        "\\cref": "cleveref", "\\Cref": "cleveref", "\\mathscr": "mathrsfs", "\\bm": "bm", "\\lipsum": "lipsum",
        "\\multirow": "multirow", "\\captionof": "caption", "\\tikz": "tikz", "\\usetikzlibrary": "tikz",
        "\\lstinline": "listings", "\\lstset": "listings", "\\FloatBarrier": "placeins", "\\todo": "todonotes", "\\ce": "mhchem",
        "align": "amsmath", "align*": "amsmath", "gather": "amsmath", "gather*": "amsmath", "multline": "amsmath",
        "multline*": "amsmath", "equation*": "amsmath", "split": "amsmath", "aligned": "amsmath", "cases": "amsmath",
        "pmatrix": "amsmath", "bmatrix": "amsmath", "vmatrix": "amsmath", "Bmatrix": "amsmath", "Vmatrix": "amsmath", "matrix": "amsmath",
        "tikzpicture": "tikz", "lstlisting": "listings", "longtable": "longtable", "tabularx": "tabularx",
        "subfigure": "subcaption", "algorithmic": "algpseudocode", "multicols": "multicol", "wrapfigure": "wrapfig",
    ]

    /// The package that defines the row's undefined command (`name`, as TeX
    /// reports it) or environment, when the table knows it.
    static func packageHint(code: String, message: String, name: String?) -> (what: String, package: String)? {
        switch code {
        case "tex/undefined-control-sequence":
            guard let name, let p = packageOf[name] else { return nil }
            return (name, p)
        case "latex/environment-undefined":
            guard let r = message.range(of: "Environment "), let e = message[r.upperBound...].split(separator: " ").first,
                  let p = packageOf[String(e)] else { return nil }
            return ("The \(e) environment", p)
        default:
            return nil
        }
    }

    /// "No file chap9.tex.": the one `\include{chap9}` (or `\input`,
    /// `\InputIfFileExists`) of it in the texts.
    static func includeSource(_ message: String, texts: [String: String]?) -> RuntimeV1.SourceRange? {
        guard let texts, let r = message.range(of: "No file "), message.hasSuffix(".tex.") else { return nil }
        let stem = NSRegularExpression.escapedPattern(for: String(message[r.upperBound...].dropLast(5)))
        let sites = EngineV3DiagPresent.matches(#"\\(?:include|input|InputIfFileExists)\s*\{\s*"# + stem + #"(?:\.tex)?\s*\}"#, in: texts)
        return sites.count == 1 ? sites[0].source : nil
    }

    /// "Label `a' multiply defined." is reported where LaTeX reads the
    /// `.aux`; the row goes to the second `\label{a}` of the texts, and the
    /// first one becomes a secondary label and a note.
    ///
    /// `index`: the texts' labels by key, made once for all of a compile's
    /// rows. A book copied twice has a duplicate of every label: thousands of
    /// rows, each searching every text, held the main thread for seconds at
    /// each DONE (EDITOR-FREEZE).
    static func relocateDuplicateLabel(_ d: inout RuntimeV1.Diagnostic, message: String, texts: [String: String],
                                       sites index: [String: [EngineV3DiagPresent.Site]]? = nil) {
        guard let key = quoted(message, after: "Label `") else { return }
        let sites = index.map { $0[key] ?? [] } ?? EngineV3DiagPresent.matches(#"\\label\s*\{"# + NSRegularExpression.escapedPattern(for: key) + #"\}"#, in: texts)
        guard sites.count >= 2 else { return }
        d.source = sites[1].source
        d.labels = [.init(source: sites[1].source, text: "", primary: true),
                    .init(source: sites[0].source, text: "first defined at \(sites[0].label)", primary: false)]
        d.notes = (d.notes ?? []) + ["\\label{\(key)} is also at \(sites[0].label)."]
    }

    /// The byte range of `key` as one whole entry of a braced list in
    /// `text` (`{key}`, `{a, key}`), when it occurs exactly once so.
    static func keyRange(_ key: String, in text: String) -> Range<Int>? {
        let k = Array(key.utf8), b = Array(text.utf8)
        guard !k.isEmpty, b.count >= k.count else { return nil }
        let opens: Set<UInt8> = [UInt8(ascii: "{"), UInt8(ascii: ","), 0x20], closes: Set<UInt8> = [UInt8(ascii: "}"), UInt8(ascii: ","), 0x20]
        var found: [Range<Int>] = []
        for i in 0 ... b.count - k.count where Array(b[i ..< i + k.count]) == k {
            if i > 0, opens.contains(b[i - 1]), i + k.count < b.count, closes.contains(b[i + k.count]) { found.append(i ..< i + k.count) }
        }
        return found.count == 1 ? found[0] : nil
    }

    /// "Reference `a' on page 1 undefined" -> "a" (`prefix`: "Reference `").
    static func quoted(_ message: String, after prefix: String) -> String? {
        guard let a = message.range(of: prefix), let b = message[a.upperBound...].firstIndex(of: "'") else { return nil }
        let key = String(message[a.upperBound ..< b])
        return key.isEmpty ? nil : key
    }

    /// The key in "Citation `a' on page 1 undefined"; biblatex writes 'a'.
    static func citationKey(_ message: String) -> String? {
        quoted(message, after: "Citation `") ?? quoted(message, after: "Citation '")
    }

    /// `\X` of a message, or "a command" for LaTeX's internal names (`\@xdblarg`, `\text@command`).
    static func command(in message: String, after prefix: String) -> String {
        guard let r = message.range(of: prefix) else { return "a command" }
        let name = message[r.upperBound...].prefix { !$0.isWhitespace && $0 != "." }
        guard name.hasPrefix("\\"), name.count > 1, !name.contains("@") else { return "a command" }
        return String(name)
    }

    /// Every code `explanation` explains (EngineV3ExplainTests keeps the two in step).
    static let explainedCodes: [String] = [
        "tex/undefined-control-sequence", "tex/missing-dollar", "tex/too-many-right-braces", "tex/misplaced-alignment-tab",
        "tex/file-ended-while-scanning", "tex/paragraph-ended-before-argument-complete", "tex/display-math-should-end-with-dollars",
        "tex/emergency-stop", "tex/fatal-error-no-output", "tex/capacity-exceeded", "latex/environment-mismatch",
        "latex/environment-undefined", "latex/file-not-found", "latex/lonely-item", "latex/there-no-line-here-to-end",
        // lane DIAG-PARITY
        "tex/overfull-hbox", "tex/underfull-hbox", "tex/overfull-vbox", "tex/underfull-vbox", "tex/extra-alignment-tab",
        "tex/double-superscript", "tex/double-subscript", "tex/missing-right-delimiter", "tex/extra-right-delimiter",
        "tex/missing-right-brace", "tex/missing-left-brace", "tex/illegal-unit", "tex/missing-number", "tex/missing-character", "tex/group-never-closed",
        "latex/unicode-not-set-up", "latex/caption-outside-float", "latex/can-be-used-only-in-preamble",
        "latex/command-already-defined", "latex/missing-item", "latex/allowed-only-in-math-mode", "latex/not-in-outer-par-mode",
        "latex/float-too-large", "latex/undefined-reference", "latex/undefined-citation", "latex/multiply-defined-label",
        "latex/rerun", "latex-font/font-shape-undefined", "latex/empty-environment", "latex/no-file",
        "package/hyperref/token-not-allowed-in-a-pdf-string-unicode-removing",
        // lane error-help
        "latex/option-clash", "latex/unknown-option", "latex/missing-begin-document", "latex/illegal-in-argument",
        "latex/verb-ended-by-end-of-line", "latex/bad-math-environment-delimiter", "latex/illegal-character-in-array-arg",
        "latex/invalid-utf-byte-sequence", "tex/argument-of-has-an-extra", "tex/extra-right-brace-or-forgotten-dollar",
        "tex/extra-right-brace-or-forgotten-endgroup", "tex/illegal-parameter-number-in-definition-of", "package/keyval/undefined",
        "package/biblatex/please-re-run-biber",
    ]

    static func explanation(code: String, message: String) -> String? {
        switch code {
        case "tex/undefined-control-sequence":
            return "TeX does not know this command: a typo, or the package that defines it is not loaded."
        case "tex/missing-dollar":
            return "Math-only syntax (^, _ or a math symbol) is used outside math, or a $ is not closed. TeX added a $ to go on."
        case "tex/too-many-right-braces":
            return "This } closes no group: there is no { before it that is still open."
        case "tex/misplaced-alignment-tab":
            return "& separates the columns of a table. To print an ampersand in text, write \\&."
        case "tex/file-ended-while-scanning":
            let cs = command(in: message, after: "use of ")
            return "The argument of \(cs) opens with { but is never closed, so TeX read to the end of the file and stopped. Close the brace."
        case "tex/paragraph-ended-before-argument-complete":
            let cs = command(in: message, after: "before ")
            return "A blank line (a paragraph end) came inside the argument of \(cs) before its closing }. Close the brace before the blank line."
        case "tex/display-math-should-end-with-dollars":
            return "A display (\\[ … \\] or $$ … $$) is not closed before the paragraph ends."
        case "tex/emergency-stop", "tex/fatal-error-no-output":
            return "TeX stopped here and wrote no PDF. Fix this error first."
        case "tex/capacity-exceeded":
            return "TeX ran out of one of its fixed limits; this is usually a command that calls itself without end."
        case "latex/environment-mismatch":
            if let (begun, ended) = mismatch(message), ended == "document" {
                return "\\begin{\(begun)} is never closed: \\end{document} came first. Add \\end{\(begun)}."
            }
            return "Environments close in the order they were opened: the \\end here does not match the open \\begin."
        case "latex/environment-undefined":
            return "LaTeX does not know this environment: a typo, or the package that defines it is not loaded."
        case "latex/file-not-found":
            if let name = missingFile(message), name.hasSuffix(".sty") || name.hasSuffix(".cls") {
                return "No \(name.hasSuffix(".sty") ? "package" : "class") named \((name as NSString).deletingPathExtension) is installed or in the project: check its name."
            }
            return "The file is not in the project (or its name or folder is misspelt)."
        case "latex/lonely-item":
            return "\\item is only allowed inside a list: itemize, enumerate or description."
        case "latex/there-no-line-here-to-end":
            return "\\\\ ends a line, but there is no line to end here (at the start of a paragraph, or after a blank line). For vertical space use \\vspace or a blank line."
        // Lane DIAG-PARITY: the rest of the common errors and warnings.
        case "tex/overfull-hbox":
            return "TeX could not break this line to fit the text width, so it sticks out into the margin. Usually a long word, URL or \\mbox: rephrase, allow a break with \\- or \\allowbreak, or put the paragraph in \\begin{sloppypar}."
        case "tex/underfull-hbox":
            return "TeX had to stretch the spaces of this line more than it likes. Usually \\\\ or \\newline at the end of a paragraph or after another \\\\: use a blank line or \\vspace instead."
        case "tex/overfull-vbox":
            return "The content is taller than the box or page it is set in, so it sticks out at the bottom."
        case "tex/underfull-vbox":
            return "TeX had to stretch the vertical space of this box or page more than it likes (often a page break before a large float or display)."
        case "tex/extra-alignment-tab":
            return "This row has more cells than the table has columns: the row above does not end in \\\\, this one has an & too many, or a column is missing from \\begin{tabular}{…}."
        case "tex/double-superscript":
            return "x^a^b is ambiguous: write x^{ab} or {x^a}^b."
        case "tex/double-subscript":
            return "x_a_b is ambiguous: write x_{ab} or {x_a}_b."
        case "tex/missing-right-delimiter":
            return "\\left has no matching \\right in the same formula (or the same line of an align). Add one; \\right. is an invisible one."
        case "tex/extra-right-delimiter":
            return "This \\right has no \\left before it in the same formula (or the same line of an align)."
        case "tex/missing-right-brace":
            return "A group or argument opened with { is still open where it has to end (at the end of the formula, cell or paragraph). Close it before this point."
        case "tex/missing-left-brace":
            return "This command needs its argument in braces here, or a } closes a group that was never opened."
        case "tex/illegal-unit":
            return "A length needs a unit: 2pt, 1.5em, 3cm or 0.5\\textwidth, not a bare number."
        case "tex/missing-number":
            return "TeX expected a number or a length here (such as 2 or 3pt) and found something else."
        case "tex/group-never-closed":
            return "What this { starts, such as a font or a size, goes on to the end of the document. Add the missing }."
        case "tex/missing-character":
            return message.contains("U+FFFD") ? "A file of the project is not saved as UTF-8, so a letter in it cannot be read and nothing is printed for it. Save that file again as UTF-8."
                : "The font does not have this character, so nothing is printed. Use a command for the symbol, or a font that has it."
        case "latex/unicode-not-set-up":
            return "pdfLaTeX has no definition for this character. Write it as a LaTeX command (symbol packages such as amssymb have most), or declare it with \\DeclareUnicodeCharacter."
        case "latex/caption-outside-float":
            return "\\caption works only inside a figure or table environment. Outside one, use \\captionof{figure}{…} from the caption package."
        case "latex/can-be-used-only-in-preamble":
            return "This command must come before \\begin{document}. Move it to the preamble."
        case "latex/command-already-defined":
            return "\\newcommand never replaces an existing command. Choose another name, or use \\renewcommand if you mean to replace it."
        case "latex/missing-item":
            return "Text in a list must follow an \\item, and a list needs at least one. Add \\item before it."
        case "latex/allowed-only-in-math-mode":
            return "This command only works in math: put it inside $…$, or use its text counterpart (\\textbf for \\mathbf)."
        case "latex/not-in-outer-par-mode":
            return "A figure, table or \\marginpar cannot go inside a box, a minipage or another float. Move it out; in a box, use \\captionof instead of a float."
        case "latex/float-too-large":
            return "This float is taller than the text area, so it runs off the page. Make its content smaller (for example \\includegraphics[height=…])."
        case "latex/undefined-reference":
            return "No \\label{\(quoted(message, after: "Reference `") ?? "…")} exists, so the reference prints ??. Check the key."
        case "latex/undefined-citation":
            return "No bibliography entry has the key \(citationKey(message) ?? "…"), so the citation prints ?. Check the key against your .bib file or \\bibitem list."
        case "latex/multiply-defined-label":
            return "Two \\label commands use the same key, so \\ref can only point at one of them. Give one of them another key."
        case "latex/rerun":
            return "Labels changed during this compile, so a reference or page number may be out of date until the next one."
        case "latex-font/font-shape-undefined":
            return "The font has no such shape (bold small caps or italic typewriter in Computer Modern, for example), so LaTeX used the nearest one it has."
        case "latex/empty-environment":
            return "The environment has no content. An empty bibliography usually means no \\cite matched an entry of the .bib file."
        case "latex/no-file":
            return "\\include did not find this file, so nothing of it is in the document. Check its name; it must be in the project."
        // Lane error-help.
        case "latex/option-clash":
            return "The package is already loaded, with other options. Load it once, with all the options there."
        case "latex/unknown-option":
            return "The package has no such option. Check its spelling."
        case "latex/missing-begin-document":
            return "Something here prints text, and text may only come after \\begin{document}. Move it there, or add \\begin{document} before it."
        case "latex/illegal-in-argument":
            return "\\verb does not work inside the braces of another command (a heading, a caption, a footnote, \\textbf). Use \\texttt{…} there."
        case "latex/verb-ended-by-end-of-line":
            return "\\verb has to end on the line it starts on, with the character it began with: \\verb|like this|."
        case "latex/bad-math-environment-delimiter":
            return "A formula begins inside another one, or this ends a formula that is not open. A blank line inside a formula ends it too."
        case "latex/illegal-character-in-array-arg":
            return "The column letters of the table hold one LaTeX does not know. The usual ones are l, c, r, p{width} and |."
        case _ where code.hasPrefix("latex/invalid-utf-byte-sequence"):
            return "This file is not saved as UTF-8, so its accented letters cannot be read. Save it again as UTF-8."
        case "tex/argument-of-has-an-extra":
            return "A command found a } where its argument should be. Usually a command that cannot stand in a heading or a caption, such as \\verb or \\footnote, or a stray }."
        case "tex/extra-right-brace-or-forgotten-dollar":
            return "This } comes before the formula it is in has ended: a $ is missing before it, or the } is one too many."
        case "tex/extra-right-brace-or-forgotten-endgroup":
            return "This } closes something that { did not open: a { is missing before it, or the } is one too many."
        case "tex/illegal-parameter-number-in-definition-of":
            return "The definition uses #1, #2, … beyond the number of arguments it declares. Give the number in brackets: \\newcommand{\\name}[1]{…}."
        case _ where code.hasPrefix("package/biblatex/please-re-run-biber"):
            return "FlashTeX runs Biber by itself when it is needed. If this stays, Biber stopped on a mistake: its own message in this list says where."
        case _ where code.hasPrefix("package/keyval/") && code.hasSuffix("undefined"):
            return "This command has no such option. Check its spelling."
        case _ where code.hasPrefix("package/hyperref/token-not-allowed"):
            return "PDF bookmarks are plain text, so hyperref leaves math and commands out of this title. Give the bookmark a text version with \\texorpdfstring{…}{plain text}."
        default:
            return nil
        }
    }

    /// "\begin{A} on input line N ended by \end{B}." → (A, B).
    static func mismatch(_ message: String) -> (String, String)? {
        func arg(after p: String) -> String? {
            guard let r = message.range(of: p) else { return nil }
            let rest = message[r.upperBound...]
            guard let close = rest.firstIndex(of: "}") else { return nil }
            return String(rest[..<close])
        }
        guard let a = arg(after: "\\begin{"), let b = arg(after: "\\end{") else { return nil }
        return (a, b)
    }

    /// "… on input line 13 ended by …" → 13.
    static func openedLine(_ message: String) -> Int? {
        guard let r = message.range(of: "on input line ") else { return nil }
        return Int(message[r.upperBound...].prefix { $0.isNumber })
    }

    /// The text of 1-based `line`.
    static func lineText(_ text: String, _ line: Int) -> Substring? {
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        return line >= 1 && line <= lines.count ? lines[line - 1] : nil
    }

    /// "File `x.sty' not found." → "x.sty".
    static func missingFile(_ message: String) -> String? {
        guard let a = message.range(of: "File `"), let b = message.range(of: "' not found", range: a.upperBound ..< message.endIndex) else { return nil }
        return String(message[a.upperBound ..< b.lowerBound])
    }

    /// LaTeX reports a missing package after `\usepackage` has looked
    /// ahead for an optional date, so TeX's place is the next line's
    /// command. The name itself, as a whole argument entry (`{x}`, `{a,x}`),
    /// last before the end of the reported line and at most 400 bytes back,
    /// is where the row belongs.
    static func missingFileSource(_ row: RuntimeV1.Diagnostic, message: String, texts: [String: String]?) -> RuntimeV1.SourceRange? {
        guard let src = row.source, let text = texts?[src.path], let file = missingFile(message) else { return nil }
        let stem = file.hasSuffix(".sty") || file.hasSuffix(".cls") || file.hasSuffix(".tex") ? (file as NSString).deletingPathExtension : file
        let bytes = Array(text.utf8)
        guard src.endByte <= bytes.count, !stem.isEmpty else { return nil }
        let lineEnd = bytes[src.endByte...].firstIndex(of: 0x0A) ?? bytes.count
        let from = max(0, src.startByte - 400)
        let want = Array(stem.utf8)
        var i = lineEnd - want.count
        while i >= from {
            if Array(bytes[i ..< i + want.count]) == want {
                let before = i > 0 ? bytes[i - 1] : 0, after = i + want.count < bytes.count ? bytes[i + want.count] : 0
                let opens: Set<UInt8> = [UInt8(ascii: "{"), UInt8(ascii: ",")], closes: Set<UInt8> = [UInt8(ascii: "}"), UInt8(ascii: ","), UInt8(ascii: ".")]
                if opens.contains(before), closes.contains(after) {
                    return .init(path: src.path, startByte: i, endByte: i + want.count)
                }
            }
            i -= 1
        }
        return nil
    }

    static func fix(_ row: RuntimeV1.Diagnostic, code: String, message: String, texts: [String: String]?) -> RuntimeV1.Diagnostic.Help? {
        guard let src = row.source, let text = texts?[src.path], let marked = text.utf8Slice(src.startByte, src.endByte) else { return nil }
        func replace(_ start: Int, _ end: Int, with s: String, _ label: String) -> RuntimeV1.Diagnostic.Help {
            .init(message: label, replacement: .init(startByte: start, endByte: end, text: s, path: src.path))
        }
        switch code {
        case "tex/too-many-right-braces" where marked == "}":
            return replace(src.startByte, src.endByte, with: "", "remove the unmatched }")
        case "tex/misplaced-alignment-tab" where marked == "&":
            return replace(src.startByte, src.endByte, with: "\\&", "write \\& for an ampersand")
        case "latex/environment-mismatch":
            // Only an environment the text opens itself on the line LaTeX names
            // (not `document` closed by an unknown \end, not `\[`'s equation*).
            guard let (begun, ended) = mismatch(message), begun != ended, begun != "document", marked == "\\end{\(ended)}",
                  let line = openedLine(message), lineText(text, line)?.contains("\\begin{\(begun)}") == true else { return nil }
            if ended == "document" {
                let eol = text.contains("\r\n") ? "\r\n" : "\n" // the document's own line ending
                return replace(src.startByte, src.startByte, with: "\\end{\(begun)}" + eol, "add \\end{\(begun)} before \\end{document}")
            }
            return replace(src.startByte, src.endByte, with: "\\end{\(begun)}", "close with \\end{\(begun)}")
        case "latex/undefined-reference", "latex/undefined-citation":
            // The key inside the \ref / \cite the range covers, as a whole
            // entry ({key} or one of {a,key,b}), replaced by the one close
            // label or bibliography key of the texts.
            let cite = code == "latex/undefined-citation"
            guard let key = cite ? citationKey(message) : quoted(message, after: "Reference `"), let texts else { return nil }
            let known = cite ? EngineV3DiagPresent.citeKeys(in: texts) : EngineV3DiagPresent.labels(in: texts)
            let close = EngineV3Fixes.closestCommands(key, vocabulary: known)
            guard close.count == 1, let at = keyRange(key, in: marked) else { return nil }
            return replace(src.startByte + at.lowerBound, src.startByte + at.upperBound, with: close[0], "did you mean \(close[0])?")
        case "latex/file-not-found":
            // the range is the package's name (`missingFileSource`)
            guard let file = missingFile(message), file.hasSuffix(".sty"), marked == (file as NSString).deletingPathExtension else { return nil }
            let close = EngineV3Fixes.closestCommands(marked, vocabulary: Completion.knownPackages)
            guard close.count == 1 else { return nil }
            return replace(src.startByte, src.endByte, with: close[0], "did you mean \(close[0])?")
        default:
            return nil
        }
    }
}
