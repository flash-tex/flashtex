import AppKit
import SwiftUI
import XCTest
import HostedWindows
@testable import FlashTeXMac

/// Undo after an edit across the project's files, in the pane the app shows
/// (`EditorPane`): an undo step only ever restores text of the file it is on.
/// After Replace All, ⌘Z in another chapter used to fill it with the first
/// chapter's text, and autosave wrote it.
@MainActor
final class ProjectReplaceUndoTests: XCTestCase {
    private var root: URL!
    private var windows: [NSWindow] = []

    override func setUp() async throws {
        _ = NSApplication.shared
        root = FileManager.default.temporaryDirectory.appendingPathComponent("project-undo-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root.appendingPathComponent("chapters"), withIntermediateDirectories: true)
        try write("main.tex", "\\documentclass{book}\n\\begin{document}\n\\include{chapters/one}\n\\include{chapters/seven}\n\\end{document}\n")
        try write(one, oneText)
        try write(seven, sevenText)
    }

    override func tearDown() async throws {
        for w in windows { w.contentView = nil; w.orderOut(nil) }
        windows = []
        try? FileManager.default.removeItem(at: root)
    }

    private let one = "chapters/one.tex", seven = "chapters/seven.tex"
    private let oneText = "\\chapter{Introduction}\nFiller words for one.\nMore filler here.\n"
    private let sevenText = "\\chapter{Conclusion}\nFiller words for seven, at the end.\n"

    private func write(_ path: String, _ text: String) throws {
        try text.write(to: root.appendingPathComponent(path), atomically: true, encoding: .utf8)
    }

    private func exists(_ path: String) -> Bool { FileManager.default.fileExists(atPath: root.appendingPathComponent(path).path) }

    private func open() async throws -> (ShellModel, NSTextView) {
        let model = ShellModel(launchHooks: false)
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        return (model, try await editor(of: model))
    }

    private func editor(of model: ShellModel) async throws -> NSTextView {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 700, height: 500), styleMask: [.titled],
                                                backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: EditorPane().environment(model))
        window.orderFrontRegardless()
        windows.append(window)
        var found: NSTextView?
        try await waitUntil("the editor") { found = TypingBenchDriver.findTextView(in: [window.contentView!]); return found != nil }
        return try XCTUnwrap(found)
    }

    private func waitUntil(_ what: String, _ cond: @escaping @MainActor () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(10)
        while Date() < deadline {
            if cond() { return }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTFail("timed out waiting for \(what)")
    }

    private func turn() async throws { try await Task.sleep(nanoseconds: 50_000_000) }

    private func show(_ path: String, _ model: ShellModel, _ tv: NSTextView) async throws {
        let ok = await model.openAndSwitch(path, role: .opened) { XCTFail($0) }
        XCTAssertTrue(ok)
        try await waitUntil("\(path) shown") { model.activePath == path && tv.string == model.activeText }
        try await turn()
    }

    private func replaceAll(_ query: String, with replacement: String, _ model: ShellModel) async throws {
        let state = model.projectSearch
        state.query = query
        state.replaceShown = true
        state.replacement = replacement
        _ = await state.searchNow()
        await model.replaceInProject()
        try await waitUntil("the active file's edit") { model.pendingEdit == nil }
        try await turn()
    }

    private func save(_ model: ShellModel) async throws {
        for path in model.documents.map(\.path) where path != "main.tex" && model.project.isDirty(path) { _ = model.project.saveDocumentNow(path) }
        try await waitUntil("saved") { !model.documents.contains { $0.path != "main.tex" && model.project.isDirty($0.path) } }
    }

    private func text(_ path: String, _ model: ShellModel) -> String? { model.documents.first { $0.path == path }?.text }

    func testUndoAfterAProjectReplaceRestoresEachFilesOwnText() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await show(seven, model, tv)
        try await show(one, model, tv)
        XCTAssertFalse(tv.undoManager?.canUndo ?? true, "nothing was edited yet")
        try await replaceAll("filler", with: "padding", model)
        let oneNew = oneText.replacingOccurrences(of: "Filler", with: "padding").replacingOccurrences(of: "filler", with: "padding")
        let sevenNew = sevenText.replacingOccurrences(of: "Filler", with: "padding")
        XCTAssertEqual(text(one, model), oneNew)
        XCTAssertEqual(text(seven, model), sevenNew)

        try await show(seven, model, tv)
        XCTAssertEqual(tv.string, sevenNew)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(tv.string, sevenText, "chapter seven's own text before the replace")
        XCTAssertEqual(text(seven, model), sevenText)
        XCTAssertEqual(text(one, model), oneNew, "chapter one is not touched")
        XCTAssertFalse(tv.undoManager?.canUndo ?? true, "one step")
        tv.undoManager?.redo()
        try await turn()
        XCTAssertEqual(text(seven, model), sevenNew, "redo replaces again")

        try await show(one, model, tv)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(one, model), oneText, "chapter one undoes its own replace")
        XCTAssertEqual(text(seven, model), sevenNew)
    }

    /// The status line says a version was restored until ⌘Z takes it back.
    func testUndoingARestoreClearsItsNote() async throws {
        let kept = VersionHistoryRecorder.shared
        kept.directoryOverride = root.appendingPathComponent(".kept")
        defer { kept.directoryOverride = nil }
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await type("A new end.", tv)
        let state = model.versionHistory
        model.showVersionHistory()
        await state.loaded()
        state.selected = state.versions.last?.id
        await state.loaded()
        await state.restore()
        try await turn()
        XCTAssertEqual(tv.string, oneText)
        XCTAssertEqual(model.navigationNote?.hasPrefix("Restored \(one)"), true, model.navigationNote ?? "nil")
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(tv.string, oneText + "A new end.")
        XCTAssertNil(model.navigationNote)
        await kept.after {}
    }

    /// The smallest report: switching back and forth between open chapters,
    /// as a click in the Project tree does, records nothing to undo.
    func testSwitchingTabsLeavesNothingToUndo() async throws {
        let (model, tv) = try await open()
        for path in [one, seven, one, seven, one, seven] {
            if model.project.isOpen(path) { model.switchOrNote(path) }
            try await show(path, model, tv)
            XCTAssertFalse(tv.undoManager?.canUndo ?? true, "\(path): nothing was edited")
        }
        XCTAssertEqual(text(one, model), oneText)
        XCTAssertEqual(text(seven, model), sevenText)
    }

    /// Control: New File with "Insert \\input" edits main.tex just before
    /// the new file is shown; the step stays on main.tex.
    func testNewFilesInputLineIsUndoneInTheFileItWasPutIn() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await show("main.tex", model, tv)
        let before = try XCTUnwrap(text("main.tex", model))
        let caret = (before as NSString).range(of: "\\end{document}").location
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        try await turn()
        let outcome = await model.project.newFile("chapters/new.tex", insertReference: true)
        XCTAssertEqual(outcome, .created(path: "chapters/new.tex"))
        try await waitUntil("the new file shown") { model.activePath == "chapters/new.tex" && tv.string == model.activeText }
        try await turn()
        let after = try XCTUnwrap(text("main.tex", model))
        XCTAssertTrue(after.contains("chapters/new"), after)
        XCTAssertFalse(tv.undoManager?.canUndo ?? true, "the new file has nothing to undo")
        try await show("main.tex", model, tv)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text("main.tex", model), before)
        XCTAssertEqual(text("chapters/new.tex", model), "")
    }

    /// Every Undo press takes something back: no action leaves a step that
    /// does nothing (an undo group with nothing in it takes a press of its own).
    func testEveryUndoPressChangesTheText() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await show(seven, model, tv)
        let end = { NSRange(location: (tv.string as NSString).length, length: 0) }
        let actions: [(String, () async throws -> Void)] = [
            ("typing", { try await self.type("word", tv) }),
            ("an auto-closed pair", { try await self.type("(", tv) }),
            ("typing over the closer", { for c in "(a)" { tv.insertText(String(c), replacementRange: tv.selectedRange()); try await self.turn() } }),
            ("Backspace between a pair", { try await self.type("(", tv); tv.doCommand(by: #selector(NSResponder.deleteBackward(_:))) }),
            ("Return", { tv.doCommand(by: #selector(NSResponder.insertNewline(_:))) }),
            ("Tab", { tv.doCommand(by: #selector(NSResponder.insertTab(_:))) }),
            ("Shift-Tab with nothing to outdent", { tv.doCommand(by: #selector(NSResponder.insertBacktab(_:))) }),
            ("Backspace at the very start", { tv.setSelectedRange(NSRange(location: 0, length: 0)); tv.doCommand(by: #selector(NSResponder.deleteBackward(_:))) }),
            ("Delete at the very end", { tv.doCommand(by: #selector(NSResponder.deleteForward(_:))) }),
            ("leaving and coming back", { try await self.show(self.one, model, tv); try await self.show(self.seven, model, tv) }),
            ("typing, then leaving and coming back", { try await self.type("x", tv); try await self.show(self.one, model, tv); try await self.show(self.seven, model, tv) }),
        ]
        for (name, action) in actions {
            tv.undoManager?.removeAllActions()
            tv.setSelectedRange(end())
            let before = tv.string
            try await action()
            try await turn()
            var presses = 0
            while tv.undoManager?.canUndo == true, presses < 12 {
                let was = tv.string
                tv.undoManager?.undo()
                try await turn()
                presses += 1
                XCTAssertNotEqual(tv.string, was, "\(name): Undo press \(presses) did nothing")
            }
            XCTAssertEqual(tv.string, before, "\(name): all undone")
        }
    }

    // MARK: files with the same text

    private func type(_ text: String, _ tv: NSTextView) async throws {
        tv.setSelectedRange(NSRange(location: (tv.string as NSString).length, length: 0))
        tv.insertText(text, replacementRange: tv.selectedRange())
        try await turn()
    }

    /// Two files with the same text are still two files: what was undone in
    /// one was redone in the other, and autosave wrote it.
    private func assertNoHistoryCrosses(sharing text: String) async throws {
        try write("chapters/a.tex", text)
        try write("chapters/b.tex", text)
        let (model, tv) = try await open()
        try await show("chapters/a.tex", model, tv)
        try await type("A sentence.", tv)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(self.text("chapters/a.tex", model), text)
        try await show("chapters/b.tex", model, tv)
        XCTAssertFalse(tv.undoManager?.canRedo ?? true, "b.tex was never edited")
        XCTAssertFalse(tv.undoManager?.canUndo ?? true, "b.tex was never edited")
        tv.undoManager?.redo()
        try await turn()
        XCTAssertEqual(self.text("chapters/b.tex", model), text)
        try await show("chapters/a.tex", model, tv)
        tv.undoManager?.redo()
        try await turn()
        XCTAssertEqual(self.text("chapters/a.tex", model), text + "A sentence.", "a.tex still redoes its own edit")
        XCTAssertEqual(self.text("chapters/b.tex", model), text)
    }

    func testTwoEmptyFilesKeepTheirOwnHistory() async throws { try await assertNoHistoryCrosses(sharing: "") }

    func testTwoIdenticalFilesKeepTheirOwnHistory() async throws { try await assertNoHistoryCrosses(sharing: "\\section{Template}\nText.\n") }

    // MARK: the same file under a new name

    func testSaveAsKeepsTheHistoryOfEveryOpenFile() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await type("ONE", tv)
        try await show("main.tex", model, tv)
        let before = try XCTUnwrap(text("main.tex", model))
        try await type("% mine\n", tv)
        XCTAssertTrue(model.saveTexAs(to: root.appendingPathComponent("copy.tex")), model.captureNote ?? "")
        try await turn()
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(model.activeText, before, "main's typing is undone after Save As")
        try await show(one, model, tv)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(one, model), oneText, "and so is the chapter's")
    }

    func testARenamedFileKeepsItsHistoryAndANewFileAtItsOldNameHasNone() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await type("ONE", tv)
        try await show(seven, model, tv)
        try await type("SEVEN", tv)
        try await save(model)
        // One hidden, one shown.
        for (old, new) in [(one, "chapters/uno.tex"), (seven, "chapters/siete.tex")] {
            try FileManager.default.moveItem(at: root.appendingPathComponent(old), to: root.appendingPathComponent(new))
            model.project.followRename(old, to: new)
        }
        try await turn()
        try write(one, "A different file.\n")
        try await show(one, model, tv)
        XCTAssertFalse(tv.undoManager?.canUndo ?? true, "a new file at the old name")
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(one, model), "A different file.\n")
        try await show("chapters/uno.tex", model, tv)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text("chapters/uno.tex", model), oneText, "renamed while hidden")
        try await show("chapters/siete.tex", model, tv)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text("chapters/siete.tex", model), sevenText, "renamed while shown")
    }

    // MARK: other ways a hidden file's text changes

    func testAFileChangedOnDiskWhileHiddenUndoesToItsOwnText() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await show(one, model, tv)
        try write(seven, "Theirs.\n")
        _ = model.project.memberChangedOnDisk(seven) // or its watcher got there first
        try await waitUntil("the reload") { self.text(self.seven, model) == "Theirs.\n" }
        try await show(seven, model, tv)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(seven, model), sevenText)
        XCTAssertEqual(text(one, model), oneText)
    }

    func testAFileThatWasNotOpenOrWasClosedHasNothingOfAnotherFilesToUndo() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await replaceAll("filler", with: "padding", model) // seven is rewritten on disk
        let sevenNew = sevenText.replacingOccurrences(of: "Filler", with: "padding")
        try await show(seven, model, tv)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(seven, model), sevenNew, "never open before: no history")

        try await save(model)
        let closed = await model.project.detachDocument(seven)
        XCTAssertEqual(closed, .detached(path: seven))
        try await waitUntil("the entry shown") { tv.string == model.activeText }
        try await show(one, model, tv)
        try await replaceAll("padding", with: "stuffing", model)
        try await show(seven, model, tv)
        tv.undoManager?.undo()
        try await turn()
        let own = [sevenNew, sevenNew.replacingOccurrences(of: "padding", with: "stuffing")]
        XCTAssertTrue(own.contains(text(seven, model) ?? ""), "only text seven.tex has held: \(text(seven, model) ?? "nil")")
    }

    /// Two windows on one project: a replace in one reaches the other as a
    /// change on disk, and each undoes to the file's own text.
    func testTwoWindowsOnOneProjectUndoTheirOwnFiles() async throws {
        let (first, tv1) = try await open()
        let (second, tv2) = try await open()
        for (m, tv) in [(first, tv1), (second, tv2)] {
            try await show(seven, m, tv)
            try await show(one, m, tv)
        }
        try await replaceAll("filler", with: "padding", first)
        let sevenNew = sevenText.replacingOccurrences(of: "Filler", with: "padding")
        try await save(first)
        _ = second.project.memberChangedOnDisk(seven)
        try await waitUntil("the second window's reload") { self.text(self.seven, second) == sevenNew }
        for (m, tv) in [(first, tv1), (second, tv2)] {
            try await show(seven, m, tv)
            XCTAssertEqual(tv.string, sevenNew)
        }
        tv2.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(seven, second), sevenText)
        XCTAssertEqual(text(seven, first), sevenNew, "the other window's buffer is not touched")
        tv1.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(seven, first), sevenText)
    }

    // MARK: between a switch and the view's update

    /// A capture inserted at a pin in another file switches to that file and
    /// posts the edit in one go: it goes into that file's text, not the text
    /// still on screen.
    func testAnEditPostedWithASwitchGoesIntoTheFileItIsFor() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await show(one, model, tv)
        model.activePath = seven
        model.pendingEdit = .init(path: seven, nsRange: NSRange(location: 0, length: 0), text: "% pinned\n",
                                  token: model.nextEditToken(), revision: model.editorRevision)
        try await waitUntil("the edit applied") { model.pendingEdit == nil }
        try await turn()
        XCTAssertEqual(text(seven, model), "% pinned\n" + sevenText)
        XCTAssertEqual(text(one, model), oneText)
        XCTAssertEqual(tv.string, "% pinned\n" + sevenText)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(seven, model), sevenText)
    }

    /// A key that arrives after the switch but before the editor shows the
    /// new file was typed in the file on screen.
    func testAKeyBeforeTheEditorCatchesUpGoesIntoTheFileOnScreen() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await show(one, model, tv)
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        model.activePath = seven
        tv.insertText("K", replacementRange: NSRange(location: 0, length: 0))
        try await waitUntil("seven shown") { tv.string == self.sevenText }
        try await turn()
        XCTAssertEqual(text(seven, model), sevenText)
        XCTAssertEqual(text(one, model), "K" + oneText)
    }

    /// The reported loss: Replace All in chapter one, a switch to chapter
    /// seven, and an Undo that arrives while the editor still shows chapter
    /// one. It undoes chapter one; it never writes chapter one into seven.
    func testAnUndoBeforeTheEditorCatchesUpUndoesTheFileOnScreen() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await show(one, model, tv)
        try await replaceAll("filler", with: "padding", model)
        let sevenNew = sevenText.replacingOccurrences(of: "Filler", with: "padding")
        model.activePath = seven
        tv.undoManager?.undo()
        try await turn()
        try await waitUntil("seven shown") { tv.string == model.activeText }
        XCTAssertEqual(text(seven, model), sevenNew)
        XCTAssertEqual(text(one, model), oneText)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(seven, model), sevenText)
    }

    /// The editor view updated with the document it was made for after the
    /// active tab changed (the ID and the text reaching it in separate
    /// updates): it goes on showing that document, and neither file gets a
    /// step that restores the other's text.
    func testAnUpdateThatArrivesBeforeTheNewDocumentShowsNoOtherFilesText() async throws {
        let (model, tv) = try await open()
        for path in [seven, one] { try await show(path, model, tv) }
        windows.forEach { $0.contentView = nil }
        /// The pane's editor as made for `id`, whatever the active tab is now.
        func editor(_ id: String, _ size: Int) -> some View {
            SourceEditorView(text: model.editorTextBinding(of: id), documentID: id, documentIdentity: id)
                .padding(CGFloat(size)) // a new value, so SwiftUI updates the view
        }
        let oneID = model.editorDocumentIdentity
        let host = NSHostingView(rootView: editor(oneID, 1))
        windows[0].contentView = host
        var found: NSTextView?
        try await waitUntil("the editor") { found = TypingBenchDriver.findTextView(in: [host]); return found != nil }
        let view = try XCTUnwrap(found)
        for (i, path) in [seven, one, seven].enumerated() {
            let before = model.editorDocumentIdentity, shown = model.activeText
            model.switchOrNote(path)
            host.rootView = editor(before, 10 + i) // the old ID, after the switch
            host.layoutSubtreeIfNeeded()
            try await turn()
            XCTAssertEqual(view.string, shown, "still the document it was made for")
            host.rootView = editor(model.editorDocumentIdentity, 20 + i)
            host.layoutSubtreeIfNeeded()
            try await waitUntil("\(path) shown") { view.string == model.activeText }
            XCTAssertFalse(view.undoManager?.canUndo ?? true, "\(path): nothing was edited")
            view.undoManager?.undo()
            try await turn()
            XCTAssertEqual(text(one, model), oneText)
            XCTAssertEqual(text(seven, model), sevenText)
        }
    }

    // MARK: posted edits and the file they are for

    private func openWithReference() async throws -> (ShellModel, NSTextView, String) {
        try write("chapters/old.tex", "Old.\n")
        let referring = "\\chapter{Introduction}\n\\input{chapters/old}\nMore filler here.\n"
        try write(one, referring)
        let (model, tv) = try await open()
        for path in [one, "chapters/old.tex", seven] { try await show(path, model, tv) }
        return (model, tv, referring)
    }

    /// Renaming a file rewrites its `\input` in chapter one, which is hidden.
    /// A click on another tab right after used to put the rewrite into that
    /// tab's text, and that whole text into chapter one.
    func testASwitchDuringARenamesReferenceRewriteMixesNoFiles() async throws {
        let (model, tv, referring) = try await openWithReference()
        let outcome = await model.project.renameDocument("chapters/old.tex", to: "chapters/new.tex")
        XCTAssertEqual(outcome, .renamed(from: "chapters/old.tex", to: "chapters/new.tex", references: 1))
        try await Task.sleep(nanoseconds: 10_000_000)
        model.switchOrNote(seven)
        try await Task.sleep(nanoseconds: 200_000_000)
        try await waitUntil("the edit settled") { model.pendingEdit == nil && tv.string == model.activeText }
        XCTAssertEqual(text(one, model), referring.replacingOccurrences(of: "chapters/old", with: "chapters/new"))
        XCTAssertEqual(text(seven, model), sevenText)
    }

    /// The same with a jump that sets the active file directly (a click in
    /// the preview, a diagnostic): the edit goes into its own file or none.
    func testAnEditWhoseFileIsNoLongerShownIsRefused() async throws {
        let (model, tv) = try await open()
        for path in [seven, one] { try await show(path, model, tv) }
        model.pendingEdit = .init(path: one, nsRange: NSRange(location: 0, length: 0), text: "% for one\n",
                                  token: model.nextEditToken(), revision: model.editorRevision)
        model.activePath = seven
        // An update made before the jump can still arrive: an edit about to be refused is not applied as well.
        let co = try XCTUnwrap(tv.delegate as? SourceEditorView.Coordinator)
        XCTAssertFalse(co.shows(try XCTUnwrap(model.pendingEdit)))
        try await waitUntil("the edit settled") { model.pendingEdit == nil }
        try await waitUntil("seven shown") { tv.string == model.activeText }
        try await turn()
        XCTAssertEqual(text(seven, model), sevenText)
        XCTAssertEqual(text(one, model), oneText)
        try await show(one, model, tv)
        XCTAssertEqual(tv.string, oneText)
    }

    private func applyDirectly(_ model: ShellModel, _ tv: NSTextView) throws {
        let co = try XCTUnwrap(tv.delegate as? SourceEditorView.Coordinator)
        model.pendingEdit = .init(path: model.activePath, nsRange: NSRange(location: 0, length: 0), text: "% posted\n",
                                  token: model.nextEditToken(), revision: model.editorRevision)
        let edit = try XCTUnwrap(model.pendingEdit)
        co.appliedEditToken = edit.token
        co.applyPendingEdit(edit, to: tv) // the model hears of it on the next turn
    }

    /// A key typed after a posted edit was applied and before the model heard of the edit.
    func testAKeyBeforeAPostedEditIsDeliveredIsKept() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try applyDirectly(model, tv)
        tv.insertText("K", replacementRange: NSRange(location: 0, length: 0))
        try await waitUntil("delivered") { model.pendingEdit == nil }
        try await turn()
        XCTAssertEqual(text(one, model), "K% posted\n" + oneText)
        XCTAssertEqual(tv.string, "K% posted\n" + oneText)
    }

    /// The file was reloaded, or another project opened, in that same gap: the newer text stands.
    func testAPostedEditDeliveredLateDoesNotReplaceNewerText() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try applyDirectly(model, tv)
        model.updateActiveText("Theirs.\n")
        try await waitUntil("delivered") { model.pendingEdit == nil }
        try await waitUntil("the reload shown") { tv.string == model.activeText }
        try await turn()
        XCTAssertEqual(text(one, model), "Theirs.\n")

        try await show("main.tex", model, tv)
        try applyDirectly(model, tv)
        model.replaceProject(entryText: "Another project.\n", named: "main.tex")
        try await waitUntil("the new project shown") { tv.string == model.activeText }
        try await turn()
        XCTAssertEqual(model.activeText, "Another project.\n")
        XCTAssertFalse(tv.undoManager?.canUndo ?? true)
    }

    /// A wrap command right after a switch leaves the caret where the command
    /// puts it, not the wrapper selected for the next key to replace.
    func testAWrapRightAfterASwitchLeavesItsCaret() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        tv.setSelectedRange((sevenText as NSString).range(of: "Filler"))
        try await turn()
        try await show(one, model, tv)
        model.switchOrNote(seven)
        model.wrapSelection(inCommand: "emph")
        let want = try XCTUnwrap(model.selection?.nsRange)
        let wrapped = sevenText.replacingOccurrences(of: "Filler", with: "\\emph{Filler}")
        try await waitUntil("wrapped") { self.text(self.seven, model) == wrapped }
        try await turn()
        XCTAssertEqual(tv.string, wrapped)
        XCTAssertEqual(tv.selectedRange(), want)
        XCTAssertEqual(tv.selectedRange().length, 0)
    }

    func testAClosedFilesHistoryIsFreed() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await type("SEVEN", tv)
        weak var history = tv.undoManager
        XCTAssertNotNil(history)
        try await save(model)
        let closed = await model.project.detachDocument(seven)
        XCTAssertEqual(closed, .detached(path: seven))
        try await show(one, model, tv)
        try await waitUntil("freed") { history == nil }
    }

    // MARK: moving a file that many open chapters include

    /// `count` open chapters that each include `s1.tex`, and `aother.tex`, which includes none and is shown last.
    private func openChaptersIncludingOneFile(_ count: Int) async throws -> (ShellModel, NSTextView, [String]) {
        try write("s1.tex", "Shared.\n")
        try write("aother.tex", "\\chapter{Other}\nOTHER text, never edited.\n")
        let chapters = (1 ... count).map { "c\($0).tex" }
        for c in chapters { try write(c, "\\chapter{\(c)}\n\\input{s1}\nOnly in \(c).\n") }
        try write("main.tex", "\\documentclass{book}\n\\begin{document}\n" + (chapters + ["aother.tex"]).map { "\\include{\($0.dropLast(4))}\n" }.joined() + "\\end{document}\n")
        let (model, tv) = try await open()
        for path in chapters + ["aother.tex"] {
            let ok = await model.openAndSwitch(path, role: .opened) { XCTFail($0) }
            XCTAssertTrue(ok)
        }
        try await waitUntil("aother.tex shown") { tv.string == model.activeText }
        try await turn()
        return (model, tv, chapters)
    }

    private func moved(_ chapter: String) -> String { "\\chapter{\(chapter)}\n\\input{moved/s1}\nOnly in \(chapter).\n" }

    /// The user goes on clicking between files while 24 chapters get the new
    /// name. The edits used to be posted to the editor one tab at a time, and
    /// a click between two of them put another file's whole text into a
    /// chapter. The tab on screen stays where the user puts it.
    func testAMoveUpdates24ChaptersWhileTheUserSwitchesTabs() async throws {
        let (model, tv, chapters) = try await openChaptersIncludingOneFile(24)
        var tabs: [String] = []
        let clicks = Task { @MainActor in
            for c in chapters {
                for path in [c, "aother.tex"] {
                    if model.activePath != (tabs.last ?? "aother.tex") { XCTFail("the app went to \(model.activePath)") }
                    guard case .switched = model.project.switchDocument(to: path) else { continue }
                    tabs.append(path)
                    await Task.yield()
                }
            }
        }
        _ = await model.project.moveDocument("s1.tex", intoFolder: "moved")
        await clicks.value
        XCTAssertGreaterThanOrEqual(tabs.count, 46)
        try await turn()
        for c in chapters { XCTAssertEqual(text(c, model), moved(c), c) }
        XCTAssertEqual(text("aother.tex", model), "\\chapter{Other}\nOTHER text, never edited.\n")
        try await save(model)
        for c in chapters {
            XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(c), encoding: .utf8), moved(c), "\(c) on disk")
        }
        try await waitUntil("the editor shows its file") { tv.string == model.activeText }
        XCTAssertEqual(model.activePath, tabs.last)
    }

    /// ⌘Z after a move put back only the line in the document it was pressed
    /// in, which then named a file that was not there; in the moved file
    /// there was nothing to undo.
    func testUndoTakesAMoveBackWholeFromAnyFileOrTheTree() async throws {
        let (model, tv) = try await open()
        let tree = UndoManager()
        model.scaffold.undoManager = tree
        let main = try XCTUnwrap(text("main.tex", model)), moved = "parts/one.tex"
        let mainMoved = main.replacingOccurrences(of: "chapters/one", with: "parts/one")
        func assertAt(_ path: String, _ what: String, line: UInt = #line) async throws {
            let other = path == one ? moved : one
            try await waitUntil(what) { self.exists(path) && !self.exists(other) && self.text("main.tex", model) == (path == self.one ? main : mainMoved) }
            try await turn()
            XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(path), encoding: .utf8), oneText, what, line: line)
            XCTAssertEqual(text(path, model), oneText, what, line: line)
            XCTAssertNil(text(other, model), what, line: line)
        }
        func move() async throws {
            model.scaffold.presentMove(one, intoFolder: "parts")
            await model.scaffold.move(one)
            try await assertAt(moved, "moved")
        }
        try await show(one, model, tv)
        try await move()
        XCTAssertTrue(model.project.isDirty("main.tex"), "not saved yet: Undo does not mind")

        // In the moved file, where the move leaves the user.
        XCTAssertEqual(model.activePath, moved)
        XCTAssertEqual(tv.undoManager?.undoActionName, "Move of one.tex")
        tv.undoManager?.undo()
        try await assertAt(one, "undone in the moved file")
        XCTAssertFalse(tree.canUndo, "already undone")
        XCTAssertFalse(tv.undoManager?.canUndo ?? true)
        tv.undoManager?.redo()
        try await assertAt(moved, "redone there")
        tv.undoManager?.undo()
        try await assertAt(one, "and undone again")

        // In the document that names it.
        try await move()
        try await show("main.tex", model, tv)
        tv.undoManager?.undo()
        try await assertAt(one, "undone in main.tex")
        XCTAssertFalse(tree.canUndo)
        tv.undoManager?.redo()
        try await assertAt(moved, "redone in main.tex")

        // The file cannot go back: main.tex keeps the name that has a file.
        try write(one, "Another file.\n")
        tv.undoManager?.undo()
        try await waitUntil("refused") { model.navigationNote?.contains("stays where it is") == true && self.text("main.tex", model) == mainMoved }
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(one), encoding: .utf8), "Another file.\n")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(moved), encoding: .utf8), oneText)
        try FileManager.default.removeItem(at: root.appendingPathComponent(one))
        tv.undoManager?.undo()
        try await assertAt(one, "undone once there is room")

        // In the tree.
        try await move()
        XCTAssertTrue(tree.canUndo)
        tree.undo()
        try await assertAt(one, "undone in the tree")
        try await show(one, model, tv)
        XCTAssertNotEqual(tv.undoManager?.undoActionName, "Move of one.tex", "the moved file has no step left for it")
    }

    /// The report counts the references that were changed when it is shown,
    /// and a jump to another file at that moment (a click in the preview)
    /// costs no chapter its reference.
    func testAMoveReportsOnlyTheReferencesThatWereUpdated() async throws {
        let (model, tv, chapters) = try await openChaptersIncludingOneFile(3)
        try await show("c1.tex", model, tv)
        _ = await model.project.moveDocument("s1.tex", intoFolder: "moved")
        let said = model.project.status
        let updated = chapters.filter { text($0, model) == moved($0) }
        XCTAssertTrue(said.contains("\(updated.count) reference"), "\(updated.count) updated, but the report is: \(said)")
        model.activePath = "main.tex"
        try await turn()
        try await waitUntil("settled") { model.pendingEdit == nil }
        try await Task.sleep(nanoseconds: 300_000_000)
        let missed = chapters.filter { text($0, model) != moved($0) }
        XCTAssertEqual(missed, [], "every reference is updated")
        for c in missed { XCTAssertTrue((model.navigationNote ?? "").contains(c), "the note names \(c)") }
        XCTAssertEqual(text("aother.tex", model), "\\chapter{Other}\nOTHER text, never edited.\n")
    }

    /// A file that three open chapters include is renamed while the user
    /// clicks between tabs. Every chapter gets the new name, on disk too, the
    /// tab stays where the user put it, and one Undo in any chapter takes the
    /// rename back in all of them and nothing typed before it.
    func testARenameWhileSwitchingTabsUpdatesEveryChapterAndStaysOnTheUsersTab() async throws {
        let (model, tv, chapters) = try await openChaptersIncludingOneFile(3)
        for c in chapters {
            try await show(c, model, tv)
            try await type("Typed in \(c).\n", tv)
        }
        try await save(model)
        let before = Dictionary(uniqueKeysWithValues: chapters.map { ($0, "\\chapter{\($0)}\n\\input{s1}\nOnly in \($0).\nTyped in \($0).\n") })
        for c in chapters { XCTAssertEqual(text(c, model), before[c]) }

        let clicks = Task { @MainActor in
            for path in ["c2.tex", "aother.tex", "c1.tex", "aother.tex", "c3.tex", "c2.tex"] {
                model.switchOrNote(path)
                await Task.yield()
            }
        }
        let outcome = await model.project.renameDocument("s1.tex", to: "shared.tex")
        XCTAssertEqual(outcome, .renamed(from: "s1.tex", to: "shared.tex", references: 3))
        await clicks.value
        try await turn()
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertEqual(model.activePath, "c2.tex", "the tab the user clicked last")
        let after = before.mapValues { $0.replacingOccurrences(of: "input{s1}", with: "input{shared}") }
        for c in chapters { XCTAssertEqual(text(c, model), after[c], c) }
        try await save(model)
        for c in chapters {
            XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(c), encoding: .utf8), after[c], "\(c) on disk")
        }
        for c in chapters {
            try await show(c, model, tv)
            tv.undoManager?.undo()
            try await waitUntil("one Undo in \(c)") { chapters.allSatisfy { self.text($0, model) == before[$0] } }
            tv.undoManager?.redo()
            try await waitUntil("and Redo") { chapters.allSatisfy { self.text($0, model) == after[$0] } }
            try await waitUntil("the file too") { self.exists("shared.tex") && !self.exists("s1.tex") }
        }
        XCTAssertEqual(text("aother.tex", model), "\\chapter{Other}\nOTHER text, never edited.\n")
    }

    /// Undo in one chapter after a rename put back that chapter's line and
    /// left the file its new name. It is the whole rename now, once: the next
    /// Undo, in any file, is of what was typed before it.
    func testUndoTakesARenameBackWholeAndOnceFromAnyFileOrTheTree() async throws {
        let (model, tv, chapters) = try await openChaptersIncludingOneFile(3)
        let tree = UndoManager()
        model.scaffold.undoManager = tree
        for c in chapters {
            try await show(c, model, tv)
            try await type("Typed.\n", tv)
        }
        try await save(model)
        try await show("s1.tex", model, tv)
        let part = try XCTUnwrap(text("s1.tex", model))
        func at(_ name: String, _ what: String, line: UInt = #line) async throws {
            let other = name == "s1" ? "shared" : "s1"
            let wanted = chapters.map { "\\chapter{\($0)}\n\\input{\(name)}\nOnly in \($0).\nTyped.\n" }
            try await waitUntil(what) { self.exists(name + ".tex") && !self.exists(other + ".tex") && chapters.map { self.text($0, model) } == wanted }
            try await turn()
            XCTAssertEqual(chapters.map { text($0, model) }, wanted, what, line: line)
            XCTAssertEqual(text(name + ".tex", model), part, what, line: line)
        }
        func rename() async throws {
            let outcome = await model.project.renameDocument("s1.tex", to: "shared.tex")
            XCTAssertEqual(outcome, .renamed(from: "s1.tex", to: "shared.tex", references: 3))
            XCTAssertTrue(model.project.status.hasSuffix(". \u{2318}Z takes the rename back."), model.project.status)
            try await at("shared", "renamed")
        }

        // In the renamed file, then in a chapter that was hidden all along.
        try await rename()
        XCTAssertEqual(tv.undoManager?.undoActionName, "Rename to shared.tex")
        tv.undoManager?.undo()
        try await at("s1", "undone in the renamed file")
        XCTAssertFalse(tree.canUndo)
        try await show("c1.tex", model, tv)
        if #available(macOS 15, *) {
            XCTAssertNotEqual(tv.undoManager?.undoActionName, "Rename to shared.tex", "undone already")
            tv.undoManager?.redo()
            try await at("shared", "redone in a chapter")
            tv.undoManager?.undo()
            try await at("s1", "and undone there")
        }

        // In the tree, with one chapter on screen and another shown since the rename.
        try await rename()
        try await show("c3.tex", model, tv)
        try await show("c2.tex", model, tv)
        XCTAssertEqual(tv.undoManager?.undoActionName, "Rename to shared.tex")
        tree.undo()
        try await at("s1", "undone in the tree")
        tree.redo()
        try await at("shared", "redone in the tree")
        tree.undo()
        try await at("s1", "undone in the tree again")
        if #available(macOS 15, *) {
            for c in ["c2.tex", "c3.tex"] {
                try await show(c, model, tv)
                tv.undoManager?.undo()
                try await turn()
                XCTAssertEqual(text(c, model), "\\chapter{\(c)}\n\\input{s1}\nOnly in \(c).\n", "the typing before the rename")
                XCTAssertTrue(exists("s1.tex") && !exists("shared.tex"), "the file stays")
                tv.undoManager?.redo()
                try await turn()
            }
        }

        // Typed after the rename: that goes first, the rename next.
        try await rename()
        try await type("More.\n", tv)
        tv.undoManager?.undo()
        try await at("shared", "only the typing")
        // The old name is taken: the chapter keeps the name that has a file.
        try write("s1.tex", "Another file.\n")
        tv.undoManager?.undo()
        try await waitUntil("refused") { model.navigationNote?.hasPrefix("shared.tex keeps its name: ") == true && self.text("c3.tex", model)?.contains("input{shared}") == true }
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("s1.tex"), encoding: .utf8), "Another file.\n")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("shared.tex"), encoding: .utf8), part)
        try FileManager.default.removeItem(at: root.appendingPathComponent("s1.tex"))
        tv.undoManager?.undo()
        try await at("s1", "undone once there is room")
    }

    /// A package's own `\ProvidesPackage` goes back with its name, wherever
    /// Undo is pressed, though nothing was saved since the rename.
    func testUndoOfAPackageRenamePutsItsOwnNameBack() async throws {
        let autosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = false
        defer { EditorPreferences.shared.autosave = autosave }
        let own = { (name: String) in "\\ProvidesPackage{\(name)}\n" }
        try write("house.sty", own("house"))
        try write(one, "\\usepackage{house}\n")
        let (model, tv) = try await open()
        try await show(one, model, tv)
        for pressed in ["home.sty", one] {
            try await show("house.sty", model, tv)
            _ = await model.project.renameDocument("house.sty", to: "home")
            XCTAssertEqual(text("home.sty", model), own("home"))
            try await show(pressed, model, tv)
            tv.undoManager?.undo()
            try await waitUntil("undone in \(pressed): \(model.project.status)") { self.exists("house.sty") && !self.exists("home.sty") }
            try await turn()
            XCTAssertEqual(text("house.sty", model), own("house"), pressed)
            XCTAssertEqual(text(one, model), "\\usepackage{house}\n", pressed)
            XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("house.sty"), encoding: .utf8), own("house"), pressed)
        }

        // Refused: the package goes on calling itself what the file is called.
        try await show("house.sty", model, tv)
        _ = await model.project.renameDocument("house.sty", to: "home")
        try write("house.sty", "taken\n")
        tv.undoManager?.undo()
        try await waitUntil("refused") { model.navigationNote?.hasPrefix("home.sty keeps its name: ") == true }
        try await turn()
        XCTAssertEqual(text("home.sty", model), own("home"))
        XCTAssertEqual(text(one, model), "\\usepackage{home}\n")
    }

    /// Unsaved text. A rename is refused and leaves it alone; a replace, and
    /// a rename by another program, change their own words and nothing else.
    func testUnsavedTextIsKeptWhenAProjectEditChangesItsFile() async throws {
        let autosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = false
        defer { EditorPreferences.shared.autosave = autosave }
        let (model, tv, _) = try await openChaptersIncludingOneFile(3)
        for (c, hidden) in [("c1.tex", true), ("c2.tex", false)] {
            try await show(c, model, tv)
            try await type("Unsaved s1.\n", tv)
            if hidden { try await show("aother.tex", model, tv) }
        }
        let unsaved = { (c: String, arg: String) in "\\chapter{\(c)}\n\\input{\(arg)}\nOnly in \(c).\nUnsaved s1.\n" }
        guard case .refused(let why) = await model.project.renameDocument("s1.tex", to: "shared.tex") else { return XCTFail("renamed") }
        XCTAssertTrue(why.contains("unsaved"), why)
        XCTAssertEqual(text("c1.tex", model), unsaved("c1.tex", "s1"))
        XCTAssertEqual(text("c2.tex", model), unsaved("c2.tex", "s1"))

        _ = await model.project.openDocument("s1.tex", role: .opened)
        try await show("c2.tex", model, tv)
        let target = root.appendingPathComponent("shared.tex")
        try FileManager.default.moveItem(at: root.appendingPathComponent("s1.tex"), to: target)
        _ = model.project.memberRenamedOnDisk("s1.tex", to: target) // or its watcher got there first
        try await waitUntil("followed") { model.project.isOpen("shared.tex") }
        XCTAssertEqual(text("c1.tex", model), unsaved("c1.tex", "shared"), "hidden")
        XCTAssertEqual(text("c2.tex", model), unsaved("c2.tex", "shared"), "on screen")
        XCTAssertTrue(model.project.isDirty("c1.tex") && model.project.isDirty("c2.tex"), "still unsaved")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("c1.tex"), encoding: .utf8), "\\chapter{c1.tex}\n\\input{s1}\nOnly in c1.tex.\n")
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text("c2.tex", model), unsaved("c2.tex", "s1"), "Undo takes back the name, not what was typed")
    }

    /// The banner says the file changed on disk and waits for the user. A
    /// replace changes the text in the editor; the banner stays, and the
    /// other program's file is not written over.
    func testAProjectEditUnderADiskConflictKeepsTheBannerAndTheFileOnDisk() async throws {
        for hidden in [false, true] {
            try write(one, oneText)
            try write(seven, sevenText)
            let (model, tv) = try await open()
            try await show(one, model, tv)
            try await show(seven, model, tv)
            try await type("Mine: filler.\n", tv)
            try write(seven, "Theirs, filler.\n")
            guard case .conflict = model.project.saveDocumentNow(seven) else { return XCTFail("save: \(model.project.status)") }
            XCTAssertNotNil(model.activeDiskConflict)
            if hidden { try await show(one, model, tv) }
            try await replaceAll("filler", with: "padding", model)
            try await Task.sleep(nanoseconds: 1_500_000_000) // autosave's quiet moment passes
            XCTAssertEqual(text(seven, model), sevenText.replacingOccurrences(of: "Filler", with: "padding") + "Mine: padding.\n")
            XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(seven), encoding: .utf8), "Theirs, filler.\n", "hidden: \(hidden)")
            if hidden { try await show(seven, model, tv) }
            XCTAssertNotNil(model.activeDiskConflict, "the banner stays")
            tv.undoManager?.undo()
            try await turn()
            XCTAssertEqual(text(seven, model), sevenText + "Mine: filler.\n")
        }
    }

    /// The reader's place in the file on screen: the same words selected, the
    /// same lines in view, though the text above them got longer.
    func testAProjectEditKeepsTheSelectionAndTheScrollPosition() async throws {
        let lines = (0 ..< 400).map { "Line \($0) filler." }.joined(separator: "\n") + "\n"
        try write(one, lines)
        let (model, tv) = try await open()
        try await show(one, model, tv)
        let words = (tv.string as NSString).range(of: "Line 200 filler")
        tv.setSelectedRange(words)
        tv.scrollRangeToVisible(words)
        try await turn()
        let scrolled = tv.enclosingScrollView?.contentView.bounds.origin
        XCTAssertGreaterThan(scrolled?.y ?? 0, 100)
        try await replaceAll("filler", with: "longer padding", model)
        XCTAssertEqual(text(one, model), lines.replacingOccurrences(of: "filler", with: "longer padding"))
        XCTAssertEqual((tv.string as NSString).substring(with: tv.selectedRange()), "Line 200 longer padding")
        XCTAssertEqual(tv.enclosingScrollView?.contentView.bounds.origin.y ?? 0, scrolled?.y ?? 0, accuracy: 1)
        XCTAssertEqual(model.caretUTF16, tv.selectedRange().location)
    }

    // MARK: where the view is after an undo

    private func scrollY(_ tv: NSTextView) -> CGFloat { tv.enclosingScrollView?.contentView.bounds.origin.y ?? -1 }

    private func isOnScreen(_ words: String, _ tv: NSTextView) throws -> Bool {
        let lm = try XCTUnwrap(tv.layoutManager), container = try XCTUnwrap(tv.textContainer)
        let glyphs = lm.glyphRange(forCharacterRange: (tv.string as NSString).range(of: words), actualCharacterRange: nil)
        return tv.visibleRect.intersects(lm.boundingRect(forGlyphRange: glyphs, in: container).offsetBy(dx: tv.textContainerOrigin.x, dy: tv.textContainerOrigin.y))
    }

    /// Undo of a change made while the chapter was hidden put the whole text
    /// back, and the view went to its end: far away when a paragraph is one
    /// line of thousands of characters.
    func testUndoOfAChangeMadeWhileHiddenKeepsTheView() async throws {
        let long = "\\chapter{One}\nA filler line.\n" + String(repeating: "Many words in one paragraph. ", count: 400) + "\nThe end.\n"
        try write(one, long)
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await show(seven, model, tv)
        try await replaceAll("filler", with: "longer padding", model)
        try await show(one, model, tv)
        XCTAssertEqual(scrollY(tv), 0, accuracy: 1)
        for (step, wanted) in [("undo", long), ("redo", long.replacingOccurrences(of: "filler", with: "longer padding"))] {
            if step == "undo" { tv.undoManager?.undo() } else { tv.undoManager?.redo() }
            try await turn()
            XCTAssertEqual(tv.string, wanted, step)
            XCTAssertEqual(text(one, model), wanted, step)
            XCTAssertEqual(tv.selectedRange(), NSRange(location: 0, length: 0), step)
            XCTAssertEqual(scrollY(tv), 0, accuracy: 1, "\(step): the change is on screen, the view stays")
        }
    }

    /// The change is off screen: undo and redo show it, and the caret stays
    /// at its place in the text.
    func testUndoShowsAChangeThatIsOffScreen() async throws { try await assertUndoShowsTheChange(hidden: false) }
    func testUndoShowsAnOffScreenChangeMadeWhileHidden() async throws { try await assertUndoShowsTheChange(hidden: true) }

    private func assertUndoShowsTheChange(hidden: Bool) async throws {
        let lines = (0 ..< 400).map { $0 == 150 ? "Line 150 filler." : "Line \($0)." }.joined(separator: "\n") + "\n"
        try write(one, lines)
        let (model, tv) = try await open()
        try await show(one, model, tv)
        if hidden { try await show(seven, model, tv) }
        try await replaceAll("filler", with: "padding", model)
        if hidden { try await show(one, model, tv) }
        let caret = (tv.string as NSString).range(of: "Line 390").location
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        tv.scroll(.zero)
        try await turn()
        XCTAssertFalse(try isOnScreen("Line 150 ", tv))
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(one, model), lines)
        XCTAssertTrue(try isOnScreen("Line 150 filler", tv))
        XCTAssertEqual(tv.selectedRange(), NSRange(location: caret - 1, length: 0))
        tv.scroll(.zero)
        tv.undoManager?.redo()
        try await turn()
        XCTAssertTrue(try isOnScreen("Line 150 padding", tv))
        XCTAssertEqual(tv.selectedRange(), NSRange(location: caret, length: 0))
    }

    /// Undo of a replace in the chapter on screen selected everything from
    /// the first match to the last, and the next key would have replaced it.
    func testUndoOfAReplaceOnScreenLeavesACaretAndTheView() async throws {
        let lines = (0 ..< 400).map { "Line \($0) filler." }.joined(separator: "\n") + "\n"
        try write(one, lines)
        let (model, tv) = try await open()
        try await show(one, model, tv)
        try await replaceAll("filler", with: "longer padding", model)
        let caret = (tv.string as NSString).range(of: "Line 200")
        tv.setSelectedRange(NSRange(location: caret.location, length: 0))
        tv.scrollRangeToVisible(caret)
        try await turn()
        let y = scrollY(tv)
        XCTAssertGreaterThan(y, 100)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(one, model), lines)
        XCTAssertEqual(tv.selectedRange(), NSRange(location: (lines as NSString).range(of: "Line 200").location, length: 0))
        XCTAssertEqual(scrollY(tv), y, accuracy: 1)
        tv.undoManager?.redo()
        try await turn()
        XCTAssertEqual(tv.selectedRange(), NSRange(location: caret.location, length: 0))
        XCTAssertEqual(scrollY(tv), y, accuracy: 1)
        XCTAssertEqual(text(one, model), tv.string)
    }

    /// The same in use: Replace All across the project, Undo, and one letter
    /// typed without clicking first. Only that letter is new, in the editor,
    /// the model and the file.
    func testALetterTypedAfterUndoingAReplaceOnScreenReplacesNothing() async throws {
        let lines = (0 ..< 40).map { "Line \($0) filler." }.joined(separator: "\n") + "\n"
        try write(one, lines)
        let (model, tv) = try await open()
        try await show(one, model, tv)
        let caret = (lines as NSString).range(of: "Line 20").location
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        try await replaceAll("filler", with: "longer padding", model)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(tv.string, lines)
        tv.insertText("x", replacementRange: NSRange(location: NSNotFound, length: 0)) // as a key: over the selection
        try await turn()
        let wanted = lines.replacingOccurrences(of: "Line 20 ", with: "xLine 20 ")
        XCTAssertEqual(tv.string, wanted)
        XCTAssertEqual(text(one, model), wanted)
        try await save(model)
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(one), encoding: .utf8), wanted)
    }

    /// A move that changes several places in one chapter, on screen or not:
    /// after Undo and after Redo there is a caret and no selection, and a
    /// letter typed then is only added.
    func testUndoAndRedoOfAMoveWithSeveralPlacesLeaveOnlyACaret() async throws {
        try write("s1.tex", "Shared.\n")
        let body = (0 ..< 30).map { $0 % 10 == 3 ? "\\input{s1}" : "Line \($0)." }.joined(separator: "\n") + "\n"
        for c in ["c1.tex", "c2.tex"] { try write(c, "\\chapter{\(c)}\n" + body) }
        try write("main.tex", "\\documentclass{book}\n\\begin{document}\n\\include{c1}\n\\include{c2}\n\\end{document}\n")
        let (model, tv) = try await open()
        try await show("c2.tex", model, tv)
        try await show("c1.tex", model, tv)
        _ = await model.project.moveDocument("s1.tex", intoFolder: "moved")
        try await turn()
        for c in ["c1.tex", "c2.tex"] { // on screen for the move, and hidden
            try await show(c, model, tv)
            let old = "\\chapter{\(c)}\n" + body, new = old.replacingOccurrences(of: "{s1}", with: "{moved/s1}")
            XCTAssertEqual(tv.string, new, c)
            let line = (new as NSString).range(of: "Line 15.").location // between the second place and the third
            tv.setSelectedRange(NSRange(location: line, length: 0))
            tv.undoManager?.undo()
            try await turn()
            XCTAssertEqual(tv.string, old, c)
            // The move's rewrite is one edit from the first reference to the last, and a caret inside
            // one edit keeps its distance from the edit's start: it is off by what the two
            // references before it lost.
            let undone = (old as NSString).range(of: "Line 15.").location + 2 * "moved/".count
            XCTAssertEqual(tv.selectedRange(), NSRange(location: undone, length: 0), "\(c): undo")
            tv.undoManager?.redo()
            try await turn()
            XCTAssertEqual(tv.string, new, c)
            XCTAssertEqual(tv.selectedRange(), NSRange(location: line, length: 0), "\(c): redo")
            tv.insertText("x", replacementRange: NSRange(location: NSNotFound, length: 0))
            try await turn()
            XCTAssertEqual(text(c, model), new.replacingOccurrences(of: "Line 15.", with: "xLine 15."), c)
        }
    }

    /// An accent or a Japanese word is half typed in a chapter that has to
    /// change: nothing is renamed, on disk either, and the message says why.
    func testARenameDuringACompositionChangesNothing() async throws {
        let (model, tv, chapters) = try await openChaptersIncludingOneFile(3)
        try await show("c2.tex", model, tv)
        tv.setMarkedText("\u{304B}", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 0, length: 0))
        let texts = chapters.map { text($0, model) }
        guard case .refused(let why) = await model.project.renameDocument("s1.tex", to: "shared.tex") else { return XCTFail("renamed") }
        XCTAssertTrue(why.contains("c2.tex"), why)
        XCTAssertTrue(FileManager.default.fileExists(atPath: root.appendingPathComponent("s1.tex").path))
        XCTAssertEqual(chapters.map { text($0, model) }, texts)
        tv.insertText("", replacementRange: NSRange(location: NSNotFound, length: 0))
        try await turn()
        let outcome = await model.project.renameDocument("s1.tex", to: "shared.tex")
        XCTAssertEqual(outcome, .renamed(from: "s1.tex", to: "shared.tex", references: 3))
    }

    // MARK: undo of edits made while a file is hidden

    /// Two replaces reach a chapter that is open but was never on screen:
    /// each is a step of its own, back to the text the chapter was opened with.
    func testEachProjectReplaceIsItsOwnStepInAHiddenChapter() async throws {
        for shownBefore in [false, true] {
            let (model, tv) = try await open()
            if shownBefore {
                try await show(seven, model, tv)
            } else {
                _ = await model.project.openDocument(seven, role: .opened)
            }
            try await show(one, model, tv)
            try await replaceAll("filler", with: "padding", model)
            try await replaceAll("padding", with: "stuffing", model)
            let first = sevenText.replacingOccurrences(of: "Filler", with: "padding")
            try await show(seven, model, tv)
            XCTAssertEqual(tv.string, first.replacingOccurrences(of: "padding", with: "stuffing"))
            tv.undoManager?.undo()
            try await turn()
            XCTAssertEqual(text(seven, model), first, "the second replace, shown before: \(shownBefore)")
            tv.undoManager?.undo()
            try await turn()
            XCTAssertEqual(text(seven, model), sevenText, "the first replace, shown before: \(shownBefore)")
            XCTAssertFalse(tv.undoManager?.canUndo ?? true)
            try await save(model)
            try write(one, oneText)
            try write(seven, sevenText)
        }
    }

    /// Rename Symbol writes the other open files the same way.
    func testRenameSymbolIsOneStepInAChapterNeverShown() async throws {
        try write(one, "\\section{A}\\label{sec:a}\n")
        try write(seven, "See \\ref{sec:a}.\n")
        let (model, tv) = try await open()
        _ = await model.project.openDocument(seven, role: .opened)
        try await show(one, model, tv)
        model.caretUTF16 = 20
        model.presentRenameSymbol()
        XCTAssertEqual(model.editorNavigation.renameSymbol, .label("sec:a"))
        model.editorNavigation.renameNewName = "sec:b"
        await model.planRenameSymbol()
        await model.applyRenameSymbol()
        try await turn()
        XCTAssertEqual(text(one, model), "\\section{A}\\label{sec:b}\n")
        try await show(seven, model, tv)
        XCTAssertEqual(tv.string, "See \\ref{sec:b}.\n")
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(seven, model), "See \\ref{sec:a}.\n")
        XCTAssertEqual(text(one, model), "\\section{A}\\label{sec:b}\n")
    }

    // MARK: an outside change while a character is being composed

    /// Another program saves the file while an input method has text half
    /// typed in it: committing that text used to put the old file back over
    /// the other program's. The file on disk is kept until the user chooses.
    func testAnOutsideChangeDuringACompositionIsNotOverwritten() async throws {
        for path in [seven, "main.tex"] {
            let (model, tv) = try await open()
            try await show(path, model, tv)
            tv.setMarkedText("\u{304B}", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 0, length: 0))
            let theirs = "% theirs\n\\begin{document}\nTheirs.\n\\end{document}\n"
            try write(path, theirs)
            if path == "main.tex" { model.checkDiskStatus() } else { _ = model.project.memberChangedOnDisk(path) }
            try await turn()
            tv.insertText("\u{304B}", replacementRange: NSRange(location: NSNotFound, length: 0))
            try await turn()
            try await Task.sleep(nanoseconds: 500_000_000)
            if path == "main.tex" { model.saveTex() } else { _ = model.project.saveDocumentNow(path) }
            XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(path), encoding: .utf8), theirs, "\(path) on disk is the other program's")
            XCTAssertTrue(text(path, model)?.hasPrefix("\u{304B}") ?? false, "what was typed is still in the editor")
        }
    }

    /// A tab or window closed, or the app quit, with an accent or a Japanese
    /// word half typed: the editor shows that text, and it was dropped.
    func testHalfTypedTextIsSavedWhenItsTabOrWindowCloses() async throws {
        let autosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = true
        defer { EditorPreferences.shared.autosave = autosave }
        func compose(_ path: String) async throws -> ShellModel {
            let (model, tv) = try await open()
            model.files.policy = .disabled(reason: "test: direct")
            try await show(path, model, tv)
            tv.setMarkedText("\u{304B}", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 0, length: 0))
            return model
        }
        func disk(_ path: String) throws -> String { try String(contentsOf: root.appendingPathComponent(path), encoding: .utf8) }

        let closing = try await compose(seven)
        let outcome = await closing.closeTab(seven).value
        XCTAssertEqual(outcome, .closed)
        XCTAssertEqual(try disk(seven), "\u{304B}" + sevenText)

        let quitting = try await compose(one)
        XCTAssertTrue(AppDelegate.quitNeedsAsking(quitting))

        let list = ProjectWindows(defaults: nil)
        let id = ProjectWindowID()
        let windowed = try await compose("main.tex")
        list.makeModel = { _ in windowed }
        _ = list.model(for: id)
        XCTAssertTrue(list.shouldClose(id) { _ in XCTFail("asked, though it could be saved"); return .cancel })
        XCTAssertTrue(try disk("main.tex").hasPrefix("\u{304B}\\documentclass"))
    }

    /// The composition is cancelled: nothing was typed, so the outside change is taken.
    func testAnOutsideChangeIsTakenOnceACompositionIsCancelled() async throws {
        for path in [seven, "main.tex"] {
            let (model, tv) = try await open()
            try await show(path, model, tv)
            tv.setMarkedText("\u{304B}", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 0, length: 0))
            let theirs = "% theirs, \(path)\n\\begin{document}\nTheirs.\n\\end{document}\n"
            try write(path, theirs)
            if path == "main.tex" { model.checkDiskStatus() } else { _ = model.project.memberChangedOnDisk(path) }
            try await turn()
            tv.setMarkedText("", selectedRange: NSRange(location: 0, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
            tv.unmarkText()
            try await waitUntil("\(path) taken from disk") { self.text(path, model) == theirs && tv.string == theirs }
        }
    }

    /// Reload while a word is half typed: committing it brought the old text
    /// back, and the next save wrote that over the other program's file.
    func testAReloadDuringACompositionDoesNotOverwriteTheFile() async throws {
        for path in [seven, "main.tex"] {
            let (model, tv) = try await open()
            try await show(path, model, tv)
            func reload() async {
                if path == "main.tex" { await model.reloadInBackground() } else { await model.project.reloadDocumentInBackground(path) }
            }
            tv.setMarkedText("\u{304B}", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 0, length: 0))
            let theirs = "% theirs, \(path)\n\\begin{document}\nTheirs.\n\\end{document}\n"
            try write(path, theirs)
            await reload()
            try await turn()
            tv.insertText("\u{304B}", replacementRange: NSRange(location: NSNotFound, length: 0))
            try await turn()
            if path == "main.tex" { model.saveTex() } else { _ = model.project.saveDocumentNow(path) }
            XCTAssertEqual(try String(contentsOf: root.appendingPathComponent(path), encoding: .utf8), theirs, "\(path) on disk is the other program's")
            XCTAssertTrue(text(path, model)?.hasPrefix("\u{304B}") ?? false, "what was typed is still in the editor")
            await reload()
            XCTAssertEqual(text(path, model), theirs, "the word is finished: reloaded")
        }
    }

    /// A file opened from Finder, or at launch from a slow disk, while the
    /// first word is half typed in the empty window: it gets its own window.
    func testAFileOpenedDuringACompositionDoesNotTakeTheWindow() async throws {
        let projects = ProjectWindows(defaults: nil)
        projects.makeModel = { _ in ShellModel(startup: .untitledDocument, launchHooks: false) }
        let first = projects.model(for: ProjectWindowID())
        let tv = try await editor(of: first)
        tv.setMarkedText("\u{304B}", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 0, length: 0))
        let opened = projects.open(root.appendingPathComponent("main.tex"), from: first)
        tv.insertText("\u{304B}", replacementRange: NSRange(location: NSNotFound, length: 0))
        try await turn()
        XCTAssertTrue(first.activeText.hasPrefix("\u{304B}"), "what was typed is kept")
        XCTAssertNil(first.documentURL)
        XCTAssertFalse(opened.model === first)
    }

    // MARK: Vim, across a switch

    private func vimEditor(_ tv: NSTextView) throws -> CompletingTextView {
        let v = try XCTUnwrap(tv as? CompletingTextView)
        v.vimEnabledOverride = true
        return v
    }

    private func press(_ keys: [VimMode.Key], _ v: CompletingTextView) async throws {
        for k in keys { v.vim.handle(k); try await Task.sleep(nanoseconds: 2_000_000) }
    }

    /// Replace mode remembers the characters it overwrote, for Backspace: in
    /// another chapter, Backspace put the first chapter's there.
    func testReplaceModeDoesNotCarryCharactersIntoAnotherChapter() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await show(one, model, tv)
        let v = try vimEditor(tv)
        defer { v.vimEnabledOverride = nil }
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        try await press([.c("R"), .c("X"), .c("Y"), .c("Z")], v)
        XCTAssertEqual(text(one, model), "XYZ" + oneText.dropFirst(3))
        try await show(seven, model, tv)
        tv.setSelectedRange(NSRange(location: 6, length: 0))
        try await press([.delete, .delete, .delete], v)
        try await turn()
        XCTAssertEqual(text(seven, model), sevenText, "nothing was typed in chapter seven")
        XCTAssertEqual(v.vim.mode, .normal)
    }

    /// An insert session left open by a switch: what happens to the chapter
    /// while it is hidden, and what is typed after, are steps of their own.
    func testASwitchEndsTheVimInsertSessionsUndoStep() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await show(one, model, tv)
        let v = try vimEditor(tv)
        defer { v.vimEnabledOverride = nil }
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        try await press([.c("i")], v)
        tv.insertText("ONE ", replacementRange: tv.selectedRange())
        try await turn()
        try await show(seven, model, tv)
        try await replaceAll("filler", with: "padding", model)
        try await show(one, model, tv)
        let replaced = ("ONE " + oneText).replacingOccurrences(of: "Filler", with: "padding").replacingOccurrences(of: "filler", with: "padding")
        XCTAssertEqual(text(one, model), replaced)
        try await press([.esc, .c("u")], v)
        try await turn()
        XCTAssertEqual(text(one, model), "ONE " + oneText, "u takes back the replace only")
        try await press([.c("u")], v)
        try await turn()
        XCTAssertEqual(text(one, model), oneText)
        XCTAssertEqual(text(seven, model), sevenText.replacingOccurrences(of: "Filler", with: "padding"))
    }

    /// Replace All in the chapter on screen while Vim is in INSERT mode: the
    /// replace is a step of its own between what was typed before it and
    /// after. Registering that step raised, as no undo group was open.
    func testAProjectReplaceInVimInsertModeIsAStepOfItsOwn() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        let v = try vimEditor(tv)
        defer { v.vimEnabledOverride = nil }
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        try await press([.c("i")], v)
        tv.insertText("ONE ", replacementRange: tv.selectedRange())
        try await turn()
        try await replaceAll("filler", with: "padding", model)
        let undo = try XCTUnwrap(tv.undoManager)
        XCTAssertTrue(undo.groupsByEvent)
        let replaced = ("ONE " + oneText).replacingOccurrences(of: "Filler", with: "padding").replacingOccurrences(of: "filler", with: "padding")
        XCTAssertEqual(text(one, model), replaced)
        tv.insertText("TWO ", replacementRange: tv.selectedRange())
        try await turn()
        XCTAssertEqual(text(one, model), replaced.replacingOccurrences(of: "ONE ", with: "ONE TWO "))
        try await press([.esc], v)
        for (n, left) in [replaced, "ONE " + oneText, oneText].enumerated() {
            try await press([.c("u")], v)
            try await turn()
            XCTAssertEqual(text(one, model), left, "u number \(n + 1)")
            XCTAssertEqual(tv.selectedRange().length, 0, "u number \(n + 1)")
        }
    }

    // MARK: a jump waiting for a typing pause

    /// A jump in one chapter waits for a pause in typing; the user goes to
    /// another chapter meanwhile. It must not select anything there.
    func testAWaitingJumpDoesNotSelectInAnotherChapter() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await show(one, model, tv)
        try await type("END", tv)
        tv.insertText("!", replacementRange: tv.selectedRange()) // typed just now: the jump waits
        model.selectInEditor(NSRange(location: 1, length: 7))
        await Task.yield()
        model.activePath = seven // a switch that brings no selection of its own
        try await waitUntil("seven shown") { tv.string == self.sevenText }
        try await Task.sleep(nanoseconds: 600_000_000)
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 0, length: 0))
    }

    /// A substitution typed but not entered in one chapter, then Return in
    /// another: it replaced text there. And `.` repeats only what was typed.
    func testAVimCommandLineDoesNotRunInAnotherChapter() async throws {
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try await show(one, model, tv)
        let v = try vimEditor(tv)
        defer { v.vimEnabledOverride = nil }
        try await press(":%s/Filler/PRIVATE/g".map { .c($0) }, v)
        XCTAssertTrue(v.vim.isCommandLineActive)
        try await show(seven, model, tv)
        XCTAssertFalse(v.vim.isCommandLineActive)
        try await press([.enter], v)
        try await turn()
        XCTAssertEqual(text(seven, model), sevenText)

        // An insert session begun in one chapter and ended in the other.
        try await show(one, model, tv)
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        try await press([.c("i")], v)
        try await show(seven, model, tv)
        tv.setSelectedRange(NSRange(location: 8, length: 0))
        try await press([.esc, .c(".")], v)
        try await turn()
        XCTAssertEqual(text(seven, model), sevenText, "nothing was typed, so there is nothing to repeat")
    }

    // MARK: an edit posted to the editor

    /// The file was reloaded and an edit made for the new text arrives before
    /// the editor shows it: it goes into the new text, never into the old.
    func testAnEditPostedRightAfterAReloadGoesIntoTheReloadedText() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        let reloaded = "Reloaded. " + oneText
        model.updateActiveText(reloaded)
        model.pendingEdit = .init(path: one, nsRange: NSRange(location: 10, length: 0), text: "EDIT ", token: model.nextEditToken(), revision: model.editorRevision)
        try await waitUntil("applied") { model.pendingEdit == nil }
        try await turn()
        XCTAssertEqual(text(one, model), "Reloaded. EDIT " + oneText)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(one, model), reloaded)
        tv.undoManager?.undo()
        try await turn()
        XCTAssertEqual(text(one, model), oneText)
    }

    /// Two edits before the editor takes the first: the first was dropped
    /// without a word, and a capture was called inserted.
    func testAnEditReplacedBeforeItWasAppliedIsReported() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        model.navigationNote = nil
        for word in ["FIRST ", "SECOND "] {
            model.pendingEdit = .init(path: one, nsRange: NSRange(location: 0, length: 0), text: word, token: model.nextEditToken(), revision: model.editorRevision)
        }
        try await waitUntil("applied") { model.pendingEdit == nil }
        try await turn()
        XCTAssertEqual(text(one, model), "SECOND " + oneText)
        XCTAssertEqual(model.navigationNote, "Edit not applied to chapters/one.tex: another edit was made before it was applied.")
    }

    // MARK: an editor made anew

    /// A replace while the window has no editor, then an editor that opens
    /// with that chapter: Undo goes back over the replace once, in order.
    func testAReplaceBeforeTheEditorIsMadeIsOneStepInIt() async throws {
        let (model, tv) = try await open()
        try await show(one, model, tv)
        windows[0].contentView = nil
        try await waitUntil("no editor") { tv.window == nil }
        try await turn()
        try await replaceAll("filler", with: "padding", model)
        let replaced = oneText.replacingOccurrences(of: "Filler", with: "padding").replacingOccurrences(of: "filler", with: "padding")
        XCTAssertEqual(text(one, model), replaced)
        windows[0].contentView = NSHostingView(rootView: EditorPane().environment(model))
        var found: NSTextView?
        try await waitUntil("a new editor") { found = TypingBenchDriver.findTextView(in: [self.windows[0].contentView!]); return found?.string == replaced }
        let new = try XCTUnwrap(found)
        try await turn()
        try await type("More.", new)
        try await show("main.tex", model, new)
        try await show(one, model, new)
        var seen: [String] = []
        while new.undoManager?.canUndo == true, seen.count < 10 {
            new.undoManager?.undo()
            try await turn()
            seen.append(text(one, model) ?? "")
        }
        XCTAssertEqual(seen, [replaced, oneText])
    }

    // MARK: the same letters in other bytes

    /// Another program saves the accents composed differently: that is the
    /// file now, and typing after it does not put the old bytes back.
    func testAnOutsideChangeOfOnlyTheBytesIsTaken() async throws {
        let composed = "Caf\u{E9} filler.\n", decomposed = "Cafe\u{301} filler.\n"
        try write(seven, composed)
        let (model, tv) = try await open()
        try await show(seven, model, tv)
        try write(seven, decomposed)
        _ = model.project.memberChangedOnDisk(seven) // or its watcher got there first
        try await waitUntil("taken") { self.text(self.seven, model).map { Array($0.utf8) == Array(decomposed.utf8) } ?? false }
        try await turn()
        try await type("Typed.\n", tv)
        try await save(model)
        XCTAssertEqual(Array(try Data(contentsOf: root.appendingPathComponent(seven))), Array((decomposed + "Typed.\n").utf8))
    }
}
