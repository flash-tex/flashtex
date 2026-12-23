import CoreGraphics
import CoreImage
import Foundation
import ImageIO
import UniformTypeIdentifiers
import XCTest
import FlashTeXDisplayListV3
@testable import FlashTeXPreviewV3

/// The dark reading appearance (DL3Appearance.dark): a dark page, ink with
/// its lightness inverted and hue kept, images untouched. Light stays the
/// PDF exactly (PreviewParityTests). `FLASHTEX_V3_DARK_PNG=dir` writes
/// light/dark pairs rendered by the app's renderer (evidence).
final class DarkAppearanceTests: XCTestCase {
    static var repoRoot: URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    }

    func testLightnessInversionKeepsHue() {
        func close(_ a: (Double, Double, Double), _ b: (Double, Double, Double)) -> Bool {
            abs(a.0 - b.0) < 1e-9 && abs(a.1 - b.1) < 1e-9 && abs(a.2 - b.2) < 1e-9
        }
        XCTAssertTrue(close(DL3Appearance.darken(r: 0, g: 0, b: 0), (1, 1, 1)))
        let g = DL3Appearance.groundLightness
        XCTAssertTrue(close(DL3Appearance.darken(r: 1, g: 1, b: 1), (g, g, g)), "white ink is the ground")
        let blue = DL3Appearance.darken(r: 0, g: 0, b: 1)
        XCTAssertEqual(blue.0, blue.1, accuracy: 1e-9); XCTAssertGreaterThan(blue.2, 0.99, "pure blue stays blue")
        let d = DL3Appearance.darken(r: 0.2, g: 0.2, b: 0.7) // beamer's structure blue
        XCTAssertGreaterThan(d.0 + d.1 + d.2, 0.2 + 0.2 + 0.7, "lighter")
        XCTAssertGreaterThan(d.2, d.0, "still blue")
        XCTAssertEqual(d.0, d.1, accuracy: 1e-9)
    }

    /// #2806: light text on a dark area stays readable in the dark
    /// appearance, whichever way the area is drawn. metropolis' frame-title
    /// bar and standout slide (#23373B, as wide as the page) keep their
    /// colour, and so does the near-white title; a black box and a narrow
    /// dark one are inverted like ink, and so is the white text on them. (Before,
    /// all three were pale under light-grey text.) The fixture is
    /// `dark-surfaces.tex` beside it, 200 bp square, compiled by the engine.
    func testLightTextOnADarkAreaStaysReadable() throws {
        let dir = Self.repoRoot.appendingPathComponent("apps/mac/Tests/FlashTeXDisplayListV3Tests/Fixtures")
        let doc = try DL3Document(frames: Array(try Data(contentsOf: dir.appendingPathComponent("dark-surfaces.dl3"))))
        let page = try XCTUnwrap(doc.orderedPages.first)
        let scale = 2.0
        let image = try XCTUnwrap(DL3Renderer.rasterize(page, forms: doc.forms, scale: scale, appearance: .dark))
        save(image, "dark-surfaces-dark")
        let px = rgba(image)
        func at(_ x: Double, _ y: Double) -> [UInt8] { Array(pixel(px, image, x: Int(x * scale), y: Int(y * scale)).prefix(3)) }
        /// The lightest and darkest pixel (mean of RGB) of `rect`, bp from the top left.
        func range(_ rect: CGRect) -> (low: Int, high: Int) {
            var low = 255, high = 0
            for y in Int(rect.minY * scale) ..< Int(rect.maxY * scale) {
                for x in Int(rect.minX * scale) ..< Int(rect.maxX * scale) {
                    let v = pixel(px, image, x: x, y: y).prefix(3).map { Int($0) }.reduce(0, +) / 3
                    low = min(low, v); high = max(high, v)
                }
            }
            return (low, high)
        }
        let bar = at(190, 15), black = at(95, 55), narrow = at(185, 55), pale = at(95, 95), ground = at(190, 190)
        XCTAssertTrue(zip(bar, [35, 55, 59] as [UInt8]).allSatisfy { abs(Int($0) - Int($1)) <= 2 }, "the title bar keeps its colour: \(bar)")
        XCTAssertGreaterThan(black.map { Int($0) }.min() ?? 0, 240, "a black box is inverted: \(black)")
        XCTAssertGreaterThan(narrow.map { Int($0) }.min() ?? 0, 150, "a narrow dark box is inverted: \(narrow)")
        XCTAssertLessThan(pale.map { Int($0) }.max() ?? 255, 70, "a pale box is dark: \(pale)")
        // The ground is exactly the colour white ink takes, or a page's own white box is a patch on it.
        let want = Int((DL3Appearance.groundLightness * 255).rounded())
        XCTAssertTrue(ground.allSatisfy { abs(Int($0) - want) <= 1 }, "the ground is what white becomes, \(want): \(ground)")
        for (name, rect, lightText) in [("title bar", CGRect(x: 2, y: 4, width: 190, height: 22), true),
                                        ("black box", CGRect(x: 12, y: 44, width: 86, height: 22), false),
                                        ("narrow dark box", CGRect(x: 112, y: 44, width: 76, height: 22), false),
                                        ("pale box", CGRect(x: 12, y: 84, width: 86, height: 22), true),
                                        ("page", CGRect(x: 4, y: 130, width: 90, height: 24), true)] {
            let r = range(rect)
            XCTAssertGreaterThan(r.high - r.low, 130, "\(name): text and what it is on are apart: \(r)")
            if lightText { XCTAssertGreaterThan(r.high, 235, "\(name): the text is light: \(r)") } else { XCTAssertLessThan(r.low, 60, "\(name): the text is dark: \(r)") }
        }
    }

    /// What decides it (#2806), by lightness, size and place.
    func testWhatADarkSurfaceIs() {
        let s = DL3Renderer.DarkSurfaces(pageWidth: 100, ctm: CGAffineTransform(scaleX: 2, y: 2))
        let ctm = CGAffineTransform(scaleX: 2, y: 2)
        func fill(_ c: [Double], _ box: CGRect, alpha: CGFloat = 1) -> Bool { s.fill(box, color: c, alpha: alpha, ctm: ctm) }
        func ink(_ l: Double, _ x: Double, _ y: Double) -> DL3Renderer.DarkSurfaces.Ink { s.ink(lightness: l, at: CGPoint(x: x, y: y).applying(ctm)) }
        let teal: [Double] = [35.0 / 255, 55.0 / 255, 59.0 / 255]
        XCTAssertEqual(ink(1, 50, 50), .onGround, "nothing drawn yet")
        XCTAssertTrue(fill(teal, CGRect(x: 0, y: 80, width: 100, height: 20)), "a title bar")
        XCTAssertFalse(fill(teal, CGRect(x: 0, y: 40, width: 30, height: 20)), "a chart's bar")
        XCTAssertFalse(fill([0], CGRect(x: 0, y: 0, width: 100, height: 20)), "black")
        XCTAssertFalse(fill([0.9], CGRect(x: 40, y: 40, width: 60, height: 20)), "a pale box")
        XCTAssertFalse(fill(teal, CGRect(x: 0, y: 30, width: 100, height: 5)), "a rule")
        XCTAssertFalse(fill(teal, CGRect(x: 0, y: 60, width: 100, height: 20), alpha: 0.2), "a tint")
        XCTAssertEqual(s.areas.count, 4, "a rule and a tint are no areas")
        XCTAssertEqual(ink(0.98, 10, 90), .kept)
        XCTAssertEqual(ink(0.98, 10, 50), .inverted)
        XCTAssertEqual(ink(1, 10, 10), .inverted)
        XCTAssertEqual(ink(1, 50, 50), .onGround, "white on a pale box: as on the ground")
        XCTAssertEqual(ink(0, 10, 90), .onGround, "dark text")
        XCTAssertEqual(ink(1, 10, 70), .onGround, "beside the areas")
        XCTAssertFalse(fill([1], CGRect(x: 0, y: 0, width: 100, height: 100)), "a white page over them")
        XCTAssertEqual(ink(1, 10, 10), .onGround, "the last area drawn counts")
    }

    func rgba(_ img: CGImage) -> [UInt8] { DL3Parity.rgba(img) }

    func pixel(_ px: [UInt8], _ img: CGImage, x: Int, y: Int) -> [UInt8] {
        let i = (y * img.width + x) * 4
        return Array(px[i ..< i + 4])
    }

    func save(_ img: CGImage, _ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["FLASHTEX_V3_DARK_PNG"] else { return }
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let url = URL(fileURLWithPath: dir).appendingPathComponent(name + ".png")
        if let d = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) {
            CGImageDestinationAddImage(d, img, nil); CGImageDestinationFinalize(d)
        }
    }

    /// #2709: a page drawn from its PDF takes the display-list pages' dark
    /// colours: white is the dark ground (not black), black ink is light,
    /// a colour is `darken`'s (not an inversion's).
    func testPDFFallbackPagesTakeTheDisplayListDarkColours() throws {
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 100, height: 100)
        let consumer = try XCTUnwrap(CGDataConsumer(data: data as CFMutableData))
        let pdf = try XCTUnwrap(CGContext(consumer: consumer, mediaBox: &box, nil))
        pdf.beginPDFPage(nil)
        pdf.setFillColor(CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1)); pdf.fill(box)
        pdf.setFillColor(CGColor(srgbRed: 0.2, green: 0.2, blue: 0.7, alpha: 1)); pdf.fill(CGRect(x: 0, y: 70, width: 100, height: 30)) // beamer's structure blue
        pdf.setFillColor(CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)); pdf.fill(CGRect(x: 0, y: 0, width: 100, height: 20))
        pdf.endPDFPage(); pdf.closePDF()
        let page = try XCTUnwrap(CGPDFDocument(try XCTUnwrap(CGDataProvider(data: data)))?.page(at: 1))
        let surface = try XCTUnwrap(DL3Renderer.rasterizeToSurface(pdfPage: page, scale: 1, appearance: .dark))
        let image = try XCTUnwrap(DL3Renderer.ciContext.createCGImage(CIImage(ioSurface: surface), from: CGRect(x: 0, y: 0, width: surface.width, height: surface.height),
                                                                    format: .RGBA8, colorSpace: CGColorSpace(name: CGColorSpace.sRGB)))
        let px = rgba(image)
        func at(_ y: Int) -> [Double] { pixel(px, image, x: 50, y: y).prefix(3).map { Double($0) / 255 } }
        func expect(_ y: Int, _ want: (Double, Double, Double), _ what: String) {
            let got = at(y)
            for (g, w) in zip(got, [want.0, want.1, want.2]) { XCTAssertEqual(g, w, accuracy: 0.02, "\(what): \(got) vs \(want)") }
        }
        let ground = DL3Appearance.groundLightness
        expect(50, (ground, ground, ground), "white is the dark ground")
        // (whichever way up the surface's rows run: the blue band is the one with more blue than red)
        let (blueRow, inkRow) = at(10)[2] - at(10)[0] > at(90)[2] - at(90)[0] ? (10, 90) : (90, 10)
        expect(blueRow, DL3Appearance.darken(r: 0.2, g: 0.2, b: 0.7), "the title bar's blue as display-list pages darken it")
        expect(inkRow, (1, 1, 1), "black ink is light")
        // Tiles cut from the light raster agree with the whole dark page.
        let light = try XCTUnwrap(DL3Renderer.rasterizeToSurface(pdfPage: page, scale: 1))
        let tile = try XCTUnwrap(DL3Renderer.pdfTiles([light], appearance: .dark).first ?? nil)
        let tileImage = try XCTUnwrap(DL3Renderer.ciContext.createCGImage(CIImage(ioSurface: tile), from: CGRect(x: 0, y: 0, width: tile.width, height: tile.height),
                                                                        format: .RGBA8, colorSpace: CGColorSpace(name: CGColorSpace.sRGB)))
        XCTAssertEqual(rgba(tileImage), px)
    }

    func testDarkPagesAreDarkWithLightInk() throws {
        let dir = Self.repoRoot.appendingPathComponent("apps/mac/Tests/FlashTeXDisplayListV3Tests/Fixtures")
        let doc = try DL3Document(frames: Array(try Data(contentsOf: dir.appendingPathComponent("beamer-overlays.dl3"))))
        let page = try XCTUnwrap(doc.orderedPages.first)
        let light = try XCTUnwrap(DL3Renderer.rasterize(page, forms: doc.forms, scale: 2))
        let dark = try XCTUnwrap(DL3Renderer.rasterize(page, forms: doc.forms, scale: 2, appearance: .dark))
        save(light, "beamer-overlays-p1-light"); save(dark, "beamer-overlays-p1-dark")
        let lp = rgba(light), dp = rgba(dark)
        // Mean luminance: the dark page is dark overall.
        func mean(_ p: [UInt8]) -> Double {
            var sum = 0.0
            for i in stride(from: 0, to: p.count, by: 4) {
                let r = Double(p[i]), g = Double(p[i + 1]), b = Double(p[i + 2])
                sum += r + g + b
            }
            return sum / Double(p.count / 4 * 3)
        }
        XCTAssertGreaterThan(mean(lp), 180); XCTAssertLessThan(mean(dp), 90)
        // Where the light page has dark ink, the dark page has light ink.
        var inkPixels = 0, lightInk = 0
        for i in stride(from: 0, to: lp.count, by: 4) where lp[i] < 60 && lp[i + 1] < 60 && lp[i + 2] < 60 {
            inkPixels += 1
            if dp[i] > 190, dp[i + 1] > 190, dp[i + 2] > 190 { lightInk += 1 }
        }
        XCTAssertGreaterThan(inkPixels, 100)
        XCTAssertGreaterThan(Double(lightInk) / Double(inkPixels), 0.95)
    }

    /// Images keep their own pixels in the dark appearance (only the page
    /// items' own colours change), on the parity fixture with a PNG figure.
    func testImagesAreNotInverted() throws {
        let fx = Self.repoRoot.appendingPathComponent("target/dl3-positions/real-world__beamer-blocks-columns/display.dl3")
        guard let data = try? Data(contentsOf: fx) else { throw XCTSkip("run tools/displaylist/check_positions.py first") }
        let doc = try DL3Document(frames: Array(data))
        guard let page = doc.orderedPages.first(where: { p in p.page.items.contains { if case .image = $0 { true } else { false } } }),
              case .image(_, let m)? = page.page.items.first(where: { if case .image = $0 { true } else { false } }) else { return XCTFail("no image page") }
        let scale = 2.0
        let light = try XCTUnwrap(DL3Renderer.rasterize(page, forms: doc.forms, scale: scale))
        let dark = try XCTUnwrap(DL3Renderer.rasterize(page, forms: doc.forms, scale: scale, appearance: .dark))
        save(light, "beamer-blocks-columns-p\(page.page.index + 1)-light"); save(dark, "beamer-blocks-columns-p\(page.page.index + 1)-dark")
        // The image's unit square in stream space → bitmap pixels (y up in stream, y down in the bitmap rows).
        let t = DL3Renderer.affine(page.page.matrix(m))
        let r = CGRect(x: 0, y: 0, width: 1, height: 1).applying(t).insetBy(dx: 2, dy: 2)
        let lp = rgba(light), dp = rgba(dark)
        var same = 0, n = 0
        for yy in stride(from: r.minY, to: r.maxY, by: 1.5) {
            for xx in stride(from: r.minX, to: r.maxX, by: 1.5) {
                let px = Int(xx * scale), py = light.height - 1 - Int(yy * scale)
                guard px >= 0, py >= 0, px < light.width, py < light.height else { continue }
                n += 1
                if pixel(lp, light, x: px, y: py) == pixel(dp, dark, x: px, y: py) { same += 1 }
            }
        }
        XCTAssertGreaterThan(n, 100)
        XCTAssertGreaterThan(Double(same) / Double(n), 0.99, "the figure's pixels are the same in both appearances")
    }

    /// Evidence pairs of a few parity fixtures, when they exist.
    func testWriteEvidencePairs() throws {
        guard ProcessInfo.processInfo.environment["FLASHTEX_V3_DARK_PNG"] != nil else { throw XCTSkip("set FLASHTEX_V3_DARK_PNG") }
        for name in ["real-world__plain-article", "real-world__thesis-chapter", "real-world__beamer-madrid", "real-world__hyperref-toc"] {
            let fx = Self.repoRoot.appendingPathComponent("target/dl3-positions/\(name)/display.dl3")
            guard let data = try? Data(contentsOf: fx) else { continue }
            let doc = try DL3Document(frames: Array(data))
            guard let page = doc.orderedPages.first(where: { !$0.needsPDFFallback(forms: doc.forms) }) else { continue }
            if let l = DL3Renderer.rasterize(page, forms: doc.forms, scale: 1.5) { save(l, "\(name)-p\(page.page.index + 1)-light") }
            if let d = DL3Renderer.rasterize(page, forms: doc.forms, scale: 1.5, appearance: .dark) { save(d, "\(name)-p\(page.page.index + 1)-dark") }
        }
    }
}
