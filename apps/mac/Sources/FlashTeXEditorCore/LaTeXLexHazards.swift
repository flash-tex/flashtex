import Foundation

// Shared by the Mac and iPad editors (FlashTeXEditorCore); platform-free.

/// Where `LaTeXScan`'s lexer can carry state from one line to the next.
///
/// Outside a verbatim block the lexer reaches every line start in the same
/// state: a comment, a `\verb|…|`, a control symbol and an argument all end
/// on their own line (an argument is scanned, but lexing resumes inside it).
/// Only two things skip a line start, and each leaves a literal in the text:
/// a `\begin{V}` of a verbatim-like environment (`{V}`, for `V` in
/// `SyntaxHighlighter.verbatimEnvironments` or `comment`), whose body is
/// skipped to the literal `\end{V}`, and a `\verb` whose delimiter is the
/// newline (`\verb⏎`, `\verb*⏎`), which skips the next line. This index
/// holds the start of every such literal, in or out of comments (a
/// superset: whether one is real is the lexer's call), so the lexer can
/// start at any line start whose state the hazards before it decide
/// (`LinkedEnvironmentEditing.localLinkedNames`) instead of at offset 0.
///
/// Kept in step with the text one edit at a time: `edit` (inside the
/// storage's `processEditing`; bookkeeping only) shifts the positions and
/// marks the edited neighbourhood dirty; `flush` rescans the dirty ranges.
/// All offsets are UTF-16.
public struct LaTeXLexHazards: Sendable, Equatable {
    /// The hazard literals, as UTF-16 units.
    static let literals: [[unichar]] = {
        let names = SyntaxHighlighter.verbatimEnvironments.union(["comment"]).sorted()
        return names.map { Array("{\($0)}".utf16) } + [Array("\\verb\n".utf16), Array("\\verb*\n".utf16)]
    }()
    static let maxLength = literals.map(\.count).max() ?? 1

    /// Start of every hazard literal, ascending (exact outside `dirty`).
    public private(set) var positions: [Int] = []
    /// Ranges, in current offsets, where a hazard may start that `positions`
    /// does not show yet; ascending and disjoint.
    public private(set) var dirty: [NSRange] = []

    /// Nothing known: all of a `length`-unit text is dirty.
    public init(unknownLength length: Int) {
        if length > 0 { dirty = [NSRange(location: 0, length: length)] }
    }

    /// Every hazard of `text`.
    public init(scanning text: NSString) {
        positions = Self.scan(text, starts: NSRange(location: 0, length: text.length))
    }

    /// UTF-16 units of `dirty` (what a `flush` would read).
    public var dirtyLength: Int { dirty.reduce(0) { $0 + $1.length } }

    /// Hazards starting in `starts` (reading up to `maxLength - 1` units past it).
    static func scan(_ text: NSString, starts: NSRange) -> [Int] {
        let n = text.length
        let a = max(0, starts.location), b = min(n, NSMaxRange(starts))
        guard a < b else { return [] }
        let readEnd = min(n, b + maxLength - 1)
        var buffer = [unichar](repeating: 0, count: readEnd - a)
        buffer.withUnsafeMutableBufferPointer { text.getCharacters($0.baseAddress!, range: NSRange(location: a, length: readEnd - a)) }
        var out: [Int] = []
        for p in a ..< b {
            let c = buffer[p - a]
            guard c == 0x7B || c == 0x5C else { continue } // `{` or `\`
            for lit in literals where lit[0] == c && p + lit.count <= readEnd {
                var q = 1
                while q < lit.count, buffer[p - a + q] == lit[q] { q += 1 }
                if q == lit.count { out.append(p); break }
            }
        }
        return out
    }

    /// One character edit: `range` (pre-edit offsets) became
    /// `replacementLength` units. No text is read.
    public mutating func edit(_ range: NSRange, replacementLength: Int) {
        let delta = replacementLength - range.length
        let end = NSMaxRange(range)
        // A hazard that overlapped the replaced range (it starts less than
        // `maxLength` units before it) is gone; those after it move.
        let lo = range.location - (Self.maxLength - 1)
        var kept: [Int] = []
        kept.reserveCapacity(positions.count)
        for p in positions {
            if p < lo { kept.append(p) } else if p >= end { kept.append(p + delta) }
        }
        positions = kept
        // New hazards overlap the inserted text or the junction.
        var windows: [NSRange] = []
        for w in dirty {
            if NSMaxRange(w) <= range.location {
                windows.append(w)
            } else if w.location >= end {
                windows.append(NSRange(location: w.location + delta, length: w.length))
            } else {
                let a = min(w.location, range.location)
                let b = NSMaxRange(w) >= end ? NSMaxRange(w) + delta : range.location + replacementLength
                windows.append(NSRange(location: a, length: max(0, b - a)))
            }
        }
        let a = max(0, lo), b = range.location + replacementLength
        if b > a { windows.append(NSRange(location: a, length: b - a)) }
        dirty = Self.merged(windows)
        // Scattered edits (a replace-all): one bounding window instead.
        if dirty.count > 64, let first = dirty.first, let last = dirty.last {
            dirty = [NSRange(location: first.location, length: NSMaxRange(last) - first.location)]
        }
    }

    /// Rescans the dirty ranges of `text` (the current text).
    public mutating func flush(_ text: NSString) {
        guard !dirty.isEmpty else { return }
        let n = text.length
        var found: [Int] = []
        for w in dirty {
            let r = NSRange(location: min(w.location, n), length: max(0, min(NSMaxRange(w), n) - min(w.location, n)))
            found += Self.scan(text, starts: r)
        }
        let windows = dirty
        positions = positions.filter { p in p < n && !windows.contains { NSLocationInRange(p, $0) } }
        positions = (positions + found).sorted()
        dirty = []
    }

    private static func merged(_ ranges: [NSRange]) -> [NSRange] {
        var out: [NSRange] = []
        for r in ranges.sorted(by: { $0.location < $1.location }) where r.length > 0 {
            if let last = out.last, r.location <= NSMaxRange(last) {
                out[out.count - 1].length = max(NSMaxRange(last), NSMaxRange(r)) - last.location
            } else {
                out.append(r)
            }
        }
        return out
    }
}
