import XCTest
@testable import FlashTeXMac

/// Problems against pdfLaTeX's own log, with a real engine host (the
/// documents and their counts: ProblemHelpTests).
@MainActor
final class EngineV3ProblemCountTests: XCTestCase {
    /// With the engine: as many rows carry the mark as pdfLaTeX reports
    /// errors for the same document, an undefined reference or citation has
    /// none, and the status bar, the pane and the shared summary agree.
    func testEveryErrorPdfLaTeXReportsIsListed() async throws {
        try EngineV3TestHost.require()
        for (text, errors) in [(ProblemHelpTests.mistakes, ProblemHelpTests.mistakesErrors), (ProblemHelpTests.thrice, ProblemHelpTests.thriceErrors)] {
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
            XCTAssertEqual(rows.filter { $0.message.hasSuffix(ProblemHelpTests.mark) }.count, errors, rows.map(\.message).description)
            XCTAssertEqual([summary.errors, model.chrome.problems.errors, s.errorCount], [0, 0, 0], "TeX stopped at none")
            XCTAssertEqual([summary.warnings, model.chrome.problems.warnings, s.warningCount], Array(repeating: rows.count, count: 3))
            XCTAssertEqual(summary.state, .succeeded, "TeX went on past every one of them")
            XCTAssertTrue(summary.hasPages)
            for code in ["latex/undefined-reference", "latex/undefined-citation"] where text == ProblemHelpTests.mistakes {
                let row = rows.first { $0.code == code }
                XCTAssertEqual(row?.severity, .warning, code)
                XCTAssertEqual(row?.message.hasSuffix(ProblemHelpTests.mark), false, code)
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
}
