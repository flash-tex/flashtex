import Foundation
import XCTest
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
import FlashTeXProtocol
@testable import FlashTeXMac

/// App-parity rows the new engine's app side carries without a real
/// `flashtex-host` or TeX Live, so they run on the hosted mac-app job
/// (docs/evidence/app-parity-2026-10-05/README.md):
/// - A13: a host that keeps dying is restarted at most three times in a
///   minute, then the session stops with "stopped repeatedly", the pages
///   kept on screen stale (`EngineV3Session.restart`);
/// - A14: ⌘B after that limit starts the host again with a fresh budget
///   (`compileNow`);
/// - D2: Export PDF under v3 refuses a destination changed since it was
///   chosen, before the engine is asked and again when publishing, and keeps
///   the newer file (`ExportSession.startExternal` / `finishExternal`);
/// - B3: an overfull box the host reports (DIAG `tex/overfull-hbox`) is a
///   warning row on its source line in the Problems panel.
@MainActor
final class EngineV3AppParityTests: XCTestCase {
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-app-parity-\(getpid())")
    private var env = EnvironmentOverride()
    private var dir: URL!

    override func setUpWithError() throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", Self.cache.path)
        env.set("FLASHTEX_HOST", "none") // a test that wants a (fake) host sets its own
        // No bundle (never a lock file of this Mac's): nothing asks before the host starts.
        env.set("FLASHTEX_BUNDLE_LOCK", "/nonexistent/flashtex-bundle.lock")
        env.set("FLASHTEX_BUNDLE_DIGEST", "")
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-app-parity-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        env.restore()
        try? FileManager.default.removeItem(at: dir)
        try? FileManager.default.removeItem(at: Self.cache)
    }

    static let document = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n"

    private func v3Model(_ text: String? = nil) -> ShellModel {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: text ?? Self.document, named: "main.tex")
        model.engineV3Enabled = true
        return model
    }

    /// Polls `cond` on the main actor until it holds or `timeout` passes.
    private func waitUntil(_ timeout: TimeInterval, _ cond: @MainActor () -> Bool) async throws -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while !cond() {
            if Date() > deadline { return false }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        return true
    }

    private func failedRepeatedly(_ s: EngineV3Session) -> Bool {
        if case .failed(let why) = s.phase { return why.contains("stopped repeatedly") }
        return false
    }

    private func pagesFixture() throws -> [DL3PreparedPage] {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("FlashTeXDisplayListV3Tests/Fixtures/beamer-overlays.dl3")
        return try DL3Document(frames: Array(Data(contentsOf: url))).orderedPages
    }

    /// #2816: the pill's stale count follows the pages as they arrive. A
    /// compile that restarts the ids (`keep: false`, a cold run) marks every
    /// page stale; each page it sends is current at once on screen, but the
    /// count stayed at the last `markStale` ("1151 stale pages" through the
    /// whole run, with only the tail framed stale).
    func testTheStaleCountFollowsThePagesAsTheyArrive() throws {
        let pages = try pagesFixture()
        XCTAssertGreaterThanOrEqual(pages.count, 3)
        let model = v3Model()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        for p in pages.prefix(3) { s.handle(.page(p, compileID: 1, timing: .init(), image: nil)) }
        XCTAssertEqual(s.staleCount, 0)
        s.handle(.started(.object(["id": .int(2), "keep": .bool(false)])))
        XCTAssertEqual(s.staleCount, 3, "a compile that restarts the ids: every page on screen is stale")
        s.handle(.page(pages[0], compileID: 2, timing: .init(), image: nil))
        XCTAssertEqual(s.staleCount, 2, "page 1 is current again")
        s.handle(.page(pages[1], compileID: 2, timing: .init(), image: nil))
        XCTAssertEqual(s.staleCount, 1)
        XCTAssertEqual(s.stale, [2])
    }

    // MARK: A13 crash limit, A14 retry

    /// A host that dies on every compile but slowly (a malformed font in the
    /// project that crashes the engine after a long compile) never fits
    /// three restarts in the minute; it must still stop after three
    /// restarts that never reached a DONE, not restart forever (lane
    /// TRANSFER-AUDIT). The minute is shrunk to nothing to stand in for the
    /// slow crash.
    func testAHostThatKeepsDyingSlowlyStillStopsAfterThreeRestartsWithoutADone() async throws {
        let fake = "/usr/bin/false"
        try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: fake), "no \(fake)")
        env.set("FLASHTEX_HOST", fake)
        let window = EngineV3Session.restartWindowSeconds
        EngineV3Session.restartWindowSeconds = 0
        defer { EngineV3Session.restartWindowSeconds = window }
        let model = v3Model()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        let stopped = try await waitUntil(20) { self.failedRepeatedly(s) }
        XCTAssertTrue(stopped, "phase \(s.phase), \(s.hostStarts) starts")
        XCTAssertEqual(s.hostStarts, 4, "the first start and three restarts")
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertEqual(s.hostStarts, 4, "no more starts while it is stopped")
        // The text that ended the engine is edited: one try more, and it
        // gives up at once if that ends it too (no user has to know ⌘B).
        model.autoCompile = true
        for n in 5 ... 6 {
            s.textChanged(model: model, activeText: "edited \(n)")
            XCTAssertEqual(s.hostStarts, n, "an edit starts the host")
            let again = try await waitUntil(20) { self.failedRepeatedly(s) }
            XCTAssertTrue(again, "phase \(s.phase), \(s.hostStarts) starts")
            XCTAssertEqual(s.hostStarts, n)
        }
    }

    /// The fake host (`/usr/bin/false`) exits as soon as it starts. The first
    /// start and three restarts within the minute are allowed; the fourth exit
    /// stops the session ("stopped repeatedly"), the pages kept on screen and
    /// stale. ⌘B then starts it again with a fresh budget: four more starts.
    func testAHostThatKeepsDyingStopsAfterThreeRestartsAndCompileRetries() async throws {
        let fake = "/usr/bin/false"
        try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: fake), "no \(fake)")
        // `killStaleHosts` only ever signals a process whose path ends in /flashtex-host.
        XCTAssertFalse(fake.hasSuffix("/flashtex-host"))
        env.set("FLASHTEX_HOST", fake)
        XCTAssertEqual(EngineV3.locateHost()?.path, fake)
        let pages = try pagesFixture()
        XCTAssertGreaterThanOrEqual(pages.count, 2)

        let model = v3Model()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        XCTAssertEqual(s.hostStarts, 1, "enabling v3 starts the host")
        // Two pages on screen before the host's exit reaches the main thread.
        s.handle(.page(pages[0], compileID: 1, timing: .init(), image: nil))
        s.handle(.page(pages[1], compileID: 1, timing: .init(), image: nil))
        XCTAssertEqual(s.pageCount, 2)
        XCTAssertEqual(s.staleCount, 0)

        let stopped = try await waitUntil(20) { self.failedRepeatedly(s) }
        XCTAssertTrue(stopped, "phase \(s.phase), \(s.hostStarts) starts")
        XCTAssertEqual(s.hostStarts, 4, "the first start and three restarts")
        XCTAssertNil(s.hostPID)
        XCTAssertEqual(s.pageCount, 2, "the pages stay on screen")
        XCTAssertEqual(s.staleCount, 2, "every kept page is stale")
        model.flushChrome()
        XCTAssertTrue(model.chrome.staleText?.contains("stopped repeatedly") ?? false, model.chrome.staleText ?? "nil")
        XCTAssertTrue(model.chrome.staleHighlighted)
        // No more starts while it is stopped.
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertEqual(s.hostStarts, 4)

        // A14: ⌘B is a fresh budget.
        s.compileNow(model: model)
        XCTAssertEqual(s.hostStarts, 5, "⌘B starts the host at once")
        let stoppedAgain = try await waitUntil(20) { s.hostStarts == 8 && self.failedRepeatedly(s) }
        XCTAssertTrue(stoppedAgain, "phase \(s.phase), \(s.hostStarts) starts")
        XCTAssertEqual(s.hostStarts, 8, "four more starts: the budget was fresh, not the old one's remainder")
        XCTAssertEqual(s.staleCount, 2)
    }

    // MARK: a connection that finishes after its host was stopped

    /// A stand-in `flashtex-host`: binds `--socket`, says it is listening,
    /// touches `<FAKE_DL3_MARK>` when the app connects, answers the client's
    /// HELLO only after `FAKE_DL3_DELAY` seconds, then reads until EOF.
    static let slowHelloHost = #"""
    #!/usr/bin/python3
    import json, os, socket, struct, sys, time
    path = sys.argv[sys.argv.index("--socket") + 1]
    try: os.unlink(path)
    except OSError: pass
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(path); srv.listen(1)
    print("flashtex-host: listening on " + path, flush=True)
    c, _ = srv.accept()
    open(os.environ["FAKE_DL3_MARK"], "w").close()
    def read(n):
        b = b""
        while len(b) < n:
            d = c.recv(n - len(b))
            if not d: sys.exit(0)
            b += d
        return b
    n = struct.unpack("<I", read(4))[0]; read(n)
    time.sleep(float(os.environ.get("FAKE_DL3_DELAY", "1")))
    body = json.dumps({"protocol": "display-list-v3", "version": [3, 0], "server": "fake"}).encode()
    c.sendall(struct.pack("<I", len(body) + 1) + bytes([0x41]) + body)
    while c.recv(65536): pass
    """#

    /// The host is stopped (the engine turned off, a window going away)
    /// while its HELLO is still being exchanged off the main thread. The
    /// late connection is dropped, not adopted: the session stays idle and
    /// the next start launches a host. Adopting it left the session `.ready`
    /// with no host, and every later start or Cmd-B only "compiled" into a nil
    /// connection, so the preview never came back until relaunch.
    func testAConnectionFinishingAfterStopIsDroppedAndTheNextStartLaunchesAHost() async throws {
        try XCTSkipUnless(FileManager.default.isExecutableFile(atPath: "/usr/bin/python3"), "no python3")
        let script = dir.appendingPathComponent("fake-dl3-host")
        try Self.slowHelloHost.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        let mark = dir.appendingPathComponent("accepted")
        env.set("FLASHTEX_HOST", script.path)
        env.set("FAKE_DL3_MARK", mark.path)
        env.set("FAKE_DL3_DELAY", "1")

        let model = v3Model()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        XCTAssertEqual(s.hostStarts, 1)
        let accepted = try await waitUntil(20) { FileManager.default.fileExists(atPath: mark.path) }
        XCTAssertTrue(accepted, "the app connected to the stand-in host (phase \(s.phase))")
        XCTAssertNotEqual(s.phase, .ready, "HELLO is still pending")

        model.engineV3Enabled = false // stop() while HELLO is in flight
        XCTAssertEqual(s.phase, .idle)
        try await Task.sleep(nanoseconds: 2_500_000_000) // HELLO answered (1 s), the stopped host terminated (1 s grace)
        XCTAssertEqual(s.phase, .idle, "the late connection was not adopted")

        try? FileManager.default.removeItem(at: mark)
        model.engineV3Enabled = true
        XCTAssertEqual(s.hostStarts, 2, "the next start launches a host")
        XCTAssertNotNil(s.hostPID)
        let reconnected = try await waitUntil(20) { s.phase == .ready }
        XCTAssertTrue(reconnected, "the new host's connection is adopted (phase \(s.phase))")
    }

    // MARK: D2 export overwrite conflict

    private struct Snapshot: Equatable {
        var sha256: String?
        var mtime: Date?
        var size: Int?
        init(_ url: URL) {
            sha256 = ExportSession.diskSHA256(url)
            let attrs = try? FileManager.default.attributesOfItem(atPath: url.path)
            mtime = attrs?[.modificationDate] as? Date
            size = attrs?[.size] as? Int
        }
    }

    /// Writes `bytes` at `url` with an old mtime so "unchanged" is provable.
    private func plant(_ url: URL, _ bytes: String) throws -> Snapshot {
        try Data(bytes.utf8).write(to: url)
        try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSince1970: 1_600_000_000)], ofItemAtPath: url.path)
        return Snapshot(url)
    }

    private func leftoverTemps() -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? []).filter { $0.contains(".flashtex-export-") }
    }

    func testV3ExportRefusesADestinationChangedSinceItWasChosen() async throws {
        let model = v3Model()
        defer { model.engineV3Enabled = false }
        XCTAssertTrue(model.engineV3Enabled)

        // Before launch: changed since chosen. Refused before the engine is asked.
        let out = dir.appendingPathComponent("conflict.pdf")
        _ = try plant(out, "first\n")
        let chosen = ExportSession.Destination.recordingCurrentDisk(out)
        let after = try plant(out, "changed by someone else\n")
        let report: ExportSession.Report = await withCheckedContinuation { cont in
            model.exportPDFEngineV3(to: chosen) { cont.resume(returning: $0) }
        }
        let conflict = try XCTUnwrap(report.conflict, "\(report.state)")
        XCTAssertEqual(conflict.kind, .modifiedExternally)
        XCTAssertEqual(conflict.ours, chosen.expectedDiskSHA256)
        XCTAssertEqual(conflict.theirs, after.sha256)
        XCTAssertEqual(report.state, .failed(reason: conflict.exportSummary))
        XCTAssertTrue(conflict.exportSummary.contains("Nothing there was replaced"), conflict.exportSummary)
        XCTAssertEqual(model.captureNote, conflict.exportSummary)
        XCTAssertFalse(model.engineV3.exporting, "the engine was never asked for the PDF")
        XCTAssertEqual(Snapshot(out), after, "the newer file on disk is kept")
        XCTAssertEqual(leftoverTemps(), [])

        // An unchanged destination passes the check; then the engine's own
        // refusal (no host here) is what fails, and nothing is written.
        let same = dir.appendingPathComponent("same.pdf")
        let planted = try plant(same, "%PDF-1.4 existing\n%%EOF\n")
        let r2: ExportSession.Report = await withCheckedContinuation { cont in
            model.exportPDFEngineV3(to: .recordingCurrentDisk(same)) { cont.resume(returning: $0) }
        }
        XCTAssertNil(r2.conflict)
        guard case .failed(let why) = r2.state else { return XCTFail("\(r2.state)") }
        XCTAssertTrue(why.contains("The preview"), why)
        XCTAssertEqual(Snapshot(same), planted)
        XCTAssertEqual(leftoverTemps(), [])

        // On publish: the engine's PDF arrives after the destination changed.
        // Refused, the other writer's file kept, the temp file removed.
        let late = dir.appendingPathComponent("late.pdf")
        _ = try plant(late, "first\n")
        var r3: ExportSession.Report?
        XCTAssertTrue(model.exportSession.startExternal(destination: .recordingCurrentDisk(late), cancel: {}) { r3 = $0 })
        let tampered = try plant(late, "tampered meanwhile\n")
        model.exportSession.finishExternal(pdf: Data("%PDF-1.5\n%%EOF\n".utf8))
        let report3 = try XCTUnwrap(r3)
        XCTAssertEqual(report3.conflict?.kind, .modifiedDuringSave)
        XCTAssertEqual(report3.state, .failed(reason: report3.conflict!.exportSummary))
        XCTAssertEqual(Snapshot(late), tampered, "the other writer's file is kept")
        XCTAssertEqual(leftoverTemps(), [])
    }

    // MARK: corrupt page numbers from the host

    /// Page numbers from a corrupt or buggy host stay bounded: a PAGES
    /// range up to Int64.max, a PAGE at index 2^32 - 16 and a negative DONE
    /// count neither spin the main thread for billions of steps nor trap a
    /// later `0 ..< pageCount` walk.
    func testCorruptPageNumbersFromTheHostStayBounded() throws {
        let model = v3Model()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        let started = Date()
        s.handle(.pages(.object(["stale": .array([.array([.int(0), .int(50_000_000)])])])))
        s.handle(.pages(.object(["current": .array([.array([.int(0), .int(.max)])])])))
        XCTAssertEqual(s.staleCount, 0)
        s.handle(.pages(.object(["stale": .array([.array([.int(-5), .int(3)])])])))
        XCTAssertLessThan(Date().timeIntervalSince(started), 1, "PAGES ranges are clamped, not walked to 50 M")
        XCTAssertLessThanOrEqual(s.staleCount, 4)

        var huge = DL3Page(kind: .page, index: 0xFFFF_FFF0)
        huge.box = [0, 0, 612, 792]
        s.handle(.page(DL3PreparedPage(page: huge, fonts: [:], images: [:]), compileID: 1, timing: .init(), image: nil))
        XCTAssertLessThanOrEqual(s.pageCount, 100_000, "a page beyond any document is ignored")

        s.handle(.done(.object(["status": .string("ok"), "pages": .int(-3)]), compileID: 1))
        XCTAssertGreaterThanOrEqual(s.pageCount, 0)
        XCTAssertEqual(s.pageCount, 0)
    }

    // MARK: B3 box warnings

    /// STARTED, the host's DIAG for an overfull box (as `host/diag.rs` builds
    /// it: severity warning, code `tex/overfull-hbox`, the box's first and
    /// last characters), DONE: a warning row on the box's line. With no
    /// project copy (no host) there is no root to strip, so the DIAG names
    /// the file as TeX opened it.
    func testAnOverfullBoxIsAWarningRowOnItsLine() throws {
        let line3 = "Short words then Antidisestablishmentarianism and more text follows here."
        let text = "\\documentclass{article}\n\\begin{document}\n\(line3)\n\\end{document}\n"
        let model = v3Model(text)
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        s.handle(.started(.object(["id": .int(1)])))
        let json = #"{"id":1,"seq":0,"severity":"warning","code":"tex/overfull-hbox","origin":"tex","message":"Overfull \\hbox (12.5pt too wide) in paragraph at lines 3--3","detail":"\\OT1/cmr/m/n/10 Short words then","file":"./main.tex","line":3,"col":6,"end":{"file":"./main.tex","line":3,"col":45},"lines":[3,3],"exact":true}"#
        s.handle(.diag(try DL3Diag.decode(Array(json.utf8))))
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(1)]), compileID: 1))

        let rows = model.engineV3Diagnostics
        XCTAssertEqual(rows.count, 1, rows.map(\.message).description)
        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(row.severity, .warning)
        XCTAssertEqual(row.message, "Overfull \\hbox")
        XCTAssertEqual(row.code, "tex/overfull-hbox")
        let source = try XCTUnwrap(row.source)
        XCTAssertEqual(source.path, "main.tex")
        let lineStart = Array(text.utf8).count - Array("\(line3)\n\\end{document}\n".utf8).count
        XCTAssertGreaterThanOrEqual(source.startByte, lineStart)
        XCTAssertLessThanOrEqual(source.endByte, lineStart + line3.utf8.count, "on its own line")
        XCTAssertEqual(text.utf8Slice(source.startByte, source.endByte), "words then Antidisestablishmentarianism",
                       "the box's text, first character to last")
        XCTAssertEqual(row.notes?.first, EngineV3Explain.explanation(code: "tex/overfull-hbox", message: ""))
        XCTAssertEqual(s.warningCount, 1)
        XCTAssertEqual(s.errorCount, 0)
        model.flushChrome()
        XCTAssertEqual(model.chrome.problems.warnings, 1)
        XCTAssertEqual(model.chrome.problems.errors, 0)
    }
}
