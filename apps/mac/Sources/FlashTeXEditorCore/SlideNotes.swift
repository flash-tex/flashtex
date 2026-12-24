import Foundation

/// Speaker notes from a beamer document's source: every frame with the
/// `\note{…}`s in it and after it, and which frame each page of the PDF
/// shows. The notes are read from the source because beamer leaves them out
/// of the PDF unless the document asks for them.
public enum SlideNotes {
    public struct Frame: Equatable, Sendable {
        /// 1-based lines from the frame's start to its `\end{frame}`.
        public var firstLine: Int
        public var lastLine: Int
        /// The notes as readable text, in order.
        public var notes: [String]
    }

    /// The frames of `text`, in order. Frames before `\begin{document}` (in
    /// `\AtBeginSection`, say) are not slides of their own and are left out.
    public static func frames(in text: String) -> [Frame] {
        let ns = NSString(string: text)
        let uses = LaTeXScan.uses(in: ns)
        let body = uses.first { $0.name == "begin" && $0.arg == "document" }.map { NSMaxRange($0.range) } ?? 0
        let starts = ProjectSearch.lineStarts(of: text)
        func line(_ offset: Int) -> Int { ProjectSearch.lineIndex(of: offset, in: starts) + 1 }
        var out: [Frame] = []
        var open: Int? // where the frame being read began
        var pending: [String] = []
        var skipUntil = 0
        for use in uses where use.range.location >= body && use.range.location >= skipUntil {
            switch use.name {
            case "begin" where use.arg == "frame":
                open = use.range.location
                pending = []
            case "end" where use.arg == "frame":
                guard let from = open else { continue }
                out.append(Frame(firstLine: line(from), lastLine: line(use.range.location), notes: pending))
                open = nil
                pending = []
            case "frame", "frame*":
                // `\frame<spec>[options]{…}`; its notes are inside the braces.
                guard open == nil, let arg = argument(of: use, in: ns) else { continue }
                let inner = ns.substring(with: arg)
                let found = LaTeXScan.uses(in: NSString(string: inner)).filter { $0.name == "note" }
                    .compactMap { note($0, in: NSString(string: inner)) }
                out.append(Frame(firstLine: line(use.range.location), lastLine: line(NSMaxRange(arg)), notes: found))
                skipUntil = NSMaxRange(arg)
            case "note":
                guard let text = note(use, in: ns) else { continue }
                if let arg = argument(of: use, in: ns) { skipUntil = NSMaxRange(arg) }
                if open != nil { pending.append(text) } else if !out.isEmpty { out[out.count - 1].notes.append(text) }
            default: break
            }
        }
        return out
    }

    /// The page ranges (0-based) of each frame, from the `.nav` file beamer
    /// writes: `\headcommand {\beamer@framepages {3}{4}}` for a frame on pages 3 and 4.
    public static func framePages(nav: String) -> [ClosedRange<Int>] {
        var out: [ClosedRange<Int>] = []
        for lineText in nav.split(whereSeparator: \.isNewline) {
            guard let at = lineText.range(of: "\\beamer@framepages") else { continue }
            let numbers = lineText[at.upperBound...].split(whereSeparator: { !$0.isNumber }).compactMap { Int($0) }
            guard numbers.count >= 2, numbers[0] >= 1, numbers[1] >= numbers[0] else { continue }
            out.append((numbers[0] - 1)...(numbers[1] - 1))
        }
        return out
    }

    /// A source line some of a page's glyphs come from.
    public struct Mark: Equatable, Hashable, Sendable {
        public var path: String
        public var line: Int
        public init(path: String, line: Int) { self.path = path; self.line = line }
    }

    /// The notes of every page: `marks[i]` counts page i's glyphs by source
    /// line. A page shows the frame most of its glyphs come from. A fragile
    /// frame's glyphs come from a file beamer writes, so a page (or, with
    /// `groups`, a frame's pages) without such a frame takes the one that
    /// must be there: when the known pages around it leave exactly as many
    /// frames of one file as pages. Otherwise it has none; a guess would
    /// show the wrong notes.
    public static func notes(pageCount: Int, marks: [Int: [Mark: Int]], groups: [ClosedRange<Int>], sources: [ProjectSearch.Source]) -> [[String]] {
        guard pageCount > 0 else { return [] }
        var framesOf: [String: [Frame]] = [:]
        for s in sources {
            let f = frames(in: s.text)
            if !f.isEmpty { framesOf[s.path] = f }
        }
        let units = pageUnits(pageCount: pageCount, groups: groups)
        var known: [(path: String, frame: Int)?] = units.map { unit in
            var votes: [Mark: Int] = [:] // keyed by path and frame index
            for page in unit {
                for (mark, n) in marks[page] ?? [:] {
                    guard let frames = framesOf[mark.path],
                          let k = frames.firstIndex(where: { mark.line >= $0.firstLine && mark.line <= $0.lastLine }) else { continue }
                    votes[Mark(path: mark.path, line: k), default: 0] += n
                }
            }
            return votes.max { ($0.value, $1.key.path, $1.key.line) < ($1.value, $0.key.path, $0.key.line) }
                .map { ($0.key.path, $0.key.line) }
        }
        var u = 0
        while u < units.count {
            guard known[u] == nil else { u += 1; continue }
            var end = u
            while end < units.count, known[end] == nil { end += 1 }
            let before = u > 0 ? known[u - 1] : nil
            let after = end < units.count ? known[end] : nil
            // A run at either end of the document is bounded by the file's own first or last frame.
            if let path = before?.path ?? after?.path, let frames = framesOf[path],
               before == nil || after == nil || before?.path == after?.path {
                let first = before.map { $0.frame + 1 } ?? 0
                let last = after.map { $0.frame } ?? frames.count
                if last - first == end - u, !groups.isEmpty || end - u == 1 {
                    for k in u..<end { known[k] = (path, first + k - u) }
                }
            }
            u = end
        }
        var out = [[String]](repeating: [], count: pageCount)
        for (unit, frame) in zip(units, known) {
            guard let frame, let notes = framesOf[frame.path]?[frame.frame].notes else { continue }
            for page in unit { out[page] = notes }
        }
        return out
    }

    /// `groups` when they cover the pages in order without gaps, else each page alone.
    static func pageUnits(pageCount: Int, groups: [ClosedRange<Int>]) -> [ClosedRange<Int>] {
        var next = 0
        for g in groups {
            guard g.lowerBound == next else { return (0..<pageCount).map { $0...$0 } }
            next = g.upperBound + 1
        }
        return next == pageCount ? groups : (0..<pageCount).map { $0...$0 }
    }

    // MARK: one note

    /// The braces' content of `\note<spec>[options]{…}` or `\frame<spec>[options]{…}`.
    private static func argument(of use: LaTeXScan.Use, in text: NSString) -> NSRange? {
        var p = use.range.location + 1 + (use.name as NSString).length
        let n = text.length
        while let q = CitationKeys.skipSpace(text, p), q < n {
            let c = text.character(at: q)
            if c == 0x3C { // `<…>`
                let r = text.range(of: ">", options: [], range: NSRange(location: q, length: n - q))
                guard r.location != NSNotFound else { return nil }
                p = NSMaxRange(r)
            } else if c == 0x5B {
                guard let close = CitationKeys.closing(text, from: q, open: 0x5B, close: 0x5D) else { return nil }
                p = close + 1
            } else if c == 0x7B {
                // Not `closing(…)`: a note may hold blank lines.
                return braced(text, from: q)
            } else {
                return nil
            }
        }
        return nil
    }

    private static func braced(_ text: NSString, from: Int) -> NSRange? {
        var depth = 0
        var i = from
        while i < text.length {
            let c = text.character(at: i)
            if c == 0x5C { i += 2; continue }
            if c == 0x25 {
                while i < text.length, text.character(at: i) != 0x0A, text.character(at: i) != 0x0D { i += 1 }
                continue
            }
            if c == 0x7B { depth += 1 } else if c == 0x7D {
                depth -= 1
                if depth == 0 { return NSRange(location: from + 1, length: i - from - 1) }
            }
            i += 1
        }
        return nil
    }

    private static func note(_ use: LaTeXScan.Use, in text: NSString) -> String? {
        guard let arg = argument(of: use, in: text) else { return nil }
        let head = text.substring(with: NSRange(location: use.range.location, length: arg.location - use.range.location))
        let s = readable(text.substring(with: arg))
        guard !s.isEmpty else { return nil }
        return head.contains("[item]") ? "• " + s : s
    }

    /// A note as text to read aloud from: comments gone, lines joined into
    /// paragraphs, `\item` a bullet, emphasis commands dropped and their text
    /// kept. Everything else (maths, other commands) stays as written.
    public static func readable(_ latex: String) -> String {
        var s = ""
        var escaped = false
        for line in latex.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
            .split(separator: "\n", omittingEmptySubsequences: false) {
            var kept = ""
            var comment = false
            escaped = false
            for c in line {
                if c == "%", !escaped { comment = true; break }
                kept.append(c)
                escaped = c == "\\" && !escaped
            }
            let trimmed = kept.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty {
                if !comment { s += "\n\n" }
            } else {
                s += (s.isEmpty || s.hasSuffix("\n") ? "" : " ") + trimmed
            }
        }
        func sub(_ pattern: String, _ template: String) {
            s = s.replacingOccurrences(of: pattern, with: template, options: .regularExpression)
        }
        for _ in 0..<4 { // nested emphasis, a few levels
            sub(#"\\(?:emph|textbf|textit|texttt|textsc|alert|structure|underline|enquote)(?:<[^>]*>)?\{([^{}]*)\}"#, "$1")
        }
        sub(#"\\(?:begin|end)\{(?:itemize|enumerate|description)\}(?:\[[^\]]*\])?"#, "\n")
        sub(#"\s*\\item(?![A-Za-z])(?:<[^>]*>)?(?:\[([^\]]*)\])?\s*"#, "\n• ")
        sub(#"\s*\\(?:par|medskip|bigskip|smallskip)(?![A-Za-z])\s*"#, "\n\n")
        sub(#"\s*\\\\(?:\[[^\]]*\])?\s*"#, "\n")
        sub(#"(?<!\\)~"#, " ")
        sub(#"\\([%&#_$])"#, "$1")
        sub(#"[ \t]+"#, " ")
        sub(#" ?\n ?"#, "\n")
        sub(#"\n{3,}"#, "\n\n")
        return s.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
