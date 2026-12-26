import AppKit
import XCTest
@testable import FlashTeXMac

/// The real-doc gate's limits for one phase (`EngineV3RealDocTypingTests.gate`). Without
/// `FLASHTEX_REALDOC_STALL_MS` (the nightly, the reference Mac) one bound, the one-frame budget,
/// and nothing may cross it. With it (the PR job on a GitHub-hosted 3-vCPU VM, #2146: 100 ms there
/// failed 6 of 7 runs, on PRs that never touch the app, by 107-470 ms) the env value is a SOFT
/// budget and three limits apply:
///   - `hard`, max(5 x budget, 500 ms): no key and no turn may cross it. The owner's freeze was
///     1.9 s on main (before #1890 and #1900), about 4 x over;
///   - `allowed`, an eighth of the phase's keys and at least 3 (5 of the 40): at most that many
///     keys over the soft budget. One VM pause late-delivers every key posted during it (run
///     41432961769: turns of 123, 124 and 470 ms back to back made 5 keys late), while a
///     regression that costs every key or every compile a long turn shows up about 40 times;
///   - `allowedTurns`, a quarter of the phase's keys and at least 6 (10 of the 40): at most that
///     many turns over the soft budget. It was `allowed` too (5), and of main's 15 runs after
///     #2154 two failed on it alone, with every key in time or one late: the late phase of
///     42729247445 had 8 turns of 108 to 216 ms (1.20 s in all), that of 42911360260 7 turns of
///     101 to 178 ms (0.96 s). The other 13 had 0 to 4. Turns are counted until the late
///     compile settles, keys only while they are typed, so a VM that runs at half speed while the
///     results arrive makes turns late and no key. Ten is still a quarter of "about 40 times",
///     and what bounds a freeze cut into turns is `totalMs`, as before;
///   - `totalMs`, 3 x `hard`: the turns over the soft budget may add up to at most that, so a
///     freeze cut into turns under `hard` (1.9 s as 5 x 380 ms) still fails. The worst VM noise
///     measured adds up to 1.20 s (42729247445; 0.99 s before it).
struct RealDocStallLimits {
    var soft: Double
    var hard: Double
    var allowed: Int
    var allowedTurns: Int
    var totalMs: Double

    static func of(budgetMs: Double, hosted: Bool, wanted: Int) -> RealDocStallLimits {
        guard hosted else { return RealDocStallLimits(soft: budgetMs, hard: budgetMs, allowed: 0, allowedTurns: 0, totalMs: .infinity) }
        let hard = max(5 * budgetMs, 500)
        return RealDocStallLimits(soft: budgetMs, hard: hard, allowed: max(3, wanted / 8), allowedTurns: max(6, wanted / 4), totalMs: 3 * hard)
    }

    var text: String {
        allowed == 0 ? "budget \(soft) ms"
            : "soft budget \(soft) ms, \(allowed) keys and \(allowedTurns) turns allowed over it, hard limit \(hard) ms, \(totalMs) ms in all"
    }

    /// The misses of one phase: each key's way into the text storage (ms, in the order typed) and
    /// main's run-loop turns (ms, and when from the phase's start). Empty: the phase passed.
    func misses(_ name: String, keysMs: [Double], turns: [(ms: Double, atMs: Double)]) -> [String] {
        var out: [String] = []
        let late = keysMs.enumerated().filter { $0.element > soft }
        let lateText = late.prefix(8).map { "key \($0.offset) \(String(format: "%.1f", $0.element)) ms" }.joined(separator: ", ")
        if late.contains(where: { $0.element > hard }) {
            out.append("\(name): a key reached the text storage after the hard limit (\(text)): " + lateText)
        } else if late.count > allowed {
            out.append("\(name): \(late.count) of \(keysMs.count) keys reached the text storage later than the budget (\(text)): " + lateText)
        }
        let stalls = turns.filter { $0.ms > soft }.sorted { $0.ms > $1.ms }
        let stallText = stalls.prefix(8).map { String(format: "%.1f ms at +%.0f ms", $0.ms, $0.atMs) }.joined(separator: ", ")
        let total = stalls.reduce(0.0) { $0 + $1.ms }
        if stalls.contains(where: { $0.ms > hard }) {
            out.append("\(name): a main run-loop turn over the hard limit (\(text)), longest " + stallText)
        } else if stalls.count > allowedTurns {
            out.append("\(name): \(stalls.count) main run-loop turns over the budget (\(text)), longest " + stallText)
        } else if total > totalMs {
            out.append("\(name): main run-loop turns over the budget add up to \(String(format: "%.0f", total)) ms (\(text)): " + stallText)
        }
        return out
    }
}

/// REAL-DOC-GATE's app-level gate (2026-10-24). The owner typed on page 883 of Infinite Descent ×2
/// (1,152 pages, the second copy's real-numbers chapter): each key took 32 s to reach the
/// preview, and the editor froze. T7 gated generated documents only, and EditorInstantTests'
/// cold-compile case feeds synthetic host events, so neither saw it.
///
/// The whole app (ContentView, engine v3, a real `flashtex-host`) opens the real book, switches
/// to the chapter file of the edited page, and types keys 50 ms apart (`ClockTypist`, from another
/// thread, as an input source arrives):
///   - `cold`: while the document's first compile is still streaming its pages in;
///   - `converging` (only with `FLASHTEX_REALDOC_CONVERGING=N`, N keys; reported, not gated): at
///     the late page while the open still converges, in its pass from the start after the tools;
///   - `late`: once it has settled, at the late page, where each key starts the long compile;
///     timing goes on until that compile has settled again (or 120 s), since a freeze may come
///     when its results arrive.
/// Each phase also reports keystroke to pixels (`EngineV3Latency`: key to the commit of the first
/// changed page on screen, DESIGN.md §1.2's gated quantity; the hosted window is off any screen, so
/// no vsync or presented time); the late phase must time every key it typed.
/// It fails when, in either phase, any main run-loop turn is longer than one frame
/// (`MainThreadStall.frameMs`, 16 ms), or any key is not in the editor's text storage within that
/// of being posted, or a key is never handled. `FLASHTEX_REALDOC_STALL_MS` (100 in the PR CI's
/// hosted job) makes the frame a soft budget with a hard limit, a count and a total (`RealDocStallLimits`).
///
/// The document: `FLASHTEX_REALDOC_DIR` (an unpacked infdesc-x2 tree: `tools/incr-bench/mkbook.py
/// infdesc-x2`), entry `FLASHTEX_REALDOC_MAIN` (default `infdesc-x2.tex`), the edited chapter
/// `FLASHTEX_REALDOC_EDIT` (default `x2/book/real-numbers/inequalities.tex`, the owner's page
/// 883) and the line `FLASHTEX_REALDOC_LINE` (default 112, a prose line on page 887 of the oracle's
/// 1,152). Without the document the test skips; `FLASHTEX_REQUIRE_REALDOC=1` (ci.yml's
/// `real-doc gate` job) makes that a failure. `scripts/realdoc-gate.sh` runs it locally.
///
/// Profiling the late phase locally (lane app-stall, 2026-12-12): `FLASHTEX_REALDOC_PROBE=1`
/// prints main's named sections over it (`MainThreadProbe`: count, total, longest);
/// `FLASHTEX_REALDOC_GO_FILE=<path>` writes `<path>.ready` (the test's pid) before the late phase
/// and waits for `<path>` (up to 120 s), so a profiler can attach first (`xctrace record
/// --template 'Time Profiler' --attach <pid>`); `FLASHTEX_REALDOC_SKIP_COLD=1` skips the cold
/// phase, so the first compile settles as on the hosted VM (a slower first compile is over
/// before typing changes it: 1,152 pages after the `.aux` rerun, where this Mac's faster
/// one typed into can settle elsewhere).
@MainActor
final class EngineV3RealDocTypingTests: XCTestCase {
    private var env = EnvironmentOverride()
    private var window: NSWindow?

    override func setUp() async throws {
        OwnerStateGuard.install()
        if ProcessInfo.processInfo.environment["FLASHTEX_V3_CACHE"] == nil {
            env.set("FLASHTEX_V3_CACHE", FileManager.default.temporaryDirectory.appendingPathComponent("realdoc-\(getpid())").path)
        }
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
        env.restore()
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

    struct Phase {
        var name: String
        var keys: [ClockTypist.Key]
        var report: MainThreadStallMonitor.Report
        var wanted: Int
        /// Keystroke to pixels (`EngineV3Latency`): the phase's keys painted on screen, the ones
        /// whose compile changed no page on screen, no page at all, or had not painted when the
        /// phase ended.
        var pixels: [EngineV3Latency.Sample] = []
        var offscreen = 0, unchanged = 0, pending = 0
        var summary: [String: Any] {
            ["keys": keys.count, "wanted": wanted, "key_to_storage_ms": MainThreadStall.stats(keys.map(\.ms)),
             "not_in_storage": keys.filter { !$0.inStorage }.count, "main": report.summary,
             "key_to_commit_ms": MainThreadStall.stats(pixels.map(\.ms)),
             "offscreen": offscreen, "unchanged": unchanged, "pending": pending,
             "stages": EngineV3Latency.stageStats(pixels)]
        }
    }

    /// Types `count` keys 50 ms apart while the monitor runs; after typing, `settle` runs (on
    /// main, still monitored) before the monitor stops.
    private func typePhase(_ name: String, _ count: Int, into tv: NSTextView, session: EngineV3Session,
                           settle: (() async throws -> Void)? = nil) async throws -> Phase {
        let env = ProcessInfo.processInfo.environment
        let bodies = env["FLASHTEX_REALDOC_BODIES"] == "1"
        if bodies { ViewBodyProbe.start() }
        defer { if bodies { ViewBodyProbe.stop(); print("RealDocTyping \(name) bodies: \(ViewBodyProbe.counts.sorted { $0.key < $1.key })") } }
        let l = session.latency
        let (samples0, offscreen0, unchanged0) = (l.samples.count, l.offscreenCount, l.unchanged)
        let monitor = MainThreadStallMonitor()
        print("RealDocTyping \(name): main's QoS class \(qos_class_self().rawValue), host pid \(session.hostPID.map { String($0) } ?? "-")")
        // The hosted job (`FLASHTEX_REALDOC_STALL_MS`) samples main from half its soft budget, so a
        // turn over the budget comes with its stacks in the log; `FLASHTEX_REALDOC_SAMPLE_MS` sets
        // the threshold anywhere (0: every turn).
        let hosted = env["FLASHTEX_REALDOC_STALL_MS"].flatMap(Double.init) != nil
        monitor.start(sampleAfterMs: env["FLASHTEX_REALDOC_SAMPLE_MS"].flatMap(Double.init) ?? (hosted ? budgetMs / 2 : nil))
        let keys = await ClockTypist().type(count, into: tv, timeout: Double(count) * 0.05 + 120) { [weak session] ns in
            session?.nextKeystrokeNs = ns
        }
        try await Task.sleep(nanoseconds: 200_000_000)
        try? await settle?()
        var phase = Phase(name: name, keys: keys, report: monitor.stop(), wanted: count)
        let firstKey = keys.map(\.postedNs).min() ?? 0
        phase.pixels = l.samples.dropFirst(min(samples0, l.samples.count)).filter { $0.keyNs >= firstKey }
        (phase.offscreen, phase.unchanged, phase.pending) = (l.offscreenCount - offscreen0, l.unchanged - unchanged0, l.pendingCount)
        // What main did in the turns over the budget (`FLASHTEX_REALDOC_SAMPLE_REPORT_MS` overrides).
        if let sampler = monitor.sampler {
            let report = env["FLASHTEX_REALDOC_SAMPLE_REPORT_MS"].flatMap(Double.init) ?? (env["FLASHTEX_REALDOC_SAMPLE_MS"] == nil ? budgetMs : sampler.thresholdMs)
            sampler.report(prefix: "RealDocTyping \(name) sample", reportMs: report)
        }
        if let d = try? JSONSerialization.data(withJSONObject: phase.summary, options: [.sortedKeys]) {
            print("RealDocTyping \(name): " + String(decoding: d, as: UTF8.self))
        }
        return phase
    }

    /// `FLASHTEX_REALDOC_SCROLL=<seconds>` (reported, not gated): once the first compile has
    /// settled, scrolls the preview down and back at `FLASHTEX_REALDOC_SCROLL_SPEED` pt/s (default
    /// 2400) in 8 ms steps from main, as a trackpad does, and prints main's turns, the longest
    /// scroll step and the tile jobs (all off main), like `EngineV3ScrollBench` but in the
    /// off-screen hosted window.
    private func scrollPhase(_ seconds: Double, session s: EngineV3Session) async throws {
        let e = ProcessInfo.processInfo.environment
        let speed = e["FLASHTEX_REALDOC_SCROLL_SPEED"].flatMap(Double.init) ?? 2400
        guard let pages = s.view, let scroll = pages.enclosingScrollView else { XCTFail("scroll: no preview"); return }
        let clip = scroll.contentView
        EngineV3TileGrid.resetCounters()
        let monitor = MainThreadStallMonitor()
        monitor.start()
        var steps: [Double] = []
        var direction: CGFloat = 1
        var last = MainThreadStall.nowNs()
        let end = last + UInt64(seconds * 1e9)
        while MainThreadStall.nowNs() < end {
            try await Task.sleep(nanoseconds: 8_000_000)
            let now = MainThreadStall.nowNs()
            let dt = Double(now &- last) / 1e9
            last = now
            let live = s.view ?? pages
            let maxY = max(0, live.frame.height - clip.bounds.height)
            var y = clip.bounds.origin.y + direction * CGFloat(speed * dt)
            if y >= maxY { y = maxY; direction = -1 } else if y <= 0 { y = 0; direction = 1 }
            let t0 = MainThreadStall.nowNs()
            clip.scroll(to: NSPoint(x: clip.bounds.origin.x, y: y))
            scroll.reflectScrolledClipView(clip)
            steps.append(Double(MainThreadStall.nowNs() &- t0) / 1e6)
        }
        let report = monitor.stop()
        let summary: [String: Any] = ["seconds": seconds, "speed": speed, "steps": steps.count, "scroll_step_ms": MainThreadStall.stats(steps),
                                      "main": report.summary, "tile_jobs_off_main": EngineV3TileGrid.jobs, "tile_job_ms_max": EngineV3TileGrid.maxJobMs,
                                      "tiled": pages.tiled, "pages": s.pageCount]
        if let d = try? JSONSerialization.data(withJSONObject: summary, options: [.sortedKeys]) {
            print("RealDocTyping scroll: " + String(decoding: d, as: UTF8.self))
        }
    }

    /// The budget: one frame (`MainThreadStall.frameMs`), or `FLASHTEX_REALDOC_STALL_MS` (the PR
    /// CI's hosted job uses 100 ms as a soft budget, see `RealDocStallLimits`: a shared 3-vCPU VM has hiccups
    /// of its own; the one-frame bound stays the nightly's and the reference's).
    private var budgetMs: Double {
        ProcessInfo.processInfo.environment["FLASHTEX_REALDOC_STALL_MS"].flatMap(Double.init) ?? MainThreadStall.frameMs
    }

    private func gate(_ p: Phase) {
        let hosted = ProcessInfo.processInfo.environment["FLASHTEX_REALDOC_STALL_MS"].flatMap(Double.init) != nil
        let limits = RealDocStallLimits.of(budgetMs: budgetMs, hosted: hosted, wanted: p.wanted)
        XCTAssertEqual(p.keys.count, p.wanted, "\(p.name): \(p.wanted - p.keys.count) of \(p.wanted) keys never handled")
        let missing = p.keys.filter { !$0.inStorage }.count
        XCTAssertEqual(missing, 0, "\(p.name): \(missing) keys not in the editor's text storage")
        let turns = p.report.over(limits.soft).map { (ms: $0.ms, atMs: Double($0.startNs &- p.report.startNs) / 1e6) }
        for miss in limits.misses(p.name, keysMs: p.keys.map(\.ms), turns: turns) { XCTFail(miss) }
    }

    /// The limits themselves, on the numbers #2146 measured (no TeX or book needed: this runs in
    /// the mac-app job): every hosted noise run passes, and the freeze fails however it comes.
    func testTheHostedLimitsPassTheMeasuredNoiseAndFailTheFreeze() {
        let hosted = RealDocStallLimits.of(budgetMs: 100, hosted: true, wanted: 40)
        XCTAssertEqual([hosted.hard, Double(hosted.allowed), Double(hosted.allowedTurns), hosted.totalMs], [500, 5, 10, 1500])
        func keys(_ late: [Double]) -> [Double] { late + Array(repeating: 5, count: 40 - late.count) }
        func turns(_ ms: [Double]) -> [(ms: Double, atMs: Double)] { ms.enumerated().map { (ms: $0.element, atMs: Double($0.offset) * 100) } }
        // Every hosted phase that missed 100 ms in #2146's runs and main's 41510925330: the keys
        // and the turns over 100 ms, from the runs' RealDocTyping lines and failures.
        let noise: [(String, [Double], [Double])] = [
            ("41510925330 (main) cold", [107.1], [120.1]),
            ("41466466009 late", [], [118.8]),
            ("41432999342 late", [], [159.3, 121.7, 102.9]),
            ("41432961769 cold", [], [116.0]),
            ("41432961769 late", [253.8, 439.4, 354.3, 275.1, 108.2], [470.5, 138.1, 134.0, 124.0, 123.4]),
            ("41427377621 cold", [], [161.1, 149.7, 142.8]),
            ("41427377621 late", [], [104.4]),
            ("41389406318 cold", [], [102.7]),
            ("41389406318 late", [147.5, 149.5], [197.5, 149.2, 130.5, 116.6]),
            ("41385226411/2 late", [128.8], [238.1]),
            ("41385226411/3 cold", [], [119.1]),
            ("41385226411/3 late", [], [111.1, 103.2]),
            ("41385296674/2 cold", [], [139.3]),
            ("41385296674/2 late", [142.9], [232.1, 113.6, 107.2]),
            ("41385296674/3 cold", [], [143.9]),
            ("41385296674/3 late", [106.7], [107.1]),
            // main after #2154: the two runs that failed on the count of turns alone (5 allowed then)
            ("42729247445 (main) late", [120.2], [215.5, 185.8, 163.3, 149.7, 140.7, 127.1, 113.9, 107.6]),
            ("42911360260 (main) late", [], [178.2, 173.8, 154.3, 129.3, 115.9, 109.1, 100.7]),
        ]
        for (name, k, t) in noise {
            XCTAssertEqual(hosted.misses(name, keysMs: keys(k), turns: turns(t)), [], name)
        }
        let freezes: [(String, [Double], [Double])] = [
            ("the owner's freeze: one 1.9 s turn", [1900, 1850, 1800], [1900]),
            ("1.9 s cut into 5 turns of 380 ms", [380, 340, 300], [380, 380, 380, 380, 380]),
            // REVIEW-C's Q1: 5 x 300 ms (1.5 s, the total's bound) plus four turns of 100 ms (not
            // over the soft budget). The turns pass; the keys typed 50 ms apart during each 300 ms
            // pause do not (four of them over 100 ms per pause).
            ("1.9 s as 5 x 300 ms and 4 x 100 ms", Array(repeating: [300.0, 250, 200, 150], count: 5).flatMap { $0 },
             [300, 300, 300, 300, 300, 100, 100, 100, 100]),
            ("every compile costs main a 150 ms turn", [], Array(repeating: 150, count: 40)),
            // over a quarter of the keys' number of long turns, under the total and with no key late: the count
            ("eleven turns of 130 ms", [], Array(repeating: 130, count: 11)),
            ("every key 120 ms late", Array(repeating: 120, count: 40), []),
        ]
        for (name, k, t) in freezes {
            XCTAssertFalse(hosted.misses(name, keysMs: keys(k), turns: turns(t)).isEmpty, name)
        }
        // Without the env (nightly, reference): one frame, nothing over it.
        let frame = RealDocStallLimits.of(budgetMs: MainThreadStall.frameMs, hosted: false, wanted: 40)
        XCTAssertFalse(frame.misses("one late turn", keysMs: keys([]), turns: turns([17])).isEmpty)
        XCTAssertEqual(frame.misses("all within a frame", keysMs: keys([]), turns: turns([16])), [])
    }

    func testTypingOnALatePageOfARealBookNeverStallsTheEditor() async throws {
        let e = ProcessInfo.processInfo.environment
        guard let dir = e["FLASHTEX_REALDOC_DIR"], !dir.isEmpty else {
            let why = "set FLASHTEX_REALDOC_DIR to an unpacked infdesc-x2 (tools/incr-bench/mkbook.py infdesc-x2; scripts/realdoc-gate.sh)"
            if e["FLASHTEX_REQUIRE_REALDOC"] == "1" { XCTFail("FLASHTEX_REQUIRE_REALDOC=1: " + why); return }
            throw XCTSkip(why)
        }
        try EngineV3TestHost.require()
        let main = e["FLASHTEX_REALDOC_MAIN"] ?? "infdesc-x2.tex"
        let edit = e["FLASHTEX_REALDOC_EDIT"] ?? "x2/book/real-numbers/inequalities.tex"
        let line = Int(e["FLASHTEX_REALDOC_LINE"] ?? "") ?? 112
        let keys = Int(e["FLASHTEX_REALDOC_KEYS"] ?? "") ?? 40

        let model = ShellModel()
        _ = model.openTex(at: URL(fileURLWithPath: dir).appendingPathComponent(main))
        model.engineV3Enabled = true
        model.autoCompile = true
        let (window, tv) = try await MainThreadStall.hostEditor(model)
        self.window = window
        defer { model.engineV3.stop() }
        let s = model.engineV3
        try await EngineV3TestHost.awaitReady(s)
        try await waitUntil("the first page", timeout: 600) { s.pageCount > 0 }
        let switched = await model.openAndSwitch(edit, role: .opened) { XCTFail("opening \(edit): \($0)") }
        XCTAssertTrue(switched)
        try await waitUntil("the editor showing \(edit)", timeout: 30) { model.activePath.hasSuffix(edit) }
        try await Task.sleep(nanoseconds: 300_000_000)

        // The caret: inside a word just after the middle of the given line.
        func placeCaret() throws {
            let ns = tv.string as NSString
            var start = 0
            for _ in 1 ..< line {
                let r = ns.range(of: "\n", range: NSRange(location: start, length: ns.length - start))
                guard r.location != NSNotFound else { XCTFail("\(edit) has fewer than \(line) lines"); throw CancellationError() }
                start = r.location + 1
            }
            let end = ns.range(of: "\n", range: NSRange(location: start, length: ns.length - start)).location
            let text = ns.substring(with: NSRange(location: start, length: (end == NSNotFound ? ns.length : end) - start))
            let mid = (text as NSString).range(of: " ", range: NSRange(location: text.utf16.count / 2, length: text.utf16.count / 2))
            XCTAssertNotEqual(mid.location, NSNotFound, "line \(line) of \(edit) is not prose")
            tv.setSelectedRange(NSRange(location: start + mid.location + 3, length: 0))
            tv.window?.makeFirstResponder(tv)
        }
        try placeCaret()

        // cold: typing while the first compile is still running.
        let coldRunning = s.compiling
        let cold = e["FLASHTEX_REALDOC_SKIP_COLD"] == "1" ? Phase(name: "cold", keys: [], report: .init(), wanted: 0)
            : try await typePhase("cold", keys, into: tv, session: s)
        // converging (`FLASHTEX_REALDOC_CONVERGING=N`, N keys; off by default): typing at the late
        // page while the open still converges, in its pass from the start after the tools (DESIGN.md
        // §5.4, the hold of the old run): once the first pass has sent its pages and the next one
        // has sent 50 again (it re-sends them all), each key timed to its pixels. N is made odd:
        // the keys insert a letter and delete it in turn, so an even N's last compile leaves the
        // page as the open's first pass made it, and no page changes until the passes after it.
        if let wanted = Int(e["FLASHTEX_REALDOC_CONVERGING"] ?? ""), wanted > 0 {
            let n = wanted | 1
            var settledAt: (count: Int, installs: Int, at: Date)?
            let until = Date().addingTimeInterval(900)
            while true {
                // (the first pass's end: no page count change for 2 s)
                if let p = settledAt, p.count != s.pageCount { settledAt = nil }
                if settledAt == nil, s.pageCount > 900 { settledAt = (s.pageCount, s.pageInstalls, Date()) }
                if let p = settledAt, Date().timeIntervalSince(p.at) > 2, s.pageInstalls > p.installs + 50 { break }
                guard Date() < until, s.compiling || settledAt == nil else {
                    XCTFail("converging: no next pass of the open seen (pages \(s.pageCount), installs \(s.pageInstalls), compiling \(s.compiling))")
                    throw CancellationError()
                }
                try await Task.sleep(nanoseconds: 20_000_000)
            }
            let running = s.compiling
            try placeCaret()
            model.revealCaretInPreview()
            try await waitUntil("the caret's page on screen in the preview", timeout: 30) {
                model.engineV3CaretTarget().map { s.view?.isOnScreen(page: $0.page) == true } ?? false
            }
            _ = try await typePhase("converging", n, into: tv, session: s) {
                let deadline = Date().addingTimeInterval(120)
                while s.latency.pendingCount > 0, Date() < deadline { try await Task.sleep(nanoseconds: 50_000_000) }
            }
            print("RealDocTyping converging: the open was still compiling when it began: \(running)")
        }
        try await waitUntil("the first compile settled", timeout: 1800) { !s.compiling && s.pageCount > 0 }
        try await Task.sleep(nanoseconds: 500_000_000)
        print("RealDocTyping after the first compile: pages \(s.pageCount), status \(s.statusNote)")

        if let seconds = e["FLASHTEX_REALDOC_SCROLL"].flatMap(Double.init), seconds > 0 { try await scrollPhase(seconds, session: s) }

        // late: typing at the late page, each key a compile there; timed until it settles. The
        // preview shows the caret's page, as when the user types where they look (caret follow
        // does it too, but only after a recompile and a debounce): keystroke to pixels is
        // measured for every key, to the commit of the first changed page on screen.
        try placeCaret()
        if let go = e["FLASHTEX_REALDOC_GO_FILE"] {
            FileManager.default.createFile(atPath: go + ".ready", contents: Data("\(getpid())".utf8))
            let until = Date().addingTimeInterval(120)
            while !FileManager.default.fileExists(atPath: go), Date() < until { try await Task.sleep(nanoseconds: 100_000_000) }
        }
        let probe = e["FLASHTEX_REALDOC_PROBE"] == "1"
        if probe { MainThreadProbe.start() }
        defer {
            if probe {
                MainThreadProbe.stop()
                for (k, b) in MainThreadProbe.buckets.sorted(by: { $0.value.maxNs > $1.value.maxNs }).prefix(12) {
                    print(String(format: "RealDocTyping late section %@: n %d, total %.1f ms, longest %.1f ms", k, b.count, Double(b.totalNs) / 1e6, Double(b.maxNs) / 1e6))
                }
            }
        }
        model.revealCaretInPreview()
        try await waitUntil("the caret's page on screen in the preview", timeout: 30) {
            model.engineV3CaretTarget().map { s.view?.isOnScreen(page: $0.page) == true } ?? false
        }
        let late = try await typePhase("late", keys, into: tv, session: s) {
            let deadline = Date().addingTimeInterval(120)
            while s.compiling, Date() < deadline { try await Task.sleep(nanoseconds: 50_000_000) }
        }
        print("RealDocTyping env: pages \(s.pageCount), status \(s.statusNote), cold phase began during the first compile: \(coldRunning)")
        gate(cold)
        gate(late)
        // The late keys' page is on screen: each key is painted, and timed to its pixels.
        XCTAssertEqual(late.offscreen, 0, "late: keys whose compile painted no page on screen")
        XCTAssertEqual(late.pixels.count, late.keys.count - late.unchanged, "late: keys without a keystroke-to-pixels time")
    }
}
