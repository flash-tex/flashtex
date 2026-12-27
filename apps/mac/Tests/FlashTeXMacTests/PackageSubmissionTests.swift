import AppKit
import XCTest
import FlashTeXEditorCore
@testable import FlashTeXMac

/// File › Export › Package for Submission… (PackageSubmission.swift) with a fake
/// `flashtex`: the unsaved text and the choice about comments reach it, the
/// archive is put where the save panel said only when the run succeeds, a
/// failure or Cancel leaves what was there, and the project is never
/// written. The rules are tested in EditorCoreCompareTests, the process in
/// CompareVersionsTests.
@MainActor
final class PackageSubmissionTests: XCTestCase {
    private var dirs: [URL] = []

    override func tearDown() {
        for d in dirs { try? FileManager.default.removeItem(at: d) }
        dirs = []
        super.tearDown()
    }

    private let main = "\\documentclass{article}\n\\begin{document}\nThe lazy dog.\n\\end{document}\n"

    private func temp(_ name: String) throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("package-\(name)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        dirs.append(d)
        return d
    }

    private func project() throws -> (ShellModel, URL) {
        _ = NSApplication.shared
        let root = try temp("project").appendingPathComponent("my paper")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try main.write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        return (m, root)
    }

    /// Records its arguments and any buffers, then runs `body` (sh) with
    /// `$out` the archive's path.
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

    private func open(_ m: ShellModel, cli: URL) -> PackageState {
        let state = m.submissionPackage
        state.open()
        XCTAssertNil(state.refusal)
        state.cliOverride = cli
        state.hostOverride = cli // any executable: the fake never starts it
        return state
    }

    private let answer = """
        echo 'flashtex: pack: typesetting' >&2
        echo 'flashtex: pack: checking' >&2
        printf 'archive' > "$out"
        echo '{"archive":"x","bytes":7,"pages":2,"files":[{"path":"main.tex","bytes":70,"from":"project"}],"left_out":["notes.txt"],"comments":1,"comments_removed":true,"warnings":["w"]}'
        """

    func testAnUnsavedDocumentIsRefused() {
        let m = ShellModel()
        XCTAssertFalse(m.packageAvailable)
        m.submissionPackage.open()
        XCTAssertNotNil(m.submissionPackage.refusal)
        m.submissionPackage.close()
    }

    func testTheUnsavedTextIsPackedAndTheArchiveSaved() async throws {
        let (m, root) = try project()
        m.documents[0].text = main.replacingOccurrences(of: "lazy", with: "sleepy")
        XCTAssertTrue(m.project.isDirty("main.tex"))
        let record = try temp("record")
        let destination = record.appendingPathComponent("paper.zip")
        let state = open(m, cli: try fakeCLI(record: record, body: answer))
        state.start(to: destination)
        let directory = try XCTUnwrap(state.run?.directory)
        await waitUntil { !state.isRunning }
        guard case .done(let a, let url) = state.phase else { return XCTFail("\(state.phase)") }
        XCTAssertEqual(url, destination)
        XCTAssertEqual(a.files.map(\.path), ["main.tex"])
        XCTAssertEqual(a.leftOut, ["notes.txt"])
        XCTAssertEqual(try String(contentsOf: destination, encoding: .utf8), "archive")
        let args = try String(contentsOf: record.appendingPathComponent("args"), encoding: .utf8).split(separator: "\n").map(String.init)
        XCTAssertEqual(args.first, "pack")
        XCTAssertTrue(args.contains("--strip-comments"))
        XCTAssertTrue(args.last?.hasSuffix("/my paper/main.tex") == true, args.last ?? "")
        let names = try FileManager.default.contentsOfDirectory(atPath: record.path).filter { $0.hasPrefix("buffer-") }
        XCTAssertEqual(names.count, 1)
        XCTAssertTrue(try String(contentsOf: record.appendingPathComponent(names[0]), encoding: .utf8).contains("sleepy"))
        // Nothing written to the project; the private folder is gone.
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("main.tex"), encoding: .utf8), main)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path), ["main.tex"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.path))
        state.close()
        XCTAssertFalse(state.shown)
    }

    func testASavedDocumentNeedsNoOverlayAndCommentsMayStay() async throws {
        let (m, _) = try project()
        let record = try temp("record")
        let state = open(m, cli: try fakeCLI(record: record, body: answer))
        state.stripComments = false
        state.format = .tarGz
        state.start(to: record.appendingPathComponent("paper.tar.gz"))
        await waitUntil { !state.isRunning }
        let args = try String(contentsOf: record.appendingPathComponent("args"), encoding: .utf8)
        XCTAssertFalse(args.contains("--overlay"))
        XCTAssertFalse(args.contains("--strip-comments"))
        XCTAssertTrue(args.contains("/source.tar.gz\n"), args)
        state.close()
    }

    func testAFailureLeavesWhatWasThere() async throws {
        let (m, _) = try project()
        let record = try temp("record")
        let destination = record.appendingPathComponent("paper.zip")
        try "last year's".write(to: destination, atomically: true, encoding: .utf8)
        let state = open(m, cli: try fakeCLI(record: record, body: """
        echo 'flashtex: pack: typesetting' >&2
        echo 'flashtex: the paper reads /x/a.pdf by its full path' >&2
        exit 1
        """))
        state.start(to: destination)
        await waitUntil { !state.isRunning }
        XCTAssertEqual(state.phase, .failed("The paper reads /x/a.pdf by its full path"))
        XCTAssertEqual(try String(contentsOf: destination, encoding: .utf8), "last year's")
        state.again()
        XCTAssertEqual(state.phase, .choosing)
        state.close()
    }

    func testCancelWritesNothing() async throws {
        let (m, _) = try project()
        let record = try temp("record")
        let destination = record.appendingPathComponent("paper.zip")
        let state = open(m, cli: try fakeCLI(record: record, body: "exec sleep 30"))
        state.start(to: destination)
        XCTAssertTrue(state.isRunning)
        state.cancel()
        XCTAssertEqual(state.phase, .choosing)
        XCTAssertNotNil(state.note)
        await waitUntil(5) { CompareRun.registry.all.isEmpty }
        XCTAssertTrue(CompareRun.registry.all.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: destination.path))
        state.close()
    }
}
