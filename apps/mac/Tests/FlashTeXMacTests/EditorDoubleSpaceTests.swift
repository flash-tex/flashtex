import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// #2706: macOS's "Add period with double-space" (System Settings ▸
/// Keyboard ▸ Text Input, on by default) turned two typed spaces into ". "
/// in TeX source: aligned `&` columns, code in minted, two spaces after a
/// sentence. The editor keeps the spaces that were typed.
@MainActor
final class EditorDoubleSpaceTests: XCTestCase {
    private var window: NSWindow?

    override func tearDown() async throws {
        window?.orderOut(nil)
        window = nil
    }

    private func editor() throws -> CompletingTextView {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        self.window = window
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView!.addSubview(scroll)
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        tv.allowsUndo = true
        window.orderFrontRegardless()
        window.makeFirstResponder(tv)
        return tv
    }

    private func key(_ tv: NSTextView, _ chars: String) {
        let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                 windowNumber: tv.window?.windowNumber ?? 0, context: nil, characters: chars,
                                 charactersIgnoringModifiers: chars, isARepeat: false, keyCode: chars == " " ? 49 : 0)!
        tv.keyDown(with: e)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.001))
    }

    /// The substitution as the text input system sends it while the second
    /// space is typed: ". " replacing the first space.
    func testTheDoubleSpacePeriodIsRefusedWhileASpaceIsTyped() throws {
        let tv = try editor()
        for ch in "abc " { key(tv, String(ch)) }
        XCTAssertEqual(tv.string, "abc ")
        // What NSTextInputContext's double-space substitution does inside the
        // second space's keyDown.
        tv.typingKeyForTesting(" ") { tv.insertText(". ", replacementRange: NSRange(location: 3, length: 1)) }
        XCTAssertEqual(tv.string, "abc  ", "the typed spaces stay spaces")
        key(tv, "x")
        XCTAssertEqual(tv.string, "abc  x")
        // Not while some other key is typed, nor outside a key press: a
        // completion or paste inserting ". " is left alone.
        tv.insertText(". ", replacementRange: NSRange(location: 5, length: 0))
        XCTAssertEqual(tv.string, "abc  . x")
    }

    /// Real key events, whatever the user's setting is on this machine.
    func testTwoTypedSpacesStayTwoSpaces() throws {
        let tv = try editor()
        for ch in "abc  x" { key(tv, String(ch)) }
        XCTAssertEqual(tv.string, "abc  x")
    }
}
