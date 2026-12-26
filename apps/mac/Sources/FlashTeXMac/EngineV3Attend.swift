import Foundation
import FlashTeXDisplayListV3

/// Where the user is about to type, told to the engine host before they do (`ATTEND`, protocol §6.10;
/// lane inf-speed, 2026-12-26). The first key at a new place of a 592-page book took over a second:
/// only its COMPILE told the host the place, and the nearest restart point was pages before it. A hand
/// takes some hundreds of milliseconds from a click to the first key; the host prepares in that time.
///
/// Sent once the caret has stayed for `settle` at a place it was put: a click, a jump, a file opened,
/// arrow keys that stop. Never for typing: a key's COMPILE says its own place, and the caret stays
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
    func moved(_ session: EngineV3Session) {
        movedNs = MonotonicClock.nowNs()
        guard session.hostTakesAttend, !waiting else { return }
        waiting = true
        fire(after: Self.settle, session)
    }

    private func fire(after delay: TimeInterval, _ session: EngineV3Session) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self, weak session] in
            guard let self, let session else { return }
            let left = Self.settle - Double(MonotonicClock.nowNs() &- self.movedNs) / 1e9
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
