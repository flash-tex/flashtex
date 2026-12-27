import XCTest
@testable import FlashTeXMac

/// Opening and Save As while the file helper is slow or stuck (FileWork.swift):
/// the app goes on, Cancel leaves everything as it was, and what is typed
/// meanwhile is kept.
@MainActor
final class FileWorkTests: XCTestCase {
    private var dir: URL!

    override func setUp() {
        OwnerStateGuard.install()
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("file-work-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDown() {
        if let dir { try? FileManager.default.removeItem(at: dir) }
    }

    private var gate: URL { dir.appendingPathComponent("gate") }
    /// Does what it is asked, and answers once `gate` exists.
    private var slow: DocumentFilesState.HelperPolicy { helper("--mode", "gate", "--gate", gate.path) }
    /// Never answers.
    private var stuck: DocumentFilesState.HelperPolicy { helper("--mode", "hang") }

    private func helper(_ arguments: String...) -> DocumentFilesState.HelperPolicy {
        .executable(DocumentFilesTests.python, arguments: [DocumentFilesTests.fakeHelper.path] + arguments)
    }

    private func write(_ name: String, _ text: String) throws -> URL {
        let url = dir.appendingPathComponent("project/\(name)")
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: url, atomically: true, encoding: .utf8)
        return url
    }

    private func makeWindows() -> (ProjectWindows, ShellModel) {
        let windows = ProjectWindows(defaults: nil)
        windows.makeModel = { _ in ShellModel(startup: .untitledDocument, launchHooks: false) }
        return (windows, windows.model(for: ProjectWindowID()))
    }

    /// The status bar's item, once the wait is long enough to show.
    private func shown(in model: ShellModel) async throws -> FileWork.Shown {
        for _ in 0 ..< 1000 {
            if let s = model.fileWork.shown { return s }
            try await Task.sleep(for: .milliseconds(10))
        }
        return try XCTUnwrap(model.fileWork.shown, "a slow file is shown")
    }

    // MARK: opening

    func testTextTypedWhileAFileOpensIsKept() async throws {
        let file = try write("main.tex", "On disk.\n")
        let (windows, first) = makeWindows()
        first.files.policy = slow
        let opening = Task { await windows.openWhenRead(file, from: first) }
        let work = try await shown(in: first)
        XCTAssertEqual(work.title, "Opening main.tex…")
        XCTAssertNil(first.documentURL, "nothing changes until the file is read")
        first.updateActiveText("Typed meanwhile.\n")

        try Data().write(to: gate)
        let opened = await opening.value
        guard case .openedNew = opened?.result else { return XCTFail("opened \(String(describing: opened?.result)), over the typed text") }
        XCTAssertEqual(first.activeText, "Typed meanwhile.\n")
        XCTAssertNil(first.documentURL)
        XCTAssertEqual(opened?.model?.activeText, "On disk.\n")
        XCTAssertNil(first.fileWork.shown)
    }

    func testCancellingAnOpenLeavesTheWindowAsItWas() async throws {
        let file = try write("main.tex", "On disk.\n")
        let (windows, first) = makeWindows()
        first.files.policy = stuck
        let opening = Task { await windows.openWhenRead(file, from: first) }
        first.fileWork.cancel(try await shown(in: first).id)
        let opened = await opening.value
        XCTAssertNil(opened)
        XCTAssertTrue(first.holdsNothing)
        XCTAssertEqual(windows.entries.count, 1)
        XCTAssertNil(first.fileWork.shown)
        XCTAssertEqual(first.captureNote, "Stopped opening main.tex.")
    }

    func testAChapterFromFinderOpensInItsProject() async throws {
        let main = try write("main.tex", "\\documentclass{article}\n\\begin{document}\n\\input{one}\n\\end{document}\n")
        let chapter = try write("one.tex", "Chapter one.\n")
        let (windows, first) = makeWindows()
        first.files.policy = helper()
        let opened = await windows.openExternalWhenRead(chapter)
        XCTAssertEqual(opened?.result, .openedHere)
        XCTAssertEqual(first.documentURL?.standardizedFileURL, main.standardizedFileURL)
        for _ in 0 ..< 500 where first.activePath != "one.tex" { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(first.activePath, "one.tex")
    }

    /// The chapter opens as a tab, but the keys go on into the file they were going into.
    func testAChapterFromFinderDoesNotTakeYouAwayFromTyping() async throws {
        let main = try write("main.tex", "\\documentclass{article}\n\\begin{document}\n\\input{one}\n\\end{document}\n")
        let chapter = try write("one.tex", "Chapter one.\n")
        let (windows, first) = makeWindows()
        first.files.policy = helper()
        XCTAssertEqual(windows.open(main, from: first).result, .openedHere)
        windows.showMember("one.tex", in: first)
        first.updateActiveText(first.activeText + "% typed\n") // before the read has answered
        for _ in 0 ..< 500 where !first.project.isOpen("one.tex") { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(first.project.isOpen("one.tex"))
        XCTAssertEqual(first.activePath, "main.tex")
        // Asked for again with nothing typed meanwhile: shown.
        await windows.openExternalWhenRead(chapter)
        XCTAssertEqual(first.activePath, "one.tex")
    }

    /// At launch a window whose disk is slow does not hold the app; its file
    /// opens when it is read, and what was typed meanwhile stays where it was.
    func testAWindowOnASlowDiskReopensLater() async throws {
        let file = try write("main.tex", "On disk.\n")
        let (windows, first) = makeWindows()
        first.files.policy = slow
        windows.restore([.init(path: file.path)], first: first)
        XCTAssertTrue(first.holdsNothing)
        first.updateActiveText("Typed meanwhile.\n")
        let work = try await shown(in: first)
        XCTAssertEqual(work.title, "Opening main.tex…")
        try Data().write(to: gate)
        for _ in 0 ..< 500 where windows.entries.count < 2 { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(windows.entries.map(\.model.activeText), ["Typed meanwhile.\n", "On disk.\n"])
        XCTAssertTrue(windows.frontmost === first, "the window you type in stays in front")
    }

    func testANewProjectOpensWithoutTakingTypedText() async throws {
        let (windows, first) = makeWindows()
        first.files.policy = slow
        let state = first.scaffold
        state.presentNewProject()
        state.folder = dir
        state.projectName = "paper"
        let creating = Task { await state.createProjectAndOpen(in: windows) }
        _ = try await shown(in: first)
        XCTAssertNil(state.sheet)
        first.updateActiveText("Typed meanwhile.\n")
        try Data().write(to: gate)
        await creating.value
        XCTAssertEqual(first.activeText, "Typed meanwhile.\n")
        XCTAssertEqual(windows.entries.count, 2)
        XCTAssertTrue(windows.entries.last?.model.captureNote?.hasPrefix("Created ") == true)
    }

    /// ⌘O on a chapter that is open already: the same.
    func testOpeningAnOpenChapterDoesNotTakeYouAwayFromTyping() async throws {
        let main = try write("main.tex", "Main.\n"), chapter = try write("one.tex", "Chapter one.\n")
        let (windows, first) = makeWindows()
        first.files.policy = helper()
        XCTAssertEqual(windows.open(main, from: first).result, .openedHere)
        _ = await first.project.openDocument("one.tex")
        first.files.policy = slow
        let opening = Task { await windows.openWhenRead(chapter, from: first) }
        _ = try await shown(in: first)
        first.updateActiveText("Main, typed.\n")
        try Data().write(to: gate)
        _ = await opening.value
        XCTAssertEqual(first.activePath, "main.tex")
        // Asked for again with nothing typed meanwhile: shown.
        await windows.openWhenRead(chapter, from: first)
        XCTAssertEqual(first.activePath, "one.tex")
    }

    // MARK: Reload From Disk

    /// The banner's Reload closes the other tabs: their edits are saved first,
    /// or, with autosave off, asked about (a test's answer is Cancel).
    func testReloadingTheMainFileSavesTheChaptersItCloses() async throws {
        let prefs = EditorPreferences.shared, autosave = prefs.autosave
        defer { prefs.autosave = autosave }
        let main = try write("main.tex", "Main.\n"), chapter = try write("one.tex", "Chapter.\n")
        let model = ShellModel(startup: .untitledDocument, launchHooks: false)
        model.files.policy = .disabled(reason: "test: direct")
        XCTAssertEqual(model.openTex(at: main), .opened)
        func edit(_ text: String) async {
            _ = await model.project.openDocument("one.tex")
            model.project.switchDocument(to: "one.tex")
            model.updateActiveText(text)
            model.project.switchDocument(to: "main.tex")
        }

        prefs.autosave = true
        await edit("Chapter, typed.\n")
        try "Main, theirs.\n".write(to: main, atomically: true, encoding: .utf8)
        await model.reloadInBackground()
        XCTAssertEqual(try String(contentsOf: chapter, encoding: .utf8), "Chapter, typed.\n")
        XCTAssertEqual(model.activeText, "Main, theirs.\n", model.captureNote ?? "")

        prefs.autosave = false
        await edit("Chapter, typed again.\n")
        try "Main, theirs again.\n".write(to: main, atomically: true, encoding: .utf8)
        await model.reloadInBackground()
        XCTAssertEqual(model.documents.first { $0.path == "one.tex" }?.text, "Chapter, typed again.\n", "still open")
        XCTAssertEqual(model.activeText, "Main, theirs.\n")
        XCTAssertTrue(model.captureNote?.contains("one.tex has unsaved edits") == true, model.captureNote ?? "")
    }

    func testAReloadNeverReplacesWhatWasTypedMeanwhile() async throws {
        let main = try write("main.tex", "One.\n"), chapter = try write("one.tex", "Chapter.\n")
        let model = ShellModel(startup: .untitledDocument, launchHooks: false)
        model.files.policy = helper()
        XCTAssertEqual(model.openTex(at: main), .opened)
        try "Two.\n".write(to: main, atomically: true, encoding: .utf8)
        model.files.policy = slow
        let reloading = Task { await model.reloadInBackground { _ in XCTFail("nothing to ask about"); return true } }
        _ = try await shown(in: model)
        model.updateActiveText("One.\nTyped.\n")
        try Data().write(to: gate)
        await reloading.value
        XCTAssertEqual(model.activeText, "One.\nTyped.\n")

        // Nothing typed meanwhile: asked, and the file as it is on disk.
        var asked: String?
        await model.reloadInBackground { asked = $0.diskText; return true }
        XCTAssertEqual(asked, "Two.\n")
        XCTAssertEqual(model.activeText, "Two.\n", model.captureNote ?? "")
        XCTAssertEqual(model.recoverableBuffer?.text, "One.\nTyped.\n")
        XCTAssertFalse(model.isDirty)

        // A chapter.
        _ = await model.project.openDocument("one.tex")
        model.project.switchDocument(to: "one.tex")
        try "Chapter, changed.\n".write(to: chapter, atomically: true, encoding: .utf8)
        await model.project.reloadDocumentInBackground("one.tex") { _ in false }
        XCTAssertEqual(model.activeText, "Chapter.\n", "Cancel")
        await model.project.reloadDocumentInBackground("one.tex") { _ in true }
        XCTAssertEqual(model.activeText, "Chapter, changed.\n")
        XCTAssertFalse(model.project.isDirty("one.tex"))
    }

    func testAFileAskedForTwiceOpensOnce() async throws {
        let main = try write("main.tex", "Main.\n")
        _ = try write("one.tex", "Chapter one.\n")
        let model = ShellModel(startup: .untitledDocument, launchHooks: false)
        model.files.policy = helper()
        XCTAssertEqual(model.openTex(at: main), .opened)
        async let a = model.project.openDocument("one.tex")
        async let b = model.project.openDocument("one.tex")
        let outcomes = await [a, b]
        XCTAssertTrue(outcomes.contains(.opened(path: "one.tex")))
        XCTAssertTrue(outcomes.contains(.alreadyOpen(path: "one.tex")))
        XCTAssertEqual(model.documents.map(\.path), ["main.tex", "one.tex"])
    }

    // MARK: Save As

    func testTextTypedDuringSaveAsStaysUnsaved() async throws {
        let autosave = EditorPreferences.shared.autosave
        defer { EditorPreferences.shared.autosave = autosave }
        EditorPreferences.shared.autosave = true
        let model = ShellModel(startup: .untitledDocument, launchHooks: false)
        model.files.policy = slow
        model.updateActiveText("First.\n")
        let url = try write("other.tex", "").deletingLastPathComponent().appendingPathComponent("paper.tex")
        let saving = Task { await model.saveAsInBackground(nil, to: url) }
        let work = try await shown(in: model)
        XCTAssertEqual(work.title, "Saving as paper.tex…")
        XCTAssertNil(model.documentURL, "the document has no file until the disk says so")
        model.updateActiveText("First.\nSecond.\n")
        model.cancelPendingAutosave() // its timer went by while the document had no file

        try Data().write(to: gate)
        let outcome = await saving.value
        XCTAssertEqual(outcome, .saved)
        XCTAssertTrue(model.autosavePending, "the second line is saved to the new file without another key")
        XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), "First.\n")
        XCTAssertEqual(model.documentURL, url)
        XCTAssertEqual(model.activeText, "First.\nSecond.\n")
        XCTAssertTrue(model.isDirty)
    }

    func testCancellingSaveAsKeepsTheDocument() async throws {
        let model = ShellModel(startup: .untitledDocument, launchHooks: false)
        model.files.policy = stuck
        model.updateActiveText("Only here.\n")
        let saving = Task { await model.saveAsInBackground(nil, to: self.dir.appendingPathComponent("paper.tex")) }
        model.fileWork.cancel(try await shown(in: model).id)
        let outcome = await saving.value
        XCTAssertEqual(outcome, .cancelled)
        XCTAssertNil(model.documentURL)
        XCTAssertEqual(model.activeText, "Only here.\n")
        XCTAssertTrue(model.isDirty)
        XCTAssertFalse(model.fileWork.isSavingAs)
    }

    func testAFailedSaveAsStaysInSight() async throws {
        let model = ShellModel(startup: .untitledDocument, launchHooks: false)
        model.files.policy = helper("--mode", "exit")
        model.updateActiveText("Only here.\n")
        await model.saveAsOrSayWhyNot(nil, to: dir.appendingPathComponent("paper.tex"))
        XCTAssertEqual(model.files.failedSaveAs?.name, "paper.tex")
        XCTAssertNil(model.documentURL)
        XCTAssertEqual(model.activeText, "Only here.\n")
        // The next Save As that works takes it away.
        model.files.policy = helper()
        await model.saveAsOrSayWhyNot(nil, to: dir.appendingPathComponent("paper.tex"))
        XCTAssertNil(model.files.failedSaveAs)
    }
}
