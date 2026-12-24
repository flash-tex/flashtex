import AppKit
import PDFKit
import XCTest
import FlashTeXEditorCore
@testable import FlashTeXMac

/// View › Present (Presentation.swift) without an engine and without
/// windows: what each key does, which display gets what, the show's state,
/// and a page drawn as a slide. The rules are tested in EditorCoreSlidesTests.
@MainActor
final class PresentationTests: XCTestCase {
    override func tearDown() {
        Presentation.shared.end()
        super.tearDown()
    }

    /// `pages` pages of `size`, the left half red and the right half blue.
    private func pdf(pages: Int, size: CGSize) throws -> PDFDocument {
        let data = NSMutableData()
        var box = CGRect(origin: .zero, size: size)
        let consumer = try XCTUnwrap(CGDataConsumer(data: data as CFMutableData))
        let ctx = try XCTUnwrap(CGContext(consumer: consumer, mediaBox: &box, nil))
        for _ in 0..<pages {
            ctx.beginPDFPage(nil)
            ctx.setFillColor(red: 1, green: 0, blue: 0, alpha: 1)
            ctx.fill(CGRect(x: 0, y: 0, width: size.width / 2, height: size.height))
            ctx.setFillColor(red: 0, green: 0, blue: 1, alpha: 1)
            ctx.fill(CGRect(x: size.width / 2, y: 0, width: size.width / 2, height: size.height))
            ctx.endPDFPage()
        }
        ctx.closePDF()
        return try XCTUnwrap(PDFDocument(data: data as Data))
    }

    func testKeys() {
        func key(_ code: UInt16, _ c: String = "", _ m: NSEvent.ModifierFlags = []) -> SlideShow.Action? {
            Presentation.action(keyCode: code, characters: c, modifiers: m)
        }
        for code: UInt16 in [124, 125, 121, 49] { XCTAssertEqual(key(code), .next) }
        for code: UInt16 in [123, 126, 116, 51] { XCTAssertEqual(key(code), .previous) }
        XCTAssertEqual(key(49, " ", .shift), .previous)
        XCTAssertEqual(key(36), .enter)
        XCTAssertEqual(key(53), .cancel)
        XCTAssertEqual(key(115), .first)
        XCTAssertEqual(key(119), .last)
        XCTAssertEqual(key(18, "1"), .digit(1))
        XCTAssertEqual(key(11, "b"), .black)
        XCTAssertEqual(key(47, "."), .black)
        XCTAssertEqual(key(13, "w"), .white)
        XCTAssertNil(key(12, "q", .command), "menu shortcuts stay the menu's")
        XCTAssertNil(key(124, "", .command))
        XCTAssertNil(key(6, "z"))
    }

    func testTheAudienceGetsTheOtherDisplay() {
        XCTAssertTrue(Presentation.displays(count: 1, home: 0, swapped: false) == (0, 0))
        XCTAssertTrue(Presentation.displays(count: 1, home: 0, swapped: true) == (0, 0))
        XCTAssertTrue(Presentation.displays(count: 2, home: 0, swapped: false) == (audience: 1, speaker: 0))
        XCTAssertTrue(Presentation.displays(count: 2, home: 1, swapped: false) == (audience: 0, speaker: 1))
        XCTAssertTrue(Presentation.displays(count: 2, home: 0, swapped: true) == (audience: 0, speaker: 1))
    }

    func testAShowFromStartToEnd() throws {
        let talk = Presentation.shared
        let deck = Presentation.Deck(title: "talk.tex", pdf: try pdf(pages: 3, size: CGSize(width: 160, height: 90)),
                                     notes: [["Hello."], [], ["One.", "Two."]], notesSide: nil)
        talk.begin(deck, at: 0, inWindows: false)
        XCTAssertEqual(talk.position, "Slide 1 of 3")
        XCTAssertEqual(talk.notesText, "Hello.")
        talk.perform(.next)
        XCTAssertEqual(talk.notesText, "")
        talk.perform(.next)
        XCTAssertEqual(talk.notesText, "One.\n\nTwo.")
        talk.perform(.cancel)
        XCTAssertNil(talk.show)
        XCTAssertNil(talk.deck)
        XCTAssertEqual(talk.position, "")
    }

    func testPresentingWithoutPagesSaysWhy() async {
        let model = ShellModel()
        let why = await Presentation.shared.start(model, inWindows: false)
        XCTAssertEqual(why, model.engineV3.exportRefusal())
        XCTAssertNotNil(why)
        XCTAssertNil(Presentation.shared.show)
        XCTAssertFalse(Presentation.shared.preparing)
    }

    // MARK: drawing

    private func colour(_ view: SlideView, _ x: Int, _ y: Int) throws -> [Int] {
        let rep = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(view.bounds.width), pixelsHigh: Int(view.bounds.height),
                                                 bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                                 colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        view.draw(view.bounds)
        NSGraphicsContext.restoreGraphicsState()
        let c = try XCTUnwrap(rep.colorAt(x: x, y: y))
        return [c.redComponent, c.greenComponent, c.blueComponent].map { $0 > 0.5 ? 1 : 0 } // no exact colour: PDF colour is converted
    }

    func testAPageFillsTheScreenItsWayAndBlankScreens() throws {
        XCTAssertEqual(SlideView.fit(CGSize(width: 160, height: 90), in: CGRect(x: 0, y: 0, width: 320, height: 200)), CGRect(x: 0, y: 10, width: 320, height: 180))
        XCTAssertEqual(SlideView.fit(.zero, in: CGRect(x: 0, y: 0, width: 320, height: 200)), .zero)
        let view = SlideView(frame: NSRect(x: 0, y: 0, width: 320, height: 200))
        let document = try pdf(pages: 1, size: CGSize(width: 160, height: 90))
        view.page = document.page(at: 0)
        XCTAssertEqual(try colour(view, 80, 100), [1, 0, 0])
        XCTAssertEqual(try colour(view, 240, 100), [0, 0, 1])
        XCTAssertEqual(try colour(view, 80, 4), [0, 0, 0], "black above the slide")
        view.blank = .white
        XCTAssertEqual(try colour(view, 80, 100), [1, 1, 1])
        view.blank = .black
        XCTAssertEqual(try colour(view, 80, 100), [0, 0, 0])
    }

    func testNotesBesideTheSlideAreNeverShownToTheAudience() throws {
        let view = SlideView(frame: NSRect(x: 0, y: 0, width: 320, height: 180))
        let document = try pdf(pages: 1, size: CGSize(width: 320, height: 90))
        view.page = document.page(at: 0)
        view.side = .right
        for x in [10, 160, 310] { XCTAssertEqual(try colour(view, x, 90), [1, 0, 0], "only the left half, at x \(x)") }
        view.part = .notes
        for x in [10, 160, 310] { XCTAssertEqual(try colour(view, x, 90), [0, 0, 1]) }
    }
}
