import AppKit
import FlashTeXDisplayListV3

/// Where the user is about to type, told to the engine host before they do (`ATTEND`, protocol §6.10;
/// lane inf-speed, 2026-12-26). The first key at a new place of a 592-page book took over a second:
/// only its COMPILE told the host the place, and the nearest restart point was pages before it. A hand
/// takes some hundreds of milliseconds from a click to the first key; the host prepares in that time.
///
/// Sent when the caret is put at a place: on the next run-loop turn for a click, a jump, a search hit or
/// a file opened (every 50 ms of notice saves a costly first key about 300 M instructions), and once it
/// has stayed for `settle` for arrow keys, a drag, and a second move that close. Never for typing: a key's COMPILE says its own place, and the caret stays
/// `near` it (a closing bracket put in after the caret, a completion).
@MainActor
final class EngineV3Attend {
    struct Place: Equatable {
        var path: String
        var utf16: Int
    }

    /// A drag or a held arrow key moves on well within this.
    static let settle: TimeInterval = 0.03
    /// A caret this close to the place the host knows needs no other restart point.
    static let near = 80

    /// The place the host knows: the last ATTEND's, or the last typed key's.
    private(set) var known: Place?
    private var movedNs: UInt64 = 0
    private var waiting = false
    private(set) var sentCount = 0 // tests, evidence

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
        guard session.hostTakesAttend, !waiting else { return }
        waiting = true
        fire(after: Self.delay(by: event, still: still), session)
    }

    /// How long a move waits: 0 is the next run-loop turn (a jump that opens a file and then puts the
    /// caret in it is one move by then). A typed letter moves the caret before its text is seen, a held
    /// arrow key and a drag go on, and so may a move `still` seconds after the last one.
    static func delay(by event: NSEvent.EventType?, still: TimeInterval) -> TimeInterval {
        let goesOn: Set<NSEvent.EventType> = [.keyDown, .keyUp, .flagsChanged, .leftMouseDragged]
        return still <= settle || event.map(goesOn.contains) == true ? settle : 0
    }

    private func fire(after delay: TimeInterval, _ session: EngineV3Session) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self, weak session] in
            guard let self, let session else { return }
            let left = delay == 0 ? 0 : Self.settle - Double(MonotonicClock.nowNs() &- self.movedNs) / 1e9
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
