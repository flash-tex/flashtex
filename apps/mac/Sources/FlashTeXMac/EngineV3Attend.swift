import Foundation
import FlashTeXDisplayListV3

/// Where the user is, told to the engine host before they type there (`ATTEND`, protocol §6.10; lane
/// inf-speed, 2026-12-26). The first key at a new place of a 592-page book took over a second: only its
/// COMPILE told the host the place, and the nearest restart point was 15 pages before it. A hand takes
/// some hundreds of milliseconds from a click to the first key; the host prepares in that time.
///
/// Sent once the caret or the first visible page has stayed where it is for `settle`, and not when it
/// is only where the last key's COMPILE left it.
@MainActor
final class EngineV3Attend {
    struct Place: Equatable {
        var viewport: Int
        var path: String?
        var utf16 = 0
    }

    /// A drag, a scroll or a held arrow key moves on well within this.
    static let settle: TimeInterval = 0.03

    /// The place the host knows: the last ATTEND's, or the last typed key's.
    private(set) var known: Place?
    private var movedNs: UInt64 = 0
    private var waiting = false
    private(set) var sentCount = 0 // tests

    func reset() { known = nil }

    /// A key's COMPILE went out: its viewport, and the caret after it.
    func typed(_ place: Place) { known = place }

    /// The caret or the visible page moved (called for every key, click and scroll step: it only notes the time).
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
            guard let place = session.attendPlace(), place != self.known else { return }
            self.known = place
            self.sentCount += 1
            session.sendAttend(place)
        }
    }
}
