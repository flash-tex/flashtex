import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// A folder opened in the Project tree slid its rows in from under the
/// folder row (NSOutlineView's expand animation, ~0.25 s): for that time
/// every row below sat one or more rows above its place, so a click aimed at
/// a row just after the expand landed on the row below (found driving
/// infdesc-x2's `book` folder). The tree now opens and closes folders at once,
/// like the IntelliJ tree it is styled after.
@MainActor
final class SidebarTreeInstantExpandTests: XCTestCase {
    private static func rows() -> [SidebarTree.Row] {
        let paths = (1...8).map { "book/chapter\($0).tex" } + ["main.tex"]
        return ProjectFileTree.build(paths.map { path in
            ProjectFileTree.Item(path: path, row: SidebarTree.Row(id: path, icon: "doc.text", iconColor: .labelColor,
                                                                  title: (path as NSString).lastPathComponent))
        })
    }

    private static func descendants(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(descendants) }

    /// The rows still moving: row views whose layer (or a sublayer) runs an
    /// animation, or whose frame is not yet where its row is.
    private static func sliding(_ o: NSOutlineView) -> [String] {
        func animated(_ layer: CALayer?) -> Bool {
            guard let layer else { return false }
            if !(layer.animationKeys() ?? []).isEmpty { return true }
            return (layer.sublayers ?? []).contains { animated($0) }
        }
        RunLoop.current.run(until: Date().addingTimeInterval(0.06)) // the slide, if any, is under way
        o.window?.displayIfNeeded()
        var out: [String] = []
        for index in 0..<o.numberOfRows {
            guard let view = o.rowView(atRow: index, makeIfNecessary: false) else { continue }
            if animated(view.layer) { out.append("row \(index) animating") }
            if abs(view.frame.minY - o.rect(ofRow: index).minY) > 0.5 { out.append("row \(index) at \(view.frame.minY), not \(o.rect(ofRow: index).minY)") }
        }
        if animated(o.layer) { out.append("outline layer animating") }
        return out
    }

    /// A click on row `index`'s disclosure triangle: the button AppKit puts
    /// in the row (`NSOutlineView.disclosureButtonIdentifier`), clicked.
    private static func clickDisclosureTriangle(of index: Int, in o: NSOutlineView) {
        o.layoutSubtreeIfNeeded()
        guard let rowView = o.rowView(atRow: index, makeIfNecessary: true) else { return XCTFail("row \(index) has a view") }
        let buttons = descendants(rowView).compactMap { $0 as? NSButton }
            .filter { $0.identifier == NSOutlineView.disclosureButtonIdentifier }
        guard let button = buttons.first else { return XCTFail("row \(index) has a disclosure triangle") }
        button.performClick(nil)
    }

    func testTheDisclosureTriangleOpensAFolderWithEveryRowInPlaceAtOnce() async throws {
        var reported: [Set<String>] = []
        let tree = SidebarTree(rows: Self.rows(), selectedID: nil, onSelect: { _ in }, accessibilityLabel: "Test tree",
                               expansionScope: "project", expandedIDs: { _ in [] },
                               onExpansionChange: { reported.append($0) })
        let hostView = NSHostingView(rootView: tree.frame(width: 280, height: 400))
        hostView.frame = NSRect(x: 0, y: 0, width: 280, height: 400)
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
            if let o = outline, o.numberOfRows == 2 { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        let o = try XCTUnwrap(outline)
        XCTAssertEqual(o.numberOfRows, 2, "book (closed) and main.tex")

        Self.clickDisclosureTriangle(of: 0, in: o) // the triangle opens the folder
        XCTAssertEqual(o.numberOfRows, 10)
        XCTAssertEqual(Self.sliding(o), [], "every row is in its place right after the click")
        XCTAssertEqual(reported.last, ["folder:book"], "the open folder is remembered for the project")

        Self.clickDisclosureTriangle(of: 0, in: o) // and closes it
        XCTAssertEqual(o.numberOfRows, 2)
        XCTAssertEqual(Self.sliding(o), [], "main.tex is back under the folder at once")
        XCTAssertEqual(reported.last, [], "and so is its closing")
    }
}
