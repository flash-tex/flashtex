import AppKit

/// Messages said to VoiceOver for things a sighted user sees change on screen
/// while the keyboard stays where it is. Nothing is built or sent while
/// VoiceOver is off.
@MainActor
enum VoiceOver {
    /// Set by tests; nil reads the system.
    static var override: Bool?
    static var isOn: Bool { override ?? NSWorkspace.shared.isVoiceOverEnabled }

    static var post: (String, NSAccessibilityPriorityLevel) -> Void = { message, priority in
        NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                             userInfo: [.announcement: message, .priority: priority.rawValue])
    }

    static func say(_ message: @autoclosure () -> String, _ priority: NSAccessibilityPriorityLevel = .medium) {
        guard isOn else { return }
        post(message(), priority)
    }
}

/// The chosen row of a list that never has the keyboard (completion, command
/// palette). Moving the choice is said at once; a choice that changed because
/// the user typed is said when the typing pauses, so letters are not talked over.
@MainActor
final class SpokenChoice {
    static let typingPause: TimeInterval = 0.4
    private var last: String?
    private var waiting: Timer?

    /// `key` names the choice: the same one again says nothing.
    func chose(_ key: String, typed: Bool, _ message: @escaping @MainActor () -> String) {
        guard VoiceOver.isOn, key != last else { return }
        waiting?.invalidate()
        waiting = nil
        last = key
        guard typed else { VoiceOver.say(message()); return }
        let timer = Timer(timeInterval: Self.typingPause, repeats: false) { _ in
            MainActor.assumeIsolated { VoiceOver.say(message()) }
        }
        waiting = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    /// The list closed.
    func reset() {
        waiting?.invalidate()
        waiting = nil
        last = nil
    }
}

/// Says what the status bar shows after a command ("No problems to copy.",
/// "Save failed: …"). Fed by the status bar's own throttled refresh
/// (`ShellModel.refreshChrome`), never by a key.
@MainActor
final class StatusSpeech {
    private var note: String?
    private var captureNote: String?

    func show(note: String?, captureNote: String?) {
        if note != self.note {
            self.note = note
            if let note { VoiceOver.say(note) }
        }
        if captureNote != self.captureNote {
            self.captureNote = captureNote
            if let captureNote { VoiceOver.say(captureNote) }
        }
    }

    /// `message` needs no saying: it was said already, or the user did not ask for it.
    func skip(note message: String?) { note = message }
    func skip(captureNote message: String?) { captureNote = message }
}
