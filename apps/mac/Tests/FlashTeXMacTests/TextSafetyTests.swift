import XCTest
@testable import FlashTeXMac

/// What was typed is never the only copy that goes: text kept after a crash or
/// a failed save, typing that no save writes, and a member's save still out.
/// Real files in a temp folder; a relaunch is a new model on the same store.
@MainActor
final class TextSafetyTests: XCTestCase {
    private var root = URL(fileURLWithPath: "/")
    /// What the app keeps for itself: snapshots, versions, engine copies.
    private var kept: URL { root.deletingLastPathComponent().appendingPathComponent(root.lastPathComponent + "-kept") }
    private var env = EnvironmentOverride()
    private var main: URL { root.appendingPathComponent("main.tex") }
    private var one: URL { root.appendingPathComponent("ch/one.tex") }
    private let source = "\\begin{document}\\input{ch/one}\\end{document}\n"
    private let autosave = EditorPreferences.shared.autosave

    override func setUp() async throws {
        OwnerStateGuard.install()
        root = FileManager.default.temporaryDirectory.appendingPathComponent("text-safety-\(UUID().uuidString)").resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: root.appendingPathComponent("ch"), withIntermediateDirectories: true)
        try source.write(to: main, atomically: true, encoding: .utf8)
        try "One.\n".write(to: one, atomically: true, encoding: .utf8)
        VersionHistoryRecorder.shared.directoryOverride = kept.appendingPathComponent("versions")
        env.set("FLASHTEX_V3_CACHE", kept.appendingPathComponent("engine").path)
        EditorPreferences.shared.autosave = true
    }

    override func tearDown() async throws {
        chmod(root.path, 0o755)
        VersionHistoryRecorder.shared.directoryOverride = nil
        EditorPreferences.shared.autosave = autosave
        env.restore()
        try? FileManager.default.removeItem(at: root)
        try? FileManager.default.removeItem(at: kept)
    }

    private func disk(_ url: URL) throws -> String { try String(contentsOf: url, encoding: .utf8) }

    /// The app, started (again) on the project.
    private func launch(chapter: Bool = false, policy: DocumentFilesState.HelperPolicy = .disabled(reason: "test: direct")) async throws -> ShellModel {
        let model = ShellModel()
        model.files.policy = policy
        model.dirtySnapshots.directory = kept.appendingPathComponent("snapshots")
        XCTAssertEqual(model.openTex(at: main), .opened)
        if chapter {
            _ = await model.project.openDocument("ch/one.tex")
            model.project.switchDocument(to: "ch/one.tex")
        }
        return model
    }

    /// The app goes away, without quitting. (Its store has written what it was given.)
    private func crash(_ model: ShellModel) { _ = model.dirtySnapshots.all() }

    private func offered(_ model: ShellModel) -> [String] { model.files.offeredSnapshots.map(\.text) }

    /// The disk was full, the app went away; after the next launch one typed
    /// letter was saved, and that save removed the kept text and its offer.
    func testTextAFailedSaveKeptStaysOnOfferAfterTheNextLaunchSaves() async throws {
        let mine = source + "% an hour of work\n"
        let before = try await launch()
        chmod(root.path, 0o555)
        before.updateActiveText(mine)
        XCTAssertFalse(before.saveTex())
        crash(before)
        chmod(root.path, 0o755)

        let after = try await launch()
        XCTAssertEqual(offered(after), [mine])
        after.updateActiveText(source + "x")
        after.flushPendingAutosave()
        XCTAssertEqual(try disk(main), source + "x")
        XCTAssertEqual(offered(after), [mine], "still on offer")
        let next = try await launch()
        XCTAssertEqual(offered(next), [mine], "and at the launch after that")
        next.restoreDirtySnapshot(try XCTUnwrap(next.files.offeredSnapshots.first))
        XCTAssertEqual(next.activeText, mine)
        crash(next) // restored, and not saved yet
        let again = try await launch()
        XCTAssertEqual(offered(again), [mine])
    }

    /// Text on offer from before, and then the same file is kept once more, and
    /// again after a crash: all are offered, whatever Version History keeps
    /// (nothing here), until the user restores or discards each.
    func testEveryTextKeptOfAFileIsOfferedUntilItIsRestoredOrDiscarded() async throws {
        let keeps = VersionHistoryRecorder.shared.enabled
        VersionHistoryRecorder.shared.enabled = false
        defer { VersionHistoryRecorder.shared.enabled = keeps }
        let first = try await launch()
        first.preserveDirtyText(source + "% first\n", at: main, reason: "quit without saving")
        let second = try await launch()
        XCTAssertEqual(offered(second), [source + "% first\n"])
        second.updateActiveText(source + "% second\n")
        second.preserveDirtyBuffers(reason: "quit without saving")
        let third = try await launch()
        XCTAssertEqual(offered(third), [source + "% second\n", source + "% first\n"])
        chmod(root.path, 0o555)
        third.updateActiveText(source + "% third\n")
        XCTAssertFalse(third.saveTex())
        crash(third)
        chmod(root.path, 0o755)
        let fourth = try await launch()
        XCTAssertEqual(offered(fourth), ["third", "second", "first"].map { source + "% \($0)\n" })

        fourth.discardDirtySnapshot(fourth.files.offeredSnapshots[1])
        fourth.restoreDirtySnapshot(fourth.files.offeredSnapshots[1])
        XCTAssertEqual(fourth.activeText, source + "% first\n")
        XCTAssertTrue(fourth.saveTex())
        XCTAssertEqual(offered(fourth), [source + "% third\n"])
        let fifth = try await launch()
        XCTAssertEqual(offered(fifth), [source + "% third\n"])
    }

    /// A document that stays open is kept each time its save is refused: that
    /// is one text as it changes, not one more offer each time.
    func testAnOpenDocumentKeptAgainIsOneOffer() async throws {
        let model = try await launch(chapter: true)
        try "Theirs.\n".write(to: one, atomically: true, encoding: .utf8)
        for text in ["One, a.\n", "One, b.\n", "One, c.\n"] {
            model.updateActiveText(text)
            guard case .conflict = model.project.saveDocumentNow("ch/one.tex") else { return XCTFail(model.project.status) }
        }
        model.preserveDirtyBuffers(reason: "quit without saving")
        let next = try await launch(chapter: true)
        XCTAssertEqual(offered(next), ["One, c.\n"])
    }

    /// Without the bundled helper the app writes the file itself: off the main
    /// thread, and on the disk before the old file goes, so a power cut or a
    /// disk that fails leaves the old one whole.
    func testADirectSaveIsOnTheDiskBeforeItReplacesTheFile() async throws {
        let real = DocumentFilesState.forceToDisk, file = main, seen = Seen()
        defer { DocumentFilesState.forceToDisk = real }
        DocumentFilesState.forceToDisk = { fd in
            seen.note((try? String(contentsOf: file, encoding: .utf8)) ?? "gone")
            return EIO
        }
        let model = try await launch()
        model.updateActiveText(source + "% mine\n")
        XCTAssertTrue(model.saveEntryTexInBackground())
        XCTAssertTrue(model.files.backgroundSavesInFlight, "not made on the main thread")
        try await ShellModelBridgeTests.waitUntil { !model.files.backgroundSavesInFlight }
        XCTAssertEqual(seen.texts, [source], "the old file was still there")
        XCTAssertEqual(seen.onMain, false)
        XCTAssertEqual(try disk(main), source)
        XCTAssertEqual(model.files.saveFailures.count, 1)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path).sorted(), ["ch", "main.tex"])

        DocumentFilesState.forceToDisk = real
        XCTAssertTrue(model.saveEntryTexInBackground())
        try await ShellModelBridgeTests.waitUntil { !model.files.backgroundSavesInFlight }
        XCTAssertEqual(try disk(main), source + "% mine\n")
        XCTAssertFalse(model.isDirty)
    }

    private final class Seen: @unchecked Sendable {
        private(set) var texts: [String] = []
        private(set) var onMain: Bool?
        func note(_ text: String) { texts.append(text); onMain = Thread.isMainThread }
    }

    /// With autosave off, and while a file waits for the answer to a change on
    /// disk, no save runs: what was typed was in memory alone.
    func testTypingThatNoSaveWritesSurvivesACrash() async throws {
        EditorPreferences.shared.autosave = false
        let off = try await launch(chapter: true)
        off.updateActiveText("One, mine.\n")
        off.flushPendingAutosave(inBackground: true)
        crash(off)
        let afterOff = try await launch(chapter: true)
        XCTAssertEqual(offered(afterOff), ["One, mine.\n"])
        XCTAssertEqual(try disk(one), "One.\n", "autosave is off: the file is not written")

        EditorPreferences.shared.autosave = true
        try "Theirs.\n".write(to: one, atomically: true, encoding: .utf8)
        afterOff.updateActiveText("One, two.\n")
        guard case .conflict = afterOff.project.saveDocumentNow("ch/one.tex") else { return XCTFail(afterOff.project.status) }
        afterOff.updateActiveText("One, two, three.\n")
        afterOff.flushPendingAutosave(inBackground: true)
        crash(afterOff)
        let afterConflict = try await launch(chapter: true)
        XCTAssertEqual(offered(afterConflict), ["One, two, three.\n", "One, mine.\n"], "one text of the open document, and the one on offer before")
        XCTAssertEqual(try disk(one), "Theirs.\n")
    }

    /// The autosave waits for a pause in the typing: what was typed without one
    /// was in memory alone, however long it took.
    func testTypingWithoutAPauseSurvivesACrash() async throws {
        let model = try await launch(chapter: true)
        model.autosaveSuppressed = false
        model.autosaveDelay = 3600 // no pause comes
        model.typingCopyDelay = 0.2
        var typed = "One."
        for _ in 0..<200 where model.dirtySnapshots.running.isEmpty {
            typed += "x"
            model.updateActiveText(typed)
            try await Task.sleep(for: .milliseconds(20))
        }
        crash(model)
        let next = try await launch(chapter: true)
        XCTAssertEqual(offered(next), [typed])
        XCTAssertEqual(try disk(one), "One.\n", "the file waits for the pause")
        model.cancelPendingAutosave()
    }

    /// A chapter's save is slow; its edit is undone meanwhile. The watcher then
    /// reports the save's own write, and the undone text came back.
    func testAChaptersOwnSaveIsNotReadBackOverWhatWasDoneMeanwhile() async throws {
        let gate = root.appendingPathComponent(".gate")
        let model = try await launch(chapter: true)
        model.files.policy = .executable(DocumentFilesTests.python, arguments: [DocumentFilesTests.fakeHelper.path, "--mode", "gate", "--gate", gate.path])
        model.updateActiveText("One, more.\n")
        XCTAssertTrue(model.project.saveDocumentInBackground("ch/one.tex"))
        try await ShellModelBridgeTests.waitUntil { (try? self.disk(self.one)) == "One, more.\n" }
        model.updateActiveText("One.\n") // undone
        XCTAssertFalse(model.project.memberChangedOnDisk("ch/one.tex"), "the app's own write")
        XCTAssertEqual(model.activeText, "One.\n")
        try Data().write(to: gate)
        try await ShellModelBridgeTests.waitUntil { !model.files.backgroundSavesInFlight }
        XCTAssertEqual(model.activeText, "One.\n")
        XCTAssertTrue(model.project.isDirty("ch/one.tex"), "to be saved")
        model.files.detachHelper()
    }

    /// A chapters folder that was a link becomes a real folder while the
    /// project is open (a branch is checked out): the engine's copy still
    /// linked to it, and closing a chapter's tab deleted the user's file.
    func testClosingAChapterNeverTouchesTheProjectsFile() throws {
        let fm = FileManager.default
        let project = root.appendingPathComponent("linked"), folder = project.appendingPathComponent("parts")
        try fm.createDirectory(at: project.appendingPathComponent("real"), withIntermediateDirectories: true)
        try fm.createSymbolicLink(atPath: folder.path, withDestinationPath: "real")
        let copy = EngineV3Mirror(source: project, session: 9_800 + Int.random(in: 0 ..< 100))
        defer { try? fm.removeItem(at: copy.base) }
        copy.clear()
        _ = copy.sync(except: [])
        try fm.removeItem(at: folder)
        try fm.createDirectory(at: folder, withIntermediateDirectories: true)
        let part = folder.appendingPathComponent("a.tex")
        try "On disk.\n".write(to: part, atomically: true, encoding: .utf8)
        copy.relink("parts/a.tex")
        XCTAssertEqual(try? disk(part), "On disk.\n")
        XCTAssertEqual(try? disk(copy.root.appendingPathComponent("parts/a.tex")), "On disk.\n")
    }
}
