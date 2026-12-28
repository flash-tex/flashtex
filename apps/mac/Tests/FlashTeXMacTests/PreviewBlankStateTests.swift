import Foundation
import XCTest
import FlashTeXDisplayListV3
@testable import FlashTeXMac

/// A first compile that fails leaves no pages: the preview says what went
/// wrong and its button goes there. With older pages on screen it says nothing.
@MainActor
final class PreviewBlankStateTests: XCTestCase {
    private var env = EnvironmentOverride()

    override func setUp() async throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", FileManager.default.temporaryDirectory.appendingPathComponent("preview-blank-\(getpid())").path)
        env.set("FLASHTEX_HOST", "none") // the test feeds the session
    }

    override func tearDown() async throws { env.restore() }

    func testAFailedFirstCompileNamesItsErrorAndGoesThere() async throws {
        try await check(["Too many }'s."], named: "Too many }'s") // TeX went on after it and made no page
    }

    func testAMissingPackageIsNamed() async throws {
        try await check(["LaTeX Error: File `nosuch.sty' not found.", "Emergency stop."], named: "nosuch")
    }

    func testADocumentWithNoTextSaysSoUntilItHasAPage() async throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        let s = model.engineV3
        defer { s.stop() }
        func reason() -> PreviewBlankState.Reason? {
            PreviewBlankState.reason(phase: .ready, summary: model.compileSummary, madeNoPages: s.madeNoPages)
        }
        s.handle(.started(.object(["id": .int(1), "keep": .bool(true)])))
        XCTAssertNil(reason(), "nothing is known while the first compile runs")
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(0)]), compileID: 1))
        XCTAssertEqual(reason(), .nothingYet)
        s.handle(.started(.object(["id": .int(2), "keep": .bool(true)])))
        XCTAssertEqual(reason(), .nothingYet, "it does not come and go with every key")
        s.handle(.done(.object(["id": .int(2), "status": .string("ok"), "pages": .int(1)]), compileID: 2))
        XCTAssertFalse(s.madeNoPages)
    }

    private func check(_ errors: [String], named: String) async throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nword}\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        let s = model.engineV3
        defer { s.stop() }
        s.handle(.started(.object(["id": .int(1), "keep": .bool(true)])))
        for message in errors {
            s.handle(.diagnostic(.object(["severity": .string("error"), "message": .string(message),
                                          "file": .string("main.tex"), "line": .int(3)])))
        }
        s.handle(.done(.object(["id": .int(1), "status": .string("failed"), "pages": .int(0)]), compileID: 1))
        let deadline = Date().addingTimeInterval(10)
        while model.compileSummary.state != .failed || model.compileSummary.mainError == nil, Date() < deadline {
            model.flushChrome()
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        let summary = model.compileSummary
        guard case .failed(let file, let error, let place)? = PreviewBlankState.reason(phase: .ready, summary: summary) else {
            return XCTFail("a blank preview: \(summary)")
        }
        XCTAssertEqual(file, "main.tex")
        XCTAssertTrue(error?.contains(named) ?? false, error ?? "nil")
        XCTAssertEqual(place, "Line 3")
        model.goToMainError()
        XCTAssertEqual((model.activeText as NSString).substring(to: model.caretUTF16).components(separatedBy: "\n").count, 3)

        var withPages = summary
        withPages.hasPages = true
        XCTAssertNil(PreviewBlankState.reason(phase: .ready, summary: withPages), "the last good pages stay as they are")
        XCTAssertFalse(model.chrome.staleHighlighted && model.engineV3.phase == .ready, "the error is not repeated on the page")
    }
}
