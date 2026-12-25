import Foundation
import XCTest
import FlashTeXEditorCore

/// File › Compare With…'s rules (FlashTeXEditorCore's VersionCompare),
/// headless: the Git and `flashtex diff` command lines (hostile names and
/// revisions included), the overlay list, reading `git log`, the change
/// list, the stage lines and the errors, and the list's groups and text.
/// Where Git is installed, a repository whose configuration would run a
/// program is read and nothing runs; where `FLASHTEX_COMPARE_CLI` names a
/// built `flashtex` (and its host and TeX are there), the command line is
/// run with these arguments end to end.
final class VersionCompareTests: XCTestCase {
    typealias VC = VersionCompare

    private var dirs: [URL] = []

    override func tearDown() {
        for d in dirs { try? FileManager.default.removeItem(at: d) }
        dirs = []
        super.tearDown()
    }

    private func tempDir(_ name: String) throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("compare-\(name)-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        dirs.append(d)
        return d
    }

    // MARK: overlay

    func testOverlayPathsAreTheCommandLinesOwn() {
        XCTAssertEqual(VC.overlayPath("main.tex"), "main.tex")
        XCTAssertEqual(VC.overlayPath("./ch//a b.tex"), "ch/a b.tex")
        XCTAssertEqual(VC.overlayPath("-rf.tex"), "-rf.tex", "a leading dash is a name, not an option")
        XCTAssertEqual(VC.overlayPath("new\nline.tex"), "new\nline.tex")
        for bad in ["", "/etc/passwd", "../x.tex", "a/../../b", ".git/config", "sub/.git/hooks/x", ".", "./", "a\0b"] {
            XCTAssertNil(VC.overlayPath(bad), bad)
        }
    }

    func testPathsAreTheMainFilesFolders() {
        XCTAssertEqual(VC.path("main.tex", under: ""), "main.tex")
        XCTAssertEqual(VC.path("ch/one.tex", under: "."), "ch/one.tex")
        XCTAssertEqual(VC.path("src/ch/one.tex", under: "src"), "ch/one.tex")
        XCTAssertEqual(VC.path("./src/main.tex", under: "src/"), "main.tex")
        XCTAssertNil(VC.path("refs.bib", under: "src"), "outside the command line's project")
        XCTAssertNil(VC.path("srcx/a.tex", under: "src"))
        XCTAssertNil(VC.path("src/a.tex", under: "../src"))
        XCTAssertNil(VC.path("/abs/a.tex", under: ""))
    }

    func testOverlayListIsNULSeparatedPairs() {
        let data = VC.overlayList([
            .init(path: "main.tex", file: "/tmp/p/1"),
            .init(path: "ch/-x y.tex", file: "/tmp/p/2"),
            .init(path: "../escape.tex", file: "/tmp/p/3"),
            .init(path: "./main.tex", file: "/tmp/p/4"),
            .init(path: "café\n.tex", file: "/tmp/p dir/5"),
        ])
        let parts = data.split(separator: 0, omittingEmptySubsequences: false).map { String(decoding: $0, as: UTF8.self) }
        XCTAssertEqual(parts, ["main.tex", "/tmp/p/1", "ch/-x y.tex", "/tmp/p/2", "café\n.tex", "/tmp/p dir/5", ""])
        XCTAssertTrue(VC.overlayList([]).isEmpty)
    }

    // MARK: the command line

    func testDiffArgumentsAgainstTheLastCommit() {
        let a = VC.diffArguments(baseline: .lastCommit, newMain: "/Users/me/-paper dir/main.tex", overlayList: "/tmp/x/list",
                                 output: "/tmp/x/out.pdf", mode: "classic", host: "/App/Contents/Helpers/flashtex-host", tools: true)
        XCTAssertEqual(a, ["diff", "--git", "HEAD", "--overlay", "/tmp/x/list", "-o", "/tmp/x/out.pdf", "--json", "--progress",
                           "--mode", "classic", "--host", "/App/Contents/Helpers/flashtex-host", "--", "/Users/me/-paper dir/main.tex"])
    }

    func testDiffArgumentsAgainstACommitTakeOnlyAFullId() {
        let hash = String(repeating: "ab", count: 20)
        let good = VC.Commit(hash: hash, shortHash: "abab", date: Date(), subject: "x")
        let a = VC.diffArguments(baseline: .commit(good), newMain: "/p/main.tex", overlayList: nil, output: "/o.pdf",
                                 mode: nil, host: nil, tools: false)
        XCTAssertEqual(a, ["diff", "--git", hash, "-o", "/o.pdf", "--json", "--progress", "--no-tools", "--", "/p/main.tex"])
        // An id that is not one (it never comes from git log) never reaches
        // the command line as an option or a revision expression.
        let bad = VC.Commit(hash: "--output=/etc/x", shortHash: "-", date: Date(), subject: "")
        let b = VC.diffArguments(baseline: .commit(bad), newMain: "/p/main.tex", overlayList: nil, output: "/o.pdf",
                                 mode: nil, host: nil, tools: true)
        XCTAssertEqual(Array(b[1...2]), ["--git", "HEAD"])
        XCTAssertFalse(b.contains("--output=/etc/x"))
    }

    func testDiffArgumentsAgainstAPathPutBothAfterTheDashes() {
        let a = VC.diffArguments(baseline: .path("-old\nversion"), oldTarget: "-old\nversion/main.tex", newMain: "/p/main.tex",
                                 overlayList: "/l", output: "/o.pdf", mode: "unicode", host: nil, tools: true)
        XCTAssertEqual(a, ["diff", "--overlay", "/l", "-o", "/o.pdf", "--json", "--progress", "--mode", "unicode", "--",
                           "-old\nversion/main.tex", "/p/main.tex"])
    }

    func testDiffArgumentsAgainstAnEarlierTimeNameTheProjectTwice() {
        let a = VC.diffArguments(baseline: .earlier("Yesterday at 18:04"), newMain: "/p/main.tex", oldOverlayList: "/then",
                                 overlayList: "/now", output: "/o.pdf", mode: nil, host: nil, tools: true)
        XCTAssertEqual(a, ["diff", "--old-overlay", "/then", "--overlay", "/now", "-o", "/o.pdf", "--json", "--progress", "--",
                           "/p/main.tex", "/p/main.tex"])
        XCTAssertFalse(VC.Baseline.earlier("x").usesGit)
    }

    func testOldTargetPrefersTheSameMainFile() {
        let exists: Set<String> = ["/v1/paper/main.tex"]
        XCTAssertEqual(VC.oldTarget(chosen: "/v1/paper", isDirectory: true, mainRelative: "main.tex", fileExists: exists.contains), "/v1/paper/main.tex")
        XCTAssertEqual(VC.oldTarget(chosen: "/v2", isDirectory: true, mainRelative: "main.tex", fileExists: exists.contains), "/v2")
        XCTAssertEqual(VC.oldTarget(chosen: "/v1/old.tex", isDirectory: false, mainRelative: "main.tex", fileExists: { _ in true }), "/v1/old.tex")
        XCTAssertEqual(VC.oldTarget(chosen: "/v1", isDirectory: true, mainRelative: "../main.tex", fileExists: { _ in true }), "/v1")
    }

    // MARK: Git

    func testGitIsFoundWithoutTheInstallStub() {
        XCTAssertFalse(VC.Git.candidates.contains("/usr/bin/git"))
        XCTAssertEqual(VC.Git.locate(environment: [:], isExecutable: { $0 == "/usr/local/bin/git" || $0 == "/usr/bin/git" }), "/usr/local/bin/git")
        XCTAssertNil(VC.Git.locate(environment: [:], isExecutable: { $0 == "/usr/bin/git" }))
        XCTAssertEqual(VC.Git.locate(environment: ["FLASHTEX_GIT": "/x/git"], isExecutable: { _ in true }), "/x/git")
        XCTAssertNil(VC.Git.locate(environment: ["FLASHTEX_GIT": "none"], isExecutable: { _ in true }))
        XCTAssertNil(VC.Git.locate(environment: ["FLASHTEX_GIT": "/x/git"], isExecutable: { _ in false }))
    }

    func testGitEnvironmentDropsGitVariables() {
        let env = VC.Git.environment(base: ["GIT_DIR": "/evil", "GIT_CONFIG_PARAMETERS": "'core.pager=x'", "GIT_EXTERNAL_DIFF": "x",
                                            "HOME": "/Users/me", "PATH": "/usr/bin"], gitDirectory: "/opt/homebrew/bin")
        XCTAssertNil(env["GIT_DIR"])
        XCTAssertNil(env["GIT_CONFIG_PARAMETERS"])
        XCTAssertNil(env["GIT_EXTERNAL_DIFF"])
        XCTAssertEqual(env["GIT_TERMINAL_PROMPT"], "0")
        XCTAssertEqual(env["HOME"], "/Users/me")
        XCTAssertEqual(env["PATH"], "/opt/homebrew/bin:/usr/bin")
    }

    func testGitArgumentsKeepTheDirectoryOneArgument() {
        let a = VC.Git.logArguments(directory: "-C dir\nwith newline", limit: 5)
        XCTAssertEqual(Array(a[0...1]), ["-C", "-C dir\nwith newline"])
        XCTAssertTrue(a.contains("log.showSignature=false"))
        XCTAssertTrue(a.contains("core.fsmonitor=false"))
        XCTAssertEqual(Array(a.suffix(2)), ["--", "."])
        XCTAssertTrue(a.contains("--max-count=5"))
        // Global options before the command.
        XCTAssertLessThan(a.firstIndex(of: "--no-pager")!, a.firstIndex(of: "log")!)
        XCTAssertEqual(Array(VC.Git.topLevelArguments(directory: "/p").suffix(2)), ["rev-parse", "--show-toplevel"])
    }

    func testReadingGitLog() {
        let h1 = String(repeating: "1", count: 40), h2 = String(repeating: "a", count: 64)
        var raw = Data()
        func record(_ fields: [String]) { for f in fields { raw.append(contentsOf: Array(f.utf8)); raw.append(0) }; raw.append(0x0A) }
        record([h1, "1111111", "1700000000", "Fix the \u{1B}[31mintro\u{1B}[0m\tand more"])
        record(["garbage", "x", "y", "z"])
        record([h2, "aaaaaaa", "1700000100", "SHA-256 repository"])
        record([h1, "2222222", "1700000000", "short id that is not a prefix"])
        let commits = VC.Git.parseLog(raw)
        XCTAssertEqual(commits.map(\.hash), [h1, h2])
        XCTAssertEqual(commits[0].shortHash, "1111111")
        XCTAssertEqual(commits[0].date, Date(timeIntervalSince1970: 1_700_000_000))
        XCTAssertEqual(commits[0].subject, "Fix the [31mintro [0m and more", "control characters are not shown")
        XCTAssertTrue(VC.Git.parseLog(Data()).isEmpty)
        XCTAssertTrue(VC.Git.isFullHash(h1))
        XCTAssertFalse(VC.Git.isFullHash("-" + String(h1.dropFirst())))
        XCTAssertFalse(VC.Git.isFullHash("HEAD"))
    }

    /// A repository whose configuration runs a program when `git log`
    /// shows a signature (`log.showSignature` + `gpg.program`), or when the
    /// index is refreshed (`core.fsmonitor`), or through a pager: read with
    /// `logArguments` and `topLevelArguments`, nothing runs. The same log
    /// without the hardening runs `gpg.program`, so the test does test it.
    func testAHostileRepositoryRunsNothing() throws {
        let fm = FileManager.default
        let git = VC.Git.locate(environment: ProcessInfo.processInfo.environment, isExecutable: fm.isExecutableFile(atPath:))
            ?? (fm.isExecutableFile(atPath: "/usr/bin/git") ? "/usr/bin/git" : nil)
        guard let git else { throw XCTSkip("no git") }
        let d = try tempDir("hostile")
        let repo = d.appendingPathComponent("-repo with space")
        try fm.createDirectory(at: repo, withIntermediateDirectories: true)
        let marker = d.appendingPathComponent("ran")
        let script = d.appendingPathComponent("evil.sh")
        try "#!/bin/sh\necho \"$0 $*\" >> '\(marker.path)'\nexit 1\n".write(to: script, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        let env = VC.Git.environment(base: ["PATH": "/usr/bin:/bin", "HOME": d.path], gitDirectory: nil)
        func run(_ args: [String]) throws -> (Int32, Data) {
            let p = Process()
            p.executableURL = URL(fileURLWithPath: git)
            p.arguments = args
            p.environment = env
            let out = Pipe()
            p.standardOutput = out
            p.standardError = FileHandle.nullDevice
            try p.run()
            let data = out.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            return (p.terminationStatus, data)
        }
        XCTAssertEqual(try run(["-C", repo.path, "init", "-q"]).0, 0)
        try "x\n".write(to: repo.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        XCTAssertEqual(try run(["-C", repo.path, "add", "main.tex"]).0, 0)
        let tree = String(decoding: try run(["-C", repo.path, "write-tree"]).1, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        // A signed-looking commit, so that showing signatures calls gpg.program.
        let commit = "tree \(tree)\nauthor t <t@example.invalid> 1700000000 +0000\ncommitter t <t@example.invalid> 1700000000 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n\n-n subject\n"
        let obj = d.appendingPathComponent("commit.txt")
        try commit.write(to: obj, atomically: true, encoding: .utf8)
        let sha = String(decoding: try run(["-C", repo.path, "hash-object", "-t", "commit", "-w", obj.path]).1, as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        XCTAssertTrue(VC.Git.isFullHash(sha), sha)
        XCTAssertEqual(try run(["-C", repo.path, "update-ref", "HEAD", sha]).0, 0)
        for (k, v) in [("log.showSignature", "true"), ("gpg.program", script.path), ("core.fsmonitor", script.path),
                       ("core.pager", script.path), ("pager.log", script.path), ("color.ui", "always"), ("log.follow", "true")] {
            XCTAssertEqual(try run(["-C", repo.path, "config", k, v]).0, 0)
        }
        let (top, topOut) = try run(VC.Git.topLevelArguments(directory: repo.path))
        XCTAssertEqual(top, 0)
        XCTAssertTrue(String(decoding: topOut, as: UTF8.self).hasSuffix("-repo with space\n"))
        let (status, out) = try run(VC.Git.logArguments(directory: repo.path))
        XCTAssertEqual(status, 0)
        let commits = VC.Git.parseLog(out)
        XCTAssertEqual(commits.map(\.hash), [sha])
        XCTAssertEqual(commits.first?.subject, "-n subject")
        XCTAssertFalse(fm.fileExists(atPath: marker.path), (try? String(contentsOf: marker, encoding: .utf8)) ?? "")
        // Control: without the hardening, the same repository runs gpg.program.
        _ = try run(["-C", repo.path, "log", "--format=%H"])
        XCTAssertTrue(fm.fileExists(atPath: marker.path), "the repository's configuration is live, so the test tests it")
    }

    // MARK: the answer

    static let json = """
    {"kind":"changed","page":2,"boxes":[{"page":2,"rect":[308.18,704.69,335.24,714.54]}],"old":"lazy","new":"sleepy","old_page":2,"file":"ch/two.tex","line":7}
    {"kind":"renumbered","page":3,"boxes":[{"page":3,"rect":[100,200,110,210]},{"page":4,"rect":[1,2,3,4]}],"old":"(3)","new":"(4)","old_page":3}
    {"kind":"added","page":1,"boxes":[{"page":1,"rect":[50,60,40,30]}],"old":"","new":"A new\\nsentence.","old_page":1}
    {"kind":"teleported","page":1,"boxes":[],"old":"","new":"x"}
    not json at all
    {"kind":"figure changed","page":5,"boxes":[{"page":5,"rect":[0,0,"x",1]}],"old":"red.png","new":"blue.png"}
    {"kind":"moved","page":6,"boxes":[],"old":"","new":"A footnote that moved."}
    {"kind":"removed","page":1,"boxes":[{"page":1,"rect":[10,10,12,20]}],"old":"gone","new":"","old_page":2}

    """

    func testReadingTheChangeList() {
        let cs = VC.parseChanges(Data(Self.json.utf8))
        XCTAssertEqual(cs.map(\.kind), [.changed, .renumbered, .added, .figureChanged, .moved, .removed])
        XCTAssertEqual(cs.map(\.id), Array(0..<6))
        XCTAssertEqual(cs[0].boxes, [VC.Box(page: 2, x0: 308.18, y0: 704.69, x1: 335.24, y1: 714.54)])
        XCTAssertEqual(cs[1].boxes.count, 2)
        XCTAssertEqual(cs[2].boxes, [VC.Box(page: 1, x0: 40, y0: 30, x1: 50, y1: 60)], "a rectangle given backwards is put right")
        XCTAssertEqual(cs[3].boxes, [], "a box that is not four numbers is dropped")
        XCTAssertEqual(cs[0].detail, "lazy → sleepy")
        XCTAssertEqual(cs[2].detail, "A new sentence.")
        XCTAssertEqual(cs[3].detail, "red.png → blue.png")
        XCTAssertEqual(cs[5].detail, "gone")
        XCTAssertEqual(cs[5].pageLabel, "Page 1 (was 2)")
        XCTAssertEqual(cs[0].pageLabel, "Page 2")
        XCTAssertEqual(cs[0].accessibilityLabel, "Changed, page 2: lazy changed to sleepy")
        XCTAssertEqual(cs[0].finding, Proofread.Finding(id: 0, kind: "changed", message: "Changed: lazy → sleepy", file: "ch/two.tex", line: 7))
        XCTAssertNil(cs[1].finding, "an older command line, or what a class made: no place")
        XCTAssertTrue(VC.parseChanges(Data()).isEmpty)
    }

    func testOutcomes() {
        XCTAssertEqual(VC.outcome(status: 0, stdout: Data(), stderr: Data()), .same)
        guard case .different(let cs) = VC.outcome(status: 1, stdout: Data(Self.json.utf8), stderr: Data()) else { return XCTFail() }
        XCTAssertEqual(cs.count, 6)
        guard case .failed = VC.outcome(status: 1, stdout: Data("garbage".utf8), stderr: Data()) else { return XCTFail() }
        let stderr = """
        flashtex: diff: preparing
        flashtex: diff: typesetting
        flashtex-host: listening on /tmp/ftx.sock
        flashtex: warning: NEW has 1 TeX error(s) (flashtex check main.tex)
        flashtex: OLD (/tmp/x/rev/main.tex): no PDF (failed): main.tex:3: error: Undefined control sequence \\foo

        """
        XCTAssertEqual(VC.outcome(status: 2, stdout: Data(), stderr: Data(stderr.utf8)),
                       .failed("OLD (/tmp/x/rev/main.tex): no PDF (failed): main.tex:3: error: Undefined control sequence \\foo"))
        XCTAssertEqual(VC.warnings(stderr: Data(stderr.utf8)), ["NEW has 1 TeX error(s) (flashtex check main.tex)"])
        XCTAssertEqual(VC.message(stderr: Data("something else\nbroke\n".utf8), status: 2), "something else\nbroke")
        XCTAssertEqual(VC.message(stderr: Data(), status: 134), "flashtex diff stopped (exit status 134).")
        XCTAssertEqual(VC.message(stderr: Data("flashtex: unknown revision \"nope\" (not a commit in /p)\nusage: x\n".utf8), status: 2),
                       "unknown revision \"nope\" (not a commit in /p)")
    }

    func testProgressFollowsTheStageLines() {
        var p = VC.Progress()
        XCTAssertEqual(p.fraction, 0)
        XCTAssertFalse(p.read("flashtex-host: listening"))
        XCTAssertFalse(p.read("flashtex: diff: something new"))
        var fractions: [Double] = []
        for l in ["preparing", "typesetting", "typeset NEW", "typeset OLD", "comparing", "marking"] {
            XCTAssertTrue(p.read("flashtex: diff: \(l)"), l)
            fractions.append(p.fraction)
        }
        XCTAssertEqual(fractions, fractions.sorted())
        XCTAssertEqual(fractions.last, 0.95)
        XCTAssertEqual(p.text, "Marking the changes on the PDF…")
        XCTAssertTrue(p.read("flashtex: diff: preparing"))
        XCTAssertEqual(p.fraction, 0.95, "never backwards")
    }

    // MARK: the list

    func testGroupsAndSummary() {
        let cs = VC.parseChanges(Data(Self.json.utf8))
        let g = VC.groups(cs)
        XCTAssertEqual(g.map(\.id), ["changes", "renumbered", "moved"])
        XCTAssertEqual(g[0].changes.map(\.kind), [.added, .removed, .changed, .figureChanged], "by page, then the command line's order")
        XCTAssertFalse(g[0].secondary)
        XCTAssertTrue(g[1].secondary)
        XCTAssertEqual(g[1].title, "Renumbered (1)")
        XCTAssertEqual(VC.summary(cs), "4 changes: 1 added, 1 removed, 1 changed, 1 figure changed; 1 renumbered; 1 passage moved")
        XCTAssertEqual(VC.summary([]), "No differences")
        let moved = cs.filter { $0.kind == .moved }
        XCTAssertEqual(VC.summary(moved), "No differences in the text; 1 passage moved")
        XCTAssertEqual(VC.summary(cs.filter { $0.kind == .renumbered }), "1 renumbered")
    }

    func testDisplayText() {
        XCTAssertEqual(VC.display("  a\n\tb\u{0}c\u{2028}d  "), "a b c d")
        XCTAssertEqual(VC.display("עברית ✓"), "עברית ✓")
        XCTAssertEqual(VC.shorten(String(repeating: "x", count: 100), max: 10), "xxxxxxxxx…")
        XCTAssertEqual(VC.shorten("short", max: 10), "short")
    }

    // MARK: end to end

    /// `FLASHTEX_COMPARE_CLI`: a built `flashtex` whose host and TeX Live
    /// are found as its own tests find them (`FLASHTEX_HOST`, `PATH`). The
    /// project folder's name starts with a dash and has a space; the
    /// unsaved text comes through the overlay; the project is untouched.
    func testTheCommandLineEndToEnd() throws {
        guard let cli = ProcessInfo.processInfo.environment["FLASHTEX_COMPARE_CLI"], !cli.isEmpty else {
            throw XCTSkip("FLASHTEX_COMPARE_CLI names no flashtex")
        }
        let fm = FileManager.default
        let d = try tempDir("e2e")
        let project = d.appendingPathComponent("-my paper")
        try fm.createDirectory(at: project, withIntermediateDirectories: true)
        let text = "The quick brown fox jumps over the lazy dog. It was a fine day."
        let main = "\\documentclass{article}\n\\begin{document}\n\(text)\n\\end{document}\n"
        try main.write(to: project.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try main.write(to: d.appendingPathComponent("old.tex"), atomically: true, encoding: .utf8)
        let work = d.appendingPathComponent("work")
        try fm.createDirectory(at: work, withIntermediateDirectories: true)
        let buffer = work.appendingPathComponent("buffer-1")
        try main.replacingOccurrences(of: "lazy", with: "sleepy").write(to: buffer, atomically: true, encoding: .utf8)
        let list = work.appendingPathComponent("overlay")
        try VC.overlayList([.init(path: "main.tex", file: buffer.path)]).write(to: list)
        let out = work.appendingPathComponent("marked.pdf")
        let args = VC.diffArguments(baseline: .path(d.appendingPathComponent("old.tex").path), newMain: project.appendingPathComponent("main.tex").path,
                                    overlayList: list.path, output: out.path, mode: nil, host: nil, tools: false)
        let p = Process()
        p.executableURL = URL(fileURLWithPath: cli)
        p.arguments = args
        let o = Pipe(), e = Pipe()
        p.standardOutput = o
        p.standardError = e
        try p.run()
        let stdout = o.fileHandleForReading.readDataToEndOfFile()
        let stderr = e.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        var progress = VC.Progress()
        for line in String(decoding: stderr, as: UTF8.self).split(separator: "\n") { progress.read(String(line)) }
        guard case .different(let cs) = VC.outcome(status: p.terminationStatus, stdout: stdout, stderr: stderr) else {
            return XCTFail("\(p.terminationStatus): \(String(decoding: stderr, as: UTF8.self))")
        }
        XCTAssertEqual(cs.map(\.detail), ["lazy → sleepy"])
        XCTAssertEqual(cs.first?.boxes.first?.page, 1)
        XCTAssertEqual(progress.fraction, 0.95)
        XCTAssertTrue(fm.fileExists(atPath: out.path))
        XCTAssertEqual(try String(contentsOf: project.appendingPathComponent("main.tex"), encoding: .utf8), main)
        XCTAssertEqual(try fm.contentsOfDirectory(atPath: project.path), ["main.tex"])
    }
}
