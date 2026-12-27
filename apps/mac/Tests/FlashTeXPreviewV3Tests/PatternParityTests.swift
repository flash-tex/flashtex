import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// FILL_PATTERN (display-list-v3 §4.11): pgf's `pattern=` fills a path with
/// an uncoloured tiling pattern (`/pgfprgb cs r g b /pgfpatN scn`), a
/// `\pdfobj stream` whose cell strokes a few lines. The renderer must match
/// Core Graphics' rendering of the PDF pixel for pixel, the pattern tiled
/// from the page's (or the form's) default space. No host is needed: the
/// reference PDF is made here.
final class PatternParityTests: XCTestCase {
    /// pgf's `north east lines`, as beautybook's background has it.
    static let lines = "<< /Type /Pattern /PatternType 1 /PaintType 2 /TilingType 1 /BBox [-0.99628 -0.99628 3.9851 3.9851] /XStep 2.98883 /YStep 2.98883 /Matrix [1.0 0.0 0.0 1.0 0.0 0.0] /Resources <</Pattern<<>>>> >>"
    static let linesCell = "q 0.3985 w 0.0 0.0 m 3.08846 3.08846 l S Q "
    /// A coloured pattern with its own matrix (scaled, rotated cells).
    static let checks = "<< /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 6 6] /XStep 6 /YStep 6 /Matrix [0.8 0.6 -0.6 0.8 1.5 0.25] >>"
    static let checksCell = "1 0 0 rg 0 0 3 3 re f 0 0 1 rg 3 3 3 3 re f"
    static let size = CGSize(width: 160, height: 100)

    struct Case {
        var dict = lines, cell = linesCell
        var color: [Double] = [0.58629, 0.6549, 0.6647]
        /// The path's `cm`, and a form it is drawn in (its `cm` before `Do`).
        var m = CGAffineTransform.identity
        var form: CGAffineTransform?
        /// The form is a transparency group (TikZ's `transparency group`).
        var formGroup = false
        var alpha = 1.0
        var shape = PatternParityTests.shape
        /// The page's `/Group` (pdflatex writes one when an included image
        /// or pgf's transparency asks for it).
        var group = ""
    }

    static let shape: [DL3Seg] = [.move(10, 10), .line(120, 15), .curve(140, 40, 130, 80, 60, 85), .line(15, 70), .close]

    static func pdf(_ c: Case) -> CGPDFPage {
        func stream(_ dict: String, _ s: String) -> String {
            "<< /Length \(s.utf8.count) " + dict.dropFirst(2) + "\nstream\n\(s)\nendstream"
        }
        func cm(_ m: CGAffineTransform) -> String { "\(m.a) \(m.b) \(m.c) \(m.d) \(m.tx) \(m.ty) cm" }
        let col = c.color.isEmpty ? "/Pattern cs /P0 scn" : "/CS0 cs " + c.color.map { "\($0)" }.joined(separator: " ") + " /P0 scn"
        var path = ""
        for s in c.shape {
            switch s {
            case .move(let x, let y): path += "\(x) \(y) m "
            case .line(let x, let y): path += "\(x) \(y) l "
            case .curve(let a, let b, let d, let e, let f, let g): path += "\(a) \(b) \(d) \(e) \(f) \(g) c "
            case .close: path += "h "
            }
        }
        let fill = "q \(c.alpha != 1 ? "/a gs " : "")\(col) \(cm(c.m)) \(path)f Q"
        let base = ["", "/DeviceGray", "", "/DeviceRGB", "/DeviceCMYK"][c.color.count]
        let res = "<< /Pattern << /P0 5 0 R >> /ColorSpace << /CS0 [/Pattern \(base)] >> /ExtGState << /a << /ca \(c.alpha) >> >> /XObject << /Fm1 6 0 R >> >>"
        let content = "0 0 1 rg 0 0 20 20 re f " + (c.form.map { "q \(cm($0)) /Fm1 Do Q" } ?? fill)
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(size.width) \(size.height)]\(c.group) /Contents 4 0 R /Resources \(res) >>",
            stream("<< >>", content),
            stream(c.dict, c.cell),
            stream("<< /Type /XObject /Subtype /Form\(c.formGroup ? " /Group << /S /Transparency >>" : "") /BBox [0 0 160 100] /Resources \(res) >>", fill),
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

    /// The display list: the same, the fill a FILL_PATTERN then a PATH.
    static func prepared(_ c: Case) -> (DL3PreparedPage, [UInt32: DL3PreparedPage]) {
        func mat(_ m: CGAffineTransform) -> DL3Matrix { DL3Matrix(a: m.a, b: m.b, c: m.c, d: m.d, e: m.tx, f: m.ty) }
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, size.width, size.height]
        page.paths = [DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil,
                              segs: [.move(0, 0), .line(20, 0), .line(20, 20), .line(0, 20), .close])]
        page.items = [.fillColor([0, 0, 1]), .path(0)]
        var s = DL3Page(kind: c.form == nil ? .page : .form, index: 1)
        s.box = [0, 0, size.width, size.height]
        if c.formGroup { s.flags |= DL3Page.flagGroup }
        s.matrices = [mat(c.m)]
        s.paths = [DL3Path(paint: DL3Path.Paint.fill, matrix: 1, stroke: nil, segs: c.shape)]
        s.items = [.save] + (c.alpha != 1 ? [.fillAlpha(c.alpha)] : [])
            + [.fillPattern(dict: Array(c.dict.utf8), content: Array(c.cell.utf8), color: c.color), .path(0), .restore]
        var forms: [UInt32: DL3PreparedPage] = [:]
        if let f = c.form {
            page.matrices = [mat(f)]
            page.items += [.form(id: 1, matrix: 1)]
            forms[1] = DL3PreparedPage(page: s, fonts: [:], images: [:])
        } else {
            page.matrices = s.matrices
            page.paths += s.paths.map { var p = $0; p.matrix = 1; return p }
            page.items += s.items.map { if case .path = $0 { return .path(1) } else { return $0 } }
        }
        return (DL3PreparedPage(page: page, fonts: [:], images: [:]), forms)
    }

    func assertSame(_ c: Case, _ what: String) throws {
        let pdf = Self.pdf(c)
        let (mine, forms) = Self.prepared(c)
        for s in [1.0, 2.0, 2.86, 4.0, 4.25] {
            let a = try XCTUnwrap(DL3Renderer.rasterize(mine, forms: forms, scale: s))
            let b = try XCTUnwrap(DL3Renderer.rasterize(pdfPage: pdf, scale: s))
            let d = DL3Parity.diff(DL3Parity.rgba(a), DL3Parity.rgba(b))
            XCTAssertEqual(d.pixels, 0, "\(what) at \(s) px/pt: \(d.pixels) px differ (max delta \(d.maxDelta))")
        }
    }

    func testAPgfPatternFillMatchesThePDF() throws {
        try assertSame(Case(), "on the page")
        try assertSame(Case(m: CGAffineTransform(a: 0.9, b: 0.2, c: -0.2, d: 0.9, tx: 7.3, ty: 3.1)), "under a cm")
        try assertSame(Case(alpha: 0.5), "at half alpha")
        try assertSame(Case(color: [0.2]), "grey")
    }

    /// beautybook's side band: a pattern fill running far past the page,
    /// on a page with a transparency group.
    func testAPatternFillPastThePageMatchesThePDF() throws {
        let band: [DL3Seg] = [.move(292.94273, 307.35724), .line(292.94273, -484.65294), .line(250.42252, -484.65294),
                              .line(250.42252, 307.35724), .close]
        let group = " /Group << /S /Transparency /CS /DeviceRGB /I true >>"
        try assertSame(Case(m: CGAffineTransform(translationX: -170, y: 0), shape: band), "past the page")
        try assertSame(Case(m: CGAffineTransform(translationX: -170.3, y: -0.7), shape: band, group: group), "past the page, grouped")
    }

    /// A transparency group's pattern starts where the page's does.
    func testAPatternInATransparencyGroupMatchesThePDF() throws {
        let at = CGAffineTransform(translationX: 3.3, y: 4.7)
        try assertSame(Case(form: at), "in a form")
        try assertSame(Case(form: at, formGroup: true), "in a group")
    }

    func testAColouredPatternWithItsOwnMatrixMatchesThePDF() throws {
        try assertSame(Case(dict: Self.checks, cell: Self.checksCell, color: []), "coloured")
    }

    /// In a form, the pattern is tiled from the form's space where it is
    /// drawn (PDF 8.7.3.1), not the page's.
    func testAPatternFillInAFormMatchesThePDF() throws {
        try assertSame(Case(form: CGAffineTransform(a: 1, b: 0, c: 0, d: 1, tx: 3.7, ty: 1.3)), "in a moved form")
        try assertSame(Case(m: CGAffineTransform(translationX: 2, y: 1), form: CGAffineTransform(a: 0.8, b: 0, c: 0, d: 0.8, tx: 12, ty: 5)),
                       "in a scaled form")
    }

    func testFillPatternItemDecodes() throws {
        var bytes: [UInt8] = [0x16, 2, 0, 0, 0] + Array("<<".utf8) + [3, 0, 0, 0] + Array("0 g".utf8) + [1]
        bytes += withUnsafeBytes(of: 0.5.bitPattern.littleEndian, Array.init)
        var r = DL3Reader(bytes)
        XCTAssertEqual(try DL3Page.decodeItems(&r), [.fillPattern(dict: Array("<<".utf8), content: Array("0 g".utf8), color: [0.5])])
    }
}
