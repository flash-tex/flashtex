import Foundation
import XCTest
import FlashTeXDisplayListV3
@testable import FlashTeXMac

/// Main-thread cost per compile result (review lane REVIEW-APP, round 5):
/// the pane's error count was recomputed over every diagnostic so far at
/// each error DIAG, O(errors × diagnostics) on main for one run. A book
/// with thousands of recovered errors among its warnings (pdfTeX's 100-error
/// stop is per paragraph) held main for seconds as its DIAGs arrived.
@MainActor
final class EngineV3DiagCostTests: XCTestCase {
    private var env = EnvironmentOverride()

    override func setUpWithError() throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-diag-cost-\(UUID().uuidString)").path)
        env.set("FLASHTEX_HOST", "none")
        env.set("FLASHTEX_BUNDLE_LOCK", "/nonexistent/flashtex-bundle.lock")
        env.set("FLASHTEX_BUNDLE_DIGEST", "")
    }

    override func tearDown() { env.restore() }

    private func diag(id: Int, seq: Int, error: Bool, line: Int) throws -> DL3Diag {
        let json = error
            ? #"{"id":\#(id),"seq":\#(seq),"severity":"error","code":"tex/undefined-control-sequence","origin":"tex","message":"Undefined control sequence","file":"./main.tex","line":\#(line),"col":2,"exact":true}"#
            : #"{"id":\#(id),"seq":\#(seq),"severity":"warning","code":"tex/overfull-hbox","origin":"tex","message":"Overfull \\hbox (1.0pt too wide) in paragraph at lines \#(line)--\#(line)","file":"./main.tex","line":\#(line),"col":0,"exact":true}"#
        return try DL3Diag.decode(Array(json.utf8))
    }

    /// 10,000 DIAGs of one run, one in five an error (recovered: best effort
    /// counts none), handled one by one as a drain applies them: the counts'
    /// work stays near linear in the diagnostics, and the counts at DONE are
    /// exact.
    func testThePanesCountsAreNotRecomputedOverEveryDiagnosticAtEachError() throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        let n = 10_000
        var ds: [DL3Diag] = []
        for k in 0 ..< n { ds.append(try diag(id: 1, seq: k, error: k % 5 == 4, line: k + 1)) }
        s.handle(.started(.object(["id": .int(1)])))
        let visits0 = s.recountVisits
        let t0 = Date()
        for d in ds { s.handle(.diag(d)) }
        let ms = Date().timeIntervalSince(t0) * 1000
        let visits = s.recountVisits - visits0
        print(String(format: "EngineV3DiagCostTests: %d DIAGs handled in %.0f ms, %d diagnostics visited by the counts", n, ms, visits))
        // Before: every error recounted all so far, about n²/10 = 10,000,000 visits.
        XCTAssertLessThan(visits, 50 * n, String(format: "%d visits, %.0f ms", visits, ms))
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(1)]), compileID: 1))
        settle(s)
        XCTAssertEqual(s.errorCount, 0, "recovered errors are warnings in best effort")
        XCTAssertEqual(s.warningCount, n)
    }

    /// Runs main until the DONE's counts made off main are applied.
    private func settle(_ s: EngineV3Session) {
        let deadline = Date().addingTimeInterval(30)
        while !s.countsSettled, Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        XCTAssertTrue(s.countsSettled, "the DONE's counts never came back")
    }

    /// Typing in a long book answers every key with a DONE over the run's
    /// thousands of warnings (each run sends them again): the DONE counts
    /// them off main (lane app-stall: on infdesc-x2's late page these walks
    /// were half of main's longest turns). The counts, the first error and
    /// the status line's "recovered" are exact once they are back.
    func testADoneCountsALongListOffMain() throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        let n = 3_000
        s.handle(.started(.object(["id": .int(1)])))
        for k in 0 ..< n { s.handle(.diag(try diag(id: 1, seq: k, error: k % 100 == 99, line: k + 1))) }
        let visits0 = s.recountVisits
        s.handle(.done(.object(["id": .int(1), "status": .string("error"), "pages": .int(1), "mode": .string("continued")]), compileID: 1))
        XCTAssertEqual(s.recountVisits - visits0, 0, "the DONE walked the diagnostics on main")
        settle(s)
        XCTAssertEqual(s.errorCount, 0, "recovered errors are warnings in best effort")
        XCTAssertEqual(s.warningCount, n)
        XCTAssertNil(s.firstError)
        XCTAssertTrue(s.statusNote.hasPrefix("recovered · continued"), s.statusNote)

        // Counts on their way when the next run starts are the last run's: not applied.
        s.handle(.started(.object(["id": .int(2)])))
        for k in 0 ..< n { s.handle(.diag(try diag(id: 2, seq: k, error: false, line: k + 1))) }
        s.handle(.done(.object(["id": .int(2), "status": .string("ok"), "pages": .int(1)]), compileID: 2))
        s.handle(.started(.object(["id": .int(3)])))
        settle(s)
        XCTAssertEqual(s.warningCount, 0, "a superseded run's counts were applied")
    }

    /// A run's errors as the host sends them, in one drain (typing in a
    /// document with errors answers every key with its errors again): the
    /// counts are made once at the drain's end, not again at each error. A
    /// recount per error walked 200 errors 20,100 times on main per run.
    func testADrainOfErrorsIsCountedOnce() async throws {
        env.set("FLASHTEX_V3_DRAIN_MS", "10000") // one drain, however slow the machine
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        let delivery: EngineV3Delivery = s.delivery
        let n = 200
        s.handle(.started(.object(["id": .int(1)])))
        let visits0 = s.recountVisits
        for k in 0 ..< n { delivery.post(.diag(try diag(id: 1, seq: k, error: true, line: k + 1)), connection: nil) }
        let deadline = Date().addingTimeInterval(30)
        while s.recountVisits == visits0 || delivery.drains == 0, Date() < deadline { try await Task.sleep(nanoseconds: 5_000_000) }
        XCTAssertEqual(delivery.drains, 1)
        XCTAssertEqual(s.recountVisits - visits0, n, "the drain's errors were recounted at each error")
        XCTAssertEqual(s.errorCount + s.warningCount, n, "every error counted by the drain's end")
    }

    /// A few DIAGs (a document's usual handful): each error is counted at
    /// once, before the run ends.
    func testAFewErrorsAreCountedAsTheyArrive() throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        s.handle(.started(.object(["id": .int(1)])))
        let fatal = try DL3Diag.decode(Array(#"{"id":1,"seq":0,"severity":"error","code":"tex/emergency-stop","origin":"tex","message":"Emergency stop","file":"./main.tex","line":3,"col":0,"exact":true}"#.utf8))
        s.handle(.diag(try diag(id: 1, seq: 1, error: false, line: 2)))
        s.handle(.diag(fatal))
        XCTAssertEqual(s.errorCount, 1, "counted before DONE")
        XCTAssertNotNil(s.firstError)
    }
}
