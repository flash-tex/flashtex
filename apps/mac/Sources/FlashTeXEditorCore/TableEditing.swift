import Foundation

// The table editor's operations (TableModel.swift): each is an edit of the
// table's source at the offsets the parse found, then a fresh parse. A
// result whose rows or cells are not what the operation promised is refused
// (the backstop behind the explicit checks), so an edit can never quietly
// reshape the table.

extension LaTeXTable.Table {
    typealias T = LaTeXTable
    public typealias Refusal = LaTeXTable.Refusal

    /// The table with `edits` (ranges of `source`, any order, not overlapping) applied.
    func applying(_ edits: [(Range<Int>, String)]) -> Result<LaTeXTable.Table, Refusal> {
        var units = u
        for (r, text) in edits.sorted(by: { $0.0.lowerBound > $1.0.lowerBound }) {
            units.replaceSubrange(r, with: Array(text.utf16))
        }
        return LaTeXTable.parse(String(decoding: units, as: UTF16.self), beginIndent: beginIndent, indentUnit: indentUnit)
    }

    func text(_ r: Range<Int>) -> String { T.string(u, r) }

    /// Data rows' cell layout: (first column, span) per cell.
    var layout: [[[Int]]] { rows.map { $0.cells.map { [$0.column, $0.span] } } }

    // MARK: geometry of the source

    /// Start of `pos`'s line when only blanks precede `pos` on it.
    func lineStart(before pos: Int) -> Int? {
        var k = pos
        while k > 0, T.isBlank(u[k - 1]) { k -= 1 }
        return k > 0 && u[k - 1] == T.newlineU ? k : nil
    }

    /// Just past the line end when only blanks follow `pos` on its line.
    func lineEnd(after pos: Int) -> Int? {
        var k = pos
        while k < u.count, T.isBlank(u[k]) || u[k] == T.cr { k += 1 }
        return k < u.count && u[k] == T.newlineU ? k + 1 : nil
    }

    /// The indentation of data row `r` when it starts its line.
    func rowIndent(_ r: Int) -> String? {
        guard r >= 0, r < rows.count else { return nil }
        let pos = segments[dataSegments[r]].leadEnd
        guard let ls = lineStart(before: pos) else { return nil }
        return text(ls..<pos)
    }

    /// The indentation new rows and rules take: row `near`'s, else any row's,
    /// else one step in from `\begin`.
    func indent(near r: Int) -> String {
        if let i = rowIndent(r) { return i }
        for k in rows.indices { if let i = rowIndent(k) { return i } }
        return beginIndent + indentUnit
    }

    /// Where data row `r`'s text ends: its terminator's end, or its last
    /// cell's core end for a last row written without `\\`.
    func rowItemEnd(_ r: Int) -> Int {
        let s = segments[dataSegments[r]]
        return s.terminator.isEmpty ? coreEnd(r) : s.end
    }

    /// End of row `r`'s text before its terminator: its last cell text or
    /// separator, not the blanks or comments after it (its content start
    /// when blank).
    func coreEnd(_ r: Int) -> Int {
        let s = segments[dataSegments[r]]
        let core = T.contentExtent(u, s.leadEnd..<s.contentEnd).core
        return core.isEmpty ? s.leadEnd : core.upperBound
    }

    /// Row text for `cells`: `a & b & c`, `& &` for empty cells.
    static func rowText(_ cells: [String]) -> String {
        var out = ""
        for (i, c) in cells.enumerated() {
            if i > 0 { out += out.isEmpty || out.hasSuffix(" ") ? "& " : " & " }
            out += c
        }
        return out
    }

    static func withBreak(_ row: String) -> String { row.isEmpty || row.hasSuffix(" ") ? row + "\\\\" : row + " \\\\" }

    // MARK: cells

    /// Sets cells (row, column, LaTeX text) in one edit. A target must be the
    /// first column of its cell (a `\multicolumn` is edited at its first
    /// column); a column past the end of its row adds the missing cells to
    /// that row only. `validate` checks typed text with `cellProblem`.
    public func settingCells(_ targets: [(row: Int, column: Int, text: String)], validate: Bool = true) -> Result<LaTeXTable.Table, Refusal> {
        var edits: [(Range<Int>, String)] = []
        var expected = layout
        let byRow = Dictionary(grouping: targets, by: \.row)
        for (r, list) in byRow {
            guard r >= 0, r < rows.count else { return .failure(Refusal("There is no row \(r + 1).")) }
            let row = rows[r]
            var appended: [Int: String] = [:]
            for t in list.sorted(by: { $0.column < $1.column }) {
                guard t.column >= 0 else { return .failure(Refusal("There is no column \(t.column + 1).")) }
                if let hit = row.cell(atColumn: t.column) {
                    guard hit.cell.column == t.column else {
                        return .failure(Refusal("Row \(r + 1), column \(t.column + 1) is part of a \\multicolumn that starts in column \(hit.cell.column + 1)."))
                    }
                    if t.text == hit.cell.text { continue }
                    let cr = cellRanges[r][hit.index]
                    let edit = cellEdit(row: r, index: hit.index, text: t.text)
                    if validate, let why = T.cellProblem(t.text, endsLine: endsLine(after: edit.range.upperBound, inserted: edit.post), inArgument: cr.edit != cr.core) {
                        return .failure(Refusal("Row \(r + 1), column \(t.column + 1): \(why)"))
                    }
                    edits.append((edit.range, edit.text))
                } else {
                    appended[t.column] = t.text
                }
            }
            guard let last = appended.keys.max(), appended.values.contains(where: { !$0.isEmpty }) else { continue }
            // Cells past the row's end: `& …` after its last cell.
            let at = appendPosition(r)
            var add = ""
            var col = row.span
            while col <= last {
                let value = appended[col] ?? ""
                if validate, !value.isEmpty, let why = T.cellProblem(value, endsLine: col == last && endsLine(after: at.lowerBound, inserted: ""), inArgument: false) {
                    return .failure(Refusal("Row \(r + 1), column \(col + 1): \(why)"))
                }
                add += value.isEmpty ? " &" : " & " + value
                expected[r].append([col, 1])
                col += 1
            }
            if at.lowerBound == at.upperBound, at.lowerBound < u.count, !T.isWhite(u[at.lowerBound]), u[at.lowerBound] != T.amp { add += " " }
            edits.append((at, add))
        }
        guard !edits.isEmpty else { return .success(self) }
        return applying(edits).flatMap { t in
            guard t.layout == expected else { return .failure(Refusal("That text would change the table's rows or columns.")) }
            // Each cell reads back as typed (a first cell starting with `[`
            // or `*` would be taken by the `\\` before it, for instance).
            if validate {
                for target in targets {
                    // The typed text as a cell shows it: without its blanks and comments.
                    let tu = Array(target.text.utf16)
                    let typed = T.string(tu, T.contentExtent(tu, 0..<tu.count).core)
                    let read = t.rows[target.row].cell(atColumn: target.column)?.cell.text
                    if read != typed {
                        return .failure(Refusal("Row \(target.row + 1), column \(target.column + 1): the text would not stay in its cell as typed (a cell starting with [ or * after \\\\ needs {} in front)."))
                    }
                }
            }
            return .success(t)
        }
    }

    /// One cell's replacement: the range of `source` and its new text.
    /// A blank cell is written as ` text ` between its separators.
    func cellEdit(row r: Int, index j: Int, text new: String) -> (range: Range<Int>, text: String, post: String) {
        let cr = cellRanges[r][j]
        guard cr.core.isEmpty else { return (cr.edit, new, "") }
        let raw = cr.raw
        let s = segments[dataSegments[r]]
        let followed = j < cellRanges[r].count - 1 || !s.terminator.isEmpty
        // The first cell right after a row-level command (`\bottomrule\\`)
        // needs a space, or `\bottomrule` and the text would join.
        let pre = j > 0 || (raw.lowerBound > s.start && !T.isWhite(u[raw.lowerBound - 1])) ? " " : ""
        var post = ""
        if followed {
            post = " "
        } else if let nl = (raw.lowerBound..<raw.upperBound).last(where: { u[$0] == T.newlineU }) {
            var k = nl
            if k > raw.lowerBound, u[k - 1] == T.cr { k -= 1 }
            post = text(k..<raw.upperBound)
        }
        if new.isEmpty { return (raw.lowerBound..<raw.lowerBound, "", "") }
        // Comments in a blank cell stay: write the text after them.
        if !cr.comments.isEmpty { return (raw.upperBound..<raw.upperBound, pre + new + (followed ? " " : ""), followed ? " " : "") }
        return (raw, pre + new + post, post)
    }

    /// Whether only blanks then a line end follow `pos` (after `inserted`).
    func endsLine(after pos: Int, inserted: String) -> Bool {
        for c in inserted.utf16 {
            if c == T.newlineU || c == T.cr { return true }
            if !T.isBlank(c) { return false }
        }
        var k = pos
        while k < u.count, T.isBlank(u[k]) { k += 1 }
        return k < u.count && (u[k] == T.newlineU || u[k] == T.cr)
    }

    /// Where cells added after row `r`'s last cell go: after its last
    /// non-blank cell text, or at a blank last cell's start.
    func appendPosition(_ r: Int) -> Range<Int> {
        let last = cellRanges[r][cellRanges[r].count - 1]
        let at = last.core.isEmpty ? last.raw.lowerBound : last.core.upperBound
        return at..<at
    }

    /// Typed text for one cell.
    public func settingCell(row: Int, column: Int, to text: String) -> Result<LaTeXTable.Table, Refusal> {
        settingCells([(row, column, text)])
    }

    // MARK: rows

    /// An empty row inserted above data row `r` (`r == rows.count`: after the last).
    public func insertingRow(above r: Int, cells: [String]? = nil) -> Result<LaTeXTable.Table, Refusal> {
        if r >= rows.count { return insertingRow(below: rows.count - 1, cells: cells) }
        let values = cells ?? Array(repeating: "", count: columnCount)
        let row = Self.withBreak(Self.rowText(values))
        let pos = segments[dataSegments[r]].leadEnd
        let edit: (Range<Int>, String)
        if let ls = lineStart(before: pos) {
            edit = (ls..<ls, text(ls..<pos) + row + newline)
        } else {
            // Mid-line: right after what precedes it, so the blanks before
            // the row stay before it (and "Delete Row" takes this text back).
            var at = pos
            while at > segments[dataSegments[r]].start, T.isBlank(u[at - 1]) { at -= 1 }
            edit = (at..<at, " " + row)
        }
        return expectRows(applying([edit]), rows.count + 1)
    }

    /// An empty row inserted below data row `r` (`r == -1` in an empty table).
    public func insertingRow(below r: Int, cells: [String]? = nil) -> Result<LaTeXTable.Table, Refusal> {
        let values = cells ?? Array(repeating: "", count: columnCount)
        let rowText = Self.rowText(values)
        guard r >= 0, r < rows.count else {
            // No rows yet: at the body's first line.
            let b = bodyRange.lowerBound
            var k = b
            while k < bodyRange.upperBound, T.isWhite(u[k]) { k += 1 }
            let nl = (b..<k).last(where: { u[$0] == T.newlineU })
            let edit: (Range<Int>, String) = nl.map { ($0 + 1..<$0 + 1, indent(near: 0) + Self.withBreak(rowText) + newline) }
                ?? (k..<k, Self.withBreak(rowText) + " ")
            return expectRows(applying([edit]), rows.count + 1)
        }
        let s = segments[dataSegments[r]]
        let ind = indent(near: r)
        let edit: (Range<Int>, String)
        if s.terminator.isEmpty {
            // The last row has no `\\`: it gets one, the new row does not.
            let at = coreEnd(r)
            var last = rowText
            while last.hasSuffix(" ") { last.removeLast() }
            // An empty one-column row needs its `\\`, or it is no row at all.
            if last.isEmpty { last = "\\\\" }
            edit = (at..<at, " \\\\" + newline + ind + last)
        } else if let le = lineEnd(after: s.end) {
            edit = (le..<le, ind + Self.withBreak(rowText) + newline)
        } else {
            edit = (s.end..<s.end, " " + Self.withBreak(rowText))
        }
        return expectRows(applying([edit]), rows.count + 1)
    }

    func expectRows(_ result: Result<LaTeXTable.Table, Refusal>, _ count: Int) -> Result<LaTeXTable.Table, Refusal> {
        result.flatMap { t in t.rows.count == count ? .success(t) : .failure(Refusal("The change would not give \(count) rows; nothing was changed.")) }
    }

    /// Deletes data row `r`. Its line goes when the row is alone on it. The
    /// rules above and below it merge: when both have one, one stays (the
    /// top rule when the first row goes, the one below otherwise).
    public func deletingRow(_ r: Int) -> Result<LaTeXTable.Table, Refusal> {
        guard r >= 0, r < rows.count else { return .failure(Refusal("There is no row \(r + 1).")) }
        guard rows.count > 1 else { return .failure(Refusal("A table needs at least one row.")) }
        var t = self
        if boundaries[r].hasRule && boundaries[r + 1].hasRule {
            switch t.removingRules(boundary: r == 0 ? r + 1 : r) {
            case .success(let next): t = next
            case .failure(let why): return .failure(why)
            }
        }
        let s = t.segments[t.dataSegments[r]]
        let start = s.leadEnd
        let end = t.rowItemEnd(r)
        let range: Range<Int>
        let previous = r > 0 ? t.segments[t.dataSegments[r - 1]] : nil
        if s.terminator.isEmpty, let previous, previous.terminator == "\\\\", previous.end == s.start,
           (previous.end..<start).allSatisfy({ T.isWhite(t.u[$0]) }), t.coreEnd(r - 1) > previous.leadEnd {
            // The last row, written without `\\`: the row before becomes
            // the last and loses its `\\` (the form "Row Below" added).
            range = t.coreEnd(r - 1)..<end
        } else if let ls = t.lineStart(before: start), let le = t.lineEnd(after: end) {
            range = ls..<le
        } else if t.lineEnd(after: end) != nil {
            var a = start
            while a > s.start, T.isBlank(t.u[a - 1]) { a -= 1 }
            var e = end
            while e < t.u.count, T.isBlank(t.u[e]) { e += 1 }
            range = a..<e
        } else {
            // Mid-line: the blanks before it go with it, else the ones after.
            var a = start
            while a > s.start, T.isBlank(t.u[a - 1]) { a -= 1 }
            var e = end
            if a == start { while e < t.u.count, T.isBlank(t.u[e]) { e += 1 } }
            range = a..<e
        }
        return expectRows(t.applying([(range, "")]), rows.count - 1)
    }

    /// Swaps data row `r` with the row `by` (±1) away: the rows' cell text
    /// moves, while the rules, row-level pieces (`\rowcolor`) and row ends
    /// (`\\[2pt]`) stay where they are.
    public func movingRow(_ r: Int, by delta: Int) -> Result<LaTeXTable.Table, Refusal> {
        let o = r + delta
        guard r >= 0, r < rows.count, o >= 0, o < rows.count, delta != 0 else { return .failure(Refusal("The row cannot move further.")) }
        let a = segments[dataSegments[r]].leadEnd..<coreEnd(r)
        let b = segments[dataSegments[o]].leadEnd..<coreEnd(o)
        var expected = layout
        expected.swapAt(r, o)
        return applying([(a, text(b)), (b, text(a))]).flatMap { t in
            t.layout == expected ? .success(t) : .failure(Refusal("Moving the row would change how its text is read; nothing was changed."))
        }
    }

    // MARK: rules

    /// The rule style the table already uses, else `fallback`.
    public func ruleStyle(default fallback: LaTeXTable.RuleStyle) -> LaTeXTable.RuleStyle {
        for s in segments { for p in s.pieces where T.booktabsRules.contains(p.name) { return .booktabs } }
        for s in segments { for p in s.pieces where p.name == "hline" { return .hline } }
        return fallback
    }

    /// Adds or removes the full-width rule at boundary `b` (0: above the
    /// first row, `rows.count`: below the last), in `style`'s spelling.
    public func settingRule(boundary b: Int, on: Bool, style: LaTeXTable.RuleStyle) -> Result<LaTeXTable.Table, Refusal> {
        guard b >= 0, b <= rows.count else { return .failure(Refusal("There is no such row boundary.")) }
        if !on { return boundaries[b].hasRule ? removingRules(boundary: b) : .success(self) }
        if boundaries[b].hasRule { return .success(self) }
        let name: String
        switch style {
        case .hline: name = "\\hline"
        case .booktabs: name = b == 0 ? "\\toprule" : b == rows.count ? "\\bottomrule" : "\\midrule"
        }
        let ind = indent(near: max(0, min(b, rows.count - 1)))
        let edit: (Range<Int>, String)
        if b == rows.count, b > 0, segments[dataSegments[b - 1]].terminator.isEmpty {
            // Below a last row written without `\\`: it gets one first.
            let at = coreEnd(b - 1)
            edit = (at..<at, " \\\\" + newline + ind + name)
        } else {
            // Directly below the row before (above the first row for b == 0).
            let si = b == 0 ? (dataSegments.first ?? 0) : dataSegments[b - 1] + 1
            let s = segments[si]
            var k = s.start
            while k < s.leadEnd, T.isWhite(u[k]) { k += 1 }
            if let nl = (s.start..<k).last(where: { u[$0] == T.newlineU }) {
                edit = (nl + 1..<nl + 1, ind + name + newline)
            } else {
                edit = (k..<k, name + " ")
            }
        }
        return applying([edit]).flatMap { t in
            t.layout == layout && t.boundaries[b].hasRule ? .success(t) : .failure(Refusal("The rule could not be added there; nothing was changed."))
        }
    }

    /// Removes every full-width rule at boundary `b`, one at a time: a rule
    /// alone on its line takes the line with it.
    func removingRules(boundary b: Int) -> Result<LaTeXTable.Table, Refusal> {
        var t = self
        for _ in 0..<64 {
            guard let piece = t.fullRulePieces(boundary: b).first else { return .success(t) }
            let s = piece.lowerBound, e = piece.upperBound
            let range: Range<Int>
            if let ls = t.lineStart(before: s), let le = t.lineEnd(after: e) {
                range = ls..<le
            } else if t.lineEnd(after: e) != nil {
                var a = s
                while a > 0, T.isBlank(t.u[a - 1]) { a -= 1 }
                var z = e
                while z < t.u.count, T.isBlank(t.u[z]) { z += 1 }
                range = a..<z
            } else {
                var z = e
                while z < t.u.count, T.isBlank(t.u[z]) { z += 1 }
                range = s..<z
            }
            switch t.applying([(range, "")]) {
            case .success(let next):
                guard next.layout == t.layout else { return .failure(Refusal("Removing the rule would change the rows; nothing was changed.")) }
                t = next
            case .failure(let why): return .failure(why)
            }
        }
        return .failure(Refusal("Too many rules to remove there."))
    }

    /// The full-rule pieces of boundary `b`, in order.
    func fullRulePieces(boundary b: Int) -> [Range<Int>] {
        let from = b == 0 ? 0 : dataSegments[b - 1] + 1
        let to = b < rows.count ? dataSegments[b] : segments.count - 1
        guard from <= to else { return [] }
        return (from...to).flatMap { segments[$0].pieces.filter(\.isFullRule).map(\.range) }
    }

    // MARK: columns

    /// Why columns cannot be changed, or nil.
    public var columnProblem: String? {
        if let specProblem { return specProblem }
        for (r, row) in rows.enumerated() {
            for c in row.cells where c.spanUnknown { return "Row \(r + 1) has a \\multicolumn whose column count is not a number." }
        }
        return nil
    }

    /// The table with `*{n}{…}` groups of the spec written out (`ccc`), so
    /// one of their columns can change.
    func expandingRepeats() -> Result<LaTeXTable.Table, Refusal> {
        guard let spec, spec.hasRepeat else { return .success(self) }
        var edits: [(Range<Int>, String)] = []
        for g in spec.repeats { edits.append((g.range, String(repeating: text(g.inner), count: g.count))) }
        return applying(edits).flatMap { t in
            guard let s = t.spec, !s.hasRepeat else { return .failure(Refusal("The column spec's *{n}{…} could not be written out.")) }
            return .success(t)
        }
    }

    /// The spec's text between columns when every gap between two columns
    /// is the same rule (`|`), else "".
    func uniformGap(_ spec: T.ColumnSpec) -> String {
        let cols = spec.columns
        guard cols.count >= 2 else {
            guard let c = cols.first else { return "" }
            let lead = text(specRange.lowerBound..<c.unit.lowerBound), trail = text(c.unit.upperBound..<specRange.upperBound)
            return lead == trail && isRuleGap(lead) ? lead : ""
        }
        let gaps = (1..<cols.count).map { text(cols[$0 - 1].unit.upperBound..<cols[$0].unit.lowerBound) }
        guard let g = gaps.first, gaps.allSatisfy({ $0 == g }), isRuleGap(g) else { return "" }
        return g
    }

    func isRuleGap(_ s: String) -> Bool { s.unicodeScalars.allSatisfy { "|: \t".unicodeScalars.contains($0) } }

    /// An empty column after column `c` (`c == -1`: before the first). Its
    /// spec copies its neighbour's (`p{3cm}` gives `p{3cm}`); a
    /// `\multicolumn` the new column falls inside widens by one.
    public func insertingColumn(after c: Int) -> Result<LaTeXTable.Table, Refusal> {
        if let why = columnProblem { return .failure(Refusal(why)) }
        guard c >= -1, c < columnCount else { return .failure(Refusal("There is no column \(c + 1).")) }
        if spec?.hasRepeat == true { return expandingRepeats().flatMap { $0.insertingColumn(after: c) } }
        guard let spec else { return .failure(Refusal("The column spec could not be read.")) }
        var edits: [(Range<Int>, String)] = []
        for (r, row) in rows.enumerated() {
            // An empty row (`\\` alone, a spacer) has no cells to shift.
            if row.cells.count == 1, cellRanges[r][0].core.isEmpty { continue }
            if c == -1 {
                edits.append((segments[dataSegments[r]].leadEnd..<segments[dataSegments[r]].leadEnd, "& "))
                continue
            }
            guard let hit = row.cell(atColumn: c) else { continue }
            let cr = cellRanges[r][hit.index]
            if c < hit.cell.column + hit.cell.span - 1, let num = cr.spanNumber {
                edits.append((num, String(hit.cell.span + 1)))
            } else if hit.index < cellRanges[r].count - 1 {
                let ampAt = segments[dataSegments[r]].amps[hit.index]
                edits.append((ampAt..<ampAt, "& "))
            } else {
                let at = appendPosition(r)
                edits.append((at, " &"))
            }
        }
        // The spec.
        let cols = spec.columns
        let gap = uniformGap(spec)
        if cols.isEmpty {
            edits.append((specRange.upperBound..<specRange.upperBound, "l"))
        } else if c == -1 {
            edits.append((cols[0].unit.lowerBound..<cols[0].unit.lowerBound, text(cols[0].token) + gap))
        } else {
            let at = cols[min(c, cols.count - 1)]
            edits.append((at.unit.upperBound..<at.unit.upperBound, gap + text(at.token)))
        }
        return applying(edits).flatMap { t in
            t.columnCount == columnCount + 1 || (t.columns?.count ?? 0) == (columns?.count ?? 0) + 1
                ? .success(t) : .failure(Refusal("The column could not be added; nothing was changed."))
        }
    }

    /// Deletes column `c`: its cell in every row and its spec. Refused when
    /// a `\multicolumn` runs through it.
    public func deletingColumn(_ c: Int) -> Result<LaTeXTable.Table, Refusal> {
        if let why = columnProblem { return .failure(Refusal(why)) }
        guard c >= 0, c < columnCount else { return .failure(Refusal("There is no column \(c + 1).")) }
        guard columnCount > 1 else { return .failure(Refusal("A table needs at least one column.")) }
        if spec?.hasRepeat == true { return expandingRepeats().flatMap { $0.deletingColumn(c) } }
        guard let spec else { return .failure(Refusal("The column spec could not be read.")) }
        var edits: [(Range<Int>, String)] = []
        for (r, row) in rows.enumerated() {
            guard let hit = row.cell(atColumn: c) else { continue }
            guard hit.cell.span == 1 else {
                return .failure(Refusal("Column \(c + 1) runs through a \\multicolumn in row \(r + 1); change that cell in the source first."))
            }
            let cells = cellRanges[r]
            let amps = segments[dataSegments[r]].amps
            let j = hit.index
            if cells.count == 1 {
                if !cells[0].core.isEmpty { edits.append((cells[0].core, "")) }
            } else if j == 0 {
                var e = amps[0] + 1
                while e < cells[1].raw.upperBound, T.isBlank(u[e]) { e += 1 }
                edits.append((cells[0].raw.lowerBound..<e, ""))
            } else if j == cells.count - 1 {
                // The last cell: the separator with the blanks before it, and
                // the cell's text; what follows it (the blank before `\\`) stays.
                var a = amps[j - 1]
                while a > cells[j - 1].raw.lowerBound, T.isBlank(u[a - 1]) { a -= 1 }
                let e = cells[j].core.isEmpty ? cells[j].raw.lowerBound : cells[j].core.upperBound
                edits.append((a..<e, ""))
            } else {
                edits.append((amps[j - 1]..<cells[j].raw.upperBound, ""))
            }
        }
        let cols = spec.columns
        if c < cols.count {
            let col = cols[c]
            var range = col.unit
            if c > 0 {
                let gap = cols[c - 1].unit.upperBound..<col.unit.lowerBound
                if isRuleGap(text(gap)) { range = gap.lowerBound..<col.unit.upperBound }
            } else if cols.count > 1 {
                let gap = col.unit.upperBound..<cols[1].unit.lowerBound
                if isRuleGap(text(gap)) { range = col.unit.lowerBound..<gap.upperBound }
            }
            edits.append((range, ""))
        }
        return applying(edits).flatMap { t in
            t.rows.count == rows.count ? .success(t) : .failure(Refusal("The column could not be deleted; nothing was changed."))
        }
    }

    /// Swaps column `c` with the one `by` (±1) away: cells and spec.
    public func movingColumn(_ c: Int, by delta: Int) -> Result<LaTeXTable.Table, Refusal> {
        if let why = columnProblem { return .failure(Refusal(why)) }
        let o = c + delta
        guard delta != 0, c >= 0, o >= 0, c < columnCount, o < columnCount else { return .failure(Refusal("The column cannot move further.")) }
        if spec?.hasRepeat == true { return expandingRepeats().flatMap { $0.movingColumn(c, by: delta) } }
        guard let spec else { return .failure(Refusal("The column spec could not be read.")) }
        let lo = min(c, o), hi = max(c, o)
        var edits: [(Range<Int>, String)] = []
        var fill: [(row: Int, column: Int, text: String)] = []
        for (r, row) in rows.enumerated() {
            let a = row.cell(atColumn: lo), b = row.cell(atColumn: hi)
            if let a, a.cell.span != 1 { return .failure(Refusal("Row \(r + 1) has a \\multicolumn over column \(lo + 1); move it in the source.")) }
            if let b, b.cell.span != 1 { return .failure(Refusal("Row \(r + 1) has a \\multicolumn over column \(hi + 1); move it in the source.")) }
            switch (a, b) {
            case let (a?, b?):
                let ra = cellRanges[r][a.index], rb = cellRanges[r][b.index]
                if ra.core.isEmpty || rb.core.isEmpty {
                    fill.append((r, lo, b.cell.source)); fill.append((r, hi, a.cell.source))
                } else {
                    edits.append((ra.core, text(rb.core))); edits.append((rb.core, text(ra.core)))
                }
            case let (a?, nil):
                if !a.cell.source.isEmpty { fill.append((r, lo, "")); fill.append((r, hi, a.cell.source)) }
            default: break
            }
        }
        let cols = spec.columns
        if hi < cols.count {
            edits.append((cols[lo].unit, text(cols[hi].unit)))
            edits.append((cols[hi].unit, text(cols[lo].unit)))
        }
        var result = applying(edits)
        if !fill.isEmpty {
            // Blank or missing cells: written through the cell edit, which knows their spacing.
            result = result.flatMap { t in t.settingCoreCells(fill) }
        }
        return result.flatMap { t in
            t.rows.count == rows.count ? .success(t) : .failure(Refusal("The column could not be moved; nothing was changed."))
        }
    }

    /// Like `settingCells` but writing whole cell texts (`\multirow` included), unvalidated: text moved from another cell.
    func settingCoreCells(_ targets: [(row: Int, column: Int, text: String)]) -> Result<LaTeXTable.Table, Refusal> {
        var t = self
        // Text first, blanks after: blanking a last row's only cell first
        // would end the row before its text arrives.
        for target in targets.filter({ !$0.text.isEmpty }) + targets.filter({ $0.text.isEmpty }) {
            guard target.row < t.rows.count, t.layout.count == layout.count else {
                return .failure(Refusal("Moving the text would change the table's rows; nothing was changed."))
            }
            guard let hit = t.rows[target.row].cell(atColumn: target.column) else {
                switch t.settingCells([target], validate: false) {
                case .success(let next): t = next; continue
                case .failure(let why): return .failure(why)
                }
            }
            let cr = t.cellRanges[target.row][hit.index]
            let edit: (Range<Int>, String)
            if cr.core.isEmpty {
                let e = t.cellEdit(row: target.row, index: hit.index, text: target.text)
                edit = (e.range, e.text)
            } else {
                edit = (cr.core, target.text)
            }
            switch t.applying([edit]) {
            case .success(let next): t = next
            case .failure(let why): return .failure(why)
            }
        }
        return .success(t)
    }

    /// Sets column `c`'s alignment (`l`, `c`, `r`; tabulary also `L`, `C`,
    /// `R`, `J`). Only the letter changes; `>{…}` and rules stay. Refused for
    /// `p{…}`, `X` and other columns, whose spec sets more than alignment.
    public func settingAlignment(_ letter: Character, column c: Int) -> Result<LaTeXTable.Table, Refusal> {
        if let specProblem { return .failure(Refusal(specProblem)) }
        guard let columns, c >= 0, c < columns.count else { return .failure(Refusal("Column \(c + 1) is not in the column spec {\(specText)}.")) }
        let allowed: Set<Character> = environment == "tabulary" ? ["l", "c", "r", "L", "C", "R", "J"] : ["l", "c", "r"]
        guard allowed.contains(letter) else { return .failure(Refusal("“\(letter)” is not an alignment here.")) }
        guard columns[c].alignment != nil else {
            return .failure(Refusal("Column \(c + 1) is \(columns[c].spec): its spec sets more than the alignment, so change it in the source."))
        }
        if columns[c].alignment == letter { return .success(self) }
        if spec?.hasRepeat == true { return expandingRepeats().flatMap { $0.settingAlignment(letter, column: c) } }
        guard let spec else { return .failure(Refusal("The column spec could not be read.")) }
        let at = spec.columns[c].token.lowerBound
        return applying([(at..<(at + 1), String(letter))])
    }

    // MARK: paste

    /// `grid` (LaTeX text, see `escapePlainText`) written into the cells
    /// from (`row`, `column`) on, adding rows below and columns to the right
    /// as needed. Refused when it would cover a `\multicolumn`.
    public func pasting(_ grid: [[String]], row: Int, column: Int) -> Result<LaTeXTable.Table, Refusal> {
        guard !grid.isEmpty, row >= 0, column >= 0 else { return .success(self) }
        let width = grid.map(\.count).max() ?? 0
        var t = self
        while t.rows.count < row + grid.count {
            switch t.insertingRow(below: t.rows.count - 1) {
            case .success(let next): t = next
            case .failure(let why): return .failure(why)
            }
        }
        while t.columnCount < column + width {
            switch t.insertingColumn(after: t.columnCount - 1) {
            case .success(let next): t = next
            case .failure(let why): return .failure(Refusal("The paste needs \(column + width - t.columnCount) more column(s): \(why.message)"))
            }
        }
        var targets: [(row: Int, column: Int, text: String)] = []
        for (i, line) in grid.enumerated() {
            for (j, value) in line.enumerated() {
                let r = row + i, c = column + j
                if let hit = t.rows[r].cell(atColumn: c), hit.cell.span != 1 || hit.cell.column != c {
                    return .failure(Refusal("The paste would cover the \\multicolumn in row \(r + 1); paste around it."))
                }
                targets.append((r, c, value))
            }
        }
        return t.settingCells(targets)
    }
}

// MARK: - validation and the edit

extension LaTeXTable {
    /// Why `text` cannot be a cell's text, or nil. It must be balanced
    /// (braces, `\begin`/`\end`, `\verb`), hold no `&`, `\\` or row-level
    /// command outside braces and nested environments, not end in a lone
    /// backslash, and a `%` comment on its last line needs `endsLine` (a
    /// line end follows the cell), else it would comment out the rest of
    /// the row. `inArgument`: the text goes inside `\multicolumn{…}{…}{…}`,
    /// where a trailing comment would swallow the closing brace.
    public static func cellProblem(_ text: String, endsLine: Bool, inArgument: Bool = false) -> String? {
        let u = Array(text.utf16)
        var problem: String?
        let (depth, envs) = walk(u, 0, u.count) { t in
            guard problem == nil else { return }
            switch t {
            case .separator: problem = "it contains & (a column separator; type \\& for an ampersand)."
            case .terminator(let r, _): problem = "it contains \(string(u, r)) (it ends the row)."
            case .control(let name, _):
                if leadCommands[name] != nil, name != "newpage", name != "pagebreak", name != "nopagebreak" {
                    problem = "it contains \\\(name), which belongs between rows (use the rule buttons)."
                }
            case .unterminatedVerb: problem = "a \\verb is not closed."
            case .strayClose: problem = "it has a } without its {."
            case .strayEnd(let env, _): problem = "it has \\end{\(env)} without its \\begin."
            }
        }
        if let problem { return problem }
        if depth > 0 { return "it has a { without its }." }
        if let env = envs.last { return "it has \\begin{\(env)} without its \\end." }
        var trailing = 0
        for c in u.reversed() { if c == backslash { trailing += 1 } else { break } }
        if trailing % 2 == 1 { return "it ends in a lone backslash, which would join the next character." }
        // A comment on the last line.
        let lastLine = (u.lastIndex(of: newlineU).map { $0 + 1 }) ?? 0
        var i = lastLine
        while i < u.count {
            if u[i] == backslash { i += 2; continue }
            if u[i] == percent {
                if inArgument || !endsLine { return "its % comment would hide the rest of the row (end the cell on a new line, or type \\% for a percent sign)." }
                break
            }
            i += 1
        }
        return nil
    }

    /// The smallest replacement turning `old` into `new` (UTF-16, not
    /// splitting a surrogate pair); nil when they are the same.
    public static func minimalEdit(from old: String, to new: String) -> (range: NSRange, replacement: String)? {
        let a = Array(old.utf16), b = Array(new.utf16)
        if a == b { return nil }
        var p = 0
        while p < a.count, p < b.count, a[p] == b[p] { p += 1 }
        if p > 0, UTF16.isLeadSurrogate(a[p - 1]) { p -= 1 }
        var s = 0
        while s < a.count - p, s < b.count - p, a[a.count - 1 - s] == b[b.count - 1 - s] { s += 1 }
        if s > 0, UTF16.isTrailSurrogate(a[a.count - s]) { s -= 1 }
        return (NSRange(location: p, length: a.count - p - s), String(decoding: b[p..<(b.count - s)], as: UTF16.self))
    }

    /// The table environment around `caret`.
    public struct Located: Equatable, Sendable {
        /// `\begin{…}` through `\end{…}` in the document.
        public var range: NSRange
        public var table: Table
    }

    /// The innermost table environment containing `caret` (on its `\begin`
    /// or `\end` included), parsed. Nil when there is none (the command then
    /// creates a table); a failure when there is one it cannot open.
    public static func locate(in text: NSString, caret: Int, indentUnit: String = "  ") -> Result<Located, Refusal>? {
        let supported = Set(environments)
        let pairs = LaTeXScan.environmentPairs(in: text).filter { p in
            supported.contains(p.name) && p.begin.location <= caret && caret <= (p.end.map(NSMaxRange) ?? text.length)
        }
        guard let pair = pairs.max(by: { $0.begin.location < $1.begin.location }) else { return nil }
        guard let end = pair.end else { return .failure(Refusal("\\begin{\(pair.name)} has no \\end{\(pair.name)}.")) }
        let range = NSRange(location: pair.begin.location, length: NSMaxRange(end) - pair.begin.location)
        let line = text.lineRange(for: NSRange(location: pair.begin.location, length: 0))
        var indent = ""
        var k = line.location
        while k < pair.begin.location, text.character(at: k) == space || text.character(at: k) == tab { k += 1 }
        indent = text.substring(with: NSRange(location: line.location, length: k - line.location))
        return parse(text.substring(with: range), beginIndent: indent, indentUnit: indentUnit).map { Located(range: range, table: $0) }
    }
}
