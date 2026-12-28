import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// Fault/recovery tests for the bridge integration (issue #2 review of 48780a8,
/// plus the edit-ledger adoption addendum): receipt only after the helper's
/// durable commit (and the .tex export when file-backed), a corrupt/unreadable
/// durable store disables application, transient status failures keep
/// evidence, bridge writes never block the main thread, a detached session
/// cannot overwrite its successor, and (section 6) a crashed bridge or helper
/// is relaunched with bounded backoff and reconciled exactly once. Runs
/// against `Fixtures/fake_bridge.py` and `Fixtures/fake_edit_ledger.py`.
@MainActor
final class BridgeRecoveryTests: XCTestCase {
    typealias T = ShellModelBridgeTests

    private func attach(_ model: ShellModel, store: URL, ledgerStore: URL? = nil, ledger: ShellModel.LedgerLaunch? = T.fakeLedger) async -> Bool {
        await model.attachBridgeAndWait(executable: BridgeClientTests.python, arguments: [BridgeClientTests.fakeBridge.path],
                                        storeDirectory: store, ledger: ledger, discoverLedger: false, ledgerStore: ledgerStore)
    }

    /// Attach, pin at byte 5, submit, convert: returns the proposal.
    private func stage(_ model: ShellModel, store: URL, ledgerStore: URL? = nil, captureId: String = "fixture-capture-1") async throws -> RuntimeV1.CaptureProposal {
        let ok = await attach(model, store: store, ledgerStore: ledgerStore)
        XCTAssertTrue(ok, model.captureNote ?? model.bridgeStatus)
        model.caretUTF16 = 5
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        let received = await model.submitCapture(image: try BridgeClientTests.fixtureCapture().image, captureId: captureId, instructions: "t")
        XCTAssertNotNil(received, model.captureNote ?? "")
        let maybeProposal = await model.convertCapture(captureId: captureId)
        return try XCTUnwrap(maybeProposal, model.captureNote ?? "")
    }

    private func chmod(_ url: URL, _ mode: Int) throws {
        try FileManager.default.setAttributes([.posixPermissions: mode], ofItemAtPath: url.path)
    }

    /// `convertCapture` sends the document's engine on the wire (`capture_convert.engine`):
    /// the bridge picks the provider's feature list by it (retirement plan #1236, S3r).
    func testConvertSendsTheDocumentsEngine() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        defer { model.detachBridge() }
        _ = try await stage(model, store: store)
        let lines = try String(contentsOf: store.appendingPathComponent("convert-requests.jsonl"), encoding: .utf8)
            .split(separator: "\n").map { try JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
        let last = try XCTUnwrap(lines.last ?? nil)
        XCTAssertEqual(last["capture_id"] as? String, "fixture-capture-1")
        XCTAssertEqual(last["engine"] as? String, "new", "the one engine (S6)")
    }

    // MARK: 1. receipt only after the durable commit (helper) and the .tex export

    func testPersistenceFailureInsertsNothingAndSendsNoReceipt() async throws {
        let store = try BridgeClientTests.tempStore()
        let ledgerStore = store.appendingPathComponent("documents/doc")
        let model = ShellModel()
        model.autoCompile = false
        let proposal = try await stage(model, store: store, ledgerStore: ledgerStore)
        let bridge = try XCTUnwrap(model.bridge)
        let before = model.activeText
        // Inject: the helper's store directory becomes read-only, so its atomic commit fails.
        try chmod(ledgerStore, 0o500)
        defer { try? chmod(ledgerStore, 0o700) }
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .refused("ledger"), model.captureNote ?? "")
        XCTAssertNil(model.pendingEdit, "nothing staged for the editor")
        XCTAssertEqual(model.activeText, before, "nothing inserted")
        XCTAssertEqual(bridge.transactionTrace, [])
        XCTAssertNil(bridge.pendingTransaction)
        XCTAssertTrue(model.captureNote?.contains("nothing inserted") == true, model.captureNote ?? "")
        try await Task.sleep(nanoseconds: 200_000_000)
        let st = try await bridge.status(captureId: "fixture-capture-1")
        XCTAssertNil(st.applied, "no capture_applied may reach the bridge without a durable commit")
        XCTAssertNotNil(st.prepared, "the bridge prepared the edit; it stays reusable")
        // The helper was reopened after the poisoned handle and is usable again once the store is writable.
        XCTAssertTrue(bridge.ledgerUsable, bridge.ledgerStatus)
        let durable = try await bridge.ledger!.status()
        XCTAssertEqual(durable.document?.text, before)
        XCTAssertEqual(durable.pendingReceipts, [])

        // Repair and approve again: same prepared edit, now committed, adopted, acknowledged.
        try chmod(ledgerStore, 0o700)
        model.enqueue(proposal)
        let retry = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(retry, .inserted(byteOffset: 5), model.captureNote ?? "")
        XCTAssertEqual(bridge.transactionTrace, ["ledger"])
        let pending = try XCTUnwrap(model.pendingEdit)
        model.editApplied(pending, newText: "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n")
        try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
        XCTAssertEqual(bridge.transactionTrace, ["ledger", "receipt", "confirmed"])
        model.detachBridge()
    }

    func testFileBackedDocumentIsExportedBeforeTheReceipt() async throws {
        let store = try BridgeClientTests.tempStore()
        let docURL = store.appendingPathComponent("doc.tex")
        try "Hello FlashTeX.\n".write(to: docURL, atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.autoCompile = false
        model.openTex(at: docURL)
        let proposal = try await stage(model, store: store)
        let bridge = try XCTUnwrap(model.bridge)
        XCTAssertEqual(bridge.ledger?.storeDirectory.path, EditLedgerClient.storeDirectory(under: store, documentURL: docURL).path, "store keyed by the file")
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
        let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
        XCTAssertEqual(try String(contentsOf: docURL, encoding: .utf8), "Hello FlashTeX.\n", "export happens after adoption, not before")
        let pending = try XCTUnwrap(model.pendingEdit)
        model.editApplied(pending, newText: after)
        // Synchronously after adoption: durable commit, then the .tex export, then the receipt was queued.
        XCTAssertEqual(bridge.transactionTrace, ["ledger", "source", "receipt"])
        XCTAssertEqual(try String(contentsOf: docURL, encoding: .utf8), after, "the .tex holds the post-edit text before the receipt")
        XCTAssertFalse(model.isDirty, "the atomic export is the saved state")
        try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
        XCTAssertEqual(bridge.transactionTrace, ["ledger", "source", "receipt", "confirmed"])
        let durable = try await bridge.ledger!.status()
        XCTAssertEqual(durable.document?.text, after)
        XCTAssertEqual(durable.document?.sourceSha256, SourceDigest.sha256Hex(try String(contentsOf: docURL, encoding: .utf8)))
        model.detachBridge()
    }

    /// A bridge session opened on a project member (attached while
    /// chapter.tex was active) must never export that member's text to the
    /// entry's `documentURL`: main.tex keeps its own text and baseline.
    func testMemberApplicationNeverExportsIntoTheEntryFile() async throws {
        let store = try BridgeClientTests.tempStore()
        let mainURL = store.appendingPathComponent("main.tex")
        try "Main.\n\\input{chapter}\n".write(to: mainURL, atomically: true, encoding: .utf8)
        try "Hello FlashTeX.\n".write(to: store.appendingPathComponent("chapter.tex"), atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.autoCompile = false
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: mainURL), .opened)
        let opened = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(opened, .opened(path: "chapter.tex"))
        model.project.switchDocument(to: "chapter.tex")
        let proposal = try await stage(model, store: store)
        let bridge = try XCTUnwrap(model.bridge)
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
        let pending = try XCTUnwrap(model.pendingEdit)
        let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
        model.editApplied(pending, newText: after)
        XCTAssertEqual(model.activeText, after)
        XCTAssertEqual(try String(contentsOf: mainURL, encoding: .utf8), "Main.\n\\input{chapter}\n", "member text must never land in main.tex")
        XCTAssertEqual(model.savedText, "Main.\n\\input{chapter}\n", "the entry's saved baseline is untouched")
        try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
        XCTAssertTrue(model.project.isDirty("chapter.tex"), "the member reaches disk through its own save/autosave")
        model.detachBridge()
    }

    /// main.tex and chapter.tex open, main.tex in front.
    private func openTwoFiles(in store: URL) async throws -> ShellModel {
        let mainURL = store.appendingPathComponent("main.tex")
        try "Main.\n\\input{chapter}\n".write(to: mainURL, atomically: true, encoding: .utf8)
        try "Hello FlashTeX.\n".write(to: store.appendingPathComponent("chapter.tex"), atomically: true, encoding: .utf8)
        let model = ShellModel()
        model.autoCompile = false
        model.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(model.openTex(at: mainURL), .opened)
        let opened = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(opened, .opened(path: "chapter.tex"))
        model.project.switchDocument(to: "main.tex")
        return model
    }

    /// #2782: revisions count the edits of every tab. An edit in a second tab,
    /// then one in the ledger's file, used to stop the store as diverged and
    /// disable capture insertion until a reattach; the pin stays, too.
    func testEditsInAnotherTabKeepTheLedgerAndThePin() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = try await openTwoFiles(in: store)
        let proposal = try await stage(model, store: store) // pinned in main.tex at byte 5
        let bridge = try XCTUnwrap(model.bridge)
        let attachedAt = model.editorRevision
        model.project.switchDocument(to: "chapter.tex")
        for text in ["Hello, FlashTeX.\n", "Hello, my FlashTeX.\n", "Hello, my dear FlashTeX.\n"] { model.updateActiveText(text) }
        XCTAssertEqual(bridge.durable?.revision, attachedAt, "chapter.tex is not the ledger's file")
        model.project.switchDocument(to: "main.tex")
        model.updateActiveText("Main.\n\\input{chapter}\nMore.\n")
        XCTAssertEqual(model.editorRevision, attachedAt + 4)
        XCTAssertNil(bridge.ledgerError)
        XCTAssertEqual(bridge.durable?.revision, model.editorRevision)
        let onDisk = try await bridge.ledger!.status()
        XCTAssertEqual(onDisk.document?.text, model.activeText)
        XCTAssertEqual(onDisk.document?.revision, model.editorRevision)
        XCTAssertEqual(model.bridgeDestination?.valid, true)

        // More typing in the other tab, and straight back to approve: nothing typed in main.tex since.
        model.project.switchDocument(to: "chapter.tex")
        model.updateActiveText("Hello.\n")
        model.project.switchDocument(to: "main.tex")
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
        let pending = try XCTUnwrap(model.pendingEdit)
        XCTAssertEqual(pending.path, "main.tex")
        let after = "Main.\\fakecapture{fixture-capture-1}\n\\input{chapter}\nMore.\n"
        model.editApplied(pending, newText: after)
        XCTAssertEqual(model.activeText, after)
        try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
        XCTAssertNil(bridge.ledgerError)
        model.detachBridge()
    }

    /// A capture pinned in main.tex, then Save As copy.tex, then the old
    /// main.tex opened beside it with the same text: the capture went into
    /// main.tex. It goes where it was pinned, also after typing before the pin.
    func testAPinnedCaptureFollowsItsFileThroughSaveAs() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = try await openTwoFiles(in: store)
        defer { model.detachBridge() }
        let proposal = try await stage(model, store: store) // pinned in main.tex at byte 5
        XCTAssertTrue(model.saveTexAs(to: store.appendingPathComponent("copy.tex")), model.captureNote ?? "")
        let opened = await model.project.openDocument("main.tex")
        XCTAssertEqual(opened, .opened(path: "main.tex"))
        model.project.switchDocument(to: "copy.tex")
        model.updateActiveText("My Main.\n\\input{chapter}\n")
        model.project.switchDocument(to: "main.tex")
        XCTAssertEqual(model.nearbyDestination?.path, "copy.tex", "the companion is told the name it has now")
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 8), model.captureNote ?? "")
        let pending = try XCTUnwrap(model.pendingEdit)
        XCTAssertEqual(pending.path, "copy.tex")
        XCTAssertEqual(model.activePath, "copy.tex")
        // Jumping away before the editor applied it does not lose it, or put it in the other file.
        model.activePath = "main.tex" // as a jump does (`switchDocument` waits for a pending edit)
        do { try await T.waitUntil { model.pendingEdit.map { $0.token != pending.token } ?? false } } catch { return XCTFail("not posted again: \(model.captureNote ?? "")") }
        XCTAssertEqual(model.activePath, "copy.tex")
        XCTAssertEqual(model.pendingEdit?.document, pending.document)
        XCTAssertEqual(model.pendingEdit?.nsRange, pending.nsRange)
        // Refused while another edit waits: that one is left alone.
        let again = try XCTUnwrap(model.pendingEdit)
        model.activePath = "main.tex"
        let other = ShellModel.PendingEdit(path: "main.tex", nsRange: NSRange(location: 0, length: 0), text: "x", token: model.nextEditToken(),
                                           document: model.editorDocumentIdentity)
        model.pendingEdit = other
        model.editRefused(again, reason: "test")
        XCTAssertEqual(model.pendingEdit, other)
        XCTAssertEqual(model.activePath, "main.tex")
        XCTAssertNil(model.bridge?.expectedApplication, "the bridge no longer waits for it")
        XCTAssertTrue(model.captureNote?.contains("show copy.tex and choose File › Captures › Turn On Conversion") == true, model.captureNote ?? "")
        XCTAssertEqual(model.documents.first { $0.path == "main.tex" }?.text, "Main.\n\\input{chapter}\n")
    }

    /// What the note of a refused insertion promises. Until the bridge is
    /// attached again no capture goes in. Attached on another file, that one
    /// takes captures and the refused one stays out; attached with its own
    /// file on screen, it lands there, once, however often that is repeated.
    func testARefusedInsertionLandsOnceInItsOwnFileWhenTheBridgeIsAttachedThere() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = try await openTwoFiles(in: store)
        defer { model.detachBridge() }
        func text(_ path: String) -> String { model.documents.first { $0.path == path }?.text ?? "" }
        func applyPosted(_ expected: String) async throws {
            let edit = try XCTUnwrap(model.pendingEdit, model.captureNote ?? "")
            let new = (model.activeText as NSString).replacingCharacters(in: edit.nsRange, with: edit.text)
            XCTAssertEqual(new, expected)
            model.editApplied(edit, newText: new)
        }
        func next(_ id: String) async throws -> RuntimeV1.CaptureProposal {
            model.caretUTF16 = 5
            model.pinAnchorAtCaret()
            do { try await T.waitUntil { model.bridgeDestination?.path == model.activePath } } catch { XCTFail("no pin: \(model.captureNote ?? "")"); throw error }
            let received = await model.submitCapture(image: try BridgeClientTests.fixtureCapture().image, captureId: id, instructions: "t")
            XCTAssertNotNil(received, model.captureNote ?? "")
            let converted = await model.convertCapture(captureId: id)
            return try XCTUnwrap(converted, model.captureNote ?? "")
        }
        let main = text("main.tex"), chapter = text("chapter.tex")
        let first = try await stage(model, store: store) // main.tex, byte 5
        let approved = await model.approveBridgeProposal(first, latex: first.latex)
        XCTAssertEqual(approved, .inserted(byteOffset: 5), model.captureNote ?? "")
        model.editRefused(try XCTUnwrap(model.pendingEdit), reason: "test")
        XCTAssertNil(model.pendingEdit)

        // Another capture has to wait, and is told why.
        model.project.switchDocument(to: "chapter.tex")
        let second = try await next("later-1")
        let blocked = await model.approveBridgeProposal(second, latex: second.latex)
        XCTAssertEqual(blocked, .refused("edit in progress"))
        XCTAssertTrue(model.captureNote?.contains("an earlier capture is unfinished") == true, model.captureNote ?? "")

        // Attached with chapter.tex on screen: it takes captures; main.tex is as it was.
        var attached = await attach(model, store: store)
        XCTAssertTrue(attached, model.captureNote ?? model.bridgeStatus)
        XCTAssertNil(model.pendingEdit)
        let later = try await next("later-2")
        let inserted = await model.approveBridgeProposal(later, latex: later.latex)
        XCTAssertEqual(inserted, .inserted(byteOffset: 5), model.captureNote ?? "")
        let chapterAfter = "Hello\\fakecapture{later-2} FlashTeX.\n"
        try await applyPosted(chapterAfter)
        do { try await T.waitUntil { model.bridge?.hasUnsettledInsertion == false } } catch { return XCTFail("not settled: \(model.bridgeStatus)") }
        XCTAssertEqual(text("main.tex"), main)
        XCTAssertNotEqual(chapterAfter, chapter)

        // Attached with main.tex on screen: the first one lands there, beside what was typed since (#3204).
        model.project.switchDocument(to: "main.tex")
        model.updateActiveText(main + "Typed since.\n")
        attached = await attach(model, store: store)
        XCTAssertTrue(attached, model.captureNote ?? model.bridgeStatus)
        let mainAfter = "Main.\\fakecapture{fixture-capture-1}\n\\input{chapter}\nTyped since.\n"
        try await applyPosted(mainAfter)
        XCTAssertEqual(text("main.tex"), mainAfter)
        XCTAssertEqual(text("chapter.tex"), chapterAfter)
        do { try await T.waitUntil { model.bridge?.hasUnsettledInsertion == false } } catch { return XCTFail("not settled: \(model.bridgeStatus)") }

        // Once more: nothing is owed, nothing changes.
        attached = await attach(model, store: store)
        XCTAssertTrue(attached, model.captureNote ?? model.bridgeStatus)
        XCTAssertNil(model.pendingEdit)
        XCTAssertEqual(text("main.tex"), mainAfter)
        XCTAssertEqual(text("chapter.tex"), chapterAfter)
    }

    /// Approves a capture at byte 5 of "Hello FlashTeX.\n" and has the editor refuse it.
    private func refuseAnInsertion(_ model: ShellModel, store: URL) async throws {
        let proposal = try await stage(model, store: store)
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
        model.editRefused(try XCTUnwrap(model.pendingEdit), reason: "test")
        XCTAssertNil(model.pendingEdit)
    }

    /// #3204: the insertion point's surroundings were rewritten after the
    /// refusal. Attaching inserts nothing and says so with the capture's text;
    /// what was typed stays, and the next capture goes in.
    func testAKeptInsertionWhosePlaceIsGoneIsNotMade() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        defer { model.detachBridge() }
        try await refuseAnInsertion(model, store: store)
        let typed = "Help, Flash is new.\n"
        model.updateActiveText(typed)
        let attached = await attach(model, store: store)
        XCTAssertTrue(attached, model.captureNote ?? model.bridgeStatus)
        XCTAssertNil(model.pendingEdit)
        XCTAssertEqual(model.activeText, typed)
        XCTAssertTrue(model.captureNote?.contains("could not be inserted in main.tex") == true, model.captureNote ?? "")
        XCTAssertTrue(model.captureNote?.contains("\\fakecapture{fixture-capture-1}") == true, model.captureNote ?? "")
        let next = try await stage(model, store: store, captureId: "later-1")
        XCTAssertNil(model.pendingEdit)
        let outcome = await model.approveBridgeProposal(next, latex: next.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
    }

    /// #3204 through a relaunch of the ledger helper: the same rule, and the
    /// session takes captures again without being attached.
    func testAKeptInsertionKeepsWhatWasTypedWhenTheLedgerIsRelaunched() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        defer { model.detachBridge() }
        try await refuseAnInsertion(model, store: store)
        let bridge = try XCTUnwrap(model.bridge)
        model.updateActiveText("Hello FlashTeX.\nTyped since.\n")
        var reply: Result<EditLedgerV1.Status, LineProcessFailure>?
        bridge.ledger!.send({ LedgerCrashRequest(id: $0) }, as: EditLedgerV1.Status.self) { reply = $0 }
        do { try await T.waitUntil { reply != nil } } catch { return XCTFail("the helper did not stop") }
        do { try await T.waitUntil { model.pendingEdit != nil } } catch { return XCTFail("nothing posted: \(model.captureNote ?? "") \(bridge.ledgerStatus)") }
        let edit = try XCTUnwrap(model.pendingEdit, model.captureNote ?? "")
        let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\nTyped since.\n"
        XCTAssertEqual((model.activeText as NSString).replacingCharacters(in: edit.nsRange, with: edit.text), after)
        model.editApplied(edit, newText: after)
        do { try await T.waitUntil { bridge.durable?.text == after && !bridge.hasUnsettledInsertion } } catch {
            return XCTFail("not settled: \(model.bridgeStatus) \(bridge.log.suffix(6))")
        }
        XCTAssertNil(bridge.ledgerError, bridge.ledgerError ?? "")
        // Undone, then the helper stops again: it does not come back.
        model.updateActiveText("Hello FlashTeX.\nTyped since.\n")
        reply = nil
        let relaunches = bridge.relaunchCount[.ledger] ?? 0
        bridge.ledger!.send({ LedgerCrashRequest(id: $0) }, as: EditLedgerV1.Status.self) { reply = $0 }
        try await waitForRelaunch(bridge, .ledger, count: relaunches + 1)
        XCTAssertNil(model.pendingEdit)
        XCTAssertEqual(model.activeText, "Hello FlashTeX.\nTyped since.\n")
    }

    /// #3204: typed in between the edit being posted and the editor taking it.
    func testAKeptInsertionRefusedForNewerTypingIsWorkedOutAgain() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        defer { model.detachBridge() }
        try await refuseAnInsertion(model, store: store)
        let attached = await attach(model, store: store)
        XCTAssertTrue(attached, model.captureNote ?? model.bridgeStatus)
        let stale = try XCTUnwrap(model.pendingEdit)
        model.updateActiveText("Oh, Hello FlashTeX.\n")
        model.editRefused(stale, reason: "the document changed")
        var edit = try XCTUnwrap(model.pendingEdit, model.captureNote ?? "")
        XCTAssertEqual((model.activeText as NSString).replacingCharacters(in: edit.nsRange, with: edit.text),
                       "Oh, Hello\\fakecapture{fixture-capture-1} FlashTeX.\n")
        // Another edit takes its turn: it goes in after that one.
        let other = ShellModel.PendingEdit(path: "main.tex", nsRange: NSRange(location: 0, length: 4), text: "", token: model.nextEditToken())
        model.pendingEdit = other
        model.editRefused(edit, reason: "another edit replaced it")
        XCTAssertEqual(model.pendingEdit?.token, other.token, "never over an edit that is waiting")
        model.editApplied(try XCTUnwrap(model.pendingEdit), newText: "Hello FlashTeX.\n")
        do { try await T.waitUntil { model.pendingEdit != nil } } catch { return XCTFail("not posted again: \(model.captureNote ?? "")") }
        edit = try XCTUnwrap(model.pendingEdit)
        XCTAssertEqual((model.activeText as NSString).replacingCharacters(in: edit.nsRange, with: edit.text),
                       "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n")
        // Refused with nothing typed: not tried for ever; the text to paste is given.
        model.editRefused(edit, reason: "the text view declined the change")
        XCTAssertNil(model.pendingEdit)
        XCTAssertTrue(model.captureNote?.contains("\\fakecapture{fixture-capture-1}") == true, model.captureNote ?? "")
    }

    /// The pinned file is closed and another one has its name (a tab opened
    /// again is a new document): nothing is inserted, the capture waits.
    func testACaptureWhosePinnedFileIsGoneStaysInTheReviewQueue() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = try await openTwoFiles(in: store)
        defer { model.detachBridge() }
        model.project.switchDocument(to: "chapter.tex")
        let proposal = try await stage(model, store: store) // pinned in chapter.tex at byte 5
        model.project.switchDocument(to: "main.tex")
        _ = await model.project.detachDocument("chapter.tex", discardingEdits: false)
        XCTAssertFalse(model.project.isOpen("chapter.tex"))
        let again = await model.project.openDocument("chapter.tex")
        XCTAssertEqual(again, .opened(path: "chapter.tex"))
        model.project.switchDocument(to: "chapter.tex")
        let before = model.documents
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .needsReselection("the pinned document is gone"), model.captureNote ?? "")
        XCTAssertNil(model.pendingEdit)
        XCTAssertEqual(model.documents, before)
        XCTAssertTrue(model.proposals.contains { $0.captureId == proposal.captureId }, "still in the review queue")
        XCTAssertTrue(model.captureNote?.contains("no longer open") == true, model.captureNote ?? "")
    }

    /// #2782: a capture can go into either tab of one attach, and attaching on
    /// a member no longer takes the entry's store (nor fails on it).
    func testAnInsertionInAnotherTabMovesTheLedgerToIt() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = try await openTwoFiles(in: store)
        let attached = await attach(model, store: store)
        XCTAssertTrue(attached, model.captureNote ?? model.bridgeStatus)
        let bridge = try XCTUnwrap(model.bridge)
        XCTAssertEqual(bridge.ledgerPath, "main.tex")
        model.updateActiveText("Main.\n\\input{chapter}\n% x\n")

        model.project.switchDocument(to: "chapter.tex")
        model.caretUTF16 = 5
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        XCTAssertEqual(model.bridgeDestination?.path, "chapter.tex", model.captureNote ?? "")
        let received = await model.submitCapture(image: try BridgeClientTests.fixtureCapture().image, captureId: "fixture-capture-1", instructions: "t")
        XCTAssertNotNil(received, model.captureNote ?? "")
        let converted = await model.convertCapture(captureId: "fixture-capture-1")
        let proposal = try XCTUnwrap(converted, model.captureNote ?? "")
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
        XCTAssertEqual(bridge.ledgerPath, "chapter.tex")
        let pending = try XCTUnwrap(model.pendingEdit)
        let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
        model.editApplied(pending, newText: after)
        XCTAssertEqual(model.activeText, after)
        try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed && !bridge.hasUnsettledInsertion }

        // Back to main.tex: its own store, brought up to the buffer.
        model.project.switchDocument(to: "main.tex")
        let followed = await model.bridgeFollowActiveDocument()
        XCTAssertTrue(followed, model.captureNote ?? "")
        XCTAssertEqual(bridge.ledgerPath, "main.tex")
        XCTAssertNil(bridge.ledgerError)
        XCTAssertEqual(bridge.durable?.text, "Main.\n\\input{chapter}\n% x\n")
        XCTAssertEqual(bridge.durable?.revision, model.editorRevision)
        model.detachBridge()

        // Attached while chapter.tex is in front: its own store again, not main.tex's.
        model.project.switchDocument(to: "chapter.tex")
        let again = await attach(model, store: store)
        XCTAssertTrue(again, model.captureNote ?? model.bridgeStatus)
        XCTAssertEqual(model.bridge?.ledgerPath, "chapter.tex")
        XCTAssertEqual(model.bridge?.ledgerUsable, true, model.bridge?.ledgerStatus ?? "")
        XCTAssertEqual(model.bridge?.durable?.text, after)
        model.detachBridge()
    }

    func testExportFailureWithholdsReceiptWhileTheDurableCommitStands() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        let proposal = try await stage(model, store: store)
        let bridge = try XCTUnwrap(model.bridge)
        model.documentURL = store.appendingPathComponent("missing-dir/doc.tex") // atomic write cannot succeed here
        model.savedText = model.activeText
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
        let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
        model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after)
        XCTAssertEqual(bridge.transactionTrace, ["ledger"], "durable commit stands; export failed; no receipt")
        XCTAssertTrue(bridge.pendingTransaction?.lastFailure?.contains("export") == true, bridge.pendingTransaction?.lastFailure ?? "")
        XCTAssertTrue(model.bridgeStatus.contains("receipt withheld"), model.bridgeStatus)
        try await Task.sleep(nanoseconds: 150_000_000)
        let st = try await bridge.status(captureId: "fixture-capture-1")
        XCTAssertNil(st.applied)
        let held = try await bridge.ledger!.status()
        XCTAssertEqual(held.pendingReceipts.count, 1, "helper retains the transaction and its snapshot")
        // Edits made meanwhile are held back from the bridge, not sent ahead of the receipt.
        model.updateActiveText(after + "typed\n")
        try await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertFalse(bridge.log.contains { $0.contains("refused") }, bridge.log.joined(separator: "\n"))
        // Saving somewhere writable records the export and releases the receipt; the deferred edit follows.
        model.documentURL = store.appendingPathComponent("doc.tex")
        XCTAssertTrue(model.saveTex())
        try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
        XCTAssertEqual(bridge.transactionTrace, ["ledger", "source", "receipt", "confirmed"])
        try await Task.sleep(nanoseconds: 150_000_000)
        XCTAssertFalse(bridge.log.contains { $0.contains("refused") }, "deferred document_edit applied after the receipt: \(bridge.log)")
        model.caretUTF16 = 0
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        XCTAssertEqual(model.bridgeDestination?.pinnedRevision, model.editorRevision)
        model.detachBridge()
    }

    /// Inserting a capture saves the file as Save does: a read-only file and
    /// one changed on disk keep their bytes, and a later save goes through.
    func testInsertingACaptureNeverReplacesAReadOnlyOrChangedFile() async throws {
        for readOnly in [true, false] {
            let store = try BridgeClientTests.tempStore()
            let model = ShellModel()
            model.autoCompile = false
            defer { model.detachBridge() }
            let proposal = try await stage(model, store: store)
            let bridge = try XCTUnwrap(model.bridge)
            let url = store.appendingPathComponent("doc.tex")
            let onDisk = readOnly ? model.activeText : "Written by another program.\n"
            try onDisk.write(to: url, atomically: true, encoding: .utf8)
            if readOnly { try chmod(url, 0o444) }
            model.documentURL = url
            model.savedText = model.activeText
            _ = await model.approveBridgeProposal(proposal, latex: proposal.latex)
            let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
            model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after)
            XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), onDisk)
            XCTAssertEqual(model.activeText, after, "the insertion stays in the window")
            XCTAssertTrue(model.isDirty)
            XCTAssertEqual(bridge.transactionTrace, ["ledger"])

            if readOnly { try chmod(url, 0o644) } else { try "Hello FlashTeX.\n".write(to: url, atomically: true, encoding: .utf8) }
            XCTAssertTrue(model.saveTex(), model.captureNote ?? "")
            XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), after)
            XCTAssertEqual(bridge.transactionTrace.prefix(3), ["ledger", "source", "receipt"])
        }
    }

    // MARK: 2. corrupt / unreadable durable store fails closed

    func testCorruptOrUnreadableDurableStoreDisablesApplication() async throws {
        let store = try BridgeClientTests.tempStore()
        let ledgerStore = store.appendingPathComponent("documents/doc")
        try FileManager.default.createDirectory(at: ledgerStore, withIntermediateDirectories: true)
        let record = ledgerStore.appendingPathComponent("document.json")
        try Data("{not json".utf8).write(to: record)

        let model = ShellModel()
        model.autoCompile = false
        let proposal = try await stage(model, store: store, ledgerStore: ledgerStore)
        let bridge = try XCTUnwrap(model.bridge)
        XCTAssertFalse(bridge.ledgerUsable)
        XCTAssertTrue(bridge.ledgerError?.contains("unavailable") == true, bridge.ledgerError ?? "")
        XCTAssertTrue(model.bridgeStatus.contains("edit ledger unavailable"), model.bridgeStatus)
        XCTAssertTrue(bridge.reconciliationIncomplete)
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .refused("ledger"))
        XCTAssertNil(model.pendingEdit, "nothing is applied while the durable store is unusable")
        XCTAssertTrue(model.captureNote?.contains("nothing inserted") == true, model.captureNote ?? "")
        XCTAssertEqual(try Data(contentsOf: record), Data("{not json".utf8), "a broken store is never overwritten")
        model.detachBridge()

        // Unreadable (permissions) is the same failure; a missing record is a fresh store.
        try Data("{}".utf8).write(to: record)
        try chmod(record, 0o000)
        defer { try? chmod(record, 0o600) }
        let model2 = ShellModel()
        model2.autoCompile = false
        let ok2 = await attach(model2, store: store, ledgerStore: ledgerStore)
        XCTAssertTrue(ok2)
        XCTAssertFalse(model2.bridge!.ledgerUsable)
        model2.detachBridge()
        try chmod(record, 0o600)
        try FileManager.default.removeItem(at: record)
        let model3 = ShellModel()
        model3.autoCompile = false
        let ok3 = await attach(model3, store: store, ledgerStore: ledgerStore)
        XCTAssertTrue(ok3)
        XCTAssertTrue(model3.bridge!.ledgerUsable, model3.bridge!.ledgerStatus)
        XCTAssertEqual(model3.bridge!.durable?.text, model3.activeText)
        model3.detachBridge()
    }

    // MARK: 3. transient status failures keep evidence

    /// Pre-populates a helper store with applied-but-unconfirmed edits (each
    /// inserting at byte 5) and returns the resulting document text.
    private func seedPendingTransactions(store: URL, captureIds: [String], text: String, undoAfterwards: Bool = false) async throws -> String {
        let client = try EditLedgerClient(executable: BridgeClientTests.python, arguments: [BridgeClientTests.fakeEditLedger.path],
                                          storeDirectory: store, queue: DispatchQueue(label: "seed"))
        var doc = try await client.initialize(.init(projectId: "demo", path: "main.tex", revision: 1, text: text))
        for id in captureIds {
            let edit = TransferV1.CaptureEdit(captureId: id, editId: "capture-\(id)", projectId: "demo", path: "main.tex", expectedRevision: doc.revision,
                                              startByte: 5, endByte: 5, removedText: "", replacement: "[\(id)]", documentBeforeSha256: doc.sourceSha256)
            doc = try await client.apply(edit).document
        }
        if undoAfterwards { doc = try await client.replaceDocument(expectedRevision: doc.revision, expectedSha256: doc.sourceSha256, text: text) }
        client.terminate()
        try await Task.sleep(nanoseconds: 100_000_000) // release the store lock
        return doc.text
    }

    func testTransientStatusFailuresRetainTransactionsAndEvidence() async throws {
        let store = try BridgeClientTests.tempStore()
        let ledgerStore = store.appendingPathComponent("documents/doc")
        let model = ShellModel()
        model.autoCompile = false
        model.bridgeStatusTimeout = 1
        let text = model.activeText
        let durableText = try await seedPendingTransactions(store: ledgerStore, captureIds: ["err-storage_error-1", "garbage-1", "err-capture_missing-1"], text: text)
        let ok = await attach(model, store: store, ledgerStore: ledgerStore)
        XCTAssertTrue(ok, model.captureNote ?? model.bridgeStatus)
        let bridge = try XCTUnwrap(model.bridge)
        // The three insertions the buffer does not have go in as one undoable edit, not the whole file.
        let adoption = try XCTUnwrap(model.pendingEdit)
        XCTAssertEqual((text as NSString).replacingCharacters(in: adoption.nsRange, with: adoption.text), durableText)
        XCTAssertEqual(adoption.nsRange.length, 0)
        XCTAssertGreaterThanOrEqual(model.editorRevision, 4)
        // Bridge-side error that is not a missing/conflicting record, and a garbage reply (no answer
        // within the deadline): transactions untouched, evidence kept, retry offered.
        XCTAssertTrue(bridge.reconciliationIncomplete)
        XCTAssertTrue(model.captureNote?.contains("still unconfirmed") == true, model.captureNote ?? "")
        let st = try await bridge.ledger!.status()
        XCTAssertEqual(st.pendingReceipts.count, 3, "no transaction was confirmed or dropped")
        for tx in st.pendingReceipts { XCTAssertNotNil(tx.documentBefore, "snapshot retained for \(tx.edit.captureId)") }
        XCTAssertEqual(bridge.needsReconciliation.keys.sorted(), ["capture-err-capture_missing-1"])
        XCTAssertTrue(bridge.needsReconciliation["capture-err-capture_missing-1"]?.contains("evidence kept") == true)
        XCTAssertEqual(bridge.transactions.values.filter { !$0.confirmed }.count, 3)
        // Adopting the durable text keeps store and editor aligned (no divergence).
        model.editApplied(adoption, newText: durableText)
        try await T.waitUntil { bridge.durable?.revision == model.editorRevision }
        XCTAssertNil(bridge.ledgerError, bridge.ledgerError ?? "")
        // Explicit resolution is the only path that drops evidence (helper confirm).
        try await bridge.resolveReconciliation(editId: "capture-err-capture_missing-1", note: "operator verified the insertion is in the document")
        let resolved = try await bridge.ledger!.status()
        XCTAssertEqual(resolved.pendingReceipts.map(\.edit.captureId).sorted(), ["err-storage_error-1", "garbage-1"])
        XCTAssertTrue(bridge.needsReconciliation.isEmpty)
        model.detachBridge()
    }

    func testMissingReceiptIsReplayedFromTheRetainedSnapshot() async throws {
        let store = try BridgeClientTests.tempStore()
        let text = "Hello FlashTeX.\n"
        // Bring the fake bridge to "prepared" for a capture (its journal is in-memory, so the
        // reconciliation below runs against this live session rather than a process restart).
        let seed = ShellModel()
        seed.autoCompile = false
        let seeded = await attach(seed, store: store, ledger: nil)
        XCTAssertTrue(seeded)
        seed.caretUTF16 = 5
        seed.pinAnchorAtCaret()
        try await T.waitUntil { seed.bridgeDestination != nil }
        _ = await seed.submitCapture(image: try BridgeClientTests.fixtureCapture().image, captureId: "fixture-capture-1", instructions: "t")
        _ = await seed.convertCapture(captureId: "fixture-capture-1")
        let bridge = seed.bridge!
        let prepared = try await bridge.prepare(captureId: "fixture-capture-1", expectedRevision: seed.editorRevision)
        XCTAssertEqual(prepared.replacement, "\\fakecapture{fixture-capture-1}")

        // A helper store holding a *different* applied edit for the same capture: held, never replayed blindly.
        let ledgerStore = store.appendingPathComponent("documents/doc")
        _ = try await seedPendingTransactions(store: ledgerStore, captureIds: ["fixture-capture-1"], text: text, undoAfterwards: true)
        let open1 = await bridge.openLedger(executable: BridgeClientTests.python, arguments: [BridgeClientTests.fakeEditLedger.path],
                                            store: ledgerStore, path: "main.tex", currentText: text, currentRevision: seed.editorRevision)
        guard case .aligned = open1 else { return XCTFail("\(open1)") }
        let (held, _) = await bridge.reconcile(path: "main.tex", currentSource: { (text, seed.editorRevision) }, statusTimeout: 2)
        guard case .needsReconciliation(let id, let why)? = held.first else { return XCTFail("\(held)") }
        XCTAssertEqual(id, "capture-fixture-capture-1")
        XCTAssertTrue(why.contains("no matching prepared edit"), why)
        let kept = try await bridge.ledger!.status()
        XCTAssertEqual(kept.pendingReceipts.count, 1, "evidence kept")

        // The genuine case: a helper transaction whose edit matches the bridge's prepared edit exactly
        // (applied durably, receipt lost). Reconciliation reopens the pre-edit snapshot and replays it.
        let ledgerStore2 = store.appendingPathComponent("documents/doc2")
        let client = try EditLedgerClient(executable: BridgeClientTests.python, arguments: [BridgeClientTests.fakeEditLedger.path],
                                          storeDirectory: ledgerStore2, queue: DispatchQueue(label: "seed2"))
        _ = try await client.initialize(.init(projectId: "demo", path: "main.tex", revision: prepared.expectedRevision, text: text))
        let applied = try await client.apply(prepared)
        let afterText = applied.document.text
        client.terminate()
        try await Task.sleep(nanoseconds: 100_000_000)
        let open2 = await bridge.openLedger(executable: BridgeClientTests.python, arguments: [BridgeClientTests.fakeEditLedger.path],
                                            store: ledgerStore2, path: "main.tex", currentText: afterText, currentRevision: applied.receipt.newRevision)
        guard case .aligned = open2 else { return XCTFail("\(open2)") }
        let (replay, minimum) = await bridge.reconcile(path: "main.tex", currentSource: { (afterText, applied.receipt.newRevision) }, statusTimeout: 2)
        XCTAssertEqual(replay, [.replayedReceipt(editId: prepared.editId, newRevision: applied.receipt.newRevision)])
        XCTAssertEqual(minimum, applied.receipt.newRevision + 1)
        let st = try await bridge.status(captureId: "fixture-capture-1")
        XCTAssertEqual(st.applied?.editId, prepared.editId, "the bridge now holds the replayed receipt")
        try await T.waitUntil { bridge.transactions[prepared.editId]?.confirmed == true }
        let dropped = try await bridge.ledger!.status()
        XCTAssertEqual(dropped.pendingReceipts, [], "helper dropped the snapshot after the exact acknowledgement")
        // Replaying again is a no-op.
        let (again, _) = await bridge.reconcile(path: "main.tex", currentSource: { (afterText, applied.receipt.newRevision + 1) }, statusTimeout: 2)
        XCTAssertEqual(again, [])
        seed.detachBridge()
    }

    // MARK: 4. writes never block the main thread

    func testStalledBridgeDoesNotBlockMainThreadAndBoundsQueuedBytes() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        let ok = await attach(model, store: store)
        XCTAssertTrue(ok)
        let bridge = try XCTUnwrap(model.bridge)
        model.caretUTF16 = 5
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        let image = try BridgeClientTests.fixtureCapture().image
        // Main-thread heartbeat: must keep ticking while the bridge stops reading stdin.
        var ticks = 0
        var maxGap: TimeInterval = 0
        var lastTick = Date()
        let heartbeat = DispatchSource.makeTimerSource(queue: .main)
        heartbeat.schedule(deadline: .now(), repeating: .milliseconds(25))
        heartbeat.setEventHandler { ticks += 1; let now = Date(); maxGap = max(maxGap, now.timeIntervalSince(lastTick)); lastTick = now }
        heartbeat.resume()
        defer { heartbeat.cancel() }

        // Requests are issued directly on the main thread so the measurement is of send() itself.
        let destination = try XCTUnwrap(model.bridgeDestination)
        func submit(_ id: String, _ img: RuntimeV1.CaptureImage, _ instructions: String) -> RuntimeV1.CaptureSubmit {
            .init(captureId: id, destinationId: destination.destinationId, baseRevision: destination.pinnedRevision, image: img, instructions: instructions)
        }
        var stalledReply: Result<TransferV1.CaptureReceived, BridgeClient.Failure>?
        var largeReply: Result<TransferV1.CaptureReceived, BridgeClient.Failure>?
        // 1. A "slow conversion": the fake bridge sleeps 2 s before replying and reads nothing meanwhile.
        bridge.client.send(.captureSubmit, submit("stall-1", image, "%stall:2"), as: TransferV1.CaptureReceived.self) { stalledReply = $0 }
        try await Task.sleep(nanoseconds: 100_000_000)
        // 2. A multi-MB capture behind it: fills the pipe; the write blocks the I/O queue only.
        let big = RuntimeV1.CaptureImage(mimeType: "image/png", dataBase64: Data(repeating: 0x41, count: 3 * 1024 * 1024).base64EncodedString())
        let start = Date()
        bridge.client.send(.captureSubmit, submit("large-1", big, "t"), as: TransferV1.CaptureReceived.self) { largeReply = $0 }
        let sendDuration = Date().timeIntervalSince(start)
        XCTAssertLessThan(sendDuration, 0.2, "send() returned to the main thread immediately (took \(sendDuration) s)")
        XCTAssertGreaterThan(bridge.client.pendingWriteBytes, 3 * 1024 * 1024, "the large request is queued behind the stalled reader")
        try await Task.sleep(nanoseconds: 800_000_000)
        XCTAssertGreaterThan(bridge.client.pendingWriteBytes, 0, "still queued: the bridge has not resumed reading")
        // The tick COUNT is a proxy for "the main thread kept running": it
        // asks a 25 ms timer to have fired 20 times inside ~0.9 s of sleeps,
        // which needs near-perfect timer delivery. CI saw 15 and 16 -- while
        // maxGap, the assertion that actually detects a blocked main thread,
        // passed. So the proxy is reported on a shared runner and the
        // invariant stays gating everywhere (TimingBudget.swift).
        TimingBudget.assertAtLeast(ticks, 20, "main-thread heartbeat ticks during the stall")
        XCTAssertLessThan(maxGap, 0.5, "a blocked main thread shows as a multi-second heartbeat gap (max gap \(maxGap) s)")
        // Wall-clock over two `Task.sleep`s that nominally total 0.9 s: CI
        // took 1.693 s simply by being slower, which says nothing about the
        // main actor. maxGap above is what proves it was never held.
        TimingBudget.assertWithin(Date().timeIntervalSince(start), 1.5, unit: "s",
                                  "elapsed while the bridge stalled")
        XCTAssertNil(bridge.pendingTransaction)
        // 3. Backpressure: beyond the bound, requests are refused immediately with a clear failure.
        let filler = String(repeating: "x", count: 11 * 1024 * 1024)
        var refused: BridgeClient.Failure?
        let refusal = expectation(description: "backpressure")
        for i in 0..<3 {
            bridge.client.send(.documentOpen, TransferV1.DocumentOpen(projectId: "demo", path: "big\(i).tex", revision: 1, text: filler), as: TransferV1.Empty.self) { result in
                if case .failure(let f) = result, case .backpressure = f, refused == nil { refused = f; refusal.fulfill() }
            }
        }
        await fulfillment(of: [refusal], timeout: 2)
        XCTAssertTrue(refused?.text.contains("not reading") == true, refused?.text ?? "")
        // Same proxy as above, measured again after backpressure. The
        // refusal itself -- the invariant -- is asserted on the line above
        // and gates everywhere.
        TimingBudget.assertAtLeast(ticks, 20, "main-thread heartbeat ticks through backpressure")
        // The stalled and the large capture both complete once the bridge resumes reading.
        try await T.waitUntil(timeout: 30) { stalledReply != nil && largeReply != nil }
        XCTAssertEqual(try stalledReply?.get().durable, true)
        XCTAssertEqual(try largeReply?.get().durable, true)
        XCTAssertGreaterThan(Date().timeIntervalSince(start), 1.0, "the large request really waited for the stall")
        try await T.waitUntil(timeout: 30) { bridge.client.pendingWriteBytes == 0 }
        model.detachBridge()
    }

    // MARK: 5. detached sessions cannot overwrite their successor

    func testDetachAndReattachIgnoresOldSessionEvents() async throws {
        let model = ShellModel()
        model.autoCompile = false
        model.bridgeStatusTimeout = 3
        let storeA = try BridgeClientTests.tempStore(), storeB = try BridgeClientTests.tempStore()
        let text = model.activeText
        // A's attach is still awaiting a slow capture_status (seeded pending transaction) when it is detached.
        let ledgerA = storeA.appendingPathComponent("documents/doc")
        _ = try await seedPendingTransactions(store: ledgerA, captureIds: ["stall-1-a"], text: text, undoAfterwards: true)
        let attachA = Task { await self.attach(model, store: storeA, ledgerStore: ledgerA) }
        try await Task.sleep(nanoseconds: 300_000_000)
        let sessionA = try XCTUnwrap(model.bridge)
        model.detachBridge()
        XCTAssertFalse(model.bridgeAttached)
        let okB = await attach(model, store: storeB)
        XCTAssertTrue(okB, model.captureNote ?? model.bridgeStatus)
        let sessionB = try XCTUnwrap(model.bridge)
        XCTAssertFalse(sessionA === sessionB)
        let resultA = await attachA.value
        XCTAssertFalse(resultA, "the detached attach must report failure, not open on top of B")
        // A's queued exit/termination events and its finished reconcile land now; B's state must survive them.
        try await Task.sleep(nanoseconds: 1_300_000_000)
        XCTAssertFalse(sessionA.running)
        XCTAssertTrue(sessionB.running)
        // Deterministically fire a late callback from the old session (its onChange runs synchronously).
        sessionA.terminate()
        XCTAssertEqual(sessionA.status, "bridge detached")
        XCTAssertNotEqual(model.bridgeStatus, sessionA.status, "a detached session's callback must not reach the model")
        XCTAssertTrue(model.bridgeStatus.contains("open at revision"), model.bridgeStatus)
        XCTAssertFalse(model.bridgeStatus.contains("exited") || model.bridgeStatus.contains("detached"), model.bridgeStatus)
        XCTAssertEqual(model.bridge?.storeDirectory, storeB)
        // B is fully usable.
        model.caretUTF16 = 5
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        XCTAssertEqual(model.bridgeDestination?.pinnedRevision, model.editorRevision)
        // Immediate detach/reattach without an await in between.
        model.detachBridge()
        let storeC = try BridgeClientTests.tempStore()
        let okC = await attach(model, store: storeC)
        XCTAssertTrue(okC)
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertTrue(model.bridgeAttached)
        XCTAssertTrue(model.bridgeStatus.contains("open at revision"), model.bridgeStatus)
        model.detachBridge()
    }

    // MARK: edits while the ledger helper is starting

    /// The helper takes a while to start and to answer `status`, and until it has the session has
    /// no durable document to persist an edit to. What is typed in that time must still reach the
    /// store when the open completes. It did not: the store was compared with the text as the
    /// attach began, "matched the buffer", and was left with the older text at the editor's own
    /// revision number, so the next edit found it diverged and capture insertion was disabled
    /// until a reattach. (main, run 42912571683: `testEditsDuringReconciliation...` on a runner
    /// slow enough for its 300 ms sleep to end here.)
    func testEditsWhileTheLedgerOpensReachTheDurableStore() async throws {
        let store = try BridgeClientTests.tempStore()
        let ledgerStore = store.appendingPathComponent("documents/doc")
        let model = ShellModel()
        model.autoCompile = false
        let text = model.activeText
        // A store that holds the buffer's text, nothing pending: the open finds them in agreement.
        _ = try await seedPendingTransactions(store: ledgerStore, captureIds: [], text: text)
        let attachTask = Task { await self.attach(model, store: store, ledgerStore: ledgerStore) }
        // The attach runs to its first wait, inside openLedger: the helper is launched and has not answered.
        for _ in 0 ..< 100_000 where model.bridge == nil { await Task.yield() }
        let opening = try XCTUnwrap(model.bridge)
        XCTAssertNil(opening.durable, "the helper had answered before the edits: not the case under test")
        model.updateActiveText("typed while the ledger opened\n")
        model.updateActiveText("typed twice while the ledger opened\n")
        let attached = await attachTask.value
        XCTAssertTrue(attached, model.captureNote ?? model.bridgeStatus)
        let bridge = try XCTUnwrap(model.bridge)
        XCTAssertTrue(bridge === opening)
        XCTAssertNil(bridge.ledgerError, bridge.ledgerError ?? "")
        // The editor, the session's mirror, the helper's own store and the bridge agree.
        XCTAssertEqual(model.activeText, "typed twice while the ledger opened\n")
        XCTAssertEqual(bridge.durable?.text, "typed twice while the ledger opened\n")
        XCTAssertEqual(bridge.durable?.revision, model.editorRevision)
        let st = try await bridge.ledger!.status()
        XCTAssertEqual(st.document?.text, "typed twice while the ledger opened\n")
        XCTAssertEqual(st.document?.revision, model.editorRevision)
        XCTAssertEqual(bridge.shadow["main.tex"]?.text, "typed twice while the ledger opened\n")
        XCTAssertEqual(bridge.shadow["main.tex"]?.revision, model.editorRevision)
        // The next ordinary edit is persisted on top of it: the store has not diverged.
        model.updateActiveText("and once more\n")
        XCTAssertNil(bridge.ledgerError, bridge.ledgerError ?? "")
        let st2 = try await bridge.ledger!.status()
        XCTAssertEqual(st2.document?.text, "and once more\n")
        XCTAssertEqual(st2.document?.revision, model.editorRevision)
        XCTAssertNil(bridge.ledgerError, bridge.ledgerError ?? "")
        model.detachBridge()
    }

    // MARK: edits while reconciliation is awaiting the bridge

    func testEditsDuringReconciliationAreCarriedByTheInitialOpen() async throws {
        let store = try BridgeClientTests.tempStore()
        let ledgerStore = store.appendingPathComponent("documents/doc")
        let model = ShellModel()
        model.autoCompile = false
        model.bridgeStatusTimeout = 3
        let text = model.activeText
        _ = try await seedPendingTransactions(store: ledgerStore, captureIds: ["stall-1-e"], text: text, undoAfterwards: true)
        let attachTask = Task { await self.attach(model, store: store, ledgerStore: ledgerStore) }
        // Reconciliation starts in the turn that opened the ledger (`durable` set) and then waits
        // for the bridge: capture_status of "stall-1-e" takes a second. (A fixed 300 ms sleep put
        // the edits there only when both helpers had started by then; on a slow runner they came
        // while the ledger was still opening, the case of the next test: main, run 42912571683.)
        try await T.waitUntil { model.bridge?.durable != nil }
        model.updateActiveText("edited while reconciling\n")
        model.updateActiveText("edited twice while reconciling\n")
        let revisionDuring = model.editorRevision
        let attached = await attachTask.value
        XCTAssertTrue(attached, model.captureNote ?? model.bridgeStatus)
        let bridge = try XCTUnwrap(model.bridge)
        // No document_edit went out before document_open (that would be document_missing → refused).
        XCTAssertFalse(bridge.log.contains { $0.contains("refused") }, bridge.log.joined(separator: "\n"))
        XCTAssertEqual(bridge.shadow["main.tex"]?.text, "edited twice while reconciling\n")
        XCTAssertEqual(bridge.shadow["main.tex"]?.revision, revisionDuring)
        // The durable document followed the edits (ordinary replaces); the pending transaction was
        // held (fake bridge has no record → needsReconciliation) with its evidence intact.
        try await T.waitUntil { bridge.durable?.revision == revisionDuring }
        XCTAssertEqual(bridge.durable?.text, "edited twice while reconciling\n")
        XCTAssertNil(bridge.ledgerError, bridge.ledgerError ?? "")
        XCTAssertEqual(bridge.needsReconciliation.keys.sorted(), ["capture-stall-1-e"])
        let st = try await bridge.ledger!.status()
        XCTAssertEqual(st.pendingReceipts.count, 1)
        // The bridge holds the edited text: a pin at the current revision and range succeeds.
        model.caretUTF16 = 6
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        XCTAssertEqual(model.bridgeDestination?.pinnedRevision, revisionDuring)
        XCTAssertEqual(model.bridgeDestination?.binding.sourceSha256, SourceDigest.sha256Hex("edited twice while reconciling\n"))
        model.detachBridge()
    }

    // MARK: 6. automatic relaunch of the bridge and edit-ledger helpers

    private struct LedgerCrashRequest: Encodable { var id: String; var operation = "crash" }

    /// Waits for `child`'s n-th automatic relaunch and its reconciliation to finish.
    private func waitForRelaunch(_ bridge: BridgeSession, _ child: BridgeSession.Child, count: Int, timeout: TimeInterval = 10) async throws {
        try await T.waitUntil(timeout: timeout) { bridge.relaunchCount[child] == count && bridge.relaunching == nil }
    }

    private func journaledCaptureIDs(store: URL) throws -> [String] {
        let data = try Data(contentsOf: store.appendingPathComponent("fake_journal.json"))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any]).keys.sorted()
    }

    func testBridgeCrashIsRelaunchedAndStateReconciled() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        var notes: [(BridgeSession.Child, String)] = []
        let proposal = try await stage(model, store: store)
        let bridge = try XCTUnwrap(model.bridge)
        bridge.onRelaunched = { notes.append(($0, $1)) }
        // One full insertion, then a second capture pinned and received but not yet converted.
        let awaited1 = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(awaited1, .inserted(byteOffset: 5))
        model.editApplied(try XCTUnwrap(model.pendingEdit), newText: "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n")
        try await T.waitUntil { model.bridgeCaptures.first?.state == .confirmed }
        model.caretUTF16 = 0
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        let pinned = try XCTUnwrap(model.bridgeDestination)
        let r2 = await model.submitCapture(image: try BridgeClientTests.fixtureCapture().image, captureId: "fixture-capture-2", instructions: "t")
        XCTAssertNotNil(r2, model.captureNote ?? "")
        let revisionBefore = model.editorRevision

        // Abnormal exit (status 3) mid-request: the request fails, the session reports the exit
        // with the relaunch delay, and relaunches the same executable/arguments/store.
        do { _ = try await bridge.status(captureId: "crash-status-1"); XCTFail("the fake bridge must have exited") }
        catch let f as BridgeClient.Failure { XCTAssertTrue(f.isTransient, f.text) }
        try await T.waitUntil { !bridge.running }
        XCTAssertTrue(bridge.status.contains("bridge exited (3); relaunching in 0.2 s"), bridge.status)
        XCTAssertTrue(model.bridgeStatus.contains("relaunching"), model.bridgeStatus)
        try await waitForRelaunch(bridge, .bridge, count: 1)
        XCTAssertTrue(bridge.running)
        XCTAssertTrue(model.bridgeAttached)
        XCTAssertTrue(bridge.client.isRunning)
        XCTAssertEqual(bridge.client.storeDirectory, store, "same store")
        XCTAssertTrue(bridge.status.contains("relaunched 1×") && bridge.status.contains("open at revision \(revisionBefore)"), bridge.status)
        XCTAssertEqual(model.editorRevision, revisionBefore, "no phantom revision")
        // The pinned destination was restored identically (document still at the pinned revision).
        XCTAssertEqual(model.bridgeDestination, pinned)
        XCTAssertEqual(notes.count, 1)
        XCTAssertEqual(notes.first?.0, .bridge)
        XCTAssertTrue(notes.first?.1.contains("pinned destination \(pinned.destinationId) restored") == true, notes.first?.1 ?? "")
        XCTAssertFalse(bridge.reconciliationIncomplete)
        XCTAssertNil(bridge.ledgerError)
        // The confirmed transaction stays confirmed (nothing re-inserted); the ledger holds no pending receipt.
        let awaited2 = try await bridge.ledger!.status().pendingReceipts
        XCTAssertEqual(awaited2, [])
        XCTAssertEqual(model.activeText, "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n")
        // The earlier capture is still in the (durable) journal; the pending one converts and inserts
        // against the restored destination, exactly once.
        let st1 = try await bridge.status(captureId: "fixture-capture-1")
        XCTAssertEqual(st1.applied?.editId, "capture-fixture-capture-1")
        let maybe_p2 = await model.convertCapture(captureId: "fixture-capture-2")
        let p2 = try XCTUnwrap(maybe_p2, model.captureNote ?? "")
        let awaited4 = await model.approveBridgeProposal(p2, latex: p2.latex)
        XCTAssertEqual(awaited4, .inserted(byteOffset: 0), model.captureNote ?? "")
        let after2 = "\\fakecapture{fixture-capture-2}Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
        model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after2)
        try await T.waitUntil { model.bridgeCaptures.first { $0.captureId == "fixture-capture-2" }?.state == .confirmed }
        XCTAssertEqual(model.activeText.components(separatedBy: "\\fakecapture{fixture-capture-2}").count, 2)
        // Typing after the relaunch still streams to both children.
        model.updateActiveText(after2 + "more\n")
        try await T.waitUntil { bridge.durable?.revision == model.editorRevision }
        model.caretUTF16 = 0
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        XCTAssertEqual(model.bridgeDestination?.pinnedRevision, model.editorRevision)
        XCTAssertFalse(bridge.log.contains { $0.contains("refused") }, bridge.log.joined(separator: "\n"))
        model.detachBridge()
    }

    func testDestinationLostWhenSourceMovedPastThePinIsReported() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        var notes: [String] = []
        let ok = await attach(model, store: store)
        XCTAssertTrue(ok)
        let bridge = try XCTUnwrap(model.bridge)
        bridge.onRelaunched = { notes.append($1) }
        model.caretUTF16 = 5
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        model.updateActiveText("Hello FlashTeX. typed\n") // the pin's revision is now in the past
        try await T.waitUntil { bridge.durable?.revision == model.editorRevision }
        _ = try? await bridge.status(captureId: "crash-status-1")
        try await waitForRelaunch(bridge, .bridge, count: 1)
        XCTAssertNil(model.bridgeDestination, "a destination that cannot be restored identically is dropped")
        XCTAssertTrue(notes.first?.contains("was lost with the bridge") == true, notes.first ?? "")
        XCTAssertTrue(bridge.status.contains("open at revision \(model.editorRevision)"), bridge.status)
        model.detachBridge()
    }

    func testReceiptInFlightAtBridgeCrashIsSettledFromTheLedgerExactlyOnce() async throws {
        for (captureId, expected) in [("crash-applied-once-1", "confirmed by the bridge"), ("crash-applied-before-once-1", "replayed receipt")] {
            let store = try BridgeClientTests.tempStore()
            let model = ShellModel()
            model.autoCompile = false
            var notes: [String] = []
            let proposal = try await stage(model, store: store, captureId: captureId)
            let bridge = try XCTUnwrap(model.bridge)
            bridge.onRelaunched = { notes.append($1) }
            let awaited5 = await model.approveBridgeProposal(proposal, latex: proposal.latex)
            XCTAssertEqual(awaited5, .inserted(byteOffset: 5), model.captureNote ?? "")
            let after = "Hello\\fakecapture{\(captureId)} FlashTeX.\n"
            // Adoption sends capture_applied; the fake bridge exits while it is in flight.
            model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after)
            XCTAssertEqual(bridge.transactionTrace, ["ledger", "receipt"])
            try await T.waitUntil { !bridge.running }
            try await waitForRelaunch(bridge, .bridge, count: 1)
            // Reported uncertain at the relaunch, then settled through the ledger-guarded reconciliation.
            XCTAssertTrue(bridge.log.contains { $0.contains("receipt for capture-\(captureId) was") && $0.contains("when the bridge exited") }, bridge.log.joined(separator: "\n"))
            XCTAssertTrue(notes.first?.contains(expected) == true, "\(captureId): \(notes.first ?? "")")
            let capture = try XCTUnwrap(bridge.capture(captureId))
            XCTAssertEqual(capture.state, .confirmed, "\(captureId): \(capture.note)")
            XCTAssertNil(bridge.pendingTransaction)
            XCTAssertEqual(bridge.transactions["capture-\(captureId)"]?.confirmed, true)
            let awaited6 = try await bridge.ledger!.status().pendingReceipts
            XCTAssertEqual(awaited6, [], captureId)
            XCTAssertEqual(model.activeText, after, "inserted exactly once")
            XCTAssertEqual(bridge.durable?.text, after)
            let st = try await bridge.status(captureId: captureId)
            // With the parent's onRevisionFloor hook the reconciled ledger may raise the
            // editor revision past the revision the bridge recorded at application; the
            // applied revision is never ahead of the editor.
            XCTAssertNotNil(st.applied?.newRevision, captureId)
            XCTAssertLessThanOrEqual(st.applied?.newRevision ?? Int.max, model.editorRevision, captureId)
            // The bridge snapshot is current again: a pin at the live revision succeeds.
            model.caretUTF16 = 0
            model.pinAnchorAtCaret()
            try await T.waitUntil { model.bridgeDestination != nil }
            XCTAssertEqual(model.bridgeDestination?.pinnedRevision, model.editorRevision)
            model.detachBridge()
        }
    }

    func testDurableEditAwaitingAdoptionSurvivesABridgeRelaunch() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        var notes: [String] = []
        let proposal = try await stage(model, store: store)
        let bridge = try XCTUnwrap(model.bridge)
        bridge.onRelaunched = { notes.append($1) }
        let awaited7 = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(awaited7, .inserted(byteOffset: 5))
        let pending = try XCTUnwrap(model.pendingEdit)
        XCTAssertNotNil(bridge.expectedApplication)
        // The bridge dies before the editor adopts the durable edit.
        _ = try? await bridge.status(captureId: "crash-status-1")
        try await waitForRelaunch(bridge, .bridge, count: 1)
        XCTAssertNotNil(bridge.expectedApplication, "the adoption is still expected")
        XCTAssertNotNil(bridge.pendingTransaction)
        XCTAssertTrue(notes.first?.contains("awaits adoption") == true, notes.first ?? "")
        // Adoption now: recognized (no document_edit), receipt accepted by the relaunched bridge.
        let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
        model.editApplied(pending, newText: after)
        try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
        XCTAssertEqual(bridge.transactionTrace, ["ledger", "receipt", "confirmed"])
        XCTAssertEqual(model.activeText, after)
        XCTAssertFalse(bridge.log.contains { $0.contains("refused") }, bridge.log.joined(separator: "\n"))
        model.detachBridge()
    }

    func testLedgerCrashDuringApplyInsertsExactlyOnce() async throws {
        // Crash after the durable commit (reply lost): the relaunched helper reports the
        // transaction; the edit is adopted once. Crash before the commit: nothing inserted,
        // the approval is retried and inserts once.
        for captureId in ["crash-after-commit-1", "crash-before-commit-1"] {
            let store = try BridgeClientTests.tempStore()
            let model = ShellModel()
            model.autoCompile = false
            let proposal = try await stage(model, store: store, captureId: captureId)
            let bridge = try XCTUnwrap(model.bridge)
            let after = "Hello\\fakecapture{\(captureId)} FlashTeX.\n"
            var outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
            if captureId.hasPrefix("crash-before-commit") {
                XCTAssertEqual(outcome, .refused("ledger"), model.captureNote ?? "")
                XCTAssertNil(model.pendingEdit)
                XCTAssertEqual(bridge.capture(captureId)?.state, .proposed, bridge.capture(captureId)?.note ?? "")
                XCTAssertTrue(bridge.ledgerUsable, bridge.ledgerStatus)
                let awaited8 = try await bridge.ledger!.status().pendingReceipts
                XCTAssertEqual(awaited8, [], "nothing committed")
                model.enqueue(proposal)
                outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
            }
            XCTAssertEqual(outcome, .inserted(byteOffset: 5), "\(captureId): \(model.captureNote ?? "")")
            XCTAssertTrue(bridge.ledgerUsable, bridge.ledgerStatus)
            XCTAssertEqual(bridge.transactionTrace, ["ledger"])
            XCTAssertEqual(bridge.durable?.text, after)
            model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after)
            try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
            try await T.waitUntil { bridge.transactions["capture-\(captureId)"]?.confirmed == true }
            XCTAssertEqual(model.activeText, after, "\(captureId): inserted exactly once")
            let awaited9 = try await bridge.ledger!.status().pendingReceipts
            XCTAssertEqual(awaited9, [])
            // A repeat approval is a duplicate on every path.
            model.enqueue(proposal)
            let awaited10 = await model.approveBridgeProposal(proposal, latex: proposal.latex)
            XCTAssertEqual(awaited10, .duplicate)
            XCTAssertEqual(model.activeText, after)
            // The dead helper's queued exit never reaches the session (identity-guarded): no error, no second relaunch.
            try await Task.sleep(nanoseconds: 400_000_000)
            XCTAssertNil(bridge.ledgerError, bridge.ledgerError ?? "")
            XCTAssertTrue(bridge.ledgerUsable)
            model.detachBridge()
        }
    }

    func testLedgerCrashIsRelaunchedAndRealignedWithTheEditor() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        var notes: [(BridgeSession.Child, String)] = []
        let ok = await attach(model, store: store)
        XCTAssertTrue(ok)
        let bridge = try XCTUnwrap(model.bridge)
        bridge.onRelaunched = { notes.append(($0, $1)) }
        model.updateActiveText("Hello FlashTeX. typed\n")
        try await T.waitUntil { bridge.durable?.revision == model.editorRevision }

        // Idle crash: exit 3 with no request outstanding.
        let dead = try XCTUnwrap(bridge.ledger)
        var reply: Result<EditLedgerV1.Status, LineProcessFailure>?
        dead.send({ LedgerCrashRequest(id: $0) }, as: EditLedgerV1.Status.self) { reply = $0 }
        try await T.waitUntil { reply != nil }
        try await T.waitUntil { !bridge.ledgerUsable }
        XCTAssertTrue(bridge.ledgerStatus.contains("relaunching in 0.2 s"), bridge.ledgerStatus)
        XCTAssertTrue(model.bridgeStatus.contains("edit ledger exited (3)"), model.bridgeStatus)
        // Typing while the helper is down is not lost: the relaunch realigns the store with the
        // live buffer (no pending receipts → the buffer replaces the stored text).
        model.updateActiveText("Hello FlashTeX. typed more\n")
        try await waitForRelaunch(bridge, .ledger, count: 1)
        XCTAssertTrue(bridge.ledgerUsable, bridge.ledgerStatus)
        XCTAssertFalse(bridge.ledger === dead)
        XCTAssertTrue(bridge.ledgerStatus.hasPrefix("relaunched: "), bridge.ledgerStatus)
        XCTAssertEqual(bridge.durable?.text, "Hello FlashTeX. typed more\n")
        XCTAssertEqual(bridge.durable?.revision, model.editorRevision)
        XCTAssertEqual(notes.map(\.0), [.ledger])
        XCTAssertTrue(bridge.running, "the bridge was untouched")
        XCTAssertNil(bridge.ledgerError)
        let relaunchedStatus = try await bridge.ledger!.status()
        XCTAssertEqual(relaunchedStatus.document?.text, "Hello FlashTeX. typed more\n")

        // Crash during replace_document (typing): the transient failure does not poison the
        // session; after the relaunch the store follows the editor again.
        model.updateActiveText("Hello %ledger-crash-once\n")
        try await waitForRelaunch(bridge, .ledger, count: 2)
        XCTAssertNil(bridge.ledgerError, bridge.ledgerError ?? "")
        XCTAssertEqual(bridge.durable?.text, "Hello %ledger-crash-once\n")
        XCTAssertEqual(bridge.durable?.revision, model.editorRevision)
        model.updateActiveText("Hello again\n")
        try await T.waitUntil { bridge.durable?.revision == model.editorRevision && bridge.durable?.text == "Hello again\n" }
        let awaited11 = try await bridge.ledger!.status().document?.revision
        XCTAssertEqual(awaited11, model.editorRevision)

        // A full insertion works on the relaunched helper.
        model.caretUTF16 = 5
        model.pinAnchorAtCaret()
        try await T.waitUntil { model.bridgeDestination != nil }
        _ = await model.submitCapture(image: try BridgeClientTests.fixtureCapture().image, captureId: "fixture-capture-1", instructions: "t")
        let maybe_proposal = await model.convertCapture(captureId: "fixture-capture-1")
        let proposal = try XCTUnwrap(maybe_proposal, model.captureNote ?? "")
        let awaited13 = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(awaited13, .inserted(byteOffset: 5), model.captureNote ?? "")
        model.editApplied(try XCTUnwrap(model.pendingEdit), newText: "Hello\\fakecapture{fixture-capture-1} again\n")
        try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
        model.detachBridge()
    }

    func testLedgerCrashWithPendingReceiptKeepsTheEvidence() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        let proposal = try await stage(model, store: store)
        let bridge = try XCTUnwrap(model.bridge)
        model.documentURL = store.appendingPathComponent("missing-dir/doc.tex") // export fails → receipt withheld
        model.savedText = model.activeText
        let awaited14 = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(awaited14, .inserted(byteOffset: 5))
        let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
        model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after)
        XCTAssertEqual(bridge.transactionTrace, ["ledger"])
        // Undo in the editor (durable store keeps the tombstone + pending receipt), then the helper dies.
        model.updateActiveText("Hello FlashTeX.\n")
        try await T.waitUntil { bridge.durable?.revision == model.editorRevision }
        var reply: Result<EditLedgerV1.Status, LineProcessFailure>?
        bridge.ledger!.send({ LedgerCrashRequest(id: $0) }, as: EditLedgerV1.Status.self) { reply = $0 }
        try await T.waitUntil { reply != nil }
        try await waitForRelaunch(bridge, .ledger, count: 1)
        // Store text == buffer (the undo was persisted): aligned, no adoption; the receipt is still owed.
        XCTAssertTrue(bridge.ledgerUsable, bridge.ledgerStatus)
        XCTAssertEqual(bridge.durable?.text, model.activeText)
        XCTAssertNil(model.pendingEdit)
        let kept = try await bridge.ledger!.status()
        XCTAssertEqual(kept.pendingReceipts.count, 1, "evidence kept across the relaunch")
        XCTAssertNotNil(bridge.pendingTransaction, "the live transaction still owes its receipt")
        model.detachBridge()
    }

    func testRelaunchLimitPerMinuteLeavesTheExitVisible() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        let ok = await attach(model, store: store)
        XCTAssertTrue(ok)
        let bridge = try XCTUnwrap(model.bridge)
        for n in 1...BridgeSession.maxRelaunches {
            _ = try? await bridge.status(captureId: "crash-status-\(n)")
            try await T.waitUntil { !bridge.running }
            let delay = BridgeSession.relaunchDelays[n - 1]
            XCTAssertTrue(bridge.status.contains(String(format: "relaunching in %.1f s", delay)), bridge.status)
            try await waitForRelaunch(bridge, .bridge, count: n)
            XCTAssertTrue(bridge.running)
        }
        _ = try? await bridge.status(captureId: "crash-status-4")
        try await T.waitUntil { !bridge.running }
        try await Task.sleep(nanoseconds: 600_000_000)
        XCTAssertFalse(bridge.running)
        XCTAssertEqual(bridge.relaunchCount[.bridge], BridgeSession.maxRelaunches)
        XCTAssertTrue(bridge.status.contains("not relaunched") && bridge.status.contains("Turn On Conversion"), bridge.status)
        XCTAssertTrue(model.bridgeStatus.contains("not relaunched"), model.bridgeStatus)
        XCTAssertFalse(model.bridgeAttached)
        XCTAssertTrue(bridge.ledgerUsable, "the ledger is independent of the bridge's fate")
        model.detachBridge()
    }

    func testExplicitDetachCancelsAPendingRelaunchAndCleanExitNeverRelaunches() async throws {
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        let ok = await attach(model, store: store)
        XCTAssertTrue(ok)
        let session = try XCTUnwrap(model.bridge)
        _ = try? await session.status(captureId: "crash-status-1")
        try await T.waitUntil { !session.running }
        XCTAssertTrue(session.status.contains("relaunching"), session.status)
        model.detachBridge()
        XCTAssertTrue(session.detached)
        try await Task.sleep(nanoseconds: 700_000_000)
        XCTAssertFalse(session.running)
        XCTAssertNil(session.relaunchCount[.bridge], "detach cancelled the pending relaunch")
        XCTAssertFalse(session.client.isRunning)
        XCTAssertEqual(session.status, "bridge detached")
        XCTAssertFalse(model.bridgeAttached)

        // A clean exit (status 0) is not a crash: no relaunch.
        let model2 = ShellModel()
        model2.autoCompile = false
        let ok2 = await attach(model2, store: try BridgeClientTests.tempStore())
        XCTAssertTrue(ok2)
        let clean = try XCTUnwrap(model2.bridge)
        model2.caretUTF16 = 0
        model2.pinAnchorAtCaret()
        try await T.waitUntil { model2.bridgeDestination != nil }
        _ = await model2.submitCapture(image: try BridgeClientTests.fixtureCapture().image, captureId: "fixture-capture-1", instructions: "%exit")
        try await T.waitUntil { !clean.running }
        try await Task.sleep(nanoseconds: 700_000_000)
        XCTAssertEqual(clean.status, "bridge exited (0)")
        XCTAssertNil(clean.relaunchCount[.bridge])
        XCTAssertFalse(clean.running)
        model2.detachBridge()
    }

    func testCrashDuringCaptureSubmitLeavesTheCaptureUncertainAndRetryable() async throws {
        // Journaled before the crash (the retry returns the same record) and not journaled
        // (the retry creates it): both end with exactly one journal entry.
        for directive in ["%crash-once-journaled", "%crash-once"] {
            let store = try BridgeClientTests.tempStore()
            let model = ShellModel()
            model.autoCompile = false
            let ok = await attach(model, store: store)
            XCTAssertTrue(ok)
            let bridge = try XCTUnwrap(model.bridge)
            model.caretUTF16 = 5
            model.pinAnchorAtCaret()
            try await T.waitUntil { model.bridgeDestination != nil }
            let pinned = try XCTUnwrap(model.bridgeDestination)
            let image = try BridgeClientTests.fixtureCapture().image
            let r1 = await model.submitCapture(image: image, captureId: "fixture-capture-1", instructions: directive)
            XCTAssertNil(r1)
            let uncertain = try XCTUnwrap(bridge.capture("fixture-capture-1"))
            XCTAssertEqual(uncertain.state, .uncertain, uncertain.note)
            XCTAssertTrue(uncertain.note.contains("resubmit with the same capture ID"), uncertain.note)
            XCTAssertEqual(model.bridgeCaptures.last?.state, .uncertain, "visible to the shell")
            XCTAssertTrue(model.captureNote?.contains("could not be added") == true, model.captureNote ?? "")
            try await waitForRelaunch(bridge, .bridge, count: 1)
            XCTAssertEqual(model.bridgeDestination, pinned, "destination restored: the resubmission binds to the same target")
            XCTAssertEqual(bridge.capture("fixture-capture-1")?.state, .uncertain, "the relaunch does not guess")
            // Identical resubmission: idempotent on the bridge; exactly one journal record.
            let r2 = await model.submitCapture(image: image, captureId: "fixture-capture-1", instructions: directive)
            XCTAssertEqual(r2?.durable, true, "\(directive): \(model.captureNote ?? "")")
            XCTAssertEqual(bridge.capture("fixture-capture-1")?.state, .received)
            XCTAssertEqual(try journaledCaptureIDs(store: store), ["fixture-capture-1"])
            // …and it inserts once against the restored destination.
            let maybe_proposal = await model.convertCapture(captureId: "fixture-capture-1")
            let proposal = try XCTUnwrap(maybe_proposal, model.captureNote ?? "")
            let awaited16 = await model.approveBridgeProposal(proposal, latex: proposal.latex)
            XCTAssertEqual(awaited16, .inserted(byteOffset: 5), model.captureNote ?? "")
            let after = "Hello\\fakecapture{fixture-capture-1} FlashTeX.\n"
            model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after)
            try await T.waitUntil { model.bridgeCaptures.last?.state == .confirmed }
            XCTAssertEqual(model.activeText, after)
            XCTAssertEqual(try journaledCaptureIDs(store: store), ["fixture-capture-1"])
            model.detachBridge()
        }
    }

    // MARK: helpers that stay alive but stop answering

    /// Waits for `cond`; a timeout fails the test (it is the bug under test, not a slow machine).
    private func expectWithin(_ seconds: TimeInterval, _ what: String, _ cond: @escaping () -> Bool) async -> Bool {
        let start = Date()
        while !cond() {
            if Date().timeIntervalSince(start) > seconds { XCTFail("not within \(Int(seconds)) s: \(what)"); return false }
            try? await Task.sleep(nanoseconds: 30_000_000)
        }
        return true
    }

    /// The bridge takes `capture_applied` and never answers (alive, not
    /// reading). Without a deadline the transaction stayed pending forever:
    /// every keystroke was held back for it and later captures were refused
    /// (`transactionPending`). Now the receipt times out, the bridge is
    /// restarted, the receipt is settled from the edit ledger, and the reopen
    /// carries the text typed meanwhile.
    func testABridgeThatStopsAnsweringTheReceiptIsRestartedAndTheReceiptSettled() async throws {
        let captureId = "hang-applied-once-1"
        let store = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        var notes: [String] = []
        let proposal = try await stage(model, store: store, captureId: captureId)
        let bridge = try XCTUnwrap(model.bridge)
        bridge.receiptTimeout = 1
        bridge.onRelaunched = { notes.append($1) }
        let outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
        XCTAssertEqual(outcome, .inserted(byteOffset: 5), model.captureNote ?? "")
        let after = "Hello\\fakecapture{\(captureId)} FlashTeX.\n"
        model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after)
        XCTAssertEqual(bridge.transactionTrace, ["ledger", "receipt"])
        // Typing while the receipt is unanswered: held back for it.
        model.updateActiveText(after + "typed\n")
        model.updateActiveText(after + "typed twice\n")
        XCTAssertEqual(bridge.deferredEditCount, 2)
        guard await expectWithin(60, "the unanswering bridge is restarted and reconciled", {
            bridge.relaunchCount[.bridge] == 1 && bridge.relaunching == nil
        }) else { model.detachBridge(); return }
        XCTAssertTrue(bridge.log.contains { $0.contains("capture_applied unanswered") }, bridge.log.joined(separator: "\n"))
        XCTAssertTrue(bridge.log.contains { $0.contains("receipt for capture-\(captureId) was in flight when the bridge exited") }, bridge.log.joined(separator: "\n"))
        XCTAssertNil(bridge.pendingTransaction)
        XCTAssertEqual(bridge.deferredEditCount, 0)
        XCTAssertNotEqual(bridge.capture(captureId)?.state, .applied, bridge.capture(captureId)?.note ?? "")
        XCTAssertEqual(model.activeText, after + "typed twice\n", "inserted exactly once, the typing kept")
        XCTAssertEqual(bridge.shadow["main.tex"]?.text, after + "typed twice\n")
        XCTAssertTrue(bridge.status.contains("open at revision \(model.editorRevision)"), bridge.status)
        XCTAssertTrue(bridge.running)
        model.detachBridge()
    }

    /// A letter typed while the insertion is being recorded: the capture went
    /// to a place worked out before it, or the recorded text replaced it.
    func testWhatIsTypedWhileACaptureIsRecordedStays() async throws {
        let store = try BridgeClientTests.tempStore(), ledger = try BridgeClientTests.tempStore()
        let model = ShellModel()
        model.autoCompile = false
        defer { model.detachBridge() }
        let proposal = try await stage(model, store: store, ledgerStore: ledger, captureId: "hang-after-commit-1")
        let bridge = try XCTUnwrap(model.bridge)
        bridge.ledgerApplyTimeout = 3
        var outcome: ShellModel.ApproveOutcome?
        Task { outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex) }
        func recorded() -> Bool {
            let files = FileManager.default.enumerator(at: ledger, includingPropertiesForKeys: nil)?.compactMap { $0 as? URL } ?? []
            return files.contains { (try? String(contentsOf: $0, encoding: .utf8))?.contains("fakecapture") == true }
        }
        try await T.waitUntil { recorded() }
        XCTAssertNil(outcome)
        model.updateActiveText("Oh, Hello FlashTeX.\n")
        guard await expectWithin(60, "the approval returns", { outcome != nil }) else { return }
        if let edit = model.pendingEdit, edit.revision == nil || edit.revision == model.editorRevision { // the editor makes it
            model.editApplied(edit, newText: (model.activeText as NSString).replacingCharacters(in: edit.nsRange, with: edit.text))
        }
        XCTAssertTrue(["Oh, Hello FlashTeX.\n", "Oh, Hello\\fakecapture{hang-after-commit-1} FlashTeX.\n"].contains(model.activeText), model.activeText)
    }

    /// The edit ledger takes `apply` and never answers (alive, not reading),
    /// before or after its durable commit. Without a deadline the approval
    /// never returned. Now it times out, the helper is stopped and the store
    /// reopened: a committed edit is adopted once; an uncommitted one is not
    /// inserted and its retry inserts once.
    func testALedgerThatStopsAnsweringApplyEndsTheApprovalAndInsertsExactlyOnce() async throws {
        for captureId in ["hang-after-commit-1", "hang-before-commit-1"] {
            let store = try BridgeClientTests.tempStore()
            let model = ShellModel()
            model.autoCompile = false
            let proposal = try await stage(model, store: store, captureId: captureId)
            let bridge = try XCTUnwrap(model.bridge)
            bridge.ledgerApplyTimeout = 1
            let hung = bridge.ledger
            let after = "Hello\\fakecapture{\(captureId)} FlashTeX.\n"
            var first: ShellModel.ApproveOutcome?
            Task { first = await model.approveBridgeProposal(proposal, latex: proposal.latex) }
            guard await expectWithin(60, "\(captureId): the approval returns", { first != nil }) else { model.detachBridge(); return }
            XCTAssertFalse(hung?.isRunning ?? false, "the unanswering helper was stopped")
            XCTAssertFalse(bridge.ledger === hung)
            XCTAssertTrue(bridge.log.contains { $0.contains("no reply within 1 s") }, bridge.log.joined(separator: "\n"))
            var outcome = first!
            if captureId.hasPrefix("hang-before-commit") {
                XCTAssertEqual(outcome, .refused("ledger"), model.captureNote ?? "")
                XCTAssertNil(model.pendingEdit)
                XCTAssertNil(bridge.pendingTransaction)
                XCTAssertTrue(bridge.ledgerUsable, bridge.ledgerStatus)
                let pending = try await bridge.ledger!.status().pendingReceipts
                XCTAssertEqual(pending, [], "nothing committed")
                model.enqueue(proposal)
                outcome = await model.approveBridgeProposal(proposal, latex: proposal.latex)
            }
            XCTAssertEqual(outcome, .inserted(byteOffset: 5), "\(captureId): \(model.captureNote ?? "")")
            XCTAssertTrue(bridge.ledgerUsable, bridge.ledgerStatus)
            XCTAssertEqual(bridge.durable?.text, after)
            model.editApplied(try XCTUnwrap(model.pendingEdit), newText: after)
            guard await expectWithin(30, "\(captureId): confirmed", { model.bridgeCaptures.last?.state == .confirmed }) else { model.detachBridge(); return }
            XCTAssertEqual(model.activeText, after, "\(captureId): inserted exactly once")
            XCTAssertNil(bridge.pendingTransaction)
            model.detachBridge()
        }
    }
}
