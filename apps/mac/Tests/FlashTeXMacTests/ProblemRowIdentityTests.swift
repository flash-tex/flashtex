import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// A Problems row acts on the occurrence it shows, in the latest result:
/// its Fix…, details and jump are that occurrence's, never the group's first
/// one, nor whatever another compile numbered the same.
@MainActor
final class ProblemRowIdentityTests: XCTestCase {
    /// Three misspelt commands with a fix each: lines 1, 2 and 3.
    static let text = "\\alpah one\n\\alpah two\n\\alpah three\n"

    static func misspelt(at start: Int, note: String? = nil, path: String = "main.tex") -> RuntimeV1.Diagnostic {
        .init(severity: .error, message: "unknown command \\alpah", source: .init(path: path, startByte: start, endByte: start + 6),
              recovery: nil, code: "unknown_command", suggestion: "\\alpha", notes: note.map { [$0] })
    }

    /// Every "\alpah" of `text`, as a compile of it reports them.
    static func rows(of text: String) -> [RuntimeV1.Diagnostic] {
        var out: [RuntimeV1.Diagnostic] = [], from = text.startIndex
        while let r = text.range(of: "\\alpah", range: from ..< text.endIndex) {
            out.append(misspelt(at: text.utf8.distance(from: text.startIndex, to: r.lowerBound)))
            from = r.upperBound
        }
        return out
    }

    /// A compile of the editor's text finished: its texts, then its rows (a DONE's order).
    private func compile(_ m: ShellModel) {
        m.setEngineV3CompiledDocuments(["main.tex": m.activeText])
        m.engineV3Diagnostics = Self.rows(of: m.activeText)
    }

    private func model(_ text: String = ProblemRowIdentityTests.text) -> ShellModel {
        let m = ShellModel()
        m.replaceProject(entryText: text)
        compile(m)
        return m
    }

    private func selectedLine(_ m: ShellModel) -> String? {
        guard let r = m.selection?.nsRange else { return nil }
        let text = m.activeText as NSString
        return text.substring(with: text.lineRange(for: r)).trimmingCharacters(in: .newlines)
    }

    // MARK: the occurrence shown (one result)

    /// Fix… on "3 of 3" previews line 3's fix.
    func testFixActsOnTheOccurrenceShown() throws {
        let m = model()
        let group = try XCTUnwrap(m.problems.groups.first)
        m.problemsPanel.selection = group.id
        m.problemsPanel.occurrence[group.id] = 2
        let row = DiagnosticRow(group: group, occurrences: m.problems.diagnostics, problems: m.problems, status: .ok, panel: m.problemsPanel)
        XCTAssertEqual(row.fixSlot.diagnostic.source?.startByte, 22, "the link shows for line 3's \\alpah")
        row.fixSlot.preview(in: m)
        let fix = try XCTUnwrap(m.quickFix)
        XCTAssertEqual(fix.grouped.byteRange.lowerBound, 22, "line 3's \\alpah, the one the row shows")
        m.applyQuickFix()
        XCTAssertEqual(m.pendingEdit?.nsRange.location, 22)
    }

    /// What VoiceOver reads is the shown occurrence too, whichever file it is in.
    func testTheRowSpeaksTheOccurrenceShown() {
        var unsourced = Self.misspelt(at: 0)
        unsourced.source = nil
        let diags = [Self.misspelt(at: 0), Self.misspelt(at: 4, path: "chapter.tex"), unsourced]
        let g = EditorDiagnostics.groups(of: diags, documentOrder: ["main.tex", "chapter.tex"])[0]
        func row(_ k: Int) -> String { EditorDiagnostics.rowAccessibility(g, occurrence: k, in: diags, status: .ok, texts: ["chapter.tex": "one\n\\alpah"]).label }
        XCTAssertTrue(row(1).hasSuffix("2 of 3, chapter.tex line 2"), row(1))
        XCTAssertTrue(row(2).hasSuffix("3 of 3, no source"), row(2))
    }

    // MARK: the latest result

    /// Two compiles within the list's half second: the list still shows the
    /// first one's rows. Line 1 was corrected, so the second result's first
    /// row is line 2, and a click on the listed line 1 must not go there.
    func testAJumpFromAListedProblemThatIsGoneGoesNowhere() throws {
        let m = model()
        let listed = m.problems, group = try XCTUnwrap(listed.groups.first)
        m.updateActiveText("\\alpha one\n\\alpah two\n\\alpah three\n")
        compile(m)
        XCTAssertTrue(m.problems === listed, "the list is behind the latest result")
        m.goToOccurrence(0, of: group, panel: m.problemsPanel)
        XCTAssertNil(m.selection, "went to \(selectedLine(m) ?? "")")
        XCTAssertEqual(m.navigationNote, ShellModel.problemGoneNote)
        XCTAssertTrue(m.problems === m.engineV3Problems, "the list shows the latest rows")
    }

    /// The same two compiles: the listed "3 of 3" is the latest "2 of 2".
    func testAJumpFollowsTheListedProblemToItsPlaceInTheLatestResult() throws {
        let m = model()
        let group = try XCTUnwrap(m.problems.groups.first)
        m.updateActiveText("\\alpha one\n\\alpah two\n\\alpah three\n")
        compile(m)
        m.goToOccurrence(2, of: group, panel: m.problemsPanel)
        XCTAssertEqual(selectedLine(m), "\\alpah three")
        XCTAssertEqual(m.problemsPanel.occurrence[group.id], 1)
        XCTAssertEqual(m.navigationNote?.hasPrefix("2 of 2: main.tex line 3"), true, m.navigationNote ?? "nil")
    }

    /// A letter typed on line 1 moves the problems below it, and no row looks
    /// different: the list is not published again (each key's compile rebuilt
    /// the visible rows, 37 ms the next key waited), and a click and Fix… on
    /// the old list still find the text where it is now. A new line is news.
    func testTypingThatMovesTheRowsLeavesTheListAndItsActions() throws {
        let m = ShellModel(), text = "word\n" + Self.text
        m.replaceProject(entryText: text)
        compile(m)
        let listed = m.problems, group = try XCTUnwrap(listed.groups.first), revision = m.problemsRevision
        func publish(_ text: String) {
            m.updateActiveText(text)
            m.setEngineV3CompiledDocuments(["main.tex": text])
            m.publishEngineV3Problems(ProblemsModel(diagnostics: Self.rows(of: text), texts: ["main.tex": text],
                                                    documentOrder: listed.documentOrder, last: m.engineV3Problems))
        }
        publish("words\n" + Self.text)
        publish("words w\n" + Self.text)
        m.showLatestProblems()
        XCTAssertTrue(m.problems === listed, "no row looks different")
        XCTAssertEqual(m.problemsRevision, revision)
        let slot = DiagnosticRow(group: group, occurrences: listed.diagnostics, problems: listed, status: .ok, panel: m.problemsPanel).fixSlot
        XCTAssertEqual(m.engineV3Problems.current(slot.occurrence, of: slot.group, in: slot.problems)?.source?.startByte, 8)
        m.goToOccurrence(1, of: group, panel: m.problemsPanel, in: listed)
        XCTAssertEqual(selectedLine(m), "\\alpah two")
        publish("words\nw\n" + Self.text)
        m.showLatestProblems()
        XCTAssertTrue(m.problems === m.engineV3Problems, "every row's line number changed")
    }

    /// Return and the row's own number follow the problem when the list changes.
    func testTheRowStaysOnItsOccurrenceWhenTheListChanges() throws {
        let m = model()
        let group = try XCTUnwrap(m.problems.groups.first)
        m.problemsPanel.selection = group.id
        m.problemsPanel.occurrence[group.id] = 1
        m.updateActiveText("\\alpah new\n" + Self.text)
        compile(m)
        m.goToSelectedOccurrence(panel: m.problemsPanel)
        XCTAssertEqual(selectedLine(m), "\\alpah two")
        XCTAssertEqual(m.problemsPanel.occurrence[group.id], 2)
        // Published on its own turn, without an action.
        m.updateActiveText("% note\n\\alpah two\n\\alpah three\n")
        compile(m)
        m.showLatestProblems()
        XCTAssertEqual(m.problemsPanel.occurrence[group.id], 0)
    }

    /// A long document's DONE sets its texts before its rows are made: until
    /// then the rows are the last compile's, and so are their offsets.
    func testBetweenADoneAndItsRowsNothingUsesTheOldOffsetsInTheNewText() throws {
        let m = model()
        let group = try XCTUnwrap(m.problems.groups.first)
        m.updateActiveText("% a line\n" + Self.text)
        m.setEngineV3CompiledDocuments(["main.tex": m.activeText]) // the DONE; its rows are still being made
        // The jump and the underlines are carried across the edit.
        m.goToOccurrence(1, of: group, panel: m.problemsPanel)
        XCTAssertEqual(selectedLine(m), "\\alpah two")
        XCTAssertEqual(m.editorMarks.map(\.nsRange.location), [9, 20, 31])
        // The caret where line 2's problem used to be: Tab must not edit there, nor Fix… preview it.
        m.caretUTF16 = 12
        XCTAssertNil(m.caretFix)
        m.previewQuickFix(diagnosticIndex: 1)
        XCTAssertNil(m.quickFix)
        // With its rows the fix is offered at the problem.
        m.engineV3Diagnostics = Self.rows(of: m.activeText)
        m.caretUTF16 = 22
        XCTAssertEqual(m.caretFix?.startByte, 20)
    }
}
