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
}
