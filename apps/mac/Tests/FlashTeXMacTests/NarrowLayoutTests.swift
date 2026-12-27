import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// The narrow layout (WorkspaceSplit.swift, design-principles §4): below the
/// width where editor and preview both fit, one column shows at a time.
/// The sidebar shrinks and hides before that (review item 5);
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

    private func width(_ item: NSSplitViewItem) -> CGFloat { item.isCollapsed ? 0 : item.viewController.view.frame.width }

    /// Who gives up width as the window gets narrower: the sidebar shrinks,
    /// then hides, and only then does the preview go. The editor and preview
    /// share what is left evenly. The user can still have the sidebar in a
    /// window that hid it: the preview goes behind its toggle (#2580: and
    /// comes back at once when the sidebar is hidden again).
    func testTheSidebarGivesWayBeforeThePreview() {
        let (editor, _) = editorPane()
        let vc = WorkspaceSplitViewController(sidebar: pane(), editor: editor, preview: pane(), problems: pane())
        var yielded = false
        vc.onSidebarYield = { yielded = $0 }
        let columns = vc.editorPreviewVC
        let window = host(vc, width: 1392) // a 1440 pt window without its rail
        XCTAssertEqual(width(vc.sidebarItem), DS.Layout.sidebarDefaultWidth, accuracy: 1)
        XCTAssertEqual(width(columns.editorItem), width(columns.previewItem), accuracy: 2, "an even split")

        window.setContentSize(NSSize(width: 952, height: 600)) // a 1000 pt window
        window.layoutIfNeeded()
        XCTAssertFalse(columns.previewItem.isCollapsed, "the preview stays at 1000 pt")
        XCTAssertGreaterThanOrEqual(width(columns.previewItem), DS.Layout.previewMinWidth)
        XCTAssertLessThan(width(vc.sidebarItem), 240, "the sidebar shrank")
        XCTAssertGreaterThanOrEqual(width(vc.sidebarItem), DS.Layout.sidebarMinWidth)

        window.setContentSize(NSSize(width: 850, height: 600))
        window.layoutIfNeeded()
        XCTAssertTrue(vc.sidebarItem.isCollapsed, "the sidebar goes first")
        XCTAssertTrue(yielded)
        XCTAssertFalse(columns.previewItem.isCollapsed)

        vc.sidebarForced = true // the rail's Project button
        window.layoutIfNeeded()
        XCTAssertFalse(vc.sidebarItem.isCollapsed)
        XCTAssertFalse(yielded)
        XCTAssertTrue(columns.previewItem.isCollapsed)
        vc.sidebarWanted = false // and again
        window.layoutIfNeeded()
        XCTAssertTrue(vc.sidebarItem.isCollapsed)
        XCTAssertFalse(columns.previewItem.isCollapsed, "the preview is back")

        window.setContentSize(NSSize(width: 650, height: 600))
        window.layoutIfNeeded()
        XCTAssertTrue(columns.previewItem.isCollapsed, "no room for two columns")

        vc.sidebarWanted = true
        vc.sidebarForced = false
        window.setContentSize(NSSize(width: 1392, height: 600))
        window.layoutIfNeeded()
        XCTAssertEqual(width(vc.sidebarItem), DS.Layout.sidebarDefaultWidth, accuracy: 1, "all three again, as before")
        XCTAssertEqual(width(columns.editorItem), width(columns.previewItem), accuracy: 2)
    }

    /// View > Toggle Preview: the editor takes the preview's width, and
    /// both share it evenly again afterwards.
    func testHidingThePreviewGivesItsWidthToTheEditor() {
        let vc = WorkspaceSplitViewController(sidebar: pane(), editor: pane(), preview: pane(), problems: pane())
        let window = host(vc, width: 1392)
        window.layoutIfNeeded()
        let columns = vc.editorPreviewVC
        vc.previewWanted = false
        window.layoutIfNeeded()
        XCTAssertTrue(columns.previewItem.isCollapsed)
        XCTAssertFalse(columns.editorItem.isCollapsed)
        XCTAssertFalse(vc.sidebarItem.isCollapsed)
        vc.previewWanted = true
        window.layoutIfNeeded()
        XCTAssertFalse(columns.previewItem.isCollapsed)
        XCTAssertEqual(width(columns.editorItem), width(columns.previewItem), accuracy: 2)
    }

    func testToggleBringsBackWhatTheNarrowWindowHid() {
        let key = SidebarSection.project.rawValue, before = UserDefaults.standard.object(forKey: key)
        defer { UserDefaults.standard.set(before, forKey: key) }
        UserDefaults.standard.set(true, forKey: key)
        let model = ShellModel(startup: .untitledDocument, launchHooks: false), other = ShellModel(startup: .untitledDocument, launchHooks: false)
        model.sidebarYielded = true
        model.toggleSidebar(.project)
        XCTAssertTrue(model.projectVisible, "switched on, only out of sight: it shows")
        XCTAssertTrue(model.sidebarForced)
        model.sidebarYielded = false
        model.toggleSidebar(.project)
        XCTAssertFalse(model.projectVisible)
        XCTAssertFalse(model.sidebarForced)
        XCTAssertTrue(other.projectVisible, "another project's window keeps its own")
        XCTAssertFalse(ShellModel(startup: .untitledDocument, launchHooks: false).projectVisible, "a new window is like the last one toggled")

        model.togglePreview()
        XCTAssertTrue(model.previewHidden)
        model.showPreview()
        XCTAssertFalse(model.previewHidden)
        model.narrowLayout = true
        model.togglePreview()
        XCTAssertTrue(model.narrowPreviewShown && !model.previewHidden, "too narrow for both: they change places")
    }

    /// Problems opens as tall as its rows need, never under its minimum.
    func testProblemsOpensAsTallAsItsRows() {
        let vc = WorkspaceSplitViewController(sidebar: pane(), editor: pane(), preview: pane(), problems: pane())
        vc.centerVC.setProblemsCollapsed(true)
        var rows: CGFloat = 160
        vc.centerVC.contentHeight = { rows }
        let window = host(vc, width: 1392)
        window.setContentSize(NSSize(width: 1392, height: 900))
        window.layoutIfNeeded()
        let problems = vc.centerVC.problemsItem.viewController.view
        for (height, expected) in [(160, 160), (54, DS.Layout.problemsMinHeight), (2_000, DS.Layout.problemsIdealHeight)] as [(CGFloat, CGFloat)] {
            rows = height
            vc.centerVC.setProblemsCollapsed(false)
            window.layoutIfNeeded()
            XCTAssertEqual(problems.frame.height, expected, accuracy: 2, "\(height) pt of rows")
            vc.centerVC.setProblemsCollapsed(true)
            window.layoutIfNeeded()
        }
    }

    /// Closing Problems and then making the window short leaves the split as
    /// tall as the window. The hidden panel's height share used to hold it at
    /// 650 pt, which pushed the title bar row and the tabs off the top.
    func testAShortWindowKeepsItsHeightAfterProblemsIsClosed() {
        let vc = WorkspaceSplitViewController(sidebar: pane(), editor: pane(), preview: pane(), problems: pane())
        // The split inside a larger view, as SwiftUI hosts it: too tall a split would grow the window.
        let root = NSViewController()
        root.view = NSView(frame: NSRect(x: 0, y: 0, width: 900, height: 600))
        root.addChild(vc)
        vc.view.frame = root.view.bounds
        vc.view.autoresizingMask = [.width, .height]
        root.view.addSubview(vc.view)
        let window = host(root, width: 900)
        window.setContentSize(NSSize(width: 900, height: 900))
        window.layoutIfNeeded()
        let problems = vc.centerVC.problemsItem.viewController.view
        vc.centerVC.splitView.setPosition(900 - DS.Layout.problemsIdealHeight, ofDividerAt: 0)
        window.layoutIfNeeded()
        XCTAssertGreaterThan(problems.frame.height, 550 * DS.Layout.problemsMaxFraction, "the panel is taller than its share of the short window")

        vc.centerVC.setProblemsCollapsed(true)
        window.setContentSize(NSSize(width: 900, height: 550))
        window.layoutIfNeeded()
        XCTAssertEqual(root.view.frame.height, 550, accuracy: 1)
        XCTAssertEqual(vc.view.frame.height, 550, accuracy: 1)

        // Shown again, the panel is back within its share.
        vc.centerVC.setProblemsCollapsed(false)
        window.layoutIfNeeded()
        XCTAssertFalse(vc.centerVC.problemsItem.isCollapsed)
        XCTAssertEqual(vc.view.frame.height, 550, accuracy: 1)
        XCTAssertLessThanOrEqual(problems.frame.height, 550 * DS.Layout.problemsMaxFraction + 1)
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
