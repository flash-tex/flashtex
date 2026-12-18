import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// #2681: undoing Replace All selected from the first match to the last
/// (lines 31-1241 of a deck), so the next key (vim `x`) deleted 1,210 lines.
/// The replacement goes through the multi-range change NSTextFinder's
/// Replace All makes on an NSTextView client.
@MainActor
final class EditorUndoReplaceAllTests: XCTestCase {
    private func host(_ text: String) throws -> (NSWindow, CompletingTextView) {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView!.addSubview(scroll)
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        window.orderFrontRegardless()
        window.makeFirstResponder(tv)
        tv.allowsUndo = true
        tv.string = text
        return (window, tv)
    }

    /// Replace All as NSTextFinder does it: one multi-range change, one undo step.
    private func replaceAll(_ tv: NSTextView, _ find: String, with replacement: String) -> Int {
        let ns = tv.string as NSString
        var ranges: [NSRange] = []
        var from = 0
        while true {
            let r = ns.range(of: find, range: NSRange(location: from, length: ns.length - from))
            if r.location == NSNotFound { break }
            ranges.append(r)
            from = NSMaxRange(r)
        }
        guard tv.shouldChangeText(inRanges: ranges.map { NSValue(range: $0) }, replacementStrings: ranges.map { _ in replacement }) else { return 0 }
        tv.textStorage?.beginEditing()
        for r in ranges.reversed() { tv.textStorage?.replaceCharacters(in: r, with: replacement) }
        tv.textStorage?.endEditing()
        tv.didChangeText()
        return ranges.count
    }

    func testUndoingReplaceAllLeavesACaretWhereTheUserWas() throws {
        let lines = (1...60).map { $0 % 3 == 0 ? "\\item Point one about graph \($0)" : "Line \($0) of prose." }
        let original = lines.joined(separator: "\n") + "\n"
        let (window, tv) = try host(original)
        defer { window.orderOut(nil) }
        tv.undoManager?.removeAllActions()
        XCTAssertEqual(replaceAll(tv, "Point one", with: "Point uno"), 20)
        XCTAssertFalse(tv.string.contains("Point one"))
        // The user clicks on a line between matches, then undoes.
        let caret = (tv.string as NSString).range(of: "Line 40 of").location
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, original, "every match is back")
        XCTAssertEqual(tv.selectedRange().length, 0, "no selection spanning the first to the last match")
        // "one" and "uno" have the same length: the caret is where it was.
        XCTAssertEqual(tv.selectedRange().location, caret)
        tv.undoManager?.redo()
        XCTAssertFalse(tv.string.contains("Point one"))
        XCTAssertEqual(tv.selectedRange(), NSRange(location: caret, length: 0), "a redo keeps the caret too")
    }

    func testTheCaretMovesWithEditsBeforeIt() throws {
        let original = "aa x bb x cc x dd\n"
        let (window, tv) = try host(original)
        defer { window.orderOut(nil) }
        tv.undoManager?.removeAllActions()
        XCTAssertEqual(replaceAll(tv, "x", with: "yyy"), 3)
        let caret = (tv.string as NSString).range(of: "cc").location // after two matches
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, original)
        XCTAssertEqual(tv.selectedRange(), NSRange(location: (original as NSString).range(of: "cc").location, length: 0),
                       "two replacements before the caret shrank by 2 each")
    }

    /// #2771: undoing Sort Lines or Re-indent Document (one replacement of a
    /// block) selected the whole block; in vim NORMAL the next `i` + key
    /// replaced it. The undo and the redo leave a caret.
    func testUndoingSortLinesAndReindentLeavesACaret() throws {
        let original = "a\nPara 4\n\nPara 5\nPara 2\nPara 9\nz\n"
        let (window, tv) = try host(original)
        defer { window.orderOut(nil) }
        tv.undoManager?.removeAllActions()
        let block = (original as NSString).range(of: "Para 4\n\nPara 5\nPara 2\nPara 9")
        tv.setSelectedRange(block)
        tv.sortLinesDescending(nil)
        XCTAssertNotEqual(tv.string, original)
        let caret = (tv.string as NSString).range(of: "Para 5").location + 2
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, original)
        XCTAssertEqual(tv.selectedRange().length, 0, "no selection of the restored block")
        XCTAssertTrue(NSLocationInRange(tv.selectedRange().location, block), "the caret stays in the block")
        tv.undoManager?.redo()
        XCTAssertNotEqual(tv.string, original)
        XCTAssertEqual(tv.selectedRange().length, 0, "a redo leaves a caret too")

        let doc = "\\begin{document}\n\\begin{itemize}\n\\item a\n\\item b\n\\end{itemize}\nText.\n\\end{document}\n"
        tv.string = doc
        tv.undoManager?.removeAllActions()
        let at = (doc as NSString).range(of: "\\item b").location
        tv.setSelectedRange(NSRange(location: at, length: 0))
        tv.reindentWholeDocument(nil)
        XCTAssertNotEqual(tv.string, doc, "the items are indented")
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, doc)
        XCTAssertEqual(tv.selectedRange().length, 0, "no selection of the re-indented span")
    }

    /// One edit undone keeps AppKit's selection of the restored text.
    func testUndoingOneDeletionStillSelectsWhatCameBack() throws {
        let (window, tv) = try host("keep this word here\n")
        defer { window.orderOut(nil) }
        tv.undoManager?.removeAllActions()
        let word = (tv.string as NSString).range(of: "word ")
        tv.setSelectedRange(word)
        tv.delete(nil)
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, "keep this word here\n")
        XCTAssertEqual(tv.selectedRange(), word)
    }
}
