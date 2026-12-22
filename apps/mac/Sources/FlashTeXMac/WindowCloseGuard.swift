import AppKit

/// Asks before a project window closes (#2812): ⌘W (once no tab is left to
/// close) and the close button both send `performClose:`, which asks the
/// window's delegate `windowShouldClose(_:)`. SwiftUI owns that delegate,
/// so this one stands in front of it: it answers `windowShouldClose` (the
/// question first, then SwiftUI's own answer) and hands every other
/// delegate message to SwiftUI's delegate unchanged.
final class WindowCloseGuard: NSObject, NSWindowDelegate {
    /// SwiftUI's delegate (it keeps it alive; the window holds it weakly too).
    private(set) weak var original: NSWindowDelegate?
    /// True: the window may close.
    let shouldClose: (NSWindow) -> Bool

    init(original: NSWindowDelegate?, shouldClose: @escaping (NSWindow) -> Bool) {
        self.original = original
        self.shouldClose = shouldClose
    }

    /// Puts a guard in front of `window`'s delegate (once: a guard already
    /// there is kept). The caller keeps the guard alive.
    static func install(on window: NSWindow, shouldClose: @escaping (NSWindow) -> Bool) -> WindowCloseGuard {
        if let existing = window.delegate as? WindowCloseGuard { return existing }
        let g = WindowCloseGuard(original: window.delegate, shouldClose: shouldClose)
        window.delegate = g
        return g
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard shouldClose(sender) else { return false }
        return original?.windowShouldClose?(sender) ?? true
    }

    override func responds(to aSelector: Selector!) -> Bool {
        super.responds(to: aSelector) || (original?.responds(to: aSelector) ?? false)
    }

    override func forwardingTarget(for aSelector: Selector!) -> Any? {
        if let original, original.responds(to: aSelector) { return original }
        return super.forwardingTarget(for: aSelector)
    }
}
