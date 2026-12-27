import AppKit
import XCTest
@testable import FlashTeXMac

@MainActor
final class SidebarDividerTests: XCTestCase {
    /// Dragging the line down makes the Project tree taller by as much, and
    /// neither panel is dragged shut; a double-click shares the column evenly.
    func testDraggingTheDividerResizesTheProjectTree() throws {
        let total: CGFloat = 600
        var share = 0.0
        let handle = SidebarDividerHandle(frame: NSRect(x: 0, y: 0, width: 200, height: 7))
        handle.height = { SidebarDivider.projectHeight(share: share, total: total) ?? total / 2 }
        handle.drag = { share = Double($0 / total) }
        handle.reset = { share = 0 }
        func event(_ type: NSEvent.EventType, y: CGFloat, clicks: Int = 1) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: NSPoint(x: 10, y: y), modifierFlags: [], timestamp: 0, windowNumber: 0,
                                             context: nil, eventNumber: 0, clickCount: clicks, pressure: 1))
        }
        XCTAssertNil(SidebarDivider.projectHeight(share: share, total: total), "shared evenly until dragged")
        handle.mouseDown(with: try event(.leftMouseDown, y: 300))
        handle.mouseDragged(with: try event(.leftMouseDragged, y: 250))
        XCTAssertEqual(SidebarDivider.projectHeight(share: share, total: total), 350)
        handle.mouseDragged(with: try event(.leftMouseDragged, y: 180))
        XCTAssertEqual(SidebarDivider.projectHeight(share: share, total: total), 420, "measured from the press")
        handle.mouseDragged(with: try event(.leftMouseDragged, y: -400))
        XCTAssertEqual(SidebarDivider.projectHeight(share: share, total: total), total - SidebarDivider.minPanelHeight)
        handle.mouseUp(with: try event(.leftMouseUp, y: -400))
        handle.mouseDown(with: try event(.leftMouseDown, y: 100, clicks: 2))
        XCTAssertNil(SidebarDivider.projectHeight(share: share, total: total))
    }
}
