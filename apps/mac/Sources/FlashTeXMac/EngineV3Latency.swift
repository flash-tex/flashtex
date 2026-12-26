import Foundation
import os

/// Keystroke → pixels for the engine-v3 preview, by stage.
///
/// A sample runs from the keystroke to the Core Animation commit of the
/// first page on screen its compile changed (and on to the display link's next frame,
/// `vsyncNs`, the frame that shows it). Every stage boundary is also an
/// os_signpost event (subsystem `tech.jay3332.flashtex.mac`, category
/// `EngineV3Latency`; the interval `keystroke-to-pixels` spans send → commit),
/// so Instruments shows the same stages on a timeline.
///
/// Stages (all `CLOCK_UPTIME_RAW` / `DispatchTime` nanoseconds, one clock):
///   key      the key event (or the bench's stamp just before it edits)
///   edit     the change reached the engine-v3 hook: the editor's text
///            storage (fast path) or `ShellModel.updateActiveText`
///   sent     the COMPILE was written to the socket
///   read     the PAGE frame the sample ends on was read off the socket (reader thread)
///   decoded  … decoded
///   prepared … its resources resolved
///   raster0/raster1  its bitmap drawn (reader thread, when on screen)
///   main     it reached the main thread
///   commit   `CATransaction.commit()` + `flush()` installed it
///   vsync    the display link's `targetTimestamp` after the commit
/// plus the host's own `first_page_ms` (COMPILE received → first page) from `DONE`.
@MainActor
final class EngineV3Latency {
    static let signposter = OSSignposter(subsystem: "tech.jay3332.flashtex.mac", category: "EngineV3Latency")

    struct PageTiming: Sendable {
        var readNs: UInt64 = 0, decodedNs: UInt64 = 0, preparedNs: UInt64 = 0
        var raster0Ns: UInt64 = 0, raster1Ns: UInt64 = 0
    }

    struct Sample: Codable {
        var compile: Int
        var page: Int
        var keyNs: UInt64
        var editNs: UInt64?
        var editPath: String?
        var sentNs: UInt64?
        var readNs: UInt64?, decodedNs: UInt64?, preparedNs: UInt64?
        var raster0Ns: UInt64?, raster1Ns: UInt64?
        var mainNs: UInt64?
        /// `install` began: `CATransaction.begin()` (commit + flush follow).
        var installNs: UInt64?
        var commitNs: UInt64
        var vsyncNs: UInt64?
        /// The page's frame went on screen (EngineV3PresentProbe's
        /// `presentedTime`); 0 when that frame was not shown.
        var presentedNs: UInt64?
        var hostFirstPageMs: Double?
        var ms: Double { Double(commitNs &- keyNs) / 1e6 }
        var toVsyncMs: Double? { vsyncNs.map { Double($0 &- keyNs) / 1e6 } }
        var toPresentedMs: Double? { presentedNs.flatMap { $0 > keyNs ? Double($0 - keyNs) / 1e6 : nil } }
    }

    private struct Compile {
        var sentNs: UInt64?
        var editNs: UInt64?
        var editPath: String?
        var page: PageTiming?
        var mainNs: UInt64?
        var interval: OSSignpostIntervalState?
        var hostFirstPageMs: Double?
    }

    private var compiles: [Int: Compile] = [:]
    private var pending: [(compile: Int, ns: UInt64)] = []
    private(set) var samples: [Sample] = []
    /// Keystrokes whose compile changed no page (e.g. a comment).
    private(set) var unchanged = 0
    private var painted: Set<Int> = []
    private var expected: Set<Int> = []
    /// Changed pages of a compile that went to the screen and are not
    /// committed yet (drawn on a queue, or waiting for the drain's layout).
    private var headed: [Int: Int] = [:]
    /// Compiles done (not cancelled) whose changed pages are still on their way.
    private var finished: Set<Int> = []
    /// Keystrokes whose compile changed no page on screen.
    private(set) var offscreenCount = 0
    private var awaitingVsync: [Int] = [] // indexes into samples
    /// Presented times that arrived before their commit's sample, by commit time.
    private var earlyPresented: [UInt64: UInt64] = [:]

    /// A probe reported when the frame carrying the install committed at `commitNs` was shown.
    func presented(commitNs: UInt64, presentedNs: UInt64) {
        var hit = false
        for i in samples.indices.reversed() where samples[i].commitNs == commitNs { samples[i].presentedNs = presentedNs; hit = true }
        if hit { Self.signposter.emitEvent("presented") } else if earlyPresented.count < 256 { earlyPresented[commitNs] = presentedNs }
    }

    func sent(compile: Int, keystrokeNs: UInt64, editNs: UInt64, path: String, at ns: UInt64) {
        prune(newest: compile)
        pending.append((compile, keystrokeNs))
        var c = compiles[compile] ?? Compile()
        c.sentNs = ns; c.editNs = editNs; c.editPath = path
        c.interval = Self.signposter.beginInterval("keystroke-to-pixels", id: Self.signposter.makeSignpostID(), "compile \(compile) \(path)")
        compiles[compile] = c
        Self.signposter.emitEvent("sent", "compile \(compile)")
    }

    /// A changed page of `compile` reached the main thread (timed: the first, or the first after
    /// pages off screen).
    func pageOnMain(compile: Int, timing: PageTiming, at ns: UInt64) {
        expected.insert(compile)
        var c = compiles[compile] ?? Compile()
        guard c.mainNs == nil else { return }
        c.page = timing; c.mainNs = ns
        compiles[compile] = c
        Self.signposter.emitEvent("page-on-main", "compile \(compile)")
    }

    /// A changed page of `compile` is on its way to the screen: its commit
    /// (`committed`) ends the sample.
    func headedOnScreen(compile: Int) {
        guard expected.contains(compile), !painted.contains(compile) else { return }
        headed[compile, default: 0] += 1
    }

    /// A changed page of `compile` is not on screen (`retracted`: one that
    /// `headedOnScreen` reported, laid out off screen after all). The
    /// compile's keys still wait: a later page of the same compile may be on
    /// screen. An edit's own page comes after the earlier pages a reflow or
    /// a convergence pass changed, and a compile cancelled by the next key
    /// leaves its keys to the compile that paints them. They count as off
    /// screen only once the compile is done with nothing on its way (`done`).
    func offscreen(compile: Int, retracted: Bool = false) {
        guard expected.contains(compile), !painted.contains(compile) else { return }
        if retracted, let n = headed[compile] { headed[compile] = n > 1 ? n - 1 : nil }
        // The stages (read … main) are timed on the page the sample ends on: the next changed page.
        if !retracted, headed[compile] == nil { compiles[compile]?.page = nil; compiles[compile]?.mainNs = nil }
        if finished.contains(compile), headed[compile] == nil { dropOffscreen(compile) }
    }

    private func dropOffscreen(_ compile: Int) {
        painted.insert(compile)
        finished.remove(compile)
        headed[compile] = nil
        offscreenCount += pending.filter { $0.compile <= compile }.count
        pending.removeAll { $0.compile <= compile }
        endInterval(compile)
    }

    /// The first changed page of `compile` on screen was committed.
    func committed(compile: Int, page: Int, at ns: UInt64, installNs: UInt64? = nil) {
        guard !painted.contains(compile) else { return }
        painted.insert(compile)
        finished.remove(compile)
        headed[compile] = nil
        Self.signposter.emitEvent("commit", "compile \(compile) page \(page)")
        endInterval(compile)
        let c = compiles[compile]
        let covered = pending.filter { $0.compile <= compile }
        pending.removeAll { $0.compile <= compile }
        for k in covered {
            let t = c?.page
            samples.append(Sample(compile: compile, page: page, keyNs: k.ns, editNs: c?.editNs, editPath: c?.editPath,
                                  sentNs: c?.sentNs, readNs: t?.readNs, decodedNs: t?.decodedNs, preparedNs: t?.preparedNs,
                                  raster0Ns: t.flatMap { $0.raster0Ns == 0 ? nil : $0.raster0Ns },
                                  raster1Ns: t.flatMap { $0.raster1Ns == 0 ? nil : $0.raster1Ns },
                                  mainNs: c?.mainNs, installNs: installNs, commitNs: ns, vsyncNs: nil,
                                  presentedNs: earlyPresented.removeValue(forKey: ns), hostFirstPageMs: c?.hostFirstPageMs))
            awaitingVsync.append(samples.count - 1)
        }
        trim()
    }

    /// The most samples kept: a session types for hours, and the status
    /// bar's median sorts them on every refresh. Enough for a bench run
    /// (EngineV3Bench types a few hundred keys); the oldest go first, 256 at a time.
    static let keep = 2_000

    private func trim() {
        guard samples.count > Self.keep + 256 else { return }
        let drop = samples.count - Self.keep
        samples.removeFirst(drop)
        awaitingVsync = awaitingVsync.compactMap { $0 >= drop ? $0 - drop : nil }
    }

    var wantsVsync: Bool { !awaitingVsync.isEmpty }

    /// Compiles this many behind the newest are settled: a page commits
    /// within a few compiles of its own, or never (it went off screen, a
    /// newer compile replaced it). Their bookkeeping goes, as the samples'
    /// does (`trim`): every keystroke is a compile, and it grew for as long
    /// as the window was open.
    static let compileWindow = 256

    /// Per-compile entries held (tests: stays bounded).
    var heldCompileEntries: Int { compiles.count + painted.count + expected.count + pending.count + headed.count + finished.count }

    private func prune(newest: Int) {
        let limit = 2 * Self.compileWindow
        guard compiles.count > limit || painted.count > limit || expected.count > limit || pending.count > limit
            || headed.count > limit || finished.count > limit else { return }
        let floor = newest - Self.compileWindow
        for (id, c) in compiles where id < floor {
            if let s = c.interval { Self.signposter.endInterval("keystroke-to-pixels", s) }
        }
        compiles = compiles.filter { $0.key >= floor }
        painted = painted.filter { $0 >= floor }
        expected = expected.filter { $0 >= floor }
        headed = headed.filter { $0.key >= floor }
        finished = finished.filter { $0 >= floor }
        pending.removeAll { $0.compile < floor } // never painted, and now never will be
    }

    /// The display link fired: its `targetTimestamp` is when the frame that
    /// carries every commit before this callback is shown.
    func vsync(targetNs: UInt64) {
        for i in awaitingVsync where i < samples.count { samples[i].vsyncNs = targetNs }
        if !awaitingVsync.isEmpty { Self.signposter.emitEvent("vsync") }
        awaitingVsync = []
    }

    func done(compile: Int, cancelled: Bool, hostFirstPageMs: Double?) {
        prune(newest: compile)
        if let hostFirstPageMs {
            compiles[compile, default: Compile()].hostFirstPageMs = hostFirstPageMs
            for i in samples.indices where samples[i].compile == compile { samples[i].hostFirstPageMs = hostFirstPageMs }
        }
        guard !cancelled else { return }
        if expected.contains(compile) {
            // Every changed page has reached main (DONE follows them): none
            // on its way to the screen means none was on screen.
            guard !painted.contains(compile) else { return }
            if headed[compile] == nil { dropOffscreen(compile) } else { finished.insert(compile) }
            return
        }
        // This compile (and any it superseded) changed no page.
        unchanged += pending.filter { $0.compile <= compile }.count
        pending.removeAll { $0.compile <= compile }
        endInterval(compile)
    }

    private func endInterval(_ compile: Int) {
        if let s = compiles[compile]?.interval {
            Self.signposter.endInterval("keystroke-to-pixels", s)
            compiles[compile]?.interval = nil
        }
    }

    var pendingCount: Int { pending.count }
    func reset() {
        compiles = [:]; pending = []; samples = []; unchanged = 0; painted = []; expected = []; offscreenCount = 0; awaitingVsync = []; earlyPresented = [:]
        headed = [:]; finished = []
    }

    /// Medians and p95 of every stage over the samples.
    func stageStats() -> [String: [String: Double]] { Self.stageStats(samples) }

    /// Medians and p95 of every stage over `samples`.
    nonisolated static func stageStats(_ samples: [Sample]) -> [String: [String: Double]] {
        func ms(_ a: UInt64?, _ b: UInt64?) -> Double? {
            guard let a, let b, a > 0, b >= a else { return nil }
            return Double(b - a) / 1e6
        }
        let stages: [(String, (Sample) -> Double?)] = [
            ("key_to_edit_hook", { ms($0.keyNs, $0.editNs) }),
            ("edit_hook_to_sent", { ms($0.editNs, $0.sentNs) }),
            ("sent_to_frame_read", { ms($0.sentNs, $0.readNs) }),
            ("host_first_page", { $0.hostFirstPageMs }),
            ("decode", { ms($0.readNs, $0.decodedNs) }),
            ("prepare", { ms($0.decodedNs, $0.preparedNs) }),
            ("raster", { ms($0.raster0Ns, $0.raster1Ns) }),
            ("raster_to_commit", { ms($0.raster1Ns, $0.commitNs) }),
            ("to_main", { s in ms(s.raster1Ns ?? s.preparedNs, s.mainNs) }),
            ("main_to_commit", { ms($0.mainNs, $0.commitNs) }),
            ("main_to_install", { ms($0.mainNs, $0.installNs) }),
            ("ca_commit_flush", { ms($0.installNs, $0.commitNs) }),
            ("commit_to_vsync", { ms($0.commitNs, $0.vsyncNs) }),
            ("key_to_commit", { $0.ms }),
            ("key_to_vsync", { $0.toVsyncMs }),
            ("commit_to_presented", { s in s.presentedNs.flatMap { $0 > 0 ? ms(s.commitNs, $0) : nil } }),
            ("key_to_presented", { $0.toPresentedMs }),
        ]
        var out: [String: [String: Double]] = [:]
        for (name, f) in stages {
            let v = samples.compactMap(f)
            guard !v.isEmpty else { continue }
            out[name] = ["p50": percentile(v, 50) ?? -1, "p95": percentile(v, 95) ?? -1, "n": Double(v.count)]
        }
        return out
    }
}
