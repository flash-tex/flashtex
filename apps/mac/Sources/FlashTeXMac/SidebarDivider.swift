import AppKit
import SwiftUI

/// The line between the Project tree and the Outline: drag it to give one of
/// them more room, double-click it to share the column evenly again.
struct SidebarDivider: View {
    /// The Project tree's share of the column's height; 0: shared evenly.
    @Binding var share: Double
    /// The height the two panels share.
    let total: CGFloat

    static let defaultsKey = "FlashTeX.workspace.projectShare"
    /// A panel keeps its header and a few rows.
    static let minPanelHeight: CGFloat = 100

    /// The Project tree's height; nil: the panels share the column evenly.
    static func projectHeight(share: Double, total: CGFloat) -> CGFloat? {
        guard share > 0, total >= 2 * minPanelHeight else { return nil }
        return min(max((total * share).rounded(), minPanelHeight), total - minPanelHeight)
    }

    var body: some View {
        Divider().overlay(DS.Colors.separator)
            .overlay {
                Handle(height: { Self.projectHeight(share: share, total: total) ?? total / 2 },
                       drag: { if total >= 2 * Self.minPanelHeight { share = Double(min(max($0, Self.minPanelHeight), total - Self.minPanelHeight) / total) } },
                       reset: { share = 0 })
                    .frame(height: DS.Layout.resizeHandleHeight)
            }
            .zIndex(1) // the handle reaches over both panels
    }

    private struct Handle: NSViewRepresentable {
        let height: () -> CGFloat
        let drag: (CGFloat) -> Void
        let reset: () -> Void

        func makeNSView(context: Context) -> SidebarDividerHandle { SidebarDividerHandle() }
        func updateNSView(_ view: SidebarDividerHandle, context: Context) {
            (view.height, view.drag, view.reset) = (height, drag, reset)
        }
    }
}

final class SidebarDividerHandle: NSView {
    /// The height of the panel above.
    var height: () -> CGFloat = { 0 }
    /// Asks for a height for the panel above.
    var drag: (CGFloat) -> Void = { _ in }
    var reset: () -> Void = {}
    private var pressed: (y: CGFloat, height: CGFloat)?

    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .resizeUpDown) }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 { pressed = nil; return reset() }
        pressed = (event.locationInWindow.y, height())
    }
    override func mouseDragged(with event: NSEvent) {
        if let pressed { drag(pressed.height + pressed.y - event.locationInWindow.y) }
    }
    override func mouseUp(with event: NSEvent) { pressed = nil }

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .splitter }
    override func accessibilityLabel() -> String? { "Divider between Project and Outline" }
}
