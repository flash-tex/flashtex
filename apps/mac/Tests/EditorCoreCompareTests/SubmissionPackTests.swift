import XCTest
import FlashTeXEditorCore

/// File › Export › Package for Submission…'s rules (SubmissionPack): the `flashtex
/// pack` command line and reading its answer; with FLASHTEX_COMPARE_CLI
/// (and FLASHTEX_HOST), the command line itself.
final class SubmissionPackTests: XCTestCase {
    func testTheCommandLine() {
        XCTAssertEqual(
            SubmissionPack.arguments(main: "/p/-my paper.tex", output: "/t/x.zip", stripComments: true,
                                     overlayList: "/t/overlay", mode: "unicode", host: "/h"),
            ["pack", "--json", "--progress", "--mode", "unicode", "--host", "/h", "-o", "/t/x.zip",
             "--strip-comments", "--overlay", "/t/overlay", "/p/-my paper.tex"])
        XCTAssertFalse(SubmissionPack.arguments(main: "/p/a.tex", output: "/o", stripComments: false, overlayList: nil,
                                                mode: "classic", host: "/h").contains("--strip-comments"))
        XCTAssertEqual(SubmissionPack.fileName(main: "ch/my paper.tex", format: .tarGz), "my paper-source.tar.gz")
        XCTAssertEqual(SubmissionPack.fileName(main: "", format: .zip), "document-source.zip")
    }

    func testTheAnswer() throws {
        let json = """
        {"archive":"/o.zip","bytes":900,"pages":3,"files":[{"path":"main.tex","bytes":10,"from":"project"},\
        {"path":"main.bbl","bytes":20,"from":"tool"},{"path":"x.sty","bytes":5,"from":"something new"}],\
        "left_out":["notes\\u001b[2J.txt"],"comments":1,"comments_removed":true,"warnings":["w"]}
        """
        let a = try XCTUnwrap(SubmissionPack.answer(stdout: Data(json.utf8)))
        XCTAssertEqual(a.files, [.init(path: "main.tex", bytes: 10, origin: .project),
                                 .init(path: "main.bbl", bytes: 20, origin: .tool),
                                 .init(path: "x.sty", bytes: 5, origin: .project)])
        XCTAssertFalse(a.leftOut[0].contains("\u{1b}"), "shown without control characters")
        XCTAssertEqual(a.summary, "3 files. Typeset again from these files alone: the same 3 pages. 1 comment removed.")
        XCTAssertNil(SubmissionPack.answer(stdout: Data("flashtex\n".utf8)))
        XCTAssertNil(SubmissionPack.answer(stdout: Data()))
    }

    func testTheMessageAndTheStages() {
        let err = """
        flashtex: pack: typesetting
        flashtex-host: exiting: closed
        flashtex: warning: bibtex not run
        flashtex: the paper reads /x/a.pdf by its full path
        """
        XCTAssertEqual(SubmissionPack.message(stderr: Data(err.utf8), status: 1), "The paper reads /x/a.pdf by its full path")
        XCTAssertEqual(SubmissionPack.message(stderr: Data("dyld: gone\n".utf8), status: 6), "dyld: gone")
        XCTAssertEqual(SubmissionPack.message(stderr: Data(), status: 6), "flashtex pack stopped (exit status 6).")
        XCTAssertNotNil(SubmissionPack.stage("flashtex: pack: checking"))
        XCTAssertNil(SubmissionPack.stage("flashtex: diff: comparing"))
    }

    func testTheCommandLineItself() throws {
        let env = ProcessInfo.processInfo.environment
        guard let cli = env["FLASHTEX_COMPARE_CLI"], let host = env["FLASHTEX_HOST"] else {
            throw XCTSkip("FLASHTEX_COMPARE_CLI and FLASHTEX_HOST are not set")
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("pack-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let main = dir.appendingPathComponent("my paper.tex"), buffer = dir.appendingPathComponent("buffer")
        try "\\documentclass{article}\\begin{document}Old\\end{document}\n".write(to: main, atomically: true, encoding: .utf8)
        try "\\documentclass{article}\\begin{document}New % me\n\\end{document}\n".write(to: buffer, atomically: true, encoding: .utf8)
        let list = dir.appendingPathComponent("overlay"), out = dir.appendingPathComponent("o.zip")
        try VersionCompare.overlayList([.init(path: "my paper.tex", file: buffer.path)]).write(to: list)
        let p = Process()
        p.executableURL = URL(fileURLWithPath: cli)
        p.arguments = SubmissionPack.arguments(main: main.path, output: out.path, stripComments: true, overlayList: list.path,
                                               mode: "classic", host: host)
        let stdout = Pipe(), stderr = Pipe()
        p.standardOutput = stdout
        p.standardError = stderr
        try p.run()
        let answer = stdout.fileHandleForReading.readDataToEndOfFile()
        let errors = stderr.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        XCTAssertEqual(p.terminationStatus, 0, String(decoding: errors, as: UTF8.self))
        let a = try XCTUnwrap(SubmissionPack.answer(stdout: answer))
        XCTAssertEqual(a.files.map(\.path), ["my paper.tex"])
        XCTAssertEqual(a.comments, 1)
        XCTAssertTrue(a.commentsRemoved)
        XCTAssertTrue(FileManager.default.fileExists(atPath: out.path))
        let stages = String(decoding: errors, as: UTF8.self).split(separator: "\n").compactMap { SubmissionPack.stage(String($0)) }
        XCTAssertEqual(stages.count, 2)
    }
}
