import Foundation

/// What the Outline can list, and what it lists until the user chooses
/// otherwise: the places a reader looks for, not every `\begin` and `\label`.
struct OutlineKinds: OptionSet, Hashable, Sendable {
    let rawValue: Int

    static let sections = OutlineKinds(rawValue: 1 << 0)
    static let slides = OutlineKinds(rawValue: 1 << 1)
    static let floats = OutlineKinds(rawValue: 1 << 2)
    static let theorems = OutlineKinds(rawValue: 1 << 3)
    static let environments = OutlineKinds(rawValue: 1 << 4)
    static let labels = OutlineKinds(rawValue: 1 << 5)

    static let standard: OutlineKinds = [.sections, .slides, .floats, .theorems]
    static let everything: OutlineKinds = [.sections, .slides, .floats, .theorems, .environments, .labels]
    static let defaultsKey = "outline.shown"

    /// The filter menu, in order.
    static let menu: [(kind: OutlineKinds, title: String)] = [
        (.sections, "Chapters and Sections"), (.slides, "Slides"), (.floats, "Figures and Tables"),
        (.theorems, "Theorems and Definitions"), (.environments, "Other Environments"), (.labels, "Labels"),
    ]
}

extension DocumentOutline.Item {
    /// `theorems`: the project's own theorem-like environments and what each prints.
    func outlineKind(theorems: [String: String]) -> OutlineKinds {
        switch kind {
        case .section: return .sections
        case .label: return .labels
        case .environment:
            if isSlide { return .slides }
            if DocumentOutline.floatEnvironments.contains(title) { return .floats }
            // A proof is part of the theorem before it.
            if title == "proof" || title == "solution" { return .environments }
            return theorems[title] != nil || DocumentOutline.theoremEnvironments.contains(title) ? .theorems : .environments
        }
    }

    /// The Outline's text for it: what is on the page, or its kind and name.
    func rowTitle(theorems: [String: String]) -> String {
        let name = self.name ?? ""
        func kind(_ word: String) -> String { name.isEmpty ? word : "\(word): \(name)" }
        switch outlineKind(theorems: theorems) {
        case .sections: return name.isEmpty ? "(untitled)" : name
        case .slides: return name.isEmpty ? "Untitled slide" : name
        case .floats: return kind(title.contains("figure") ? "Figure" : title.contains("table") ? "Table" : title.capitalized)
        case .theorems: return kind(theorems[title] ?? DocumentOutline.printedName(of: title))
        default: return title
        }
    }
}

extension DocumentOutline {
    /// "definition*" prints as "Definition" unless its declaration says otherwise.
    static func printedName(of environment: String) -> String {
        let name = environment.replacingOccurrences(of: "*", with: "")
        return name.prefix(1).uppercased() + name.dropFirst()
    }

    /// The theorem-like environments `text` declares, with the word each
    /// prints: `\newtheorem{thm}{Theorem}`, `\declaretheorem[name=Theorem]{thm}`,
    /// `\newtcbtheorem{thm}{Theorem}{…}`, and a document's own command of that
    /// kind (`\newshadedtheorem`, `\newthmenv`).
    static func declaredTheorems(in text: String) -> [String: String] {
        let ns = text as NSString
        var out: [String: String] = [:]
        for m in theoremPattern.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
            func group(_ i: Int) -> String? { m.range(at: i).location == NSNotFound ? nil : ns.substring(with: m.range(at: i)) }
            guard let name = group(2) else { continue }
            let given = group(1)?.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.first { $0.hasPrefix("name=") }
                .map { String($0.dropFirst(5)).trimmingCharacters(in: CharacterSet(charactersIn: "{} ")) }
            let printed = given ?? group(3).flatMap { $0.first?.isUppercase == true ? $0 : nil }
            out[name] = printed.map(onPage) ?? printedName(of: name)
        }
        return out
    }

    private static let theoremPattern = try! NSRegularExpression(pattern:
        #"\\(?:new|declare)[A-Za-z]*?(?:theorem|thm)(?!style)[A-Za-z]*\*?(?:\[([^\]]*)\])?\{([A-Za-z*]+)\}(?:\[[^\]]*\])?(?:\{([^{}\n]*)\})?"#)

    // MARK: definitions

    private static let definitionPattern = try! NSRegularExpression(pattern:
        #"\\(?:((?:re)?new|provide)commandx?|(DeclareRobustCommand)|((?:lst)?(?:re)?newenvironment)|((?:New|Renew|Provide|Declare)(?:Expandable)?DocumentCommand)|((?:New|Renew|Provide|Declare)DocumentEnvironment)|([egx]?def))(?![A-Za-z])\*?"#)

    /// Where `text` defines commands and environments, in order: a heading or
    /// a label in there is a template, not a place in the document.
    static func definitions(in ns: NSString) -> [NSRange] {
        var out: [NSRange] = []
        for m in definitionPattern.matches(in: ns as String, range: NSRange(location: 0, length: ns.length)) {
            if let last = out.last, m.range.location < NSMaxRange(last) { continue } // defined by the one before
            func has(_ i: Int) -> Bool { m.range(at: i).location != NSNotFound }
            // The groups after the name.
            let groups = has(5) ? 3 : has(3) || has(4) ? 2 : 1
            if let end = endOfDefinition(in: ns, from: NSMaxRange(m.range), groups: groups, isDef: has(6)) {
                out.append(NSRange(location: m.range.location, length: end - m.range.location))
            }
        }
        return out
    }

    private static func endOfDefinition(in ns: NSString, from start: Int, groups: Int, isDef: Bool) -> Int? {
        var i = start, named = false, left = groups
        while i < ns.length {
            switch ns.character(at: i) {
            case 0x20, 0x09, 0x0A, 0x0D: i += 1
            case 0x25: i = NSMaxRange(ns.lineRange(for: NSRange(location: i, length: 0))) // a comment
            case 0x5C where !named:
                named = true
                i += 1
                while i < ns.length, let c = UnicodeScalar(ns.character(at: i)), c.isASCII, c.properties.isAlphabetic || c == "@" { i += 1 }
                if ns.character(at: i - 1) == 0x5C { i += 1 } // `\,`
            case 0x5B where !isDef:
                guard let end = groupEnd(in: ns, from: i, open: 0x5B, close: 0x5D) else { return nil }
                i = end
            case 0x7B:
                guard let end = groupEnd(in: ns, from: i, open: 0x7B, close: 0x7D) else { return nil }
                i = end
                if named { left -= 1 } else { named = true }
                if left == 0 { return i }
            default:
                guard isDef, named else { return nil }
                i += 1 // its parameters
            }
        }
        return nil
    }

    /// The end of the group opened at `from`; comments and escaped characters
    /// in it do not count. Nil when it is not closed.
    static func groupEnd(in ns: NSString, from: Int, open: unichar, close: unichar) -> Int? {
        var i = from, depth = 0, braces = 0
        while i < ns.length {
            let c = ns.character(at: i)
            if c == 0x5C { i += 2; continue }
            if c == 0x25 { i = NSMaxRange(ns.lineRange(for: NSRange(location: i, length: 0))); continue }
            if open == 0x5B, c == 0x7B { braces += 1 } else if open == 0x5B, c == 0x7D { braces -= 1 }
            if braces == 0 {
                if c == open { depth += 1 } else if c == close { depth -= 1; if depth == 0 { return i + 1 } }
            }
            i += 1
        }
        return nil
    }

    // MARK: text as printed

    private static let withoutText: Set<String> = [
        "label", "index", "nindex", "footnote", "footnotemark", "thanks", "vspace", "hspace", "phantom", "vphantom", "hphantom",
        "cite", "citep", "citet", "autocite", "textcite", "parencite",
    ]
    /// Numbers only the compile knows.
    private static let references: Set<String> = ["ref", "Ref", "cref", "Cref", "autoref", "eqref", "pageref", "nameref"]
    private static let silent: Set<String> = [
        "bfseries", "mdseries", "itshape", "slshape", "scshape", "upshape", "rmfamily", "sffamily", "ttfamily", "normalfont", "em", "bf", "it", "tt", "sc", "sf",
        "tiny", "scriptsize", "footnotesize", "small", "normalsize", "large", "Large", "LARGE", "huge", "Huge",
        "protect", "noindent", "centering", "relax", "ignorespaces", "unskip", "nobreak", "leavevmode", "boldmath", "unboldmath", "xspace",
    ]
    private static let symbols: [String: String] = [
        "ss": "ß", "ae": "æ", "AE": "Æ", "oe": "œ", "OE": "Œ", "o": "ø", "O": "Ø", "aa": "å", "AA": "Å", "l": "ł", "L": "Ł", "i": "ı", "j": "ȷ",
        "dots": "…", "ldots": "…", "textellipsis": "…", "textemdash": "—", "textendash": "–", "S": "§", "P": "¶", "copyright": "©",
        "textbackslash": "\\", "quad": " ", "qquad": " ", "par": " ", "newline": " ", "linebreak": " ", "space": " ", "nobreakspace": " ",
    ]
    private static let accents: [Character: Character] = [
        "`": "\u{300}", "'": "\u{301}", "^": "\u{302}", "~": "\u{303}", "=": "\u{304}", "u": "\u{306}", ".": "\u{307}", "\"": "\u{308}",
        "r": "\u{30A}", "H": "\u{30B}", "v": "\u{30C}", "d": "\u{323}", "c": "\u{327}", "k": "\u{328}", "b": "\u{331}",
    ]

    /// A title as a reader sees it, as far as that can be told from the
    /// source alone: labels, index entries and formatting gone, their text
    /// kept, accents and dashes as printed, maths as it is written. A command
    /// of the document's own that takes no text shows its name.
    static func onPage(_ tex: String) -> String {
        let s = Array(tex)
        var out = "", i = 0
        /// The group or single character at `i`.
        func argument() -> String? {
            while i < s.count, s[i].isWhitespace { i += 1 }
            guard i < s.count, s[i] != "}" else { return nil }
            guard s[i] == "{" else {
                let from = i
                i += 1
                if s[from] == "\\" { while i < s.count, s[i].isASCII, s[i].isLetter { i += 1 } }
                return String(s[from ..< i])
            }
            let from = i + 1
            var depth = 0
            while i < s.count {
                if s[i] == "\\" { i += 2; continue }
                if s[i] == "{" { depth += 1 } else if s[i] == "}" { depth -= 1 }
                i += 1
                if depth == 0 { return String(s[from ..< i - 1]) }
            }
            i = s.count
            return from < i ? String(s[from ..< i]) : ""
        }
        func skipOption() {
            guard i < s.count, s[i] == "[", let end = s[i...].firstIndex(of: "]") else { return }
            i = end + 1
        }
        func accented(_ mark: Character) {
            let base = argument().map(onPage) ?? ""
            let letter = base == "ı" ? "i" : base == "ȷ" ? "j" : base
            out += (letter.prefix(1) + String(mark)).precomposedStringWithCanonicalMapping + letter.dropFirst()
        }
        while i < s.count {
            let c = s[i]
            i += 1
            switch c {
            case "$":
                let end = s[i...].firstIndex(of: "$").map { $0 + 1 } ?? s.count
                out += String(s[i - 1 ..< end])
                i = end
            case "{", "}": continue
            case "~": out += " "
            case "-":
                var n = 1
                while n < 3, i < s.count, s[i] == "-" { n += 1; i += 1 }
                out += n == 3 ? "—" : n == 2 ? "–" : "-"
            case "`", "'":
                let double = i < s.count && s[i] == c
                if double { i += 1 }
                out += c == "`" ? (double ? "“" : "‘") : (double ? "”" : "’")
            case "\\":
                guard i < s.count else { continue }
                if s[i].isASCII, s[i].isLetter {
                    let from = i
                    while i < s.count, s[i].isASCII, s[i].isLetter { i += 1 }
                    let name = String(s[from ..< i])
                    if i < s.count, s[i] == "*" { i += 1 }
                    if name.count == 1, let mark = accents[name.first!] { accented(mark); continue }
                    if references.contains(name) { _ = argument(); out += "…"; continue }
                    if withoutText.contains(name) { skipOption(); _ = argument(); continue }
                    if name == "texorpdfstring" { _ = argument(); out += onPage(argument() ?? ""); continue }
                    if name == "textcolor" || name == "href" { skipOption(); _ = argument(); continue } // its text follows
                    let takesText = i < s.count && (s[i] == "{" || s[i] == "[")
                    let spaced = i
                    while i < s.count, s[i].isWhitespace { i += 1 }
                    if let symbol = symbols[name] { out += symbol } else if silent.contains(name) { continue }
                    else if !takesText || s[i...].starts(with: ["{", "}"]) { out += name; if spaced < i { out += " " } } // `\Licence`, `\LaTeX{}`
                    else { skipOption() }
                    continue
                }
                let symbol = s[i]
                i += 1
                switch symbol {
                case "(":
                    let rest = String(s[i...])
                    let maths = rest.range(of: "\\)").map { String(rest[..<$0.lowerBound]) } ?? rest
                    out += "$" + maths + "$"
                    i = min(s.count, i + maths.count + 2)
                case "&", "%", "$", "#", "_", "{", "}": out.append(symbol)
                case "\\", " ", ",", ";", ":": out += " "
                default: if let mark = accents[symbol] { accented(mark) }
                }
            default: out.append(c)
            }
        }
        return out.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }
}
