import AppKit
import ObjectiveC
import Observation
import SwiftUI
import UniformTypeIdentifiers
import FlashTeXEditorCore

/// File › Export › Package for Submission… (also in the command palette): the paper's
/// source as a .zip or .tar.gz for arXiv or a journal, made and checked by
/// `flashtex pack` (the command line, Contents/Helpers/flashtex): the files
/// the paper reads, the .bbl bibtex made and styles from the user's own TeX
/// tree, nothing else, typeset again by themselves before anything is
/// written. The sheet asks whether to take the comments out and where to
/// save, then lists what went in, what was left out and the warnings.
///
/// The rules are FlashTeXEditorCore's `SubmissionPack`; the process is run
/// as Compare With…'s is (`CompareRun`: its private folder, cancelling,
/// quitting). The paper is packed as the editor holds it (`--overlay`), and
/// nothing in the project is written: the archive is made in the private
/// folder and put where the save panel said once the run has succeeded.
///
/// Refused as Compare With… is: an unsaved new document, an untrusted
/// project or a Live Share session.
@Observable
@MainActor
final class PackageState {
    enum Phase: Equatable {
        case choosing
        case running(String)
        case done(SubmissionPack.Answer, URL)
        case failed(String)
    }

    var shown = false
    var phase: Phase = .choosing
    var format: SubmissionPack.Format = .zip
    var stripComments = true
    /// Why the paper cannot be packed at all (nil: it can).
    var refusal: String?
    var note: String?

    /// Tests: the command line and the host to run instead of the app's.
    @ObservationIgnored var cliOverride: URL?
    @ObservationIgnored var hostOverride: URL?
    @ObservationIgnored private(set) var run: CompareRun?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private weak var model: ShellModel?

    init(model: ShellModel) {
        self.model = model
    }

    var isRunning: Bool {
        if case .running = phase { return true }
        return false
    }

    // MARK: opening and closing

    func open() {
        guard let model else { return }
        if isRunning { shown = true; return }
        phase = .choosing
        note = nil
        refusal = Self.refusalReason(for: model)
        shown = true
    }

    /// The sheet closes (Done, Escape, the window): any run stops.
    func close() {
        cancel()
        shown = false
        phase = .choosing
    }

    /// Stops the run (if any); the sheet goes back to the choices.
    func cancel() {
        generation += 1
        if let run {
            run.cancel()
            self.run = nil
        }
        if isRunning {
            phase = .choosing
            note = "Cancelled. Nothing was written."
        }
    }

    func again() {
        note = nil
        phase = .choosing
    }

    static func refusalReason(for model: ShellModel) -> String? {
        guard model.documentURL != nil, model.project.projectRoot != nil else {
            return "Save the document first: a paper is packed from its project folder."
        }
        if model.engineV3.confineRoots(for: model) != nil {
            return "A project you have not trusted, or one in a Live Share session, cannot be packed: that typesets it without the limits that keep it to its own folder. Trust the project, or end the session, first."
        }
        return nil
    }

    // MARK: running

    /// Asks where to save, then packs.
    func choosePlaceAndStart() {
        guard let model, refusal == nil, !isRunning else { return }
        let panel = NSSavePanel()
        // (`.tar.gz` has no type of its own: the panel is given `.gz`)
        panel.allowedContentTypes = [format == .zip ? .zip : .gzip]
        panel.nameFieldStringValue = SubmissionPack.fileName(main: EngineV3Session.mainFile(model: model), format: format)
        panel.message = "Save the paper's source for submission"
        if let dir = model.exportDirectory { panel.directoryURL = dir }
        Task { if let url = await panel.choose(for: model) { start(to: url) } }
    }

    /// Runs `flashtex pack`; the archive goes to `destination` if it succeeds.
    func start(to destination: URL) {
        guard let model, !isRunning else { return }
        if let why = Self.refusalReason(for: model) { refusal = why; return }
        guard let root = model.project.projectRoot else { return }
        let main = EngineV3Session.mainFile(model: model)
        let mode = EngineV3Session.mode(model, main: main).mode
        guard let cli = cliOverride ?? EngineV3.locateCLI() else {
            phase = .failed("Part of this copy of FlashTeX is missing. Reinstalling FlashTeX brings it back.")
            return
        }
        guard let host = hostOverride ?? EngineV3.locateHost(mode: mode) else {
            phase = .failed("Part of this copy of FlashTeX is missing. Reinstalling FlashTeX brings it back.")
            return
        }
        var made: CompareRun?
        do {
            let run = try CompareRun()
            made = run
            let list = try run.unsavedText(of: model, main: main)
            let output = run.directory.appendingPathComponent("source.\(format.rawValue)")
            let arguments = SubmissionPack.arguments(
                main: root.appendingPathComponent(main).path, output: output.path, stripComments: stripComments,
                overlayList: list, mode: mode.rawValue, host: host.path)
            generation += 1
            let generation = self.generation
            note = nil
            phase = .running("Starting…")
            self.run = run
            try run.start(executable: cli, arguments: arguments, environment: EngineV3HostProcess.environment(host: host),
                          output: output,
                          onLine: { line in
                              Task { @MainActor [weak self] in self?.read(line, generation: generation) }
                          },
                          onExit: { result in
                              Task { @MainActor [weak self] in self?.finish(result, to: destination, generation: generation) }
                          })
        } catch {
            made?.discard()
            run = nil
            phase = .failed("The paper could not be packed: \(error.localizedDescription)")
        }
    }

    private func read(_ line: String, generation: Int) {
        guard generation == self.generation, isRunning, let stage = SubmissionPack.stage(line) else { return }
        phase = .running(stage)
    }

    private func finish(_ result: CompareRun.Result, to destination: URL, generation: Int) {
        guard generation == self.generation else { return }
        run = nil
        if result.signaled {
            phase = .failed("Packing stopped unexpectedly (signal \(result.status)). Try again.")
            return
        }
        guard result.status == 0, let archive = result.pdf, let answer = SubmissionPack.answer(stdout: result.stdout) else {
            phase = .failed(SubmissionPack.message(stderr: result.stderr, status: result.status))
            return
        }
        do {
            try archive.write(to: destination, options: .atomic)
            model?.captureNote = "Packed the paper's source to \(destination.path)"
            model?.rememberExportDirectory(of: destination)
            phase = .done(answer, destination)
        } catch {
            phase = .failed("The archive could not be saved: \(error.localizedDescription)")
        }
    }
}

extension CompareRun {
    /// `--overlay`'s list: the editor's text of the open documents under the
    /// main file's folder (the command line's project), where it is not what
    /// is on disk; nil when all is saved.
    @MainActor
    func unsavedText(of model: ShellModel, main: String) throws -> String? {
        let mainDirectory = (main as NSString).deletingLastPathComponent
        var entries: [VersionCompare.OverlayEntry] = []
        for (i, doc) in model.documents.enumerated() where model.project.isDirty(doc.path) {
            guard let rel = VersionCompare.path(doc.path, under: mainDirectory) else { continue }
            let file = directory.appendingPathComponent("buffer-\(i)")
            try Data(doc.text.utf8).write(to: file)
            entries.append(.init(path: rel, file: file.path))
        }
        guard !entries.isEmpty else { return nil }
        let list = directory.appendingPathComponent("overlay")
        try VersionCompare.overlayList(entries).write(to: list)
        return list.path
    }
}

// MARK: - model attachment

extension ShellModel {
    private static var packageKey = 0
    /// The Package for Submission… sheet's state (see `PackageState`).
    var submissionPackage: PackageState {
        if let existing = objc_getAssociatedObject(self, &Self.packageKey) as? PackageState { return existing }
        let state = PackageState(model: self)
        objc_setAssociatedObject(self, &Self.packageKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    /// File › Export › Package for Submission…: needs a saved document.
    var packageAvailable: Bool { documentURL != nil }

    func packageForSubmission() {
        submissionPackage.open()
    }
}

// MARK: - the sheet

struct PackageSheet: View {
    @Environment(ShellModel.self) var model
    static let identifier = "package"

    var body: some View {
        let state = model.submissionPackage
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text("Package for Submission").font(.title2.bold())
            switch state.phase {
            case .choosing: PackageChooser(state: state)
            case .running(let stage): running(state, stage)
            case .done(let answer, let url): PackageDone(state: state, answer: answer, url: url)
            case .failed(let why): failed(state, why)
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.packageSheetWidth, alignment: .leading)
        .onDisappear { model.submissionPackage.cancel() }
        .accessibilityIdentifier(Self.identifier)
    }

    private func running(_ state: PackageState, _ stage: String) -> some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            ProgressView().progressViewStyle(.linear)
                .accessibilityLabel("Packing progress")
                .accessibilityValue(stage)
            Text(stage).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            HStack {
                Spacer()
                Button("Cancel") { state.cancel() }.keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier(Self.identifier + ".cancel")
            }
        }
    }

    private func failed(_ state: PackageState, _ why: String) -> some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Label("Nothing was written", systemImage: "exclamationmark.triangle")
            ScrollView {
                Text(why).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: DS.Layout.sheetListMaxHeight)
            .accessibilityIdentifier(Self.identifier + ".message")
            HStack {
                Button("Back") { state.again() }
                Spacer()
                Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
            }
        }
    }
}

private struct PackageChooser: View {
    @Bindable var state: PackageState

    var body: some View {
        if let refusal = state.refusal {
            Text(refusal).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
            }
        } else {
            Text("Makes an archive of the files this paper reads, for arXiv or a journal, with its bibliography already made. The archive is typeset by itself first, to check that nothing is missing.")
                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            Toggle("Remove comments from the source", isOn: $state.stripComments)
                .help("Anyone who downloads the source can read its comments. Your own files keep them.")
                .accessibilityIdentifier(PackageSheet.identifier + ".comments")
            Picker("Format:", selection: $state.format) {
                ForEach(SubmissionPack.Format.allCases) { Text($0.title).tag($0) }
            }
            .fixedSize()
            .accessibilityIdentifier(PackageSheet.identifier + ".format")
            if let note = state.note {
                Text(note).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            }
            HStack {
                Spacer()
                Button("Cancel") { state.close() }.keyboardShortcut(.cancelAction)
                Button("Package…") { state.choosePlaceAndStart() }.keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier(PackageSheet.identifier + ".start")
            }
        }
    }
}

/// What went in, what did not, and what to know before submitting.
private struct PackageDone: View {
    let state: PackageState
    let answer: SubmissionPack.Answer
    let url: URL

    var body: some View {
        Label("Saved \(url.lastPathComponent)", systemImage: "checkmark.circle")
        Text(answer.summary).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
        ForEach(Array(answer.warnings.enumerated()), id: \.offset) { _, w in
            Label(w.prefix(1).uppercased() + w.dropFirst(), systemImage: "exclamationmark.triangle")
                .font(DS.Fonts.secondary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        List {
            Section("In the archive") {
                ForEach(answer.files) { f in
                    HStack {
                        Text(f.path).lineLimit(1).truncationMode(.middle)
                        if let note = f.origin.note { Text(note).foregroundStyle(DS.Colors.textSecondary) }
                        Spacer()
                        Text(ByteCountFormatter.string(fromByteCount: Int64(f.bytes), countStyle: .file))
                            .foregroundStyle(DS.Colors.textSecondary)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            if !answer.leftOut.isEmpty {
                Section("Left out: the paper does not use them") {
                    ForEach(Array(answer.leftOut.enumerated()), id: \.offset) { _, path in
                        Text(path).lineLimit(1).truncationMode(.middle).foregroundStyle(DS.Colors.textSecondary)
                    }
                }
            }
        }
        .font(DS.Fonts.secondary)
        .frame(height: DS.Layout.packageListHeight)
        .accessibilityIdentifier(PackageSheet.identifier + ".files")
        HStack {
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([url]) }
            Spacer()
            Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
        }
    }
}
