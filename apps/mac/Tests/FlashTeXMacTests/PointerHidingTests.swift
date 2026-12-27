import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// AppKit's text view asks the window server to hide the pointer at every key
/// and waits for the answer. The editor asks once the key's edit is made.
@MainActor
final class PointerHidingTests: XCTestCase {
    func testThePointerIsHiddenOnceForEachKeyAndAfterItsEdit() throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView!.addSubview(scroll)
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        tv.allowsUndo = true
        window.orderFrontRegardless()
        window.makeFirstResponder(tv)
        var shown: [String] = []
        PointerHiding.onHide = { hide in XCTAssertTrue(hide); shown.append(tv.string) }
        defer { PointerHiding.onHide = nil; window.orderOut(nil) }
        for ch in "abc" {
            tv.keyDown(with: NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                              windowNumber: window.windowNumber, context: nil, characters: String(ch),
                                              charactersIgnoringModifiers: String(ch), isARepeat: false, keyCode: 0)!)
        }
        XCTAssertEqual(shown, ["a", "ab", "abc"], "the text each hide found")
        // Outside a key it is AppKit's call, at once.
        NSCursor.setHiddenUntilMouseMoves(true)
        XCTAssertEqual(shown.count, 4)
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, "", "the keys are still one undo step")
    }
}
