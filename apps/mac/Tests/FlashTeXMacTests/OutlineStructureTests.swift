import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// Outline structure (lane mac-editor-dx-3, DocumentOutline.swift): captions
/// of floats and theorem-like environments, `\newtheorem` names, and the
/// follow-caret current item.
final class OutlineStructureTests: XCTestCase {
    /// #2720: a beamer frame's row shows its title, from the
    /// `\begin{frame}` argument (after overlay and options) or the first
    /// `\frametitle`; a deck's outline was sixty rows reading "frame".
    func testBeamerFramesCarryTheirTitles() {
        let text = """
        \\section{Graphs}
        \\begin{frame}{Graph 58}
          \\begin{columns}\\end{columns}
        \\end{frame}
        \\begin{frame}[fragile]{Code \\& more}
        \\end{frame}
        \\begin{frame}<2->[t]
          \\frametitle<2>[Short]{The  long
          title}
        \\end{frame}
        \\begin{frame}
          No title here.
        \\end{frame}
        \\begin{frame}
          \\frametitle{Late}
        \\end{frame}
        """
        let frames = DocumentOutline.scan(text).filter { $0.kind == .environment && $0.title == "frame" }
        XCTAssertEqual(frames.map(\.caption), ["Graph 58", "Code \\& more", "The long title", nil, "Late"])
        XCTAssertEqual(frames.first?.displayTitle, "frame: Graph 58")

        // The caret's slide is the current place, not the part it is in.
        let deck = "\\begin{frame}\\titlepage\\end{frame}\n\\section{Part}\n\\begin{frame}{One}\nText\n\\end{frame}\nBetween\n"
        let items = DocumentOutline.scan(deck)
        func at(_ s: String) -> Int { (deck as NSString).range(of: s).location }
        XCTAssertEqual(DocumentOutline.current(at: at("Text"), in: items)?.name, "One")
        XCTAssertEqual(DocumentOutline.breadcrumb(at: at("Text"), in: items).map { $0.name ?? $0.title }, ["Part", "One"])
        XCTAssertEqual(DocumentOutline.current(at: at("Between"), in: items)?.title, "Part")
        XCTAssertEqual(DocumentOutline.current(at: 0, in: items)?.name, "Title page")
    }

    /// #2766: a heading whose title holds a braced group (`\optmark{…}`,
    /// `\texorpdfstring{…}{…}`, `\emph{…}`) was not a heading, so the fold
    /// of the section before it ran on and hid it. Every sectioning level,
    /// starred or not, with or without a short title.
    func testHeadingsWithBracedGroupsInTheirTitleAreHeadings() {
        let text = """
        \\part*{\\optmark{P}}
        \\chapter[Short]{\\emph{C} and {\\bfseries more}}
        \\section{\\texorpdfstring{$\\mathbb{R}$}{R}}
        \\subsection*{\\optmark{Geometric interpretation}}
        \\subsubsection{a {b {c}} d}
        \\paragraph*{\\textbf{Para}}
        \\subparagraph{\\textit{Sub}}
        \\section{Plain}
        """
        let sections = DocumentOutline.scan(text).filter { $0.kind == .section }
        XCTAssertEqual(sections.map(\.command), ["part", "chapter", "section", "subsection", "subsubsection", "paragraph", "subparagraph", "section"])
        XCTAssertEqual(sections.map(\.title), ["\\optmark{P}", "\\emph{C} and {\\bfseries more}", "\\texorpdfstring{$\\mathbb{R}$}{R}",
                                               "\\optmark{Geometric interpretation}", "a {b {c}} d", "\\textbf{Para}", "\\textit{Sub}", "Plain"])

        // The fold of the subsection before such a heading stops at it.
        let doc = "\\subsection*{Polynomials}\nText.\n\\subsection*{\\optmark{Geometric}}\nMore.\n" as NSString
        let regions = EditorFolding.regions(in: doc)
        let first = regions.first { doc.substring(with: $0.header) == "\\subsection*{Polynomials}" }
        XCTAssertEqual(first.map { NSMaxRange($0.hidden) }, doc.range(of: "\\subsection*{\\optmark").location)
    }

    func testFloatsAndTheoremsCarryCaptions() {
        let text = """
        \\newtheorem{claim}{Claim}
        \\part{One}
        \\chapter{Intro}
        \\section{Setup}
        \\begin{figure}
          \\includegraphics{x}
          \\caption{Loss  curves over
          epochs}\\label{fig:loss}
        \\end{figure}
        \\begin{theorem}[Main result]
        x
        \\end{theorem}
        \\begin{claim}
        Every   bounded sequence has a convergent subsequence and more words than fit
        \\end{claim}
        \\begin{itemize}\\item a\\end{itemize}
        \\begin{table*}\\caption{Table cap}\\end{table*}
        """
        let items = DocumentOutline.scan(text)
        XCTAssertEqual(items.filter { $0.kind == .section }.map { "\($0.command):\($0.level)" }, ["part:0", "chapter:0", "section:1"])
        let envs = items.filter { $0.kind == .environment }
        XCTAssertEqual(envs.map(\.title), ["figure", "theorem", "claim", "itemize", "table*"])
        guard envs.count == 5 else { return XCTFail("expected five environments, got \(envs.count)") }
        XCTAssertEqual(envs[0].caption, "Loss curves over epochs")
        XCTAssertEqual(envs[0].displayTitle, "figure: Loss curves over epochs")
        XCTAssertEqual(envs[1].caption, "Main result")
        XCTAssertEqual(envs[2].caption?.count, 60, "first words, ellipsised")
        XCTAssertTrue(envs[2].caption?.hasPrefix("Every bounded sequence") == true && envs[2].caption?.hasSuffix("…") == true)
        XCTAssertNil(envs[3].caption, "plain environments have no caption")
        XCTAssertEqual(envs[4].caption, "Table cap")
        XCTAssertEqual(items.first { $0.kind == .label }?.title, "fig:loss")
        // An unclosed float still reads its caption; a caption outside a float is ignored.
        let open = DocumentOutline.scan("\\begin{figure}\\caption{c}")
        XCTAssertEqual(open.first?.caption, "c")
        XCTAssertNil(DocumentOutline.scan("\\caption{x}\\begin{figure}\\end{figure}").first?.caption)
    }

    func testCurrentItemFollowsTheCaret() {
        let text = "\\section{A}\ntext\n\\subsection{B}\n\\begin{proof}\nx\n\\end{proof}\n\\section{C}\n"
        let items = DocumentOutline.scan(text)
        XCTAssertNil(DocumentOutline.current(at: 0, in: []))
        XCTAssertEqual(DocumentOutline.current(at: 0, in: items)?.title, "A")
        XCTAssertEqual(DocumentOutline.current(at: 14, in: items)?.title, "A")
        XCTAssertEqual(DocumentOutline.current(at: 20, in: items)?.title, "B")
        XCTAssertEqual(DocumentOutline.current(at: 45, in: items)?.title, "B", "a section wins over an environment inside it")
        XCTAssertEqual(DocumentOutline.current(at: text.utf16.count, in: items)?.title, "C")
        // Without sections the innermost environment at or before the caret is current.
        let envOnly = DocumentOutline.scan("\\begin{itemize}\n\\begin{enumerate}\nx\n\\end{enumerate}\n\\end{itemize}")
        XCTAssertEqual(DocumentOutline.current(at: 35, in: envOnly)?.title, "enumerate")
        XCTAssertEqual(DocumentOutline.current(at: 3, in: envOnly)?.title, "itemize")
    }

    /// The status bar's breadcrumb chain: enclosing sections only, outermost
    /// first, ancestors being the nearest preceding lower level.
    func testBreadcrumbChain() {
        let text = """
        preamble text
        \\chapter{One}
        \\section{Setup}
        \\subsection{Detail}
        \\section{Results}
        tail text
        """
        let items = DocumentOutline.scan(text)
        let ns = text as NSString
        func caretAfter(_ needle: String) -> Int {
            let r = ns.range(of: needle)
            return r.location + r.length
        }
        // Inside \subsection{Detail}: chapter › section › subsection.
        XCTAssertEqual(DocumentOutline.breadcrumb(at: caretAfter("Detail}"), in: items).map(\.title),
                       ["One", "Setup", "Detail"])
        // After \section{Results}: the subsection is closed by the new section.
        XCTAssertEqual(DocumentOutline.breadcrumb(at: ns.length, in: items).map(\.title),
                       ["One", "Results"])
        // Before any section (in the preamble): empty.
        XCTAssertEqual(DocumentOutline.breadcrumb(at: 0, in: items), [])
        XCTAssertEqual(DocumentOutline.breadcrumb(at: caretAfter("preamble"), in: items), [])
    }
}
