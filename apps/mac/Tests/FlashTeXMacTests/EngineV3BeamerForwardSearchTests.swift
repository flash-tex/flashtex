import Foundation
import XCTest
@testable import FlashTeXMac

/// #2599: forward search (Reveal Caret in Preview, caret follow) inside a
/// beamer frame. beamer reads a frame's body as a macro argument, so every
/// glyph of the frame is recorded against its `\end{frame}` line; SyncTeX's
/// forward search then answers the nearest recorded line (the next before
/// the previous at the same distance) and so the frame's slide. Expected
/// pages are TL2026 `pdflatex -synctex=1` + `synctex view -i <line>:1:main.tex`
/// on this document. Needs a built host and TeX Live with beamer.
@MainActor
final class EngineV3BeamerForwardSearchTests: XCTestCase {
    private var env = EnvironmentOverride()
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-beamer-\(getpid())")
    override func setUp() { OwnerStateGuard.install(); env.set("FLASHTEX_V3_CACHE", Self.cache.path) }
    override func tearDown() { env.restore() }

    static let doc = """
    \\documentclass{beamer}
    \\begin{document}
    \\begin{frame}{One}
    First slide body.

    More text on the first slide.
    \\end{frame}

    % a comment between frames

    \\begin{frame}{Two}
    \\begin{block}{B}
    Second slide block.
    \\end{block}
    \\end{frame}
    \\end{document}

    """

    /// `synctex view` (TL2026) for each line: 1-based page.
    static let synctex: [Int: Int] = [3: 1, 4: 1, 6: 1, 7: 1, 8: 1, 9: 1, 10: 1, 11: 2, 13: 2, 15: 2]

    func testTheCaretInAFrameMapsToItsSlideAsSyncTeXDoes() async throws {
        try EngineV3TestHost.require()
        let model = ShellModel()
        model.replaceProject(entryText: Self.doc, named: "main.tex")
        model.engineV3Enabled = true
        model.engineV3.start(model: model)
        defer { model.engineV3.stop() }
        let s = model.engineV3
        try await EngineV3TestHost.awaitReady(s)
        let start = Date()
        while !(!s.compiling && s.statusNote.hasPrefix("ok") && s.pageCount == 2 && s.pages[0] != nil && s.pages[1] != nil) {
            if Date().timeIntervalSince(start) > 180 { return XCTFail("no compile: \(s.statusNote)") }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        let lines = Self.doc.components(separatedBy: "\n")
        for (line, page) in Self.synctex.sorted(by: { $0.key < $1.key }) {
            let before = lines.prefix(line - 1).reduce(0) { $0 + $1.utf8.count + 1 }
            model.caretUTF16 = (Self.doc as NSString).length > 0 ? Self.doc.utf16.distance(from: Self.doc.startIndex, to: Self.doc.utf8.index(Self.doc.startIndex, offsetBy: before)) : 0
            let target = model.engineV3CaretTarget()
            XCTAssertEqual(target.map { $0.page + 1 }, page, "line \(line) (\(lines[line - 1])): SyncTeX says page \(page)")
        }
    }
}
