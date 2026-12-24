import Foundation

/// The visual table editor's model (Editor › Edit Table…, docs/user/gui.md):
/// a `tabular`, `tabular*`, `tabularx`, `tabulary`, `array` or `longtable`
/// read as rows and cells, edited, and written back.
///
/// The source text is the model. `Table` keeps the environment's text
/// exactly as written plus the offsets of what it understood (rows, cells,
/// the rules between rows, the column spec); every operation is an edit of
/// that text at those offsets followed by a fresh parse. Nothing is ever
/// re-rendered from the parsed form, so text the editor does not understand
/// (comments, `\multirow`, `\rowcolor`, `\cline`, `\\[2pt]`, `\\*`,
/// `\tabularnewline`, `\verb`, a nested `tabular`, longtable's `\endhead`,
/// the source's spacing and alignment, CRLF) stays byte for byte: opening and
/// applying with no change is the identity, and changing one cell changes
/// only that cell's text. What an operation cannot do safely (delete a
/// column a `\multicolumn` runs through, change a spec it cannot read) it
/// refuses with a plain `Refusal` instead of guessing.
///
/// Typed text is LaTeX as is; `cellProblem` refuses text that would break
/// the table (unbalanced braces, a bare `&`, `\\`, a `%` that would comment
/// out the rest of the row). Pasted plain text is escaped first
/// (`escapePlainText`, TableText.swift). Offsets are UTF-16, as the editors'.
/// Foundation only: shared with the iPad.
public enum LaTeXTable {
    /// The environments the editor opens.
    public static let environments: [String] = ["tabular", "tabular*", "tabularx", "tabulary", "array", "longtable"]
    /// Environments with a width argument before the column spec.
    static let widthArgument: Set<String> = ["tabular*", "tabularx", "tabulary"]

    /// Why an operation was not done; `message` is shown and spoken as is.
    public struct Refusal: Error, Equatable, Sendable, CustomStringConvertible {
        public var message: String
        public init(_ message: String) { self.message = message }
        public var description: String { message }
    }

    /// How rules between rows are written: `\hline`, or booktabs'
    /// `\toprule` / `\midrule` / `\bottomrule`.
    public enum RuleStyle: String, Equatable, Sendable, CaseIterable {
        case hline, booktabs
    }

    // MARK: public view of a table

    /// One cell as the grid shows it.
    public struct Cell: Equatable, Sendable {
        /// The editable text: the cell as written without its surrounding
        /// blanks and comments; for a `\multicolumn` (or `\multirow`) cell,
        /// the content argument only.
        public var text: String
        /// The first column it covers (0-based) and how many it covers.
        public var column: Int
        public var span: Int
        /// The `\multicolumn{n}{spec}{…}` spec, for a spanning cell.
        public var multicolumnSpec: String?
        /// `\multirow{n}`'s row count (negative spans upwards), shown as a note.
        public var rowSpan: Int?
        /// Comments inside the cell, kept as written (shown, not edited).
        public var comments: [String]
        /// The cell's text as written, `\multicolumn` wrapper included.
        public var source: String
        /// The `\multicolumn` count is not a number: column operations refuse.
        public var spanUnknown: Bool
    }

    /// One row of cells (a data row of the table).
    public struct Row: Equatable, Sendable {
        public var cells: [Cell]
        /// What ends the row as written (`\\`, `\\[2pt]`, `\\*`,
        /// `\tabularnewline`, …); empty for a last row written without one.
        public var terminator: String
        /// The columns the row's cells cover.
        public var span: Int { cells.reduce(0) { $0 + $1.span } }
        /// The cell covering `column`, with its index in `cells`.
        public func cell(atColumn column: Int) -> (index: Int, cell: Cell)? {
            for (i, c) in cells.enumerated() where c.column <= column && column < c.column + c.span { return (i, c) }
            return nil
        }
    }

    /// What lies between two rows (or above the first / below the last):
    /// rules and the row-level pieces the grid shows read-only.
    public struct Boundary: Equatable, Sendable {
        /// A full-width rule (`\hline`, `\toprule`, `\midrule`, `\bottomrule`) is there.
        public var hasRule: Bool
        /// Those rules as written.
        public var rules: [String]
        /// Everything else, read-only: comments, `\cline`/`\cmidrule`,
        /// `\rowcolor`, `\addlinespace`, `\noalign{…}`, longtable's
        /// `\endhead`, a longtable `\caption` row, a `\kill` row.
        public var notes: [String]
    }

    /// One column of the spec.
    public struct Column: Equatable, Sendable {
        /// The column's spec as written (`l`, `p{3cm}`, `X`, `>{\bfseries}c`).
        public var spec: String
        /// `l`/`c`/`r` (`L`/`C`/`R`/`J` in tabulary) when the alignment can be
        /// set from the grid; nil for `p{…}`, `X` and other columns.
        public var alignment: Character?
    }

    // MARK: the table

    public struct Table: Equatable, Sendable {
        /// `\begin{env}` through `\end{env}`, exactly as written.
        public let source: String
        public let environment: String
        /// Indentation of the `\begin` line and one indent step: used only
        /// where a row or rule is added to a table that has no row to copy from.
        public let beginIndent: String
        public let indentUnit: String
        /// The spec's columns; nil (and `specProblem` set) when it cannot be read.
        public let columns: [Column]?
        public let specProblem: String?
        /// The spec as written (between its braces).
        public let specText: String
        public let rows: [Row]
        /// `rows.count + 1` boundaries: before row 0, …, after the last row.
        public let boundaries: [Boundary]
        /// The spec's column count, or the widest row when that is wider.
        public let columnCount: Int
        /// `"\r\n"` when the table is written with CRLF, else `"\n"`.
        public let newline: String

        let u: [UInt16]
        let spec: ColumnSpec?
        let specRange: Range<Int>
        let bodyRange: Range<Int>
        let segments: [Segment]
        /// Segment index of each data row.
        let dataSegments: [Int]
        let cellRanges: [[CellRange]]
    }

    // MARK: internal parse results

    struct Piece: Equatable, Sendable {
        var range: Range<Int>
        var name: String
        var isFullRule: Bool
    }

    struct Segment: Equatable, Sendable {
        var start: Int
        var leadEnd: Int
        var contentEnd: Int
        var end: Int
        var pieces: [Piece]
        var amps: [Int]
        var terminator: String
        var kind: TerminatorKind?
        var isData: Bool
    }

    enum TerminatorKind: Equatable, Sendable { case rowBreak, kill, longtableEnd }

    struct CellRange: Equatable, Sendable {
        var raw: Range<Int>
        var core: Range<Int>
        var edit: Range<Int>
        var span: Int
        var spanKnown: Bool
        /// The digits of `\multicolumn{n}`.
        var spanNumber: Range<Int>?
        var rowSpan: Int?
        var multicolumnSpec: String?
        var comments: [String]
    }

    struct ColumnSpec: Equatable, Sendable {
        struct Col: Equatable, Sendable {
            /// The column with its `>{…}` prefixes and `<{…}` suffixes (for a
            /// column of a `*{n}{…}` group: the whole group).
            var unit: Range<Int>
            /// The letter and its arguments (`p{3cm}`).
            var token: Range<Int>
            var letter: UInt16
            var repeated: Bool
        }
        var columns: [Col]
        var hasRepeat: Bool
        /// Range of each `*{n}{…}` group.
        var repeats: [(range: Range<Int>, count: Int, inner: Range<Int>)]

        static func == (a: ColumnSpec, b: ColumnSpec) -> Bool {
            a.columns == b.columns && a.hasRepeat == b.hasRepeat && a.repeats.map(\.range) == b.repeats.map(\.range)
        }
    }
}

// MARK: - lexical helpers (UTF-16)

extension LaTeXTable {
    typealias U = UInt16
    static let backslash: U = 0x5C, lbrace: U = 0x7B, rbrace: U = 0x7D, percent: U = 0x25, amp: U = 0x26
    static let newlineU: U = 0x0A, cr: U = 0x0D, space: U = 0x20, tab: U = 0x09
    static let lbracket: U = 0x5B, rbracket: U = 0x5D, star: U = 0x2A, lparen: U = 0x28, rparen: U = 0x29

    @inline(__always) static func isLetter(_ c: U) -> Bool { (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A) }
    @inline(__always) static func isBlank(_ c: U) -> Bool { c == space || c == tab }
    @inline(__always) static func isWhite(_ c: U) -> Bool { c == space || c == tab || c == newlineU || c == cr }

    static func string(_ u: [U], _ r: Range<Int>) -> String { String(decoding: u[r], as: UTF16.self) }

    /// The control word at `i` (`\name`, letters only): its name and end.
    static func controlWord(_ u: [U], _ i: Int, _ end: Int) -> (name: String, end: Int)? {
        guard i + 1 < end, u[i] == backslash, isLetter(u[i + 1]) else { return nil }
        var j = i + 1
        while j < end, isLetter(u[j]) { j += 1 }
        return (string(u, (i + 1)..<j), j)
    }

    /// End (exclusive) of the comment starting at `i`: the line's end, its newline not included.
    static func commentEnd(_ u: [U], _ i: Int, _ end: Int) -> Int {
        var j = i
        while j < end, u[j] != newlineU { j += 1 }
        return j
    }

    /// The balanced group opened at `i` (`{…}`, `[…]` or `(…)`): its end
    /// (after the closer). Escapes and comments are skipped; braces nest
    /// inside brackets. Nil when unclosed.
    static func groupEnd(_ u: [U], _ i: Int, _ end: Int) -> Int? {
        guard i < end else { return nil }
        let open = u[i]
        let close: U = open == lbrace ? rbrace : open == lbracket ? rbracket : open == lparen ? rparen : 0
        guard close != 0 else { return nil }
        var depth = 0 // braces inside a bracket group
        var j = i + 1
        while j < end {
            let c = u[j]
            if c == backslash { j += 2; continue }
            if c == percent { j = commentEnd(u, j, end); continue }
            if open != lbrace {
                if c == lbrace { depth += 1 } else if c == rbrace { depth -= 1 } else if c == close, depth <= 0 { return j + 1 }
            } else {
                if c == lbrace { depth += 1 } else if c == rbrace { if depth == 0 { return j + 1 }; depth -= 1 }
            }
            j += 1
        }
        return nil
    }

    /// `i` past spaces and tabs (and newlines when `newlines`).
    static func skipBlanks(_ u: [U], _ i: Int, _ end: Int, newlines: Bool) -> Int {
        var j = i
        while j < end, isBlank(u[j]) || (newlines && (u[j] == newlineU || u[j] == cr)) { j += 1 }
        return j
    }

    /// What LaTeX's `\@ifnextchar` skips: spaces and at most one line end
    /// (a blank line is a paragraph, not a space).
    static func skipSpaceToken(_ u: [U], _ i: Int, _ end: Int) -> Int {
        var j = skipBlanks(u, i, end, newlines: false)
        if j < end, u[j] == cr { j += 1 }
        if j < end, u[j] == newlineU {
            let k = skipBlanks(u, j + 1, end, newlines: false)
            if k < end, u[k] == newlineU || u[k] == cr { return i } // a blank line: stop before it
            j = k
        }
        return j
    }

    /// Commands that end a row: `\\`-like (`\tabularnewline`, `\cr`, `\crcr`),
    /// longtable's `\kill` and the head/foot markers.
    static let rowBreakWords: Set<String> = ["tabularnewline", "cr", "crcr"]
    static let longtableEnds: Set<String> = ["endhead", "endfirsthead", "endfoot", "endlastfoot"]

    /// Environments whose bodies are skipped whole (their text is never a separator).
    static let skippedEnvironments: Set<String> = SyntaxHighlighter.verbatimEnvironments.union(["comment"])

    enum Token {
        case separator(Int)
        case terminator(Range<Int>, TerminatorKind)
        /// A control word at the table's own level (not a terminator).
        case control(String, Range<Int>)
        case unterminatedVerb(Int)
        case strayClose(Int)
        case strayEnd(String, Int)
    }

    /// Walks `u[a..<b]` the way TeX reads an alignment: `&` and `\\` count
    /// only outside braces, nested environments, `\verb`, verbatim bodies
    /// and comments. Returns the brace depth and open environments left at
    /// the end (both empty for balanced text).
    @discardableResult
    static func walk(_ u: [U], _ a: Int, _ b: Int, _ visit: (Token) -> Void) -> (depth: Int, environments: [String]) {
        var i = a
        var depth = 0
        var envs: [String] = []
        var top: Bool { depth == 0 && envs.isEmpty }
        while i < b {
            let c = u[i]
            if c == percent { i = commentEnd(u, i, b); continue }
            if c == lbrace { depth += 1; i += 1; continue }
            if c == rbrace {
                if depth == 0 { visit(.strayClose(i)) } else { depth -= 1 }
                i += 1; continue
            }
            if c == amp { if top { visit(.separator(i)) }; i += 1; continue }
            guard c == backslash else { i += 1; continue }
            guard i + 1 < b else { i += 1; continue }
            if let (name, nameEnd) = controlWord(u, i, b) {
                var j = nameEnd
                if name == "verb" {
                    if j < b, u[j] == star { j += 1 }
                    guard j < b, !isWhite(u[j]) else { visit(.unterminatedVerb(i)); i = j; continue }
                    let d = u[j]
                    var k = j + 1
                    while k < b, u[k] != d, u[k] != newlineU { k += 1 }
                    if k < b, u[k] == d { i = k + 1 } else { visit(.unterminatedVerb(i)); i = k }
                    continue
                }
                if name == "begin" || name == "end" {
                    let k = skipBlanks(u, j, b, newlines: false)
                    if k < b, u[k] == lbrace, let e = groupEnd(u, k, b) {
                        let env = string(u, (k + 1)..<(e - 1))
                        if name == "begin" {
                            if skippedEnvironments.contains(env) {
                                let closer = Array("\\end{\(env)}".utf16)
                                var p = e
                                var found = b
                                while p + closer.count <= b {
                                    if u[p] == backslash, Array(u[p..<(p + closer.count)]) == closer { found = p + closer.count; break }
                                    p += 1
                                }
                                i = found
                                continue
                            }
                            envs.append(env)
                        } else if let at = envs.lastIndex(of: env) {
                            envs.removeSubrange(at...)
                        } else {
                            visit(.strayEnd(env, i))
                        }
                        i = e
                        continue
                    }
                    i = j
                    continue
                }
                if top {
                    if rowBreakWords.contains(name) {
                        let end = name == "tabularnewline" ? breakArguments(u, j, b) : j
                        visit(.terminator(i..<end, .rowBreak)); i = end; continue
                    }
                    if name == "kill" { visit(.terminator(i..<j, .kill)); i = j; continue }
                    if longtableEnds.contains(name) { visit(.terminator(i..<j, .longtableEnd)); i = j; continue }
                    visit(.control(name, i..<j))
                }
                i = j
                continue
            }
            // A control symbol: `\\` ends a row at the table's level.
            if u[i + 1] == backslash, top {
                let end = breakArguments(u, i + 2, b)
                visit(.terminator(i..<end, .rowBreak))
                i = end
                continue
            }
            i += 2
        }
        return (depth, envs)
    }

    /// After `\\` / `\tabularnewline`: a `*` and a `[dimen]`, as LaTeX reads
    /// them (spaces and one line end may come before either).
    static func breakArguments(_ u: [U], _ i: Int, _ b: Int) -> Int {
        var end = i
        var j = skipSpaceToken(u, i, b)
        if j < b, u[j] == star { end = j + 1; j = skipSpaceToken(u, j + 1, b) }
        if j < b, u[j] == lbracket, let e = groupEnd(u, j, b) { end = e }
        return end
    }

    // MARK: row-level commands

    /// Row-level commands the editor recognises at the start of a row, with
    /// their arguments: `[` optional bracket, `(` optional parenthesis, `{` a
    /// braced argument. Full rules are the ones the grid toggles.
    static let leadCommands: [String: String] = [
        "hline": "", "toprule": "[(", "midrule": "[(", "bottomrule": "[(",
        "cmidrule": "[({", "cline": "{", "cdashline": "{", "hdashline": "[", "hhline": "{",
        "Xhline": "{", "Xcline": "{{", "specialrule": "{{{", "addlinespace": "[", "morecmidrules": "",
        "rowcolor": "[{[[", "arrayrulecolor": "[{", "noalign": "{", "pagebreak": "[", "nopagebreak": "[", "newpage": "",
    ]
    static let fullRules: Set<String> = ["hline", "toprule", "midrule", "bottomrule"]
    static let booktabsRules: Set<String> = ["toprule", "midrule", "bottomrule", "cmidrule", "addlinespace", "specialrule"]

    /// The row-level piece at `i`, if one starts there: its end.
    static func leadPiece(_ u: [U], _ i: Int, _ b: Int) -> (name: String, end: Int)? {
        guard let (name, j) = controlWord(u, i, b), let pattern = leadCommands[name] else { return nil }
        var end = j
        for p in pattern.utf16 {
            let k = skipBlanks(u, end, b, newlines: p == lbrace)
            if k < b, u[k] == p, let e = groupEnd(u, k, b) { end = e } else if p == lbrace { return nil }
        }
        return (name, end)
    }
}

// MARK: - parsing

extension LaTeXTable {
    /// Parses `source`, the whole environment (`\begin{…}` through `\end{…}`).
    public static func parse(_ source: String, beginIndent: String = "", indentUnit: String = "  ") -> Result<Table, Refusal> {
        let u = Array(source.utf16)
        let n = u.count
        // \begin{env}
        guard let (begin, afterBegin) = controlWord(u, 0, n), begin == "begin" else { return .failure(Refusal("The text is not a \\begin{…} environment.")) }
        let k = skipBlanks(u, afterBegin, n, newlines: false)
        guard k < n, u[k] == lbrace, let envEnd = groupEnd(u, k, n) else { return .failure(Refusal("The \\begin has no environment name.")) }
        let env = string(u, (k + 1)..<(envEnd - 1))
        guard environments.contains(env) else { return .failure(Refusal("\\begin{\(env)} is not a table environment the editor opens.")) }
        // \end{env} at the very end.
        let closer = Array("\\end".utf16)
        var endTag = -1
        var p = n - closer.count
        while p >= envEnd { if Array(u[p..<(p + closer.count)]) == closer { endTag = p; break }; p -= 1 }
        guard endTag >= 0 else { return .failure(Refusal("\\begin{\(env)} has no \\end{\(env)}.")) }
        let q = skipBlanks(u, endTag + closer.count, n, newlines: false)
        guard q < n, u[q] == lbrace, let closeEnd = groupEnd(u, q, n), closeEnd == n, string(u, (q + 1)..<(closeEnd - 1)) == env else {
            return .failure(Refusal("\\begin{\(env)} has no \\end{\(env)}."))
        }
        // Arguments: [pos] / {width} then the spec.
        var i = envEnd
        func argument(_ open: U, required: Bool) -> Range<Int>?? {
            var j = i
            while true { // spaces, line ends and comments between arguments
                j = skipBlanks(u, j, endTag, newlines: true)
                if j < endTag, u[j] == percent { j = commentEnd(u, j, endTag); continue }
                break
            }
            guard j < endTag, u[j] == open, let e = groupEnd(u, j, endTag) else { return required ? .some(nil) : .none }
            i = e
            return .some((j + 1)..<(e - 1))
        }
        if widthArgument.contains(env) {
            guard case .some(.some) = argument(lbrace, required: true) else { return .failure(Refusal("\\begin{\(env)} has no width argument.")) }
        }
        _ = argument(lbracket, required: false)
        guard case .some(.some(let specRange)) = argument(lbrace, required: true) else {
            return .failure(Refusal("\\begin{\(env)} has no column spec."))
        }
        let bodyRange = i..<endTag
        let newline = source.contains("\r\n") ? "\r\n" : "\n"

        // The spec.
        var spec: ColumnSpec?
        var specProblem: String?
        switch parseSpec(u, specRange) {
        case .success(let s): spec = s
        case .failure(let r): specProblem = r.message
        }

        // Segments: the body cut at its row terminators.
        var cuts: [(Range<Int>, TerminatorKind)] = []
        var amps: [Int] = []
        walk(u, bodyRange.lowerBound, bodyRange.upperBound) { t in
            switch t {
            case .separator(let at): amps.append(at)
            case .terminator(let r, let kind): cuts.append((r, kind))
            default: break
            }
        }
        var segments: [Segment] = []
        var start = bodyRange.lowerBound
        var ampIndex = 0
        func segment(to contentEnd: Int, end: Int, kind: TerminatorKind?) {
            var mine: [Int] = []
            while ampIndex < amps.count, amps[ampIndex] < contentEnd { mine.append(amps[ampIndex]); ampIndex += 1 }
            // Row-level pieces and blanks before the first cell.
            var j = start
            var pieces: [Piece] = []
            let stop = mine.first ?? contentEnd
            while j < stop {
                if isWhite(u[j]) { j += 1; continue }
                if u[j] == percent {
                    let e = commentEnd(u, j, stop)
                    pieces.append(Piece(range: j..<e, name: "%", isFullRule: false))
                    j = e; continue
                }
                if let (name, e) = leadPiece(u, j, stop) {
                    pieces.append(Piece(range: j..<e, name: name, isFullRule: fullRules.contains(name)))
                    j = e; continue
                }
                break
            }
            let terminator = string(u, contentEnd..<end)
            let blank = mine.isEmpty && contentExtent(u, j..<contentEnd).core.isEmpty
            var isData: Bool
            if blank {
                isData = kind == .rowBreak
            } else {
                isData = kind != .kill
                if env == "longtable", let (w, _) = controlWord(u, j, contentEnd), w == "caption" { isData = false }
            }
            segments.append(Segment(start: start, leadEnd: j, contentEnd: contentEnd, end: end, pieces: pieces, amps: mine,
                                    terminator: terminator, kind: kind, isData: isData))
            start = end
        }
        for (r, kind) in cuts { segment(to: r.lowerBound, end: r.upperBound, kind: kind) }
        segment(to: bodyRange.upperBound, end: bodyRange.upperBound, kind: nil)

        // Cells of the data rows.
        var dataSegments: [Int] = []
        var cellRanges: [[CellRange]] = []
        var rows: [Row] = []
        for (si, s) in segments.enumerated() where s.isData {
            dataSegments.append(si)
            var bounds = [s.leadEnd]
            for a in s.amps { bounds.append(a); bounds.append(a + 1) }
            bounds.append(s.contentEnd)
            var cells: [CellRange] = []
            var publicCells: [Cell] = []
            var column = 0
            for c in stride(from: 0, to: bounds.count, by: 2) {
                let cell = cellRange(u, bounds[c]..<bounds[c + 1])
                cells.append(cell)
                publicCells.append(Cell(text: string(u, cell.edit), column: column, span: cell.span, multicolumnSpec: cell.multicolumnSpec,
                                        rowSpan: cell.rowSpan, comments: cell.comments, source: string(u, cell.core), spanUnknown: !cell.spanKnown))
                column += cell.span
            }
            cellRanges.append(cells)
            rows.append(Row(cells: publicCells, terminator: s.terminator))
        }

        // Boundaries: the segments between data rows.
        var boundaries: [Boundary] = []
        var from = 0
        for b in 0...dataSegments.count {
            let to = b < dataSegments.count ? dataSegments[b] : segments.count - 1
            var boundary = Boundary(hasRule: false, rules: [], notes: [])
            if from <= to {
                for si in from...to {
                    if b < dataSegments.count, si == to {
                        addPieces(segments[si], u, &boundary)
                    } else if b == dataSegments.count || si < to {
                        addPieces(segments[si], u, &boundary)
                        let s = segments[si]
                        let rest = contentExtent(u, s.leadEnd..<s.contentEnd).core
                        let text = (rest.isEmpty ? "" : string(u, rest)) + s.terminator
                        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                        if !trimmed.isEmpty { boundary.notes.append(trimmed) }
                    }
                }
            }
            boundaries.append(boundary)
            from = to + 1
        }

        let specCount = spec?.columns.count ?? 0
        let widest = rows.map(\.span).max() ?? 0
        let table = Table(source: source, environment: env, beginIndent: beginIndent, indentUnit: indentUnit,
                          columns: spec.map { s in s.columns.map { Column(spec: string(u, $0.repeated ? $0.token : $0.unit), alignment: alignment(of: $0.letter, in: env)) } },
                          specProblem: specProblem, specText: string(u, specRange), rows: rows, boundaries: boundaries,
                          columnCount: max(specCount, widest, 1), newline: newline,
                          u: u, spec: spec, specRange: specRange, bodyRange: bodyRange, segments: segments,
                          dataSegments: dataSegments, cellRanges: cellRanges)
        return .success(table)
    }

    static func addPieces(_ s: Segment, _ u: [U], _ boundary: inout Boundary) {
        for p in s.pieces {
            let text = string(u, p.range)
            if p.isFullRule { boundary.hasRule = true; boundary.rules.append(text) } else { boundary.notes.append(text) }
        }
    }

    static func alignment(of letter: U, in env: String) -> Character? {
        switch letter {
        case 0x6C, 0x63, 0x72: return Character(UnicodeScalar(UInt8(letter))) // l c r
        case 0x4C, 0x43, 0x52, 0x4A: return env == "tabulary" ? Character(UnicodeScalar(UInt8(letter))) : nil // L C R J
        default: return nil
        }
    }

    /// The first and last character of `range` that are not blanks or
    /// comments, and the comments.
    static func contentExtent(_ u: [U], _ range: Range<Int>) -> (core: Range<Int>, comments: [String]) {
        var first: Int?
        var last = range.lowerBound
        var comments: [String] = []
        var i = range.lowerBound
        let b = range.upperBound
        while i < b {
            let c = u[i]
            if isWhite(c) { i += 1; continue }
            if c == percent {
                let e = commentEnd(u, i, b)
                comments.append(string(u, i..<e))
                i = e; continue
            }
            if first == nil { first = i }
            if c == backslash, i + 1 < b {
                if let (name, j) = controlWord(u, i, b) {
                    var e = j
                    if name == "verb" {
                        if e < b, u[e] == star { e += 1 }
                        if e < b, !isWhite(u[e]) {
                            let d = u[e]
                            var k = e + 1
                            while k < b, u[k] != d, u[k] != newlineU { k += 1 }
                            e = min(b, k + 1)
                        }
                    }
                    i = e
                } else {
                    i += 2
                }
                last = i
                continue
            }
            i += 1
            last = i
        }
        guard let f = first else { return (range.lowerBound..<range.lowerBound, comments) }
        // Comments inside the core are part of its text; only the ones
        // around it are notes.
        return (f..<last, outsideComments(u, range, core: f..<last))
    }

    /// Comments of `range` outside `core` (before or after it).
    static func outsideComments(_ u: [U], _ range: Range<Int>, core: Range<Int>) -> [String] {
        var out: [String] = []
        for r in [range.lowerBound..<core.lowerBound, core.upperBound..<range.upperBound] {
            var i = r.lowerBound
            while i < r.upperBound {
                if u[i] == percent { let e = commentEnd(u, i, r.upperBound); out.append(string(u, i..<e)); i = e } else { i += 1 }
            }
        }
        return out
    }

    /// One cell's ranges: the text between two separators, its core, and
    /// the part an edit replaces (`\multicolumn`'s / `\multirow`'s content).
    static func cellRange(_ u: [U], _ raw: Range<Int>) -> CellRange {
        let (core, comments) = contentExtent(u, raw)
        var cell = CellRange(raw: raw, core: core, edit: core, span: 1, spanKnown: true, spanNumber: nil, rowSpan: nil,
                             multicolumnSpec: nil, comments: comments)
        guard !core.isEmpty else { return cell }
        if let mc = multicolumn(u, core) {
            cell.spanNumber = mc.number
            let digits = string(u, mc.number).trimmingCharacters(in: .whitespaces)
            if let n = Int(digits), n >= 1 { cell.span = n } else { cell.spanKnown = false }
            cell.multicolumnSpec = string(u, mc.spec)
            cell.edit = mc.content
            if let mr = multirow(u, mc.content.isEmpty ? mc.content : contentExtent(u, mc.content).core) {
                cell.rowSpan = mr.rows
                cell.edit = mr.content
            }
        } else if let mr = multirow(u, core) {
            cell.rowSpan = mr.rows
            cell.edit = mr.content
        }
        return cell
    }

    /// `\multicolumn{n}{spec}{content}` filling exactly `core`: the inner ranges.
    static func multicolumn(_ u: [U], _ core: Range<Int>) -> (number: Range<Int>, spec: Range<Int>, content: Range<Int>)? {
        guard let (name, j) = controlWord(u, core.lowerBound, core.upperBound), name == "multicolumn" else { return nil }
        var i = j
        var args: [Range<Int>] = []
        for _ in 0..<3 {
            i = skipBlanks(u, i, core.upperBound, newlines: true)
            guard i < core.upperBound, u[i] == lbrace, let e = groupEnd(u, i, core.upperBound) else { return nil }
            args.append((i + 1)..<(e - 1))
            i = e
        }
        guard i == core.upperBound else { return nil }
        return (args[0], args[1], args[2])
    }

    /// `\multirow[pos]{n}[bigstruts]{width}[fixup]{content}` filling exactly `core`.
    static func multirow(_ u: [U], _ core: Range<Int>) -> (rows: Int?, content: Range<Int>)? {
        guard !core.isEmpty, let (name, j) = controlWord(u, core.lowerBound, core.upperBound), name == "multirow" else { return nil }
        var i = j
        var braces: [Range<Int>] = []
        while i < core.upperBound {
            i = skipBlanks(u, i, core.upperBound, newlines: true)
            guard i < core.upperBound, u[i] == lbrace || u[i] == lbracket, let e = groupEnd(u, i, core.upperBound) else { return nil }
            if u[i] == lbrace { braces.append((i + 1)..<(e - 1)) }
            i = e
            if braces.count == 3 { break }
        }
        guard braces.count == 3, i == core.upperBound else { return nil }
        return (Int(string(u, braces[0]).trimmingCharacters(in: .whitespaces)), braces[2])
    }

    // MARK: the column spec

    static func parseSpec(_ u: [U], _ range: Range<Int>) -> Result<ColumnSpec, Refusal> {
        var spec = ColumnSpec(columns: [], hasRepeat: false, repeats: [])
        let text = string(u, range)
        func problem(_ what: String) -> Result<ColumnSpec, Refusal> {
            .failure(Refusal("The column spec {\(text)} could not be read (\(what)); columns can't be changed here, cells can."))
        }
        var i = range.lowerBound
        let b = range.upperBound
        var prefixStart: Int?
        while i < b {
            let c = u[i]
            if isWhite(c) || c == 0x7C || c == 0x3A { i += 1; continue } // blanks, `|`, `:`
            if c == percent { i = commentEnd(u, i, b); continue }
            if c == 0x40 || c == 0x21 || c == 0x3B { // @{…} !{…} ;{…}
                guard i + 1 < b, u[i + 1] == lbrace, let e = groupEnd(u, i + 1, b) else { return problem("\(Character(UnicodeScalar(UInt8(c)))) without {…}") }
                i = e; continue
            }
            if c == 0x3E { // >{…}
                guard i + 1 < b, u[i + 1] == lbrace, let e = groupEnd(u, i + 1, b) else { return problem("> without {…}") }
                if prefixStart == nil { prefixStart = i }
                i = e; continue
            }
            if c == 0x3C { // <{…} after a column
                guard i + 1 < b, u[i + 1] == lbrace, let e = groupEnd(u, i + 1, b), let last = spec.columns.indices.last, !spec.columns[last].repeated,
                      spec.columns[last].unit.upperBound <= i else { return problem("< without a column before it") }
                spec.columns[last].unit = spec.columns[last].unit.lowerBound..<e
                i = e; continue
            }
            if c == star {
                guard prefixStart == nil, i + 1 < b, u[i + 1] == lbrace, let e1 = groupEnd(u, i + 1, b), e1 < b, u[e1] == lbrace, let e2 = groupEnd(u, e1, b),
                      let count = Int(string(u, (i + 2)..<(e1 - 1)).trimmingCharacters(in: .whitespaces)), count >= 0 else { return problem("a *{n}{…} it cannot count") }
                guard case .success(let inner) = parseSpec(u, (e1 + 1)..<(e2 - 1)) else { return problem("a *{n}{…} it cannot read") }
                spec.hasRepeat = true
                spec.repeats.append((i..<e2, count, (e1 + 1)..<(e2 - 1)))
                for _ in 0..<count {
                    for col in inner.columns { spec.columns.append(ColumnSpec.Col(unit: i..<e2, token: col.token, letter: col.letter, repeated: true)) }
                }
                i = e2; continue
            }
            if isLetter(c) {
                var e = i + 1
                let needsArgs = [0x70, 0x6D, 0x62, 0x77, 0x57].contains(c) // p m b w W
                while true {
                    let k = needsArgs ? skipBlanks(u, e, b, newlines: true) : e
                    if k < b, u[k] == lbrace || u[k] == lbracket, let g = groupEnd(u, k, b) { e = g } else { break }
                }
                spec.columns.append(ColumnSpec.Col(unit: (prefixStart ?? i)..<e, token: i..<e, letter: c, repeated: false))
                prefixStart = nil
                i = e; continue
            }
            if c == backslash { return problem("a command in it") }
            return problem("“\(Character(UnicodeScalar(UInt8(truncatingIfNeeded: c))))”")
        }
        if prefixStart != nil { return problem("> without a column after it") }
        guard !spec.columns.isEmpty || range.isEmpty else { return problem("no columns") }
        return .success(spec)
    }
}
