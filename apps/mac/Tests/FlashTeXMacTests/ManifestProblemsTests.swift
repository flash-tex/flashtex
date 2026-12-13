import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// #2820: flashtex.toml's warnings and a syntax error reach the Problems
/// panel at their line (they were only in the log), and a file that is not
/// valid TOML keeps the settings last read from it (it fell back to the
/// defaults, Unicode to Classic, with the compile saying "ok").
@MainActor
final class ManifestProblemsTests: XCTestCase {
    static let text = "[project]\nmode = \"unicode\"\nbogus = 1\n"

    func testManifestWarningsAndASyntaxErrorAreProblemsRowsAtTheirLine() throws {
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("manifest-problems-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmp) }
        let entry = tmp.appendingPathComponent("main.tex")
        try "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n".write(to: entry, atomically: true, encoding: .utf8)
        // What the helper answers for Self.text (crates/project-manifest: the warning's line).
        let json = """
        {"path":"\(tmp.path)/flashtex.toml","exists":true,"manifest_dir":"\(tmp.path)",
         "manifest":{"project":{"entry":"main.tex","texinputs":[],"output":null,"mode":"unicode"},"fonts":{"text":null,"math":null,"mono":null,"sans":null},
                     "packages":{"source":"ctan","fetch":"ask","pin":{},"path":{}},"library":null},
         "warnings":[{"key":"project.bogus","message":"unknown key; ignored","line":3}],"texinputs":[],"diagnostics":[],"template":"","files":[]}
        """
        let valid = try JSONDecoder().decode(ProjectFilesV1.Manifest.self, from: Data(json.utf8))
        let syntax = "manifest_syntax: flashtex.toml is not valid TOML at line 4, column 7: invalid basic string, expected `\"`"
        let m = ShellModel()
        m.manifest.reader = { _, _ in .success(valid) }
        XCTAssertEqual(m.openTex(at: entry), .opened)
        m.manifest.refresh()
        XCTAssertEqual(m.manifest.currentSnapshot?.manifest.project.mode, "unicode")

        // The warning: at its line of the open manifest tab, or named with it.
        var rows = EngineV3Session.problems(m.manifest.problemDiagnostics, documents: ["flashtex.toml": Self.text], roots: [])
        XCTAssertEqual(rows.count, 1)
        XCTAssertEqual(rows.first?.severity, .warning)
        XCTAssertEqual(rows.first?.message, "project.bogus: unknown key; ignored")
        XCTAssertEqual(rows.first?.source?.path, "flashtex.toml")
        XCTAssertEqual(rows.first?.source?.startByte, Self.text.utf8.count - "bogus = 1\n".utf8.count, "line 3")
        rows = EngineV3Session.problems(m.manifest.problemDiagnostics, documents: [:], roots: [])
        XCTAssertEqual(rows.first?.message, "flashtex.toml:3: project.bogus: unknown key; ignored")

        // Not valid TOML: an error (not one pdfLaTeX "recovered from") at the
        // parser's line, and the settings last read stay: still Unicode.
        m.manifest.reader = { _, _ in .failure(.init(syntax)) }
        m.manifest.refresh()
        XCTAssertEqual(m.manifest.currentSnapshot?.manifest.project.mode, "unicode", "the last valid settings, not the defaults")
        let broken = Self.text + "xyz = \"oops\n"
        rows = EngineV3Session.problems(m.manifest.problemDiagnostics, documents: ["flashtex.toml": broken], roots: [])
        XCTAssertEqual(rows.count, 1)
        XCTAssertEqual(rows.first?.severity, .error)
        XCTAssertEqual(rows.first?.source?.startByte, Self.text.utf8.count, "line 4")
        XCTAssertEqual(rows.first?.message, "flashtex.toml is not valid TOML at line 4, column 7: invalid basic string, expected `\"`"
                       + " — the settings last read from it are used until it is fixed")

        // Never valid in this window: the defaults, and the row says that.
        let fresh = ShellModel()
        fresh.manifest.reader = { _, _ in .failure(.init(syntax)) }
        XCTAssertEqual(fresh.openTex(at: entry), .opened)
        fresh.manifest.refresh()
        XCTAssertNil(fresh.manifest.currentSnapshot)
        XCTAssertTrue(fresh.manifest.problemDiagnostics.first?["message"]?.string?.hasSuffix("the defaults are used until it is fixed") == true)

        m.manifest.reader = { _, _ in .failure(.init("no helper")) }
        m.manifest.refresh()
        XCTAssertTrue(m.manifest.problemDiagnostics.isEmpty, "a missing helper is not the user's manifest's problem")
    }
}
