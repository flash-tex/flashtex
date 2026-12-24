#if canImport(CoreGraphics)
import CoreGraphics // CGRect's members; part of Foundation on Linux (the headless test run)
#endif
import Foundation

/// View › Present as pure logic: which slide is on, what each key does, the
/// clock, and where a page's slide and its notes are when the document puts
/// notes on a second screen. No AppKit: the Mac's windows
/// (Presentation.swift) only show this state.
public struct SlideShow: Equatable, Sendable {
    /// What the audience's screen shows instead of the slide.
    public enum Blank: Equatable, Sendable { case none, black, white }

    public enum Action: Equatable, Sendable {
        case next, previous, first, last
        /// A digit of a slide number; Return then goes there.
        case digit(Int)
        case enter
        /// Forgets typed digits; with none typed, ends the show.
        case cancel
        case black, white
        case pauseClock, resetClock
    }

    public let count: Int
    /// The slide shown (0-based).
    public private(set) var index: Int
    public private(set) var blank: Blank = .none
    /// Digits typed so far, for the presenter's display ("" when none).
    public private(set) var typed = ""
    public private(set) var ended = false
    public private(set) var clock: Clock

    public init(count: Int, startingAt index: Int = 0, now: TimeInterval) {
        self.count = max(1, count)
        self.index = min(max(0, index), max(1, count) - 1)
        clock = Clock(startedAt: now)
    }

    public var nextIndex: Int? { index + 1 < count ? index + 1 : nil }

    public mutating func perform(_ action: Action, now: TimeInterval) {
        guard !ended else { return }
        switch action {
        case .digit(let d):
            guard (0...9).contains(d), typed.count < 6, !(typed.isEmpty && d == 0) else { return }
            typed += String(d)
            return
        case .enter:
            if let n = Int(typed) { go(to: n - 1) } else { advance() }
        case .cancel:
            if typed.isEmpty { ended = true }
        case .next: advance()
        case .previous:
            // On a blank screen the first key only brings the slide back.
            if blank != .none { blank = .none } else { go(to: index - 1) }
        case .first: go(to: 0)
        case .last: go(to: count - 1)
        case .black: blank = blank == .black ? .none : .black
        case .white: blank = blank == .white ? .none : .white
        case .pauseClock: clock.togglePause(now: now)
        case .resetClock: clock = Clock(startedAt: now)
        }
        typed = ""
    }

    private mutating func advance() {
        if blank != .none { blank = .none } else { go(to: index + 1) }
    }

    /// Stays on the last (or first) slide rather than ending or wrapping.
    private mutating func go(to i: Int) {
        index = min(max(0, i), count - 1)
        blank = .none
    }

    /// The time presented so far, leaving out pauses.
    public struct Clock: Equatable, Sendable {
        private var startedAt: TimeInterval
        private var pausedAt: TimeInterval?

        public init(startedAt: TimeInterval) { self.startedAt = startedAt }

        public var isPaused: Bool { pausedAt != nil }

        public func elapsed(now: TimeInterval) -> TimeInterval { max(0, (pausedAt ?? now) - startedAt) }

        public mutating func togglePause(now: TimeInterval) {
            if let p = pausedAt { startedAt += now - p; pausedAt = nil } else { pausedAt = now }
        }

        /// "4:05", "1:02:33".
        public static func text(_ elapsed: TimeInterval) -> String {
            let s = Int(max(0, elapsed))
            func two(_ n: Int) -> String { n < 10 ? "0\(n)" : "\(n)" }
            return s >= 3600 ? "\(s / 3600):\(two(s / 60 % 60)):\(two(s % 60))" : "\(s / 60):\(two(s % 60))"
        }
    }

    // MARK: notes on a second screen

    /// Where beamer's `show notes on second screen` puts the notes: the PDF's
    /// pages are twice as wide (or high) as a slide, half slide, half notes.
    public enum NotesSide: String, Equatable, Sendable {
        case right, left, top, bottom

        /// Whether a page of `size` can be a slide and its notes side by side:
        /// a document may name the option in a file it does not use.
        public func fits(_ size: CGSize) -> Bool {
            switch self {
            case .right, .left: return size.width >= 2 * size.height
            case .top, .bottom: return size.height > size.width
            }
        }

        /// The slide's and the notes' part of a page box (PDF coordinates, y up).
        public func parts(of box: CGRect) -> (slide: CGRect, notes: CGRect) {
            let w = box.width / 2, h = box.height / 2
            let left = CGRect(x: box.minX, y: box.minY, width: w, height: box.height)
            let right = CGRect(x: box.minX + w, y: box.minY, width: w, height: box.height)
            let bottom = CGRect(x: box.minX, y: box.minY, width: box.width, height: h)
            let top = CGRect(x: box.minX, y: box.minY + h, width: box.width, height: h)
            switch self {
            case .right: return (left, right)
            case .left: return (right, left)
            case .top: return (bottom, top)
            case .bottom: return (top, bottom)
            }
        }
    }

    /// The side the document's `\setbeameroption{show notes on second screen=…}`
    /// (`right` when none is given) asks for; nil without one.
    public static func notesSide(in text: String) -> NotesSide? {
        var side: NotesSide?
        for use in LaTeXScan.uses(in: NSString(string: text)) where use.name == "setbeameroption" {
            for option in (use.arg ?? "").split(separator: ",") {
                let parts = option.split(separator: "=", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                if parts.first == "show notes on second screen" {
                    side = parts.count > 1 ? NotesSide(rawValue: parts[1]) : .right
                } else if ["hide notes", "show notes", "show only notes"].contains(parts.first ?? "") {
                    side = nil
                }
            }
        }
        return side
    }
}
