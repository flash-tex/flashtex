import AppKit
import SwiftUI
import XCTest
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
import HostedWindows
@testable import FlashTeXMac

/// #2598: the preview stayed blank until scrolled after its column was
/// collapsed and shown again at the width it had (the narrow layout, a
/// window squeezed under its minimum and grown back, a sidebar toggle).
/// While collapsed the pane's visible rect is empty, so every page view is
/// let go; coming back at the same width laid nothing out again, and a
/// compile at the same page sizes did not repaint it either.
@MainActor
final class PreviewBlankAfterCollapseTests: XCTestCase {
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-blank-collapse-\(getpid())")
    private var env = EnvironmentOverride()

    override func setUpWithError() throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", Self.cache.path)
        env.set("FLASHTEX_HOST", "none")
        env.set("FLASHTEX_BUNDLE_LOCK", "/nonexistent/flashtex-bundle.lock")
        env.set("FLASHTEX_BUNDLE_DIGEST", "")
    }

    override func tearDownWithError() throws {
        env.restore()
        try? FileManager.default.removeItem(at: Self.cache)
    }

    private static func page(_ index: UInt32) -> DL3PreparedPage {
        var p = DL3Page(kind: .page, index: index)
        p.width = 612 * 65536; p.height = 792 * 65536; p.box = [0, 0, 612, 792]
        p.hash = [UInt8](repeating: UInt8(index + 1), count: 32)
        return DL3PreparedPage(page: p, fonts: [:], images: [:])
    }

    func testAPaneShownAgainAtItsWidthHoldsItsVisiblePagesAgain() throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        s.handle(.started(.object(["id": .int(1)])))
        for i in 0 ..< 3 { s.handle(.page(Self.page(UInt32(i)), compileID: 1, timing: .init(), image: nil)) }
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(3)]), compileID: 1))
        XCTAssertEqual(s.pageCount, 3)

        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 800), styleMask: [.titled, .resizable])
        window.isReleasedWhenClosed = false
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 600, height: 800))
        scroll.hasVerticalScroller = true
        let pages = EngineV3PagesView(session: s)
        scroll.documentView = pages
        window.contentView = scroll
        s.view = pages
        defer { s.view = nil; window.contentView = nil }
        pages.relayout()
        XCTAssertFalse(pages.heldPageIndexes.isEmpty, "laid out: the first page is held")

        /// Collapses the pane (hidden: nothing visible), then shows it again at the same width.
        let held = pages.heldPageIndexes
        func collapseAndShow() {
            scroll.isHidden = true
            pages.scrolled() // anything that updates the visible set while collapsed
            XCTAssertEqual(pages.heldPageIndexes, held, "collapsed: the pages held stay held (they were let go before)")
            scroll.isHidden = false
            XCTAssertFalse(pages.missesVisiblePages)
        }

        // The clip view's frame notification at the width it had.
        collapseAndShow()
        pages.resized()
        XCTAssertFalse(pages.heldPageIndexes.isEmpty, "shown again: the visible pages are held after the frame change")

        // A SwiftUI update with nothing new to lay out (the HUD, the status chip).
        collapseAndShow()
        pages.update(revision: s.layoutRevision, zoom: 1)
        XCTAssertFalse(pages.heldPageIndexes.isEmpty, "shown again: any update holds the visible pages")

        // A compile whose pages did not change (the end of its drain).
        collapseAndShow()
        s.handle(.page(Self.page(0), compileID: 2, timing: .init(), image: nil))
        s.flushEvents()
        XCTAssertFalse(pages.heldPageIndexes.isEmpty, "shown again: a compile holds the visible pages")
    }

    /// A one-page document (c04, paper-cref): the page fits the pane, so
    /// there is no scroll to bring it back. The pane is the real split
    /// column (SwiftUI-hosted, collapsed by the narrow layout); a layout
    /// while it is collapsed (the end of a window edge drag reaches every
    /// view, the collapsed pane too) let go of the page view, and showing
    /// the column again at the width it had drew nothing.
    func testAOnePagePaneCollapsedAndShownAgainKeepsItsPage() throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        s.handle(.started(.object(["id": .int(1)])))
        s.handle(.page(Self.page(0), compileID: 1, timing: .init(), image: nil))
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(1)]), compileID: 1))

        func host(_ v: some View) -> NSViewController {
            let h = NSHostingController(rootView: AnyView(v.environment(model))); h.sizingOptions = []; return h
        }
        let split = EditorPreviewSplitViewController(editor: host(Color.white), preview: host(PreviewV3Scroll()))
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 1200, height: 800), styleMask: [.titled, .resizable])
        window.isReleasedWhenClosed = false
        window.contentViewController = split
        window.setFrame(NSRect(origin: window.frame.origin, size: NSSize(width: 1200, height: 800)), display: true)
        defer { s.view = nil; window.contentViewController = nil }
        func settle() { window.layoutIfNeeded(); RunLoop.main.run(until: Date().addingTimeInterval(0.3)) }
        split.setNarrow(false)
        settle()
        let pages = try XCTUnwrap(s.view)
        XCTAssertEqual(pages.heldPageIndexes, [0])
        XCTAssertNotNil(pages.installedImage(0), "laid out: the page is drawn")

        split.setNarrow(true) // the preview column collapses
        settle()
        pages.viewDidEndLiveResize() // a layout while collapsed
        split.setNarrow(false) // shown again, at the width it had
        settle()
        XCTAssertFalse(pages.visibleRect.isEmpty)
        XCTAssertEqual(pages.heldPageIndexes, [0], "shown again: the page is held without a scroll")
        XCTAssertNotNil(pages.installedImage(0), "shown again: the page is drawn without a scroll")
    }
}
