import AppKit
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// #2802: the hover popover sits on the line the pointer is on, at its
/// final size from the start.
@MainActor
final class HoverPlacementTests: XCTestCase {
    func testTheAnchorIsTheHoveredLineOfAWrappedFormula() throws {
        let tv = NSTextView(frame: NSRect(x: 0, y: 0, width: 220, height: 400))
        tv.textContainerInset = NSSize(width: 6, height: 10)
        tv.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        // An inline formula (the math preview's range) that starts mid-line and wraps.
        let formula = "$a + b + c + d + e + f + g + h + i + j + k + l + m + n$"
        tv.string = "Some words " + formula + " tail\n"
        let lm = try XCTUnwrap(tv.layoutManager), container = try XCTUnwrap(tv.textContainer)
        lm.ensureLayout(for: container)
        let ns = tv.string as NSString
        let token = ns.range(of: formula)
        let whole = lm.boundingRect(forGlyphRange: lm.glyphRange(forCharacterRange: token, actualCharacterRange: nil), in: container)
        let lineHeight = lm.lineFragmentRect(forGlyphAt: 0, effectiveRange: nil).height
        XCTAssertGreaterThan(whole.height, lineHeight * 1.5, "the token wraps onto a second line")

        let origin = tv.textContainerOrigin
        let secondLineY = whole.maxY - lineHeight / 2 + origin.y
        let anchor = HoverController.anchorRect(for: token, in: tv, near: NSPoint(x: 20, y: secondLineY))
        XCTAssertLessThanOrEqual(anchor.height, lineHeight + 0.5, "one line, not the token's two-line box")
        XCTAssertTrue(anchor.minY <= secondLineY && secondLineY < anchor.maxY, "the line under the pointer: \(anchor) vs y \(secondLineY)")

        let firstLineY = whole.minY + lineHeight / 2 + origin.y
        let first = HoverController.anchorRect(for: token, in: tv, near: NSPoint(x: 200, y: firstLineY))
        XCTAssertTrue(first.minY <= firstLineY && firstLineY < first.maxY)
        XCTAssertGreaterThan(first.minX, origin.x + 10, "starts at the token, not the line's left edge")
    }

    func testTheContentHasItsFittedSizeBeforeItIsShown() {
        let info = EditorIntelligence.QuickInfo(title: "thmCauchyImpliesConvergent", detail: "Label reference",
                                                documentation: "Theorem — line 840 in book/real-numbers/completeness-convergence.tex\n⌘-click to go to \\label{thmCauchyImpliesConvergent}.",
                                                range: NSRange(location: 0, length: 4))
        let host = HoverController.fittedHost(QuickInfoView(info: info))
        XCTAssertEqual(host.sizingOptions, [], "the size does not change after the popover is placed")
        let size = host.preferredContentSize
        XCTAssertGreaterThan(size.width, 0); XCTAssertGreaterThan(size.height, 20)
        XCTAssertLessThanOrEqual(size.width, DS.Layout.quickInfoMaxWidth + 1)
    }
}
