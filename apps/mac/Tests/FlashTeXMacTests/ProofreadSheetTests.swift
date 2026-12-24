import AppKit
import XCTest
import FlashTeXEditorCore
@testable import FlashTeXMac

/// File › Check Before Submitting… (ProofreadSheet.swift) with a fake
/// `flashtex`: the unsaved text reaches it, a finding goes to its line (also
/// after edits, and in a file that is not open) or to its page, the list
/// stays for the next, and nothing is written. The rules are tested in
/// EditorCoreCompareTests, the process in CompareVersionsTests.
@MainActor
final class ProofreadSheetTests: XCTestCase {
    private var dirs: [URL] = []

    override func tearDown() {
        for d in dirs { try? FileManager.default.removeItem(at: d) }
        dirs = []
        super.tearDown()
    }

    private let main = "\\documentclass{article}\n\\begin{document}\nThe the dog.\n\\input{part}\n\\end{document}\n"

    private func temp(_ name: String) throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("proofread-\(name)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        dirs.append(d)
        return d
    }

    private func project() throws -> (ShellModel, URL) {
        _ = NSApplication.shared
        let root = try temp("project").appendingPathComponent("my paper")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try main.write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "One.\nTODO: two.\n".write(to: root.appendingPathComponent("part.tex"), atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        return (m, root)
    }

    /// Records its arguments and any buffers, then runs `body` (sh).
    private func fakeCLI(record: URL, body: String) throws -> URL {
        let script = record.appendingPathComponent("flashtex")
        let text = """
        #!/bin/sh
        rec='\(record.path)'
        printf '%s\\n' "$@" >> "$rec/args"
        while [ $# -gt 0 ]; do
          case "$1" in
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

    private func open(_ m: ShellModel, cli: URL) -> ProofreadState {
        let state = m.proofread
        state.cliOverride = cli
        state.hostOverride = cli // any executable: the fake never starts it
        m.checkBeforeSubmitting()
        XCTAssertNil(state.refusal)
        return state
    }

    private let answer = """
        echo 'flashtex: proofread: typesetting' >&2
        echo 'flashtex: proofread: reading' >&2
        echo '{"kind":"repeated-word","message":"twice","file":"main.tex","line":3}'
        echo '{"kind":"leftover","message":"a note","file":"part.tex","line":2}'
        echo '{"kind":"low-resolution","message":"coarse","page":2}'
        echo '{"kind":"error","message":"elsewhere","file":"/usr/x.sty","line":2}'
        exit 1
        """

    func testAnUnsavedDocumentIsRefused() {
        let m = ShellModel()
        XCTAssertFalse(m.proofreadAvailable)
        m.checkBeforeSubmitting()
        XCTAssertNotNil(m.proofread.refusal)
        XCTAssertFalse(m.proofread.isRunning)
        m.proofread.close()
    }

    func testTheUnsavedTextIsCheckedAndTheListStays() async throws {
        let (m, root) = try project()
        m.documents[0].text = main.replacingOccurrences(of: "dog", with: "cat")
        let record = try temp("record")
        let state = open(m, cli: try fakeCLI(record: record, body: answer))
        let directory = try XCTUnwrap(state.run?.directory)
        await waitUntil { !state.isRunning }
        guard case .done(let found) = state.phase else { return XCTFail("\(state.phase)") }
        XCTAssertEqual(found.map(\.kind), ["repeated-word", "leftover", "low-resolution", "error"])
        XCTAssertEqual(found.map { state.canGo(to: $0) }, [true, true, true, false])
        let args = try String(contentsOf: record.appendingPathComponent("args"), encoding: .utf8).split(separator: "\n").map(String.init)
        XCTAssertEqual(args.first, "proofread")
        XCTAssertTrue(args.last?.hasSuffix("/my paper/main.tex") == true, args.last ?? "")
        let names = try FileManager.default.contentsOfDirectory(atPath: record.path).filter { $0.hasPrefix("buffer-") }
        XCTAssertEqual(names.count, 1)
        XCTAssertTrue(try String(contentsOf: record.appendingPathComponent(names[0]), encoding: .utf8).contains("cat"))
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("main.tex"), encoding: .utf8), main)
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.path))

        // Its line, though lines were put in above it since.
        m.documents[0].text = "% new\n% new\n" + m.documents[0].text
        state.go(to: found[0])
        XCTAssertFalse(state.shown)
        XCTAssertEqual(state.selected, 0)
        let selection = try XCTUnwrap(m.selection)
        XCTAssertEqual((m.documents[0].text as NSString).substring(with: selection.nsRange), "The the cat.")

        // Opened again: the same list, nothing run again; Check Again runs.
        m.checkBeforeSubmitting()
        XCTAssertEqual(state.phase, .done(found))
        state.start()
        XCTAssertTrue(state.isRunning)
        await waitUntil { !state.isRunning }
        XCTAssertNil(state.selected)
        let runs = try String(contentsOf: record.appendingPathComponent("args"), encoding: .utf8).components(separatedBy: "proofread\n").count - 1
        XCTAssertEqual(runs, 2)
        state.close()
    }

    func testAFileThatIsNotOpenAndAPage() async throws {
        let (m, _) = try project()
        let state = open(m, cli: try fakeCLI(record: try temp("record"), body: answer))
        await waitUntil { !state.isRunning }
        guard case .done(let found) = state.phase else { return XCTFail("\(state.phase)") }
        state.go(to: found[1])
        await waitUntil { m.activePath == "part.tex" && m.selection?.path == "part.tex" }
        XCTAssertEqual(m.activePath, "part.tex")
        let selection = try XCTUnwrap(m.selection)
        XCTAssertEqual((m.activeText as NSString).substring(with: selection.nsRange), "TODO: two.")
        let token = m.caretFollow.request?.token ?? 0
        state.go(to: found[2])
        XCTAssertEqual(m.caretFollow.request?.target.page, 1)
        XCTAssertGreaterThan(m.caretFollow.request?.token ?? 0, token)
        XCTAssertFalse(m.caretFollow.isArmed, "the next compile leaves the preview there")
        state.go(to: found[3]) // a package's file: nowhere to go
        XCTAssertEqual(state.selected, found[2].id)
        state.close()
    }

    func testAFailureSaysWhyAndCancelStops() async throws {
        let (m, _) = try project()
        let state = open(m, cli: try fakeCLI(record: try temp("record"), body: "echo 'flashtex: no PDF (error)' >&2; exit 2"))
        await waitUntil { !state.isRunning }
        XCTAssertEqual(state.phase, .failed("No PDF (error)"))
        state.cliOverride = try fakeCLI(record: try temp("record"), body: "exec sleep 30")
        state.start()
        XCTAssertTrue(state.isRunning)
        state.close()
        XCTAssertEqual(state.phase, .idle)
        XCTAssertFalse(state.shown)
        await waitUntil(5) { CompareRun.registry.all.isEmpty }
        XCTAssertTrue(CompareRun.registry.all.isEmpty)
    }
}
