import Foundation

// Shared by the Mac and iPad editors (FlashTeXEditorCore); platform-free.

/// `LinkedEnvironmentEditing.linkedNames` without lexing the whole buffer.
///
/// The whole-buffer answer pairs every `\begin{X}`/`\end{X}` use from offset
/// 0 with a per-name stack: 70 ms on the main thread for a 3 MB book, on the
/// first keystroke of every environment rename. Pairing is per name, so only
/// the uses of the caret's name matter, and the stack's answer for one use
/// is local: a `\begin` pairs with the first `\end` after it where the
/// same-name uses in between balance, an `\end` with the last `\begin` before
/// it where they balance (equivalent, because a stray `\end` only pops an
/// empty stack). The same-name uses are found with a literal search for
/// `{name}` and confirmed by lexing their line exactly as `LaTeXScan.uses`
/// would, from the line's start state, which the hazards before it decide
/// (`LaTeXLexHazards`). The work is proportional to the distance to the
/// partner plus the hazards before it, not to the buffer.
///
/// Anything the local reasoning does not cover answers `unsure`, and the
/// caller does the whole-buffer scan: a dirty hazard index, a name with a
/// backslash, a brace or a non-ASCII unit (Swift compares names by
/// canonical equivalence; the literal search does not), a caret line that
/// continues an argument from the line before (`\` at the end of it).
extension LinkedEnvironmentEditing {
    public enum LocalLink: Equatable {
        case linked(active: NSRange, partner: NSRange, name: String)
        /// The whole-buffer scan would answer nil.
        case unlinked
        /// Not decided here: scan the buffer.
        case unsure
    }

    /// Units the local lexer read and units the literal searches covered,
    /// in the last `localLinkedNames` call (tests: bounded work).
    nonisolated(unsafe) public private(set) static var lastLocalWork = (lexed: 0, searched: 0)

    /// `linkedNames(at:in:)`'s answer from the uses near `caret`, or `unsure`.
    public static func localLinkedNames(at caret: Int, in text: NSString, hazards: LaTeXLexHazards) -> LocalLink {
        guard hazards.dirty.isEmpty else { return .unsure }
        var lexer = LocalLexer(text: text, hazards: hazards.positions)
        defer { lastLocalWork = (lexer.lexed, lexer.searched) }
        let n = text.length
        guard caret >= 0, caret <= n else { return .unsure }
        let s = lexer.lineStart(caret)
        if s >= 2, text.character(at: s - 2) == 0x5C { return .unsure } // an argument may continue onto this line
        guard let clean = lexer.cleanStart(ofLineAt: s) else { return .unlinked } // a skipped line holds no use
        let e = lexer.lineEnd(caret)
        let line = lexer.lex(from: clean, until: e + 1)
        let onCaret = line.uses.filter { NSLocationInRange(caret, $0.arg) || caret == NSMaxRange($0.arg) }
        guard let u = onCaret.first else { return .unlinked }
        guard onCaret.count == 1, Self.isPlainName(u.name) else { return .unsure }
        let partner: NSRange?
        if u.isBegin {
            var depth = 0
            var found: NSRange?
            func visit(_ v: LocalLexer.Use) -> Bool {
                if v.isBegin { depth += 1; return false }
                if depth == 0 { found = v.arg; return true }
                depth -= 1
                return false
            }
            var done = false
            for v in line.uses where v.name == u.name && v.range.location > u.range.location {
                if visit(v) { done = true; break }
            }
            var from = max(line.end, e + 1)
            let literal = "{\(u.name)}"
            while !done, from < n {
                let r = lexer.search(literal, in: NSRange(location: from, length: n - from))
                guard r.location != NSNotFound else { break }
                let ls = lexer.lineStart(r.location), le = lexer.lineEnd(r.location)
                if let cs = lexer.cleanStart(ofLineAt: ls) {
                    for v in lexer.lex(from: max(cs, from), until: le + 1).uses where v.name == u.name {
                        if visit(v) { done = true; break }
                    }
                }
                from = le + 1
            }
            partner = found
        } else {
            var count = 0
            var found: NSRange?
            func visit(_ v: LocalLexer.Use) -> Bool {
                if !v.isBegin { count += 1; return false }
                if count == 0 { found = v.arg; return true }
                count -= 1
                return false
            }
            var done = false
            for v in line.uses.reversed() where v.name == u.name && v.range.location < u.range.location {
                if visit(v) { done = true; break }
            }
            // Whole lines before the caret's, in windows growing backwards
            // (a forward literal search is several times faster than a
            // backward one), each window's lines visited last to first.
            var hi = s
            var width = 4096
            let literal = "{\(u.name)}"
            while !done, hi > 0 {
                let lo = lexer.lineStart(max(0, hi - width))
                var lines: [Int] = []
                var from = lo
                while from < hi {
                    let r = lexer.search(literal, in: NSRange(location: from, length: hi - from))
                    guard r.location != NSNotFound else { break }
                    let ls = lexer.lineStart(r.location)
                    if lines.last != ls { lines.append(ls) }
                    from = lexer.lineEnd(r.location) + 1
                }
                for ls in lines.reversed() {
                    guard let cs = lexer.cleanStart(ofLineAt: ls) else { continue }
                    for v in lexer.lex(from: cs, until: lexer.lineEnd(ls) + 1).uses.reversed() where v.name == u.name {
                        if visit(v) { done = true; break }
                    }
                    if done { break }
                }
                hi = lo
                width *= 2
            }
            partner = found
        }
        guard let partner else { return .unlinked }
        return .linked(active: u.arg, partner: partner, name: u.name)
    }

    /// `session(for:in:continuing: nil)` from `localLinkedNames`; nil when
    /// that is unsure (scan the buffer), `.some(nil)` when nothing links.
    public static func localSession(for range: NSRange, in text: NSString, hazards: LaTeXLexHazards) -> LinkedSession?? {
        switch localLinkedNames(at: range.location, in: text, hazards: hazards) {
        case .unsure: return nil
        case .unlinked: return .some(nil)
        case let .linked(active, partner, name):
            let s = LinkedSession(active: active, partner: partner, name: name, length: text.length)
            return .some(s.covers(range) ? s : nil)
        }
    }

    /// A name the literal search finds exactly where the lexer pairs it:
    /// ASCII, without a backslash or a brace, and without the three ASCII
    /// characters another character is canonically equivalent to (`K`, the
    /// Kelvin sign; `;`, the Greek question mark; `` ` ``, varia), which a
    /// Swift `String` comparison would pair and a literal search would not.
    static func isPlainName(_ name: String) -> Bool {
        name.utf16.allSatisfy { $0 < 0x80 && $0 != 0x5C && $0 != 0x7B && $0 != 0x7D && $0 != 0x4B && $0 != 0x3B && $0 != 0x60 }
    }
}

/// `LaTeXScan.uses(in:)`'s lexer, run from a known-clean position instead of
/// from offset 0, with the verbatim skips the hazards before a line imply.
struct LocalLexer {
    struct Use {
        var isBegin: Bool
        /// `\begin{name}` / `\end{name}` span.
        var range: NSRange
        var arg: NSRange
        var name: String
    }

    let text: NSString
    let n: Int
    let hazards: [Int]
    /// Next hazard to process, and a position the lexer reaches in its
    /// clean state with every skip before it in `skips`.
    private var next = 0
    private var cursor = 0
    /// Spans the lexer skips (a verbatim body, the line after `\verb⏎`), ascending.
    private var skips: [(from: Int, to: Int)] = []
    private(set) var lexed = 0
    private(set) var searched = 0
    private static let newline = CharacterSet(charactersIn: "\n")

    init(text: NSString, hazards: [Int]) {
        self.text = text
        n = text.length
        self.hazards = hazards
    }

    func lineStart(_ p: Int) -> Int {
        guard p > 0 else { return 0 }
        let r = text.rangeOfCharacter(from: Self.newline, options: .backwards, range: NSRange(location: 0, length: min(p, n)))
        return r.location == NSNotFound ? 0 : r.location + 1
    }

    /// The `\n` ending the line holding `p` (or the text's length).
    func lineEnd(_ p: Int) -> Int {
        guard p < n else { return n }
        let r = text.rangeOfCharacter(from: Self.newline, range: NSRange(location: p, length: n - p))
        return r.location == NSNotFound ? n : r.location
    }

    mutating func search(_ literal: String, in range: NSRange) -> NSRange {
        let r = text.range(of: literal, options: .literal, range: range)
        searched += (r.location == NSNotFound ? NSMaxRange(range) : NSMaxRange(r)) - range.location
        return r
    }

    /// Where the lexer starts lexing the line that starts at `s` in its clean
    /// state: `s`, the end of a verbatim body that closes on it, or nil for
    /// a line it skips whole.
    mutating func cleanStart(ofLineAt s: Int) -> Int? {
        advance(through: s)
        var lo = 0, hi = skips.count
        while lo < hi { let m = (lo + hi) / 2; if skips[m].from <= s { lo = m + 1 } else { hi = m } }
        guard lo > 0, s < skips[lo - 1].to else { return s }
        let to = skips[lo - 1].to
        return to <= lineEnd(s) ? to : nil
    }

    /// Records every skip that starts before `p`: each hazard before `p` has
    /// its line lexed from a clean start (the lexer reaches every line
    /// start between hazards unchanged).
    private mutating func advance(through p: Int) {
        while true {
            while next < hazards.count, hazards[next] < cursor { next += 1 }
            guard next < hazards.count, hazards[next] < p else { return }
            let h = hazards[next]
            let from = max(cursor, lineStart(h))
            cursor = lex(from: from, until: lineEnd(h) + 1, recording: true).end
        }
    }

    /// `LaTeXScan.uses(in:)` from `start` (a clean position) until the first
    /// token at or after `stop` (a verbatim body is skipped whole): the
    /// `\begin`/`\end` uses with a braced argument, and where it stopped.
    @discardableResult
    mutating func lex(from start: Int, until stop: Int, recording: Bool = false) -> (uses: [LocalLexer.Use], end: Int) {
        var uses: [Use] = []
        guard start < n else { return ([], start) }
        // The units from `start` to the line end, plus slack for arguments
        // (read through the string past it).
        let bufferEnd = min(n, max(stop, start) + 256)
        let text = self.text
        var buffer = [unichar](repeating: 0, count: bufferEnd - start)
        buffer.withUnsafeMutableBufferPointer { text.getCharacters($0.baseAddress!, range: NSRange(location: start, length: bufferEnd - start)) }
        func at(_ i: Int) -> unichar { i < bufferEnd ? buffer[i - start] : text.character(at: i) }
        func isLetter(_ c: unichar) -> Bool { (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A) }
        func spells(_ word: StaticString, _ from: Int, _ to: Int) -> Bool {
            guard to - from == word.utf8CodeUnitCount else { return false }
            return word.withUTF8Buffer { w in
                for (o, b) in w.enumerated() where at(from + o) != unichar(b) { return false }
                return true
            }
        }
        var i = start
        var skipped = 0
        var verbatimUntil: String?
        while i < n, i < stop || verbatimUntil != nil {
            if let closer = verbatimUntil {
                let r = search(closer, in: NSRange(location: i, length: n - i))
                let to = r.location == NSNotFound ? n : r.location
                if recording { skips.append((i, to)) }
                skipped += to - i
                i = to
                verbatimUntil = nil
                if r.location == NSNotFound || i >= stop { break }
            }
            let c = at(i)
            if c == 0x25 { // '%'
                while i < n, at(i) != 0x0A { i += 1 }
                continue
            }
            guard c == 0x5C else { i += 1; continue } // '\'
            var j = i + 1
            while j < n, isLetter(at(j)) { j += 1 }
            if j == i + 1 { i = min(n, i + 2); continue } // control symbol
            if j < n, at(j) == 0x2A { j += 1 } // `\name*`
            if spells("verb", i + 1, j) || spells("verb*", i + 1, j), j < n {
                let d = at(j)
                var k = j + 1
                while k < n, at(k) != d, at(k) != 0x0A { k += 1 }
                let end = min(n, k + 1)
                if d == 0x0A, recording { skips.append((j + 1, end)) } // the next line is the argument
                i = end
                continue
            }
            let isBegin = spells("begin", i + 1, j)
            let isEnd = !isBegin && spells("end", i + 1, j)
            // Any other command: lexing resumes inside its argument, which is
            // where `i = j` resumes too (`{` is skipped as text).
            guard isBegin || isEnd else { i = j; continue }
            var k = j
            while k < n, at(k) == 0x20 { k += 1 }
            if k < n, at(k) == 0x7B { // '{'
                var m = k + 1
                var depth = 1
                while m < n {
                    let d = at(m)
                    if d == 0x5C { m += 2; continue }
                    if d == 0x7B { depth += 1 } else if d == 0x7D { depth -= 1; if depth == 0 { break } }
                    if d == 0x0A, depth > 0 { break } // an environment name never spans lines
                    m += 1
                }
                if m < n, at(m) == 0x7D {
                    let arg = NSRange(location: k + 1, length: m - k - 1)
                    let name = text.substring(with: arg)
                    uses.append(Use(isBegin: isBegin, range: NSRange(location: i, length: m + 1 - i), arg: arg, name: name))
                    if isBegin, SyntaxHighlighter.verbatimEnvironments.contains(name) || name == "comment" {
                        verbatimUntil = "\\end{\(name)}"
                    }
                    i = k + 1 // keep lexing inside the argument
                    continue
                }
            }
            i = j
        }
        lexed += i - start - skipped
        return (uses, i)
    }
}
