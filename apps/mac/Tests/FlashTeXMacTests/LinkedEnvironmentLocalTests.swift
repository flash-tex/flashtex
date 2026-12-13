import XCTest
@testable import FlashTeXEditorCore

/// The local linked-rename lookup (`FlashTeXEditorCore/LinkedEnvironmentLocal.swift`)
/// and the hazard index it reads (`LaTeXLexHazards.swift`): whenever the
/// local lookup decides, it must say exactly what the whole-buffer
/// `linkedNames(at:in:)` says, and its work must not grow with the buffer.
final class LinkedEnvironmentLocalTests: XCTestCase {
    typealias L = LinkedEnvironmentEditing

    /// SplitMix64: the same documents on every run.
    private struct Rng {
        var state: UInt64
        mutating func next() -> UInt64 {
            state &+= 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            return z ^ (z >> 31)
        }
        mutating func below(_ n: Int) -> Int { Int(next() % UInt64(n)) }
    }

    /// Everything the lexer treats specially, and plenty of pairs.
    private static let fragments = [
        "\\begin{a}", "\\end{a}", "\\begin{a}", "\\end{a}", "\\begin{b}", "\\end{b}", "\\begin {a}", "\\end  {b}",
        "\\begin{}", "\\end{}", "\\begin{verbatim}", "\\end{verbatim}", "\\begin{comment}", "\\end{comment}",
        "\\begin{lstlisting}", "\\end{lstlisting}", "{verbatim}", "%", "% \\end{a}", "\\verb|x|", "\\verb|\\end{a}|",
        "\\verb\n", "\\verb*\n", "\\verb", "\\\\", "\\%", "\\{", "\\", "{a}", "{", "}", "x", " ", "\n", "\n", "\n",
        "\\begin{a\\\nb}", "\\label{a", "\\section{", "\\begin{a", "\\end{K}", "\\begin{K}", "é", "\\begin{ab}", "\\end{ab}",
    ]

    private func document(_ rng: inout Rng, parts: Int) -> String {
        var s = ""
        for _ in 0 ..< parts { s += Self.fragments[rng.below(Self.fragments.count)] }
        return s
    }

    private func same(_ local: L.LocalLink, _ full: (active: NSRange, partner: NSRange, name: String)?) -> Bool {
        switch local {
        case .unsure: return true
        case .unlinked: return full == nil
        case let .linked(a, p, n): return full.map { $0.active == a && $0.partner == p && $0.name == n } ?? false
        }
    }

    /// Every caret of a few thousand generated documents: the local answer,
    /// when it gives one, is the whole-buffer answer.
    func testTheLocalLookupAgreesWithTheWholeBufferScan() {
        var rng = Rng(state: 2026_12_13)
        var decided = 0, linked = 0, unsure = 0, unsureLinked = 0
        for _ in 0 ..< 1500 {
            let text = document(&rng, parts: 4 + rng.below(40)) as NSString
            let hazards = LaTeXLexHazards(scanning: text)
            for caret in 0 ... text.length {
                let full = L.linkedNames(at: caret, in: text)
                let local = L.localLinkedNames(at: caret, in: text, hazards: hazards)
                if !same(local, full) {
                    XCTFail("caret \(caret) of \(String(reflecting: text as String)): local \(local), whole buffer \(String(describing: full))")
                    return
                }
                if case .unsure = local { unsure += 1 } else { decided += 1 }
                if full != nil, local != .unsure { linked += 1 }
                if full != nil, local == .unsure { unsureLinked += 1 }
            }
        }
        print("local lookup: \(decided) decided (\(linked) linked), \(unsure) unsure (\(unsureLinked) of them linked)")
        XCTAssertGreaterThan(linked, 2000, "the generated documents link often enough to mean something")
        // The fragments are dense in the cases it leaves to the scan (a `\`
        // ending a line, `K`, `é`, a backslash in a name); real text is not.
        XCTAssertLessThan(Double(unsureLinked), 0.25 * Double(linked + unsureLinked), "the local lookup decides most links")
    }

    /// The index followed edit by edit, then flushed, is the index of the
    /// edited text.
    func testTheHazardIndexFollowsEdits() {
        var rng = Rng(state: 7)
        for _ in 0 ..< 400 {
            let text = NSMutableString(string: document(&rng, parts: 30))
            var hazards = LaTeXLexHazards(scanning: text)
            for _ in 0 ..< 1 + rng.below(6) {
                let at = rng.below(text.length + 1)
                let length = min(text.length - at, rng.below(12))
                let insert = rng.below(3) == 0 ? "" : document(&rng, parts: 1 + rng.below(3))
                text.replaceCharacters(in: NSRange(location: at, length: length), with: insert)
                hazards.edit(NSRange(location: at, length: length), replacementLength: (insert as NSString).length)
                if rng.below(3) == 0 { hazards.flush(text) }
            }
            hazards.flush(text)
            XCTAssertEqual(hazards.positions, LaTeXLexHazards(scanning: text).positions, String(reflecting: text as String))
        }
    }

    /// A keystroke dirties a few units, not the buffer.
    func testAKeystrokeDirtiesItsNeighbourhood() {
        var hazards = LaTeXLexHazards(scanning: "x" as NSString)
        hazards.edit(NSRange(location: 1, length: 0), replacementLength: 1)
        XCTAssertLessThanOrEqual(hazards.dirtyLength, LaTeXLexHazards.maxLength)
        XCTAssertEqual(LaTeXLexHazards(unknownLength: 10).dirtyLength, 10)
    }

    /// A theorem in the middle of a 3 MB book: the whole-buffer scan lexes
    /// 3 M units; the local lookup reads its line and the partner's.
    @MainActor func testRenamingInTheMiddleOfABookReadsNearTheCaret() {
        let text = LinkedRenameLargeDocumentTests.book(bytes: 3_000_000) as NSString
        let hazards = LaTeXLexHazards(scanning: text)
        let half = NSRange(location: text.length / 2, length: text.length / 2)
        for (which, caretOffset) in [("\\begin{theorem}", 14), ("\\end{theorem}", 12), ("\\begin{equation}", 15), ("\\end{proof}", 10)] {
            let r = text.range(of: which, range: half)
            let caret = r.location + caretOffset
            let local = L.localLinkedNames(at: caret, in: text, hazards: hazards)
            guard case .linked = local else { return XCTFail("\(which): \(local)") }
            XCTAssertTrue(same(local, L.linkedNames(at: caret, in: text)), which)
            let work = L.lastLocalWork
            XCTAssertLessThan(work.lexed, 2_000, "\(which): units lexed")
            XCTAssertLessThan(work.searched, 20_000, "\(which): units searched")
        }
    }

    /// Verbatim blocks before the caret (and one around a would-be partner)
    /// are skipped exactly as the whole-buffer lexer skips them.
    func testVerbatimBodiesBeforeAndBetweenAreSkipped() {
        let text = """
        \\begin{verbatim}
        \\begin{a}
        \\end{verbatim}
        \\begin{a}
        \\begin{comment}\\end{a}
        \\end{comment} \\end{a}
        \\verb
        \\end{a}
        \\end{a}
        """ as NSString
        let hazards = LaTeXLexHazards(scanning: text)
        for caret in 0 ... text.length {
            let local = L.localLinkedNames(at: caret, in: text, hazards: hazards)
            XCTAssertTrue(same(local, L.linkedNames(at: caret, in: text)), "caret \(caret): \(local)")
        }
        let open = text.range(of: "\\begin{a}", range: NSRange(location: 30, length: text.length - 30)).location + 8
        guard case let .linked(_, partner, _) = L.localLinkedNames(at: open, in: text, hazards: hazards) else { return XCTFail() }
        XCTAssertEqual(text.substring(with: NSRange(location: partner.location - 5, length: 7)), "\\end{a}")
        XCTAssertEqual(partner.location, text.range(of: "\\end{comment} \\end{a}").location + 19)
    }

    func testADirtyIndexOrAnUnusualNameIsUnsure() {
        let text = "\\begin{a\\b}\n\\end{a\\b}\n\\begin{K}\\end{K}\n" as NSString
        XCTAssertEqual(L.localLinkedNames(at: 8, in: text, hazards: LaTeXLexHazards(unknownLength: text.length)), .unsure)
        let hazards = LaTeXLexHazards(scanning: text)
        XCTAssertEqual(L.localLinkedNames(at: 8, in: text, hazards: hazards), .unsure, "a backslash in the name")
        XCTAssertEqual(L.localLinkedNames(at: text.range(of: "{K}").location + 1, in: text, hazards: hazards), .unsure, "K: the Kelvin sign is the same name")
    }
}
