import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// The borders PDF viewers draw round links (display-list-v3 §4.5
/// LINK_BORDERS; hyperref's boxes): inside the link's rectangle, the stroke
/// half its width in, turned with the page, in the PDF's colour or, dark,
/// that colour as the page's own are darkened; and drawn over the page,
/// never into its raster, which stays the parity gate's.
final class LinkBorderTests: XCTestCase {
    static var repoRoot: URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    }

    static let sp = DL3.spPerBp

    /// A `w × h` bp page turned `q` quarter turns, with these links and borders.
    func page(width w: Double = 200, height h: Double = 100, quarterTurns q: Int = 0,
              links: [(rect: [Double], border: DL3LinkBorder)]) -> DL3Page {
        var p = DL3Page(kind: .page, index: 0)
        p.box = [0, 0, w, h]
        p.width = Int32((w * Self.sp).rounded()); p.height = Int32((h * Self.sp).rounded())
        p.hash = Array(repeating: 7, count: 32)
        p.flags = UInt32(q) << 4
        p.links = links.map {
            DL3Link(rect: $0.rect.map { Int32(($0 * Self.sp).rounded()) }, span: 0, kind: 4, file: [], data: Array("https://a.org/".utf8))
        }
        p.linkBorders = links.map(\.border)
        return p
    }

    func border(_ width: Double, _ color: [Double], style: UInt8 = DL3LinkBorder.solid, dash: [Double] = []) -> DL3LinkBorder {
        DL3LinkBorder(width: width, style: style, dash: dash, color: color)
    }

    func assertRect(_ s: DL3LinkBorders.Stroke.Shape, _ want: CGRect, _ message: String, file: StaticString = #filePath, line: UInt = #line) {
        guard case .rect(let r) = s else { return XCTFail("\(message): \(s) is not a rectangle", file: file, line: line) }
        for (a, b) in [(r.minX, want.minX), (r.minY, want.minY), (r.maxX, want.maxX), (r.maxY, want.maxY)] {
            XCTAssertEqual(a, b, accuracy: 1e-4, "\(message): \(r) is not \(want)", file: file, line: line)
        }
    }

    /// Solid: the rectangle half a width in; underline: the bottom edge,
    /// half a width up; dashed: its dash array; not drawn (width 0, no
    /// colour): nothing.
    func testStrokesSitHalfAWidthInsideTheLink() {
        let p = page(links: [
            ([10, 20, 60, 40], border(2, [1, 0, 0])),
            ([80, 20, 150, 40], border(1, [0, 0, 1], style: DL3LinkBorder.underline)),
            ([10, 50, 60, 70], border(1, [0.5], style: DL3LinkBorder.dashed, dash: [3, 1])),
            ([80, 50, 150, 70], border(0, [0])),
            ([10, 80, 60, 95], border(1, [])),
            ([80, 80, 150, 95], border(1, [0, 0, 0, 1], style: DL3LinkBorder.beveled)),
        ])
        let s = DL3LinkBorders.strokes(p)
        XCTAssertEqual(s.count, 4, "the 0-width and transparent borders are not drawn")
        assertRect(s[0].shape, CGRect(x: 11, y: 21, width: 48, height: 18), "solid")
        XCTAssertEqual(s[0].width, 2); XCTAssertEqual(s[0].color, [1, 0, 0]); XCTAssertEqual(s[0].dash, [])
        guard case .line(let a, let b) = s[1].shape else { return XCTFail("underline: \(s[1].shape)") }
        XCTAssertEqual(a.x, 80, accuracy: 1e-4); XCTAssertEqual(b.x, 150, accuracy: 1e-4)
        XCTAssertEqual(a.y, 39.5, accuracy: 1e-4); XCTAssertEqual(b.y, 39.5, accuracy: 1e-4)
        assertRect(s[2].shape, CGRect(x: 10.5, y: 50.5, width: 49, height: 19), "dashed")
        XCTAssertEqual(s[2].dash, [3, 1])
        assertRect(s[3].shape, CGRect(x: 80.5, y: 80.5, width: 69, height: 14), "beveled, drawn solid")
        XCTAssertEqual(s[3].dash, [])
        XCTAssertEqual(s[3].color, [0, 0, 0, 1])

        var without = p
        without.linkBorders = []
        XCTAssertEqual(DL3LinkBorders.strokes(without), [], "a page without LINK_BORDERS draws none")
        var short = p
        short.linkBorders.removeLast()
        XCTAssertEqual(DL3LinkBorders.strokes(short), [], "a count other than the links' (refused by the decoder) draws none")
    }

    /// `/Rotate 90`: the border turns with the page, as the link's click
    /// target does (`DL3Renderer.shownTurn`): on a 100 × 60 bp page turned
    /// clockwise, (x, y) is shown at (60 - y, x).
    func testARotatedPageTurnsItsBorders() {
        let p = page(width: 100, height: 60, quarterTurns: 1, links: [([10, 5, 30, 15], border(2, [1, 0, 0]))])
        let s = DL3LinkBorders.strokes(p)
        XCTAssertEqual(s.count, 1)
        // inset: (11, 6) – (29, 14); turned: x 60 - 14 ... 60 - 6, y 11 ... 29
        assertRect(s[0].shape, CGRect(x: 46, y: 11, width: 8, height: 18), "turned")
        let half = page(width: 100, height: 60, quarterTurns: 2, links: [([10, 5, 30, 15], border(2, [1, 0, 0]))])
        assertRect(DL3LinkBorders.strokes(half)[0].shape, CGRect(x: 71, y: 46, width: 18, height: 8), "upside down")
    }

    func rgba(_ img: CGImage) -> [UInt8] { DL3Parity.rgba(img) }

    func pixel(_ px: [UInt8], _ img: CGImage, x: Int, y: Int) -> [Int] {
        let i = (y * img.width + x) * 4
        return px[i ..< i + 4].map { Int($0) }
    }

    /// Drawn where it is and in its colour: a 2 bp red box round
    /// (10, 10) – (50, 30) covers x 10–12 bp of its left edge, the inside
    /// and outside are the page; dark, the red is the page's red darkened
    /// (`DL3Appearance.darken`), on the dark ground.
    func testTheBoxIsDrawnWhereItIsInItsColourLightAndDark() throws {
        let p = page(width: 100, height: 60, links: [([10, 10, 50, 30], border(2, [1, 0, 0]))])
        let scale = 2.0
        for look in [DL3Appearance.light, .dark] {
            let ctx = try XCTUnwrap(DL3Renderer.bitmapContext(widthPt: 100, heightPt: 60, scale: scale, background: look.background))
            DL3LinkBorders.draw(p, in: ctx, appearance: look)
            let img = try XCTUnwrap(ctx.makeImage())
            let blank = try XCTUnwrap(DL3Renderer.bitmapContext(widthPt: 100, heightPt: 60, scale: scale, background: look.background)?.makeImage())
            let px = rgba(img), ground = pixel(rgba(blank), blank, x: 0, y: 0)
            func at(_ x: Double, _ y: Double) -> [Int] { pixel(px, img, x: Int(x * scale), y: Int(y * scale)) }
            // The colour as this context paints it: a fill of the same CGColor.
            let swatch = try XCTUnwrap(DL3Renderer.bitmapContext(widthPt: 1, heightPt: 1, scale: 1, background: look.background))
            swatch.setFillColor(DL3LinkBorders.color([1, 0, 0], appearance: look))
            swatch.fill(CGRect(x: 0, y: 0, width: 1, height: 1))
            let swatchImage = try XCTUnwrap(swatch.makeImage())
            let want = pixel(rgba(swatchImage), swatchImage, x: 0, y: 0)
            if look == .dark {
                let d = DL3Appearance.darken(r: 1, g: 0, b: 0)
                let srgb = [d.0, d.1, d.2].map { Int(($0 * 255).rounded()) } + [255]
                XCTAssertTrue(zip(want, srgb).allSatisfy { abs($0 - $1) <= 1 }, "dark: the red darkened, \(want) vs \(srgb)")
            } else {
                XCTAssertGreaterThan(want[0], 200); XCTAssertLessThan(want[1], 60); XCTAssertLessThan(want[2], 60)
            }
            for (x, y, name) in [(11.0, 20.0, "left edge"), (48.75, 20.0, "right edge"), (30.0, 10.25, "top edge"), (30.0, 29.25, "bottom edge")] {
                let got = at(x, y)
                XCTAssertTrue(zip(got, want).allSatisfy { abs($0 - $1) <= 2 }, "\(look) \(name) at (\(x), \(y)): \(got), want \(want)")
            }
            for (x, y, name) in [(30.0, 20.0, "inside"), (9.25, 20.0, "left of the link"), (30.0, 31.0, "below the link"), (12.5, 20.0, "inside the stroke")] {
                XCTAssertEqual(at(x, y), ground, "\(look) \(name) is the page")
            }
        }
        // Light is the PDF's colour exactly.
        XCTAssertEqual(DL3LinkBorders.color([1, 0, 0], appearance: .light).components, [1, 0, 0, 1])
        XCTAssertEqual(DL3LinkBorders.color([0.5], appearance: .light).components, [0.5, 1])
    }

    /// The raster is the page's, borders or not: `Fixtures/link-borders.dl3`
    /// (hyperref's boxes on page 1, a `\pdfannot` and a `\pdfstartlink` on
    /// page 2) is drawn the same with its LINK_BORDERS and without them, in
    /// both appearances, so the preview-parity gate (against Core Graphics'
    /// `drawPDFPage`, which draws no annotations) cannot move.
    func testTheRasterIsTheSameWithOrWithoutBorders() throws {
        let url = Self.repoRoot.appendingPathComponent("apps/mac/Tests/FlashTeXDisplayListV3Tests/Fixtures/link-borders.dl3")
        let doc = try DL3Document(frames: Array(try Data(contentsOf: url)))
        let pages = doc.orderedPages
        XCTAssertEqual(pages.count, 3)
        XCTAssertEqual(pages.map { $0.page.linkBorders.count }, [5, 2, 0])
        XCTAssertEqual(DL3LinkBorders.strokes(pages[0].page).count, 5)
        for prepared in pages {
            var bare = prepared
            bare.page.linkBorders = []
            for look in [DL3Appearance.light, .dark] {
                let a = try XCTUnwrap(DL3Renderer.rasterize(prepared, forms: doc.forms, scale: 2, appearance: look))
                let b = try XCTUnwrap(DL3Renderer.rasterize(bare, forms: doc.forms, scale: 2, appearance: look))
                XCTAssertEqual(DL3Parity.diff(rgba(a), rgba(b)).pixels, 0, "page \(prepared.page.index) \(look)")
            }
        }
    }
}
