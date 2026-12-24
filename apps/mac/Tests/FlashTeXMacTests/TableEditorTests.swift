import AppKit
import HostedWindows
import SwiftUI
import XCTest
import FlashTeXEditorCore
import FlashTeXAccessibility
@testable import FlashTeXMac

/// Editor › Edit Table… (⌃⌘B, EditorTableEditor.swift): the sheet's state
/// over the active document — opening on the table around the caret or the
/// new-table form, cell drafts committed or refused, Apply as one pending
/// edit that changes only what changed (one undo step in the editor), the
/// refusals, and the command's wiring. What the grid can do to a table is
/// tested in EditorCoreTableTests.
@MainActor
final class TableEditorTests: XCTestCase {
    typealias P = TableEditorState.Position

    private let doc = """
    \\documentclass{article}
    \\usepackage{booktabs}
    \\begin{document}
    Before.
    \\begin{tabular}{lc} % keep me
      \\toprule
      a & b \\\\
      \\multicolumn{2}{c}{wide} \\\\[2pt]
      c & d \\\\
      \\bottomrule
    \\end{tabular}
    After.
    \\end{document}

    """

    private func model(_ text: String, caretAt needle: String) -> ShellModel {
        let m = ShellModel()
        m.updateActiveText(text)
        m.caretUTF16 = (text as NSString).range(of: needle).location
        return m
    }

    /// The active text with the pending edit applied (grouped or single).
    private func applied(_ m: ShellModel) throws -> String {
        let edit = try XCTUnwrap(m.pendingEdit)
        var ns = m.activeText as NSString
        if edit.groupedEdits.isEmpty {
            ns = ns.replacingCharacters(in: edit.nsRange, with: edit.text) as NSString
        } else {
            for e in edit.groupedEdits.sorted(by: { $0.range.location > $1.range.location }) {
                ns = ns.replacingCharacters(in: e.range, with: e.replacement) as NSString
            }
        }
        return ns as String
    }

    func testOpensOnTheTableAndAppliesOnlyTheChangedCell() throws {
        let m = model(doc, caretAt: "c & d")
        m.presentTableEditor()
        let state = m.tableEditor
        XCTAssertTrue(state.shown)
        XCTAssertEqual(state.mode, .edit)
        let t = try XCTUnwrap(state.table)
        XCTAssertEqual(t.rows.map { $0.cells.map(\.text) }, [["a", "b"], ["wide"], ["c", "d"]])
        XCTAssertEqual(t.rows[1].cells[0].span, 2, "a \\multicolumn spans its columns")
        state.setDraft("\\textbf{C}", at: P(row: 2, column: 0))
        m.applyTableEditor()
        XCTAssertFalse(state.shown)
        let edit = try XCTUnwrap(m.pendingEdit)
        XCTAssertEqual(edit.text, "\\textbf{C}", "only the cell's text is replaced")
        XCTAssertEqual(edit.actionName, "Edit Table")
        XCTAssertEqual(try applied(m), doc.replacingOccurrences(of: "  c & d", with: "  \\textbf{C} & d"))
    }

    func testNoChangeAppliesNothing() {
        let m = model(doc, caretAt: "a & b")
        m.presentTableEditor()
        m.applyTableEditor()
        XCTAssertNil(m.pendingEdit)
        XCTAssertFalse(m.tableEditor.shown)
        XCTAssertEqual(m.navigationNote, "The table is unchanged.")
    }

    func testRowsColumnsAndRulesThroughTheState() throws {
        let m = model(doc, caretAt: "a & b")
        m.presentTableEditor()
        let state = m.tableEditor
        state.current = P(row: 0, column: 0)
        state.insertRowBelow()
        XCTAssertEqual(state.current, P(row: 1, column: 0))
        state.setDraft("x", at: P(row: 1, column: 0))
        state.step(forward: true)
        XCTAssertEqual(state.current, P(row: 1, column: 1), "Tab commits and moves right")
        XCTAssertEqual(state.table?.rows[1].cells.map(\.text), ["x", ""])
        state.deleteColumn()
        XCTAssertTrue(state.problem, "a \\multicolumn runs through column 2")
        XCTAssertEqual(state.announcements.last, state.status)
        state.setRule(below: true, on: true)
        XCTAssertFalse(state.problem, state.status ?? "")
        XCTAssertTrue(try XCTUnwrap(state.table).source.contains("x & \\\\\n  \\midrule"), state.table?.source ?? "")
        state.undo(); state.undo(); state.undo() // the rule, the cell, the row (the refusal is no step)
        XCTAssertFalse(state.canUndo)
        XCTAssertEqual(state.table?.source, state.session?.original.source)
        m.applyTableEditor()
        XCTAssertNil(m.pendingEdit)
    }

    func testTypedTextIsCheckedAndKeptWhenRefused() {
        let m = model(doc, caretAt: "a & b")
        m.presentTableEditor()
        let state = m.tableEditor
        state.setDraft("x & y", at: P(row: 0, column: 0))
        XCTAssertFalse(state.commit(P(row: 0, column: 0)))
        XCTAssertTrue(state.problem)
        XCTAssertTrue(state.status?.contains("&") == true, state.status ?? "")
        XCTAssertEqual(state.text(at: P(row: 0, column: 0)), "x & y", "the typed text stays in the field")
        m.applyTableEditor()
        XCTAssertNil(m.pendingEdit, "Apply refuses while a cell is refused")
        XCTAssertTrue(state.shown)
    }

    func testPasteEscapesPlainText() throws {
        let m = model(doc, caretAt: "a & b")
        m.presentTableEditor()
        m.tableEditor.current = P(row: 1, column: 0)
        let board = NSPasteboard(name: NSPasteboard.Name("flashtex.table.test.\(UUID().uuidString)"))
        board.clearContents()
        board.setString("50%\t$3\nq_1\tr", forType: .string)
        m.tableEditor.pasteCells(from: board)
        XCTAssertTrue(m.tableEditor.problem, "row 2 is a \\multicolumn: pasting over it is refused")
        XCTAssertEqual(m.tableEditor.table?.source, m.tableEditor.session?.original.source)
        m.tableEditor.current = P(row: 2, column: 0)
        m.tableEditor.pasteCells(from: board)
        XCTAssertFalse(m.tableEditor.problem, m.tableEditor.status ?? "")
        XCTAssertEqual(m.tableEditor.table?.rows.map { $0.cells.map(\.text) }, [["a", "b"], ["wide"], ["50\\%", "\\$3"], ["q\\_1", "r"]])
        board.releaseGlobally()
    }

    func testTableChangedInTheEditorIsNotOverwritten() {
        let m = model(doc, caretAt: "a & b")
        m.presentTableEditor()
        m.tableEditor.setDraft("A", at: P(row: 0, column: 0))
        m.updateActiveText(doc.replacingOccurrences(of: "c & d", with: "c & e"))
        m.applyTableEditor()
        XCTAssertNil(m.pendingEdit)
        XCTAssertTrue(m.tableEditor.status?.contains("changed in the editor") == true, m.tableEditor.status ?? "")
    }

    func testNoTableInsertsANewOneWithItsPackage() throws {
        let plain = "\\documentclass{article}\n\\begin{document}\nText.\n\\end{document}\n"
        let m = model(plain, caretAt: "\n\\end{document}")
        m.presentTableEditor()
        let state = m.tableEditor
        XCTAssertEqual(state.mode, .create)
        XCTAssertEqual(state.ruleStyles, [.hline, .booktabs], "booktabs offered: this root document can load it")
        XCTAssertEqual(state.missingPackages, ["booktabs", "tabularx"])
        state.newTable = LaTeXTable.NewTable(rows: 2, columns: 2, environment: "tabular", alignment: "c", rules: .booktabs)
        m.applyTableEditor()
        let edit = try XCTUnwrap(m.pendingEdit)
        XCTAssertEqual(edit.groupedEdits.count, 2, "the table and \\usepackage{booktabs}: one undo step")
        let u = EditorPreferences.shared.indentString
        XCTAssertEqual(try applied(m), "\\documentclass{article}\n\\usepackage{booktabs}\n\\begin{document}\nText.\n\\begin{tabular}{cc}\n"
                       + "\(u)\\toprule\n\(u)& \\\\\n\(u)\\midrule\n\(u)& \\\\\n\(u)\\bottomrule\n\\end{tabular}\n\\end{document}\n")
    }

    func testAnIncludedFileIsOfferedOnlyWhatTheRootLoads() {
        let m = model("Some text.\n", caretAt: "text")
        m.presentTableEditor()
        XCTAssertEqual(m.tableEditor.mode, .create)
        XCTAssertEqual(m.tableEditor.ruleStyles, [.hline], "no \\documentclass here to add booktabs to")
        XCTAssertEqual(m.tableEditor.environments, ["tabular"])
    }

    func testRefusals() {
        XCTAssertNil(TableEditorState.editRefusal(readOnlyNote: nil, liveShareViewer: false))
        XCTAssertEqual(TableEditorState.editRefusal(readOnlyNote: nil, liveShareViewer: true), "A Live Share viewer cannot edit this document.")
        XCTAssertTrue(TableEditorState.editRefusal(readOnlyNote: "lab.sty comes from /x — shown read-only", liveShareViewer: false)?.contains("read-only") == true)
        let m = model("\\begin{document}\n\\begin{tabular}{\\cols}\na & b\\\\\n\\end{document}", caretAt: "a & b")
        m.presentTableEditor()
        XCTAssertFalse(m.tableEditor.shown)
        XCTAssertEqual(m.navigationNote, "\\begin{tabular} has no \\end{tabular}.")
    }

    func testCommandIsInTheMenuTableAndPalette() {
        XCTAssertTrue(CommandPaletteModel.isRunnable(.editTable))
        XCTAssertEqual(AccessibilityCommand.editTable.entry.menu, "Editor")
        XCTAssertEqual(AccessibilityCommand.editTable.entry.menuItem, "Edit Table…")
        XCTAssertEqual(AccessibilityCommand.editTable.entry.shortcuts, ["⌃⌘B"])
        XCTAssertEqual(CommandPaletteModel.rows(matching: "edit table").first?.id, .editTable)
        XCTAssertEqual(CommandPaletteModel.rows(matching: "⌃⌘B").first?.id, .editTable)
    }

    // MARK: hosted editor

    struct Host: View {
        var model: ShellModel
        var body: some View {
            SourceEditorView(text: Binding(get: { model.activeText }, set: { model.updateActiveText($0) }),
                             selection: model.selection, pendingEdit: model.pendingEdit,
                             onCaretChange: { model.caretUTF16 = $0 },
                             onSelectionChange: { model.caretLengthUTF16 = $0.length },
                             onEditApplied: { model.editApplied($0, newText: $1) })
        }
    }

    func testApplyIsOneUndoStepInTheEditor() async throws {
        HostedWindowSupport.prepare()
        let m = ShellModel()
        m.updateActiveText(doc)
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: Host(model: m))
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        var found: NSTextView?
        let deadline = Date().addingTimeInterval(10)
        while Date() < deadline, found == nil {
            found = TypingBenchDriver.findTextView(in: [window.contentView!])
            if found == nil { try await Task.sleep(nanoseconds: 10_000_000) }
        }
        let tv = try XCTUnwrap(found)
        XCTAssertTrue(window.makeFirstResponder(tv))
        try await Task.sleep(nanoseconds: 50_000_000)
        m.caretUTF16 = (doc as NSString).range(of: "a & b").location
        m.presentTableEditor()
        m.tableEditor.current = P(row: 0, column: 0)
        m.tableEditor.insertRowAbove()
        m.tableEditor.setDraft("head", at: P(row: 0, column: 0))
        m.applyTableEditor()
        let until = Date().addingTimeInterval(3)
        while Date() < until, m.pendingEdit != nil { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(tv.string, doc.replacingOccurrences(of: "  \\toprule\n", with: "  \\toprule\n  head & \\\\\n"))
        XCTAssertEqual(m.activeText, tv.string)
        XCTAssertEqual(tv.undoManager?.undoActionName, "Edit Table")
        tv.undoManager?.undo()
        XCTAssertEqual(tv.string, doc)
    }
}
