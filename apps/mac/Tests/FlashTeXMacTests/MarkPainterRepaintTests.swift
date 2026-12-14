import AppKit
import XCTest
import HostedWindows
@testable import FlashTeXMac

/// The diagnostic underlines repaint only the characters whose marks changed (#2144): every
/// compile rebases the marks, and clearing and repainting the whole painted window invalidated
/// everything visible, so the editor redrew its whole surface after each key.
@MainActor
final class MarkPainterRepaintTests: XCTestCase {
    private typealias T = SourceEditorViewTests

    /// A 600x400 editor in a window, showing the top of a 60 KB document, laid out.
    private func hostedEditor() throws -> (NSWindow, CompletingTextView, String) {
        let text = T.largeDocument(bytes: 60_000)
        let scroll = CompletingTextView.scrollable()
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled],
                                                backing: .buffered, defer: false)
        window.contentView = scroll
        window.orderFrontRegardless()
        tv.string = text
        tv.layoutManager?.ensureLayout(for: try XCTUnwrap(tv.textContainer))
        return (window, tv, text)
    }

    /// `marks` as the editor rebases them after replacing `edit`: moved when wholly after it,
    /// kept when wholly before, dropped when the edit touched them.
    private func rebased(_ marks: [EditorDiagnostics.Mark], _ edit: NSRange, _ replacement: Int) -> [EditorDiagnostics.Mark] {
        marks.compactMap { m in
            let r = m.nsRange
            if NSMaxRange(r) < edit.location { return m }
            guard r.location > NSMaxRange(edit) else { return nil }
            return T.mark(NSRange(location: r.location + replacement - edit.length, length: r.length), m.severity, m.message,
                          index: m.diagnosticIndex)
        }
    }

    /// Types `s` at `at` as the editor does: the painter hears of the edit first.
    private func type(_ s: String, at: Int, in tv: NSTextView, painter: SourceEditorView.MarkPainter) {
        let edit = NSRange(location: at, length: 0)
        painter.noteEdit(range: edit, replacementLength: (s as NSString).length)
        tv.textStorage?.replaceCharacters(in: edit, with: s)
    }

    func testAKeyAndItsRebasedMarksRedrawOnlyTheEditedLine() throws {
        let (window, tv, text) = try hostedEditor()
        defer { window.orderOut(nil) }
        let painter = SourceEditorView.MarkPainter()
        var marks = T.marks(count: 200, in: text)
        painter.update(marks, in: tv, reset: false)
        let visible = tv.visibleRect
        let lineHeight = try XCTUnwrap(tv.layoutManager).defaultLineHeight(for: try XCTUnwrap(tv.font))
        let visibleMarks = marks.filter { tv.firstRect(forCharacterRange: $0.nsRange, actualRange: nil).height > 0
            && NSMaxRange($0.nsRange) < SourceEditorView.MarkPainter.window(for: tv).length }
        XCTAssertGreaterThan(visibleMarks.count, 5, "marks below the edit, inside the painted window")

        // A key typed near the top: every later mark moves by one (the compile rebases them all).
        let at = (text as NSString).range(of: "Paragraph 2:").location
        type("x", at: at, in: tv, painter: painter)
        marks = rebased(marks, NSRange(location: at, length: 0), 1)
        var invalidated: [NSRect] = []
        tv.onInvalidate = { invalidated.append($0.intersection(visible)) }
        painter.update(marks, in: tv, reset: false)
        tv.onInvalidate = nil
        let height = invalidated.filter { !$0.isNull }.reduce(NSRect.null) { $0.union($1) }.height
        XCTAssertLessThanOrEqual(height, 2 * lineHeight + 1,
                                 "rebased marks redrew \(height) pt of the \(visible.height) pt visible (one line is \(lineHeight) pt)")
        XCTAssertEqual(painter.paints, 1, "no mark's attributes changed: nothing was painted again")
        try assertPaintedAsAWholeRepaintWould(painter, tv, marks)
    }

    /// Random keys, deletions and diagnostics coming and going: after every update the painted
    /// window shows exactly what painting every mark from scratch shows.
    func testPartialRepaintsLeaveTheSameUnderlinesAsAWholeRepaint() throws {
        let (window, tv, text) = try hostedEditor()
        defer { window.orderOut(nil) }
        let painter = SourceEditorView.MarkPainter()
        var marks = T.marks(count: 200, in: text)
        painter.update(marks, in: tv, reset: false)
        var rng = SplitMix(seed: 2144)
        let top = SourceEditorView.MarkPainter.window(for: tv).length
        for step in 0 ..< 60 {
            let length = tv.textStorage?.length ?? 0
            let at = Int(rng.next() % UInt64(min(top, length - 10)))
            if rng.next() % 3 == 0 {
                let edit = NSRange(location: at, length: Int(rng.next() % 6) + 1)
                painter.noteEdit(range: edit, replacementLength: 0)
                tv.textStorage?.replaceCharacters(in: edit, with: "")
                marks = rebased(marks, edit, 0)
            } else {
                type("ab", at: at, in: tv, painter: painter)
                marks = rebased(marks, NSRange(location: at, length: 0), 2)
            }
            // Diagnostics change too: one goes, one appears over the edit, one turns into an error,
            // and overlapping marks of each kind.
            if step % 2 == 0, !marks.isEmpty { marks.remove(at: Int(rng.next() % UInt64(marks.count))) }
            if step % 3 == 0 {
                marks.append(T.mark(NSRange(location: max(0, at - 3), length: 8), step % 2 == 0 ? .error : .warning, "new \(step)",
                                    index: 1000 + step))
            }
            if step % 5 == 0, let i = marks.indices.randomElement(using: &rng) {
                let m = marks[i]
                marks[i] = T.mark(m.nsRange, m.severity == .error ? .warning : .error, m.message, index: m.diagnosticIndex)
            }
            if step % 7 == 0 { marks.append(T.mark(NSRange(location: at + 2, length: 4), .warning, "over \(step)", index: 2000 + step)) }
            painter.update(marks, in: tv, reset: false)
            try assertPaintedAsAWholeRepaintWould(painter, tv, marks, step: step)
        }
        XCTAssertGreaterThan(painter.partialPaints, 20, "the updates repainted only what changed")
    }

    /// The underline attributes inside `painter.painted` equal a fresh paint of every mark.
    private func assertPaintedAsAWholeRepaintWould(_ painter: SourceEditorView.MarkPainter, _ tv: NSTextView,
                                                   _ marks: [EditorDiagnostics.Mark], step: Int = 0,
                                                   file: StaticString = #filePath, line: UInt = #line) throws {
        let fresh = NSTextView(frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        fresh.string = tv.string
        SourceEditorView.applyMarks(marks, to: fresh)
        let a = try XCTUnwrap(tv.layoutManager), b = try XCTUnwrap(fresh.layoutManager)
        let length = tv.textStorage?.length ?? 0
        func attrs(_ lm: NSLayoutManager, _ i: Int) -> String {
            let style = lm.temporaryAttribute(.underlineStyle, atCharacterIndex: i, effectiveRange: nil) as? Int
            let color = lm.temporaryAttribute(.underlineColor, atCharacterIndex: i, effectiveRange: nil) as? NSColor
            let tip = lm.temporaryAttribute(.toolTip, atCharacterIndex: i, effectiveRange: nil) as? String
            return "\(style.map(String.init) ?? "-") \(color.map { $0.description } ?? "-") \(tip ?? "-")"
        }
        for range in painter.painted {
            for i in range.location ..< min(NSMaxRange(range), length) where attrs(a, i) != attrs(b, i) {
                XCTFail("step \(step): character \(i) shows \(attrs(a, i)), a whole repaint shows \(attrs(b, i))", file: file, line: line)
                return
            }
        }
    }
}

/// A small seeded generator, so a failure replays.
private struct SplitMix: RandomNumberGenerator {
    var state: UInt64
    init(seed: UInt64) { state = seed }
    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}
