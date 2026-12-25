import AppKit
import ObjectiveC
import Observation
import PDFKit
import SwiftUI
import FlashTeXEditorCore

/// File › Compare With… (also in the command palette): the open document,
/// as the editor holds it (unsaved edits included), against the last
/// commit, another commit that touched the project, or another file or
/// folder. `flashtex diff` (the command line, Contents/Helpers/flashtex)
/// typesets both and marks the differences on the new PDF; the sheet lists
/// them (added, removed, changed; renumbered and moved lighter, grouped
/// apart) beside that PDF, a click scrolls to the change and outlines it,
/// and Save Marked PDF… keeps a copy.
///
/// Every rule (the command lines, Git's hardening, reading the output, the
/// list) is FlashTeXEditorCore's `VersionCompare`, tested headlessly; this
/// file runs the processes and shows the answer.
///
/// The user's working tree is never written: the unsaved text goes to the
/// command line through `--overlay` (copies in a private folder, which the
/// command line overlays on a shadow of the project), the marked PDF is
/// written into that folder, read, and the folder removed. Cancel, closing
/// the sheet or the window, and quitting the app stop the command line
/// (SIGTERM: it stops its engine hosts and removes its own folders; SIGKILL
/// two seconds later if it has not gone).
///
/// Refused, with the reason in the sheet: an unsaved new document (no
/// project folder), an untrusted project or a Live Share session (the
/// command line typesets without the read confinement the editor's own
/// compiles use), no command line or no engine host.
@Observable
@MainActor
final class CompareState {
    enum Choice: Hashable { case lastCommit, commit, earlier, path }

    enum GitStatus: Equatable, Sendable {
        case checking
        case unavailable(String)
        case available([VersionCompare.Commit])
    }

    enum Phase: Equatable {
        case choosing
        case running(VersionCompare.Progress)
        case same
        case different([VersionCompare.Change])
        case failed(String)
    }

    var shown = false
    var phase: Phase = .choosing
    var choice: Choice = .lastCommit
    var gitStatus: GitStatus = .checking
    var selectedCommit: String?
    /// The project's files with kept versions, and every time one was saved
    /// (VersionHistorySheet.swift), the newest first.
    @ObservationIgnored private var kept: [VersionHistory.Kept] = []
    private(set) var moments: [VersionHistory.Moment] = []
    var selectedMoment: String?
    var chosenPath: URL?
    /// Why Compare cannot run for this window at all (nil: it can).
    var refusal: String?
    /// A line under the choices (a cancelled run, say).
    var note: String?
    var warnings: [String] = []
    /// The marked PDF's bytes (the file itself is already gone).
    var pdf: Data?
    var selectedChange: Int?
    /// The paper the answer is of (its main file), and where its changes are.
    @ObservationIgnored private var paper: URL?
    @ObservationIgnored private var places = FindingPlaces()
    /// What the last run compared with ("the last commit", "commit abc1234").
    var baselineTitle = ""

    /// Tests: the command line and the host to run instead of the app's.
    @ObservationIgnored var cliOverride: URL?
    @ObservationIgnored var hostOverride: URL?
    /// The running command line, if any.
    @ObservationIgnored private(set) var run: CompareRun?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var gitGeneration = 0
    @ObservationIgnored private weak var model: ShellModel?

    init(model: ShellModel) {
        self.model = model
    }

    var isRunning: Bool {
        if case .running = phase { return true }
        return false
    }

    /// Whether the Git choices are offered (while Git is looked up too).
    var gitUsable: Bool {
        if case .unavailable = gitStatus { return false }
        return true
    }

    var commits: [VersionCompare.Commit] {
        if case .available(let c) = gitStatus { return c }
        return []
    }

    /// Whether Compare can start with the current choice.
    var canStart: Bool {
        guard refusal == nil, !isRunning else { return false }
        switch choice {
        case .lastCommit: return !commits.isEmpty
        case .commit: return commits.contains { $0.hash == selectedCommit }
        case .earlier: return moments.contains { $0.id == selectedMoment }
        case .path: return chosenPath != nil
        }
    }

    // MARK: opening and closing

    /// File › Compare With…: the sheet, on the choices, Git looked up; on
    /// the changes again after one of them was gone to.
    func open() {
        guard let model else { return }
        if isRunning { shown = true; return }
        if case .different = phase, paper == AccessiblePDFState.mainURL(model), Self.refusalReason(for: model) == nil {
            shown = true
            refreshGit()
            return
        }
        phase = .choosing
        note = nil
        warnings = []
        pdf = nil
        selectedChange = nil
        refusal = Self.refusalReason(for: model)
        shown = true
        refreshGit()
    }

    /// The sheet closes (Done, Escape, the window): any run stops.
    func close() {
        cancel()
        guard shown else { return } // gone to a change: the answer stays
        shown = false
        pdf = nil
        selectedChange = nil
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
            note = "Cancelled."
        }
    }

    /// Back from an answer to the choices.
    func compareAgain() {
        pdf = nil
        selectedChange = nil
        warnings = []
        note = nil
        phase = .choosing
    }

    static func refusalReason(for model: ShellModel) -> String? {
        guard model.documentURL != nil, model.project.projectRoot != nil else {
            return "Save the document first: Compare With… compares a saved project with an earlier version of it."
        }
        if model.engineV3.confineRoots(for: model) != nil {
            return "Compare With… is not available for an untrusted project or a Live Share session: it typesets the other version without the read limits the editor's own compiles use. Trust the project first."
        }
        return nil
    }

    // MARK: Git

    private func refreshGit() {
        guard let root = model?.project.projectRoot else {
            gitStatus = .unavailable("The document is not saved in a folder yet.")
            choice = .path
            return
        }
        gitStatus = .checking
        gitGeneration += 1
        let generation = gitGeneration
        Task { @MainActor [weak self] in
            let kept = await VersionHistoryRecorder.shared.kept(under: root)
            guard let self, self.gitGeneration == generation else { return }
            self.take(kept)
            let status = await CompareGit.statusOffMain(directory: root.path)
            guard self.gitGeneration == generation else { return }
            self.gitStatus = status
            if case .available(let commits) = status {
                if self.selectedCommit == nil || !commits.contains(where: { $0.hash == self.selectedCommit }) {
                    self.selectedCommit = commits.dropFirst().first?.hash ?? commits.first?.hash
                }
            } else if self.choice != .path, self.choice != .earlier {
                self.choice = self.moments.isEmpty ? .path : .earlier
            }
        }
    }

    // MARK: earlier times

    /// The times to choose from; what the last day but today ended with is
    /// chosen at first ("what have I changed since yesterday?"), else the first.
    func take(_ kept: [VersionHistory.Kept]) {
        self.kept = kept
        moments = VersionHistory.moments(kept)
        if !moments.contains(where: { $0.id == selectedMoment }) {
            selectedMoment = (moments.first { !Calendar.current.isDateInToday($0.version.date) } ?? moments.last)?.id
        }
        if moments.isEmpty, choice == .earlier { choice = gitUsable ? .lastCommit : .path }
    }

    // MARK: choosing a file or folder

    func choosePath() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.message = "Choose the earlier version: a .tex file, or a folder holding a copy of the project"
        if let root = model?.project.projectRoot { panel.directoryURL = root.deletingLastPathComponent() }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        chosenPath = url
        choice = .path
    }

    // MARK: running

    /// Starts `flashtex diff` for the current choice.
    func start() {
        guard let model, canStart else { return }
        if let why = Self.refusalReason(for: model) { refusal = why; return }
        guard let root = model.project.projectRoot else { return }
        let baseline: VersionCompare.Baseline
        var earlier: Int64?
        switch choice {
        case .lastCommit: baseline = .lastCommit
        case .commit:
            guard let c = commits.first(where: { $0.hash == selectedCommit }) else { return }
            baseline = .commit(c)
        case .earlier:
            guard let m = moments.first(where: { $0.id == selectedMoment }) else { return }
            earlier = m.version.id
            baseline = .earlier(VersionHistoryState.when(m.version.date))
        case .path:
            guard let p = chosenPath else { return }
            baseline = .path(p.path)
        }
        let main = EngineV3Session.mainFile(model: model)
        let mode = EngineV3Session.mode(model, main: main).mode
        guard let cli = cliOverride ?? EngineV3.locateCLI() else {
            phase = .failed("The flashtex command line was not found (FlashTeX.app/Contents/Helpers/flashtex).")
            return
        }
        guard let host = hostOverride ?? EngineV3.locateHost(mode: mode) else {
            phase = .failed("The engine host was not found, so the versions cannot be typeset.")
            return
        }
        let fm = FileManager.default
        var made: CompareRun?
        do {
            let run = try CompareRun()
            made = run
            // The editor's text: every open document under the main file's
            // folder (the command line's project), as the buffer holds it.
            let mainDirectory = (main as NSString).deletingLastPathComponent
            var entries: [VersionCompare.OverlayEntry] = []
            for (i, doc) in model.documents.enumerated() {
                guard let rel = VersionCompare.path(doc.path, under: mainDirectory) else { continue }
                let file = run.directory.appendingPathComponent("buffer-\(i)")
                try Data(doc.text.utf8).write(to: file)
                entries.append(.init(path: rel, file: file.path))
            }
            let list = run.directory.appendingPathComponent("overlay")
            try VersionCompare.overlayList(entries).write(to: list)
            // An earlier time: each file's text as of then, copied (its
            // version may be thinned out meanwhile).
            var oldList: URL?
            if let earlier {
                var old: [VersionCompare.OverlayEntry] = []
                for (i, k) in VersionHistory.asOf(earlier, kept).enumerated() {
                    guard let rel = VersionCompare.path(k.kept.path, under: mainDirectory), let text = k.kept.history.text(k.version) else { continue }
                    let file = run.directory.appendingPathComponent("earlier-\(i)")
                    try Data(text.utf8).write(to: file)
                    old.append(.init(path: rel, file: file.path))
                }
                let list = run.directory.appendingPathComponent("old-overlay")
                try VersionCompare.overlayList(old).write(to: list)
                oldList = list
            }
            let output = run.directory.appendingPathComponent("marked.pdf")
            var oldTarget: String?
            if case .path(let p) = baseline {
                var isDir: ObjCBool = false
                _ = fm.fileExists(atPath: p, isDirectory: &isDir)
                oldTarget = VersionCompare.oldTarget(chosen: p, isDirectory: isDir.boolValue, mainRelative: main,
                                                     fileExists: { fm.fileExists(atPath: $0) })
            }
            let arguments = VersionCompare.diffArguments(
                baseline: baseline, oldTarget: oldTarget, newMain: root.appendingPathComponent(main).path,
                oldOverlayList: oldList?.path, overlayList: list.path, output: output.path, mode: mode.rawValue, host: host.path, tools: true)
            let git = VersionCompare.Git.locate(environment: ProcessInfo.processInfo.environment,
                                                isExecutable: { fm.isExecutableFile(atPath: $0) })
            let environment = VersionCompare.Git.environment(
                base: EngineV3HostProcess.environment(host: host),
                gitDirectory: git.map { ($0 as NSString).deletingLastPathComponent })
            generation += 1
            let generation = self.generation
            baselineTitle = baseline.title
            paper = AccessiblePDFState.mainURL(model)
            places = FindingPlaces(of: model, main: main)
            warnings = []
            note = nil
            pdf = nil
            selectedChange = nil
            phase = .running(VersionCompare.Progress())
            self.run = run
            try run.start(executable: cli, arguments: arguments, environment: environment, output: output,
                          onLine: { line in
                              Task { @MainActor [weak self] in self?.read(line, generation: generation) }
                          },
                          onExit: { result in
                              Task { @MainActor [weak self] in self?.finish(result, generation: generation) }
                          })
        } catch {
            made?.discard()
            run = nil
            phase = .failed("Compare With… could not start: \(error.localizedDescription)")
        }
    }

    private func read(_ line: String, generation: Int) {
        guard generation == self.generation, case .running(var progress) = phase else { return }
        if progress.read(line) { phase = .running(progress) }
    }

    func finish(_ result: CompareRun.Result, generation: Int) {
        guard generation == self.generation else { return }
        run = nil
        if result.signaled {
            phase = .failed("flashtex diff stopped unexpectedly (signal \(result.status)).")
            return
        }
        warnings = VersionCompare.warnings(stderr: result.stderr)
        switch VersionCompare.outcome(status: result.status, stdout: result.stdout, stderr: result.stderr) {
        case .same:
            phase = .same
        case .different(let changes):
            pdf = result.pdf
            if result.pdf == nil { warnings.append("The marked PDF was not written; the list is all there is.") }
            phase = .different(changes)
        case .failed(let message):
            phase = .failed(message)
        }
    }

    // MARK: the answer

    func canGo(to change: VersionCompare.Change?) -> Bool {
        guard let model, let finding = change?.finding else { return false }
        return places.canGo(to: finding, in: model)
    }

    /// Closes the sheet and selects the change's line in the editor (its
    /// file opened if it is not); Compare With… shows the changes again.
    func go(to change: VersionCompare.Change?) {
        guard let model, let change, let finding = change.finding, places.canGo(to: finding, in: model) else { return }
        selectedChange = change.id
        shown = false
        places.go(to: finding, in: model)
    }

    /// Saves the marked PDF where the user chooses (never into the project
    /// unasked: the panel opens beside the project folder).
    func saveMarkedPDF() {
        guard let pdf, let model else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.pdf]
        let job = ((EngineV3Session.mainFile(model: model) as NSString).lastPathComponent as NSString).deletingPathExtension
        panel.nameFieldStringValue = "\(job.isEmpty ? "document" : job)-changes.pdf"
        panel.message = "Save the PDF with the changes since \(baselineTitle) marked"
        if let dir = model.exportDirectory { panel.directoryURL = dir }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try pdf.write(to: url, options: .atomic)
            model.captureNote = "Saved the marked PDF to \(url.path)"
        } catch {
            let alert = NSAlert()
            alert.messageText = "The marked PDF could not be saved"
            alert.informativeText = error.localizedDescription
            alert.runModal()
        }
    }
}

// MARK: - the command line's process

/// One `flashtex diff` run: its private folder (0700, removed when it
/// ends), the process, its stderr read line by line (progress), its stdout
/// and the marked PDF read whole. Every run is listed until it ends, so
/// quitting the app stops them all.
final class CompareRun: @unchecked Sendable {
    struct Result: Sendable {
        var status: Int32
        var signaled: Bool
        var cancelled: Bool
        var stdout: Data
        var stderr: Data
        var pdf: Data?
    }

    let directory: URL
    private let process = Process()
    private let lock = NSLock()
    private var cancelled = false

    init() throws {
        Self.removeStale()
        directory = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(Self.prefix)\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false,
                                                attributes: [.posixPermissions: 0o700])
    }

    static let prefix = "flashtex-compare-"

    func start(executable: URL, arguments: [String], environment: [String: String], output: URL,
               onLine: @escaping @Sendable (String) -> Void, onExit: @escaping @Sendable (Result) -> Void) throws {
        _ = Self.quitObserver
        process.executableURL = executable
        process.arguments = arguments
        process.environment = environment
        process.currentDirectoryURL = directory
        process.standardInput = FileHandle.nullDevice
        let out = Pipe(), err = Pipe()
        process.standardOutput = out
        process.standardError = err
        Self.registry.add(self)
        do {
            try process.run()
        } catch {
            Self.registry.remove(self)
            try? FileManager.default.removeItem(at: directory)
            throw error
        }
        let process = self.process
        let directory = self.directory
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            let stdout = CompareBuffer()
            let group = DispatchGroup()
            group.enter()
            DispatchQueue.global(qos: .userInitiated).async {
                stdout.append(out.fileHandleForReading.readDataToEndOfFile())
                group.leave()
            }
            var stderr = Data()
            var pending = Data()
            while true {
                let chunk = err.fileHandleForReading.availableData
                if chunk.isEmpty { break }
                stderr.append(chunk)
                pending.append(chunk)
                while let nl = pending.firstIndex(of: 0x0A) {
                    onLine(String(decoding: pending[pending.startIndex ..< nl], as: UTF8.self))
                    pending.removeSubrange(pending.startIndex ... nl)
                }
            }
            group.wait()
            process.waitUntilExit()
            let pdf = try? Data(contentsOf: output)
            try? FileManager.default.removeItem(at: directory)
            Self.registry.remove(self)
            onExit(Result(status: process.terminationStatus, signaled: process.terminationReason == .uncaughtSignal,
                          cancelled: self.isCancelled, stdout: stdout.data, stderr: stderr, pdf: pdf))
        }
    }

    var isCancelled: Bool {
        lock.lock(); defer { lock.unlock() }
        return cancelled
    }

    var isRunning: Bool { process.isRunning }

    /// A run that never started: its folder goes.
    func discard() {
        try? FileManager.default.removeItem(at: directory)
    }

    /// SIGTERM (the command line stops its hosts and removes its folders),
    /// then SIGKILL after `grace` seconds if it is still running.
    func cancel(grace: TimeInterval = 2) {
        lock.lock()
        cancelled = true
        lock.unlock()
        guard process.isRunning else { return }
        let pid = process.processIdentifier
        process.terminate()
        let process = self.process
        DispatchQueue.global().asyncAfter(deadline: .now() + grace) {
            if process.isRunning, process.processIdentifier == pid { kill(pid, SIGKILL) }
        }
    }

    // MARK: every run

    final class Registry: @unchecked Sendable {
        private let lock = NSLock()
        private var runs: [ObjectIdentifier: CompareRun] = [:]
        func add(_ r: CompareRun) { lock.lock(); runs[ObjectIdentifier(r)] = r; lock.unlock() }
        func remove(_ r: CompareRun) { lock.lock(); runs[ObjectIdentifier(r)] = nil; lock.unlock() }
        var all: [CompareRun] { lock.lock(); defer { lock.unlock() }; return Array(runs.values) }
    }

    static let registry = Registry()

    /// The app quits: every run stops (SIGTERM, then SIGKILL within a
    /// second and a half) and its folder goes.
    static let quitObserver: NSObjectProtocol = NotificationCenter.default.addObserver(
        forName: NSApplication.willTerminateNotification, object: nil, queue: nil) { _ in
        CompareRun.stopAll()
    }

    static func stopAll(grace: TimeInterval = 1.5) {
        let runs = registry.all
        for r in runs { r.cancel(grace: grace) }
        let deadline = Date().addingTimeInterval(grace)
        while runs.contains(where: \.isRunning), Date() < deadline { usleep(50_000) }
        for r in runs {
            if r.isRunning { kill(r.process.processIdentifier, SIGKILL) }
            try? FileManager.default.removeItem(at: r.directory)
        }
    }

    /// Folders a crashed app left behind, a day old or more.
    private static func removeStale() {
        let fm = FileManager.default
        let tmp = fm.temporaryDirectory
        guard let names = try? fm.contentsOfDirectory(atPath: tmp.path) else { return }
        for name in names where name.hasPrefix(prefix) {
            let url = tmp.appendingPathComponent(name)
            if let date = (try? fm.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date,
               date < Date().addingTimeInterval(-86_400) {
                try? fm.removeItem(at: url)
            }
        }
    }
}

/// Bytes appended from one thread and read on another after a wait.
final class CompareBuffer: @unchecked Sendable {
    private let lock = NSLock()
    private var bytes = Data()
    func append(_ d: Data) { lock.lock(); bytes.append(d); lock.unlock() }
    var data: Data { lock.lock(); defer { lock.unlock() }; return bytes }
}

// MARK: - Git

enum CompareGit {
    /// Whether the project folder is in a Git repository, and the commits
    /// that touched it (newest first); off the main thread.
    static func statusOffMain(directory: String) async -> CompareState.GitStatus {
        await withCheckedContinuation { c in
            DispatchQueue.global(qos: .userInitiated).async {
                c.resume(returning: status(directory: directory))
            }
        }
    }

    static func status(directory: String) -> CompareState.GitStatus {
        let fm = FileManager.default
        guard let git = VersionCompare.Git.locate(environment: ProcessInfo.processInfo.environment,
                                                  isExecutable: { fm.isExecutableFile(atPath: $0) }) else {
            return .unavailable("Git was not found (install the Xcode Command Line Tools or Homebrew's git), so only another file or folder can be chosen.")
        }
        guard let top = run(git, VersionCompare.Git.topLevelArguments(directory: directory)), top.status == 0 else {
            return .unavailable("This project is not in a Git repository, so only another file or folder can be chosen.")
        }
        guard let log = run(git, VersionCompare.Git.logArguments(directory: directory)), log.status == 0 else {
            return .unavailable("Git could not list this project's commits.")
        }
        let commits = VersionCompare.Git.parseLog(log.output)
        if commits.isEmpty { return .unavailable("No commit has touched this project's folder yet.") }
        return .available(commits)
    }

    /// Runs Git (arguments as an array, hardened environment), its output
    /// whole; stopped after `timeout` seconds.
    static func run(_ git: String, _ arguments: [String], timeout: TimeInterval = 20) -> (status: Int32, output: Data)? {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: git)
        p.arguments = arguments
        p.environment = VersionCompare.Git.environment(base: ProcessInfo.processInfo.environment, gitDirectory: nil)
        p.currentDirectoryURL = FileManager.default.temporaryDirectory
        p.standardInput = FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
        let out = Pipe()
        p.standardOutput = out
        do { try p.run() } catch { return nil }
        let pid = p.processIdentifier
        DispatchQueue.global().asyncAfter(deadline: .now() + timeout) {
            if p.isRunning, p.processIdentifier == pid { p.terminate() }
        }
        let data = out.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        return (p.terminationStatus, data)
    }
}

// MARK: - finding the command line

extension EngineV3 {
    /// The `flashtex` command line, as `locateHost` finds the host:
    /// `FLASHTEX_CLI` (`none`: none), the bundle's Contents/Helpers, beside
    /// the app's executable, a checkout's target/release then target/debug.
    static func locateCLI() -> URL? {
        let fm = FileManager.default
        var candidates: [String] = []
        if let env = ProcessInfo.processInfo.environment["FLASHTEX_CLI"], !env.isEmpty {
            if env == "none" { return nil }
            candidates.append(env)
        }
        if let exe = Bundle.main.executableURL {
            candidates.append(exe.deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Helpers/flashtex").path)
            candidates.append(exe.deletingLastPathComponent().appendingPathComponent("flashtex").path)
        }
        for root in repoRoots() {
            candidates.append(root.appendingPathComponent("target/release/flashtex").path)
            candidates.append(root.appendingPathComponent("target/debug/flashtex").path)
        }
        var isDir: ObjCBool = false
        return candidates.first { fm.fileExists(atPath: $0, isDirectory: &isDir) && !isDir.boolValue && fm.isExecutableFile(atPath: $0) }
            .map { URL(fileURLWithPath: $0) }
    }
}

// MARK: - model attachment

extension ShellModel {
    private static var compareKey = 0
    /// The Compare With… sheet's state (see `CompareState`).
    var compare: CompareState {
        if let existing = objc_getAssociatedObject(self, &Self.compareKey) as? CompareState { return existing }
        let state = CompareState(model: self)
        objc_setAssociatedObject(self, &Self.compareKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    /// File › Compare With…: needs a saved document.
    var compareAvailable: Bool { documentURL != nil }

    func compareWith() {
        compare.open()
    }
}

// MARK: - the sheet

struct CompareSheet: View {
    @Environment(ShellModel.self) var model
    static let identifier = "compare"

    var body: some View {
        let state = model.compare
        VStack(alignment: .leading, spacing: 0) {
            switch state.phase {
            case .choosing:
                CompareChooser(state: state)
            case .running(let progress):
                running(state, progress)
            case .same:
                message(state, symbol: "checkmark.circle", title: "No differences",
                        detail: "The document typesets the same as \(state.baselineTitle)." + warningText(state))
            case .failed(let text):
                message(state, symbol: "exclamationmark.triangle", title: "The comparison failed", detail: text)
            case .different(let changes):
                CompareResults(state: state, changes: changes)
            }
        }
        .frame(minWidth: DS.Layout.compareWindowMinWidth, idealWidth: DS.Layout.compareWindowIdealWidth,
               minHeight: DS.Layout.compareWindowMinHeight, idealHeight: DS.Layout.compareWindowIdealHeight)
        .onDisappear { model.compare.cancel() }
        .accessibilityIdentifier(Self.identifier)
    }

    private func warningText(_ state: CompareState) -> String {
        state.warnings.isEmpty ? "" : "\n\n" + state.warnings.joined(separator: "\n")
    }

    private func running(_ state: CompareState, _ progress: VersionCompare.Progress) -> some View {
        VStack(spacing: DS.Space.l) {
            Spacer()
            Text("Comparing with \(state.baselineTitle)").font(DS.Fonts.header)
            ProgressView(value: progress.fraction)
                .frame(maxWidth: DS.Layout.sheetMinWidth)
                .accessibilityLabel("Comparison progress")
                .accessibilityValue(progress.text)
            Text(progress.text).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            Button("Cancel") { state.cancel() }
                .keyboardShortcut(.cancelAction)
                .accessibilityIdentifier(Self.identifier + ".cancel")
            Spacer()
        }
        .frame(maxWidth: .infinity)
        .padding(DS.Space.xl)
    }

    private func message(_ state: CompareState, symbol: String, title: String, detail: String) -> some View {
        VStack(spacing: DS.Space.l) {
            Spacer()
            Image(systemName: symbol).font(DS.Fonts.outcomeSymbol).foregroundStyle(DS.Colors.textSecondary)
                .accessibilityHidden(true)
            Text(title).font(DS.Fonts.header)
            ScrollView {
                Text(detail).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .center)
            }
            .frame(maxHeight: DS.Layout.sheetListMaxHeight)
            HStack {
                Button("Compare Again…") { state.compareAgain() }
                Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
            }
            Spacer()
        }
        .frame(maxWidth: .infinity)
        .padding(DS.Space.xl)
        .accessibilityIdentifier(Self.identifier + ".message")
    }
}

/// The choices: the last commit, another commit (the recent ones that
/// touched the project), another file or folder.
struct CompareChooser: View {
    @Bindable var state: CompareState

    static let dateFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .medium
        f.timeStyle = .short
        return f
    }()

    var body: some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text("Compare With").font(DS.Fonts.header)
            Text("Compares the document as it is in the editor, unsaved changes included, with an earlier version, and marks the differences on its PDF. Nothing in the project is written.")
                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            if let refusal = state.refusal {
                Label(refusal, systemImage: "exclamationmark.triangle")
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.severityWarning)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Picker("Compare with", selection: $state.choice) {
                    if state.gitUsable {
                        Text("The last commit").tag(CompareState.Choice.lastCommit)
                        Text("Another commit").tag(CompareState.Choice.commit)
                    }
                    if !state.moments.isEmpty {
                        Text("An earlier time").tag(CompareState.Choice.earlier)
                    }
                    Text("Another file or folder").tag(CompareState.Choice.path)
                }
                .pickerStyle(.radioGroup)
                .accessibilityIdentifier(CompareSheet.identifier + ".choice")
                gitLine
                switch state.choice {
                case .lastCommit:
                    if let c = state.commits.first { commitRow(c).padding(.leading, DS.Space.xl) }
                case .commit:
                    commitList
                case .earlier:
                    momentList
                case .path:
                    HStack(spacing: DS.Space.m) {
                        Text(state.chosenPath?.path ?? "No file or folder chosen")
                            .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                            .lineLimit(1).truncationMode(.middle)
                        Spacer()
                        Button("Choose…") { state.choosePath() }
                            .accessibilityIdentifier(CompareSheet.identifier + ".choosePath")
                    }
                }
            }
            if let note = state.note {
                Text(note).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            }
            Spacer(minLength: 0)
            HStack {
                Spacer()
                Button("Cancel") { state.close() }.keyboardShortcut(.cancelAction)
                Button("Compare") { state.start() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!state.canStart)
                    .accessibilityIdentifier(CompareSheet.identifier + ".start")
            }
        }
        .padding(DS.Space.xl)
    }

    @ViewBuilder
    private var gitLine: some View {
        switch state.gitStatus {
        case .checking:
            HStack(spacing: DS.Space.s) {
                ProgressView().controlSize(.small)
                Text("Looking for the project's commits…").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            }
        case .unavailable(let why):
            Text("The last commit and other commits are unavailable: \(why)")
                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
        case .available:
            EmptyView()
        }
    }

    private var commitList: some View {
        List(selection: $state.selectedCommit) {
            ForEach(state.commits) { c in commitRow(c) } // selected by its id, the hash
        }
        .listStyle(.plain)
        .frame(minHeight: DS.Layout.sheetListMaxHeight)
        .accessibilityLabel("Commits that touched the project")
        .accessibilityIdentifier(CompareSheet.identifier + ".commits")
    }

    private var momentList: some View {
        List(selection: $state.selectedMoment) {
            ForEach(VersionHistoryState.byDay(state.moments) { $0.version.date }) { day in
                Section {
                    ForEach(day.items) { m in // selected by its id
                        HStack(spacing: DS.Space.m) {
                            Text(VersionHistoryState.timeFormatter.string(from: m.version.date)).font(DS.Fonts.base)
                            Spacer()
                            Text(m.path).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                                .lineLimit(1).truncationMode(.middle)
                        }
                        .accessibilityElement(children: .combine)
                    }
                } header: {
                    Text(VersionHistoryState.dayFormatter.string(from: day.id)).font(DS.Fonts.header).foregroundStyle(DS.Colors.textSecondary)
                }
            }
        }
        .listStyle(.plain)
        .frame(minHeight: DS.Layout.sheetListMaxHeight)
        .accessibilityLabel("Times one of the project's files was saved")
        .accessibilityIdentifier(CompareSheet.identifier + ".times")
    }

    private func commitRow(_ c: VersionCompare.Commit) -> some View {
        HStack(spacing: DS.Space.m) {
            Text(c.subject.isEmpty ? "(no subject)" : c.subject).font(DS.Fonts.base).lineLimit(1)
            Spacer()
            Text(c.shortHash).font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textSecondary)
            Text(Self.dateFormatter.string(from: c.date)).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
        }
        .accessibilityElement(children: .combine)
    }
}

/// The answer: the list of changes beside the marked PDF.
struct CompareResults: View {
    @Bindable var state: CompareState
    let changes: [VersionCompare.Change]
    private var selected: VersionCompare.Change? { changes.first { $0.id == state.selectedChange } }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                list.frame(width: DS.Layout.compareListWidth)
                Divider()
                if let pdf = state.pdf {
                    ComparePDFView(data: pdf, change: selected)
                        .accessibilityLabel("The PDF with the changes marked")
                } else {
                    Text("No marked PDF").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            Divider()
            HStack(spacing: DS.Space.m) {
                VStack(alignment: .leading, spacing: DS.Space.xxs) {
                    Text("Since \(state.baselineTitle): \(VersionCompare.summary(changes))").font(DS.Fonts.secondary)
                    ForEach(state.warnings, id: \.self) { w in
                        Text(w).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.severityWarning).lineLimit(2)
                    }
                }
                Spacer()
                Button("Go to Source") { state.go(to: selected) }
                    .disabled(!state.canGo(to: selected))
                    .accessibilityIdentifier(CompareSheet.identifier + ".go")
                Button("Save Marked PDF…") { state.saveMarkedPDF() }
                    .disabled(state.pdf == nil)
                    .accessibilityIdentifier(CompareSheet.identifier + ".save")
                Button("Compare Again…") { state.compareAgain() }
                Button("Done") { state.close() }.keyboardShortcut(.defaultAction)
            }
            .padding(DS.Space.l)
        }
    }

    private var list: some View {
        List(selection: $state.selectedChange) {
            ForEach(VersionCompare.groups(changes)) { group in
                Section {
                    ForEach(group.changes) { c in
                        CompareRow(change: c, secondary: group.secondary) // selected by its id
                    }
                } header: {
                    Text(group.title).font(DS.Fonts.header).foregroundStyle(DS.Colors.textSecondary)
                }
            }
        }
        .listStyle(.plain)
        // (a double-click goes too)
        .contextMenu(forSelectionType: Int.self) { ids in
            let one = changes.first { ids.contains($0.id) }
            Button("Go to Source") { state.go(to: one) }.disabled(!state.canGo(to: one))
        } primaryAction: { ids in
            state.go(to: changes.first { ids.contains($0.id) })
        }
        .accessibilityLabel("Changes: \(VersionCompare.summary(changes))")
        .accessibilityIdentifier(CompareSheet.identifier + ".changes")
    }
}

struct CompareRow: View {
    let change: VersionCompare.Change
    let secondary: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: DS.Space.xxs) {
            HStack(spacing: DS.Space.s) {
                Image(systemName: Self.symbol(change.kind)).foregroundStyle(DS.Colors.textSecondary).accessibilityHidden(true)
                Text(change.kind.title).font(DS.Fonts.header)
                Spacer()
                Text(change.pageLabel).font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textSecondary)
            }
            Text(change.detail).font(DS.Fonts.secondary).lineLimit(2)
                .foregroundStyle(secondary ? DS.Colors.textSecondary : DS.Colors.textPrimary)
        }
        .padding(.vertical, DS.Space.xxs)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(change.accessibilityLabel)
    }

    static func symbol(_ kind: VersionCompare.Kind) -> String {
        switch kind {
        case .added: return "plus.circle"
        case .removed: return "minus.circle"
        case .changed: return "pencil.circle"
        case .renumbered: return "number.circle"
        case .moved: return "arrow.up.arrow.down.circle"
        case .figureAdded, .figureRemoved, .figureChanged: return "photo"
        }
    }
}

/// The marked PDF (PDFKit), scrolled to the selected change with an
/// outline round its marks; the outline is drawn on the shown copy only
/// (Save Marked PDF… writes the command line's bytes).
struct ComparePDFView: NSViewRepresentable {
    let data: Data
    let change: VersionCompare.Change?

    final class Coordinator {
        var data: Data?
        var shownChange: Int?
        var outlines: [PDFAnnotation] = []
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> PDFView {
        let view = PDFView()
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.displaysPageBreaks = true
        return view
    }

    func updateNSView(_ view: PDFView, context: Context) {
        let c = context.coordinator
        if c.data != data {
            c.data = data
            c.outlines = []
            c.shownChange = nil
            view.document = PDFDocument(data: data)
        }
        guard c.shownChange != change?.id else { return }
        c.shownChange = change?.id
        for a in c.outlines { a.page?.removeAnnotation(a) }
        c.outlines = []
        guard let change, let document = view.document else { return }
        for box in change.boxes {
            guard box.page >= 1, box.page <= document.pageCount, let page = document.page(at: box.page - 1) else { continue }
            let rect = CGRect(x: box.x0, y: box.y0, width: box.width, height: box.height).insetBy(dx: -DS.Layout.compareOutlineInset, dy: -DS.Layout.compareOutlineInset)
            let outline = PDFAnnotation(bounds: rect, forType: .square, withProperties: nil)
            outline.color = NSColor.controlAccentColor
            let border = PDFBorder()
            border.lineWidth = DS.Layout.compareOutlineWidth
            outline.border = border
            page.addAnnotation(outline)
            c.outlines.append(outline)
        }
        if let first = change.boxes.first, first.page >= 1, first.page <= document.pageCount,
           let page = document.page(at: first.page - 1) {
            let rect = CGRect(x: first.x0, y: first.y0, width: first.width, height: first.height).insetBy(dx: -DS.Layout.compareScrollMarginX, dy: -DS.Layout.compareScrollMarginY)
            view.go(to: rect, on: page)
        } else if change.page >= 1, change.page <= document.pageCount, let page = document.page(at: change.page - 1) {
            view.go(to: page)
        }
    }
}
