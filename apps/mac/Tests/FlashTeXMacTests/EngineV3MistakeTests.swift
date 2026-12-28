import FlashTeXDisplayListV3
import FlashTeXProtocol
import Foundation
import XCTest
@testable import FlashTeXMac

/// Ordinary mistakes, each with the report the engine sends for it (TeX
/// Live 2026's place and message): the row is at the mistake, in the right
/// file, and its first note says what is wrong there.
final class EngineV3MistakeTests: XCTestCase {
    /// `at`: the text TeX's report covers in `file` (nil: line 1 of a file outside the project), after `after`.
    private func rows(_ files: [String: String], open: [String]? = nil,
                      _ reports: [(code: String, message: String, file: String, line: Int, range: (Int, Int), more: [String: Any])]) throws -> [RuntimeV1.Diagnostic] {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("places-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        for (name, text) in files {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        let diags = try reports.map { r in
            let path = r.file.hasPrefix("/") ? r.file : root.path + "/" + r.file
            let d: [String: Any] = ["id": 1, "seq": 0, "exact": true, "severity": "error", "code": r.code, "message": r.message, "file": path,
                                    "line": r.line, "col": r.range.1, "range": [r.range.0, r.range.1],
                                    "trace": [["kind": "file", "file": path, "line": r.line, "col": r.range.1, "text": ["", ""]]]]
            return try DL3Diag.decode(Array(JSONSerialization.data(withJSONObject: d.merging(r.more) { $1 })))
        }
        let texts = files.filter { open?.contains($0.key) ?? true }
        return EngineV3Session.problems(diags: diags, documents: texts, roots: EngineV3Session.copyRoots(root), texts: texts)
    }

    /// The one row of `report` in main.tex: the text it marks, its line and its first note.
    private func place(_ text: String, _ code: String, _ message: String, line: Int, _ from: Int, _ to: Int, _ more: [String: Any] = [:]) throws -> (marked: String?, line: Int?, note: String) {
        let row = try XCTUnwrap(rows(["main.tex": text], [(code, message, "main.tex", line, (from, to), more)]).first)
        return (row.source.flatMap { text.utf8Slice($0.startByte, $0.endByte) }, row.source.flatMap { text.utf8Slice(0, $0.startByte)?.utf8.filter { $0 == 0x0A }.count }.map { $0 + 1 }, row.notes?.first ?? "")
    }

    private let dollar = "Missing $ inserted."

    func testAnOpenDollarIsMarkedNotTheBlankLineAfterIt() throws {
        let p = try place("Costs \\$5 and $a$, so\nthe value $x+y is small.\n\nNext.\n", "tex/missing-dollar", dollar, line: 3, 0, 0)
        XCTAssertEqual(p.marked, "$"); XCTAssertEqual(p.line, 2)
        XCTAssertEqual(p.note, "This $ is never closed: there is no $ for it before the paragraph ends.")
        let q = try place("We have\n\\[\n x = y\n\nNext \\[ a \\].\n", "tex/missing-dollar", dollar, line: 4, 0, 0)
        XCTAssertEqual(q.marked, "\\["); XCTAssertEqual(q.line, 2)
    }

    func testABlankLineInAFormulaIsTheMistake() throws {
        let p = try place("\\begin{equation}\n x = y\n\n\\end{equation}\n", "tex/missing-dollar", dollar, line: 3, 0, 0)
        XCTAssertEqual(p.line, 3)
        XCTAssertTrue(p.note.hasPrefix("There is a blank line inside the formula"), p.note)
    }

    func testWhatWorksOnlyInMathIsNamedAndItsEchoGoesWithIt() throws {
        let text = "The file my_file is here.\n\nNext.\n"
        let r = try rows(["main.tex": text], [("tex/missing-dollar", dollar, "main.tex", 1, (11, 12), [:]), ("tex/missing-dollar", dollar, "main.tex", 2, (0, 0), [:])])
        XCTAssertEqual(r.map { $0.source?.startByte }, [11, 11])
        XCTAssertTrue(r[0].notes?.first?.contains("write \\_") ?? false)
        XCTAssertTrue(r[1].notes?.first?.hasPrefix("This comes from the _") ?? false)
        XCTAssertTrue(try place("An \\alpha here.\n", "tex/missing-dollar", dollar, line: 1, 3, 9).note.hasPrefix("\\alpha works only in math"))
    }

    func testDollarsInsideAlignAreMarked() throws {
        let text = "\\begin{align}\n \\text{if $z$} \\\\ $x &= y$\n\\end{align}\n"
        let p = try place(text, "tex/missing-right-brace", "Missing } inserted.", line: 3, 0, 11)
        XCTAssertEqual(p.marked, "$"); XCTAssertEqual(p.line, 2)
        XCTAssertEqual(text.utf8Slice(0, try XCTUnwrap(rows(["main.tex": text], [("tex/missing-right-brace", "Missing } inserted.", "main.tex", 3, (0, 11), [:])])[0].source?.startByte))?.hasSuffix("\\\\ "), true)
    }

    func testAnUnclosedBraceNamesTheAuthorsCommand() throws {
        let m = "File ended while scanning use of \\@xdblarg."
        XCTAssertEqual(try place("\\subsection{Method\nText.\n", "tex/file-ended-while-scanning", m, line: 1, 11, 12).note, "This { after \\subsection is never closed. Add the missing }.")
        XCTAssertEqual(try place("$\\frac{1}{2$ x\n", "tex/file-ended-while-scanning", m, line: 1, 9, 10).note, "This { after \\frac{1} is never closed. Add the missing }.")
        XCTAssertTrue(try place("\\textbf{50% off} now\n", "tex/file-ended-while-scanning", m, line: 1, 7, 8).note.hasPrefix("The % after this {"))
        let p = try place("\\title{A paper\n\nText.\n", "tex/paragraph-ended-before-argument-complete", "Paragraph ended before \\title was complete.", line: 2, 0, 0)
        XCTAssertEqual(p.marked, "{"); XCTAssertEqual(p.line, 1)
    }

    /// A list left open is marked where it opens, in an unopened chapter too.
    func testAnEnvironmentLeftOpenIsMarkedAtItsBegin() throws {
        let main = "\\begin{document}\n\\input{ch}\n\\end{document}\n", ch = "Text.\n\\begin{itemize}\n\\item One\n"
        let r = try rows(["main.tex": main, "ch.tex": ch], open: ["main.tex"],
                         [("latex/environment-mismatch", "LaTeX Error: \\begin{itemize} on input line 2 ended by \\end{document}.", "main.tex", 3, (0, 14), [:])])[0]
        XCTAssertEqual(r.source, .init(path: "ch.tex", startByte: 6, endByte: 21))
        XCTAssertEqual(r.notes?.first, "This \\begin{itemize} is never closed. Add \\end{itemize} where it should end.")
        let q = try place("\\begin{itemize}\n\\item One\n\\end{itmize}\n", "latex/environment-mismatch", "LaTeX Error: \\begin{itemize} on input line 1 ended by \\end{itmize}.", line: 3, 0, 12)
        XCTAssertEqual(q.marked, "\\end{itmize}")
        XCTAssertTrue(q.note.contains("on line 1 is still open"), q.note)
    }

    func testListsAndTables() throws {
        XCTAssertEqual(try place("\\item First\n", "latex/lonely-item", "LaTeX Error: Lonely \\item.", line: 1, 6, 7).marked, "\\item")
        let p = try place("\\begin{itemize}\nFirst\n\\item B\n\\end{itemize}\n", "latex/missing-item", "LaTeX Error: Something's wrong.", line: 4, 0, 13)
        XCTAssertEqual(p.marked, "First")
        // A misplaced \hline: what TeX says next at the same place is no advice of its own.
        let r = try rows(["main.tex": "a & b \\hline \\\\\n"], [("tex/misplaced", "Misplaced \\noalign.", "main.tex", 1, (6, 12), [:]),
                                                           ("tex/illegal-unit", "Illegal unit of measure (pt inserted).", "main.tex", 1, (6, 12), [:])])
        XCTAssertEqual(r[0].notes, ["\\hline has to come right after the \\\\ that ends a row. Add \\\\ before it."])
        XCTAssertEqual(r[1].notes, [EngineV3Mistake.consequence])
    }

    func testPackagesAndOptions() throws {
        let text = "\\documentclass[12ptt]{article}\n\\usepackage[foo]{amsmath}\n\\usepackage{graphicx}\n\\usepackage[draft]{graphicx}\n\\title{A}\n\\begin{document}\n"
        let clash = try place(text, "latex/option-clash", "LaTeX Error: Option clash for package graphicx.", line: 5, 0, 6)
        XCTAssertEqual(clash.marked, "\\usepackage[draft]{graphicx}")
        XCTAssertTrue(clash.note.contains("on line 3"), clash.note)
        let unused = try place(text, "latex/unused-global-option-ptt", "LaTeX Warning: Unused global option(s): [12ptt].", line: 6, 0, 16)
        XCTAssertEqual(unused.marked, "12ptt")
        let row = try rows(["main.tex": text], [("latex/unknown-option", "LaTeX Error: Unknown option `foo' for package `amsmath'.", "/tl/amsmath.sty", 93, (15, 19), [:])])[0]
        XCTAssertEqual(row.source.flatMap { text.utf8Slice($0.startByte, $0.endByte) }, "\\usepackage[foo]{amsmath}")
        XCTAssertTrue(row.message.hasPrefix("Unknown option"), row.message)
    }

    func testAMissingFontIsNamedAndMarked() throws {
        let text = "\\setmainfont{No Such Font}\n\\title{A}\n"
        let detail = "(fontspec)                The font \"No Such Font\" cannot be found; this may\n(fontspec)                be but usually is not a fontspec bug."
        let row = try rows(["main.tex": text], [("package/fontspec/unknown", "Package fontspec Error: ", "main.tex", 2, (0, 6), ["detail": detail])])[0]
        XCTAssertEqual(row.source.flatMap { text.utf8Slice($0.startByte, $0.endByte) }, "No Such Font")
        XCTAssertTrue(row.message.hasPrefix("fontspec: The font \"No Such Font\" cannot be found"), row.message)
        XCTAssertEqual(row.notes, ["No font of this name is installed or in the project. Check its spelling, or choose another."])
    }

    func testAMistakeInTheBibliographyIsAtItsCommand() throws {
        let text = "\\cite{a}\n\\bibliography{refs}\n"
        let row = try rows(["main.tex": text], [("tex/missing-dollar", dollar, "/out/main.bbl", 5, (20, 21), [:])])[0]
        XCTAssertEqual(row.source.flatMap { text.utf8Slice($0.startByte, $0.endByte) }, "\\bibliography{refs}")
        XCTAssertEqual(row.notes?.last, "The mistake is in main.bbl, line 5, which is made from your bibliography files. Correct it there.")
    }

    func testADocumentWithoutAnEndIsMarkedAtItsEnd() throws {
        let text = "\\begin{document}\nThe last line.\n\n"
        let d = try DL3Diag.decode(Array(#"{"id":1,"seq":0,"severity":"error","code":"tex/emergency-stop","message":"Emergency stop.","help":["*** (job aborted, no legal \\end found)"],"fatal":true}"#.utf8))
        let row = EngineV3Session.problems(diags: [d], documents: ["main.tex": text], roots: [], texts: ["main.tex": text])[0]
        XCTAssertEqual(row.source.flatMap { text.utf8Slice($0.startByte, $0.endByte) }, "The last line.")
        XCTAssertEqual(row.notes?.first, "Add \\end{document} as the last line.")
    }

    /// The status bar's note of a missing .bib goes once the name is right.
    func testTheNoteOfAMissingBibliographyFileGoesWithTheMistake() {
        let note = EngineV3ToolNote.notRun("bibtex main", because: "not found: /p/a/refs.bib")
        XCTAssertEqual(note, "No bibliography was made: refs.bib was not found.")
        XCTAssertEqual(EngineV3ToolNote.notRun("biber main", because: "a.bib, b.bib not found"), "No bibliography was made: a.bib and b.bib were not found.")
        XCTAssertEqual(EngineV3ToolNote.notRun("biber main", because: "biber is not installed"), "biber main not run: biber is not installed")
        XCTAssertEqual(EngineV3ToolNote.settled(note, skip: note, skipped: 1), note)
        XCTAssertEqual(EngineV3ToolNote.settled(note, skip: note, skipped: nil), note, "an older host does not say")
        XCTAssertNil(EngineV3ToolNote.settled(note, skip: note, skipped: 0))
        XCTAssertEqual(EngineV3ToolNote.settled("bibtex main: errors", skip: note, skipped: 0), "bibtex main: errors")
        XCTAssertNil(EngineV3ToolNote.settled("Running bibtex main…", skip: nil, skipped: nil))
    }

    /// XeTeX names no place for a character its font lacks.
    func testACharacterTheFontLacksIsMarked() throws {
        let main = "\\input{ch}\n% 中\n", ch = "A 中 here, 中 there.\n"
        func row(_ c: String) throws -> RuntimeV1.Diagnostic {
            let d: [String: Any] = ["id": 1, "seq": 0, "exact": false, "severity": "warning", "code": "tex/missing-character",
                                    "message": "Missing character: There is no \(c) in font [lmroman10-regular]"]
            let root = FileManager.default.temporaryDirectory.appendingPathComponent("places-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: root) }
            try ch.write(to: root.appendingPathComponent("ch.tex"), atomically: true, encoding: .utf8)
            return EngineV3Session.problems(diags: [try DL3Diag.decode(Array(JSONSerialization.data(withJSONObject: d)))], documents: ["main.tex": main],
                                            roots: EngineV3Session.copyRoots(root), texts: ["main.tex": main])[0]
        }
        XCTAssertEqual(try row("中 (U+4E2D)").source, .init(path: "ch.tex", startByte: 2, endByte: 5))
        let bad = try row("\u{FFFD} (U+FFFD)")
        XCTAssertNil(bad.source)
        XCTAssertTrue(bad.notes?.first?.hasSuffix("Save that file again as UTF-8.") ?? false)
    }

    /// LaTeX's "See the LaTeX manual …", its nameless macro and a package's own are not said to the author.
    func testNoNotesAboutLaTeXsInsides() throws {
        let trace: [[String: Any]] = [["kind": "macro", "name": " ", "text": ["", ""], "def": ["file": "main.tex", "line": 1]],
                                      ["kind": "macro", "name": "\\setkeys", "text": ["", ""], "def": ["file": "/tl/keyval.sty", "line": 27]]]
        let row = try rows(["main.tex": "\\foo{x}\n"], [("latex/made-up", "LaTeX Error: Made up.", "main.tex", 1, (0, 7),
            ["trace": trace, "detail": "See the LaTeX manual or LaTeX Companion for explanation.\nType  H <return>  for immediate help.", "help": ["You're in trouble here."]])])[0]
        XCTAssertNil(row.notes); XCTAssertNil(row.help)
    }
}
