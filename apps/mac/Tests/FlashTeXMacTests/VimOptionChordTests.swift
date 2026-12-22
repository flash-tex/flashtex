import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// #2724: in vim NORMAL mode an ⌥ chord (⌥P) typed its character (`π`)
/// into the file, and ⌥⇧R, Rename Symbol's shortcut then, typed `‰`: a
/// chord without ⌘ is no menu key equivalent.
@MainActor
final class VimOptionChordTests: XCTestCase {
    private func key(_ tv: NSTextView, _ chars: String, ignoring: String, code: UInt16, flags: NSEvent.ModifierFlags) {
        let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                                 windowNumber: tv.window?.windowNumber ?? 0, context: nil, characters: chars,
                                 charactersIgnoringModifiers: ignoring, isARepeat: false, keyCode: code)!
        tv.keyDown(with: e)
    }

    func testNormalModeNeverTypesOptionCharacters() throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.orderOut(nil) }
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView!.addSubview(scroll)
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        window.orderFrontRegardless()
        tv.string = "\\cref{sec:3-1}\n"
        tv.setSelectedRange(NSRange(location: 9, length: 0))
        tv.applyVimPreference(true)
        defer { tv.applyVimPreference(false) }
        XCTAssertEqual(tv.vim.mode, .normal)

        key(tv, "π", ignoring: "p", code: 35, flags: .option)
        key(tv, "‰", ignoring: "R", code: 15, flags: [.option, .shift])
        XCTAssertEqual(tv.string, "\\cref{sec:3-1}\n", "NORMAL mode types nothing")
        XCTAssertEqual(tv.vim.mode, .normal)

        key(tv, "i", ignoring: "i", code: 34, flags: [])
        XCTAssertEqual(tv.vim.mode, .insert)
        key(tv, "π", ignoring: "p", code: 35, flags: .option)
        XCTAssertTrue(tv.string.contains("π"), "INSERT mode still types ⌥ characters")
    }
}
