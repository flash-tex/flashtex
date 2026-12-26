import AppKit
import XCTest
@testable import FlashTeXMac

/// Typing at places of a real book the user has just gone to (lane inf-speed, 2026-12-26). The owner
/// clicked on line 537 of Infinite Descent's discrete-random-variables.tex and each key took 747 ms;
/// EngineV3RealDocTypingTests passed, since it types at one place, warmed by its own first keys.
///
/// The whole app on a real host opens the book in the owner's setup (Vim keys, a narrow window, the
/// dark preview) and lets it settle. At each place it opens the chapter, clicks the line, waits as
/// long as a hand takes to go from the mouse to the keys, and types words:
///   - `cold`: `FLASHTEX_PLACES_KEYS` keys (24) on a clock, 120 ms apart, the first of which is the
///     first key there;
///   - `steady`: the same number again after a pause, 100-200 ms apart with a longer stop at every
///     third word.
/// Per key: key to the commit of its page on screen (DESIGN.md §1.2's quantity), split into the
/// host's share (COMPILE sent to the page read) and the app's (the rest), and whether its own compile
/// painted it. It prints one line per place and, with `FLASHTEX_PLACES_OUT=<path>`, writes every key.
/// It reports; `FLASHTEX_PLACES_LIMIT_MS=<ms>` (a quiet reference Mac: 16) makes a later key fail.
///
/// `FLASHTEX_PLACES_DIR` is an unpacked infdesc (mkbook.py infdesc) with entry `FLASHTEX_PLACES_MAIN`
/// (default infdesc.tex); without it the test skips. `FLASHTEX_PLACES=file:line,…` replaces the six.
@MainActor
final class EngineV3RealDocPlacesTests: XCTestCase {
    private var env = EnvironmentOverride()
    private var window: NSWindow?

    static let places = ["book/probability-theory/discrete-random-variables.tex:537",
                         "book/logical-structure/propositional-logic.tex:574",
                         "book/number-theory/modular-arithmetic.tex:511",
                         "book/functions/functions.tex:317",
                         "book/infinity/cardinality.tex:201",
                         "book/additional-topics/structural-induction.tex:472"]

    override func setUp() async throws {
        OwnerStateGuard.install()
        if ProcessInfo.processInfo.environment["FLASHTEX_V3_CACHE"] == nil {
            env.set("FLASHTEX_V3_CACHE", FileManager.default.temporaryDirectory.appendingPathComponent("places-\(getpid())").path)
        }
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
        env.restore()
    }

    private struct Key: Codable {
        var place: String, phase: String, index: Int, page: Int?
        var ms: Double?, hostMs: Double?, appMs: Double?, handledMs: Double
        /// Its own compile painted it (a later one's page came first otherwise).
        var own: Bool
        /// The stages of the app's share: key to COMPILE sent, page read to commit.
        var toSentMs: Double?, fromReadMs: Double?
    }

    private func waitUntil(_ what: String, timeout: TimeInterval, _ cond: @MainActor () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if cond() { return }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTFail("timed out after \(Int(timeout)) s waiting for \(what)")
        throw CancellationError()
    }

    /// Posts `text`'s keys to main from another thread, key k `gapsMs[k]` after the one before,
    /// whatever main is doing; returns when each was posted and handled, with the compile it sent.
    private func type(_ text: String, gapsMs: [UInt32], into tv: NSTextView, _ s: EngineV3Session) async -> [(posted: UInt64, handled: UInt64, compile: Int)] {
        final class Box: @unchecked Sendable { var keys: [(posted: UInt64, handled: UInt64, compile: Int)] = [] }
        let box = Box(), chars = text.map(String.init), tvRef = Unmanaged.passUnretained(tv)
        let thread = Thread {
            for (k, c) in chars.enumerated() {
                usleep(gapsMs[k] * 1000)
                let posted = MainThreadStall.nowNs()
                MainThreadStall.onMain {
                    let tv = tvRef.takeUnretainedValue()
                    s.nextKeystrokeNs = posted
                    tv.keyDown(with: NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                      windowNumber: tv.window?.windowNumber ?? 0, context: nil, characters: c,
                                                      charactersIgnoringModifiers: c, isARepeat: false, keyCode: c == "\u{1B}" ? 53 : 0)!)
                    box.keys.append((posted, MainThreadStall.nowNs(), s.lastSentID))
                }
            }
        }
        thread.qualityOfService = .userInteractive
        thread.start()
        let deadline = Date().addingTimeInterval(120)
        while box.keys.count < chars.count, Date() < deadline { try? await Task.sleep(nanoseconds: 10_000_000) }
        // Every key painted, or 30 s.
        let settle = Date().addingTimeInterval(30)
        while s.latency.pendingCount > 0, Date() < settle { try? await Task.sleep(nanoseconds: 10_000_000) }
        return box.keys
    }

    func testTheFirstKeysAtSixPlacesOfARealBook() async throws {
        let e = ProcessInfo.processInfo.environment
        guard let dir = e["FLASHTEX_PLACES_DIR"], !dir.isEmpty else {
            throw XCTSkip("set FLASHTEX_PLACES_DIR to an unpacked infdesc (tools/incr-bench/mkbook.py infdesc)")
        }
        try EngineV3TestHost.require()
        let places = e["FLASHTEX_PLACES"].map { $0.split(separator: ",").map(String.init) } ?? Self.places
        let count = Int(e["FLASHTEX_PLACES_KEYS"] ?? "") ?? 24

        let model = ShellModel()
        _ = model.openTex(at: URL(fileURLWithPath: dir).appendingPathComponent(e["FLASHTEX_PLACES_MAIN"] ?? "infdesc.tex"))
        model.engineV3Enabled = true
        model.autoCompile = true
        model.darkPreview = true
        let (window, tv) = try await MainThreadStall.hostEditor(model, size: NSSize(width: 1100, height: 850))
        self.window = window
        (tv as? CompletingTextView)?.vimEnabledOverride = true
        defer { model.engineV3.stop() }
        let s = model.engineV3
        try await EngineV3TestHost.awaitReady(s)
        try await waitUntil("the first compile settled", timeout: 1800) { !s.compiling && s.pageCount > 0 && s.doneCount > 0 }
        try await Task.sleep(nanoseconds: 3_000_000_000)

        // Words of a mathematician's sentence, cut to the count; the last key is never a space.
        let words = "we note that this also holds for every other case in the same way because the sum is finite "
        let text = String(String(repeating: words, count: count / words.count + 1).prefix(count - 1)) + "s"
        var all: [Key] = []
        for place in places {
            let parts = place.split(separator: ":")
            let file = String(parts[0]), line = Int(parts[1])!
            let switched = await model.openAndSwitch(file, role: .opened) { XCTFail("opening \(file): \($0)") }
            XCTAssertTrue(switched)
            try await waitUntil("the editor showing \(file)", timeout: 30) { model.activePath.hasSuffix(file) }
            try await waitUntil("the open's compile", timeout: 120) { !s.compiling }
            try await Task.sleep(nanoseconds: 1_000_000_000)
            // The click: the caret after a word in the line's second half.
            let ns = tv.string as NSString
            var start = 0
            for _ in 1 ..< line { start = NSMaxRange(ns.lineRange(for: NSRange(location: start, length: 0))) }
            let whole = ns.lineRange(for: NSRange(location: start, length: 0))
            let half = NSRange(location: start + whole.length / 2, length: whole.length - whole.length / 2)
            let gap = ns.range(of: "[a-z]{3,} (?=[a-z]{2,} )", options: .regularExpression, range: half)
            guard gap.location != NSNotFound else { XCTFail("\(place) is not prose"); continue }
            window.makeFirstResponder(tv)
            tv.setSelectedRange(NSRange(location: NSMaxRange(gap), length: 0))
            tv.scrollRangeToVisible(tv.selectedRange())
            model.revealCaretInPreview()
            try await waitUntil("the caret's page on screen", timeout: 30) {
                model.engineV3CaretTarget().map { s.view?.isOnScreen(page: $0.page) == true } ?? false
            }
            let page = model.engineV3CaretTarget()?.page
            try await Task.sleep(nanoseconds: 700_000_000)
            _ = await type("i", gapsMs: [1], into: tv, s) // Vim: insert mode
            for phase in ["cold", "steady"] {
                var spaces = 0
                let gaps: [UInt32] = text.enumerated().map { k, c in
                    if phase == "cold" { return 120 }
                    if c == " " { spaces += 1 }
                    return c == " " && spaces % 3 == 0 ? 600 : 100 + UInt32(k * 37 % 101)
                }
                let samples0 = s.latency.samples.count
                let keys = await type(text, gapsMs: gaps, into: tv, s)
                let samples = Dictionary(s.latency.samples.dropFirst(min(samples0, s.latency.samples.count)).map { ($0.keyNs, $0) }, uniquingKeysWith: { a, _ in a })
                func ms(_ a: UInt64?, _ b: UInt64?) -> Double? { a.flatMap { a in b.flatMap { $0 >= a && a > 0 ? Double($0 - a) / 1e6 : nil } } }
                let rows = keys.enumerated().map { k, key -> Key in
                    let q = samples[key.posted]
                    let own = q.map { $0.compile == key.compile } ?? false
                    let host = own ? ms(q?.sentNs, q?.readNs) : nil
                    return Key(place: place, phase: phase, index: k, page: page, ms: q?.ms, hostMs: host, appMs: host.flatMap { h in q.map { $0.ms - h } },
                               handledMs: Double(key.handled - key.posted) / 1e6, own: own,
                               toSentMs: own ? ms(key.posted, q?.sentNs) : nil, fromReadMs: own ? ms(q?.readNs, q?.commitNs) : nil)
                }
                all += rows
                let t = MainThreadStall.stats(rows.compactMap(\.ms)), h = MainThreadStall.stats(rows.compactMap(\.hostMs)), a = MainThreadStall.stats(rows.compactMap(\.appMs))
                func f(_ v: Double?) -> String { v.map { String(format: "%.1f", $0) } ?? "-" }
                var load = [0.0]; getloadavg(&load, 1)
                print("Places \(phase) \(place) page \(page ?? -1): first \(f(rows.first?.ms)) p50 \(f(t["p50"])) p95 \(f(t["p95"])) max \(f(t["max"])) ms"
                    + "; host p50 \(f(h["p50"])) p95 \(f(h["p95"])); app p50 \(f(a["p50"])) p95 \(f(a["p95"]))"
                    + "; own \(rows.filter(\.own).count)/\(rows.count), unpainted \(rows.filter { $0.ms == nil }.count); load \(f(load[0]))")
                XCTAssertEqual(keys.count, text.count, "\(place) \(phase): keys never handled")
                if let limit = e["FLASHTEX_PLACES_LIMIT_MS"].flatMap(Double.init) {
                    let late = rows.filter { !$0.own || ($0.ms ?? .infinity) > limit }
                    XCTAssertTrue(late.isEmpty, "\(place) \(phase): \(late.count) of \(rows.count) keys not painted by their own compile within \(limit) ms")
                }
                try await Task.sleep(nanoseconds: 2_000_000_000)
            }
            _ = await type("\u{1B}", gapsMs: [1], into: tv, s)
        }
        if let out = e["FLASHTEX_PLACES_OUT"] { try JSONEncoder().encode(all).write(to: URL(fileURLWithPath: out)) }
    }
}
