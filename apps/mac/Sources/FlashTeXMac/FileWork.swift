import Foundation
import FlashTeXProtocol
import Observation

// Opening a file and Save As, without holding the app while the disk or the
// file helper is slow (it held every window for up to 10 s).
//
// Everything that waits happens first, on a thread of its own and through a
// helper process of its own (`FileWait`), so a save made meanwhile never
// queues behind it. What it found is then applied on the main thread in one
// go, after checking again what the window shows: until then nothing has
// changed, so a file is never half open, and Cancel has nothing to undo.

/// What one window is opening or saving: the status bar shows it, with
/// Cancel, once it has taken `patience`.
@MainActor
@Observable
final class FileWork {
    /// Shorter waits are not shown: they would only flicker.
    nonisolated static let patience: Duration = .milliseconds(200)
    /// After Cancel, how long work that already has its answer may take to hand it over.
    nonisolated static let grace: TimeInterval = 0.5

    struct Shown: Equatable { var id: Int; var title: String }

    private struct Job { var id: Int; var title: String; var wait: FileWait; var overdue = false }

    /// The latest work that is taking long (the only part a view reads).
    private(set) var shown: Shown?
    @ObservationIgnored private var jobs: [Job] = []
    @ObservationIgnored private var lastID = 0
    /// A Save As is on its way (`ShellModel.saveAsInBackground`): one at a time.
    @ObservationIgnored var isSavingAs = false
    /// Reload From Disk is on its way (`ShellModel.reloadInBackground`): one at a time.
    @ObservationIgnored var isReloading = false

    /// Runs `work` off the main thread and returns what it found; nil when
    /// it was cancelled first. `work` may wait, and asks the helper through
    /// the `FileWait` it is given.
    func run<Found: Sendable>(_ title: String, helper: DocumentFilesState.HelperCommand,
                              _ work: @escaping @Sendable (FileWait) -> Found?) async -> Found? {
        lastID += 1
        let id = lastID, wait = FileWait(helper: helper)
        jobs.append(Job(id: id, title: title, wait: wait))
        let show = Task { [weak self] in
            try? await Task.sleep(for: Self.patience)
            guard !Task.isCancelled, let self, let i = jobs.firstIndex(where: { $0.id == id }) else { return }
            jobs[i].overdue = true
            showLatest()
        }
        defer {
            show.cancel()
            wait.end()
            jobs.removeAll { $0.id == id }
            showLatest()
        }
        return await withCheckedContinuation { continuation in
            let answer = FirstAnswer(continuation)
            // Not left to `work`: a read of a disk that is gone cannot be interrupted.
            wait.onCancel { DispatchQueue.global().asyncAfter(deadline: .now() + Self.grace) { answer.give(nil) } }
            DispatchQueue.global(qos: .userInitiated).async {
                let found = work(wait)
                answer.give(wait.wasInterrupted ? nil : found) // (a failure that is only the Cancel is not one)
            }
        }
    }

    /// The status bar's Cancel.
    func cancel(_ id: Int) { jobs.first { $0.id == id }?.wait.cancel() }

    private func showLatest() {
        let latest = jobs.last { $0.overdue }.map { Shown(id: $0.id, title: $0.title) }
        if latest != shown { shown = latest }
    }

    /// Resumes a continuation with the first of two answers.
    private final class FirstAnswer<Found: Sendable>: @unchecked Sendable {
        private let lock = NSLock()
        private var continuation: CheckedContinuation<Found?, Never>?
        init(_ c: CheckedContinuation<Found?, Never>) { continuation = c }
        func give(_ found: Found?) {
            let c = lock.withLock { defer { continuation = nil }; return continuation }
            c?.resume(returning: found)
        }
    }
}

/// A file helper of its own for one open or Save As. `ask` waits on the
/// calling thread, never the main one, for the reply, its deadline or `cancel`.
final class FileWait: @unchecked Sendable {
    typealias Failure = DocumentFilesState.StatusFailure

    /// Longer than the main thread's own waits: the app goes on, and there is Cancel.
    static let timeout: TimeInterval = 60

    let helper: DocumentFilesState.HelperCommand
    private let replies = DispatchQueue(label: "flashtex.file-work.replies")
    private let lock = NSLock()
    // Under `lock`.
    private var client: ProjectFilesClient?
    private var waiting: DispatchSemaphore?
    private var cancelled = false
    private var interrupted = false
    private var cancelHandler: (@Sendable () -> Void)?
    private final class Box<Reply>: @unchecked Sendable { var result: Result<Reply, LineProcessFailure>? }

    init(helper: DocumentFilesState.HelperCommand) { self.helper = helper }

    var isCancelled: Bool { lock.withLock { cancelled } }
    /// Cancel kept a request from its answer.
    var wasInterrupted: Bool { lock.withLock { interrupted } }

    func onCancel(_ handler: @escaping @Sendable () -> Void) { lock.withLock { cancelHandler = handler } }

    func cancel() {
        let (client, waiting, handler) = lock.withLock {
            cancelled = true
            defer { cancelHandler = nil }
            return (self.client, self.waiting, cancelHandler)
        }
        client?.terminate()
        waiting?.signal()
        handler?()
    }

    /// The work is over: its helper goes.
    func end() { lock.withLock { defer { client = nil }; return client }?.terminate() }

    /// One request to the helper bound at `root`.
    func ask<Request: Encodable, Reply: Decodable>(at root: URL, for: Reply.Type = Reply.self, timeout: TimeInterval = FileWait.timeout,
                                                   _ make: @escaping (String) -> Request) -> Result<Reply, Failure> {
        let answered = DispatchSemaphore(value: 0)
        let client: ProjectFilesClient
        switch helperProcess(at: root) {
        case .success(let c): client = c
        case .failure(let f):
            lock.withLock { if cancelled { interrupted = true } }
            return .failure(f)
        }
        guard lock.withLock({ if cancelled { interrupted = true } else { waiting = answered }; return !cancelled }) else { return .failure(.init("cancelled")) }
        let box = Box<Reply>()
        client.send(make, as: Reply.self) { [lock] result in
            lock.withLock { box.result = result }
            answered.signal()
        }
        _ = answered.wait(timeout: .now() + timeout)
        return lock.withLock {
            waiting = nil
            if cancelled, (try? box.result?.get()) == nil { interrupted = true }
            if let result = box.result { return result.mapError { Failure($0.text) } }
            return .failure(.init(cancelled ? "cancelled" : "the disk did not answer within \(Int(timeout)) s"))
        }
    }

    /// The helper for `root`; another folder's is replaced.
    private func helperProcess(at root: URL) -> Result<ProjectFilesClient, Failure> {
        guard case .run(let executable, let arguments) = helper else {
            if case .missing(let why) = helper { return .failure(.init(why)) }
            return .failure(.init(DocumentFilesState.missingHelper))
        }
        let current = lock.withLock { client }
        if let current, current.root == root, current.isRunning { return .success(current) }
        current?.terminate()
        do {
            let made = try ProjectFilesClient(executable: executable, arguments: arguments, root: root, queue: replies)
            // Cancelled or over while it launched: nobody else would stop it.
            guard lock.withLock({ if !cancelled { client = made }; return !cancelled }) else {
                made.terminate()
                return .failure(.init("cancelled"))
            }
            return .success(made)
        } catch {
            return .failure(.init("helper \(executable.lastPathComponent) failed to launch: \(error.localizedDescription)"))
        }
    }

    /// The `flashtex.toml` governing `root`. A project opens without it, so
    /// it is not waited for as long as the file itself.
    func manifest(for root: URL, entry: String) -> Result<ProjectFilesV1.Manifest, ProjectManifest.Failure> {
        if case .missing(let why) = helper { return .failure(.init("flashtex.toml can't be read: \(why)")) }
        return ask(at: root.standardizedFileURL.resolvingSymlinksInPath(), timeout: 10) { ProjectFilesV1.ManifestRequest(id: $0, entry: entry) }
            .mapError { .init($0.reason) }
    }
}

extension FileWait {
    /// For a launch, which has nothing to show yet: `work` on each item side
    /// by side, off the main thread, which waits here for `patience` at most.
    /// nil for what has not answered by then: given up, to be asked for again
    /// by `FileWork.run`.
    static func soon<Item: Sendable, Found: Sendable>(_ items: [Item], helper: DocumentFilesState.HelperCommand, patience: TimeInterval = 1,
                                                      _ work: @escaping @Sendable (Item, FileWait) -> Found) -> [Found?] {
        let answers = Answers<Found>(count: items.count), all = DispatchGroup()
        let waits = items.map { item in
            let wait = FileWait(helper: helper), i = answers.next()
            DispatchQueue.global(qos: .userInitiated).async(group: all) { answers.give(work(item, wait), at: i) }
            return wait
        }
        _ = all.wait(timeout: .now() + patience)
        let found = answers.close()
        for wait in waits { wait.cancel() }
        return found
    }
}

/// The answers of `FileWait.soon`; those after `close` are dropped.
private final class Answers<Found>: @unchecked Sendable {
    private let lock = NSLock()
    private var found: [Found?]
    private var asked = 0, closed = false
    init(count: Int) { found = Array(repeating: nil, count: count) }
    func next() -> Int { lock.withLock { defer { asked += 1 }; return asked } }
    func give(_ answer: Found, at i: Int) { lock.withLock { if !closed { found[i] = answer } } }
    func close() -> [Found?] { lock.withLock { closed = true; return found } }
}

/// What opening a project needs from the disk, read before anything in a
/// window changes. `ShellModel.openTex(at:dirty:ready:)` takes it from here.
struct ProjectOnDisk: Sendable {
    /// The main file (a folder's is worked out already).
    var url: URL
    var text: DocumentFilesState.ReadResult
    var manifest: Result<ProjectFilesV1.Manifest, ProjectManifest.Failure>
    var backend: DocumentFilesState.Backend

    /// Reads the project `url` (a `.tex` file or a folder) opens. The
    /// failure says why a folder names no main file.
    static func read(_ url: URL, _ wait: FileWait) -> Result<ProjectOnDisk, ProjectManifest.Failure> {
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory), isDirectory.boolValue else { return .success(file(url, wait)) }
        return entry(of: url, wait).map { file($0, wait) }
    }

    /// `ProjectManifest.resolveEntry`, off the main thread.
    static func entry(of folder: URL, _ wait: FileWait) -> Result<URL, ProjectManifest.Failure> {
        ProjectManifest.entry(in: folder, read: wait.manifest(for: folder, entry: "main.tex"))
    }

    private static func file(_ url: URL, _ wait: FileWait) -> ProjectOnDisk {
        let root = DocumentFilesState.root(for: url), name = url.lastPathComponent
        let text: DocumentFilesState.ReadResult, backend: DocumentFilesState.Backend
        switch wait.helper {
        case .missing(let why):
            backend = .direct(reason: why)
            text = DocumentFilesState.readDirect(url)
        case .run(let executable, _):
            backend = .helper(executable)
            switch wait.ask(at: root, for: ProjectFilesV1.Read.self, { ProjectFilesV1.ReadRequest(id: $0, path: name) }) {
            case .success(let r): text = r.exists ? r.text.map { .text($0) } ?? .missing : .missing
            case .failure(let f): text = .failed(f.reason)
            }
        }
        guard case .text = text else { return ProjectOnDisk(url: url, text: text, manifest: .failure(.init("not read")), backend: backend) }
        return ProjectOnDisk(url: url, text: text, manifest: wait.manifest(for: root, entry: name), backend: backend)
    }
}
