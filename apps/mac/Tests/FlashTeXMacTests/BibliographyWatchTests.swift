import XCTest
@testable import FlashTeXMac

/// #2716: an outside edit of the project's `.bib` (another editor, a git
/// pull) did not recompile: only the `\input`/`\include` tree was watched.
@MainActor
final class BibliographyWatchTests: XCTestCase {
    func testDeclaredBibliographiesAreWatchedLikeUnopenedIncludes() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("bib-watch-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root.appendingPathComponent("bib"), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try "\\documentclass{article}\n\\begin{document}\nSee \\cite{lamport94}.\n\\input{body}\n\\bibliographystyle{plain}\n\\bibliography{refs,bib/more}\n\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "Body.\n\\addbibresource{extra.bib}\n".write(to: root.appendingPathComponent("body.tex"), atomically: true, encoding: .utf8)
        for bib in ["refs.bib", "bib/more.bib", "extra.bib"] {
            try "@book{lamport94, title={LaTeX}, year={1994}}\n".write(to: root.appendingPathComponent(bib), atomically: true, encoding: .utf8)
        }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        _ = m.project.implicitClosureDocuments() // what a compile request does
        XCTAssertEqual(m.project.implicitWatchedPaths, ["bib/more.bib", "body.tex", "extra.bib", "refs.bib"],
                       "the open document's and the unopened include's bibliographies, and the include")
        try await armWatchers(m)
        XCTAssertEqual(m.project.implicitWatchedPaths, ["bib/more.bib", "body.tex", "refs.bib"], "(without reading the include: the open documents' declarations)")
    }

    /// A chapter opened after its watcher started is the editor's: its first
    /// autosave is no outside change (it compiled the book again and read the
    /// include tree, 80 ms of the main thread while typing).
    func testAnOpenedIncludesSaveIsNoOutsideChange() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("open-watch-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        func write(_ text: String, _ name: String) throws { try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        try write("\\documentclass{article}\n\\begin{document}\n\\input{one}\n\\input{two}\n\\end{document}\n", "main.tex")
        try write("One.\n", "one.tex")
        try write("Two.\n", "two.tex")
        var env = EnvironmentOverride()
        env.set("FLASHTEX_V3_CACHE", root.appendingPathComponent("cache").path)
        env.set("FLASHTEX_HOST", "none")
        defer { env.restore() }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        m.engineV3Enabled = true // only then a change on disk compiles
        defer { m.engineV3.stop() }
        try await armWatchers(m)
        XCTAssertEqual(m.project.implicitWatchedPaths, ["one.tex", "two.tex"])
        let opened = await m.openAndSwitch("one.tex", role: .opened) { XCTFail($0) }
        XCTAssertTrue(opened)
        let before = m.fileChanges
        try write("One more.\n", "one.tex")
        try await Task.sleep(for: .seconds(1))
        XCTAssertEqual(m.fileChanges, before, "one.tex is open")
        try write("Two more.\n", "two.tex")
        for _ in 0 ..< 100 where m.fileChanges == before { try await Task.sleep(for: .milliseconds(100)) }
        XCTAssertEqual(m.fileChanges, before + 1, "two.tex is not")
    }

    /// Asks for the watchers and waits until they are set.
    private func armWatchers(_ m: ShellModel) async throws {
        m.project.armImplicitWatchers()
        for _ in 0 ..< 1000 where m.project.findingImplicitFiles { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertFalse(m.project.findingImplicitFiles)
    }

    /// A book of `chapters` unopened files; `compiles`: a change on disk asks for a compile (no engine runs).
    private func book(chapters: Int, compiles: Bool = false) throws -> (root: URL, model: ShellModel) {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("book-watch-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        for i in 0 ..< chapters { try "Chapter \(i).\n".write(to: root.appendingPathComponent("c\(i).tex"), atomically: true, encoding: .utf8) }
        let main = root.appendingPathComponent("main.tex")
        try ("\\documentclass{book}\n\\begin{document}\n" + (0 ..< chapters).map { "\\input{c\($0)}\n" }.joined() + "\\end{document}\n")
            .write(to: main, atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: main), .opened)
        guard compiles else { return (root, m) }
        var env = EnvironmentOverride()
        env.set("FLASHTEX_V3_CACHE", root.appendingPathComponent("cache").path)
        env.set("FLASHTEX_HOST", "none")
        let set = env
        addTeardownBlock { var env = set; env.restore() }
        m.engineV3Enabled = true
        return (root, m)
    }

    /// Every open, ⌘B and closed tab read and scanned each unopened chapter
    /// on the main thread. With that reading held up (a slow disk), asking
    /// for the watchers returns, and a window closed meanwhile watches nothing.
    func testTheChaptersAreFoundOffTheMainThread() async throws {
        let (root, m) = try book(chapters: 60)
        defer { try? FileManager.default.removeItem(at: root) }
        let disk = DispatchSemaphore(value: 0)
        ShellChrome.closureQueue.async { disk.wait() }
        m.project.armImplicitWatchers()
        XCTAssertEqual(m.project.implicitWatcherCount, 0, "the chapters were read before this returned")
        disk.signal()
        for _ in 0 ..< 1000 where m.project.implicitWatcherCount < 60 { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(m.project.implicitWatcherCount, 60)

        ShellChrome.closureQueue.async { disk.wait() }
        m.project.armImplicitWatchers()
        m.windowClosed()
        disk.signal()
        for _ in 0 ..< 1000 where m.project.findingImplicitFiles { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(m.project.implicitWatcherCount, 0, "a closed window watches nothing")
    }

    /// A chapter written while its watcher was being set is not missed.
    func testAChapterWrittenBeforeItIsWatchedRecompiles() async throws {
        let (root, m) = try book(chapters: 2, compiles: true)
        defer { try? FileManager.default.removeItem(at: root); m.windowClosed() }
        let disk = DispatchSemaphore(value: 0)
        ShellChrome.closureQueue.async { disk.wait() }
        m.project.armImplicitWatchers()
        try await Task.sleep(for: .milliseconds(20))
        let before = m.fileChanges
        try "New.\n".write(to: root.appendingPathComponent("c1.tex"), atomically: true, encoding: .utf8)
        disk.signal()
        for _ in 0 ..< 300 where m.fileChanges == before { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(m.fileChanges, before + 1)
    }

    /// A `git checkout` that changes 60 chapters started 60 compiles, each
    /// of which read the project's folder again.
    func testACheckoutOfManyChaptersCompilesOnce() async throws {
        let (root, m) = try book(chapters: 60, compiles: true)
        defer { try? FileManager.default.removeItem(at: root); m.windowClosed() }
        try await armWatchers(m)
        let before = m.fileChanges
        for i in 0 ..< 60 { try "Other \(i).\n".write(to: root.appendingPathComponent("c\(i).tex"), atomically: true, encoding: .utf8) }
        for _ in 0 ..< 300 where m.fileChanges == before { try await Task.sleep(for: .milliseconds(10)) }
        try await Task.sleep(for: .seconds(1))
        XCTAssertGreaterThan(m.fileChanges, before)
        XCTAssertLessThanOrEqual(m.fileChanges - before, 5, "one compile per changed file")
    }
}
