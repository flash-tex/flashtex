import AppKit
import XCTest
@testable import FlashTeXMac

/// #2814: a mouse wheel's scroll of the v3 preview stops it following the
/// caret, as a trackpad's (live) scroll does; before, only the live-scroll
/// notification did, and the next recompile (an outside change on disk)
/// put the preview back at the caret's page.
@MainActor
final class WheelScrollFollowTests: XCTestCase {
    func testAWheelScrollOfThePreviewStopsFollowing() throws {
        let model = ShellModel()
        model.engineV3.model = model // (set when the session starts; no host here)
        let pages = EngineV3PagesView(session: model.engineV3)
        XCTAssertTrue(model.caretFollow.isArmed)
        // A classic wheel's notch: line units, no phase (AppKit posts no live scroll for it).
        let cg = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -3, wheel2: 0, wheel3: 0))
        let wheel = try XCTUnwrap(NSEvent(cgEvent: cg))
        XCTAssertEqual(wheel.phase, [], "a wheel event without a phase")
        pages.scrollWheel(with: wheel)
        XCTAssertFalse(model.caretFollow.isArmed, "the reader scrolled: no more following until an edit")
        model.caretFollow.note(.recompile)
        XCTAssertFalse(model.caretFollow.hasPendingFollow, "a recompile does not follow")
        model.caretFollow.note(.edit)
        XCTAssertTrue(model.caretFollow.isArmed, "an edit re-arms")
    }
}
