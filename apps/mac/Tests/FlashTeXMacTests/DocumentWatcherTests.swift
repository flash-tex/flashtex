import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// `DocumentWatcher` (lane mac-document-files-2, follow-up 2): a vnode
/// DispatchSource on the open document drives `refreshDiskStatus()` so an
/// external edit becomes the explicit conflict state while the app is
/// frontmost, with no polling. Real temp files; the direct file layer (the
/// status path is the same one `applicationDidBecomeActive` uses). Event
/// delivery is asynchronous, so the assertions wait (bounded) for the
/// coalesced delivery; the test is skipped on a heavily loaded machine
/// rather than timing out spuriously.
@MainActor
final class DocumentWatcherTests: XCTestCase {
    private func requireQuietMachine() throws {
        var avg = [Double](repeating: 0, count: 3)
        if getloadavg(&avg, 3) == 3, avg[0] > 20 { throw XCTSkip("1-min load \(avg[0]) > 20; watcher timing is load-sensitive") }
    }

    private func tempDir() throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("flashtex-watch-\(UUID().uuidString)").resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        return dir
    }

    private func settles(_ timeout: TimeInterval = 5, _ cond: () -> Bool) async -> Bool {
        let start = Date()
        while !cond() {
            if Date().timeIntervalSince(start) > timeout { return false }
            try? await Task.sleep(nanoseconds: 20_000_000)
        }
        return true
    }

    func testExternalEditsAndDeletesReachRefreshDiskStatusWithoutPolling() async throws {
        try requireQuietMachine()
        let dir = try tempDir()
        let url = dir.appendingPathComponent("paper.tex")
        try "v1\n".write(to: url, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: direct")
        model.documentWatcher.debounce = 0.05
        XCTAssertEqual(model.openTex(at: url), .opened)
        XCTAssertTrue(model.documentWatcher.isWatching, model.documentWatcher.status)
        XCTAssertEqual(model.documentWatcher.url, url)
        XCTAssertNil(model.files.conflict)

        // In-place write by another program (same inode).
        model.updateActiveText("v1 typed\n")
        let handle = try FileHandle(forWritingTo: url)
        try handle.seekToEnd()
        try handle.write(contentsOf: Data("appended by someone else\n".utf8))
        try handle.close()
        let modified = await settles { model.files.conflict?.kind == .modifiedExternally }
        XCTAssertTrue(modified, "no conflict from the watcher: \(model.documentWatcher.status); deliveries \(model.documentWatcher.deliveries)")
        XCTAssertEqual(model.activeText, "v1 typed\n", "the buffer is untouched")
        XCTAssertEqual(model.files.lastDiskState, .modified)
        XCTAssertGreaterThanOrEqual(model.documentWatcher.deliveries, 1)

        // Atomic replace (rename over the path: a new inode) is followed. A
        // delivery only *starts* the (async) status refresh, so wait for the
        // state it produces — the replacement's digest — not for the counter.
        let d0 = model.documentWatcher.deliveries
        let v3 = SourceDigest.sha256Hex("v3 replaced atomically\n")
        try "v3 replaced atomically\n".write(to: url, atomically: true, encoding: .utf8)
        let replaced = await settles { model.documentWatcher.deliveries > d0 && model.files.conflict?.theirs == v3 }
        XCTAssertTrue(replaced, "the rename was not delivered or its status never settled: deliveries \(model.documentWatcher.deliveries) (was \(d0)), " +
                      "theirs \(model.files.conflict?.theirs ?? "nil"); \(model.documentWatcher.status)")
        XCTAssertTrue(model.documentWatcher.isWatching, "re-armed on the replacement inode: \(model.documentWatcher.status)")
        XCTAssertEqual(model.files.conflict?.theirs, v3)
        // The replacement's own later edit is still seen (proves the re-arm).
        let d1 = model.documentWatcher.deliveries
        try "v4 after replace\n".write(to: url, atomically: true, encoding: .utf8)
        let again = await settles { model.documentWatcher.deliveries > d1 && model.files.conflict?.theirs == SourceDigest.sha256Hex("v4 after replace\n") }
        XCTAssertTrue(again, "edit after the replace not delivered (deliveries \(model.documentWatcher.deliveries))")

        // Our own save must not read as an external change; the watch survives it.
        XCTAssertTrue(model.overwriteOnDisk())
        XCTAssertNil(model.files.conflict)
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertNil(model.files.conflict, "own save reported as external: \(model.captureNote ?? "-")")
        XCTAssertTrue(model.documentWatcher.isWatching)
        XCTAssertFalse(model.isDirty)

        // Deletion: a notice (not a blocking conflict); the watcher waits for the path.
        try FileManager.default.removeItem(at: url)
        let deleted = await settles { model.captureNote?.contains("deleted on disk") == true }
        XCTAssertTrue(deleted, model.captureNote ?? "-")
        XCTAssertNil(model.files.conflict)
        XCTAssertFalse(model.documentWatcher.isWatching, model.documentWatcher.status)
        // Save recreates it and re-arms the watch; an external edit afterwards is seen.
        model.updateActiveText("v5 recreated\n")
        XCTAssertTrue(model.saveTex())
        XCTAssertTrue(model.documentWatcher.isWatching, model.documentWatcher.status)
        try await Task.sleep(nanoseconds: 200_000_000)
        XCTAssertNil(model.files.conflict)
        // The buffer has no unsaved edits now: the external change is taken (#2597).
        try "v6 external after recreate\n".write(to: url, atomically: true, encoding: .utf8)
        let after = await settles { model.activeText == "v6 external after recreate\n" }
        XCTAssertTrue(after, model.captureNote ?? "-")
        XCTAssertNil(model.files.conflict)
        XCTAssertFalse(model.isDirty)

        // Opening another file moves the watch; the old file is no longer reported.
        let other = dir.appendingPathComponent("other.tex")
        try "other\n".write(to: other, atomically: true, encoding: .utf8)
        XCTAssertEqual(model.openTex(at: other, dirty: .discard), .opened) // the v5 buffer is dirty against v6 on disk
        XCTAssertEqual(model.documentWatcher.url, other)
        XCTAssertNil(model.files.conflict)
        let d2 = model.documentWatcher.deliveries
        try "v7 old file\n".write(to: url, atomically: true, encoding: .utf8)
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertEqual(model.documentWatcher.deliveries, d2, "the old file is not watched any more")
        XCTAssertNil(model.files.conflict)
        model.documentWatcher.stop()
        XCTAssertFalse(model.documentWatcher.isWatching)
        XCTAssertNil(model.documentWatcher.url)
    }

    /// #2772: renaming the open file outside the app (`mv`, a Finder rename)
    /// read as a delete, and the next save recreated the old name beside the
    /// renamed file: two diverging copies. The window follows the rename and
    /// saves under the new name; moving it back is followed too.
    func testARenameOutsideTheAppIsFollowedNotRecreated() async throws {
        try requireQuietMachine()
        let dir = try tempDir()
        let url = dir.appendingPathComponent("main.tex")
        try "v1\n".write(to: url, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: direct")
        model.documentWatcher.debounce = 0.05
        XCTAssertEqual(model.openTex(at: url), .opened)
        XCTAssertTrue(model.documentWatcher.isWatching, model.documentWatcher.status)

        let renamed = dir.appendingPathComponent("renamed.tex")
        try FileManager.default.moveItem(at: url, to: renamed)
        let followed = await settles { model.documentURL?.lastPathComponent == "renamed.tex" }
        XCTAssertTrue(followed, "documentURL \(model.documentURL?.path ?? "nil"); \(model.captureNote ?? "-"); \(model.documentWatcher.status)")
        XCTAssertEqual(model.captureNote, "main.tex was renamed to renamed.tex outside FlashTeX; it is saved under the new name.")
        XCTAssertEqual(model.documentWatcher.url?.lastPathComponent, "renamed.tex")
        XCTAssertTrue(model.documentWatcher.isWatching)
        XCTAssertEqual(model.project.entryPath, "renamed.tex", "the tab and the Project tree follow too")
        XCTAssertEqual(model.activePath, "renamed.tex")
        try await Task.sleep(nanoseconds: 200_000_000)
        XCTAssertNil(model.files.conflict)

        model.updateActiveText("v2 edited\n")
        XCTAssertTrue(model.saveTex())
        XCTAssertEqual(try String(contentsOf: renamed, encoding: .utf8), "v2 edited\n", "saved under the new name")
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path), "the old name is not recreated")

        // Moved back: followed again.
        try await Task.sleep(nanoseconds: 200_000_000)
        try FileManager.default.moveItem(at: renamed, to: url)
        let back = await settles { model.documentURL?.lastPathComponent == "main.tex" }
        XCTAssertTrue(back, "documentURL \(model.documentURL?.path ?? "nil")")
        XCTAssertEqual(model.project.entryPath, "main.tex")
        model.documentWatcher.stop()
    }

    /// Review of #2772: a rename seen just before the watcher was moved to
    /// another file (Save As, an open, a reload) stayed behind; the next
    /// delivery for the new file, at a moment that file was missing,
    /// reported the stale target, and saves would have followed it.
    func testARenameSeenBeforeTheWatcherMovedIsNotReportedForTheNextFile() async throws {
        try requireQuietMachine()
        let dir = try tempDir()
        let a = dir.appendingPathComponent("a.tex"), b = dir.appendingPathComponent("b.tex"), c = dir.appendingPathComponent("c.tex")
        try "a\n".write(to: a, atomically: true, encoding: .utf8)
        try "c\n".write(to: c, atomically: true, encoding: .utf8)
        let watcher = DocumentWatcher()
        let log = WatchLog()
        watcher.onRenamed = { log.renamed.append($0) }
        watcher.onChange = { log.changes += 1 }
        watcher.debounce = 2 // the watch moves to c.tex inside it
        XCTAssertTrue(watcher.watch(a), watcher.status)
        try FileManager.default.moveItem(at: a, to: b)
        let seen = await settles { watcher.events > 0 }
        XCTAssertTrue(seen, watcher.status)
        XCTAssertTrue(watcher.watch(c), watcher.status)
        watcher.debounce = 0.05
        try FileManager.default.removeItem(at: c)
        let delivered = await settles { log.changes > 0 || !log.renamed.isEmpty }
        XCTAssertTrue(delivered, watcher.status)
        XCTAssertEqual(log.renamed, [], "a.tex's rename is not reported for c.tex")
        XCTAssertGreaterThanOrEqual(log.changes, 1, "c.tex's delete is an ordinary change")
        watcher.stop()
    }

    /// Review of #2772: `mv main.tex chapter.tex` with chapter.tex open as
    /// a tab was followed, so the entry and the tab both saved to one file.
    /// It is reported as gone instead, as before #2772.
    func testARenameOntoAnotherOpenDocumentIsNotFollowed() async throws {
        try requireQuietMachine()
        let dir = try tempDir()
        let main = dir.appendingPathComponent("main.tex"), chapter = dir.appendingPathComponent("chapter.tex")
        try "\\input{chapter}\n".write(to: main, atomically: true, encoding: .utf8)
        try "Chapter.\n".write(to: chapter, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: direct")
        model.documentWatcher.debounce = 0.05
        XCTAssertEqual(model.openTex(at: main), .opened)
        let opened = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(opened, .opened(path: "chapter.tex"))
        XCTAssertEqual(rename(main.path, chapter.path), 0, "mv main.tex over chapter.tex")
        let reported = await settles { model.files.lastDiskState == .deleted }
        XCTAssertTrue(reported, "\(model.captureNote ?? "-"); \(model.documentWatcher.status)")
        XCTAssertEqual(model.documentURL?.lastPathComponent, "main.tex", "not followed onto the open chapter.tex")
        XCTAssertEqual(model.project.entryPath, "main.tex")
        model.documentWatcher.stop()
    }

    /// Review of #2772: a conflict recorded on the old name survived the
    /// follow, so Overwrite File wrote the old name again and pointed the window
    /// back at it. The conflict moves with the file.
    func testAConflictOnTheOldNameMovesWithTheRename() async throws {
        try requireQuietMachine()
        let dir = try tempDir()
        let url = dir.appendingPathComponent("main.tex")
        try "v1\n".write(to: url, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.files.policy = .disabled(reason: "test: direct")
        model.documentWatcher.debounce = 0.05
        XCTAssertEqual(model.openTex(at: url), .opened)
        model.updateActiveText("v1 mine\n")
        let handle = try FileHandle(forWritingTo: url)
        try handle.seekToEnd()
        try handle.write(contentsOf: Data("theirs\n".utf8))
        try handle.close()
        let conflicted = await settles { model.files.conflict?.kind == .modifiedExternally }
        XCTAssertTrue(conflicted, "\(model.captureNote ?? "-"); \(model.documentWatcher.status)")

        let renamed = dir.appendingPathComponent("renamed.tex")
        try FileManager.default.moveItem(at: url, to: renamed)
        let followed = await settles { model.documentURL?.lastPathComponent == "renamed.tex" }
        XCTAssertTrue(followed, "documentURL \(model.documentURL?.path ?? "nil"); \(model.documentWatcher.status)")
        XCTAssertEqual(model.files.conflict?.url.lastPathComponent, "renamed.tex", "the conflict moved with the file")
        try await Task.sleep(nanoseconds: 300_000_000) // the recheck under the new name
        XCTAssertEqual(model.files.conflict?.url.lastPathComponent, "renamed.tex", "still changed on disk under unsaved edits")

        // Overwrite File writes the new name; the old one is not recreated.
        XCTAssertTrue(model.overwriteOnDisk())
        XCTAssertEqual(try String(contentsOf: renamed, encoding: .utf8), "v1 mine\n")
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path), "the old name is not recreated")
        XCTAssertEqual(model.documentURL?.lastPathComponent, "renamed.tex")
        model.documentWatcher.stop()
    }

    func testWatcherIsOptionalAndHarmlessWithoutAFile() throws {
        let watcher = DocumentWatcher()
        XCTAssertFalse(watcher.watch(URL(fileURLWithPath: "/nonexistent/flashtex-\(UUID().uuidString).tex")))
        XCTAssertFalse(watcher.isWatching)
        XCTAssertTrue(watcher.status.contains("not watching"), watcher.status)
        XCTAssertFalse(watcher.rearm())
        watcher.stop()
        let model = ShellModel()
        XCTAssertNil(model.documentURL)
        model.watchOpenDocument()
        XCTAssertFalse(model.documentWatcher.isWatching)
    }

    /// #2815: a watched file that goes away (a `git checkout`/`git stash`
    /// round trip) and comes back is watched again and the return delivered;
    /// before, the watch was dropped and later changes went unnoticed.
    func testAFileThatGoesAwayAndComesBackIsWatchedAgain() async throws {
        try requireQuietMachine()
        let dir = try tempDir()
        let url = dir.appendingPathComponent("latex.tex")
        try "v1\n".write(to: url, atomically: true, encoding: .utf8)
        let watcher = DocumentWatcher()
        watcher.debounce = 0.05
        XCTAssertTrue(watcher.watch(url))
        let away = dir.appendingPathComponent("latex.tex.moved")
        try FileManager.default.moveItem(at: url, to: away)
        let gone = await settles { watcher.deliveries >= 1 && !watcher.isWatching }
        XCTAssertTrue(gone, watcher.status)
        XCTAssertTrue(watcher.isWaitingForTheFile, "the folder is watched for it: \(watcher.status)")
        let d0 = watcher.deliveries
        try FileManager.default.moveItem(at: away, to: url)
        let back = await settles { watcher.isWatching && watcher.deliveries > d0 }
        XCTAssertTrue(back, "the return was not seen: \(watcher.status)")
        XCTAssertFalse(watcher.isWaitingForTheFile)
        // and a later change to it is seen
        let d1 = watcher.deliveries
        try "v2 outside\n".write(to: url, atomically: true, encoding: .utf8)
        let changed = await settles { watcher.deliveries > d1 }
        XCTAssertTrue(changed, watcher.status)
        // an unrelated file in the folder does not re-arm a watcher that was stopped
        watcher.stop()
        XCTAssertFalse(watcher.isWaitingForTheFile)
    }

    /// #2815 in a project: an unopened include that goes away is left out of
    /// the closure the next compile reads (it reports the missing file), but
    /// its watcher has to stay, waiting on the folder, so the file's return
    /// recompiles. The closure pass dropped it, and the preview kept "file not
    /// found" and ignored outside edits of that file until ⌘B.
    func testAnUnopenedIncludeThatGoesAwayStaysWatchedUntilItComesBack() async throws {
        let dir = try tempDir()
        try "\\documentclass{article}\n\\begin{document}\n\\input{body}\n\\end{document}\n"
            .write(to: dir.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        let body = dir.appendingPathComponent("body.tex")
        try "Body.\n".write(to: body, atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: dir.appendingPathComponent("main.tex")), .opened)
        _ = m.project.implicitClosureDocuments() // what a compile request does
        XCTAssertEqual(m.project.implicitWatchedPaths, ["body.tex"])
        let away = dir.appendingPathComponent("body.tex.moved")
        try FileManager.default.moveItem(at: body, to: away)
        let waiting = await settles(10) { m.project.implicitWaitingPaths == ["body.tex"] }
        XCTAssertTrue(waiting, "the watcher did not start waiting for body.tex")
        _ = m.project.implicitClosureDocuments() // the compile that reports the missing file
        XCTAssertEqual(m.project.implicitWatchedPaths, ["body.tex"], "the missing include's watcher was dropped")
        try FileManager.default.moveItem(at: away, to: body)
        let back = await settles(10) { m.project.implicitWaitingPaths.isEmpty }
        XCTAssertTrue(back, "the return of body.tex was not seen")
        XCTAssertEqual(m.project.implicitWatchedPaths, ["body.tex"])
        m.project.stopWatching() // the window closed: nothing stays watched, waiting or not
        XCTAssertEqual(m.project.implicitWatchedPaths, [])
    }
}

/// What a bare `DocumentWatcher` delivered (tests).
@MainActor
private final class WatchLog {
    var renamed: [URL] = []
    var changes = 0
}
