import Foundation
import XCTest
import FlashTeXDisplayListV3
@testable import FlashTeXMac

/// The window chrome under the new engine, with no host (`FLASHTEX_HOST=none`):
/// the title bar's Compile tooltip says whose LaTeX the pages are like
/// (app-parity row C21), in words a writer knows; the HUD's "N / M"
/// readout and the pane's accessibility value count the v3 pages (rows C9,
/// C20).
@MainActor
final class EngineV3ChromeTests: XCTestCase {
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-chrome-\(getpid())")
    private var env = EnvironmentOverride()

    override func setUp() {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", Self.cache.path)
        env.set("FLASHTEX_HOST", "none") // the v3 route without a host process
        env.set("FLASHTEX_BUNDLE_LOCK", "/nonexistent/flashtex-bundle.lock")
        env.set("FLASHTEX_BUNDLE_DIGEST", "")
    }

    override func tearDown() {
        env.restore()
        try? FileManager.default.removeItem(at: Self.cache)
    }

    static let document = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n"
    static let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().appendingPathComponent("Sources/FlashTeXMac")

    private func makeModel(v3: Bool) -> ShellModel {
        let model = ShellModel()
        model.replaceProject(entryText: Self.document)
        model.engineV3Enabled = v3
        model.flushChrome()
        return model
    }

    // MARK: C21: the tooltip

    func testTheCompileTooltipSaysWhoseLaTeXItIsLike() {
        let model = makeModel(v3: true)
        defer { model.engineV3Enabled = false }
        XCTAssertEqual(model.chrome.route, .engineV3)
        XCTAssertEqual(TitleBarRow.compileHelp(route: model.chrome.route, routeHelp: model.chrome.routeHelp),
                       "Compile like pdfLaTeX (⌘B)")
    }

    /// There is no old route any more (S6): with the engine's session off
    /// (route `.none`), the Compile tooltip is the bare command.
    func testWithTheEngineOffTheTooltipIsTheBareCommand() {
        let model = makeModel(v3: false)
        XCTAssertEqual(model.chrome.route, .none)
        XCTAssertEqual(model.chrome.routeHelp, "")
        XCTAssertEqual(TitleBarRow.compileHelp(route: model.chrome.route, routeHelp: model.chrome.routeHelp),
                       "Compile (⌘B)")
    }

    /// The views use these helpers (so the strings tested above are the ones shown).
    func testTheViewsUseTheTooltipHelpers() throws {
        let titleBar = try String(contentsOf: Self.sources.appendingPathComponent("TitleBar.swift"), encoding: .utf8)
        XCTAssertTrue(titleBar.contains(".help(TitleBarRow.compileHelp(route: model.chrome.route, routeHelp: model.chrome.routeHelp))"))
        let content = try String(contentsOf: Self.sources.appendingPathComponent("ContentView.swift"), encoding: .utf8)
        XCTAssertTrue(content.contains("if let readout = Self.pageReadout(page: model.previewVisiblePage, of: pageCount)"))
        XCTAssertTrue(content.contains("let pageCount = model.previewPageCount"))
    }

    // MARK: the compile after bibtex or makeindex

    /// After a tool has run TeX compiles again by itself: the status bar and
    /// the preview's spinner say so until the last of those passes is done.
    func testTheStatusBarSaysItIsCompilingUntilTheToolsHaveSettled() {
        let model = makeModel(v3: true)
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        s.start(model: model)
        func tool(_ event: String, _ more: [String: DL3JSON] = [:]) {
            s.handle(.tool(.object(["id": .int(1), "event": .string(event), "tool": .string("makeindex")].merging(more) { $1 })))
            model.flushChrome()
        }
        s.handle(.started(.object(["id": .int(1)])))
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(2)]), compileID: 1))
        tool("run")
        XCTAssertEqual(s.toolsStatus, "Running makeindex\u{2026}")
        tool("done", ["status": .string("ok")])
        XCTAssertEqual(s.toolsStatus, "Compiling again\u{2026}")
        s.handle(.started(.object(["id": .int(1), "cause": .string("tools")])))
        model.flushChrome()
        XCTAssertEqual(s.toolsStatus, "Compiling again\u{2026}")
        XCTAssertTrue(model.chrome.compiling)
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(3), "cause": .string("tools")]), compileID: 1))
        model.flushChrome()
        XCTAssertEqual(s.toolsStatus, "Compiling again\u{2026}", "another round may follow")
        tool("settled")
        XCTAssertNil(s.toolsStatus)
        XCTAssertFalse(model.chrome.compiling)
    }

    // MARK: C9 and C20: the page readout and the pane's value

    func testTheReadoutAndThePaneValueCountTheV3Pages() {
        let model = makeModel(v3: true)
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        s.handle(.pages(.object(["count": .int(4)])))
        XCTAssertEqual(s.pageCount, 4)
        XCTAssertEqual(model.previewPageCount, 4, "the preview counts the v3 pages")
        model.previewVisiblePage = 2
        XCTAssertEqual(PreviewHUD.pageReadout(page: model.previewVisiblePage, of: model.previewPageCount), "2 / 4")
        XCTAssertEqual(PreviewPane.accessibilityValue(page: model.previewVisiblePage, of: model.previewPageCount), "Page 2 of 4")
        XCTAssertEqual(PreviewHUD.pageReadout(page: 9, of: 4), "4 / 4", "clamped to the count")
        XCTAssertNil(PreviewHUD.pageReadout(page: 1, of: 0), "no pages, no readout")

        model.engineV3Enabled = false
        XCTAssertEqual(model.previewPageCount, 0, "the session off: no pages")
        XCTAssertNil(PreviewHUD.pageReadout(page: model.previewVisiblePage, of: model.previewPageCount))
    }
}
