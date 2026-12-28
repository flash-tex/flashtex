import Foundation
import XCTest
@testable import FlashTeXMac

/// ⌘B and the auto-compile setting drive the engine-v3 preview (lane
/// P5-APP-PARITY, gaps A1, A3, A4, A14): ⌘B compiles with the host (the only
/// engine since S6); with auto-compile off, edits wait for ⌘B; an outside change to
/// an unopened `\input` file recompiles; ⌘B restarts a host that stopped.
/// The end-to-end cases need a built `flashtex-host` (skipped otherwise) and
/// use a private v3 cache.
@MainActor
final class EngineV3CompileCommandTests: XCTestCase {
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-compile-command-\(getpid())")
    /// Environment set for a test and put back after it (never just unset).
    private var env = EnvironmentOverride()

    override func setUp() {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", Self.cache.path)
    }

    override class func tearDown() { try? FileManager.default.removeItem(at: cache) }

    override func tearDown() { env.restore() }

    private func waitUntil(_ what: String, timeout: TimeInterval = 90, _ cond: () -> Bool) async throws {
        let start = Date()
        while !cond() {
            if Date().timeIntervalSince(start) > timeout { XCTFail("timeout waiting for \(what)"); return }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    // MARK: without a host

    /// There is no old worker any more (S6): ⌘B goes to the engine's host,
    /// and with none built it says so.
    func testCompileCommandNeverReachesTheOldWorkerUnderV3() {
        env.set("FLASHTEX_HOST", "none")
        let model = ShellModel()
        defer { model.engineV3.stop() }
        model.engineV3Enabled = true
        XCTAssertTrue(model.canCompile)
        model.compileCommand()
        guard case .failed(let why) = model.engineV3.phase else { return XCTFail("no host: \(model.engineV3.phase)") }
        XCTAssertTrue(why.hasPrefix("Part of this copy of FlashTeX is missing."), why)
    }

    /// Without the engine's program the preview offers the download, in plain
    /// words; another failure keeps its reason and Try Again.
    func testAMissingEngineOffersTheDownload() {
        env.set("FLASHTEX_HOST", "none")
        let model = ShellModel()
        defer { model.engineV3.stop() }
        model.engineV3Enabled = true
        model.compileCommand()
        XCTAssertEqual(PreviewBlankState.reason(phase: model.engineV3.phase, summary: model.compileSummary), .engineMissing)
        XCTAssertFalse(EngineV3Session.missingHostMessage.contains("FLASHTEX") || EngineV3Session.missingHostMessage.contains("cargo"))
        XCTAssertEqual(PreviewBlankState.reason(phase: .failed("crashed"), summary: model.compileSummary), .engineStopped("crashed"))
    }

    func testCanCompileWithoutAWorkerOnlyUnderV3() {
        env.set("FLASHTEX_HOST", "none")
        let model = ShellModel()
        defer { model.engineV3.stop() }
        model.engineV3Enabled = false
        XCTAssertFalse(model.canCompile, "nothing compiles while the engine's session is off")
        model.engineV3Enabled = true
        XCTAssertTrue(model.canCompile, "⌘B and the auto-compile toggle are enabled with only the v3 host")
    }

    // MARK: with a host

    private func project(_ files: [String: String]) throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-cmd-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        for (name, text) in files { try text.write(to: dir.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        return dir
    }

    private func startedModel(opening file: URL) async throws -> ShellModel {
        guard EngineV3.locateHost() != nil else { throw EngineV3TestHost.unavailable("no flashtex-host built (cargo build --release -p flashtex-engine --bin flashtex-host)") }
        let model = ShellModel()
        XCTAssertEqual(model.openTex(at: file, dirty: .discard), .opened)
        model.engineV3Enabled = true
        let s = model.engineV3
        try await waitUntil("the host") { s.phase == .ready || { if case .failed = s.phase { true } else { false } }() }
        guard s.phase == .ready else { throw EngineV3TestHost.unavailable("host did not start: \(s.phase)") }
        try await waitUntil("the first compile") { s.statusNote.hasPrefix("ok") && !s.compiling }
        return model
    }

    func testAutoCompileOffWaitsForCompileCommand() async throws {
        let dir = try project(["main.tex": "\\documentclass{article}\n\\begin{document}\nOne page.\n\\end{document}\n"])
        defer { try? FileManager.default.removeItem(at: dir) }
        let model = try await startedModel(opening: dir.appendingPathComponent("main.tex"))
        defer { model.engineV3.stop() }
        let s = model.engineV3
        XCTAssertEqual(s.pageCount, 1)

        model.autoCompile = false
        model.updateActiveText("\\documentclass{article}\n\\begin{document}\nOne page.\n\\newpage\nTwo.\n\\end{document}\n")
        XCTAssertTrue(s.editsWaiting)
        XCTAssertFalse(s.compiling, "with auto-compile off an edit sends nothing")
        try await Task.sleep(nanoseconds: 500_000_000)
        XCTAssertEqual(s.pageCount, 1)

        model.compileCommand() // ⌘B: walks the project off the main thread, then sends
        try await waitUntil("⌘B's compile") { s.pageCount == 2 && !s.compiling }
        XCTAssertFalse(s.editsWaiting)

        // Turning auto-compile back on sends what was typed meanwhile.
        model.updateActiveText("\\documentclass{article}\n\\begin{document}\nOne page.\n\\newpage\nTwo.\n\\newpage\nThree.\n\\end{document}\n")
        XCTAssertTrue(s.editsWaiting)
        model.autoCompile = true
        try await waitUntil("the waiting edits") { s.pageCount == 3 && !s.compiling }
        XCTAssertFalse(s.editsWaiting)
    }

    func testOutsideChangeToAnUnopenedInputRecompiles() async throws {
        let dir = try project([
            "main.tex": "\\documentclass{article}\n\\begin{document}\n\\input{chap}\n\\end{document}\n",
            "chap.tex": "A chapter on one page.\n",
        ])
        defer { try? FileManager.default.removeItem(at: dir) }
        let model = try await startedModel(opening: dir.appendingPathComponent("main.tex"))
        defer { model.engineV3.stop() }
        let s = model.engineV3
        XCTAssertEqual(s.pageCount, 1)
        // As `git checkout` or another editor would: the file changes on disk.
        try "A chapter.\n\\newpage\nNow on two pages.\n".write(to: dir.appendingPathComponent("chap.tex"), atomically: true, encoding: .utf8)
        try await waitUntil("the recompile after the outside change") { s.pageCount == 2 && !s.compiling }
    }

    /// #2738: an input opened as a tab and closed again (its × detaches it)
    /// is read from disk again: an outside change recompiles and reaches the
    /// preview. Its file in the project copy had stayed the editor's text.
    func testOutsideChangeToAClosedTabsFileRecompiles() async throws {
        let dir = try project([
            "main.tex": "\\documentclass{article}\n\\begin{document}\n\\input{chap}\n\\end{document}\n",
            "chap.tex": "A chapter on one page.\n",
        ])
        defer { try? FileManager.default.removeItem(at: dir) }
        let model = try await startedModel(opening: dir.appendingPathComponent("main.tex"))
        defer { model.engineV3.stop() }
        let s = model.engineV3
        XCTAssertEqual(s.pageCount, 1)
        _ = await model.project.openDocument("chap.tex")
        XCTAssertTrue(model.documents.contains { $0.path == "chap.tex" })
        model.compileCommand()
        try await Task.sleep(nanoseconds: 300_000_000)
        try await waitUntil("the compile with chap.tex open") { !s.compiling }
        let copy = try XCTUnwrap(s.projectCopyRoot).appendingPathComponent("chap.tex")
        XCTAssertNil(try? FileManager.default.destinationOfSymbolicLink(atPath: copy.path), "an open file is the editor's text in the copy")

        let detached = await model.project.detachDocument("chap.tex")
        XCTAssertEqual(detached, .detached(path: "chap.tex"))
        try await waitUntil("the relink") { (try? FileManager.default.destinationOfSymbolicLink(atPath: copy.path)) != nil }
        try await waitUntil("the compile after the close") { !s.compiling }
        try "A chapter.\n\\newpage\nNow on two pages.\n".write(to: dir.appendingPathComponent("chap.tex"), atomically: true, encoding: .utf8)
        try await waitUntil("the recompile after the outside change") { s.pageCount == 2 && !s.compiling }
    }

    /// An open input renamed on disk is no longer in the project copy under
    /// its old name, where an `\input` of that name still found it.
    func testARenamedTabsOldNameLeavesTheCopy() async throws {
        let dir = try project([
            "main.tex": "\\documentclass{article}\n\\begin{document}\n\\input{chap}\n\\end{document}\n",
            "chap.tex": "A chapter on one page.\n",
        ])
        defer { try? FileManager.default.removeItem(at: dir) }
        let model = try await startedModel(opening: dir.appendingPathComponent("main.tex"))
        defer { model.engineV3.stop() }
        let s = model.engineV3
        _ = await model.project.openDocument("chap.tex")
        model.compileCommand()
        try await Task.sleep(nanoseconds: 300_000_000)
        try await waitUntil("the compile with chap.tex open") { !s.compiling }
        let copy = try XCTUnwrap(s.projectCopyRoot)
        func inCopy(_ name: String) -> Bool { FileManager.default.fileExists(atPath: copy.appendingPathComponent(name).path) }
        XCTAssertTrue(inCopy("chap.tex"))

        let to = dir.appendingPathComponent("part.tex")
        try FileManager.default.moveItem(at: dir.appendingPathComponent("chap.tex"), to: to)
        _ = model.project.memberRenamedOnDisk("chap.tex", to: to) // (the file's watcher may have said so already)
        try await waitUntil("the tab's new name") { model.documents.contains { $0.path == "part.tex" } }
        model.compileCommand()
        try await waitUntil("the old name gone") { !inCopy("chap.tex") && inCopy("part.tex") && !s.compiling }
        XCTAssertEqual(s.pageCount, 1)
    }
}
