import XCTest
import FlashTeXProtocol
import FlashTeXAccessibility
@testable import FlashTeXMac

/// Creating a project from scratch (lane `mac-new-project`): templates,
/// rooted New File names, insert-at-caret, the missing-include quick fix,
/// rename with reference rewrite, delete to Trash. Hermetic: temp
/// directories, no panels (the sheet state's providers are injected).
@MainActor
final class ProjectScaffoldTests: XCTestCase {
    private var tmp: URL!

    override func setUp() {
        tmp = FileManager.default.temporaryDirectory.appendingPathComponent("scaffold-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
    }

    override func tearDown() { try? FileManager.default.removeItem(at: tmp) }

    private func model() -> ShellModel { ShellModel() }

    /// `XCTAssertEqual` for an async outcome (autoclosures cannot await).
    private func expect<T: Equatable>(_ actual: T, _ expected: T, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(actual, expected, file: file, line: line)
    }

    // MARK: templates

    func testEveryTemplateWritesMainAndItsIncludeTree() throws {
        for t in ProjectTemplate.allCases {
            let created = try ProjectScaffold.create(in: tmp, name: "proj-\(t.rawValue)", template: t).get()
            XCTAssertEqual(created.entry.lastPathComponent, "main.tex")
            XCTAssertEqual(created.written.first, "main.tex", t.rawValue)
            let main = try String(contentsOf: created.entry, encoding: .utf8)
            XCTAssertTrue(main.contains("\\begin{document}") && main.contains("\\end{document}"), t.rawValue)
            // Every reference the entry makes is a file the template wrote.
            let refs = ProjectIncludes.scan(main)
            for r in refs {
                let path = try XCTUnwrap(ProjectIncludes.candidates(for: r.argument).first)
                XCTAssertTrue(created.written.contains(path), "\(t.rawValue): \\\(r.kind.rawValue){\(r.argument)} → \(path) written")
                XCTAssertTrue(FileManager.default.fileExists(atPath: created.root.appendingPathComponent(path).path))
            }
            let bib = created.written.contains("refs.bib")
            XCTAssertEqual(refs.count, created.written.count - (bib ? 2 : 1), "\(t.rawValue): one reference per member")
            XCTAssertEqual(main.contains("\\bibliography{refs}"), bib, t.rawValue)
            // (a CV's title is its author)
            XCTAssertTrue(main.contains("proj-\(t.rawValue)") || t == .cv, t.rawValue)
            XCTAssertFalse(main.contains("{{title}}") || main.contains("{{author}}"), t.rawValue)
        }
        XCTAssertEqual(ProjectTemplate.articleWithSections.files(projectName: "x").map(\.path), ["main.tex", "sections/introduction.tex", "sections/methods.tex"])
        XCTAssertEqual(ProjectTemplate.reportWithChapters.files(projectName: "x").map(\.path), ["main.tex", "chapters/introduction.tex", "chapters/background.tex"])
        XCTAssertTrue(ProjectTemplate.articleWithSections.files(projectName: "x")[0].text.contains("\\input{sections/introduction}"))
        XCTAssertTrue(ProjectTemplate.reportWithChapters.files(projectName: "x")[0].text.contains("\\include{chapters/introduction}"))
        let hw = ProjectTemplate.homeworkSheet.files(projectName: "HW 1")[0].text
        for needle in ["geometry", "amsmath,amssymb", "enumitem", "\\newcommand{\\problem}[2]", "\\problem{1}{10}"] { XCTAssertTrue(hw.contains(needle), needle) }
        XCTAssertEqual(ProjectTemplate.escapeTitle("A & B_1 100%"), "A \\& B\\_1 100\\%")
        XCTAssertTrue(ProjectTemplate.blankArticle.files(projectName: "A & B")[0].text.contains("\\title{A \\& B}"))
    }

    func testCreateRefusesBadNamesAndExistingFilesUnlessConfirmed() throws {
        XCTAssertEqual(ProjectScaffold.create(in: tmp, name: "  ", template: .blankArticle), .failure(.badName("empty")))
        XCTAssertEqual(ProjectScaffold.create(in: tmp, name: "a/b", template: .blankArticle), .failure(.badName("no path separators")))
        XCTAssertEqual(ProjectScaffold.create(in: tmp, name: "..", template: .blankArticle), .failure(.badName("'..' is not a folder name")))
        // A folder with other files is fine; the template's own files are the conflict.
        let folder = tmp.appendingPathComponent("paper")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try "notes".write(to: folder.appendingPathComponent("notes.md"), atomically: true, encoding: .utf8)
        XCTAssertEqual(ProjectScaffold.conflicts(in: tmp, name: "paper", template: .articleWithSections), [])
        _ = try ProjectScaffold.create(in: tmp, name: "paper", template: .articleWithSections).get()
        try "mine".write(to: folder.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        XCTAssertEqual(ProjectScaffold.conflicts(in: tmp, name: "paper", template: .articleWithSections), ["main.tex", "sections/introduction.tex", "sections/methods.tex"])
        XCTAssertEqual(ProjectScaffold.create(in: tmp, name: "paper", template: .articleWithSections),
                       .failure(.wouldOverwrite(["main.tex", "sections/introduction.tex", "sections/methods.tex"])))
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent("main.tex"), encoding: .utf8), "mine", "nothing written on refusal")
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent("notes.md"), encoding: .utf8), "notes")
        _ = try ProjectScaffold.create(in: tmp, name: "paper", template: .articleWithSections, overwrite: true).get()
        XCTAssertNotEqual(try String(contentsOf: folder.appendingPathComponent("main.tex"), encoding: .utf8), "mine")
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent("notes.md"), encoding: .utf8), "notes", "other files untouched")
    }

    /// The box is ticked only where the line it adds would work.
    func testNewFileTicksTheBoxOnlyWhereTheLineWorks() async throws {
        let text = "% \\begin{document}\n\\documentclass{article}\n\\begin{document}\nHi.\n\\end{document}\n"
        let body = (text as NSString).range(of: "Hi.").location
        XCTAssertFalse(NewFilePath.isInBody(text, caretUTF16: 25))
        XCTAssertTrue(NewFilePath.isInBody(text, caretUTF16: body))
        XCTAssertFalse(NewFilePath.isInBody(text, caretUTF16: (text as NSString).length))
        let folder = tmp.appendingPathComponent("tick")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try text.write(to: folder.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: folder.appendingPathComponent("main.tex")), .opened)
        for (caret, tex, sty) in [(25, false, true), (body, true, false)] {
            m.caretUTF16 = caret
            m.scaffold.presentNewFile()
            m.scaffold.newFileName = "part"
            XCTAssertEqual(m.scaffold.insertReference, tex, "\(caret)")
            m.scaffold.newFileName = "mine.sty"
            XCTAssertEqual(m.scaffold.insertReference, sty, "\(caret)")
            m.scaffold.insertReference = true
            m.scaffold.newFileName = "part"
            XCTAssertTrue(m.scaffold.insertReference, "the user's own tick stays")
        }
        m.scaffold.newFileName = "refs.bib"
        await m.scaffold.createFile()
        XCTAssertEqual(try Data(contentsOf: folder.appendingPathComponent("refs.bib")).count, 0)
        XCTAssertEqual(m.documents.first { $0.path == "main.tex" }?.text, text)
        XCTAssertNil(m.pendingEdit)
    }

    func testTheArrowsChooseATemplate() {
        XCTAssertEqual(TemplateChoice.neighbour(of: .blankArticle, .right), .articleWithSections)
        XCTAssertEqual(TemplateChoice.neighbour(of: .blankArticle, .down), ProjectTemplate.allCases[4])
        XCTAssertEqual(TemplateChoice.neighbour(of: .cv, .right), .cv)
        XCTAssertEqual(TemplateChoice.neighbour(of: .blankArticle, .up), .blankArticle)
    }

    func testNewProjectSheetCreatesOpensEntryAndShowsIncludeTree() async throws {
        let m = model()
        let state = m.scaffold
        var chosen = 0
        state.chooseFolder = { [tmp] _ in chosen += 1; return tmp }
        state.confirmOverwrite = { _ in XCTFail("no conflict expected"); return false }
        XCTAssertEqual(state.createProject(), .refused("no folder"))
        state.folder = await state.chooseFolder(m)
        XCTAssertEqual(chosen, 1)
        state.projectName = "thesis"
        state.template = .reportWithChapters
        let outcome = state.createProject()
        XCTAssertEqual(outcome, .opened(tmp.appendingPathComponent("thesis/main.tex")))
        XCTAssertNil(state.sheet)
        XCTAssertEqual(m.documentURL?.standardizedFileURL, tmp.appendingPathComponent("thesis/main.tex").standardizedFileURL)
        XCTAssertEqual(m.project.entryPath, "main.tex")
        XCTAssertFalse(m.isDirty)
        // Discovery sees both chapters immediately; the sheet also opens them.
        let closure = m.project.discoverClosure()
        XCTAssertEqual(closure.paths, ["chapters/introduction.tex", "chapters/background.tex"])
        try await eventually { m.documents.count == 3 }
        XCTAssertEqual(m.documents.map(\.path), ["main.tex", "chapters/introduction.tex", "chapters/background.tex"])
        XCTAssertEqual(m.project.listing.map(\.role), [.entry, .included(from: "main.tex"), .included(from: "main.tex")])
        // The overwrite confirmation is asked, and a "no" writes nothing.
        var asked: [String] = []
        state.confirmOverwrite = { asked = $0; return false }
        XCTAssertEqual(state.createProject(), .cancelled)
        XCTAssertEqual(asked, ["main.tex", "chapters/introduction.tex", "chapters/background.tex"])
    }

    /// New Project into the open project's own folder and name: the open
    /// main.tex is never replaced under unsaved edits (refused before any
    /// file is written), and a clean one's text is kept as a snapshot,
    /// offered once the new main.tex is open. Before, the template was
    /// written first and the old text was gone (clean), or the files were
    /// written and the open refused afterwards (dirty).
    func testNewProjectOverTheOpenProjectKeepsItsText() throws {
        let m = model()
        let state = m.scaffold
        state.folder = tmp
        state.projectName = "thesis"
        state.template = .blankArticle
        state.confirmOverwrite = { _ in XCTFail("no conflict expected"); return false }
        let main = tmp.appendingPathComponent("thesis/main.tex")
        XCTAssertEqual(state.createProject(), .opened(main))
        m.updateActiveText("My thesis.\n")
        XCTAssertTrue(m.saveTex())
        XCTAssertEqual(try String(contentsOf: main, encoding: .utf8), "My thesis.\n")

        // Dirty: refused, nothing written, not even asked.
        m.updateActiveText("My thesis, unsaved.\n")
        state.confirmOverwrite = { _ in XCTFail("refused before asking"); return true }
        XCTAssertEqual(state.createProject(), .refused("open with unsaved edits"))
        XCTAssertEqual(try String(contentsOf: main, encoding: .utf8), "My thesis.\n", "nothing written")
        XCTAssertEqual(m.activeText, "My thesis, unsaved.\n")

        // Clean: replaced after the prompt, its text kept and offered.
        m.updateActiveText("My thesis.\n")
        XCTAssertFalse(m.isDirty)
        var asked: [String] = []
        state.confirmOverwrite = { asked = $0; return true }
        XCTAssertEqual(state.createProject(), .opened(main))
        XCTAssertEqual(asked, ["main.tex"])
        XCTAssertNotEqual(try String(contentsOf: main, encoding: .utf8), "My thesis.\n", "the template replaced it")
        XCTAssertEqual(m.dirtySnapshots.read(for: main)?.text, "My thesis.\n", "the old text is kept")
        XCTAssertEqual(m.files.offeredSnapshots.map(\.text), ["My thesis.\n"], "and offered")
        m.dirtySnapshots.remove(for: main)
    }

    /// New Project into the open project's folder while a member that is
    /// not a template file has unsaved edits: refused before any file is
    /// written. Before, only dirty template files were checked, so main.tex
    /// was replaced and the open refused afterwards ("The files were
    /// written, but…"), leaving the window's clean main.tex over a changed
    /// file. Save first saves the member up front, then creates.
    func testNewProjectOverTheOpenProjectRefusesADirtyMemberBeforeWriting() async throws {
        let m = model()
        let state = m.scaffold
        state.folder = tmp
        state.projectName = "thesis"
        state.template = .blankArticle
        state.confirmOverwrite = { _ in XCTFail("no conflict expected"); return false }
        let main = tmp.appendingPathComponent("thesis/main.tex")
        let notes = tmp.appendingPathComponent("thesis/notes.tex")
        XCTAssertEqual(state.createProject(), .opened(main))
        let mine = "\\documentclass{article}\n\\begin{document}\n\\input{notes}\n\\end{document}\n"
        m.updateActiveText(mine)
        XCTAssertTrue(m.saveTex())
        try "Notes.\n".write(to: notes, atomically: true, encoding: .utf8)
        _ = await m.project.openDiscoveredIncludes()
        XCTAssertTrue(m.project.isOpen("notes.tex"))
        m.project.switchDocument(to: "notes.tex")
        m.updateActiveText("Notes, unsaved.\n")
        XCTAssertFalse(m.project.isDirty(m.project.entryPath))
        XCTAssertTrue(m.project.isDirty("notes.tex"))

        state.confirmOverwrite = { _ in XCTFail("refused before asking"); return true }
        XCTAssertEqual(state.createProject(), .refused("open with unsaved edits"))
        XCTAssertEqual(try String(contentsOf: main, encoding: .utf8), mine, "nothing written")
        XCTAssertEqual(try String(contentsOf: notes, encoding: .utf8), "Notes.\n")
        XCTAssertEqual(state.createProject(dirty: .discard), .refused("open with unsaved edits"), "a discard is not taken here either")
        XCTAssertEqual(try String(contentsOf: main, encoding: .utf8), mine, "nothing written")

        // Save first: the member is saved before the template is written.
        var asked: [String] = []
        state.confirmOverwrite = { asked = $0; return true }
        XCTAssertEqual(state.createProject(dirty: .saveFirst), .opened(main))
        XCTAssertEqual(asked, ["main.tex"])
        XCTAssertEqual(try String(contentsOf: notes, encoding: .utf8), "Notes, unsaved.\n", "saved first")
        XCTAssertNotEqual(try String(contentsOf: main, encoding: .utf8), mine, "the template replaced it")
        XCTAssertEqual(m.dirtySnapshots.read(for: main)?.text, mine, "the old text is kept")
        m.dirtySnapshots.remove(for: main)
    }

    /// The open-file check matches by file identity: on a case-insensitive
    /// volume (APFS's default) New Project named `Thesis` over the open
    /// `thesis/main.tex` is the same file. A path comparison missed it, so
    /// the dirty refusal and the snapshot were skipped and the text was lost.
    func testNewProjectMatchesTheOpenProjectByFileIdentityNotPathCase() throws {
        let m = model()
        let state = m.scaffold
        state.folder = tmp
        state.projectName = "thesis"
        state.template = .blankArticle
        state.confirmOverwrite = { _ in XCTFail("no conflict expected"); return false }
        let main = tmp.appendingPathComponent("thesis/main.tex")
        XCTAssertEqual(state.createProject(), .opened(main))
        guard FileManager.default.fileExists(atPath: tmp.appendingPathComponent("THESIS/main.tex").path) else {
            throw XCTSkip("the temporary volume is case-sensitive")
        }
        m.updateActiveText("My thesis.\n")
        XCTAssertTrue(m.saveTex())
        m.updateActiveText("My thesis, unsaved.\n")
        state.projectName = "Thesis"
        state.confirmOverwrite = { _ in XCTFail("refused before asking"); return true }
        XCTAssertEqual(state.createProject(), .refused("open with unsaved edits"))
        XCTAssertEqual(try String(contentsOf: main, encoding: .utf8), "My thesis.\n", "nothing written")

        m.updateActiveText("My thesis.\n")
        XCTAssertFalse(m.isDirty)
        state.confirmOverwrite = { _ in true }
        let opened = tmp.appendingPathComponent("Thesis/main.tex")
        XCTAssertEqual(state.createProject(), .opened(opened))
        XCTAssertNotEqual(try String(contentsOf: main, encoding: .utf8), "My thesis.\n", "the template replaced it")
        XCTAssertEqual(m.dirtySnapshots.read(for: opened)?.text, "My thesis.\n", "the old text is kept")
        m.dirtySnapshots.remove(for: opened)
    }

    // MARK: new file names

    func testNewFilePathIsRootedAndGetsTheTexExtension() {
        XCTAssertEqual(NewFilePath.resolve("results"), .success("results.tex"))
        XCTAssertEqual(NewFilePath.resolve(" sections/results "), .success("sections/results.tex"))
        XCTAssertEqual(NewFilePath.resolve("sections/results.tex"), .success("sections/results.tex"))
        XCTAssertEqual(NewFilePath.resolve("./a//b"), .success("a/b.tex"))
        XCTAssertEqual(NewFilePath.resolve("../escape"), .failure(.invalid("that is outside the project folder")))
        XCTAssertEqual(NewFilePath.resolve("/abs"), .failure(.invalid("a path here starts in the project folder, not with / or ~")))
        XCTAssertEqual(NewFilePath.resolve("main"), .failure(.isEntry))
        XCTAssertEqual(NewFilePath.resolve("main.tex"), .failure(.isEntry))
        XCTAssertEqual(NewFilePath.resolve(""), .failure(.invalid("the name is empty")))
        XCTAssertEqual(NewFilePath.resolve("dir/.tex"), .failure(.invalid("empty file name")))
        XCTAssertEqual(NewFilePath.resolve("refs.bib"), .success("refs.bib"))
        XCTAssertNil(NewFilePath.referenceCommand(for: "refs.bib"), "\\input cannot read one")
        XCTAssertEqual(NewFilePath.inputArgument(for: "sections/a.tex"), "sections/a")
        XCTAssertEqual(NewFilePath.referenceText(for: "sections/a.tex", into: "x\n", atByte: 2), "\\input{sections/a}")
        XCTAssertEqual(NewFilePath.referenceText(for: "a.tex", into: "xy", atByte: 1), "\n\\input{a}\n")
        XCTAssertEqual(NewFilePath.referenceText(for: "a.tex", kind: .include, into: "", atByte: 0), "\\include{a}")
    }

    private func openProject(_ m: ShellModel, main: String = "\\begin{document}\nMain.\n\\end{document}\n", extra: [String: String] = [:]) throws -> URL {
        let root = tmp.appendingPathComponent("project")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let entry = root.appendingPathComponent("main.tex")
        try main.write(to: entry, atomically: true, encoding: .utf8)
        for (path, text) in extra {
            let url = root.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try text.write(to: url, atomically: true, encoding: .utf8)
        }
        XCTAssertEqual(m.openTex(at: entry), .opened)
        return root
    }

    /// #2718: a caret inside a word or an argument (vim's block caret on the
    /// `t` of `\input{chapters/part}`) split it; the reference now goes to
    /// the end of that line.
    func testNewFileInsertsAtALineBoundaryNeverInsideAWord() async throws {
        let m = model()
        _ = try openProject(m)
        let text = m.activeText
        let inside = (text as NSString).range(of: "Main.").location + 2 // "Ma|in."
        m.caretUTF16 = inside
        _ = await m.project.newFile("sections/extra", insertReference: true)
        let edit = try XCTUnwrap(m.pendingEdit)
        XCTAssertEqual(edit.nsRange, NSRange(location: (text as NSString).range(of: "Main.").upperBound, length: 0), "the end of the caret's line")
        XCTAssertEqual((m.activeText as NSString).replacingCharacters(in: edit.nsRange, with: edit.text),
                       "\\begin{document}\nMain.\n\\input{sections/extra}\n\\end{document}\n")
        let t = "ab\ncd\n"
        XCTAssertEqual([0, 1, 2, 3, 4, 5, 6].map { NewFilePath.lineBoundary(in: t, atByte: $0) }, [0, 2, 2, 3, 5, 5, 6])
    }

    func testNewFileWritesOpensAndInsertsInputAtTheCaret() async throws {
        let m = model()
        let root = try openProject(m)
        // Caret at the end of "Main." (line 2).
        let text = m.activeText
        m.caretUTF16 = (text as NSString).range(of: "Main.").upperBound
        let outcome = await m.project.newFile("sections/results", insertReference: true)
        XCTAssertEqual(outcome, .created(path: "sections/results.tex"))
        XCTAssertTrue(FileManager.default.fileExists(atPath: root.appendingPathComponent("sections/results.tex").path))
        XCTAssertEqual(m.documents.map(\.path), ["main.tex", "sections/results.tex"])
        guard m.project.listing.count > 1 else { return XCTFail("expected more than one listing entry, got \(m.project.listing.count)") }
        XCTAssertEqual(m.project.listing[1].role, .included(from: "main.tex"))
        // One undoable edit for the entry document, posted for the editor; the
        // switch to the new tab waits for the editor to apply it.
        let edit = try XCTUnwrap(m.pendingEdit)
        XCTAssertEqual(edit.path, "main.tex")
        XCTAssertEqual(edit.text, "\n\\input{sections/results}")
        XCTAssertEqual(edit.nsRange, NSRange(location: m.caretUTF16, length: 0))
        XCTAssertEqual(edit.revision, m.editorRevision)
        XCTAssertEqual(m.activePath, "main.tex", "not switched while the reference edit is pending")
        // The editor applies it → editApplied → the switch happens.
        let applied = (m.activeText as NSString).replacingCharacters(in: edit.nsRange, with: edit.text)
        m.editApplied(edit, newText: applied)
        XCTAssertNil(m.pendingEdit)
        XCTAssertEqual(m.activeText, "\\begin{document}\nMain.\n\\input{sections/results}\n\\end{document}\n")
        try await eventually { m.activePath == "sections/results.tex" }
        XCTAssertEqual(m.activePath, "sections/results.tex")
        XCTAssertEqual(m.project.discoverIncludes().map(\.state), [.open])
        // Refusals: existing, entry, escaping, unsaved root.
        await expect(m.project.newFile("sections/results", insertReference: false), .refused("cannot create sections/results.tex: it is already open"))
        await expect(m.project.newFile("main", insertReference: false), .refused("cannot create main: main.tex is the entry document"))
        await expect(m.project.newFile("../x", insertReference: false), .refused("cannot create ../x: that is outside the project folder"))
        try "x".write(to: root.appendingPathComponent("exists.tex"), atomically: true, encoding: .utf8)
        await expect(m.project.newFile("exists", insertReference: false), .refused("cannot create exists.tex: it already exists (open it instead)"))
        let unsaved = model()
        await expect(unsaved.project.newFile("a", insertReference: false), .refused("cannot create a.tex: the entry document is not saved, so there is no project root; save it first (⌘S)"))
        unsaved.scaffold.presentNewFile()
        XCTAssertNil(unsaved.scaffold.sheet)
        XCTAssertEqual(unsaved.navigationNote, "Save this document first (⌘S). A new file goes in its folder.")
    }

    func testNewFileWithoutReferenceSwitchesAtOnceAndTheSheetDefaultsFollowTheActiveDocument() async throws {
        let m = model()
        _ = try openProject(m)
        m.caretUTF16 = (m.activeText as NSString).range(of: "Main.").location
        m.scaffold.presentNewFile()
        XCTAssertEqual(m.scaffold.sheet, .newFile)
        XCTAssertTrue(m.scaffold.insertReference, "the caret is in the main file's body: insert on by default")
        await expect(m.project.newFile("appendix", insertReference: false), .created(path: "appendix.tex"))
        XCTAssertNil(m.pendingEdit)
        XCTAssertEqual(m.activePath, "appendix.tex")
        XCTAssertEqual(m.project.listing[1].role, .opened)
        m.scaffold.presentNewFile()
        XCTAssertFalse(m.scaffold.insertReference, "a non-entry document is active: insert off by default")
    }

    // MARK: missing includes

    func testMissingIncludeIsParsedFromTheCompilerMessageOnly() {
        XCTAssertEqual(MissingIncludeFix.requested(from: "included file not found: looked for 'chapters/two' and 'chapters/two.tex'"), "chapters/two")
        XCTAssertNil(MissingIncludeFix.requested(from: "undefined control sequence \\foo"))
        XCTAssertNil(MissingIncludeFix.requested(from: "included file not found: looked for '' and '.tex'"))
        XCTAssertEqual(MissingIncludeFix.path(for: "two"), "two.tex")
        XCTAssertEqual(MissingIncludeFix.path(for: "two.tex"), "two.tex")
        XCTAssertNil(MissingIncludeFix.path(for: "../two"))
    }

    func testMissingIncludeQuickFixAndSidebarRowCreateTheFile() async throws {
        let m = model()
        let root = try openProject(m, main: "\\begin{document}\n\\input{chapters/two}\n\\end{document}\n")
        // Sidebar: the reference is unresolvable because the file is missing.
        let nodes = m.project.discoverClosure().nodes
        XCTAssertEqual(nodes.count, 1)
        guard let firstNode = nodes.first else { return XCTFail("expected one node") }
        XCTAssertEqual(firstNode.state, .unresolvable("no such file under the project root"))
        // Quick fix on the compiler's diagnostic (deterministic message, source names the document).
        let d = RuntimeV1.Diagnostic(severity: .error, message: "included file not found: looked for 'chapters/two' and 'chapters/two.tex'",
                                     source: .init(path: "main.tex", startByte: 17, endByte: 36), recovery: "skipped the missing include and continued")
        XCTAssertEqual(MissingIncludeFix.quickFix(for: d, projectRoot: m.project.projectRoot),
                       .init(argument: "chapters/two", path: "chapters/two.tex", from: "main.tex"))
        XCTAssertNil(MissingIncludeFix.quickFix(for: d, projectRoot: nil), "no root, no fix")
        await expect(m.project.createMissingInclude("chapters/two", from: "main.tex"), .created(path: "chapters/two.tex"))
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("chapters/two.tex"), encoding: .utf8), "")
        XCTAssertEqual(m.documents.map(\.path), ["main.tex", "chapters/two.tex"])
        XCTAssertEqual(m.activePath, "chapters/two.tex", "#2714: the created file is the active tab")
        guard m.project.listing.count > 1 else { return XCTFail("expected more than one listing entry, got \(m.project.listing.count)") }
        XCTAssertEqual(m.project.listing[1].role, .included(from: "main.tex"))
        XCTAssertEqual(m.project.discoverClosure().nodes.map(\.state), [.open])
        XCTAssertNil(MissingIncludeFix.quickFix(for: d, projectRoot: m.project.projectRoot), "the file exists now: no fix offered")
        await expect(m.project.createMissingInclude("../up", from: "main.tex"), .refused("cannot create a file for \\input{../up}: not a rooted path"))
    }

    // MARK: rename

    func testReferenceRewritePlansOneGroupedEditPerDocument() {
        let docs: [RuntimeV1.Document] = [
            .init(path: "main.tex", text: "\\input{ch/one} % \\input{ch/one}\n\\include{ch/one.tex}\n\\input{other}\n"),
            .init(path: "notes.tex", text: "nothing here\n"),
            .init(path: "ch/two.tex", text: "see \\input{ch/one}\n"),
        ]
        let edits = ReferenceRewrite.plan(oldPath: "ch/one.tex", newPath: "ch/uno.tex", documents: docs)
        XCTAssertEqual(edits.map(\.path), ["main.tex", "ch/two.tex"])
        XCTAssertEqual(edits.map(\.count), [2, 1])
        guard edits.count == 2 else { return XCTFail("expected two edits, got \(edits.count)") }
        XCTAssertEqual(edits[0].before, "ch/one} % \\input{ch/one}\n\\include{ch/one.tex")
        XCTAssertEqual(edits[0].text, "ch/uno} % \\input{ch/one}\n\\include{ch/uno.tex", "comment untouched; explicit .tex kept")
        XCTAssertEqual(edits[1].before, "ch/one")
        XCTAssertEqual(edits[1].text, "ch/uno")
        XCTAssertEqual((docs[0].text as NSString).replacingCharacters(in: edits[0].nsRange, with: edits[0].text),
                       "\\input{ch/uno} % \\input{ch/one}\n\\include{ch/uno.tex}\n\\input{other}\n")
        XCTAssertEqual(ReferenceRewrite.plan(oldPath: "other.tex", newPath: "x.tex", documents: docs).map(\.path), ["main.tex"])
        XCTAssertEqual(ReferenceRewrite.plan(oldPath: "none.tex", newPath: "x.tex", documents: docs), [])
    }

    func testRenameMovesTheFileRetargetsTheMemberAndPostsOneEditPerDocument() async throws {
        let m = model()
        let root = try openProject(m, main: "\\begin{document}\n\\input{ch/one}\n\\input{ch/two}\n\\end{document}\n",
                                   extra: ["ch/one.tex": "One.\n", "ch/two.tex": "Two, see \\input{ch/one}.\n"])
        _ = await m.project.openDiscoveredIncludes()
        XCTAssertEqual(m.documents.map(\.path), ["main.tex", "ch/one.tex", "ch/two.tex"])
        m.project.switchDocument(to: "ch/one.tex")
        // Refused: entry, unsaved edits, existing target, escaping, open target.
        await expect(m.project.renameDocument("main.tex", to: "x"), .refused("cannot rename main.tex: main.tex is the entry document"))
        m.updateActiveText("One, edited.\n")
        await expect(m.project.renameDocument("ch/one.tex", to: "ch/uno"), .refused("cannot rename ch/one.tex: ch/one.tex has unsaved edits; save them first (⌘S)"))
        m.updateActiveText("One.\n")
        await expect(m.project.renameDocument("ch/one.tex", to: "ch/two"), .refused("cannot rename ch/one.tex: ch/two.tex is open"))
        await expect(m.project.renameDocument("ch/one.tex", to: "../one"), .refused("cannot rename ch/one.tex: that is outside the project folder"))
        try "taken".write(to: root.appendingPathComponent("ch/taken.tex"), atomically: true, encoding: .utf8)
        await expect(m.project.renameDocument("ch/one.tex", to: "ch/taken"), .refused("cannot rename ch/one.tex: ch/taken.tex already exists"))
        // A referencing document with unsaved edits blocks the rename (its buffer would be rewritten).
        m.project.switchDocument(to: "ch/two.tex")
        m.updateActiveText("Two, edited, see \\input{ch/one}.\n")
        await expect(m.project.renameDocument("ch/one.tex", to: "ch/uno"), .refused("cannot rename ch/one.tex: ch/two.tex references it and has unsaved edits; save it first"))
        m.updateActiveText("Two, see \\input{ch/one}.\n")
        m.project.switchDocument(to: "ch/one.tex")

        let outcome = await m.project.renameDocument("ch/one.tex", to: "ch/uno")
        XCTAssertEqual(outcome, .renamed(from: "ch/one.tex", to: "ch/uno.tex", references: 2))
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appendingPathComponent("ch/one.tex").path))
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("ch/uno.tex"), encoding: .utf8), "One.\n")
        XCTAssertEqual(m.documents.map(\.path), ["main.tex", "ch/uno.tex", "ch/two.tex"])
        XCTAssertEqual(m.activePath, "ch/uno.tex", "the tab on screen stays")
        guard m.project.listing.count > 1 else { return XCTFail("expected more than one listing entry, got \(m.project.listing.count)") }
        XCTAssertEqual(m.project.listing[1].role, .included(from: "main.tex"), "metadata followed the rename")
        XCTAssertFalse(m.project.isDirty("ch/uno.tex"))
        XCTAssertNil(m.pendingEdit)
        XCTAssertEqual(m.documents[0].text, "\\begin{document}\n\\input{ch/uno}\n\\input{ch/two}\n\\end{document}\n")
        XCTAssertEqual(m.documents[2].text, "Two, see \\input{ch/uno}.\n")
        XCTAssertEqual(m.project.discoverClosure().nodes.map(\.state), [.open, .open, .open])
        // The renamed member saves to its new file (disk baseline followed).
        m.project.switchDocument(to: "ch/uno.tex")
        m.updateActiveText("One, renamed.\n")
        XCTAssertEqual(m.project.saveDocumentNow("ch/uno.tex"), .saved(path: "ch/uno.tex", sha256: SourceDigest.sha256Hex("One, renamed.\n")))
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("ch/uno.tex"), encoding: .utf8), "One, renamed.\n")
    }

    // MARK: delete

    func testDeleteDetachesAndTrashesTheFile() async throws {
        let m = model()
        let root = try openProject(m, main: "\\begin{document}\n\\input{extra}\n\\end{document}\n", extra: ["extra.tex": "Extra.\n"])
        _ = await m.project.openDiscoveredIncludes()
        await expect(m.project.deleteDocument("main.tex"), .refused("cannot delete main.tex: main.tex is the entry document"))
        m.project.switchDocument(to: "extra.tex")
        m.updateActiveText("Extra, edited.\n")
        await expect(m.project.deleteDocument("extra.tex"), .refused("cannot delete extra.tex: extra.tex has unsaved edits; save them first (⌘S)"))
        m.updateActiveText("Extra.\n")
        m.scaffold.presentDelete("extra.tex")
        XCTAssertEqual(m.scaffold.sheet, .delete(path: "extra.tex"))
        await m.scaffold.delete("extra.tex")
        XCTAssertNil(m.scaffold.sheet)
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appendingPathComponent("extra.tex").path))
        XCTAssertEqual(m.documents.map(\.path), ["main.tex"])
        XCTAssertEqual(m.project.status, "moved extra.tex to the Trash")
        // The reference is now a "missing — create" row.
        XCTAssertEqual(m.project.discoverClosure().nodes.map(\.state), [.unresolvable("no such file under the project root")])
        await expect(m.project.deleteDocument("extra.tex"), .refused("cannot delete extra.tex: no such file under the project root"))
    }

    // MARK: commands

    func testNewProjectAndNewFileAreCommandsWithNonCollidingShortcuts() {
        XCTAssertEqual(AccessibilityCommand.newProject.entry.shortcuts, ["⌘⌥N"])
        XCTAssertEqual(AccessibilityCommand.newFile.entry.shortcuts, ["⌃⌘N"])
        XCTAssertEqual(AccessibilityCommand.nearbyCompanion.entry.shortcuts, ["⌘⇧N"], "Nearby keeps ⌘⇧N")
        XCTAssertTrue(CommandPaletteModel.isRunnable(.newProject) && CommandPaletteModel.isRunnable(.newFile))
        XCTAssertEqual(CommandPaletteModel.rows(matching: "new project").first?.id, .newProject)
        XCTAssertTrue(CommandPaletteModel.rows(matching: "new file").map(\.id).contains(.newFile))
    }
}
