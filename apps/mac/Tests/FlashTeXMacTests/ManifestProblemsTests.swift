import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// #2820: flashtex.toml's warnings and a syntax error reach the Problems
/// panel (they were only in the log, and a file that is not valid TOML fell
/// back to the defaults with the compile saying "ok").
@MainActor
final class ManifestProblemsTests: XCTestCase {
    func testManifestWarningsAndASyntaxErrorAreProblemsRows() throws {
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("manifest-problems-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmp) }
        let entry = tmp.appendingPathComponent("main.tex")
        try "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n".write(to: entry, atomically: true, encoding: .utf8)
        let m = ShellModel()
        m.manifest.reader = { _, _ in
            let json = """
            {"path":"\(tmp.path)/flashtex.toml","exists":true,"manifest_dir":"\(tmp.path)",
             "manifest":{"project":{"entry":"main.tex","texinputs":[],"output":null},"fonts":{"text":null,"math":null,"mono":null,"sans":null},
                         "packages":{"source":"ctan","fetch":"ask","pin":{},"path":{}},"library":null},
             "warnings":[{"key":"project.bogus","message":"unknown key; ignored"}],"texinputs":[],"diagnostics":[],"template":"","files":[]}
            """
            return .success(try! JSONDecoder().decode(ProjectFilesV1.Manifest.self, from: Data(json.utf8)))
        }
        XCTAssertEqual(m.openTex(at: entry), .opened)
        m.manifest.refresh()
        var rows = EngineV3Session.problems(m.manifest.problemDiagnostics, documents: [:], roots: [])
        XCTAssertEqual(rows.count, 1)
        XCTAssertEqual(rows.first?.severity, .warning)
        XCTAssertEqual(rows.first?.message, "flashtex.toml: project.bogus: unknown key; ignored")

        m.manifest.reader = { _, _ in .failure(.init("flashtex.toml is not valid TOML: invalid basic string, expected '\"'")) }
        m.manifest.refresh()
        rows = EngineV3Session.problems(m.manifest.problemDiagnostics, documents: [:], roots: [])
        XCTAssertEqual(rows.count, 1)
        XCTAssertEqual(rows.first?.severity, .error, "a manifest that is not valid TOML is an error, not a silent fallback")
        XCTAssertTrue(rows.first?.message.contains("not valid TOML") == true, rows.first?.message ?? "")

        m.manifest.reader = { _, _ in .failure(.init("no helper")) }
        m.manifest.refresh()
        XCTAssertTrue(m.manifest.problemDiagnostics.isEmpty, "a missing helper is not the user's manifest's problem")
    }
}
