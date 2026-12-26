import Foundation
import XCTest
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
@testable import FlashTeXMac

/// The caret's page reaches main at once (EngineV3Delivery.post). The reader
/// thread draws it but leaves its install to main, which puts the caret mark
/// in the same commit (EngineV3CaretMark.swift). Drains of the host's events
/// are kept a frame apart (`frameNs`), and the compile's earlier events
/// (STARTED, SOURCES) had just started one, so the page waited for the rest
/// of that frame: 8 ms of each key's way to the screen on infdesc-x2's late
/// page (release real-doc harness).
@MainActor
final class EngineV3CaretPageDeliveryTests: XCTestCase {
    override func setUp() { OwnerStateGuard.install() }

    private func fixturePage() throws -> DL3PreparedPage {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("FlashTeXDisplayListV3Tests/Fixtures/beamer-overlays.dl3")
        return try XCTUnwrap(try DL3Document(frames: Array(try Data(contentsOf: url))).orderedPages.first)
    }

    /// Runs main's run loop for `seconds` (its blocks and timers).
    private func spin(_ seconds: CFTimeInterval) { _ = CFRunLoopRunInMode(.defaultMode, seconds, false) }

    func testTheCaretsPageIsNotHeldForTheNextFrame() throws {
        let s = EngineV3Session(smoothFonts: false)
        let delivery: EngineV3Delivery = s.delivery
        let page = try fixturePage()
        // The compile's first event starts a drain.
        delivery.post(.started(.object(["id": .int(1), "keep": .bool(true)])), connection: nil)
        let deadline = Date().addingTimeInterval(10)
        while delivery.drains == 0, Date() < deadline { spin(0.0005) }
        XCTAssertEqual(delivery.drains, 1)
        let drained = Date()
        // Its caret page, drawn off main, not installed (`committedNs` nil).
        let raster = EngineV3Raster(image: NSObject(), ticket: EngineV3LayerTarget.ticket(), installNs: 0, committedNs: nil,
                                    pixelsPerPoint: 2, hash: page.page.hash)
        XCTAssertTrue(EngineV3Delivery.waitsForMain(.page(page, compileID: 1, timing: .init(), image: raster)))
        delivery.post(.page(page, compileID: 1, timing: .init(), image: raster), connection: nil)
        spin(0.002)
        let after = Date().timeIntervalSince(drained) * 1000
        XCTAssertNotNil(s.pages[Int(page.page.index)], String(format: "the caret's page was not applied %.1f ms after the last drain", after))
        // A page the reader thread installed itself, or one off screen, keeps the frame's pace.
        var installed = raster
        installed.committedNs = 1
        XCTAssertFalse(EngineV3Delivery.waitsForMain(.page(page, compileID: 1, timing: .init(), image: installed)))
        XCTAssertFalse(EngineV3Delivery.waitsForMain(.page(page, compileID: 1, timing: .init(), image: nil)))
    }
}
