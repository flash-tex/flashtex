import CoreGraphics
import Foundation
import ImageIO
import XCTest
import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// graphicx's `interpolate=true` (`\pdfximage attr{/Interpolate true}`):
/// Core Graphics draws an image XObject with `/Interpolate true` smoothed
/// where it shrinks it, and point-sampled without. The LaTeX host says so
/// with the IMAGE's `interpolate` (protocol §5.2), and the renderer must
/// match the PDF pixel for pixel (TeX Live's images probe: a PNG of text
/// drawn small came out jagged, 17,271 px apart at 1 px/pt). No host is
/// needed: the PNG and the reference PDF are made here.
final class InterpolateImageTests: XCTestCase {
    static let w = 300, h = 200
    /// Fine stripes and a ramp: what point sampling and smoothing tell apart.
    static let samples: [UInt8] = {
        var px: [UInt8] = []
        for y in 0 ..< h { for x in 0 ..< w {
            px += [UInt8(((x / 3 + y / 2) % 2) * 255), UInt8((x * 53) % 256), UInt8((y * 61 + 20) % 256)]
        } }
        return px
    }()
    static let pageSize = CGSize(width: 200, height: 150)

    /// The PDF as pdfTeX writes it: a DeviceRGB image XObject, `/Interpolate
    /// true` when asked, drawn with `cm`.
    static func pdf(_ m: CGAffineTransform, interpolate: Bool, jpeg: Data? = nil) -> CGPDFPage {
        let bytes = jpeg ?? Data(samples)
        let filter = jpeg == nil ? "" : " /Filter /DCTDecode"
        let img = Data("<< /Type /XObject /Subtype /Image /Width \(w) /Height \(h) /BitsPerComponent 8 /ColorSpace /DeviceRGB\(interpolate ? " /Interpolate true" : "")\(filter) /Length \(bytes.count) >>\nstream\n".utf8)
            + bytes + Data("\nendstream".utf8)
        let content = "q \(m.a) \(m.b) \(m.c) \(m.d) \(m.tx) \(m.ty) cm /Im1 Do Q"
        let objects: [Data] = [
            Data("<< /Type /Catalog /Pages 2 0 R >>".utf8),
            Data("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".utf8),
            Data("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(pageSize.width) \(pageSize.height)] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>".utf8),
            Data("<< /Length \(content.utf8.count) >>\nstream\n\(content)\nendstream".utf8),
            img,
        ]
        var out = Data("%PDF-1.4\n".utf8)
        var offsets: [Int] = []
        for (i, o) in objects.enumerated() {
            offsets.append(out.count)
            out += Data("\(i + 1) 0 obj\n".utf8) + o + Data("\nendobj\n".utf8)
        }
        let x = out.count
        var tail = "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        for o in offsets { tail += String(format: "%010d 00000 n \n", o) }
        tail += "trailer\n<< /Size \(objects.count + 1) /Root 1 0 R >>\nstartxref\n\(x)\n%%EOF\n"
        out += Data(tail.utf8)
        return CGPDFDocument(CGDataProvider(data: out as CFData)!)!.page(at: 1)!
    }

    static let source = CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 24, bytesPerRow: w * 3,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGBitmapInfo(rawValue: 0),
                                provider: CGDataProvider(data: Data(samples) as CFData)!, decode: nil, shouldInterpolate: false,
                                intent: .defaultIntent)!

    /// The renderer's page for `info` drawn with `m` against the reference PDF.
    func assertSame(_ info: String, _ m: CGAffineTransform, _ pdf: CGPDFPage, _ what: String) throws {
        let image = try DL3RenderImage.load(try DL3JSON.parse(Array(info.utf8))).get()
        var page = DL3Page(kind: .page, index: 0)
        page.box = [0, 0, Self.pageSize.width, Self.pageSize.height]
        page.matrices = [DL3Matrix(a: m.a, b: m.b, c: m.c, d: m.d, e: m.tx, f: m.ty)]
        page.items = [.image(id: 1, matrix: 1)]
        let mine = DL3PreparedPage(page: page, fonts: [:], images: [1: image])
        for s in [1.0, 2.0, 2.86, 4.0] {
            let a = try XCTUnwrap(DL3Renderer.rasterize(mine, scale: s))
            let b = try XCTUnwrap(DL3Renderer.rasterize(pdfPage: pdf, scale: s))
            let d = DL3Parity.diff(DL3Parity.rgba(a), DL3Parity.rgba(b))
            XCTAssertEqual(d.pixels, 0, "\(what) at \(s) px/pt: \(d.pixels) px differ (max delta \(d.maxDelta))")
        }
    }

    /// A JPEG with `interpolate`: its own DCTDecode XObject, `/Interpolate true` too.
    func testAnInterpolatedJPEGDrawnSmallMatchesThePDF() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("dl3-interp-\(ProcessInfo.processInfo.processIdentifier).jpg")
        defer { try? FileManager.default.removeItem(at: url) }
        let dest = try XCTUnwrap(CGImageDestinationCreateWithURL(url as CFURL, "public.jpeg" as CFString, 1, nil))
        CGImageDestinationAddImage(dest, Self.source, [kCGImageDestinationLossyCompressionQuality: 0.9] as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(dest))
        let jpeg = try Data(contentsOf: url)
        let m = CGAffineTransform(a: 56.9, b: 0, c: 0, d: 37.9, tx: 20.3, ty: 30.7)
        try assertSame(#"{"id":1,"key":"j","type":"jpeg","file":"\#(url.path)","width":300,"height":200,"interpolate":true}"#,
                       m, Self.pdf(m, interpolate: true, jpeg: jpeg), "an interpolated JPEG")
    }

    func testAnInterpolatedPNGDrawnSmallMatchesThePDF() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("dl3-interp-\(ProcessInfo.processInfo.processIdentifier).png")
        defer { try? FileManager.default.removeItem(at: url) }
        let dest = try XCTUnwrap(CGImageDestinationCreateWithURL(url as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(dest, Self.source, nil)
        XCTAssertTrue(CGImageDestinationFinalize(dest))
        for (interpolate, m) in [(true, CGAffineTransform(a: 56.9, b: 0, c: 0, d: 37.9, tx: 20.3, ty: 30.7)),
                                 (true, CGAffineTransform(a: 113.4, b: 0, c: 0, d: 75.6, tx: 60.1, ty: 50.2)),
                                 (false, CGAffineTransform(a: 56.9, b: 0, c: 0, d: 37.9, tx: 20.3, ty: 30.7))] {
            let flag = interpolate ? #","interpolate":true"# : ""
            try assertSame(#"{"id":1,"key":"i","type":"png","file":"\#(url.path)","width":300,"height":200\#(flag)}"#,
                           m, Self.pdf(m, interpolate: interpolate), "a PNG, interpolate \(interpolate), \(m.a) wide")
        }
    }
}
