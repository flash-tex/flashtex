import FlashTeXProtocol
import Foundation

/// A capture can wait in the edit ledger's store of a file (refused by the
/// editor, or the app stopped first), and the store is found by the file's
/// name. When the file gets another name its store goes with it, to a folder
/// beside the new name's own; `openBridgeLedger` settles it there and makes the
/// insertions in the renamed file (#3208). It is a move on disk, so it outlives
/// the app, and a new file under the old name never finds the capture.
extension ShellModel {
    struct LedgerMove: Equatable {
        var store: URL
        /// The store of the file's new name; the folder is put beside it.
        var beside: URL
    }

    private var bridgeStoreFolder: URL { bridge?.storeDirectory ?? bridgeStoreRoot ?? BridgeClient.defaultStoreDirectory() }

    /// What goes with the project's file `path` (not the main one) to
    /// `newPath`. Throws why not when a store cannot be read: nothing has
    /// changed then, and the file keeps its name unless the user says to
    /// rename it anyway (`leavingUnreadable`): such stores are then in `left`.
    func ledgerMoves(ofMember path: String, to newPath: String, leavingUnreadable: Bool = false) async throws -> (moves: [LedgerMove], left: [URL]) {
        await bridgeLedgerMoves?.value
        guard documentURL != nil else { return ([], []) }
        if let bridge, bridge.ledgerPath == path, bridge.insertionInProgress {
            throw ProjectDocuments.Refusal(why: "a capture is still being inserted in it; try again in a moment (or choose File > Captures > Retry Capture Delivery)")
        }
        let moves = memberCandidates(path, to: newPath)
        let waiting = try await waitingMoves(moves, leavingUnreadable: leavingUnreadable)
        if let bridge, let open = bridge.ledgerStore, waiting.moves.contains(where: { $0.store == open }) {
            throw ProjectDocuments.Refusal(why: "a capture is being inserted in it; try again in a moment")
        }
        return waiting
    }

    /// Moves the stores, all or none. The closure puts them back.
    func carryLedgers(_ moves: [LedgerMove]) throws -> () -> Void {
        let files = FileManager.default
        var done: [(from: URL, to: URL)] = []
        func back() { for d in done.reversed() { try? files.moveItem(at: d.to, to: d.from) } }
        do {
            for move in moves {
                let to = EditLedgerClient.nextCarriedStore(beside: move.beside)
                try files.moveItem(at: move.store, to: to)
                done.append((move.store, to))
            }
        } catch {
            back()
            throw error
        }
        return back
    }

    /// The member `path` is `newPath` already (renamed outside the app).
    func bridgeMemberRenamed(_ path: String, to newPath: String) {
        guard documentURL != nil else { return }
        carryAfterwards { $0.memberCandidates(path, to: newPath) }
    }

    /// The main file, `entry` until now, has another file (Save As, a first
    /// save, a rename outside the app). Every store of the project is named
    /// after the main file, so the chapters' go too.
    func bridgeEntryMoved(from before: URL?, entry: String) {
        guard let after = documentURL, before?.standardizedFileURL != after.standardizedFileURL else { return }
        let newEntry = project.entryPath
        var used = bridgeLedgerStores
        bridgeLedgerStores = [:]
        if before == nil, let unsaved = bridgeUnsavedStore, unsaved.document == editorDocumentIDs.id(for: newEntry) {
            used[entry] = unsaved.store
            bridgeUnsavedStore = nil
        }
        carryAfterwards { model in
            let folder = model.bridgeStoreFolder
            func beside(_ path: String) -> URL { EditLedgerClient.memberStore(under: folder, documentURL: after, path: path) }
            var moves = used.map { LedgerMove(store: $0.value, beside: beside($0.key == entry ? newEntry : $0.key)) }
            if let before {
                let old = EditLedgerClient.storeDirectory(under: folder, documentURL: before)
                let new = EditLedgerClient.storeDirectory(under: folder, documentURL: after)
                let oldEntry = EditLedgerClient.memberStore(under: folder, documentURL: before, path: entry).lastPathComponent
                for store in EditLedgerClient.stores(in: old.deletingLastPathComponent()) where !moves.contains(where: { $0.store.path == store.path }) {
                    let name = store.lastPathComponent
                    if name == old.lastPathComponent || name.hasPrefix(oldEntry) {
                        moves.append(.init(store: store, beside: beside(newEntry)))
                    } else if name.hasPrefix(old.lastPathComponent + "-") {
                        let member = String(name.dropFirst(old.lastPathComponent.count).prefix(17)) // "-" and the member's 16 digits
                        moves.append(.init(store: store, beside: new.deletingLastPathComponent().appendingPathComponent(new.lastPathComponent + member)))
                    }
                }
            }
            return moves
        }
    }

    /// The file has moved already, so nothing can be refused: a store that
    /// cannot follow stays where it is, and the user is told.
    private func carryAfterwards(_ candidates: @escaping @MainActor (ShellModel) -> [LedgerMove]) {
        let earlier = bridgeLedgerMoves
        bridgeLedgerMoves = Task { @MainActor [weak self] in
            await earlier?.value
            // An insertion being made ends first; an attach ends it, too.
            while let bridge = self?.bridge, bridge.running, bridge.insertionInProgress { try? await Task.sleep(for: .milliseconds(50)) }
            guard let self else { return }
            for move in candidates(self) {
                do { _ = try carryLedgers(try await waitingMoves([move]).moves) } catch {
                    captureNote = "A capture may still be waiting under the file's old name: \((error as? ProjectDocuments.Refusal)?.why ?? error.localizedDescription). It is kept in \(move.store.path)."
                }
            }
        }
    }

    private func memberCandidates(_ path: String, to newPath: String) -> [LedgerMove] {
        let folder = bridgeStoreFolder
        let own = EditLedgerClient.memberStore(under: folder, documentURL: documentURL, path: path)
        let beside = EditLedgerClient.memberStore(under: folder, documentURL: documentURL, path: newPath)
        let used = bridgeLedgerStores.removeValue(forKey: path)
        bridgeLedgerStores[newPath] = nil
        return (EditLedgerClient.carriedStores(beside: own) + [used ?? own]).map { .init(store: $0, beside: beside) }
    }

    /// Those of `moves` in which a capture waits. The session lets go of them
    /// first (`BridgeSession.closeLedger`): a store has one owner at a time.
    private func waitingMoves(_ moves: [LedgerMove], leavingUnreadable: Bool = false) async throws -> (moves: [LedgerMove], left: [URL]) {
        if let bridge, let open = bridge.ledgerStore, moves.contains(where: { $0.store == open }) { await bridge.closeLedger() }
        var waiting: [LedgerMove] = [], left: [URL] = []
        for move in moves where FileManager.default.fileExists(atPath: move.store.appendingPathComponent("document.json").path) {
            guard let launch = bridgeLedgerLaunch ?? EditLedgerClient.locate().map({ LedgerLaunch(executable: $0) }) else {
                waiting.append(move) // no helper to ask: it goes along, whatever is in it
                continue
            }
            do {
                if try await !EditLedgerClient.status(of: move.store, launch).pendingReceipts.isEmpty { waiting.append(move) }
            } catch {
                let failure = error as? LineProcessFailure
                if failure?.code == "store_in_use" {
                    throw ProjectDocuments.Refusal(why: "a capture may be waiting for it, and another copy of FlashTeX is using it; close the file there first")
                }
                if leavingUnreadable { left.append(move.store); continue }
                throw ProjectDocuments.Refusal(why: "captures may be waiting for it in \(move.store.path), and that folder could not be read (\(failure?.text ?? error.localizedDescription))",
                                               unreadableCaptures: true)
            }
        }
        return (waiting, left)
    }

    /// Settles the stores that came with `path` from its earlier names, and
    /// returns the insertions still to be made in it. False when `session` is
    /// no longer the bridge. A store that cannot be settled now stays.
    func settleCarriedLedgers(_ session: BridgeSession, ledger: LedgerLaunch, path: String) async -> [BridgeSession.Kept]? {
        guard documentURL != nil else { return [] }
        let own = EditLedgerClient.memberStore(under: session.storeDirectory, documentURL: documentURL, path: path)
        var kept: [BridgeSession.Kept] = []
        for store in EditLedgerClient.carriedStores(beside: own) {
            let source = bridgeSource(path, session: session)
            do {
                guard let old = try await EditLedgerClient.status(of: store, ledger).document?.path else { continue }
                guard bridge === session else { return nil }
                // The ledger and the bridge know the capture by the name its file had.
                let outcome = await session.openLedger(executable: ledger.executable, arguments: ledger.arguments, store: store,
                                                       path: old, currentText: source.text, currentRevision: source.revision,
                                                       currentSource: { [weak self, weak session] in self?.bridgeSource(path, session: session) ?? source })
                guard bridge === session else { return nil }
                if case .unavailable(let why) = outcome { throw ProjectDocuments.Refusal(why: why) }
                guard await reconcileBridge(session, path: old, document: path) else { return nil }
            } catch {
                guard bridge === session else { return nil }
                captureNote = "Captures waiting for \(path) could not be read: \((error as? ProjectDocuments.Refusal)?.why ?? (error as? LineProcessFailure)?.text ?? error.localizedDescription). They are kept in \(store.path)."
                continue
            }
            kept += session.keptInsertions.map { .init(path: path, owed: $0.owed, ledgerText: $0.ledgerText) }
            let settled = !session.reconciliationIncomplete && !session.hasUnsettledInsertion
            await session.closeLedger()
            guard bridge === session else { return nil }
            if settled { try? FileManager.default.removeItem(at: store) }
        }
        return kept
    }
}

extension EditLedgerClient {
    /// The store of the project's file `path`, beside the main file's own.
    static func memberStore(under root: URL, documentURL: URL?, path: String) -> URL {
        let own = storeDirectory(under: root, documentURL: documentURL)
        return own.deletingLastPathComponent()
            .appendingPathComponent(own.lastPathComponent + "-" + SourceDigest.sha256Hex(path).prefix(16))
    }

    static func stores(in folder: URL) -> [URL] {
        ((try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []).sorted().map { folder.appendingPathComponent($0) }
    }

    /// The stores that came to the file of `own` from its earlier names, oldest first.
    static func carriedStores(beside own: URL) -> [URL] {
        stores(in: own.deletingLastPathComponent()).compactMap { url in carriedNumber(url, beside: own).map { (url, $0) } }
            .sorted { $0.1 < $1.1 }.map(\.0)
    }

    static func nextCarriedStore(beside own: URL) -> URL {
        let last = carriedStores(beside: own).last.flatMap { carriedNumber($0, beside: own) } ?? 0
        return own.deletingLastPathComponent().appendingPathComponent("\(own.lastPathComponent)-from-\(last + 1)")
    }

    private static func carriedNumber(_ store: URL, beside own: URL) -> Int? {
        let prefix = own.lastPathComponent + "-from-"
        return store.lastPathComponent.hasPrefix(prefix) ? Int(store.lastPathComponent.dropFirst(prefix.count)) : nil
    }

    /// What `store` holds, read by a helper of its own that is gone again when
    /// this returns.
    @MainActor static func status(of store: URL, _ launch: ShellModel.LedgerLaunch) async throws -> EditLedgerV1.Status {
        var tries = 0
        while true {
            let client = try EditLedgerClient(executable: launch.executable, arguments: launch.arguments, storeDirectory: store)
            do {
                let status = try await client.status(timeout: 15)
                await client.terminateAndWait()
                return status
            } catch {
                await client.terminateAndWait()
                tries += 1
                // A helper told to stop a moment ago (a detach) may still hold the lock.
                guard (error as? LineProcessFailure)?.code == "store_in_use", tries < 10 else { throw error }
                try await Task.sleep(for: .milliseconds(200))
            }
        }
    }
}
