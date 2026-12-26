import CoreGraphics
import Foundation
import FlashTeXPreviewV3

/// Where a click on the page puts the caret in the source: beside the
/// clicked letter, on its nearer side, never inside a command.
///
/// A glyph's column is where TeX was reading when it made the glyph
/// (`dl_here` in the engine), which is the letter itself only for plain
/// text: a ligature is made at the character after it, the letters of a
/// hyphenated word at the space before the word, a macro argument at its
/// `}`, a formula at its closing `$`, a macro's own text at the macro's
/// name. So the clicked word is looked for around the column, and only when
/// it is not there does the caret go beside what is at the column.
enum EngineV3ClickCaret {
    /// Glyphs side by side on the page, as text.
    struct Run: Equatable {
        var text: String
        /// The clicked glyph's characters in `text`.
        var glyph: Range<Int>
        /// How many runs with the same text the same column has before it.
        var ordinal = 0
    }

    struct Click: Equatable {
        /// The word the glyph is in, then the glyph alone (for a hyphen, then the end of the word before it).
        var runs: [Run]
        /// How far across the glyph the click was, 0…1.
        var across: Double
    }

    /// UTF-16 offsets in the text.
    struct Place: Equatable {
        var caret: Int
        /// What was clicked, to highlight.
        var mark: NSRange
    }

    /// What TeX's own spellings print as, where the page's character is not the source's.
    static let spelled: [String: String] = ["\u{201C}": "``", "\u{201D}": "''", "\u{2018}": "`", "\u{2019}": "'",
                                            "\u{2013}": "--", "\u{2014}": "---", "\u{2212}": "-", "\u{2217}": "*"]
    /// Lines before the glyph's own that a formula or an argument may have begun on.
    static let linesBefore = 40

    /// The caret for `click` on a glyph recorded at byte `col` of the line
    /// that starts at byte `lineStart` of `text`.
    static func place(_ click: Click, lineStart: Int, col: Int, in text: String) -> Place? {
        let utf8 = text.utf8
        guard lineStart >= 0, let start = utf8.index(utf8.startIndex, offsetBy: lineStart, limitedBy: utf8.endIndex) else { return nil }
        // The lines before, the glyph's, and the next (a word hyphenated at a line's start is recorded at the end of the line before).
        var from = start, lines = 0
        while from > utf8.startIndex {
            let before = utf8.index(before: from)
            if utf8[before] == 0x0A { lines += 1; if lines > linesBefore { break } }
            from = before
        }
        var to = start
        for _ in 0 ..< 2 {
            to = utf8[to...].firstIndex(of: 0x0A).map { utf8.index(after: $0) } ?? utf8.endIndex
            if to == utf8.endIndex { break }
        }
        guard let lo = from.samePosition(in: text), let hi = to.samePosition(in: text) else { return nil }
        let source = Source(Array(text[lo ..< hi]))
        // The character that holds the column's byte.
        var c = 0, bytes = utf8.distance(from: from, to: start) + col
        while c < source.chars.count, bytes >= source.chars[c].utf8.count { bytes -= source.chars[c].utf8.count; c += 1 }

        let right = click.across >= 0.5
        var caret: Int, mark: Range<Int>
        if let (run, at) = find(click.runs, near: c, in: source) {
            let g = run.glyph
            caret = at + g.lowerBound + min(g.count, max(0, Int((click.across * Double(g.count)).rounded())))
            mark = at + g.lowerBound ..< at + g.upperBound
        } else {
            mark = source.unit(at: c)
            caret = right ? mark.upperBound : mark.lowerBound
        }
        caret = source.outside(caret, right: right)
        let base = text.utf16.distance(from: text.startIndex, to: lo)
        func utf16(_ i: Int) -> Int { source.chars[..<i].reduce(0) { $0 + $1.utf16.count } }
        let m = utf16(mark.lowerBound)
        return Place(caret: base + utf16(caret), mark: NSRange(location: base + m, length: utf16(mark.upperBound) - m))
    }

    /// The run and where it is in the source.
    private static func find(_ runs: [Run], near c: Int, in s: Source) -> (Run, Int)? {
        let runs = runs.flatMap { r in
            spelled[r.text].map { [r, Run(text: $0, glyph: 0 ..< $0.count, ordinal: r.ordinal)] } ?? [r]
        }
        // At its own column, or (a ligature) just before it.
        for r in runs {
            for at in [c - r.glyph.lowerBound, r.glyph.count > 1 ? c - r.glyph.upperBound : -1] where s.holds(r.text, at: at) { return (r, at) }
        }
        // In the argument or the formula that ends at the column.
        if let body = s.body(endingAt: c) {
            for (i, r) in runs.enumerated() {
                let found = s.places(of: r.text, in: body, whole: i == 0)
                if r.ordinal < found.count { return (r, found[r.ordinal]) }
            }
            return nil
        }
        // In the word at the column, or after it (a hyphenated word).
        for r in runs where r.text.count > 1 || r == runs.first {
            if let at = s.places(of: r.text, in: s.word(at: c), whole: false).min(by: { abs($0 - c) < abs($1 - c) }) { return (r, at) }
        }
        return nil
    }
}

/// The source around a click, by characters.
private struct Source {
    let chars: [Character]
    /// `\name` and `\x`, each whole.
    let commands: [Range<Int>]
    /// Accent commands with their letter: `\'e`, `\"{\i}`, `\c{c}`, `\v s`.
    let accents: [Range<Int>]

    init(_ chars: [Character]) {
        self.chars = chars
        var commands: [Range<Int>] = [], accents: [Range<Int>] = []
        func letter(_ i: Int) -> Bool { i < chars.count && (chars[i].isASCII && chars[i].isLetter || chars[i] == "@") }
        func name(_ i: Int) -> Int {
            var e = i + 1
            if letter(e) { while letter(e) { e += 1 } } else if e < chars.count { e += 1 }
            return e
        }
        var i = 0
        while i < chars.count {
            guard chars[i] == "\\" else { i += 1; continue }
            let e = name(i)
            commands.append(i ..< e)
            if e == i + 2, "'`^\"~=.uvHcdbkrt".contains(chars[i + 1]) {
                var j = e
                while j < chars.count, chars[j] == " " { j += 1 }
                let braced = j < chars.count && chars[j] == "{"
                if braced { j += 1 }
                if j < chars.count, chars[j] == "\\" { let k = name(j); commands.append(j ..< k); j = k } else if j < chars.count, chars[j].isLetter { j += 1 } else { i = e; continue }
                if braced {
                    guard j < chars.count, chars[j] == "}" else { i = e; continue }
                    j += 1
                }
                accents.append(i ..< j)
                i = j
                continue
            }
            i = e
        }
        self.commands = commands
        self.accents = accents
    }

    func holds(_ word: String, at i: Int) -> Bool {
        let w = Array(word)
        guard !w.isEmpty, i >= 0, i + w.count <= chars.count, chars[i ..< i + w.count].elementsEqual(w) else { return false }
        return !commands.contains { $0.overlaps(i ..< i + w.count) }
    }

    func places(of word: String, in r: Range<Int>, whole: Bool) -> [Int] {
        func inWord(_ i: Int) -> Bool { r.contains(i) && (chars[i].isLetter || chars[i].isNumber) }
        let n = word.count, whole = whole && word.allSatisfy { $0.isLetter || $0.isNumber }
        return r.filter { i in
            i + n <= r.upperBound && holds(word, at: i) && !(whole && (inWord(i - 1) || inWord(i + n)))
        }
    }

    /// The characters without a space at `c`, and the word after them.
    func word(at c: Int) -> Range<Int> {
        var lo = min(c, chars.count), hi = lo
        while lo > 0, !chars[lo - 1].isWhitespace { lo -= 1 }
        while hi < chars.count, !chars[hi].isWhitespace { hi += 1 }
        while hi < chars.count, chars[hi].isWhitespace { hi += 1 }
        while hi < chars.count, !chars[hi].isWhitespace { hi += 1 }
        return lo ..< hi
    }

    private func escaped(_ i: Int) -> Bool { commands.contains { $0.count == 2 && $0.lowerBound == i - 1 } }

    private func open(of close: Int) -> Int? {
        var depth = 0, i = close
        while i >= 0 {
            if !escaped(i) {
                if chars[i] == "}" { depth += 1 } else if chars[i] == "{" { depth -= 1; if depth == 0 { return i } }
            }
            i -= 1
        }
        return nil
    }

    private func last(_ word: String, before i: Int) -> Int? {
        let w = Array(word)
        return stride(from: i - w.count, through: 0, by: -1).first { chars[$0 ..< $0 + w.count].elementsEqual(w) }
    }

    /// The inside of the formula, environment or `{…}` whose end is at `c`.
    func body(endingAt c: Int) -> Range<Int>? {
        guard c < chars.count else { return nil }
        if chars[c] == "$", !escaped(c) {
            var end = c
            while end > 0, chars[end - 1] == "$", !escaped(end - 1) { end -= 1 }
            guard let start = (0 ..< end).last(where: { chars[$0] == "$" && !escaped($0) }) else { return nil }
            return start + 1 ..< end
        }
        if let k = commands.first(where: { $0.contains(c) }), k.count == 2, let open = ["]": "\\[", ")": "\\("][chars[k.lowerBound + 1]] {
            return last(open, before: k.lowerBound).map { $0 + 2 ..< k.lowerBound }
        }
        guard chars[c] == "}", !escaped(c), let o = open(of: c) else { return nil }
        if o >= 4, String(chars[o - 4 ..< o]) == "\\end" {
            let begin = "\\begin" + String(chars[o ... c])
            return last(begin, before: o - 4).map { $0 + begin.count ..< o - 4 }
        }
        return o + 1 ..< c
    }

    /// What is at `c` when the clicked text is not in the source: a
    /// formula's end, a command with its arguments, or the character.
    func unit(at c: Int) -> Range<Int> {
        guard c < chars.count else { return chars.count ..< chars.count }
        if let a = accents.first(where: { $0.contains(c) }) { return a }
        if let b = body(endingAt: c) {
            guard chars[c] == "}", chars[b.upperBound] == "}" else { return b.upperBound ..< b.upperBound }
            var i = b.lowerBound - 1 // the `{`: back over the arguments before it, to the command
            while i > 0, chars[i - 1] == "}", let o = open(of: i - 1) { i = o }
            if i > 0, chars[i - 1] == "]", let o = (0 ..< i).last(where: { chars[$0] == "[" }) { i = o }
            return (commands.first { $0.upperBound == i }?.lowerBound ?? c) ..< c + 1
        }
        if let k = commands.first(where: { $0.contains(c) }) { return k }
        return c ..< (chars[c].isNewline ? c : c + 1)
    }

    /// `caret`, moved off a place where a typed letter would change a
    /// command: inside one or an accent, or right after a `\name` (past its
    /// `{}` or the space it takes, else before it).
    func outside(_ caret: Int, right: Bool) -> Int {
        if let a = accents.first(where: { $0.lowerBound < caret && caret < $0.upperBound }) { return right ? a.upperBound : a.lowerBound }
        guard let k = commands.first(where: { k in
            k.lowerBound < caret && (caret < k.upperBound || caret == k.upperBound && chars[k.upperBound - 1].isLetter)
        }) else { return caret }
        let e = k.upperBound
        guard right || caret == e else { return k.lowerBound }
        if !chars[e - 1].isLetter { return e }
        if e + 1 < chars.count, chars[e] == "{", chars[e + 1] == "}" { return e + 2 }
        if e < chars.count, chars[e] == " " { return e + 1 }
        return k.lowerBound
    }
}

extension EngineV3Session {
    /// The clicked glyph of page `i` as text, with the word it is in.
    func clickedText(page i: Int, at point: CGPoint) -> EngineV3ClickCaret.Click? {
        guard let page = pages[i], let index = sourceIndex(page: i), let k = index.hitIndex(point) else { return nil }
        let glyphs = index.glyphs, g = glyphs[k]
        func text(_ g: DL3GlyphRef) -> String {
            page.fonts[g.font].flatMap { EngineV3GlyphText.text(font: $0, code: g.code) }?.precomposedStringWithCompatibilityMapping ?? ""
        }
        func inWord(_ t: String) -> Bool { !t.isEmpty && t.allSatisfy { $0.isLetter || $0.isNumber } }
        /// Whether glyph `b` stands right after `a` in one word.
        func joined(_ a: Int, _ b: Int) -> Bool {
            let p = glyphs[a], q = glyphs[b], em = max(p.cell.height, 0.1), gap = q.cell.minX - p.cell.maxX
            return p.span == q.span && abs(p.origin.y - q.origin.y) < 0.05 * em && gap > -0.5 * em && gap < 0.15 * em
                && inWord(text(p)) && inWord(text(q))
        }
        func word(_ k: Int) -> Range<Int> {
            var lo = k, hi = k + 1
            while lo > 0, joined(lo - 1, lo) { lo -= 1 }
            while hi < glyphs.count, joined(hi - 1, hi) { hi += 1 }
            return lo ..< hi
        }
        let own = text(g), w = word(k)
        let letters = glyphs[w].map(text).joined(), before = glyphs[w.lowerBound ..< k].map(text).joined().count
        // The words and glyphs before it that the engine recorded at the same place.
        var sameWord = 0, sameGlyph = 0, j = 0
        while j < k {
            guard glyphs[j].span == g.span, glyphs[j].col == g.col else { j += 1; continue }
            if j < w.lowerBound {
                let r = word(j)
                if glyphs[r].map(text).joined() == letters { sameWord += 1 }
                for m in r where text(glyphs[m]) == own { sameGlyph += 1 }
                j = max(r.upperBound, j + 1)
            } else {
                if text(glyphs[j]) == own { sameGlyph += 1 }
                j += 1
            }
        }
        var runs: [EngineV3ClickCaret.Run] = []
        if w.count > 1 { runs.append(.init(text: letters, glyph: before ..< before + own.count, ordinal: sameWord)) }
        if !own.isEmpty { runs.append(.init(text: own, glyph: 0 ..< own.count, ordinal: sameGlyph)) }
        // A hyphen TeX put in at the end of a line is in no source: the word before it ends there.
        if own == "-", k > 0, glyphs[k - 1].span == g.span, inWord(text(glyphs[k - 1])) {
            let t = glyphs[word(k - 1)].map(text).joined()
            runs.append(.init(text: t, glyph: t.count ..< t.count))
        }
        return .init(runs: runs, across: g.cell.width > 0 ? min(1, max(0, (point.x - g.cell.minX) / g.cell.width)) : 0)
    }
}
