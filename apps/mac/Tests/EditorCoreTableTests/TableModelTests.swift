import Foundation
import XCTest
@testable import FlashTeXEditorCore

/// Unit tests of the table editor's model: what it reads, what each
/// operation writes, and what it refuses. TablePropertyTests checks the same
/// promises over many tables.
final class TableModelTests: XCTestCase {
    typealias T = LaTeXTable

    func table(_ s: String, file: StaticString = #filePath, line: UInt = #line) throws -> T.Table {
        switch T.parse(s) {
        case .success(let t): return t
        case .failure(let why):
            XCTFail("not parsed: \(why.message)", file: file, line: line)
            throw why
        }
    }

    func ok(_ r: Result<T.Table, T.Refusal>, file: StaticString = #filePath, line: UInt = #line) throws -> T.Table {
        switch r {
        case .success(let t): return t
        case .failure(let why):
            XCTFail("refused: \(why.message)", file: file, line: line)
            throw why
        }
    }

    func refused(_ r: Result<T.Table, T.Refusal>, containing: String, file: StaticString = #filePath, line: UInt = #line) {
        switch r {
        case .success(let t): XCTFail("not refused:\n\(t.source)", file: file, line: line)
        case .failure(let why): XCTAssertTrue(why.message.contains(containing), why.message, file: file, line: line)
        }
    }

    func cells(_ t: T.Table) -> [[String]] { t.rows.map { $0.cells.map(\.text) } }

    let basic = "\\begin{tabular}{|l|c|}\n  \\hline\n  a & b \\\\\n  c & d \\\\\n  \\hline\n\\end{tabular}"

    // MARK: reading

    func testReadsRowsCellsRulesAndSpec() throws {
        let t = try table(basic)
        XCTAssertEqual(t.environment, "tabular")
        XCTAssertEqual(cells(t), [["a", "b"], ["c", "d"]])
        XCTAssertEqual(t.columnCount, 2)
        XCTAssertEqual(t.columns?.map(\.spec), ["l", "c"])
        XCTAssertEqual(t.columns?.map(\.alignment), ["l", "c"])
        XCTAssertEqual(t.boundaries.map(\.hasRule), [true, false, true])
        XCTAssertEqual(t.rows.map(\.terminator), ["\\\\", "\\\\"])
        XCTAssertEqual(t.source, basic)
    }

    func testEveryEnvironmentOpens() throws {
        for (src, env, cols) in [
            ("\\begin{tabular*}{\\linewidth}{@{\\extracolsep{\\fill}}lr}x&y\\\\\\end{tabular*}", "tabular*", 2),
            ("\\begin{tabularx}{\\textwidth}{lX}x&y\\\\\\end{tabularx}", "tabularx", 2),
            ("\\begin{tabulary}{\\textwidth}{LCR}x&y&z\\\\\\end{tabulary}", "tabulary", 3),
            ("\\begin{array}{cc}x&y\\end{array}", "array", 2),
            ("\\begin{longtable}{ll}x&y\\\\\\end{longtable}", "longtable", 2),
            ("\\begin{tabular}[t]{*{3}{c}}x&y&z\\\\\\end{tabular}", "tabular", 3),
        ] {
            let t = try table(src)
            XCTAssertEqual(t.environment, env)
            XCTAssertEqual(t.columnCount, cols, src)
            XCTAssertNil(T.Session(t).edit)
        }
    }

    func testSpecialPiecesAreKeptAndShownHonestly() throws {
        let src = """
        \\begin{tabular}{lcr} % the spec
          \\rowcolor{gray!20} \\multicolumn{2}{c|}{Head} & x \\\\[2pt]
          \\cline{1-2}
          \\multirow{2}{*}{M} & {a & b} & 50\\% \\\\*
          & \\verb|&| & y % note
            \\tabularnewline
          \\begin{tabular}{c}u\\\\v\\end{tabular} & \\& & z\\\\
        \\end{tabular}
        """
        let t = try table(src)
        XCTAssertEqual(t.rows.count, 4)
        XCTAssertEqual(t.rows[0].cells[0].text, "Head")
        XCTAssertEqual(t.rows[0].cells[0].span, 2)
        XCTAssertEqual(t.rows[0].cells[0].multicolumnSpec, "c|")
        XCTAssertEqual(t.rows[0].cells[1].column, 2)
        XCTAssertEqual(t.rows[0].terminator, "\\\\[2pt]")
        XCTAssertEqual(t.boundaries[1].notes, ["\\cline{1-2}"])
        XCTAssertEqual(t.rows[1].cells[0].text, "M")
        XCTAssertEqual(t.rows[1].cells[0].rowSpan, 2)
        XCTAssertEqual(t.rows[1].cells[1].text, "{a & b}")
        XCTAssertEqual(t.rows[1].terminator, "\\\\*")
        XCTAssertEqual(t.rows[2].cells.map(\.text), ["", "\\verb|&|", "y"])
        XCTAssertEqual(t.rows[2].cells[2].comments, ["% note"])
        XCTAssertEqual(t.rows[2].terminator, "\\tabularnewline")
        XCTAssertEqual(t.rows[3].cells.map(\.text), ["\\begin{tabular}{c}u\\\\v\\end{tabular}", "\\&", "z"])
        XCTAssertEqual(t.source, src)
    }

    func testLongtableHeadIsANoteAndCRLFIsKept() throws {
        let src = "\\begin{longtable}{ll}\r\n\\caption{T}\\\\\r\nA & B\\\\\r\n\\endhead\r\na & b\\\\\r\n\\end{longtable}"
        let t = try table(src)
        XCTAssertEqual(t.newline, "\r\n")
        XCTAssertEqual(cells(t), [["A", "B"], ["a", "b"]])
        XCTAssertTrue(t.boundaries[0].notes.contains { $0.contains("\\caption") })
        XCTAssertTrue(t.boundaries[1].notes.contains("\\endhead"))
        let n = try ok(t.insertingRow(below: 1))
        XCTAssertTrue(n.source.contains("a & b\\\\\r\n& \\\\\r\n\\end"), n.source)
        XCTAssertFalse(n.source.replacingOccurrences(of: "\r\n", with: "").contains("\n"))
    }

    func testUnreadableSpecIsRefusedForColumnsOnly() throws {
        let t = try table("\\begin{tabular}{\\mycols}a & b\\\\\\end{tabular}")
        XCTAssertNotNil(t.specProblem)
        XCTAssertEqual(try ok(t.settingCell(row: 0, column: 1, to: "B")).source, "\\begin{tabular}{\\mycols}a & B\\\\\\end{tabular}")
        refused(t.insertingColumn(after: 0), containing: "spec")
        refused(t.deletingColumn(0), containing: "spec")
        refused(t.settingAlignment("c", column: 0), containing: "spec")
    }

    func testNoSpecIsRefused() {
        guard case .failure(let why) = T.parse("\\begin{array}({cc})a&b\\end{array}") else { return XCTFail() }
        XCTAssertTrue(why.message.contains("no column spec"))
    }

    // MARK: cells

    func testOneCellChangesOnlyThatCell() throws {
        let t = try table(basic)
        let n = try ok(t.settingCell(row: 1, column: 0, to: "\\textbf{C}"))
        XCTAssertEqual(n.source, basic.replacingOccurrences(of: "  c & d", with: "  \\textbf{C} & d"))
        let e = try XCTUnwrap(T.minimalEdit(from: t.source, to: n.source))
        XCTAssertEqual(e.replacement, "\\textbf{C}")
    }

    func testMulticolumnCellEditsItsContentOnly() throws {
        let t = try table("\\begin{tabular}{lll}\\multicolumn{2}{c}{Head} & x\\\\\\end{tabular}")
        XCTAssertEqual(try ok(t.settingCell(row: 0, column: 0, to: "New")).source,
                       "\\begin{tabular}{lll}\\multicolumn{2}{c}{New} & x\\\\\\end{tabular}")
        refused(t.settingCell(row: 0, column: 1, to: "y"), containing: "multicolumn")
    }

    func testBlankAndMissingCells() throws {
        let t = try table("\\begin{tabular}{lll}\na &  & c \\\\\nd \\\\\n\\end{tabular}")
        XCTAssertEqual(try ok(t.settingCell(row: 0, column: 1, to: "B")).source, "\\begin{tabular}{lll}\na & B & c \\\\\nd \\\\\n\\end{tabular}")
        XCTAssertEqual(try ok(t.settingCell(row: 1, column: 2, to: "F")).source, "\\begin{tabular}{lll}\na &  & c \\\\\nd & & F \\\\\n\\end{tabular}")
    }

    func testTypedTextIsValidated() throws {
        let t = try table(basic)
        for (text, why) in [("x & y", "&"), ("x \\\\ y", "ends the row"), ("{x", "{ without"), ("x}", "}"),
                            ("50% off", "%"), ("\\hline", "between rows"), ("a\\", "backslash"), ("\\verb|x", "verb"),
                            ("\\begin{center}", "\\begin{center}")] {
            refused(t.settingCell(row: 0, column: 0, to: text), containing: why)
        }
        // A cell starting with [ right after \\ would be read as its option.
        refused(t.settingCell(row: 1, column: 0, to: "[x]"), containing: "as typed")
        // LaTeX as is: a \& or a braced & is fine.
        XCTAssertNoThrow(try ok(t.settingCell(row: 0, column: 0, to: "A \\& {B & C} $x$")))
        // A % comment is fine when the cell ends its line.
        let last = try table("\\begin{tabular}{ll}\na & b\n\\\\\n\\end{tabular}")
        XCTAssertNoThrow(try ok(last.settingCell(row: 0, column: 1, to: "b % why")))
    }

    func testCellAfterARowCommandKeepsItsSpace() throws {
        let t = try table("\\begin{tabular}{l}\na\\\\\n\\bottomrule\\\\\n\\end{tabular}")
        XCTAssertEqual(try ok(t.settingCell(row: 1, column: 0, to: "x")).source, "\\begin{tabular}{l}\na\\\\\n\\bottomrule x \\\\\n\\end{tabular}")
    }

    // MARK: rows

    func testInsertDeleteAndMoveRows() throws {
        let t = try table(basic)
        let above = try ok(t.insertingRow(above: 0))
        XCTAssertEqual(above.source, "\\begin{tabular}{|l|c|}\n  \\hline\n  & \\\\\n  a & b \\\\\n  c & d \\\\\n  \\hline\n\\end{tabular}")
        let below = try ok(t.insertingRow(below: 1, cells: ["e", "f"]))
        XCTAssertEqual(cells(below), [["a", "b"], ["c", "d"], ["e", "f"]])
        XCTAssertEqual(try ok(below.deletingRow(2)).source, basic)
        let moved = try ok(t.movingRow(0, by: 1))
        XCTAssertEqual(moved.source, "\\begin{tabular}{|l|c|}\n  \\hline\n  c & d \\\\\n  a & b \\\\\n  \\hline\n\\end{tabular}")
        XCTAssertEqual(try ok(moved.movingRow(1, by: -1)).source, basic)
        refused(try table("\\begin{tabular}{l}a\\\\\\end{tabular}").deletingRow(0), containing: "at least one row")
    }

    func testDeletingARowMergesItsRules() throws {
        let t = try table("\\begin{tabular}{l}\n\\toprule\na \\\\\n\\midrule\nb \\\\\n\\bottomrule\n\\end{tabular}")
        XCTAssertEqual(try ok(t.deletingRow(1)).source, "\\begin{tabular}{l}\n\\toprule\na \\\\\n\\bottomrule\n\\end{tabular}")
        XCTAssertEqual(try ok(t.deletingRow(0)).source, "\\begin{tabular}{l}\n\\toprule\nb \\\\\n\\bottomrule\n\\end{tabular}")
    }

    func testLastRowWithoutBreak() throws {
        let t = try table("\\begin{tabular}{ll}\na & b \\\\\nc & d\n\\end{tabular}")
        XCTAssertEqual(t.rows[1].terminator, "")
        let n = try ok(t.insertingRow(below: 1))
        XCTAssertEqual(n.source, "\\begin{tabular}{ll}\na & b \\\\\nc & d \\\\\n&\n\\end{tabular}")
        XCTAssertEqual(try ok(n.deletingRow(2)).source, t.source)
        let ruled = try ok(t.settingRule(boundary: 2, on: true, style: .hline))
        XCTAssertTrue(ruled.boundaries[2].hasRule)
        XCTAssertEqual(cells(ruled), cells(t))
    }

    // MARK: rules

    func testRulesInTheTablesStyle() throws {
        let t = try table(basic)
        XCTAssertEqual(t.ruleStyle(default: .booktabs), .hline)
        let mid = try ok(t.settingRule(boundary: 1, on: true, style: .hline))
        XCTAssertEqual(mid.source, "\\begin{tabular}{|l|c|}\n  \\hline\n  a & b \\\\\n  \\hline\n  c & d \\\\\n  \\hline\n\\end{tabular}")
        XCTAssertEqual(try ok(mid.settingRule(boundary: 1, on: false, style: .hline)).source, basic)
        let bt = try table("\\begin{tabular}{l}\n\\toprule\na \\\\\nb \\\\\n\\bottomrule\n\\end{tabular}")
        XCTAssertEqual(bt.ruleStyle(default: .hline), .booktabs)
        XCTAssertTrue(try ok(bt.settingRule(boundary: 1, on: true, style: .booktabs)).source.contains("a \\\\\n\\midrule\nb"))
        let off = try ok(bt.settingRule(boundary: 0, on: false, style: .booktabs))
        XCTAssertEqual(off.source, "\\begin{tabular}{l}\na \\\\\nb \\\\\n\\bottomrule\n\\end{tabular}")
    }

    func testClineIsANoteNotAFullRule() throws {
        let t = try table("\\begin{tabular}{ll}\na & b \\\\ \\cline{1-1}\nc & d \\\\\n\\end{tabular}")
        XCTAssertFalse(t.boundaries[1].hasRule)
        XCTAssertEqual(t.boundaries[1].notes, ["\\cline{1-1}"])
    }

    // MARK: columns

    func testInsertDeleteAndMoveColumns() throws {
        let t = try table(basic)
        let ins = try ok(t.insertingColumn(after: 0))
        XCTAssertEqual(ins.specText, "|l|l|c|")
        XCTAssertEqual(cells(ins), [["a", "", "b"], ["c", "", "d"]])
        XCTAssertEqual(try ok(ins.deletingColumn(1)).source, basic)
        let moved = try ok(t.movingColumn(0, by: 1))
        XCTAssertEqual(moved.specText, "|c|l|")
        XCTAssertEqual(cells(moved), [["b", "a"], ["d", "c"]])
        XCTAssertEqual(try ok(moved.movingColumn(1, by: -1)).source, basic)
        let del = try ok(t.deletingColumn(0))
        XCTAssertEqual(del.specText, "|c|")
        XCTAssertEqual(cells(del), [["b"], ["d"]])
    }

    func testColumnsThroughAMulticolumnAreRefused() throws {
        let t = try table("\\begin{tabular}{lll}\n\\multicolumn{2}{c}{H} & x \\\\\na & b & c \\\\\n\\end{tabular}")
        refused(t.deletingColumn(1), containing: "multicolumn")
        refused(t.movingColumn(0, by: 1), containing: "multicolumn")
        let ins = try ok(t.insertingColumn(after: 0))
        XCTAssertTrue(ins.source.contains("\\multicolumn{3}{c}{H}"), ins.source)
        XCTAssertEqual(ins.columnCount, 4)
    }

    func testAlignment() throws {
        let t = try table("\\begin{tabular}{lp{2cm}>{\\bfseries}c}a&b&c\\\\\\end{tabular}")
        XCTAssertEqual(t.columns?.map(\.alignment), ["l", nil, "c"])
        XCTAssertEqual(try ok(t.settingAlignment("r", column: 0)).specText, "rp{2cm}>{\\bfseries}c")
        XCTAssertEqual(try ok(t.settingAlignment("l", column: 2)).specText, "lp{2cm}>{\\bfseries}l")
        refused(t.settingAlignment("c", column: 1), containing: "p{2cm}")
        let rep = try table("\\begin{tabular}{*{3}{c}}a&b&c\\\\\\end{tabular}")
        XCTAssertEqual(try ok(rep.settingAlignment("l", column: 1)).specText, "clc")
    }

    // MARK: paste

    func testPasteEscapesAndGrows() throws {
        XCTAssertEqual(T.delimitedRows("a\tb\nc\td\n"), [["a", "b"], ["c", "d"]])
        XCTAssertEqual(T.delimitedRows("x,\"y, z\",\"q \"\"w\"\"\"\r\n1,2,3"), [["x", "y, z", "q \"w\""], ["1", "2", "3"]])
        XCTAssertEqual(T.escapePlainText("50% & $3 #1 a_b {x} \\ ~ ^"),
                       "50\\% \\& \\$3 \\#1 a\\_b \\{x\\} \\textbackslash{} \\textasciitilde{} \\textasciicircum{}")
        let t = try table(basic)
        let p = try ok(t.pasting(T.pastedCells("x%\ty\nz\tw\tv\nu"), row: 1, column: 0))
        XCTAssertEqual(cells(p), [["a", "b", ""], ["x\\%", "y", ""], ["z", "w", "v"], ["u", "", ""]])
        XCTAssertEqual(p.columnCount, 3)
        let mc = try table("\\begin{tabular}{ll}\\multicolumn{2}{c}{H}\\\\\\end{tabular}")
        refused(mc.pasting([["a", "b"]], row: 0, column: 0), containing: "multicolumn")
    }

    // MARK: locating, new tables, packages, the session

    func testLocateFindsTheInnermostTable() throws {
        let doc = "text\n  \\begin{tabular}{ll}\n    a & \\begin{tabular}{c}x\\\\y\\end{tabular} \\\\\n  \\end{tabular}\n"
        let ns = doc as NSString
        let inner = ns.range(of: "x\\\\y").location
        let found = try XCTUnwrap(T.locate(in: ns, caret: inner, indentUnit: "  "))
        let located = try found.get()
        XCTAssertEqual(located.table.columnCount, 1)
        let outer = try XCTUnwrap(T.locate(in: ns, caret: ns.range(of: "a &").location, indentUnit: "  ")).get()
        XCTAssertEqual(outer.table.columnCount, 2)
        XCTAssertEqual(outer.table.beginIndent, "  ")
        XCTAssertEqual(ns.substring(with: outer.range), outer.table.source)
        XCTAssertNil(T.locate(in: ns, caret: 1, indentUnit: "  "))
    }

    func testNewTable() throws {
        let built = T.newTableText(.init(rows: 2, columns: 3, rules: .booktabs), indent: "  ", indentUnit: "  ")
        XCTAssertEqual(built.text, "\\begin{tabular}{lll}\n    \\toprule\n    & & \\\\\n    \\midrule\n    & & \\\\\n    \\bottomrule\n  \\end{tabular}")
        let t = try table(built.text)
        XCTAssertEqual(cells(t), [["", "", ""], ["", "", ""]])
        let doc = "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\nHello\n\\end{document}\n"
        let caret = (doc as NSString).range(of: "Hello").location + 5
        let plan = try T.insertionPlan(.init(rows: 1, columns: 2, rules: .booktabs), in: doc, selection: NSRange(location: caret, length: 0),
                                       indentUnit: "  ", addPackage: "booktabs").get()
        XCTAssertEqual(plan.addsPackage, "booktabs")
        var out = doc as NSString
        for e in plan.edits.sorted(by: { $0.range.location > $1.range.location }) { out = out.replacingCharacters(in: e.range, with: e.replacement) as NSString }
        XCTAssertEqual(out as String, "\\documentclass{article}\n\\usepackage{amsmath}\n\\usepackage{booktabs}\n\\begin{document}\nHello\n\\begin{tabular}{ll}\n  \\toprule\n  & \\\\\n  \\bottomrule\n\\end{tabular}\n\\end{document}\n")
        XCTAssertEqual(out.substring(with: NSRange(location: plan.caret, length: 4)), "& \\\\")
        guard case .failure = T.insertionPlan(.init(), in: doc, selection: NSRange(location: 5, length: 0), indentUnit: "  ") else { return XCTFail("preamble") }
    }

    func testPackages() {
        let doc = "\\documentclass{article}\n% \\usepackage{booktabs}\n\\usepackage[x]{array, tabularx}\n\\begin{document}\\end{document}"
        XCTAssertTrue(T.loadsPackage("tabularx", in: doc))
        XCTAssertFalse(T.loadsPackage("booktabs", in: doc))
        XCTAssertTrue(T.loadsPackage("booktabs", in: "\\documentclass{memoir}\n\\begin{document}"))
        XCTAssertTrue(T.isRootDocument(doc))
        XCTAssertFalse(T.isRootDocument("\\section{x}"))
        XCTAssertNil(T.packageInsertion("tabularx", in: doc))
        XCTAssertEqual(T.packageInsertion("booktabs", in: doc)?.text, "\\usepackage{booktabs}\n")
    }

    func testSessionUndoRedoAndOneEdit() throws {
        var s = T.Session(try table(basic))
        XCTAssertNil(s.edit)
        XCTAssertNil(s.perform { $0.settingCell(row: 0, column: 0, to: "A") })
        XCTAssertNil(s.perform { $0.settingCell(row: 1, column: 1, to: "D") })
        let refusal = s.perform { $0.deletingColumn(5) }
        XCTAssertNotNil(refusal)
        XCTAssertTrue(s.isChanged)
        let e = try XCTUnwrap(s.edit)
        XCTAssertEqual((basic as NSString).replacingCharacters(in: e.range, with: e.replacement),
                       basic.replacingOccurrences(of: "a & b", with: "A & b").replacingOccurrences(of: "c & d", with: "c & D"))
        s.undo(); s.undo()
        XCTAssertFalse(s.isChanged)
        XCTAssertNil(s.edit)
        s.redo()
        XCTAssertEqual(cells(s.table), [["A", "b"], ["c", "d"]])
    }
}
