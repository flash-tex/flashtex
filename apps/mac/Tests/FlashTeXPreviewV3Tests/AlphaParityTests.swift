import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// FILL_ALPHA and STROKE_ALPHA (display-list-v3 §4.9, §11.3): pgf's
/// `opacity` is a `gs` of an ExtGState with `ca`/`CA`. The renderer paints
/// with colours that carry the alpha (an image or a shading with the
/// context's alpha), and must match Core Graphics' rendering of the PDF
/// pixel for pixel. No host is needed: the reference PDF is made here.
final class AlphaParityTests: XCTestCase {
    static let size = CGSize(width: 200, height: 120)

    /// A one-page PDF of `content`, with pgf's ExtGState entries, the
    /// shading `/Sh` of `ShadingParityTests`, and the form `/Fm1` of
    /// `form` (box 100 × 60, the same resources).
    static func pdf(_ content: String, form: String = "", formDict: String = "") -> CGPDFPage {
        func stream(_ dict: String, _ s: String) -> String { "<< \(dict) /Length \(s.utf8.count) >>\nstream\n\(s)\nendstream" }
        let gs = "<< /a << /ca 0.5 >> /b << /CA 0.3 >> /c << /ca 0.25 /CA 0.75 >> /one << /ca 1 /CA 1.0 >> >>"
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(size.width) \(size.height)] /Contents 4 0 R /Resources << /ExtGState 5 0 R /Shading << /Sh \(ShadingParityTests.axial) >> /XObject << /Fm1 6 0 R >> >> >>",
            stream("", content),
            gs,
            stream("/Type /XObject /Subtype /Form \(formDict) /BBox [0 0 100 60] /Resources << /ExtGState 5 0 R /Shading << /Sh \(ShadingParityTests.axial) >> >>", form),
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

    static let scales = [1.0, 2.0, 2.860804497912274, 4.25]

    func assertSame(_ content: String, form: String = "", formDict: String = "", _ items: [DL3Item], paths: [DL3Path] = [], matrices: [DL3Matrix] = [],
                    forms: [UInt32: DL3PreparedPage] = [:], _ what: String) throws {
        let pdf = Self.pdf(content, form: form, formDict: formDict)
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, Self.size.width, Self.size.height]
        page.items = items
        page.paths = paths
        page.matrices = matrices
        let mine = DL3PreparedPage(page: page, fonts: [:], images: [:])
        for s in Self.scales {
            let a = try XCTUnwrap(DL3Renderer.rasterize(mine, forms: forms, scale: s))
            let b = try XCTUnwrap(DL3Renderer.rasterize(pdfPage: pdf, scale: s))
            let d = DL3Parity.diff(DL3Parity.rgba(a), DL3Parity.rgba(b))
            XCTAssertEqual(d.pixels, 0, "\(what) at \(s) px/pt: \(d.pixels) px differ (max delta \(d.maxDelta))")
        }
    }

    static func rect(_ x: Double, _ y: Double, _ w: Double, _ h: Double) -> [DL3Seg] {
        [.move(x, y), .line(x + w, y), .line(x + w, y + h), .line(x, y + h), .close]
    }

    func testFillAndStrokeAlphaMatchThePDF() throws {
        let stroke = DL3Stroke(width: 6, cap: 0, join: 0, miter: 10, dash: [], phase: 0)
        try assertSame(
            "1 0 0 rg 10.5 10.25 m 110.5 10.25 l 110.5 70.25 l 10.5 70.25 l h f /a gs 0 0 1 rg 60.5 40.25 m 160.5 40.25 l 160.5 100.25 l 60.5 100.25 l h f q /c gs 0 1 0 RG 6 w 20 100 m 180 20 l S Q 0 0 1 RG 6 w 20 20 m 180 100 l S /one gs 0 g 150 5 m 190 5 l 190 30 l 150 30 l h f",
            [.fillColor([1, 0, 0]), .path(0), .fillAlpha(0.5), .fillColor([0, 0, 1]), .path(1),
             .save, .fillAlpha(0.25), .strokeAlpha(0.75), .strokeColor([0, 1, 0]), .path(2), .restore,
             .strokeColor([0, 0, 1]), .path(3), .fillAlpha(1), .fillColor([0]), .path(4)],
            paths: [
                DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(10.5, 10.25, 100, 60)),
                DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(60.5, 40.25, 100, 60)),
                DL3Path(paint: DL3Path.Paint.stroke, matrix: 0, stroke: stroke, segs: [.move(20, 100), .line(180, 20)]),
                DL3Path(paint: DL3Path.Paint.stroke, matrix: 0, stroke: stroke, segs: [.move(20, 20), .line(180, 100)]),
                DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(150, 5, 40, 25)),
            ], "paths")
    }

    func testAShadingUnderAlphaMatchesThePDF() throws {
        try assertSame(
            "1 0 0 rg 0 0 200 120 re f /a gs q 1 0 0 1 30.25 20.5 cm 0 0 100.00128 60 re W n /Sh sh Q",
            [.fillColor([1, 0, 0]), .path(0), .fillAlpha(0.5), .save, .clip(1), .shading(matrix: 1, dict: Array(ShadingParityTests.axial.utf8)), .restore],
            paths: [
                DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(0, 0, 200, 120)),
                DL3Path(paint: DL3Path.Paint.clip, matrix: 1, stroke: nil, segs: Self.rect(0, 0, 100.00128, 60)),
            ],
            matrices: [DL3Matrix(a: 1, b: 0, c: 0, d: 1, e: 30.25, f: 20.5)], "shading")
    }

    /// A FORM inherits the alphas where it is drawn (§4.9), as the PDF's
    /// form XObject does; one it sets, even 1, is its own.
    func testAFormDrawnUnderAlphaInheritsIt() throws {
        var f = DL3Page(kind: .form, index: 1)
        f.box = [0, 0, 100, 60]
        f.paths = [DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(50, 0, 50, 30)),
                   DL3Path(paint: DL3Path.Paint.stroke, matrix: 0, stroke: DL3Stroke(width: 4, cap: 0, join: 0, miter: 10, dash: [], phase: 0),
                           segs: [.move(0, 0), .line(100, 60)]),
                   DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(0, 0, 30, 20))]
        f.items = [.shading(matrix: 0, dict: Array(ShadingParityTests.axial.utf8)), .fillColor([0, 0, 1]), .path(0),
                   .strokeColor([0, 1, 0]), .path(1), .fillAlpha(1), .path(2)]
        let forms: [UInt32: DL3PreparedPage] = [1: DL3PreparedPage(page: f, fonts: [:], images: [:])]
        try assertSame(
            "1 0 0 rg 0 0 200 120 re f /c gs q 1 0 0 1 30.25 20.5 cm /Fm1 Do Q",
            form: "/Sh sh 0 0 1 rg 50 0 50 30 re f 0 1 0 RG 4 w 0 0 m 100 60 l S /one gs 0 0 30 20 re f",
            [.fillColor([1, 0, 0]), .path(0), .fillAlpha(0.25), .strokeAlpha(0.75), .form(id: 1, matrix: 1)],
            paths: [DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(0, 0, 200, 120))],
            matrices: [DL3Matrix(a: 1, b: 0, c: 0, d: 1, e: 30.25, f: 20.5)], forms: forms, "form")
    }

    /// A FORM that is a transparency group (§4.9, pgf's `transparency
    /// group`): PDF and Core Graphics composite its content with alphas 1,
    /// then paint the result with the fill alpha where it is drawn; with
    /// the alpha on every item, the overlap of its two rects showed the red
    /// one through the blue (review of #2636: 800 px off at 2 px/pt).
    func testAGroupFormUnderAlphaIsCompositedThenPainted() throws {
        var f = DL3Page(kind: .form, index: 1)
        f.flags = DL3Page.flagGroup
        f.box = [0, 0, 100, 60]
        let pen = DL3Stroke(width: 4, cap: 0, join: 0, miter: 10, dash: [], phase: 0)
        f.paths = [DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(0, 0, 60, 40)),
                   DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(30, 20, 60, 35)),
                   DL3Path(paint: DL3Path.Paint.stroke, matrix: 0, stroke: pen, segs: [.move(0, 0), .line(100, 60)])]
        f.items = [.fillColor([1, 0, 0]), .path(0), .fillColor([0, 0, 1]), .path(1), .strokeColor([0, 1, 0]), .path(2)]
        let forms: [UInt32: DL3PreparedPage] = [1: DL3PreparedPage(page: f, fonts: [:], images: [:])]
        try assertSame(
            "1 1 0 rg 0 0 200 120 re f /c gs q 1 0 0 1 30.25 20.5 cm /Fm1 Do Q",
            form: "1 0 0 rg 0 0 60 40 re f 0 0 1 rg 30 20 60 35 re f 0 1 0 RG 4 w 0 0 m 100 60 l S",
            formDict: "/Group << /S /Transparency /I false /K false >>",
            [.fillColor([1, 1, 0]), .path(0), .fillAlpha(0.25), .strokeAlpha(0.75), .form(id: 1, matrix: 1)],
            paths: [DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil, segs: Self.rect(0, 0, 200, 120))],
            matrices: [DL3Matrix(a: 1, b: 0, c: 0, d: 1, e: 30.25, f: 20.5)], forms: forms, "group form")
    }

    func testAlphaItemsDecode() throws {
        var w: [UInt8] = [0x11]
        withUnsafeBytes(of: (0.5).bitPattern.littleEndian) { w += $0 }
        w += [0x12]
        withUnsafeBytes(of: (0.25).bitPattern.littleEndian) { w += $0 }
        var r = DL3Reader(w)
        XCTAssertEqual(try DL3Page.decodeItems(&r), [.fillAlpha(0.5), .strokeAlpha(0.25)])
    }
}
