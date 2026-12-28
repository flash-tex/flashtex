import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac
import FlashTeXPreviewV3
import FlashTeXProtocol

/// A click on the page selected one letter of the text, and the next key
/// replaced it. Every jump leaves a plain caret: these click (or jump), type
/// a letter as the keyboard does, and compare the whole text.
@MainActor
final class JumpCaretTests: XCTestCase {
    private var env = EnvironmentOverride()
    private var cache: URL!
    private var window: NSWindow!
    private var tv: NSTextView!
    private var model: ShellModel!

    override func setUp() async throws {
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("jump-caret-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
    }

    override func tearDown() async throws {
        model?.engineV3.stop()
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil; tv = nil; model = nil
        env.restore()
        try? FileManager.default.removeItem(at: cache)
    }

    /// `|` is where the letter typed after the click must land.
    private struct Click {
        var on: String // the page's glyphs in a row, without spaces
        var letter: Int // which of its letters
        var side: CGFloat // 0…1 across that letter
        var lands: String
        init(_ on: String, _ letter: Int, _ side: CGFloat, _ lands: String) { self.on = on; self.letter = letter; self.side = side; self.lands = lands }
    }

    private static let text = """
    \\documentclass{article}
    \\newcommand{\\hello}{Howdy}
    \\begin{document}
    \\section{Quartz}\\label{sec:q}
    Alpha beta gamma.

    An office baffles us.

    Un caf\\'e noir, na\\"{\\i}ve, Zo\u{EB} x.

    We know $u+v=w$ holds.

    Say \\hello{} there and \\LaTeX\\ logo, \\textbf{heavy} words.

    {\\hsize=2.6cm\\noindent Extraordinarily incomprehensible characterization.\\par}

    See \\ref{sec:q}.
    \\end{document}

    """

    private func open(compiled: Bool, text: String = JumpCaretTests.text, at url: URL? = nil) async throws {
        model = ShellModel()
        model.autoCompile = false
        if let url { XCTAssertEqual(model.openTex(at: url, dirty: .discard), .opened) } else { model.replaceProject(entryText: text, named: "main.tex") }
        if compiled {
            try EngineV3TestHost.require()
            model.engineV3Enabled = true
        } else {
            env.set("FLASHTEX_HOST", "none")
        }
        (window, tv) = try await MainThreadStall.hostEditor(model, size: NSSize(width: 1400, height: 900))
        guard compiled else { return try await pause() }
        let s = model.engineV3
        s.start(model: model)
        try await EngineV3TestHost.awaitReady(s)
        model.compileCommand()
        try await wait("the page") { s.pageCount == 1 && s.pages[0] != nil && !s.compiling && s.view != nil }
        window.layoutIfNeeded()
        let pages = try XCTUnwrap(s.view)
        pages.update(revision: s.layoutRevision, zoom: model.previewZoom)
        pages.relayout()
        try await pause()
    }

    private func wait(_ what: String, _ cond: () -> Bool) async throws {
        let end = Date().addingTimeInterval(120)
        while !cond() {
            guard Date() < end else { XCTFail("timeout waiting for \(what)"); throw CancellationError() }
            try await Task.sleep(nanoseconds: 30_000_000)
        }
    }

    /// Past the typing guard, which holds back a jump right after a key.
    private func pause() async throws { try await Task.sleep(nanoseconds: 450_000_000) }

    /// Types a letter where the editor's caret is, returns the text, puts the text back.
    private func type() async throws -> String {
        tv.insertText("Z", replacementRange: tv.selectedRange())
        let typed = tv.string
        model.updateActiveText(Self.text)
        try await wait("the text put back") { self.tv.string == Self.text }
        try await pause()
        return typed
    }

    private func click(_ c: Click) throws {
        let s = model.engineV3, pages = try XCTUnwrap(s.view), page = try XCTUnwrap(s.pages[0]), index = try XCTUnwrap(s.sourceIndex(page: 0))
        var letters = "", at: [(glyph: Int, part: Int, of: Int)] = []
        for (i, g) in index.glyphs.enumerated() {
            guard let font = page.fonts[g.font], let t = EngineV3GlyphText.text(font: font, code: g.code)?.precomposedStringWithCompatibilityMapping,
                  t != " " else { continue }
            for k in 0 ..< t.count { at.append((i, k, t.count)) }
            letters += t
        }
        let r = try XCTUnwrap(letters.range(of: c.on), "“\(c.on)” is on the page: \(letters)")
        let hit = at[letters.distance(from: letters.startIndex, to: r.lowerBound) + c.letter]
        let g = index.glyphs[hit.glyph]
        print("[jump-caret] \(c.on)[\(c.letter)]: part \(hit.part) of \(hit.of), line \(s.sourceMap.location(of: g.span)?.line ?? -1) col \(g.col)")
        let p = CGPoint(x: g.cell.minX + g.cell.width * (CGFloat(hit.part) + c.side) / CGFloat(hit.of), y: g.cell.midY)
        let v = try XCTUnwrap(pages.viewPoint(page: 0, p))
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: pages.convert(v, to: nil), modifierFlags: [], timestamp: 0,
                                                     windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        pages.mouseDown(with: event)
        pages.mouseUp(with: event)
    }

    private func check(_ clicks: [Click]) async throws {
        try await open(compiled: true)
        for c in clicks {
            let bare = c.lands.replacingOccurrences(of: "|", with: "")
            XCTAssertEqual(Self.text.components(separatedBy: bare).count, 2, "\(bare) is in the text once")
            let token = model.selection?.token
            try click(c)
            XCTAssertNotEqual(model.selection?.token, token, "the click on \(c.on) jumped")
            try await pause()
            XCTAssertEqual(tv.selectedRange().length, 0, "\(c.on)[\(c.letter)]: nothing is selected")
            let before = (tv.string as NSString).substring(to: tv.selectedRange().location).components(separatedBy: "\n")
            XCTAssertEqual(model.navigationNote, "main.tex:\(before.count):\(before.last!.count + 1)", "\(c.on)[\(c.letter)]: the status bar says where the caret is")
            let typed = try await type()
            XCTAssertEqual(typed, Self.text.replacingOccurrences(of: bare, with: c.lands.replacingOccurrences(of: "|", with: "Z")),
                           "a click \(c.side) across \(c.on)[\(c.letter)]")
        }
    }

    func testAClickOnALetterPutsTheCaretOnItsNearerSide() async throws {
        try await check([
            Click("beta", 0, 0.2, "Alpha |beta"), Click("beta", 0, 0.8, "Alpha b|eta"),
            Click("beta", 3, 0.8, "Alpha beta| gamma"), Click("gamma.", 5, 0.2, "gamma|."),
            // The ends of a line, and the margin just past them.
            Click("Alpha", 0, 0.2, "|Alpha beta"), Click("Alpha", 0, -0.8, "|Alpha beta"),
            Click("gamma.", 5, 0.8, "gamma.|\n"), Click("gamma.", 5, 2.5, "gamma.|\n"),
        ])
    }

    func testAClickOnALigatureLandsBetweenItsLetters() async throws {
        try await check([
            Click("office", 1, 0.2, "An o|ffice"), Click("office", 1, 0.8, "An of|fice"), Click("office", 3, 0.2, "An off|ice"),
            Click("office", 3, 0.8, "An offi|ce"), Click("office", 4, 0.2, "An offi|ce"), Click("baffles", 4, 0.8, "baffl|es"),
        ])
    }

    func testAClickOnAnAccentedLetterStaysOutsideTheAccentsCommand() async throws {
        try await check([
            Click("enoir", 0, 0.2, "caf|\\'e noir"), Click("enoir", 0, 0.8, "caf\\'e| noir"),
            Click("ve,Zo", 0, 0.2, "na\\\"{\\i}|ve"), Click("noir", 0, 0.2, "\\'e |noir"),
            Click("ex.", 0, 0.2, "Zo|\u{EB} x"), Click("ex.", 0, 0.8, "Zo\u{EB}| x"), // typed as one character of two bytes
        ])
    }

    func testAClickInMathsStaysInTheFormula() async throws {
        try await check([
            Click("u+v=w", 0, 0.2, "know $|u+v=w$"), Click("u+v=w", 2, 0.2, "know $u+|v=w$"), Click("u+v=w", 4, 0.8, "know $u+v=w|$"),
            Click("holds", 0, 0.2, "$ |holds"),
        ])
    }

    func testAClickOnAMacrosTextStaysOutsideItsName() async throws {
        try await check([
            Click("Howdy", 0, 0.2, "Say |\\hello{} there"), Click("Howdy", 4, 0.8, "Say \\hello{}| there"),
            Click("logo", 0, 0.2, "\\LaTeX\\ |logo"), Click("heavy", 2, 0.2, "\\textbf{he|avy}"),
            Click("Quartz", 2, 0.8, "\\section{Qua|rtz}"),
            Click("e1.", 1, 0.2, "See |\\ref{sec:q}."), Click("e1.", 1, 0.8, "See \\ref{sec:q}|."),
        ])
    }

    func testAClickInAHyphenatedWordLandsOnItsLetter() async throws {
        try await check([
            Click("Extraor", 2, 0.2, "Ex|traordinarily"), Click("ization", 6, 0.8, "characterization|."), Click("hensible", 0, 0.2, "incompre|hensible"),
            // Both halves of a word broken over two lines, and the hyphen TeX put there.
            Click("in-com", 1, 0.8, " in|comprehensible"), Click("in-com", 2, 0.8, " in|comprehensible"), Click("in-com", 3, 0.2, " in|comprehensible"),
        ])
    }

    /// Text TeX's output routine makes comes from no line: the caret stays.
    func testAClickOnThePageNumberOrTheRunningHeadMovesNothing() async throws {
        let text = "\\documentclass{article}\n\\pagestyle{myheadings}\\markright{Runner}\n\\begin{document}\nAlpha beta.\n\\end{document}\n"
        try await open(compiled: true, text: text)
        let beta = (text as NSString).range(of: "beta")
        for on in ["Runner", "1"] {
            tv.setSelectedRange(NSRange(location: beta.location, length: 0))
            let token = model.selection?.token
            try click(Click(on, 0, 0.5, ""))
            try await pause()
            XCTAssertEqual(model.selection?.token, token, on)
            XCTAssertEqual(tv.selectedRange(), NSRange(location: beta.location, length: 0), on)
            XCTAssertEqual(model.navigationNote, "Nothing here comes from a line of your source.", on)
        }
    }

    /// The chapter's file opens in a tab, and the letter goes into it.
    func testAClickInAChapterThatIsNotOpen() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("jump-chapter-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let main = "\\documentclass{article}\n\\begin{document}\nAlpha beta.\n\n\\input{chap}\n\\end{document}\n", chap = "Second chapter office.\n"
        try main.write(to: dir.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try chap.write(to: dir.appendingPathComponent("chap.tex"), atomically: true, encoding: .utf8)
        try await open(compiled: true, text: main, at: dir.appendingPathComponent("main.tex"))
        XCTAssertFalse(model.documents.contains { $0.path == "chap.tex" })
        try click(Click("chapter", 2, 0.2, ""))
        try await wait("the chapter") { self.model.activePath == "chap.tex" && self.tv.string == chap }
        try await pause()
        tv.insertText("Z", replacementRange: tv.selectedRange())
        XCTAssertEqual(tv.string, "Second chZapter office.\n")
        XCTAssertEqual(model.documents.first { $0.path == "main.tex" }?.text, main)
    }

    /// Every other jump: nothing of the text is replaced by the next key.
    func testEveryJumpLeavesACaret() async throws {
        try await open(compiled: false)
        let ns = Self.text as NSString
        func caret(_ needle: String) { tv.setSelectedRange(NSRange(location: ns.range(of: needle).location + 1, length: 0)) }
        let beta = Self.text.utf8.distance(from: Self.text.startIndex, to: Self.text.range(of: "beta")!.lowerBound)
        let jumps: [(String, String, () -> Void)] = [
            ("a problem", "beta", { self.model.navigate(to: .init(path: "main.tex", startByte: beta, endByte: beta + 4)) }),
            ("an outline row", "\\section", { self.model.reveal(outlineItem: self.model.outline.first { $0.title == "Quartz" }!) }),
            ("Go to Symbol", "\\section", { self.model.goToSymbol(.init(path: "main.tex", item: self.model.outline.first { $0.title == "Quartz" }!, score: 0)) }),
            ("Go to Line", "Alpha", { self.model.editorNavigation.goToLineInput = "5"; _ = self.model.applyGoToLine() }),
            ("Go to Definition", "\\newcommand", { self.model.goToDefinition(ofCommand: "hello") }),
            ("Go to Matching", "\\label", { caret("\\ref"); self.model.goToMatching() }),
        ]
        for (name, lands, jump) in jumps {
            let token = model.selection?.token
            jump()
            XCTAssertNotEqual(model.selection?.token, token, name)
            XCTAssertNotNil(model.selection?.highlight, "\(name) shows where it went")
            XCTAssertEqual(model.caretLengthUTF16, 0, "\(name): Bold would wrap what looks unselected")
            try await pause()
            XCTAssertEqual(tv.selectedRange(), NSRange(location: ns.range(of: lands).location, length: 0), name)
            let typed = try await type()
            XCTAssertEqual(typed.replacingOccurrences(of: "Z", with: ""), Self.text.replacingOccurrences(of: "Z", with: ""), name)
            XCTAssertEqual(typed.utf16.count, ns.length + 1, name)
        }
    }

    /// What is meant to be selected stays selected: a match found, an
    /// environment, and the user's own selection put back.
    func testAFoundMatchAndTheUsersOwnSelectionStaySelected() async throws {
        try await open(compiled: false)
        let ns = Self.text as NSString
        model.openSearchHit(.init(path: "main.tex", location: ns.range(of: "beta").location, length: 4, line: 5, column: 7, preview: "",
                                  previewMatchLocation: 0, previewMatchLength: 0, groups: []))
        try await pause()
        XCTAssertEqual(tv.selectedRange(), ns.range(of: "beta"))
        let own = ns.range(of: "office")
        tv.setSelectedRange(own)
        model.presentGoToLine()
        model.cancelGoToLine()
        try await pause()
        XCTAssertEqual(tv.selectedRange(), own, "Esc in Go to Line")
        XCTAssertNil(model.selection?.highlight, "no highlight flashes over the user's own selection")
        model.returnKeyboardToEditor()
        try await pause()
        XCTAssertEqual(tv.selectedRange(), own, "Esc in Problems")
        XCTAssertNil(model.selection?.highlight)
    }
}

/// Where a click lands, from the glyph's recorded column alone (the columns
/// are the engine's, as `JumpCaretTests` prints them).
final class ClickCaretPlaceTests: XCTestCase {
    /// `text` with `^` where the column is; returns it with `|` where the caret lands.
    private func land(_ marked: String, _ runs: [EngineV3ClickCaret.Run], _ across: Double) throws -> String {
        let column = try XCTUnwrap(marked.range(of: "^"))
        let before = marked[..<column.lowerBound], text = before + marked[column.upperBound...]
        let line = before.lastIndex(of: "\n").map { before[before.index(after: $0)...] } ?? before[...]
        let place = try XCTUnwrap(EngineV3ClickCaret.place(.init(runs: runs, across: across), lineStart: before.utf8.count - line.utf8.count,
                                                           col: line.utf8.count, in: String(text)))
        let out = NSMutableString(string: String(text))
        out.insert("|", at: place.caret)
        return out as String
    }

    private func run(_ text: String, _ at: Int = 0, _ n: Int = 1, ordinal: Int = 0) -> EngineV3ClickCaret.Run {
        .init(text: text, glyph: at ..< at + n, ordinal: ordinal)
    }

    func testTheCaretLandsBesideTheClickedLetter() throws {
        // The second of two equal letters of a formula, and a letter TeX prints another way.
        XCTAssertEqual(try land("a $x^2+x^$ b".replacingOccurrences(of: "x^2", with: "x2"), [run("x", ordinal: 1)], 0.8), "a $x2+x|$ b")
        XCTAssertEqual(try land("$a-b^$", [run("\u{2212}")], 0.1), "$a|-b$")
        XCTAssertEqual(try land("$\\alpha+b^$", [run("\u{3B1}")], 0.1), "$\\alpha+b|$", "not spelled in the source: the formula's end")
        // A displayed formula and an argument begun lines before.
        XCTAssertEqual(try land("\\[\n y = z\n\\^]\n", [run("z")], 0.9), "\\[\n y = z|\n\\]\n")
        XCTAssertEqual(try land("\\begin{align}\n y &= z\n\\end{align^}\n", [run("y")], 0.1), "\\begin{align}\n |y &= z\n\\end{align}\n")
        XCTAssertEqual(try land("\\caption{One\r\ntwo two^}", [run("two", 1, 1, ordinal: 1)], 0.1), "\\caption{One\r\ntwo t|wo}")
        // Generated text: beside its command, never in its name or argument.
        XCTAssertEqual(try land("See \\ref{x1^}.", [run("1")], 0.9), "See \\ref{x1}|.")
        XCTAssertEqual(try land("See \\ref{x1^}.", [run("1")], 0.1), "See |\\ref{x1}.")
        XCTAssertEqual(try land("\\maketitl^e\nText", [run("Title", 4)], 0.9), "|\\maketitle\nText")
        XCTAssertEqual(try land("\\LaTe^X is", [run("X")], 0.9), "\\LaTeX |is")
        XCTAssertEqual(try land("A \\^& B", [run("&")], 0.9), "A \\&| B")
        XCTAssertEqual(try land("``^`Hi''".replacingOccurrences(of: "``^`", with: "`^`"), [run("\u{201C}")], 0.9), "``|Hi''")
        // Accents, spelled and typed (the column is `ë`'s first byte here).
        XCTAssertEqual(try land("\\'^etude", [run("etude")], 0.1), "|\\'etude")
        XCTAssertEqual(try land("Zo^\u{EB} x", [run("Zo\u{EB}", 2)], 0.9), "Zo\u{EB}| x")
        // A word hyphenated at the start of a line is recorded at the end of the line before.
        XCTAssertEqual(try land("the^\ncharacterization of", [run("ization", 0)], 0.1), "the\ncharacter|ization of")
    }
}
