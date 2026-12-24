#if canImport(CoreGraphics)
import CoreGraphics
#endif
import XCTest
@testable import FlashTeXEditorCore

/// View › Present's rules (SlideShow.swift, SlideNotes.swift): the keys, the
/// clock, notes on a second screen, and which notes belong to which page.
final class SlideShowTests: XCTestCase {
    private func show(_ count: Int = 5, at: Int = 0, _ actions: SlideShow.Action...) -> SlideShow {
        var s = SlideShow(count: count, startingAt: at, now: 0)
        for a in actions { s.perform(a, now: 0) }
        return s
    }

    func testMovingStaysInsideTheDeck() {
        XCTAssertEqual(show(5, .next, .next).index, 2)
        XCTAssertEqual(show(5, .previous).index, 0)
        XCTAssertEqual(show(5, .last, .next).index, 4)
        XCTAssertFalse(show(5, .last, .next).ended, "one key too many never ends the talk")
        XCTAssertEqual(show(5, .last, .first).index, 0)
        XCTAssertNil(show(5, .last).nextIndex)
        XCTAssertEqual(show(5, at: 9).index, 4)
        XCTAssertEqual(show(0).index, 0)
    }

    func testTypedNumberGoesThere() {
        XCTAssertEqual(show(50, .digit(1), .digit(2)).typed, "12")
        let s = show(50, .digit(1), .digit(2), .enter)
        XCTAssertEqual(s.index, 11)
        XCTAssertEqual(s.typed, "")
        XCTAssertEqual(show(5, .digit(9), .digit(9), .enter).index, 4)
        XCTAssertEqual(show(5, .digit(0), .enter).index, 1, "no number: Return is the next slide")
        XCTAssertEqual(show(5, .digit(3), .next).index, 1, "another key forgets the digits")
        XCTAssertEqual(show(5, .digit(3), .next).typed, "")
    }

    func testCancelForgetsDigitsThenEnds() {
        let s = show(5, .digit(3), .cancel)
        XCTAssertFalse(s.ended)
        XCTAssertEqual(s.typed, "")
        XCTAssertTrue(show(5, .digit(3), .cancel, .cancel).ended)
        XCTAssertEqual(show(5, .cancel, .next).index, 0, "nothing moves after the end")
    }

    func testBlankScreenComesBackToTheSameSlide() {
        XCTAssertEqual(show(5, .next, .black).blank, .black)
        XCTAssertEqual(show(5, .next, .black, .black).blank, .none)
        XCTAssertEqual(show(5, .black, .white).blank, .white)
        let back = show(5, .next, .black, .next)
        XCTAssertEqual(back.index, 1)
        XCTAssertEqual(back.blank, .none)
        XCTAssertEqual(show(5, .next, .white, .previous).index, 1)
        XCTAssertEqual(show(5, .black, .last).index, 4)
    }

    func testClockLeavesOutPauses() {
        var s = SlideShow(count: 3, now: 100)
        XCTAssertEqual(s.clock.elapsed(now: 160), 60)
        s.perform(.pauseClock, now: 160)
        XCTAssertTrue(s.clock.isPaused)
        XCTAssertEqual(s.clock.elapsed(now: 500), 60)
        s.perform(.pauseClock, now: 500)
        XCTAssertEqual(s.clock.elapsed(now: 510), 70)
        s.perform(.resetClock, now: 520)
        XCTAssertEqual(s.clock.elapsed(now: 525), 5)
        XCTAssertEqual(SlideShow.Clock.text(5), "0:05")
        XCTAssertEqual(SlideShow.Clock.text(725.9), "12:05")
        XCTAssertEqual(SlideShow.Clock.text(3753), "1:02:33")
    }

    func testNotesSide() {
        XCTAssertNil(SlideShow.notesSide(in: "\\documentclass{beamer}"))
        XCTAssertNil(SlideShow.notesSide(in: "% \\setbeameroption{show notes on second screen}"))
        XCTAssertEqual(SlideShow.notesSide(in: "\\setbeameroption{show notes on second screen}"), .right)
        XCTAssertEqual(SlideShow.notesSide(in: "\\setbeameroption{show notes on second screen = left}"), .left)
        XCTAssertNil(SlideShow.notesSide(in: "\\setbeameroption{show notes on second screen}\n\\setbeameroption{hide notes}"))
        let double43 = CGSize(width: 725.669, height: 272.126), slide169 = CGSize(width: 455, height: 256)
        XCTAssertTrue(SlideShow.NotesSide.right.fits(double43), "beamer's page with notes beside a 4:3 slide")
        XCTAssertFalse(SlideShow.NotesSide.right.fits(slide169))
        XCTAssertTrue(SlideShow.NotesSide.bottom.fits(CGSize(width: 455, height: 512)))
        XCTAssertFalse(SlideShow.NotesSide.bottom.fits(slide169))
        let box = CGRect(x: 0, y: 0, width: 200, height: 80)
        XCTAssertEqual(SlideShow.NotesSide.right.parts(of: box).slide, CGRect(x: 0, y: 0, width: 100, height: 80))
        XCTAssertEqual(SlideShow.NotesSide.left.parts(of: box).slide, CGRect(x: 100, y: 0, width: 100, height: 80))
        XCTAssertEqual(SlideShow.NotesSide.bottom.parts(of: box).slide, CGRect(x: 0, y: 40, width: 200, height: 40))
        XCTAssertEqual(SlideShow.NotesSide.top.parts(of: box).notes, CGRect(x: 0, y: 40, width: 200, height: 40))
    }
}

final class SlideNotesTests: XCTestCase {
    private let deck = #"""
    \documentclass{beamer}
    \AtBeginSection[]{\begin{frame}{Outline}\tableofcontents\end{frame}}
    \begin{document}
    \frame{\titlepage\note{Say hello.}}
    \section{One}
    \begin{frame}{A}
      \begin{itemize}
        \item<1-> x \note[item]{First}
        \item<2-> y \note<2>[item]{Second}
      \end{itemize}
    \end{frame}
    \note{After \emph{A}.}
    \begin{frame}[fragile]{V}
      \verb|\note{no}| \pause b
      % \note{commented out}
      \note{Run the demo.}
    \end{frame}
    \begin{frame}{Last}
    \end{frame}
    \end{document}
    """#

    func testFramesAndTheirNotes() {
        let f = SlideNotes.frames(in: deck)
        XCTAssertEqual(f.map(\.notes), [["Say hello."], ["• First", "• Second", "After A."], ["Run the demo."], []])
        XCTAssertEqual(f.map(\.firstLine), [4, 6, 13, 18])
        XCTAssertEqual(f.map(\.lastLine), [4, 11, 17, 19])
        XCTAssertEqual(SlideNotes.frames(in: "\\begin{frame}\\note{in a chapter file}\\end{frame}").first?.notes, ["in a chapter file"])
        XCTAssertEqual(SlideNotes.frames(in: "\\note{before any frame}"), [])
        XCTAssertEqual(SlideNotes.frames(in: "\\begin{frame}\\note{never closed").count, 0)
    }

    func testFramePagesFromTheNavFile() {
        let nav = "\\headcommand {\\slideentry {0}{0}{1}{1/1}{}{0}}\n\\headcommand {\\beamer@framepages {1}{1}}\r\n\\headcommand {\\beamer@framepages {2}{4}}\n\\headcommand {\\beamer@sectionpages {1}{4}}\n"
        XCTAssertEqual(SlideNotes.framePages(nav: nav), [0...0, 1...3])
        XCTAssertEqual(SlideNotes.framePages(nav: "\\headcommand {\\beamer@framepages {4}{2}}"), [])
    }

    private func mark(_ line: Int, _ n: Int = 10) -> [SlideNotes.Mark: Int] { [.init(path: "main.tex", line: line): n] }

    /// Pages: title, section outline, A (2 steps), V (2 steps, from the
    /// `.vrb` file beamer writes), Last — as pdflatex makes them.
    func testNotesOfEachPage() {
        let source = [ProjectSearch.Source(path: "main.tex", text: deck)]
        let vrb: [SlideNotes.Mark: Int] = [.init(path: "main.vrb", line: 1): 30, .init(path: "main.tex", line: 5): 3]
        let marks: [Int: [SlideNotes.Mark: Int]] = [0: mark(4), 1: mark(5), 2: mark(11), 3: mark(11), 4: vrb, 5: vrb, 6: mark(19)]
        let groups = [0...0, 1...1, 2...3, 4...5, 6...6]
        let a = ["• First", "• Second", "After A."]
        XCTAssertEqual(SlideNotes.notes(pageCount: 7, marks: marks, groups: groups, sources: source),
                       [["Say hello."], [], a, a, ["Run the demo."], ["Run the demo."], []],
                       "the outline page is no frame of the source; the fragile frame is the one between its neighbours")
        // Without the .nav file two pages could be one frame or two: no guess.
        XCTAssertEqual(SlideNotes.notes(pageCount: 7, marks: marks, groups: [], sources: source),
                       [["Say hello."], [], a, a, [], [], []])
        // Ranges of an older run do not fit the pages: ignored.
        XCTAssertEqual(SlideNotes.pageUnits(pageCount: 7, groups: [0...0, 1...4]).count, 7)
    }

    func testAPageGoesToTheFrameMostOfItComesFrom() {
        let source = [ProjectSearch.Source(path: "main.tex", text: deck)]
        var m = mark(11, 40)
        m[.init(path: "main.tex", line: 4)] = 12 // the title, repeated in the footline
        XCTAssertEqual(SlideNotes.notes(pageCount: 1, marks: [0: m], groups: [], sources: source).first?.first, "• First")
        XCTAssertEqual(SlideNotes.notes(pageCount: 2, marks: [:], groups: [], sources: []), [[], []])
        XCTAssertEqual(SlideNotes.notes(pageCount: 0, marks: [:], groups: [], sources: source), [])
    }

    func testReadable() {
        XCTAssertEqual(SlideNotes.readable("One\n  two % aside\n three.\n\nNext."), "One two three.\n\nNext.")
        XCTAssertEqual(SlideNotes.readable("\\begin{itemize}\n\\item a\n\\item[b)] c\n\\end{itemize}"), "• a\n• c")
        XCTAssertEqual(SlideNotes.readable("50\\% of~\\textbf{all \\emph{those}} $x^2$\\\\ then \\cite{k}"), "50% of all those $x^2$\nthen \\cite{k}")
        XCTAssertEqual(SlideNotes.readable("a\n%\nb"), "a b", "a lone % is not a paragraph break")
        XCTAssertEqual(SlideNotes.readable("\\itemize"), "\\itemize")
        XCTAssertEqual(SlideNotes.readable("  % nothing"), "")
    }
}
