import XCTest
@testable import FlashTeXMac

/// #2717: a closed window's model kept watching its unopened includes, so
/// an outside edit of one started a new host (~200 MB) and compiled the
/// whole document for a window that was gone, once per closed window.
@MainActor
final class ClosedWindowSessionTests: XCTestCase {
    func testAClosedWindowWatchesNothingAndStartsNoHost() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("closed-window-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try "\\documentclass{book}\n\\begin{document}\n\\include{ch1}\n\\include{ch2}\n\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        for ch in ["ch1", "ch2"] { try "\\chapter{\(ch)}\nText.\n".write(to: root.appendingPathComponent("\(ch).tex"), atomically: true, encoding: .utf8) }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        _ = m.project.implicitClosureDocuments() // what a compile request does: watches ch1, ch2
        XCTAssertEqual(m.project.implicitWatcherCount, 2)

        m.windowClosed() // ProjectWindows.closed
        XCTAssertEqual(m.project.implicitWatcherCount, 0, "a closed window watches no include")
        XCTAssertTrue(m.engineV3.ended)
        m.engineV3.start(model: m) // what an outside edit's recompile reached
        XCTAssertEqual(m.engineV3.phase, .idle, "no host starts for a closed window")
        m.implicitFilesChanged()
        XCTAssertEqual(m.engineV3.phase, .idle)
    }
}
