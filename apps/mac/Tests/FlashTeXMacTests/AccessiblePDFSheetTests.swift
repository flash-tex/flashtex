import AppKit
import XCTest
import FlashTeXEditorCore
@testable import FlashTeXMac

/// File › Export › Export Accessible PDF… (AccessiblePDFSheet.swift) with a fake
/// `flashtex`: the choices and the unsaved text reach it, the PDF is put
/// where the save panel said only when there is one, the list stays and
/// goes to its lines, and the project is never written. The rules are
/// tested in EditorCoreCompareTests, the process in CompareVersionsTests.
@MainActor
final class AccessiblePDFSheetTests: XCTestCase {
    private var dirs: [URL] = []

    override func tearDown() {
        for d in dirs { try? FileManager.default.removeItem(at: d) }
        dirs = []
        super.tearDown()
    }

    private let main = "\\documentclass{article}\n\\begin{document}\nThe lazy dog.\n\\end{document}\n"

    private func temp(_ name: String) throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("proofread-\(name)-\(UUID().uuidString)")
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
    /// `$out` the PDF's path.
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

    private func open(_ m: ShellModel, cli: URL) -> AccessiblePDFState {
        let state = m.accessiblePDF
        state.cliOverride = cli
        state.hostOverride = cli // any executable: the fake never starts it
        m.exportAccessiblePDF()
        XCTAssertNil(state.refusal)
        return state
    }

    private func arguments(_ record: URL) throws -> [String] {
        try String(contentsOf: record.appendingPathComponent("args"), encoding: .utf8).split(separator: "\n").map(String.init)
    }

    private let answer = """
        echo 'flashtex: accessible: typesetting' >&2
        echo 'flashtex: accessible: reading' >&2
        printf '%%PDF' > "$out"
        echo '{"kind":"no-title","message":"the PDF has no title"}'
        echo '{"kind":"no-description","message":"no description","file":"main.tex","line":3}'
        exit 1
        """

    func testAnUnsavedDocumentIsRefused() {
        let m = ShellModel()
        XCTAssertFalse(m.accessiblePDFAvailable)
        m.exportAccessiblePDF()
        XCTAssertNotNil(m.accessiblePDF.refusal)
        XCTAssertFalse(m.accessiblePDF.isRunning)
        m.accessiblePDF.close()
    }

    func testTheUnsavedTextIsExportedAndTheListStays() async throws {
        let (m, root) = try project()
        m.documents[0].text = main.replacingOccurrences(of: "lazy", with: "sleepy")
        let record = try temp("record")
        let destination = record.appendingPathComponent("paper.pdf")
        let state = open(m, cli: try fakeCLI(record: record, body: answer))
        XCTAssertFalse(state.saysItself)
        XCTAssertFalse(state.isRunning, "it asks first")
        state.choices = .init(title: "On dogs", language: "en GB", headerRows: 1)
        XCTAssertFalse(state.canStart)
        state.choices.language = "en-GB"
        XCTAssertTrue(state.canStart)
        state.start(to: destination)
        let directory = try XCTUnwrap(state.run?.directory)
        await waitUntil { !state.isRunning }
        guard case .done(let found, let url) = state.phase else { return XCTFail("\(state.phase)") }
        XCTAssertEqual(url, destination)
        XCTAssertEqual(found.map(\.kind), ["no-title", "no-description"])
        XCTAssertEqual(found.map { state.canGo(to: $0) }, [false, true])
        XCTAssertEqual(try String(contentsOf: destination, encoding: .utf8), "%PDF")
        let args = try arguments(record)
        XCTAssertEqual(args.first, "accessible")
        XCTAssertEqual(args.firstIndex(of: "--title").map { args[$0 + 1] }, "On dogs")
        XCTAssertEqual(args.firstIndex(of: "--lang").map { args[$0 + 1] }, "en-GB")
        XCTAssertEqual(args.firstIndex(of: "--header-rows").map { args[$0 + 1] }, "1")
        XCTAssertTrue(args.last?.hasSuffix("/my paper/main.tex") == true, args.last ?? "")
        let names = try FileManager.default.contentsOfDirectory(atPath: record.path).filter { $0.hasPrefix("buffer-") }
        XCTAssertEqual(names.count, 1)
        XCTAssertTrue(try String(contentsOf: record.appendingPathComponent(names[0]), encoding: .utf8).contains("sleepy"))
        // Nothing written to the project; the private folder is gone.
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("main.tex"), encoding: .utf8), main)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path), ["main.tex"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.path))

        // To its line, though one was put in above it since; the list stays.
        m.documents[0].text = "% new\n" + m.documents[0].text
        state.go(to: found[1])
        XCTAssertFalse(state.shown)
        let selection = try XCTUnwrap(m.selection)
        XCTAssertEqual((m.documents[0].text as NSString).substring(with: selection.nsRange), "The sleepy dog.")
        m.exportAccessiblePDF()
        XCTAssertEqual(state.phase, .done(found, destination))
        XCTAssertEqual(state.selected, found[1].id)
        state.again()
        XCTAssertEqual(state.phase, .choosing)
        XCTAssertEqual(state.choices.title, "On dogs")
        state.close()
    }

    func testAPaperThatSaysItselfIsNotAsked() async throws {
        let (m, _) = try project("\\DocumentMetadata{lang=fr,tagging=on}\n" + main)
        let record = try temp("record")
        let state = open(m, cli: try fakeCLI(record: record, body: answer))
        XCTAssertTrue(state.saysItself)
        state.choices = .init(title: "x", language: "no tag")
        XCTAssertTrue(state.canStart)
        state.start(to: record.appendingPathComponent("paper.pdf"))
        await waitUntil { !state.isRunning }
        let args = try arguments(record)
        XCTAssertFalse(args.contains("--title"))
        XCTAssertFalse(args.contains("--lang"))
        XCTAssertFalse(args.contains("--overlay"), "all is saved")
        state.close()
    }

    func testAFailureAndCancelLeaveWhatWasThere() async throws {
        let (m, _) = try project()
        let record = try temp("record")
        let destination = record.appendingPathComponent("paper.pdf")
        try "last year's".write(to: destination, atomically: true, encoding: .utf8)
        let state = open(m, cli: try fakeCLI(record: record, body: "echo \"flashtex: slides cannot be tagged yet\" >&2; exit 2"))
        state.start(to: destination)
        await waitUntil { !state.isRunning }
        XCTAssertEqual(state.phase, .failed("Slides cannot be tagged yet"))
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
