import AppKit
import ObjectiveC
import Observation
import SwiftUI
import FlashTeXEditorCore

/// File › Export › Export Accessible PDF… (also in the command palette): the paper
/// as a tagged PDF, which a screen reader can read in order, written by
/// `flashtex accessible` (the command line, Contents/Helpers/flashtex), and
/// what is left for its author to do: descriptions of the pictures, a
/// title, tables' headings. The sheet asks for what the paper may not say
/// and where to save, then lists the rest; a click on one closes the sheet
/// and goes to its line (or its page in the preview). The list is kept, so
/// opening the sheet again goes on with the next, until another export or
/// another document.
///
/// The rules are FlashTeXEditorCore's `AccessiblePDF`; the process is run as
/// Compare With…'s is (`CompareRun`). The paper is read as the editor holds
/// it (`--overlay`), and nothing in the project is written: the PDF is made
/// in the private folder and put where the save panel said once it is there.
///
/// Refused as Compare With… is: an unsaved new document, an untrusted
/// project or a Live Share session.
@Observable
@MainActor
final class AccessiblePDFState {
    enum Phase: Equatable {
        case choosing
        case running(String)
        case done([Proofread.Finding], URL)
        case failed(String)
    }

    var shown = false
    private(set) var phase: Phase = .choosing
    var choices = AccessiblePDF.Choices()
    /// The paper has a `\DocumentMetadata` of its own, which says what
    /// `choices` would.
    private(set) var saysItself = false
    /// The finding last gone to.
    var selected: Proofread.Finding.ID?
    /// Why the paper cannot be exported so at all (nil: it can).
    private(set) var refusal: String?
    private(set) var note: String?

    /// Tests: the command line and the host to run instead of the app's.
    @ObservationIgnored var cliOverride: URL?
    @ObservationIgnored var hostOverride: URL?
    @ObservationIgnored private(set) var run: CompareRun?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private weak var model: ShellModel?
    /// The paper the choices and the findings are of: its main file.
    @ObservationIgnored private var paper: URL?
    @ObservationIgnored private var places = FindingPlaces()

    init(model: ShellModel) {
        self.model = model
    }

    var isRunning: Bool {
        if case .running = phase { return true }
        return false
    }

    var canStart: Bool { saysItself || AccessiblePDF.isLanguage(choices.language) }

    // MARK: opening and closing

    /// The sheet, with the last list of this paper.
    func open() {
        guard let model else { return }
        shown = true
        if isRunning { return }
        refusal = Self.refusalReason(for: model)
        let now = Self.mainURL(model)
        if now != paper { choices = AccessiblePDF.Choices() }
        if refusal == nil, case .done = phase, now == paper { return }
        paper = now
        again()
    }

    /// The sheet closes: a run stops, a list stays.
    func close() {
        cancel()
        shown = false
        note = nil
        if case .failed = phase { phase = .choosing }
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
        saysItself = AccessiblePDF.saysItself(Self.mainText(model))
        phase = .choosing
    }

    static func refusalReason(for model: ShellModel) -> String? {
        guard model.documentURL != nil, model.project.projectRoot != nil else {
            return "Save the document first: a paper is exported from its project folder."
        }
        if model.engineV3.confineRoots(for: model) != nil {
            return "A project you have not trusted, or one in a Live Share session, cannot be exported this way: that typesets it without the limits that keep it to its own folder. Trust the project, or end the session, first."
        }
        return nil
    }

    static func mainURL(_ model: ShellModel) -> URL? {
        model.project.projectRoot?.appendingPathComponent(EngineV3Session.mainFile(model: model))
    }

    /// The main file as the editor holds it, else as saved.
    static func mainText(_ model: ShellModel) -> String {
        let main = EngineV3Session.mainFile(model: model)
        if let open = model.documents.first(where: { $0.path == main }) { return open.text }
        return mainURL(model).flatMap { try? Data(contentsOf: $0) }.map { String(decoding: $0, as: UTF8.self) } ?? ""
    }

    // MARK: running

    /// Asks where to save, then exports.
    func choosePlaceAndStart() {
        guard let model, refusal == nil, !isRunning, canStart else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.pdf]
        panel.nameFieldStringValue = AccessiblePDF.fileName(main: EngineV3Session.mainFile(model: model))
        panel.message = "Export the paper as a PDF for screen readers"
        if let dir = model.exportDirectory { panel.directoryURL = dir }
        Task { if let url = await panel.choose(for: model) { start(to: url) } }
    }

    /// Runs `flashtex accessible`; the PDF goes to `destination` if there is
    /// one.
    func start(to destination: URL) {
        guard let model, !isRunning else { return }
        refusal = Self.refusalReason(for: model)
        guard refusal == nil, let paper = Self.mainURL(model) else { return }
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
            let output = run.directory.appendingPathComponent("accessible.pdf")
            let arguments = AccessiblePDF.arguments(
                main: paper.path, output: output.path, choices: saysItself ? AccessiblePDF.Choices() : choices,
                overlayList: try run.unsavedText(of: model, main: main), mode: mode.rawValue, host: host.path)
            self.paper = paper
            places = FindingPlaces(of: model, main: main)
            selected = nil
            note = nil
            generation += 1
            let generation = self.generation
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
            phase = .failed("The paper could not be exported: \(error.localizedDescription)")
        }
    }

    private func read(_ line: String, generation: Int) {
        guard generation == self.generation, isRunning, let stage = AccessiblePDF.stage(line) else { return }
        phase = .running(stage)
    }

    private func finish(_ result: CompareRun.Result, to destination: URL, generation: Int) {
        guard generation == self.generation else { return }
        run = nil
        if result.signaled {
            phase = .failed("The export stopped unexpectedly (signal \(result.status)). Try again.")
            return
        }
        guard result.status == 0 || result.status == 1, let pdf = result.pdf,
              let found = Proofread.findings(stdout: result.stdout) else {
            phase = .failed(SubmissionPack.message(stderr: result.stderr, status: result.status, command: "accessible"))
            return
        }
        do {
            try pdf.write(to: destination, options: .atomic)
            model?.captureNote = "Exported an accessible PDF to \(destination.path)"
            model?.rememberExportDirectory(of: destination)
            phase = .done(found, destination)
        } catch {
            phase = .failed("The PDF could not be saved: \(error.localizedDescription)")
        }
    }

    // MARK: going to one

    func canGo(to finding: Proofread.Finding) -> Bool {
        model.map { places.canGo(to: finding, in: $0) } ?? false
    }

    /// Closes the sheet and goes to `finding`: its line selected in the
    /// editor (its file opened if it is not), or its page in the preview.
    func go(to finding: Proofread.Finding) {
        guard let model, places.canGo(to: finding, in: model) else { return }
        selected = finding.id
        shown = false
        places.go(to: finding, in: model)
    }
}

// MARK: - model attachment

extension ShellModel {
    private static var accessiblePDFKey = 0
    /// The Export Accessible PDF… sheet's state (see `AccessiblePDFState`).
    var accessiblePDF: AccessiblePDFState {
        if let existing = objc_getAssociatedObject(self, &Self.accessiblePDFKey) as? AccessiblePDFState { return existing }
        let state = AccessiblePDFState(model: self)
        objc_setAssociatedObject(self, &Self.accessiblePDFKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    /// File › Export › Export Accessible PDF…: needs a saved document.
    var accessiblePDFAvailable: Bool { documentURL != nil }

    func exportAccessiblePDF() {
        accessiblePDF.open()
    }
}

// MARK: - the sheet

struct AccessiblePDFSheet: View {
    @Environment(ShellModel.self) var model
    static let identifier = "accessible-pdf"

    var body: some View {
        let state = model.accessiblePDF
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text("Export Accessible PDF").font(.title2.bold())
            if let refusal = state.refusal {
                AccessiblePDFNote(refusal)
                HStack {
                    Spacer()
                    Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
                }
            } else {
                switch state.phase {
                case .choosing: AccessiblePDFChooser(state: state)
                case .running(let stage): running(state, stage)
                case .done(let found, let url): done(state, found, url)
                case .failed(let why): failed(state, why)
                }
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.accessibleSheetWidth, alignment: .leading)
        .onDisappear { model.accessiblePDF.cancel() }
        .accessibilityIdentifier(Self.identifier)
    }

    private func running(_ state: AccessiblePDFState, _ stage: String) -> some View {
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

    private func failed(_ state: AccessiblePDFState, _ why: String) -> some View {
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

    @ViewBuilder
    private func done(_ state: AccessiblePDFState, _ found: [Proofread.Finding], _ url: URL) -> some View {
        Label("Saved \(url.lastPathComponent)", systemImage: "checkmark.circle")
        Text(AccessiblePDF.summary(found))
        if found.isEmpty {
            AccessiblePDFNote("No program can tell whether a description is a good one or the order makes sense. A checker such as PAC or veraPDF says whether the PDF keeps to the standard, PDF/UA.")
        } else {
            FindingList(groups: AccessiblePDF.groups(found), selected: state.selected, height: DS.Layout.accessibleListHeight,
                        canGo: { state.canGo(to: $0) }, go: { state.go(to: $0) })
                .accessibilityIdentifier(Self.identifier + ".findings")
        }
        HStack {
            Button("Export Again…") { state.again() }
                .accessibilityIdentifier(Self.identifier + ".again")
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([url]) }
            Spacer()
            Button("Done") { state.close() }.keyboardShortcut(.cancelAction)
        }
    }
}

/// A small explanation in an export sheet (WebExportSheet.swift too).
struct AccessiblePDFNote: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// What the paper may not say itself.
private struct AccessiblePDFChooser: View {
    @Bindable var state: AccessiblePDFState

    var body: some View {
        AccessiblePDFNote("Writes a tagged PDF (PDF/UA), which a screen reader can read in order and by its headings, then lists what only you can add, such as descriptions of the pictures. Your paper is not changed.")
        if state.saysItself {
            AccessiblePDFNote("The title, the language and the tables' headings are as the paper's own \\DocumentMetadata says.")
        } else {
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: DS.Space.m, verticalSpacing: DS.Space.m) {
                GridRow {
                    Text("Title:").gridColumnAlignment(.trailing)
                    TextField("The paper's own", text: $state.choices.title)
                        .textFieldStyle(.roundedBorder)
                        .accessibilityLabel("Title")
                        .accessibilityIdentifier(AccessiblePDFSheet.identifier + ".title")
                }
                GridRow {
                    Text("Language:")
                    TextField("The paper's own, or English", text: $state.choices.language)
                        .textFieldStyle(.roundedBorder)
                        .accessibilityLabel("Language, as a tag like en-GB")
                        .accessibilityIdentifier(AccessiblePDFSheet.identifier + ".language")
                }
                GridRow {
                    Text("Table headings:")
                    Picker("Table headings", selection: $state.choices.headerRows) {
                        Text("Not marked").tag(0)
                        Text("The first row of every table").tag(1)
                        Text("The first two rows of every table").tag(2)
                    }
                    .labelsHidden()
                    .fixedSize()
                    .accessibilityIdentifier(AccessiblePDFSheet.identifier + ".header-rows")
                }
            }
            if !state.canStart {
                AccessiblePDFNote("The language is a tag, like en-GB, de or pt-BR.")
            }
        }
        if let note = state.note { AccessiblePDFNote(note) }
        HStack {
            Spacer()
            Button("Cancel") { state.close() }.keyboardShortcut(.cancelAction)
            Button("Export…") { state.choosePlaceAndStart() }.keyboardShortcut(.defaultAction)
                .disabled(!state.canStart)
                .accessibilityIdentifier(AccessiblePDFSheet.identifier + ".start")
        }
    }
}
