import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// FILL_PATTERN of a shading pattern (display-list-v3 §4.11): pgfplots'
/// `surf` and `patch` plots with `shader=interp` fill a rectangle in a form
/// with `/Pattern cs /pgfpatPlotsurface0 scn`, a `\pdfobj` shading pattern
/// (`/PatternType 2`, a `/Matrix` undoing the form's shift) whose shading
/// is a `\pdfobj stream` of a lattice-form (type 5) or free-form (type 4)
/// triangle mesh, binary, with a stitching colour map. The renderer must
/// match Core Graphics' rendering of the PDF pixel for pixel. No host is
/// needed: the reference PDF is made here.
final class ShadingPatternParityTests: XCTestCase {
    static let size = CGSize(width: 200, height: 130)

    /// pgfplots' colour map, as it writes it (`/Domain [0 1000]`).
    static let colormap = "/Function << /FunctionType 3 /Domain [0 1000] /Functions [<< /FunctionType 2 /Domain [0 1000] /C0 [0.0 0.0 1.0] /C1 [1 1 0] /N 1 >> << /FunctionType 2 /Domain [0 1000] /C0 [1 1 0] /C1 [1.0 0.5 0.0] /N 1 >> << /FunctionType 2 /Domain [0 1000] /C0 [1.0 0.5 0.0] /C1 [1.0 0.0 0.0] /N 1 >>] /Bounds [333.35243 666.70486] /Encode [0 1 0 1 0 1] >>"

    struct Case {
        /// 5: a lattice of `cols` × `rows` vertices; 4: free triangles.
        var type = 5
        var cols = 6, rows = 4
        /// The pattern's matrix shift, and the form's `cm` before the fill.
        var shift = 22.27989
        var form = CGAffineTransform(translationX: 0, y: 22.28)
        /// Where the form is drawn on the page.
        var at = CGAffineTransform(translationX: 3.2, y: 4.1)
    }

    /// The shading's dictionary (inside, as `attr` gives it) and binary data:
    /// 24-bit coordinates, 16-bit colour indices into the colour map, as
    /// pgfplots writes them.
    static func shading(_ c: Case) -> (attr: String, data: [UInt8]) {
        func be(_ v: Int, _ n: Int) -> [UInt8] { (0..<n).reversed().map { UInt8((v >> (8 * $0)) & 0xff) } }
        // Decode maps 0…2²⁴−1 to −16384…16384 (pgfplots' range).
        func coord(_ x: Double) -> [UInt8] { be(Int(((x + 16383.999992) / 32767.999992 * 16777215).rounded()), 3) }
        func vertex(_ i: Int, _ j: Int) -> (Double, Double, Int) {
            let x = 4 + Double(i) * 190 / Double(c.cols - 1) + Double(j % 2) * 3.1
            let y = -20 + Double(j) * 100 / Double(c.rows - 1) + Double(i % 3) * 2.3
            let t = Int((sin(Double(i) * 0.9) * cos(Double(j) * 1.3) + 1) / 2 * 65535)
            return (x, y, t)
        }
        var data: [UInt8] = []
        let keys: String
        if c.type == 5 {
            keys = "/VerticesPerRow \(c.cols)"
            for j in 0..<c.rows { for i in 0..<c.cols {
                let (x, y, t) = vertex(i, j)
                data += coord(x) + coord(y) + be(t, 2)
            } }
        } else {
            keys = "/BitsPerFlag 8"
            for j in 0..<(c.rows - 1) { for i in 0..<(c.cols - 1) {
                for (a, b) in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j), (i + 1, j + 1), (i, j + 1)] {
                    let (x, y, t) = vertex(a, b)
                    data += [0] + coord(x) + coord(y) + be(t, 2)
                }
            } }
        }
        let attr = "/ShadingType \(c.type) /BitsPerCoordinate 24 /BitsPerComponent 16 \(keys) /ColorSpace /DeviceRGB /Decode [-16383.999992 16384 -16383.999992 16384 0 1000] \(colormap)"
        return (attr, data)
    }

    static func cm(_ m: CGAffineTransform) -> String { "\(m.a) \(m.b) \(m.c) \(m.d) \(m.tx) \(m.ty) cm" }
    static func fill(_ c: Case) -> String { "\(cm(c.form)) q /Pattern cs /P0 scn 0.0 \(-c.shift) 194.26816 111.13722 re f n Q" }
    static func shadingObject(_ c: Case) -> [UInt8] {
        let (attr, data) = shading(c)
        return Array("<<\(attr) /Length \(data.count) >>\nstream\n".utf8) + data + Array("\nendstream".utf8)
    }

    /// The PDF as pdflatex writes it: the page draws the form, whose
    /// resources name the pattern (object 5), whose shading is object 7.
    static func pdf(_ c: Case) -> CGPDFPage {
        func stream(_ dict: String, _ s: String) -> [UInt8] {
            Array("<< /Length \(s.utf8.count) \(dict)>>\nstream\n\(s)\nendstream".utf8)
        }
        let objects: [[UInt8]] = [
            Array("<< /Type /Catalog /Pages 2 0 R >>".utf8),
            Array("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".utf8),
            Array("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(size.width) \(size.height)] /Contents 4 0 R /Resources << /XObject << /Fm1 6 0 R >> >> >>".utf8),
            stream("", "0 0 1 rg 0 0 20 20 re f q \(cm(c.at)) /Fm1 Do Q"),
            Array("<< /Type /Pattern /PatternType 2 /Matrix [1 0 0 1 0.0 \(c.shift)] /Shading 7 0 R >>".utf8),
            stream("/Type /XObject /Subtype /Form /BBox [0 0 194.26816 111.13722] /Resources << /Pattern << /P0 5 0 R >> >> ", fill(c)),
            shadingObject(c),
        ]
        var out = Array("%PDF-1.4\n".utf8)
        var offsets: [Int] = []
        for (i, o) in objects.enumerated() {
            offsets.append(out.count)
            out += Array("\(i + 1) 0 obj\n".utf8) + o + Array("\nendobj\n".utf8)
        }
        let x = out.count
        var tail = "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        for o in offsets { tail += String(format: "%010d 00000 n \n", o) }
        tail += "trailer\n<< /Size \(objects.count + 1) /Root 1 0 R >>\nstartxref\n\(x)\n%%EOF\n"
        out += Array(tail.utf8)
        let doc = DL3Renderer.openPDF(data: Data(out))!
        return DL3Renderer.page(of: doc, at: 1)!
    }

    /// The display list as the LaTeX host sends it: the form's fill a
    /// FILL_PATTERN (`<< /PatternType 2 … /Shading 6 0 R >>`, the shading
    /// object as content) then a PATH.
    static func prepared(_ c: Case) -> (DL3PreparedPage, [UInt32: DL3PreparedPage]) {
        func mat(_ m: CGAffineTransform) -> DL3Matrix { DL3Matrix(a: m.a, b: m.b, c: m.c, d: m.d, e: m.tx, f: m.ty) }
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, size.width, size.height]
        page.matrices = [mat(c.at)]
        page.paths = [DL3Path(paint: DL3Path.Paint.fill, matrix: 0, stroke: nil,
                              segs: [.move(0, 0), .line(20, 0), .line(20, 20), .line(0, 20), .close])]
        page.items = [.fillColor([0, 0, 1]), .path(0), .form(id: 1, matrix: 1)]
        var f = DL3Page(kind: .form, index: 1)
        f.box = [0, 0, 194.26816, 111.13722]
        f.matrices = [mat(c.form)]
        f.paths = [DL3Path(paint: DL3Path.Paint.fill, matrix: 1, stroke: nil,
                           segs: [.move(0, -c.shift), .line(194.26816, -c.shift), .line(194.26816, 111.13722 - c.shift),
                                  .line(0, 111.13722 - c.shift), .close])]
        let dict = "<< /PatternType 2 /Matrix [1 0 0 1 0 \(c.shift)] /Shading 6 0 R >>"
        f.items = [.save, .fillPattern(dict: Array(dict.utf8), content: shadingObject(c), color: []), .path(0), .restore]
        return (DL3PreparedPage(page: page, fonts: [:], images: [:]), [1: DL3PreparedPage(page: f, fonts: [:], images: [:])])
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

    func testAPgfplotsSurfaceMatchesThePDF() throws {
        try assertSame(Case(), "a lattice (surf)")
        try assertSame(Case(cols: 15, rows: 15, at: CGAffineTransform(a: 0.9, b: 0, c: 0, d: 0.9, tx: 5.5, ty: 2.25)),
                       "a 15 × 15 lattice, scaled")
    }

    func testAPgfplotsPatchPlotMatchesThePDF() throws {
        try assertSame(Case(type: 4), "free triangles (patch)")
    }
}
