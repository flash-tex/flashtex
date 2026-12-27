import AppKit
import QuartzCore
import FlashTeXPreviewV3
import FlashTeXEditorCore

/// The caret on the page in the engine-v3 preview (DESIGN §10 app parity,
/// gap C12): the v2 pane's "you are here", always shown (unless Settings
/// turns it off), not only as the flash of an explicit forward search. A faint band over each row of the
/// caret's source line, the caret's glyph tinted, and a caret bar at the
/// caret's column (before the glyph that starts there, else after the last
/// glyph before it), in page points. Pure apart from the source index.
///
/// Kept out of SwiftUI: the caret moves on every keystroke, so the model
/// tells the pages view directly (`EngineV3Session.scheduleCaretMark`, once
/// per run-loop turn) instead of the pane reading the caret in its body
/// (which re-evaluated the pages' SwiftUI view per keystroke, P5-KEYSTROKE-MAIN).
struct EngineV3CaretMark: Equatable {
    /// Settings ▸ Typing ▸ "Highlight the caret's line in the preview"
    /// (`EditorPreferences.highlightCaretInPreview`, default on), apart from
    /// "Preview follows the caret" (scrolling). Off: no mark, and the
    /// reader thread installs every page itself.
    @MainActor static var enabled: Bool { enabledOverride ?? EditorPreferences.shared.highlightCaretInPreview }
    /// Test seam, like `CaretFollow.enabledOverride`.
    nonisolated(unsafe) static var enabledOverride: Bool?
    /// Posted when the preference changes (the panes mark again).
    static let preferenceChanged = Notification.Name("FlashTeX.caretHighlightPreferenceChanged")

    var page: Int
    /// The caret bar's x and its row (nil when the engine knew no column).
    var bar: CGRect?
    var glyph: CGRect?
    /// One rect per row of the caret's line on that page.
    var band: [CGRect]

    /// Rows of `glyphs`: grouped by baseline (within half a point), each the union of its cells.
    static func rows(_ glyphs: [DL3GlyphRef]) -> [CGRect] {
        var rows: [(y: CGFloat, rect: CGRect)] = []
        for g in glyphs {
            if let i = rows.firstIndex(where: { abs($0.y - g.origin.y) <= 0.5 }) { rows[i].rect = rows[i].rect.union(g.cell) } else { rows.append((g.origin.y, g.cell)) }
        }
        return rows.sorted { $0.y < $1.y }.map(\.rect)
    }

    /// The mark from a page's glyphs of the caret's line and the caret's
    /// column, nil when the line has no glyph there.
    static func make(page: Int, line glyphs: [DL3GlyphRef], index: DL3SourceIndex, spans: Set<UInt32>, col: Int) -> EngineV3CaretMark? {
        guard !glyphs.isEmpty else { return nil }
        var mark = EngineV3CaretMark(page: page, bar: nil, glyph: nil, band: rows(glyphs))
        if let g = index.glyphs(of: spans, col: col).first, g.col != 0xFFFF {
            let x = Int(g.col) >= col ? g.cell.minX : g.cell.maxX
            mark.bar = CGRect(x: x, y: g.cell.minY, width: 0, height: g.cell.height)
            mark.glyph = g.cell
        }
        return mark
    }
}

/// Where the caret is in the text the pages were made from. The source
/// map's lines and byte columns are the compiled text's, and typing goes on
/// while the next compile runs, so the caret in the editor's text is moved
/// into the compiled one first: unchanged before the first difference,
/// shifted after the last, and inside the changed part held to it (typing
/// at the caret marks the place the typing began until the compile lands).
/// UTF-16 throughout, as the editor's text is stored: nothing is transcoded
/// per keystroke; the two texts are compared 2,048 units at a time with
/// `memcmp`, and the compiled text's line table is built once per compile.
enum EngineV3CaretPlace {
    static let chunk = 2048

    /// UTF-16 units equal at the start of both texts.
    static func commonPrefix(_ a: NSString, _ b: NSString) -> Int {
        if a === b { return min(a.length, b.length) }
        return commonPrefix(a, from: 0, b, from: 0, limit: min(a.length, b.length))
    }

    /// UTF-16 units equal from `ia` in `a` and `ib` in `b`, at most `limit`.
    static func commonPrefix(_ a: NSString, from ia: Int, _ b: NSString, from ib: Int, limit: Int) -> Int {
        guard limit > 0 else { return 0 }
        let buf = UnsafeMutablePointer<unichar>.allocate(capacity: 2 * chunk)
        defer { buf.deallocate() }
        let x = buf, y = buf + chunk
        var i = 0
        while i < limit {
            let n = min(chunk, limit - i)
            a.getCharacters(x, range: NSRange(location: ia + i, length: n))
            b.getCharacters(y, range: NSRange(location: ib + i, length: n))
            if memcmp(x, y, n * 2) != 0 {
                var k = 0
                while x[k] == y[k] { k += 1 }
                return i + k
            }
            i += n
        }
        return limit
    }

    /// UTF-16 units equal at the end of both texts, not reaching into the
    /// first `skip` units of either (the common prefix).
    static func commonSuffix(_ a: NSString, _ b: NSString, skip: Int) -> Int {
        let limit = min(a.length, b.length) - skip
        guard limit > 0 else { return 0 }
        if a === b { return limit }
        return commonSuffix(a, end: a.length, b, end: b.length, limit: limit)
    }

    /// UTF-16 units equal before `ea` in `a` and `eb` in `b`, at most `limit`.
    static func commonSuffix(_ a: NSString, end ea: Int, _ b: NSString, end eb: Int, limit: Int) -> Int {
        guard limit > 0 else { return 0 }
        let buf = UnsafeMutablePointer<unichar>.allocate(capacity: 2 * chunk)
        defer { buf.deallocate() }
        let x = buf, y = buf + chunk
        var n = 0
        while n < limit {
            let m = min(chunk, limit - n)
            a.getCharacters(x, range: NSRange(location: ea - n - m, length: m))
            b.getCharacters(y, range: NSRange(location: eb - n - m, length: m))
            if memcmp(x, y, m * 2) != 0 {
                var k = 0
                while x[m - 1 - k] == y[m - 1 - k] { k += 1 }
                return n + k
            }
            n += m
        }
        return limit
    }

    /// The caret at UTF-16 `caret` of `current`, moved into `compiled`.
    static func map(caret: Int, current: NSString, compiled: NSString) -> Int {
        let caret = min(max(0, caret), current.length)
        let p = commonPrefix(current, compiled)
        if caret <= p { return caret }
        let s = commonSuffix(current, compiled, skip: p)
        let currentEnd = current.length - s, compiledEnd = compiled.length - s
        if caret >= currentEnd { return caret - currentEnd + compiledEnd }
        return min(caret, compiledEnd)
    }

    /// Where the editor's text differs from a compiled text, kept from the
    /// editor's edits as they happen (`NSTextStorage` notifications), so a
    /// caret is moved into the compiled text without comparing the texts.
    /// A compile's window starts empty when it is sent (the editor's text is
    /// what it reads then) and grows with every edit after: one region,
    /// `[start, endCurrent)` of the editor's text for `[start, endCompiled)`
    /// of the compiled one; before it the texts are the same, after it the
    /// same shifted. UTF-16 offsets, as the editor's.
    struct Window: Equatable {
        var path: String
        var empty = true
        var start = 0, endCurrent = 0, endCompiled = 0
        /// The editor text's length after the last edit (checked against the
        /// editor before the window is trusted: a missed edit falls back to
        /// comparing the texts).
        var currentLength = 0
        /// An edit came in for another document.
        var invalid = false

        init(path: String) { self.path = path }

        /// The editor replaced `newRange.length - delta` units at
        /// `newRange.location` with `newRange.length` units; its text is now
        /// `length` units long.
        mutating func edit(newRange r: NSRange, delta: Int, length: Int) {
            let a = r.location, b = r.location + r.length - delta
            if empty {
                (start, endCurrent, endCompiled, empty) = (a, r.location + r.length, b, false)
            } else {
                // The region in the old text's terms grows to cover the edit;
                // the compiled end follows where the old text matched it.
                let end = max(endCurrent, b)
                if end > endCurrent { endCompiled += end - endCurrent }
                start = min(start, a)
                endCurrent = end + delta
            }
            currentLength = length
        }

        /// The region narrowed to where the texts really differ: the storage's
        /// `editedRange` can be wider than the characters changed (it covers
        /// attribute fixes too), so the edits give a region that may be too
        /// wide, never too narrow. Compares only inside the region: the cost
        /// follows the edits since the compile, not the document.
        mutating func narrow(current: NSString, compiled: NSString) {
            guard !empty, endCurrent <= current.length, endCompiled <= compiled.length else { return }
            let lc = endCurrent - start, lp = endCompiled - start
            let p = EngineV3CaretPlace.commonPrefix(current, from: start, compiled, from: start, limit: min(lc, lp))
            let s = EngineV3CaretPlace.commonSuffix(current, end: endCurrent, compiled, end: endCompiled, limit: min(lc, lp) - p)
            start += p; endCurrent -= s; endCompiled -= s
            if start == endCurrent, start == endCompiled { empty = true; start = 0; endCurrent = 0; endCompiled = 0 }
        }

        /// The editor's length this window expects, given the compiled text's.
        func expectedLength(compiled: Int) -> Int { empty ? compiled : currentLength }

        /// The caret at `c` of the editor's text, in the compiled text: the
        /// same before the region, shifted after it, and inside it held to
        /// the compiled part (typing marks the place the typing began).
        func map(_ c: Int) -> Int {
            if empty || c <= start { return c }
            if c >= endCurrent { return c - endCurrent + endCompiled }
            return min(c, endCompiled)
        }
    }

    /// UTF-16 units `place` and `place(_:in:window:lines:)` read (tests:
    /// a caret mark costs nothing that grows with the caret's offset).
    nonisolated(unsafe) static var unitsRead = 0

    /// The 1-based line and the byte column of UTF-16 offset `u` of `t`, by
    /// a scan up to `u` (as `LineTable.place`, without a table). The
    /// fallback when the editor's line index or the edit window is not
    /// usable: `place(_:in:window:lines:)` is used otherwise.
    static func place(_ u: Int, in t: NSString) -> (line: Int, col: Int) {
        var u = min(max(0, u), t.length)
        if u > 0, u < t.length, UTF16.isTrailSurrogate(t.character(at: u)) { u -= 1 }
        unitsRead += u
        var line = 1, start = 0
        let buf = UnsafeMutablePointer<unichar>.allocate(capacity: chunk)
        defer { buf.deallocate() }
        var i = 0
        while i < u {
            let n = min(chunk, u - i)
            t.getCharacters(buf, range: NSRange(location: i, length: n))
            for k in 0..<n where buf[k] == 0x0A { line += 1; start = i + k + 1 }
            i += n
        }
        let col = u > start ? t.substring(with: NSRange(location: start, length: u - start)).utf8.count : 0
        return (line, col)
    }

    /// The editor's line index of its current text (the syntax model's,
    /// kept per edit): `line(u)` is the 0-based line of UTF-16 offset `u`
    /// (the `\n`s before it), `start(i)` where line `i` starts.
    struct EditorLines {
        let line: (Int) -> Int
        let start: (Int) -> Int
    }

    /// `place(u, in: compiled)` from the editor's line index of its current
    /// text and `window`, the edits between the two (narrowed, valid for
    /// the editor's text now): before the window the texts are the same;
    /// inside it the compiled part is read; after it the lines are the
    /// editor's, shifted by the window's. Reads the window's compiled part
    /// and the caret's line up to the caret, nothing that grows with `u`.
    static func place(_ u: Int, in t: NSString, window w: Window, lines: EditorLines) -> (line: Int, col: Int) {
        var u = min(max(0, u), t.length)
        if u > 0, u < t.length, UTF16.isTrailSurrogate(t.character(at: u)) { u -= 1 }
        let line: Int, start: Int
        if w.empty || u <= w.start {
            line = lines.line(u)
            start = lines.start(line)
        } else {
            let before = lines.line(w.start) // the same lines in both texts
            // The window's compiled part up to the caret: its `\n`s and the last one.
            let end = min(u, w.endCompiled)
            var newlines = 0, last = -1
            if end > w.start {
                let n = end - w.start
                let buf = UnsafeMutablePointer<unichar>.allocate(capacity: n)
                defer { buf.deallocate() }
                t.getCharacters(buf, range: NSRange(location: w.start, length: n))
                for k in 0..<n where buf[k] == 0x0A { newlines += 1; last = w.start + k }
                unitsRead += n
            }
            let inside = last >= 0 ? last + 1 : lines.start(before)
            if u <= w.endCompiled {
                (line, start) = (before + newlines, inside)
            } else {
                // After the window: the editor's lines, at the shifted offset.
                let c = u - w.endCompiled + w.endCurrent
                let lc = lines.line(c), le = lines.line(w.endCurrent)
                line = before + newlines + (lc - le)
                start = lc > le ? lines.start(lc) - w.endCurrent + w.endCompiled : inside
            }
        }
        unitsRead += u - start
        let col = u > start ? t.substring(with: NSRange(location: start, length: u - start)).utf8.count : 0
        return (line + 1, col)
    }

    /// The line starts of a text (UTF-16 offsets; a line ends at `\n`, as
    /// TeX's line numbers count them).
    struct LineTable: Equatable {
        let starts: [Int]

        init(_ t: NSString) {
            var starts = [0]
            let buf = UnsafeMutablePointer<unichar>.allocate(capacity: EngineV3CaretPlace.chunk)
            defer { buf.deallocate() }
            var i = 0
            while i < t.length {
                let n = min(EngineV3CaretPlace.chunk, t.length - i)
                t.getCharacters(buf, range: NSRange(location: i, length: n))
                for k in 0..<n where buf[k] == 0x0A { starts.append(i + k + 1) }
                i += n
            }
            self.starts = starts
        }

        /// The 1-based line and the byte column (UTF-8, from the line's
        /// start) of UTF-16 offset `u` of `t` (inside a surrogate pair: its start).
        func place(_ u: Int, in t: NSString) -> (line: Int, col: Int) {
            var u = min(max(0, u), t.length)
            if u > 0, u < t.length, UTF16.isTrailSurrogate(t.character(at: u)) { u -= 1 }
            var lo = 0, hi = starts.count - 1
            while lo < hi {
                let mid = (lo + hi + 1) / 2
                if starts[mid] <= u { lo = mid } else { hi = mid - 1 }
            }
            let start = starts[lo]
            let col = u > start ? t.substring(with: NSRange(location: start, length: u - start)).utf8.count : 0
            return (lo + 1, col)
        }
    }
}

extension EngineV3Session {
    /// Where the caret at UTF-16 `caret` of `path`'s `current` text is
    /// drawn: moved into the text the pages were made from and looked up
    /// only on `pages` (the ones the pane holds: a per-keystroke cost
    /// bounded by the view). That text is the compile in flight's once it
    /// has STARTED (its pages arrive before its DONE, and the source map
    /// already speaks its lines), else `compiled`, the last DONE's.
    func caretMark(path: String, caret: Int, current: String, compiled: String, pages candidates: [Int]) -> EngineV3CaretMark? {
        let line: Int, col: Int
        if let basis = caretInFlightBasis(path: path) {
            let comp = basis.text as NSString
            let (at, w) = mapCaret(caret, path: path, current: current, compiled: comp, compiledLength: comp.length, window: &caretWindows[basis.id])
            if let p = caretBasisPlace, p.id == basis.id, p.path == path, p.at == at { (line, col) = (p.line, p.col) } else {
                (line, col) = place(at, in: comp, window: w)
                caretBasisPlace = (basis.id, path, at, line, col)
            }
        } else {
            let comp = compiled as NSString
            // The compiled text's line table (built off main after the DONE,
            // `prepareCaretLines`); until it lands, the editor's line index.
            if let c = caretLines, c.path == path, c.stamp == compiledStamp {
                let at = mapCaret(caret, path: path, current: current, compiled: comp, compiledLength: c.length, window: &caretWindow).at
                (line, col) = c.table.place(at, in: comp)
            } else {
                let (at, w) = mapCaret(caret, path: path, current: current, compiled: comp, compiledLength: comp.length, window: &caretWindow)
                (line, col) = place(at, in: comp, window: w)
            }
        }
        let spans = sourceMap.spans(line: line) { self.projectPath(ofEngineFile: $0) == path }
        guard !spans.isEmpty else { return nil }
        // (a page whose glyphs carry none of the spans is skipped unindexed)
        for i in candidates.sorted() where pageMayShow(i, spans: spans) {
            guard let ix = sourceIndex(page: i) else { continue }
            let gs = ix.glyphs(of: spans)
            if let m = EngineV3CaretMark.make(page: i, line: gs, index: ix, spans: spans, col: col) { return m }
        }
        return nil
    }

    /// The caret moved into `compiled` by `window` (the edits since that
    /// text was sent: the texts are compared only inside them), or, with no
    /// usable edit record (a reopen, another document, an editor not on
    /// screen), by comparing the texts. The window it was mapped by, if any.
    private func mapCaret(_ caret: Int, path: String, current: String, compiled comp: NSString, compiledLength: Int,
                          window: inout EngineV3CaretPlace.Window?) -> (at: Int, window: EngineV3CaretPlace.Window?) {
        if var w = window, !w.invalid, w.path == path, let storage = caretStorage,
           storage.length == w.expectedLength(compiled: compiledLength) {
            w.narrow(current: storage.mutableString, compiled: comp)
            if w.empty { w.currentLength = 0 }
            window = w
            caretMapsByWindow &+= 1
            return (w.map(caret), w)
        }
        return (EngineV3CaretPlace.map(caret: caret, current: current as NSString, compiled: comp), nil)
    }

    /// The line and byte column of `at` in `comp`: from the editor's line
    /// index and the window the caret was mapped by (nothing read that grows
    /// with the caret's offset), else by a scan from the start.
    private func place(_ at: Int, in comp: NSString, window: EngineV3CaretPlace.Window?) -> (line: Int, col: Int) {
        if let w = window, let lines = editorLines() { return EngineV3CaretPlace.place(at, in: comp, window: w, lines: lines) }
        return EngineV3CaretPlace.place(at, in: comp)
    }

    /// The line index of the editor whose edits the windows follow (its
    /// syntax model's, kept per edit), when it describes the storage now.
    private func editorLines() -> EngineV3CaretPlace.EditorLines? {
        guard let storage = caretStorage, let tv = storage.layoutManagers.first?.textContainers.first?.textView,
              let co = tv.delegate as? SourceEditorView.Coordinator, co.syntax.inSync(with: storage.mutableString) else { return nil }
        let h = co.syntax.highlighter
        return .init(line: { h.line(at: $0) }, start: { h.lineRange($0).location })
    }

    /// The compiled text's line table, built off the main thread after a
    /// DONE (about 2 ms at 560 KB): a caret mark needed before it lands
    /// scans to the caret instead (`caretMark`), and a newer DONE makes it stale.
    func prepareCaretLines(path: String, text: String?) {
        guard let text, view != nil else { return }
        let stamp = compiledStamp, ref = EngineV3WeakRef(self)
        Self.caretLinesQueue.async {
            let ns = text as NSString
            let table = EngineV3CaretPlace.LineTable(ns), length = ns.length
            EngineV3Session.onMain {
                guard let self = ref.value, self.compiledStamp == stamp,
                      self.caretLines.map({ $0.path != path || $0.stamp != stamp }) ?? true else { return }
                self.caretLines = (path, stamp, length, table)
            }
        }
    }

    static let caretLinesQueue = DispatchQueue(label: "flashtex.engine-v3.caret-lines", qos: .userInitiated)

    /// The caret moved, the text changed or a page or a compile landed: the
    /// pages view works the mark out again on the next run-loop turn (once
    /// for all that came in), without any SwiftUI view reading the caret.
    /// A typed key arrives as a caret move too (NSTextView moves the
    /// selection before it reports the text change): by the next turn the
    /// edit is seen, and the caret maps to the compiled place, so the mark
    /// stays put until the compile's page lands. That page's mark is not
    /// left to this: it is worked out and committed with the page's bitmap
    /// (`EngineV3PagesView.markCaretWithPage`), so the band and the bar
    /// never trail the glyphs. (Before, typing waited for a 150 ms settle
    /// after the DONE: the glyphs showed first, the highlight caught up.)
    func scheduleCaretMark() {
        attend.moved(self) // the host prepares where the caret is (EngineV3Attend.swift)
        guard view != nil, !caretMarkScheduled else { return }
        caretMarkScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.caretMarkScheduled = false
            self.view?.refreshCaret() // nothing when its inputs are unchanged (CaretKey)
        }
    }
}

extension EngineV3PagesView {
    /// The mark for the model's caret now (EngineV3Session.scheduleCaretMark).
    func refreshCaret() {
        guard let session, let model = session.model else { return }
        setCaret(path: model.engineV3Enabled ? model.activePath : nil, utf16: model.caretUTF16, stamp: session.contentStamp)
    }

    /// A page's new bitmap is being installed (inside its transaction, on
    /// main): the mark is worked out from the page now on the session and
    /// drawn in the same commit, so the band and the bar land with the glyphs.
    func markCaretWithPage() {
        caretKey = nil
        refreshCaret()
    }

    /// Settings ▸ "Highlight the caret's line in the preview" changed.
    @objc func caretHighlightPreferenceChanged() { refreshCaret() }

    /// The caret moved, or the pages changed: works out the mark again
    /// (only when the inputs differ) and draws it.
    func setCaret(path: String?, utf16: Int, stamp: Int) {
        let model = session?.model
        let enabled = EngineV3CaretMark.enabled
        let basis = path.flatMap { session?.caretInFlightBasis(path: $0)?.id } ?? 0
        let key = CaretKey(path: path, utf16: utf16, stamp: stamp, pages: heldPageIndexes, revision: model?.editorRevision ?? 0,
                           basis: basis, installs: session?.pageInstalls ?? 0, enabled: enabled)
        guard key != caretKey else { return }
        caretKey = key
        var mark: EngineV3CaretMark?
        if enabled, let path, let session, let model, path == model.activePath {
            let current = model.activeText
            mark = session.caretMark(path: path, caret: utf16, current: current,
                                     compiled: model.compiledDocuments[path] ?? current, pages: heldPageIndexes)
        }
        if let m = mark { caretPage = m.page }
        if !enabled { caretPage = nil }
        // The pages the reader thread leaves to main (installed with the
        // mark): the mark's page and the next (a paragraph carried over),
        // or, with no mark now (a blank line, a line not typeset yet), the
        // last mark's, where the first typed glyph will most likely land.
        session?.rasterPlan.setCaretPages(caretPage.map { [$0, $0 + 1] } ?? [])
        if mark != caretMark { caretMark = mark; drawCaretMark() }
    }

    struct CaretKey: Equatable {
        var path: String?; var utf16: Int; var stamp: Int; var pages: [Int]; var revision: Int
        /// The compile in flight the caret is mapped into (0: the last DONE's text).
        var basis = 0
        /// Pages installed so far: one may now show the caret's line.
        var installs = 0
        var enabled = true
    }

    /// Draws `caretMark` at the current layout (also after a relayout).
    func drawCaretMark() {
        wantsLayer = true
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        caretDrawLog?.append((MonotonicClock.nowNs(), caretMark))
        let layer = caretMarkLayer
        if layer.superlayer == nil { self.layer?.addSublayer(layer) }
        guard let m = caretMark, viewPoint(page: m.page, .zero) != nil else {
            layer.isHidden = true
            return
        }
        // Through the page's `/Rotate`, as its image is drawn.
        func view(_ r: CGRect) -> CGRect { viewRect(page: m.page, r) }
        let s = view(CGRect(x: 0, y: 0, width: 1, height: 1)).width
        let dark = pageAppearance == .dark
        let accent = NSColor.controlAccentColor
        let band = CGMutablePath()
        let overhang = DS.Preview.paragraphBandOverhang * s
        for row in m.band { band.addRoundedRect(in: view(row).insetBy(dx: -overhang, dy: -overhang / 2), cornerWidth: 2, cornerHeight: 2) }
        layer.band.path = band
        layer.band.fillColor = accent.withAlphaComponent(dark ? DS.Preview.paragraphBandOpacityDark : DS.Preview.paragraphBandOpacity).cgColor
        layer.glyph.path = m.glyph.map { CGPath(rect: view($0), transform: nil) }
        layer.glyph.fillColor = accent.withAlphaComponent(DS.Preview.hoverHighlightOpacity).cgColor
        layer.bar.path = m.bar.map { b in CGPath(rect: view(b.insetBy(dx: -0.75 / s, dy: 0)), transform: nil) }
        layer.bar.fillColor = accent.cgColor
        layer.frame = bounds
        for l in [layer.band, layer.glyph, layer.bar] { l.frame = layer.bounds }
        layer.isHidden = false
    }
}

/// The caret mark's layers, above the pages (document coordinates).
final class EngineV3CaretMarkLayer: CALayer {
    let band = CAShapeLayer(), glyph = CAShapeLayer(), bar = CAShapeLayer()
    override init() {
        super.init()
        zPosition = 8
        for l in [band, glyph, bar] { addSublayer(l) }
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { fatalError() }
}
