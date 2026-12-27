import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

@MainActor
final class SymbolPickerClickTests: XCTestCase {
    /// A row of Go to Symbol goes to its heading, and is the list's up to its edge.
    func testARowGoesToItsHeading() async throws {
        OwnerStateGuard.install()
        let model = ShellModel()
        model.autoCompile = false
        let text = "\\section{One}\nText.\n\\section{Two}\nMore.\n"
        model.documents = [.init(path: "main.tex", text: text)]
        model.activePath = "main.tex"
        let size = NSSize(width: 640, height: 420)
        let window = HostedWindowSupport.window(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled])
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: SymbolPickerSheet().environment(model))
        window.orderFront(nil)
        defer { window.orderOut(nil); window.contentView = nil }
        func table(in view: NSView?) -> NSTableView? {
            guard let view else { return nil }
            return view as? NSTableView ?? view.subviews.lazy.compactMap { table(in: $0) }.first
        }
        let deadline = Date().addingTimeInterval(5)
        while table(in: window.contentView)?.numberOfRows != 2, Date() < deadline { try await Task.sleep(nanoseconds: 10_000_000) }
        let list = try XCTUnwrap(table(in: window.contentView))
        XCTAssertEqual(list.numberOfRows, 2)
        window.contentView?.layoutSubtreeIfNeeded()

        let row = list.rect(ofRow: 1), at = list.convert(NSPoint(x: row.maxX - 3, y: row.midY), to: nil)
        XCTAssertTrue(window.contentView?.hitTest(at) === list, "the row's edge is the list's too")
        XCTAssertEqual(list.row(at: list.convert(at, from: nil)), 1)
        XCTAssertNotNil(list.action)
        // (A hosted window's table does not track a posted click: the row's press runs the same closure.)
        XCTAssertTrue(try XCTUnwrap(list.view(atColumn: 0, row: 1, makeIfNecessary: true)).accessibilityPerformPress())
        XCTAssertEqual(model.selection?.nsRange.location, (text as NSString).range(of: "\\section{Two}").location)
    }
}
