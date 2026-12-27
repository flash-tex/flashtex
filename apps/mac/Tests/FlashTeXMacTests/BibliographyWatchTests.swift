import XCTest
@testable import FlashTeXMac

/// #2716: an outside edit of the project's `.bib` (another editor, a git
/// pull) did not recompile: only the `\input`/`\include` tree was watched.
@MainActor
final class BibliographyWatchTests: XCTestCase {
    func testDeclaredBibliographiesAreWatchedLikeUnopenedIncludes() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("bib-watch-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root.appendingPathComponent("bib"), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try "\\documentclass{article}\n\\begin{document}\nSee \\cite{lamport94}.\n\\input{body}\n\\bibliographystyle{plain}\n\\bibliography{refs,bib/more}\n\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "Body.\n\\addbibresource{extra.bib}\n".write(to: root.appendingPathComponent("body.tex"), atomically: true, encoding: .utf8)
        for bib in ["refs.bib", "bib/more.bib", "extra.bib"] {
            try "@book{lamport94, title={LaTeX}, year={1994}}\n".write(to: root.appendingPathComponent(bib), atomically: true, encoding: .utf8)
        }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        _ = m.project.implicitClosureDocuments() // what a compile request does
        XCTAssertEqual(m.project.implicitWatchedPaths, ["bib/more.bib", "body.tex", "extra.bib", "refs.bib"],
                       "the open document's and the unopened include's bibliographies, and the include")
        m.project.armImplicitWatchers()
        XCTAssertEqual(m.project.implicitWatchedPaths, ["bib/more.bib", "body.tex", "refs.bib"], "(without reading the include: the open documents' declarations)")
    }

    /// A chapter opened after its watcher started is the editor's: its first
    /// autosave is no outside change (it compiled the book again and read the
    /// include tree, 80 ms of the main thread while typing).
    func testAnOpenedIncludesSaveIsNoOutsideChange() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("open-watch-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        func write(_ text: String, _ name: String) throws { try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        try write("\\documentclass{article}\n\\begin{document}\n\\input{one}\n\\input{two}\n\\end{document}\n", "main.tex")
        try write("One.\n", "one.tex")
        try write("Two.\n", "two.tex")
        var env = EnvironmentOverride()
        env.set("FLASHTEX_V3_CACHE", root.appendingPathComponent("cache").path)
        env.set("FLASHTEX_HOST", "none")
        defer { env.restore() }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        m.engineV3Enabled = true // only then a change on disk compiles
        defer { m.engineV3.stop() }
        m.project.armImplicitWatchers()
        XCTAssertEqual(m.project.implicitWatchedPaths, ["one.tex", "two.tex"])
        let opened = await m.openAndSwitch("one.tex", role: .opened) { XCTFail($0) }
        XCTAssertTrue(opened)
        let before = m.fileChanges
        try write("One more.\n", "one.tex")
        try await Task.sleep(for: .seconds(1))
        XCTAssertEqual(m.fileChanges, before, "one.tex is open")
        try write("Two more.\n", "two.tex")
        for _ in 0 ..< 100 where m.fileChanges == before { try await Task.sleep(for: .milliseconds(100)) }
        XCTAssertEqual(m.fileChanges, before + 1, "two.tex is not")
    }
}
