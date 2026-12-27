import XCTest
import FlashTeXEditorCore
@testable import FlashTeXMac

/// A save that cannot reach the disk stays in sight and loses nothing; Save As
/// acts on the open file; the disk-conflict panel never writes on Return.
/// The direct file layer, real temp files.
@MainActor
final class SaveFailureTests: XCTestCase {
    private var root = URL(fileURLWithPath: "/")
    private var main: URL { root.appendingPathComponent("main.tex") }
    private let source = "\\begin{document}\\input{ch/one}\\end{document}\n"

    override func setUp() async throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("flashtex-savefail-\(UUID().uuidString)").resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: root.appendingPathComponent("ch"), withIntermediateDirectories: true)
        try source.write(to: main, atomically: true, encoding: .utf8)
        try "One.\n".write(to: root.appendingPathComponent("ch/one.tex"), atomically: true, encoding: .utf8)
    }

    override func tearDown() async throws {
        writable(root, true)
        writable(root.appendingPathComponent("ch"), true)
        try? FileManager.default.removeItem(at: root)
    }

    private func writable(_ folder: URL, _ yes: Bool) { chmod(folder.path, yes ? 0o755 : 0o555) }
    private func disk(_ path: String) throws -> String { try String(contentsOf: root.appendingPathComponent(path), encoding: .utf8) }

    private func open(chapter: Bool = false) async throws -> ShellModel {
        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: direct")
        XCTAssertEqual(model.openTex(at: main), .opened)
        if chapter {
            _ = await model.project.openDocument("ch/one.tex")
            model.project.switchDocument(to: "ch/one.tex")
        }
        return model
    }

    func testAFailedSaveStaysInSightUntilTheTextIsSaved() async throws {
        let model = try await open()
        writable(root, false)
        model.updateActiveText(source + "% mine\n")
        XCTAssertFalse(model.saveTex())
        model.flushChrome()
        XCTAssertEqual(model.unsavedAfterFailure.map(\.path), ["main.tex"])
        XCTAssertEqual(model.unsavedAfterFailure.first?.why, "You don't have permission to change it or its folder.")
        XCTAssertEqual(try disk("main.tex"), source, "the file is as it was")
        XCTAssertEqual(model.activeText, source + "% mine\n", "the edits are kept")
        await model.files.refreshLocks(of: [main])
        XCTAssertEqual(model.files.locks[main], "its folder can't be changed")

        writable(root, true)
        model.retrySave("main.tex")
        model.flushChrome()
        XCTAssertTrue(model.unsavedAfterFailure.isEmpty, "saved: the banner goes")
        XCTAssertEqual(try disk("main.tex"), source + "% mine\n")
        await model.files.refreshLocks(of: [main])
        XCTAssertNil(model.files.locks[main])
    }

    func testAChaptersFailedSaveShowsWhileTheMainFileIsActive() async throws {
        let model = try await open(chapter: true)
        writable(root.appendingPathComponent("ch"), false)
        model.updateActiveText("One, edited.\n")
        guard case .failed = model.project.saveDocumentNow("ch/one.tex") else { return XCTFail(model.project.status) }
        model.project.switchDocument(to: "main.tex")
        model.flushChrome()
        XCTAssertEqual(model.unsavedAfterFailure.map(\.path), ["ch/one.tex"])
        XCTAssertEqual(SaveFailureBanner.headline(["main.tex", "ch/one.tex"]), "main.tex and one.tex are not saved.")
    }

    func testALockedFileIsShownAsLocked() throws {
        XCTAssertNil(SaveFailure.lock(main))
        XCTAssertEqual(chflags(main.path, UInt32(UF_IMMUTABLE)), 0)
        defer { chflags(main.path, 0) }
        XCTAssertEqual(SaveFailure.lock(main), "the file is locked")
    }

    func testSaveAsOnAChapterFollowsTheNewFileAndLeavesTheOldOne() async throws {
        let model = try await open(chapter: true)
        model.updateActiveText("One, rewritten.\n")
        XCTAssertTrue(model.saveMemberAs("ch/one.tex", to: root.appendingPathComponent("ch/one-b.tex")), model.captureNote ?? "")
        XCTAssertEqual(try disk("ch/one-b.tex"), "One, rewritten.\n")
        XCTAssertEqual(try disk("ch/one.tex"), "One.\n", "the old file keeps what was saved in it")
        XCTAssertEqual(try disk("main.tex"), source)
        XCTAssertEqual(model.activePath, "ch/one-b.tex")
        XCTAssertFalse(model.project.isDirty("ch/one-b.tex"))

        model.updateActiveText("One, again.\n")
        guard case .saved = model.project.saveDocumentNow("ch/one-b.tex") else { return XCTFail(model.project.status) }
        XCTAssertEqual(try disk("ch/one-b.tex"), "One, again.\n")
        XCTAssertEqual(try disk("ch/one.tex"), "One.\n")
    }

    func testSaveAsThatCannotWriteOrWouldReplaceAnOpenFileChangesNothing() async throws {
        let model = try await open(chapter: true)
        model.updateActiveText("One, rewritten.\n")
        XCTAssertFalse(model.saveMemberAs("ch/one.tex", to: main), "main.tex is open")
        XCTAssertEqual(try disk("main.tex"), source)

        let shut = root.appendingPathComponent("shut")
        try FileManager.default.createDirectory(at: shut, withIntermediateDirectories: true)
        writable(shut, false)
        defer { writable(shut, true) }
        XCTAssertFalse(model.saveMemberAs("ch/one.tex", to: shut.appendingPathComponent("two.tex")))
        XCTAssertEqual(model.activePath, "ch/one.tex")
        XCTAssertEqual(model.activeText, "One, rewritten.\n")
        XCTAssertTrue(model.project.isDirty("ch/one.tex"), "still unsaved")
        XCTAssertEqual(try disk("ch/one.tex"), "One.\n")
    }

    func testSaveAsOutsideTheProjectIsACopy() async throws {
        let model = try await open(chapter: true)
        let other = FileManager.default.temporaryDirectory.appendingPathComponent("flashtex-savefail-\(UUID().uuidString)").resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: other, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: other) }
        model.updateActiveText("One, copied.\n")
        XCTAssertTrue(model.saveMemberAs("ch/one.tex", to: other.appendingPathComponent("one.tex")), model.captureNote ?? "")
        XCTAssertEqual(try String(contentsOf: other.appendingPathComponent("one.tex"), encoding: .utf8), "One, copied.\n")
        XCTAssertEqual(model.activePath, "ch/one.tex")
        XCTAssertTrue(model.project.isDirty("ch/one.tex"), "the chapter itself is not saved yet")
    }

    func testReturnInTheConflictPanelKeepsEditing() {
        let conflict = DocumentConflict(url: main, kind: .modifiedExternally, ours: nil, theirs: nil, size: nil, mtimeUnixMs: nil, viaHelper: false)
        let alert = ConflictPanel.alert(conflict, mine: "a\n", disk: "b\n", reloadNote: "")
        XCTAssertEqual(alert.buttons.map(\.title), ["Keep Editing", "Reload", "Keep Mine"])
        XCTAssertEqual(alert.buttons.map { $0.keyEquivalent == "\r" }, [true, false, false])
        XCTAssertNotNil(alert.accessoryView)
        XCTAssertFalse(ConflictPanel.alert(conflict, mine: "a\n", disk: nil, reloadNote: "").buttons[1].isEnabled, "nothing to reload")
    }

    func testBothVersionsAreLinedUp() {
        let same = (1 ... 9).map { "line \($0)" }
        let mine = (same + ["mine", "extra", "end"]).joined(separator: "\n"), disk = (same + ["theirs", "end"]).joined(separator: "\n")
        let lines = ComparedTexts.pair(VersionHistory.rows(old: mine, new: disk))
        XCTAssertEqual(lines.map(\.skipped), [6, nil, nil, nil, nil, nil, nil])
        XCTAssertEqual(lines.map { $0.left?.text }, [nil, "line 7", "line 8", "line 9", "mine", "extra", "end"])
        XCTAssertEqual(lines.map { $0.right?.text }, [nil, "line 7", "line 8", "line 9", "theirs", nil, "end"])
        XCTAssertEqual(lines.map { $0.left?.line }, [nil, 7, 8, 9, 10, 11, 12])
        XCTAssertEqual(lines.map { $0.right?.line }, [nil, 7, 8, 9, 10, nil, 11])
    }
}
