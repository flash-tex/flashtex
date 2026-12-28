import AppKit
import XCTest
@testable import FlashTeXProtocol
@testable import FlashTeXMac

/// #2756: Go to Definition / Go to Matching on cleveref's `\cref` (and the
/// other `\ref`-style commands, with comma lists of keys) and on `\cite`
/// keys. Both said "Caret is not inside \begin, \end, \label, or a
/// \ref-style command".
@MainActor
final class ReferenceNavigationTests: XCTestCase {
    private func byte(_ needle: String, in text: String) -> Int {
        text.utf8.count - text[text.range(of: needle)!.lowerBound...].utf8.count
    }

    func testCrefKeysFindTheirLabelsAndALabelFindsTheCrefsThatListIt() {
        let ch = "\\begin{theorem}\\label{thm:4-1}x\\end{theorem}\n\\section{S}\\label{sec:s}\nBy \\cref{sec:s, thm:4-1} and \\Cref{thm:4-1}.\n"
        let docs = [RuntimeV1.Document(path: "ch4.tex", text: ch)]
        let second = byte("thm:4-1} and", in: ch) + 2
        guard case .found(_, let r, let note) = Navigation.matchingRange(in: docs, activePath: "ch4.tex", caretByte: second) else { return XCTFail() }
        XCTAssertEqual(r.start, byte("\\label{thm:4-1}", in: ch), note)
        let first = byte("sec:s, thm", in: ch) + 1
        guard case .found(_, let r1, _) = Navigation.matchingRange(in: docs, activePath: "ch4.tex", caretByte: first) else { return XCTFail() }
        XCTAssertEqual(r1.start, byte("\\label{sec:s}", in: ch), "the key the caret is on, in a list")
        let onName = byte("\\Cref", in: ch) + 2
        guard case .found(_, let r2, _) = Navigation.matchingRange(in: docs, activePath: "ch4.tex", caretByte: onName) else { return XCTFail() }
        XCTAssertEqual(r2.start, byte("\\label{thm:4-1}", in: ch))
        // From the label: the references that list it, \cref and \Cref.
        let label = byte("\\label{thm:4-1}", in: ch) + 3
        guard case .found(_, let r3, let n3) = Navigation.matchingRange(in: docs, activePath: "ch4.tex", caretByte: label) else { return XCTFail() }
        XCTAssertEqual(r3.start, byte("\\cref", in: ch))
        XCTAssertTrue(n3.hasPrefix("Reference 1 of 2"), n3)
    }

    func testGoToDefinitionOnACiteKeyOpensItsBibEntry() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("cite-goto-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let main = "\\documentclass{article}\n\\begin{document}\nBy \\cite{ref16}.\n\\bibliography{refs}\n\\end{document}\n"
        let bib = "@book{ref15,\n  title={A}\n}\n\n@article{ref16,\n  title={B}\n}\n"
        try main.write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try bib.write(to: root.appendingPathComponent("refs.bib"), atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        m.caretUTF16 = (m.activeText as NSString).range(of: "ref16").location + 2
        m.goToDefinition()
        for _ in 0 ..< 200 where m.activePath != "refs.bib" { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(m.activePath, "refs.bib")
        XCTAssertEqual(m.selection?.nsRange.location, (bib as NSString).range(of: "@article{ref16,").location)
        XCTAssertEqual(m.navigationNote, "Bibliography entry ref16 at line 5 in refs.bib.")

        m.activePath = "main.tex"
        m.caretUTF16 = (m.activeText as NSString).range(of: "ref16").location
        let text = m.activeText.replacingOccurrences(of: "ref16", with: "nosuch")
        m.updateActiveText(text)
        m.caretUTF16 = (text as NSString).range(of: "nosuch").location + 1
        m.goToDefinition()
        for _ in 0 ..< 200 where m.navigationNote?.hasPrefix("No entry") != true { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(m.navigationNote, "No entry nosuch in the project's bibliography files.")
    }

    /// #2741: Go to Definition (and ⌘⇧D) on `\\cref` / `\\ref` whose label
    /// is in a chapter that is not open: the chapter opens as a tab and the
    /// label is selected (it said "No \\label{…} in this document").
    func testAReferenceToALabelInAnUnopenedChapterOpensIt() async throws {
        _ = NSApplication.shared // opening a tab reaches NSApp (nil in a filtered run)
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("ref-unopened-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let files = [
            "main.tex": "\\documentclass{report}\n\\begin{document}\nSee \\cref{fig:a,sec:4-2}.\n\\include{ch4}\n\\end{document}\n",
            "ch4.tex": "\\chapter{Four}\nText.\n\\section{Four two}\\label{sec:4-2}\n",
        ]
        for (name, text) in files { try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        XCTAssertEqual(m.documents.map(\.path), ["main.tex"], "ch4.tex is not open")
        m.caretUTF16 = (m.activeText as NSString).range(of: "sec:4-2").location + 2
        m.goToDefinition()
        for _ in 0 ..< 200 where m.activePath != "ch4.tex" { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(m.activePath, "ch4.tex")
        XCTAssertEqual(m.selection?.path, "ch4.tex")
        XCTAssertEqual(m.selection?.nsRange.location, (m.activeText as NSString).range(of: "\\label{sec:4-2}").location)
        XCTAssertTrue(m.navigationNote?.hasPrefix("Went to \\label{sec:4-2}") == true, m.navigationNote ?? "nil")

        // A key no file holds still says so.
        m.activePath = "main.tex"
        m.caretUTF16 = (m.activeText as NSString).range(of: "fig:a").location + 1
        m.goToMatching()
        XCTAssertEqual(m.activePath, "main.tex")
        XCTAssertTrue(m.navigationNote?.contains("fig:a") == true, m.navigationNote ?? "nil")
    }

    /// #2741: the hover on a `\cref` whose label is in an unopened chapter
    /// names that label (kind, title, file), not "No \label{…}". The hover
    /// answers from the unopened-file cache (the review of #2749: it read the
    /// whole tree on the main thread), so the cache is filled first, as the
    /// background fill or any earlier lookup fills it;
    /// `UnopenedTreeCacheTests` covers a cold hover.
    func testTheHoverOnAReferenceToAnUnopenedChapterNamesTheLabel() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("hover-unopened-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let files = [
            "main.tex": "\\documentclass{report}\n\\begin{document}\nSee \\cref{sec:4-2} and \\ref{nowhere}.\n\\include{ch4}\n\\end{document}\n",
            "ch4.tex": "\\chapter{Four}\nText.\n\\section{Four two}\\label{sec:4-2}\n",
        ]
        for (name, text) in files { try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        XCTAssertEqual(m.documents.map(\.path), ["main.tex"], "ch4.tex is not open")
        let warmed: [String] = await m.unopenedTreeDocumentsOffMain().map(\.path)
        XCTAssertEqual(warmed, ["ch4.tex"])
        let text = m.activeText as NSString
        let info = EditorIntelligence.quickInfo(in: text, at: text.range(of: "sec:4-2").location + 1, context: m.editorHoverContext())
        let doc = try XCTUnwrap(info?.documentation)
        XCTAssertFalse(doc.contains("No \\label"), doc)
        XCTAssertTrue(doc.contains("Four two") && doc.contains("ch4.tex"), doc)
        let missing = EditorIntelligence.quickInfo(in: text, at: text.range(of: "nowhere").location + 1, context: m.editorHoverContext())
        XCTAssertTrue(missing?.documentation?.contains("No \\label{nowhere}") == true, missing?.documentation ?? "nil")
    }
}
