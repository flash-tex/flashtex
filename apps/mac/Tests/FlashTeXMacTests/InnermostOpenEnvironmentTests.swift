import XCTest
@testable import FlashTeXEditorCore

/// The Return key's enclosing-environment lookup (`LaTeXEditing.innermostOpenEnvironment`)
/// reads back from the caret, and answers exactly what the whole-buffer
/// `openEnvironments(in:beforeByte:)` does.
final class InnermostOpenEnvironmentTests: XCTestCase {
    func testTheBackwardLookupAgreesWithTheWholeBufferScan() {
        var state: UInt64 = 42
        func below(_ n: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(n))
        }
        let fragments = ["\\begin{a}", "\\end{a}", "\\begin{b}", "\\end{b}", "\\begin{a}", "\\begin {a}", "\\begin{}", "\\end{}",
                         "\\\\", "\\", "\\é", "😀", "é", "\\begin{a", "\\end{b\\", "{", "}", "x", " ", "\n", "\n", "%", "\\item ",
                         "\\begin{itemize}", "\\end{itemize}", "\\begin{a{b}}", "\\beginx{a}", "\\Begin{a}"]
        var answered = 0
        for _ in 0 ..< 800 {
            var s = ""
            for _ in 0 ..< 3 + below(40) { s += fragments[below(fragments.count)] }
            let text = s as NSString
            for caret in 0 ... text.length {
                let full = LaTeXEditing.utf8Offset(of: caret, in: s).flatMap { LaTeXEditing.openEnvironments(in: s, beforeByte: $0).last?.name }
                let local = LaTeXEditing.innermostOpenEnvironment(in: text, beforeUTF16: caret)
                if full != local { return XCTFail("caret \(caret) of \(String(reflecting: s)): local \(String(describing: local)), whole buffer \(String(describing: full))") }
                if full != nil { answered += 1 }
            }
        }
        XCTAssertGreaterThan(answered, 5000)
    }

    /// An `\item` deep in a 3 MB book: the lookup reads its list, not the book.
    @MainActor func testAnItemInABookReadsOnlyItsList() {
        let text = VimLargeDocumentTests.book(bytes: 3_000_000) as NSString
        let item = text.range(of: "\\item second", range: NSRange(location: text.length / 2, length: text.length / 2))
        XCTAssertEqual(LaTeXEditing.innermostOpenEnvironment(in: text, beforeUTF16: NSMaxRange(item)), "itemize")
        let work = LaTeXEditing.lastInnermostWork
        XCTAssertLessThan(work.lexed + work.searched, 10_000)
        let insertion = LaTeXEditing.newline(in: text, caret: NSMaxRange(item), indentUnit: "  ", closeEnvironments: true)
        XCTAssertEqual(insertion.text, "\n  \\item ")
    }
}
