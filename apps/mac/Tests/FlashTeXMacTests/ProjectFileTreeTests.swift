import XCTest
import AppKit
import SwiftUI
import HostedWindows
@testable import FlashTeXMac

/// The Project tool window's tree mode (ProjectFileTree.swift): building the
/// folder tree from the flat rows' paths, the drop/drag mapping of folder
/// rows, per-project expansion persistence, and — hosted — the real
/// `ProjectSection` keeping the selection across a mode switch.
@MainActor
final class ProjectFileTreeTests: XCTestCase {
    private func row(_ path: String, id: String? = nil, title: String? = nil, dimmed: Bool = false, tooltip: String? = nil) -> ProjectFileTree.Item {
        .init(path: path, row: SidebarTree.Row(id: id ?? path, icon: "doc.text", iconColor: .labelColor,
                                                title: title ?? path, dimmed: dimmed, tooltip: tooltip))
    }

    /// Flattens the tree depth-first as "depth:title" for compact asserts.
    private func outline(_ rows: [SidebarTree.Row], depth: Int = 0) -> [String] {
        rows.flatMap { r in ["\(depth):\(r.title)\(r.children == nil ? "" : "/")"] + outline(r.children ?? [], depth: depth + 1) }
    }

    private func find(_ id: String, in rows: [SidebarTree.Row]) -> SidebarTree.Row? {
        for r in rows {
            if r.id == id { return r }
            if let hit = find(id, in: r.children ?? []) { return hit }
        }
        return nil
    }

    // MARK: building

    func testNestingAndFoldersFirstNaturalOrder() {
        let tree = ProjectFileTree.build([
            row("main.tex"),
            row("book/includes/_includes.tex"),
            row("book/front-matter/titlepage.tex"),
            row("book/chapters/ch10.tex"),
            row("book/chapters/ch2.tex"),
            row("book/chapters/Ch1.tex"),
            row("refs.bib"),
            row("book/preface.tex"),
            row("Appendix/a.tex"),
        ])
        XCTAssertEqual(outline(tree), [
            "0:Appendix/", "1:a.tex",
            "0:book/",
            "1:chapters/", "2:Ch1.tex", "2:ch2.tex", "2:ch10.tex",
            "1:front-matter/", "2:titlepage.tex",
            "1:includes/", "2:_includes.tex",
            "1:preface.tex",
            "0:main.tex", "0:refs.bib",
        ])
        let book = try! XCTUnwrap(find("folder:book", in: tree))
        XCTAssertEqual(book.tooltip, "book")
        XCTAssertEqual(book.icon, "folder")
        XCTAssertTrue(book.selectable, "folders take the selection so the arrows expand/collapse them")
        XCTAssertEqual(book.accessibilityLabel, "book, folder, 6 files")
        XCTAssertNotNil(find("folder:book/front-matter", in: tree))
        // File rows keep their ids (the model's paths), so selection, menus,
        // drag and activation are unchanged.
        XCTAssertEqual(find("book/includes/_includes.tex", in: tree)?.title, "_includes.tex")
        XCTAssertEqual(find("book/includes/_includes.tex", in: tree)?.tooltip, "book/includes/_includes.tex")
    }

    func testSingleFileFoldersAreNotCollapsedIntoOneRow() {
        let tree = ProjectFileTree.build([row("a/b/c/only.tex")])
        XCTAssertEqual(outline(tree), ["0:a/", "1:b/", "2:c/", "3:only.tex"])
        XCTAssertEqual(tree[0].id, "folder:a")
        XCTAssertEqual(tree[0].children?[0].id, "folder:a/b")
        XCTAssertEqual(tree[0].children?[0].children?[0].id, "folder:a/b/c")
        XCTAssertEqual(ProjectFileTree.ancestorIDs(of: "a/b/c/only.tex"), ["folder:a", "folder:a/b", "folder:a/b/c"])
        XCTAssertEqual(ProjectFileTree.ancestorIDs(of: "main.tex"), [])
    }

    func testRootFilesOnlyStayAFlatLevel() {
        let tree = ProjectFileTree.build([row("main.tex"), row("intro.tex"), row("refs.bib")])
        XCTAssertEqual(outline(tree), ["0:intro.tex", "0:main.tex", "0:refs.bib"])
        XCTAssertTrue(tree.allSatisfy { $0.children == nil })
        XCTAssertTrue(ProjectFileTree.build([]).isEmpty)
    }

    func testOddPaths() {
        let tree = ProjectFileTree.build([
            row("my chapters/ü ñ (draft) #1.tex"),
            row("./dot.tex"),
            row("a//double.tex"),
            row("../shared/outside.sty"),
            row("/abs/p.sty"),
            row("weird:colon/x.tex"),
            row("emoji 📚/n.tex"),
            row("trailing/"),
        ])
        let lines = outline(tree)
        XCTAssertEqual(Array(lines.prefix(8)), [
            "0:a/", "1:double.tex",
            "0:emoji 📚/", "1:n.tex",
            "0:my chapters/", "1:ü ñ (draft) #1.tex",
            "0:weird:colon/", "1:x.tex",
        ], "folders first, in Finder order")
        XCTAssertEqual(Set(lines.dropFirst(8)), ["0:/abs/p.sty", "0:../shared/outside.sty", "0:dot.tex", "0:trailing"])
        // Out-of-project paths keep their full path at the top level.
        XCTAssertEqual(find("../shared/outside.sty", in: tree)?.title, "../shared/outside.sty")
        XCTAssertEqual(find("/abs/p.sty", in: tree)?.title, "/abs/p.sty")
        XCTAssertNotNil(find("folder:my chapters", in: tree))
        XCTAssertEqual(find("./dot.tex", in: tree)?.title, "dot.tex")
        XCTAssertEqual(find("a//double.tex", in: tree)?.title, "double.tex")
        XCTAssertEqual(find("folder:weird:colon", in: tree)?.children?.first?.title, "x.tex")
        // A path ending in "/" is a file row named after its last component.
        XCTAssertEqual(find("trailing/", in: tree)?.title, "trailing")
        XCTAssertNil(ProjectFileTree.components(of: "../x.tex"))
        XCTAssertNil(ProjectFileTree.components(of: "/x.tex"))
        XCTAssertEqual(ProjectFileTree.components(of: "./a/./b.tex"), ["a", "b.tex"])
    }

    func testTitleSuffixTooltipAndUndimmedFolders() {
        let tree = ProjectFileTree.build([
            row("ch/missing.tex", id: "missing:ch/missing:main.tex", title: "ch/missing.tex — missing, create", dimmed: true,
                tooltip: "\\input{ch/missing} from main.tex has no file"),
            row("ch/closed.tex", id: "closed:ch/closed.tex", dimmed: true, tooltip: "ch/closed.tex · entry document"),
            row("open/a.tex"),
        ])
        let missing = try! XCTUnwrap(find("missing:ch/missing:main.tex", in: tree))
        XCTAssertEqual(missing.title, "missing.tex — missing, create")
        XCTAssertEqual(missing.tooltip, "ch/missing.tex\n\\input{ch/missing} from main.tex has no file", "the full path leads the tooltip")
        XCTAssertEqual(find("closed:ch/closed.tex", in: tree)?.tooltip, "ch/closed.tex · entry document", "already led by the path")
        XCTAssertEqual(find("folder:ch", in: tree)?.dimmed, false, "folders never dim, even when every file under them does")
        XCTAssertEqual(find("folder:open", in: tree)?.dimmed, false)
    }

    func testHundredsOfFilesBuildQuickly() {
        var items: [ProjectFileTree.Item] = []
        for part in 0..<10 { for ch in 0..<50 { items.append(row("book/part\(part)/chapter\(ch)/body.tex")) } }
        let start = Date()
        let tree = ProjectFileTree.build(items)
        TimingBudget.assertWithin(Date().timeIntervalSince(start) * 1000, 500, "ProjectFileTree.build of 500 files")
        XCTAssertEqual(tree.count, 1)
        XCTAssertEqual(tree[0].children?.count, 10)
        XCTAssertEqual(tree[0].children?[0].children?.map(\.title).prefix(3), ["chapter0", "chapter1", "chapter2"])
        XCTAssertEqual(tree[0].children?[0].children?.last?.title, "chapter49")
    }

    // MARK: drag/drop and persistence

    func testFolderRowsAreDropTargetsButNeverDragged() {
        XCTAssertEqual(ProjectTreeMove.dropFolder(rowID: "folder:book/includes"), "book/includes")
        XCTAssertNil(ProjectTreeMove.path(forRowID: "folder:book"))
        XCTAssertNil(ProjectTreeMove.path(forRowID: "packages:folder:packages/cancel"))
        XCTAssertNil(ProjectTreeMove.dropFolder(rowID: "packages:group"))
        XCTAssertEqual(MoveTarget.resolve(path: "main/a.tex", intoFolder: ProjectTreeMove.dropFolder(rowID: "folder:book")!), .success("book/a.tex"))
    }

    func testOnlyFoldersOnDiskSurvivePruning() throws {
        try FileManager.default.createDirectory(at: tmp.appendingPathComponent("a/b"), withIntermediateDirectories: true)
        try "x".write(to: tmp.appendingPathComponent("a/file.tex"), atomically: true, encoding: .utf8)
        XCTAssertTrue(ProjectTreeExpansion.folderExists(id: "folder:a", root: tmp))
        XCTAssertTrue(ProjectTreeExpansion.folderExists(id: "folder:a/b", root: tmp))
        XCTAssertFalse(ProjectTreeExpansion.folderExists(id: "folder:a/file.tex", root: tmp), "a file is not a folder")
        XCTAssertFalse(ProjectTreeExpansion.folderExists(id: "folder:gone", root: tmp))
        XCTAssertFalse(ProjectTreeExpansion.folderExists(id: "folder:../\(tmp.lastPathComponent)", root: tmp), "never outside the project")
        XCTAssertFalse(ProjectTreeExpansion.folderExists(id: "packages:folder:a", root: tmp), "package folders only live in the tree")
        XCTAssertFalse(ProjectTreeExpansion.folderExists(id: "folder:a", root: nil), "an untitled document has no folders")
    }

    func testExpansionPersistsPerProject() throws {
        let suite = "flashtex-tree-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        XCTAssertEqual(ProjectTreeExpansion.load(scope: "/p/one", defaults: defaults), [])
        ProjectTreeExpansion.save(["folder:book", "folder:book/includes"], scope: "/p/one", defaults: defaults, now: Date(timeIntervalSince1970: 1))
        ProjectTreeExpansion.save(["folder:x"], scope: "/p/two", defaults: defaults, now: Date(timeIntervalSince1970: 2))
        XCTAssertEqual(ProjectTreeExpansion.load(scope: "/p/one", defaults: defaults), ["folder:book", "folder:book/includes"])
        XCTAssertEqual(ProjectTreeExpansion.load(scope: "/p/two", defaults: defaults), ["folder:x"])
        ProjectTreeExpansion.save([], scope: "", defaults: defaults) // untitled: never stored
        XCTAssertEqual((defaults.dictionary(forKey: ProjectTreeExpansion.defaultsKey) ?? [:]).count, 2)
        for i in 0..<(ProjectTreeExpansion.limit + 5) {
            ProjectTreeExpansion.save(["folder:a"], scope: "/p/n\(i)", defaults: defaults, now: Date(timeIntervalSince1970: Double(1000 + i)))
        }
        XCTAssertEqual((defaults.dictionary(forKey: ProjectTreeExpansion.defaultsKey) ?? [:]).count, ProjectTreeExpansion.limit)
        XCTAssertEqual(ProjectTreeExpansion.load(scope: "/p/one", defaults: defaults), [], "the oldest project is forgotten first")
        XCTAssertEqual(ProjectTreeExpansion.load(scope: "/p/n\(ProjectTreeExpansion.limit + 4)", defaults: defaults), ["folder:a"])
    }

    // MARK: the model's rows

    private var tmp: URL!

    override func setUp() {
        tmp = FileManager.default.temporaryDirectory.appendingPathComponent("tree-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
    }

    override func tearDown() {
        try? FileManager.default.removeItem(at: tmp)
        UserDefaults.standard.removeObject(forKey: ProjectTreeMode.defaultsKey)
    }

    /// A book-shaped project on disk: the entry includes four files in nested
    /// folders; `book/front-matter/titlepage.tex` is opened and active.
    private func bookProject() async throws -> (ShellModel, URL) {
        let m = ShellModel()
        let root = tmp.appendingPathComponent("book project")
        let files = [
            "book/includes/_includes.tex": "\\newcommand{\\x}{x}\n",
            "book/front-matter/titlepage.tex": "Title\n",
            "book/chapters/ch2.tex": "Two\n",
            "book/chapters/ch10.tex": "Ten\n",
        ]
        for (path, text) in files {
            let url = root.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try text.write(to: url, atomically: true, encoding: .utf8)
        }
        let entry = root.appendingPathComponent("main.tex")
        try """
        \\documentclass{book}
        \\input{book/includes/_includes}
        \\begin{document}
        \\input{book/front-matter/titlepage}
        \\input{book/chapters/ch2}
        \\input{book/chapters/ch10}
        \\end{document}
        """.write(to: entry, atomically: true, encoding: .utf8)
        XCTAssertEqual(m.openTex(at: entry), .opened)
        let ok = await m.openAndSwitch("book/front-matter/titlepage.tex", role: .included(from: "main.tex")) { XCTFail($0) }
        XCTAssertTrue(ok)
        m.flushChrome()
        return (m, root)
    }

    func testProjectSectionTreeRowsGroupTheModelsRows() async throws {
        let (m, _) = try await bookProject()
        XCTAssertEqual(m.activePath, "book/front-matter/titlepage.tex")
        let args = (listing: m.project.listing, kinds: m.documentKinds, closure: m.project.discoverClosure())
        let flat = ProjectSection.rows(listing: args.listing, kinds: args.kinds, closure: args.closure, packages: m.manifest.rows, activePath: m.activePath)
        let tree = ProjectSection.treeRows(listing: args.listing, kinds: args.kinds, closure: args.closure, packages: m.manifest.rows, activePath: m.activePath)
        XCTAssertEqual(flat.map(\.title), ["main.tex", "book/front-matter/titlepage.tex",
                                           "book/includes/_includes.tex", "book/chapters/ch2.tex", "book/chapters/ch10.tex"],
                       "flat mode is today's list")
        XCTAssertEqual(outline(tree), [
            "0:book/",
            "1:chapters/", "2:ch2.tex", "2:ch10.tex",
            "1:front-matter/", "2:titlepage.tex",
            "1:includes/", "2:_includes.tex",
            "0:main.tex",
        ])
        // The same file rows, same ids/icons/states — only the title and
        // tooltip differ.
        let leaves = flat.map { f in (f, find(f.id, in: tree)) }
        for (f, t) in leaves {
            let t = try XCTUnwrap(t, f.id)
            XCTAssertEqual(t.icon, f.icon, f.id)
            XCTAssertEqual(t.dimmed, f.dimmed, f.id)
            XCTAssertEqual(t.accessibilityLabel, f.accessibilityLabel, f.id)
        }
        XCTAssertEqual(find("main.tex", in: tree)?.icon, "doc.text.fill", "the root document keeps its badge")
        XCTAssertEqual(find("closed:book/chapters/ch2.tex", in: tree)?.dimmed, false, "the document uses it, open or not")
        XCTAssertEqual(find("folder:book/chapters", in: tree)?.dimmed, false, "a folder of closed includes reads like every folder")
        XCTAssertEqual(find("folder:book/front-matter", in: tree)?.dimmed, false)
        m.files.detachHelper()
    }

    // MARK: hosted: the real ProjectSection

    private static func descendants(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(descendants) }

    private func selectedID(_ outline: NSOutlineView) -> String? {
        guard outline.selectedRow >= 0 else { return nil }
        return (outline.item(atRow: outline.selectedRow) as? SidebarTree.Coordinator.Node)?.row.id
    }

    private func waitFor(_ what: String, _ condition: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(10)
        while !condition(), Date() < deadline { try await Task.sleep(nanoseconds: 30_000_000) }
        XCTAssertTrue(condition(), what)
    }

    func testTogglingTheModeKeepsTheSelectionAndRevealsTheActiveFile() async throws {
        let (m, root) = try await bookProject()
        let scope = m.project.projectRoot?.path ?? ""
        defer {
            if var all = UserDefaults.standard.dictionary(forKey: ProjectTreeExpansion.defaultsKey) {
                all[scope] = nil
                UserDefaults.standard.set(all, forKey: ProjectTreeExpansion.defaultsKey)
            }
        }
        XCTAssertFalse(scope.isEmpty)
        XCTAssertTrue(scope.hasSuffix(root.lastPathComponent))
        UserDefaults.standard.set(true, forKey: ProjectTreeMode.defaultsKey)
        // Stored expansion from an earlier session: a folder since deleted
        // (pruned at the next report) and a folder on disk that the tree
        // does not list (kept; it may be listed once the closure is known).
        try FileManager.default.createDirectory(at: root.appendingPathComponent("figures"), withIntermediateDirectories: true)
        ProjectTreeExpansion.save(["folder:gone/away", "folder:figures"], scope: scope)

        let hostView = NSHostingView(rootView: ProjectSection().environment(m))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 420)
        let window = HostedWindowSupport.window(contentRect: hostView.frame, styleMask: [.titled, .closable])
        window.isReleasedWhenClosed = false
        window.contentView = hostView
        window.orderFrontRegardless() // never makeKey
        defer { window.orderOut(nil) }
        hostView.layoutSubtreeIfNeeded()

        var found: NSOutlineView?
        try await waitFor("the Project tree is hosted") {
            found = Self.descendants(hostView).compactMap { $0 as? NSOutlineView }.first { $0.accessibilityLabel() == "Project tree" }
            return found != nil
        }
        let outline = try XCTUnwrap(found)
        let active = "book/front-matter/titlepage.tex"
        let coordinator = try XCTUnwrap(outline.dataSource as? SidebarTree.Coordinator)
        func node(_ id: String) -> SidebarTree.Coordinator.Node? { coordinator.nodes[id] }

        // Tree mode: the folders holding the active file opened; the
        // selection is the active file; the sibling folders stay closed.
        try await waitFor("tree rows") { node("folder:book") != nil }
        try await waitFor("active file selected in the tree") { self.selectedID(outline) == active }
        XCTAssertTrue(outline.isItemExpanded(node("folder:book")))
        XCTAssertTrue(outline.isItemExpanded(node("folder:book/front-matter")))
        XCTAssertFalse(outline.isItemExpanded(node("folder:book/includes")))
        XCTAssertEqual(outline.level(forRow: outline.selectedRow), 2)
        XCTAssertGreaterThan(outline.indentationPerLevel, 0)
        XCTAssertEqual(ProjectTreeExpansion.load(scope: scope), ["folder:book", "folder:book/front-matter", "folder:figures"],
                       "auto-expansion persists; a deleted folder's id is pruned, an unlisted folder on disk is kept")
        // Accessibility: a real outline (rows report disclosure levels).
        XCTAssertEqual(outline.accessibilityRole(), .outline)

        // Flat mode: the old list, same selection.
        UserDefaults.standard.set(false, forKey: ProjectTreeMode.defaultsKey)
        try await waitFor("flat rows") { node("folder:book") == nil && coordinator.roots.count == 5 }
        XCTAssertEqual(selectedID(outline), active, "switching to flat keeps the selection")
        XCTAssertEqual(outline.level(forRow: outline.selectedRow), 0)
        XCTAssertEqual(outline.indentationPerLevel, 0)
        XCTAssertEqual(m.activePath, active, "a mode switch never switches documents")

        // Back to the tree: same selection, the user's expansion restored.
        UserDefaults.standard.set(true, forKey: ProjectTreeMode.defaultsKey)
        try await waitFor("tree rows again") { node("folder:book") != nil }
        try await waitFor("selection kept") { self.selectedID(outline) == active }
        XCTAssertTrue(outline.isItemExpanded(node("folder:book/front-matter")))

        // A folder takes the selection without switching documents, and a
        // user's collapse/expand persists.
        let includes = try XCTUnwrap(node("folder:book/includes"))
        outline.selectRowIndexes([outline.row(forItem: includes)], byExtendingSelection: false)
        outline.expandItem(includes)
        XCTAssertEqual(m.activePath, active)
        XCTAssertTrue(ProjectTreeExpansion.load(scope: scope).contains("folder:book/includes"))
        outline.collapseItem(includes)
        XCTAssertFalse(ProjectTreeExpansion.load(scope: scope).contains("folder:book/includes"))
        m.files.detachHelper()
    }

    /// One Up-arrow onto a "missing, create" row created the file. Moving
    /// the selection, by any route, only selects it; Return creates it.
    func testOnlyADeliberateActionCreatesAMissingFile() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("missing-row-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let entry = root.appendingPathComponent("main.tex")
        try "\\input{absent}\n\\input{zeta}\n".write(to: entry, atomically: true, encoding: .utf8)
        try "z\n".write(to: root.appendingPathComponent("zeta.tex"), atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: entry), .opened)
        defer { m.files.detachHelper() }
        m.flushChrome()
        UserDefaults.standard.set(true, forKey: ProjectTreeMode.defaultsKey)

        let hostView = NSHostingView(rootView: ProjectSection().environment(m))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 420)
        let window = HostedWindowSupport.window(contentRect: hostView.frame, styleMask: [.titled, .closable])
        window.isReleasedWhenClosed = false
        window.contentView = hostView
        window.orderFrontRegardless() // never makeKey
        defer { window.orderOut(nil) }
        hostView.layoutSubtreeIfNeeded()
        var found: NSOutlineView?
        let missing = "missing:absent:main.tex"
        try await waitFor("the missing row is listed") {
            found = Self.descendants(hostView).compactMap { $0 as? NSOutlineView }.first { $0.accessibilityLabel() == "Project tree" }
            return (found?.dataSource as? SidebarTree.Coordinator)?.nodes[missing] != nil && found.map { self.selectedID($0) } == "main.tex"
        }
        let outline = try XCTUnwrap(found)
        let coordinator = try XCTUnwrap(outline.dataSource as? SidebarTree.Coordinator)
        let file = root.appendingPathComponent("absent.tex").path
        func press(_ code: UInt16, _ character: Int) throws {
            let c = String(UnicodeScalar(character)!)
            outline.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                                 windowNumber: window.windowNumber, context: nil, characters: c,
                                                                 charactersIgnoringModifiers: c, isARepeat: false, keyCode: code)))
        }
        func settle() async throws { try await Task.sleep(nanoseconds: 300_000_000) }

        // The rows: absent.tex (missing), main.tex, zeta.tex.
        XCTAssertEqual(coordinator.roots.map(\.row.id), [missing, "main.tex", "closed:zeta.tex"])
        try press(126, NSUpArrowFunctionKey)
        XCTAssertEqual(selectedID(outline), missing)
        try await settle()
        XCTAssertFalse(FileManager.default.fileExists(atPath: file), "an arrow key creates nothing")
        XCTAssertEqual(m.activePath, "main.tex")
        XCTAssertEqual(selectedID(outline), missing, "the selection rests on the row, so Return can act on it")

        // Any other route to the row (type-select, VoiceOver, code) ends in the same selection change.
        outline.deselectAll(nil)
        outline.selectRowIndexes([0], byExtendingSelection: false)
        try await settle()
        XCTAssertFalse(FileManager.default.fileExists(atPath: file), "selecting creates nothing")

        // An ordinary file still opens as the selection reaches it.
        try press(125, NSDownArrowFunctionKey)
        XCTAssertEqual(selectedID(outline), "main.tex")
        try press(125, NSDownArrowFunctionKey)
        try await waitFor("arrowing onto a file opens it") { m.activePath == "zeta.tex" }
        try await waitFor("the opened file is selected") { self.selectedID(outline) == "zeta.tex" }
        XCTAssertFalse(FileManager.default.fileExists(atPath: file))

        // Return on the selected row creates.
        outline.selectRowIndexes([outline.row(forItem: coordinator.nodes[missing])], byExtendingSelection: false)
        XCTAssertEqual(selectedID(outline), missing)
        try press(36, 13)
        try await waitFor("Return creates the file") { FileManager.default.fileExists(atPath: file) }
        try await waitFor("the created file is the active tab") { m.activePath == "absent.tex" }
    }

    /// A click and an accessibility press activate a row that selecting
    /// does not; Return activates every row that is not a folder.
    func testClickAndAccessibilityPressActivateARowSelectionDoesNot() async throws {
        var activated: [String] = []
        var rows = Self.bookRows
        rows.append(SidebarTree.Row(id: "missing", icon: "doc", iconColor: .labelColor, title: "missing", selectionActivates: false))
        let (window, outline, coordinator) = try await hostTree(SidebarTree(rows: rows, selectedID: nil, onSelect: { activated.append($0) },
                                                                            accessibilityLabel: "Test tree"))
        defer { window.orderOut(nil) }
        let row = outline.row(forItem: coordinator.nodes["missing"])
        outline.selectRowIndexes([row], byExtendingSelection: false)
        XCTAssertEqual(activated, [])
        coordinator.clicked(row: row, at: nil)
        XCTAssertEqual(activated, ["missing"])
        let cell = try XCTUnwrap(outline.view(atColumn: 0, row: row, makeIfNecessary: true) as? TreeCellView)
        XCTAssertEqual(cell.accessibilityRole(), .button)
        XCTAssertTrue(cell.accessibilityPerformPress())
        XCTAssertEqual(activated, ["missing", "missing"])
        let main = outline.row(forItem: coordinator.nodes["main.tex"])
        outline.selectRowIndexes([main], byExtendingSelection: false)
        XCTAssertEqual(activated, ["missing", "missing", "main.tex"])
        XCTAssertTrue(coordinator.activateSelection(), "Return opens an ordinary file too: arrowing onto it only showed it")
        XCTAssertEqual(activated, ["missing", "missing", "main.tex", "main.tex"])
        let plain = try XCTUnwrap(outline.view(atColumn: 0, row: main, makeIfNecessary: true) as? TreeCellView)
        XCTAssertEqual(plain.accessibilityRole(), .button, "VoiceOver says it can be opened")
        XCTAssertTrue(plain.accessibilityPerformPress())
        XCTAssertEqual(activated, ["missing", "missing", "main.tex", "main.tex", "main.tex"])
    }

    /// The row the arrows are on is gone after its file moved: the active
    /// row is selected again, not the row now at that place.
    func testAMovedFilesRowGivesTheSelectionBackToTheActiveRow() async throws {
        func row(_ id: String) -> SidebarTree.Row { .init(id: id, icon: "doc", iconColor: .labelColor, title: id) }
        var browsed: [String] = [], activated: [String] = []
        let (window, outline, coordinator) = try await hostTree(SidebarTree(rows: ["a", "b", "c", "d"].map(row), selectedID: "a",
                                                                            onSelect: { activated.append($0) }, onBrowse: { browsed.append($0) },
                                                                            accessibilityLabel: "Test tree"))
        defer { window.orderOut(nil) }
        XCTAssertTrue(window.makeFirstResponder(outline))
        outline.selectRowIndexes([1], byExtendingSelection: false)
        XCTAssertEqual(browsed, ["b"])
        coordinator.reload(["a", "x", "b", "c", "d"].map(row))
        coordinator.syncSelection(to: "a")
        XCTAssertEqual(outline.selectedRow, 2, "a reload keeps the row the arrows are on")
        coordinator.reload(["a", "c", "d", "sub/b"].map(row))
        coordinator.syncSelection(to: "a")
        XCTAssertEqual(outline.selectedRow, 0)
        XCTAssertEqual(browsed, ["b"], "no other file is shown")
        XCTAssertTrue(coordinator.activateSelection())
        XCTAssertEqual(activated, ["a"])
    }

    /// Move To… into a folder that is closed in the tree: the file is active
    /// under its new path before the rows show it, and no row was selected.
    func testAFileMovedIntoAClosedFolderIsSelectedThere() async throws {
        func rows(_ paths: [String]) -> [SidebarTree.Row] {
            ProjectFileTree.build(paths.map { .init(path: $0, row: .init(id: $0, icon: "doc", iconColor: .labelColor, title: ($0 as NSString).lastPathComponent)) })
        }
        let (window, outline, coordinator) = try await hostTree(SidebarTree(rows: rows(["a/one.tex", "b/two.tex", "main.tex"]), selectedID: "a/one.tex",
                                                                            onSelect: { _ in }, accessibilityLabel: "Test tree"))
        defer { window.orderOut(nil) }
        coordinator.syncSelection(to: "b/one.tex")
        coordinator.reload(rows(["b/one.tex", "b/two.tex", "main.tex"]))
        coordinator.syncSelection(to: "b/one.tex")
        XCTAssertGreaterThanOrEqual(outline.selectedRow, 0, "a row is selected")
        XCTAssertEqual(outline.selectedRow, outline.row(forItem: coordinator.nodes["b/one.tex"]))
    }

    /// A file's row changes its id as the file opens, before the file is the active one.
    func testARowKeepsTheSelectionWhenItsFileOpens() async throws {
        func row(_ id: String) -> SidebarTree.Row { .init(id: id, icon: "doc", iconColor: .labelColor, title: id) }
        let (window, outline, coordinator) = try await hostTree(SidebarTree(rows: ["a", "closed:b", "closed:c"].map(row), selectedID: "a",
                                                                            onSelect: { _ in }, onBrowse: { _ in }, accessibilityLabel: "Test tree"))
        defer { window.orderOut(nil) }
        XCTAssertTrue(window.makeFirstResponder(outline))
        outline.selectRowIndexes([1], byExtendingSelection: false)
        coordinator.reload(["a", "b", "closed:c"].map(row))
        for active in ["a", "b"] {
            coordinator.syncSelection(to: active)
            XCTAssertEqual(outline.selectedRow, 1)
        }
        outline.selectRowIndexes([2], byExtendingSelection: false)
        coordinator.syncSelection(to: "a")
        XCTAssertEqual(outline.selectedRow, 2, "an earlier file becoming active does not take the selection")
    }

    // MARK: hosted: SidebarTree's click and drop paths

    /// A three-level tree: `book/` holds `chapters/` (two files) and a file.
    private static let bookRows: [SidebarTree.Row] = {
        func file(_ path: String) -> SidebarTree.Row {
            SidebarTree.Row(id: path, icon: "doc.text", iconColor: .labelColor, title: (path as NSString).lastPathComponent)
        }
        return ProjectFileTree.build(["book/chapters/ch1.tex", "book/chapters/ch2.tex", "book/intro.tex", "main.tex"].map {
            ProjectFileTree.Item(path: $0, row: file($0))
        })
    }()

    /// Hosts a bare `SidebarTree` (no model) and returns its outline.
    private func hostTree(_ tree: SidebarTree) async throws -> (NSWindow, NSOutlineView, SidebarTree.Coordinator) {
        let hostView = NSHostingView(rootView: tree.frame(width: 280, height: 320))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 320)
        let window = HostedWindowSupport.window(contentRect: hostView.frame, styleMask: [.titled, .closable])
        window.isReleasedWhenClosed = false
        window.contentView = hostView
        window.orderFrontRegardless() // never makeKey
        hostView.layoutSubtreeIfNeeded()
        var found: NSOutlineView?
        try await waitFor("the tree is hosted") {
            found = Self.descendants(hostView).compactMap { $0 as? NSOutlineView }.first
            return (found?.dataSource as? SidebarTree.Coordinator)?.nodes.isEmpty == false
        }
        let outline = try XCTUnwrap(found)
        return (window, outline, try XCTUnwrap(outline.dataSource as? SidebarTree.Coordinator))
    }

    /// A click on a folder row's title toggles the folder and never reaches
    /// `onSelect`; a click on its disclosure triangle is left to AppKit; a
    /// click on a file row activates it.
    func testClickingAFolderRowTogglesIt() async throws {
        var selected: [String] = []
        var reported: [Set<String>] = []
        let (window, outline, coordinator) = try await hostTree(SidebarTree(
            rows: Self.bookRows, selectedID: nil, onSelect: { selected.append($0) }, accessibilityLabel: "Test tree",
            onExpansionChange: { reported.append($0) }))
        defer { window.orderOut(nil) }
        let book = try XCTUnwrap(coordinator.nodes["folder:book"])
        XCTAssertFalse(outline.isItemExpanded(book))

        func click(_ node: SidebarTree.Coordinator.Node, onTriangle: Bool = false) {
            let row = outline.row(forItem: node)
            XCTAssertGreaterThanOrEqual(row, 0)
            let rect = onTriangle ? outline.frameOfOutlineCell(atRow: row) : outline.rect(ofRow: row)
            // The title sits well clear of the disclosure triangle.
            coordinator.clicked(row: row, at: NSPoint(x: onTriangle ? rect.midX : rect.maxX - 20, y: rect.midY))
        }

        click(book, onTriangle: true)
        XCTAssertFalse(outline.isItemExpanded(book), "the triangle is AppKit's own (it toggles before the action fires)")
        click(book)
        XCTAssertTrue(outline.isItemExpanded(book), "a click on a closed folder opens it")
        XCTAssertEqual(reported.last, ["folder:book"])
        let chapters = try XCTUnwrap(coordinator.nodes["folder:book/chapters"])
        click(chapters)
        XCTAssertTrue(outline.isItemExpanded(chapters))
        XCTAssertEqual(reported.last, ["folder:book", "folder:book/chapters"])
        click(book)
        XCTAssertFalse(outline.isItemExpanded(book), "a click on an open folder closes it")
        XCTAssertEqual(reported.last, ["folder:book/chapters"], "the inner folder's state is kept for the next open")
        XCTAssertEqual(selected, [], "a folder click never activates a row")

        click(book)
        XCTAssertTrue(outline.isItemExpanded(chapters), "re-opening restores the inner folder")
        click(try XCTUnwrap(coordinator.nodes["book/intro.tex"]))
        XCTAssertEqual(selected, ["book/intro.tex"], "a file click activates it")
    }

    /// `validateDrop` retargets every proposal onto a folder (or the root)
    /// and asks `dropFolder` with that row's id; `acceptDrop` moves into the
    /// folder it answered. Drags from anywhere else are refused.
    func testDropsRetargetOntoFolders() async throws {
        var asked: [String?] = []
        var moved: [String] = []
        var tree = SidebarTree(rows: Self.bookRows, selectedID: nil, onSelect: { _ in }, accessibilityLabel: "Test tree")
        tree.dropFolder = { _, id in
            asked.append(id)
            return id == "folder:book/chapters" ? nil : ProjectTreeMove.dropFolder(rowID: id) // refuse one, as a no-op move would be
        }
        tree.onMove = { path, folder in moved.append("\(path) -> \(folder)") }
        var dropped: [String] = []
        tree.dropFilesFolder = { ProjectTreeMove.dropFolder(rowID: $0) }
        tree.onDropFiles = { files, folder in dropped += files.map { "\($0.path) -> \(folder)" } }
        let (window, outline, coordinator) = try await hostTree(tree)
        defer { window.orderOut(nil) }
        outline.expandItem(nil, expandChildren: true)
        let node = { (id: String) in coordinator.nodes[id]! }
        let drag = FakeDrag(source: outline, path: "main.tex")
        let onItem = NSOutlineViewDropOnItemIndex

        // On a file row: its folder.
        XCTAssertEqual(coordinator.outlineView(outline, validateDrop: drag, proposedItem: node("book/intro.tex"), proposedChildIndex: onItem), .move)
        XCTAssertEqual(asked.last, "folder:book")
        XCTAssertTrue(coordinator.outlineView(outline, acceptDrop: drag, item: node("book/intro.tex"), childIndex: onItem))
        XCTAssertEqual(moved.last, "main.tex -> book")
        // Between rows inside a folder: that folder, not a gap.
        XCTAssertEqual(coordinator.outlineView(outline, validateDrop: drag, proposedItem: node("folder:book"), proposedChildIndex: 1), .move)
        XCTAssertEqual(asked.last, "folder:book")
        // On a folder row: the folder; refused when `dropFolder` says no.
        XCTAssertEqual(coordinator.outlineView(outline, validateDrop: drag, proposedItem: node("folder:book/chapters"), proposedChildIndex: onItem), [])
        XCTAssertEqual(asked.last, "folder:book/chapters")
        XCTAssertEqual(coordinator.outlineView(outline, validateDrop: drag, proposedItem: node("book/chapters/ch1.tex"), proposedChildIndex: onItem), [],
                       "a file in a refused folder is refused too")
        XCTAssertFalse(coordinator.outlineView(outline, acceptDrop: drag, item: node("folder:book/chapters"), childIndex: onItem))
        // A root-level file row or the empty space: the project root.
        XCTAssertEqual(coordinator.outlineView(outline, validateDrop: drag, proposedItem: node("main.tex"), proposedChildIndex: onItem), .move)
        XCTAssertEqual(asked.last, .some(nil))
        XCTAssertEqual(coordinator.outlineView(outline, validateDrop: drag, proposedItem: nil, proposedChildIndex: 0), .move)
        XCTAssertEqual(asked.last, .some(nil))
        // Only drags that started in this tree.
        let count = asked.count
        XCTAssertEqual(coordinator.outlineView(outline, validateDrop: FakeDrag(source: NSOutlineView(), path: "main.tex"),
                                               proposedItem: node("folder:book"), proposedChildIndex: onItem), [])
        XCTAssertEqual(asked.count, count, "a foreign drag never reaches dropFolder")
        XCTAssertEqual(moved, ["main.tex -> book"])
        // Finder's files are copied, into the same folders.
        let files = FakeDrag(source: NSObject(), path: "")
        files.pasteboard.clearContents()
        files.pasteboard.writeObjects([URL(fileURLWithPath: "/tmp/a.png") as NSURL, URL(fileURLWithPath: "/tmp/b.png") as NSURL])
        XCTAssertEqual(coordinator.outlineView(outline, validateDrop: files, proposedItem: node("book/intro.tex"), proposedChildIndex: onItem), .copy)
        XCTAssertTrue(coordinator.outlineView(outline, acceptDrop: files, item: node("book/intro.tex"), childIndex: onItem))
        XCTAssertEqual(dropped, ["/tmp/a.png -> book", "/tmp/b.png -> book"])
        XCTAssertEqual(moved.count, 1)
    }

    // MARK: hosted: hover

    /// The rows drawing a hover wash now (visible row views only).
    private func hoveredRows(_ outline: NSOutlineView) -> [Int] {
        var rows: [Int] = []
        outline.enumerateAvailableRowViews { view, row in
            if (view as? TreeRowView)?.hovering == true { rows.append(row) }
        }
        return rows.sorted()
    }

    /// Owner report 2026-10-04: scrolling under a still pointer left several
    /// rows (whole folder groups) hovered. Only the row under the pointer may
    /// hover — while the list scrolls, as rows shift on collapse, and none
    /// once the pointer is outside the visible tree.
    func testOnlyTheRowUnderTheStillPointerHoversWhileScrolling() async throws {
        func file(_ path: String) -> SidebarTree.Row {
            SidebarTree.Row(id: path, icon: "doc.text", iconColor: .labelColor, title: (path as NSString).lastPathComponent)
        }
        var paths = (1...12).map { "book/front-matter/fm\($0).tex" }
        paths += (1...40).map { "book/includes/chapter\($0).tex" }
        let rows = ProjectFileTree.build(paths.map { ProjectFileTree.Item(path: $0, row: file($0)) })
        let (window, plain, coordinator) = try await hostTree(SidebarTree(rows: rows, selectedID: nil, onSelect: { _ in },
                                                                          accessibilityLabel: "Test tree"))
        defer { window.orderOut(nil) }
        let outline = try XCTUnwrap(plain as? TreeOutlineView)
        let clip = try XCTUnwrap(outline.enclosingScrollView?.contentView)
        outline.expandItem(nil, expandChildren: true)
        outline.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(outline.bounds.height, clip.bounds.height * 3, "the tree scrolls")

        // A still pointer over the fourth row (the second front-matter file).
        let start = outline.rect(ofRow: 3)
        let pointer = outline.convert(NSPoint(x: start.midX, y: start.midY), to: nil)
        outline.pointerLocation = { pointer }
        outline.updateHover() // what the tracking area's mouseEntered does
        XCTAssertEqual(outline.hoveredRow, 3)
        XCTAssertEqual(hoveredRows(outline), [3])

        func rowUnderPointer() -> Int { outline.row(at: outline.convert(pointer, from: nil)) }
        // Scroll in uneven steps (rows are reused as they leave the view);
        // the hover follows the pointer, never the rows.
        var seen = Set<Int>()
        for step in 1...30 {
            clip.scroll(to: NSPoint(x: 0, y: CGFloat(step) * 17))
            outline.enclosingScrollView?.reflectScrolledClipView(clip)
            outline.layoutSubtreeIfNeeded()
            let under = rowUnderPointer()
            XCTAssertEqual(outline.hoveredRow, under, "step \(step)")
            XCTAssertEqual(hoveredRows(outline), under >= 0 ? [under] : [], "step \(step): no stale hover")
            seen.insert(under)
        }
        XCTAssertGreaterThan(seen.count, 10, "the rows really moved under the pointer")

        // Back to the top, then collapse a folder: rows shift under the pointer.
        clip.scroll(to: .zero)
        outline.enclosingScrollView?.reflectScrolledClipView(clip)
        XCTAssertEqual(hoveredRows(outline), [3])
        outline.collapseItem(coordinator.nodes["folder:book/front-matter"])
        outline.layoutSubtreeIfNeeded()
        XCTAssertEqual(outline.hoveredRow, rowUnderPointer())
        XCTAssertEqual(hoveredRows(outline), [rowUnderPointer()])

        // The pointer leaves the visible tree: nothing hovers.
        let outside = outline.convert(NSPoint(x: start.midX, y: clip.bounds.maxY + 40), to: nil)
        outline.pointerLocation = { outside }
        outline.updateHover()
        XCTAssertEqual(outline.hoveredRow, -1)
        XCTAssertEqual(hoveredRows(outline), [])
    }

    /// Owner report 2026-10-04: names middle-truncated ("additio…-topics")
    /// with room to spare, and the top-level folder icon clipped at the left.
    /// AppKit's `autoresizesOutlineColumn` grew the column by an indent per
    /// expand (wider than the sidebar: a sideways scroll) and shrank it per
    /// collapse (narrower: early truncation). The column must stay exactly
    /// the tree's width, and a name that fits is never truncated.
    func testTheColumnStaysTheTreeWidthSoNamesThatFitAreWhole() async throws {
        func file(_ path: String) -> SidebarTree.Row {
            SidebarTree.Row(id: path, icon: "doc.text", iconColor: .labelColor, title: (path as NSString).lastPathComponent)
        }
        let paths = ["book/front-matter/acknowledgements.tex", "book/includes/additional-topics/a.tex",
                     "book/includes/enumerative-combinatorics/b.tex", "main.tex"]
        let rows = ProjectFileTree.build(paths.map { ProjectFileTree.Item(path: $0, row: file($0)) })
        let (window, outline, coordinator) = try await hostTree(SidebarTree(rows: rows, selectedID: nil, onSelect: { _ in },
                                                                            accessibilityLabel: "Test tree"))
        defer { window.orderOut(nil) }
        let clip = try XCTUnwrap(outline.enclosingScrollView?.contentView)
        let includes = try XCTUnwrap(coordinator.nodes["folder:book/includes"])

        func check(_ when: String) throws {
            outline.layoutSubtreeIfNeeded()
            XCTAssertEqual(outline.tableColumns[0].width, clip.bounds.width, accuracy: 0.5, "\(when): column = visible width")
            XCTAssertLessThanOrEqual(outline.frame.width, clip.bounds.width + 0.5, "\(when): no sideways scroll")
            XCTAssertEqual(clip.bounds.minX, 0, "\(when): never scrolled sideways")
            for row in 0..<outline.numberOfRows {
                let cell = try XCTUnwrap(outline.view(atColumn: 0, row: row, makeIfNecessary: true))
                cell.layoutSubtreeIfNeeded()
                let title = try XCTUnwrap(Self.descendants(cell).compactMap { $0 as? NSTextField }.first { !$0.stringValue.isEmpty })
                XCTAssertGreaterThanOrEqual(title.frame.width + 0.5, title.intrinsicContentSize.width,
                                            "\(when): \(title.stringValue) fits and is not truncated")
                let icon = try XCTUnwrap(Self.descendants(cell).compactMap { $0 as? NSImageView }.first)
                XCTAssertGreaterThanOrEqual(outline.convert(icon.frame, from: cell).minX, outline.frameOfOutlineCell(atRow: row).maxX,
                                            "\(when): the icon clears the disclosure column")
            }
        }

        outline.expandItem(nil, expandChildren: true)
        try check("all expanded")
        outline.collapseItem(includes)
        try check("includes collapsed")
        outline.expandItem(includes)
        outline.collapseItem(coordinator.nodes["folder:book/includes/additional-topics"])
        outline.collapseItem(coordinator.nodes["folder:book/front-matter"])
        try check("inner folders collapsed")
        outline.expandItem(nil, expandChildren: true)
        try check("re-expanded")
    }

    /// #2779: a tab switch changed one row's spoken label (the active file)
    /// and the tree reloaded and re-expanded every folder. The rows are the
    /// same rows, so they are redrawn in place; the selection follows.
    func testATabSwitchRedrawsRowsInPlaceWithoutReloadingTheTree() async throws {
        let (m, _) = try await bookProject()
        let scope = m.project.projectRoot?.path ?? ""
        defer {
            if var all = UserDefaults.standard.dictionary(forKey: ProjectTreeExpansion.defaultsKey) {
                all[scope] = nil
                UserDefaults.standard.set(all, forKey: ProjectTreeExpansion.defaultsKey)
            }
        }
        UserDefaults.standard.set(true, forKey: ProjectTreeMode.defaultsKey)
        let hostView = NSHostingView(rootView: ProjectSection().environment(m))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 420)
        let window = HostedWindowSupport.window(contentRect: hostView.frame, styleMask: [.titled, .closable])
        window.isReleasedWhenClosed = false
        window.contentView = hostView
        window.orderFrontRegardless() // never makeKey
        defer { window.orderOut(nil) }
        hostView.layoutSubtreeIfNeeded()
        var found: NSOutlineView?
        try await waitFor("the Project tree is hosted") {
            found = Self.descendants(hostView).compactMap { $0 as? NSOutlineView }.first { $0.accessibilityLabel() == "Project tree" }
            return found != nil
        }
        let outline = try XCTUnwrap(found)
        let coordinator = try XCTUnwrap(outline.dataSource as? SidebarTree.Coordinator)
        let active = "book/front-matter/titlepage.tex"
        try await waitFor("active file selected") { self.selectedID(outline) == active }
        let reloads = coordinator.reloads, inPlace = coordinator.inPlaceUpdates
        let label = coordinator.nodes["main.tex"]?.row.accessibilityLabel

        _ = m.project.switchDocument(to: "main.tex")
        m.flushChrome()
        try await waitFor("the selection follows the switch") { self.selectedID(outline) == "main.tex" }
        try await waitFor("the rows were updated") { coordinator.nodes["main.tex"]?.row.accessibilityLabel != label }
        XCTAssertEqual(coordinator.reloads, reloads, "a tab switch does not reload the tree")
        XCTAssertGreaterThan(coordinator.inPlaceUpdates, inPlace)
        XCTAssertTrue(outline.isItemExpanded(coordinator.nodes["folder:book/front-matter"]), "the expansion is untouched")

        XCTAssertFalse(SidebarTree.Coordinator.sameShape([SidebarTree.Row(id: "a", icon: "", iconColor: .labelColor, title: "a")],
                                                         [SidebarTree.Row(id: "b", icon: "", iconColor: .labelColor, title: "a")]),
                       "another id is another shape: a reload")
        m.files.detachHelper()
    }
}

/// The parts of a drag `SidebarTree` reads: its source and its pasteboard.
@MainActor
final class FakeDrag: NSObject, @preconcurrency NSDraggingInfo {
    let source: AnyObject
    let pasteboard = NSPasteboard.withUniqueName()

    init(source: AnyObject, path: String) {
        self.source = source
        super.init()
        pasteboard.clearContents()
        pasteboard.setString(path, forType: SidebarTree.Coordinator.rowPasteboardType)
    }

    var draggingDestinationWindow: NSWindow? { nil }
    var draggingSourceOperationMask: NSDragOperation { .move }
    var draggingLocation: NSPoint { .zero }
    var draggedImageLocation: NSPoint { .zero }
    var draggedImage: NSImage? { nil }
    var draggingPasteboard: NSPasteboard { pasteboard }
    var draggingSource: Any? { source }
    var draggingSequenceNumber: Int { 1 }
    func slideDraggedImage(to screenPoint: NSPoint) {}
    var draggingFormation: NSDraggingFormation = .default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    func enumerateDraggingItems(options enumOpts: NSDraggingItemEnumerationOptions = [], for view: NSView?,
                                classes classArray: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:],
                                using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
    var springLoadingHighlight: NSSpringLoadingHighlight { .none }
    func resetSpringLoading() {}
}
