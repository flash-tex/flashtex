import AppKit
import SwiftUI
import XCTest
import HostedWindows
@testable import FlashTeXMac

/// Navigation in the engine-v3 preview that the v2 pane has (DESIGN §10 app
/// parity, gaps C2, C6, C7 and C10): Page Up / Page Down step whole pages
/// (v2's `PreviewPageStep`) and are announced, Fit Page (⌘⇧9) fits the
/// tallest page to the pane, the reading position survives a reflow that
/// changes the size of the pages above it, and the dark preview darkens the
/// ground. The pane lives in a hosted window; the host tests need a built
/// `flashtex-host` and TeX Live (skipped otherwise).
@MainActor
final class EngineV3PreviewNavTests: XCTestCase {
    struct Host: View {
        let model: ShellModel
        var body: some View { EngineV3ScrollView(session: model.engineV3, zoom: model.previewZoom) }
    }

    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-nav-tests-\(getpid())")
    private var env = EnvironmentOverride()
    /// The test runner's stored preview zoom (`PreviewZoom.storageKey`): a
    /// model starts at it, and a test that zooms stores its zoom there.
    private var storedZoom: Any?
    override func setUp() {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", Self.cache.path)
        storedZoom = UserDefaults.standard.object(forKey: PreviewZoom.storageKey)
    }
    override func tearDown() {
        env.restore()
        UserDefaults.standard.set(storedZoom, forKey: PreviewZoom.storageKey)
    }

    func waitUntil(_ what: String, timeout: TimeInterval = 120, _ cond: @escaping () -> Bool) async throws {
        let start = Date()
        while !cond() {
            if Date().timeIntervalSince(start) > timeout { XCTFail("timeout waiting for \(what)"); return }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
    }

    static func document(height: Int) -> String {
        """
        \\documentclass{article}
        \\begin{document}
        \\pdfpageheight=\(height)pt
        First page.\\newpage
        Second page.\\newpage
        Third page, with a line to read.\\newpage
        Fourth page.
        \\end{document}

        """
    }

    static let windowSize = NSSize(width: 560, height: 700)

    /// A model with v3 on, its pane in a hosted window (`size`) with
    /// `scrollers`, compiled.
    func pane(_ text: String, size: NSSize = windowSize, scrollers: NSScroller.Style = .overlay) async throws -> (ShellModel, EngineV3PagesView, NSClipView, NSWindow) {
        try EngineV3TestHost.require()
        let model = ShellModel()
        model.previewZoom = 1 // not the zoom an earlier test or run left stored
        model.replaceProject(entryText: text, named: "main.tex")
        model.engineV3Enabled = true
        model.autoCompile = true // edits compile as they are typed
        let window = HostedWindowSupport.window(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .resizable])
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: Host(model: model))
        model.engineV3.start(model: model)
        try await EngineV3TestHost.awaitReady(model.engineV3)
        let s = model.engineV3
        try await waitUntil("the compile") { s.statusNote.hasPrefix("ok") && s.pageCount == 4 && (0 ..< 4).allSatisfy { s.pages[$0] != nil } }
        window.layoutIfNeeded()
        let pages = try XCTUnwrap(s.view)
        // The scrollers asked for, whatever the Mac's setting: legacy ones (a
        // mouse attached, "Show scroll bars: Always") take 15 pt of the pane
        // and come and go with the zoom (the `...WithLegacyScrollers` tests).
        pages.enclosingScrollView?.scrollerStyle = scrollers
        window.layoutIfNeeded()
        pages.update(revision: s.layoutRevision, zoom: 1)
        pages.relayout()
        let clip = try XCTUnwrap(pages.enclosingScrollView?.contentView)
        return (model, pages, clip, window)
    }

    func key(_ code: UInt16, in window: NSWindow) -> NSEvent {
        NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                         context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)!
    }

    /// Page Down goes to the next page's top, Page Up from mid-page to the
    /// page's own top and from a page top to the previous page (v2's
    /// `PreviewPageStep`), each announced "Page N of 4".
    func testPageUpAndDownStepWholePagesAsOnV2() async throws {
        let (model, pages, clip, window) = try await pane(Self.document(height: 600))
        defer { model.engineV3.stop(); window.contentView = nil }
        clip.scroll(to: .zero)
        pages.keyDown(with: key(121, in: window)) // Page Down
        let p2 = try XCTUnwrap(pages.viewPoint(page: 1, .zero))
        XCTAssertEqual(clip.bounds.minY, p2.y - 16, accuracy: 0.5, "page 2's top (less the margin) at the top")
        pages.keyDown(with: key(121, in: window))
        let p3 = try XCTUnwrap(pages.viewPoint(page: 2, .zero))
        XCTAssertEqual(clip.bounds.minY, p3.y - 16, accuracy: 0.5)
        // Mid-page: Page Up returns to this page's top, then to the previous page.
        clip.scroll(to: CGPoint(x: 0, y: p3.y + 100))
        pages.keyDown(with: key(116, in: window)) // Page Up
        XCTAssertEqual(clip.bounds.minY, p3.y - 16, accuracy: 0.5)
        pages.keyDown(with: key(116, in: window))
        XCTAssertEqual(clip.bounds.minY, p2.y - 16, accuracy: 0.5)
        XCTAssertEqual(model.previewAnnouncer.announcements.suffix(1), ["Page 2 of 4"])
        // The first page at its top: nowhere to go up.
        clip.scroll(to: .zero)
        XCTAssertNil(pages.pageStep(.up))
    }

    func testAPageIsFoundByItsNumber() {
        // A title page, front matter i to xii, then 1 to 30.
        let printed = [1] + Array(1 ... 12) + Array(1 ... 30)
        func index(_ typed: String, _ printed: [Int?]) -> Int? { PreviewPageNumber.index(of: typed, count: printed.count) { printed[$0] } }
        XCTAssertEqual(index(" 14 ", printed), 13, "a number counts from the first page")
        XCTAssertEqual(index("43", printed), 42)
        for none in ["", "0", "-3", "44", "4x", "four", "xiii", "iix"] { XCTAssertNil(index(none, printed), none) }
        XCTAssertEqual(index("xii", printed), 12)
        XCTAssertEqual(index("IV", printed), 4)
        XCTAssertNil(index("xii", Array(1 ... 30)), "no front matter")
        XCTAssertNil(index("xii", printed.map { _ in nil }), "not known yet")
        XCTAssertEqual(index("212", Array(210 ... 220)), 2, "a chapter alone: the number on the page")
        for (s, n) in [("i", 1), ("ix", 9), ("xl", 40), ("mcmxcix", 1999)] { XCTAssertEqual(PreviewPageNumber.roman(s), n) }
    }

    /// Go to Page… moves the preview, not the caret, and the preview stays.
    func testGoingToAPage() async throws {
        let text = Self.document(height: 600).replacingOccurrences(of: "First", with: "\\pagenumbering{roman}First")
            .replacingOccurrences(of: "Third", with: "\\pagenumbering{arabic}Third")
        let (model, pages, clip, window) = try await pane(text)
        defer { model.engineV3.stop(); window.contentView = nil }
        let caret = model.caretUTF16
        func top(_ page: Int) throws -> CGFloat { try XCTUnwrap(pages.viewPoint(page: page, .zero)).y - 16 }
        model.presentGoToPage()
        XCTAssertTrue(model.pageField.shown)
        model.submitGoToPage("9")
        XCTAssertTrue(model.pageField.shown, "no such page: still asking")
        XCTAssertEqual(model.pageField.refused, "9")
        model.submitGoToPage("3")
        XCTAssertFalse(model.pageField.shown)
        XCTAssertEqual(clip.bounds.minY, try top(2), accuracy: 0.5)
        XCTAssertTrue(model.goToPage("ii"))
        XCTAssertEqual(clip.bounds.minY, try top(1), accuracy: 0.5)
        try await Task.sleep(for: .milliseconds(600)) // longer than following the caret waits
        XCTAssertEqual(clip.bounds.minY, try top(1), accuracy: 0.5)
        XCTAssertFalse(model.caretFollow.isArmed)
        XCTAssertEqual(model.caretUTF16, caret)
        model.stepPreviewPage(.down)
        XCTAssertEqual(clip.bounds.minY, try top(2), accuracy: 0.5)
    }

    /// ⌘⇧9: the tallest page fills the pane's height (v1's Fit Page rule).
    func testFitPageFitsTheTallestPageToThePane() async throws { try await fitPage(.overlay) }
    /// With legacy scrollers the zoom that fits the page's height is above
    /// fit-to-width, so a horizontal scroller appears and takes its height.
    func testFitPageFitsTheTallestPageWithLegacyScrollers() async throws { try await fitPage(.legacy) }

    func fitPage(_ scrollers: NSScroller.Style) async throws {
        let (model, pages, clip, window) = try await pane(Self.document(height: 600), scrollers: scrollers)
        defer { model.engineV3.stop(); window.contentView = nil }
        XCTAssertNotEqual(model.previewFitPageZoom, 1, "the pane published its Fit Page zoom")
        model.previewFitPage()
        pages.update(revision: model.engineV3.layoutRevision, zoom: model.previewZoom)
        let top = try XCTUnwrap(pages.viewPoint(page: 0, .zero))
        let bottom = try XCTUnwrap(pages.viewPoint(page: 0, CGPoint(x: 0, y: 600)))
        // Within 1 %: the horizontal scroller a zoomed page brings, and device-pixel rounding.
        XCTAssertEqual(bottom.y - top.y, clip.bounds.height - 32, accuracy: 0.01 * clip.bounds.height, "page height = pane height less the margins")
    }

    /// Reading page 3, an edit makes every page taller: the same page point
    /// stays at the top of the view (gap C7), where before the view kept its
    /// absolute offset and drifted up into page 2.
    func testReadingPositionSurvivesAReflowAboveIt() async throws {
        let (model, pages, clip, window) = try await pane(Self.document(height: 600))
        defer { model.engineV3.stop(); window.contentView = nil }
        let s = model.engineV3
        let p3 = try XCTUnwrap(pages.viewPoint(page: 2, CGPoint(x: 0, y: 200)))
        clip.scroll(to: CGPoint(x: 0, y: p3.y))
        pages.enclosingScrollView?.reflectScrolledClipView(clip)
        let before = try XCTUnwrap(pages.pagePoint(at: CGPoint(x: clip.bounds.midX, y: clip.bounds.minY + 1)))
        XCTAssertEqual(before.page, 2)
        let oldHash = s.pages[0]?.page.hash
        model.updateActiveText(Self.document(height: 700))
        try await waitUntil("the reflow (\(s.statusNote), \(s.pages[0]?.heightPt ?? -1))") { !s.compiling && s.pages[0]?.page.hash != oldHash && s.pages[0].map { abs($0.heightPt - 700 * 72 / 72.27) < 0.5 } == true } // TeX pt → bp
        pages.update(revision: s.layoutRevision, zoom: model.previewZoom)
        let after = try XCTUnwrap(pages.pagePoint(at: CGPoint(x: clip.bounds.midX, y: clip.bounds.minY + 1)))
        XCTAssertEqual(after.page, 2, "still on page 3")
        XCTAssertEqual(after.point.y, before.point.y, accuracy: 1, "the same place on page 3")
    }

    /// At launch the pane lays out before it has a width (the fit scale's 0.1
    /// floor), then at its real width with the zoom restored from the last
    /// session. With that zoom above fit the pages are wider than the pane;
    /// they must open at their left edge, not scrolled to the right edge by a
    /// reading anchor taken from the widthless layout (seen on beamer decks,
    /// lane BEAMER-V3: every slide's left side was cut off at open).
    func testFirstRealLayoutOpensAtTheLeftEdgeWhenZoomedIn() async throws { try await firstRealLayout(.overlay) }
    /// The same with legacy scrollers: both appear with the first real
    /// layout (the pages are wider and taller than the pane) and narrow it.
    func testFirstRealLayoutOpensAtTheLeftEdgeWithLegacyScrollers() async throws { try await firstRealLayout(.legacy) }

    func firstRealLayout(_ scrollers: NSScroller.Style) async throws {
        // As at launch: the pane lays out with no width first (a window with
        // no size: no layout with a width came before, so none is held).
        let (model, pages, clip, window) = try await pane(Self.document(height: 600), size: .zero, scrollers: scrollers)
        defer { model.engineV3.stop(); window.contentView = nil }
        let scroll = try XCTUnwrap(pages.enclosingScrollView)
        XCTAssertLessThan(scroll.frame.width, 1, "no width yet")
        XCTAssertFalse(EngineV3PagesView.hadWidth(nil, widest: 612, margin: 16))
        XCTAssertFalse(EngineV3PagesView.hadWidth(0, widest: 612, margin: 16))
        XCTAssertFalse(EngineV3PagesView.hadWidth(32, widest: 612, margin: 16))
        // Past the margins the fit is still the floor up to 2 x 16 + 0.1 x widest.
        XCTAssertFalse(EngineV3PagesView.hadWidth(68, widest: 364, margin: 16), "a beamer slide: 68.4 pt")
        XCTAssertTrue(EngineV3PagesView.hadWidth(69, widest: 364, margin: 16))
        XCTAssertFalse(EngineV3PagesView.hadWidth(93, widest: 612, margin: 16), "a letter page: 93.2 pt")
        XCTAssertTrue(EngineV3PagesView.hadWidth(380, widest: 612, margin: 16))
        XCTAssertFalse(EngineV3PagesView.hadWidth(380, widest: 0, margin: 16), "no pages")
        model.previewZoom = 1.3 // restored from the last session (the hosting view lays out at it too)
        pages.update(revision: model.engineV3.layoutRevision, zoom: 1.3)
        XCTAssertEqual(clip.bounds.origin, .zero, "nothing scrolled yet")
        window.setContentSize(Self.windowSize) // the first real width
        window.layoutIfNeeded()
        pages.update(revision: model.engineV3.layoutRevision, zoom: 1.3)
        XCTAssertGreaterThan(scroll.frame.width, 100)
        XCTAssertGreaterThan(pages.frame.width, clip.bounds.width + 1, "zoomed in: the pages are wider than the pane")
        XCTAssertEqual(clip.bounds.minX, 0, "the pages' left edge is in view")
        XCTAssertEqual(clip.bounds.minY, 0, "and the first page's top")
        // A zoom from a real layout still keeps the reading position (the top centre).
        pages.update(revision: model.engineV3.layoutRevision, zoom: 1.6)
        XCTAssertGreaterThan(clip.bounds.minX, 0, "zooming in from a real layout keeps the centre in view")
    }

    /// Collapsing the pane (no width: the floor scale) and expanding it again
    /// returns to the page point read before, at the top of the view; x
    /// starts again at the pages' left edge. Before, the layout after the
    /// collapse skipped the anchor (taken without a width) and the pane
    /// reopened at the first page.
    func testCollapsingAndReexpandingThePaneKeepsTheReadingPosition() async throws { try await collapseAndReexpand(.overlay) }
    func testCollapsingAndReexpandingKeepsTheReadingPositionWithLegacyScrollers() async throws { try await collapseAndReexpand(.legacy) }

    func collapseAndReexpand(_ scrollers: NSScroller.Style) async throws {
        let (model, pages, clip, window) = try await pane(Self.document(height: 600), scrollers: scrollers)
        defer { model.engineV3.stop(); window.contentView = nil }
        let scroll = try XCTUnwrap(pages.enclosingScrollView)
        let size = scroll.frame.size
        let cases: [(zoom: CGFloat, collapsed: CGSize)] = [(1, CGSize(width: 0, height: size.height)), (1, .zero), (1.3, CGSize(width: 0, height: size.height))]
        for (zoom, collapsed) in cases {
            let what = "zoom \(zoom), collapsed to \(collapsed)"
            pages.update(revision: model.engineV3.layoutRevision, zoom: zoom)
            let p3 = try XCTUnwrap(pages.viewPoint(page: 2, CGPoint(x: 0, y: 200)))
            clip.scroll(to: CGPoint(x: zoom > 1 ? 40 : 0, y: p3.y))
            scroll.reflectScrolledClipView(clip)
            let before = try XCTUnwrap(pages.pagePoint(at: CGPoint(x: clip.bounds.midX, y: clip.bounds.minY + 1)))
            XCTAssertEqual(before.page, 2)
            scroll.setFrameSize(collapsed) // (its clip view's frame change lays out again: `resized`)
            pages.update(revision: model.engineV3.layoutRevision, zoom: zoom)
            scroll.setFrameSize(size)
            pages.update(revision: model.engineV3.layoutRevision, zoom: zoom)
            let after = try XCTUnwrap(pages.pagePoint(at: CGPoint(x: clip.bounds.midX, y: clip.bounds.minY + 1)), what)
            XCTAssertEqual(after.page, 2, "still on page 3 (\(what))")
            XCTAssertEqual(after.point.y, before.point.y, accuracy: 1, "the same place on page 3 (\(what))")
            XCTAssertEqual(clip.bounds.minX, 0, "x starts again at the left edge (\(what))")
        }
    }

    /// #2579: the narrow layout's Show preview un-hides a collapsed column.
    /// While hidden the pane's visible rect is empty, and a compile's layout
    /// let every page view go: the pane stayed grey until a scroll. The
    /// pages held stay held through that layout now (#2598), and shown
    /// again the visible ones are drawn at once.
    func testShowingAHiddenPaneDrawsItsPagesAtOnce() async throws {
        let (model, pages, _, window) = try await pane(Self.document(height: 600))
        defer { model.engineV3.stop(); window.contentView = nil }
        let scroll = try XCTUnwrap(pages.enclosingScrollView)
        XCTAssertNotNil(pages.heldPageView(0), "shown: the first page is held")
        scroll.isHidden = true // the column collapses (NSSplitViewItem hides its view)
        pages.relayout() // a compile's layout while hidden
        XCTAssertNotNil(pages.heldPageView(0), "hidden: the pages held stay held (#2598)")
        scroll.isHidden = false // Show preview
        XCTAssertNotNil(pages.heldPageView(0), "shown again: the visible pages are back without a scroll")
        try await waitUntil("page 1 drawn") { pages.installedImage(0) != nil }
    }

    /// Zooming keeps the page point at the top centre of the view where it
    /// is (gap C7), also when the zoom brings legacy scrollers (above fit: a
    /// horizontal one; `contentSize` changes under the anchor) and takes
    /// them away again.
    func testZoomKeepsTheReadingPosition() async throws { try await zoomKeepsTheReadingPosition(.overlay) }
    func testZoomKeepsTheReadingPositionWithLegacyScrollers() async throws { try await zoomKeepsTheReadingPosition(.legacy) }

    func zoomKeepsTheReadingPosition(_ scrollers: NSScroller.Style) async throws {
        let (model, pages, clip, window) = try await pane(Self.document(height: 600), scrollers: scrollers)
        defer { model.engineV3.stop(); window.contentView = nil }
        let scroll = try XCTUnwrap(pages.enclosingScrollView)
        let p3 = try XCTUnwrap(pages.viewPoint(page: 2, CGPoint(x: 0, y: 200)))
        clip.scroll(to: CGPoint(x: 0, y: p3.y))
        scroll.reflectScrolledClipView(clip)
        func reading() throws -> (page: Int, point: CGPoint) {
            try XCTUnwrap(pages.pagePoint(at: CGPoint(x: clip.bounds.midX, y: clip.bounds.minY + 1)))
        }
        let before = try reading()
        let width = clip.bounds.width
        for zoom: CGFloat in [1.6, 2.4, 1] {
            model.previewZoom = zoom // (the hosting view lays out at it too)
            pages.update(revision: model.engineV3.layoutRevision, zoom: zoom)
            window.layoutIfNeeded()
            let after = try reading()
            XCTAssertEqual(after.page, 2, "zoom \(zoom)")
            XCTAssertEqual(after.point.y, before.point.y, accuracy: 1, "the same line at the top (zoom \(zoom))")
            XCTAssertEqual(after.point.x, before.point.x, accuracy: 1, "the same point at the centre (zoom \(zoom))")
            if scrollers == .legacy, zoom > 1 { XCTAssertTrue(scroll.horizontalScroller?.isHidden == false, "a horizontal scroller (zoom \(zoom))") }
        }
        XCTAssertEqual(clip.bounds.width, width, accuracy: 0.5, "back at fit: the pane's width as before")
    }

    /// The anchor's page point maps by zone: inside the page it scales,
    /// outside (a margin, the gap below a page) it keeps its distance in
    /// points from the page's edge.
    func testAnchorsOutsideAPageKeepTheirDistanceFromItsEdge() {
        let old = CGRect(x: 16, y: 100, width: 200, height: 300), new = CGRect(x: 16, y: 150, width: 300, height: 450) // scale 1 -> 1.5
        func at(_ p: CGPoint) -> CGPoint { EngineV3PagesView.anchored(p, old: old, oldScale: 1, new: new, newScale: 1.5) }
        XCTAssertEqual(at(CGPoint(x: 100, y: 100)), CGPoint(x: 166, y: 300), "inside: scales")
        XCTAssertEqual(at(CGPoint(x: 100, y: -10)), CGPoint(x: 166, y: 140), "top margin: 10 pt above the top")
        XCTAssertEqual(at(CGPoint(x: 100, y: 306)), CGPoint(x: 166, y: 606), "the gap: 6 pt below the bottom")
        XCTAssertEqual(at(CGPoint(x: -6, y: 100)), CGPoint(x: 10, y: 300), "left margin: 6 pt left of the page")
        XCTAssertEqual(at(CGPoint(x: 204, y: 100)), CGPoint(x: 320, y: 300), "right margin: 4 pt right of the page")
    }

    /// The top of the view in the gap between pages 2 and 3: a zoom keeps it
    /// 6 pt below page 2 (it scaled before: the gap does not).
    func testZoomKeepsAnAnchorInTheGapBetweenPages() async throws {
        let (model, pages, clip, window) = try await pane(Self.document(height: 600))
        defer { model.engineV3.stop(); window.contentView = nil }
        let scroll = try XCTUnwrap(pages.enclosingScrollView)
        let h = try XCTUnwrap(model.engineV3.pages[1]?.heightPt)
        clip.scroll(to: CGPoint(x: 0, y: try XCTUnwrap(pages.viewPoint(page: 1, CGPoint(x: 0, y: h))).y + 6))
        scroll.reflectScrolledClipView(clip)
        for zoom: CGFloat in [1.6, 0.8] {
            model.previewZoom = zoom
            pages.update(revision: model.engineV3.layoutRevision, zoom: zoom)
            window.layoutIfNeeded()
            let bottom = try XCTUnwrap(pages.viewPoint(page: 1, CGPoint(x: 0, y: h))).y
            XCTAssertEqual(clip.bounds.minY, bottom + 6, accuracy: 0.5, "6 pt below page 2 (zoom \(zoom))")
        }
    }

    /// A pinch anchored in the left margin, 6 pt left of the pages, with
    /// the pages wider than the pane: the point stays 6 pt left of them.
    func testAPinchAnchoredInTheLeftMarginKeepsItsDistance() async throws {
        let (model, pages, clip, window) = try await pane(Self.document(height: 600))
        defer { model.engineV3.stop(); window.contentView = nil }
        let scroll = try XCTUnwrap(pages.enclosingScrollView)
        pages.commitZoom(1.6, anchor: CGPoint(x: clip.bounds.midX, y: clip.bounds.minY))
        let p3 = try XCTUnwrap(pages.viewPoint(page: 2, CGPoint(x: 0, y: 100)))
        clip.scroll(to: CGPoint(x: 4, y: p3.y - 50))
        scroll.reflectScrolledClipView(clip)
        let left = p3.x // the pages' left edge
        let a = CGPoint(x: left - 6, y: p3.y)
        let inView = a.x - clip.bounds.minX
        pages.commitZoom(2.4, anchor: a)
        let leftAfter = try XCTUnwrap(pages.viewPoint(page: 2, CGPoint(x: 0, y: 100))).x
        XCTAssertEqual(clip.bounds.minX + inView, leftAfter - 6, accuracy: 0.5, "6 pt left of the pages, where it was in the view")
    }

    /// Focus: Tab (a key event) and VoiceOver focus the pane; a click and
    /// AppKit's own pick of a first key view (no event) do not.
    func testThePaneTakesFocusOnlyFromTheKeyboardOrVoiceOver() {
        XCTAssertTrue(EngineV3PagesView.acceptsFocus(eventType: .keyDown, voiceOver: false))
        XCTAssertTrue(EngineV3PagesView.acceptsFocus(eventType: nil, voiceOver: true))
        XCTAssertFalse(EngineV3PagesView.acceptsFocus(eventType: nil, voiceOver: false))
        XCTAssertFalse(EngineV3PagesView.acceptsFocus(eventType: .leftMouseDown, voiceOver: true))
    }

    /// While the pane has the focus, the ring is round the part on screen (the scroll view).
    func testTheFocusedPaneShowsARingRoundItsVisiblePart() {
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        let pages = EngineV3PagesView(session: EngineV3Session(smoothFonts: false))
        scroll.documentView = pages
        XCTAssertTrue(pages.becomeFirstResponder())
        XCTAssertEqual(scroll.layer?.borderWidth, DS.Size.focusRing)
        XCTAssertTrue(pages.resignFirstResponder())
        XCTAssertEqual(scroll.layer?.borderWidth, 0)
    }

    /// At launch the editor has the focus and keeps it: the pane (ahead of
    /// it in the view order here) refuses a focus change made without an
    /// event (VoiceOver off), which is the launch and window-key case.
    func testTheEditorKeepsFocusAtLaunch() throws {
        guard !NSWorkspace.shared.isVoiceOverEnabled else { throw XCTSkip("VoiceOver is on: the pane may take focus by design") }
        env.set("FLASHTEX_HOST", "none")
        let model = ShellModel()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled])
        window.isReleasedWhenClosed = false
        defer { window.contentView = nil }
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 600, height: 400))
        let pane = EngineV3PagesView(session: model.engineV3)
        pane.frame = NSRect(x: 0, y: 0, width: 300, height: 400)
        let editor = NSTextView(frame: NSRect(x: 300, y: 0, width: 300, height: 400))
        root.addSubview(pane)
        root.addSubview(editor)
        window.contentView = root
        // AppKit's own pick of a first responder (at launch, when the window
        // becomes key) walks the key view loop, which skips a view that
        // cannot become key: with no event at hand the pane is skipped and
        // the editor, after it in the view order, is the window's pick.
        window.recalculateKeyViewLoop()
        XCTAssertFalse(pane.acceptsFirstResponder, "no event, no VoiceOver: the pane refuses focus")
        XCTAssertFalse(pane.canBecomeKeyView)
        XCTAssertTrue(editor.canBecomeKeyView)
        XCTAssertTrue(pane.nextValidKeyView === editor, "next valid key view: \(String(describing: pane.nextValidKeyView))")
    }

    /// Keys the pane does not use: Tab and Escape (and ⌘/⌃ keys) go up the
    /// chain; other keys are dropped rather than beeping; arrows scroll.
    func testKeysThePaneDoesNotUseAreDroppedOrPassedOn() {
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 121, modifiers: []), .page(.down))
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 116, modifiers: []), .page(.up))
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 125, modifiers: []), .scroll(40))
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 49, modifiers: []), .screen(1))
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 49, modifiers: [.shift]), .screen(-1))
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 119, modifiers: []), .scroll(.infinity))
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 115, modifiers: []), .scroll(-.infinity))
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 48, modifiers: []), .pass)
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 53, modifiers: []), .pass)
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 0, modifiers: [.command]), .pass)
        XCTAssertEqual(EngineV3PagesView.keyAction(keyCode: 0, modifiers: []), .ignore) // "a": no beep
    }

    /// The dark preview darkens the ground around the pages, as on v2.
    func testDarkPreviewDarkensTheGroundAsOnV2() {
        XCTAssertEqual(PreviewV3Pane.ground(dark: true), DS.Preview.darkGround)
        XCTAssertEqual(PreviewV3Pane.ground(dark: false), DS.Colors.surfaceGround)
    }
}
