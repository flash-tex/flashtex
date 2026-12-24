import Foundation

// Text going into and out of the table editor (TableModel.swift): pasted
// spreadsheet text, a new table at the caret, the packages a table needs,
// and the sheet's editing session.

extension LaTeXTable {
    // MARK: pasted text

    /// Rows and fields of text copied from Numbers, Excel or a CSV file:
    /// tab-separated when it holds a tab, else comma-separated with `"…"`
    /// quoting (`""` is a quote). Line ends are `\n`, `\r\n` or `\r`; one
    /// trailing line end does not make an empty row.
    public static func delimitedRows(_ text: String) -> [[String]] {
        let normalized = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        let separator: Character = normalized.contains("\t") ? "\t" : ","
        var rows: [[String]] = []
        var row: [String] = []
        var field = ""
        var quoted = false
        var atFieldStart = true
        var chars = Array(normalized)
        if chars.last == "\n" { chars.removeLast() }
        var i = 0
        while i < chars.count {
            let c = chars[i]
            if quoted {
                if c == "\"" {
                    if i + 1 < chars.count, chars[i + 1] == "\"" { field.append("\""); i += 2; continue }
                    quoted = false
                } else {
                    field.append(c)
                }
            } else if c == "\"", atFieldStart {
                quoted = true
                atFieldStart = false
            } else if c == separator {
                row.append(field); field = ""; atFieldStart = true
            } else if c == "\n" {
                row.append(field); rows.append(row); row = []; field = ""; atFieldStart = true
            } else {
                field.append(c)
                atFieldStart = false
            }
            i += 1
        }
        if !chars.isEmpty || !row.isEmpty { row.append(field); rows.append(row) }
        return rows
    }

    /// Plain text as LaTeX that prints it: `& % $ # _ { }` get a backslash,
    /// `\ ~ ^` become `\textbackslash{}`, `\textasciitilde{}`,
    /// `\textasciicircum{}`; a line end inside a field becomes a space.
    /// Pasted text is escaped; typed text is LaTeX as is.
    public static func escapePlainText(_ text: String) -> String {
        var out = ""
        for c in text {
            switch c {
            case "&", "%", "$", "#", "_", "{", "}": out += "\\" + String(c)
            case "\\": out += "\\textbackslash{}"
            case "~": out += "\\textasciitilde{}"
            case "^": out += "\\textasciicircum{}"
            case "\n", "\r", "\r\n": out += " "
            default: out.append(c)
            }
        }
        return out.trimmingCharacters(in: .whitespaces)
    }

    /// `delimitedRows` with every field escaped (`escapePlainText`).
    public static func pastedCells(_ text: String) -> [[String]] {
        delimitedRows(text).map { $0.map(escapePlainText) }
    }

    // MARK: packages

    /// Whether the preamble of `text` loads `package` (`\usepackage` or
    /// `\RequirePackage` lists it, comments ignored), or its class provides
    /// it (memoir has booktabs' rules).
    public static func loadsPackage(_ package: String, in text: String) -> Bool {
        let preamble = PasteImageFigure.preambleText(of: text)
        let s = preamble as String
        for m in packagePattern.matches(in: s, range: NSRange(location: 0, length: preamble.length)) {
            let list = preamble.substring(with: m.range(at: 1))
            if list.split(separator: ",").contains(where: { $0.trimmingCharacters(in: .whitespacesAndNewlines) == package }) { return true }
        }
        if package == "booktabs", let cls = classPattern.firstMatch(in: s, range: NSRange(location: 0, length: preamble.length)) {
            return preamble.substring(with: cls.range(at: 1)).trimmingCharacters(in: .whitespacesAndNewlines) == "memoir"
        }
        return false
    }

    /// Whether `text` is a root document (has a `\documentclass`), whose
    /// preamble a `\usepackage` can go into.
    public static func isRootDocument(_ text: String) -> Bool {
        let preamble = PasteImageFigure.preambleText(of: text)
        return classPattern.firstMatch(in: preamble as String, range: NSRange(location: 0, length: preamble.length)) != nil
    }

    /// Where `\usepackage{package}` goes in `text`: on its own line after the
    /// last `\usepackage` of the preamble, else after `\documentclass` (as
    /// Paste Image does for graphicx). Nil when it is loaded already or
    /// `text` has no `\documentclass`.
    public static func packageInsertion(_ package: String, in text: String) -> PasteImageFigure.TextInsertion? {
        guard !loadsPackage(package, in: text) else { return nil }
        let preamble = PasteImageFigure.preambleText(of: text)
        let s = preamble as String
        let whole = NSRange(location: 0, length: preamble.length)
        guard let anchor = usepackagePattern.matches(in: s, range: whole).last ?? classPattern.firstMatch(in: s, range: whole) else { return nil }
        let ns = text as NSString
        let end = NSMaxRange(anchor.range)
        let line = ns.lineRange(for: NSRange(location: max(end - 1, 0), length: 0))
        let lineEnd = NSMaxRange(line)
        let endsWithNewline = lineEnd > 0 && lineEnd <= ns.length && PasteImageFigure.isNewline(ns.character(at: lineEnd - 1))
        let nl = text.contains("\r\n") ? "\r\n" : "\n"
        let use = "\\usepackage{\(package)}"
        return PasteImageFigure.TextInsertion(location: lineEnd, text: endsWithNewline ? use + nl : nl + use)
    }

    private static let packagePattern = try! NSRegularExpression(pattern: "\\\\(?:usepackage|RequirePackage)\\s*(?:\\[[^\\]]*\\])?\\s*\\{([^}]*)\\}")
    private static let usepackagePattern = try! NSRegularExpression(pattern: "\\\\usepackage\\s*(?:\\[[^\\]]*\\])?\\s*\\{[^}]*\\}")
    private static let classPattern = try! NSRegularExpression(pattern: "\\\\documentclass\\s*(?:\\[[^\\]]*\\])?\\s*\\{([^}]*)\\}")

    // MARK: a new table

    public struct NewTable: Equatable, Sendable {
        public var rows: Int
        public var columns: Int
        /// `tabular`, `tabularx` (X columns, `\linewidth` wide) or `array` (math).
        public var environment: String
        /// `l`, `c` or `r` for every column (tabularx: X columns).
        public var alignment: Character
        /// nil: no rules; else rules above, below the first row and below the last.
        public var rules: RuleStyle?
        public init(rows: Int = 3, columns: Int = 3, environment: String = "tabular", alignment: Character = "l", rules: RuleStyle? = nil) {
            self.rows = rows; self.columns = columns; self.environment = environment; self.alignment = alignment; self.rules = rules
        }
    }

    /// The new table's text, starting at `indent` (the `\begin` line's
    /// indentation, which the first line does not repeat), and the offset of
    /// its first cell.
    public static func newTableText(_ t: NewTable, indent: String, indentUnit: String, newline: String = "\n") -> (text: String, firstCell: Int) {
        let rows = max(1, min(t.rows, 200)), cols = max(1, min(t.columns, 50))
        let letter = t.environment == "tabularx" ? "X" : String(t.alignment)
        var out = "\\begin{\(t.environment)}" + (t.environment == "tabularx" ? "{\\linewidth}" : "") + "{" + String(repeating: letter, count: cols) + "}" + newline
        let inner = indent + indentUnit
        func rule(_ position: Int) {
            guard let style = t.rules else { return }
            let name: String
            switch style {
            case .hline: name = "\\hline"
            case .booktabs: name = position == 0 ? "\\toprule" : position == rows ? "\\bottomrule" : "\\midrule"
            }
            out += inner + name + newline
        }
        rule(0)
        var first = -1
        for r in 0..<rows {
            if first < 0 { first = (out as NSString).length + (inner as NSString).length }
            out += inner + Table.withBreak(Table.rowText(Array(repeating: "", count: cols))) + newline
            if r == 0, rows > 1 { rule(1) }
        }
        rule(rows)
        out += indent + "\\end{\(t.environment)}"
        return (out, first)
    }

    /// Inserting a new table at the caret: the edits (the table, and the
    /// `\usepackage` line when asked and needed) and the caret after them.
    public struct InsertionPlan: Equatable, Sendable {
        public var edits: [LaTeXEditing.LineEdit]
        public var caret: Int
        /// The package whose `\usepackage` the edits add, if any.
        public var addsPackage: String?
    }

    /// The table on lines of its own at `selection` (replacing it), indented
    /// like the caret's line, with `\usepackage{…}` for `addPackage` in the
    /// preamble when `text` is a root document that does not load it.
    /// Refused in the preamble.
    public static func insertionPlan(_ t: NewTable, in text: String, selection: NSRange, indentUnit: String,
                                     addPackage: String? = nil) -> Result<InsertionPlan, Refusal> {
        let ns = text as NSString
        let start = min(max(0, selection.location), ns.length)
        let end = min(ns.length, start + max(0, selection.length))
        let ctx = PasteImageFigure.context(in: text, caret: start, selectionEnd: end)
        if ctx.inPreamble { return .failure(Refusal("A table cannot go in the preamble: move the caret below \\begin{document}.")) }
        let newline = text.contains("\r\n") ? "\r\n" : "\n"
        let built = newTableText(t, indent: ctx.indent, indentUnit: indentUnit, newline: newline)
        var s = start, e = end
        if ctx.textBefore { while s > 0, PasteImageFigure.isSpace(ns.character(at: s - 1)) { s -= 1 } }
        if ctx.textAfter { while e < ns.length, PasteImageFigure.isSpace(ns.character(at: e)) { e += 1 } }
        let prefix = ctx.textBefore ? newline + ctx.indent : ""
        let suffix = ctx.textAfter ? newline + ctx.indent : ""
        let replacement = prefix + built.text + suffix
        var edits = [LaTeXEditing.LineEdit(range: NSRange(location: s, length: e - s), replacement: replacement)]
        var caret = s + (prefix as NSString).length + built.firstCell
        var adds: String?
        if let package = addPackage, let ins = packageInsertion(package, in: text), ins.location <= s || ins.location >= e {
            if ins.location == s {
                edits[0].replacement = ins.text + replacement
            } else {
                edits.append(LaTeXEditing.LineEdit(range: NSRange(location: ins.location, length: 0), replacement: ins.text))
            }
            if ins.location <= s { caret += (ins.text as NSString).length }
            adds = package
        }
        return .success(InsertionPlan(edits: edits, caret: caret, addsPackage: adds))
    }

    // MARK: the editing session

    /// The sheet's state over one table: the table as opened, the table as
    /// edited, the undo steps between, and the one edit Apply makes.
    public struct Session: Equatable, Sendable {
        public let original: Table
        public private(set) var table: Table
        public private(set) var undoStack: [Table] = []
        public private(set) var redoStack: [Table] = []

        public init(_ table: Table) { self.original = table; self.table = table }

        /// Runs `operation`; on success the result becomes the table (one
        /// undo step), on refusal nothing changes and the refusal is returned.
        @discardableResult
        public mutating func perform(_ operation: (Table) -> Result<Table, Refusal>) -> Refusal? {
            switch operation(table) {
            case .success(let next):
                guard next.source != table.source else { return nil }
                undoStack.append(table)
                redoStack = []
                table = next
                return nil
            case .failure(let why):
                return why
            }
        }

        public var canUndo: Bool { !undoStack.isEmpty }
        public var canRedo: Bool { !redoStack.isEmpty }

        public mutating func undo() {
            guard let previous = undoStack.popLast() else { return }
            redoStack.append(table)
            table = previous
        }

        public mutating func redo() {
            guard let next = redoStack.popLast() else { return }
            undoStack.append(table)
            table = next
        }

        public var isChanged: Bool { table.source != original.source }

        /// The edit Apply makes, relative to the table's start in the
        /// document: the smallest replacement, so unchanged text is never rewritten.
        public var edit: (range: NSRange, replacement: String)? { minimalEdit(from: original.source, to: table.source) }
    }
}
