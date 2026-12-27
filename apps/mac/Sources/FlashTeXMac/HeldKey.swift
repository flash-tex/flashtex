import AppKit

/// The Return that opens a row moves the keyboard to the text while the key
/// is still down: held a little long, its repeats typed blank lines there.
/// They are dropped until another key goes down or the key comes up.
@MainActor
enum HeldKey {
    private static var held: UInt16?
    private static var monitor: Any?

    static func ignoreRepeats(of event: NSEvent) {
        held = event.keyCode
        if monitor == nil {
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp]) { e in MainActor.assumeIsolated { passes(e) } ? e : nil }
        }
    }

    /// False for a repeat of the held key; anything else ends the watch.
    static func passes(_ event: NSEvent) -> Bool {
        if event.type == .keyDown, event.isARepeat, event.keyCode == held { return false }
        held = nil
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        return true
    }
}
