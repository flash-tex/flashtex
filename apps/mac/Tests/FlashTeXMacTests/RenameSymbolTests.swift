import AppKit
import SwiftUI
import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// Rename Symbol (labels and user commands), Go to Definition and the
/// definition peek (lane mac-editor-dx-3, EditorNavigation.swift).
@MainActor
final class RenameSymbolTests: XCTestCase {
    typealias EN = EditorNavigation

    func testSymbolUnderCaretIsALabelKeyOrACommand() {
        let s = "\\label{eq:a} \\ref{eq:a, eq:b} \\foo \\foobar \\begin{x}" as NSString
        XCTAssertEqual(EN.symbol(at: 9, in: s), .label("eq:a"))
        XCTAssertEqual(EN.symbol(at: 11, in: s), .label("eq:a"), "right after the key")
        XCTAssertEqual(EN.symbol(at: 25, in: s), .label("eq:b"), "the second key of a comma list")
        XCTAssertEqual(EN.symbol(at: 0, in: s), .command("label"), "on the command name itself")
        XCTAssertEqual(EN.symbol(at: 32, in: s), .command("foo"))
        XCTAssertEqual(EN.symbol(at: 38, in: s), .command("foobar"))
        XCTAssertNil(EN.symbol(at: 48, in: s), "\\begin/\\end are not renamed here")
        XCTAssertNil(EN.symbol(at: s.length, in: s))
    }

    func testOccurrencesAreWordBoundaryAwareAndSkipCommentsAndVerbatim() {
        let s = "\\newcommand{\\foo}{x}\n\\foo \\foobar \\foo* {\\foo}\n% \\foo in a comment\n\\begin{verbatim}\\foo\\end{verbatim}\n\\verb|\\foo| \\foo" as NSString
        let ranges = EN.occurrences(of: .command("foo"), in: s)
        XCTAssertEqual(ranges.map(\.location), [12, 21, 34, 41, 114])
        XCTAssertTrue(ranges.allSatisfy { $0.length == 4 })
        let labels = "\\label{a} \\ref{a} \\ref{ab} \\eqref{ b , a } \\cref{a,b} % \\ref{a}\n\\pageref{a}" as NSString
        let keys = EN.occurrences(of: .label("a"), in: labels)
        XCTAssertEqual(keys.map(\.location), [7, 15, 39, 49, 73])
        XCTAssertEqual(keys.map(\.length), [1, 1, 1, 1, 1])
    }

    func testRenamePlanGroupsIntoOneEditPerDocumentAndAppliesExactly() throws {
        let main = "\\newcommand{\\R}{\\mathbb{R}}\n$\\R^n$ and \\Rn and \\R"
        let ch = "\\R is real; \\ref{eq:1}"
        let plan = try XCTUnwrap(EN.renamePlan(.command("R"), to: "Reals", in: [("main.tex", main), ("ch.tex", ch)]))
        XCTAssertEqual(plan.summary, "4 occurrences in 2 files")
        XCTAssertEqual(plan.documents.map(\.path), ["main.tex", "ch.tex"])
        guard plan.documents.count == 2 else { return XCTFail("expected two documents, got \(plan.documents.count)") }
        XCTAssertEqual(plan.documents[0].ranges.count, 3)
        let g = try XCTUnwrap(plan.documents[0].grouped(in: main as NSString))
        XCTAssertEqual(g.range, NSRange(location: 12, length: main.utf16.count - 12))
        XCTAssertEqual(plan.documents[0].applied(to: main as NSString), "\\newcommand{\\Reals}{\\mathbb{R}}\n$\\Reals^n$ and \\Rn and \\Reals")
        XCTAssertEqual(plan.documents[1].applied(to: ch as NSString), "\\Reals is real; \\ref{eq:1}")
        // Labels: the key everywhere, never the command names.
        let lp = try XCTUnwrap(EN.renamePlan(.label("eq:1"), to: "eq:main", in: [("ch.tex", ch)]))
        guard let lpFirst = lp.documents.first else { return XCTFail("expected one label-rename document") }
        XCTAssertEqual(lpFirst.applied(to: ch as NSString), "\\R is real; \\ref{eq:main}")
        XCTAssertNil(EN.renamePlan(.label("nope"), to: "x", in: [("ch.tex", ch)]))
        // Name rules.
        XCTAssertEqual(EN.nameProblem("", for: .label("a")), "the new key is empty")
        XCTAssertEqual(EN.nameProblem("a b", for: .label("a")), "the new key contains “whitespace”")
        XCTAssertEqual(EN.nameProblem("f2", for: .command("f")), "a command name is letters only (\\f2 is not)")
        XCTAssertNil(EN.nameProblem("\\Reals", for: .command("R")))
    }

    func testDefinitionsCoverNewcommandDefLetOperatorAndEnvironments() {
        let s = """
        \\newcommand{\\R}{\\mathbb{R}}
        \\renewcommand*\\vec[1]{\\mathbf{#1}}
        \\def\\eps#1{\\varepsilon_{#1}}
        \\DeclareMathOperator{\\Tr}{Tr}
        \\let\\oldsection=\\section
        \\newenvironment{thm}[1]{\\begin{proof}[#1]}{\\end{proof}}
        \\newtheorem{lemma}{Lemma}
        \\NewDocumentCommand{\\pair}{m m}{(#1, #2)}
        """ as NSString
        let defs = EN.definitions(in: s)
        XCTAssertEqual(defs.map(\.name), ["R", "vec", "eps", "Tr", "oldsection", "thm", "lemma", "pair"])
        XCTAssertEqual(defs.map(\.line), [1, 2, 3, 4, 5, 6, 7, 8])
        guard defs.count == 8 else { return XCTFail("expected eight definitions, got \(defs.count)") }
        XCTAssertEqual(defs[0].body, "\\mathbb{R}")
        XCTAssertEqual(defs[1].body, "\\mathbf{#1}")
        XCTAssertEqual(defs[2].body, "\\varepsilon_{#1}")
        XCTAssertEqual(defs[3].body, "Tr")
        XCTAssertEqual(defs[4].body, "\\section")
        XCTAssertEqual(defs[5].body, "\\begin{proof}[#1]"); XCTAssertTrue(defs[5].isEnvironment)
        XCTAssertEqual(defs[6].body, "Lemma"); XCTAssertTrue(defs[6].isEnvironment)
        XCTAssertEqual(defs[7].body, "(#1, #2)")
        XCTAssertEqual(defs[0].range, NSRange(location: 0, length: 27))
        XCTAssertEqual(defs[0].summary, "\\newcommand{\\R}{\\mathbb{R}}")
        XCTAssertEqual(defs[5].summary, "\\newenvironment{thm}{\\begin{proof}[#1]}")
        XCTAssertEqual(EN.definition(of: "thm", in: s)?.name, nil, "an environment is not a command")
        XCTAssertEqual(EN.definition(of: "thm", in: s, environment: true)?.line, 6)
        XCTAssertNil(EN.definition(of: "section", in: s))
    }

    // MARK: model

    private func model(main: String, ch: String? = nil) -> ShellModel {
        let m = ShellModel()
        m.documents = [.init(path: "main.tex", text: main)] + (ch.map { [RuntimeV1.Document(path: "ch.tex", text: $0)] } ?? [])
        m.activePath = "main.tex"
        return m
    }

    func testRenameCommandPlansAndAppliesWithoutTheHelper() async {
        let m = model(main: "\\newcommand{\\R}{\\mathbb{R}}\n$\\R$", ch: "\\R and \\Rn")
        m.caretUTF16 = 30 // on `\R` in the body
        m.presentRenameSymbol()
        XCTAssertTrue(m.editorNavigation.renameShown)
        XCTAssertEqual(m.editorNavigation.renameSymbol, .command("R"))
        XCTAssertEqual(m.editorNavigation.renameNewName, "R")
        await m.planRenameSymbol()
        XCTAssertEqual(m.editorNavigation.renameStatus, "The new name is the current name.")
        m.editorNavigation.renameNewName = "Rn"
        await m.planRenameSymbol()
        XCTAssertEqual(m.editorNavigation.renameStatus, "Refused: \\Rn already exists in the project.")
        XCTAssertNil(m.editorNavigation.renamePlan)
        m.editorNavigation.renameNewName = "\\Reals"
        await m.planRenameSymbol()
        XCTAssertEqual(m.editorNavigation.renamePlan?.summary, "3 occurrences in 2 files")
        XCTAssertTrue(m.editorNavigation.renameStatus.hasPrefix("Proposal: 3 occurrences in 2 files — one undoable edit per open document"))
        await m.applyRenameSymbol()
        XCTAssertEqual(m.activeText, "\\newcommand{\\Reals}{\\mathbb{R}}\n$\\Reals$")
        XCTAssertEqual(m.documents[1].text, "\\Reals and \\Rn")
        XCTAssertFalse(m.editorNavigation.renameShown)
        XCTAssertEqual(m.editorNavigation.renamesApplied, ["Rename \\R to Reals: 3"])
        XCTAssertEqual(m.navigationNote, "Rename \\R to Reals: 2 of 2 files changed (⌘Z undoes it in each one).")
    }

    /// Esc while Apply reads the project again: nothing is renamed.
    func testClosingTheSheetDuringApplyRenamesNothing() async {
        let main = "\\newcommand{\\R}{\\mathbb{R}}\n$\\R$"
        let m = model(main: main, ch: "\\R and \\Rn")
        m.caretUTF16 = 30
        m.presentRenameSymbol()
        m.editorNavigation.renameNewName = "\\Reals"
        await m.planRenameSymbol()
        XCTAssertNotNil(m.editorNavigation.renamePlan)
        let apply = Task { await m.applyRenameSymbol() }
        while !m.editorNavigation.renameApplying { await Task.yield() }
        m.editorNavigation.renameShown = false
        await apply.value
        XCTAssertEqual(m.activeText, main)
        XCTAssertEqual(m.documents[1].text, "\\R and \\Rn")
        XCTAssertEqual(m.editorNavigation.renamesApplied, [])
        // The next Apply, with the sheet open again, renames.
        m.editorNavigation.renameShown = true
        await m.planRenameSymbol()
        await m.applyRenameSymbol()
        XCTAssertEqual(m.documents[1].text, "\\Reals and \\Rn")
    }

    func testRenameLabelAcrossDocumentsAndRefusals() async {
        let m = model(main: "\\section{A}\\label{sec:a}\nSee \\ref{sec:a}.", ch: "\\autoref{sec:a} \\cref{sec:a,sec:b}")
        m.caretUTF16 = 20
        m.presentRenameSymbol()
        XCTAssertEqual(m.editorNavigation.renameSymbol, .label("sec:a"))
        m.editorNavigation.renameNewName = "sec:intro"
        await m.planRenameSymbol()
        XCTAssertEqual(m.editorNavigation.renamePlan?.summary, "4 occurrences in 2 files")
        await m.applyRenameSymbol()
        XCTAssertEqual(m.activeText, "\\section{A}\\label{sec:intro}\nSee \\ref{sec:intro}.")
        XCTAssertEqual(m.documents[1].text, "\\autoref{sec:intro} \\cref{sec:intro,sec:b}")
        // Not on a symbol / a built-in command: refused with a note, no sheet.
        m.caretUTF16 = 9 // inside "A"
        m.presentRenameSymbol()
        XCTAssertFalse(m.editorNavigation.renameShown)
        XCTAssertEqual(m.navigationNote, "The caret is not on a \\label/\\ref key, a citation key or a command.")
        m.caretUTF16 = 2 // \section
        m.presentRenameSymbol()
        XCTAssertEqual(m.navigationNote, "\\section has no \\newcommand/\\def definition in the project; only user-defined commands are renamed.")
    }

    /// #2696: a label renamed with only some chapters open renames the
    /// unopened chapters' `\ref`s too (they open as tabs); renaming the
    /// open tabs alone left every other `\ref` undefined.
    func testRenameLabelCoversUnopenedFilesOfTheIncludeTree() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("rename-tree-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let files = [
            "main.tex": "\\documentclass{book}\n\\begin{document}\n\\include{ch1}\n\\include{ch2}\n\\include{ch3}\n\\end{document}\n",
            "ch1.tex": "\\chapter{Intro}\nChapter~\\ref{ch:pages}.\n",
            "ch2.tex": "\\chapter{Pages}\\label{ch:pages}\nText.\n",
            "ch3.tex": "\\chapter{End}\nSee Chapter~\\ref{ch:pages} and \\ref{ch:other}.\n",
        ]
        for (name, text) in files { try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        _ = await m.project.openDocument("ch2.tex")
        m.activePath = "ch2.tex"
        XCTAssertEqual(Set(m.documents.map(\.path)), ["main.tex", "ch2.tex"])
        m.caretUTF16 = (m.activeText as NSString).range(of: "ch:pages").location + 3
        m.presentRenameSymbol()
        XCTAssertEqual(m.editorNavigation.renameSymbol, .label("ch:pages"))
        m.editorNavigation.renameNewName = "ch:other"
        await m.planRenameSymbol()
        XCTAssertEqual(m.editorNavigation.renameStatus, "Refused: ch:other already exists in the project.", "an unopened file's key collides too")
        m.editorNavigation.renameNewName = "ch:paging"
        await m.planRenameSymbol()
        let plan = try XCTUnwrap(m.editorNavigation.renamePlan)
        XCTAssertEqual(plan.summary, "3 occurrences in 3 files")
        XCTAssertEqual(plan.unopened, ["ch1.tex", "ch3.tex"])
        XCTAssertTrue(m.editorNavigation.renameStatus.contains("2 of the files are not open and will open as tabs (ch1.tex, ch3.tex)"), m.editorNavigation.renameStatus)
        await m.applyRenameSymbol()
        let text = { (p: String) in m.documents.first { $0.path == p }?.text }
        XCTAssertEqual(text("ch1.tex"), "\\chapter{Intro}\nChapter~\\ref{ch:paging}.\n")
        XCTAssertEqual(text("ch3.tex"), "\\chapter{End}\nSee Chapter~\\ref{ch:paging} and \\ref{ch:other}.\n")
        XCTAssertEqual(m.activePath, "ch2.tex", "the edited document stays active")
        XCTAssertTrue(m.activeText.contains("{ch:paging}") && !m.activeText.contains("{ch:pages}"), m.activeText)
        XCTAssertEqual(m.navigationNote, "Rename ch:pages to ch:paging: 3 of 3 files changed (⌘Z undoes it in each one).")
    }

    /// Plan, change the name, Apply: the earlier name was written. A plan is
    /// for the name it was made with.
    func testChangingTheNameAfterPlanDropsThePlan() async {
        let main = "\\section{A}\\label{sec:a}\nSee \\ref{sec:a}."
        let m = model(main: main, ch: "\\ref{sec:a}")
        m.caretUTF16 = 20
        m.presentRenameSymbol()
        m.editorNavigation.renameNewName = "sec:first"
        await m.planRenameSymbol()
        XCTAssertNotNil(m.editorNavigation.renamePlan)
        m.editorNavigation.renameNewName = "sec:second"
        XCTAssertNil(m.editorNavigation.renamePlan, "Apply is disabled until the new name is planned")
        XCTAssertEqual(m.editorNavigation.renameStatus, "The name changed: plan again.")
        await m.applyRenameSymbol()
        XCTAssertNil(m.pendingEdit)
        XCTAssertEqual(m.documents.map(\.text), [main, "\\ref{sec:a}"], "nothing is written")
        await m.planRenameSymbol()
        await m.applyRenameSymbol()
        XCTAssertEqual(m.documents[1].text, "\\ref{sec:second}")
    }

    /// Planning reads and scans every chapter of the project: the main
    /// thread goes on meanwhile, and a name typed then drops the plan made
    /// for the earlier one. Two clicks on Apply rename once.
    func testPlanningLeavesTheMainThreadFree() async {
        let m = model(main: "\\section{A}\\label{sec:a}", ch: "\\ref{sec:a}")
        m.caretUTF16 = 20
        m.presentRenameSymbol()
        m.editorNavigation.renameNewName = "sec:first"
        let planning = Task { await m.planRenameSymbol() }
        await Task.yield()
        XCTAssertNil(m.editorNavigation.renamePlan, "the plan was made before the main thread went on")
        m.editorNavigation.renameNewName = "sec:second"
        await planning.value
        XCTAssertNil(m.editorNavigation.renamePlan, "a plan for a name no longer in the field")
        await m.planRenameSymbol()
        let clicks = (0 ..< 2).map { _ in Task { await m.applyRenameSymbol() } }
        for click in clicks { await click.value }
        XCTAssertEqual(m.documents[1].text, "\\ref{sec:second}")
        XCTAssertEqual(m.navigationNote, "Rename sec:a to sec:second: 2 of 2 files changed (⌘Z undoes it in each one).")
    }

    /// The project's text changed after Plan (Live Share, a file on disk):
    /// Apply shows the new plan and writes nothing until it is applied.
    func testApplyAfterTheTextChangedShowsTheNewPlanFirst() async {
        let m = model(main: "\\section{A}\\label{sec:a}", ch: "\\ref{sec:a}")
        m.caretUTF16 = 20
        m.presentRenameSymbol()
        m.editorNavigation.renameNewName = "sec:b"
        await m.planRenameSymbol()
        let changed = "Longer text first \\ref{sec:a} and \\ref{sec:a}"
        m.documents[1].text = changed
        await m.applyRenameSymbol()
        XCTAssertNil(m.pendingEdit)
        XCTAssertEqual(m.documents[1].text, changed, "nothing is written")
        XCTAssertTrue(m.editorNavigation.renameShown)
        XCTAssertEqual(m.editorNavigation.renamePlan?.summary, "3 occurrences in 2 files")
        XCTAssertTrue(m.editorNavigation.renameStatus.hasPrefix("The project changed since the plan"), m.editorNavigation.renameStatus)
        await m.applyRenameSymbol()
        XCTAssertEqual(m.documents[1].text, "Longer text first \\ref{sec:b} and \\ref{sec:b}")
    }

    /// #2741: Go to Definition and Go to Symbol search the include tree's
    /// files that are not open (a macro in `macros.tex`, a label in an
    /// unopened chapter) and open the file as a tab.
    func testGoToDefinitionAndSymbolFindUnopenedFilesOfTheIncludeTree() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("goto-tree-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root.appendingPathComponent("book"), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let files = [
            "main.tex": "\\documentclass{book}\n\\input{book/includes}\n\\begin{document}\n\\include{book/q}\n\\include{book/sets}\n\\end{document}\n",
            "book/includes.tex": "\\input{book/theorems}\n",
            "book/theorems.tex": "% theorems\n\\newcommand{\\hint}[2]{#2}\n\\newenvironment{cq}{}{}\n",
            "book/q.tex": "\\chapter{Q}\n\\hint{x}{y} \\begin{cq}z\\end{cq}\n",
            "book/sets.tex": "\\chapter{Sets}\nText.\n\\label{defIntersection}\n",
        ]
        for (name, text) in files { try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        _ = await m.project.openDocument("book/q.tex")
        m.activePath = "book/q.tex"
        XCTAssertEqual(Set(m.documents.map(\.path)), ["main.tex", "book/q.tex"])
        func settle(_ what: String, _ cond: () -> Bool) async {
            for _ in 0 ..< 200 where !cond() { try? await Task.sleep(nanoseconds: 10_000_000) }
            XCTAssertTrue(cond(), what)
        }

        m.caretUTF16 = (m.activeText as NSString).range(of: "\\hint").location + 2
        m.goToDefinition()
        await settle("theorems.tex opened") { m.activePath == "book/theorems.tex" }
        let def = (m.activeText as NSString).range(of: "\\newcommand{\\hint}")
        XCTAssertEqual(m.selection?.path, "book/theorems.tex")
        XCTAssertEqual(m.selection?.nsRange.location, def.location)
        XCTAssertEqual(m.navigationNote, "Definition: \\newcommand{\\hint}{#2} at line 2.")

        m.activePath = "book/q.tex"
        m.caretUTF16 = (m.activeText as NSString).range(of: "{cq}").location + 2
        m.goToDefinition()
        await settle("the environment's definition") { m.activePath == "book/theorems.tex" && m.selection?.nsRange.location == (m.activeText as NSString).range(of: "\\newenvironment{cq}").location }

        let hits = m.symbolPickerEntries(query: "defIntersection")
        XCTAssertEqual(hits.first?.path, "book/sets.tex")
        let scanned = await m.symbolPickerOutlinesOffMain().map(\.path)
        XCTAssertEqual(scanned.count, 5)
        XCTAssertEqual(Set(scanned), ["main.tex", "book/includes.tex", "book/theorems.tex", "book/q.tex", "book/sets.tex"], "the open documents and the rest of the tree, once each")
        m.goToSymbol(try XCTUnwrap(hits.first))
        await settle("sets.tex opened") { m.activePath == "book/sets.tex" }
        XCTAssertEqual(m.selection?.nsRange.location, (m.activeText as NSString).range(of: "\\label{defIntersection}").location)
    }

    func testGoToDefinitionSelectsAcrossOpenDocuments() {
        let m = model(main: "\\input{ch}\n$\\R$ \\begin{thm}x\\end{thm}", ch: "\\newcommand{\\R}{\\mathbb{R}}\n\\newenvironment{thm}{}{}")
        m.caretUTF16 = 13 // on \R
        m.goToDefinition()
        XCTAssertEqual(m.activePath, "ch.tex")
        XCTAssertEqual(m.selection?.nsRange, NSRange(location: 0, length: 27))
        XCTAssertEqual(m.navigationNote, "Definition: \\newcommand{\\R}{\\mathbb{R}} at line 1.")
        // Back in main: an environment with a \newenvironment goes to it; ⌘-click routing through the definition target.
        m.activePath = "main.tex"; m.caretUTF16 = 24
        XCTAssertEqual(EditorIntelligence.definitionTarget(in: m.activeText as NSString, at: 24), .environment(name: "thm"))
        m.goToDefinition()
        XCTAssertEqual(m.activePath, "ch.tex")
        XCTAssertEqual(m.selection?.nsRange.location, 28)
        // A standard command has no definition: explained.
        m.activePath = "main.tex"; m.caretUTF16 = 2
        XCTAssertEqual(EditorIntelligence.definitionTarget(in: m.activeText as NSString, at: 2), .command(name: "input"))
        m.goToDefinition(ofCommand: "section")
        XCTAssertEqual(m.navigationNote, "\\section has no \\newcommand/\\def/\\DeclareMathOperator definition in the project's files or packages (a standard command).")
        // Hover peek.
        XCTAssertEqual(m.definitionSummary(forCommand: "R"), "\\newcommand{\\R}{\\mathbb{R}} (line 1 in ch.tex)")
        XCTAssertNil(m.definitionSummary(forCommand: "section"))
        let info = EditorIntelligence.quickInfo(in: "$\\R$" as NSString, at: 2, userDefinition: { m.definitionSummary(forCommand: $0) })
        XCTAssertEqual(info?.detail, "User command")
        XCTAssertEqual(info?.documentation, "Defined: \\newcommand{\\R}{\\mathbb{R}} (line 1 in ch.tex) — ⌘-click to go there.")
    }

    func testSymbolPickerRanksFuzzyMatches() {
        XCTAssertEqual(EN.fuzzyScore("", in: "anything"), 0)
        XCTAssertNil(EN.fuzzyScore("xyz", in: "Introduction"))
        XCTAssertGreaterThan(EN.fuzzyScore("intro", in: "Introduction")!, EN.fuzzyScore("intro", in: "An intro to things")!)
        XCTAssertGreaterThan(EN.fuzzyScore("eqm", in: "eq:main")!, EN.fuzzyScore("eqm", in: "equation-mess")!)
        let m = model(main: "\\section{Introduction}\\label{sec:intro}\n\\begin{theorem}\\end{theorem}", ch: "\\subsection{Intro results}")
        let all = m.symbolPickerEntries(query: "")
        XCTAssertEqual(all.map(\.item.title), ["Introduction", "sec:intro", "theorem", "Intro results"])
        let intro = m.symbolPickerEntries(query: "intro")
        XCTAssertEqual(intro.first?.item.title, "Introduction")
        XCTAssertEqual(Set(intro.map(\.item.title)), ["Introduction", "sec:intro", "Intro results"])
        m.goToSymbol(intro[1])
        XCTAssertEqual(m.activePath, "ch.tex")
        XCTAssertEqual(m.selection?.nsRange.location, 0)
    }
}
