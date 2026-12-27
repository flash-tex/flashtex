import AppKit
import HostedWindows
import SwiftUI
import XCTest
import FlashTeXDisplayListV3
import FlashTeXProtocol
@testable import FlashTeXMac

/// APP-MAIN-THREAD: a compile's Problems rows are made off the main thread
/// when there are many (`EngineV3ProblemsPipeline`), published on main as one
/// finished model (`ProblemsModel`), and never out of order.
@MainActor
final class EngineV3ProblemsPipelineTests: XCTestCase {
    private var env = EnvironmentOverride()

    override func setUp() async throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", FileManager.default.temporaryDirectory.appendingPathComponent("problems-pipeline-\(getpid())").path)
        env.set("FLASHTEX_HOST", "none") // the test feeds the session
    }

    override func tearDown() async throws { env.restore() }

    static let text = (1 ... 400).map { "Line \($0) of the text." }.joined(separator: "\n") + "\n"

    private func v3Model() -> ShellModel {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: Self.text, named: "main.tex")
        model.engineV3Enabled = true
        model.flushChrome() // the listing the groups are sorted by, before the first compile
        return model
    }

    /// `n` warnings on lines of main.tex, each message its own (`tag` tells two compiles apart).
    static func warnings(_ n: Int, tag: String) -> [DL3JSON] {
        (0 ..< n).map { i in
            .object(["severity": .string("warning"), "message": .string("Overfull \\hbox (\(i)pt too wide) \(tag)"),
                     "file": .string("main.tex"), "line": .int(Int64(i % 400 + 1))])
        }
    }

    /// A compile's frames: STARTED, the warnings, DONE.
    static func compile(_ id: Int, _ warnings: [DL3JSON]) -> [EngineV3Reader.Output] {
        [.started(.object(["id": .int(Int64(id)), "keep": .bool(true)]))] + warnings.map { .diagnostic($0) }
            + [.done(.object(["id": .int(Int64(id)), "status": .string("ok"), "pages": .int(1)]), compileID: id)]
    }

    private func waitUntil(_ what: String, timeout: TimeInterval = 30, _ cond: @MainActor () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while !cond() {
            if Date() > deadline { XCTFail("timed out waiting for \(what)"); return }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }

    /// A long document's rows are made off main: right after the DONE the
    /// main thread has not made them; once published they are what
    /// `EngineV3Session.problems` makes, grouped and counted with them.
    func testManyRowsAreMadeOffTheMainThreadAndPublishedFinished() async throws {
        let model = v3Model()
        defer { model.engineV3.stop() }
        let s = model.engineV3
        let warnings = Self.warnings(500, tag: "a")
        let runs = s.problemsPipeline.runs
        for out in Self.compile(1, warnings) { s.handle(out) }
        XCTAssertEqual(s.problemsInFlight, 1, "500 rows: made on the pipeline's queue")
        XCTAssertTrue(model.engineV3Diagnostics.isEmpty, "not published before they are made")
        try await waitUntil("the rows published") { !s.problemsPending }
        XCTAssertEqual(s.problemsPipeline.runs.offMain, runs.offMain + 1)
        XCTAssertEqual(s.problemsPipeline.runs.onMain, runs.onMain)
        let expected = EngineV3Session.problems(warnings, model: model, projectRoot: nil, texts: model.compiledDocuments)
        XCTAssertEqual(model.engineV3Diagnostics, expected)
        let published = model.engineV3Problems
        XCTAssertEqual(published.groups, EditorDiagnostics.groups(of: expected, documentOrder: published.documentOrder))
        XCTAssertEqual(published.counts.warnings, 500)
        XCTAssertEqual(published.spokenSummary, "500 warnings")
        // The same rows again: the same model, nothing published.
        let revision = model.engineV3MarksRevision
        for out in Self.compile(2, warnings) { s.handle(out) }
        try await waitUntil("the second compile's rows made") { !s.problemsPending }
        XCTAssertTrue(model.engineV3Problems === published, "unchanged rows publish nothing")
        XCTAssertEqual(model.engineV3MarksRevision, revision)
    }

    /// A few rows of a short document are made with the DONE, on main (the
    /// hop would cost more than the work), and are there when it returns.
    func testAFewRowsArePublishedWithTheDone() {
        let model = v3Model()
        defer { model.engineV3.stop() }
        let s = model.engineV3
        let runs = s.problemsPipeline.runs
        for out in Self.compile(1, Self.warnings(3, tag: "a")) { s.handle(out) }
        XCTAssertEqual(s.problemsInFlight, 0)
        XCTAssertEqual(model.engineV3Diagnostics.count, 3)
        XCTAssertEqual(s.problemsPipeline.runs.onMain, runs.onMain + 1)
    }

    /// Few rows can still be much work: every macro in a row's trace is a
    /// search of the texts for its definition, and a row in a file no tab has
    /// open reads the file. Two dozen such rows in a book's chapter held the
    /// main thread 20 to 70 ms at every DONE, in the way of the next key.
    func testFewRowsWithMuchToSearchAreMadeOffTheMainThread() throws {
        func diag(file: String, macros: Int) throws -> DL3Diag {
            try DL3Diag.from(.object([
                "severity": .string("error"), "message": .string("Undefined control sequence"), "file": .string(file), "line": .int(3),
                "trace": .array((0 ..< macros).map { .object(["kind": .string("macro"), "name": .string("\\m\($0)")]) }),
            ]))
        }
        func isSmall(_ diags: [DL3Diag], textBytes: Int) -> Bool {
            let texts = ["main.tex": String(repeating: "x", count: textBytes)]
            let tex = EngineV3ProblemsPipeline.TeXInput(diags: diags, diagnostics: [], texts: texts, documents: texts, roots: ["/copy/"],
                                                        mode: .bestEffort, engine: "pdfLaTeX")
            return EngineV3ProblemsPipeline.Job(tex: tex, clearTeX: false, tools: [], documents: texts, roots: ["/copy/"], texts: texts,
                                                documentOrder: []).isSmall
        }
        XCTAssertTrue(isSmall([try diag(file: "main.tex", macros: 0)], textBytes: 57_000), "a plain row searches nothing")
        XCTAssertTrue(isSmall([try diag(file: "/copy/main.tex", macros: 2)], textBytes: 4_000), "a short document's traced row")
        XCTAssertFalse(isSmall(try (0 ..< 24).map { _ in try diag(file: "main.tex", macros: 4) }, textBytes: 57_000), "96 searches of a chapter")
        XCTAssertFalse(isSmall([try diag(file: "chapters/unopened.tex", macros: 0)], textBytes: 4_000), "a file to read")
        XCTAssertTrue(isSmall([try diag(file: "/usr/share/article.cls", macros: 0)], textBytes: 4_000), "never read: not the project's")
    }

    /// Such rows, made off the main thread, are what they were when made on
    /// it; and an older compile's, still being made when a newer compile's
    /// few come, never replace them.
    func testTracedRowsAreTheSameOffTheMainThreadAndAnOlderCompilesNeverWin() async throws {
        let model = ShellModel()
        model.autoCompile = false
        let macros = (0 ..< 8).map { "\\newcommand{\\m\($0)}{\\undefined\($0)}\n" }.joined()
        model.replaceProject(entryText: macros + String(repeating: "Some words of a chapter.\n", count: 2_000), named: "main.tex")
        model.engineV3Enabled = true
        model.flushChrome()
        defer { model.engineV3.stop() }
        let s = model.engineV3
        func diags(_ n: Int, tag: String) throws -> [DL3Diag] {
            try (0 ..< n).map { i in
                try DL3Diag.from(.object([
                    "id": .int(Int64(i)), "severity": .string("error"), "code": .string("tex/undefined-control-sequence"),
                    "message": .string("Undefined control sequence \(tag) \(i)"), "file": .string("main.tex"), "line": .int(Int64(20 + i)),
                    "trace": .array((0 ..< 8).map { .object(["kind": .string("macro"), "name": .string("\\m\($0)")]) }),
                ]))
            }
        }
        func compile(_ id: Int, _ diags: [DL3Diag]) -> [EngineV3Reader.Output] {
            [.started(.object(["id": .int(Int64(id)), "keep": .bool(true)]))] + diags.map { .diag($0) }
                + [.done(.object(["id": .int(Int64(id)), "status": .string("ok"), "pages": .int(1)]), compileID: id)]
        }
        func rows(_ diags: [DL3Diag]) -> [RuntimeV1.Diagnostic] {
            EngineV3Session.problems(diags: diags, documents: model.documentTexts, roots: [], texts: model.compiledDocuments)
        }
        let first = try diags(24, tag: "a")
        for out in compile(1, first) { s.handle(out) }
        XCTAssertEqual(s.problemsInFlight, 1, "off the main thread")
        try await waitUntil("the first compile's rows") { !s.problemsPending }
        XCTAssertEqual(model.engineV3Diagnostics, rows(first))
        XCTAssertTrue(model.engineV3Diagnostics[0].labels?.contains { $0.text.contains("is defined at main.tex:1") } ?? false, "with the definitions")

        let old = try diags(24, tag: "old"), new = try DL3Diag.from(.object([
            "severity": .string("warning"), "message": .string("the newer compile's"), "file": .string("main.tex"), "line": .int(30),
        ]))
        for out in compile(2, old) + compile(3, [new]) { s.handle(out) }
        try await waitUntil("both compiles' rows") { !s.problemsPending }
        XCTAssertEqual(model.engineV3Diagnostics, rows([new]), "the newer compile's rows stay")
    }

    /// Compiles answered faster than their rows are made (typing in a long
    /// book): one job runs, the later ones wait merged into one, and each
    /// finished job is published, so the rows follow the typing instead of
    /// waiting for it to stop; the last compile's rows are shown at the end,
    /// even when they are few enough to be made on main (they wait their turn).
    func testCompilesFasterThanTheirRowsPublishInOrderAndTheLastWins() async throws {
        let model = v3Model()
        defer { model.engineV3.stop() }
        let s = model.engineV3
        // A first compile sets the compiled texts (which also moves the marks' revision).
        for out in Self.compile(0, Self.warnings(1, tag: "first")) { s.handle(out) }
        let revision = model.engineV3MarksRevision
        for k in 1 ... 4 { for out in Self.compile(k, Self.warnings(800, tag: "c\(k)")) { s.handle(out) } }
        for out in Self.compile(5, Self.warnings(2, tag: "small")) { s.handle(out) }
        XCTAssertEqual(s.problemsInFlight, 1, "one job at a time")
        XCTAssertTrue(s.problemsPending)
        try await waitUntil("every job applied") { !s.problemsPending }
        XCTAssertEqual(model.engineV3Diagnostics.map(\.message), ["Overfull \\hbox (0pt too wide) small", "Overfull \\hbox (1pt too wide) small"])
        // The first compile's rows, then the merged rest's: two publications, in order.
        XCTAssertEqual(model.engineV3MarksRevision, revision + 2)
    }

    /// The Problems panel lists every group (no cap) and makes only the rows
    /// on screen: a new compile whose 3,000 groups all changed re-makes a
    /// screenful of rows, not 3,000, and the table still has 3,000 rows.
    func testThePanelListsEveryGroupAndMakesOnlyTheRowsOnScreen() async throws {
        let model = v3Model()
        defer { model.engineV3.stop() }
        model.problemsVisible = true
        func rows(_ tag: String) -> [RuntimeV1.Diagnostic] {
            (0 ..< 3000).map { i in
                RuntimeV1.Diagnostic(severity: i % 7 == 0 ? .error : .warning, message: "Overfull \\hbox (\(i)pt too wide) \(tag)",
                                     source: .init(path: "main.tex", startByte: (i * 37) % 9000, endByte: (i * 37) % 9000 + 4),
                                     recovery: nil, code: "tex/overfull-hbox")
            }
        }
        model.engineV3Diagnostics = rows("a")
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 900, height: 420), styleMask: [.titled],
                                                backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let hosting = NSHostingView(rootView: ProblemsPanel().environment(model))
        window.contentView = hosting
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.contentView = nil }
        func table() -> NSTableView? { DiagnosticsPanelTests.descendants(hosting).compactMap { $0 as? NSTableView }.first }
        try await waitUntil("the table", timeout: 20) { table()?.numberOfRows == 3000 }
        guard let t = table() else { throw XCTSkip("SwiftUI did not back the List with an NSTableView in this host") }
        XCTAssertEqual(t.numberOfRows, 3000, "every group is a row")
        try await Task.sleep(nanoseconds: 300_000_000)
        ViewBodyProbe.start()
        defer { ViewBodyProbe.stop() }
        let t0 = MonotonicClock.nowNs()
        model.engineV3Diagnostics = rows("b") // every group changed
        model.flushChrome()
        try await waitUntil("the new rows on screen", timeout: 20) {
            (t.view(atColumn: 0, row: 0, makeIfNecessary: false).map { _ in true } ?? false) && model.problems === model.engineV3Problems
        }
        try await Task.sleep(nanoseconds: 300_000_000)
        let made = ViewBodyProbe.counts["DiagnosticRow"] ?? 0
        print("ProblemsList: \(made) rows made for 3000 changed groups in \(Double(MonotonicClock.nowNs() &- t0) / 1e6) ms")
        XCTAssertGreaterThan(made, 0, "the visible rows were made again")
        XCTAssertLessThanOrEqual(made, 200, "only the rows on screen are made (a 420 pt panel shows ~15)")
        XCTAssertEqual(t.numberOfRows, 3000)
    }

    /// The session stopped (another project) while a job was on the queue:
    /// its rows are never published.
    func testRowsOfAStoppedSessionAreDropped() async throws {
        let model = v3Model()
        let s = model.engineV3
        for out in Self.compile(1, Self.warnings(600, tag: "old")) { s.handle(out) }
        XCTAssertEqual(s.problemsInFlight, 1)
        s.stop()
        try await waitUntil("the job finished") { !s.problemsPending }
        XCTAssertTrue(model.engineV3Diagnostics.isEmpty, "a stopped session's rows: \(model.engineV3Diagnostics.count)")
    }
}
