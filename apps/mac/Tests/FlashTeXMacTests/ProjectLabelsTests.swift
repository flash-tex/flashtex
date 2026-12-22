import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// #2693: `\ref{` offered only the edited file's labels, and `\cref{` /
/// `\Cref{` (cleveref, what most multi-file books use) offered none.
final class ProjectLabelsTests: XCTestCase {
    private func names(_ s: [Completion.Suggestion]) -> [String] { s.map(\.label) }

    func testCleverefCommandsCompleteLabels() {
        for command in ["cref", "Cref", "cpageref", "labelcref", "vref", "nameref", "autoref"] {
            let text = "\\label{cqCauchy}\\label{other}\nsee \\\(command){cqC"
            let s = Completion.suggestions(in: text, caretUTF16: (text as NSString).length, metadata: nil)
            XCTAssertEqual(names(s), ["cqCauchy"], "\\\(command){ offers the labels")
        }
    }

    func testLabelsComeFromTheIncludeTreeOnDiskAndOpenBuffers() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("project-labels-\(getpid())-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        try FileManager.default.createDirectory(at: root.appendingPathComponent("book"), withIntermediateDirectories: true)
        try "\\documentclass{book}\\begin{document}\\label{chRoot}\\input{book/zfc}\\input{book/q}\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "\\section{ZFC}\\label{thmRussellsParadox}\\label{defSet}\n".write(to: root.appendingPathComponent("book/zfc.tex"), atomically: true, encoding: .utf8)
        try "\\label{onDiskOnly}\n".write(to: root.appendingPathComponent("book/q.tex"), atomically: true, encoding: .utf8)
        let sources = ProjectLabels.Sources(projectRoot: root, paths: ["main.tex", "book/zfc.tex", "book/q.tex", "book/missing.tex"],
                                            documents: [.init(path: "book/q.tex", text: "\\label{typedNotSaved}\n")],
                                            activePath: "main.tex")
        let found = ProjectLabels.labels(for: sources)
        XCTAssertEqual(found.map(\.name), ["thmRussellsParadox", "defSet", "typedNotSaved"],
                       "the edited file is skipped (its buffer is scanned by the list itself), an open buffer wins over the disk, a missing file is skipped")
        XCTAssertEqual(found.first?.path, "book/zfc.tex")

        let text = "\\label{chRoot}\nsee \\Cref{thmR"
        let s = Completion.suggestions(in: text, caretUTF16: (text as NSString).length, metadata: nil, projectLabels: found)
        XCTAssertEqual(names(s), ["thmRussellsParadox"])
        XCTAssertEqual(s.first?.detail, "\\label in book/zfc.tex")
        XCTAssertEqual(s.first?.insertText, "thmRussellsParadox}")
    }

    /// Through the editor: the request carries the sources and the job reads them.
    @MainActor
    func testTheEditorsListOffersAnotherFilesLabel() async throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView!.addSubview(scroll)
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        tv.labelSources = { ProjectLabels.Sources(documents: [.init(path: "book/zfc.tex", text: "\\label{thmRussellsParadox}")], activePath: "main.tex") }
        tv.string = "see \\ref{thm"
        tv.setSelectedRange(NSRange(location: (tv.string as NSString).length, length: 0))
        tv.requestCompletion()
        let deadline = Date().addingTimeInterval(10)
        while Date() < deadline, tv.lastOutcome == nil { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(tv.lastOutcome?.items.map(\.label), ["thmRussellsParadox"])
    }
}
