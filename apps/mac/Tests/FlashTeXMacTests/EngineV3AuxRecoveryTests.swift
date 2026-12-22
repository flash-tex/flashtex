import Foundation
import XCTest
@testable import FlashTeXMac

/// #2793: a run that stops on an error in a file an earlier run wrote
/// (`main.toc`, `ch6.aux`) deletes that file and compiles again, so a
/// half-typed `\section` compiled for one keystroke cannot leave the
/// document failing for good. The host test needs a built `flashtex-host`
/// and TeX Live (EngineV3TestHost); the file rules run anywhere.
@MainActor
final class EngineV3AuxRecoveryTests: XCTestCase {
    private var env = EnvironmentOverride()
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-aux-recovery-\(getpid())")
    override func setUp() { OwnerStateGuard.install(); env.set("FLASHTEX_V3_CACHE", Self.cache.path) }
    override func tearDown() { env.restore() }

    private func tempDir() throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("aux-recovery-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }

    func testOnlyRunWrittenFilesTheErrorsPointAtArePoisoned() throws {
        let base = try tempDir()
        defer { try? FileManager.default.removeItem(at: base) }
        let root = base.appendingPathComponent("src"), out = base.appendingPathComponent("out")
        for d in [root, out, out.appendingPathComponent("ch")] { try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true) }
        for name in ["main.toc", "main.aux", "ch/six.aux", "main.bbl", "main.log", "copy.tex"] {
            try "x".write(to: out.appendingPathComponent(name), atomically: true, encoding: .utf8)
        }
        try "x".write(to: root.appendingPathComponent("notes.lof"), atomically: true, encoding: .utf8)
        try "x".write(to: out.appendingPathComponent("notes.lof"), atomically: true, encoding: .utf8)

        let found = EngineV3AuxRecovery.poisoned(
            files: ["./main.toc", "main.toc", out.appendingPathComponent("ch/six.aux").path, "main.tex", "copy.tex", "main.bbl",
                    "main.log", "notes.lof", "missing.toc", "../escape.aux", "/elsewhere/main.aux"],
            output: out, root: root)
        XCTAssertEqual(found.map(\.lastPathComponent), ["main.toc", "six.aux"],
                       "sources, tool outputs, the log, a project file of the same name, missing files and paths outside are never poisoned")

        XCTAssertEqual(EngineV3AuxRecovery.remove(found + [root.appendingPathComponent("notes.lof")], under: out), ["main.toc", "ch/six.aux"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: out.appendingPathComponent("main.toc").path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: root.appendingPathComponent("notes.lof").path), "nothing outside the output folder is removed")
        XCTAssertTrue(FileManager.default.fileExists(atPath: out.appendingPathComponent("main.aux").path), "only the files the errors are in")

        // Clear Auxiliary Files: every file a run reads back, never a source, the tools' or the PDF.
        XCTAssertEqual(EngineV3AuxRecovery.runAuxiliaryFiles(output: out).map(\.lastPathComponent).sorted(), ["main.aux", "notes.lof"])
    }

    /// The issue's repro, small: report + hyperref + an `\include`d chapter
    /// that ends in `\section` for one compile. Without the recovery every
    /// later compile stops at `\tableofcontents` reading `main.toc`, even
    /// after the chapter is fixed.
    func testAHalfTypedSectionAtTheEndOfAnIncludedChapterDoesNotBrickTheDocument() async throws {
        try EngineV3TestHost.require()
        let dir = try tempDir()
        defer { try? FileManager.default.removeItem(at: dir) }
        let main = "\\documentclass{report}\n\\usepackage{hyperref}\n\\begin{document}\n\\tableofcontents\n\\include{ch}\n\\end{document}\n"
        let ch = "\\chapter{One}\nText of the chapter.\n"
        let mainURL = dir.appendingPathComponent("main.tex")
        try main.write(to: mainURL, atomically: true, encoding: .utf8)
        try ch.write(to: dir.appendingPathComponent("ch.tex"), atomically: true, encoding: .utf8)

        let model = ShellModel()
        XCTAssertEqual(model.openTex(at: mainURL, dirty: .discard), .opened)
        let opened = await model.project.openDocument("ch.tex")
        XCTAssertEqual(opened, .opened(path: "ch.tex"))
        model.engineV3Enabled = true
        model.autoCompile = true
        let s = model.engineV3
        s.start(model: model)
        defer { s.stop() }
        try await EngineV3TestHost.awaitReady(s)
        func settled(_ what: String, timeout: TimeInterval = 120, _ cond: @escaping () -> Bool) async throws {
            let start = Date()
            while !cond() {
                if Date().timeIntervalSince(start) > timeout { XCTFail("timeout waiting for \(what): \(s.statusNote)"); return }
                try await Task.sleep(nanoseconds: 50_000_000)
            }
        }
        try await settled("the first compile") { !s.compiling && s.statusNote.hasPrefix("ok") }

        guard case .switched = model.project.switchDocument(to: "ch.tex") else { return XCTFail("switch") }
        let before = s.doneCount
        model.updateActiveText(ch + "\\section") // the keystroke before `{`
        try await settled("the half-typed compile") { !s.compiling && s.doneCount > before }
        try await Task.sleep(nanoseconds: 500_000_000)
        try await settled("its passes") { !s.compiling }
        model.updateActiveText(ch + "\\section{Two}\n")
        try await settled("the fixed chapter compiles", timeout: 180) { !s.compiling && s.statusNote.hasPrefix("ok") }
        XCTAssertNil(s.firstError, s.statusNote)
    }
}
