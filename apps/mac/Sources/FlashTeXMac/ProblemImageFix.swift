import AppKit
import FlashTeXProtocol
import UniformTypeIdentifiers

/// "Choose Image…" on the Problems row of an image that was not found: the
/// picked file takes the missing one's place in `\\includegraphics{…}`, as
/// one undoable edit. A file outside the project is copied into it first, to
/// where a pasted image goes (`PasteImage.save`).
extension ShellModel {
    func chooseImage(_ k: Int, of listed: EditorDiagnostics.Group, panel: DiagnosticsPanelState, in shown: ProblemsModel) {
        guard let root = project.projectRoot else {
            navigationNote = "Save the document first: images are found from its folder."
            return
        }
        guard let (group, k) = latest(k, of: listed, in: shown) else { return }
        let result = engineV3Problems
        goToOccurrence(k, of: group, panel: panel, in: result)
        let open = NSOpenPanel()
        open.allowedContentTypes = [.pdf, .image]
        open.directoryURL = root
        open.prompt = "Use Image"
        open.message = "Choose the image to use here. One outside the project is copied into it."
        open.begin { [weak self] response in
            guard response == .OK, let url = open.url else { return }
            self?.useImage(url, at: k, of: group, panel: panel, in: result)
        }
    }

    /// Puts the image at `url` where the row's missing one is named.
    /// `completion` (tests): whether the edit was made.
    func useImage(_ url: URL, at k: Int, of group: EditorDiagnostics.Group, panel: DiagnosticsPanelState, in result: ProblemsModel,
                  completion: @escaping @MainActor (Bool) -> Void = { _ in }) {
        guard let root = project.projectRoot else { completion(false); return }
        if let why = PasteImage.refusal(for: .file(url)) { navigationNote = why; completion(false); return }
        let entry = project.entryPath
        let job = PasteImage.Job(sources: [.file(url)], projectRoot: root, configuredFolder: PasteImagePreferences.shared.options(indentUnit: "").folder,
                                 rootText: documents.first { $0.path == entry }?.text, rootURL: root.appendingPathComponent(entry), date: Date())
        PasteImage.saveQueue.async {
            let saved = PasteImage.perform(job).saved.first
            DispatchQueue.main.async { MainActor.assumeIsolated { [weak self] in
                guard let self else { return }
                switch saved {
                case .success(let path)?: completion(self.replaceImageName(with: path, at: k, of: group, panel: panel, in: result))
                case .failure(let why)?: self.navigationNote = "\(url.lastPathComponent) was not used: \(why.localizedDescription)."; completion(false)
                case nil: completion(false)
                }
            } }
        }
    }

    private func replaceImageName(with path: String, at k: Int, of group: EditorDiagnostics.Group, panel: DiagnosticsPanelState,
                                  in result: ProblemsModel) -> Bool {
        imagePasteHost().filesChanged([path])
        // The name's place now: the text may have changed while the open panel was up.
        let source = result.diagnostics[group.occurrences[k]].source
        guard let source, source.path == activePath, let compiled = result.text(of: source.path) ?? compiledDocuments[source.path],
              case .mapped(let start, let end, _) = Navigation.rebaseExactly(start: source.startByte, end: source.endByte, from: compiled, to: activeText, path: source.path),
              let range = activeText.rangeOfUTF8(start: start, end: end), group.message.hasPrefix("Image \(activeText[range]) not found") else {
            navigationNote = "The \\includegraphics changed while you chose \(path). Nothing was replaced."
            return false
        }
        pendingEdit = .init(path: source.path, nsRange: NSRange(range, in: activeText), text: path, token: nextEditToken(), revision: editorRevision)
        navigationNote = "Now uses \(path). Undo with ⌘Z."
        return true
    }
}
