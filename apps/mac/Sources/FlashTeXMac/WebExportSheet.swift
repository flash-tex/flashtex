import AppKit
import ObjectiveC
import Observation
import SwiftUI
import UniformTypeIdentifiers
import FlashTeXEditorCore

/// File › Export › Export as Web Page or E-Book… (also in the command palette): the
/// paper as a file to read on a screen, written by `flashtex web` (the
/// command line, Contents/Helpers/flashtex): text that fits the screen, an
/// e-book, or the PDF's pages as they are. The sheet asks which, and for
/// what the paper may not say; then it opens the file, and lists what
/// LaTeX could not put in it.
///
/// The rules are FlashTeXEditorCore's `WebExport`; the process is run as
/// Compare With…'s is (`CompareRun`). The paper is read as the editor holds
/// it (`--overlay`), and nothing in the project is written: the file is made
/// in the private folder and put where the save panel said once it is there.
///
/// Refused as Export Accessible PDF… is: an unsaved new document, an
/// untrusted project or a Live Share session.
@Observable
@MainActor
final class WebExportState {
    enum Phase: Equatable {
        case choosing
        case running(String)
        /// What the command line says of the file, and where it is.
        case done([String], URL)
        case failed(String)
    }

    var shown = false
    private(set) var phase: Phase = .choosing
    var choices = WebExport.Choices()
    /// The paper has a `\DocumentMetadata` of its own, which says its
    /// language.
    private(set) var saysItself = false
    /// The paper is Beamer slides, which can only be exported as pages.
    private(set) var isBeamer = false
    /// Why the paper cannot be exported so at all (nil: it can).
    private(set) var refusal: String?
    private(set) var note: String?

    /// Tests: the command line and the host to run instead of the app's.
    @ObservationIgnored var cliOverride: URL?
    @ObservationIgnored var hostOverride: URL?
    @ObservationIgnored private(set) var run: CompareRun?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private weak var model: ShellModel?
    /// The paper the choices are of: its main file.
    @ObservationIgnored private var paper: URL?

    init(model: ShellModel) {
        self.model = model
    }

    var isRunning: Bool {
        if case .running = phase { return true }
        return false
    }

    var formats: [WebExport.Format] { isBeamer ? [.pages] : WebExport.Format.allCases }

    /// The language is asked for only where it is used.
    var asksLanguage: Bool { choices.format.usesTags && !saysItself }

    var canStart: Bool { !asksLanguage || AccessiblePDF.isLanguage(choices.language) }

    // MARK: opening and closing

    func open() {
        guard let model else { return }
        shown = true
        if isRunning { return }
        refusal = AccessiblePDFState.refusalReason(for: model)
        let now = AccessiblePDFState.mainURL(model)
        if now != paper {
            // (the kind of file is the user's; the rest is the paper's)
            choices = WebExport.Choices(format: choices.format)
            paper = now
        }
        again()
    }

    /// The sheet closes: a run stops.
    func close() {
        cancel()
        shown = false
        note = nil
        phase = .choosing
    }

    /// Stops the run (if any); the sheet goes back to the choices.
    func cancel() {
        generation += 1
        run?.cancel()
        run = nil
        if isRunning {
            phase = .choosing
            note = "Cancelled. Nothing was written."
        }
    }

    /// Back to the choices.
    func again() {
        guard let model, !isRunning else { return }
        note = nil
        let text = AccessiblePDFState.mainText(model)
        saysItself = AccessiblePDF.saysItself(text)
        isBeamer = WebExport.isBeamer(text)
        if isBeamer { choices.format = .pages }
        phase = .choosing
    }

    // MARK: running

    static func type(of format: WebExport.Format) -> UTType { format == .ebook ? .epub : .html }

    /// Asks where to save, then exports.
    func choosePlaceAndStart() {
        guard let model, refusal == nil, !isRunning, canStart else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [Self.type(of: choices.format)]
        panel.nameFieldStringValue = WebExport.fileName(main: EngineV3Session.mainFile(model: model), format: choices.format)
        panel.message = choices.format == .ebook ? "Export the paper as an e-book" : "Export the paper as a web page"
        if let dir = model.exportDirectory { panel.directoryURL = dir }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        start(to: url)
    }

    /// Runs `flashtex web`; the file goes to `destination` if there is one.
    func start(to destination: URL) {
        guard let model, !isRunning else { return }
        refusal = AccessiblePDFState.refusalReason(for: model)
        guard refusal == nil, let paper = AccessiblePDFState.mainURL(model) else { return }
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
            let format = choices.format
            let output = run.directory.appendingPathComponent("paper.\(format.fileExtension)")
            let arguments = WebExport.arguments(
                main: paper.path, output: output.path, choices: choices, saysItself: saysItself,
                overlayList: try run.unsavedText(of: model, main: main), mode: mode.rawValue, host: host.path)
            self.paper = paper
            note = nil
            generation += 1
            let generation = self.generation
            phase = .running("Starting…")
            self.run = run
            try run.start(executable: cli, arguments: arguments, environment: EngineV3HostProcess.environment(host: host),
                          output: output,
                          onLine: { line in
                              Task { @MainActor [weak self] in self?.read(line, format: format, generation: generation) }
                          },
                          onExit: { result in
                              Task { @MainActor [weak self] in self?.finish(result, to: destination, generation: generation) }
                          })
        } catch {
            made?.discard()
            run = nil
            phase = .failed("The paper could not be exported: \(error.localizedDescription)")
        }
    }

    private func read(_ line: String, format: WebExport.Format, generation: Int) {
        guard generation == self.generation, isRunning, let stage = WebExport.stage(line, format: format) else { return }
        phase = .running(stage)
    }

    private func finish(_ result: CompareRun.Result, to destination: URL, generation: Int) {
        guard generation == self.generation else { return }
        run = nil
        if result.signaled {
            phase = .failed("The export stopped unexpectedly (signal \(result.status)). Try again.")
            return
        }
        // (1 with a file: LaTeX reported errors, and they are in the remarks)
        guard result.status == 0 || result.status == 1, let file = result.pdf else {
            phase = .failed(WebExport.failure(stderr: result.stderr, status: result.status))
            return
        }
        do {
            try file.write(to: destination, options: .atomic)
            model?.captureNote = "Exported to \(destination.path)"
            model?.rememberExportDirectory(of: destination)
            phase = .done(WebExport.remarks(stderr: result.stderr), destination)
        } catch {
            phase = .failed("The file could not be saved: \(error.localizedDescription)")
        }
    }
}

// MARK: - model attachment

extension ShellModel {
    private static var webExportKey = 0
    /// The Export as Web Page or E-Book… sheet's state (see `WebExportState`).
    var webExport: WebExportState {
        if let existing = objc_getAssociatedObject(self, &Self.webExportKey) as? WebExportState { return existing }
        let state = WebExportState(model: self)
        objc_setAssociatedObject(self, &Self.webExportKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    /// File › Export › Export as Web Page or E-Book…: needs a saved document.
    var webExportAvailable: Bool { documentURL != nil }

    func exportWebPage() {
        webExport.open()
    }
}

// MARK: - the sheet

struct WebExportSheet: View {
    @Environment(ShellModel.self) var model
    static let identifier = "web-export"

    var body: some View {
        let state = model.webExport
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text("Export as Web Page or E-Book").font(.title2.bold())
            if let refusal = state.refusal {
                AccessiblePDFNote(refusal)
                HStack {
                    Spacer()
                    Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
                }
            } else {
                switch state.phase {
                case .choosing: WebExportChooser(state: state)
                case .running(let stage): running(state, stage)
                case .done(let remarks, let url): done(state, remarks, url)
                case .failed(let why): failed(state, why)
                }
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.webExportSheetWidth, alignment: .leading)
        .onDisappear { model.webExport.cancel() }
        .accessibilityIdentifier(Self.identifier)
    }

    private func running(_ state: WebExportState, _ stage: String) -> some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            ProgressView().progressViewStyle(.linear)
                .accessibilityLabel("Export progress")
                .accessibilityValue(stage)
            AccessiblePDFNote(stage)
            HStack {
                Spacer()
                Button("Cancel") { state.cancel() }.keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier(Self.identifier + ".cancel")
            }
        }
    }

    private func failed(_ state: WebExportState, _ why: String) -> some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Label("Nothing was written", systemImage: "exclamationmark.triangle")
            lines([why]).accessibilityIdentifier(Self.identifier + ".message")
            HStack {
                Button("Back") { state.again() }
                Spacer()
                Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
            }
        }
    }

    @ViewBuilder
    private func done(_ state: WebExportState, _ remarks: [String], _ url: URL) -> some View {
        Label("Saved \(url.lastPathComponent)", systemImage: "checkmark.circle")
        if !remarks.isEmpty {
            lines(remarks).accessibilityIdentifier(Self.identifier + ".remarks")
        }
        HStack {
            Button("Export Again…") { state.again() }
                .accessibilityIdentifier(Self.identifier + ".again")
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([url]) }
            Spacer()
            Button("Open") {
                NSWorkspace.shared.open(url)
                state.close()
            }
            Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
        }
    }

    private func lines(_ all: [String]) -> some View {
        ScrollView {
            Text(all.joined(separator: "\n")).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxHeight: DS.Layout.webExportListHeight)
    }
}

private struct WebExportChooser: View {
    @Bindable var state: WebExportState

    var body: some View {
        Picker("Format", selection: $state.choices.format) {
            ForEach(state.formats, id: \.self) { Text($0.title).tag($0) }
        }
        .pickerStyle(.radioGroup)
        .labelsHidden()
        .accessibilityLabel("Format")
        .accessibilityIdentifier(WebExportSheet.identifier + ".format")
        AccessiblePDFNote(state.choices.format.explanation)
        if state.isBeamer {
            AccessiblePDFNote("Beamer's slides can only be exported as pages.")
        }
        Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: DS.Space.m, verticalSpacing: DS.Space.m) {
            GridRow {
                Text("Title:").gridColumnAlignment(.trailing)
                TextField("The paper's own", text: $state.choices.title)
                    .textFieldStyle(.roundedBorder)
                    .accessibilityLabel("Title")
                    .accessibilityIdentifier(WebExportSheet.identifier + ".title")
            }
            if state.asksLanguage {
                GridRow {
                    Text("Language:")
                    TextField("The paper's own, or English", text: $state.choices.language)
                        .textFieldStyle(.roundedBorder)
                        .accessibilityLabel("Language, as a tag like en-GB")
                        .accessibilityIdentifier(WebExportSheet.identifier + ".language")
                }
            }
        }
        if state.choices.format == .pages {
            Toggle("Include the speaker's notes", isOn: $state.choices.speakerNotes)
                .help("The \\note text of slides, for a page you speak from: whoever has the file can read them")
                .accessibilityIdentifier(WebExportSheet.identifier + ".notes")
        }
        if !state.canStart {
            AccessiblePDFNote("The language is a tag, like en-GB, de or pt-BR.")
        }
        if let note = state.note { AccessiblePDFNote(note) }
        HStack {
            Spacer()
            Button("Cancel") { state.close() }.keyboardShortcut(.cancelAction)
            Button("Export…") { state.choosePlaceAndStart() }.keyboardShortcut(.defaultAction)
                .disabled(!state.canStart)
                .accessibilityIdentifier(WebExportSheet.identifier + ".start")
        }
    }
}
