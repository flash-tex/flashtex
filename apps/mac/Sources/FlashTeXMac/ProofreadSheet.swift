import AppKit
import ObjectiveC
import Observation
import SwiftUI
import FlashTeXEditorCore

/// File › Check Before Submitting… (also in the command palette): what to
/// look at before a paper goes out that TeX does not say, found by
/// `flashtex proofread` (the command line, Contents/Helpers/flashtex): words
/// written twice, notes left in, figures the text never mentions, fonts not
/// embedded and pictures too coarse, with TeX's undefined references. A
/// click on one closes the sheet and goes to its line (or its page in the
/// preview); the list is kept, so opening the sheet again goes on with the
/// next, until Check Again or another document.
///
/// The rules are FlashTeXEditorCore's `Proofread`; the process is run as
/// Compare With…'s is (`CompareRun`). The paper is read as the editor holds
/// it (`--overlay`), and nothing is written.
///
/// Refused as Compare With… is: an unsaved new document, an untrusted
/// project or a Live Share session.
@Observable
@MainActor
final class ProofreadState {
    enum Phase: Equatable {
        /// Nothing checked yet (or cancelled).
        case idle
        case running(String)
        case done([Proofread.Finding])
        case failed(String)
    }

    var shown = false
    private(set) var phase: Phase = .idle
    /// The finding last gone to.
    var selected: Proofread.Finding.ID?
    /// Why the paper cannot be checked at all (nil: it can).
    private(set) var refusal: String?

    /// Tests: the command line and the host to run instead of the app's.
    @ObservationIgnored var cliOverride: URL?
    @ObservationIgnored var hostOverride: URL?
    @ObservationIgnored private(set) var run: CompareRun?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private weak var model: ShellModel?
    /// The paper the findings are of: its main file.
    @ObservationIgnored private var checked: URL?
    @ObservationIgnored private var places = FindingPlaces()

    init(model: ShellModel) {
        self.model = model
    }

    var isRunning: Bool {
        if case .running = phase { return true }
        return false
    }

    // MARK: opening and closing

    /// The sheet, with the last list of this paper; the first time it is
    /// checked at once.
    func open() {
        guard let model else { return }
        shown = true
        if isRunning { return }
        refusal = Self.refusalReason(for: model)
        if refusal != nil { phase = .idle; return }
        if case .done = phase, checked == mainURL(model) { return }
        start()
    }

    /// The sheet closes: a run stops, a list stays.
    func close() {
        cancel()
        shown = false
    }

    func cancel() {
        generation += 1
        run?.cancel()
        run = nil
        if isRunning { phase = .idle }
    }

    static func refusalReason(for model: ShellModel) -> String? {
        guard model.documentURL != nil, model.project.projectRoot != nil else {
            return "Save the document first: a paper is checked from its project folder."
        }
        if model.engineV3.confineRoots(for: model) != nil {
            return "A project you have not trusted, or one in a Live Share session, cannot be checked: that typesets it without the limits that keep it to its own folder. Trust the project, or end the session, first."
        }
        return nil
    }

    private func mainURL(_ model: ShellModel) -> URL? {
        model.project.projectRoot?.appendingPathComponent(EngineV3Session.mainFile(model: model))
    }

    // MARK: running

    func start() {
        guard let model, !isRunning else { return }
        refusal = Self.refusalReason(for: model)
        guard refusal == nil, let paper = mainURL(model) else { return }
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
            let arguments = Proofread.arguments(main: paper.path, overlayList: try run.unsavedText(of: model, main: main),
                                                mode: mode.rawValue, host: host.path)
            checked = paper
            places = FindingPlaces(of: model, main: main)
            selected = nil
            generation += 1
            let generation = self.generation
            phase = .running("Starting…")
            self.run = run
            try run.start(executable: cli, arguments: arguments, environment: EngineV3HostProcess.environment(host: host),
                          output: run.directory.appendingPathComponent("none"), // (it writes no file)
                          onLine: { line in
                              Task { @MainActor [weak self] in self?.read(line, generation: generation) }
                          },
                          onExit: { result in
                              Task { @MainActor [weak self] in self?.finish(result, generation: generation) }
                          })
        } catch {
            made?.discard()
            run = nil
            phase = .failed("The paper could not be checked: \(error.localizedDescription)")
        }
    }

    private func read(_ line: String, generation: Int) {
        guard generation == self.generation, isRunning, let stage = Proofread.stage(line) else { return }
        phase = .running(stage)
    }

    private func finish(_ result: CompareRun.Result, generation: Int) {
        guard generation == self.generation else { return }
        run = nil
        if result.signaled {
            phase = .failed("The check stopped unexpectedly (signal \(result.status)). Try again.")
        } else if result.status == 0 || result.status == 1, let found = Proofread.findings(stdout: result.stdout) {
            phase = .done(found)
        } else {
            phase = .failed(SubmissionPack.message(stderr: result.stderr, status: result.status, command: "proofread"))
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

/// Where the findings of a run are now, for this sheet's list and Export
/// Accessible PDF…'s.
@MainActor
struct FindingPlaces {
    /// The main file's folder, which the findings' files are named from.
    private var mainDirectory = ""
    /// The open documents as they were read: a finding's line is found
    /// again after edits.
    private var texts: [String: String] = [:]

    init() {}

    init(of model: ShellModel, main: String) {
        mainDirectory = (main as NSString).deletingLastPathComponent
        texts = Dictionary(model.documents.map { ($0.path, $0.text) }, uniquingKeysWith: { a, _ in a })
    }

    /// The project's file `finding` is in and its line there now; nil for
    /// one with no line of the project.
    func place(of finding: Proofread.Finding, in model: ShellModel) -> (path: String, line: Int)? {
        guard let file = finding.file, let line = finding.line,
              let path = Proofread.projectPath(file, mainDirectory: mainDirectory) else { return nil }
        guard let was = texts[path], let now = model.documents.first(where: { $0.path == path })?.text else { return (path, line) }
        return (path, Proofread.line(line, of: was, in: now))
    }

    func canGo(to finding: Proofread.Finding, in model: ShellModel) -> Bool {
        finding.page != nil || place(of: finding, in: model) != nil
    }

    func go(to finding: Proofread.Finding, in model: ShellModel) {
        if let (path, line) = place(of: finding, in: model) {
            if model.documents.contains(where: { $0.path == path }) {
                model.revealLine(line, in: path, note: finding.message)
                return
            }
            Task { @MainActor in
                let opened = await model.openAndSwitch(path, role: .included(from: model.project.entryPath)) { model.navigationNote = $0 }
                guard opened, model.activePath == path else { return }
                model.revealLine(line, in: path, note: finding.message)
            }
        } else if let page = finding.page {
            model.showPreview()
            model.caretFollow.show(CaretFollow.Target(page: page - 1, rect: CGRect(x: 0, y: 0, width: 1, height: 12)))
            model.navigationNote = "Page \(page): \(finding.message)"
        }
    }
}

// MARK: - model attachment

extension ShellModel {
    private static var proofreadKey = 0
    /// The Check Before Submitting… sheet's state (see `ProofreadState`).
    var proofread: ProofreadState {
        if let existing = objc_getAssociatedObject(self, &Self.proofreadKey) as? ProofreadState { return existing }
        let state = ProofreadState(model: self)
        objc_setAssociatedObject(self, &Self.proofreadKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    /// File › Check Before Submitting…: needs a saved document.
    var proofreadAvailable: Bool { documentURL != nil }

    func checkBeforeSubmitting() {
        proofread.open()
    }

    /// Goes to line `line` of the open document `path`.
    fileprivate func revealLine(_ line: Int, in path: String, note: String) {
        guard let text = documents.first(where: { $0.path == path })?.text else { return }
        selectInEditor(Proofread.range(ofLine: line, in: text), path: path)
        if activePath == path { navigationNote = "\(path):\(line): \(note)" }
    }
}

// MARK: - the sheet

struct ProofreadSheet: View {
    @Environment(ShellModel.self) var model
    static let identifier = "proofread"

    var body: some View {
        let state = model.proofread
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text("Check Before Submitting").font(.title2.bold())
            if let refusal = state.refusal {
                secondary(refusal)
                buttons(state)
            } else {
                switch state.phase {
                case .idle:
                    secondary("Typesets the paper and lists what a reader or a publisher would trip over: words written twice, notes left in, figures the text never mentions, fonts that are not embedded.")
                    HStack {
                        Spacer()
                        Button("Cancel") { state.close() }.keyboardShortcut(.cancelAction)
                        Button("Check") { state.start() }.keyboardShortcut(.defaultAction)
                            .accessibilityIdentifier(Self.identifier + ".check")
                    }
                case .running(let stage): running(state, stage)
                case .done(let found): done(state, found)
                case .failed(let why): failed(state, why)
                }
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.proofreadSheetWidth, alignment: .leading)
        .onDisappear { model.proofread.cancel() }
        .accessibilityIdentifier(Self.identifier)
    }

    private func secondary(_ text: String) -> some View {
        Text(text).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
    }

    /// The buttons once there is an answer: another run at the left, Done at
    /// the right, as in the other File sheets.
    private func buttons(_ state: ProofreadState, again: Bool = false) -> some View {
        HStack {
            if again {
                Button("Check Again") { state.start() }
                    .accessibilityIdentifier(Self.identifier + ".check")
            }
            Spacer()
            Button("Done") { state.close() }.keyboardShortcut(.cancelAction)
        }
    }

    private func running(_ state: ProofreadState, _ stage: String) -> some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            ProgressView().progressViewStyle(.linear)
                .accessibilityLabel("Checking")
                .accessibilityValue(stage)
            secondary(stage)
            HStack {
                Spacer()
                Button("Cancel") { state.close() }.keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier(Self.identifier + ".cancel")
            }
        }
    }

    private func failed(_ state: ProofreadState, _ why: String) -> some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Label("The paper could not be checked", systemImage: "exclamationmark.triangle")
            ScrollView {
                Text(why).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: DS.Layout.sheetListMaxHeight)
            .accessibilityIdentifier(Self.identifier + ".message")
            buttons(state, again: true)
        }
    }

    @ViewBuilder
    private func done(_ state: ProofreadState, _ found: [Proofread.Finding]) -> some View {
        Label(Proofread.summary(found), systemImage: found.isEmpty ? "checkmark.circle" : "text.magnifyingglass")
        if found.isEmpty {
            secondary("The checks stay silent where they cannot be sure, and do not look at spelling or grammar.")
        } else {
            FindingList(groups: Proofread.groups(found), selected: state.selected, height: DS.Layout.proofreadListHeight,
                        canGo: { state.canGo(to: $0) }, go: { state.go(to: $0) })
                .accessibilityIdentifier(Self.identifier + ".findings")
        }
        buttons(state, again: true)
    }
}

/// Findings under their headings; a click goes to one.
struct FindingList: View {
    let groups: [Proofread.Group]
    /// The one last gone to.
    let selected: Proofread.Finding.ID?
    let height: CGFloat
    let canGo: @MainActor (Proofread.Finding) -> Bool
    let go: @MainActor (Proofread.Finding) -> Void

    var body: some View {
        List {
            ForEach(groups) { group in
                Section {
                    ForEach(group.findings) { row($0) }
                } header: {
                    Text("\(group.title) (\(group.findings.count))")
                        .font(DS.Fonts.header).foregroundStyle(DS.Colors.textSecondary)
                }
            }
        }
        .listStyle(.plain)
        .frame(height: height)
        .accessibilityLabel("What to look at")
    }

    private func row(_ f: Proofread.Finding) -> some View {
        Button { go(f) } label: {
            HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
                Image(systemName: "arrow.right").accessibilityHidden(true)
                    .foregroundStyle(DS.Colors.textSecondary)
                    .opacity(selected == f.id ? 1 : 0)
                VStack(alignment: .leading, spacing: DS.Space.xxs) {
                    Text(f.message).fixedSize(horizontal: false, vertical: true)
                    if !f.place.isEmpty {
                        Text(f.place).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                            .lineLimit(1).truncationMode(.middle)
                    }
                }
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!canGo(f))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(selected == f.id ? [.isButton, .isSelected] : .isButton)
        .accessibilityHint(f.page == nil ? "Goes to the line in the editor" : "Goes to the page in the preview")
    }
}
