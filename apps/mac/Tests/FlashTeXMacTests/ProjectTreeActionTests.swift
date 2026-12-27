import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// Rename… and a drag into a folder, from the hosted Project tree: the row's
/// own menu item and the tree's own drop, on files in a temporary folder.
/// Every check compares the whole folder, so a write to any other file fails.
@MainActor
final class ProjectTreeActionTests: XCTestCase {
    private let one = "chapters/one.tex", two = "chapters/two.tex"
    private let files = [
        "main.tex": "\\input{chapters/one}\n\\input{chapters/two}\n\\input{notes}\n\\input{appendix/z}\n% chapters/one\n",
        "chapters/one.tex": "One.\n",
        "chapters/two.tex": "Two.\n",
        "notes.tex": "Before.\nSee \\input{chapters/one} and chapters/one.\nAfter.\n",
        "appendix/z.tex": "Z.\n",
        "readme.txt": "chapters/one\n",
    ]
    private var root: URL!
    private var model: ShellModel!
    private var window: NSWindow?

    override func setUp() async throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("tree-actions-\(UUID().uuidString)")
        for (path, text) in files { try write(path, text) }
        UserDefaults.standard.set(true, forKey: ProjectTreeMode.defaultsKey)
        model = ShellModel()
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex")), .opened)
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window = nil
        let scope = model.project.projectRoot?.path ?? ""
        if var all = UserDefaults.standard.dictionary(forKey: ProjectTreeExpansion.defaultsKey) {
            all[scope] = nil
            UserDefaults.standard.set(all, forKey: ProjectTreeExpansion.defaultsKey)
        }
        UserDefaults.standard.removeObject(forKey: ProjectTreeMode.defaultsKey)
        model.files.detachHelper()
        model = nil
        try? FileManager.default.removeItem(at: root)
    }

    // MARK: helpers

    private func write(_ path: String, _ text: String) throws {
        let url = root.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: url, atomically: true, encoding: .utf8)
    }

    /// Every file under the project folder, with its text, but the app's own
    /// `.flashtex` folder (a save leaves its lock there).
    private func disk() throws -> [String: String] {
        var found: [String: String] = [:]
        for path in try FileManager.default.subpathsOfDirectory(atPath: root.path) where !path.hasPrefix(".flashtex/") {
            let url = root.appendingPathComponent(path)
            var isFolder: ObjCBool = false
            guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isFolder), !isFolder.boolValue else { continue }
            found[path] = String(decoding: try Data(contentsOf: url), as: UTF8.self)
        }
        return found
    }

    private func text(_ path: String) -> String? { model.documents.first { $0.path == path }?.text }

    private func open(_ path: String) async {
        let ok = await model.openAndSwitch(path, role: .included(from: "main.tex")) { XCTFail($0) }
        XCTAssertTrue(ok)
        XCTAssertEqual(model.activePath, path)
    }

    private func waitFor(_ what: String, _ condition: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(10)
        while !condition(), Date() < deadline { try await Task.sleep(nanoseconds: 20_000_000) }
        guard condition() else { XCTFail("timed out: \(what)"); throw CancellationError() }
    }

    private static func descendants(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(descendants) }

    /// The real Project section, every folder open, listing `ids`.
    private func hostTree(listing ids: [String]) async throws -> (NSOutlineView, SidebarTree.Coordinator) {
        model.flushChrome()
        let hostView = NSHostingView(rootView: ProjectSection().environment(model))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 420)
        let window = HostedWindowSupport.window(contentRect: hostView.frame, styleMask: [.titled, .closable])
        window.isReleasedWhenClosed = false
        window.contentView = hostView
        window.orderFrontRegardless() // never makeKey
        self.window = window
        hostView.layoutSubtreeIfNeeded()
        var found: NSOutlineView?
        try await waitFor("the tree lists \(ids)") {
            found = Self.descendants(hostView).compactMap { $0 as? NSOutlineView }.first { $0.accessibilityLabel() == "Project tree" }
            let nodes = (found?.dataSource as? SidebarTree.Coordinator)?.nodes ?? [:]
            return ids.allSatisfy { nodes[$0] != nil }
        }
        let outline = try XCTUnwrap(found)
        outline.expandItem(nil, expandChildren: true)
        return (outline, try XCTUnwrap(outline.dataSource as? SidebarTree.Coordinator))
    }

    /// Chooses `title` in the context menu of row `id`.
    private func choose(_ title: String, on id: String, _ outline: NSOutlineView, _ coordinator: SidebarTree.Coordinator) throws {
        let row = outline.row(forItem: try XCTUnwrap(coordinator.nodes[id], id))
        let menu = try XCTUnwrap(coordinator.menu(forRowAt: row), id)
        let index = menu.indexOfItem(withTitle: title)
        guard index >= 0 else { return XCTFail("\(id) has no \(title)") }
        menu.performActionForItem(at: index)
    }

    /// Drags row `id` onto row `target` (nil: the empty space). False when
    /// the row doesn't drag or the tree refuses the drop.
    private func drag(_ id: String, onto target: String?, _ outline: NSOutlineView, _ coordinator: SidebarTree.Coordinator) throws -> Bool {
        let dragged = try XCTUnwrap(coordinator.nodes[id], id)
        guard let item = coordinator.outlineView(outline, pasteboardWriterForItem: dragged) as? NSPasteboardItem else { return false }
        let path = try XCTUnwrap(item.string(forType: SidebarTree.Coordinator.rowPasteboardType))
        let info = FakeDrag(source: outline, path: path)
        let node = try target.map { try XCTUnwrap(coordinator.nodes[$0], $0) }
        let shown = coordinator.outlineView(outline, validateDrop: info, proposedItem: node, proposedChildIndex: NSOutlineViewDropOnItemIndex)
        let accepted = coordinator.outlineView(outline, acceptDrop: info, item: node, childIndex: NSOutlineViewDropOnItemIndex)
        XCTAssertEqual(shown == .move, accepted, "the highlight and the drop agree")
        return accepted
    }

    /// `main.tex` is open, so only its buffer changes until it is saved.
    private func checkMainAfterSaving(_ expected: [String: String], names path: String) throws {
        XCTAssertEqual(try disk(), expected, "an open file is not written before it is saved")
        let main = files["main.tex"]!.replacingOccurrences(of: "\\input{chapters/one}", with: "\\input{\(path)}")
        XCTAssertEqual(text("main.tex"), main)
        model.project.switchDocument(to: "main.tex")
        XCTAssertTrue(model.saveTex())
        var saved = expected
        saved["main.tex"] = main
        XCTAssertEqual(try disk(), saved)
    }

    // MARK: Rename…

    func testRenameFromTheRowsMenuChangesOnlyTheFileAndItsReferences() async throws {
        await open(two)
        model.updateActiveText("Two, not saved.\n")
        await open(one)
        let document = model.editorDocumentIDs.id(for: one)
        let (outline, coordinator) = try await hostTree(listing: [one, two, "closed:notes.tex"])
        let before = try disk()

        try choose("Rename…", on: one, outline, coordinator)
        XCTAssertEqual(model.scaffold.sheet, .rename(path: one))
        XCTAssertEqual(model.scaffold.renameTo, one)
        XCTAssertEqual(model.scaffold.references, .init(open: ["main.tex"], closed: ["notes.tex"]))
        XCTAssertEqual(try disk(), before, "asking changes nothing")
        model.scaffold.renameTo = "chapters/first"
        await model.scaffold.rename(one)

        XCTAssertNil(model.scaffold.sheet, model.scaffold.note ?? "")
        var after = before
        after[one] = nil
        after["chapters/first.tex"] = "One.\n"
        after["notes.tex"] = "Before.\nSee \\input{chapters/first} and chapters/one.\nAfter.\n"
        XCTAssertEqual(try disk(), after)
        // The editor is on the same document, under its new name.
        XCTAssertEqual(model.activePath, "chapters/first.tex")
        XCTAssertEqual(model.editorDocumentIDs.path(of: document), "chapters/first.tex")
        XCTAssertFalse(model.project.isOpen(one))
        // Another chapter's unsaved text is still there, and still unsaved.
        XCTAssertEqual(text(two), "Two, not saved.\n")
        XCTAssertTrue(model.project.isDirty(two))
        // Typing goes on in the renamed file; the old name doesn't come back.
        model.updateActiveText("One, typed after.\n")
        guard case .saved = model.project.saveDocumentNow("chapters/first.tex") else { return XCTFail(model.project.status) }
        after["chapters/first.tex"] = "One, typed after.\n"
        try checkMainAfterSaving(after, names: "chapters/first")
        try await waitFor("the tree shows the new name") {
            coordinator.nodes["chapters/first.tex"] != nil && coordinator.nodes[self.one] == nil && coordinator.nodes["closed:" + self.one] == nil
        }
    }

    func testRenameFromTheRowsMenuRefusesUnsavedTextAndTakenNames() async throws {
        try write("chapters/taken.tex", "Taken.\n") // on disk only
        await open(two)
        await open(one)
        let (outline, coordinator) = try await hostTree(listing: [one, two])
        let before = try disk()

        model.updateActiveText("One, not saved.\n")
        try choose("Rename…", on: one, outline, coordinator)
        XCTAssertNil(model.scaffold.sheet)
        XCTAssertEqual(model.navigationNote, "Cannot rename \(one): \(one) has unsaved edits; save them first (⌘S)")
        XCTAssertEqual(text(one), "One, not saved.\n")
        XCTAssertEqual(try disk(), before)

        model.updateActiveText("One.\n")
        try choose("Rename…", on: one, outline, coordinator)
        for (name, why) in [("chapters/taken", "chapters/taken.tex already exists"), ("chapters/two.tex", "chapters/two.tex is open")] {
            model.scaffold.renameTo = name
            await model.scaffold.rename(one)
            XCTAssertEqual(model.scaffold.note, "cannot rename \(one): \(why)")
            XCTAssertEqual(model.scaffold.sheet, .rename(path: one), "the sheet stays, to try another name")
            XCTAssertEqual(try disk(), before, name)
        }
        XCTAssertEqual(model.activePath, one)
        XCTAssertEqual(text("main.tex"), files["main.tex"])
    }

    /// Rename took New File's name rule: `refs.bib` became `references.bib.tex`.
    func testARenamedFileKeepsItsOwnExtensionUnlessAnotherIsTyped() async throws {
        try write("refs.bib", "@book{a, title={A}}\n")
        try write("house.sty", "\\ProvidesPackage{house}\n")
        try write("notes.tex", "\\addbibresource{refs.bib}\n\\bibliography{other,refs}\n")
        await open("refs.bib")
        await open("house.sty")
        let (outline, coordinator) = try await hostTree(listing: ["refs.bib", "house.sty"])
        var expected = try disk()
        for (old, typed, new) in [("refs.bib", "references.bib", "references.bib"), ("references.bib", "library", "library.bib"),
                                  ("house.sty", "home", "home.sty"), ("home.sty", "home.txt", "home.txt")] {
            try await waitFor("the tree lists \(old)") { coordinator.nodes[old] != nil }
            try choose("Rename…", on: old, outline, coordinator)
            model.scaffold.renameTo = typed
            await model.scaffold.rename(old)
            expected[new] = expected.removeValue(forKey: old)
            if new.hasSuffix(".bib") { // each line keeps its way of naming it
                expected["notes.tex"] = "\\addbibresource{\(new)}\n\\bibliography{other,\(new.dropLast(4))}\n"
            }
            if new == "home.sty" { // open: its own name follows as an edit there
                XCTAssertEqual(text("home.sty"), "\\ProvidesPackage{home}\n")
                guard case .saved = model.project.saveDocumentNow("home.sty") else { return XCTFail("home.sty was not saved") }
                expected[new] = "\\ProvidesPackage{home}\n"
            }
            XCTAssertEqual(try disk(), expected, "\(old) renamed to \(typed)")
            model.flushChrome()
        }
    }

    func testTheNameARenameGives() {
        func name(_ typed: String, for old: String) -> String? { try? NewFilePath.resolve(typed, renaming: old).get() }
        XCTAssertEqual(name("refs", for: "refs.bib"), "refs.bib", "the name it has: Rename stays disabled")
        XCTAssertEqual(name("refs.bib", for: "refs.bib"), "refs.bib")
        XCTAssertEqual(name("bib/library", for: "refs.bib"), "bib/library.bib")
        XCTAssertEqual(name("refs.txt", for: "refs.bib"), "refs.txt", "another extension, typed on purpose")
        XCTAssertEqual(name("thesis", for: "house.cls"), "thesis.cls")
        XCTAssertEqual(name("two", for: "chapters/one.tex"), "two.tex")
        XCTAssertEqual(name("chapter.2", for: "one.tex"), "chapter.2.tex")
        XCTAssertEqual(NewFilePath.resolve("main", renaming: "one.tex"), .failure(.isEntry))
        XCTAssertEqual(NewFilePath.resolve("a/.bib", renaming: "refs.bib"), .failure(.invalid("empty file name")))
        XCTAssertEqual(NewFilePath.resolve("../refs", renaming: "refs.bib"), .failure(.invalid("path escapes the project root via '..'")))
    }

    /// A package loaded by the main file (open) and by another package (closed):
    /// the sheet names both, and only their lines change. The drag asks first.
    func testRenamingAndDraggingAPackageUpdatesTheLinesThatLoadIt() async throws {
        let main = text("main.tex") ?? ""
        try write("house.sty", "\\ProvidesPackage{house}\n")
        try write("extra.sty", "\\RequirePackage{amsmath,house}\n\\input{house}\n")
        model.project.switchDocument(to: "main.tex")
        model.updateActiveText("\\usepackage{amsmath, house}\n" + main)
        XCTAssertTrue(model.saveTex(), model.captureNote ?? "")
        await open("house.sty")
        XCTAssertEqual(model.project.references(to: "house.sty"), .init(open: ["main.tex"], closed: ["extra.sty"]))
        await model.scaffold.dropMove("house.sty", intoFolder: "appendix")
        XCTAssertEqual(model.scaffold.sheet, .move(path: "house.sty"), "asked before anything moves")
        model.scaffold.sheet = nil

        model.scaffold.presentRename("house.sty")
        XCTAssertEqual(model.scaffold.references, .init(open: ["main.tex", "house.sty"], closed: ["extra.sty"]), "its own name for itself too")
        model.scaffold.sheet = nil

        let wrong = await model.project.renameDocument("house.sty", to: "house.tex")
        XCTAssertEqual(wrong, .refused("cannot rename house.sty: it is loaded as a package or class by main.tex, extra.sty, which needs the .sty extension"))
        let outcome = await model.project.renameDocument("house.sty", to: "home")
        XCTAssertEqual(outcome, .renamed(from: "house.sty", to: "home.sty", references: 3))
        XCTAssertEqual(text("main.tex"), "\\usepackage{amsmath, home}\n" + main)
        XCTAssertEqual(text("home.sty"), "\\ProvidesPackage{home}\n")
        XCTAssertEqual(try disk()["extra.sty"], "\\RequirePackage{amsmath,home}\n\\input{house}\n")
    }

    /// The tree went on listing the old name, nothing compiled, and
    /// `\ProvidesPackage` kept the old name.
    func testRenamingAClosedPackageUpdatesItsOwnNameTheTreeAndThePreview() async throws {
        try write("house.sty", "% \\ProvidesPackage{house}\n\\ProvidesPackage{house}[2024/01/01 house]\n")
        model.manifest.reader = { root, _ in
            let files = ["house.sty", "home.sty"].filter { FileManager.default.fileExists(atPath: root.appendingPathComponent($0).path) }
                .map { #"{"path":"\#($0)","kind":"package","texinput":null,"origin":null,"text":"","sha256":"ab","bytes":0}"# }.joined(separator: ",")
            let json = #"{"path":null,"exists":false,"manifest_dir":null,"manifest":{"project":{"entry":null,"texinputs":[],"output":null},"fonts":{"text":null,"math":null,"mono":null,"sans":null},"packages":{"source":"ctan","fetch":"ask","pin":{},"path":{}},"library":null},"warnings":[],"texinputs":[],"files":[\#(files)],"diagnostics":[],"template":""}"#
            do { return .success(try JSONDecoder().decode(ProjectFilesV1.Manifest.self, from: Data(json.utf8))) } catch { return .failure(.init("\(error)")) }
        }
        model.manifest.refresh()
        XCTAssertEqual(model.manifest.rows.map(\.path), ["house.sty"], model.manifest.status)
        model.autoCompile = true
        let compiles = model.fileChanges
        model.scaffold.presentRename("house.sty")
        XCTAssertEqual(model.scaffold.references.closed, ["house.sty"])
        model.scaffold.renameTo = "home"
        await model.scaffold.rename("house.sty")
        XCTAssertNil(model.scaffold.sheet, model.scaffold.note ?? "")
        XCTAssertEqual(try disk()["home.sty"], "% \\ProvidesPackage{house}\n\\ProvidesPackage{home}[2024/01/01 house]\n")
        XCTAssertNil(try disk()["house.sty"])
        XCTAssertEqual(model.manifest.rows.map(\.path), ["home.sty"])
        model.flushChrome()
        XCTAssertEqual(model.chrome.packageInputs.map(\.path), ["home.sty"], "the tree's list")
        XCTAssertEqual(model.fileChanges, compiles + 1)

        // A move keeps the name, so the file itself is left as it is.
        XCTAssertTrue(model.project.references(to: "home.sty", changing: .folder).isEmpty)
        // A name that is not the file's stays: \ProvidesExplPackage{other}.
        for (command, ext) in FileReferences.nameCommands {
            let text = "\\\(command){old}\\\(command){older}"
            let edit = ReferenceRewrite.planMove(oldPath: "old.\(ext)", newPath: "new.\(ext)", documents: [.init(path: "old.\(ext)", text: text), .init(path: "x.\(ext)", text: text)])
            XCTAssertEqual(edit.map(\.path), ["old.\(ext)"])
            XCTAssertEqual(edit.first?.text, "new")
        }
    }

    /// A closed chapter in Latin-1 kept the old name and nothing said so. It is
    /// named before anything moves, never rewritten, and a drag asks first.
    func testAChapterThatIsNotUTF8IsNamedAndNeverRewritten() async throws {
        let latin = Data("Caf".utf8) + [0xE9] + Data("\n\\input{chapters/two}\n".utf8)
        try latin.write(to: root.appendingPathComponent("notes.tex"))
        try (Data("Na".utf8) + [0xEF]).write(to: root.appendingPathComponent("appendix/z.tex")) // names nothing
        await open(two)
        let named = ProjectDocuments.MoveReferences(open: ["main.tex"], skipped: ["notes.tex (not saved as UTF-8)"])
        XCTAssertEqual(model.project.references(to: two), named)
        XCTAssertTrue(named.sentence.hasSuffix(" Not updated: notes.tex (not saved as UTF-8). Change the name there yourself."), named.sentence)
        XCTAssertEqual(ProjectDocuments.MoveReferences(skipped: ["a.tex (x)"]).sentence, ". ⌘Z takes all of it back. Not updated: a.tex (x). Change the name there yourself.")
        await model.scaffold.dropMove(two, intoFolder: "appendix")
        XCTAssertEqual(model.scaffold.sheet, .move(path: two))
        XCTAssertNotNil(try disk()[two], "asked before anything moves")

        await model.scaffold.move(two)
        XCTAssertNil(model.scaffold.sheet, model.scaffold.note ?? "")
        XCTAssertNotNil(try disk()["appendix/two.tex"])
        XCTAssertEqual(try Data(contentsOf: root.appendingPathComponent("notes.tex")), latin)
        XCTAssertTrue(model.navigationNote?.contains("NOT updated, still the old name: notes.tex (not saved as UTF-8)") == true, model.navigationNote ?? "")
    }

    // MARK: dragging into a folder

    func testADragIntoAFolderChangesOnlyTheFileAndItsReferences() async throws {
        await open(two)
        model.updateActiveText("Two, not saved.\n")
        await open(one)
        let document = model.editorDocumentIDs.id(for: one)
        let (outline, coordinator) = try await hostTree(listing: [one, two, "folder:appendix"])
        let before = try disk()

        XCTAssertFalse(try drag(two, onto: "folder:appendix", outline, coordinator), "a file with unsaved text doesn't drag")
        XCTAssertTrue(try drag(one, onto: "folder:appendix", outline, coordinator))
        // Other files refer to it, so the sheet asks first.
        try await waitFor("the sheet asks") { self.model.scaffold.sheet == .move(path: self.one) }
        XCTAssertEqual(model.scaffold.moveTo, "appendix")
        XCTAssertEqual(try disk(), before, "asking changes nothing")
        await model.scaffold.move(one)

        XCTAssertNil(model.scaffold.sheet, model.scaffold.note ?? "")
        var after = before
        after[one] = nil
        after["appendix/one.tex"] = "One.\n"
        after["notes.tex"] = "Before.\nSee \\input{appendix/one} and chapters/one.\nAfter.\n"
        XCTAssertEqual(try disk(), after)
        XCTAssertEqual(model.activePath, "appendix/one.tex")
        XCTAssertEqual(model.editorDocumentIDs.path(of: document), "appendix/one.tex")
        XCTAssertEqual(text(two), "Two, not saved.\n")
        XCTAssertTrue(model.project.isDirty(two))
        model.updateActiveText("One, typed after.\n")
        guard case .saved = model.project.saveDocumentNow("appendix/one.tex") else { return XCTFail(model.project.status) }
        after["appendix/one.tex"] = "One, typed after.\n"
        try checkMainAfterSaving(after, names: "appendix/one")
    }

    func testADragOntoATakenNameOverwritesNothing() async throws {
        try write("appendix/one.tex", "Taken.\n")
        try write("loose.tex", "Loose.\n")
        try write("appendix/loose.tex", "Taken too.\n")
        await open("loose.tex")
        await open(one)
        let (outline, coordinator) = try await hostTree(listing: [one, "loose.tex", "folder:appendix"])
        let before = try disk()

        XCTAssertTrue(try drag(one, onto: "folder:appendix", outline, coordinator))
        try await waitFor("the sheet asks") { self.model.scaffold.sheet == .move(path: self.one) }
        await model.scaffold.move(one)
        XCTAssertEqual(model.scaffold.note, "cannot move \(one): appendix/one.tex already exists")
        XCTAssertEqual(try disk(), before)
        model.scaffold.sheet = nil

        // Nothing refers to this one, so it is tried at once.
        model.navigationNote = nil
        XCTAssertTrue(try drag("loose.tex", onto: "closed:appendix/z.tex", outline, coordinator))
        try await waitFor("the refusal shows") { self.model.navigationNote != nil }
        XCTAssertEqual(model.navigationNote, "cannot move loose.tex: appendix/loose.tex already exists")
        XCTAssertNil(model.scaffold.sheet)
        XCTAssertEqual(try disk(), before)
        XCTAssertEqual(model.activePath, one)
        XCTAssertEqual(text("main.tex"), files["main.tex"])
    }

    func testADropOnTheFilesOwnFolderDoesNothing() async throws {
        await open(two)
        await open(one)
        let (outline, coordinator) = try await hostTree(listing: [one, two, "folder:chapters", "closed:notes.tex"])
        let before = try disk(), note = model.navigationNote, status = model.project.status
        // The folder, a file in it, itself; and for a file at the top, the empty space and another file there.
        for (path, target) in [(one, "folder:chapters"), (one, two), (one, one), ("closed:notes.tex", nil), ("closed:notes.tex", "main.tex")] as [(String, String?)] {
            XCTAssertFalse(try drag(path, onto: target, outline, coordinator), "\(path) onto \(target ?? "the empty space")")
        }
        try await Task.sleep(nanoseconds: 200_000_000) // an accepted drop acts in a task
        XCTAssertNil(model.scaffold.sheet)
        XCTAssertEqual(model.navigationNote, note)
        XCTAssertEqual(model.project.status, status)
        XCTAssertEqual(try disk(), before)
        XCTAssertEqual(model.documents.map(\.path), ["main.tex", two, one])
    }
}
