import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// A saved file changed on disk (git checkout, another editor; #2597): a
/// buffer with no unsaved edits takes the disk text by itself and autosave
/// goes on; a buffer with unsaved edits gets the conflict as the editor's
/// banner (Overwrite File / Reload / Compare…), never only a footer note.
/// The direct file layer, real temp files.
@MainActor
final class DiskChangeReloadTests: XCTestCase {
    private func tempDir() throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flashtex-reload-\(UUID().uuidString)").resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        return dir
    }

    private func open(_ text: String) throws -> (ShellModel, URL) {
        let url = try tempDir().appendingPathComponent("main.tex")
        try text.write(to: url, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: direct")
        XCTAssertEqual(model.openTex(at: url), .opened)
        return (model, url)
    }

    private func disk(_ url: URL) throws -> String { try String(contentsOf: url, encoding: .utf8) }

    func testACleanBufferTakesTheDiskTextAndKeepsSaving() throws {
        let (model, url) = try open("v1\n")
        model.updateActiveText("v1 typed\n")
        XCTAssertTrue(model.saveTex(), "the buffer is saved: clean")
        XCTAssertFalse(model.isDirty)

        try "v2 from git checkout\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        XCTAssertEqual(model.activeText, "v2 from git checkout\n", "reloaded")
        XCTAssertFalse(model.isDirty)
        XCTAssertNil(model.files.conflict)
        XCTAssertNil(model.activeDiskConflict, "no banner: nothing to choose")

        // Typing goes on and reaches the disk (autosave saved nothing after the change before).
        model.updateActiveText("v2 from git checkout\nmore\n")
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(try disk(url), "v2 from git checkout\nmore\n")
    }

    func testTheEntryReloadsInPlaceWhileAnotherTabIsActive() async throws {
        let (model, url) = try open("\\documentclass{article}\n\\begin{document}\\input{part}\\end{document}\n")
        try "Part.\n".write(to: url.deletingLastPathComponent().appendingPathComponent("part.tex"), atomically: true, encoding: .utf8)
        guard case .opened = await model.project.openDocument("part.tex") else { return XCTFail("part.tex not opened") }
        _ = model.project.switchDocument(to: "part.tex")
        model.updateActiveText("Part, edited.\n") // a dirty member: untouched by the entry's reload

        let external = "\\documentclass{article}\n\\begin{document}Changed.\\input{part}\\end{document}\n"
        try external.write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        XCTAssertEqual(model.activePath, "part.tex", "the tab you were in stays active")
        XCTAssertEqual(model.activeText, "Part, edited.\n")
        XCTAssertEqual(model.entryText, external)
        XCTAssertNil(model.files.conflict)
        XCTAssertFalse(model.project.isDirty(model.project.entryPath))
    }

    func testADirtyBufferGetsTheBannerAndKeepMineResolvesIt() throws {
        let (model, url) = try open("v1\n")
        model.updateActiveText("v1 with my unsaved edits\n")
        try "v2 external\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        XCTAssertEqual(model.activeText, "v1 with my unsaved edits\n", "the unsaved edits are never replaced by themselves")
        let conflict = try XCTUnwrap(model.activeDiskConflict, "the banner shows")
        XCTAssertTrue(DiskConflictBanner.headline(conflict).contains("unsaved edits"))
        XCTAssertTrue(DiskConflictBanner.detail.contains("Autosave is paused"))
        XCTAssertFalse(model.saveTex(), "a save would overwrite the external change unasked")

        model.keepMineOnDisk()
        XCTAssertNil(model.activeDiskConflict, "resolved: the banner goes")
        XCTAssertEqual(try disk(url), "v1 with my unsaved edits\n")
        XCTAssertFalse(model.isDirty)
    }

    func testTheBannersReloadTakesTheDiskAndKeepsTheEditsRecoverable() async throws {
        let (model, url) = try open("v1\n")
        model.updateActiveText("mine\n")
        try "theirs\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        XCTAssertNotNil(model.activeDiskConflict)
        model.reloadTheirsFromDisk()
        let start = Date()
        while model.activeText != "theirs\n", Date().timeIntervalSince(start) < 5 { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(model.activeText, "theirs\n")
        XCTAssertNil(model.activeDiskConflict)
        XCTAssertEqual(model.recoverableBuffer?.text, "mine\n", "Edit > Restore Discarded Buffer")
    }
}
