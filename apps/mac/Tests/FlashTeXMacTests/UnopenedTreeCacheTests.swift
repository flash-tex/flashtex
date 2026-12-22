import AppKit
import XCTest
@testable import FlashTeXProtocol
@testable import FlashTeXMac

/// The review of #2749: the lookups in the include tree's unopened files
/// (Go to Definition, a reference jump, the hover, Go to Symbol, the
/// command palette) walked the tree and read every unopened file on the
/// main thread, each time. They now read through `UnopenedTreeCache`: a
/// file is read again only when its stat changed, and the hover never reads
/// on the main thread.
@MainActor
final class UnopenedTreeCacheTests: XCTestCase {
    /// The files the cache's reader read, and on which thread.
    final class ReadLog: @unchecked Sendable {
        private let lock = NSLock()
        private var names: [String] = []
        private var main = 0
        func record(_ url: URL) {
            let onMain: Bool = Thread.isMainThread
            lock.withLock { () -> Void in
                names.append(url.lastPathComponent)
                if onMain { main += 1 }
            }
        }
        var files: [String] { lock.withLock { () -> [String] in names } }
        var onMainThread: Int { lock.withLock { () -> Int in main } }
    }

    private var root: URL?

    override func tearDown() {
        if let root { try? FileManager.default.removeItem(at: root) }
        root = nil
        super.tearDown()
    }

    /// A project in a fresh folder, opened, its cache reading through `log`.
    private func project(_ files: [String: String], log: ReadLog) throws -> (ShellModel, URL) {
        _ = NSApplication.shared // opening a tab reaches NSApp (nil in a filtered run)
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("unopened-tree-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        root = dir
        for (name, text) in files { try text.write(to: dir.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        let m = ShellModel()
        m.unopenedTree.setReader { (url: URL) -> Data? in
            log.record(url)
            return try? Data(contentsOf: url)
        }
        XCTAssertEqual(m.openTex(at: dir.appendingPathComponent("main.tex")), .opened)
        XCTAssertEqual(m.documents.map(\.path), ["main.tex"])
        return (m, dir)
    }

    private static let book: [String: String] = [
        "main.tex": "\\documentclass{book}\n\\input{macros}\n\\begin{document}\n\\include{ch1}\n\\include{ch2}\n\\end{document}\n",
        "macros.tex": "\\newcommand{\\hint}[1]{#1}\n",
        "ch1.tex": "\\chapter{One}\\label{ch:1}\n",
        "ch2.tex": "\\chapter{Two}\\label{ch:2}\n",
    ]

    func testAWarmLookupRereadsNothingAndAnOutsideEditIsSeen() throws {
        let log = ReadLog()
        let (m, dir) = try project(Self.book, log: log)
        let first = m.unopenedTreeDocuments()
        XCTAssertEqual(first.map(\.path), ["macros.tex", "ch1.tex", "ch2.tex"])
        XCTAssertEqual(log.files.sorted(), ["ch1.tex", "ch2.tex", "macros.tex"], "a cold lookup reads each file once")

        // Warm: the same texts, nothing read again (Go to Definition's miss included).
        let second = m.unopenedTreeDocuments()
        XCTAssertEqual(second.map(\.text), first.map(\.text))
        XCTAssertEqual(m.unopenedDefinition(ofCommand: "hint")?.path, "macros.tex")
        XCTAssertNil(m.unopenedDefinition(ofCommand: "section"))
        XCTAssertEqual(log.files.count, 3, "a warm lookup only stats: \(log.files)")
        XCTAssertEqual(m.unopenedTree.reads, 3)

        // Another editor changes ch1.tex: the next lookup reads it (only it) again.
        try "\\chapter{One}\\label{ch:one}\n% edited elsewhere\n".write(to: dir.appendingPathComponent("ch1.tex"), atomically: true, encoding: .utf8)
        let third = m.unopenedTreeDocuments()
        XCTAssertEqual(third.first { $0.path == "ch1.tex" }?.text, "\\chapter{One}\\label{ch:one}\n% edited elsewhere\n")
        XCTAssertEqual(log.files.count, 4, "\(log.files)")
        XCTAssertEqual(log.files.last, "ch1.tex")
    }

    func testAFileThatLeavesTheTreeOrIsOpenedLeavesTheCache() async throws {
        let log = ReadLog()
        let (m, _) = try project(Self.book, log: log)
        _ = m.unopenedTreeDocuments()
        XCTAssertEqual(m.unopenedTree.cachedPaths, ["macros.tex", "ch1.tex", "ch2.tex"])

        // Opened as a tab: the buffer is what the lookups read now.
        _ = await m.project.openDocument("ch1.tex")
        XCTAssertTrue(m.documents.contains { $0.path == "ch1.tex" })
        m.flushChrome() // the chrome's closure, as of the open tabs
        XCTAssertEqual(m.unopenedTreeDocuments().map(\.path), ["macros.tex", "ch2.tex"])
        XCTAssertEqual(m.unopenedTree.cachedPaths, ["macros.tex", "ch2.tex"])

        // ch2.tex is no longer included.
        let i = try XCTUnwrap(m.documents.firstIndex { $0.path == "main.tex" })
        m.documents[i].text = "\\documentclass{book}\n\\input{macros}\n\\begin{document}\n\\include{ch1}\n\\end{document}\n"
        m.flushChrome()
        XCTAssertEqual(m.unopenedTreeDocuments().map(\.path), ["macros.tex"])
        XCTAssertEqual(m.unopenedTree.cachedPaths, ["macros.tex"])
        XCTAssertEqual(log.files.count, 3, "nothing was read again: \(log.files)")
    }

    func testAColdHoverReadsNothingOnTheMainThread() async throws {
        let log = ReadLog()
        let (m, _) = try project([
            "main.tex": "\\documentclass{report}\n\\begin{document}\nSee \\cref{sec:4-2}.\n\\include{ch4}\n\\end{document}\n",
            "ch4.tex": "\\chapter{Four}\nText.\n\\section{Four two}\\label{sec:4-2}\n",
        ], log: log)
        let text = m.activeText as NSString
        let at: Int = text.range(of: "sec:4-2").location + 1

        // Cold: the hover answers from what the cache holds (nothing yet)
        // and leaves the reading to a background fill.
        let cold = EditorIntelligence.quickInfo(in: text, at: at, context: m.editorHoverContext())
        XCTAssertTrue(cold?.documentation?.contains("No \\label{sec:4-2}") == true, cold?.documentation ?? "nil")
        XCTAssertEqual(log.onMainThread, 0, "the cold hover read \(log.files) on the main thread")

        for _ in 0 ..< 300 where !m.unopenedTree.cachedPaths.contains("ch4.tex") {
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertEqual(m.unopenedTree.cachedPaths, ["ch4.tex"], "the background fill ran")
        XCTAssertEqual(log.files, ["ch4.tex"])
        XCTAssertEqual(log.onMainThread, 0, "the fill read off the main thread")

        // Warm: the label is named, from the cache.
        let warm = EditorIntelligence.quickInfo(in: text, at: at, context: m.editorHoverContext())
        let doc = try XCTUnwrap(warm?.documentation)
        XCTAssertTrue(doc.contains("Four two") && doc.contains("ch4.tex"), doc)
        XCTAssertEqual(log.files, ["ch4.tex"], "the warm hover read nothing")
    }
}
