import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// #2710: Go to Line's "Line 19, column 1." stayed in the status bar while
/// the caret moved on (40 minutes, caret on line 145): it read as a live
/// caret readout. A one-off navigation note ends at the user's next caret
/// move or keystroke; the navigation's own selection keeps it.
@MainActor
final class NavigationNoteTests: XCTestCase {
    private var window: NSWindow?

    override func tearDown() async throws {
        window?.orderOut(nil)
        window = nil
    }

    private func waitUntil(_ what: String, timeout: TimeInterval = 10, _ cond: @escaping @MainActor () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if cond() { return }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTFail("timed out waiting for \(what)")
    }

    func testGoToLinesNoteEndsAtTheNextUserCaretMove() async throws {
        let model = ShellModel()
        let text = "\\documentclass{article}\n\\begin{document}\n" + (1...40).map { "Line \($0) of text.\n" }.joined() + "\\end{document}\n"
        model.replaceProject(entryText: text, named: "notes.tex")
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 1200, height: 640), styleMask: [.titled],
                                                backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: ContentView().environment(model).environmentObject(NearbyState()))
        window.orderFrontRegardless()
        self.window = window
        var found: NSTextView?
        try await waitUntil("the editor holds the file") {
            found = TypingBenchDriver.findTextView(in: [window.contentView!]); return found?.string == text
        }
        let tv = try XCTUnwrap(found)
        XCTAssertTrue(model.applyGoToLine("19"))
        try await waitUntil("the editor selects line 19") { model.caretUTF16 == (text as NSString).range(of: "Line 17 of").location }
        try await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertEqual(model.navigationNote, "Line 19, column 1.", "the navigation's own selection keeps its note")
        tv.setSelectedRange(NSRange(location: (text as NSString).range(of: "Line 30 of").location, length: 0)) // a click, an arrow key
        XCTAssertNil(model.navigationNote, "the user's caret move ends it")
        XCTAssertTrue(model.applyGoToLine("5"))
        try await waitUntil("the editor selects line 5") { model.caretUTF16 == (text as NSString).range(of: "Line 3 of").location }
        try await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertEqual(model.navigationNote, "Line 5, column 1.")
        tv.insertText("x", replacementRange: tv.selectedRange()) // typing
        XCTAssertNil(model.navigationNote, "a keystroke ends it")
    }
}
