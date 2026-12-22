import XCTest
@testable import FlashTeXMac

/// #2683: with a 900 pt minimum, two windows tiled as halves of a 14-inch
/// MacBook Pro's 1512 pt screen stayed 900 pt wide, overlapped by 144 pt and
/// ran off the right edge.
final class WindowMinimumTests: XCTestCase {
    func testTwoWindowsTileSideBySideOnCommonLaptopScreens() {
        for screen: CGFloat in [1280, 1440, 1470, 1512] { // 13-inch Air (old and new defaults), 14-inch Pro
            XCTAssertLessThanOrEqual(DS.Layout.windowMinWidth, screen / 2, "two windows fit side by side on a \(screen) pt screen")
        }
    }

    func testTheNarrowLayoutStillFitsWithTheSidebarOpen() {
        let narrowWithSidebar = DS.Layout.railWidth + DS.Layout.sidebarMinWidth + DS.Layout.editorMinWidth
        XCTAssertGreaterThanOrEqual(DS.Layout.windowMinWidth, narrowWithSidebar,
                                    "rail + sidebar + editor at their minimums fit the smallest window")
    }
}
