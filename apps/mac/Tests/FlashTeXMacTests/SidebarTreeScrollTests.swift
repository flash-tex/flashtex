import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// #2684: opening a file from a long Project tree scrolled the sidebar back
/// to the top. The open changes the file's row, the tree reloads, and
/// `reloadData` collapses every folder before they are opened again.
@MainActor
final class SidebarTreeScrollTests: XCTestCase {
    private static func rows(openPath: String? = nil) -> [SidebarTree.Row] {
        let paths = (1...6).flatMap { c in (1...12).map { "book/chapter\(c)/section\($0).tex" } } + ["main.tex"]
        return ProjectFileTree.build(paths.map { path in
            ProjectFileTree.Item(path: path, row: SidebarTree.Row(id: path, icon: "doc.text", iconColor: .labelColor,
                                                                  title: (path as NSString).lastPathComponent,
                                                                  trailing: path == openPath ? "open" : nil))
        })
    }

    private static func descendants(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(descendants) }

    func testReloadingTheTreeKeepsItsScrollPosition() async throws {
        let folders: Set<String> = Set(["folder:book"] + (1...6).map { "folder:book/chapter\($0)" })
        let tree = SidebarTree(rows: Self.rows(), selectedID: nil, onSelect: { _ in }, accessibilityLabel: "Test tree",
                               expansionScope: "project", expandedIDs: { _ in folders })
        let hostView = NSHostingView(rootView: tree.frame(width: 280, height: 320))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 320)
        let window = HostedWindowSupport.window(contentRect: hostView.frame, styleMask: [.titled])
        window.isReleasedWhenClosed = false
        window.contentView = hostView
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        hostView.layoutSubtreeIfNeeded()
        var outline: NSOutlineView?
        let deadline = Date().addingTimeInterval(10)
        while Date() < deadline {
            outline = Self.descendants(hostView).compactMap { $0 as? NSOutlineView }.first
            if let o = outline, o.numberOfRows > 70 { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        let o = try XCTUnwrap(outline)
        XCTAssertGreaterThan(o.numberOfRows, 70, "every folder is open")
        let coordinator = try XCTUnwrap(o.dataSource as? SidebarTree.Coordinator)
        let clip = try XCTUnwrap(o.enclosingScrollView?.contentView)
        let target = o.row(forItem: coordinator.nodes["book/chapter5/section7.tex"])
        o.scrollRowToVisible(target)
        let before = clip.bounds.origin
        XCTAssertGreaterThan(before.y, 500, "scrolled well down the tree")

        coordinator.reload(Self.rows(openPath: "book/chapter5/section7.tex")) // the opened file's row changed
        XCTAssertGreaterThan(o.numberOfRows, 70, "the folders are open again")
        XCTAssertEqual(clip.bounds.origin.y, before.y, accuracy: 0.5, "the tree stays where the user had scrolled it")
    }

    /// A file opened, closed, added or removed changes its own row: the
    /// folders were all closed and opened again for it, which a click felt.
    func testOnlyTheRowsThatChangedAreTouched() async throws {
        func rows(_ paths: [String]) -> [SidebarTree.Row] {
            ProjectFileTree.build(paths.map { .init(path: $0, row: .init(id: $0 == "a/2.tex" ? "closed:" + $0 : $0, icon: "doc", iconColor: .labelColor,
                                                                         title: ($0 as NSString).lastPathComponent)) })
        }
        let first = ["a/1.tex", "a/2.tex", "a/b/1.tex", "c/1.tex", "c/2.tex", "main.tex"]
        var saved: Set<String> = []
        let tree = SidebarTree(rows: rows(first), selectedID: "main.tex", onSelect: { _ in XCTFail("nothing was clicked") }, accessibilityLabel: "Test tree",
                               expansionScope: "project", expandedIDs: { _ in ["folder:a", "folder:a/b", "folder:d"] }, onExpansionChange: { saved = $0 })
        let hostView = NSHostingView(rootView: tree.frame(width: 280, height: 320))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 320)
        let window = HostedWindowSupport.window(contentRect: hostView.frame, styleMask: [.titled])
        window.isReleasedWhenClosed = false
        window.contentView = hostView
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        hostView.layoutSubtreeIfNeeded()
        try await Task.sleep(nanoseconds: 100_000_000)
        let o = try XCTUnwrap(Self.descendants(hostView).compactMap { $0 as? NSOutlineView }.first)
        let co = try XCTUnwrap(o.dataSource as? SidebarTree.Coordinator)
        func shown() -> [String] { (0 ..< o.numberOfRows).compactMap { (o.item(atRow: $0) as? SidebarTree.Coordinator.Node)?.row.id } }
        func selected() -> String? { (o.item(atRow: o.selectedRow) as? SidebarTree.Coordinator.Node)?.row.id }
        func assertAsReloaded(_ what: String, line: UInt = #line) {
            let patched = shown()
            co.reload(co.rows)
            XCTAssertEqual(patched, shown(), what, line: line)
        }
        let reloads = co.reloads, folder = try XCTUnwrap(co.nodes["folder:a"])

        var opened = rows(first)
        opened[0].children = opened[0].children?.map { var r = $0; if r.id == "closed:a/2.tex" { r.id = "a/2.tex" }; return r }
        co.update(opened)
        XCTAssertTrue(shown().contains("a/2.tex") && !shown().contains("closed:a/2.tex"), "\(shown())")
        co.syncSelection(to: "a/2.tex")
        XCTAssertEqual(selected(), "a/2.tex")
        XCTAssertTrue(co.nodes["folder:a"] === folder && o.isItemExpanded(folder), "its folder was not touched")
        // In a closed folder, a new open one, one gone, and a file above the selection.
        co.update(rows(["a/0.tex", "a/1.tex", "c/1.tex", "c/3.tex", "d/1.tex", "main.tex"]))
        co.syncSelection(to: "main.tex")
        XCTAssertEqual(selected(), "main.tex")
        XCTAssertEqual(co.reloads, reloads, "no reload")
        XCTAssertEqual(co.patches, 2)
        assertAsReloaded("the same rows as a reload shows")
        XCTAssertTrue(shown().contains("d/1.tex"), "\(shown())")
        XCTAssertFalse(shown().contains("c/3.tex"), "still closed")
        co.update(rows(["a/0.tex", "a/1.tex", "c/1.tex", "c/4.tex", "d/1.tex", "main.tex"]))
        o.expandItem(co.nodes["folder:c"])
        XCTAssertTrue(shown().contains("c/4.tex") && !shown().contains("c/3.tex"), "changed while closed: \(shown())")
        XCTAssertTrue(saved.contains("folder:c"))
    }

    /// The Outline opened at the top of a book, far from the section the caret
    /// is in, and again when the other chapters' rows arrived above it.
    func testTheOutlineShowsTheCurrentSection() async throws {
        func rows(_ range: ClosedRange<Int>) -> [SidebarTree.Row] {
            range.map { .init(id: "s\($0)", icon: "number", iconColor: .labelColor, title: "Section \($0)") }
        }
        func tree(_ rows: [SidebarTree.Row], _ id: String) -> some View {
            SidebarTree(rows: rows, selectedID: id, onSelect: { _ in }, accessibilityLabel: "Test outline", keepsSelectionInView: true)
                .frame(width: 280, height: 320)
        }
        let hostView = NSHostingView(rootView: tree(rows(100 ... 150), "s120"))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 320)
        let window = HostedWindowSupport.window(contentRect: hostView.frame, styleMask: [.titled])
        window.isReleasedWhenClosed = false
        window.contentView = hostView
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        func settle() async throws {
            hostView.layoutSubtreeIfNeeded()
            try await Task.sleep(nanoseconds: 100_000_000)
        }
        try await settle()
        let o = try XCTUnwrap(Self.descendants(hostView).compactMap { $0 as? NSOutlineView }.first)
        let clip = try XCTUnwrap(o.enclosingScrollView?.contentView)
        func shows(_ row: Int) -> Bool { o.selectedRow == row && clip.bounds.contains(o.rect(ofRow: row).insetBy(dx: 1, dy: 1)) }
        XCTAssertTrue(shows(20), "opened at the current section")
        hostView.rootView = tree(rows(1 ... 200), "s120")
        try await settle()
        XCTAssertTrue(shows(119), "still in view once the other files are read")
        hostView.rootView = tree(rows(1 ... 200), "s10")
        try await settle()
        XCTAssertTrue(shows(9), "follows the caret")

        clip.scroll(to: NSPoint(x: 0, y: o.rect(ofRow: 150).minY))
        let looking = clip.bounds.origin.y
        hostView.rootView = tree(rows(1 ... 201), "s10")
        try await settle()
        XCTAssertEqual(clip.bounds.origin.y, looking, accuracy: 0.5, "the user scrolled away: left alone")
    }
}
