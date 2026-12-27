import AppKit
import XCTest
@testable import FlashTeXMac

/// The Project tree lists every file of the folder, dims the unused ones, and
/// a moved file is never shown as missing on the way. Real temp folders.
@MainActor
final class ProjectFolderFilesTests: XCTestCase {
    private var root = URL(fileURLWithPath: "/")

    override func setUp() async throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("flashtex-folder-\(UUID().uuidString)").resolvingSymlinksInPath()
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDown() async throws { try? FileManager.default.removeItem(at: root) }

    private func write(_ files: [String: String]) throws {
        for (path, text) in files {
            let url = root.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try text.write(to: url, atomically: true, encoding: .utf8)
        }
    }

    private func waitFor(_ what: String, _ done: () -> Bool) async throws {
        let start = Date()
        while !done() {
            guard Date().timeIntervalSince(start) < 10 else { return XCTFail("timed out: \(what)") }
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    private func rows(_ m: ShellModel) -> [SidebarTree.Row] {
        ProjectSection.rows(listing: m.project.listing, kinds: m.documentKinds, closure: m.project.discoverClosure(), activePath: m.activePath,
                            folder: m.folderFiles.items, figures: m.folderFiles.figuresUsed, movedAway: m.project.movedAway)
    }

    /// A package the document loads looked just like one nothing loads.
    func testAPackageTheDocumentLoadsIsNotDimmed() async throws {
        try write(["main.tex": "\\documentclass{house}\n\\input{setup}\\begin{document}\\end{document}\n", "setup.tex": "\\usepackage{amsmath, mystyle}\n",
                   "house.cls": "", "mystyle.sty": "\\RequirePackage{inner,far}\n", "inner.sty": "\\RequirePackage{mystyle}\n", "unused.sty": ""])
        let m = ShellModel()
        m.files.policy = .disabled(reason: "test: direct")
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        let closure = m.project.discoverClosure()
        XCTAssertEqual(Set(closure.packages), ["house.cls", "mystyle.sty", "inner.sty"])
        let packages = ["house.cls", "mystyle.sty", "inner.sty", "unused.sty"].map { ProjectManifest.Row(path: $0, kind: "package") }
        let rows = ProjectSection.rows(listing: m.project.listing, kinds: m.documentKinds, closure: closure, packages: packages, activePath: m.activePath)
        XCTAssertEqual(rows.filter(\.dimmed).map(\.title), ["unused.sty"])
    }

    func testUnusedFilesAndFiguresAreListedDimmed() async throws {
        try write(["main.tex": "\\begin{document}\\input{ch/one}\\end{document}\n", "ch/one.tex": "One.\n", "ch/old.tex": "Old.\n",
                   "figures/a.png": "x", "figures/b.png": "x", "notes.txt": "n", "main.aux": "", ".hidden": "", "build/out.tex": "", "main.pdf": ""])
        let m = ShellModel()
        m.files.policy = .disabled(reason: "test: direct")
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        m.folderFiles.follow(root)
        await m.folderFiles.settled()
        m.folderFiles.use(["figures/a.png"])
        let listed = Dictionary(uniqueKeysWithValues: rows(m).map { ($0.title, $0) })
        XCTAssertEqual(Set(listed.keys), ["main.tex", "ch/one.tex", "ch/old.tex", "figures/a.png", "figures/b.png", "notes.txt", "main.pdf"])
        XCTAssertEqual(Set(listed.values.filter(\.dimmed).map(\.title)), ["ch/old.tex", "figures/b.png", "notes.txt", "main.pdf"])
        XCTAssertEqual(listed["figures/a.png"]?.needsDoubleClick, true)
        XCTAssertFalse(listed.values.contains { $0.icon == "doc.badge.plus" }, "the plus is for making a file")

        // A new file appears; a save of a known one lists nothing.
        let before = m.folderFiles.listings
        try write(["figures/c.png": "x"])
        try await waitFor("the new figure") { m.folderFiles.items.contains { $0.path == "figures/c.png" } }
        XCTAssertGreaterThan(m.folderFiles.listings, before)
        let known = Set(m.folderFiles.items.map(\.path))
        XCTAssertFalse(ProjectFolderFiles.isNews([root.appendingPathComponent("main.tex").path], known: known, root: root))
        XCTAssertTrue(ProjectFolderFiles.isNews([root.appendingPathComponent("gone.tex").path], known: known.union(["gone.tex"]), root: root))
    }

    /// A tab switch and the first edit after a save rebuild the rows.
    func testThousandsOfFilesCostAFrameAtMost() {
        let paths = (0 ..< 4000).map { "figures/set\($0 % 20)/plot-\($0).png" }
        for p in paths {
            let url = root.appendingPathComponent(p)
            try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            FileManager.default.createFile(atPath: url.path, contents: nil)
        }
        let items = ProjectFolderFiles.list(root).items
        XCTAssertEqual(items.count, 4000)
        let m = ShellModel()
        let clock = ContinuousClock()
        let took = (0 ..< 5).map { _ in
            clock.measure {
                _ = ProjectSection.treeRows(listing: m.project.listing, kinds: m.documentKinds, closure: .init(nodes: [], paths: []),
                                            activePath: "main.tex", folder: items)
            }
        }.min()!
        print("4000 files: rows in \(took)")
        XCTAssertLessThan(took, .milliseconds(80), "a debug build on a busy Mac")
    }

    func testAMovedFileIsNeverListedAsMissingAndTheMoveCanBeUndone() async throws {
        let main = "\\begin{document}\\input{one}\\end{document}\n"
        try write(["main.tex": main, "one.tex": "One.\n", "ch/two.tex": "Two.\n"])
        let m = ShellModel()
        m.files.policy = .disabled(reason: "test: direct")
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        let undo = UndoManager()
        m.scaffold.undoManager = undo
        // The tree's throttled copy still has the reference to the old name.
        let stale = m.project.discoverClosure()
        await m.scaffold.dropMove("one.tex", intoFolder: "ch")
        XCTAssertEqual(m.scaffold.sheet, .move(path: "one.tex"), "main.tex would change: it asks first")
        await m.scaffold.move("one.tex")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("ch/one.tex"), encoding: .utf8), "One.\n")
        XCTAssertTrue(m.project.movedAway.contains("one.tex"))
        var missing = stale.nodes
        for i in missing.indices { missing[i].state = .unresolvable("no such file") }
        let during = ProjectSection.rows(listing: m.project.listing, kinds: m.documentKinds, closure: .init(nodes: missing, paths: []),
                                         activePath: m.activePath, movedAway: m.project.movedAway)
        XCTAssertFalse(during.contains { $0.id.hasPrefix("missing:") }, "\(during.map(\.id))")
        XCTAssertTrue(m.activeText.contains("\\input{ch/one}"), m.activeText)
        XCTAssertTrue(m.saveTex())

        XCTAssertTrue(undo.canUndo)
        undo.undo()
        try await waitFor("the file is back") { FileManager.default.fileExists(atPath: self.root.appendingPathComponent("one.tex").path) }
        try await waitFor("the reference is back") { m.activeText == main }
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appendingPathComponent("ch/one.tex").path))
    }

    /// Finder's files are copied in; a name that is taken is asked about, and
    /// ⌘Z takes the copy back and puts back what it replaced.
    func testDroppedFilesAreCopiedInAndNothingIsReplacedUnasked() async throws {
        try write(["main.tex": "\\begin{document}\\end{document}\n", "fig/plot.pdf": "old", "outside/plot.pdf": "new", "outside/more/b.txt": "b"])
        let fm = FileManager.default, bin = root.appendingPathComponent("bin"), fig = root.appendingPathComponent("fig")
        let plot = root.appendingPathComponent("outside/plot.pdf")
        try fm.createDirectory(at: bin, withIntermediateDirectories: true)
        let m = ShellModel()
        m.files.policy = .disabled(reason: "test: direct")
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        let undo = UndoManager(), scaffold = m.scaffold
        scaffold.undoManager = undo
        scaffold.trash = { url in
            let to = bin.appendingPathComponent(UUID().uuidString)
            try FileManager.default.moveItem(at: url, to: to)
            return to
        }
        func text(_ name: String) -> String? { try? String(contentsOf: fig.appendingPathComponent(name), encoding: .utf8) }
        func names() throws -> [String] { try fm.contentsOfDirectory(atPath: fig.path).sorted() }

        var asked: [[String]] = []
        scaffold.confirmTaken = { names, _ in asked.append(names); return .cancel }
        await scaffold.dropFiles([plot], intoFolder: "fig")
        XCTAssertEqual(asked, [["plot.pdf"]])
        XCTAssertEqual(try names(), ["plot.pdf"])
        XCTAssertEqual(text("plot.pdf"), "old")

        scaffold.confirmTaken = { _, _ in .keepBoth }
        await scaffold.dropFiles([plot, root.appendingPathComponent("outside/more")], intoFolder: "fig")
        XCTAssertEqual(try names(), ["more", "plot-2.pdf", "plot.pdf"], m.navigationNote ?? "")
        XCTAssertEqual(text("plot.pdf"), "old")
        XCTAssertEqual(text("more/b.txt"), "b")
        undo.undo()
        try await waitFor("the copies are taken back") { try! names() == ["plot.pdf"] }

        scaffold.confirmTaken = { _, refusal in refusal == nil ? .replace : .cancel }
        await scaffold.dropFiles([plot], intoFolder: "fig")
        XCTAssertEqual(text("plot.pdf"), "new")
        undo.undo()
        try await waitFor("the old file is back") { text("plot.pdf") == "old" }
        undo.redo()
        try await waitFor("the new one again") { text("plot.pdf") == "new" }

        // The main document can't be replaced, and one bad file copies nothing.
        try write(["outside/main.tex": "other"])
        await scaffold.dropFiles([root.appendingPathComponent("outside/main.tex")], intoFolder: "")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("main.tex"), encoding: .utf8), "\\begin{document}\\end{document}\n")
        await scaffold.dropFiles([root.appendingPathComponent("outside/more"), root.appendingPathComponent("outside/gone.png")], intoFolder: "fig")
        XCTAssertEqual(try names(), ["plot.pdf"])
        XCTAssertTrue(m.navigationNote?.hasPrefix("Nothing was copied: ") == true, m.navigationNote ?? "")
    }

    func testTabTitlesNameTheFolderOnlyWhereTwoMatch() {
        XCTAssertEqual(DocumentTab.titles(["main.tex", "chapters/intro.tex", "a/x/notes.tex", "b/x/notes.tex", "old/main.tex"]),
                       ["main.tex": "main.tex", "chapters/intro.tex": "intro.tex", "a/x/notes.tex": "a/x/notes.tex",
                        "b/x/notes.tex": "b/x/notes.tex", "old/main.tex": "old/main.tex"])
    }
}
