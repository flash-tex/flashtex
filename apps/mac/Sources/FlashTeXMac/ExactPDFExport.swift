import AppKit
import Foundation

/// `File > Export > Export PDF…` (⌘⇧E) — the app's only PDF export route, and the bytes
/// `File > Print…` sends to the printer: the PDF pdflatex would write for the
/// editor's text, from the engine host's one-shot `export: true` run
/// (`EngineV3Session.export`), published through the export session (a
/// sibling temp file, the overwrite-conflict check, an atomic rename;
/// ExportSession.swift). The result is reported in `captureNote`.
extension ShellModel {
    /// Why `File > Export > Export PDF…` would refuse right now, or nil if it would open
    /// the save panel. `File > Print…` shares this predicate
    /// (`PrintController.exportWouldProceed`) so the two commands cannot drift:
    /// they print and write the same bytes from the same run.
    func exportPDFRefusal() -> String? {
        engineV3.exportRefusal()
    }

    /// `File > Export > Export PDF…`: the engine's PDF, to a file chosen in a save panel.
    func exportPDF() {
        exportPDFEngineV3()
    }

    /// Export PDF…: the PDF pdflatex would write for the editor's text, from
    /// the host (`EngineV3Session.export`), published through the export
    /// session (atomic, conflict-checked, cancellable from the status bar).
    func exportPDFEngineV3() {
        if let why = engineV3.exportRefusal() { reportExportFailure(why); return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.pdf]
        panel.nameFieldStringValue = "\(exportJobName).pdf"
        panel.message = "Export the PDF \(engineV3.engineName) would write for this document"
        if let dir = exportDirectory { panel.directoryURL = dir }
        Task {
            guard let out = await panel.choose(for: self) else { return }
            rememberExportDirectory(of: out)
            exportPDFEngineV3(to: .recordingCurrentDisk(out)) { [weak self] report in
                if case .failed(let why) = report.state { self?.reportExportFailure(why) }
            }
        }
    }

    /// An exported PDF's suggested name: the main file's as it is now, not
    /// as it was at the last compile (Save As renames it).
    var exportJobName: String {
        let job = (EngineV3Session.mainFile(model: self) as NSString).lastPathComponent.replacingOccurrences(of: ".tex", with: "")
        return job.isEmpty ? "document" : job
    }

    /// Where an export's save panel opens (#2829): the folder this project
    /// last exported to, while it exists, else the entry document's folder.
    /// Unset, AppKit opened the last folder any panel used -- often another
    /// project's, where `main.pdf` then went (or replaced its PDF).
    var exportDirectory: URL? {
        guard let doc = documentURL else { return nil }
        if let last = (EngineV3.defaults.dictionary(forKey: Self.exportFoldersKey)?[doc.standardizedFileURL.path] as? String) {
            var isDir: ObjCBool = false
            if FileManager.default.fileExists(atPath: last, isDirectory: &isDir), isDir.boolValue { return URL(fileURLWithPath: last, isDirectory: true) }
        }
        return doc.deletingLastPathComponent()
    }

    /// Records the folder an export of this project went to (the save
    /// panel's choice): its next export panel opens there. Keyed by the
    /// entry document's path; an unsaved buffer records nothing.
    func rememberExportDirectory(of out: URL) {
        guard let doc = documentURL else { return }
        var all = EngineV3.defaults.dictionary(forKey: Self.exportFoldersKey) ?? [:]
        all[doc.standardizedFileURL.path] = out.deletingLastPathComponent().standardizedFileURL.path
        EngineV3.defaults.set(all, forKey: Self.exportFoldersKey)
    }

    /// Save As in the same folder is the same project: its exports keep going
    /// where they went. (In another folder that would replace this one's PDF.)
    func carryExportDirectory(from old: URL, to new: URL) {
        var all = EngineV3.defaults.dictionary(forKey: Self.exportFoldersKey) ?? [:]
        let from = old.standardizedFileURL, to = new.standardizedFileURL
        guard from.deletingLastPathComponent() == to.deletingLastPathComponent(), all[to.path] == nil, let folder = all[from.path] else { return }
        all[to.path] = folder
        EngineV3.defaults.set(all, forKey: Self.exportFoldersKey)
    }

    /// The defaults key of the per-project export folders.
    static let exportFoldersKey = "FlashTeX.EngineV3.exportFolders"

    /// The engine-v3 export to a chosen destination (no panel; tests).
    func exportPDFEngineV3(to destination: ExportSession.Destination, completion: (@MainActor (ExportSession.Report) -> Void)? = nil) {
        captureNote = "Exporting PDF…"
        let started = exportSession.startExternal(destination: destination, cancel: { [weak self] in self?.engineV3.cancelExport() }) { [weak self] report in
            guard let self else { return }
            switch report.state {
            case .succeeded(let bytes, let sha):
                self.captureNote = "Exported PDF (\(bytes) bytes, sha256 \(sha.prefix(12))) to \(destination.url.path)"
            case .cancelled:
                self.captureNote = "Export cancelled; nothing was written to \(destination.url.lastPathComponent)."
            case .failed(let reason):
                self.captureNote = reason
            case .idle, .running:
                self.captureNote = "Export ended in an unexpected state (\(report.state))."
            }
            completion?(report)
        }
        guard started else { return }
        engineV3.export(model: self) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let data): self.exportSession.finishExternal(pdf: data)
            case .failure(.cancelled): self.exportSession.finishExternal(pdf: nil)
            case .failure(.refused(let why)), .failure(.failed(let why)): self.exportSession.finishExternal(pdf: nil, failure: why)
            }
        }
    }

    /// An interactive export that did not write a file says so where the
    /// user is looking: the status line, and an alert (never under XCTest).
    /// The status line alone read as "export fails silently".
    func reportExportFailure(_ why: String) {
        captureNote = why
        guard !Self.runningUnderXCTest else { return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "PDF export failed"
        alert.informativeText = why
        alert.runModal()
    }
}
