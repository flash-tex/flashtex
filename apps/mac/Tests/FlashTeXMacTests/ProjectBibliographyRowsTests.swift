import XCTest
@testable import FlashTeXMac

/// #3055: the Project list showed none of the project's `.bib` files; the
/// only way to open one was Go to Definition on a `\cite` key.
@MainActor
final class ProjectBibliographyRowsTests: XCTestCase {
    func testDeclaredBibliographiesAreListedAndOpenOnSelect() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("bib-rows-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        func write(_ path: String, _ text: String) throws {
            try text.write(to: root.appendingPathComponent(path), atomically: true, encoding: .utf8)
        }
        try write("main.tex", "\\documentclass{book}\n\\begin{document}\n\\include{ch1}\n\\bibliography{refs,gone}\n\\end{document}\n")
        try write("ch1.tex", "\\chapter{One}\n\\addbibresource[label=x]{more.bib}\n\\bibliographystyle{plain}\n")
        try write("refs.bib", "@book{a, title={A}}\n")
        try write("more.bib", "@book{b, title={B}}\n")
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)

        let closure = m.project.discoverClosure()
        XCTAssertEqual(closure.bibliographies, ["refs.bib", "more.bib"],
                       "the entry's and the unopened chapter's .bib files; gone.bib does not exist")
        let rows = ProjectSection.rows(listing: m.project.listing, kinds: m.documentKinds, closure: closure, activePath: m.activePath)
        let bibRows = rows.filter { $0.id.hasPrefix("bib:") }
        XCTAssertEqual(bibRows.map(\.id), ["bib:refs.bib", "bib:more.bib"])
        XCTAssertEqual(bibRows.map(\.dimmed), [false, false], "listed like a closed include")
        XCTAssertNil(ProjectTreeMove.path(forRowID: "bib:refs.bib"), "a .bib row does not drag (its references are not rewritten)")

        // Opened (as Go to Definition does), refs.bib is an open row, not a second one.
        let ok = await m.openAndSwitch("refs.bib", role: .opened) { XCTFail($0) }
        XCTAssertTrue(ok)
        let after = ProjectSection.rows(listing: m.project.listing, kinds: m.documentKinds, closure: m.project.discoverClosure(), activePath: m.activePath)
        XCTAssertEqual(after.map(\.id).filter { $0.contains("refs.bib") }, ["refs.bib"])
        XCTAssertTrue(after.contains { $0.id == "bib:more.bib" })
        m.files.detachHelper()
    }
}
