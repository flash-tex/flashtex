import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// The shell's file layer (`DocumentFiles.swift`) over the rooted
/// `flashtex-project-files` helper (`crates/project-files`), its direct
/// Foundation fallback, and the lost/late-reply paths through
/// `Fixtures/fake_project_files.py` (a Python double, not the Rust helper).
///
/// Real-helper tests need the binary: `FLASHTEX_PROJECT_FILES` or
/// `crates/project-files/target/{release,debug}/flashtex-project-files`
/// (`cargo build --release --manifest-path crates/project-files/Cargo.toml`);
/// they are skipped otherwise, never silently passed.
@MainActor
final class DocumentFilesTests: XCTestCase {
    static let python = URL(fileURLWithPath: "/usr/bin/python3")
    static let fakeHelper = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().appendingPathComponent("Fixtures/fake_project_files.py")
    static var repoRoot: URL {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { url.deleteLastPathComponent() }
        return url
    }
    static var realHelper: URL? {
        let fm = FileManager.default
        if let env = ProcessInfo.processInfo.environment["FLASHTEX_PROJECT_FILES"], fm.isExecutableFile(atPath: env) {
            return URL(fileURLWithPath: env)
        }
        for profile in ["release", "debug"] {
            let url = repoRoot.appendingPathComponent("crates/project-files/target/\(profile)/flashtex-project-files")
            if fm.isExecutableFile(atPath: url.path) { return url }
        }
        return nil
    }

    private func requireRealHelper() throws -> URL {
        guard let url = Self.realHelper else {
            throw XCTSkip("build crates/project-files (cargo build --release) or set FLASHTEX_PROJECT_FILES")
        }
        return url
    }

    private func tempDir(_ tag: String) throws -> URL {
        // Resolved so the helper's root (its own directory walk) equals what the shell derives.
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flashtex-files-\(tag)-\(UUID().uuidString)")
            .resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        return dir
    }

    /// The app's own `helperTimeout`, for the steps that expect a prompt answer. The short limits
    /// below are for the replies the fakes hold back: under one of those, a step that also starts
    /// a new helper process fails wherever that start alone takes longer (a loaded runner).
    private static let promptHelperTimeout: TimeInterval = 10

    private func fake(_ flags: [String]) -> DocumentFilesState.HelperPolicy {
        .executable(Self.python, arguments: [Self.fakeHelper.path] + flags)
    }

    private func disk(_ url: URL) throws -> String { try String(contentsOf: url, encoding: .utf8) }

    private func pump(_ seconds: TimeInterval) async throws {
        try await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
    }

    private struct WaitTimedOut: Error {}

    /// Waits for an observable condition rather than a fixed sleep: a reply the
    /// helper delays by wall-clock time arrives whenever a loaded machine gets
    /// round to it, so any fixed wait is either flaky or needlessly slow (GH-800;
    /// widening it is worse, because a wider window lets *extra* helper round
    /// trips through). The usual bounded wait of these suites
    /// (GH-799/809): the bound fails and throws, so the test stops here instead
    /// of cascading into follow-on failures.
    private func waitUntil(_ what: String, timeout: TimeInterval = 30, state: () -> String = { "" },
                           file: StaticString = #filePath, line: UInt = #line, _ cond: () -> Bool) async throws {
        let start = Date()
        while !cond() {
            let waited = Date().timeIntervalSince(start)
            if waited > timeout {
                XCTFail("timed out after \(String(format: "%.1f", waited)) s waiting for \(what); \(state())", file: file, line: line)
                throw WaitTimedOut()
            }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    // MARK: rooted helper

    /// #2761: a member in a subfolder is served by the helper bound at the
    /// project root, under its relative path; a file outside the project (or
    /// reached through a symlinked folder) keeps its own folder.
    func testTheHelperBindsAtTheProjectRootForMembersInSubfolders() throws {
        let dir = try tempDir("binding")
        let sub = dir.appendingPathComponent("book/real-numbers")
        try FileManager.default.createDirectory(at: sub, withIntermediateDirectories: true)
        let member = sub.appendingPathComponent("q.tex")
        XCTAssertEqual(DocumentFilesState.binding(for: member, projectRoot: dir).root.path, dir.path)
        XCTAssertEqual(DocumentFilesState.binding(for: member, projectRoot: dir).path, "book/real-numbers/q.tex")
        XCTAssertEqual(DocumentFilesState.binding(for: dir.appendingPathComponent("main.tex"), projectRoot: dir).path, "main.tex")
        XCTAssertEqual(DocumentFilesState.binding(for: member, projectRoot: nil).root.path, sub.path, "no project: the file's folder")
        let elsewhere = try tempDir("binding-other").appendingPathComponent("x.tex")
        XCTAssertEqual(DocumentFilesState.binding(for: elsewhere, projectRoot: dir).path, "x.tex")
        XCTAssertEqual(DocumentFilesState.binding(for: dir.appendingPathComponent("bookish.tex"), projectRoot: dir.appendingPathComponent("book")).path, "bookish.tex",
                       "a sibling folder sharing the prefix is not inside")
        let outside = try tempDir("binding-linked")
        try FileManager.default.createSymbolicLink(at: dir.appendingPathComponent("linked"), withDestinationURL: outside)
        let linked = DocumentFilesState.binding(for: dir.appendingPathComponent("linked/y.tex"), projectRoot: dir)
        XCTAssertEqual(linked.root.path, outside.path, "through a symlinked folder: its own folder, as before")
        XCTAssertEqual(linked.path, "y.tex")
    }

    /// #2761 with the real helper: saving members in two subfolders keeps one
    /// helper at the project root and leaves no `.flashtex` in the subfolders.
    func testSavingMembersInSubfoldersKeepsOneHelperAtTheRoot() async throws {
        let helper = try requireRealHelper()
        let dir = try tempDir("member-root")
        for f in ["a", "b"] { try FileManager.default.createDirectory(at: dir.appendingPathComponent(f), withIntermediateDirectories: true) }
        try "\\documentclass{article}\n\\begin{document}\n\\input{a/one}\n\\input{b/two}\n\\end{document}\n"
            .write(to: dir.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "One.\n".write(to: dir.appendingPathComponent("a/one.tex"), atomically: true, encoding: .utf8)
        try "Two.\n".write(to: dir.appendingPathComponent("b/two.tex"), atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = .executable(helper, arguments: [])
        XCTAssertEqual(model.openTex(at: dir.appendingPathComponent("main.tex")), .opened)
        let p = model.project
        _ = await p.openDiscoveredIncludes()
        for (path, text) in [("a/one.tex", "One, edited.\n"), ("b/two.tex", "Two, edited.\n"), ("a/one.tex", "One, again.\n")] {
            p.switchDocument(to: path)
            model.updateActiveText(text)
            guard case .saved = p.saveDocumentNow(path) else { return XCTFail("save \(path): \(p.status)") }
            XCTAssertEqual(try disk(dir.appendingPathComponent(path)), text)
        }
        XCTAssertEqual(model.files.helperRoot?.path, dir.path)
        XCTAssertEqual(model.files.helperRestarts, 0, "one helper for the project")
        for f in ["a", "b"] {
            XCTAssertFalse(FileManager.default.fileExists(atPath: dir.appendingPathComponent("\(f)/.flashtex").path), "no lock folder in \(f)/")
        }
    }

    func testHelperSaveRefusesExternalChangesUntilOverwriteOrReload() throws {
        let helper = try requireRealHelper()
        let dir = try tempDir("conflict")
        let url = dir.appendingPathComponent("paper.tex")
        try "Version 1\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = .executable(helper, arguments: [])
        XCTAssertEqual(model.openTex(at: url), .opened)
        XCTAssertEqual(model.files.backend, .helper(helper))
        XCTAssertEqual(model.files.helperRoot?.path, dir.path)
        XCTAssertTrue(model.files.helperRunning)
        XCTAssertFalse(model.isDirty)

        // Ordinary save: compare-and-replace against the opened baseline.
        model.updateActiveText("Version 2 (editor)\n")
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(try disk(url), "Version 2 (editor)\n")
        XCTAssertFalse(model.isDirty)
        XCTAssertNil(model.files.conflict)
        XCTAssertTrue(model.files.status.contains("rooted helper"), model.files.status)

        // Someone else writes the file; our next save must not clobber it.
        try "Version 3 (external)\n".write(to: url, atomically: true, encoding: .utf8)
        model.updateActiveText("Version 2b (editor, unsaved)\n")
        XCTAssertFalse(model.saveTex())
        let conflict = try XCTUnwrap(model.files.conflict)
        XCTAssertEqual(conflict.kind, .modifiedExternally)
        XCTAssertEqual(conflict.url, url)
        XCTAssertTrue(conflict.viaHelper)
        XCTAssertEqual(conflict.ours, SourceDigest.sha256Hex("Version 2 (editor)\n"))
        XCTAssertEqual(conflict.theirs, SourceDigest.sha256Hex("Version 3 (external)\n"))
        XCTAssertEqual(try disk(url), "Version 3 (external)\n", "nothing written")
        XCTAssertEqual(model.activeText, "Version 2b (editor, unsaved)\n", "buffer kept")
        XCTAssertTrue(model.isDirty)
        XCTAssertTrue(model.captureNote?.contains("modified on disk") == true, model.captureNote ?? "")
        XCTAssertEqual(model.checkDiskStatus(), .modified)

        // Explicit decision 1: overwrite.
        XCTAssertTrue(model.overwriteOnDisk())
        XCTAssertEqual(try disk(url), "Version 2b (editor, unsaved)\n")
        XCTAssertFalse(model.isDirty)
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(model.checkDiskStatus(), .unchanged)

        // A clean buffer takes an external change noticed by a status check
        // (before any save was attempted) by itself: no conflict (#2597).
        try "Version 4 (external)\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(model.activeText, "Version 4 (external)\n")
        XCTAssertNil(model.files.conflict)
        XCTAssertFalse(model.isDirty)

        // A dirty buffer is never reloaded over without an explicit discard,
        // and the discarded text stays recoverable.
        model.updateActiveText("Version 4b (editor)\n")
        try "Version 5 (external)\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertFalse(model.saveTex())
        XCTAssertEqual(model.reloadFromDisk(), .blockedByUnsavedEdits)
        XCTAssertEqual(model.activeText, "Version 4b (editor)\n")
        XCTAssertEqual(model.reloadFromDisk(dirty: .discard), .opened)
        XCTAssertEqual(model.activeText, "Version 5 (external)\n")
        XCTAssertEqual(model.recoverableBuffer, .init(url: url, text: "Version 4b (editor)\n"))

        // Deleted underneath us: nothing can be overwritten, so Save recreates
        // the file (the helper's `deleted_externally` refusal is answered with
        // an expected-new-file save, which still refuses if a file appeared).
        try FileManager.default.removeItem(at: url)
        XCTAssertEqual(model.checkDiskStatus(), .deleted)
        XCTAssertNil(model.files.conflict, "deletion is a notice, not a blocking conflict")
        XCTAssertTrue(model.captureNote?.contains("deleted on disk") == true, model.captureNote ?? "")
        model.updateActiveText("Version 6 (editor)\n")
        XCTAssertTrue(model.saveTex())
        XCTAssertTrue(model.captureNote?.contains("recreated") == true, model.captureNote ?? "")
        XCTAssertEqual(try disk(url), "Version 6 (editor)\n")
        XCTAssertFalse(model.isDirty)
        XCTAssertNil(model.files.conflict)

        // A buffer that was never on disk (its file vanished before restore)
        // must not clobber a file that appears at its path.
        model.updateActiveText("Version 7 (editor)\n")
        let other = dir.appendingPathComponent("other.tex")
        try "other\n".write(to: other, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.openTex(at: other, dirty: .discard), .opened)
        try FileManager.default.removeItem(at: url)
        XCTAssertTrue(model.restoreDiscardedBuffer())
        XCTAssertNil(model.savedText, "no file on disk: the next save expects a new file")
        try "Version 8 (external, appeared)\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.checkDiskStatus(), .created)
        XCTAssertEqual(model.files.conflict?.kind, .alreadyExists)
        XCTAssertFalse(model.saveTex())
        XCTAssertEqual(model.files.conflict?.kind, .alreadyExists)
        XCTAssertEqual(try disk(url), "Version 8 (external, appeared)\n", "nothing written")
        XCTAssertEqual(model.activeText, "Version 7 (editor)\n")
        XCTAssertTrue(model.overwriteOnDisk())
        XCTAssertEqual(try disk(url), "Version 7 (editor)\n")
        XCTAssertEqual(model.files.helperRestarts, 0, "one helper served every operation on this root")
    }

    // MARK: no leaked helper (#687: the harness spawned one per test and never reaped it)

    /// A client dropped without an explicit `terminate()`/`detachHelper()` call
    /// (every real-helper test above does this by the time it returns) must
    /// still have its helper process killed and reaped -- not left running
    /// until the whole test binary exits. Regression guard for #687.
    func testDroppedClientKillsAndReapsItsHelperWithoutExplicitTeardown() async throws {
        let helper = try requireRealHelper()

        // Only this test process's own children: a machine-wide count also saw
        // helpers of other test runs and lanes come and go mid-test (6 against
        // an expected 5 at load 138).
        func liveHelperCount() -> Int {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: "/bin/sh")
            p.arguments = ["-c", "ps -ax -o ppid=,command= | awk '$1 == \(ProcessInfo.processInfo.processIdentifier)' | grep -c '[f]lashtex-project-files'"]
            let pipe = Pipe()
            p.standardOutput = pipe
            try? p.run()
            p.waitUntilExit()
            let data = pipe.fileHandleForReading.readDataToEndOfFile()
            return Int(String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)) ?? -1
        }

        let before = liveHelperCount()
        var clients: [ProjectFilesClient] = []
        for i in 0..<5 {
            let dir = try tempDir("no-leak-\(i)")
            let c = try ProjectFilesClient(executable: helper, root: dir)
            _ = try await c.ping() // prove it is really up before counting on it
            clients.append(c)
        }
        XCTAssertEqual(liveHelperCount(), before + 5, "5 helpers should be live while the clients are held")

        clients.removeAll() // no terminate()/detachHelper() -- exactly what the tests above do at return

        // Deinit's terminate() call is synchronous, but the child's own exit and
        // this process's reap of it are not instantaneous; poll briefly rather
        // than assume zero latency.
        let deadline = Date().addingTimeInterval(5)
        while liveHelperCount() > before, Date() < deadline {
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        XCTAssertEqual(liveHelperCount(), before, "helpers must be killed and reaped when the client is deallocated, with no explicit teardown")
    }

    func testHelperRefusesSymlinksAndNeverWritesOutsideTheRoot() throws {
        let helper = try requireRealHelper()
        let outside = try tempDir("outside")
        let dir = try tempDir("root")
        let target = outside.appendingPathComponent("secret.tex")
        try "outside original\n".write(to: target, atomically: true, encoding: .utf8)
        let link = dir.appendingPathComponent("link.tex")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: target)

        let model = ShellModel()
        model.files.policy = .executable(helper, arguments: [])
        // Opening through a symlink is refused (the helper reads with O_NOFOLLOW).
        XCTAssertEqual(model.openTex(at: link), .readFailed)
        XCTAssertTrue(model.captureNote?.contains("SymlinkComponent") == true, model.captureNote ?? "")

        // A file that becomes a symlink after it was opened: the save is refused,
        // the outside file is untouched, and the buffer stays dirty.
        let real = dir.appendingPathComponent("real.tex")
        try "real\n".write(to: real, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.openTex(at: real), .opened)
        try FileManager.default.removeItem(at: real)
        try FileManager.default.createSymbolicLink(at: real, withDestinationURL: target)
        model.updateActiveText("real edited\n")
        XCTAssertFalse(model.saveTex())
        XCTAssertTrue(model.captureNote?.contains("SymlinkComponent") == true, model.captureNote ?? "")
        XCTAssertEqual(try disk(target), "outside original\n")
        XCTAssertTrue(model.isDirty)
        XCTAssertEqual(model.activeText, "real edited\n")
        XCTAssertFalse(model.overwriteOnDisk(), "force never follows a symlink either")
        XCTAssertEqual(try disk(target), "outside original\n")
    }

    // MARK: direct fallback

    func testDirectFallbackIsReportedAndStillDetectsConflicts() throws {
        let dir = try tempDir("direct")
        let url = dir.appendingPathComponent("paper.tex")
        try "one\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: url), .opened)
        XCTAssertEqual(model.files.backend, .direct(reason: "test: no helper binary"))
        XCTAssertFalse(model.files.helperRunning)
        model.updateActiveText("two\n")
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(try disk(url), "two\n")
        XCTAssertTrue(model.files.status.contains("directly") && model.files.status.contains("best-effort"), model.files.status)

        try "three (external)\n".write(to: url, atomically: true, encoding: .utf8)
        model.updateActiveText("two-b\n")
        XCTAssertFalse(model.saveTex())
        let conflict = try XCTUnwrap(model.files.conflict)
        XCTAssertEqual(conflict.kind, .modifiedExternally)
        XCTAssertFalse(conflict.viaHelper)
        XCTAssertTrue(conflict.summary.contains("best-effort"), conflict.summary)
        XCTAssertEqual(try disk(url), "three (external)\n")
        XCTAssertTrue(model.isDirty)
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        XCTAssertTrue(model.overwriteOnDisk())
        XCTAssertEqual(try disk(url), "two-b\n")
        XCTAssertNil(model.files.conflict)

        try FileManager.default.removeItem(at: url)
        model.updateActiveText("four\n")
        XCTAssertEqual(model.checkDiskStatus(), .deleted)
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(model.reloadFromDisk(dirty: .discard), .readFailed, "nothing on disk to reload")
        XCTAssertEqual(model.activeText, "four\n", "failed reload leaves the buffer alone")
        XCTAssertNil(model.recoverableBuffer)
        XCTAssertTrue(model.saveTex(), "recreated")
        XCTAssertEqual(try disk(url), "four\n")
        XCTAssertTrue(model.captureNote?.contains("recreated") == true, model.captureNote ?? "")
    }

    // MARK: fixtures never inherit a real document's identity (#72)

    /// A fixture loaded over an opened file must never let Save write
    /// fixture content over a real file: `loadFixtures` detaches `documentURL`
    /// (and `savedText`) the moment a fixture replaces the project, so a later
    /// `saveTex()` falls back to Save As instead of overwriting the old file.
    func testLoadFixturesDetachesRealDocumentIdentity() throws {
        let dir = try tempDir("fixture-detach")
        let url = dir.appendingPathComponent("main.tex")
        let original = "\\begin{document}\nReal content, not a fixture.\n\\end{document}\n"
        try original.write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: url), .opened)
        XCTAssertEqual(model.documentURL, url)
        XCTAssertFalse(model.isDirty)

        let samples = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Samples")
        model.loadFixtures(request: samples.appendingPathComponent("multipage-request.json"),
                            result: samples.appendingPathComponent("multipage-result.json"))
        XCTAssertNil(model.loadError, model.loadError ?? "")

        XCTAssertNil(model.documentURL, "loading a fixture must detach the real document's URL")
        XCTAssertNil(model.savedText, "loading a fixture must clear the real document's saved baseline")
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(try disk(url), original, "loading a fixture never touches the real file on disk")
    }

    // MARK: the entry document keeps the opened file's real name

    /// Opening a file not named `main.tex` must not read as `main.tex`:
    /// the entry document (and so the compile request's `entry_path`, every
    /// tab/diagnostic path, and the helper's rooted project) carries the
    /// opened file's actual name. Restoring a discarded buffer keeps its
    /// name too.
    func testOpenedFileKeepsItsRealNameAsTheEntryDocument() throws {
        let dir = try tempDir("entry-name")
        let url = dir.appendingPathComponent("paper.tex")
        try "Hello\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: url), .opened)
        XCTAssertEqual(model.activePath, "paper.tex")
        XCTAssertEqual(model.documents.map(\.path), ["paper.tex"])
        XCTAssertEqual(model.project.entryPath, "paper.tex", "the compile request's entry_path uses the real name")

        // A discarded buffer restored later comes back under its own name.
        model.updateActiveText("Hello edited\n")
        let other = dir.appendingPathComponent("other.tex")
        try "Other\n".write(to: other, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.openTex(at: other, dirty: .discard), .opened)
        XCTAssertEqual(model.activePath, "other.tex")
        XCTAssertTrue(model.restoreDiscardedBuffer())
        XCTAssertEqual(model.activePath, "paper.tex")
        XCTAssertEqual(model.activeText, "Hello edited\n")
    }

    /// A UTF-8 file that starts with a byte-order mark: opened, it is
    /// unchanged on disk (not "modified externally"), and it saves.
    func testUTF8FileWithAByteOrderMarkIsUnchangedAndSaves() throws {
        let dir = try tempDir("bom")
        let url = dir.appendingPathComponent("paper.tex")
        try (Data([0xEF, 0xBB, 0xBF]) + Data("Hello\n".utf8)).write(to: url)
        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: url), .opened)
        XCTAssertEqual(model.checkDiskStatus(), .unchanged, "the file as opened")
        XCTAssertNil(model.files.conflict)
        model.updateActiveText(model.activeText + "More.\n")
        XCTAssertTrue(model.saveTex(), model.captureNote ?? "")
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(model.checkDiskStatus(), .unchanged, "after its own save")
    }

    /// A discarded buffer restored after its file vanished has no file on
    /// disk holding it: it is unsaved, so quitting asks, autosave writes it
    /// (recreating the file) and opening another file asks again. It read as
    /// clean before (no saved text and a file URL), and ⌘Q dropped it.
    func testRestoredBufferWhoseFileVanishedIsUnsaved() throws {
        let dir = try tempDir("restore-vanished")
        let url = dir.appendingPathComponent("paper.tex")
        try "Hello\n".write(to: url, atomically: true, encoding: .utf8)
        let other = dir.appendingPathComponent("other.tex")
        try "Other\n".write(to: other, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.updateActiveText("Hello edited\n")
        XCTAssertEqual(model.openTex(at: other, dirty: .discard), .opened)
        try FileManager.default.removeItem(at: url)
        XCTAssertTrue(model.restoreDiscardedBuffer())
        XCTAssertEqual(model.activeText, "Hello edited\n")
        XCTAssertNil(model.savedText)
        XCTAssertTrue(model.isDirty, "no file holds the restored text")
        XCTAssertTrue(model.project.isDirty(model.project.entryPath))
        XCTAssertTrue(model.project.anyDirty, "the quit flow asks before dropping it")
        XCTAssertTrue(model.hasUnsavedDocuments)
        XCTAssertTrue(model.saveTex(), "Save recreates the file")
        XCTAssertEqual(try disk(url), "Hello edited\n")
        XCTAssertFalse(model.isDirty)
    }

    // MARK: lost and late replies (fake helper)

    func testHangingHelperKeepsTheDirtyBufferAndIsRestartedNextTime() throws {
        let dir = try tempDir("hang")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = fake([])
        XCTAssertEqual(model.openTex(at: url), .opened)
        XCTAssertEqual(model.files.backend, .helper(Self.python))
        model.files.helperTimeout = 0.5
        model.updateActiveText("edited\n")

        // The helper reads the save request and never answers.
        model.files.policy = fake(["--mode", "hang"])
        let started = Date()
        XCTAssertFalse(model.saveTex())
        // Bounded by the 0.5 s deadline plus a Python spawn, which a loaded
        // runner can stretch by seconds; a missing deadline would hang forever.
        XCTAssertLessThan(Date().timeIntervalSince(started), 15, "bounded wait")
        XCTAssertTrue(model.isDirty)
        XCTAssertEqual(model.activeText, "edited\n")
        XCTAssertEqual(try disk(url), "base\n")
        XCTAssertTrue(model.captureNote?.contains("has not confirmed the save") == true, model.captureNote ?? "")
        XCTAssertTrue(model.files.status.contains("did not confirm"), model.files.status)
        XCTAssertNil(model.files.conflict, "a lost reply is not a conflict")
        XCTAssertEqual(model.files.helperRestarts, 1, "switching to the hanging fake restarted the helper")

        // Same fake, next request: the stuck process is replaced rather than queued behind.
        XCTAssertFalse(model.saveTex())
        XCTAssertEqual(model.files.helperRestarts, 2)
        XCTAssertTrue(model.isDirty)

        // A responsive helper then saves the still-dirty buffer.
        model.files.policy = fake([])
        model.files.helperTimeout = Self.promptHelperTimeout
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(try disk(url), "edited\n")
        XCTAssertFalse(model.isDirty)
        XCTAssertEqual(model.files.helperRestarts, 3)
    }

    func testHelperExitingMidRequestKeepsTheDirtyBuffer() async throws {
        let dir = try tempDir("exit")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = fake([])
        // A deadline far beyond any spawn delay, so "at once" stays
        // distinguishable from "at the deadline" on a loaded runner.
        model.files.helperTimeout = 30
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.updateActiveText("edited\n")

        model.files.policy = fake(["--mode", "exit", "--exit", "7"])
        let started = Date()
        XCTAssertFalse(model.saveTex())
        XCTAssertLessThan(Date().timeIntervalSince(started), 15, "an exit fails the request at once, not at the 30 s deadline")
        XCTAssertTrue(model.isDirty)
        XCTAssertEqual(model.activeText, "edited\n")
        XCTAssertEqual(try disk(url), "base\n")
        XCTAssertTrue(model.captureNote?.contains("exited (7)") == true, model.captureNote ?? "")
        try await pump(0.3)
        XCTAssertEqual(model.files.helperExits, 1)
        XCTAssertFalse(model.files.helperRunning)

        // Reads fail the same honest way; the buffer is untouched.
        XCTAssertEqual(model.openTex(at: url, dirty: .discard), .readFailed)
        XCTAssertEqual(model.activeText, "edited\n")
        XCTAssertNil(model.recoverableBuffer, "a failed open does not consume the discard decision")

        model.files.policy = fake([])
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(try disk(url), "edited\n")
        XCTAssertFalse(model.isDirty)
    }

    /// Autosave never restarts the helper under a save still unanswered: a
    /// restart (the helper is rebound when requests are outstanding) dropped
    /// the late receipt, so the user's own write later read as "modified on
    /// disk". The pass is deferred instead and runs once the reply landed.
    func testAutosaveWaitsForAnUnansweredSaveInsteadOfRestartingTheHelper() async throws {
        let dir = try tempDir("autosave-busy")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        let autosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = true
        defer { EditorPreferences.shared.autosave = autosave }

        let model = ShellModel()
        model.files.policy = fake([])
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.files.helperTimeout = 0.4
        model.documentWatcher.stop() // as in the late-receipt test: the watcher is not what this pins
        model.files.policy = fake(["--mode", "late", "--delay", "1.2"])

        model.updateActiveText("first\n")
        model.flushPendingAutosave() // times out: the reply is outstanding
        XCTAssertTrue(model.files.helperBusy)
        let restarts = model.files.helperRestarts // (the policy change above restarted it once)
        model.updateActiveText("second\n")
        model.flushPendingAutosave() // the helper is busy: deferred, not restarted
        XCTAssertEqual(model.files.helperRestarts, restarts, "no restart under an unanswered save")
        try await waitUntil("the late receipt for 'first' to be reconciled",
                            state: { "savedText=\(model.savedText ?? "nil") late=\(model.files.lateReplies) restarts=\(model.files.helperRestarts)" }) {
            model.savedText == "first\n"
        }
        XCTAssertNil(model.files.conflict)
        // The deferred pass runs now and is no conflict: its expectation is the reconciled text.
        model.files.policy = fake([])
        model.files.helperTimeout = Self.promptHelperTimeout
        model.flushPendingAutosave()
        XCTAssertNil(model.files.conflict, model.captureNote ?? "")
        XCTAssertEqual(try disk(url), "second\n")
        XCTAssertFalse(model.isDirty)
    }

    /// The same deferral with no quiet time (`FLASHTEX_AUTOSAVE_MS=0`, the
    /// synchronous setting): the deferred pass is re-armed on a timer. It
    /// went through `scheduleAutosave()`, which performs the pass at once at
    /// 0, so the busy helper deferred it again, recursively, on the main
    /// thread, until the stack overflowed (the test process crashes there).
    func testAutosaveDeferralWithNoQuietTimeIsATimerNotRecursion() async throws {
        let dir = try tempDir("autosave-busy-zero")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        let autosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = true
        defer { EditorPreferences.shared.autosave = autosave }

        let model = ShellModel()
        model.files.policy = fake([])
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.files.helperTimeout = 0.4
        model.documentWatcher.stop()
        model.files.policy = fake(["--mode", "late", "--delay", "1.2"])
        model.autosaveSuppressed = false // the live path, as in the app
        model.autosaveDelay = 0          // FLASHTEX_AUTOSAVE_MS=0
        model.autosaveRetryDelay = 600   // the retry stays armed for the test to run by hand

        model.updateActiveText("first\n") // saved at once; times out: the reply is outstanding
        XCTAssertTrue(model.files.helperBusy)
        let restarts = model.files.helperRestarts
        model.updateActiveText("second\n") // the helper is busy: deferred to a timer, and this returns
        XCTAssertTrue(model.autosavePending, "the deferred pass is armed again")
        XCTAssertEqual(model.files.helperRestarts, restarts, "no restart under an unanswered save")
        try await waitUntil("the late receipt for 'first' to be reconciled",
                            state: { "savedText=\(model.savedText ?? "nil") late=\(model.files.lateReplies)" }) {
            model.savedText == "first\n"
        }
        model.files.policy = fake([])
        model.files.helperTimeout = Self.promptHelperTimeout
        model.flushPendingAutosave() // the armed retry, now
        XCTAssertNil(model.files.conflict, model.captureNote ?? "")
        XCTAssertEqual(try disk(url), "second\n")
        XCTAssertFalse(model.isDirty)
    }

    /// A deferral that ended without a pass going ahead (here: the retry ran
    /// with autosave switched off) leaves no start behind. Before, the start
    /// was cleared only when a pass saved, so the next busy spell measured
    /// from it, counted as past the limit at once, and restarted the helper
    /// under an unanswered save: the late receipt was dropped (S-REVIEW
    /// MINOR on #2443).
    func testADeferralThatEndedLeavesNoStartBehind() async throws {
        let dir = try tempDir("autosave-busy-stale")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        let autosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = true
        defer { EditorPreferences.shared.autosave = autosave }

        let model = ShellModel()
        model.files.policy = fake([])
        // The retry stays armed for the test to run by hand, as in the test above. Left at
        // 0.25 s it fired on its own (`swift test` runs the live timers) 1 s into the new
        // deferral, which is the restart a helper that never answers is owed, so the
        // 4 s late receipt was dropped every run.
        model.autosaveRetryDelay = 600
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.files.helperTimeout = 0.4 // the restart limit is max(2 x 0.4, 1) = 1 s
        model.documentWatcher.stop()
        model.files.policy = fake(["--mode", "late", "--delay", "4"])

        model.updateActiveText("first\n")
        model.flushPendingAutosave() // times out: the reply is outstanding
        XCTAssertTrue(model.files.helperBusy)
        let restarts = model.files.helperRestarts
        model.updateActiveText("second\n")
        model.flushPendingAutosave() // deferred: the deferral starts now
        XCTAssertTrue(model.autosavePending)
        EditorPreferences.shared.autosave = false
        model.flushPendingAutosave() // the retry runs with autosave off: the deferral is over
        XCTAssertFalse(model.autosavePending)

        try await pump(1.2) // past the 1 s limit, measured from that old start
        XCTAssertTrue(model.files.helperBusy, "the first save's reply is still outstanding")
        EditorPreferences.shared.autosave = true
        model.updateActiveText("third\n")
        model.flushPendingAutosave() // a new busy spell: deferred again, not a restart
        XCTAssertEqual(model.files.helperRestarts, restarts, "no restart under an unanswered save")
        XCTAssertTrue(model.autosavePending, "the deferred pass is armed again")
        try await waitUntil("the late receipt for 'first' to be reconciled",
                            state: { "savedText=\(model.savedText ?? "nil") late=\(model.files.lateReplies) restarts=\(model.files.helperRestarts)" }) {
            model.savedText == "first\n"
        }
        model.files.policy = fake([])
        model.files.helperTimeout = Self.promptHelperTimeout
        model.flushPendingAutosave()
        XCTAssertEqual(try disk(url), "third\n")
    }

    func testLateSaveReceiptIsReconciledWithoutLosingLaterEdits() async throws {
        let dir = try tempDir("late")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = fake([])
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.files.helperTimeout = 0.4
        // The live file watcher cannot share the stage with the `late` fake, and
        // is not what this test pins. The fake writes the file before answering,
        // which fires the watcher (DocumentWatcher.swift); the status check it
        // schedules goes to that same fake, so it answers late as well — adding a
        // `status` entry to `lateReplies` and overwriting `captureNote` with
        // "Could not check paper.tex on disk: no status reply ...". Whether it
        // lands is decided by which of two timers wins (the watcher's one retry
        // after `max(helperTimeout, 0.5)` s versus the fake's 1.2 s delay), i.e.
        // by machine load — the GH-800 flake. Stop it; `DocumentWatcherTests`
        // covers the watcher, and no save here succeeds, so nothing re-arms it.
        model.documentWatcher.stop()

        // Case 1: the reply arrives after the wait; nothing changed meanwhile.
        model.files.policy = fake(["--mode", "late", "--delay", "1.2"])
        model.updateActiveText("edited once\n")
        XCTAssertFalse(model.saveTex(), "no receipt within the wait")
        XCTAssertTrue(model.isDirty)
        // Reconciled == the late receipt hashed to exactly the text sent, so that
        // text became the new baseline. Wait for that, not for a duration.
        try await waitUntil("the late receipt for 'edited once' to be reconciled",
                            state: { "savedText=\(model.savedText ?? "nil") late=\(model.files.lateReplies)" }) {
            model.savedText == "edited once\n"
        }
        XCTAssertEqual(try disk(url), "edited once\n", "the fake did write before answering late")
        XCTAssertFalse(model.isDirty, "late receipt for exactly the sent text marks it saved")
        XCTAssertTrue(model.captureNote?.contains("Late confirmation") == true, model.captureNote ?? "")
        XCTAssertEqual(model.files.lateReplies.count, 1, "one save, one late reply: \(model.files.lateReplies)")

        // Case 2: the user kept typing before the late receipt: the receipt's
        // text becomes the baseline, the newer edits stay dirty.
        model.updateActiveText("edited twice\n")
        XCTAssertFalse(model.saveTex())
        model.updateActiveText("edited thrice (after the timeout)\n")
        try await waitUntil("the late receipt for 'edited twice' to be reconciled",
                            state: { "savedText=\(model.savedText ?? "nil") late=\(model.files.lateReplies)" }) {
            model.savedText == "edited twice\n"
        }
        XCTAssertEqual(try disk(url), "edited twice\n")
        XCTAssertTrue(model.isDirty, "edits after the late-confirmed save are still unsaved")
        XCTAssertEqual(model.activeText, "edited thrice (after the timeout)\n")
        XCTAssertEqual(model.files.lateReplies.count, 2, "two saves, two late replies: \(model.files.lateReplies)")

        // Case 3: a late *conflict* is surfaced, never applied.
        try "external\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertFalse(model.saveTex())
        XCTAssertNil(model.files.conflict, "not yet known")
        try await waitUntil("the late conflict to be surfaced",
                            state: { "conflict=\(model.files.conflict?.kind.rawValue ?? "nil") late=\(model.files.lateReplies)" }) {
            model.files.conflict != nil
        }
        XCTAssertEqual(model.files.conflict?.kind, .modifiedExternally)
        XCTAssertEqual(try disk(url), "external\n")
        XCTAssertTrue(model.isDirty)
        XCTAssertEqual(model.activeText, "edited thrice (after the timeout)\n")
        XCTAssertEqual(model.files.lateReplies.count, 3, "three saves, three late replies: \(model.files.lateReplies)")
    }

    /// GH-831 (1): a save that landed is confirmed in the footer; the status
    /// probe its own write triggers (through the watcher) then also answers
    /// late. That probe's failure used to replace the confirmation with "Could
    /// not check paper.tex on disk: no status reply …" — the opposite of what
    /// happened. Both replies are slow here (the fake delays every operation),
    /// so the probe times out after `helperTimeout` and its late reply is
    /// ignored; the confirmation stays. A prompt save followed by a probe that
    /// cannot even launch the helper is guarded the same way.
    func testSlowStatusProbeAfterASlowSaveDoesNotReplaceTheSaveConfirmation() async throws {
        let dir = try tempDir("probe-note")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = fake([])
        model.documentWatcher.debounce = 0.05
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.files.helperTimeout = 0.4

        // Slow save: the fake writes, then answers 1.2 s later (a late receipt).
        model.files.policy = fake(["--mode", "late", "--delay", "1.2"])
        model.updateActiveText("edited\n")
        XCTAssertFalse(model.saveTex())
        try await waitUntil("the late receipt to be reconciled",
                            state: { "note=\(model.captureNote ?? "nil") late=\(model.files.lateReplies)" }) {
            model.savedText == "edited\n"
        }
        XCTAssertTrue(model.captureNote?.hasPrefix("Late confirmation") == true, model.captureNote ?? "")
        // Slow probe: the watcher saw the fake's write; its re-armed check runs
        // after the receipt and goes to the same slow fake, so it times out and
        // only then (1.2 s later) answers late. Wait for that late status reply:
        // it proves the probe ran and failed.
        try await waitUntil("the probe's late status reply",
                            state: { "note=\(model.captureNote ?? "nil") late=\(model.files.lateReplies)" }) {
            model.files.lateReplies.count >= 2
        }
        XCTAssertTrue(model.files.lateReplies.contains { $0.hasPrefix("status paper.tex") }, "\(model.files.lateReplies)")
        XCTAssertTrue(model.captureNote?.hasPrefix("Late confirmation") == true,
                      "the probe failure replaced the save confirmation: \(model.captureNote ?? "nil")")
        XCTAssertFalse(model.isDirty)
        XCTAssertNil(model.files.conflict)

        // Prompt save, then a probe that fails outright (helper cannot launch).
        model.files.policy = fake([])
        model.files.helperTimeout = Self.promptHelperTimeout
        model.updateActiveText("edited again\n")
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(model.captureNote, "Saved paper.tex")
        model.files.policy = .executable(URL(fileURLWithPath: "/nonexistent/flashtex-\(UUID().uuidString)"), arguments: [])
        XCTAssertNil(model.checkDiskStatus())
        XCTAssertEqual(model.captureNote, "Saved paper.tex", "a failed probe right after a confirmed save keeps the confirmation")
        // Any other note is replaced by the failure as before.
        model.captureNote = "something else"
        XCTAssertNil(model.checkDiskStatus())
        XCTAssertTrue(model.captureNote?.hasPrefix("Could not check paper.tex on disk") == true, model.captureNote ?? "nil")
        model.documentWatcher.stop()
    }

    /// GH-831 (2): an external change made while a save's reply is still
    /// outstanding fires the watcher, whose single retry (after
    /// `max(helperTimeout, 0.5)` s) still finds the helper busy. The event used
    /// to be dropped there — deliberately, because a status request then would
    /// restart the helper and lose the late receipt. Now the check is re-armed
    /// once and runs when the late reply has settled: no request is sent while
    /// the save is in flight, and the change is still detected without waiting
    /// for another filesystem event. `--once` delays only the save, so the
    /// re-armed probe answers promptly.
    func testExternalChangeDuringAnInFlightSaveIsCheckedOnceTheSaveSettles() async throws {
        let dir = try tempDir("inflight")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        // The receipt is outstanding for 3 s, longer than the autosave idle
        // time: a live autosave would *itself* send a second save, restart the
        // busy helper and lose the receipt — a different (pre-existing) path,
        // not what this pins.
        let originalAutosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = false
        addTeardownBlock { @MainActor in EditorPreferences.shared.autosave = originalAutosave }

        let model = ShellModel()
        model.files.policy = fake([])
        model.documentWatcher.debounce = 0.05
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.files.helperTimeout = 0.4

        model.files.policy = fake(["--mode", "late", "--delay", "3", "--once"])
        model.updateActiveText("edited\n")
        XCTAssertFalse(model.saveTex(), "no receipt within the wait")
        XCTAssertTrue(model.files.helperBusy, "the save's reply is still outstanding")
        // (it writes before it sleeps, once it has started)
        try await waitUntil("the fake to have written", state: { "disk=\((try? self.disk(url)) ?? "nil")" }) {
            (try? self.disk(url)) == "edited\n"
        }
        // More typing (so the buffer stays dirty: a clean one would just
        // reload, #2597), then someone else replaces the file while the
        // receipt is outstanding.
        model.updateActiveText("edited more\n")
        try "external\n".write(to: url, atomically: true, encoding: .utf8)

        // The watcher's retry (~0.5 s) lands well before the receipt (3 s):
        // nothing is probed, the check is parked instead of dropped.
        try await waitUntil("the watcher's retry to park its check",
                            state: { "busy=\(model.files.helperBusy) note=\(model.captureNote ?? "nil")" }) {
            model.pendingWatcherRecheck
        }
        XCTAssertTrue(model.files.helperBusy, "no status request was sent while the save was in flight")
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(model.files.helperRestarts, 1, "only the policy switch restarted the helper")

        // The late receipt makes "edited" the baseline; the parked check then
        // sees "external" on disk.
        try await waitUntil("the late receipt to be reconciled",
                            state: { "savedText=\(model.savedText ?? "nil") late=\(model.files.lateReplies)" }) {
            model.savedText == "edited\n"
        }
        try await waitUntil("the parked check to report the external change",
                            state: { "conflict=\(model.files.conflict?.kind.rawValue ?? "nil") pending=\(model.pendingWatcherRecheck) note=\(model.captureNote ?? "nil")" }) {
            model.files.conflict?.kind == .modifiedExternally
        }
        XCTAssertFalse(model.pendingWatcherRecheck, "consumed exactly once")
        XCTAssertEqual(model.files.conflict?.theirs, SourceDigest.sha256Hex("external\n"))
        XCTAssertEqual(model.files.helperRestarts, 1, "the parked check reused the helper; no late receipt was lost")
        XCTAssertEqual(model.files.lateReplies.count, 1, "only the save answered late: \(model.files.lateReplies)")
        XCTAssertEqual(model.activeText, "edited more\n", "the buffer is untouched")
        model.documentWatcher.stop()
    }

    /// Lane APP-LAG-AUDIT: the timed autosave never holds the main thread
    /// for the helper. It used to hash the buffer twice, JSON-encode it and
    /// wait for the helper's compare-and-replace (two fsyncs) on main: tens
    /// of milliseconds at 3 MB at every typing pause, up to `helperTimeout`
    /// with a slow helper. Here the fake answers every save 1 s late (well
    /// inside the wait): the autosave returns at once, its outcome is applied
    /// when the reply comes, a ⌘S made while it is in flight waits for it and
    /// finds no conflict with its write, and a member is saved the same way.
    func testTimedAutosaveWaitsForTheHelperOffTheMainThread() async throws {
        let dir = try tempDir("bg-autosave")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        try "chapter\n".write(to: dir.appendingPathComponent("chapter.tex"), atomically: true, encoding: .utf8)
        let originalAutosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = true
        addTeardownBlock { @MainActor in EditorPreferences.shared.autosave = originalAutosave }

        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        let opened = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(opened, .opened(path: "chapter.tex"))
        // The fake's own write fires the watcher, whose probe would go to the
        // same slow fake; DocumentWatcherTests cover the watcher.
        model.documentWatcher.stop()
        model.files.policy = fake(["--mode", "late", "--delay", "1"])
        let restartsBefore = model.files.helperRestarts

        // 1. The entry: the autosave returns before the reply.
        model.updateActiveText("edited\n")
        var t0 = Date()
        model.flushPendingAutosave(inBackground: true)
        var held = Date().timeIntervalSince(t0)
        XCTAssertLessThan(held, 0.6, "the autosave held the main thread for the helper's reply (\(held) s)")
        XCTAssertEqual(model.files.backgroundSavesSent, 1)
        XCTAssertTrue(model.files.backgroundSavesInFlight)
        XCTAssertTrue(model.isDirty, "saved only once the reply is applied")
        try await waitUntil("the background save to be applied",
                            state: { "savedText=\(model.savedText ?? "nil") note=\(model.captureNote ?? "nil") status=\(model.files.status)" }) {
            model.savedText == "edited\n"
        }
        XCTAssertFalse(model.files.backgroundSavesInFlight)
        XCTAssertFalse(model.isDirty)
        XCTAssertEqual(try disk(url), "edited\n")
        XCTAssertEqual(model.captureNote, "Saved paper.tex")
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(model.files.lateReplies, [], "the reply came inside the wait")

        // 2. ⌘S while an autosave is in flight: it waits for that save, then
        // saves against the baseline it moved (no spurious conflict).
        model.updateActiveText("edited twice\n")
        model.flushPendingAutosave(inBackground: true)
        XCTAssertTrue(model.files.backgroundSavesInFlight)
        model.updateActiveText("edited thrice\n")
        XCTAssertTrue(model.saveTex(), "⌘S after the autosave's own write: \(model.captureNote ?? "nil")")
        XCTAssertFalse(model.files.backgroundSavesInFlight, "the ⌘S settled the autosave first")
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(try disk(url), "edited thrice\n")
        XCTAssertEqual(model.savedText, "edited thrice\n")
        XCTAssertFalse(model.isDirty)

        // 3. A member, the same way.
        guard case .switched = model.project.switchDocument(to: "chapter.tex") else { return XCTFail("no switch to chapter.tex") }
        model.updateActiveText("chapter edited\n")
        XCTAssertTrue(model.project.isDirty("chapter.tex"))
        t0 = Date()
        model.flushPendingAutosave(inBackground: true)
        held = Date().timeIntervalSince(t0)
        XCTAssertLessThan(held, 0.6, "the member's autosave held the main thread (\(held) s)")
        XCTAssertEqual(model.files.backgroundSavesSent, 3)
        try await waitUntil("the member's background save to be applied",
                            state: { "dirty=\(model.project.isDirty("chapter.tex")) status=\(model.files.status)" }) {
            !model.project.isDirty("chapter.tex")
        }
        XCTAssertEqual(try disk(dir.appendingPathComponent("chapter.tex")), "chapter edited\n")
        XCTAssertNil(model.project.saveConflict(for: "chapter.tex"))
        XCTAssertEqual(model.files.helperRestarts, restartsBefore + 1, "only the policy switch restarted the helper; no reply was lost")
        XCTAssertEqual(model.files.lateReplies, [])
    }

    /// Lane APP-LAG-AUDIT: switching back to the app (and the file watcher)
    /// probes the disk without holding the main thread. The probe used to
    /// hash the baseline and wait for the helper (which reads and hashes the
    /// whole file) on main, per window, at every activation. Here the fake
    /// answers 1 s late: the main actor keeps running meanwhile, and the
    /// external change is still reported when the reply comes.
    func testActivationProbeWaitsForTheHelperOffTheMainThread() async throws {
        let dir = try tempDir("bg-status")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.documentWatcher.stop() // the probe under test is the activation's
        // Unsaved edits, so the external change is a conflict (a clean
        // buffer would just reload, #2597).
        model.updateActiveText("mine\n")
        model.files.policy = fake(["--mode", "late", "--delay", "1"])
        try "changed elsewhere\n".write(to: url, atomically: true, encoding: .utf8)

        let t0 = Date()
        let probe = Task { @MainActor in await model.refreshDiskStatus() }
        try await Task.sleep(nanoseconds: 100_000_000)
        let ran = Date().timeIntervalSince(t0)
        XCTAssertLessThan(ran, 0.6, "the main actor was held for the probe's reply (\(ran) s)")
        XCTAssertEqual(model.files.backgroundStatusesSent, 1)
        XCTAssertTrue(model.files.backgroundRequestsInFlight, "the reply is still to come")
        XCTAssertNil(model.files.conflict)
        let state = await probe.value
        XCTAssertEqual(state, .modified)
        XCTAssertEqual(model.files.conflict?.kind, .modifiedExternally)
        XCTAssertEqual(model.files.conflict?.theirs, SourceDigest.sha256Hex("changed elsewhere\n"))
        XCTAssertFalse(model.files.backgroundRequestsInFlight)
        XCTAssertEqual(model.files.lateReplies, [])
    }

    /// Lane APP-LAG-AUDIT: ⌘S waits for the helper off the main thread, for
    /// the entry and for a member (the fake answers every save 1 s late).
    func testSaveCommandWaitsForTheHelperOffTheMainThread() async throws {
        let dir = try tempDir("bg-save-command")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        try "chapter\n".write(to: dir.appendingPathComponent("chapter.tex"), atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        let opened = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(opened, .opened(path: "chapter.tex"))
        model.documentWatcher.stop() // the fake's write would probe the slow fake
        model.files.policy = fake(["--mode", "late", "--delay", "1"])

        // The entry.
        model.updateActiveText("edited\n")
        var t0 = Date()
        model.saveTexInteractive()
        var held = Date().timeIntervalSince(t0)
        XCTAssertLessThan(held, 0.6, "⌘S held the main thread for the helper's reply (\(held) s)")
        XCTAssertEqual(model.files.backgroundSavesSent, 1)
        try await waitUntil("the entry's save to be applied", state: { "note=\(model.captureNote ?? "nil") status=\(model.files.status)" }) {
            model.savedText == "edited\n"
        }
        XCTAssertEqual(model.captureNote, "Saved paper.tex")
        XCTAssertEqual(try disk(url), "edited\n")
        XCTAssertNil(model.files.conflict)

        // A member: the main actor keeps running while its save is out.
        guard case .switched = model.project.switchDocument(to: "chapter.tex") else { return XCTFail("no switch to chapter.tex") }
        model.updateActiveText("chapter edited\n")
        t0 = Date()
        let save = Task { @MainActor in await model.saveDocumentInteractive("chapter.tex") }
        try await Task.sleep(nanoseconds: 100_000_000)
        held = Date().timeIntervalSince(t0)
        XCTAssertLessThan(held, 0.6, "the member's ⌘S held the main actor (\(held) s)")
        XCTAssertEqual(model.files.backgroundSavesSent, 2)
        await save.value
        XCTAssertEqual(model.captureNote, "Saved chapter.tex")
        XCTAssertFalse(model.project.isDirty("chapter.tex"))
        XCTAssertEqual(try disk(dir.appendingPathComponent("chapter.tex")), "chapter edited\n")
        XCTAssertEqual(model.files.lateReplies, [])
    }

    /// REVIEW-E (#2277): the unsaved-edit checks (the quit question, Open,
    /// Reload, restore) settle an autosave in flight before they look. They
    /// used to count the edits it was writing as unsaved: ⌘Q asked to save
    /// them, and Don't Save answered while the autosave wrote them anyway.
    /// Edits typed while it was out stay unsaved, and are the only ones asked about.
    func testUnsavedChecksSettleTheAutosaveInFlight() async throws {
        let dir = try tempDir("bg-autosave-dirty")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        let originalAutosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = true
        addTeardownBlock { @MainActor in EditorPreferences.shared.autosave = originalAutosave }

        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.documentWatcher.stop()
        model.files.policy = fake(["--mode", "late", "--delay", "1"])

        // 1. Quitting while the autosave is out: nothing is unsaved once it lands.
        model.updateActiveText("edited\n")
        model.flushPendingAutosave(inBackground: true)
        XCTAssertTrue(model.files.backgroundSavesInFlight)
        XCTAssertFalse(AppDelegate.quitNeedsAsking(model), "the quit question counted the edits the autosave was writing")
        XCTAssertFalse(model.files.backgroundSavesInFlight)
        XCTAssertEqual(try disk(url), "edited\n")
        XCTAssertEqual(model.savedText, "edited\n")

        // 2. Open/Reload's check, the same way.
        model.updateActiveText("edited twice\n")
        model.flushPendingAutosave(inBackground: true)
        XCTAssertTrue(model.files.backgroundSavesInFlight)
        XCTAssertFalse(model.hasUnsavedDocuments, "Open/Reload counted the edits the autosave was writing")
        XCTAssertEqual(try disk(url), "edited twice\n")

        // 3. Typed on while it was out: those edits (only) are unsaved.
        model.updateActiveText("edited thrice\n")
        model.flushPendingAutosave(inBackground: true)
        model.updateActiveText("edited four times\n")
        XCTAssertTrue(AppDelegate.quitNeedsAsking(model))
        XCTAssertEqual(model.savedText, "edited thrice\n")
        XCTAssertEqual(try disk(url), "edited thrice\n")
        XCTAssertTrue(model.hasUnsavedDocuments)
        XCTAssertNil(model.files.conflict)
    }

    /// REVIEW-E (#2277): a ⌘S made while the autosave chain's first save is
    /// out waits for that save only, and the chain never writes the document
    /// the ⌘S saved a second time. The settle used to wait for every save
    /// the chain started meanwhile (the next document's too), and that next
    /// one was the very member the ⌘S then saved again.
    func testASaveDuringTheAutosaveChainWaitsForOneSaveAndWritesOnce() async throws {
        let dir = try tempDir("bg-autosave-chain")
        let url = dir.appendingPathComponent("paper.tex")
        let chapterURL = dir.appendingPathComponent("chapter.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        try "chapter\n".write(to: chapterURL, atomically: true, encoding: .utf8)
        let originalAutosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = true
        addTeardownBlock { @MainActor in EditorPreferences.shared.autosave = originalAutosave }

        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        let opened = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(opened, .opened(path: "chapter.tex"))
        model.documentWatcher.stop()
        guard case .switched = model.project.switchDocument(to: "chapter.tex") else { return XCTFail("no switch to chapter.tex") }
        model.updateActiveText("chapter edited\n")
        guard case .switched = model.project.switchDocument(to: "paper.tex") else { return XCTFail("no switch to paper.tex") }
        model.updateActiveText("edited\n")
        model.files.policy = fake(["--mode", "late", "--delay", "1"])

        // The chain [paper.tex, chapter.tex]: the entry's save goes out first.
        model.flushPendingAutosave(inBackground: true)
        XCTAssertEqual(model.files.backgroundSavesSent, 1)
        XCTAssertTrue(model.files.backgroundSaveInFlight(for: url))

        // ⌘S on the member: settles the entry's save, then saves the member itself.
        guard case .saved = model.project.saveDocumentNow("chapter.tex") else {
            return XCTFail("the member's ⌘S failed: \(model.captureNote ?? "nil")")
        }
        XCTAssertEqual(model.files.backgroundSavesSent, 1, "the ⌘S waited for the chain's next save (the member it then saved again)")
        XCTAssertFalse(model.files.backgroundSavesInFlight)
        XCTAssertEqual(model.savedText, "edited\n")
        XCTAssertFalse(model.project.isDirty("chapter.tex"))

        // The chain goes on from a later turn and skips the member the ⌘S saved.
        try await pump(0.5)
        XCTAssertEqual(model.files.backgroundSavesSent, 1, "the chain wrote the member the ⌘S had saved")
        XCTAssertFalse(model.files.backgroundSavesInFlight)
        XCTAssertEqual(try disk(url), "edited\n")
        XCTAssertEqual(try disk(chapterURL), "chapter edited\n")
        XCTAssertNil(model.files.conflict)
        XCTAssertNil(model.project.saveConflict(for: "chapter.tex"))
    }

    /// REVIEW-E (#2285): a probe answered "unchanged" that a main-thread
    /// check overtook is dropped when that check recorded a conflict meanwhile.
    /// It used to be applied after it, and cleared the newer conflict.
    func testAStaleUnchangedProbeNeverClearsANewerConflict() async throws {
        let dir = try tempDir("bg-status-stale")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.documentWatcher.stop()
        // Unsaved edits, so the external change is a conflict (a clean
        // buffer would just reload, #2597).
        model.updateActiveText("mine\n")
        model.files.policy = fake(["--mode", "late", "--delay", "2"])

        // The probe reads the file (unchanged) and answers 2 s later.
        let probe = Task { @MainActor in await model.refreshDiskStatus() }
        try await waitUntil("the probe to go out") { model.files.backgroundStatusesSent == 1 }
        try await pump(0.8)
        // An external edit, seen by a main-thread check that settles the probe first.
        try "changed outside\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        XCTAssertNotNil(model.files.conflict)
        _ = await probe.value
        XCTAssertNotNil(model.files.conflict, "the stale unchanged probe cleared the newer conflict")
        XCTAssertEqual(model.files.conflict?.kind, .modifiedExternally)
    }

    /// REVIEW-E (#2285): a burst of watcher events (or activations) while a
    /// probe is out waits for it off the main thread and is answered by at
    /// most one more probe. Each used to block main for the previous probe's
    /// round trip, then send a probe of its own.
    /// (The first probe is answered only when the whole burst has asked, not
    /// after a time: on a stalled machine the burst came after its answer,
    /// and rightly took one probe more.)
    func testABurstOfProbesIsCoalescedOffTheMainThread() async throws {
        let dir = try tempDir("bg-status-burst")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.documentWatcher.stop()
        // (outside the project's folder, which is watched)
        let gate = try tempDir("bg-status-gate").appendingPathComponent("answer")
        model.files.policy = fake(["--mode", "gate", "--gate", gate.path])

        let first = Task { @MainActor in await model.refreshDiskStatus() }
        try await waitUntil("the first probe to go out") { model.files.backgroundStatusesSent == 1 }
        let burst = (0..<5).map { _ in Task { @MainActor in await model.refreshDiskStatus() } }
        // The main thread takes its tasks in turn: this one after the burst's.
        await Task { @MainActor in }.value
        XCTAssertTrue(model.files.backgroundRequestsInFlight)
        XCTAssertEqual(model.files.backgroundStatusesSent, 1)
        // Written on main: had the burst held it for the probe in flight,
        // that would have timed out unanswered.
        try "".write(to: gate, atomically: true, encoding: .utf8)
        let firstState = await first.value
        XCTAssertEqual(firstState, .unchanged, "the burst held the main thread for the probe in flight")
        for task in burst {
            let state = await task.value
            XCTAssertEqual(state, .unchanged)
        }
        XCTAssertEqual(model.files.backgroundStatusesSent, 2, "each event of the burst sent a probe of its own")
        XCTAssertNil(model.files.conflict)
    }

    /// REVIEW-E (#2297): Vim's `:wq` on a member saves it off the main
    /// thread and closes it once the save landed. It used to start the
    /// detach while the save was still out, which refused it ("has unsaved
    /// edits"), so `:wq` on a member never closed it.
    func testWriteQuitOnAMemberSavesThenCloses() async throws {
        let dir = try tempDir("bg-wq")
        let url = dir.appendingPathComponent("paper.tex")
        let chapterURL = dir.appendingPathComponent("chapter.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        try "chapter\n".write(to: chapterURL, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        let opened = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(opened, .opened(path: "chapter.tex"))
        model.documentWatcher.stop()
        guard case .switched = model.project.switchDocument(to: "chapter.tex") else { return XCTFail("no switch to chapter.tex") }
        model.updateActiveText("chapter edited\n")
        model.files.policy = fake(["--mode", "late", "--delay", "1"])

        let t0 = Date()
        XCTAssertNil(model.writeQuit())
        let held = Date().timeIntervalSince(t0)
        XCTAssertLessThan(held, 0.6, ":wq held the main thread for the helper's reply (\(held) s)")
        try await waitUntil("the member to be saved and closed",
                            state: { "open=\(model.project.isOpen("chapter.tex")) note=\(model.captureNote ?? "nil")" }) {
            !model.project.isOpen("chapter.tex")
        }
        XCTAssertEqual(try disk(chapterURL), "chapter edited\n")
        XCTAssertNil(model.project.saveConflict(for: "chapter.tex"))

        // The entry cannot be closed: `:wq` there is a save.
        XCTAssertEqual(model.activePath, "paper.tex")
        XCTAssertEqual(model.writeQuit(), "E37: cannot close the entry document paper.tex")
    }

    /// REVIEW-E (#2297): an autosave the timer asks for while a ⌘S's
    /// background save is out is queued, not dropped: it is armed again
    /// once that save landed, so edits typed meanwhile reach disk without
    /// waiting for another keystroke.
    func testAnAutosaveAskedForDuringABackgroundSaveIsQueued() async throws {
        let dir = try tempDir("bg-save-autosave")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        let originalAutosave = EditorPreferences.shared.autosave
        EditorPreferences.shared.autosave = true
        addTeardownBlock { @MainActor in EditorPreferences.shared.autosave = originalAutosave }

        let model = ShellModel()
        model.files.policy = fake([])
        model.files.helperTimeout = 20
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.documentWatcher.stop()
        model.files.policy = fake(["--mode", "late", "--delay", "1"])

        model.updateActiveText("edited\n")
        model.saveTexInteractive() // ⌘S: the entry's save goes out in the background
        XCTAssertTrue(model.files.backgroundSavesInFlight)
        model.updateActiveText("edited again\n")
        model.flushPendingAutosave(inBackground: true) // the timer fires while the ⌘S is out: deferred
        XCTAssertEqual(model.files.backgroundSavesSent, 1)
        try await waitUntil("the ⌘S to be applied", state: { "savedText=\(model.savedText ?? "nil")" }) {
            model.savedText == "edited\n"
        }
        // Re-armed: the next flush performs it (it used to find nothing pending).
        model.flushPendingAutosave(inBackground: true)
        XCTAssertEqual(model.files.backgroundSavesSent, 2, "the autosave asked for during the ⌘S was dropped")
        try await waitUntil("the queued autosave to be applied", state: { "savedText=\(model.savedText ?? "nil")" }) {
            model.savedText == "edited again\n"
        }
        XCTAssertEqual(try disk(url), "edited again\n")
        XCTAssertFalse(model.isDirty)
    }

    func testGarbageReplyIsAProtocolFailureNotASave() throws {
        let dir = try tempDir("garbage")
        let url = dir.appendingPathComponent("paper.tex")
        try "base\n".write(to: url, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = fake([])
        XCTAssertEqual(model.openTex(at: url), .opened)
        // (a line that is no reply does not end the wait: the save fails at the limit)
        model.files.helperTimeout = 0.5
        model.files.policy = fake(["--mode", "garbage"])
        model.updateActiveText("edited\n")
        XCTAssertFalse(model.saveTex())
        XCTAssertTrue(model.isDirty)
        XCTAssertNil(model.files.conflict)
        // The fake wrote before answering garbage: the shell cannot know, so it
        // stays dirty; a status check then reports the truth.
        // (It writes once it has started, which the limit may not have waited
        // for. Blocking, so that the file watcher does not check meanwhile.)
        let started = Date()
        while try disk(url) != "edited\n", Date().timeIntervalSince(started) < 30 { Thread.sleep(forTimeInterval: 0.02) }
        XCTAssertEqual(try disk(url), "edited\n")
        model.files.policy = fake([])
        model.files.helperTimeout = Self.promptHelperTimeout
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        XCTAssertEqual(model.files.conflict?.kind, .modifiedExternally)
        XCTAssertEqual(model.files.conflict?.theirs, SourceDigest.sha256Hex("edited\n"))
        XCTAssertTrue(model.overwriteOnDisk())
        XCTAssertFalse(model.isDirty)
    }

    // MARK: reviewed reload (direct / project-files route)

    func testLineChangeSummaryCountsAddedAndRemovedLines() {
        XCTAssertEqual(ShellModel.lineChanges(from: "a\nb\nc\n", to: "a\nc\nd\n").added, 1)
        XCTAssertEqual(ShellModel.lineChanges(from: "a\nb\nc\n", to: "a\nc\nd\n").removed, 1)
        XCTAssertEqual(ShellModel.lineChanges(from: "x\n", to: "x\n").added, 0)
        XCTAssertEqual(ShellModel.lineChanges(from: "", to: "one\ntwo\n").added, 2)
        XCTAssertEqual(ShellModel.lineChanges(from: "one\none\n", to: "one\n").removed, 1)
    }

    func testReloadIsReviewedAndPinnedToTheReviewedSnapshot() async throws {
        let dir = try tempDir("review")
        let url = dir.appendingPathComponent("paper.tex")
        try "line 1\nline 2\nline 3\n".write(to: url, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = fake([])
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.updateActiveText("line 1\nline 2 (edited)\nline 3\n")

        // Review: what the disk snapshot would change, without touching the buffer.
        try "line 1\nline 3\nline 4\nline 5\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.checkDiskStatus(), .modified)
        let review = try XCTUnwrap(model.prepareReload())
        XCTAssertTrue(review.bufferDirty)
        XCTAssertEqual(review.diskText, "line 1\nline 3\nline 4\nline 5\n")
        XCTAssertEqual(review.diskSha256, SourceDigest.sha256Hex(review.diskText))
        XCTAssertEqual(review.bytesBefore, 30); XCTAssertEqual(review.bytesAfter, 28)
        XCTAssertEqual(review.linesAdded, 2, "line 4, line 5")
        XCTAssertEqual(review.linesRemoved, 1, "line 2 (edited); the trailing empty line stays")
        XCTAssertTrue(review.summary.contains("30 → 28 bytes") && review.summary.contains("+2 / −1 lines"), review.summary)
        XCTAssertTrue(review.summary.contains("unsaved edits are replaced"), review.summary)
        XCTAssertEqual(model.activeText, "line 1\nline 2 (edited)\nline 3\n", "review changes nothing")

        // Confirmation is gated on the dirty decision and pinned to the reviewed hash.
        do { let got = await model.confirmReload(review); XCTAssertEqual(got, .blockedByUnsavedEdits) }
        do { let got = await model.confirmReload(review, dirty: .saveFirst); XCTAssertEqual(got, .saveFailed) }
        try "changed after review\n".write(to: url, atomically: true, encoding: .utf8)
        do { let got = await model.confirmReload(review, dirty: .discard); XCTAssertEqual(got, .readFailed) }
        XCTAssertTrue(model.captureNote?.contains("changed again") == true, model.captureNote ?? "")
        XCTAssertEqual(model.activeText, "line 1\nline 2 (edited)\nline 3\n")
        XCTAssertNil(model.recoverableBuffer, "a refused reload does not consume the discard")
        XCTAssertEqual(model.files.lastDiskState, .modified)

        // A fresh review of the current snapshot imports it; the edits stay recoverable.
        do { let got = await model.reloadFromDiskReviewed(dirty: .discard); XCTAssertEqual(got, .opened) }
        XCTAssertEqual(model.activeText, "changed after review\n")
        XCTAssertFalse(model.isDirty)
        XCTAssertNil(model.files.conflict)
        XCTAssertEqual(model.recoverableBuffer, .init(url: url, text: "line 1\nline 2 (edited)\nline 3\n"))
        let identical = try XCTUnwrap(model.prepareReload())
        XCTAssertTrue(identical.identical)
        XCTAssertTrue(identical.summary.contains("identical"), identical.summary)

        // The synchronous direct reload is the same reviewed path.
        try "sync reload\n".write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.reloadFromDisk(), .opened)
        XCTAssertEqual(model.activeText, "sync reload\n")
        try FileManager.default.removeItem(at: url)
        XCTAssertNil(model.prepareReload())
        XCTAssertTrue(model.captureNote?.contains("does not exist") == true, model.captureNote ?? "")
    }

    // MARK: multi-file open / detach / reopen (real helper, real files)

    func testMultiFileOpenDetachReopenAcrossProjectRoots() throws {
        let helper = try requireRealHelper()
        let dirA = try tempDir("A"), dirB = try tempDir("B").appendingPathComponent("chapters")
        try FileManager.default.createDirectory(at: dirB, withIntermediateDirectories: true)
        let a = dirA.appendingPathComponent("a.tex"), b = dirB.appendingPathComponent("b.tex")
        try "A1\n".write(to: a, atomically: true, encoding: .utf8)
        try "B1\n".write(to: b, atomically: true, encoding: .utf8)

        let model = ShellModel()
        model.files.policy = .executable(helper, arguments: [])
        XCTAssertEqual(model.openTex(at: a), .opened)
        XCTAssertEqual(model.files.helperRoot?.path, dirA.path)
        model.updateActiveText("A2\n")
        XCTAssertTrue(model.saveTex())

        // Another root: the helper is rebound (one process per project directory).
        XCTAssertEqual(model.openTex(at: b), .opened)
        XCTAssertEqual(model.files.helperRoot?.path, dirB.path)
        XCTAssertEqual(model.files.helperRestarts, 1)
        XCTAssertEqual(model.activeText, "B1\n")
        model.updateActiveText("B2\n")
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(try disk(b), "B2\n")

        // Detach: no process; the next operation respawns one for the right root.
        model.files.detachHelper()
        XCTAssertFalse(model.files.helperRunning)
        XCTAssertNil(model.files.helperRoot)
        try "A3 (external while b was open)\n".write(to: a, atomically: true, encoding: .utf8)
        model.updateActiveText("B3\n")
        XCTAssertEqual(model.openTex(at: a), .blockedByUnsavedEdits)
        XCTAssertEqual(model.openTex(at: a, dirty: .saveFirst), .opened)
        XCTAssertEqual(try disk(b), "B3\n", "save-first wrote b through a fresh helper on b's root")
        XCTAssertEqual(model.activeText, "A3 (external while b was open)\n")
        XCTAssertEqual(model.files.helperRoot?.path, dirA.path)
        XCTAssertTrue(model.files.helperRunning)
        XCTAssertFalse(model.isDirty)

        // Reopen b: its saved text comes back; a conflict on a does not leak to b.
        try "A4 (external)\n".write(to: a, atomically: true, encoding: .utf8)
        model.updateActiveText("A3b\n")
        XCTAssertFalse(model.saveTex())
        XCTAssertEqual(model.files.conflict?.url, a)
        XCTAssertEqual(model.openTex(at: b, dirty: .discard), .opened)
        XCTAssertNil(model.files.conflict, "opening another file clears the previous file's conflict")
        XCTAssertEqual(model.activeText, "B3\n")
        XCTAssertEqual(model.recoverableBuffer, .init(url: a, text: "A3b\n"))
        XCTAssertTrue(model.restoreDiscardedBuffer())
        XCTAssertEqual(model.documentURL, a)
        XCTAssertEqual(model.savedText, "A4 (external)\n", "baseline is what is on disk now")
        XCTAssertTrue(model.isDirty)
        // The restore re-baselined on the current disk content, so saving the
        // restored buffer is a deliberate, ordinary save.
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(try disk(a), "A3b\n")
        XCTAssertFalse(model.isDirty)
        XCTAssertEqual(try disk(b), "B3\n")
    }
}
