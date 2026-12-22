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
}
