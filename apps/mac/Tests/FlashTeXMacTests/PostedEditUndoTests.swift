import AppKit
import XCTest
@testable import FlashTeXMac

/// Undo of an inserted capture, a fix, a table or structure edit, a wrap or
/// Toggle Comment left the text it put back selected, so the next key
/// replaced it. Here each is undone and redone, with a letter typed after.
@MainActor
final class PostedEditUndoTests: XCTestCase {
    private var env = EnvironmentOverride()
    private var cache: URL!
    private var window: NSWindow!
    private var tv: NSTextView!
    private var model: ShellModel!

    private static let text = """
    \\documentclass{article}
    \\begin{document}
    Some \\txtbf{bold} words.
    \\begin{itemize}
    \\item One.
    \\end{itemize}
    Last line.
    \\end{document}

    """
    private var ns: NSString { Self.text as NSString }

    override func setUp() async throws {
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("posted-undo-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
        env.set("FLASHTEX_HOST", "none")
        model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: Self.text)
        (window, tv) = try await MainThreadStall.hostEditor(model, size: NSSize(width: 1200, height: 700))
        try await pause()
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil; tv = nil; model = nil
        env.restore()
        try? FileManager.default.removeItem(at: cache)
    }

    private func pause() async throws { try await Task.sleep(nanoseconds: 300_000_000) }

    private func post(_ range: NSRange, _ text: String, caretAfter: Int? = nil, grouped: [EditorKeyHandling.LineEdit] = []) {
        model.pendingEdit = .init(path: "main.tex", nsRange: range, text: text, token: model.nextEditToken(), revision: model.editorRevision,
                                  groupedEdits: grouped, caretAfter: caretAfter)
    }

    /// A letter typed now is only added, at the caret; it is undone again.
    /// In the name of a `\begin` it is added to the `\end` too (linked rename).
    private func typeALetter(_ what: String) async throws {
        let before = tv.string, at = tv.selectedRange()
        XCTAssertEqual(at.length, 0, "\(what): nothing is selected")
        tv.insertText("Z", replacementRange: NSRange(location: NSNotFound, length: 0))
        var expected = (before as NSString).replacingCharacters(in: NSRange(location: at.location, length: 0), with: "Z")
        for name in ["itemize", "enumerate"] where expected.contains("\\begin{Z\(name)}") {
            expected = expected.replacingOccurrences(of: "\\end{\(name)}", with: "\\end{Z\(name)}")
        }
        XCTAssertEqual(tv.string, expected, what)
        try await pause()
        XCTAssertEqual(model.activeText, tv.string, what)
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, before, "\(what): the letter undone")
        try await pause()
    }

    /// `edit` with `selected` selected, one Undo, one Redo, one Undo.
    /// `afterUndo` is what is selected then; nil: only that it is a caret.
    private func check(_ what: String, selected: NSRange, afterUndo: NSRange?, _ edit: () -> Void) async throws {
        tv.setSelectedRange(selected)
        try await pause()
        edit()
        let end = Date().addingTimeInterval(20)
        while tv.string == Self.text {
            guard Date() < end else { return XCTFail("\(what) was not applied") }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        try await pause()
        let applied = tv.string
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, Self.text, "\(what): one Undo takes all of it")
        if let afterUndo { XCTAssertEqual(tv.selectedRange(), afterUndo, "\(what): undone") } else { XCTAssertEqual(tv.selectedRange().length, 0, "\(what): undone") }
        try await pause()
        tv.undoManager?.redo()
        XCTAssertEqual(tv.string, applied, "\(what): redone")
        try await pause()
        try await typeALetter("\(what), redone")
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, Self.text, "\(what): undone again")
        try await pause()
        XCTAssertEqual(model.activeText, Self.text, what)
        // (a letter was typed and undone in between)
        if let afterUndo { XCTAssertEqual(tv.selectedRange(), afterUndo, "\(what): undone again") } else { XCTAssertEqual(tv.selectedRange().length, 0, "\(what): undone again") }
        if tv.selectedRange().length == 0 { try await typeALetter("\(what), undone") }
    }

    private func caret(_ at: Int) -> NSRange { NSRange(location: at, length: 0) }

    func testUndoOfAnInsertionOrAFixLeavesACaret() async throws {
        let here = caret(ns.range(of: "Last").location)
        let wrong = ns.range(of: "\\txtbf")
        try await check("a fix", selected: here, afterUndo: caret(NSMaxRange(wrong))) { post(wrong, "\\textbf") }
        let words = ns.range(of: "words").location
        try await check("a capture", selected: here, afterUndo: caret(words)) { post(caret(words), "$x^2$") }
        try await check("the bridge's copy", selected: here, afterUndo: caret(words)) {
            post(NSRange(location: 0, length: ns.length), Self.text.replacingOccurrences(of: "words", with: "$x^2$words"))
        }
    }

    func testUndoOfAnEditOfABlockLeavesACaret() async throws {
        let list = ns.range(of: "\\begin{itemize}\n\\item One.\n\\end{itemize}")
        let here = caret(ns.range(of: "One").location)
        try await check("Edit Table", selected: here, afterUndo: caret(list.location)) {
            post(list, "\\begin{tabular}{l}\nA\\\\\n\\end{tabular}", caretAfter: list.location)
        }
        let v = try XCTUnwrap(tv as? CompletingTextView)
        try await check("Edit Structure", selected: here, afterUndo: nil) {
            v.replaceTeXpandStructure(list, with: "\\begin{pmatrix}\na & b\n\\end{pmatrix}", caret: list.location + 20)
        }
        let names = [ns.range(of: "itemize"), ns.range(of: "itemize", options: .backwards)]
        try await check("Change Environment", selected: here, afterUndo: nil) {
            post(names[0], "enumerate", grouped: names.map { .init(range: $0, replacement: "enumerate") })
        }
    }

    /// Wrap and Toggle Comment act on what is selected: Undo selects it
    /// again, and a caret stays a caret.
    func testUndoOfAWrapOrACommentGivesTheSelectionBack() async throws {
        let v = try XCTUnwrap(tv as? CompletingTextView)
        let bold = ns.range(of: "bold"), lines = ns.range(of: "\\item One.\n\\end{itemize}\nLast")
        for sel in [lines, caret(ns.range(of: "One").location)] {
            try await check("Toggle Comment \(sel)", selected: sel, afterUndo: sel) { v.toggleLineComment() }
            try await check("Wrap in Environment \(sel)", selected: sel, afterUndo: sel) { model.wrapSelection(inEnvironment: "center") }
        }
        try await check("Bold", selected: bold, afterUndo: bold) { model.wrapSelectionBold() }
        try await check("Bold with nothing selected", selected: caret(bold.location), afterUndo: caret(bold.location)) { model.wrapSelectionBold() }
        // In Vim a selection is VISUAL mode, where the next key is a command on it.
        v.vimEnabledOverride = true
        defer { v.vimEnabledOverride = nil }
        tv.setSelectedRange(lines)
        v.toggleLineComment()
        try await pause()
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, Self.text)
        XCTAssertEqual(tv.selectedRange(), caret(lines.location))
    }
}
