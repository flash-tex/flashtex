import XCTest
@testable import FlashTeXMac

/// The Outline over a project made of chapters, over slides, and over a file
/// too long to scan.
@MainActor
final class ProjectOutlineTests: XCTestCase {
    private let all = Set(DocumentOutline.Kind.allCases)

    private func project(_ texts: [String: String]) -> ProjectOutline {
        ProjectOutline(.init(entryPath: "main.tex", texts: texts, root: nil), reusing: .init())
    }

    func testAThesisListsEveryChapterInReadingOrder() {
        let texts = ["main.tex": "é😀\\begin{document}\n\\chapter{Start}\n\\include{ch/one}\n\\include{ch/two}\n\\chapter{End}\n\\end{document}\n",
                     "ch/one.tex": "\\chapter{One}\n\\input{ch/inner}\n\\section{After}\n\\label{a}\n",
                     "ch/inner.tex": "\\section{Inner}\n\\begin{table}\\end{table}\n",
                     "ch/two.tex": "\\chapter{Two}\n\\begin{equation}\\end{equation}\n", "loose.tex": "\\section{Loose}\n"]
        let p = project(texts)
        let two = ProjectOutline.File(path: "ch/two.tex", text: texts["ch/two.tex"]!)
        XCTAssertEqual(p.entries(active: two).map(\.item.title), ["Start", "One", "Inner", "After", "Two", "equation", "End"])
        let rows = OutlineSection.rows(outline: p.entries(active: two), shownKinds: all, stale: false, active: two)
        XCTAssertEqual(rows.map(\.trailing), ["main.tex", "one.tex", "inner.tex", nil, "two.tex", "2", nil])
        XCTAssertEqual(rows.map(\.indent), [0, 0, 1, 1, 0, 1, 0])
        XCTAssertEqual(rows.filter { $0.iconColor == .controlAccentColor }.map(\.title), ["Two"], "the open file")
        XCTAssertEqual(Set(rows.map(\.id)).count, rows.count)

        // Typed text counts before it is saved, and a new \include at once.
        let main = ProjectOutline.File(path: "main.tex", text: "\\include{ch/two}\\chapter{Typed}")
        XCTAssertEqual(p.entries(active: main).map(\.item.title), ["Two", "Typed"])
        let loose = ProjectOutline.File(path: "loose.tex", text: texts["loose.tex"]!)
        XCTAssertEqual(p.entries(active: loose).map(\.item.title), ["Loose"])
        // Files that include each other end.
        let a = ProjectOutline.File(path: "a.tex", text: "\\section{A}\\input{main}")
        XCTAssertEqual(project(["main.tex": "\\input{a}", "a.tex": "\\section{A}\\input{main}"]).entries(active: a).map(\.item.title), ["A"])
    }

    func testBlocksFoldUnderTheirSlide() {
        let text = """
        \\section{Intro}
        \\begin{frame}{First}\\begin{block}{B}\\begin{itemize}\\end{itemize}\\end{block}\\label{f}\\end{frame}
        \\begin{frame}\\end{frame}
        \\label{after}
        """
        let file = ProjectOutline.File(path: "main.tex", text: text)
        let rows = OutlineSection.rows(outline: file.entries, shownKinds: all, stale: false, active: file)
        XCTAssertEqual(rows.map(\.title), ["Intro", "First", "Untitled slide", "after"])
        XCTAssertEqual(rows[1].children?.map(\.title), ["block", "itemize", "f"])
        XCTAssertEqual(rows[1].children?.map(\.indent), [0, 1, 0])
        XCTAssertTrue(rows[1].opensItself, "a click goes to the slide")
        XCTAssertNil(rows[2].children)
        let typed = ProjectOutline.File(path: "main.tex", text: "More text.\n" + text)
        XCTAssertEqual(typed.entries.filter(\.item.isSlide).map(\.id), file.entries.filter(\.item.isSlide).map(\.id), "an unfolded slide stays so")
    }

    func testAVeryLongFileSaysSo() {
        let file = ProjectOutline.File(path: "main.tex", text: String(repeating: "a", count: DocumentOutline.maxScannedUTF16 + 1))
        let rows = OutlineSection.rows(outline: file.entries, shownKinds: all, stale: false, active: file)
        XCTAssertEqual(rows.map(\.title), ["main.tex is too long to list its sections"])
    }
}
