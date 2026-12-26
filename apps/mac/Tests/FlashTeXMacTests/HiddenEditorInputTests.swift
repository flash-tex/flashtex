import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// The editor's column can be hidden (the narrow layout's Show preview, a
/// divider dragged over it) while its text view lives on. A jump to the
/// source then selected text in it and gave it the keyboard, so the next key
/// replaced a line nobody saw and autosave wrote the damage. Two rules:
///
/// - a hidden editor has no keyboard and takes no editing command;
/// - a jump the user asks for shows the text (`ShellModel.selection`), a
///   passive caret restore does not.
///
/// The window's real content; the keys go through the window, to whatever
/// has the keyboard.
@MainActor
final class HiddenEditorInputTests: XCTestCase {
    private static let text = "\\documentclass{book}\n\\begin{document}\n\\section{One}\n\\label{one}\n\n\\include{chapters/01-introduction}\n"
        + (1 ... 80).map { "Line \($0) of text.\n" }.joined() + "\\section{Two}\nSee \\ref{one}.\n\\end{document}\n"
    private static let chapter = "\\chapter{Intro}\nThe chapter's text.\n"
    private static var warned: NSRange { (text as NSString).range(of: "\\include{chapters/01-introduction}") }

    private var window: NSWindow!
    private var tv: CompletingTextView!
    private var env = EnvironmentOverride()
    private var cache: URL!

    override func setUp() async throws {
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("hidden-editor-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
        env.set("FLASHTEX_HOST", "none")
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
        tv = nil
        env.restore()
        try? FileManager.default.removeItem(at: cache)
    }

    // MARK: harness

    private func waitUntil(_ what: String, timeout: TimeInterval = 10, _ cond: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if cond() { return }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTFail("timed out waiting for \(what)")
    }

    private func settle() async throws { try await Task.sleep(nanoseconds: 250_000_000) }

    /// The window at a width where one column shows at a time, with one warning on the \include line.
    private func open(width: CGFloat = 760) async throws -> ShellModel {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: Self.text)
        model.documents.append(.init(path: "chapters/01-introduction.tex", text: Self.chapter))
        let r = Self.warned
        model.engineV3Diagnostics = [.init(severity: .warning, message: "Overfull line",
                                           source: .init(path: "main.tex", startByte: r.location, endByte: NSMaxRange(r)), recovery: nil)]
        model.setEngineV3CompiledDocuments(["main.tex": Self.text])
        let (w, view) = try await MainThreadStall.hostEditor(model, size: NSSize(width: width, height: 650))
        window = w
        tv = try XCTUnwrap(view as? CompletingTextView)
        try await waitUntil("the editor holds the file") { tv.string == Self.text }
        try await settle()
        return model
    }

    /// The tab bar's Show preview: the page replaces the text, which had the keyboard.
    private func showPreview(_ model: ShellModel) async throws {
        window.makeFirstResponder(tv)
        model.narrowPreviewShown = true
        try await waitUntil("the text is hidden") { tv.isHiddenOrHasHiddenAncestor }
        try await settle()
    }

    private func key(_ characters: String, code: UInt16, _ modifiers: NSEvent.ModifierFlags = []) throws -> NSEvent {
        try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
                                       windowNumber: window.windowNumber, context: nil, characters: characters,
                                       charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code))
    }

    private var editorHasKeyboard: Bool {
        guard let v = window.firstResponder as? NSView, let scroll = tv.enclosingScrollView else { return false }
        return v.isDescendant(of: scroll)
    }

    // MARK: the report

    /// Show preview, Next Diagnostic, one letter: the letter replaced the
    /// whole `\include` line of the hidden text.
    func testALetterAfterNextDiagnosticNeverReplacesHiddenText() async throws {
        let model = try await open()
        XCTAssertTrue(model.narrowLayout)
        try await showPreview(model)
        window.sendEvent(try key("z", code: 6))
        try await settle()
        XCTAssertEqual(model.activeText, Self.text, "the page is showing: a letter goes nowhere")

        model.goToDiagnostic(forward: true)
        try await waitUntil("the jump goes to the warning's line") { tv.selectedRange() == NSRange(location: Self.warned.location, length: 0) }
        try await settle()
        let hidden = tv.isHiddenOrHasHiddenAncestor
        XCTAssertFalse(hidden, "Next Diagnostic shows the text")
        XCTAssertTrue(editorHasKeyboard)
        guard hidden else { return }
        window.sendEvent(try key("z", code: 6))
        try await settle()
        XCTAssertEqual(model.activeText, Self.text, "a letter changed text that is not on screen")
    }

    // MARK: (a) a hidden editor takes no input

    func testHidingTheEditorTakesTheKeyboardAndShowingItGivesItBack() async throws {
        let model = try await open()
        try await showPreview(model)
        XCTAssertFalse(editorHasKeyboard, "\(String(describing: window.firstResponder))")
        // Nothing gives it back while hidden, whoever asks.
        window.makeFirstResponder(tv)
        XCTAssertFalse(editorHasKeyboard, "a hidden editor refuses the keyboard")
        model.returnKeyboardToEditor() // Esc in Problems
        try await settle()
        XCTAssertFalse(editorHasKeyboard)
        XCTAssertTrue(tv.isHiddenOrHasHiddenAncestor, "Esc in Problems is no request to leave the page")

        // Keys, and an editing chord offered to the window's views.
        for event in [try key("z", code: 6), try key("\u{7F}", code: 51)] {
            window.sendEvent(event)
            XCTAssertEqual(tv.string, Self.text)
        }
        _ = window.performKeyEquivalent(with: try key("\u{F701}", code: 125, [.option, .shift])) // Duplicate Line
        try await settle()
        XCTAssertEqual(model.activeText, Self.text)
        XCTAssertEqual(tv.string, Self.text)

        model.narrowPreviewShown = false // Back to editor
        try await waitUntil("the text is back") { !tv.isHiddenOrHasHiddenAncestor }
        try await settle()
        XCTAssertTrue(editorHasKeyboard, "\(String(describing: window.firstResponder))")
        window.sendEvent(try key("z", code: 6))
        try await waitUntil("typing works again") { model.activeText != Self.text }
    }

    /// The commands that reach the text through the model, not the keyboard
    /// focus: the first press shows the text and changes nothing.
    func testCaretCommandsShowTheHiddenTextInsteadOfChangingIt() async throws {
        let model = try await open()
        let commands: [(String, @MainActor (ShellModel) -> Void)] = [
            ("Bold", { $0.wrapSelectionBold() }), ("Emphasize", { $0.wrapSelectionEmphasis() }), ("Underline", { $0.wrapSelectionUnderline() }),
            ("Wrap in Environment", { $0.wrapSelection(inEnvironment: "center") }),
        ]
        for (name, run) in commands {
            tv.setSelectedRange(Self.warned)
            try await showPreview(model)
            run(model)
            try await settle()
            XCTAssertEqual(model.activeText, Self.text, name)
            XCTAssertFalse(tv.isHiddenOrHasHiddenAncestor, "\(name) shows the text")
            XCTAssertEqual(tv.selectedRange(), Self.warned, "\(name): what it would act on is still selected")
        }
        model.wrapSelectionBold() // shown now: it works
        try await waitUntil("Bold applies") { model.activeText.contains("\\textbf{\\include") }
    }

    /// An edit confirmed in a sheet (a quick fix) shows the text it changes.
    func testAnEditFromASheetShowsTheTextItChanges() async throws {
        let model = try await open()
        try await showPreview(model)
        model.pendingEdit = .init(path: "main.tex", nsRange: Self.warned, text: "\\input{x}", token: model.nextEditToken(), revision: model.editorRevision)
        XCTAssertFalse(tv.isHiddenOrHasHiddenAncestor, "shown before the edit is made")
        try await waitUntil("the edit is made") { model.activeText.contains("\\input{x}") }
    }

    // MARK: (b) a jump shows the text

    func testEveryJumpShowsTheTextAtItsTarget() async throws {
        let model = try await open()
        let ns = Self.text as NSString
        let two = ns.range(of: "\\section{Two}")
        let item = try XCTUnwrap(DocumentOutline.scan(Self.text).first { $0.title == "Two" })
        let line = ns.substring(to: two.location).components(separatedBy: "\n").count
        let jumps: [(String, Int, @MainActor (ShellModel) -> Void)] = [
            ("a Problems row", Self.warned.location, { m in m.goToOccurrence(0, of: m.engineV3Problems.groups[0], panel: m.problemsPanel) }),
            ("Previous Diagnostic", Self.warned.location, { $0.goToDiagnostic(forward: false) }),
            ("an outline row", two.location, { $0.reveal(outlineItem: item) }),
            ("Go to Symbol", two.location, { $0.goToSymbol(SymbolPickerEntry(path: "main.tex", item: item, score: 0)) }),
            ("Go to Line", two.location, { _ = $0.applyGoToLine("\(line)") }),
            ("the palette's :N", two.location, { _ = CommandPaletteModel.performLineJump(":\(line)", model: $0) }),
            ("a find result", two.location, { $0.openSearchHit(.init(path: "main.tex", location: two.location, length: two.length, line: line, column: 1, preview: "", previewMatchLocation: 0, previewMatchLength: 0, groups: [])) }),
            ("a click on the page", two.location, { $0.navigateEngineV3(path: "main.tex", line: line, col: 0) }),
        ]
        for (name, target, jump) in jumps {
            tv.setSelectedRange(NSRange(location: 0, length: 0))
            tv.scroll(.zero)
            try await showPreview(model)
            jump(model)
            try await waitUntil("\(name) selects its target") { tv.selectedRange().location == target }
            try await settle()
            XCTAssertFalse(tv.isHiddenOrHasHiddenAncestor, "\(name) shows the text")
            XCTAssertTrue(editorHasKeyboard, name)
            let caret = tv.layoutManager!.boundingRect(forGlyphRange: NSRange(location: target, length: 1), in: tv.textContainer!)
            XCTAssertTrue(tv.visibleRect.intersects(caret.offsetBy(dx: 0, dy: tv.textContainerInset.height)), "\(name): the target is on screen")
        }
    }

    /// A file chosen in the tree, a tab or the palette shows its text, the one already active too.
    func testChoosingAFileShowsItsText() async throws {
        let model = try await open()
        for path in ["chapters/01-introduction.tex", "chapters/01-introduction.tex", "main.tex"] {
            try await showPreview(model)
            model.switchOrNote(path)
            try await settle()
            XCTAssertEqual(model.activePath, path)
            XCTAssertFalse(tv.isHiddenOrHasHiddenAncestor, path)
        }
    }

    /// Find and the sheets that edit at the caret bring the text back first.
    func testFindAndTheEditingSheetsShowTheText() async throws {
        let model = try await open()
        let commands: [(String, @MainActor (ShellModel) -> Void)] = [
            ("Find Next", { EditorFindAction.send(.nextMatch, showing: $0) }),
            ("Jump to Selection", { EditorFindAction.centerSelection(showing: $0) }),
            ("Wrap in Environment…", { $0.presentWrapInEnvironment(); $0.editorNavigation.wrapShown = false }),
            ("Wrap in Command…", { $0.presentWrapInCommand(); $0.editorNavigation.wrapCommandShown = false }),
            ("Change Environment…", { $0.presentChangeEnvironment(); $0.editorNavigation.changeShown = false }),
            ("Rename Symbol…", { $0.presentRenameSymbol(); $0.editorNavigation.renameShown = false }),
            ("Edit Table…", { $0.presentTableEditor(); $0.tableEditor.shown = false }),
        ]
        for (name, run) in commands {
            try await showPreview(model)
            run(model)
            XCTAssertFalse(tv.isHiddenOrHasHiddenAncestor, name)
            XCTAssertTrue(editorHasKeyboard, name)
            XCTAssertEqual(model.activeText, Self.text, name)
        }
    }

    /// The app moving the caret by itself leaves the page showing.
    func testAPassiveCaretMoveKeepsThePageShowing() async throws {
        let model = try await open()
        try await showPreview(model)
        _ = model.project.switchDocument(to: "chapters/01-introduction.tex", passive: true) // a save or reload passing through another file
        try await settle()
        _ = model.project.switchDocument(to: "main.tex", passive: true)
        try await settle()
        model.caretUTF16 = 5
        try await settle()
        XCTAssertTrue(tv.isHiddenOrHasHiddenAncestor)
        XCTAssertTrue(model.narrowPreviewShown)
        XCTAssertFalse(editorHasKeyboard)
    }

    // MARK: the other layouts

    /// Side by side, the divider dragged over the editor hides it as well.
    func testAnEditorHiddenByItsDividerFollowsTheSameRules() async throws {
        let model = try await open(width: 1400)
        XCTAssertFalse(model.narrowLayout)
        window.makeFirstResponder(tv)
        let split = try XCTUnwrap(editorPreviewSplit())
        split.editorItem.isCollapsed = true // what AppKit does past the column's minimum
        try await settle()
        if !tv.isHiddenOrHasHiddenAncestor { return } // the layout put it back by itself
        XCTAssertFalse(editorHasKeyboard, "\(String(describing: window.firstResponder))")
        window.sendEvent(try key("z", code: 6))
        try await settle()
        XCTAssertEqual(model.activeText, Self.text)
        model.goToDiagnostic(forward: true)
        try await settle()
        XCTAssertFalse(tv.isHiddenOrHasHiddenAncestor, "the jump opens the column")
        XCTAssertEqual(tv.selectedRange(), NSRange(location: Self.warned.location, length: 0))
        XCTAssertTrue(editorHasKeyboard)
    }

    private func editorPreviewSplit() -> EditorPreviewSplitViewController? {
        var view: NSView? = tv
        while let v = view {
            if let vc = (v as? NSSplitView)?.delegate as? EditorPreviewSplitViewController { return vc }
            view = v.superview
        }
        return nil
    }

    /// The page keeps its own keys while the text is hidden.
    func testThePageHasTheKeyboardWhileTheTextIsHidden() async throws {
        let model = try await open()
        model.engineV3Enabled = true
        defer { model.engineV3Enabled = false }
        try await settle()
        try await showPreview(model)
        let pages = try XCTUnwrap(model.engineV3.view)
        XCTAssertTrue(window.firstResponder === pages, "Page Up/Down and the arrows scroll the page: \(String(describing: window.firstResponder))")
    }
}
