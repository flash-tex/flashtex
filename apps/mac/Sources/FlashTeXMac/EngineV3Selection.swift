import AppKit
import FlashTeXPreviewV3

// Selecting the preview's text with the mouse or ⌘A, and ⌘C.
//
// The words and their places are the ones VoiceOver reads
// (EngineV3Accessibility.swift). They are worked out when a drag begins and
// forgotten with the selection, so drawing a page and typing cost nothing
// more; the highlight is layers over the pages, never in their bitmaps.
// Select All works out the pages in view alone, for their highlight: ⌘C
// reads the others, off the main thread.

/// One page's text in the order it is selected: line by line, and down one
/// column of a two-column page before the next.
struct PreviewSelectableText {
    /// Between two glyphs of a line, or at an end of it.
    struct Place: Comparable {
        var line: Int
        var offset: Int
        static func < (a: Place, b: Place) -> Bool { (a.line, a.offset) < (b.line, b.offset) }
    }
    private enum Column { case left, right, across }

    init(_ prepared: DL3PreparedPage, index: DL3SourceIndex) {
        self.init(words: EngineV3PageText.words(EngineV3PageText.glyphs(prepared, index: index)), rules: EngineV3PageText.rules(prepared.page))
    }

    let lines: [PreviewPageText.Line]
    private let columns: [Column]
    private let gutter: Double?

    init(words: [PreviewPageText.Word], rules: [CGRect]) {
        let whole = PreviewPageText.lines(words: words, rules: rules)
        gutter = Self.gutter(whole)
        guard let gutter else {
            lines = whole
            columns = whole.map { _ in .across }
            return
        }
        // Baselines of the two columns need not agree: each is grouped by itself.
        var sides: [Column: [PreviewPageText.Word]] = [:]
        for line in whole {
            if Self.split(line, at: gutter) == nil { sides[.across, default: []] += line.words; continue }
            for word in line.words { sides[word.rect.midX < gutter ? .left : .right, default: []].append(word) }
        }
        func grouped(_ side: Column) -> ArraySlice<PreviewPageText.Line> { PreviewPageText.lines(words: sides[side] ?? [], rules: rules)[...] }
        // A line across both (a title, a wide caption) ends the columns above it.
        var left = grouped(.left), right = grouped(.right)
        var ordered: [(PreviewPageText.Line, Column)] = []
        func columnsDown(to y: Double) {
            while let l = left.first, l.rect.midY < y { ordered.append((l, .left)); left.removeFirst() }
            while let r = right.first, r.rect.midY < y { ordered.append((r, .right)); right.removeFirst() }
        }
        for line in grouped(.across) {
            columnsDown(to: line.rect.midY)
            ordered.append((line, .across))
        }
        columnsDown(to: .infinity)
        lines = ordered.map(\.0)
        columns = ordered.map(\.1)
    }

    /// The width of `line`'s text on each side of `x`; nil when it runs
    /// across it (text at `x`, or no more than a word space).
    private static func split(_ line: PreviewPageText.Line, at x: Double) -> (left: Double, right: Double)? {
        var leftEnd = -Double.infinity, rightStart = Double.infinity, leftSize = 0.0, rightSize = 0.0
        for w in line.words {
            if w.rect.midX < x {
                if w.rect.maxX > leftEnd { (leftEnd, leftSize) = (w.rect.maxX, w.fontSizePt) }
            } else if w.rect.minX < rightStart { (rightStart, rightSize) = (w.rect.minX, w.fontSizePt) }
        }
        // (The smaller of the two: a heading may stand beside the other column's text.)
        guard leftEnd <= x, rightStart >= x, rightStart - leftEnd >= gutterEm * min(leftSize, rightSize) else { return nil }
        return (max(0, leftEnd - line.rect.minX), max(0, line.rect.maxX - rightStart))
    }
    private static let gutterEm = 0.8

    /// Where the space between two columns of text is, nil on a page of one.
    /// At least five lines on each side, wide enough to be text (a table's
    /// or a contents list's columns are not), and fewer that run across.
    private static func gutter(_ lines: [PreviewPageText.Line]) -> Double? {
        guard lines.count >= 5, let start = lines.map(\.rect.minX).min(), let end = lines.map(\.rect.maxX).max(), end > start else { return nil }
        func median(_ v: [Double]) -> Double { v.sorted()[v.count / 2] }
        let textWidth = 10 * median(lines.map { $0.words.map(\.fontSizePt).max() ?? 0 })
        var best: (across: Int, at: [Double]) = (.max, [])
        for x in stride(from: start + 0.3 * (end - start), through: start + 0.7 * (end - start), by: 2) {
            var left: [Double] = [], right: [Double] = [], across = 0
            for line in lines {
                guard let s = split(line, at: x) else { across += 1; continue }
                if s.left > 0 { left.append(s.left) }
                if s.right > 0 { right.append(s.right) }
            }
            guard left.count >= 5, right.count >= 5, across < min(left.count, right.count), across <= best.across,
                  median(left) >= textWidth, median(right) >= textWidth else { continue }
            if across < best.across { best = (across, []) }
            best.at.append(x)
        }
        return best.at.isEmpty ? nil : best.at[best.at.count / 2]
    }

    /// The place nearest `p` (page points), in the column `p` is in.
    func place(at p: CGPoint) -> Place? {
        let side: Column? = gutter.map { p.x < $0 ? .left : .right }
        func distance(_ i: Int) -> (Double, Double, Double) {
            let r = lines[i].rect
            return (max(0, r.minY - p.y, p.y - r.maxY), max(0, r.minX - p.x, p.x - r.maxX), abs(r.midY - p.y))
        }
        let near = lines.indices.filter { side == nil || columns[$0] == side || columns[$0] == .across }
        guard let line = near.min(by: { distance($0) < distance($1) }) else { return nil }
        let words = lines[line].words
        return Place(line: line, offset: words.firstIndex { p.x < $0.rect.midX } ?? words.count)
    }

    var start: Place { Place(line: 0, offset: 0) }
    var end: Place { Place(line: max(0, lines.count - 1), offset: lines.last?.words.count ?? 0) }

    /// The selected words, line by line (lines with none are left out).
    private func selected(_ from: Place, _ to: Place) -> [ArraySlice<PreviewPageText.Word>] {
        guard from < to, to.line < lines.count else { return [] }
        return (from.line ... to.line).compactMap { i in
            let words = lines[i].words
            let slice = words[(i == from.line ? from.offset : 0) ..< (i == to.line ? to.offset : words.count)]
            return slice.isEmpty ? nil : slice
        }
    }

    /// As plain text: the lines as printed, a space where TeX left one, and
    /// a ligature's letters one by one.
    func text(from: Place, to: Place) -> String {
        Self.lettersOfLigatures(selected(from, to).map(Self.joined).joined(separator: "\n"))
    }

    /// A space at a gap wide enough for one, as VoiceOver's text has it, but
    /// none before a superscript or a footnote mark; also where the text
    /// steps back (from a fraction's top to its bottom).
    private static func joined(_ words: ArraySlice<PreviewPageText.Word>) -> String {
        var out = "", previous: PreviewPageText.Word?
        for word in words {
            if let previous {
                let gap = (word.rect.minX - previous.rect.maxX) / min(previous.fontSizePt, word.fontSizePt)
                if gap > PreviewPageText.wordGapEm || gap < -0.5 { out += " " }
            }
            out += word.text
            previous = word
        }
        return out
    }

    /// What is highlighted, one rectangle a line (page points).
    func rects(from: Place, to: Place) -> [CGRect] {
        selected(from, to).map { words in words.dropFirst().reduce(words[words.startIndex].rect) { $0.union($1.rect) } }
    }

    private static let ligatures: [Character: String] = [
        "\u{FB00}": "ff", "\u{FB01}": "fi", "\u{FB02}": "fl", "\u{FB03}": "ffi", "\u{FB04}": "ffl", "\u{FB05}": "st", "\u{FB06}": "st",
    ]
    static func lettersOfLigatures(_ s: String) -> String {
        s.reduce(into: "") { out, c in if let letters = ligatures[c] { out += letters } else { out.append(c) } }
    }
}

/// The preview's selection, and the drag that makes it.
@MainActor
final class PreviewSelection {
    struct End: Comparable {
        var page: Int
        var place: PreviewSelectableText.Place
        static func < (a: End, b: End) -> Bool { a.page != b.page ? a.page < b.page : a.place < b.place }
    }
    /// Less movement than this is a click.
    static let clickSlop: CGFloat = 3

    /// Where the button went down (view points), until it is up.
    var pressed: CGPoint?
    var dragging = false
    var lastDrag: NSEvent?
    var scrolling: Timer?

    var anchor: End?
    var head: End?
    /// Select All: every page, as it is by the time it is copied.
    var everything = false
    var copying = false
    /// The pages it covers, as they were when it was made (of Select All's, those in view).
    var texts: [Int: (hash: [UInt8], text: PreviewSelectableText)] = [:]
    var marks: [Int: CALayer] = [:]
    /// Who had the keyboard before the selection took it.
    weak var typingIn: NSResponder?
    /// Tests use one of their own.
    var pasteboard = NSPasteboard.general

    var ends: (from: End, to: End)? {
        guard let anchor, let head, anchor != head else { return nil }
        return (min(anchor, head), max(anchor, head))
    }
    var begun: Bool { everything || anchor != nil }
    var hasText: Bool { everything || ends != nil }
}

extension EngineV3PagesView: NSMenuItemValidation {
    // MARK: the drag

    override func mouseDown(with event: NSEvent) {
        clearSelection()
        selection.pressed = convert(event.locationInWindow, from: nil)
        selection.dragging = false
    }

    override func mouseDragged(with event: NSEvent) {
        guard let pressed = selection.pressed else { return }
        let p = convert(event.locationInWindow, from: nil)
        if !selection.dragging {
            guard hypot(p.x - pressed.x, p.y - pressed.y) >= PreviewSelection.clickSlop, let start = selectionEnd(at: pressed) else { return }
            selection.dragging = true
            selection.anchor = start
        }
        selection.lastDrag = event
        extendSelection(to: p)
        scrollWhileSelecting(!visibleRect.contains(p))
    }

    override func mouseUp(with event: NSEvent) {
        guard let pressed = selection.pressed else { return }
        let p = convert(event.locationInWindow, from: nil), dragged = selection.dragging
        endDrag()
        if dragged {
            if selection.ends == nil { clearSelection() } else { takeKeyboard() }
        } else if hypot(p.x - pressed.x, p.y - pressed.y) < PreviewSelection.clickSlop {
            click(at: pressed, count: event.clickCount)
        }
    }

    private func endDrag() {
        scrollWhileSelecting(false)
        selection.pressed = nil
        selection.dragging = false
        selection.lastDrag = nil
    }

    /// Goes on scrolling while the pointer is held outside the pane.
    private func scrollWhileSelecting(_ on: Bool) {
        guard on != (selection.scrolling != nil) else { return }
        selection.scrolling?.invalidate()
        selection.scrolling = nil
        guard on else { return }
        let t = Timer(timeInterval: 0.05, repeats: true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self, let drag = self.selection.lastDrag else { return timer.invalidate() }
                guard self.autoscroll(with: drag) else { return }
                self.userScrolled()
                self.extendSelection(to: self.convert(drag.locationInWindow, from: nil))
            }
        }
        RunLoop.main.add(t, forMode: .common)
        selection.scrolling = t
    }

    /// The place in the text nearest a point of this view; nil on a page with no text.
    private func selectionEnd(at p: CGPoint) -> PreviewSelection.End? {
        guard !frames.isEmpty else { return nil }
        let i = frames.firstIndex { $0.maxY + Self.gap / 2 >= p.y } ?? frames.count - 1
        return selectableText(i)?.place(at: pagePoint(i, view: p)).map { .init(page: i, place: $0) }
    }

    private func selectableText(_ i: Int) -> PreviewSelectableText? {
        if let kept = selection.texts[i] { return kept.text }
        guard let session, let prepared = session.pages[i], let index = session.sourceIndex(page: i) else { return nil }
        let text = PreviewSelectableText(prepared, index: index)
        selection.texts[i] = (prepared.page.shownHash, text)
        return text
    }

    private func extendSelection(to p: CGPoint) {
        guard let anchor = selection.anchor, let end = selectionEnd(at: p), end != selection.head else { return }
        let old = selection.head ?? anchor
        selection.head = end
        markSelection(on: min(old.page, end.page) ... max(old.page, end.page))
    }

    // MARK: the highlight

    /// What is selected on page `i`.
    private func selected(on i: Int) -> (text: PreviewSelectableText, from: PreviewSelectableText.Place, to: PreviewSelectableText.Place)? {
        if selection.everything { return frames.indices.contains(i) ? selectableText(i).map { ($0, $0.start, $0.end) } : nil }
        guard let (from, to) = selection.ends, from.page <= i, i <= to.page, let text = selectableText(i) else { return nil }
        return (text, i == from.page ? from.place : text.start, i == to.page ? to.place : text.end)
    }

    private func markSelection(on pages: some Sequence<Int>) {
        wantsLayer = true
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        for i in pages {
            selection.marks.removeValue(forKey: i)?.removeFromSuperlayer()
            guard let (text, from, to) = selected(on: i) else { continue }
            // One layer see-through as a whole: lines that overlap are not darker there.
            let mark = CALayer()
            mark.frame = bounds
            mark.opacity = 0.3
            mark.zPosition = 9
            effectiveAppearance.performAsCurrentDrawingAppearance {
                let color = NSColor.controlAccentColor.cgColor
                mark.sublayers = text.rects(from: from, to: to).map { rect in
                    let line = CALayer()
                    line.frame = viewRect(page: i, rect)
                    line.backgroundColor = color
                    return line
                }
            }
            layer?.addSublayer(mark)
            selection.marks[i] = mark
        }
    }

    /// The pages were laid out again or one arrived: the highlight follows
    /// them, and a selection whose text changed is dropped.
    func selectionPagesChanged(moved: Bool) {
        if selection.everything {
            for (i, kept) in selection.texts where kept.hash != session?.pages[i]?.page.shownHash {
                selection.texts[i] = nil
                removeMarks([i])
            }
            if moved { removeMarks(Array(selection.marks.keys)) }
            return selectionPagesShown()
        }
        guard let anchor = selection.anchor else { return }
        let head = selection.head ?? anchor
        let pages = min(anchor.page, head.page) ... max(anchor.page, head.page)
        if pages.contains(where: { i in selection.texts[i].map { $0.hash != session?.pages[i]?.page.shownHash } ?? false }) {
            endDrag()
            clearSelection()
        } else if moved {
            markSelection(on: pages)
        }
    }

    /// Pages came into view or left it: of Select All's, those in view are highlighted.
    func selectionPagesShown() {
        guard selection.everything else { return }
        let shown = Set(heldPageIndexes)
        let gone = selection.texts.keys.filter { !shown.contains($0) }
        for i in gone { selection.texts[i] = nil }
        removeMarks(gone)
        markSelection(on: shown.filter { selection.marks[$0] == nil })
    }

    // MARK: the keyboard

    /// Edit > Select All, while the preview has the keyboard, and its own menu's.
    override func selectAll(_ sender: Any?) {
        guard !frames.isEmpty, !selection.everything else { return }
        forgetSelection()
        selection.everything = true
        selectionPagesShown()
        takeKeyboard()
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = NSMenu()
        for (title, action) in [("Copy", #selector(copy(_:))), ("Select All", #selector(selectAll(_:)))] {
            menu.addItem(withTitle: title, action: action, keyEquivalent: "").target = self
        }
        return menu
    }

    /// ⌘C goes to whoever has the keyboard: the preview, while it has a selection.
    private func takeKeyboard() {
        guard let window, window.firstResponder !== self else { return }
        selection.typingIn = window.firstResponder
        window.makeFirstResponder(self)
    }

    /// Drops the selection; the editor (or who had it) has the keyboard again.
    func clearSelection() {
        guard selection.begun else { return }
        forgetSelection()
        guard let before = selection.typingIn else { return }
        selection.typingIn = nil
        if window?.firstResponder === self { window?.makeFirstResponder(before) }
    }

    /// `clearSelection`, when the keyboard has gone elsewhere already.
    func forgetSelection() {
        selection.anchor = nil
        selection.head = nil
        selection.everything = false
        selection.texts = [:]
        removeMarks(Array(selection.marks.keys))
    }

    private func removeMarks(_ pages: [Int]) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for i in pages { selection.marks.removeValue(forKey: i)?.removeFromSuperlayer() }
        CATransaction.commit()
    }

    /// A key while something is selected: Escape drops the selection, and
    /// typing goes where it went before it. Not Delete: it would take away
    /// source text nobody is looking at. Whether the key was used.
    func selectionTakes(_ event: NSEvent, ignored: Bool) -> Bool {
        guard selection.begun else { return false }
        if event.keyCode == 53 { clearSelection(); return true }
        if event.keyCode == 51 || event.keyCode == 117 { return true } // Delete, Forward Delete
        guard ignored, selection.typingIn != nil else { return false }
        clearSelection()
        if let editor = window?.firstResponder, editor !== self { editor.keyDown(with: event) }
        return true
    }

    var selectedText: String {
        guard let (from, to) = selection.ends else { return "" }
        return (from.page ... to.page).compactMap { i in selected(on: i).map { $0.text.text(from: $0.from, to: $0.to) } }
            .filter { !$0.isEmpty }.joined(separator: "\n")
    }

    /// Edit > Copy.
    @objc func copy(_ sender: Any?) {
        if selection.everything { return copyEverything() }
        let text = selectedText
        guard !text.isEmpty else { return }
        selection.pasteboard.clearContents()
        selection.pasteboard.setString(text, forType: .string)
    }

    /// Every page's text, read in the background: a long book takes seconds.
    /// Something else copied meanwhile is left on the pasteboard.
    private func copyEverything() {
        guard let session, !selection.copying else { return }
        let pages = frames.indices.map { session.pages[$0] }, missing = pages.filter { $0 == nil }.count
        let pasteboard = selection.pasteboard, before = pasteboard.changeCount
        let copying = "Copying the whole document…"
        session.model?.navigationNote = copying
        selection.copying = true
        Task { [weak self, weak session] in
            let text = await Task.detached(priority: .userInitiated) {
                pages.compactMap { page in
                    page.map { page in
                        autoreleasepool {
                            let text = PreviewSelectableText(page, index: DL3SourceIndex(page))
                            return text.text(from: text.start, to: text.end)
                        }
                    }
                }.filter { !$0.isEmpty }.joined(separator: "\n")
            }.value
            self?.selection.copying = false
            if !text.isEmpty, pasteboard.changeCount == before {
                pasteboard.clearContents()
                pasteboard.setString(text, forType: .string)
            }
            guard let model = session?.model, model.navigationNote == copying else { return }
            model.navigationNote = missing == 0 ? nil : "\(missing) of \(pages.count) pages could not be copied: not typeset yet."
        }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(copy(_:)): return selection.hasText
        case #selector(selectAll(_:)): return !frames.isEmpty
        default: return true
        }
    }
}
