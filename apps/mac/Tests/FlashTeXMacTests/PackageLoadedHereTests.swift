import Foundation
import XCTest
import FlashTeXDisplayListV3
import FlashTeXProtocol
@testable import FlashTeXMac

/// #2824: a problem inside a project package marks the `\usepackage` line
/// that loaded it ("mystyle.sty: N problems — loaded here"). The editor
/// draws that mark from a secondary label on the row (EditorDiagnostics.
/// packageHints); nothing made the label under engine v3, so it never showed.
@MainActor
final class PackageLoadedHereTests: XCTestCase {
    private var dirs: [URL] = []
    private var env = EnvironmentOverride()

    override func tearDown() {
        env.restore()
        for d in dirs { try? FileManager.default.removeItem(at: d) }
    }

    private static let main = "\\documentclass{article}\n\\usepackage[final]{xcolor, mystyle}\n\\begin{document}\nx\n\\end{document}\n"

    private func slice(_ text: String, _ s: EngineV3DiagPresent.Site?) -> String? {
        s.map { text.utf8Slice($0.start, $0.end) ?? "" }
    }

    func testTheLoadingCommandIsFound() {
        let site = EngineV3PackageSite.site(of: "mystyle.sty", in: ["main.tex": Self.main])
        XCTAssertEqual(slice(Self.main, site), "\\usepackage[final]{xcolor, mystyle}")
        XCTAssertEqual(site?.line, 2)
        XCTAssertNil(EngineV3PackageSite.site(of: "mystyl.sty", in: ["main.tex": Self.main]), "a whole name, not a prefix")
        XCTAssertNil(EngineV3PackageSite.site(of: "mystyle.sty", in: ["main.tex": "% \\usepackage{mystyle}\n\\usepackage{other}\n"]),
                     "a commented-out load is not one")
        // A package another package requires; the document before any package.
        let texts = ["main.tex": "\\documentclass{report}\n\\usepackage{outer}\n", "outer.sty": "\\RequirePackage{inner}\n",
                     "aaa.sty": "\\RequirePackage{outer}\n"]
        XCTAssertEqual(EngineV3PackageSite.site(of: "inner.sty", in: texts)?.path, "outer.sty")
        XCTAssertEqual(EngineV3PackageSite.site(of: "outer.sty", in: texts)?.path, "main.tex", "the document first")
        // A class.
        let cls = EngineV3PackageSite.site(of: "thesis.cls", in: ["main.tex": "\\documentclass[12pt]{thesis}\n"])
        XCTAssertEqual(cls.map { "\($0.path):\($0.line):\($0.start)-\($0.end)" }, "main.tex:1:0-28")
        // TeX's input stack names the loading line: that load, not an earlier one.
        let two = "\\usepackage{mystyle}\n\\input{b}\n"
        let b = "\\usepackage{mystyle}\n"
        let near = EngineV3PackageSite.site(of: "mystyle.sty", in: ["main.tex": two, "b.tex": b],
                                            near: [(file: "mystyle.sty", line: 3), (file: "b.tex", line: 1), (file: "main.tex", line: 2)])
        XCTAssertEqual(near?.path, "b.tex")
    }

    /// The engine's row for `\undefinedthing` on line 3 of `mystyle.sty`
    /// gets the label at the `\usepackage`, and the document draws the mark.
    func testAProblemInAPackageIsMarkedWhereTheDocumentLoadsIt() throws {
        let sty = "\\ProvidesPackage{mystyle}\n\\newcommand{\\note}{x}\n\\undefinedthing\n"
        let texts = ["main.tex": Self.main, "mystyle.sty": sty]
        let root = "/tmp/copy/src/"
        let d = try DL3Diag.decode(Array("""
        {"id":1,"seq":0,"exact":true,"severity":"error","code":"tex/undefined-control-sequence","message":"Undefined control sequence.",
         "file":"\(root)mystyle.sty","line":3,"range":[0,15],
         "trace":[{"kind":"file","file":"\(root)mystyle.sty","line":3,"text":["\\\\undefinedthing",""]},
                  {"kind":"file","file":"\(root)main.tex","line":2,"text":["\\\\usepackage[final]{xcolor, mystyle}",""]}]}
        """.utf8))
        let rows = EngineV3Session.problems(diags: [d], documents: texts, roots: [root], texts: texts)
        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(row.source?.path, "mystyle.sty")
        let label = try XCTUnwrap(row.labels?.first { !$0.primary }, "the loading line's label")
        XCTAssertEqual(label.text, "mystyle.sty is loaded here")
        XCTAssertEqual(label.source.path, "main.tex")
        XCTAssertEqual(Self.main.utf8Slice(label.source.startByte, label.source.endByte), "\\usepackage[final]{xcolor, mystyle}")

        let result = RuntimeV1.CompileResult(projectId: "p", revision: 1, status: .recovered, pages: [], diagnostics: rows, pdfPath: nil)
        let marks = EditorDiagnostics.packageHints(for: result, resultID: "r", path: "main.tex", region: nil, currentText: Self.main)
        XCTAssertEqual(marks.map(\.message), ["mystyle.sty: 1 problem — loaded here"])
    }

    /// The same with the real host: the `.sty` open in a tab, as in the report.
    func testTheRealEnginesRowMarksTheUsepackageLine() async throws {
        try EngineV3TestHost.require()
        OwnerStateGuard.install()
        let cache = FileManager.default.temporaryDirectory.appendingPathComponent("loaded-here-cache-\(UUID().uuidString)")
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("loaded-here-\(UUID().uuidString)")
        dirs += [cache, root]
        env.set("FLASHTEX_V3_CACHE", cache.path)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let main = "\\documentclass{article}\n\\usepackage{mystyle}\n\\begin{document}\nx\n\\end{document}\n"
        try main.write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "\\ProvidesPackage{mystyle}\n\\undefinedthing\n".write(to: root.appendingPathComponent("mystyle.sty"), atomically: true, encoding: .utf8)
        let model = ShellModel()
        defer { model.engineV3.stop() }
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex"), dirty: .discard), .opened)
        _ = await model.project.openDocument("mystyle.sty")
        model.engineV3Enabled = true
        let start = Date()
        while model.engineV3.doneCount == 0 || model.engineV3.compiling || model.engineV3.problemsPending
                || !model.engineV3Diagnostics.contains(where: { $0.source?.path == "mystyle.sty" }) {
            if Date().timeIntervalSince(start) > 90 {
                XCTFail("no row in mystyle.sty: \(model.engineV3Diagnostics.map { "\($0.source?.path ?? "-"): \($0.message)" })")
                return
            }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        let row = try XCTUnwrap(model.engineV3Diagnostics.first { $0.source?.path == "mystyle.sty" })
        let label = try XCTUnwrap(row.labels?.first { !$0.primary && $0.source.path == "main.tex" }, "\(row)")
        XCTAssertEqual(label.text, "mystyle.sty is loaded here")
        XCTAssertEqual(main.utf8Slice(label.source.startByte, label.source.endByte), "\\usepackage{mystyle}")
    }
}
