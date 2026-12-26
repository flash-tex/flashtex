import AppKit
import XCTest
import FlashTeXDisplayListV3
import FlashTeXProtocol
@testable import FlashTeXMac

/// What Problems says about a compile, and what a row offers: every error
/// pdfLaTeX reports is listed, the words are for a person, and each row leads
/// to its place.
@MainActor
final class ProblemHelpTests: XCTestCase {
    let root = URL(fileURLWithPath: "/tmp/copy/src")

    // MARK: every error pdfLaTeX reports

    /// Every kind of error TeX goes on after, in one document.
    static let mistakes = """
    \\documentclass{article}
    \\usepackage{graphicx}
    \\newcommand{\\wrapped}{\\insidemacro}
    \\begin{document}
    One \\undefinedone{x} and again \\undefinedone, then \\undefinedtwo.
    A bad $x^2^3$ formula, a stray } brace, and a_b outside math.

    See \\ref{sec:none} and \\cite{nobody}, then \\wrapped.

    \\includegraphics[width=2cm]{figures/not-there.png}
    \\begin{nosuchenv}text\\end{nosuchenv}
    \\end{document}

    """
    /// "!" lines in the log of `pdflatex -interaction=nonstopmode` (TeX Live 2026, second run).
    static let mistakesErrors = 11

    /// One use of a macro with the same mistake three times.
    static let thrice = "\\documentclass{article}\n\\newcommand{\\pair}{\\nosuch x \\nosuch\\ and \\nosuch}\n\\begin{document}\n\\pair\n\\end{document}\n"
    static let thriceErrors = 3 // as above

    private func diag(_ severity: String, _ code: String, _ message: String, line: Int, _ from: Int, _ to: Int, macro: String? = nil) throws -> DL3Diag {
        var trace: [[String: Any]] = [["kind": "file", "file": "/tmp/copy/src/main.tex", "line": line, "col": to, "text": [macro == nil ? "" : "x", ""]]]
        if let macro { trace.insert(["kind": "macro", "name": "\\m", "text": ["->" + macro + " ", ""]], at: 0) }
        let o: [String: Any] = ["id": 1, "seq": 0, "exact": true, "severity": severity, "code": code, "message": message,
                                "file": "/tmp/copy/src/main.tex", "line": line, "col": to, "range": [from, to], "trace": trace]
        return try DL3Diag.decode(Array(JSONSerialization.data(withJSONObject: o)))
    }

    private func rows(_ diags: [DL3Diag], _ text: String) -> [RuntimeV1.Diagnostic] {
        let model = ShellModel()
        model.replaceProject(entryText: text, named: "main.tex")
        return EngineV3Session.problems(diags: diags, model: model, projectRoot: root, texts: ["main.tex": text], mode: .bestEffort)
    }

    /// The mark on an error TeX goes on after (EngineV3ErrorPolicy): a warning in best effort.
    static let mark = " (pdfLaTeX would report an error here)"

    /// The same mistake three times in one place is listed and counted three
    /// times; it was one. In strict mode the three are errors.
    func testRepeatedErrorsAtOnePlaceAreAllCounted() throws {
        let undefined = try diag("error", "tex/undefined-control-sequence", "Undefined control sequence.", line: 4, 0, 5, macro: "\\nosuch")
        let diags = [undefined, undefined, undefined]
        let listed = rows(diags, Self.thrice)
        XCTAssertEqual(listed.map(\.severity), [.warning, .warning, .warning])
        XCTAssertEqual(Set(listed.map(\.message)), ["Undefined command \\nosuch" + Self.mark])
        XCTAssertEqual(EngineV3Session.counts(diags: diags, diagnostics: [], mode: .bestEffort).warnings, Self.thriceErrors)
        XCTAssertEqual(EngineV3Session.counts(diags: diags, diagnostics: [], mode: .strict).errors, Self.thriceErrors)
        let model = ProblemsModel(diagnostics: listed, texts: ["main.tex": Self.thrice], documentOrder: ["main.tex"])
        XCTAssertEqual(model.groups.map(\.count), [3], "one row, three places")
        XCTAssertEqual(model.counts.warnings, 3)
    }

    /// With the engine: as many rows carry the mark as pdfLaTeX reports
    /// errors for the same document, an undefined reference or citation has
    /// none, and the status bar, the pane and the shared summary agree.
    func testEveryErrorPdfLaTeXReportsIsListed() async throws {
        try EngineV3TestHost.require()
        for (text, errors) in [(Self.mistakes, Self.mistakesErrors), (Self.thrice, Self.thriceErrors)] {
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("problem-counts-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: dir) }
            let file = dir.appendingPathComponent("main.tex")
            try text.write(to: file, atomically: true, encoding: .utf8)
            let model = ShellModel()
            XCTAssertEqual(model.openTex(at: file, dirty: .discard), .opened)
            model.engineV3Enabled = true
            model.engineV3.start(model: model)
            defer { model.engineV3.stop() }
            let s = model.engineV3
            try await EngineV3TestHost.awaitReady(s)
            try await waitUntil("the compile") { s.doneCount > 0 && !s.compiling && model.resultStatus != nil && s.countsSettled }
            model.showLatestProblems()
            model.flushChrome()
            let summary = model.compileSummary
            let rows = model.problems.diagnostics
            XCTAssertEqual(rows.filter { $0.message.hasSuffix(Self.mark) }.count, errors, rows.map(\.message).description)
            XCTAssertEqual([summary.errors, model.chrome.problems.errors, s.errorCount], [0, 0, 0], "TeX stopped at none")
            XCTAssertEqual([summary.warnings, model.chrome.problems.warnings, s.warningCount], Array(repeating: rows.count, count: 3))
            XCTAssertEqual(summary.state, .succeeded, "TeX went on past every one of them")
            XCTAssertTrue(summary.hasPages)
            for code in ["latex/undefined-reference", "latex/undefined-citation"] where text == Self.mistakes {
                let row = rows.first { $0.code == code }
                XCTAssertEqual(row?.severity, .warning, code)
                XCTAssertEqual(row?.message.hasSuffix(Self.mark), false, code)
            }
        }
    }

    private func waitUntil(_ what: String, timeout: Double = 90, _ done: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while !done() {
            guard Date() < deadline else { return XCTFail("timed out waiting for \(what)") }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    // MARK: the words

    func testAnUndefinedCommandIsNamedAndTeXsTerminalAdviceIsGone() throws {
        let a = try diag("error", "tex/undefined-control-sequence", "Undefined control sequence.", line: 5, 4, 17, macro: "\\foo")
        let b = try diag("error", "tex/undefined-control-sequence", "Undefined control sequence.", line: 5, 31, 44, macro: "\\bar")
        XCTAssertEqual(rows([a, b], Self.mistakes).map(\.message), ["Undefined command \\foo" + Self.mark, "Undefined command \\bar" + Self.mark], "two commands, two rows")

        let help = ["The control sequence at the end of the top line", "of your error message was never \\def'ed. If you have",
                    "misspelled it (e.g., `\\hobx'), type `I' and the correct", "spelling (e.g., `I\\hbox'). Otherwise just continue,",
                    "and I'll forget about whatever was undefined."]
        XCTAssertNil(EngineV3Explain.plainHelp(help, code: "tex/undefined-control-sequence", message: ""), "the explanation says it")
        XCTAssertEqual(EngineV3Explain.plainHelp(["Dimensions can be in units of em or cm.", "Try typing  <return>  to proceed."], code: "x/y", message: ""),
                       "Dimensions can be in units of em or cm.")
        XCTAssertNil(EngineV3Explain.plainHelp(["Try typing  <return>  to proceed.", "If that doesn't work, type  X <return>  to quit."], code: "x/y", message: ""))
        XCTAssertFalse(EngineV3Explain.explanation(code: "tex/emergency-stop", message: "")!.contains("last good compile"),
                       "a first compile that fails has no earlier pages")
    }

    func testTheSummarySaysWhatHappened() {
        let m = ShellModel()
        m.replaceProject(entryText: "\\foo\n")
        m.flushChrome()
        XCTAssertEqual(m.compileSummary.state, .notCompiled, "no result yet: never \"No problems\"")
        m.setEngineV3CompiledDocuments(["main.tex": "\\foo\n"])
        m.engineV3Diagnostics = [
            .init(severity: .warning, message: "Undefined command \\foo" + Self.mark, source: .init(path: "main.tex", startByte: 0, endByte: 4), recovery: nil),
            .init(severity: .error, message: "File `x.sty' not found", source: .init(path: "main.tex", startByte: 0, endByte: 4), recovery: nil),
        ]
        m.engineV3ResultStatus = .failed
        let failed = m.compileSummary
        XCTAssertEqual(failed.state, .failed)
        XCTAssertEqual([failed.errors, failed.warnings], [1, 1])
        XCTAssertEqual(failed.line, "Couldn’t typeset main.tex.", "no pages are on screen, so none are mentioned")
        XCTAssertEqual(failed.mainError, .init(message: "File `x.sty' not found", path: "main.tex", line: 1), "the one that stopped it")
        var kept = failed
        kept.hasPages = true
        XCTAssertEqual(kept.line, "Couldn’t typeset main.tex. The preview shows the last good pages.")
        m.goToMainError()
        XCTAssertEqual(m.selection?.nsRange.location, 0)
        m.engineV3Diagnostics = []
        m.engineV3ResultStatus = .ok
        XCTAssertEqual(m.compileSummary.state, .succeeded)
        XCTAssertNil(m.compileSummary.line)
    }

    func testAFilterThatHidesEveryRowSaysHowMany() {
        let warning = RuntimeV1.Diagnostic(severity: .warning, message: "w", source: nil, recovery: nil)
        let model = ProblemsModel(diagnostics: Array(repeating: warning, count: 7), texts: [:], documentOrder: [])
        XCTAssertEqual(model.emptyFilterText(.error)?.title, "No errors")
        XCTAssertEqual(model.emptyFilterText(.error)?.detail, "7 warnings are hidden by the filter.")
        XCTAssertNil(model.emptyFilterText(.warning))
        XCTAssertNil(model.emptyFilterText(nil))
        XCTAssertNil(ProblemsModel.empty.emptyFilterText(.error), "nothing is hidden")
    }

    // MARK: a missing image

    private func missingImage() throws -> [RuntimeV1.Diagnostic] {
        let warning = try diag("warning", "latex/file-not-found", "LaTeX Warning: File `figures/not-there.png' not found on input line 10.", line: 10, 0, 50)
        let error = try diag("error", "package/pdftex.def/file-not-found-using-draft-setting",
                             "Package pdftex.def Error: File `figures/not-there.png' not found: using draft setting.", line: 10, 0, 50)
        return rows([warning, error], Self.mistakes)
    }

    func testAMissingImageIsOneRowOnItsName() throws {
        let r = try missingImage()
        XCTAssertEqual(r.map(\.message), ["Image figures/not-there.png not found" + Self.mark], "graphicx says it twice")
        let s = try XCTUnwrap(r[0].source)
        XCTAssertEqual(Self.mistakes.utf8Slice(s.startByte, s.endByte), "figures/not-there.png")
    }

    /// The chosen image is copied into the project and takes the name's place, moved text or not.
    func testChoosingAnImageReplacesTheName() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("choose-image-\(UUID().uuidString)")
        let outside = FileManager.default.temporaryDirectory.appendingPathComponent("outside-\(UUID().uuidString)")
        defer { for d in [dir, outside] { try? FileManager.default.removeItem(at: d) } }
        for d in [dir, outside] { try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true) }
        let file = dir.appendingPathComponent("main.tex")
        try Self.mistakes.write(to: file, atomically: true, encoding: .utf8)
        let picture = outside.appendingPathComponent("plot.png")
        let bitmap = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 4, pixelsHigh: 4, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                                                    isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: picture)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: file, dirty: .discard), .opened)
        m.setEngineV3CompiledDocuments(["main.tex": Self.mistakes])
        m.engineV3Diagnostics = try missingImage()
        let result = m.engineV3Problems
        m.updateActiveText("% a new first line\n" + Self.mistakes)
        let done = expectation(description: "the image was used")
        m.useImage(picture, at: 0, of: result.groups[0], panel: m.problemsPanel, in: result) { XCTAssertTrue($0); done.fulfill() }
        await fulfillment(of: [done], timeout: 20)
        let edit = try XCTUnwrap(m.pendingEdit, m.navigationNote ?? "")
        XCTAssertEqual((m.activeText as NSString).substring(with: edit.nsRange), "figures/not-there.png")
        XCTAssertTrue(edit.text.hasSuffix("plot.png"), edit.text)
        XCTAssertTrue(FileManager.default.fileExists(atPath: dir.appendingPathComponent(edit.text).path), edit.text)
    }

    // MARK: bibliography tools

    func testABibliographyMessageGoesToItsCommand() {
        let text = "\\begin{document}\nSee \\cite{good, lost} and \\citep[p.~2]{two words}.\n\\bibliography{refs,gone}\n\\end{document}\n"
        func placed(_ message: String) -> (String, String?) {
            let r = EngineV3Explain.placingToolRow(.init(severity: .warning, message: message, source: nil, recovery: nil), texts: ["main.tex": text])
            return (r.message, r.source.flatMap { text.utf8Slice($0.startByte, $0.endByte) })
        }
        XCTAssertEqual(placed("bibtex: I didn't find a database entry for \"lost\"").1, "lost")
        let space = placed("main.aux:5: bibtex: White space in argument")
        XCTAssertEqual(space.0, "bibtex: White space in argument", "the author never sees main.aux")
        XCTAssertEqual(space.1, "two words")
        XCTAssertEqual(placed("main.aux:7: bibtex: I couldn't open database file gone.bib").1, "\\bibliography{refs,gone}")
        XCTAssertNil(placed("bibtex: something else").1)
    }

    // MARK: getting to a problem

    private func listed() -> ShellModel {
        let text = "\\a one\n\\b two\n\\a three\n"
        let m = ShellModel()
        m.replaceProject(entryText: text)
        m.setEngineV3CompiledDocuments(["main.tex": text])
        m.engineV3Diagnostics = [("\\a", 0), ("\\b", 7), ("\\a", 14)].map { name, at in
            .init(severity: .error, message: "Undefined command \(name)", source: .init(path: "main.tex", startByte: at, endByte: at + 2), recovery: nil, code: "x")
        } + [.init(severity: .warning, message: "nowhere", source: nil, recovery: nil)]
        m.showLatestProblems()
        return m
    }

    /// Next and previous go through every place of every row and round
    /// again, moving the list's selection; a row without a place is passed over.
    func testNextProblemGoesThroughTheWholeList() {
        let m = listed()
        var seen: [Int] = [], notes: [String] = []
        for _ in 0 ..< 4 {
            m.stepProblem(forward: true, panel: m.problemsPanel)
            seen.append(m.selection?.nsRange.location ?? -1)
            notes.append(String(m.navigationNote?.prefix(12) ?? ""))
        }
        XCTAssertEqual(Set(seen.prefix(3)), [0, 7, 14])
        XCTAssertEqual(seen[3], seen[0], "round again")
        XCTAssertEqual(notes, ["Problem 1 of", "Problem 2 of", "Problem 3 of", "Problem 1 of"])
        XCTAssertNotNil(m.problems.group(id: m.problemsPanel.selection ?? ""))
        m.stepProblem(forward: false, panel: m.problemsPanel)
        XCTAssertEqual(m.selection?.nsRange.location, seen[2])
    }

    /// A click on a row selects it and goes to its place.
    func testAClickGoesToTheProblem() throws {
        let m = listed()
        let b = try XCTUnwrap(m.problems.groups.first { $0.message.hasSuffix("\\b") })
        DiagnosticRow(group: b, occurrences: b.occurrences.map { m.problems.diagnostics[$0] }, problems: m.problems, status: .ok, panel: m.problemsPanel)
            .open(in: m)
        XCTAssertEqual(m.selection?.nsRange.location, 7)
        XCTAssertEqual(m.problemsPanel.selection, b.id)
    }
}
