import AppKit
import XCTest
import FlashTeXEditorCore
@testable import FlashTeXMac

/// File › Compare With… (CompareVersions.swift) with a fake `flashtex`:
/// the unsaved text reaches it through the overlay list, the arguments are
/// an array with the paths after `--`, each outcome (differences, none,
/// trouble) gives its state, Cancel stops the command line (SIGTERM, then
/// SIGKILL when it ignores that) and the private folder goes every time;
/// the project is never written. The rules themselves are tested in
/// EditorCoreCompareTests.
@MainActor
final class CompareVersionsTests: XCTestCase {
    private var dirs: [URL] = []

    override func tearDown() {
        for d in dirs { try? FileManager.default.removeItem(at: d) }
        dirs = []
        super.tearDown()
    }

    private let main = "\\documentclass{article}\n\\begin{document}\nThe lazy dog.\n\\end{document}\n"

    private func temp(_ name: String) throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("compare-\(name)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        dirs.append(d)
        return d
    }

    /// A project (a folder whose name starts with a dash) opened on main.tex,
    /// with unsaved text in its buffer, and an older copy beside it.
    private func project() throws -> (ShellModel, URL, URL) {
        _ = NSApplication.shared
        let base = try temp("project")
        let root = base.appendingPathComponent("-my paper")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try main.write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        let old = base.appendingPathComponent("old.tex")
        try main.write(to: old, atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        m.documents[0].text = main.replacingOccurrences(of: "lazy", with: "sleepy")
        return (m, root, old)
    }

    /// A fake `flashtex`: records its arguments, the overlay list and the
    /// buffers into `record`, then runs `body` (sh).
    private func fakeCLI(record: URL, body: String) throws -> URL {
        let script = record.appendingPathComponent("flashtex")
        let text = """
        #!/bin/sh
        rec='\(record.path)'
        printf '%s\\n' "$@" > "$rec/args"
        out=""; list=""
        while [ $# -gt 0 ]; do
          case "$1" in
            -o) out="$2"; shift ;;
            --overlay) list="$2"; shift ;;
          esac
          shift
        done
        [ -n "$list" ] && cp "$list" "$rec/list" && cp "$(dirname "$list")"/buffer-* "$rec/" 2>/dev/null
        dirname "$list" > "$rec/dir"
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

    private func start(_ m: ShellModel, cli: URL, old: URL) -> CompareState {
        let state = m.compare
        state.open()
        XCTAssertNil(state.refusal)
        state.cliOverride = cli
        state.hostOverride = cli // any executable: the fake never starts it
        state.choice = .path
        state.chosenPath = old
        XCTAssertTrue(state.canStart)
        state.start()
        return state
    }

    func testAnUnsavedDocumentIsRefused() {
        let m = ShellModel()
        XCTAssertFalse(m.compareAvailable)
        XCTAssertNotNil(CompareState.refusalReason(for: m))
        m.compare.open()
        XCTAssertNotNil(m.compare.refusal)
        XCTAssertFalse(m.compare.canStart)
        m.compare.close()
    }

    func testTheUnsavedTextReachesTheCommandLineAndTheChangesAreListed() async throws {
        let (m, root, old) = try project()
        let record = try temp("record")
        let cli = try fakeCLI(record: record, body: """
        echo 'flashtex: diff: preparing' >&2
        echo 'flashtex: diff: typesetting' >&2
        echo 'flashtex: diff: typeset OLD' >&2
        echo 'flashtex: diff: typeset NEW' >&2
        echo 'flashtex: diff: comparing' >&2
        echo 'flashtex: diff: marking' >&2
        echo 'flashtex: warning: NEW has 1 TeX error(s)' >&2
        printf 'fake-pdf' > "$out"
        echo '{"kind":"changed","page":1,"boxes":[{"page":1,"rect":[100,700,130,710]}],"old":"lazy","new":"sleepy","old_page":1}'
        echo '{"kind":"renumbered","page":1,"boxes":[],"old":"1","new":"2"}'
        exit 1
        """)
        let state = start(m, cli: cli, old: old)
        let directory = try XCTUnwrap(state.run?.directory)
        await waitUntil { !state.isRunning }
        guard case .different(let changes) = state.phase else { return XCTFail("\(state.phase)") }
        XCTAssertEqual(changes.map(\.kind), [.changed, .renumbered])
        XCTAssertEqual(state.pdf, Data("fake-pdf".utf8))
        XCTAssertEqual(state.warnings, ["NEW has 1 TeX error(s)"])
        XCTAssertEqual(state.baselineTitle, "old.tex")
        // The arguments: an array, both paths after "--".
        let args = try String(contentsOf: record.appendingPathComponent("args"), encoding: .utf8)
            .split(separator: "\n", omittingEmptySubsequences: false).map(String.init).dropLast()
        XCTAssertEqual(args.first, "diff")
        XCTAssertTrue(args.contains("--json"))
        XCTAssertTrue(args.contains("--progress"))
        XCTAssertEqual(Array(args.suffix(3)), ["--", old.path, root.appendingPathComponent("main.tex").path])
        // The overlay: main.tex, with the editor's text.
        let list = try Data(contentsOf: record.appendingPathComponent("list"))
        let parts = list.split(separator: 0, omittingEmptySubsequences: false).map { String(decoding: $0, as: UTF8.self) }
        XCTAssertEqual(parts.first, "main.tex")
        XCTAssertTrue(parts[1].hasPrefix(directory.path + "/"), "the buffer copy is in the private folder")
        let buffer = try String(contentsOf: record.appendingPathComponent(URL(fileURLWithPath: parts[1]).lastPathComponent), encoding: .utf8)
        XCTAssertTrue(buffer.contains("sleepy"))
        // Nothing written to the project; the private folder is gone.
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("main.tex"), encoding: .utf8), main)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path).sorted(), ["main.tex"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.path))
        XCTAssertTrue(CompareRun.registry.all.isEmpty)
        // Back to the choices, and closing clears the answer.
        state.compareAgain()
        XCTAssertEqual(state.phase, .choosing)
        state.close()
        XCTAssertFalse(state.shown)
    }

    func testAChangeIsGoneToAndTheAnswerStays() async throws {
        let (m, _, old) = try project()
        let cli = try fakeCLI(record: try temp("record"), body: """
        printf 'fake-pdf' > "$out"
        echo '{"kind":"changed","page":1,"boxes":[],"old":"lazy","new":"sleepy","file":"main.tex","line":3}'
        echo '{"kind":"changed","page":1,"boxes":[],"old":"One","new":"Two"}'
        exit 1
        """)
        let state = start(m, cli: cli, old: old)
        await waitUntil { !state.isRunning }
        guard case .different(let changes) = state.phase else { return XCTFail("\(state.phase)") }
        XCTAssertEqual(changes.map { state.canGo(to: $0) }, [true, false])
        XCTAssertFalse(state.canGo(to: nil))
        // Its line, though one was put in above it since.
        m.documents[0].text = "% new\n" + m.documents[0].text
        state.go(to: changes[0])
        XCTAssertFalse(state.shown)
        let selection = try XCTUnwrap(m.selection)
        XCTAssertEqual((m.documents[0].text as NSString).substring(with: selection.nsRange), "The sleepy dog.")
        // (SwiftUI may tell the sheet it closed)
        state.close()
        m.compareWith()
        XCTAssertTrue(state.shown)
        XCTAssertEqual(state.phase, .different(changes))
        XCTAssertEqual(state.selectedChange, 0)
        XCTAssertNotNil(state.pdf)
        // Done: the next time begins with the choices.
        state.close()
        XCTAssertEqual(state.phase, .choosing)
        XCTAssertNil(state.pdf)
    }

    func testNoDifferencesAndTrouble() async throws {
        let (m, _, old) = try project()
        let record = try temp("record")
        let same = try fakeCLI(record: record, body: "exit 0")
        var state = start(m, cli: same, old: old)
        await waitUntil { !state.isRunning }
        XCTAssertEqual(state.phase, .same)
        state.compareAgain()
        let failing = try fakeCLI(record: record, body: """
        echo 'flashtex-host: starting' >&2
        echo 'flashtex: OLD (old.tex): no PDF (failed): old.tex:3: error: Undefined control sequence' >&2
        exit 2
        """)
        state = start(m, cli: failing, old: old)
        await waitUntil { !state.isRunning }
        XCTAssertEqual(state.phase, .failed("OLD (old.tex): no PDF (failed): old.tex:3: error: Undefined control sequence"))
        state.close()
    }

    func testCancelStopsTheCommandLine() async throws {
        let (m, _, old) = try project()
        let record = try temp("record")
        let pidFile = record.appendingPathComponent("pid")
        // Ignores SIGTERM: the SIGKILL two seconds later ends it.
        let cli = try fakeCLI(record: record, body: """
        trap '' TERM
        echo $$ > '\(pidFile.path)'
        echo 'flashtex: diff: preparing' >&2
        while :; do sleep 0.1; done
        """)
        let state = start(m, cli: cli, old: old)
        let directory = try XCTUnwrap(state.run?.directory)
        await waitUntil { FileManager.default.fileExists(atPath: pidFile.path) }
        await waitUntil {
            if case .running(let p) = state.phase { return p.fraction > 0 }
            return false
        }
        let pid = try XCTUnwrap(Int32(String(contentsOf: pidFile, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)))
        state.cancel()
        XCTAssertEqual(state.phase, .choosing)
        XCTAssertEqual(state.note, "Cancelled.")
        await waitUntil(8) { kill(pid, 0) != 0 }
        XCTAssertNotEqual(kill(pid, 0), 0, "the command line is gone")
        await waitUntil(8) { !FileManager.default.fileExists(atPath: directory.path) }
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.path))
        XCTAssertEqual(state.phase, .choosing, "a cancelled run's end changes nothing")
        state.close()
    }

    func testClosingTheSheetStopsTheRun() async throws {
        let (m, _, old) = try project()
        let record = try temp("record")
        let cli = try fakeCLI(record: record, body: "exec sleep 30")
        let state = start(m, cli: cli, old: old)
        let directory = try XCTUnwrap(state.run?.directory)
        XCTAssertTrue(state.isRunning)
        state.close()
        XCTAssertFalse(state.shown)
        XCTAssertNil(state.run)
        await waitUntil(5) { CompareRun.registry.all.isEmpty }
        XCTAssertTrue(CompareRun.registry.all.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: directory.path))
    }

    func testTheCommandLineIsFoundLikeTheHost() {
        // FLASHTEX_CLI=none is not set here; whatever is found is executable.
        if let cli = EngineV3.locateCLI() {
            XCTAssertTrue(FileManager.default.isExecutableFile(atPath: cli.path))
            XCTAssertEqual(cli.lastPathComponent, "flashtex")
        }
    }
}
