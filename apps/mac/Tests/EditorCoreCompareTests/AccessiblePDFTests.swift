import XCTest
@testable import FlashTeXEditorCore

/// File › Export › Export Accessible PDF…'s rules (AccessiblePDF): the `flashtex
/// accessible` command line, what the paper says itself, and the headings;
/// with FLASHTEX_COMPARE_CLI (and FLASHTEX_HOST), the command line itself.
final class AccessiblePDFTests: XCTestCase {
    func testTheCommandLine() {
        XCTAssertEqual(AccessiblePDF.arguments(main: "/p/-my paper.tex", output: "/t/a.pdf", choices: .init(), overlayList: nil, mode: "classic", host: "/h"),
                       ["accessible", "--json", "--progress", "--mode", "classic", "--host", "/h", "-o", "/t/a.pdf", "/p/-my paper.tex"])
        XCTAssertEqual(AccessiblePDF.arguments(main: "/p/a.tex", output: "/t/a.pdf", choices: .init(title: " -On\ntrees ", language: " en-GB ", headerRows: 2),
                                               overlayList: "/t/overlay", mode: "unicode", host: "/h"),
                       ["accessible", "--json", "--progress", "--mode", "unicode", "--host", "/h", "-o", "/t/a.pdf",
                        "--title", "-On trees", "--lang", "en-GB", "--header-rows", "2", "--overlay", "/t/overlay", "/p/a.tex"])
        XCTAssertFalse(AccessiblePDF.arguments(main: "/p/a.tex", output: "/t/a.pdf", choices: .init(title: "  ", language: "\n"),
                                               overlayList: nil, mode: "classic", host: "/h").contains { $0 == "--title" || $0 == "--lang" })
        XCTAssertEqual(AccessiblePDF.fileName(main: "ch/my paper.tex"), "my paper-accessible.pdf")
        XCTAssertEqual(AccessiblePDF.fileName(main: ""), "document-accessible.pdf")
    }

    func testALanguage() {
        for t in ["", " ", "en", "en-GB", " de ", "zh-Hant-TW", "sl-rozaj-biske-1994"] { XCTAssertTrue(AccessiblePDF.isLanguage(t), t) }
        for t in ["e", "en GB", "en}", "-", "en-", "englishlanguage", "dé", "en_GB"] { XCTAssertFalse(AccessiblePDF.isLanguage(t), t) }
    }

    func testWhatThePaperSaysItself() {
        XCTAssertTrue(AccessiblePDF.saysItself("% a paper\r\n\\DocumentMetadata{lang=fr}\r\n\\documentclass{article}"))
        XCTAssertFalse(AccessiblePDF.saysItself("% \\DocumentMetadata{lang=fr}\n\\documentclass{article}"))
        XCTAssertFalse(AccessiblePDF.saysItself(""))
    }

    func testWhatIsLeftUnderItsHeadings() throws {
        let json = """
        {"kind":"no-title","message":"the PDF has no title"}
        {"kind":"no-description","message":"plot.pdf has no description","file":"main.tex","line":3}
        {"kind":"heading-level","message":"a heading","page":2}
        {"kind":"something-new","message":"news"}

        """
        let f = try XCTUnwrap(Proofread.findings(stdout: Data(json.utf8)))
        XCTAssertEqual(AccessiblePDF.groups(f).map(\.title), ["The title", "Pictures without a description", "Headings that skip a level", "Other"])
        XCTAssertEqual(AccessiblePDF.summary(f), "4 things left for you to do")
        XCTAssertEqual(AccessiblePDF.summary([f[0]]), "1 thing left for you to do")
        XCTAssertEqual(AccessiblePDF.summary([]), "Nothing left to do that a program can tell")
        XCTAssertNotNil(AccessiblePDF.stage("flashtex: accessible: typesetting"))
        XCTAssertNotNil(AccessiblePDF.stage("flashtex: accessible: reading\n"))
        XCTAssertNil(AccessiblePDF.stage("flashtex: wrote x"))
        let err = Data("flashtex: accessible: typesetting\nflashtex: Beamer's slides cannot be tagged yet\n".utf8)
        XCTAssertEqual(SubmissionPack.message(stderr: err, status: 2, command: "accessible"), "Beamer's slides cannot be tagged yet")
    }

    func testTheRealCommandLine() throws {
        let env = ProcessInfo.processInfo.environment
        guard let cli = env["FLASHTEX_COMPARE_CLI"], let host = env["FLASHTEX_HOST"] else {
            throw XCTSkip("FLASHTEX_COMPARE_CLI and FLASHTEX_HOST not set")
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("accessible-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let main = dir.appendingPathComponent("my paper.tex"), typed = dir.appendingPathComponent("typed"), list = dir.appendingPathComponent("overlay")
        try Data("saved, and no paper".utf8).write(to: main)
        try Data("\\documentclass{article}\n\\begin{document}\n\\section{One}\nText.\n\\end{document}\n".utf8).write(to: typed)
        try VersionCompare.overlayList([.init(path: "my paper.tex", file: typed.path)]).write(to: list)
        let output = dir.appendingPathComponent("out.pdf")
        func run(_ choices: AccessiblePDF.Choices) throws -> (Int32, [Proofread.Finding]?, [String]) {
            let p = Process(), out = Pipe(), err = Pipe()
            p.executableURL = URL(fileURLWithPath: cli)
            p.arguments = AccessiblePDF.arguments(main: main.path, output: output.path, choices: choices,
                                                  overlayList: list.path, mode: "classic", host: host)
            p.standardOutput = out
            p.standardError = err
            try p.run()
            let found = Proofread.findings(stdout: out.fileHandleForReading.readDataToEndOfFile())
            let lines = String(decoding: err.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self).split(separator: "\n").map(String.init)
            p.waitUntilExit()
            return (p.terminationStatus, found, lines)
        }
        let (status, found, lines) = try run(.init())
        XCTAssertEqual(status, 1, "\(lines)")
        XCTAssertEqual(found?.map(\.kind), ["no-title"], "\(lines)")
        XCTAssertEqual(lines.compactMap(AccessiblePDF.stage).count, 2, "\(lines)")
        XCTAssertTrue(try Data(contentsOf: output).starts(with: Data("%PDF".utf8)))
        let (again, none, said) = try run(.init(title: "On trees", language: "en-GB"))
        XCTAssertEqual(again, 0, "\(said)")
        XCTAssertEqual(none, [])
    }
}
