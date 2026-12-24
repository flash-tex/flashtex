import FlashTeXCollabCore
@testable import FlashTeXCollabSession
import Foundation
import XCTest

/// The host's text sources during a session (collab-v1 §7.8): files added,
/// renamed, deleted and changed on its disk are told apart from the folder
/// itself and reach the guests; a guest's copy follows without following a
/// link or replacing anything.
@MainActor
final class CollabSourcesTests: XCTestCase {
    private var temp: URL!
    private var fds: [Int32] = []

    override func setUp() async throws {
        temp = FileManager.default.temporaryDirectory.appendingPathComponent("collab-sources-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        for fd in fds { close(fd) }
        fds = []
        try? FileManager.default.removeItem(at: temp)
    }

    private func folder(_ name: String) throws -> (URL, Int32) {
        let u = temp.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
        let fd = CollabBlobFiles.openRoot(u)
        XCTAssertGreaterThanOrEqual(fd, 0)
        fds.append(fd)
        return (u, fd)
    }

    private func put(_ text: String, _ root: URL, _ path: String) throws {
        let u = root.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: u)
    }

    private func move(_ root: URL, _ from: String, _ to: String) throws {
        let u = root.appendingPathComponent(to)
        try FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        try FileManager.default.moveItem(at: root.appendingPathComponent(from), to: u)
    }

    private func delete(_ root: URL, _ path: String) throws { try FileManager.default.removeItem(at: root.appendingPathComponent(path)) }

    private func text(_ root: URL, _ path: String) -> String? {
        (try? Data(contentsOf: root.appendingPathComponent(path))).map { String(decoding: $0, as: UTF8.self) }
    }

    /// A shared folder and its tracker, as the host keeps them: the session's
    /// texts, a clock of our own, and every change applied to `texts`.
    private final class Shared {
        let root: URL
        let fd: Int32
        var tracker: CollabSourceTracker
        var paths: [FileID: String] = [:]
        var texts: [FileID: String] = [:]
        var open: Set<FileID> = []
        var now: TimeInterval = 100
        var limits = CollabBlobs.Limits()
        private var next: UInt8 = 1

        init(root: URL, fd: Int32, _ files: [(String, String)]) {
            self.root = root; self.fd = fd
            tracker = CollabSourceTracker()
            for (path, text) in files {
                let f = id()
                paths[f] = path; texts[f] = text
            }
            tracker = CollabSourceTracker(paths)
        }

        func id() -> FileID { defer { next += 1 }; return FileID(bytes: [UInt8](repeating: next, count: 16)) }
        func file(_ path: String) -> FileID { paths.first { $0.value == path }!.key }

        /// One look at the folder; what it says in words, sorted as it came.
        func look(after: TimeInterval = 0.1) -> [String] {
            now += after
            let scan = CollabSources.scan(rootFD: fd, known: tracker.paths, previous: tracker.identities, limits: limits)
            return tracker.follow(scan, open: open, now: now, text: { self.texts[$0] }).map { change in
                switch change {
                case let .renamed(f, to):
                    defer { paths[f] = to }
                    return "\(paths[f]!) -> \(to)"
                case let .removed(f):
                    return "- \(paths.removeValue(forKey: f)!)"
                case let .edited(f, text):
                    texts[f] = text
                    return "~ \(paths[f]!)"
                case let .added(path, text):
                    let f = id()
                    paths[f] = path; texts[f] = text
                    tracker.shared(f, path: path, identity: scan.files.first { $0.path == path }?.identity)
                    return "+ \(path)"
                case let .restored(f, path, text):
                    paths[f] = path; texts[f] = text
                    tracker.shared(f, path: path, identity: scan.files.first { $0.path == path }?.identity)
                    return "+= \(path)"
                }
            }
        }
    }

    private func sharing(_ files: [(String, String)]) throws -> Shared {
        let (root, fd) = try folder("project")
        for (path, text) in files { try put(text, root, path) }
        let s = Shared(root: root, fd: fd, files)
        XCTAssertEqual(s.look(), [], "what is shared is what is there")
        return s
    }

    // MARK: What happened in the folder

    func testAFileMadeInTheFolderIsAdded() throws {
        let s = try sharing([("main.tex", "main"), ("ch/one.tex", "one")])
        try put("two", s.root, "ch/two.tex")
        try put("@book{a}", s.root, "refs.bib")
        try put("engine", s.root, "flashtex.toml")
        try put("hidden", s.root, ".git/x.tex")
        try put("out", s.root, "build/main.tex")
        try put("x", s.root, "notes.md")
        XCTAssertEqual(s.look(), ["+ ch/two.tex", "+ refs.bib"])
        XCTAssertEqual(s.texts[s.file("ch/two.tex")], "two")
        XCTAssertEqual(s.look(), [])
    }

    func testARenameIsNotADeletionAndANewFile() throws {
        let s = try sharing([("main.tex", "main"), ("one.tex", "one"), ("two.tex", "two")])
        try move(s.root, "one.tex", "chapters/first.tex")
        XCTAssertEqual(s.look(), ["one.tex -> chapters/first.tex"])
        // Renamed and changed at once: still the same file.
        try move(s.root, "two.tex", "second.tex")
        let h = try FileHandle(forWritingTo: s.root.appendingPathComponent("second.tex"))
        try h.seekToEnd(); try h.write(contentsOf: Data(" more".utf8)); try h.close()
        XCTAssertEqual(s.look(), ["two.tex -> second.tex", "~ second.tex"])
        XCTAssertEqual(s.texts[s.file("second.tex")], "two more")
        XCTAssertEqual(s.look(after: 5), [])
    }

    func testTwoFilesThatSwapNames() throws {
        let s = try sharing([("a.tex", "A"), ("b.tex", "B")])
        try move(s.root, "a.tex", "t.tex"); try move(s.root, "b.tex", "a.tex"); try move(s.root, "t.tex", "b.tex")
        // Both names are still there: to the session their texts changed.
        XCTAssertEqual(s.look(), ["~ a.tex", "~ b.tex"])
        XCTAssertEqual([s.texts[s.file("a.tex")], s.texts[s.file("b.tex")]], ["B", "A"])
    }

    func testACopyWhoseOriginalGoesIsARename() throws {
        let s = try sharing([("a.tex", "alpha"), ("b.tex", "beta"), ("e.tex", "")])
        try put("alpha", s.root, "copy.tex"); try delete(s.root, "a.tex")
        XCTAssertEqual(s.look(), ["a.tex -> copy.tex"])
        // Two copies: neither is it, and an empty file is no copy of another.
        try put("beta", s.root, "c1.tex"); try put("beta", s.root, "c2.tex"); try put("", s.root, "empty.tex")
        // The originals' inodes are held so that no new file can get them.
        let held = [open(s.root.appendingPathComponent("b.tex").path, O_RDONLY), open(s.root.appendingPathComponent("e.tex").path, O_RDONLY)]
        defer { held.forEach { close($0) } }
        try delete(s.root, "b.tex"); try delete(s.root, "e.tex")
        XCTAssertEqual(s.look(), ["+ c1.tex", "+ c2.tex", "+ empty.tex"])
        XCTAssertEqual(s.look(after: 1), ["- b.tex", "- e.tex"])
    }

    /// Many editors and tools save by removing the file and writing another.
    func testAFileMissingForAMomentIsNotDeleted() throws {
        let s = try sharing([("main.tex", "main"), ("one.tex", "one")])
        try delete(s.root, "one.tex")
        XCTAssertEqual(s.look(), [])
        XCTAssertTrue(s.tracker.isUnsettled(open: []))
        XCTAssertEqual(s.look(after: 0.5), [], "however often it looks")
        XCTAssertEqual(s.look(after: 0.3), [])
        try put("one, saved", s.root, "one.tex")
        XCTAssertEqual(s.look(), ["~ one.tex"])
        XCTAssertFalse(s.tracker.isUnsettled(open: []))
        // Gone for good, then there again: the same file of the session.
        let file = s.file("one.tex")
        try delete(s.root, "one.tex")
        XCTAssertEqual(s.look(), [], "missing anew")
        XCTAssertEqual(s.look(after: 1), ["- one.tex"])
        XCTAssertFalse(s.tracker.isUnsettled(open: []))
        XCTAssertEqual(s.look(after: 5), [])
        try put("back", s.root, "one.tex")
        XCTAssertEqual(s.look(), ["+= one.tex"])
        XCTAssertEqual(s.file("one.tex"), file)
        XCTAssertEqual(s.look(), [])
    }

    /// `git pull`, a formatter, a script: files no editor shows.
    func testChangesOnDiskAreTakenUnlessTheFileIsOpen() throws {
        let s = try sharing([("main.tex", "main"), ("one.tex", "one"), ("n.tex", "caf\u{e9}")])
        s.open = [s.file("main.tex")]
        try put("main, elsewhere", s.root, "main.tex"); try put("one, pulled", s.root, "one.tex")
        try put("cafe\u{301}", s.root, "n.tex")
        XCTAssertEqual(s.look(), ["~ n.tex", "~ one.tex"].sorted { s.file(String($0.dropFirst(2))) < s.file(String($1.dropFirst(2))) })
        XCTAssertEqual(s.texts[s.file("n.tex")].map { Array($0.utf8) }, Array("cafe\u{301}".utf8), "another normalisation is another text")
        XCTAssertEqual(s.texts[s.file("main.tex")], "main", "an open buffer reloads in the app")
        // Its tab closed: the file is the session's text again.
        s.open = []
        XCTAssertEqual(s.look(), ["~ main.tex"])
        // Written by the session itself: nothing to say.
        s.texts[s.file("one.tex")] = "from a guest"
        try put("from a guest", s.root, "one.tex")
        XCTAssertEqual(s.look(), [])
        // No text: left as it is.
        try Data([0xff, 0xfe, 0x00]).write(to: s.root.appendingPathComponent("one.tex"))
        XCTAssertEqual(s.look(), [])
    }

    /// An open file's rename and deletion are the app's to handle.
    func testAnOpenFileIsLeftToTheApp() throws {
        let s = try sharing([("main.tex", "main"), ("one.tex", "one")])
        let one = s.file("one.tex")
        s.open = [one]
        try move(s.root, "one.tex", "first.tex")
        XCTAssertEqual(s.look(), [], "not another file: the tab is about to follow")
        XCTAssertTrue(s.tracker.isUnsettled(open: s.open))
        s.tracker.renamed(one, to: "first.tex"); s.paths[one] = "first.tex"
        XCTAssertEqual(s.look(), [])
        XCTAssertFalse(s.tracker.isUnsettled(open: s.open))
        // The app does not follow (another folder's main file, say): a new file.
        try move(s.root, "first.tex", "sub/first.tex")
        XCTAssertEqual(s.look(), [])
        XCTAssertEqual(s.look(after: 1), ["+ sub/first.tex"])
        XCTAssertFalse(s.tracker.isUnsettled(open: s.open), "an open file is never deleted under its tab")
        XCTAssertEqual(s.look(after: 9), [])
        s.open = []
        XCTAssertTrue(s.tracker.isUnsettled(open: s.open))
        XCTAssertEqual(s.look(), ["- first.tex"])
    }

    func testWhatTheWalkDoesNotReachIsNotMissing() throws {
        let (root, fd) = try folder("project")
        for (path, text) in [("main.tex", "main"), ("build/kept.tex", "kept"), ("z.tex", "z")] { try put(text, root, path) }
        // `build/kept.tex` was open when the session started.
        let s = Shared(root: root, fd: fd, [("main.tex", "main"), ("build/kept.tex", "kept"), ("z.tex", "z")])
        s.limits.scanMaxEntries = 2
        XCTAssertEqual(s.look(), [])
        XCTAssertEqual(s.look(after: 5), [])
        XCTAssertFalse(s.tracker.isUnsettled(open: []))
        try delete(root, "z.tex"); try delete(root, "build/kept.tex")
        XCTAssertEqual(s.look(), [])
        XCTAssertEqual(s.look(after: 1).sorted(), ["- build/kept.tex", "- z.tex"])
    }

    func testNamesThatAreOneFileOnAGuestsDiskAndLinksAreNotAdded() throws {
        let s = try sharing([("main.tex", "main"), ("one.tex", "one")])
        try put("outside", temp, "outside/secret.tex")
        try FileManager.default.createSymbolicLink(at: s.root.appendingPathComponent("l.tex"), withDestinationURL: temp.appendingPathComponent("outside/secret.tex"))
        try FileManager.default.createSymbolicLink(at: s.root.appendingPathComponent("d"), withDestinationURL: temp.appendingPathComponent("outside"))
        #if os(Linux) // a disk that tells them apart
        try put("ONE", s.root, "One.tex")
        #endif
        XCTAssertEqual(s.look(), [])
        // A shared file replaced by a link is gone, and stays unread.
        try delete(s.root, "one.tex")
        #if os(Linux)
        try delete(s.root, "One.tex")
        #endif
        try FileManager.default.createSymbolicLink(at: s.root.appendingPathComponent("one.tex"), withDestinationURL: temp.appendingPathComponent("outside/secret.tex"))
        XCTAssertEqual(s.look(), [])
        XCTAssertEqual(s.look(after: 1), ["- one.tex"])
    }

    func testARenameInCaseAloneIsFollowed() throws {
        let s = try sharing([("main.tex", "main"), ("one.tex", "one")])
        try move(s.root, "one.tex", "One.tex")
        XCTAssertEqual(s.look(), ["one.tex -> One.tex"])
    }

    func testAFileLeftOutIsOfferedOnce() throws {
        let s = try sharing([("main.tex", "main")])
        XCTAssertTrue(s.tracker.leaveOut("big.tex"))
        XCTAssertFalse(s.tracker.leaveOut("big.tex"))
        try put("big", s.root, "big.tex")
        XCTAssertEqual(s.look(), [])
        try delete(s.root, "big.tex")
        XCTAssertEqual(s.look(), [])
        try put("small", s.root, "big.tex")
        XCTAssertEqual(s.look(), ["+ big.tex"], "another file, later")
    }

    // MARK: A guest's copy

    func testRenamesInTheCopyReplaceNothing() throws {
        let (root, fd) = try folder("copy")
        for (path, t) in [("a.tex", "A"), ("b.tex", "B"), ("c.tex", "C"), ("mine.tex", "mine")] { try put(t, root, path) }
        let done = CollabSources.rename(rootFD: fd, [("a.tex", "b.tex"), ("b.tex", "a.tex"), ("c.tex", "mine.tex"), ("no.tex", "x.tex")])
        XCTAssertEqual(done, [0, 1], "two swap; a name that is taken is not")
        XCTAssertEqual(["a.tex", "b.tex", "c.tex", "mine.tex"].map { text(root, $0) }, ["B", "A", "C", "mine"])
        XCTAssertEqual(CollabSources.rename(rootFD: fd, [("a.tex", "new/deep/a.tex")]), [0])
        XCTAssertEqual(text(root, "new/deep/a.tex"), "B")
        try put("", temp, "outside/x.tex")
        try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("d"), withDestinationURL: temp.appendingPathComponent("outside"))
        for bad in ["d/b.tex", "../b.tex", ".b.tex", "b.sh", "flashtex.toml", "x/../b.tex", "/tmp/b.tex"] {
            XCTAssertEqual(CollabSources.rename(rootFD: fd, [("b.tex", bad)]), [], bad)
        }
        XCTAssertEqual(CollabSources.rename(rootFD: fd, [("d/x.tex", "x.tex")]), [], "through a link")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path).sorted(), ["b.tex", "c.tex", "d", "mine.tex", "new"],
                       "nothing left behind")
    }

    func testRemovingFromTheCopy() throws {
        let (root, fd) = try folder("copy")
        try put("A", root, "ch/a.tex"); try put("s", temp, "outside/s.tex"); try put("sh", root, "run.sh")
        try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("l.tex"), withDestinationURL: temp.appendingPathComponent("outside/s.tex"))
        try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("d"), withDestinationURL: temp.appendingPathComponent("outside"))
        XCTAssertTrue(CollabSources.remove(rootFD: fd, path: "ch/a.tex"))
        XCTAssertNil(text(root, "ch/a.tex"))
        XCTAssertFalse(CollabSources.remove(rootFD: fd, path: "l.tex"))
        XCTAssertFalse(CollabSources.remove(rootFD: fd, path: "run.sh"))
        _ = CollabSources.remove(rootFD: fd, path: "d/s.tex")
        XCTAssertEqual(text(temp, "outside/s.tex"), "s")
        XCTAssertEqual(text(root, "run.sh"), "sh")
        XCTAssertNil(CollabSources.identity(rootFD: fd, path: "l.tex"))
        XCTAssertNil(CollabSources.identity(rootFD: fd, path: "d/s.tex"))
    }

    // MARK: Over the session

    func testTheHubsFilesReachItsGuests() throws {
        let h = try Harness(text: "main")
        let one = try h.hubSession.shareFile(path: "one.tex", text: "one")
        try h.start(self)
        let g = h.guest(name: "Bob"), s = try XCTUnwrap(join(g))
        waitUntil(5, "both files") { s.textFiles.map(\.path) == ["main.tex", "one.tex"] && s.text(of: one) == "one" }
        var told = 0
        s.onFilesChanged = { told += 1 }

        try h.hubSession.renameFile(one, to: "chapters/first.tex")
        waitUntil(5, "rename") { s.path(of: one) == "chapters/first.tex" }
        let two = try h.hubSession.shareFile(path: "two.tex", text: "two")
        waitUntil(5, "new file") { s.text(of: two) == "two" }
        // The guest's edits of the renamed file go on.
        s.binding(for: one)?.localReplace(0..<0, with: "Bob: ")
        waitUntil(5, "edit") { h.hubSession.text(of: one) == "Bob: one" }
        // A change on the host's disk: only what differs is replaced.
        h.hubSession.adopt("Bob: one and more", in: one)
        waitUntil(5, "disk edit") { s.text(of: one) == "Bob: one and more" }

        try h.hubSession.removeFile(one)
        waitUntil(5, "removal") { s.textFiles.map(\.path) == ["main.tex", "two.tex"] }
        try h.hubSession.restoreFile(one, path: "one.tex", text: "again")
        waitUntil(5, "restored") { s.textFiles.map(\.path) == ["main.tex", "one.tex", "two.tex"] && s.text(of: one) == "again" }
        XCTAssertGreaterThanOrEqual(told, 4)
        XCTAssertEqual(h.hubSession.project.digest, s.project.digest)

        // Someone who joins later sees what there is now.
        let late = h.guest(name: "Eve"), ls = try XCTUnwrap(join(late))
        waitUntil(5, "late joiner") { ls.textFiles.map(\.path) == ["main.tex", "one.tex", "two.tex"] && ls.text(of: one) == "again" }
        late.leave(); g.leave(); h.hub.stop()
    }

    func testOnlyTheHubChangesTheFiles() throws {
        let h = try Harness(text: "main")
        try h.start(self)
        let g = h.guest(name: "Mallory"), s = try XCTUnwrap(join(g))
        waitUntil(5, "main") { s.text(of: h.file) == "main" }
        XCTAssertThrowsError(try s.renameFile(h.file, to: "x.tex"))
        XCTAssertThrowsError(try s.removeFile(h.file))
        XCTAssertThrowsError(try s.restoreFile(h.file, path: "x.tex", text: ""))
        // Nor when its app does it anyway (§7.4).
        s.enqueue(try s.project.fileOp { try $0.rename(h.file, to: "x.tex") })
        s.flush()
        s.binding(for: h.file)?.localReplace(0..<0, with: "edit ")
        waitUntil(5, "edit") { h.hubSession.text(of: h.file) == "edit main" }
        XCTAssertEqual(h.hubSession.path(of: h.file), "main.tex")
        g.leave(); h.hub.stop()
    }
}
