import AppKit
import XCTest
@testable import FlashTeXMac

/// Show TeX Log opens the log in the app, not in Console.
@MainActor
final class TeXLogWindowTests: XCTestCase {
    private var log: URL!

    override func setUp() async throws {
        log = FileManager.default.temporaryDirectory.appendingPathComponent("texlog-\(UUID().uuidString).log")
    }

    override func tearDown() async throws { try? FileManager.default.removeItem(at: log) }

    func testShowsTheLogAndReadsItAgain() async throws {
        try Data("This is pdfTeX\n! Undefined control sequence. \u{E9}\n".utf8).write(to: log)
        let w = TeXLogWindow()
        w.show(log, of: "chapters/main.tex", inFront: false)
        await w.reading?.value
        XCTAssertEqual(w.window?.title, "TeX Log: main.tex")
        XCTAssertTrue(w.text.contains("! Undefined control sequence. \u{E9}"))
        // A new compile's log, once the window is in front again.
        try Data([0x6F, 0x6B, 0xE9]).write(to: log) // "ok" and a Latin-1 byte
        w.windowDidBecomeKey(Notification(name: NSWindow.didBecomeKeyNotification))
        await w.reading?.value
        XCTAssertEqual(w.text, "ok\u{FFFD}")
    }

    func testALongLogShowsItsEndAndAMissingOneSaysSo() throws {
        try Data((String(repeating: "a", count: 100) + "END").utf8).write(to: log)
        let text = TeXLogWindow.contents(of: log, maxBytes: 5)
        XCTAssertTrue(text.hasSuffix("\naaEND"), text)
        XCTAssertTrue(text.hasPrefix("(The start"), text)
        XCTAssertTrue(TeXLogWindow.contents(of: log.appendingPathExtension("none")).contains("Compile"))
    }
}
