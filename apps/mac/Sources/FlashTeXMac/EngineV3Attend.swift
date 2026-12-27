import AppKit
import FlashTeXDisplayListV3

/// Where the user is about to type, told to the engine host before they do (`ATTEND`, protocol §6.10;
/// lane inf-speed, 2026-12-26). The first key at a new place of a 592-page book took over a second:
/// only its COMPILE told the host the place, and the nearest restart point was pages before it. A hand
/// takes some hundreds of milliseconds from a click to the first key; the host prepares in that time.
///
/// Sent when the caret is put at a place: on the next run-loop turn for a click, a jump, a search hit or
/// a file opened (every 50 ms of notice saves a costly first key about 300 M instructions), and once it
/// has stayed for arrow keys and a drag (`delay`). Never for typing: a key's COMPILE says its own place,
/// and the caret stays `near` it (a closing bracket put in after the caret, a completion).
@MainActor
final class EngineV3Attend {
    struct Place: Equatable {
        var path: String
        var utf16: Int
    }

    /// A second move this close to the first may have a third.
    static let settle: TimeInterval = 0.03
    /// A caret this close to the place the host knows needs no other restart point.
    static let near = 80

    /// The place the host knows: the last ATTEND's, or the last typed key's.
    private(set) var known: Place?
    private var movedNs: UInt64 = 0
    /// How long the caret must stay now (the last move that waits).
    private var stay = settle
    private var waiting = false
    private(set) var sentCount = 0 // tests, evidence
    var keyRepeat: TimeInterval? // tests: instead of this Mac's

    /// A new host knows no place.
    func reset() { known = nil }

    /// A key's COMPILE went out, with the caret here after it.
    func typed(_ place: Place) { known = place }

    /// The caret may have moved (called for every key and click too: it only notes the time).
    /// `event`: the one being handled, nil for a jump from elsewhere.
    func moved(_ session: EngineV3Session, by event: NSEvent.EventType? = NSApp?.currentEvent?.type) {
        let now = MonotonicClock.nowNs()
        let still = Double(now &- movedNs) / 1e9
        movedNs = now
        let delay = Self.delay(by: event, still: still, keyRepeat: keyRepeat ?? NSEvent.keyRepeatInterval)
        if delay > 0 { stay = still <= Self.settle ? max(stay, delay) : delay }
        guard session.hostTakesAttend, !waiting else { return }
        waiting = true
        fire(after: delay, session)
    }

    /// How long a move waits: 0 is the next run-loop turn (a jump that opens a file and then puts the
    /// caret in it is one move by then). A typed letter moves the caret before its text is seen, a held
    /// arrow key and a drag go on, and so may a move `still` seconds after the last one.
    /// A held key moves the caret once every `keyRepeat` seconds, this Mac's own setting (90 ms unless
    /// the user changed it): it waits half as long again. At most 0.5 s: the setting's slowest steps
    /// repeat every second or two, and "off" is over an hour.
    static func delay(by event: NSEvent.EventType?, still: TimeInterval, keyRepeat: TimeInterval) -> TimeInterval {
        let goesOn: Set<NSEvent.EventType> = [.keyDown, .keyUp, .flagsChanged, .leftMouseDragged]
        if event.map(goesOn.contains) == true { return min(max(keyRepeat * 1.5, settle), 0.5) }
        return still <= settle ? settle : 0
    }

    private func fire(after delay: TimeInterval, _ session: EngineV3Session) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self, weak session] in
            guard let self, let session else { return }
            let left = delay == 0 ? 0 : self.stay - Double(MonotonicClock.nowNs() &- self.movedNs) / 1e9
            if left > 0.001 { self.fire(after: left, session); return }
            if session.attendWaits { self.fire(after: Self.settle, session); return }
            self.waiting = false
            guard let place = session.attendPlace(), !self.knows(place) else { return }
            self.known = place
            self.sentCount += 1
            session.sendAttend(place)
        }
    }

    private func knows(_ place: Place) -> Bool {
        guard let known else { return false }
        return known.path == place.path && abs(known.utf16 - place.utf16) <= Self.near
    }
}
