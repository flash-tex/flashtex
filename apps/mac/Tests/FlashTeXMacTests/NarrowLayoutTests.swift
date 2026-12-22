import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// The narrow layout (WorkspaceSplit.swift, design-principles §4): below the
/// width where editor and preview both fit, one column shows at a time.
/// Hiding the sidebar gives the width back and both columns return (#2580);
/// back to the editor gives it the keyboard; Reveal Caret in Preview shows
/// the preview (#2579). Real split view controllers in off-screen hosted
/// windows; the panes are plain views.
@MainActor
final class NarrowLayoutTests: XCTestCase {
    private var windows: [NSWindow] = []

    override func setUp() {
        OwnerStateGuard.install()
        HostedWindowSupport.prepare()
    }

    override func tearDown() {
        for w in windows { w.contentViewController = nil; w.close() }
        windows = []
    }

    private func pane() -> NSViewController {
        let c = NSViewController()
        c.view = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        return c
    }

    /// An editor pane holding a text view, as the source editor's does.
    private func editorPane() -> (NSViewController, NSTextView) {
        let c = pane()
        let tv = NSTextView(frame: c.view.bounds)
        tv.autoresizingMask = [.width, .height]
        c.view.addSubview(tv)
        return (c, tv)
    }

    private func host(_ vc: NSViewController, width: CGFloat) -> NSWindow {
        let w = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: width, height: 600), styleMask: [.titled, .resizable])
        w.isReleasedWhenClosed = false
        w.contentViewController = vc
        w.setContentSize(NSSize(width: width, height: 600))
        w.layoutIfNeeded()
        windows.append(w)
        return w
    }

    /// #2580: a window too narrow for sidebar, editor and preview goes
    /// narrow while the sidebar shows; hiding the sidebar brings the preview
    /// back beside the editor at once (it stayed narrow until a relaunch).
    /// The width is one where editor and preview fit side by side only
    /// without the sidebar: their minimums plus the sidebar's. It was
    /// `DS.Layout.windowMinWidth` while that was 900 pt; at 640 pt (#2683)
    /// the two columns do not fit even with the sidebar hidden, so the
    /// window stays narrow there, as it should.
    func testHidingTheSidebarBringsThePreviewBackBesideTheEditor() {
        let (editor, _) = editorPane()
        let vc = WorkspaceSplitViewController(sidebar: pane(), editor: editor, preview: pane(), problems: pane())
        var reported: [Bool] = []
        vc.editorPreviewVC.onNarrowChange = { reported.append($0) }
        let twoColumns = DS.Layout.editorMinWidth + DS.Layout.previewMinWidth + DS.Layout.resizeHandleHeight
        let width = twoColumns + DS.Layout.sidebarMinWidth
        let window = host(vc, width: width)
        let preview = vc.editorPreviewVC.previewItem
        XCTAssertEqual(reported.last, true, "sidebar shown: \(width) pt is too narrow for three columns")
        XCTAssertTrue(preview.isCollapsed)

        vc.sidebarItem.isCollapsed = true // the activity bar's Project button
        window.layoutIfNeeded()
        XCTAssertEqual(reported.last, false, "sidebar hidden: the editor and preview fit side by side")
        XCTAssertFalse(preview.isCollapsed, "the preview is back")
        XCTAssertFalse(vc.editorPreviewVC.editorItem.isCollapsed)

        // Shown again: narrow exactly when what is left for the two columns
        // is under their minimums (AppKit may give the sidebar back at its
        // minimum width, where both still fit).
        vc.sidebarItem.isCollapsed = false
        window.layoutIfNeeded()
        let left = vc.view.bounds.width - vc.sidebarItem.viewController.view.frame.width - vc.splitView.dividerThickness
        let narrow = left < DS.Layout.editorMinWidth + DS.Layout.previewMinWidth + DS.Layout.resizeHandleHeight
        XCTAssertEqual(reported.last, narrow, "\(left) pt left for editor and preview")
        XCTAssertEqual(preview.isCollapsed, narrow)
    }

    /// #2579: Back to editor puts the keyboard back in the editor (keys went
    /// to the window until a click).
    func testBackToEditorGivesTheEditorTheKeyboard() {
        let (editor, tv) = editorPane()
        let vc = EditorPreviewSplitViewController(editor: editor, preview: pane())
        let window = host(vc, width: 500)
        vc.setNarrow(true)
        window.makeFirstResponder(tv)
        vc.previewShownWhileNarrow = true // Show preview
        XCTAssertTrue(vc.editorItem.isCollapsed)
        window.makeFirstResponder(nil) // the hidden editor has no keyboard
        vc.previewShownWhileNarrow = false // Back to editor
        XCTAssertFalse(vc.editorItem.isCollapsed)
        XCTAssertTrue(window.firstResponder === tv, "the editor has the keyboard: \(String(describing: window.firstResponder))")

        // Not narrow: the toggle is not a column change, and focus is not moved.
        vc.setNarrow(false)
        window.makeFirstResponder(nil)
        vc.previewShownWhileNarrow = true
        vc.previewShownWhileNarrow = false
        XCTAssertFalse(window.firstResponder === tv)
    }

    /// #2579: Navigate > Reveal Caret in Preview shows the narrow layout's
    /// preview (it scrolled a hidden pane); side by side nothing changes.
    func testRevealCaretInPreviewShowsTheNarrowPreview() {
        let model = ShellModel(startup: .untitledDocument, launchHooks: false)
        model.revealCaretInPreview()
        XCTAssertFalse(model.narrowPreviewShown, "both columns show: nothing to toggle")
        model.narrowLayout = true
        model.revealCaretInPreview()
        XCTAssertTrue(model.narrowPreviewShown, "the preview column comes forward")
    }
}
