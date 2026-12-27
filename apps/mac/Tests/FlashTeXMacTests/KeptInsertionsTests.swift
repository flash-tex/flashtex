import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// Where an insertion the ledger kept goes in the text as it is now (#3204).
final class KeptInsertionsTests: XCTestCase {
    private func tx(_ id: String, _ text: String, at start: Int, removing removed: String = "", in before: String) -> (EditLedgerV1.AppliedTransaction, String) {
        let after = String(decoding: Array(before.utf8)[..<start] + Array(text.utf8) + Array(before.utf8)[(start + removed.utf8.count)...], as: UTF8.self)
        let edit = TransferV1.CaptureEdit(captureId: id, editId: "capture-\(id)", projectId: "p", path: "main.tex", expectedRevision: 1, startByte: start,
                                          endByte: start + removed.utf8.count, removedText: removed, replacement: text, documentBeforeSha256: SourceDigest.sha256Hex(before))
        return (.init(edit: edit, receipt: .init(captureId: id, editId: "capture-\(id)", newRevision: 2),
                      documentBefore: .init(projectId: "p", path: "main.tex", revision: 1, text: before),
                      documentAfterSha256: SourceDigest.sha256Hex(after), confirmed: false), after)
    }

    private let before = "Une idée, là.\nFin.\n" // byte 10 is after "idée,"

    func testItGoesInAtItsPlaceWhereverTheTypingWas() {
        let (t, ledger) = tx("a", "$x$", at: 10, in: before)
        XCTAssertEqual(ledger, "Une idée,$x$ là.\nFin.\n")
        for (now, want) in [(before, ledger),
                            ("Voilà. " + before, "Voilà. " + ledger),
                            (before + "Après.\n", ledger + "Après.\n"),
                            ("Une idée,!! là.\nFin.\n", "Une idée,!!$x$ là.\nFin.\n"), // typed exactly there: after it
                            (ledger, ledger), (ledger + "Après.\n", ledger + "Après.\n"), ("É " + ledger, "É " + ledger)] {
            let out = KeptInsertions.place([t], ledger: ledger, in: now)
            XCTAssertEqual(out.text, want, now)
            XCTAssertTrue(out.lost.isEmpty, now)
        }
    }

    func testItIsLostWhenItsPlaceIsGone() {
        let (t, ledger) = tx("a", "$x$", at: 10, removing: " là", in: before)
        for now in ["Une chose.\n", "", "Une idée, l’autre.\nFin.\n"] {
            let out = KeptInsertions.place([t], ledger: ledger, in: now)
            XCTAssertEqual(out.text, now)
            XCTAssertEqual(out.lost, [t.edit], now)
        }
    }

    func testSeveralGoInTogetherAndOneTypedAfterIsStillFound() {
        let (a, one) = tx("a", "[a]", at: 10, in: before)
        let (b, two) = tx("b", "[b]", at: 3, in: one)
        XCTAssertEqual(KeptInsertions.place([a, b], ledger: two, in: before + "Après.\n").text, two + "Après.\n")
        XCTAssertEqual(KeptInsertions.place([a, b], ledger: two, in: one).text, two, "only the one that is missing")
        // The ledger's text went on after the insertion.
        XCTAssertEqual(KeptInsertions.place([a], ledger: one + "Plus.\n", in: before).text, one)
    }
}
