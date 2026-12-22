import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// A stroke of width 0 (`0 w`, PDF 8.4.3.2: the thinnest line the device
/// can render) is a PATH whose pen has width 0. Core Graphics draws it one
/// device pixel wide in a PDF, and draws nothing for a context's line width
/// of 0: microtype-show's grey baselines under each glyph went missing. The
/// renderer must match Core Graphics' rendering of the PDF pixel for pixel.
/// No host is needed: the reference PDF is made here.
final class HairlineParityTests: XCTestCase {
    static let size = CGSize(width: 140, height: 90)

    struct Case {
        /// The `cm` the lines are drawn under (microtype-show's `2 0 0 2 0 0 cm`).
        var m = CGAffineTransform(a: 2, b: 0, c: 0, d: 2, tx: 0, ty: 0)
        var color: [Double] = [0.6]
        var dash: [Double] = []
        var cap: UInt8 = 0
        /// Filled too (`B`): the fill, then the hairline over it.
        var fill = false
    }

    static let segs: [DL3Seg] = [.move(5, 5.15), .line(50, 5.15), .move(5, 10.385), .line(52.3, 10.385),
                                 .move(15.2, 12.5), .line(15.2, 27.5), .move(6, 15), .line(45, 26),
                                 .move(30, 30), .curve(40, 42, 55, 38, 60, 31)]
    static let box: [DL3Seg] = [.move(52, 6), .line(66, 6), .line(66, 20), .line(52, 20), .close]

    static func ops(_ segs: [DL3Seg]) -> String {
        segs.map {
            switch $0 {
            case .move(let x, let y): "\(x) \(y) m"
            case .line(let x, let y): "\(x) \(y) l"
            case .curve(let a, let b, let d, let e, let f, let g): "\(a) \(b) \(d) \(e) \(f) \(g) c"
            case .close: "h"
            }
        }.joined(separator: " ")
    }

    static func pdf(_ c: Case) -> CGPDFPage {
        let col = c.color.map { "\($0)" }.joined(separator: " ") + [" ", " G", "", " RG", " K"][c.color.count]
        let m = c.m
        var content = "0 0 1 rg 0 0 10 10 re f q \(m.a) \(m.b) \(m.c) \(m.d) \(m.tx) \(m.ty) cm \(col) 0.2 0.8 0.3 rg"
        content += " [\(c.dash.map { "\($0)" }.joined(separator: " "))] 0 d \(c.cap) J 0 w \(ops(segs)) S"
        content += " \(ops(box)) \(c.fill ? "B" : "S") Q"
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(size.width) \(size.height)] /Contents 4 0 R /Resources << >> >>",
            "<< /Length \(content.utf8.count) >>\nstream\n\(content)\nendstream",
        ]
        var out = "%PDF-1.4\n"
        var offsets: [Int] = []
        for (i, o) in objects.enumerated() {
            offsets.append(out.utf8.count)
            out += "\(i + 1) 0 obj\n\(o)\nendobj\n"
        }
        let x = out.utf8.count
        out += "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        for o in offsets { out += String(format: "%010d 00000 n \n", o) }
        out += "trailer\n<< /Size \(objects.count + 1) /Root 1 0 R >>\nstartxref\n\(x)\n%%EOF\n"
        let doc = DL3Renderer.openPDF(data: Data(out.utf8))!
        return DL3Renderer.page(of: doc, at: 1)!
    }

    static func prepared(_ c: Case) -> DL3PreparedPage {
        let m = c.m
        let pen = DL3Stroke(width: 0, cap: c.cap, join: 0, miter: 10, dash: c.dash, phase: 0)
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, size.width, size.height]
        page.matrices = [DL3Matrix(a: m.a, b: m.b, c: m.c, d: m.d, e: m.tx, f: m.ty)]
        page.paths = [DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil,
                              segs: [.move(0, 0), .line(10, 0), .line(10, 10), .line(0, 10), .close]),
                      DL3Path(paint: DL3Path.Paint.stroke, matrix: 1, stroke: pen, segs: segs),
                      DL3Path(paint: DL3Path.Paint.stroke | (c.fill ? DL3Path.Paint.fill : 0), matrix: 1, stroke: pen, segs: box)]
        page.items = [.fillColor([0, 0, 1]), .path(0), .save, .strokeColor(c.color), .fillColor([0.2, 0.8, 0.3]),
                      .path(1), .path(2), .restore]
        return DL3PreparedPage(page: page, fonts: [:], images: [:])
    }

    func assertSame(_ c: Case, _ what: String) throws {
        let pdf = Self.pdf(c)
        let mine = Self.prepared(c)
        for s in [1.0, 2.0, 2.86, 4.0] {
            let a = try XCTUnwrap(DL3Renderer.rasterize(mine, scale: s))
            let b = try XCTUnwrap(DL3Renderer.rasterize(pdfPage: pdf, scale: s))
            let d = DL3Parity.diff(DL3Parity.rgba(a), DL3Parity.rgba(b))
            XCTAssertEqual(d.pixels, 0, "\(what) at \(s) px/pt: \(d.pixels) px differ (max delta \(d.maxDelta))")
        }
    }

    func testAZeroWidthStrokeMatchesThePDF() throws {
        try assertSame(Case(), "microtype-show's grey hairlines")
        try assertSame(Case(m: .identity, color: [0.1, 0.2, 0.9]), "RGB, unscaled")
        try assertSame(Case(m: CGAffineTransform(a: 1.3, b: 0.4, c: -0.4, d: 1.3, tx: 7.5, ty: 3.25), color: [0, 0.5, 1, 0.1]),
                       "CMYK, turned")
        try assertSame(Case(dash: [3, 2], cap: 1, fill: true), "dashed, round caps, over a fill")
    }
}
