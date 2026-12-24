import Foundation
import XCTest
@testable import FlashTeXMac

/// View › Present on a real beamer document: the engine's PDF, one page per
/// overlay step, and each page's `\note`s, the fragile frame's included (its
/// glyphs come from the `.vrb` file beamer writes). Pages are TL2026
/// pdflatex's. Needs a built host and TeX Live with beamer.
@MainActor
final class EngineV3PresentationTests: XCTestCase {
    private var env = EnvironmentOverride()
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-presentation-\(getpid())")
    override func setUp() { OwnerStateGuard.install(); env.set("FLASHTEX_V3_CACHE", Self.cache.path) }
    override func tearDown() { Presentation.shared.end(); env.restore() }

    static let doc = #"""
    \documentclass{beamer}
    \title{Talk}
    \begin{document}
    \frame{\titlepage\note{Say hello.}}
    \begin{frame}{A}
    \begin{itemize}
    \item<1-> first
    \item<2-> second
    \end{itemize}
    \note{Two steps.}
    \end{frame}
    \begin{frame}[fragile]{V}
    \verb|x_1|
    \note{Verbatim.}
    \end{frame}
    \begin{frame}{Last}
    The end.
    \end{frame}
    \note{Thank them.}
    \end{document}

    """#

    func testEverySlideHasItsNotes() async throws {
        try EngineV3TestHost.require()
        let model = ShellModel()
        model.replaceProject(entryText: Self.doc, named: "main.tex")
        model.engineV3Enabled = true
        model.engineV3.start(model: model)
        defer { model.engineV3.stop() }
        let s = model.engineV3
        try await EngineV3TestHost.awaitReady(s)
        let start = Date()
        while !(!s.compiling && s.statusNote.hasPrefix("ok") && s.pageCount == 5 && (0..<5).allSatisfy { s.pages[$0] != nil }) {
            if Date().timeIntervalSince(start) > 180 { return XCTFail("no compile: \(s.statusNote), \(s.pageCount) pages") }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        let why = await Presentation.shared.start(model, at: 1, inWindows: false)
        XCTAssertNil(why)
        let talk = Presentation.shared
        XCTAssertEqual(talk.position, "Slide 2 of 5")
        XCTAssertEqual(talk.deck?.notes, [["Say hello."], ["Two steps."], ["Two steps."], ["Verbatim."], ["Thank them."]])
        XCTAssertNil(talk.deck?.notesSide)
        XCTAssertFalse(s.exporting)
    }
}
