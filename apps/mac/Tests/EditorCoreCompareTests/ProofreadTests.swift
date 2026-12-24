import XCTest
@testable import FlashTeXEditorCore

/// File › Check Before Submitting…'s rules (Proofread): the `flashtex
/// proofread` command line, reading what it found, the headings, and finding
/// a line again after edits; with FLASHTEX_COMPARE_CLI (and FLASHTEX_HOST),
/// the command line itself.
final class ProofreadTests: XCTestCase {
    func testTheCommandLine() {
        XCTAssertEqual(Proofread.arguments(main: "/p/-my paper.tex", overlayList: "/t/overlay", mode: "unicode", host: "/h"),
                       ["proofread", "--json", "--progress", "--mode", "unicode", "--host", "/h", "--overlay", "/t/overlay", "/p/-my paper.tex"])
        XCTAssertFalse(Proofread.arguments(main: "/p/a.tex", overlayList: nil, mode: "classic", host: "/h").contains("--overlay"))
    }

    func testTheFindingsUnderTheirHeadings() throws {
        let json = """
        {"kind":"undefined","message":"the reference a is not defined","file":"main.tex","line":3}
        {"kind":"repeated-word","message":"“the the”\\u001b[2J: twice","file":"ch/a.tex","line":7}
        {"kind":"something-new","message":"plot.pdf: news","page":2}
        {"kind":"error","message":"LaTeX Error: x","file":"main.tex"}

        """
        let f = try XCTUnwrap(Proofread.findings(stdout: Data(json.utf8)))
        XCTAssertEqual(f.map(\.id), [0, 1, 2, 3])
        XCTAssertEqual(f[0].message, "The reference a is not defined")
        XCTAssertFalse(f[1].message.contains("\u{1b}"), "shown without control characters")
        XCTAssertEqual(f[2].message, "plot.pdf: news", "a file's name stays")
        XCTAssertEqual(f.map(\.place), ["main.tex, line 3", "ch/a.tex, line 7", "Page 2", "main.tex"])
        XCTAssertEqual(Proofread.groups(f).map(\.title),
                       ["Errors", "References and citations that print as ?", "Words written twice", "Other"])
        XCTAssertEqual(Proofread.summary(f), "4 things to look at")
        XCTAssertEqual(Proofread.summary([f[0]]), "1 thing to look at")
        XCTAssertEqual(Proofread.findings(stdout: Data()), [])
        XCTAssertEqual(Proofread.groups([]), [])
        XCTAssertNil(Proofread.findings(stdout: Data("flashtex\n".utf8)))
    }

    func testTheStagesAndTheMessage() {
        XCTAssertNotNil(Proofread.stage("flashtex: proofread: typesetting"))
        XCTAssertNotNil(Proofread.stage("flashtex: proofread: reading\n"))
        XCTAssertNil(Proofread.stage("flashtex: something"))
        let err = Data("flashtex: proofread: typesetting\nflashtex: no PDF (error)\n".utf8)
        XCTAssertEqual(SubmissionPack.message(stderr: err, status: 2, command: "proofread"), "No PDF (error)")
        XCTAssertEqual(SubmissionPack.message(stderr: Data(), status: 2, command: "proofread"), "flashtex proofread stopped (exit status 2).")
    }

    func testAFilesNameInTheProject() {
        XCTAssertEqual(Proofread.projectPath("ch/a.tex", mainDirectory: ""), "ch/a.tex")
        XCTAssertEqual(Proofread.projectPath("./a.tex", mainDirectory: "paper/v2"), "paper/v2/a.tex")
        XCTAssertEqual(Proofread.projectPath("../shared/a.tex", mainDirectory: "paper"), "shared/a.tex")
        XCTAssertNil(Proofread.projectPath("../a.tex", mainDirectory: ""))
        XCTAssertNil(Proofread.projectPath("/usr/a.tex", mainDirectory: "paper"))
    }

    func testALineIsFoundAgainAfterEdits() {
        let old = "a\nb\nc\nd\ne\n"
        XCTAssertEqual(Proofread.line(4, of: old, in: old), 4)
        XCTAssertEqual(Proofread.line(4, of: old, in: "new\na\nb\nc\nd\ne\n"), 5)
        // edits above and below, of which one takes lines out
        XCTAssertEqual(Proofread.line(4, of: old, in: "x\ny\na\nc\nd\nz\n"), 5)
        // the line itself was changed, or taken out: where it was
        XCTAssertEqual(Proofread.line(4, of: old, in: "a\nb\nc\nD\ne\n"), 4)
        XCTAssertEqual(Proofread.line(4, of: old, in: "a\nb\nc\ne\n"), 4)
        XCTAssertEqual(Proofread.line(4, of: old, in: ""), 1)
        XCTAssertEqual(Proofread.line(99, of: old, in: "a\n"), 1)
    }

    func testALinesRange() {
        let text = "é one\r\n\ntwo 👩‍👩‍👧\nlast"
        func s(_ n: Int) -> String { (text as NSString).substring(with: Proofread.range(ofLine: n, in: text)) }
        XCTAssertEqual((1 ... 4).map(s), ["é one", "", "two 👩‍👩‍👧", "last"])
        XCTAssertEqual(Proofread.range(ofLine: 9, in: text), NSRange(location: (text as NSString).length, length: 0))
        XCTAssertEqual(Proofread.range(ofLine: 0, in: text).location, 0)
        XCTAssertEqual(Proofread.range(ofLine: 1, in: ""), NSRange(location: 0, length: 0))
    }

    func testTheRealCommandLine() throws {
        let env = ProcessInfo.processInfo.environment
        guard let cli = env["FLASHTEX_COMPARE_CLI"], let host = env["FLASHTEX_HOST"] else {
            throw XCTSkip("FLASHTEX_COMPARE_CLI and FLASHTEX_HOST not set")
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("proofread-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let main = dir.appendingPathComponent("my paper.tex")
        try Data("\\documentclass{article}\n\\begin{document}\nThe the \\ref{no}.\n\\end{document}\n".utf8).write(to: main)
        let p = Process(), out = Pipe()
        p.executableURL = URL(fileURLWithPath: cli)
        p.arguments = Proofread.arguments(main: main.path, overlayList: nil, mode: "classic", host: host)
        p.standardOutput = out
        try p.run()
        let data = out.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        XCTAssertEqual(p.terminationStatus, 1)
        let f = try XCTUnwrap(Proofread.findings(stdout: data))
        XCTAssertEqual(f.map(\.kind), ["undefined", "repeated-word"])
        XCTAssertEqual(f.map(\.place), ["my paper.tex, line 3", "my paper.tex, line 3"])
        XCTAssertFalse(Proofread.groups(f).contains { $0.title == "Other" })
    }
}
