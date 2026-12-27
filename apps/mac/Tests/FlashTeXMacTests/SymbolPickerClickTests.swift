import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

@MainActor
final class SymbolPickerClickTests: XCTestCase {
    /// A click on a row of Go to Symbol goes there, at the row's edge too.
    func testClickingARowGoesToItsHeading() async throws {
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
        func event(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                             windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        window.postEvent(try event(.leftMouseUp), atStart: false) // the table tracks the press until it
        // (Not through the window: one that is not key keeps the first click to itself.)
        try XCTUnwrap(window.contentView?.hitTest(at)).mouseDown(with: try event(.leftMouseDown))
        XCTAssertEqual(model.selection?.nsRange.location, (text as NSString).range(of: "\\section{Two}").location)
    }
}
