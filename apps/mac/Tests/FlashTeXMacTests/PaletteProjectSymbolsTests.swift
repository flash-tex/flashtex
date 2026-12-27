import AppKit
import XCTest
@testable import FlashTeXMac

/// #2798: the command palette's Sections and Labels come from every file of
/// the project (open tabs and the include tree's unopened files), each row
/// naming its file. They came from the active file's outline only, so
/// `sec:4-2` in another chapter was "No Results", and with the root file
/// active both scopes were empty.
@MainActor
final class PaletteProjectSymbolsTests: XCTestCase {
    func testSectionsAndLabelsComeFromEveryProjectFile() async throws {
        _ = NSApplication.shared // opening a tab reaches NSApp (nil in a filtered run)
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("palette-symbols-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let files = [
            "main.tex": "\\documentclass{report}\n\\begin{document}\n\\include{ch2}\n\\include{ch4}\n\\end{document}\n",
            "ch2.tex": "\\chapter{Two}\\label{ch:2}\n\\section{Two one}\\label{sec:2-1}\n",
            "ch4.tex": "\\chapter{Four}\\label{ch:4}\nText.\n\\section{Four two}\\label{sec:4-2}\n",
        ]
        for (name, text) in files { try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        _ = await m.project.openDocument("ch2.tex")
        m.activePath = "ch2.tex"

        let outlines = await m.symbolPickerOutlinesOffMain()
        let labels = CommandPalette.outlineEntries(outlines, activePath: m.activePath, scope: .labels)
        XCTAssertEqual(Set(labels.map(\.title)), ["ch:2", "sec:2-1", "ch:4", "sec:4-2"], "ch4.tex is not open: its labels are listed too")
        let far = try XCTUnwrap(labels.first { $0.title == "sec:4-2" })
        XCTAssertEqual(far.context, "\\label · ch4.tex line 3", "a row of another file names it")
        XCTAssertEqual(labels.first { $0.title == "sec:2-1" }?.context, "\\label · line 2")
        XCTAssertEqual(Set(labels.map(\.id)).count, labels.count, "ids stay unique across files")

        // Go to Symbol says it in the same words.
        guard case .outline(let there, let itsPath) = far.payload else { return XCTFail("payload") }
        let entry = SymbolPickerEntry(path: itsPath, item: there, score: 0)
        XCTAssertTrue(entry.resultRow(inFront: "ch2.tex").context.hasSuffix(" · ch4.tex line 3"), entry.resultRow(inFront: "ch2.tex").context)
        XCTAssertTrue(entry.resultRow(inFront: "ch4.tex").context.hasSuffix(" · line 3"), "the file in front needs no name")

        // The root file active: its own outline is empty, the scopes are not.
        let fromRoot = CommandPalette.outlineEntries(outlines, activePath: "main.tex", scope: .sections)
        XCTAssertEqual(Set(fromRoot.map(\.title)).isSuperset(of: ["Two one", "Four two"]), true, fromRoot.map(\.title).description)

        // Choosing the row opens ch4.tex and selects the label.
        guard case .outline(let item, let path) = far.payload else { return XCTFail("payload") }
        m.goToSymbol(SymbolPickerEntry(path: path, item: item, score: 0))
        for _ in 0 ..< 200 where m.activePath != "ch4.tex" { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(m.activePath, "ch4.tex")
        XCTAssertEqual(m.selection?.nsRange.location, (m.activeText as NSString).range(of: "\\label{sec:4-2}").location)
    }
}
