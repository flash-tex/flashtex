import AppKit
import XCTest
import FlashTeXDisplayListV3
import FlashTeXEditorCore
@testable import FlashTeXMac

/// The host's copy of a document is the editor's text, byte for byte, after
/// edits it was not sent as they were made. Each case left the two different
/// for good: the fast path takes the bytes a key deleted from the two texts'
/// lengths, so the next deletion also took what the host had too much, at the
/// caret, and the lengths checked afterwards agreed.
@MainActor
final class EngineV3SameTextTests: XCTestCase {
    private var env = EnvironmentOverride()
    override func setUp() async throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", FileManager.default.temporaryDirectory.appendingPathComponent("v3-same-text-\(getpid())").path)
    }
    override func tearDown() async throws { env.restore() }

    private static let doc = """
    \\documentclass{article}
    \\begin{document}
    alpha beta gamma

    caf\u{65}\u{301} one two three four

    last words of the text
    \\end{document}

    """

    private func waitUntil(_ what: String, line: UInt = #line, _ cond: () -> Bool) async throws {
        let end = Date().addingTimeInterval(120)
        while !cond() {
            guard Date() < end else { return XCTFail("timeout waiting for \(what)", line: line) }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    private func editor(_ model: ShellModel) async throws -> (NSWindow, NSTextView, EngineV3Session) {
        try EngineV3TestHost.require()
        model.replaceProject(entryText: Self.doc, named: "main.tex")
        model.engineV3Enabled = true
        model.autoCompile = true
        let (window, tv) = try await MainThreadStall.hostEditor(model)
        let s = model.engineV3
        s.start(model: model)
        try await EngineV3TestHost.awaitReady(s)
        try await waitUntil("the first compile") { s.doneCount > 0 && !s.compiling && s.view?.window === window }
        return (window, tv, s)
    }

    private func caret(_ tv: NSTextView, after words: String) {
        let r = (tv.string as NSString).range(of: words)
        XCTAssertNotEqual(r.location, NSNotFound, words)
        tv.setSelectedRange(NSRange(location: NSMaxRange(r), length: 0))
    }

    private func key(_ s: EngineV3Session, _ edit: () -> Void) {
        s.nextKeystrokeNs = MonotonicClock.nowNs()
        edit()
        s.nextKeystrokeNs = nil
    }

    /// The host's copy of `path` is `text` once every compile sent is done.
    private func assertHostHas(_ text: String, _ s: EngineV3Session, path: String = "main.tex", _ what: String, line: UInt = #line) async throws {
        try await Task.sleep(nanoseconds: 100_000_000)
        try await waitUntil("the compiles", line: line) { !s.compiling }
        let held = try Data(contentsOf: XCTUnwrap(s.projectCopy, line: line).appendingPathComponent(path))
        XCTAssertEqual(String(decoding: held, as: UTF8.self).debugDescription, text.debugDescription, what, line: line)
        XCTAssertEqual(Array(held), Array(text.utf8), what, line: line)
    }

    /// An input method's text typed over a selected word and given up (Esc):
    /// the word is gone from the editor, which says so to no one.
    func testAWordLostToAGivenUpComposition() async throws {
        let model = ShellModel()
        let (window, tv, s) = try await editor(model)
        defer { s.stop(); window.contentView = nil }
        let none = NSRange(location: NSNotFound, length: 0)
        tv.setSelectedRange((tv.string as NSString).range(of: "beta"))
        key(s) { tv.setMarkedText("k", selectedRange: NSRange(location: 1, length: 0), replacementRange: none) }
        key(s) { tv.setMarkedText("", selectedRange: NSRange(location: 0, length: 0), replacementRange: none) }
        caret(tv, after: "last words")
        key(s) { tv.deleteWordBackward(nil) }
        XCTAssertFalse(tv.string.contains("beta"))
        XCTAssertFalse(tv.string.contains("words"))
        try await assertHostHas(SourceEditorView.nativeText(of: tv), s, "a word deleted after the composition")
        // Ordinary compositions still go out as they are committed.
        let sent = s.fastEditsSent
        key(s) { tv.setMarkedText("ㅎ", selectedRange: NSRange(location: 1, length: 0), replacementRange: none) }
        key(s) { tv.setMarkedText("하", selectedRange: NSRange(location: 1, length: 0), replacementRange: none) }
        key(s) { tv.insertText("한", replacementRange: none) }
        XCTAssertEqual(s.fastEditsSent, sent + 1, "the commit went out at once")
        try await assertHostHas(SourceEditorView.nativeText(of: tv), s, "a syllable committed")
    }

    /// `e` and a combining accent replaced by `é`: Swift's `==` calls the two texts equal.
    func testALetterComposedAnotherWayIsSent() async throws {
        let model = ShellModel()
        let (window, tv, s) = try await editor(model)
        defer { s.stop(); window.contentView = nil }
        tv.insertText("\u{E9}", replacementRange: (tv.string as NSString).range(of: "\u{65}\u{301}", options: .literal))
        try await assertHostHas(SourceEditorView.nativeText(of: tv), s, "é in place of e and an accent")
        caret(tv, after: "last words")
        key(s) { tv.deleteBackward(nil) }
        try await assertHostHas(SourceEditorView.nativeText(of: tv), s, "a letter deleted after it")
    }

    /// Another program saves the file while a character is half typed.
    func testAFileReloadedDuringAComposition() async throws {
        let model = ShellModel()
        let (window, tv, s) = try await editor(model)
        defer { s.stop(); window.contentView = nil }
        let none = NSRange(location: NSNotFound, length: 0)
        caret(tv, after: "last words")
        key(s) { tv.setMarkedText("ㅎ", selectedRange: NSRange(location: 1, length: 0), replacementRange: none) }
        model.updateActiveText(Self.doc.replacingOccurrences(of: "alpha", with: "alpha and more"))
        key(s) { tv.insertText("한", replacementRange: none) }
        try await assertHostHas(model.activeText, s, "the commit after the reload")
    }

    /// A key that arrives after a tab switch and before the editor shows the new tab.
    func testAKeyBetweenATabSwitchAndTheNewTab() async throws {
        let model = ShellModel()
        let (window, tv, s) = try await editor(model)
        defer { s.stop(); window.contentView = nil }
        model.documents.append(.init(path: "ch.tex", text: String(repeating: "chapter words\n", count: 40)))
        let done = s.doneCount
        s.compileNow(model: model)
        try await waitUntil("the chapter sent") { s.doneCount > done && !s.compiling }
        caret(tv, after: "last words")
        model.activePath = "ch.tex"
        key(s) { tv.insertText("x", replacementRange: tv.selectedRange()) }
        try await assertHostHas(model.documents[1].text, s, path: "ch.tex", "the other tab's file")
        try await assertHostHas(model.documents[0].text, s, "the file typed in")
        XCTAssertTrue(model.documents[0].text.contains("last wordsx"))
    }

    /// A second tab `ch.tex`, sent to the host; the editor still shows `main.tex`.
    private func chapter(_ model: ShellModel, _ s: EngineV3Session) async throws {
        model.documents.append(.init(path: "ch.tex", text: String(repeating: "chapter words\n", count: 40)))
        let done = s.doneCount
        s.compileNow(model: model)
        try await waitUntil("the chapter sent") { s.doneCount > done && !s.compiling }
    }

    /// A tab not shown takes a change of the same length that no compile has
    /// sent yet (a rename's other file); the user goes to it and types.
    func testAKeyInATabChangedWhileHidden() async throws {
        let model = ShellModel()
        let (window, tv, s) = try await editor(model)
        defer { s.stop(); window.contentView = nil }
        try await chapter(model, s)
        model.documents[1].text = model.documents[1].text.replacingOccurrences(of: "chapter", with: "CHAPTER")
        model.activePath = "ch.tex"
        try await waitUntil("the editor showing the chapter") {
            (tv.delegate as? SourceEditorView.Coordinator)?.lastDocumentID == model.editorDocumentIdentity
                && SourceEditorView.nativeText(of: tv) == model.documents[1].text
        }
        tv.setSelectedRange(NSRange(location: 7, length: 0))
        key(s) { tv.insertText("x", replacementRange: tv.selectedRange()) }
        XCTAssertTrue(model.documents[1].text.hasPrefix("CHAPTERx words"))
        try await assertHostHas(model.documents[1].text, s, path: "ch.tex", "the tab changed while hidden")
        // In step again: the next key goes out by itself.
        let sent = s.fastEditsSent
        key(s) { tv.insertText("y", replacementRange: tv.selectedRange()) }
        XCTAssertEqual(s.fastEditsSent, sent + 1, "the next key went out at once")
        try await assertHostHas(model.documents[1].text, s, path: "ch.tex", "the key after it")
    }

    /// An edit of a tab not shown (a rename, Replace All) is compiled without a key.
    func testAnEditOfAHiddenTabIsCompiled() async throws {
        let model = ShellModel()
        let (window, _, s) = try await editor(model)
        defer { s.stop(); window.contentView = nil }
        try await chapter(model, s)
        let text = model.documents[1].text
        let plan = try XCTUnwrap(ProjectSearch.FileEdits.make(path: "ch.tex", text: text, edits: [.init(location: 0, length: 7, text: "CHAPTER")]))
        let done = s.doneCount
        XCTAssertNil(model.editOpenDocument(plan, actionName: "Rename Symbol"))
        try await waitUntil("a compile of the hidden edit") { s.doneCount > done }
        try await assertHostHas(model.documents[1].text, s, path: "ch.tex", "the hidden tab's edit")
        XCTAssertTrue(model.documents[1].text.hasPrefix("CHAPTER words"))
    }

    /// The host refuses an edit (here past the end of a file cut short): it is sent the whole text.
    func testARefusedEditIsSentAgainWhole() async throws {
        let model = ShellModel()
        let (window, tv, s) = try await editor(model)
        defer { s.stop(); window.contentView = nil }
        try Data("cut".utf8).write(to: XCTUnwrap(s.projectCopy).appendingPathComponent("main.tex"))
        caret(tv, after: "last words")
        let done = s.doneCount
        key(s) { tv.insertText("x", replacementRange: tv.selectedRange()) }
        try await waitUntil("a compile after the refusal") { s.doneCount > done }
        try await assertHostHas(SourceEditorView.nativeText(of: tv), s, "after a refused edit")
    }
}
