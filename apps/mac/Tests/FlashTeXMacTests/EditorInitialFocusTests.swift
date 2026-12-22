import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// #2713: a window opened on a file (a Finder double-click) left the keys
/// with the window, so typing did nothing until a click in the text. The
/// whole window, as `FlashTeXMacApp` builds it; never key.
@MainActor
final class EditorInitialFocusTests: XCTestCase {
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

    func testAWindowOpenedOnAFileFocusesTheEditor() async throws {
        let model = ShellModel()
        let text = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n"
        model.replaceProject(entryText: text, named: "fresh.tex")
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
        try await waitUntil("the editor has the keys") { window.firstResponder === tv }
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertTrue(window.firstResponder === tv, "still the editor once the window settles (\(String(describing: window.firstResponder)))")
    }

    /// A field focused first keeps the focus.
    func testAFocusedFieldKeepsTheFocus() async throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        self.window = window
        let field = NSTextField(frame: NSRect(x: 0, y: 360, width: 200, height: 24))
        window.contentView!.addSubview(field)
        window.orderFrontRegardless()
        window.makeFirstResponder(field)
        let scroll = CompletingTextView.scrollable()
        scroll.frame = NSRect(x: 0, y: 0, width: 600, height: 340)
        window.contentView!.addSubview(scroll)
        try await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertFalse(window.firstResponder === scroll.documentView, "the editor never takes the focus from a field")
    }
}
