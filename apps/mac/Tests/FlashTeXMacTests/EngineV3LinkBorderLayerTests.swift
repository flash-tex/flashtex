import AppKit
import QuartzCore
import XCTest
@testable import FlashTeXDisplayListV3
import FlashTeXPreviewV3
@testable import FlashTeXMac

/// The preview's link borders (display-list-v3 §4.5 LINK_BORDERS; hyperref's
/// boxes): shape layers over the page view's bitmap, one per pen, in the
/// view's points at any size, rebuilt when a border changes though the
/// page's content hash did not, and gone when the page has none.
@MainActor
final class EngineV3LinkBorderLayerTests: XCTestCase {
    final class FlippedHolder: NSView { override var isFlipped: Bool { true } }

    static let sp = EngineV3Links.spPerBP

    /// A 200 × 100 bp page with a red, a red and a cyan link border.
    func page(colors: [[Double]] = [[1, 0, 0], [1, 0, 0], [0, 1, 1]]) -> DL3Page {
        var p = DL3Page(kind: .page, index: 0)
        p.box = [0, 0, 200, 100]
        p.hash = Array(repeating: 7, count: 32)
        let rects: [[Double]] = [[10, 10, 50, 30], [60, 10, 100, 30], [110, 10, 190, 30]]
        p.links = rects.map {
            DL3Link(rect: $0.map { Int32(($0 * Self.sp).rounded()) }, span: 0, kind: 4, file: [], data: Array("https://a.org/".utf8))
        }
        p.linkBorders = colors.map { DL3LinkBorder(width: 1, style: DL3LinkBorder.solid, dash: [], color: $0) }
        return p
    }

    func shapes(_ v: EngineV3PageView) -> [CAShapeLayer] { (v.linkBorders.sublayers ?? []).compactMap { $0 as? CAShapeLayer } }

    func testBordersAreShapeLayersOverThePageInItsPoints() throws {
        let holder = FlippedHolder(frame: CGRect(x: 0, y: 0, width: 400, height: 200))
        let v = EngineV3PageView(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
        holder.addSubview(v)
        defer { v.tiles.removeAll() }
        v.showLinkBorders(page(), appearance: .light)
        var s = shapes(v)
        XCTAssertEqual(s.count, 2, "one layer per pen: red (two links) and cyan")
        XCTAssertTrue(v.linkBorders.masksToBounds, "clipped to the page")
        XCTAssertGreaterThan(v.linkBorders.zPosition, v.tiles.container.zPosition, "over the bitmap and its tiles")
        let red = try XCTUnwrap(s.first?.path?.boundingBoxOfPath)
        // the two red boxes, half a width (0.5 bp) in, y down (a flipped superview)
        XCTAssertEqual(red.minX, 10.5, accuracy: 1e-3); XCTAssertEqual(red.maxX, 99.5, accuracy: 1e-3)
        XCTAssertEqual(red.minY, 10.5, accuracy: 1e-3); XCTAssertEqual(red.maxY, 29.5, accuracy: 1e-3)
        XCTAssertEqual(s.first?.lineWidth, 1)
        XCTAssertNil(s.first?.fillColor)
        XCTAssertEqual(s.first?.strokeColor?.components, [1, 0, 0, 1])

        // Zoomed to twice the size: the paths and widths scale with it.
        v.setFrameSize(CGSize(width: 400, height: 200))
        s = shapes(v)
        let zoomed = try XCTUnwrap(s.first?.path?.boundingBoxOfPath)
        XCTAssertEqual(zoomed.minX, 21, accuracy: 1e-3); XCTAssertEqual(zoomed.maxY, 59, accuracy: 1e-3)
        XCTAssertEqual(s.first?.lineWidth, 2)
        XCTAssertEqual(v.linkBorders.frame, v.bounds)

        // Dark: the colour darkened as the page's own are.
        v.showLinkBorders(page(), appearance: .dark)
        let d = DL3Appearance.darken(r: 1, g: 0, b: 0)
        let dark = try XCTUnwrap(shapes(v).first?.strokeColor?.converted(to: CGColorSpace(name: CGColorSpace.sRGB)!, intent: .defaultIntent, options: nil)?.components)
        XCTAssertEqual(Double(dark[0]), d.0, accuracy: 1e-6); XCTAssertEqual(Double(dark[2]), d.2, accuracy: 1e-6)
    }

    /// A `linkbordercolor` edit changes the borders and nothing the content
    /// hash covers: the same page with a new colour is shown in it at once;
    /// the same page again leaves the layers as they are; a page without
    /// borders (or none held) clears them.
    func testANewBorderColourIsShownAndAPageWithoutBordersClearsThem() throws {
        let holder = FlippedHolder(frame: CGRect(x: 0, y: 0, width: 400, height: 200))
        let v = EngineV3PageView(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
        holder.addSubview(v)
        defer { v.tiles.removeAll() }
        v.showLinkBorders(page(), appearance: .light)
        let first = shapes(v)
        v.showLinkBorders(page(), appearance: .light)
        XCTAssertTrue(shapes(v).elementsEqual(first, by: ===), "unchanged: the same layers")
        let blue = page(colors: [[0, 0, 1], [1, 0, 0], [0, 1, 1]])
        XCTAssertEqual(blue.hash, page().hash)
        v.showLinkBorders(blue, appearance: .light)
        XCTAssertEqual(shapes(v).count, 3)
        XCTAssertEqual(shapes(v).first?.strokeColor?.components, [0, 0, 1, 1], "the first link's new colour")
        var none = page()
        none.linkBorders = []
        v.showLinkBorders(none, appearance: .light)
        XCTAssertEqual(shapes(v).count, 0)
        v.showLinkBorders(page(), appearance: .light)
        v.showLinkBorders(nil, appearance: .light)
        XCTAssertEqual(shapes(v).count, 0, "no page held")
    }
}
