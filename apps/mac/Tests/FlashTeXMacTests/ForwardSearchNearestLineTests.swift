import XCTest
@testable import FlashTeXMac

/// #2697: Reveal Caret in Preview (⇧⌘J) on a line that made no glyph (a
/// blank line, `\begin{env}`, `\label`) found nothing, and the preview stayed
/// wherever it was, which on infdesc-x2 was ~340 pages from the text.
/// pdflatex's SyncTeX lands such lines on the nearest typeset line of the
/// same file. Needs a built `flashtex-host` and TeX Live (skipped otherwise).
@MainActor
final class ForwardSearchNearestLineTests: XCTestCase {
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-forward-nearest-\(getpid())")
    private var env = EnvironmentOverride()
    override func setUp() { OwnerStateGuard.install(); env.set("FLASHTEX_V3_CACHE", Self.cache.path) }
    override func tearDown() { env.restore() }

    static let doc = """
    \\documentclass{article}
    \\begin{document}
    First page words.
    \\newpage
    Second page words.

    \\begin{center}
    \\label{centred}
    Centred words.
    \\end{center}
    % a comment
    \\end{document}

    """

    func testALineWithoutGlyphsGoesToTheNearestTypesetLine() async throws {
        try EngineV3TestHost.require()
        let model = ShellModel()
        model.replaceProject(entryText: Self.doc, named: "main.tex")
        model.engineV3Enabled = true
        let s = model.engineV3
        s.start(model: model)
        defer { s.stop() }
        try await EngineV3TestHost.awaitReady(s)
        let start = Date()
        while !(s.statusNote.hasPrefix("ok") && !s.compiling && s.pages[1] != nil) {
            if Date().timeIntervalSince(start) > 120 { return XCTFail("timeout waiting for the compile") }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        let text = Self.doc
        func line(_ n: Int) -> Int { text.split(separator: "\n", omittingEmptySubsequences: false).prefix(n - 1).reduce(0) { $0 + $1.utf8.count + 1 } }
        let words = try XCTUnwrap(s.place(path: "main.tex", byte: line(9), in: text), "Centred words.")
        XCTAssertEqual(words.page, 1)
        // pdflatex -synctex=1, `synctex view -i L:1:main.tex`: page 2 for each.
        for (n, what) in [(6, "the blank line"), (7, "\\begin{center}"), (8, "\\label"), (10, "\\end{center}"), (11, "the comment")] {
            let p = try XCTUnwrap(s.place(path: "main.tex", byte: line(n), in: text), "\(what) (line \(n)) maps to no page")
            XCTAssertEqual(p.page, 1, "\(what) (line \(n))")
        }
        // The next typeset line first: \begin{center} lands on "Centred words."'s line.
        let begin = try XCTUnwrap(s.place(path: "main.tex", byte: line(7), in: text))
        XCTAssertEqual(begin.rect.midY, words.rect.midY, accuracy: 1, "\\begin{center} → the centred line")
    }
}
