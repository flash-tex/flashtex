import FlashTeXProtocol

/// Capture insertions the edit ledger committed and the editor never made
/// (refused, or the app stopped first), worked out again on the text as it is
/// now (#3204). Each goes in at its own place or not at all: the ledger's copy
/// of the file is older than the editor's and never replaces it.
enum KeptInsertions {
    struct Outcome: Equatable {
        /// `current` with the insertions that still have their place.
        var text: String
        /// Not in `text`: what surrounded them was changed.
        var lost: [TransferV1.CaptureEdit] = []
    }

    /// `owed`, oldest first, are the edits that led to `ledger`.
    static func place(_ owed: [EditLedgerV1.AppliedTransaction], ledger: String, in current: String) -> Outcome {
        // Back from the ledger's text to the one before each insertion.
        var steps: [(edit: TransferV1.CaptureEdit, before: String, after: String, at: Int)] = []
        var lost: [TransferV1.CaptureEdit] = []
        var text = ledger
        for tx in owed.reversed() {
            let edit = tx.edit
            guard let at = start(of: tx, in: text),
                  let before = text.replacing(bytes: at, edit.replacement, with: edit.removedText) else {
                lost.insert(edit, at: 0)
                continue
            }
            steps.insert((edit, before, text, at), at: 0)
            text = before
        }
        var out = current
        for step in steps {
            let inserted = step.edit.replacement.utf8.count, removed = step.edit.removedText.utf8.count
            if shifted(step.at, inserted, from: step.after, to: out) != nil { continue } // it is there already
            if let at = shifted(step.at, removed, from: step.before, to: out),
               let next = out.replacing(bytes: at, step.edit.removedText, with: step.edit.replacement) {
                out = next
            } else if !out.contains(step.edit.replacement) {
                lost.append(step.edit)
            }
        }
        return Outcome(text: out, lost: lost.filter { !out.contains($0.replacement) })
    }

    /// Where `tx`'s replacement starts in `text`, which is the text it left
    /// or, when that is still known, one typed in since.
    private static func start(of tx: EditLedgerV1.AppliedTransaction, in text: String) -> Int? {
        if SourceDigest.sha256Hex(text) == tx.documentAfterSha256 { return tx.edit.startByte }
        guard let after = tx.documentBefore?.text.replacing(bytes: tx.edit.startByte, tx.edit.removedText, with: tx.edit.replacement) else { return nil }
        return shifted(tx.edit.startByte, tx.edit.replacement.utf8.count, from: after, to: text)
    }

    /// Where the `length` bytes at `at` of `old` are in `new`; nil when what
    /// changed between the two touches them. Text typed exactly at an empty
    /// place stays before it, as text typed at the caret does.
    private static func shifted(_ at: Int, _ length: Int, from old: String, to new: String) -> Int? {
        guard old != new else { return at }
        let r = SourceMapping.changedRegion(from: old, to: new)
        if r.oldEndByte <= at { return at + r.newEndByte - r.oldEndByte }
        return r.startByte >= at + length ? at : nil
    }
}

private extension String {
    /// Self with `old`, which must be the bytes at `start`, replaced by `new`.
    func replacing(bytes start: Int, _ old: String, with new: String) -> String? {
        let bytes = Array(utf8), end = start + old.utf8.count
        guard start >= 0, end <= bytes.count, bytes[start..<end].elementsEqual(old.utf8) else { return nil }
        return String(decoding: bytes[..<start] + Array(new.utf8) + bytes[end...], as: UTF8.self)
    }
}
