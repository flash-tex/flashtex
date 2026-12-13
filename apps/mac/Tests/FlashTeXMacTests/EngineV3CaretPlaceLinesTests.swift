import AppKit
import FlashTeXEditorCore
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// The caret's line and column in the compiled text, from the editor's line
/// index and the edit window (`EngineV3CaretPlace.place(_:in:window:lines:)`),
/// instead of a scan from the start of the text on every key (#2856: up to
/// 9 ms on a 3 MB file).
final class EngineV3CaretPlaceLinesTests: XCTestCase {
    static func lines(_ h: SyntaxHighlighter) -> EngineV3CaretPlace.EditorLines {
        .init(line: { h.line(at: $0) }, start: { h.lineRange($0).location })
    }

    /// Random texts edited as the editor edits them (the storage's edited
    /// ranges, sometimes wider than the change): at every offset of the
    /// compiled text, the same line and column as the scan.
    func testTheEditorsLinesAndTheWindowGiveTheScansPlace() {
        var rng = SystemRandomNumberGenerator()
        let pieces = ["a", "bc", "\n", "\n\n", "é", "😀", "\r\n", " ", "\\x{y}", "line\n"]
        func random(_ n: Int) -> String { (0 ..< n).map { _ in pieces.randomElement(using: &rng)! }.joined() }
        var checked = 0
        for _ in 0 ..< 400 {
            let compiled = random(Int.random(in: 0 ... 40, using: &rng)) as NSString
            let current = NSMutableString(string: compiled)
            var w = EngineV3CaretPlace.Window(path: "main.tex")
            for _ in 0 ..< Int.random(in: 0 ... 4, using: &rng) {
                var loc = Int.random(in: 0 ... current.length, using: &rng)
                if loc > 0, loc < current.length, UTF16.isTrailSurrogate(current.character(at: loc)) { loc -= 1 }
                var len = Int.random(in: 0 ... min(6, current.length - loc), using: &rng)
                if loc + len < current.length, len > 0, UTF16.isTrailSurrogate(current.character(at: loc + len)) { len += 1 }
                let repl = random(Int.random(in: 0 ... 3, using: &rng))
                current.replaceCharacters(in: NSRange(location: loc, length: len), with: repl)
                let r = NSRange(location: loc, length: (repl as NSString).length)
                // The storage may report a wider edited range (attribute fixes).
                let widenL = Int.random(in: 0 ... min(2, r.location), using: &rng)
                let widenR = Int.random(in: 0 ... min(2, current.length - NSMaxRange(r)), using: &rng)
                let wide = NSRange(location: r.location - widenL, length: r.length + widenL + widenR)
                w.edit(newRange: Bool.random(using: &rng) ? wide : r, delta: r.length - len, length: current.length)
            }
            w.narrow(current: current, compiled: compiled)
            var h = SyntaxHighlighter()
            h.reset(current)
            for u in 0 ... compiled.length {
                let got = EngineV3CaretPlace.place(u, in: compiled, window: w, lines: Self.lines(h))
                let want = EngineV3CaretPlace.place(u, in: compiled)
                XCTAssertTrue(got == want, "\(u) of \(String(compiled).debugDescription) → \(String(current).debugDescription): \(got) vs \(want)")
                checked += 1
            }
        }
        XCTAssertGreaterThan(checked, 4000)
    }

    /// The session with the real editor beside it: a caret mark near the
    /// end of a 3 MB book, after a key typed there, reads the caret's line,
    /// not the 3 MB before it (the scan read about 3 million units).
    @MainActor
    func testTheCaretMarkUsesTheEditorsLineIndex() async throws {
        let text = VimLargeDocumentTests.book(bytes: 3_000_000)
        let model = ShellModel()
        model.replaceProject(entryText: text, named: "main.tex")
        let probe = LargeDocumentEditorTests.Probe()
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled],
                                                backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: LargeDocumentEditorTests.Host(model: model, probe: probe, marks: []))
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.contentView = nil }
        var found: NSTextView?
        for _ in 0 ..< 500 where found == nil {
            found = TypingBenchDriver.findTextView(in: [window.contentView!])
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        let tv = try XCTUnwrap(found)
        let co = try XCTUnwrap(tv.delegate as? SourceEditorView.Coordinator)
        let storage = try XCTUnwrap(tv.textStorage)
        for _ in 0 ..< 500 where !co.syntax.inSync(with: storage.mutableString) { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertTrue(co.syntax.inSync(with: storage.mutableString))
        // The session's state after a DONE of `text`, its line table not landed
        // yet; then a key typed near the end, which the window follows.
        let s = model.engineV3
        s.caretStorage = storage
        s.caretWindow = EngineV3CaretPlace.Window(path: "main.tex")
        let ns = text as NSString
        let at = ns.range(of: "lazy dog", options: .backwards).location
        tv.insertText("x", replacementRange: NSRange(location: at, length: 0))
        s.caretWindow!.edit(newRange: NSRange(location: at, length: 1), delta: 1, length: storage.length)
        XCTAssertTrue(co.syntax.inSync(with: storage.mutableString))
        let before = EngineV3CaretPlace.unitsRead
        _ = s.caretMark(path: "main.tex", caret: at + 1, current: tv.string, compiled: text, pages: [])
        XCTAssertLessThan(EngineV3CaretPlace.unitsRead - before, 1_000, "the caret mark scanned the text up to the caret")
    }

    /// A caret near the end of a 3 MB text after a keystroke near it: the
    /// place reads the window and the caret's line, not the text before it.
    func testAPlaceAtTheEndReadsOnlyItsLine() {
        let line = "The quick brown fox jumps over the lazy dog near the river bank.\n"
        let compiled = String(repeating: line, count: 3_000_000 / line.utf8.count) as NSString
        let current = NSMutableString(string: compiled)
        let at = compiled.length - 30
        current.insert("x", at: at)
        var w = EngineV3CaretPlace.Window(path: "main.tex")
        w.edit(newRange: NSRange(location: at, length: 1), delta: 1, length: current.length)
        w.narrow(current: current, compiled: compiled)
        var h = SyntaxHighlighter()
        h.reset(current)
        let before = EngineV3CaretPlace.unitsRead
        let got = EngineV3CaretPlace.place(at + 5, in: compiled, window: w, lines: Self.lines(h))
        XCTAssertLessThan(EngineV3CaretPlace.unitsRead - before, 200, "read the caret's line only")
        XCTAssertTrue(got == EngineV3CaretPlace.place(at + 5, in: compiled))
    }
}
