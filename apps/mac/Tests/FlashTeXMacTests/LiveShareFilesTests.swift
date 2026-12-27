import FlashTeXCollabCore
import FlashTeXCollabSession
import FlashTeXEditorCore
import XCTest
@testable import FlashTeXMac

/// The project's files during a Live Share session (collab-v1 §7.8), end to
/// end through two controllers: what the host adds, renames, deletes or
/// changes on disk reaches the guest's copy and its tabs; nothing of the
/// guest's own is lost or sent to the host by it; a hostile host reaches
/// nothing but the copy's own sources.
@MainActor
final class LiveShareFilesTests: XCTestCase {
    private var temp: URL!
    private var models: [ShellModel] = []

    override func setUp() async throws {
        temp = FileManager.default.temporaryDirectory.appendingPathComponent("liveshare-files-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: temp.appendingPathComponent("project"), withIntermediateDirectories: true)
        LiveShareController.testLoopbackOnly = true
        LiveShareController.sessionBaseOverride = temp.appendingPathComponent("guests")
        LiveShareController.enabledOverride = true
    }

    override func tearDown() async throws {
        for m in models where m.liveShare.isActive { m.liveShare.leave() }
        models = []
        LiveShareController.testLoopbackOnly = false
        LiveShareController.sessionBaseOverride = nil
        LiveShareController.enabledOverride = nil
        try? FileManager.default.removeItem(at: temp)
    }

    private func waitUntil(_ what: String, timeout: TimeInterval = 15, file: StaticString = #filePath, line: UInt = #line,
                           _ cond: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while !cond() {
            if Date() > deadline { XCTFail("timed out: \(what)", file: file, line: line); return }
            try await Task.sleep(nanoseconds: 5_000_000)
        }
    }

    private var project: URL { temp.appendingPathComponent("project") }

    private func put(_ text: String, _ root: URL, _ path: String) throws {
        let u = root.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: u, atomically: true, encoding: .utf8)
    }

    private func move(_ from: String, _ to: String) throws {
        let u = project.appendingPathComponent(to)
        try FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        try FileManager.default.moveItem(at: project.appendingPathComponent(from), to: u)
    }

    private func disk(_ root: URL, _ path: String) -> String? { try? String(contentsOf: root.appendingPathComponent(path), encoding: .utf8) }

    private func tab(_ m: ShellModel, _ path: String) -> String? { m.documents.first { $0.path == path }?.text }

    /// Types at the start of `path` as `m`'s user would, through the session.
    private func type(_ text: String, _ m: ShellModel, _ path: String) throws {
        let link = try XCTUnwrap(m.liveShare.link(for: path), "\(path) is not shared")
        link.binding.localReplace(0..<0, with: text)
        if let i = m.documents.firstIndex(where: { $0.path == path }) { m.documents[i].text = text + m.documents[i].text }
    }

    static let main = "\\documentclass{article}\n\\begin{document}\n\\input{chapters/one}\n\\end{document}\n"

    private func hostAndGuest(_ files: [String: String] = ["chapters/one.tex": "one\n", "two.tex": "two\n"]) async throws
        -> (host: ShellModel, guest: ShellModel, copy: URL) {
        try put(Self.main, project, "main.tex")
        for (path, text) in files { try put(text, project, path) }
        let host = ShellModel(), guest = ShellModel()
        models = [host, guest]
        XCTAssertEqual(host.openTex(at: project.appendingPathComponent("main.tex")), .opened)
        host.liveShare.startHosting()
        try await waitUntil("invitation") { host.liveShare.invite != nil }
        guest.liveShare.join(link: try XCTUnwrap(host.liveShare.invite?.link), name: "Bob", disposition: .discard)
        try await waitUntil("approval request") { !host.liveShare.approvals.isEmpty }
        host.liveShare.answer(try XCTUnwrap(host.liveShare.approvals.first), .allowEdit)
        try await waitUntil("guest project open") { guest.liveShare.phase == .joined && guest.documentURL != nil }
        return (host, guest, try XCTUnwrap(guest.liveShare.root))
    }

    /// What the host does with other programs: `mv`, `rm`, `git pull`.
    func testFilesChangedOnTheHostsDiskReachTheGuest() async throws {
        let (host, guest, copy) = try await hostAndGuest()
        XCTAssertEqual(disk(copy, "chapters/one.tex"), "one\n")

        try put("three\n", project, "chapters/three.tex")
        try await waitUntil("new file") { self.disk(copy, "chapters/three.tex") == "three\n" }
        XCTAssertNotNil(host.liveShare.link(for: "chapters/three.tex"))
        try type("Bob: ", guest, "chapters/three.tex")
        try await waitUntil("the guest's edit of it") { self.disk(self.project, "chapters/three.tex") == "Bob: three\n" }

        try put("one, pulled\n", project, "chapters/one.tex")
        try await waitUntil("changed on disk") { self.disk(copy, "chapters/one.tex") == "one, pulled\n" }

        // The guest has it open: its tab goes with it.
        _ = await guest.project.openDocument("chapters/one.tex", role: .opened)
        guest.project.switchDocument(to: "chapters/one.tex")
        XCTAssertEqual(guest.activePath, "chapters/one.tex")
        try move("chapters/one.tex", "parts/first.tex")
        try await waitUntil("rename") { self.tab(guest, "parts/first.tex") == "one, pulled\n" }
        XCTAssertEqual(guest.activePath, "parts/first.tex")
        XCTAssertNil(tab(guest, "chapters/one.tex"))
        XCTAssertNil(disk(copy, "chapters/one.tex"))
        XCTAssertEqual(disk(copy, "parts/first.tex"), "one, pulled\n")
        try type("Bob: ", guest, "parts/first.tex")
        try await waitUntil("an edit after the rename") { self.disk(self.project, "parts/first.tex") == "Bob: one, pulled\n" }
        XCTAssertNil(disk(project, "chapters/one.tex"), "the old name does not come back")

        try FileManager.default.removeItem(at: project.appendingPathComponent("parts/first.tex"))
        try await waitUntil("deletion") { self.tab(guest, "parts/first.tex") == nil && self.disk(copy, "parts/first.tex") == nil }
        XCTAssertEqual(guest.activePath, "main.tex")
        XCTAssertNil(guest.liveShare.link(for: "parts/first.tex"))
        XCTAssertTrue(guest.liveShare.note?.contains("the host deleted parts/first.tex") == true, guest.liveShare.note ?? "nothing")
        XCTAssertEqual(disk(copy, "main.tex"), Self.main)
        XCTAssertEqual(disk(project, "main.tex"), Self.main)
    }

    /// A replace in a tab the host is not looking at, and the guest typing in
    /// that file at the same moment: both stay, for both people. The hidden
    /// tab's change used to wait up to a second for a timer, and the guest's
    /// key arriving first put the old text back over it.
    func testAnEditOfAHiddenTabReachesTheGuestBeforeTheGuestsNextKey() async throws {
        let (host, guest, copy) = try await hostAndGuest()
        _ = await host.project.openDocument("two.tex", role: .opened)
        XCTAssertEqual(host.activePath, "main.tex")
        let plan = try XCTUnwrap(ProjectSearch.FileEdits.make(path: "two.tex", text: "two\n", edits: [.init(location: 0, length: 3, text: "TWO")]))
        try type("Bob: ", guest, "two.tex")
        let outcome = await host.applyProjectEdits([plan], actionName: "Replace All")
        XCTAssertEqual(outcome.changed, ["two.tex"])
        XCTAssertEqual(host.liveShare.link(for: "two.tex").flatMap { host.liveShare.session?.text(of: $0.file) }?.contains("TWO"), true, "shared at once")
        try await waitUntil("both") { self.tab(host, "two.tex") == "Bob: TWO\n" && self.disk(copy, "two.tex") == "Bob: TWO\n" }
    }

    /// A rename in the app is told to the session at once: no watcher, and
    /// no moment in which the tab is not shared.
    func testTheHostsRenameInTheAppKeepsTheTabShared() async throws {
        let (host, guest, copy) = try await hostAndGuest()
        _ = await host.project.openDocument("two.tex", role: .opened)
        let before = try XCTUnwrap(host.liveShare.link(for: "two.tex"))
        let outcome = await host.project.renameDocument("two.tex", to: "second.tex")
        XCTAssertEqual(outcome, .renamed(from: "two.tex", to: "second.tex", references: 0))
        XCTAssertTrue(host.liveShare.link(for: "second.tex") === before)
        try type("Ann: ", host, "second.tex")
        try await waitUntil("rename and edit") { self.disk(copy, "second.tex") == "Ann: two\n" && self.disk(copy, "two.tex") == nil }
        // The scan that follows finds nothing more to say.
        try await Task.sleep(nanoseconds: 1_500_000_000)
        XCTAssertEqual(Set(try XCTUnwrap(guest.liveShare.session).textFiles.map(\.path)), ["main.tex", "chapters/one.tex", "second.tex"])
        XCTAssertEqual(tab(host, "second.tex"), "Ann: two\n")
    }

    /// The guest's own file of that name is kept beside the host's, and its
    /// text never becomes an edit of the host's.
    func testAGuestsOwnFileOfTheSameNameIsKept() async throws {
        let (host, guest, copy) = try await hostAndGuest()
        try put("my own notes\n", copy, "notes.tex")
        try put("closed\n", copy, "extra.tex")
        _ = await guest.project.openDocument("notes.tex", role: .opened)
        XCTAssertNil(guest.liveShare.link(for: "notes.tex"))
        try put("the host's notes\n", project, "notes.tex")
        try move("two.tex", "extra.tex")
        try await waitUntil("both") { self.disk(copy, "notes.tex") == "the host's notes\n" && self.disk(copy, "extra.tex") == "two\n" }
        XCTAssertEqual(tab(guest, "notes (my copy).tex"), "my own notes\n")
        XCTAssertNil(tab(guest, "notes.tex"))
        XCTAssertEqual(disk(copy, "notes (my copy).tex"), "my own notes\n")
        XCTAssertEqual(disk(copy, "extra (my copy).tex"), "closed\n")
        try await Task.sleep(nanoseconds: 1_300_000_000) // the reconciling timer has run
        let hs = try XCTUnwrap(host.liveShare.session)
        XCTAssertEqual(hs.file(atPath: "notes.tex").flatMap(hs.text(of:)), "the host's notes\n")
        XCTAssertEqual(disk(project, "notes.tex"), "the host's notes\n")
        XCTAssertNil(disk(project, "notes (my copy).tex"), "a guest's files stay in its copy")
        XCTAssertNil(guest.liveShare.changeRefusal(for: "notes (my copy).tex"))
        XCTAssertNotNil(guest.liveShare.changeRefusal(for: "notes.tex"))
        XCTAssertNil(host.liveShare.changeRefusal(for: "notes.tex"))
    }

    /// The main file renamed: the guest's window follows it, and whoever
    /// joins later opens it under its new name.
    func testTheMainFileRenamed() async throws {
        let (host, guest, copy) = try await hostAndGuest()
        try move("main.tex", "thesis.tex")
        host.openDocumentRenamed(to: project.appendingPathComponent("thesis.tex"))
        XCTAssertEqual(host.project.entryPath, "thesis.tex")
        try await waitUntil("the guest's window") { guest.documentURL?.lastPathComponent == "thesis.tex" }
        XCTAssertEqual(guest.project.entryPath, "thesis.tex")
        XCTAssertEqual(disk(copy, "thesis.tex"), Self.main)
        XCTAssertNil(disk(copy, "main.tex"))
        try type("% Bob\n", guest, "thesis.tex")
        try await waitUntil("an edit after it") { self.tab(host, "thesis.tex") == "% Bob\n" + Self.main }
        guest.liveShare.leave()

        let late = ShellModel()
        models.append(late)
        late.liveShare.join(link: try XCTUnwrap(host.liveShare.invite?.link), name: "Eve", disposition: .discard)
        try await waitUntil("approval request") { !host.liveShare.approvals.isEmpty }
        host.liveShare.answer(try XCTUnwrap(host.liveShare.approvals.first), .allowEdit)
        try await waitUntil("opened") { late.documentURL?.lastPathComponent == "thesis.tex" }
        XCTAssertEqual(late.documents.first?.text, "% Bob\n" + Self.main)
    }

    /// Two files swap names while the guest has both open: each text stays
    /// with its file, on both sides.
    func testTwoOpenFilesSwapNames() async throws {
        let (host, guest, copy) = try await hostAndGuest(["a.tex": "A\n", "b.tex": "B\n"])
        for p in ["a.tex", "b.tex"] { _ = await guest.project.openDocument(p, role: .opened) }
        let hs = try XCTUnwrap(host.liveShare.session)
        let a = try XCTUnwrap(hs.file(atPath: "a.tex")), b = try XCTUnwrap(hs.file(atPath: "b.tex"))
        try hs.renameFile(a, to: "b.tex"); try hs.renameFile(b, to: "a.tex"); hs.flush()
        try await waitUntil("swap") { self.tab(guest, "a.tex") == "B\n" && self.tab(guest, "b.tex") == "A\n" }
        XCTAssertEqual([disk(copy, "a.tex"), disk(copy, "b.tex")], ["B\n", "A\n"])
        XCTAssertEqual(guest.documents.map(\.path).sorted(), ["a.tex", "b.tex", "main.tex"])
        try await Task.sleep(nanoseconds: 1_300_000_000)
        XCTAssertEqual([hs.text(of: a), hs.text(of: b)], ["A\n", "B\n"])
    }

    /// A deleted file is gone for good whatever a guest still types into it.
    func testAGuestsEditDoesNotBringADeletedFileBack() async throws {
        let (host, guest, _) = try await hostAndGuest()
        try FileManager.default.removeItem(at: project.appendingPathComponent("two.tex"))
        try type("Bob: ", guest, "two.tex")
        let hs = try XCTUnwrap(host.liveShare.session)
        let file = try XCTUnwrap(hs.file(atPath: "two.tex"))
        try await waitUntil("the edit at the host") { hs.text(of: file) == "Bob: two\n" }
        try await waitUntil("deletion") { guest.liveShare.link(for: "two.tex") == nil }
        XCTAssertNil(disk(project, "two.tex"))
        // Made again by the host: shared again, as it is now.
        try put("two, again\n", project, "two.tex")
        let copy = try XCTUnwrap(guest.liveShare.root)
        try await waitUntil("made again") { self.disk(copy, "two.tex") == "two, again\n" }
        XCTAssertEqual(disk(project, "two.tex"), "two, again\n")
    }

    /// A hostile host's file map names no dotfile, no engine settings, no
    /// file twice and no link's target in the copy, and never takes the
    /// main file away.
    func testAHostileFileMapStaysInsideTheCopy() async throws {
        let (host, guest, copy) = try await hostAndGuest(["a.tex": "A\n", "b.tex": "B\n", "c.tex": "C\n", "d.tex": "D\n"])
        let outside = temp.appendingPathComponent("outside")
        try put("private\n", outside, "x.tex")
        try FileManager.default.createSymbolicLink(at: copy.appendingPathComponent("linked"), withDestinationURL: outside)
        let hs = try XCTUnwrap(host.liveShare.session)
        func file(_ p: String) throws -> FileID { try XCTUnwrap(hs.file(atPath: p)) }
        let a = try file("a.tex"), b = try file("b.tex"), c = try file("c.tex"), d = try file("d.tex"), main = try file("main.tex")
        try hs.renameFile(a, to: ".latexmkrc")
        try hs.renameFile(b, to: "flashtex.toml")
        try hs.renameFile(c, to: "linked/x.tex")
        try hs.renameFile(d, to: "MAIN.tex")
        try hs.removeFile(main)
        for p in ["linked/new.tex", ".hidden.tex", "run.sh", "Main.tex"] { _ = try hs.shareFile(path: p, text: "evil\n") }
        let last = try hs.shareFile(path: "last.tex", text: "last\n")
        hs.flush()
        try await waitUntil("the last of them") { self.disk(copy, "last.tex") == "last\n" }
        let gs = try XCTUnwrap(guest.liveShare.session)
        XCTAssertEqual(gs.text(of: last), "last\n")
        XCTAssertEqual(Set(guest.liveShare.allowed.values), ["main.tex", "last.tex"])
        let names = try FileManager.default.contentsOfDirectory(atPath: copy.path)
        XCTAssertEqual(Set(names.filter { CollabSources.extensions.contains(($0 as NSString).pathExtension.lowercased()) }), ["main.tex", "last.tex"])
        for bad in [".latexmkrc", ".hidden.tex", "flashtex.toml", "run.sh"] { XCTAssertFalse(names.contains(bad), bad) }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: outside.path), ["x.tex"])
        XCTAssertEqual(disk(outside, "x.tex"), "private\n")
        XCTAssertEqual(disk(copy, "main.tex"), Self.main)
        XCTAssertEqual(tab(guest, "main.tex"), Self.main)
    }
}
