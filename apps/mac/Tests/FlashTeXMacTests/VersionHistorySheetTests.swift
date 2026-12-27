import XCTest
import FlashTeXEditorCore
@testable import FlashTeXMac

/// File › Version History…: when a version is kept, what the sheet lists and
/// how one is restored (the store itself: Tests/EditorCoreHistoryTests).
@MainActor
final class VersionHistorySheetTests: XCTestCase {
    private var dir = URL(fileURLWithPath: "/")

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("version-history-\(UUID().uuidString)").resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("paper"), withIntermediateDirectories: true)
        VersionHistoryRecorder.shared.directoryOverride = dir.appendingPathComponent("kept")
        VersionHistoryRecorder.shared.enabled = true
    }

    override func tearDown() async throws {
        await VersionHistoryRecorder.shared.after {}
        VersionHistoryRecorder.shared.directoryOverride = nil
        VersionHistoryRecorder.shared.enabled = true
        try? FileManager.default.removeItem(at: dir)
    }

    private func paper(_ files: [String: String]) throws -> ShellModel {
        for (name, text) in files {
            try text.write(to: dir.appendingPathComponent("paper/\(name)"), atomically: true, encoding: .utf8)
        }
        let m = ShellModel()
        m.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(m.openTex(at: dir.appendingPathComponent("paper/main.tex")), .opened)
        return m
    }

    private func kept(_ m: ShellModel, _ name: String) async -> [String] {
        let h = VersionHistoryRecorder.shared.history(for: dir.appendingPathComponent("paper/\(name)"))
        return await VersionHistoryRecorder.shared.after { h.versions().compactMap { h.text($0) } }
    }

    private func assertSaved(_ outcome: ProjectDocuments.SaveOutcome, line: UInt = #line) {
        guard case .saved = outcome else { return XCTFail("\(outcome)", line: line) }
    }

    private let main = "\\documentclass{article}\n\\begin{document}\nOne.\n\nTwo.\n\\end{document}\n"

    func testOpeningAndSavingKeepsVersionsOutsideTheProject() async throws {
        let m = try paper(["main.tex": main, "part.tex": "A part.\n"])
        XCTAssertEqual(m.historyURL?.lastPathComponent, "main.tex")
        var versions = await kept(m, "main.tex")
        XCTAssertEqual(versions, [main], "the text it was opened with")
        let edited = main.replacingOccurrences(of: "Two.\n", with: "")
        m.updateActiveText(edited)
        XCTAssertTrue(m.saveTex())
        XCTAssertTrue(m.saveTex(), "saved again, unchanged")
        versions = await kept(m, "main.tex")
        XCTAssertEqual(versions, [edited, main])

        // another file of the project, its own history
        _ = await m.project.openDocument("part.tex", role: .opened)
        _ = m.project.switchDocument(to: "part.tex")
        XCTAssertEqual(m.activePath, "part.tex")
        XCTAssertEqual(m.historyURL?.lastPathComponent, "part.tex")
        m.updateActiveText("A better part.\n")
        assertSaved(m.project.saveDocumentNow("part.tex"))
        versions = await kept(m, "part.tex")
        XCTAssertEqual(versions, ["A better part.\n", "A part.\n"])
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: dir.appendingPathComponent("paper").path).sorted(), ["main.tex", "part.tex"])

        VersionHistoryRecorder.shared.enabled = false
        m.updateActiveText("Not kept.\n")
        assertSaved(m.project.saveDocumentNow("part.tex"))
        versions = await kept(m, "part.tex")
        XCTAssertEqual(versions.count, 2)
    }

    func testRestoringIsOneUndoableEditAndTouchesNoFile() async throws {
        let m = try paper(["main.tex": main])
        let edited = main.replacingOccurrences(of: "One.\n\nTwo.", with: "One and two.")
        m.updateActiveText(edited)
        XCTAssertTrue(m.saveTex())
        let state = m.versionHistory
        m.showVersionHistory()
        XCTAssertTrue(state.shown)
        await state.loaded()
        XCTAssertEqual(state.versions.count, 2)
        XCTAssertEqual(state.selected, state.versions.last?.id, "the newest that is not the text on screen")
        XCTAssertEqual(state.days.flatMap(\.items), state.versions)
        XCTAssertEqual(state.summary, "+1 −3 lines")
        XCTAssertTrue(state.canRestore)
        await state.restore()
        XCTAssertEqual(m.activeText, main)
        XCTAssertFalse(state.shown)
        XCTAssertEqual(try String(contentsOf: dir.appendingPathComponent("paper/main.tex"), encoding: .utf8), edited)
    }

    /// The sheet is up while another program renames the file and gives its
    /// old name to another open one: the version goes into the document it is
    /// of, not into the one with the name.
    func testARestoreGoesIntoTheSameDocumentAfterARename() async throws {
        let m = try paper(["main.tex": main, "a.tex": "A.\n", "b.tex": "B.\n"])
        for p in ["a.tex", "b.tex"] { _ = await m.project.openDocument(p, role: .opened) }
        m.project.switchDocument(to: "a.tex")
        m.updateActiveText("A, edited.\n")
        guard case .saved = m.project.saveDocumentNow("a.tex") else { return XCTFail(m.project.status) }
        let state = m.versionHistory
        m.showVersionHistory()
        await state.loaded()
        XCTAssertTrue(state.canRestore)
        m.project.followRename("a.tex", to: "old.tex")
        m.project.followRename("b.tex", to: "a.tex")
        await state.restore()
        XCTAssertEqual(m.documents.first { $0.path == "old.tex" }?.text, "A.\n")
        XCTAssertEqual(m.documents.first { $0.path == "a.tex" }?.text, "B.\n")
    }

    /// Unsaved text is what is compared, and is kept before it is replaced.
    func testUnsavedTextIsKeptBeforeARestore() async throws {
        let m = try paper(["main.tex": main])
        m.updateActiveText(main + "% unsaved\n")
        let state = m.versionHistory
        m.showVersionHistory()
        await state.loaded()
        XCTAssertEqual(state.summary, "+1 −0 line")
        await state.restore()
        let versions = await kept(m, "main.tex")
        XCTAssertEqual(versions, [main + "% unsaved\n", main])
    }

    /// Another file of the project, not open: compared with the file, and
    /// restored to it with the replaced text kept.
    func testAnotherFileOfTheProject() async throws {
        let m = try paper(["main.tex": main, "part.tex": "A part.\n", "gone.tex": "Gone.\n"])
        let part = dir.appendingPathComponent("paper/part.tex")
        VersionHistoryRecorder.shared.note(part, "A part.\n")
        VersionHistoryRecorder.shared.note(dir.appendingPathComponent("paper/gone.tex"), "Gone.\n")
        try FileManager.default.removeItem(at: dir.appendingPathComponent("paper/gone.tex"))
        try "A longer part.\n".write(to: part, atomically: true, encoding: .utf8)
        VersionHistoryRecorder.shared.note(part, "A longer part.\n")
        let state = m.versionHistory
        m.showVersionHistory()
        await state.loaded()
        XCTAssertEqual(state.path, "main.tex")
        XCTAssertEqual(state.files, ["main.tex", "part.tex"])
        state.choose("part.tex")
        await state.loaded()
        XCTAssertEqual(state.path, "part.tex")
        XCTAssertEqual(state.versions.count, 2)
        XCTAssertEqual(state.changes, [state.versions[0].id: "+1 −1 lines"])
        XCTAssertEqual(state.summary, "+1 −1 lines")
        XCTAssertEqual(state.rows.map(\.changed), [[], [2 ..< 8]])
        XCTAssertEqual(state.rows.map { String(VersionHistoryRow.marked($0, .red).characters) }, ["A part.", "A longer part."])
        await state.restore()
        XCTAssertEqual(try String(contentsOf: part, encoding: .utf8), "A part.\n")
        XCTAssertNil(m.pendingEdit, "the open file was not touched")
        let versions = await kept(m, "part.tex")
        XCTAssertEqual(versions.first, "A part.\n")
        XCTAssertTrue(versions.contains("A longer part.\n"))
    }

    /// With versions off nothing keeps the text a restore replaces: a file
    /// that is not open opens, and ⌘Z takes the restore back.
    func testAClosedFileOpensToBeRestoredWhenVersionsAreOff() async throws {
        let m = try paper(["main.tex": main, "part.tex": "A longer part.\n"])
        let part = dir.appendingPathComponent("paper/part.tex")
        VersionHistoryRecorder.shared.note(part, "A part.\n")
        let state = m.versionHistory
        m.showVersionHistory()
        await state.loaded()
        state.choose("part.tex")
        await state.loaded()
        state.keepVersions = false
        XCTAssertTrue(state.canRestore)
        await state.restore()
        XCTAssertFalse(state.shown)
        XCTAssertEqual(m.documents.first { $0.path == "part.tex" }?.text, "A part.\n")
        XCTAssertEqual(try String(contentsOf: part, encoding: .utf8), "A longer part.\n", "an edit of the buffer, not of the disk")
        XCTAssertEqual(m.navigationNote?.contains("⌘Z"), true)
        XCTAssertEqual(m.navigationNote?.contains("is in Version History"), false)
        XCTAssertFalse(ProjectDocuments.MoveReferences(closed: ["part.tex"]).sentence.contains("Version History"))
    }

    /// A file that is not open changes on disk while the sheet is up:
    /// nothing is restored over the new text.
    func testAClosedFileChangedOnDiskIsNotRestoredOver() async throws {
        let m = try paper(["main.tex": main, "part.tex": "A longer part.\n"])
        let part = dir.appendingPathComponent("paper/part.tex")
        VersionHistoryRecorder.shared.note(part, "A part.\n")
        let state = m.versionHistory
        m.showVersionHistory()
        await state.loaded()
        state.choose("part.tex")
        await state.loaded()
        XCTAssertTrue(state.canRestore)
        try "Changed elsewhere.\n".write(to: part, atomically: true, encoding: .utf8)
        await state.restore()
        XCTAssertEqual(try String(contentsOf: part, encoding: .utf8), "Changed elsewhere.\n")
        XCTAssertTrue(state.shown)
        XCTAssertEqual(state.note?.hasPrefix("Not restored: part.tex"), true)
    }

    /// Another open file, chosen in the menu, then renamed: the version goes
    /// into that document, and the one shown stays as it is.
    func testAnotherOpenFileIsRestoredAfterARename() async throws {
        let m = try paper(["main.tex": main, "a.tex": "A, now.\n"])
        VersionHistoryRecorder.shared.note(dir.appendingPathComponent("paper/a.tex"), "A.\n")
        _ = await m.project.openDocument("a.tex", role: .opened)
        m.project.switchDocument(to: "main.tex")
        let state = m.versionHistory
        m.showVersionHistory()
        await state.loaded()
        state.choose("a.tex")
        await state.loaded()
        state.selected = state.versions.last?.id
        await state.loaded()
        m.project.followRename("a.tex", to: "old.tex")
        await state.restore()
        XCTAssertEqual(m.documents.first { $0.path == "old.tex" }?.text, "A.\n")
        XCTAssertEqual(m.activeText, main)
        XCTAssertEqual(m.navigationNote?.hasSuffix("⌘Z in that file takes it back."), true)
    }

    func testForgettingDeletesTheVersionsOnly() async throws {
        let m = try paper(["main.tex": main])
        let state = m.versionHistory
        m.showVersionHistory()
        await state.loaded()
        XCTAssertFalse(state.canRestore, "the only version is the text on screen")
        XCTAssertEqual(state.summary, "No changes")
        await state.forget()
        XCTAssertEqual(state.versions, [])
        let versions = await kept(m, "main.tex")
        XCTAssertEqual(versions, [])
        XCTAssertEqual(try String(contentsOf: dir.appendingPathComponent("paper/main.tex"), encoding: .utf8), main)
    }

    /// Compare With… › An earlier time: every file as it was then reaches
    /// the command line (a fake one, which keeps what it is given).
    func testComparingWithAnEarlierTime() async throws {
        let m = try paper(["main.tex": main])
        m.updateActiveText(main + "% later\n")
        XCTAssertTrue(m.saveTex())
        let cli = dir.appendingPathComponent("flashtex")
        try """
        #!/bin/sh
        printf '%s\\n' "$@" > '\(dir.path)/args'
        while [ $# -gt 0 ]; do
          [ "$1" = --old-overlay ] && cp "$(dirname "$2")"/earlier-* '\(dir.path)/'
          shift
        done
        exit 0
        """.write(to: cli, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: cli.path)
        let state = m.compare
        state.cliOverride = cli
        state.hostOverride = cli // any executable: the fake never starts it
        state.open()
        XCTAssertNil(state.refusal)
        for _ in 0 ..< 500 where state.moments.isEmpty { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(state.moments.map(\.path), ["main.tex", "main.tex"])
        XCTAssertEqual(state.selectedMoment, state.moments.last?.id, "nothing is from before today: the first")
        state.choice = .earlier
        XCTAssertTrue(state.canStart)
        state.start()
        for _ in 0 ..< 500 where state.isRunning { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(state.phase, .same)
        let args = try String(contentsOf: dir.appendingPathComponent("args"), encoding: .utf8).split(separator: "\n").map(String.init)
        let file = dir.appendingPathComponent("paper/main.tex").path
        XCTAssertEqual(Array(args.suffix(3)), ["--", file, file])
        XCTAssertFalse(args.contains("--git"))
        XCTAssertEqual(try String(contentsOf: dir.appendingPathComponent("earlier-0"), encoding: .utf8), main)
        state.close()
    }

    /// Replace All in a file that is not open, saved moments before by
    /// another program: there is no ⌘Z, so the text it replaced stays, also
    /// after the next save.
    func testReplaceAllKeepsAClosedFilesTextSavedMomentsBefore() async throws {
        let m = try paper(["main.tex": main, "part.tex": "A part.\n"])
        let part = dir.appendingPathComponent("paper/part.tex")
        m.noteVersion(url: part, text: "A first part.\n")
        m.noteVersion(url: part, text: "A part.\n")
        let plan = try XCTUnwrap(ProjectSearch.FileEdits.make(path: "part.tex", text: "A part.\n", edits: [.init(location: 0, length: 1, text: "The")]))
        let outcome = await m.applyProjectEdits([plan], actionName: "Replace All")
        XCTAssertEqual(outcome.onDisk, ["part.tex"])
        m.noteVersion(url: part, text: "The part, saved.\n")
        let versions = await kept(m, "part.tex")
        XCTAssertEqual(versions, ["The part, saved.\n", "A part.\n", "A first part.\n"])
    }

    /// A replace in a file that is not open cannot be undone: its text from
    /// before is a version.
    func testARewriteOfAClosedFileKeepsItsTextFromBefore() async throws {
        let m = try paper(["main.tex": main, "part.tex": "A part.\n"])
        let plan = try XCTUnwrap(ProjectSearch.FileEdits.make(path: "part.tex", text: "A part.\n", edits: [.init(location: 0, length: 1, text: "The")]))
        let outcome = await m.applyProjectEdits([plan], actionName: "Replace All")
        XCTAssertEqual(outcome.onDisk, ["part.tex"])
        let versions = await kept(m, "part.tex")
        XCTAssertEqual(versions, ["The part.\n", "A part.\n"])
    }

    func testAnUnsavedDocumentHasNoHistory() {
        let m = ShellModel()
        XCTAssertNil(m.historyURL)
        m.showVersionHistory()
        XCTAssertFalse(m.versionHistory.shown)
    }
}
