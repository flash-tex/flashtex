import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// #2783: with more tabs than fit, switching to a document whose tab was
/// scrolled out of the bar (from the palette, the sidebar) left no tab
/// highlighted. The bar scrolls the active tab into view.
@MainActor
final class DocumentTabBarScrollTests: XCTestCase {
    private static func descendants(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(descendants) }

    func testTheActiveTabIsScrolledIntoView() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("tabbar-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let names = (1...8).map { "chapters/a-rather-long-chapter-file-name-\($0).tex" }
        try FileManager.default.createDirectory(at: root.appendingPathComponent("chapters"), withIntermediateDirectories: true)
        for n in names { try "Text.\n".write(to: root.appendingPathComponent(n), atomically: true, encoding: .utf8) }
        let entry = root.appendingPathComponent("main.tex")
        try ("\\documentclass{article}\n\\begin{document}\n" + names.map { "\\input{\($0.dropLast(4))}\n" }.joined() + "\\end{document}\n")
            .write(to: entry, atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: entry), .opened)
        for n in names {
            let ok = await m.openAndSwitch(n, role: .included(from: "main.tex")) { XCTFail($0) }
            XCTAssertTrue(ok)
        }
        _ = m.project.switchDocument(to: "main.tex")
        m.flushChrome()

        HostedWindowSupport.prepare()
        let host = NSHostingView(rootView: DocumentTabBar().environment(m))
        host.frame = NSRect(x: 0, y: 0, width: 700, height: 32)
        let window = HostedWindowSupport.window(contentRect: host.frame, styleMask: [.titled])
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        host.layoutSubtreeIfNeeded()

        func scroll() -> NSScrollView? { Self.descendants(host).compactMap { $0 as? NSScrollView }.first }
        func offset() -> CGFloat { scroll()?.contentView.bounds.origin.x ?? -1 }
        func settle(_ cond: () -> Bool) async throws {
            let deadline = Date().addingTimeInterval(5)
            while !cond(), Date() < deadline {
                host.layoutSubtreeIfNeeded()
                try await Task.sleep(nanoseconds: 30_000_000)
            }
        }
        try await settle { scroll() != nil }
        let sv = try XCTUnwrap(scroll(), "the tab bar's scroll view")
        XCTAssertGreaterThan(sv.documentView?.frame.width ?? 0, sv.contentView.bounds.width, "the tabs overflow the bar")
        XCTAssertEqual(offset(), 0, accuracy: 1, "main.tex, the first tab, is active: no scroll")

        _ = m.project.switchDocument(to: names.last!)
        m.flushChrome()
        try await settle { offset() > 1 }
        let visible = sv.contentView.bounds
        let width = sv.documentView?.frame.width ?? 0
        // scrollTo shows the tab itself; the bar's own padding past it may stay out of view.
        XCTAssertGreaterThanOrEqual(visible.maxX, width - DS.Space.s - 1, "the last tab, now active, is in view at the end")

        _ = m.project.switchDocument(to: "main.tex")
        m.flushChrome()
        try await settle { offset() <= DS.Space.s }
        XCTAssertLessThanOrEqual(offset(), DS.Space.s, "back to the first tab (its padding may stay scrolled)")
        m.files.detachHelper()
    }

    /// A document in one file shows no Included Files menu; one that includes
    /// something does, and so does any other file in front.
    func testIncludedFilesIsShownOnlyWhenThereIsSomethingInIt() {
        XCTAssertFalse(ProjectMenu.isShown(active: "main.tex", entry: "main.tex", includes: false))
        XCTAssertTrue(ProjectMenu.isShown(active: "main.tex", entry: "main.tex", includes: true))
        XCTAssertTrue(ProjectMenu.isShown(active: "refs.bib", entry: "main.tex", includes: false))
    }
}
