import AppKit
import XCTest
@testable import FlashTeXMac

/// #2678: the preview's "page N" label sat inside each page's bottom-right
/// corner, over the document's own footer (a metropolis frame number read
/// as a smudged "6⁸"). It now sits under the page, in the gap before the
/// next one.
@MainActor
final class EngineV3PageLabelTests: XCTestCase {
    func testTheLabelIsUnderThePageInsideTheGap() {
        for size in [CGSize(width: 459, height: 594), CGSize(width: 300, height: 225)] { // letter, a 4:3 slide
            let v = EngineV3PageView(frame: CGRect(origin: .zero, size: size))
            v.setLabel(number: 68, dark: false, contentsScale: 2)
            let f = v.labelFrameInView
            XCTAssertFalse(f.intersects(v.bounds), "\(size): the label covers none of the page: \(f)")
            XCTAssertGreaterThanOrEqual(f.minY, v.bounds.maxY, "\(size): below the page's bottom edge (flipped view)")
            XCTAssertLessThanOrEqual(f.maxY, v.bounds.maxY + EngineV3PagesView.gap, "\(size): within the gap, clear of the next page")
            XCTAssertEqual(f.maxX, v.bounds.maxX - 4, accuracy: 0.01, "\(size): right-aligned with the page")
            XCTAssertEqual(v.label.string as? String, "page 68")
        }
    }
}
