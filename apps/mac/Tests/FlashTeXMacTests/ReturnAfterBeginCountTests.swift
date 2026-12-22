import AppKit
import FlashTeXEditorCore
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// Return after a `\begin{env}` line closes the environment when the buffer
/// has more `\begin{env}` than `\end{env}`. The editor counts both in its
/// native UTF-8 copy, not with two Foundation searches of the storage
/// (14 ms of an 18 ms keystroke at 3 MB).
final class ReturnAfterBeginCountTests: XCTestCase {
    /// The UTF-8 count equals the Foundation count for any text and any
    /// needle, ASCII or not (non-ASCII needles take the Foundation path).
    func testTheUTF8CountAgreesWithTheFoundationCount() {
        var rng = SystemRandomNumberGenerator()
        let pieces = ["\\begin{a}", "\\end{a}", "\\begin{ab}", "\\begin{a", "a}", "\\", "\\\\begin{a}", "é", "😀", "\n", " ",
                      "\\begin{é}", "\\end{é}", "\\begin{a}\\begin{a}", "{", "}", "K", "\u{212A}"]
        let needles = ["\\begin{a}", "\\end{a}", "\\begin{ab}", "\\begin{é}", "\\end{é}", "a}\\", "\\begin{K}", "\\begin{\u{212A}}"]
        for _ in 0 ..< 3000 {
            var s = ""
            for _ in 0 ..< Int.random(in: 0 ... 24, using: &rng) { s += pieces.randomElement(using: &rng)! }
            let ns = s as NSString
            for n in needles {
                XCTAssertEqual(LaTeXEditing.count(n, in: ns, native: s), LaTeXEditing.occurrences(of: n, in: ns), "\(n) in \(s.debugDescription)")
            }
        }
    }

    @MainActor
    func testReturnAfterABeginLineInTheEditorCountsWithoutFoundationSearches() async throws {
        var text = VimLargeDocumentTests.book(bytes: 200_000)
        let mid = text.index(text.startIndex, offsetBy: text.count / 2)
        let line = text[mid...].firstIndex(of: "\n")!
        text.insert(contentsOf: "\n\\begin{itemize}", at: line) // one unmatched, mid-book
        let model = ShellModel()
        model.replaceProject(entryText: text)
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
        let tv = try XCTUnwrap(found as? CompletingTextView)
        XCTAssertTrue(window.makeFirstResponder(tv))
        let co = try XCTUnwrap(tv.delegate as? SourceEditorView.Coordinator)
        let ns = tv.string as NSString
        let r = ns.range(of: "\n\\begin{itemize}\n", options: .backwards)
        let caret = r.location + 16
        // The inserted, unmatched one: the book's own lists are all closed.
        XCTAssertEqual(ns.substring(with: NSRange(location: caret - 15, length: 15)), "\\begin{itemize}")
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        let before = LaTeXEditing.foundationCounts
        XCTAssertTrue(co.insertNewline(in: tv))
        XCTAssertEqual(LaTeXEditing.foundationCounts - before, 0, "Return counted \\begin/\\end with Foundation searches of the storage")
        let after = (tv.string as NSString).substring(with: NSRange(location: caret, length: 40))
        XCTAssertTrue(after.hasPrefix("\n"), after.debugDescription)
        XCTAssertTrue(after.contains("\\item"), after.debugDescription)
        XCTAssertTrue(after.contains("\n\\end{itemize}"), "the unmatched list was not closed: \(after.debugDescription)")
        // Balanced now: a second Return after the same line closes nothing more.
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        let ends = LaTeXEditing.occurrences(of: "\\end{itemize}", in: tv.string as NSString)
        XCTAssertTrue(co.insertNewline(in: tv))
        XCTAssertEqual(LaTeXEditing.occurrences(of: "\\end{itemize}", in: tv.string as NSString), ends)
    }
}
