import FlashTeXAccessibility
import FlashTeXProtocol
import XCTest
@testable import FlashTeXMac

/// The choices for a missing `\input` file: a file of that name elsewhere in
/// the project first, a new empty one last. Undoing a move in the text left
/// the file where it was moved to, and Create then made a second, empty one.
@MainActor
final class MissingFileChoicesTests: XCTestCase {
    private var root: URL!
    private var model: ShellModel!
    private let main = "\\input{chapters/one}\n\\input{notes}\n"

    override func setUp() async throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("missing-\(UUID().uuidString)")
        try write("main.tex", main)
        try write("chapters/one.tex", "One.\n")
        try write("notes.tex", "Notes.\n")
        model = ShellModel()
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex")), .opened)
    }

    override func tearDown() async throws {
        model.files.detachHelper()
        model = nil
        try? FileManager.default.removeItem(at: root)
    }

    private func write(_ path: String, _ text: String) throws {
        let url = root.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: url, atomically: true, encoding: .utf8)
    }

    private func read(_ path: String) -> String? { try? String(contentsOf: root.appendingPathComponent(path), encoding: .utf8) }
    private func text(_ path: String) -> String? { model.documents.first { $0.path == path }?.text }

    private func fix(from: String = "main.tex") throws -> MissingIncludeFix.QuickFix {
        let d = RuntimeV1.Diagnostic(severity: .error, message: "LaTeX Error: File `chapters/one.tex' not found.",
                                     source: .init(path: from, startByte: 0, endByte: 20), recovery: nil)
        return try XCTUnwrap(MissingIncludeFix.quickFix(for: d, projectRoot: model.project.projectRoot))
    }

    private func choices(_ fix: MissingIncludeFix.QuickFix) throws -> [MissingIncludeFix.Choice] {
        MissingIncludeFix.choices(for: fix, places: MissingIncludeFix.places(for: fix, under: try XCTUnwrap(model.project.projectRoot)))
    }

    func testAMoveUndoneInTheTextPointsBackAtTheMovedFile() async throws {
        guard case .moved = await model.project.moveDocument("chapters/one.tex", intoFolder: "appendix") else { return XCTFail(model.project.status) }
        XCTAssertEqual(text("main.tex"), "\\input{appendix/one}\n\\input{notes}\n")
        model.updateActiveText(main) // the undo
        let fix = try fix()
        XCTAssertEqual(try choices(fix), [.use("appendix/one.tex"), .create("chapters/one.tex")])

        await model.project.resolveMissingInclude(fix, .use("appendix/one.tex"))
        XCTAssertEqual(text("main.tex"), "\\input{appendix/one}\n\\input{notes}\n", model.project.status)
        XCTAssertEqual(read("appendix/one.tex"), "One.\n")
        XCTAssertNil(read("chapters/one.tex"), "no second file")
        XCTAssertEqual(model.activePath, "main.tex")
    }

    func testEveryFileOfTheNameIsOfferedAndCreateComesLast() throws {
        try FileManager.default.removeItem(at: root.appendingPathComponent("chapters/one.tex"))
        let fix = try fix()
        XCTAssertEqual(try choices(fix), [.create("chapters/one.tex")])
        for path in ["old/one.tex", "appendix/deep/one.tex", "one.tex", "old/one.bib", "old/someone.tex", "build/one.tex", ".hidden/one.tex"] { try write(path, "x") }
        XCTAssertEqual(try choices(fix), [.use("appendix/deep/one.tex"), .use("old/one.tex"), .use("one.tex"), .create("chapters/one.tex")])
        XCTAssertEqual(MissingIncludeFix.Choice.use("one.tex").title, "Use one.tex")
    }

    /// The file that refers to it is opened, so the change can be undone; it isn't written behind the user's back.
    func testAReferenceInAFileThatIsNotOpenIsChangedInItsTab() async throws {
        try write("notes.tex", "Notes.\n\\input{chapters/one.tex}\n")
        try FileManager.default.removeItem(at: root.appendingPathComponent("chapters/one.tex"))
        try write("old/one.tex", "One.\n")
        await model.project.resolveMissingInclude(try fix(from: "notes.tex"), .use("old/one.tex"))
        XCTAssertEqual(text("notes.tex"), "Notes.\n\\input{old/one.tex}\n", model.project.status)
        XCTAssertEqual(read("notes.tex"), "Notes.\n\\input{chapters/one.tex}\n")
        XCTAssertTrue(model.project.isDirty("notes.tex"))
        XCTAssertEqual(text("main.tex"), main, "only the file the problem is in")
    }

    func testUseRefusesAFileThatIsGoneAndChangesNothing() async throws {
        try FileManager.default.removeItem(at: root.appendingPathComponent("chapters/one.tex"))
        await model.project.resolveMissingInclude(try fix(), .use("old/one.tex"))
        XCTAssertEqual(text("main.tex"), main)
        XCTAssertEqual(model.project.status, "main.tex still refers to chapters/one.tex: old/one.tex is no longer there")
    }

    func testCreateNeverReplacesAFile() async throws {
        let one = root.appendingPathComponent("chapters/one.tex")
        try FileManager.default.removeItem(at: one)
        let fix = try fix()
        try write("chapters/one.tex", "Written meanwhile.\n")
        await model.project.resolveMissingInclude(fix, .create("chapters/one.tex"))
        XCTAssertEqual(read("chapters/one.tex"), "Written meanwhile.\n")
        // A link whose target is missing doesn't count as a file, but is not replaced either.
        try FileManager.default.removeItem(at: one)
        try FileManager.default.createSymbolicLink(at: one, withDestinationURL: root.appendingPathComponent("elsewhere.tex"))
        await model.project.resolveMissingInclude(fix, .create("chapters/one.tex"))
        XCTAssertEqual(try FileManager.default.destinationOfSymbolicLink(atPath: one.path), root.appendingPathComponent("elsewhere.tex").path)
        XCTAssertNil(read("elsewhere.tex"))
    }

    /// The tree's row asks when the file may only have moved, and creates at once when it can't have.
    func testTheTreesMissingRowAsksWhenAFileOfThatNameIsElsewhere() async throws {
        try FileManager.default.removeItem(at: root.appendingPathComponent("chapters/one.tex"))
        try write("old/one.tex", "One.\n")
        let fix = try fix()
        await model.scaffold.openMissingFile("chapters/one", from: "main.tex")
        XCTAssertEqual(model.scaffold.sheet, .missingFile(fix, places: ["old/one.tex"], from: ["main.tex"]))
        XCTAssertNil(read("chapters/one.tex"), "asked, not created")
        XCTAssertEqual(text("main.tex"), main)
        await model.scaffold.resolveMissingFile(fix, .use("old/one.tex"), in: ["main.tex"])
        XCTAssertNil(model.scaffold.sheet)
        XCTAssertEqual(text("main.tex"), "\\input{old/one}\n\\input{notes}\n")
        XCTAssertNil(read("chapters/one.tex"))

        model.updateActiveText("\\input{brand/new}\n")
        await model.scaffold.openMissingFile("brand/new", from: "main.tex")
        XCTAssertNil(model.scaffold.sheet)
        XCTAssertEqual(read("brand/new.tex"), "")
        XCTAssertEqual(model.activePath, "brand/new.tex")
    }

    /// Two chapters load a file that was moved, and the change was undone in both: one row, one answer.
    func testAFileMissingInTwoChaptersIsOneRow() async throws {
        try write("main.tex", "\\input{notes}\n\\input{more}\n")
        try write("notes.tex", "\\input{chapters/one}\n")
        try write("more.tex", "\\input{chapters/one.tex}\n")
        try FileManager.default.createDirectory(at: root.appendingPathComponent("old"), withIntermediateDirectories: true)
        try FileManager.default.moveItem(at: root.appendingPathComponent("chapters/one.tex"), to: root.appendingPathComponent("old/one.tex"))
        model.files.detachHelper()
        model = ShellModel()
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        let rows = ProjectSection.rows(listing: [], kinds: model.documentKinds, closure: model.project.discoverClosure(), activePath: "main.tex")
            .filter { $0.id.hasPrefix("missing:") }
        XCTAssertEqual(rows.map(\.title), ["chapters/one.tex — missing, create"])
        XCTAssertEqual(rows.first?.accessibilityLabel, "chapters/one.tex, missing, included from notes.tex and 1 more place; activate to create it")

        await model.scaffold.openMissingFile("chapters/one", from: "notes.tex")
        guard case .missingFile(let fix, let places, let files) = model.scaffold.sheet else { return XCTFail("not asked") }
        XCTAssertEqual(places, ["old/one.tex"])
        XCTAssertEqual(files, ["notes.tex", "more.tex"])
        await model.scaffold.resolveMissingFile(fix, .use("old/one.tex"), in: files)
        XCTAssertEqual(text("notes.tex"), "\\input{old/one}\n")
        XCTAssertEqual(text("more.tex"), "\\input{old/one.tex}\n")
        XCTAssertNil(read("chapters/one.tex"))
        XCTAssertEqual(model.project.discoverClosure().missing, [])
    }

    func testTheBestEffortNoteDoesNotHideTheMissingFile() {
        let note = " (pdfLaTeX would report an error here)"
        XCTAssertEqual(MissingIncludeFix.requested(from: "LaTeX Error: File `chapters/one.tex' not found." + note), "chapters/one")
        XCTAssertEqual(MissingIncludeFix.requested(from: "No file chapters/one.tex." + note.replacingOccurrences(of: "pdf", with: "Xe")), "chapters/one")
    }

    func testRenameFileIsAFileMenuCommandForTheActiveDocument() async throws {
        XCTAssertEqual(AccessibilityCommand.renameFile.entry.shortcuts, ["File › Rename…"])
        XCTAssertEqual(AccessibilityCommand.renameFile.entry.menuItem, "Rename…")
        XCTAssertTrue(CommandPaletteModel.isRunnable(.renameFile))
        XCTAssertTrue(CommandPaletteModel.rows(matching: "rename file").map(\.id).contains(.renameFile))
        model.scaffold.presentRename(model.activePath)
        XCTAssertNil(model.scaffold.sheet, "not the main file")
        XCTAssertEqual(model.navigationNote, "Cannot rename main.tex: main.tex is the entry document")
        guard case .opened = await model.project.openDocument("chapters/one.tex") else { return XCTFail(model.project.status) }
        model.project.switchDocument(to: "chapters/one.tex")
        model.scaffold.presentRename(model.activePath)
        XCTAssertEqual(model.scaffold.sheet, .rename(path: "chapters/one.tex"))
    }
}
