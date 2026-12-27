import XCTest
@testable import FlashTeXMac

/// The order the preview's text is selected in, and what is copied
/// (EngineV3Selection.swift). The drag itself: EngineV3PolishTests.
final class PreviewSelectableTextTests: XCTestCase {
    /// `text` set at 10 pt from `x`, every letter 5 pt wide and a word space
    /// of 3 pt, one word a glyph as the preview's pages are.
    private func set(_ text: String, x: Double, y: Double) -> [PreviewPageText.Word] {
        var out: [PreviewPageText.Word] = [], at = x
        for c in text {
            if c == " " { at += 3; continue }
            out.append(.init(itemIndex: 0, text: String(c), rect: CGRect(x: at, y: y - 10, width: 5, height: 12.5), fontSizePt: 10, baseline: y,
                             sources: [], syntheticReason: nil))
            at += 5
        }
        return out
    }

    private func page(_ words: [[PreviewPageText.Word]]) -> PreviewSelectableText {
        var all = words.flatMap { $0 }
        for i in all.indices { all[i].itemIndex = i }
        return PreviewSelectableText(words: all, rules: [])
    }

    private func everything(_ t: PreviewSelectableText) -> String { t.text(from: t.start, to: t.end) }

    func testLinesSpacesAndLigatures() throws {
        let t = page([set("the \u{FB01}rst line", x: 72, y: 100), set("o\u{FB03}ce", x: 72, y: 112)])
        XCTAssertEqual(everything(t), "the first line\noffice")
        // From inside "first" to the end of "of".
        let from = try XCTUnwrap(t.place(at: CGPoint(x: 94, y: 97))), to = try XCTUnwrap(t.place(at: CGPoint(x: 79, y: 110)))
        XCTAssertEqual(t.text(from: from, to: to), "rst line\no")
        XCTAssertEqual(t.rects(from: from, to: to).count, 2)
    }

    func testASuperscriptIsNotSpacedOff() {
        var two = set("2", x: 77, y: 96)
        two[0].fontSizePt = 7
        XCTAssertEqual(everything(page([set("x", x: 72, y: 100), two, set("is", x: 85, y: 100)])), "x2 is")
    }

    func testTwoColumnsAreReadOneAfterTheOther() throws {
        let line = "about thirty letters of text here"
        var words = [set("a title that runs across both of the columns of this page", x: 100, y: 80)]
        for i in 0 ..< 8 {
            words.append(set("L\(i) " + line, x: 72, y: 110 + Double(i) * 12))
            words.append(set("R\(i) " + line, x: 260, y: 110 + Double(i) * 12)) // the columns share baselines
        }
        let t = page(words)
        let starts = everything(t).components(separatedBy: "\n").map { String($0.prefix(2)) }
        XCTAssertEqual(starts, ["a "] + (0 ..< 8).map { "L\($0)" } + (0 ..< 8).map { "R\($0)" })
        // A drag down the left column takes nothing of the right one.
        let from = try XCTUnwrap(t.place(at: CGPoint(x: 60, y: 107))), to = try XCTUnwrap(t.place(at: CGPoint(x: 250, y: 131)))
        XCTAssertFalse(t.text(from: from, to: to).contains("R"))
    }

    func testATableIsReadRowByRow() {
        var words: [[PreviewPageText.Word]] = []
        for i in 0 ..< 8 {
            words.append(set("row\(i)", x: 72, y: 100 + Double(i) * 12))
            words.append(set("\(i)00", x: 200, y: 100 + Double(i) * 12))
        }
        XCTAssertEqual(everything(page(words)).components(separatedBy: "\n").first, "row0 000")
    }
}
