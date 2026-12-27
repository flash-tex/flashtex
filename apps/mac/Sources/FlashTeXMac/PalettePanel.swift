import AppKit
import SwiftUI

/// Shows the command palette in a floating panel over the upper part of the
/// window, as Search Everywhere and Spotlight do: the text stays readable
/// around it, and a click anywhere else closes it. (It was a sheet, which
/// dims the window and swallows such a click.)
///
/// While it is open it counts as a sheet for the commands that change the
/// text (TextCommands.swift): their menu items are grey, so none can edit
/// the text behind it.
struct CommandPalettePresenter: ViewModifier {
    @Environment(ShellModel.self) var model
    @Environment(\.openWindow) private var openWindow

    func body(content: Content) -> some View {
        content.background(PaletteAnchor(model: model, shown: model.commandPaletteShown, openWindow: openWindow))
    }
}

private struct PaletteAnchor: NSViewRepresentable {
    let model: ShellModel
    let shown: Bool
    let openWindow: OpenWindowAction

    func makeCoordinator() -> PalettePanelController { PalettePanelController(model: model) }
    func makeNSView(context: Context) -> AnchorView {
        let view = AnchorView()
        view.onWindow = { [weak controller = context.coordinator] in controller?.sync(over: $0) }
        return view
    }
    func updateNSView(_ view: AnchorView, context: Context) {
        context.coordinator.openWindow = openWindow
        context.coordinator.shown = shown
        // Not inside SwiftUI's update: a window takes the keyboard.
        DispatchQueue.main.async { [weak view, weak controller = context.coordinator] in controller?.sync(over: view?.window) }
    }
    static func dismantleNSView(_ view: AnchorView, coordinator: PalettePanelController) { coordinator.close() }

    final class AnchorView: NSView {
        var onWindow: ((NSWindow?) -> Void)?
        override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); if window != nil { onWindow?(window) } }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}

@MainActor
final class PalettePanelController: NSObject, NSWindowDelegate {
    private unowned let model: ShellModel
    var openWindow: OpenWindowAction?
    var shown = false
    private(set) var panel: NSPanel?

    init(model: ShellModel) { self.model = model }

    /// Makes the panel match `shown`.
    func sync(over window: NSWindow?) {
        if !shown { close(); return }
        guard panel == nil, let window else { return }
        guard window.attachedSheet == nil else { // it would open by itself once the sheet closed
            NSSound.beep()
            model.commandPaletteShown = false
            return
        }
        open(over: window)
    }

    private func open(over window: NSWindow) {
        let size = DS.Layout.paletteSize
        let frame = window.frame
        // Its middle a little above the window's, inside it.
        let top = frame.maxY - max(DS.Space.xxxl, (frame.height - size.height) / 3)
        let panel = Panel(contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        // After init, which moves a window onto the nearest screen.
        panel.setFrameOrigin(NSPoint(x: frame.midX - size.width / 2, y: top - size.height))
        panel.isReleasedWhenClosed = false
        panel.isRestorable = false
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.appearanceSource = window
        panel.collectionBehavior = .fullScreenAuxiliary
        panel.title = "Command Palette"
        panel.setAccessibilitySubrole(.dialog)
        panel.onCancel = { [weak self] in self?.close() }
        panel.contentView = NSHostingView(rootView: CommandPalette(close: { [weak self] in self?.close() }, windows: openWindow)
            .environment(model)
            .clipShape(RoundedRectangle(cornerRadius: DS.Radius.sheet))
            .overlay(RoundedRectangle(cornerRadius: DS.Radius.sheet).strokeBorder(Color(nsColor: DS.Palette.componentBorder), lineWidth: DS.Size.hairline)))
        panel.delegate = self
        self.panel = panel
        window.addChildWindow(panel, ordered: .above)
        panel.makeKeyAndOrderFront(nil)
        model.sheetChanged(open: true)
    }

    /// Takes the panel down at once; the window under it has the keyboard
    /// again, unless another one took it.
    func close() {
        guard let panel else { return }
        self.panel = nil
        let window = panel.parent, hadKeyboard = panel.isKeyWindow
        panel.delegate = nil
        window?.removeChildWindow(panel)
        panel.orderOut(nil)
        panel.contentView = nil
        shown = false
        if model.commandPaletteShown { model.commandPaletteShown = false }
        model.sheetChanged(open: window?.attachedSheet != nil)
        if hadKeyboard { window?.makeKey() }
    }

    func windowDidResignKey(_ notification: Notification) { close() }

    private final class Panel: NSPanel {
        var onCancel: () -> Void = {}
        override var canBecomeKey: Bool { true }
        override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect { frameRect }
        override func cancelOperation(_ sender: Any?) { onCancel() }
    }
}
