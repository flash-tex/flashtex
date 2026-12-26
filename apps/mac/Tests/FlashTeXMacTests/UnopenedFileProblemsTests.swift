import XCTest
import FlashTeXDisplayListV3
import FlashTeXProtocol
@testable import FlashTeXMac

/// #2819: a diagnostic in a project file that is not open in a tab maps to
/// its file and line (from the project copy the compile read), not "no
/// source mapping" with a raw `ch1.tex:3:` prefix.
final class UnopenedFileProblemsTests: XCTestCase {
    func testADiagnosticInAnUnopenedProjectFileMapsToItsLine() throws {
        let copy = FileManager.default.temporaryDirectory.appendingPathComponent("copy-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: copy, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: copy) }
        let ch1 = "\\chapter{One}\nSee \\cite{ref5}.\n"
        try ch1.write(to: copy.appendingPathComponent("ch1.tex"), atomically: true, encoding: .utf8)
        let d: DL3JSON = .object(["severity": .string("warning"), "message": .string("Citation 'ref5' on page 3 undefined"),
                                  "file": .string(copy.path + "/ch1.tex"), "line": .int(2)])
        let missing: DL3JSON = .object(["severity": .string("warning"), "message": .string("gone"),
                                        "file": .string(copy.path + "/ch9.tex"), "line": .int(1)])
        let rows = EngineV3Session.problems([d, missing], documents: ["main.tex": "x"], roots: EngineV3Session.copyRoots(copy))
        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(row.source?.path, "ch1.tex", row.message)
        XCTAssertEqual(row.message, "Citation 'ref5' on page 3 undefined", "no raw file:line prefix")
        let line2 = (ch1.utf8.firstIndex(of: UInt8(ascii: "\n")).map { ch1.utf8.distance(from: ch1.utf8.startIndex, to: $0) + 1 }) ?? 0
        XCTAssertEqual(row.source?.startByte, line2, "line 2 of ch1.tex")
        XCTAssertNil(rows[1].source, "a file the copy does not hold stays unmapped")
        XCTAssertTrue(rows[1].message.hasPrefix("ch9.tex:1: "), rows[1].message)
    }

    /// The same through the structured diagnostics (`diag-v1`), which the
    /// app uses: there the rows of unopened chapters had lost their mapping
    /// again ("ch3.tex:52:71: Overfull \\hbox", "no source mapping").
    func testAStructuredDiagnosticInAnUnopenedProjectFileMapsToItsLine() throws {
        let copy = FileManager.default.temporaryDirectory.appendingPathComponent("copy-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: copy, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: copy) }
        let ch3 = "\\chapter{Three}\nA paragraph with an overfull line.\n"
        try ch3.write(to: copy.appendingPathComponent("ch3.tex"), atomically: true, encoding: .utf8)
        let json = #"{"id":1,"seq":1,"severity":"warning","code":"overfull-hbox","origin":"tex","message":"Overfull \\hbox (1.82pt too wide) in paragraph at lines 2--2","file":"\#(copy.path)/ch3.tex","line":2,"col":4}"#
        let gone = #"{"id":2,"seq":2,"severity":"warning","code":"x","origin":"tex","message":"gone","file":"\#(copy.path)/ch9.tex","line":1}"#
        let diags = try [json, gone].map { try DL3Diag.decode(Array($0.utf8)) }
        let rows = EngineV3Session.problems(diags: diags, documents: ["main.tex": "x"], roots: EngineV3Session.copyRoots(copy))
        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(row.source?.path, "ch3.tex", row.message)
        XCTAssertFalse(row.message.hasPrefix("ch3.tex:"), "no raw file:line prefix: \(row.message)")
        let line2 = ch3.utf8.distance(from: ch3.utf8.startIndex, to: ch3.utf8.firstIndex(of: UInt8(ascii: "\n"))!) + 1
        XCTAssertEqual(row.source.map { $0.startByte >= line2 }, true, "on line 2 of ch3.tex")
        XCTAssertNil(rows[1].source, "a file the copy does not hold stays unmapped")
    }

    /// The row's place in the Problems list reads as a line, as for an open
    /// file: arXiv 2608.08558's rows in its unopened `sections/*.tex` read
    /// "sections/4_exp.tex bytes 6947..<6960".
    func testAnUnopenedFilesRowIsLabelledByItsLine() throws {
        let copy = FileManager.default.temporaryDirectory.appendingPathComponent("copy-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: copy.appendingPathComponent("sections"), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: copy) }
        let exp = "\\section{Experiments}\nSome text.\nMore text.\n\\begin{figure}[h]\n"
        try exp.write(to: copy.appendingPathComponent("sections/4_exp.tex"), atomically: true, encoding: .utf8)
        let json = #"{"id":1,"seq":1,"severity":"warning","code":"latex/float-specifier-changed","origin":"latex","message":"`h' float specifier changed to `ht'","file":"\#(copy.path)/sections/4_exp.tex","line":4}"#
        let diag = try DL3Diag.decode(Array(json.utf8))
        let texts = ["main.tex": "\\documentclass{article}\n\\input{sections/4_exp}\n"]
        let job = EngineV3ProblemsPipeline.Job(
            tex: .init(diags: [diag], diagnostics: [], texts: texts, documents: texts, roots: EngineV3Session.copyRoots(copy),
                       mode: .bestEffort, engine: "pdfLaTeX"),
            clearTeX: false, tools: [], documents: texts, roots: EngineV3Session.copyRoots(copy), texts: texts,
            documentOrder: ["main.tex"])
        let model = EngineV3ProblemsPipeline().run(job)
        let row = try XCTUnwrap(model.diagnostics.first)
        let source = try XCTUnwrap(row.source, row.message)
        XCTAssertEqual(source.path, "sections/4_exp.tex")
        XCTAssertEqual(model.lines.line(ofByte: source.startByte, in: source.path), 4, "the label's line")
        XCTAssertEqual(model.lines(over: texts).line(ofByte: source.startByte, in: source.path), 4,
                       "also over the compiled texts the panel publishes the rows with")
        let group = try XCTUnwrap(model.groups.first)
        XCTAssertEqual(EditorDiagnostics.occurrenceLocation(0, of: group, in: model.diagnostics, lines: model.lines(over: texts)),
                       "sections/4_exp.tex line 4")
    }
}
