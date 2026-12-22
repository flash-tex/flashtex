import CoreGraphics
import Foundation
import XCTest
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
@testable import FlashTeXMac

/// #2800: Reveal Caret in a beamer deck. pgf hides a covered overlay
/// (`\pause`, `\item<2->`) by drawing it 2000 bp up and to the right
/// (`\pgfsys@begininvisible`), so the display list has those glyphs off the
/// page, as the PDF does. Every glyph of a frame carries its `\end{frame}`
/// line, so the box of a line on a slide with a covered overlay was over
/// 2000 bp tall: the scroll went about 7 slides early and the flash covered
/// the pane. Measured on fixtures/beamer-v3/long-deck with the engine: page
/// 112 (Frame 56, items 2 and 3 covered) has line 354's glyphs from y =
/// -1848.5 to 270.5 pt on a 272 bp page.
@MainActor
final class BeamerOffPageGlyphTests: XCTestCase {
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-beamer-reveal-\(getpid())")
    private var env = EnvironmentOverride()
    override func setUp() { OwnerStateGuard.install(); env.set("FLASHTEX_V3_CACHE", Self.cache.path) }
    override func tearDown() { env.restore(); try? FileManager.default.removeItem(at: Self.cache) }

    /// pgf's offset for invisible material, in sp.
    static let away = Int32((2000 * DL3.spPerBp).rounded())

    /// EngineV3GlyphIndexTests' page 0 (spans 1, 2, … of 40 glyphs each,
    /// columns 0…39), with span 1's glyphs from column 20 on and all of
    /// span 2's drawn where pgf draws a covered overlay.
    static func page() -> DL3PreparedPage {
        var p = EngineV3GlyphIndexTests.page(0, spanBase: 1)
        var span: UInt32 = 0
        p.page.items = p.page.items.map { (it: DL3Item) -> DL3Item in
            switch it {
            case .span(let s):
                span = s
                return it
            case .glyph(let f, let code, let x, let y, let col) where (span == 1 && col >= 20) || span == 2:
                return .glyph(font: f, code: code, x: x + away, y: y - away, col: col)
            default:
                return it
            }
        }
        return p
    }

    func session() -> EngineV3Session {
        let s = EngineV3Session(smoothFonts: false)
        s.handle(.page(Self.page(), compileID: 1, timing: .init(), image: nil))
        return s
    }

    func testTheFixturePageHasALineWithGlyphsOffThePage() throws {
        let ix = DL3SourceIndex(Self.page())
        XCTAssertGreaterThan(ix.bounds.height, 0)
        let line = ix.glyphs.filter { $0.span == 1 }
        XCTAssertEqual(line.count, 40)
        XCTAssertEqual(line.filter { ix.onPage($0) }.count, 20)
        // What forward search answered before: a box far above the page.
        let all = try XCTUnwrap(DL3SourceIndex.box(line))
        XCTAssertLessThan(all.minY, -1000)
        XCTAssertGreaterThan(all.height, 1900)
    }

    /// The line's target is the box of the glyphs the page shows.
    func testForwardSearchBoxesOnlyTheGlyphsOnThePage() throws {
        let s = session()
        let ix = try XCTUnwrap(s.sourceIndex(page: 0))
        let shown = ix.glyphs.filter { $0.span == 1 && $0.col < 20 }
        XCTAssertEqual(shown.count, 20)
        let place = try XCTUnwrap(s.place(spans: [1], col: nil))
        XCTAssertEqual(place.page, 0)
        XCTAssertEqual(place.rect, DL3SourceIndex.box(shown))
        XCTAssertTrue(place.rect.intersects(ix.bounds))
        XCTAssertLessThan(place.rect.height, ix.bounds.height)
        XCTAssertEqual(ix.glyphs(of: [1]).count, 20)
    }

    /// A column whose glyph is drawn off the page picks the last shown
    /// glyph before it.
    func testAColumnPicksAGlyphOnThePage() throws {
        let s = session()
        let ix = try XCTUnwrap(s.sourceIndex(page: 0))
        let place = try XCTUnwrap(s.place(spans: [1], col: 30))
        let g19 = try XCTUnwrap(ix.glyphs.first { $0.span == 1 && $0.col == 19 })
        XCTAssertEqual(place.rect, g19.cell)
        XCTAssertEqual(s.place(spans: [1], col: 5)?.rect, ix.glyphs.first { $0.span == 1 && $0.col == 5 }?.cell)
    }

    /// A line drawn only off the page (a covered overlay on its first
    /// slide) still maps to that page, as SyncTeX's does, and its target is
    /// the page.
    func testALineDrawnOnlyOffThePageTargetsThePage() throws {
        let s = session()
        let ix = try XCTUnwrap(s.sourceIndex(page: 0))
        XCTAssertEqual(ix.glyphs(of: [2]).count, 40)
        XCTAssertEqual(s.place(spans: [2], col: nil), EngineV3Place(page: 0, rect: ix.bounds))
        XCTAssertEqual(s.place(spans: [2], col: 7), EngineV3Place(page: 0, rect: ix.bounds))
        // A line on the page is unchanged.
        let three = ix.glyphs.filter { $0.span == 3 }
        XCTAssertEqual(s.place(spans: [3], col: nil)?.rect, DL3SourceIndex.box(three))
    }
}

/// #2800: an explicit reveal (⌘⇧J, a link) on a page the pane can hold
/// whole shows that page, centred; otherwise the comfort-band rule.
@MainActor
final class RevealTopTests: XCTestCase {
    /// Slides 300 pt tall, 10 pt apart, in a pane 800 pt tall.
    func slide(_ i: Int) -> CGRect { CGRect(x: 0, y: CGFloat(i) * 310, width: 400, height: 300) }
    let content: CGFloat = 20 * 310
    func pane(top: CGFloat, height: CGFloat = 800) -> CGRect { CGRect(x: 0, y: top, width: 400, height: height) }

    func testAnExplicitRevealShowsTheWholeSlideCentred() throws {
        // The slide's title line, five slides below: the comfort-band rule
        // left the rest of the slide below the pane's edge.
        let page = slide(5)
        let title = CGRect(x: 20, y: page.minY + 10, width: 200, height: 15)
        let visible = pane(top: 0)
        let old = try XCTUnwrap(CaretFollow.revealTop(rect: title, page: page, visible: visible, contentHeight: content, explicit: false))
        XCTAssertGreaterThan(page.maxY, old + visible.height, "the slide's bottom was cut off")
        let y = try XCTUnwrap(CaretFollow.revealTop(rect: title, page: page, visible: visible, contentHeight: content, explicit: true))
        XCTAssertEqual(y, page.midY - visible.height / 2)
        XCTAssertGreaterThanOrEqual(page.minY, y)
        XCTAssertLessThanOrEqual(page.maxY, y + visible.height)
        // From below, the same.
        XCTAssertEqual(CaretFollow.revealTop(rect: title, page: page, visible: pane(top: 4000), contentHeight: content, explicit: true), y)
    }

    func testAnExplicitRevealOfASlideInViewDoesNotScroll() {
        let page = slide(5)
        // The whole slide in view, its title within the edge margin.
        let visible = pane(top: page.minY - 2)
        let title = CGRect(x: 20, y: page.minY + 2, width: 200, height: 15)
        XCTAssertNil(CaretFollow.revealTop(rect: title, page: page, visible: visible, contentHeight: content, explicit: true))
        XCTAssertNotNil(CaretFollow.revealTop(rect: title, page: page, visible: visible, contentHeight: content, explicit: false))
    }

    func testAPageTallerThanThePaneKeepsTheComfortBandRule() {
        // A text page at fit width: taller than the pane.
        let page = CGRect(x: 0, y: 1000, width: 400, height: 1100)
        let line = CGRect(x: 20, y: 1900, width: 200, height: 12)
        for top: CGFloat in [0, 1000, 3000] {
            XCTAssertEqual(CaretFollow.revealTop(rect: line, page: page, visible: pane(top: top), contentHeight: 6000, explicit: true),
                           CaretFollow.revealTop(rect: line, page: page, visible: pane(top: top), contentHeight: 6000, explicit: false), "top \(top)")
        }
        // In view: no scroll.
        XCTAssertNil(CaretFollow.revealTop(rect: line, page: page, visible: pane(top: 1500), contentHeight: 6000, explicit: true))
    }

    func testTheCentredSlideStaysInsideTheDocument() {
        XCTAssertEqual(CaretFollow.revealTop(rect: slide(0), page: slide(0), visible: pane(top: 3000), contentHeight: content, explicit: true), 0)
        XCTAssertEqual(CaretFollow.revealTop(rect: slide(19), page: slide(19), visible: pane(top: 0), contentHeight: content, explicit: true),
                       content - 800)
    }
}
