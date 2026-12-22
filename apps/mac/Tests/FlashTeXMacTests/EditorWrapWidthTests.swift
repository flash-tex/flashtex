import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// #2695: re-applying line wrapping (every editor preference apply, such as
/// a font size change) sized the text view to the whole clip view, under
/// the line-number gutter too, so the line ends ran past the window's
/// right edge by the gutter's width until a resize retiled the scroll view.
@MainActor
final class EditorWrapWidthTests: XCTestCase {
    func testWrappingLeavesTheTextBesideTheGutterNotUnderIt() throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 581, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.orderOut(nil) }
        let scroll = CompletingTextView.scrollable()
        scroll.frame = NSRect(x: 0, y: 0, width: 581, height: 300)
        // (whatever the Mac: without a trackpad, as the CI's, scrollers are
        // legacy ones, which take 17 pt beside the text)
        scroll.scrollerStyle = .overlay
        window.contentView = scroll
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        let gutter = LineNumberGutter(scrollView: scroll)
        scroll.verticalRulerView = gutter
        scroll.hasVerticalRuler = true
        scroll.rulersVisible = true
        gutter.layoutIfNeeded(lineCount: 1200)
        window.orderFrontRegardless()
        scroll.layoutSubtreeIfNeeded()
        let beside = scroll.frame.width - gutter.ruleThickness
        XCTAssertEqual(tv.frame.width, beside, accuracy: 0.5, "(the scroll view's own tiling)")

        EditorPreferences.setLineWrapping(true, on: tv) // what a preference apply does
        XCTAssertEqual(tv.frame.width, beside, accuracy: 0.5, "the text stays beside the gutter")
        XCTAssertEqual(tv.textContainer?.containerSize.width ?? 0, beside, accuracy: 0.5, "and wraps at that width")
    }
}
