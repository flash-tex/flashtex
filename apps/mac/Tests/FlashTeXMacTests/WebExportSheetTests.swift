import AppKit
import XCTest
import FlashTeXEditorCore
@testable import FlashTeXMac

/// File › Export › Export as Web Page or E-Book… (WebExportSheet.swift) with a fake
/// `flashtex`: the choices and the unsaved text reach it, the file is put
/// where the save panel said only when there is one, and the project is
/// never written. The rules are tested in EditorCoreCompareTests, the
/// process in CompareVersionsTests.
@MainActor
final class WebExportSheetTests: XCTestCase {
    private var dirs: [URL] = []

    override func tearDown() {
        for d in dirs { try? FileManager.default.removeItem(at: d) }
        dirs = []
        super.tearDown()
    }

    private let main = "\\documentclass{article}\n\\begin{document}\nThe lazy dog.\n\\end{document}\n"

    private func temp(_ name: String) throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("web-export-\(name)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        dirs.append(d)
        return d
    }

    private func project(_ text: String? = nil) throws -> (ShellModel, URL) {
        _ = NSApplication.shared
        let root = try temp("project").appendingPathComponent("my paper")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try (text ?? main).write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        return (m, root)
    }

    /// Records its arguments and any buffers, then runs `body` (sh) with
    /// `$out` the file's path.
    private func fakeCLI(record: URL, body: String) throws -> URL {
        let script = record.appendingPathComponent("flashtex")
        let text = """
        #!/bin/sh
        rec='\(record.path)'
        printf '%s\\n' "$@" > "$rec/args"
        out=""
        while [ $# -gt 0 ]; do
          case "$1" in
            -o) out="$2"; shift ;;
            --overlay) cp "$(dirname "$2")"/buffer-* "$rec/"; shift ;;
          esac
          shift
        done
        \(body)
        """
        try text.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        return script
    }

    private func waitUntil(_ timeout: TimeInterval = 10, _ done: () -> Bool) async {
        let end = Date().addingTimeInterval(timeout)
        while !done(), Date() < end { try? await Task.sleep(nanoseconds: 20_000_000) }
    }

    private func open(_ m: ShellModel, cli: URL) -> WebExportState {
        let state = m.webExport
        state.cliOverride = cli
        state.hostOverride = cli // any executable: the fake never starts it
        m.exportWebPage()
        XCTAssertNil(state.refusal)
        return state
    }

    private func arguments(_ record: URL) throws -> [String] {
        try String(contentsOf: record.appendingPathComponent("args"), encoding: .utf8).split(separator: "\n").map(String.init)
    }

    func testAnUnsavedDocumentIsRefused() {
        let m = ShellModel()
        XCTAssertFalse(m.webExportAvailable)
        m.exportWebPage()
        XCTAssertNotNil(m.webExport.refusal)
        XCTAssertFalse(m.webExport.isRunning)
        m.webExport.close()
    }

    func testTheUnsavedTextIsExported() async throws {
        let (m, root) = try project()
        m.documents[0].text = main.replacingOccurrences(of: "lazy", with: "sleepy")
        let record = try temp("record")
        let destination = record.appendingPathComponent("paper.epub")
        let answer = """
            echo 'flashtex: web: typesetting' >&2
            printf 'PK' > "$out"
            echo "flashtex: wrote $out (1 KB), 1 error(s)" >&2
            echo 'flashtex: main.tex:3:1: error: Undefined control sequence.' >&2
            exit 1
            """
        let state = open(m, cli: try fakeCLI(record: record, body: answer))
        XCTAssertEqual(state.formats, WebExport.Format.allCases)
        XCTAssertFalse(state.isRunning, "it asks first")
        state.choices = .init(format: .ebook, title: "On dogs", language: "en GB")
        XCTAssertFalse(state.canStart)
        state.choices.format = .pages
        XCTAssertTrue(state.canStart, "pages take no language")
        state.choices.format = .ebook
        state.choices.language = "en-GB"
        XCTAssertTrue(state.canStart)
        state.start(to: destination)
        let directory = try XCTUnwrap(state.run?.directory)
        await waitUntil { !state.isRunning }
        XCTAssertEqual(state.phase, .done(["main.tex:3:1: error: Undefined control sequence."], destination))
        XCTAssertEqual(try String(contentsOf: destination, encoding: .utf8), "PK")
        let args = try arguments(record)
        XCTAssertEqual(args.first, "web")
        XCTAssertEqual(args.firstIndex(of: "--title").map { args[$0 + 1] }, "On dogs")
        XCTAssertEqual(args.firstIndex(of: "--lang").map { args[$0 + 1] }, "en-GB")
        XCTAssertEqual(args.firstIndex(of: "-o").map { args[$0 + 1].hasSuffix(".epub") }, true)
        XCTAssertTrue(args.last?.hasSuffix("/my paper/main.tex") == true, args.last ?? "")
        let names = try FileManager.default.contentsOfDirectory(atPath: record.path).filter { $0.hasPrefix("buffer-") }
        XCTAssertEqual(names.count, 1)
        XCTAssertTrue(try String(contentsOf: record.appendingPathComponent(names[0]), encoding: .utf8).contains("sleepy"))
        // Nothing written to the project; the private folder is gone.
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("main.tex"), encoding: .utf8), main)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path), ["main.tex"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.path))
        // The choices stay for the next time.
        state.close()
        m.exportWebPage()
        XCTAssertEqual(state.phase, .choosing)
        XCTAssertEqual(state.choices.title, "On dogs")
        state.close()
    }

    func testSlidesAreExportedAsPages() throws {
        let (m, _) = try project("\\documentclass[t]{beamer}\n\\begin{document}\n\\end{document}\n")
        let state = open(m, cli: try temp("record"))
        XCTAssertTrue(state.isBeamer)
        XCTAssertEqual(state.formats, [.pages])
        XCTAssertEqual(state.choices.format, .pages)
        XCTAssertFalse(state.asksLanguage)
        state.close()
    }

    func testAFailureAndCancelLeaveWhatWasThere() async throws {
        let (m, _) = try project()
        let record = try temp("record")
        let destination = record.appendingPathComponent("paper.html")
        try "last year's".write(to: destination, atomically: true, encoding: .utf8)
        let state = open(m, cli: try fakeCLI(record: record, body: "echo \"flashtex: the PDF has no tags\" >&2; exit 1"))
        state.start(to: destination)
        await waitUntil { !state.isRunning }
        XCTAssertEqual(state.phase, .failed("The PDF has no tags"))
        state.again()
        state.cliOverride = try fakeCLI(record: try temp("record"), body: "exec sleep 30")
        state.start(to: destination)
        XCTAssertTrue(state.isRunning)
        state.cancel()
        XCTAssertEqual(state.phase, .choosing)
        XCTAssertNotNil(state.note)
        await waitUntil(5) { CompareRun.registry.all.isEmpty }
        XCTAssertTrue(CompareRun.registry.all.isEmpty)
        XCTAssertEqual(try String(contentsOf: destination, encoding: .utf8), "last year's")
        state.close()
    }
}
