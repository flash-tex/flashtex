import Foundation

/// The line break a document uses where new lines are inserted (#2751):
/// Return, the environment auto-close and Wrap in Environment wrote bare
/// `\n` into CRLF files, leaving them with mixed line endings on disk.
enum LineBreakStyle {
    /// The break the line holding `p` ends with; on a last line without one,
    /// the break of the line before it; `\n` when the text has none.
    static func near(_ p: Int, in text: NSString) -> String {
        let n = text.length
        var i = min(max(p, 0), n)
        while i < n, text.character(at: i) != 0x0A { i += 1 }
        if i < n { return i > 0 && text.character(at: i - 1) == 0x0D ? "\r\n" : "\n" }
        var s = min(max(p, 0), n)
        while s > 0, text.character(at: s - 1) != 0x0A { s -= 1 }
        return s >= 2 && text.character(at: s - 2) == 0x0D ? "\r\n" : "\n"
    }

    /// `s` with every bare `\n` written as `eol` (a `\r\n` already in `s`
    /// is kept as it is).
    static func adapt(_ s: String, to eol: String) -> String {
        guard eol == "\r\n", s.utf16.contains(0x0A) else { return s }
        var out = [UInt16]()
        out.reserveCapacity(s.utf16.count + 8)
        var previous: UInt16 = 0
        for u in s.utf16 {
            if u == 0x0A, previous != 0x0D { out.append(0x0D) }
            out.append(u)
            previous = u
        }
        return String(utf16CodeUnits: out, count: out.count)
    }

    /// A UTF-16 offset into `s` mapped into `adapt(s, to: eol)`.
    static func offset(_ o: Int, in s: String, eol: String) -> Int {
        guard eol == "\r\n" else { return o }
        var added = 0, previous: UInt16 = 0
        for (i, u) in s.utf16.enumerated() {
            if i >= o { break }
            if u == 0x0A, previous != 0x0D { added += 1 }
            previous = u
        }
        return o + added
    }
}
