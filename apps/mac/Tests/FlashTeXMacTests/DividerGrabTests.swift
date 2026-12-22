import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// #2680: the editor | preview divider (and the sidebar's, the Problems
/// panel's: every `ThinSplitView`) took a press only within ~1 pt of its
/// hairline; a press 2 pt away started a text selection in the pane beside
/// it. The grab zone now reaches `dividerGrabOutset` past the line.
@MainActor
final class DividerGrabTests: XCTestCase {
    private var window: NSWindow?

    override func tearDown() async throws {
        window?.orderOut(nil)
        window = nil
    }

    /// A pane that takes every press, as the editor's text view does.
    private final class Pane: NSViewController {
        override func loadView() { view = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 300)) }
    }

    private func host(_ vc: NSViewController) -> NSWindow {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 600), styleMask: [.titled],
                                                backing: .buffered, defer: false)
        window.contentViewController = vc
        window.setContentSize(NSSize(width: 1000, height: 600))
        window.orderFrontRegardless()
        window.layoutIfNeeded()
        self.window = window
        return window
    }

    /// What a press at `x` points from the divider's line hits, in the split view's superview.
    private func hit(_ split: NSSplitView, dividerAt line: CGFloat, offset: CGFloat, vertical: Bool) -> NSView? {
        let p = vertical ? NSPoint(x: line + offset, y: split.bounds.midY) : NSPoint(x: split.bounds.midX, y: line + offset)
        return split.superview.flatMap { split.hitTest(split.convert(p, to: $0)) }
    }

    func testAPressAFewPointsFromTheEditorPreviewDividerGrabsIt() {
        let vc = EditorPreviewSplitViewController(editor: Pane(), preview: Pane())
        _ = host(vc)
        let split = vc.splitView
        let editor = vc.editorItem.viewController.view
        XCTAssertGreaterThan(editor.frame.width, 100, "laid out side by side")
        let line = editor.frame.maxX + split.dividerThickness / 2
        for offset: CGFloat in [-2.5, -1.5, 0, 1.5, 2.5] {
            XCTAssertTrue(hit(split, dividerAt: line, offset: offset, vertical: true) === split,
                          "a press \(offset) pt from the divider drags it")
        }
        XCTAssertTrue(hit(split, dividerAt: line, offset: -20, vertical: true)?.isDescendant(of: editor) == true, "20 pt left is the editor")
    }

    func testTheProblemsPanelDividerGrowsTheSameWay() {
        let vc = CenterSplitViewController(editorPreview: Pane(), problems: Pane())
        _ = host(vc)
        let split = vc.splitView
        let top = vc.splitViewItems[0].viewController.view
        let line = split.isFlipped ? top.frame.maxY + split.dividerThickness / 2 : top.frame.minY - split.dividerThickness / 2
        for offset: CGFloat in [-2.5, 2.5] {
            XCTAssertTrue(hit(split, dividerAt: line, offset: offset, vertical: false) === split,
                          "a press \(offset) pt from the Problems divider drags it")
        }
    }
}
