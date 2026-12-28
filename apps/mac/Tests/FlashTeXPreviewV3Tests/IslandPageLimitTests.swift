import CoreGraphics
import Foundation
import XCTest
@testable import FlashTeXPreviewV3

/// A pattern fill is drawn from a one-page PDF keyed by its place on the
/// page, so typing above a hatched chart makes new ones at every edit. The
/// old ones must go: they were all kept until the Mac ran short of memory
/// (0.4 MB per edit for 40 bars).
final class IslandPageLimitTests: XCTestCase {
    private struct Held { weak var page: DL3ShadingPage? }

    func testEditsAboveAPatternDoNotKeepEveryPlacement() throws {
        let dict = Array("<< /Type /Pattern /PatternType 1 /PaintType 2 /TilingType 1 /BBox [-1 -1 4 4] /XStep 3 /YStep 3 /Resources << >> >>".utf8)
        let cell = Array("0.4 w 0 0 m 3.1 3.1 l S".utf8)
        func bar(_ y: Int) -> DL3ShadingPage? {
            DL3Renderer.patternPage(dict, cell: cell, space: "/DeviceRGB", alpha: 1,
                                    content: Data("q /CS0 cs 1 0 0 /P0 scn 1 0 0 1 72 \(y) cm 0 0 8 50 re f Q".utf8))
        }
        let edits = 3 * DL3ShadingPage.countLimit
        var held: [Held] = []
        try autoreleasepool {
            for y in 0 ..< edits { held.append(Held(page: try XCTUnwrap(bar(y)))) }
        }
        XCTAssertLessThanOrEqual(held.filter { $0.page != nil }.count, DL3ShadingPage.countLimit)
        // The placement drawn last is still held: drawing it again makes nothing.
        XCTAssertTrue(try XCTUnwrap(held.last?.page) === bar(edits - 1))
    }

    /// Keys that differ only after a long common start (one pattern, placed
    /// elsewhere) have different hashes; equal bytes are the same key.
    func testPlacementsOfOnePatternHashApart() {
        let start = Data(repeating: 0x20, count: 200)
        let keys = (0 ..< 100).map { DL3PageKey(start + Data("\($0)".utf8)) }
        XCTAssertGreaterThan(Set(keys.map(\.hash)).count, 90)
        XCTAssertEqual(DL3PageKey(start), DL3PageKey(start))
        XCTAssertNotEqual(keys[0], keys[1])
    }
}
