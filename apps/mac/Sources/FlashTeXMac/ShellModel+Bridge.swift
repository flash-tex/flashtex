import AppKit
import UniformTypeIdentifiers
import FlashTeXProtocol

/// Capture-bridge lifecycle for the shell (contract: transfer-v1, bridge commit
/// b5ca96b). The Mac owns UI review, the document transaction and the bridge
/// process: it opens the active document, streams edits, pins destinations,
/// submits captures, converts them, verifies prepared edits and applies each
/// one exactly once through the editor's undo manager.
extension ShellModel {
    var bridgeAttached: Bool { bridge?.running == true }

    func isBridgeCapture(_ captureId: String) -> Bool { bridge?.capture(captureId) != nil }

    /// The most recent capture that can still be converted or reviewed.
    var latestConvertibleCapture: BridgeSession.Capture? {
        bridgeCaptures.last { $0.state == .received || $0.state == .proposed }
    }

    // MARK: attach / detach

    /// Attaches `$FLASHTEX_BRIDGE`, a bundled `flashtex-bridge`, or
    /// `crates/bridge/target/{release,debug}/flashtex-bridge`. With a
    /// conversion provider selected and its key present
    /// (ConversionCredential.swift: Keychain, then the environment) the bridge
    /// runs with that provider's flag and the key in its environment, so
    /// `File > Captures > Convert Capture` is a live conversion; without one it runs
    /// without any provider and conversion reports `provider_disabled`.
    @discardableResult
    func attachDiscoveredBridge() -> Bool {
        guard let url = BridgeClient.locateBridge() else {
            bridgeStatus = "no built flashtex-bridge found (build crates/bridge or set FLASHTEX_BRIDGE)"
            return false
        }
        let launch = Self.bridgeConversionLaunch()
        attachBridge(executable: url, storeDirectory: BridgeClient.defaultStoreDirectory(),
                     provider: launch.provider, environment: launch.environment)
        return true
    }

    /// The provider the bridge is launched with plus its environment for the
    /// resolved credential (no credential or provider "None": `.none`, secrets
    /// stripped, no key). Pure given its inputs so tests can assert the key
    /// lands only on this child.
    static func bridgeConversionLaunch(environment: [String: String] = ProcessInfo.processInfo.environment,
                                       keychain: any ConversionKeychainStore = SecItemKeychain.shared,
                                       preferences: ConversionPreferences = .shared) -> (provider: ConversionProvider, environment: [String: String], credential: ConversionCredential.Resolution?) {
        let selected = ConversionCredential.provider(environment: environment, preferences: preferences)
        let credential = ConversionCredential.resolve(for: selected, environment: environment, keychain: keychain)
        let provider: ConversionProvider = credential == nil ? .none : selected
        let model = ConversionCredential.model(for: selected, environment: environment, preferences: preferences)
        return (provider, ConversionCredential.bridgeEnvironment(provider: provider, credential: credential, model: model, from: environment), credential)
    }

    /// Where the edit-ledger helper comes from: `$FLASHTEX_EDIT_LEDGER`, a bundled
    /// `flashtex-edit-ledger`, or `crates/edit-ledger/target/{release,debug}/…`.
    /// Without it the bridge still attaches but capture insertion is disabled.
    struct LedgerLaunch { var executable: URL; var arguments: [String] = [] }

    /// Launches `executable arguments... --store <storeDirectory>` plus the
    /// edit-ledger helper for the active document, aligns the durable
    /// document, runs the contract's restart reconciliation, then opens the
    /// active document on the bridge.
    func attachBridge(executable: URL, arguments: [String] = [], storeDirectory: URL, provider: ConversionProvider = .none,
                      environment: [String: String]? = nil) {
        bridgeAttachPending = true
        Task {
            defer { bridgeAttachPending = false }
            await attachBridgeAndWait(executable: executable, arguments: arguments, storeDirectory: storeDirectory,
                                      provider: provider, environment: environment)
        }
    }

    @discardableResult
    /// `ledger` nil with `discoverLedger` true uses the discovered helper; pass
    /// `discoverLedger: false` to attach without any edit ledger (insertion disabled).
    /// `environment` nil inherits the app's environment (as before); the
    /// discovered-bridge path passes `ConversionCredential.bridgeEnvironment`.
    func attachBridgeAndWait(executable: URL, arguments: [String] = [], storeDirectory: URL, provider: ConversionProvider = .none,
                             environment: [String: String]? = nil,
                             ledger: LedgerLaunch? = nil, discoverLedger: Bool = true, ledgerStore: URL? = nil) async -> Bool {
        let ledger = ledger ?? (discoverLedger ? EditLedgerClient.locate().map { LedgerLaunch(executable: $0) } : nil)
        let session: BridgeSession
        do {
            session = try BridgeSession(executable: executable, arguments: arguments, storeDirectory: storeDirectory,
                                        provider: provider, environment: environment, projectId: projectId)
        } catch {
            bridgeStatus = "bridge launch failed: \(error.localizedDescription)"
            return false
        }
        setBridge(session)
        // Callbacks and continuations of a session that is no longer `bridge` (detached,
        // replaced) must never touch the model: a queued exit event from an old process
        // would otherwise overwrite the new session's status.
        session.onChange = { [weak self, weak session] in
            guard let self, let session, self.bridge === session else { return }
            self.bridgeStatus = session.status + (session.ledgerError.map { " · " + $0 } ?? "")
            self.bridgeCaptures = session.captures
            self.bridgeDestination = session.destination
        }
        session.exportSource = { [weak self, weak session] url, text in
            guard let self, let session, self.bridge === session, self.documentURL == url else { return "another file is open" }
            return self.saveEntryTex(text) ? nil : self.captureNote ?? "it could not be saved"
        }
        session.onKeptInsertions = { [weak self, weak session] in
            guard let self, let session else { return }
            self.insertKeptCaptures(session)
        }
        // Relaunch after an abnormal helper exit (mac-bridge-recovery): the
        // reconciled ledger may raise the revision floor; the user is told.
        session.onRevisionFloor = { [weak self, weak session] revision in
            guard let self, let session, self.bridge === session else { return }
            self.advanceEditorRevision(atLeast: revision)
        }
        session.onRelaunched = { [weak self, weak session] child, summary in
            guard let self, let session, self.bridge === session else { return }
            self.captureNote = "\(child == .bridge ? "Bridge" : "Edit ledger") relaunched after an abnormal exit: \(summary)"
        }
        // An ordinary edit overlapped the pin (mac-nearby-errors): the bridge
        // would refuse captures at it, so the pin is listed "(invalid)", the
        // companion is told `destination: null`, and the user is asked to pin
        // again. The shell never re-pins on the user's behalf.
        session.onDestinationDropped = { [weak self, weak session] destinationId in
            guard let self, let session, self.bridge === session else { return }
            self.captureNote = "Pinned insertion point \(destinationId) was dropped by an edit that overlapped it; pin again (File > Captures > Pin Insertion Point) before the next capture."
        }
        // Durable ledger first: the helper's document is the authoritative source.
        let path = activePath
        session.sourceOf = { [weak self, weak session] path in
            guard let self else { return (text: "", revision: 0) }
            return self.bridgeSource(path, session: session)
        }
        bridgeLedgerLaunch = ledger
        bridgeStoreRoot = storeDirectory
        bridgeLedgerStores = ledgerStore.map { [path: $0] } ?? [:]
        if let ledger {
            guard await openBridgeLedger(session, ledger: ledger, path: path) else { return false }
        } else {
            captureNote = "No flashtex-edit-ledger helper found (build crates/edit-ledger or set FLASHTEX_EDIT_LEDGER); capture insertion is disabled."
        }
        guard await reconcileBridge(session, path: path) else { return false }
        do {
            try await session.open(path: activePath, revision: editorRevision, text: activeText)
        } catch {
            guard bridge === session else { return false }
            captureNote = "Bridge could not open \(activePath): \((error as? BridgeClient.Failure)?.text ?? "\(error)")"
            return false
        }
        guard bridge === session else { return false }
        insertKeptCaptures(session)
        return true
    }

    /// The text of the project's `path` as it is now and the editor's
    /// revision, whichever tab is in front (the bridge's own copy once the
    /// file is no longer in the project).
    func bridgeSource(_ path: String, session: BridgeSession?) -> (text: String, revision: Int) {
        (documents.first { $0.path == path }?.text ?? session?.shadow[path]?.text ?? "", editorRevision)
    }

    /// Opens the edit ledger on the store of the project's file `path`
    /// (`bridgeLedgerStores`: the one this attach used for it before), which
    /// holds that file alone. False when `session` is no longer the bridge.
    private func openBridgeLedger(_ session: BridgeSession, ledger: LedgerLaunch, path: String) async -> Bool {
        await bridgeLedgerMoves?.value
        guard bridge === session else { return false }
        var kept = session.keptInsertions
        guard let carried = await settleCarriedLedgers(session, ledger: ledger, path: path) else { return false }
        kept += carried
        let unsaved = documentURL == nil && path == project.entryPath ? editorDocumentIDs.id(for: path) : nil
        let before = bridgeUnsavedStore.flatMap { $0.document == unsaved && $0.store.path.hasPrefix(session.storeDirectory.path + "/") ? $0.store : nil }
        let stores = (bridgeLedgerStores[path] ?? before).map { [$0] }
            ?? EditLedgerClient.storeDirectories(under: session.storeDirectory, documentURL: documentURL, path: path, isEntry: path == project.entryPath)
        for store in stores {
            let source = bridgeSource(path, session: session)
            // The helper takes a while to answer: what is typed meanwhile is read again (`currentSource`).
            let outcome = await session.openLedger(executable: ledger.executable, arguments: ledger.arguments, store: store,
                                                   path: path, currentText: source.text, currentRevision: source.revision,
                                                   currentSource: { [weak self, weak session] in self?.bridgeSource(path, session: session) ?? source })
            guard bridge === session else { return false }
            if session.ledgerHoldsAnotherFile, store != stores.last { continue }
            bridgeLedgerStores[path] = store
            if let unsaved { bridgeUnsavedStore = (unsaved, store) }
            switch outcome {
            case .fresh(let r), .aligned(let r), .bufferReplacedStore(let r):
                advanceEditorRevision(atLeast: r)
            case .unavailable(let why):
                captureNote = "Edit ledger unavailable: \(why). Capture insertion is disabled."
            }
            break
        }
        session.keptInsertions = kept + session.keptInsertions
        return true
    }

    /// Before an insertion at the active document: the ledger is brought to
    /// it (it holds one file at a time) and, with the bridge's copy, to the
    /// editor's revision, which the edits of every file of the project move
    /// (#2782). An insertion still being confirmed in another file keeps the
    /// ledger there; false then, with `captureNote` saying so.
    func bridgeFollowActiveDocument() async -> Bool {
        guard let session = bridge, session.running else { return false }
        let path = activePath
        if !session.hasUnsettledInsertion { await bridgeLedgerMoves?.value }
        guard bridge === session, activePath == path else { return false }
        if let ledger = bridgeLedgerLaunch, session.ledgerPath != path {
            guard !session.hasUnsettledInsertion else {
                captureNote = "An insertion in \(session.ledgerPath ?? "another file") is still being confirmed; insert here once it is (or use File > Captures > Retry Capture Delivery)."
                return false
            }
            guard await openBridgeLedger(session, ledger: ledger, path: path),
                  await reconcileBridge(session, path: path) else { return false }
            if insertKeptCaptures(session) {
                captureNote = (captureNote ?? "") + " Then insert this one again."
                return false
            }
        }
        guard activePath == path else { return false } // another tab came to the front meanwhile
        session.followLedger(path: path, text: activeText, revision: editorRevision)
        do { try await session.follow(path: path, text: activeText, revision: editorRevision) } catch {
            captureNote = "Bridge could not open \(path): \((error as? BridgeClient.Failure)?.text ?? "\(error)")"
            return false
        }
        return bridge === session
    }

    /// Contract step 5: consult capture_status and the ledger before anything else.
    /// The source is re-read after every await so edits made meanwhile are honored.
    /// `document` is the file's name now, when the ledger has it by an older
    /// one. False when `session` is no longer the bridge.
    func reconcileBridge(_ session: BridgeSession, path: String, document: String? = nil) async -> Bool {
        let source = document ?? path
        let last = bridgeSource(source, session: session)
        let (actions, minimumRevision) = await session.reconcile(path: path,
                                                                 currentSource: { [weak self, weak session] in self?.bridgeSource(source, session: session) ?? last },
                                                                 statusTimeout: bridgeStatusTimeout)
        guard bridge === session else { return false }
        advanceEditorRevision(atLeast: minimumRevision)
        for action in actions {
            switch action {
            case .confirmed(let editId): captureNote = "Ledger: edit \(editId) confirmed by the bridge."
            case .replayedReceipt(let editId, let rev): captureNote = "Ledger: replayed missing receipt for \(editId) (revision \(rev))."
            case .needsReconciliation(let editId, let why), .retryLater(let editId, let why):
                captureNote = "Ledger: \(editId) — \(why)"
            }
        }
        if session.reconciliationIncomplete {
            captureNote = (captureNote.map { $0 + " " } ?? "") + "Reconciliation incomplete; use File > Captures > Check Capture Connection."
        }
        return true
    }

    /// Makes the insertions the ledger kept (`BridgeSession.keptInsertions`) in
    /// their file as it is now, as one undoable edit; the file comes to the
    /// front. One whose place was changed is not made, and `captureNote` says
    /// so. One this window made already is not made again (it may have been
    /// undone since). True when the editor has, or will get, an edit to apply.
    @discardableResult
    func insertKeptCaptures(_ session: BridgeSession, after said: [String] = []) -> Bool {
        guard bridge === session, let kept = session.keptInsertions.first else { return false }
        guard pendingEdit == nil else {
            project.afterPendingEdit { [weak self, weak session] in
                guard let self, let session else { return }
                self.insertKeptCaptures(session)
            }
            return true
        }
        session.keptInsertions.removeFirst()
        let owed = kept.owed.filter { !appliedCaptureIDs.contains($0.edit.captureId) }
        let path = kept.path
        guard let text = documents.first(where: { $0.path == path })?.text, !owed.isEmpty else { return insertKeptCaptures(session, after: said) }
        let outcome = KeptInsertions.place(owed, ledger: kept.ledgerText, in: text)
        func names(_ edits: [TransferV1.CaptureEdit]) -> String {
            (edits.count == 1 ? "Capture " : "Captures ") + edits.map(\.captureId).joined(separator: ", ")
        }
        var notes = said.isEmpty && session.reconciliationIncomplete ? [captureNote].compactMap { $0 } : said
        if !outcome.lost.isEmpty {
            notes.append("\(names(outcome.lost)) could not be inserted in \(path): the text around the insertion point has changed. "
                + "Send \(outcome.lost.count == 1 ? "it" : "them") again, or paste: " + outcome.lost.map(\.replacement).joined(separator: " "))
        }
        defer { if !notes.isEmpty { captureNote = notes.joined(separator: " ") } }
        let made = owed.map(\.edit).filter { !outcome.lost.contains($0) }
        appliedCaptureIDs.formUnion(made.map(\.captureId))
        guard outcome.text != text else {
            if !notes.isEmpty { captureNote = notes.joined(separator: " ") }
            defer { notes = [] } // the next one says them again with its own
            return insertKeptCaptures(session, after: notes)
        }
        let change = SourceMapping.changedRegion(from: text, to: outcome.text)
        guard let range = text.nsRange(utf8Bytes: .init(path: path, startByte: change.startByte, endByte: change.oldEndByte)) else { return false }
        if activePath != path { activePath = path }
        let token = nextEditToken()
        session.postedInsertions = (token, .init(path: path, owed: owed, ledgerText: kept.ledgerText))
        pendingEdit = .init(path: path, nsRange: range, text: change.replacement, token: token, revision: editorRevision,
                            actionName: PendingEdit.insertCapture)
        notes.append("\(names(made)), waiting from before, \(made.count == 1 ? "goes" : "go") into \(path) now (undo with ⌘Z).")
        if !session.keptInsertions.isEmpty { insertKeptCaptures(session) } // the next, once this one is in
        return true
    }

    /// Re-runs restart reconciliation for entries a transport failure left
    /// undecided, then re-synchronizes the current document.
    @discardableResult
    func retryBridgeReconciliation() async -> Bool {
        guard let session = bridge, session.running else { return false }
        let path = session.ledgerPath ?? activePath // the ledger's file, whichever tab is in front
        let last = bridgeSource(path, session: session)
        let (actions, minimumRevision) = await session.reconcile(path: path,
                                                                 currentSource: { [weak self, weak session] in self?.bridgeSource(path, session: session) ?? last },
                                                                 statusTimeout: bridgeStatusTimeout)
        guard bridge === session else { return false }
        advanceEditorRevision(atLeast: minimumRevision)
        captureNote = actions.isEmpty ? "Nothing left to reconcile." : "Reconciliation: \(actions.count) entr\(actions.count == 1 ? "y" : "ies") processed\(session.reconciliationIncomplete ? "; still incomplete" : "")."
        do { try await session.open(path: activePath, revision: editorRevision, text: activeText) } catch { return false }
        return !session.reconciliationIncomplete
    }

    /// Retries the export/receipt steps of a durable edit whose receipt was withheld.
    func retryBridgeReceipt() {
        guard let bridge else { captureNote = "No bridge attached."; return }
        if bridge.pendingTransaction == nil { captureNote = "No withheld receipt."; return }
        if bridge.commitPendingTransaction() { captureNote = "Receipt sent." } else { captureNote = bridge.status }
    }

    /// Called after a successful save so a pending export is recorded.
    func bridgeSourceSaved(url: URL, text: String) {
        bridge?.sourceSaved(url: url, text: text)
    }

    func detachBridge() { setBridge(nil) }

    // MARK: document synchronization

    func bridgeTextChanged(path: String, old: String, new: String, base: Int, revision: Int) {
        guard let bridge, !bridge.detached, bridge.running || bridge.ledgerUsable else { return } // ledger keeps following typing while the bridge relaunches
        if let expected = bridge.expectedApplication, expected.edit.path == path {
            if new == expected.afterText {
                // Contract step 4: the editor adopted the durable document; export, receipt. No document_edit.
                appliedCaptureIDs.insert(expected.edit.captureId)
                // `documentURL` is the entry's file: a session opened on a member
                // (attached while it was active) exports nothing — the member
                // stays dirty and reaches its own file through save/autosave.
                bridge.applicationApplied(newRevision: revision, afterText: new,
                                          sourceURL: path == project.entryPath ? documentURL : nil) // also drops the pinned destination
                captureNote = "Inserted \(expected.edit.captureId) via bridge edit \(expected.edit.editId) (undo with ⌘Z); pin a new insertion point for the next capture."
                return
            }
            bridge.abandonExpectedApplication("buffer changed differently than the durable document")
            captureNote = "Durable edit \(expected.edit.editId) was not adopted as committed; attach the bridge again to insert it."
        }
        bridge.edited(path: path, oldText: old, newText: new, base: base, revision: revision)
    }

    /// The editor refused `edit`. True when it was a bridge insertion, which
    /// is settled here: the edit ledger holds it already, so it cannot be
    /// reviewed again. When only another document came to the front (its own
    /// text is still the one the insertion was made for), that document is
    /// shown and the edit posted once more, but never over another edit that
    /// is waiting: the two would keep replacing each other. Otherwise it
    /// stays owed: no capture can be inserted until the bridge is attached
    /// again with its file on screen (`insertKeptCaptures`).
    func bridgeInsertionRefused(_ edit: PendingEdit, reason: String) -> Bool {
        if let bridge, let posted = bridge.postedInsertions, posted.token == edit.token {
            bridge.postedInsertions = nil
            let kept = posted.kept
            appliedCaptureIDs.subtract(kept.owed.map(\.edit.captureId))
            if edit.revision != editorRevision || pendingEdit != nil { // typed in meanwhile, or another edit took its turn: worked out again after that
                bridge.keptInsertions.insert(kept, at: 0)
                insertKeptCaptures(bridge)
            } else {
                captureNote = "\(kept.owed.map(\.edit.captureId).joined(separator: ", ")) could not be inserted in \(edit.path): \(reason). To paste it yourself: "
                    + kept.owed.map(\.edit.replacement).joined(separator: " ")
            }
            return true
        }
        guard let bridge, let expected = bridge.expectedApplication, expected.edit.path == edit.path,
              edit.text == expected.edit.replacement || edit.text == expected.afterText else { return false }
        if pendingEdit == nil, let document = edit.document, document != editorDocumentIdentity,
           editorDocumentIDs.path(of: document) == edit.path,
           SourceDigest.sha256Hex(editorText(of: document)) == expected.edit.documentBeforeSha256 {
            activePath = edit.path
            var again = edit
            again.token = nextEditToken()
            pendingEdit = again
        } else {
            bridge.abandonExpectedApplication(reason)
            captureNote = "Capture \(expected.edit.captureId) was not inserted in \(edit.path): \(reason). To insert it, show \(edit.path) and choose File > Captures > Turn On Conversion. Other captures wait until the bridge is attached again."
        }
        return true
    }

    func bridgeDocumentReplaced() {
        guard let bridge, bridge.running else { return }
        bridge.abandonExpectedApplication("document replaced")
        bridge.invalidateDestination()
        Task { try? await bridge.open(path: activePath, revision: editorRevision, text: activeText) }
    }

    // MARK: destinations

    /// Mirrors a local pin to the bridge: the caret (or selection) as a byte
    /// range at the current revision. The local anchor stays for offline use.
    func bridgePin(_ anchor: InsertionAnchor) {
        guard let bridge, bridge.running else { return }
        let text = activeText
        let end = text.utf8ByteRange(of: NSRange(location: caretUTF16, length: caretLengthUTF16))?.end ?? anchor.byteOffset
        Task { await bridgePinAndWait(destinationId: anchor.id, path: anchor.path, revision: anchor.revision,
                                      startByte: anchor.byteOffset, endByte: max(end, anchor.byteOffset), document: anchor.document) }
    }

    @discardableResult
    func bridgePinAndWait(destinationId: String, path: String, revision: Int, startByte: Int, endByte: Int,
                          mode: TransferV1.AnchorMode = .fixed, document: String? = nil) async -> TransferV1.Anchor? {
        guard let bridge, bridge.running else { return nil }
        let document = document ?? editorDocumentIDs.id(for: path)
        do {
            // The bridge takes a pin only at its own revision of a file it holds.
            if path == activePath, revision == editorRevision {
                try await bridge.follow(path: path, text: activeText, revision: revision)
            }
            let a = try await bridge.pin(destinationId: destinationId, path: path, revision: revision, startByte: startByte, endByte: endByte, mode: mode)
            if self.bridge === bridge { bridgePins[destinationId] = (document, path) }
            if mode == .fixed {
                captureNote = "Pinned \(a.destinationId) on the bridge at \(a.path) bytes \(a.startByte)..<\(a.endByte) (revision \(a.pinnedRevision))."
            }
            return a
        } catch {
            captureNote = "Bridge pin failed: \((error as? BridgeClient.Failure)?.text ?? "\(error)")"
            return nil
        }
    }

    /// Finds the document an explicit pin was made in, whatever it is called
    /// now, and returns its path. The bridge knows files by name only, so a
    /// renamed one is pinned again under its new name (in caret mode: a fixed
    /// pin can never change its file). Nil, with `captureNote`, when the
    /// document is closed or the pin's place in it is no longer known.
    func followBridgePin(_ id: String, _ pin: (document: String, path: String)) async -> String? {
        guard let bridge, let path = editorDocumentIDs.path(of: pin.document), documents.contains(where: { $0.path == path }) else {
            captureNote = "\(pin.path), where this capture was to go, is no longer open. Nothing was inserted and the capture is still waiting for review: put the caret where it should go and click Insert at caret."
            return nil
        }
        guard path != pin.path else { return path }
        if let text = documents.first(where: { $0.path == path })?.text {
            try? await bridge.follow(path: path, text: text, revision: editorRevision)
        }
        guard self.bridge === bridge, let d = bridge.destination, d.destinationId == id, d.valid, d.path == path, let held = bridge.shadow[path],
              await bridgePinAndWait(destinationId: id, path: path, revision: held.revision, startByte: d.startByte, endByte: d.endByte,
                                     mode: .caret, document: pin.document) != nil else {
            captureNote = "\(pin.path) is \(path) now, and the pinned place in it was lost. Nothing was inserted and the capture is still waiting for review: put the caret where it should go and click Insert at caret."
            return nil
        }
        return path
    }

    // MARK: approval-time wrap

    /// Where a bridge capture will land if approved now, as a byte offset in
    /// the active document: the caret for an automatic destination, the pin
    /// for an explicit one (nil when that pin is gone).
    func captureLandingByte(destinationId: String) -> Int? {
        if Self.isAutomaticDestinationId(destinationId) {
            return activeText.utf8ByteRange(of: NSRange(location: caretUTF16, length: 0))?.start
        }
        guard let d = bridgeDestination, d.destinationId == destinationId, d.valid, d.path == activePath else { return nil }
        return d.startByte
    }

    /// The bridge row's destination id for a capture (the inspector's copy when
    /// the bridge has no row yet, e.g. after a relaunch).
    func captureDestinationId(_ captureId: String) -> String? {
        bridge?.capture(captureId)?.destinationId ?? captureInbox.item(captureId)?.destinationId
    }

    /// What approving `latex` for `captureId` would insert, exactly: the wrap
    /// decided by the caret's context at its landing point, or why no wrap can
    /// make it legal there. Pure given the document; the inspector and the
    /// review sheet show it, `approveBridgeProposal` sends it.
    func captureInsertionPreview(captureId: String, latex: String) -> (decision: WrapDecision, text: String)? {
        guard let id = captureDestinationId(captureId), let byte = captureLandingByte(destinationId: id) else { return nil }
        let decision = CaretContext.wrapping(for: latex, in: activeText, atByte: byte)
        return (decision, decision.wrapping?.applied(to: latex) ?? latex)
    }

    // MARK: captures

    /// `File > Captures > Submit Sample Capture…`: a PNG/JPEG file becomes one
    /// `capture_submit` bound to the pinned destination.
    func submitSampleCapturePanel() {
        guard bridgeAttached else { captureNote = "Turn on conversion first (File > Captures > Turn On Conversion)."; return }
        guard bridgeDestination?.valid == true else { captureNote = "Pin an insertion point first (⌘⌥P) so the capture has a destination."; return }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.png, .jpeg]
        panel.message = "Choose a PNG or JPEG capture to submit through the bridge"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        Task { await submitCapture(imageAt: url) }
    }

    @discardableResult
    func submitCapture(imageAt url: URL, captureId: String? = nil, instructions: String = CaptureFeatures.defaultInstructions) async -> TransferV1.CaptureReceived? {
        guard let data = try? Data(contentsOf: url) else { captureNote = "Could not read \(url.lastPathComponent)."; return nil }
        let mime = url.pathExtension.lowercased() == "png" ? "image/png" : "image/jpeg"
        return await submitCapture(image: .init(mimeType: mime, dataBase64: data.base64EncodedString()),
                                   captureId: captureId, instructions: instructions)
    }

    /// Builds `capture_submit` from the pinned destination (`base_revision` is
    /// the anchor's pinned revision, never a guess) and shows the receipt.
    @discardableResult
    func submitCapture(image: RuntimeV1.CaptureImage, captureId: String? = nil, instructions: String) async -> TransferV1.CaptureReceived? {
        guard let bridge, bridge.running else { captureNote = "No bridge attached."; return nil }
        guard let destination = bridgeDestination else { captureNote = "Pin an insertion point first (⌘⌥P)."; return nil }
        // A pin an edit overlapped is listed "(invalid)"; the bridge would refuse it
        // (`destination_reselection_required`), so say so instead of sending.
        guard destination.valid else { captureNote = "Pinned insertion point \(destination.destinationId) was dropped by an edit; pin again (⌘⌥P) first."; return nil }
        guard RuntimeV1.acceptedCaptureMimeTypes.contains(image.mimeType) else { captureNote = "Only PNG and JPEG captures are accepted."; return nil }
        let id = captureId ?? "mac-capture-\(UUID().uuidString.lowercased())"
        let submit = RuntimeV1.CaptureSubmit(captureId: id, destinationId: destination.destinationId,
                                             baseRevision: destination.pinnedRevision, image: image, instructions: instructions)
        do {
            let received = try await bridge.submit(submit)
            captureNote = "Capture \(received.captureId) received (durable: \(received.durable)); use File > Captures > Convert Capture."
            return received
        } catch {
            captureNote = "Capture submit failed: \((error as? BridgeClient.Failure)?.text ?? "\(error)")"
            return nil
        }
    }

    /// `File > Captures > Convert Capture`: `capture_convert` for the latest received
    /// capture; a proposal is queued in the review sheet. Provider errors
    /// (`provider_disabled`, `provider_auth_missing`) are shown as plain text.
    func convertLatestCapture() {
        guard let c = latestConvertibleCapture else { captureNote = "No received capture to convert."; return }
        Task { await convertCapture(captureId: c.captureId) }
    }

    /// The `capture_convert` request for this window's document: it names the
    /// engine that typesets it (always "new": the one engine), and the bridge
    /// sends the provider its own feature list for that engine (retirement
    /// plan #1236, S3r).
    func captureConvertRequest(captureId: String, supportedFeatures: [String]? = nil) -> TransferV1.CaptureConvert {
        TransferV1.CaptureConvert(captureId: captureId, supportedFeatures: supportedFeatures ?? CaptureFeatures.supportedFeatures(),
                                  engine: "new")
    }

    @discardableResult
    /// `supportedFeatures` is sent for wire compatibility only; the bridge
    /// picks the list by the request's engine (`captureConvertRequest`).
    func convertCapture(captureId: String, supportedFeatures: [String]? = nil) async -> RuntimeV1.CaptureProposal? {
        guard let bridge, bridge.running else { captureNote = "No bridge attached."; return nil }
        do {
            let proposal = try await bridge.convert(captureConvertRequest(captureId: captureId, supportedFeatures: supportedFeatures))
            enqueue(proposal)
            return proposal
        } catch {
            captureNote = Self.conversionFailureNote(error, provider: bridge.conversionProvider)
            return nil
        }
    }

    /// Plain-text note for a failed `capture_convert`. Bridge provider codes
    /// (crates/bridge grok.rs) are translated into what the user can do; the
    /// bridge's message never contains the key or a provider body.
    static func conversionFailureNote(_ error: Error, provider: ConversionProvider) -> String {
        let failure = error as? BridgeClient.Failure
        let name = provider == .none ? "the conversion provider" : provider.displayName
        switch failure?.code {
        case "provider_disabled":
            return "Conversion unavailable: the bridge was attached without a conversion provider (provider_disabled). Choose a provider and add its API key in Preferences (⌘,) → Capture conversion, or set FLASHTEX_AI_API_KEY, then File > Captures > Turn On Conversion again."
        case "provider_auth_missing":
            return "Conversion unavailable: the bridge found no API key in its environment (provider_auth_missing); re-attach the bridge after adding the key."
        case "provider_auth_error":
            return "\(name) rejected the API key (HTTP 401/403); check the key in Preferences (⌘,) → Capture conversion."
        case "provider_rate_limited":
            return "\(name) is rate limiting this key (HTTP 429); no retry was made — try again later."
        case "provider_timeout":
            return "\(name) did not answer within the bridge's 90 s timeout; no retry was made."
        case "provider_transport_error":
            return "Could not reach \(name) (transport error); no retry was made."
        default:
            return "Conversion unavailable\(provider == .none ? "" : " (\(provider.displayName) enabled)"): \(failure?.text ?? "\(error)")"
        }
    }

    /// Approval for a bridge capture: `capture_prepare_insert` at the current
    /// editor revision, full verification of the returned edit, durable commit
    /// through the edit-ledger helper (source + applied ID, fsynced, receipt
    /// returned), then adoption of the durable document as one undoable editor
    /// edit; `capture_applied` follows once the editor reports the change.
    /// The reviewer's LaTeX must equal the journaled proposal: the contract has
    /// no field to send edited text, so an edited proposal is refused.
    @discardableResult
    func approveBridgeProposal(_ proposal: RuntimeV1.CaptureProposal, latex: String) async -> ApproveOutcome {
        guard let bridge, bridge.running else { captureNote = "No bridge attached."; return .refused("no bridge") }
        guard !appliedCaptureIDs.contains(proposal.captureId) else {
            proposals.removeAll { $0.captureId == proposal.captureId }
            if reviewing?.captureId == proposal.captureId { reviewing = proposals.first }
            captureNote = "Capture \(proposal.captureId) already inserted."
            return .duplicate
        }
        guard latex.trimmingCharacters(in: .whitespacesAndNewlines) == proposal.latex.trimmingCharacters(in: .whitespacesAndNewlines) else {
            captureNote = "Edited LaTeX cannot be inserted through the bridge (transfer-v1 prepares only the journaled proposal); reject and resubmit instead."
            return .refused("edited LaTeX")
        }
        guard bridge.expectedApplication == nil, bridge.pendingTransaction == nil else {
            captureNote = bridge.ledgerError.map { "Nothing was inserted: an earlier capture is unfinished (\($0)). Choose File > Captures > Turn On Conversion first." }
                ?? "Another prepared edit is still being applied or committed."
            return .refused("edit in progress")
        }
        let destinationId = captureDestinationId(proposal.captureId) ?? ""
        // A pinned capture goes to the document it was pinned in, never to
        // another one that has that name now.
        if !Self.isAutomaticDestinationId(destinationId), let pin = bridgePins[destinationId] {
            guard let path = await followBridgePin(destinationId, pin) else {
                if self.bridge === bridge, bridge.destination?.destinationId == destinationId { bridge.invalidateDestination() }
                return .needsReselection("the pinned document is gone")
            }
            guard self.bridge === bridge else { return .refused("bridge detached") }
            if activePath != path { activePath = path }
        }
        let document = editorDocumentIdentity
        guard await bridgeFollowActiveDocument(), self.bridge === bridge else {
            return .refused("the bridge could not follow \(activePath)")
        }
        guard bridge.ledgerUsable else {
            captureNote = "Edit ledger unusable; not applying: \(bridge.ledgerError ?? bridge.ledgerStatus). Reattach to reconcile."
            return .refused("ledger")
        }
        // The automatic destination is the caret *now*: re-pin it under the id
        // the capture was journaled with, then decide the wrap for that place.
        if Self.isAutomaticDestinationId(destinationId) {
            await rebindAutomaticDestination(destinationId)
            guard self.bridge === bridge else { return .refused("bridge detached") }
        }
        var wrap: TransferV1.InsertionWrap?
        if let byte = captureLandingByte(destinationId: destinationId) {
            switch CaretContext.wrapping(for: proposal.latex, in: activeText, atByte: byte) {
            case .wrap(let w): wrap = w.wire
            case .unsafe(let why):
                captureNote = "Cannot insert \(proposal.captureId) here: \(why)."
                return .refused(why)
            }
        }
        let edit: TransferV1.CaptureEdit
        do {
            edit = try await bridge.prepare(captureId: proposal.captureId, expectedRevision: editorRevision, wrap: wrap)
        } catch {
            let f = (error as? BridgeClient.Failure)
            captureNote = Self.insertionRefusalNote(captureId: proposal.captureId, failure: f, fallback: "\(error)",
                                                    automatic: Self.isAutomaticDestinationId(destinationId))
            if f?.code == "already_applied" {
                appliedCaptureIDs.insert(proposal.captureId)
                proposals.removeAll { $0.captureId == proposal.captureId }
                reviewing = proposals.first
                return .duplicate
            }
            if f?.code == "destination_reselection_required" || f?.code == "revision_conflict" {
                bridge.invalidateDestination()
                return .needsReselection(f?.text ?? "reselection required")
            }
            return .refused(f?.text ?? "\(error)")
        }
        guard self.bridge === bridge else { return .refused("bridge detached") }
        guard edit.path != activePath || editorDocumentIdentity == document else { // (another path: `verify` refuses it)
            captureNote = "Nothing was inserted: another document came to the front. The capture is still waiting for review."
            return .refused("the document changed")
        }
        let text = activeText
        switch BridgeSession.verify(edit, projectId: projectId, path: activePath, revision: editorRevision, text: text) {
        case .refused(let why):
            captureNote = "Refused bridge edit \(edit.editId): \(why). Pin a new destination and submit a new capture."
            bridge.invalidateDestination()
            return .needsReselection(why)
        case .ok(let afterText):
            // Durable first: source + applied ID committed together by the helper.
            let applied: EditLedgerV1.Applied
            do {
                applied = try await bridge.applyDurably(edit, afterText: afterText)
            } catch let e as BridgeSession.LedgerError {
                switch e {
                case .unusable(let why): captureNote = "Edit ledger unusable; not applying: \(why)"
                case .transactionPending(let id): captureNote = "Edit \(id) is still being committed; not applying another."
                case .alreadyApplied(let id):
                    captureNote = "Edit \(id) is already durable; not inserting again."
                    appliedCaptureIDs.insert(proposal.captureId)
                    proposals.removeAll { $0.captureId == proposal.captureId }
                    reviewing = proposals.first
                    return .duplicate
                case .refused(let why): captureNote = "Edit ledger refused \(edit.editId); nothing inserted: \(why)"
                }
                return .refused("ledger")
            } catch {
                captureNote = "Edit ledger failed; nothing inserted: \(error.localizedDescription)"
                return .refused("ledger")
            }
            guard self.bridge === bridge else { return .refused("bridge detached") }
            guard editorDocumentIDs.path(of: document) == edit.path else { // renamed or closed while the helper committed
                bridge.abandonExpectedApplication("\(edit.path) was renamed or closed meanwhile")
                captureNote = "Nothing was inserted: \(edit.path) was renamed or closed meanwhile. Turn conversion off and on again to recover the edit (File > Captures)."
                return .refused("the document changed")
            }
            // Adopt the durable document: the prepared range when it matches, else the whole text.
            activePath = edit.path
            if applied.document.text == afterText,
               let ns = text.nsRange(utf8Bytes: .init(path: edit.path, startByte: edit.startByte, endByte: edit.endByte)) {
                pendingEdit = .init(path: edit.path, nsRange: ns, text: edit.replacement, token: nextEditToken(), actionName: PendingEdit.insertCapture)
            } else {
                let whole = NSRange(location: 0, length: (text as NSString).length)
                pendingEdit = .init(path: edit.path, nsRange: whole, text: applied.document.text, token: nextEditToken(), actionName: PendingEdit.insertCapture)
            }
            proposals.removeAll { $0.captureId == proposal.captureId }
            reviewing = proposals.first
            captureNote = "Durable edit \(edit.editId) (revision \(applied.receipt.newRevision)); adopting at bytes \(edit.startByte)..<\(edit.endByte)…"
            return .inserted(byteOffset: edit.startByte)
        }
    }

    /// One sentence the user can act on for a refused `capture_prepare_insert`
    /// (the code alone — the owner's "destination_reselection_required" — told
    /// them nothing). The inspector's failed rows offer the same "Insert at
    /// caret" recovery as a button.
    static func insertionRefusalNote(captureId: String, failure: BridgeClient.Failure?, fallback: String, automatic: Bool) -> String {
        let detail = failure?.text ?? fallback
        switch failure?.code {
        case "destination_reselection_required", "revision_conflict":
            return automatic
                ? "Cannot insert \(captureId): the bridge lost the caret it was bound to (\(detail)). Click Insert at caret again — it re-binds the capture where the caret is now."
                : "Cannot insert \(captureId): the pinned insertion point it was bound to is gone (\(detail)). Put the caret where it should go and click Insert at caret, or pin again (⌘⌥P) and resend."
        case "proposal_context_stale":
            return "Cannot insert \(captureId): the document changed since it was converted against the pinned insertion point (\(detail)). Click Retry conversion, or Insert at caret to bind it to the caret instead."
        case "unsupported_construct_requires_confirmation":
            return "Cannot insert \(captureId) at this caret: \(detail) Move the caret (its own line for display math, outside any $…$) and click Insert at caret again, or convert the capture again there."
        case "proposal_missing":
            return "Cannot insert \(captureId): it has no proposal yet — click Convert first."
        case "capture_rejected":
            return "Cannot insert \(captureId): it was rejected; send a new capture."
        default:
            return "Cannot insert \(captureId): \(detail)"
        }
    }

    func bridgeReject(captureId: String) {
        guard let bridge, bridge.running, bridge.capture(captureId) != nil else { return }
        Task { await bridgeRejectAndWait(captureId: captureId) }
    }

    @discardableResult
    func bridgeRejectAndWait(captureId: String) async -> Bool {
        guard let bridge, bridge.running else { return false }
        do { try await bridge.reject(captureId: captureId); return true }
        catch { captureNote = "Reject failed: \((error as? BridgeClient.Failure)?.text ?? "\(error)")"; return false }
    }
}
