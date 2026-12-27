import FlashTeXProtocol
import XCTest
@testable import FlashTeXMac

/// #3208: a capture the editor refused waits in the edit ledger's store of its
/// file, which was found by the file's name only. Once the file was renamed,
/// moved or saved under another name, the capture was never seen again.
@MainActor
final class CaptureFollowsRenameTests: XCTestCase {
    typealias T = ShellModelBridgeTests
    private var root: URL!
    private var model: ShellModel!
    private let latex = "\\fakecapture{fixture-capture-1}"

    /// main.tex and chapter.tex open; a capture waits at byte 5 of `path`.
    private func start(waitingIn path: String = "chapter.tex") async throws {
        root = try BridgeClientTests.tempStore()
        try write("main.tex", "Main.\n\\input{chapter}\n")
        try write("chapter.tex", "Hello FlashTeX.\n")
        model = ShellModel()
        model.autoCompile = false
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        let opened = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(opened, .opened(path: "chapter.tex"))
        model.project.switchDocument(to: path)
        try await attach()
        model.caretUTF16 = 5
        model.pinAnchorAtCaret()
        try await T.waitUntil { self.model.bridgeDestination != nil }
        let received = await model.submitCapture(image: try BridgeClientTests.fixtureCapture().image, captureId: "fixture-capture-1", instructions: "t")
        XCTAssertNotNil(received, model.captureNote ?? "")
        let converted = await model.convertCapture(captureId: "fixture-capture-1")
        let proposal = try XCTUnwrap(converted, model.captureNote ?? "")
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
        model.editRefused(try XCTUnwrap(model.pendingEdit), reason: "test")
        XCTAssertNil(model.pendingEdit)
    }

    override func tearDown() async throws {
        model?.detachBridge()
        if let root { try? FileManager.default.removeItem(at: root) }
    }

    private func write(_ path: String, _ text: String) throws { try text.write(to: root.appendingPathComponent(path), atomically: true, encoding: .utf8) }
    private func read(_ path: String) -> String? { try? String(contentsOf: root.appendingPathComponent(path), encoding: .utf8) }
    private func text(_ path: String) -> String? { model.documents.first { $0.path == path }?.text }

    private func attach() async throws {
        let ok = await model.attachBridgeAndWait(executable: BridgeClientTests.python, arguments: [BridgeClientTests.fakeBridge.path],
                                                 storeDirectory: root, ledger: RealEditLedgerTests.binary.map { .init(executable: $0) } ?? T.fakeLedger,
                                                 discoverLedger: false)
        XCTAssertTrue(ok, model.captureNote ?? model.bridgeStatus)
    }

    /// Attaches with `path` in front: the capture is made there, once.
    private func expectItLands(in path: String, _ expected: String, line: UInt = #line) async throws {
        model.project.switchDocument(to: path)
        try await attach()
        let edit = try XCTUnwrap(model.pendingEdit, "nothing to insert: \(model.captureNote ?? "")", line: line)
        XCTAssertEqual(edit.path, path, line: line)
        let new = (model.activeText as NSString).replacingCharacters(in: edit.nsRange, with: edit.text)
        XCTAssertEqual(new, expected, line: line)
        model.editApplied(edit, newText: new)
        try await attach()
        XCTAssertNil(model.pendingEdit, "once only", line: line)
        XCTAssertEqual(text(path), expected, line: line)
        XCTAssertEqual(carried(), [], "settled", line: line)
    }

    private func carried() -> [String] { EditLedgerClient.stores(in: root.appendingPathComponent("documents")).map(\.lastPathComponent).filter { $0.contains("-from-") } }
    private var waitingStore: URL {
        EditLedgerClient.memberStore(under: root, documentURL: root.appendingPathComponent("main.tex"), path: "chapter.tex")
    }

    func testItLandsInTheRenamedFileWhileThatIsOpen() async throws {
        try await start()
        let outcome = await model.project.renameDocument("chapter.tex", to: "intro.tex")
        XCTAssertEqual(outcome, .renamed(from: "chapter.tex", to: "intro.tex", references: 1))
        XCTAssertEqual(carried().count, 1)
        // A new file under the old name never gets it.
        let created = await model.project.createDocument("chapter.tex", text: "Hello FlashTeX.\n")
        XCTAssertEqual(created, .created(path: "chapter.tex"))
        model.project.switchDocument(to: "chapter.tex")
        try await attach()
        XCTAssertNil(model.pendingEdit)
        XCTAssertEqual(text("chapter.tex"), "Hello FlashTeX.\n")
        // What was typed since the rename stays.
        model.project.switchDocument(to: "intro.tex")
        model.updateActiveText("Hello FlashTeX.\nTyped since.\n")
        try await expectItLands(in: "intro.tex", "Hello\(latex) FlashTeX.\nTyped since.\n")
        XCTAssertEqual(text("chapter.tex"), "Hello FlashTeX.\n")
    }

    /// Renamed twice while closed, then the app is started again.
    func testItLandsInAFileRenamedWhileClosed() async throws {
        try await start()
        model.project.switchDocument(to: "main.tex")
        _ = await model.project.detachDocument("chapter.tex")
        XCTAssertNil(text("chapter.tex"))
        for (from, to) in [("chapter.tex", "one.tex"), ("one.tex", "parts/two.tex")] {
            let outcome = await model.project.renameDocument(from, to: to)
            XCTAssertEqual(outcome, .renamed(from: from, to: to, references: 1))
            XCTAssertTrue(model.saveTex(), model.captureNote ?? "")
        }
        model.detachBridge()
        model = ShellModel()
        model.autoCompile = false
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        let opened = await model.project.openDocument("parts/two.tex")
        XCTAssertEqual(opened, .opened(path: "parts/two.tex"))
        try await expectItLands(in: "parts/two.tex", "Hello\(latex) FlashTeX.\n")
    }

    func testItLandsInAMovedFile() async throws {
        try await start()
        let outcome = await model.project.moveDocument("chapter.tex", intoFolder: "parts")
        guard case .moved = outcome else { return XCTFail("\(outcome)") }
        try await expectItLands(in: "parts/chapter.tex", "Hello\(latex) FlashTeX.\n")
    }

    /// The rename stops, says why, and leaves the file, the reference and the capture.
    func testTheFileKeepsItsNameWhenTheCaptureCannotBeRead() async throws {
        try await start()
        let record = waitingStore.appendingPathComponent("document.json")
        let kept = try Data(contentsOf: record)
        try Data("{not json".utf8).write(to: record)
        try await expectRefused("could not be read")
        XCTAssertTrue(model.project.unreadableCaptures)
        XCTAssertEqual(try Data(contentsOf: record), Data("{not json".utf8))
        try kept.write(to: record)
        try await expectItLands(in: "chapter.tex", "Hello\(latex) FlashTeX.\n")
    }

    /// Rename Anyway: the sheet offers it for this alone, and it leaves the captures where they are.
    func testRenameAnywayLeavesCapturesThatCannotBeRead() async throws {
        try await start()
        let record = waitingStore.appendingPathComponent("document.json"), damaged = Data("{not json".utf8)
        try damaged.write(to: record)
        let sheet = model.scaffold
        sheet.presentRename("chapter.tex")
        XCTAssertFalse(sheet.offersAnyway)
        sheet.renameTo = "intro.tex"
        await sheet.rename("chapter.tex")
        XCTAssertTrue(sheet.offersAnyway)
        XCTAssertTrue(sheet.note?.contains(waitingStore.path) == true, sheet.note ?? "")
        XCTAssertNotNil(read("chapter.tex"))
        await sheet.rename("chapter.tex", leavingCaptures: true)
        XCTAssertNil(sheet.sheet)
        XCTAssertEqual(read("intro.tex"), "Hello FlashTeX.\n")
        XCTAssertNil(read("chapter.tex"))
        XCTAssertEqual(text("main.tex"), "Main.\n\\input{intro}\n")
        XCTAssertTrue(model.project.status.contains(waitingStore.path), model.project.status)
        XCTAssertEqual(try Data(contentsOf: record), damaged)
        XCTAssertEqual(carried(), [])
    }

    /// Dragging shows no sheet when nothing refers to the file: here it opens Move to… with the choice.
    func testDraggingAFileWhoseCapturesCannotBeReadAsks() async throws {
        try await start()
        try write("loose.tex", "Loose.\n")
        let opened = await model.project.openDocument("loose.tex")
        XCTAssertEqual(opened, .opened(path: "loose.tex"))
        let store = EditLedgerClient.memberStore(under: root, documentURL: root.appendingPathComponent("main.tex"), path: "loose.tex")
        try FileManager.default.createDirectory(at: store, withIntermediateDirectories: true)
        try Data("{not json".utf8).write(to: store.appendingPathComponent("document.json"))
        await model.scaffold.dropMove("loose.tex", intoFolder: "parts")
        XCTAssertEqual(model.scaffold.sheet, .move(path: "loose.tex"))
        XCTAssertTrue(model.scaffold.offersAnyway)
        XCTAssertNotNil(read("loose.tex"))
        await model.scaffold.move("loose.tex", leavingCaptures: true)
        XCTAssertEqual(read("parts/loose.tex"), "Loose.\n")
    }

    func testTheFileKeepsItsNameWhenTheCaptureCannotBeMoved() async throws {
        try await start()
        let folder = root.appendingPathComponent("documents").path
        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: folder)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder) }
        try await expectRefused("could not be moved with it")
        XCTAssertFalse(model.project.unreadableCaptures, "no Rename Anyway: the capture is fine")
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder)
        try await expectItLands(in: "chapter.tex", "Hello\(latex) FlashTeX.\n")
    }

    private func expectRefused(_ why: String) async throws {
        let outcome = await model.project.renameDocument("chapter.tex", to: "intro.tex")
        guard case .refused(let said) = outcome else { return XCTFail("\(outcome)") }
        XCTAssertTrue(said.contains(why), said)
        XCTAssertEqual(read("chapter.tex"), "Hello FlashTeX.\n")
        XCTAssertNil(read("intro.tex"))
        XCTAssertEqual(text("chapter.tex"), "Hello FlashTeX.\n")
        XCTAssertEqual(text("main.tex"), "Main.\n\\input{chapter}\n")
        XCTAssertEqual(carried(), [])
        XCTAssertTrue(FileManager.default.fileExists(atPath: waitingStore.path))
    }

    func testItFollowsTheMainFileThroughSaveAs() async throws {
        try await start(waitingIn: "main.tex")
        XCTAssertTrue(model.saveTexAs(to: root.appendingPathComponent("copy.tex")), model.captureNote ?? "")
        try await expectItLands(in: "copy.tex", "Main.\(latex)\n\\input{chapter}\n")
        XCTAssertEqual(read("main.tex"), "Main.\n\\input{chapter}\n")
    }

    /// Every store is named after the main file: a chapter's capture was lost, too.
    func testAChaptersCaptureOutlivesSaveAsOfTheMainFile() async throws {
        try await start()
        XCTAssertTrue(model.saveTexAs(to: root.appendingPathComponent("copy.tex")), model.captureNote ?? "")
        try await expectItLands(in: "chapter.tex", "Hello\(latex) FlashTeX.\n")
    }

    func testItFollowsAFileRenamedOutsideTheApp() async throws {
        try await start()
        try FileManager.default.moveItem(at: root.appendingPathComponent("chapter.tex"), to: root.appendingPathComponent("intro.tex"))
        model.project.memberRenamedOnDisk("chapter.tex", to: root.appendingPathComponent("intro.tex"))
        XCTAssertNotNil(text("intro.tex"))
        try await expectItLands(in: "intro.tex", "Hello\(latex) FlashTeX.\n")
    }

    func testStoresThatMovedArePutBack() async throws {
        try await start()
        let moves = try await model.ledgerMoves(ofMember: "chapter.tex", to: "intro.tex").moves
        XCTAssertEqual(moves.map(\.store.lastPathComponent), [waitingStore.lastPathComponent])
        let putBack = try model.carryLedgers(moves)
        XCTAssertEqual(carried().count, 1)
        putBack()
        XCTAssertEqual(carried(), [])
        XCTAssertTrue(FileManager.default.fileExists(atPath: waitingStore.path))
    }
}
