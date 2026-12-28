import Foundation

/// Whether the engine host has every change of the editor's text but the one
/// at hand, which the fast path (`EngineV3Session.storageEdited`) needs: it
/// works out the bytes an edit deleted from the lengths of the two texts, so
/// a change the host never got would be deleted at the caret instead, and
/// the lengths checked afterwards would agree.
struct EngineV3HostStep: Equatable {
    /// The editor shows a change that was neither sent nor given to the
    /// model, or the model has a text the editor does not show yet.
    private(set) var behind = false
    /// The model has a text no compile has taken yet (one is held back).
    private(set) var owed = false
    /// Text half typed with an input method, which the host is not sent. The
    /// commit replaces it whole, and only an edit that does makes up for it.
    private(set) var composed: NSRange?

    /// An edit of the editor's text that was not sent: `r` is its range now,
    /// `delta` the change in length. `whole`: all of the text was replaced
    /// (a tab switch, a reload): it is the model's text now.
    mutating func missed(_ r: NSRange, delta: Int, marked: Bool, whole: Bool) {
        if marked {
            guard let c = composed else { composed = r; return }
            if r.location >= c.location, NSMaxRange(r) - delta <= NSMaxRange(c) { composed?.length += delta } else { behind = true }
        } else if whole {
            behind = false
            composed = nil
        } else {
            behind = true
        }
    }

    /// The model takes a new text, from the editor or from outside it.
    mutating func modelChanged(outside: Bool) {
        owed = true
        if outside { behind = true }
    }

    /// A compile takes the model's texts. `shown`: the editor's is one of them.
    mutating func sent(shown: Bool) {
        owed = false
        if shown { self = .init() }
    }

    /// Whether an edit may go out by itself.
    func allows(_ r: NSRange, delta: Int) -> Bool {
        guard !behind, !owed else { return false }
        guard let c = composed else { return true }
        return r.location == c.location && r.length - delta >= c.length
    }

    /// Whether the text the host has holds, at byte `prefix`, the `units`
    /// UTF-16 units the edit replaced in `delete` bytes. `held`: that text;
    /// nil when it is not at hand (keys sent since it was recorded).
    func agrees(held: String?, prefix: Int, units: Int, delete: Int) -> Bool {
        guard units > 0, composed == nil, var held else { return true }
        return held.withUTF8 { EditorTextShadow.utf8Length(of: units, from: prefix, in: $0) } == delete
    }
}
