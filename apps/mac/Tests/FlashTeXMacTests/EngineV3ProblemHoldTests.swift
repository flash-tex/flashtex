import XCTest
import FlashTeXDisplayListV3
import FlashTeXProtocol
@testable import FlashTeXMac

/// A half-typed `\begin{item` does not fill Problems with things that are
/// not wrong, and never hides what is (EngineV3ProblemHold).
@MainActor
final class EngineV3ProblemHoldTests: XCTestCase {
    private var env = EnvironmentOverride()

    override func setUp() async throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", FileManager.default.temporaryDirectory.appendingPathComponent("problem-hold-\(getpid())").path)
        env.set("FLASHTEX_HOST", "none") // the test feeds the session
    }

    override func tearDown() async throws { env.restore() }

    private static let before = "\\documentclass{article}\n\\begin{document}\n"
    private static let after = "\n\\cite{knuth}\n\\end{document}\n"
    private static let shown = row("warning", "Reference `fig' undefined", line: 4)
    private static let halfTyped = [row("error", "Environment item undefined", line: 3), row("warning", "Citation `knuth' undefined", line: 4)]

    private static func row(_ severity: String, _ message: String, line: Int) -> DL3JSON {
        .object(["severity": .string(severity), "message": .string(message), "file": .string("main.tex"), "line": .int(Int64(line))])
    }

    /// A compile's frames: STARTED, its rows, DONE.
    private func compile(_ model: ShellModel, _ id: Int, _ rows: [DL3JSON]) {
        let s = model.engineV3
        s.handle(.started(.object(["id": .int(Int64(id)), "keep": .bool(true)])))
        for r in rows { s.handle(.diagnostic(r)) }
        s.handle(.done(.object(["id": .int(Int64(id)), "status": .string("ok"), "pages": .int(1)]), compileID: id))
    }

    /// The author types `name` on line 3; the caret is at its end.
    private func type(_ model: ShellModel, _ name: String, tail: String = "") {
        model.updateActiveText(Self.before + name + tail + Self.after)
        model.caretUTF16 = (Self.before + name).utf16.count
    }

    /// A document whose last compile showed one warning, with `\begin{item`
    /// typed since and its compile finished.
    private func halfTypedModel(pause: TimeInterval = 60) -> ShellModel {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: Self.before + Self.after, named: "main.tex")
        model.engineV3Enabled = true
        model.flushChrome()
        model.engineV3.problemHold.pause = pause
        compile(model, 1, [Self.shown])
        XCTAssertEqual(messages(model), ["Reference `fig' undefined"])
        type(model, "\\begin{item", tail: "}")
        compile(model, 2, Self.halfTyped)
        return model
    }

    private func messages(_ model: ShellModel) -> [String] { model.engineV3Diagnostics.map(\.message) }

    private func waitUntil(_ what: String, timeout: TimeInterval = 10, _ cond: @MainActor () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while !cond() {
            if Date() > deadline { XCTFail("timed out waiting for \(what)"); return }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }

    func testTheLastProblemsStayWhileTheNameIsTyped() {
        let model = halfTypedModel()
        defer { model.engineV3.stop() }
        XCTAssertEqual(messages(model), ["Reference `fig' undefined"], "the half-typed name's rows are not shown")
        XCTAssertEqual(model.engineV3.errorCount, 0)
        XCTAssertEqual(model.engineV3.warningCount, 1)
        XCTAssertNil(model.engineV3.firstError)
        // The kept row is still underlined on its own line, moved by what was typed.
        let mark = model.editorMarks.first
        let text = model.activeText as NSString
        XCTAssertEqual(mark.map { text.substring(with: text.lineRange(for: NSRange(location: $0.nsRange.location, length: 0))) }, "\\cite{knuth}\n")
        XCTAssertNil(model.fixCompiledRevision, "a fix of the older rows is not offered on the newer text")
    }

    func testTheFinishedNamesCompileReplacesWhatWasHeld() {
        let model = halfTypedModel()
        defer { model.engineV3.stop() }
        type(model, "\\begin{itemize}")
        compile(model, 3, [Self.row("error", "\\begin{itemize} ended by \\end{document}", line: 5)])
        XCTAssertEqual(messages(model).count, 1)
        XCTAssertTrue(messages(model)[0].contains("itemize"), "\(messages(model))")
        XCTAssertEqual(model.engineV3.errorCount + model.engineV3.warningCount, 1)
        XCTAssertNil(model.engineV3.problemHold.held)
    }

    /// The caret leaves the unfinished name without an edit: the true result shows.
    func testLeavingTheNameShowsTheTrueResult() async throws {
        let model = halfTypedModel()
        defer { model.engineV3.stop() }
        model.caretUTF16 = 3
        try await waitUntil("the held rows") { self.messages(model).count == 2 }
        XCTAssertEqual(model.engineV3.errorCount + model.engineV3.warningCount, 2)
        XCTAssertNotNil(model.fixCompiledRevision)
    }

    /// The author stops typing with the caret still in the name: the true result shows.
    func testAPauseShowsTheTrueResult() async throws {
        let model = halfTypedModel(pause: 0.3)
        defer { model.engineV3.stop() }
        try await waitUntil("the held rows") { self.messages(model).count == 2 }
        XCTAssertEqual(model.engineV3.errorCount + model.engineV3.warningCount, 2)
        XCTAssertTrue(inName(model), "the caret never left the name")
    }

    private func inName(_ model: ShellModel) -> Bool {
        EngineV3ProblemHold.inEnvironmentName(model.activeText as NSString, caret: model.caretUTF16)
    }

    private static let realError = row("error", "Undefined control sequence \\foo", line: 4)

    /// A real error elsewhere that was listed stays listed on every compile
    /// of the unfinished name.
    func testARealErrorElsewhereStaysWhileTheNameIsTyped() {
        let model = halfTypedModel()
        defer { model.engineV3.stop() }
        type(model, "")
        compile(model, 3, [Self.realError])
        XCTAssertEqual(messages(model).count, 1)
        for (id, name) in [(4, "\\begin{i"), (5, "\\begin{it"), (6, "\\begin{ite")] {
            type(model, name, tail: "}")
            compile(model, id, Self.halfTyped + [Self.realError])
            XCTAssertEqual(messages(model).count, 1, name)
            XCTAssertTrue(messages(model).first?.contains("\\foo") == true, "\(messages(model))")
            XCTAssertEqual(model.engineV3.errorCount + model.engineV3.warningCount, 1, name) // (one TeX recovers from counts as a warning)
        }
    }

    /// A new real error elsewhere, first reported by a compile of the
    /// unfinished name, shows with the name still unfinished.
    func testANewRealErrorElsewhereShowsWithTheNameUnfinished() async throws {
        let model = halfTypedModel(pause: 0.3)
        defer { model.engineV3.stop() }
        type(model, "\\begin{ite", tail: "}")
        compile(model, 3, Self.halfTyped + [Self.realError])
        try await waitUntil("the new error") { self.messages(model).contains { $0.contains("\\foo") } }
        XCTAssertTrue(inName(model), "the caret never left the name")
        XCTAssertEqual(messages(model).count, 3)
        XCTAssertEqual(model.engineV3.errorCount + model.engineV3.warningCount, 3)
    }

    /// ⌘B asks for the result now.
    func testCompileCommandShowsTheTrueResult() async throws {
        let model = halfTypedModel()
        defer { model.engineV3.stop() }
        model.engineV3.recheckHeldProblems(asked: true)
        try await waitUntil("the held rows") { self.messages(model).count == 2 }
        compile(model, 3, Self.halfTyped)
        XCTAssertNil(model.engineV3.problemHold.held, "its compile is not held either")
    }

    /// A caret put in a name without typing holds nothing.
    func testOnlyTypingHolds() {
        let model = halfTypedModel()
        defer { model.engineV3.stop() }
        model.engineV3.problemHold.lastEditNs = 0
        compile(model, 3, Self.halfTyped)
        XCTAssertEqual(messages(model).count, 2)
    }

    func testAnotherProjectDropsWhatWasHeld() {
        let model = halfTypedModel()
        model.engineV3.stop()
        XCTAssertNil(model.engineV3.problemHold.held)
        XCTAssertTrue(messages(model).isEmpty)
    }

    func testWhereAnEnvironmentNameIs() {
        func at(_ marked: String) -> Bool {
            let caret = (marked as NSString).range(of: "|").location
            return EngineV3ProblemHold.inEnvironmentName(marked.replacingOccurrences(of: "|", with: "") as NSString, caret: caret)
        }
        for yes in ["\\begin{|", "\\begin{ite|", "\\begin{ite|}", "x \\end{align*|}", "\\begin|", "é😀\\begin{thé|orème}"] { XCTAssertTrue(at(yes), yes) }
        for no in ["|", "\\begin{item}|", "\\beg|", "\\textbf{ite|}", "\\begin{a}\nb|", "\\begin{a\nb|", "\\\\begin{a|", "\\begin{tabular}{l|"] { XCTAssertFalse(at(no), no) }
    }
}
