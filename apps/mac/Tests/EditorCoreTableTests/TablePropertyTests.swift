import Foundation
import XCTest
@testable import FlashTeXEditorCore

/// The table editor's promise, checked over many tables: parsing and
/// applying with no change is the identity; a one-cell edit changes only
/// that cell's text and can be undone byte for byte; an operation followed
/// by its inverse gives the source back; no operation moves another row's
/// or cell's text.
///
/// The tables are generated (a seeded generator mixing every construct the
/// editor keeps as written) and read from `Corpus/repo-tables.txt`, every
/// table environment found in this repository's own `.tex` files
/// (scripts that collected it: see the file's header lines). Set
/// `FLASHTEX_TABLE_CORPUS` to a file in the same format, or to a directory
/// of `.tex` files, to run the same checks over more (a TeX Live tree, say).
final class TablePropertyTests: XCTestCase {
    typealias T = LaTeXTable

    // MARK: corpus

    /// `%%%%TABLE <path>` lines, each followed by one table.
    static func corpusTables(_ text: String) -> [(String, String)] {
        var out: [(String, String)] = []
        let parts = text.components(separatedBy: "%%%%TABLE ")
        for part in parts.dropFirst() {
            guard let nl = part.firstIndex(of: "\n") else { continue }
            var body = String(part[part.index(after: nl)...])
            if body.hasSuffix("\n") { body.removeLast() }
            out.append((String(part[..<nl]), body))
        }
        return out
    }

    /// Every supported environment in `text` (outside comments), as the editor finds it.
    static func tables(inDocument text: String) -> [String] {
        let ns = text as NSString
        let supported = Set(T.environments)
        return LaTeXScan.environmentPairs(in: ns).compactMap { p in
            guard supported.contains(p.name), let end = p.end else { return nil }
            return ns.substring(with: NSRange(location: p.begin.location, length: NSMaxRange(end) - p.begin.location))
        }
    }

    static var corpusURL: URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("Corpus/repo-tables.txt")
    }

    // MARK: the checks

    struct Report {
        var tables = 0
        var unparsed: [String] = []
        var cellEdits = 0
        var operations = 0
        var refusals = 0
        var reasons: [String: Int] = [:]
        var examples: [String: String] = [:]
        var failures: [String] = []
    }

    /// A deterministic generator (SplitMix64).
    struct RNG {
        var state: UInt64
        mutating func next() -> UInt64 {
            state &+= 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
        mutating func int(_ n: Int) -> Int { n <= 0 ? 0 : Int(next() % UInt64(n)) }
        mutating func pick<E>(_ a: [E]) -> E { a[int(a.count)] }
        mutating func chance(_ p: Double) -> Bool { Double(next() % 10_000) / 10_000 < p }
    }

    func texts(_ t: T.Table) -> [[String]] { t.rows.map { $0.cells.map(\.text) } }

    /// The range of `source` covering cell `j` of row `r` (its raw text).
    func rawRange(_ t: T.Table, _ r: Int, _ j: Int) -> NSRange {
        let raw = t.cellRanges[r][j].raw
        return NSRange(location: raw.lowerBound, length: raw.count)
    }

    func check(_ source: String, label: String, rng: inout RNG, report: inout Report, cellLimit: Int = 40) {
        report.tables += 1
        let parsed = T.parse(source)
        guard case .success(let t) = parsed else {
            if case .failure(let why) = parsed { report.unparsed.append("\(label): \(why.message)") }
            return
        }
        func fail(_ what: String) { report.failures.append("\(label): \(what)\n--- original:\n\(source)\n---") }
        // Identity.
        if t.source != source { fail("source differs after parse") }
        if T.Session(t).edit != nil { fail("an unchanged session has an edit") }
        if let again = try? T.parse(t.source).get(), again != t { fail("parse is not deterministic") }

        // One-cell edits.
        var edited = 0
        for (r, row) in t.rows.enumerated() {
            for (j, cell) in row.cells.enumerated() where edited < cellLimit {
                edited += 1
                report.cellEdits += 1
                switch t.settingCell(row: r, column: cell.column, to: "ZZ") {
                case .failure(let why):
                    if cell.text != "ZZ" { fail("cell (\(r),\(j)) refused a plain edit: \(why.message)") }
                case .success(let n):
                    var expect = texts(t)
                    expect[r][j] = "ZZ"
                    if texts(n) != expect { fail("cell (\(r),\(j)) edit changed other cells: \(texts(n))") }
                    if n.layout != t.layout { fail("cell (\(r),\(j)) edit changed the layout") }
                    if let e = T.minimalEdit(from: t.source, to: n.source) {
                        let raw = rawRange(t, r, j)
                        if e.range.location < raw.location || NSMaxRange(e.range) > NSMaxRange(raw) {
                            fail("cell (\(r),\(j)) edit \(e.range) reaches outside the cell \(raw)")
                        }
                    }
                    // Back to the original text: the same bytes (a cell that
                    // was blank gets its spacing normalised, nothing else).
                    if !cell.source.isEmpty {
                        switch n.settingCells([(r, cell.column, cell.text)], validate: false) {
                        case .success(let back): if back.source != t.source { fail("cell (\(r),\(j)) did not round-trip") }
                        case .failure(let why): fail("cell (\(r),\(j)) restore refused: \(why.message)")
                        }
                    }
                }
            }
        }

        // Operations and their inverses.
        func expectIdentity(_ name: String, _ forward: Result<T.Table, T.Refusal>, _ back: (T.Table) -> Result<T.Table, T.Refusal>,
                            check: ((T.Table) -> String?)? = nil) {
            report.operations += 1
            switch forward {
            case .failure(let why):
                report.refusals += 1
                let key = name.prefix(while: { !$0.isNumber }) + "| " + why.message.replacingOccurrences(of: #"\d+"#, with: "N", options: .regularExpression)
                report.reasons[key, default: 0] += 1
                if report.examples[key] == nil { report.examples[key] = name + "\n" + source }
            case .success(let f):
                if let check, let why = check(f) { fail("\(name): \(why)") }
                switch back(f) {
                case .success(let b):
                    // Text moved out of and back into a blank cell takes the
                    // blank cell's spacing (` x ` between separators): only
                    // blanks may differ, and only for a column move.
                    // Text moved out of a blank or missing cell and back takes
                    // that cell's spacing (` x ` between separators), and a
                    // short row keeps the cell it was given: for a column
                    // move through such cells only the cell texts must match.
                    func trimmed(_ x: [[String]]) -> [[String]] { x.map { r in var r = r; while r.count > 1, r.last == "" { r.removeLast() }; return r } }
                    // Likewise a row move through an empty row: the text goes
                    // where an empty row's text would start (after its blanks).
                    let loose = (name.hasPrefix("move column") && t.rows.contains { row in row.span < t.columnCount || row.cells.contains { $0.source.isEmpty } })
                        || (name.hasPrefix("move row") && t.rows.contains { row in row.cells.count == 1 && row.cells[0].source.isEmpty })
                    if loose {
                        if trimmed(texts(b)) != trimmed(texts(t)) { fail("\(name) then its inverse changed the cells: \(texts(b))") }
                    } else if b.source != t.source {
                        fail("\(name) then its inverse changed the source:\n\(b.source)")
                    }
                case .failure(let why): fail("\(name)'s inverse refused: \(why.message)\n\(f.source)")
                }
            }
        }
        let n = t.rows.count
        let cols = t.columnCount
        if n > 0 {
            let r = rng.int(n)
            // (An empty row below a one-column last row written without `\\`
            // gets a `\\` of its own, which deleting it leaves.)
            let keepsBreak = cols == 1 && r == n - 1 && t.rows[r].terminator.isEmpty
            expectIdentity("insert row below \(r)", t.insertingRow(below: r), { keepsBreak ? .success(t) : $0.deletingRow(r + 1) }) { f in
                var e = self.texts(t); e.insert(Array(repeating: "", count: cols), at: r + 1)
                return self.texts(f) == e ? nil : "rows are now \(self.texts(f))"
            }
            expectIdentity("insert row above \(r)", t.insertingRow(above: r), { $0.deletingRow(r) }) { f in
                var e = self.texts(t); e.insert(Array(repeating: "", count: cols), at: r)
                return self.texts(f) == e ? nil : "rows are now \(self.texts(f))"
            }
            if n > 1 {
                let m = rng.int(n - 1)
                expectIdentity("move row \(m) down", t.movingRow(m, by: 1), { $0.movingRow(m + 1, by: -1) }) { f in
                    var e = self.texts(t); e.swapAt(m, m + 1)
                    return self.texts(f) == e ? nil : "rows are now \(self.texts(f))"
                }
                report.operations += 1
                let d = rng.int(n)
                switch t.deletingRow(d) {
                case .success(let f):
                    var e = texts(t); e.remove(at: d)
                    if texts(f) != e { fail("delete row \(d): rows are now \(texts(f))") }
                case .failure(let why): fail("delete row \(d) refused: \(why.message)")
                }
            }
            for b in [0, rng.int(n + 1), n] where !t.boundaries[b].hasRule {
                let style = t.ruleStyle(default: .hline)
                // Below a last row written without `\\`, adding the rule adds the `\\` too.
                if b == n, t.rows[n - 1].terminator.isEmpty { continue }
                expectIdentity("rule at \(b)", t.settingRule(boundary: b, on: true, style: style), { $0.settingRule(boundary: b, on: false, style: style) }) { f in
                    f.boundaries[b].hasRule && self.texts(f) == self.texts(t) ? nil : "no rule or cells moved"
                }
            }
        }
        if t.columnProblem == nil, t.columns != nil {
            let c = rng.int(cols + 1) - 1
            let spanned = t.rows.contains { row in row.cell(atColumn: c).map { $0.cell.span > 1 && c < $0.cell.column + $0.cell.span - 1 } ?? false }
            if !spanned, t.spec?.hasRepeat != true {
                expectIdentity("insert column after \(c)", t.insertingColumn(after: c), { $0.deletingColumn(c + 1) })
            }
            if cols > 1 {
                let m = rng.int(cols - 1)
                if t.spec?.hasRepeat != true {
                    expectIdentity("move column \(m) right", t.movingColumn(m, by: 1), { $0.movingColumn(m + 1, by: -1) })
                }
                report.operations += 1
                let d = rng.int(cols)
                switch t.deletingColumn(d) {
                case .success(let f):
                    if f.rows.count != t.rows.count { fail("delete column \(d) changed the row count") }
                    for (r, row) in t.rows.enumerated() where row.cell(atColumn: d) != nil {
                        var e = row.cells.map(\.text)
                        e.remove(at: row.cell(atColumn: d)!.index)
                        if e.isEmpty { e = [""] }
                        if f.rows[r].cells.map(\.text) != e { fail("delete column \(d): row \(r) is now \(f.rows[r].cells.map(\.text))") }
                    }
                case .failure(let why):
                    report.refusals += 1
                    let key = "delete column | " + why.message.replacingOccurrences(of: #"\d+"#, with: "N", options: .regularExpression)
                    report.reasons[key, default: 0] += 1
                    if report.examples[key] == nil { report.examples[key] = "delete column \(d)\n" + source }
                }
            }
            if let columns = t.columns, let a = columns.indices.first(where: { columns[$0].alignment != nil }), t.spec?.hasRepeat != true {
                let old = columns[a].alignment!
                let new: Character = old == "c" ? "r" : "c"
                expectIdentity("align column \(a)", t.settingAlignment(new, column: a), { $0.settingAlignment(old, column: a) })
            }
        }
    }

    func assertClean(_ report: Report, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(report.failures.isEmpty, "\(report.failures.count) failures; first:\n" + report.failures.prefix(5).joined(separator: "\n\n"), file: file, line: line)
    }

    // MARK: tests

    func testRepositoryTables() throws {
        let text = try String(contentsOf: Self.corpusURL, encoding: .utf8)
        let tables = Self.corpusTables(text)
        XCTAssertGreaterThan(tables.count, 50)
        var rng = RNG(state: 2026)
        var report = Report()
        for (path, table) in tables { check(table, label: path, rng: &rng, report: &report) }
        // delarray's `\begin{array}({cc})` puts delimiters around the spec: refused, plainly.
        XCTAssertEqual(report.unparsed, ["tools/package-smoke/delarray.tex: \\begin{array} has no column spec."], "every other table of the repository opens")
        XCTAssertGreaterThan(report.cellEdits, 300)
        assertClean(report)
        print("repo corpus: \(report.tables) tables, \(report.cellEdits) cell edits, \(report.operations) operations (\(report.refusals) refused)")
    }

    func testGeneratedTables() {
        var rng = RNG(state: 7)
        var report = Report()
        let count = Int(ProcessInfo.processInfo.environment["FLASHTEX_TABLE_GENERATED"] ?? "") ?? 400
        for i in 0..<count {
            let source = Self.generate(&rng)
            check(source, label: "generated #\(i)", rng: &rng, report: &report, cellLimit: 12)
        }
        XCTAssertEqual(report.unparsed, [])
        assertClean(report)
        for (k, v) in report.reasons.sorted(by: { $0.value > $1.value }) {
            print("refused \(v)x: \(k)")
            if ProcessInfo.processInfo.environment["FLASHTEX_TABLE_EXAMPLES"] != nil { print(report.examples[k] ?? "") }
        }
        print("generated: \(report.tables) tables, \(report.cellEdits) cell edits, \(report.operations) operations (\(report.refusals) refused)")
    }

    /// The same checks over `FLASHTEX_TABLE_CORPUS` (a corpus file or a
    /// directory of `.tex` files); skipped when it is not set.
    func testExternalCorpus() throws {
        guard let path = ProcessInfo.processInfo.environment["FLASHTEX_TABLE_CORPUS"] else { throw XCTSkip("FLASHTEX_TABLE_CORPUS is not set") }
        var tables: [(String, String)] = []
        var isDir: ObjCBool = false
        if FileManager.default.fileExists(atPath: path, isDirectory: &isDir), isDir.boolValue {
            let e = FileManager.default.enumerator(atPath: path)
            while let f = e?.nextObject() as? String {
                guard f.hasSuffix(".tex"), let text = try? String(contentsOfFile: path + "/" + f, encoding: .utf8) else { continue }
                for (k, t) in Self.tables(inDocument: text).enumerated() { tables.append(("\(f)#\(k)", t)) }
            }
        } else {
            tables = Self.corpusTables(try String(contentsOfFile: path, encoding: .utf8))
        }
        var rng = RNG(state: 99)
        var report = Report()
        for (label, table) in tables { check(table, label: label, rng: &rng, report: &report) }
        print("external corpus: \(report.tables) tables, \(report.unparsed.count) not opened, \(report.cellEdits) cell edits, \(report.operations) operations (\(report.refusals) refused), \(report.failures.count) failures")
        for u in report.unparsed.prefix(20) { print("not opened: \(u)") }
        assertClean(report)
    }

    // MARK: the generator

    static func generate(_ rng: inout RNG) -> String {
        let env = rng.pick(["tabular", "tabular", "tabular*", "tabularx", "array", "longtable"])
        let nl = rng.chance(0.15) ? "\r\n" : "\n"
        let cols = 1 + rng.int(5)
        var spec = ""
        let ruled = rng.chance(0.4)
        if ruled { spec += "|" }
        for c in 0..<cols {
            if c > 0, ruled { spec += "|" } else if c > 0, rng.chance(0.1) { spec += "@{\\,}" }
            spec += rng.pick(["l", "c", "r", "p{2cm}", ">{\\bfseries}l", env == "tabularx" ? "X" : "c", "S[table-format=2.1]"])
        }
        if ruled { spec += "|" }
        if rng.chance(0.08) { spec = "*{\(cols)}{c}" }
        var out = "\\begin{\(env)}"
        if env == "tabular*" { out += "{\\linewidth}" } else if env == "tabularx" { out += "{\\textwidth}" }
        if rng.chance(0.2) { out += "[t]" }
        out += "{\(spec)}"
        if rng.chance(0.2) { out += " % spec comment" }
        let booktabs = rng.chance(0.4)
        let indent = rng.pick(["", "  ", "\t", "    "])
        let inline = rng.chance(0.1)
        let sep = inline ? " " : nl + indent
        func rule(_ pos: String) -> String { booktabs ? "\\\(pos)rule" : "\\hline" }
        if rng.chance(0.6) { out += sep + rule("top") }
        let rows = 1 + rng.int(6)
        for r in 0..<rows {
            out += sep
            if rng.chance(0.08) { out += "\\rowcolor{gray!10}" + (rng.chance(0.5) ? " " : "") }
            if rng.chance(0.05) { out += "% a comment line" + nl + indent }
            var used = 0
            var cells: [String] = []
            while used < cols {
                let left = cols - used
                if left >= 2, rng.chance(0.08) {
                    let n = 2 + rng.int(left - 1)
                    cells.append("\\multicolumn{\(n)}{c}{span \(r)}")
                    used += n
                    continue
                }
                let cell = rng.pick(["a", "b\\&c", "{x & y}", "\\verb|&|", "$x^2$", "", "", "50\\%", "\\textbf{B}", "\\multirow{2}{*}{m}",
                                     "\\begin{tabular}{c}u\\\\v\\end{tabular}", "é ü 漢", "😀 x", "a % trailing" + nl + indent, "\\\\[x]".isEmpty ? "" : "q"])
                cells.append(cell)
                used += 1
            }
            if rng.chance(0.1), cells.count > 1 { cells.removeLast() } // a short row
            var line = ""
            for (k, c) in cells.enumerated() {
                if k > 0 { line += rng.pick([" & ", "&", " &", "& ", "  &  "]) }
                line += c
            }
            out += line
            let last = r == rows - 1
            if !(last && rng.chance(0.2)) {
                out += rng.pick([" \\\\", "\\\\", " \\\\[2pt]", " \\\\*", " \\tabularnewline", " \\\\ ", "\\\\ % note"])
                if env == "longtable", r == 0, rng.chance(0.5) { out += sep + rule("mid") + sep + "\\endhead" }
                else if rng.chance(0.25) { out += (rng.chance(0.3) ? " " : sep) + rule(last ? "bottom" : "mid") }
                else if rng.chance(0.05) { out += sep + "\\cline{1-1}" }
            }
        }
        out += nl + "\\end{\(env)}"
        return out
    }
}
