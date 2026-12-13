import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// SOFT_MASK (display-list-v3 §4.10): pgf's fadings and beamer's shadows
/// set a luminosity `/SMask` whose group is a form drawing a grey shading.
/// The renderer's mask must match Core Graphics' rendering of the PDF pixel
/// for pixel. No host is needed: the reference PDF is made here.
final class SoftMaskParityTests: XCTestCase {
    static let grayAxial = "<< /ShadingType 2 /ColorSpace /DeviceGray /Domain [0 100] /Coords [0 0 100 0] /Function << /FunctionType 2 /Domain [0 100] /C0 [1] /C1 [0] /N 1 >> /Extend [false false] >>"
    static let size = CGSize(width: 200, height: 120)

    /// A page: red, then under `m` (`q m cm /m gs`, then `undo cm`) a blue
    /// rectangle `fill`, masked by the group (a form `/Sh sh` in a box
    /// `w` × `h`), then a black triangle.
    struct Case {
        var m: CGAffineTransform
        var undo = CGAffineTransform.identity
        var fill = CGRect(x: 0, y: 0, width: 100, height: 80)
        var w = 100.0, h = 100.0
    }

    static func pdf(_ c: Case) -> CGPDFPage {
        func stream(_ dict: String, _ s: String) -> String { "<< \(dict) /Length \(s.utf8.count) >>\nstream\n\(s)\nendstream" }
        func cm(_ m: CGAffineTransform) -> String { "\(m.a) \(m.b) \(m.c) \(m.d) \(m.tx) \(m.ty) cm" }
        let f = c.fill
        let content = "1 0 0 rg 0 0 200 120 re f q \(cm(c.m)) /m gs \(cm(c.undo)) 0 0 1 rg \(f.minX) \(f.minY) \(f.width) \(f.height) re f Q 0 g 150 5 m 190 5 l 190 30 l h f"
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(size.width) \(size.height)] /Contents 4 0 R /Resources << /ExtGState << /m << /SMask << /S /Luminosity /G 5 0 R >> >> >> >> >>",
            stream("", content),
            stream("/Type /XObject /Subtype /Form /BBox [0 0 \(c.w) \(c.h)] /Group << /S /Transparency /CS /DeviceGray >> /Resources << /Shading << /Sh \(grayAxial) >> >>", "/Sh sh"),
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

    static func rect(_ r: CGRect) -> [DL3Seg] {
        [.move(r.minX, r.minY), .line(r.maxX, r.minY), .line(r.maxX, r.maxY), .line(r.minX, r.maxY), .close]
    }

    /// The display list: the same, the mask a SOFT_MASK of FORM 1.
    static func prepared(_ c: Case) -> (DL3PreparedPage, [UInt32: DL3PreparedPage]) {
        func mat(_ m: CGAffineTransform) -> DL3Matrix { DL3Matrix(a: m.a, b: m.b, c: m.c, d: m.d, e: m.tx, f: m.ty) }
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, size.width, size.height]
        page.matrices = [mat(c.m), mat(c.undo.concatenating(c.m))]
        page.paths = [
            DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: rect(CGRect(x: 0, y: 0, width: 200, height: 120))),
            DL3Path(paint: DL3Path.Paint.fill, matrix: 2, stroke: nil, segs: rect(c.fill)),
            DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: [.move(150, 5), .line(190, 5), .line(190, 30), .close]),
        ]
        page.items = [.fillColor([1, 0, 0]), .path(0), .save, .softMask(form: 1, matrix: 1), .fillColor([0, 0, 1]), .path(1), .restore,
                      .fillColor([0, 0, 0]), .path(2)]
        var f = DL3Page(kind: .form, index: 1)
        f.box = [0, 0, c.w, c.h]
        f.items = [.shading(matrix: 0, dict: Array(grayAxial.utf8))]
        return (DL3PreparedPage(page: page, fonts: [:], images: [:]), [1: DL3PreparedPage(page: f, fonts: [:], images: [:])])
    }

    func assertSame(_ c: Case, _ what: String) throws {
        let pdf = Self.pdf(c)
        let (mine, forms) = Self.prepared(c)
        for s in [1.0, 2.0, 3.25, 4.0, 4.25] {
            let a = try XCTUnwrap(DL3Renderer.rasterize(mine, forms: forms, scale: s))
            let b = try XCTUnwrap(DL3Renderer.rasterize(pdfPage: pdf, scale: s))
            let d = DL3Parity.diff(DL3Parity.rgba(a), DL3Parity.rgba(b))
            XCTAssertEqual(d.pixels, 0, "\(what) at \(s) px/pt: \(d.pixels) px differ (max delta \(d.maxDelta))")
        }
    }

    func testAPgfFadingMatchesThePDF() throws {
        try assertSame(Case(m: CGAffineTransform(a: 1.5, b: 0, c: 0, d: 1, tx: 20.25, ty: 10.5)), "scaled")
        try assertSame(Case(m: CGAffineTransform(a: 1, b: 0, c: 0, d: 1, tx: 30, ty: 20)), "translated")
        // pgf moves to the group's corner for `gs` and back for the fill.
        try assertSame(Case(m: CGAffineTransform(translationX: 10, y: -10), undo: CGAffineTransform(translationX: -10, y: 10),
                            fill: CGRect(x: 10, y: 10, width: 100, height: 40)), "moved back")
    }

    /// Of a group wider or taller than the page, Core Graphics masks with
    /// no more than the page's width and height from the group's corner:
    /// beamer's headline shadow, a group twice the page's width placed left
    /// of it, masks nothing on the page.
    func testAGroupLargerThanThePageMasksNoMoreThanThePage() throws {
        let page = CGRect(x: -500, y: -500, width: 2000, height: 2000)
        try assertSame(Case(m: CGAffineTransform(translationX: -100, y: 10), fill: page, w: 725, h: 40), "wide, left of the page")
        try assertSame(Case(m: CGAffineTransform(translationX: -362.84, y: 10), undo: CGAffineTransform(translationX: 362.84, y: 0),
                            fill: CGRect(x: 0, y: -10, width: 200, height: 40), w: 725, h: 40), "beamer's headline")
        try assertSame(Case(m: CGAffineTransform(translationX: 10, y: -100), fill: page, w: 100, h: 300), "tall, below the page")
        try assertSame(Case(m: CGAffineTransform(a: 0.5, b: 0, c: 0, d: 0.5, tx: -50, ty: -50), fill: page, w: 300, h: 300), "scaled")
    }

    func testSoftMaskItemDecodes() throws {
        var r = DL3Reader([0x15, 7, 0, 0, 0, 2, 0, 0, 0])
        XCTAssertEqual(try DL3Page.decodeItems(&r), [.softMask(form: 7, matrix: 2)])
    }
}
