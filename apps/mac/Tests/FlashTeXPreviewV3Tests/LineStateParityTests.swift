import CoreGraphics
import CoreText
import Foundation
import XCTest
@testable import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// LINE_STATE (display-list-v3 §11.4): outlined text (text render mode 1
/// or 2) stroked with a pen that is not a new graphics state's, as
/// bookcover's titles are (`q 1 j 1 J 1 Tr 1.99252 w` under a 2.04861
/// scale). The page drawn from the display list (the pen in stream space,
/// width times the CTM's scale) must match Core Graphics' rendering of the
/// PDF that strokes the same glyphs under the CTM, pixel for pixel.
final class LineStateParityTests: XCTestCase {
    struct Case {
        var scale = 2.04861
        /// Turned a quarter (bookcover's spine: `0 -1 1 0 0 0 cm`).
        var quarter = false
        var pen = DL3Stroke(width: 1.99252, cap: 1, join: 1, miter: 10, dash: [], phase: 0)
        var mode: UInt8 = 1
    }

    static let size = 12.0, pageSize = CGSize(width: 260, height: 90)

    func assertSame(_ c: Case, _ what: String) throws {
        let font = try DL3RenderFont.load(GlyphIdFontTests.nativeFont(try GlyphIdFontTests.lmRoman())).get()
        let cg = try XCTUnwrap(font.cgFont)
        let ids = GlyphIdFontTests.glyphIds("Book", in: cg)
        // The CTM: a similarity (scale, maybe turned) placing the text.
        let ctm = c.quarter ? CGAffineTransform(a: 0, b: -c.scale, c: c.scale, d: 0, tx: 40, ty: 80)
            : CGAffineTransform(a: c.scale, b: 0, c: 0, d: c.scale, tx: 20, ty: 25)
        var placed: [(CGGlyph, CGPoint)] = []
        var x = 0.0
        for g in ids {
            var gg = g, adv: Int32 = 0
            _ = cg.getGlyphAdvances(glyphs: &gg, count: 1, advances: &adv)
            placed.append((g, CGPoint(x: x, y: 0)))
            x += Double(adv) / 1000 * Self.size
        }
        // The reference: a PDF stroking the glyphs under the CTM.
        let data = NSMutableData()
        var box = CGRect(origin: .zero, size: Self.pageSize)
        let ctx = CGContext(consumer: CGDataConsumer(data: data as CFMutableData)!, mediaBox: &box, nil)!
        ctx.beginPDFPage(nil)
        ctx.concatenate(ctm)
        DL3Renderer.setPen(c.pen, in: ctx)
        ctx.setTextDrawingMode(DL3Renderer.mode(c.mode))
        ctx.setFont(cg); ctx.setFontSize(1)
        for (g, p) in placed {
            ctx.textMatrix = CGAffineTransform(a: Self.size, b: 0, c: 0, d: Self.size, tx: p.x, ty: p.y)
            ctx.showGlyphs([g], at: [.zero])
        }
        ctx.endPDFPage()
        ctx.closePDF()
        let pdf = try XCTUnwrap(CGPDFDocument(CGDataProvider(data: data as CFData)!)?.page(at: 1))
        // The display list: the glyph matrix and the origins in stream space,
        // the pen times the scale (the engine's `glyph_pen`).
        let s = (ctm.a * ctm.a + ctm.b * ctm.b).squareRoot()
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, Self.pageSize.width, Self.pageSize.height]
        let gm = CGAffineTransform(a: Self.size, b: 0, c: 0, d: Self.size, tx: 0, ty: 0).concatenating(ctm)
        page.matrices = [DL3Matrix(a: gm.a, b: gm.b, c: gm.c, d: gm.d, e: 0, f: 0)]
        var pen = c.pen
        pen.width *= s
        pen.dash = pen.dash.map { $0 * s }
        pen.phase *= s
        page.items = [.textRender(c.mode), .lineState(pen), .matrix(1)]
        for (g, p) in placed {
            let o = p.applying(ctm)
            page.origins.append(DL3Origin(x: o.x, y: o.y))
            page.items.append(.glyph(font: 1, code: UInt16(g), x: Int32((o.x * DL3.spPerBp).rounded()),
                                     y: Int32(((Self.pageSize.height - o.y) * DL3.spPerBp).rounded()), col: 0xFFFF))
        }
        let prepared = DL3PreparedPage(page: page, fonts: [1: font], images: [:])
        for sc in [1.0, 2.0, 2.86, 4.0] {
            let a = try XCTUnwrap(DL3Renderer.rasterize(prepared, scale: sc))
            let b = try XCTUnwrap(DL3Renderer.rasterize(pdfPage: pdf, scale: sc))
            let d = DL3Parity.diff(DL3Parity.rgba(a), DL3Parity.rgba(b))
            XCTAssertEqual(d.pixels, 0, "\(what) at \(sc) px/pt: \(d.pixels) px differ (max delta \(d.maxDelta))")
        }
    }

    func testOutlinedTextWithARoundPenMatchesThePDF() throws {
        try assertSame(Case(), "bookcover's pen")
        try assertSame(Case(mode: 2), "filled and stroked")
        try assertSame(Case(scale: 1, pen: DL3Stroke(width: 0.4, cap: 0, join: 2, miter: 10, dash: [], phase: 0)), "thin, bevel")
        try assertSame(Case(scale: 1.5, pen: DL3Stroke(width: 0.6, cap: 0, join: 0, miter: 3, dash: [], phase: 0)), "miter limit 3")
        try assertSame(Case(scale: 1, quarter: true), "a quarter turn")
        try assertSame(Case(scale: 1.3, quarter: true, mode: 2), "a quarter turn, scaled, filled too")
    }

    func testLineStateItemDecodes() throws {
        var bytes: [UInt8] = [0x13]
        bytes += withUnsafeBytes(of: 4.5.bitPattern.littleEndian, Array.init)
        bytes += [1, 2]
        bytes += withUnsafeBytes(of: 10.0.bitPattern.littleEndian, Array.init)
        bytes += [1, 0]
        bytes += withUnsafeBytes(of: 2.0.bitPattern.littleEndian, Array.init)
        bytes += withUnsafeBytes(of: 0.5.bitPattern.littleEndian, Array.init)
        var r = DL3Reader(bytes)
        XCTAssertEqual(try DL3Page.decodeItems(&r), [.lineState(DL3Stroke(width: 4.5, cap: 1, join: 2, miter: 10, dash: [2], phase: 0.5))])
    }

    /// IMAGE_LINE_STATE (0x17, `image-state`, spec §5.2) has LINE_STATE's
    /// operands but is an item of its own: the line state an included PDF
    /// page starts from, in user space, not the glyphs' stream-space pen.
    func testImageLineStateItemDecodesApart() throws {
        var bytes: [UInt8] = []
        for op: UInt8 in [0x13, 0x17] {
            bytes.append(op)
            bytes += withUnsafeBytes(of: 4.5.bitPattern.littleEndian, Array.init)
            bytes += [1, 2]
            bytes += withUnsafeBytes(of: 10.0.bitPattern.littleEndian, Array.init)
            bytes += [1, 0]
            bytes += withUnsafeBytes(of: 2.0.bitPattern.littleEndian, Array.init)
            bytes += withUnsafeBytes(of: 0.5.bitPattern.littleEndian, Array.init)
        }
        var r = DL3Reader(bytes)
        let pen = DL3Stroke(width: 4.5, cap: 1, join: 2, miter: 10, dash: [2], phase: 0.5)
        XCTAssertEqual(try DL3Page.decodeItems(&r), [.lineState(pen), .imageLineState(pen)])
    }
}
