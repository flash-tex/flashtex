import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// SHADING (display-list-v3 §4.8): pgf's shadings are forms whose stream is
/// `/Sh sh`, drawn by TikZ and beamer under any matrix. The renderer draws
/// the item from a one-page PDF of the dictionary, so it is Core Graphics'
/// rendering of the shading in the PDF, pixel for pixel. No host is needed:
/// the reference PDF is made here, with the dictionaries pgf writes.
final class ShadingParityTests: XCTestCase {
    // pgfsys-pdftex.def's horizontal (axial, stitched) and radial shadings.
    static let axial = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Domain [0.0 100.00128] /Coords [0 0 100.00128 0] /Function << /FunctionType 3 /Domain [0.0 100.00128] /Functions [ << /FunctionType 2 /Domain [0.0 100.00128] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> << /FunctionType 2 /Domain [0.0 100.00128] /C0 [0 0 1] /C1 [0 1 0] /N 1 >> ] /Bounds [ 50.00064] /Encode [0 1 0 1] >> /Extend [false false] >>"
    static let radial = "<< /ShadingType 3 /ColorSpace /DeviceCMYK /Domain [0 50] /Coords [30 30 0 50 50 50] /Function << /FunctionType 2 /Domain [0 50] /C0 [0 0 1 0] /C1 [1 0.5 0 0.2] /N 1 >> /Extend [true false] >>"

    static let size = CGSize(width: 362.835, height: 272.126)

    /// The PDF: forms 1 (axial, 100 × 30) and 2 (radial, 100 × 100), each
    /// `/Sh sh`, drawn with `m1` and `m2` as pdfTeX draws forms.
    static func pdf(_ m1: CGAffineTransform, _ m2: CGAffineTransform) -> CGPDFPage {
        func cm(_ m: CGAffineTransform) -> String { "\(m.a) \(m.b) \(m.c) \(m.d) \(m.tx) \(m.ty) cm" }
        let content = "0.4 w 1 0 0 rg q \(cm(m1)) /Fm1 Do Q q \(cm(m2)) /Fm2 Do Q"
        func stream(_ dict: String, _ s: String) -> String { "<< \(dict) /Length \(s.utf8.count) >>\nstream\n\(s)\nendstream" }
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(size.width) \(size.height)] /Contents 4 0 R /Resources << /XObject << /Fm1 5 0 R /Fm2 6 0 R >> >> >>",
            stream("", content),
            stream("/Type /XObject /Subtype /Form /BBox [0 0 100 30] /Resources << /Shading << /Sh \(axial) >> >>", "/Sh sh"),
            stream("/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /Shading << /Sh \(radial) >> >>", "/Sh sh"),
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

    static func form(_ index: UInt32, _ w: Double, _ h: Double, _ dict: String) -> DL3PreparedPage {
        var f = DL3Page(kind: .form, index: index)
        f.box = [0, 0, w, h]
        f.items = [.shading(matrix: 0, dict: Array(dict.utf8))]
        return DL3PreparedPage(page: f, fonts: [:], images: [:])
    }

    /// The display list: the same two FORMs, each one SHADING item.
    static func prepared(_ m1: CGAffineTransform, _ m2: CGAffineTransform) -> (DL3PreparedPage, [UInt32: DL3PreparedPage]) {
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, size.width, size.height]
        page.matrices = [m1, m2].map { DL3Matrix(a: $0.a, b: $0.b, c: $0.c, d: $0.d, e: $0.tx, f: $0.ty) }
        page.items = [.fillColor([1, 0, 0]), .save, .form(id: 1, matrix: 1), .restore, .save, .form(id: 2, matrix: 2), .restore]
        return (DL3PreparedPage(page: page, fonts: [:], images: [:]),
                [1: form(1, 100, 30, axial), 2: form(2, 100, 100, radial)])
    }

    static let scales = [1.0, 2.0, 2.860804497912274, 3.25, 4.25]

    func assertSame(_ m1: CGAffineTransform, _ m2: CGAffineTransform, _ what: String) throws {
        let pdf = Self.pdf(m1, m2)
        let (mine, forms) = Self.prepared(m1, m2)
        for s in Self.scales {
            let a = try XCTUnwrap(DL3Renderer.rasterize(mine, forms: forms, scale: s))
            let b = try XCTUnwrap(DL3Renderer.rasterize(pdfPage: pdf, scale: s))
            let d = DL3Parity.diff(DL3Parity.rgba(a), DL3Parity.rgba(b))
            XCTAssertEqual(d.pixels, 0, "\(what) at \(s) px/pt: \(d.pixels) px differ (max delta \(d.maxDelta))")
        }
    }

    func testPgfShadingsMatchThePDF() throws {
        try assertSame(CGAffineTransform(a: 1, b: 0, c: 0, d: 1, tx: 20.3, ty: 200.7),
                       CGAffineTransform(a: 1, b: 0, c: 0, d: 1, tx: 180.25, ty: 40.1), "upright")
        // TikZ's `shading angle`, a scaled ball, a mirrored bar.
        try assertSame(CGAffineTransform(a: 0.8192, b: 0.5736, c: -0.5736, d: 0.8192, tx: 60.5, ty: 120.25),
                       CGAffineTransform(a: 0.35, b: 0, c: 0, d: 0.35, tx: 250.125, ty: 200.5), "turned and scaled")
        try assertSame(CGAffineTransform(a: -1.5, b: 0, c: 0, d: 0.5, tx: 300, ty: 30),
                       CGAffineTransform(a: 1.2, b: 0.3, c: 0, d: 1.1, tx: 20, ty: 20), "mirrored and slanted")
    }

    /// The item decodes from the wire, and a dictionary that does not make
    /// a PDF draws nothing rather than failing the page.
    func testShadingItemDecodesAndABadOneDrawsNothing() throws {
        var w: [UInt8] = [0x14, 0, 0, 0, 0]
        let d = Array(Self.axial.utf8)
        withUnsafeBytes(of: UInt32(d.count).littleEndian) { w += $0 }
        w += d
        var r = DL3Reader(w)
        XCTAssertEqual(try DL3Page.decodeItems(&r), [.shading(matrix: 0, dict: d)])
        // A length past the section is refused.
        var bad = DL3Reader([0x14, 0, 0, 0, 0, 0xFF, 0, 0, 0, 0x3C])
        XCTAssertThrowsError(try DL3Page.decodeItems(&bad))
        // A dictionary that is not a shading draws nothing (Core Graphics
        // skips the `sh`), and the page still draws.
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, 50, 50]
        page.items = [.shading(matrix: 0, dict: Array("<< /ShadingType 9 >>".utf8)), .fillColor([0, 0, 1])]
        let img = try XCTUnwrap(DL3Renderer.rasterize(DL3PreparedPage(page: page, fonts: [:], images: [:]), scale: 1))
        XCTAssertEqual(img.width, 50)
    }

    /// The item is drawn under its matrix inside the clip, outside a form too.
    func testAShadingOnAPageFillsItsClip() throws {
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, 100, 100]
        page.items = [.shading(matrix: 0, dict: Array(Self.axial.utf8))]
        let img = try XCTUnwrap(DL3Renderer.rasterize(DL3PreparedPage(page: page, fonts: [:], images: [:]), scale: 1))
        let px = DL3Parity.rgba(img), w = img.width
        // Left edge red, right edge green: the stitched function.
        XCTAssertGreaterThan(px[(50 * w + 1) * 4], 200)
        XCTAssertLessThan(px[(50 * w + 98) * 4], 30)
        XCTAssertGreaterThan(px[(50 * w + 98) * 4 + 1], 200)
    }
}
