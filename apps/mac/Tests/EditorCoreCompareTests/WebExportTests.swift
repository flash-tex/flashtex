import XCTest
@testable import FlashTeXEditorCore

/// File › Export › Export as Web Page or E-Book…'s rules (WebExport): the `flashtex
/// web` command line and what it says of the file; with FLASHTEX_COMPARE_CLI
/// (and FLASHTEX_HOST), the command line itself.
final class WebExportTests: XCTestCase {
    private func arguments(_ c: WebExport.Choices, saysItself: Bool = false, overlay: String? = nil) -> [String] {
        WebExport.arguments(main: "/p/a.tex", output: "/t/o", choices: c, saysItself: saysItself, overlayList: overlay, mode: "classic", host: "/h")
    }

    private let start = ["web", "--progress", "--mode", "classic", "--host", "/h", "-o", "/t/o"]

    func testTheCommandLine() {
        XCTAssertEqual(arguments(.init()), start + ["--reflow", "/p/a.tex"])
        XCTAssertEqual(arguments(.init(format: .ebook, title: " -On\ntrees ", language: " en-GB ", speakerNotes: true), overlay: "/t/l"),
                       start + ["--title", "-On trees", "--lang", "en-GB", "--overlay", "/t/l", "/p/a.tex"])
        XCTAssertEqual(arguments(.init(format: .pages, language: "de", speakerNotes: true)), start + ["--notes", "/p/a.tex"])
        XCTAssertEqual(arguments(.init(language: "de"), saysItself: true), start + ["--reflow", "/p/a.tex"])
        XCTAssertEqual(WebExport.fileName(main: "ch/my paper.tex", format: .ebook), "my paper.epub")
        XCTAssertEqual(WebExport.fileName(main: "", format: .pages), "document.html")
    }

    func testBeamer() {
        XCTAssertTrue(WebExport.isBeamer("% a talk\r\n\\documentclass[aspectratio=169,t]{beamer}\n"))
        XCTAssertTrue(WebExport.isBeamer("\\documentclass{beamer}"))
        XCTAssertFalse(WebExport.isBeamer("% \\documentclass{beamer}\n\\documentclass{article}"))
        XCTAssertFalse(WebExport.isBeamer("\\documentclass{article}\\usepackage{beamerarticle}"))
        XCTAssertFalse(WebExport.isBeamer(""))
    }

    func testWhatItSays() {
        let err = Data("""
        flashtex: web: typesetting
        flashtex: classic mode (--mode)
        ch/a.tex:7:1: error: Missing $ inserted.
        flashtex: web: reading
        flashtex: wrote /t/o.html (9 KB), 1 error(s)
        flashtex: p.tex:5:1: error: Undefined control sequence.
        flashtex: not in it: text of the PDF's page 2, which a package set without a tag
        flashtex: the notes for the speaker are not in it (--notes puts them there)
        no line of its own

        """.utf8)
        XCTAssertEqual(WebExport.remarks(stderr: err), [
            "ch/a.tex:7:1: error: Missing $ inserted.",
            "p.tex:5:1: error: Undefined control sequence.",
            "Not in it: text of the PDF's page 2, which a package set without a tag",
            "The notes for the speaker are not in it.",
        ])
        let failed = Data("flashtex: web: typesetting\nflashtex: classic mode (--mode)\nflashtex: a.tex: no \\documentclass in it\n".utf8)
        XCTAssertEqual(WebExport.failure(stderr: failed, status: 1), "A.tex: no \\documentclass in it")
        XCTAssertNotNil(WebExport.stage("flashtex: web: typesetting\n", format: .pages))
        XCTAssertNotEqual(WebExport.stage("flashtex: web: reading", format: .pages), WebExport.stage("flashtex: web: reading", format: .ebook))
        XCTAssertNil(WebExport.stage("flashtex: wrote x", format: .reading))
    }

    func testTheRealCommandLine() throws {
        let env = ProcessInfo.processInfo.environment
        guard let cli = env["FLASHTEX_COMPARE_CLI"], let host = env["FLASHTEX_HOST"] else {
            throw XCTSkip("FLASHTEX_COMPARE_CLI and FLASHTEX_HOST not set")
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("web-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let main = dir.appendingPathComponent("my paper.tex"), typed = dir.appendingPathComponent("typed"), list = dir.appendingPathComponent("overlay")
        try Data("saved, and no paper".utf8).write(to: main)
        try Data("\\documentclass{article}\n\\begin{document}\n\\section{One}\nText.\n\\nope\n\\end{document}\n".utf8).write(to: typed)
        try VersionCompare.overlayList([.init(path: "my paper.tex", file: typed.path)]).write(to: list)
        for format in WebExport.Format.allCases {
            let output = dir.appendingPathComponent("out.\(format.fileExtension)")
            try? FileManager.default.removeItem(at: output)
            let p = Process(), err = Pipe()
            p.executableURL = URL(fileURLWithPath: cli)
            p.arguments = WebExport.arguments(main: main.path, output: output.path, choices: .init(format: format, title: "On trees"),
                                              saysItself: false, overlayList: list.path, mode: "classic", host: host)
            p.standardError = err
            try p.run()
            let said = err.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            let lines = String(decoding: said, as: UTF8.self)
            XCTAssertEqual(p.terminationStatus, 1, lines)
            XCTAssertEqual(WebExport.remarks(stderr: said).count, 1, lines)
            XCTAssertTrue(WebExport.remarks(stderr: said).first?.hasPrefix("my paper.tex:5:") == true, lines)
            XCTAssertEqual(lines.split(separator: "\n").compactMap { WebExport.stage(String($0), format: format) }.count, 2, lines)
            let made = try Data(contentsOf: output)
            if format == .ebook {
                XCTAssertTrue(made.starts(with: Data("PK".utf8)))
            } else {
                XCTAssertTrue(String(decoding: made, as: UTF8.self).contains("<title>On trees</title>"))
            }
        }
    }
}
