import XCTest
@testable import FlashTeXMac

/// Keystroke to pixels is timed to the first changed page ON SCREEN, not to the first changed
/// page. On infdesc-x2 (the real-doc gate, a fresh cache) each key typed at page 887 started a
/// compile that first re-sent an early page changed by the convergence pass (pages 25, 26, ...,
/// off screen) and was cancelled by the next key; the compile after the last key re-sent page 68
/// and then the caret's pages 878-880, on screen. The first off-screen page ended every sample, so
/// all 40 keys counted as "off screen" and no pixel time was recorded.
@MainActor
final class EngineV3LatencyOnScreenTests: XCTestCase {
    private let ms: UInt64 = 1_000_000

    private func key(_ l: EngineV3Latency, _ compile: Int) {
        let t = UInt64(compile) * 50 * ms
        l.sent(compile: compile, keystrokeNs: t, editNs: t + ms, path: "x.tex", at: t + 2 * ms)
    }

    private func page(_ l: EngineV3Latency, _ compile: Int, onScreen: Bool) {
        l.pageOnMain(compile: compile, timing: EngineV3Latency.PageTiming(), at: UInt64(compile) * 50 * ms + 10 * ms)
        if onScreen { l.headedOnScreen(compile: compile) } else { l.offscreen(compile: compile) }
    }

    func testAKeyIsTimedToTheFirstChangedPageOnScreen() {
        let l = EngineV3Latency()
        key(l, 1)
        l.pageOnMain(compile: 1, timing: EngineV3Latency.PageTiming(readNs: 55 * ms), at: 56 * ms)
        l.offscreen(compile: 1) // an earlier page the compile also changed
        l.pageOnMain(compile: 1, timing: EngineV3Latency.PageTiming(readNs: 70 * ms), at: 72 * ms)
        l.headedOnScreen(compile: 1) // the edited page
        l.committed(compile: 1, page: 887, at: 50 * ms + 30 * ms)
        l.done(compile: 1, cancelled: false, hostFirstPageMs: 5)
        XCTAssertEqual(l.samples.map(\.page), [887])
        XCTAssertEqual(l.samples.first?.ms, 30)
        XCTAssertEqual(l.samples.first?.readNs, 70 * ms, "the stages are the edited page's")
        XCTAssertEqual(l.samples.first?.mainNs, 72 * ms)
        XCTAssertEqual(l.offscreenCount, 0)
        XCTAssertEqual(l.pendingCount, 0)
    }

    /// Keys typed faster than the compile cancel it; their pixels come with the compile that paints
    /// the page on screen, however many off-screen pages the cancelled ones sent first.
    func testTheKeysOfCancelledCompilesAreTimedToThePageThatPaintsThem() {
        let l = EngineV3Latency()
        for c in 1 ... 3 {
            key(l, c)
            page(l, c, onScreen: false)
            if c < 3 { l.done(compile: c, cancelled: true, hostFirstPageMs: nil) }
        }
        page(l, 3, onScreen: true)
        l.committed(compile: 3, page: 887, at: 3 * 50 * ms + 900 * ms)
        l.done(compile: 3, cancelled: false, hostFirstPageMs: nil)
        XCTAssertEqual(l.samples.map(\.compile), [3, 3, 3])
        XCTAssertEqual(l.samples.map(\.ms), [1000, 950, 900])
        XCTAssertEqual(l.offscreenCount, 0)
    }

    func testACompileThatChangesNoPageOnScreenCountsItsKeysOffScreen() {
        let l = EngineV3Latency()
        key(l, 1)
        page(l, 1, onScreen: false)
        page(l, 1, onScreen: false)
        XCTAssertEqual(l.pendingCount, 1, "a later page may still be on screen")
        l.done(compile: 1, cancelled: false, hostFirstPageMs: nil)
        XCTAssertEqual(l.offscreenCount, 1)
        XCTAssertEqual(l.pendingCount, 0)
        XCTAssertEqual(l.samples.count, 0)
    }

    /// A page drawn on a queue or laid out at the end of the drain lands after the compile's DONE.
    func testAPageOnItsWayToTheScreenAtDoneStillEndsTheSample() {
        let l = EngineV3Latency()
        key(l, 1)
        page(l, 1, onScreen: true)
        l.done(compile: 1, cancelled: false, hostFirstPageMs: nil)
        XCTAssertEqual(l.pendingCount, 1)
        l.committed(compile: 1, page: 3, at: 50 * ms + 20 * ms)
        XCTAssertEqual(l.samples.map(\.ms), [20])

        // Laid out off screen after all (`flushLayout`): off screen.
        key(l, 2)
        page(l, 2, onScreen: true)
        l.done(compile: 2, cancelled: false, hostFirstPageMs: nil)
        l.offscreen(compile: 2, retracted: true)
        XCTAssertEqual(l.offscreenCount, 1)
        XCTAssertEqual(l.pendingCount, 0)
        XCTAssertEqual(l.samples.count, 1)
    }
}
