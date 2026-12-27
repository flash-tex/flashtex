import AppKit
import XCTest
@testable import FlashTeXMac

/// An applied quick fix or capture stayed selected, so the next key replaced
/// it. These apply one, type a letter as the keyboard does, and compare the
/// whole text (`Z` is that letter); one Undo then removes the insertion.
@MainActor
final class InsertionCaretTests: XCTestCase {
    private var env = EnvironmentOverride()
    private var cache: URL!
    private var window: NSWindow!
    private var tv: NSTextView!
    private var model: ShellModel!

    override func setUp() async throws {
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("insertion-caret-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
        env.set("FLASHTEX_HOST", "none")
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil; tv = nil; model = nil
        env.restore()
        try? FileManager.default.removeItem(at: cache)
    }

    private static let text = "\\documentclass{article}\n\\begin{document}\nSome \\txtbf{bold} words.\n\\end{document}\n"

    private func open() async throws {
        model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: Self.text)
        (window, tv) = try await MainThreadStall.hostEditor(model, size: NSSize(width: 1200, height: 700))
        try await pause()
    }

    private func pause() async throws { try await Task.sleep(nanoseconds: 300_000_000) }

    /// Applies the edit, types, and undoes the letter and then the edit.
    private func check(_ what: String, _ range: NSRange, _ text: String, bound: Bool = true, gives typed: String, by apply: (() throws -> Void)? = nil) async throws {
        if let apply { try apply() } else { model.pendingEdit = .init(path: "main.tex", nsRange: range, text: text, token: model.nextEditToken(), revision: bound ? model.editorRevision : nil) }
        let applied = (Self.text as NSString).replacingCharacters(in: range, with: text)
        let end = Date().addingTimeInterval(20)
        while tv.string != applied {
            guard Date() < end else { return XCTFail("\(what) was not applied") }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        try await pause()
        XCTAssertEqual(tv.selectedRange().length, 0, "\(what): nothing is selected")
        tv.insertText("Z", replacementRange: tv.selectedRange())
        XCTAssertEqual(tv.string, typed, what)
        try await pause()
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, applied, "\(what): the first Undo takes the letter")
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, Self.text, "\(what): the second takes the whole insertion")
        try await pause()
        XCTAssertEqual(model.activeText, Self.text)
    }

    func testALetterAfterAFixOrACaptureNeverReplacesIt() async throws {
        try await open()
        let ns = Self.text as NSString
        try await check("a corrected command", ns.range(of: "\\txtbf"), "\\textbf",
                        gives: Self.text.replacingOccurrences(of: "\\txtbf", with: "\\textbfZ")) { [self] in
            // Fix… > Apply in the Problems panel, in one turn so its sheet never shows.
            let at = Self.text.utf8.count - Self.text[Self.text.range(of: "\\txtbf")!.lowerBound...].utf8.count
            let fix = EditorDiagnostics.Explanation(catalogID: nil, title: "t", category: "c", severity: "error", message: "m", why: "", whatHappened: "",
                                                    suggestions: [.init(text: "\\textbf", confidence: "high", edits: [.init(path: "main.tex", startByte: at, endByte: at + 6, replacement: "\\textbf")])],
                                                    context: nil)
            model.quickFix = try EditorDiagnostics.QuickFix.prepare(fix, path: "main.tex", in: Self.text, compiledText: Self.text).get()
            model.applyQuickFix()
        }
        let preamble = NSRange(location: ns.range(of: "\\begin{document}").location, length: 0)
        try await check("a package line", preamble, "\\usepackage{amsmath}\n",
                        gives: Self.text.replacingOccurrences(of: "\\begin{document}", with: "\\usepackage{amsmath}\nZ\\begin{document}"))
        let words = NSRange(location: ns.range(of: "words").location, length: 0)
        try await check("a capture", words, "$x_{}^{2}$",
                        gives: Self.text.replacingOccurrences(of: "words", with: "$x_{}^{2}$Zwords"))
    }

    /// The bridge gives back its own copy of the whole document.
    func testAWholeDocumentBroughtBackLeavesTheCaretAtWhatChanged() async throws {
        try await open()
        let whole = NSRange(location: 0, length: (Self.text as NSString).length)
        try await check("the bridge's copy", whole, Self.text.replacingOccurrences(of: "words", with: "\u{1D465}words"), bound: false,
                        gives: Self.text.replacingOccurrences(of: "words", with: "\u{1D465}Zwords"))
    }

    /// Wrapping nothing leaves the place to fill in: a letter typed the moment
    /// the edit is there goes inside.
    func testALetterAfterWrappingNothingGoesInside() async throws {
        try await open()
        let words = (Self.text as NSString).range(of: "words").location, indent = EditorPreferences.shared.indentString
        let wraps: [(String, (ShellModel) -> Void, String, String)] = [
            ("Bold", { $0.wrapSelectionBold() }, "words", "\\textbf{Z}words"),
            ("Italic", { $0.wrapSelectionEmphasis() }, "words", "\\emph{Z}words"),
            ("Underline", { $0.wrapSelectionUnderline() }, "words", "\\underline{Z}words"),
            ("Wrap in Environment", { $0.wrapSelection(inEnvironment: "center") }, "Some \\txtbf{bold} words.\n",
             "\\begin{center}\n\(indent)ZSome \\txtbf{bold} words.\n\\end{center}\n"),
        ]
        for (what, wrap, old, new) in wraps {
            tv.setSelectedRange(NSRange(location: words, length: 0))
            try await pause()
            wrap(model)
            let end = Date().addingTimeInterval(20)
            while tv.string == Self.text {
                guard Date() < end else { return XCTFail("\(what) was not applied") }
                try await Task.sleep(nanoseconds: 5_000_000)
            }
            tv.insertText("Z", replacementRange: tv.selectedRange())
            XCTAssertEqual(tv.string, Self.text.replacingOccurrences(of: old, with: new), what)
            try await pause()
            tv.undoManager?.undo()
            tv.undoManager?.undo()
            XCTAssertEqual(tv.string, Self.text, "\(what): undone")
            try await pause()
        }
    }

    func testWhatAnEditWrote() {
        func written(_ old: String, _ new: String, at range: NSRange? = nil) -> NSRange {
            ShellModel.PendingEdit(path: "a", nsRange: range ?? NSRange(location: 0, length: (old as NSString).length), text: new, token: 1).written(over: old as NSString)
        }
        XCTAssertEqual(written("abc", "XY", at: NSRange(location: 1, length: 1)), NSRange(location: 1, length: 2))
        XCTAssertEqual(written("", "XY"), NSRange(location: 0, length: 2))
        XCTAssertEqual(written("abc", "aXbc"), NSRange(location: 1, length: 1))
        XCTAssertEqual(written("abc", "ac"), NSRange(location: 1, length: 0))
        XCTAssertEqual(written("aa", "aaa"), NSRange(location: 2, length: 1))
        XCTAssertEqual(written("abc", "abc"), NSRange(location: 3, length: 0))
        // Two letters that share their first UTF-16 half are never split.
        XCTAssertEqual(written("a\u{1D465}b", "a\u{1D466}b"), NSRange(location: 1, length: 2))
    }
}
