import AppKit
import XCTest
import HostedWindows
@testable import FlashTeXMac

/// #2812: closing a File › New Window document (⌘W on its last tab, the red
/// button) threw its typed text away with no question. Both send
/// `performClose:`, which asks the window's delegate; SwiftUI owns that
/// delegate, so `WindowCloseGuard` answers in front of it and passes every
/// other message on. An untitled buffer with unsaved text asks Save / Don't
/// Save / Cancel, as quitting does.
@MainActor
final class WindowClosePromptTests: XCTestCase {
    private var dir: URL!

    override func setUp() {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("close-prompt-\(UUID().uuidString)")
    }

    override func tearDown() { try? FileManager.default.removeItem(at: dir) }

    /// SwiftUI's delegate, as far as the guard can tell.
    final class Recorder: NSObject, NSWindowDelegate {
        var asked = 0, resized = 0, closing = 0
        func windowShouldClose(_ sender: NSWindow) -> Bool { asked += 1; return true }
        func windowDidResize(_ notification: Notification) { resized += 1 }
        func windowWillClose(_ notification: Notification) { closing += 1 }
    }

    func testTheGuardAnswersFirstAndPassesEverythingElseOn() {
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled, .closable, .resizable])
        window.isReleasedWhenClosed = false
        let original = Recorder()
        window.delegate = original
        var allow = false
        var questions = 0
        let guardian = WindowCloseGuard.install(on: window) { _ in questions += 1; return allow }
        XCTAssertTrue(window.delegate === guardian)
        XCTAssertTrue(WindowCloseGuard.install(on: window) { _ in true } === guardian, "installed once")

        window.performClose(nil) // ⌘W, the close button
        XCTAssertEqual(questions, 1)
        XCTAssertEqual(original.asked, 0, "Cancel: SwiftUI is not asked")
        XCTAssertEqual(original.closing, 0, "Cancel: the window stays")

        window.setContentSize(NSSize(width: 500, height: 320))
        XCTAssertEqual(original.resized, 1, "other delegate messages reach SwiftUI's delegate")

        allow = true
        window.performClose(nil)
        XCTAssertEqual(questions, 2)
        XCTAssertEqual(original.asked, 1, "then SwiftUI's own answer")
        XCTAssertEqual(original.closing, 1, "the window closed")
    }

    private func windows() -> ProjectWindows {
        let windows = ProjectWindows()
        windows.makeModel = { [dir] _ in
            let m = ShellModel(startup: .untitledDocument, launchHooks: false)
            m.untitledDrafts.directory = dir!
            return m
        }
        return windows
    }

    func testAnUntitledBufferWithTextAsksBeforeItsWindowCloses() throws {
        let windows = windows()
        let id = windows.newWindow()
        let model = try XCTUnwrap(windows.entries.first { $0.id == id }?.model)
        var asked = 0
        // The real question asks only when there is unsaved text (AppDelegate.quitNeedsAsking).
        XCTAssertTrue(windows.shouldClose(id) { m in asked += 1; return AppDelegate.quitNeedsAsking(m) ? .cancel : .goOn },
                      "an untouched untitled document closes without a question")

        model.updateActiveText(UntitledDocument.text + "Typed, never saved.\n")
        model.flushPendingAutosave()
        XCTAssertFalse(windows.shouldClose(id) { _ in .cancel }, "Cancel keeps the window")
        XCTAssertEqual(model.activeText, UntitledDocument.text + "Typed, never saved.\n")
        XCTAssertNotNil(model.untitledDrafts.read(model.untitledDraftID), "and its draft")

        XCTAssertTrue(windows.shouldClose(id) { _ in .discard }, "Don't Save closes it")
        XCTAssertNil(model.untitledDrafts.read(model.untitledDraftID), "its text discarded on purpose")
        XCTAssertEqual(asked, 1)
    }

    func testANamedDocumentClosesWithoutAQuestion() throws {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent("main.tex")
        try "\\documentclass{article}\n\\begin{document}\nHi.\n\\end{document}\n".write(to: url, atomically: true, encoding: .utf8)
        let windows = windows()
        let id = windows.newWindow()
        let model = try XCTUnwrap(windows.entries.first { $0.id == id }?.model)
        XCTAssertEqual(model.openTex(at: url, dirty: .discard), .opened)
        model.updateActiveText("\\documentclass{article}\n\\begin{document}\nEdited.\n\\end{document}\n")
        XCTAssertTrue(windows.shouldClose(id) { _ in XCTFail("asked about a named file"); return .cancel })
    }
}
