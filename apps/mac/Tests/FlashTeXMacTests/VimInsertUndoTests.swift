import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// #2690: `u` undid an insert session in fragments, split wherever AppKit's
/// typing coalescing ended (an auto-closed `$…$`/`{…}` puts the caret back
/// between the pair), and left half a formula with an unbalanced `$`.
@MainActor
final class VimInsertUndoTests: XCTestCase {
    private var window: NSWindow?

    override func tearDown() async throws {
        window?.orderOut(nil)
        window = nil
    }

    private func key(_ tv: NSTextView, _ chars: String, code: UInt16 = 0, flags: NSEvent.ModifierFlags = []) {
        let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                                 windowNumber: tv.window?.windowNumber ?? 0, context: nil, characters: chars,
                                 charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
        tv.keyDown(with: e)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.001)) // each key its own event: the per-event undo group closes
    }

    private func type(_ tv: NSTextView, _ s: String) { for ch in s { key(tv, String(ch)) } }
    private func escape(_ tv: NSTextView) { key(tv, "\u{1B}", code: 53) }

    /// A bare editor: the session is split by hand where auto-close splits it.
    func testOneUOndoesAWholeInsertSessionSplitByCoalescingBreaks() throws {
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
        tv.vimEnabledOverride = true
        defer { tv.vimEnabledOverride = false }
        tv.string = "first line\n"
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        tv.undoManager?.removeAllActions()

        key(tv, "A")
        type(tv, " then $2")
        tv.breakUndoCoalescing()
        type(tv, "\\sum")
        tv.breakUndoCoalescing()
        type(tv, " x$ zero.")
        escape(tv)
        XCTAssertEqual(tv.string, "first line then $2\\sum x$ zero.\n")
        key(tv, "u")
        XCTAssertEqual(tv.string, "first line\n", "one u removes the whole session")
        key(tv, "r", flags: .control)
        XCTAssertEqual(tv.string, "first line then $2\\sum x$ zero.\n", "one ⌃R brings it all back")
        // Normal-mode changes after the session are their own steps again.
        key(tv, "x")
        key(tv, "u")
        XCTAssertEqual(tv.string, "first line then $2\\sum x$ zero.\n")
    }

    /// #2740: `o`, `O`, `C`, `cw`, `cc`, `s` edit before insert mode; that
    /// edit and the typing after it are one `u`, as in Vim (the edit was its
    /// own step: `o`, typing, Esc, `u` left the opened line).
    func testOneUOndoesAChangeCommandAndItsTyping() throws {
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
        tv.vimEnabledOverride = true
        defer { tv.vimEnabledOverride = false }
        let start = "    return n if n < 2 else fib(n - 1)\n"
        for (keys, typed) in [("o", "y = 2"), ("O", "y = 2"), ("C", "pass"), ("cw", "yield"), ("cc", "pass"), ("s", "R")] {
            tv.string = start
            tv.setSelectedRange(NSRange(location: 4, length: 0))
            tv.undoManager?.removeAllActions()
            type(tv, keys)
            type(tv, typed)
            escape(tv)
            XCTAssertNotEqual(tv.string, start, keys)
            key(tv, "u")
            XCTAssertEqual(tv.string, start, "\(keys): one u undoes the command and its typing")
        }
    }

    /// Review of #2702: Edit ▸ Undo (⌘Z) inside an insert session reached
    /// NSUndoManager with the session's group open and per-event grouping
    /// off, and `undo()` raised "too many nested undo groups".
    func testEditUndoInsideAnInsertSessionUndoesItAndTypingGoesOn() throws {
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
        tv.vimEnabledOverride = true
        defer { tv.vimEnabledOverride = false }
        tv.string = "first line\n"
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        tv.undoManager?.removeAllActions()

        key(tv, "A")
        type(tv, " then")
        XCTAssertEqual(tv.string, "first line then\n")
        XCTAssertTrue(tv.tryToPerform(Selector(("undo:")), with: nil), "Edit ▸ Undo is answered")
        XCTAssertEqual(tv.string, "first line\n", "Edit ▸ Undo undoes the session so far")
        type(tv, " again") // still in insert mode: a new group
        escape(tv)
        XCTAssertEqual(tv.string, "first line again\n")
        key(tv, "u")
        XCTAssertEqual(tv.string, "first line\n", "the typing after the undo is one step")
    }

    private struct Host: View {
        final class Box { var text = "" }
        let box: Box
        var body: some View {
            SourceEditorView(text: Binding(get: { box.text }, set: { box.text = $0 }), autoClosePairs: ["$", "{", "("])
        }
    }

    /// The owner's repro shape, with the editor's real auto-close.
    func testOneUOndoesAFormulaTypedWithAutoClosedPairs() async throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 700, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        self.window = window
        let box = Host.Box()
        box.text = "Hint:\n"
        window.contentView = NSHostingView(rootView: Host(box: box))
        window.orderFrontRegardless()
        var found: NSTextView?
        let deadline = Date().addingTimeInterval(10)
        while Date() < deadline, found == nil {
            found = TypingBenchDriver.findTextView(in: [window.contentView!])
            if found == nil { try await Task.sleep(nanoseconds: 10_000_000) }
        }
        let tv = try XCTUnwrap(found as? CompletingTextView)
        window.makeFirstResponder(tv)
        tv.vimEnabledOverride = true
        defer { tv.vimEnabledOverride = false }
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        tv.undoManager?.removeAllActions()

        key(tv, "A")
        type(tv, " compare $2 s_{j<k} |a_{j-1}|$ with zero.") // `$`, `{` auto-close; the closers are typed over
        escape(tv)
        let typed = tv.string
        XCTAssertTrue(typed.hasPrefix("Hint: compare $2 s_{j<k} |a_{j-1}|$ with zero."), typed)
        key(tv, "u")
        XCTAssertEqual(tv.string, "Hint:\n", "one u removes the whole session, formula and all")
    }
}
