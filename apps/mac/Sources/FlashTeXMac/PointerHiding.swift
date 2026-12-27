import AppKit
import ObjectiveC

/// AppKit's text view hides the pointer at every key (until the mouse moves)
/// *before* it changes the text, and hiding it waits for the window server:
/// up to 4 ms for about a quarter of the keys typed in a long document, all
/// of it before the edit could be sent to the engine. The rest of
/// `NSTextView.keyDown` is AppKit's own and stays as it is; only that call
/// waits until the key has been handled.
@MainActor
enum PointerHiding {
    /// The key being handled hid the pointer (nil: it has not), and how many
    /// `afterKey`s are running (a key handled inside another).
    private static var asked: Bool?
    private static var depth = 0
    /// Every call that reached AppKit (tests).
    static var onHide: ((Bool) -> Void)?

    /// Runs `handle`, then hides the pointer if it asked for that.
    static func afterKey(_ handle: () -> Void) {
        _ = installed
        depth += 1
        handle()
        depth -= 1
        guard depth == 0, let hide = asked else { return }
        asked = nil
        NSCursor.setHiddenUntilMouseMoves(hide)
    }

    private static let installed: Void = {
        let selector = #selector(NSCursor.setHiddenUntilMouseMoves(_:))
        guard let method = class_getClassMethod(NSCursor.self, selector) else { return }
        typealias Hide = @convention(c) (AnyClass, Selector, Bool) -> Void
        let appKits = unsafeBitCast(method_getImplementation(method), to: Hide.self)
        let ours: @convention(block) (AnyClass, Bool) -> Void = { cursor, hide in
            let held = Thread.isMainThread && MainActor.assumeIsolated {
                if depth > 0 { asked = hide; return true }
                onHide?(hide)
                return false
            }
            if !held { appKits(cursor, selector, hide) }
        }
        method_setImplementation(method, imp_implementationWithBlock(ours))
    }()
}
