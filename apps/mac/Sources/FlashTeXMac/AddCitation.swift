import AppKit
import Foundation
import ObjectiveC
import Observation
import SwiftUI
import FlashTeXEditorCore

/// Editor › Add Citation… (⌃⌘C, also in the command palette): paste a DOI,
/// an arXiv identifier or link, or a BibTeX entry; Look Up shows the entry
/// with an editable key and the `.bib` it goes to; Add appends it there and
/// puts `\cite{key}` at the caret (or just the key, when the caret is in a
/// cite command's key list). Ordinary Paste is untouched: the sheet only
/// reads the clipboard when it opens, to prefill its field.
///
/// Every rule is in FlashTeXEditorCore (`CitationLookup`, `CitationAdd`,
/// tested headlessly); this file sends the one request and applies the
/// edits through `applyProjectEdits` (ShellModel+ProjectEdits.swift), so an
/// open document gets an undoable edit, a closed `.bib` is rewritten only if
/// it is unchanged since it was read, and a Live Share viewer or a read-only
/// package file is refused as other edits are.
///
/// The network is used only when the user presses Look Up (or Return in the
/// field), never when the sheet opens or on paste, and only for a DOI or an
/// arXiv identifier: one HTTPS GET to doi.org (content negotiation, which
/// redirects to the DOI's registration agency) or to export.arxiv.org, with
/// just the identifier, a generic User-Agent and no cookies; redirects to
/// anything but HTTPS are refused, the answer is cut off at 256 KB and the
/// request times out after 15 s. A pasted BibTeX entry is read here and
/// nothing is sent.

// MARK: - the fetch

/// The one network call, behind a protocol so tests answer from canned replies.
protocol CitationFetching: Sendable {
    func fetch(_ request: CitationLookup.Request) async throws -> CitationLookup.Reply
}

enum CitationFetchError: Error, Equatable {
    /// A redirect (or the request itself) left HTTPS.
    case insecure
    /// The answer is longer than `CitationLookup.maxResponseBytes`.
    case tooLarge
}

/// URLSession with an ephemeral configuration: no cookies, no cache, no
/// stored credentials.
struct URLSessionCitationFetcher: CitationFetching {
    static let shared = URLSessionCitationFetcher()

    let session: URLSession

    init() {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCache = nil
        configuration.urlCredentialStorage = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.timeoutIntervalForRequest = CitationLookup.timeout
        configuration.timeoutIntervalForResource = CitationLookup.timeout + 5
        session = URLSession(configuration: configuration, delegate: HTTPSOnlyRedirects(), delegateQueue: nil)
    }

    func fetch(_ lookup: CitationLookup.Request) async throws -> CitationLookup.Reply {
        guard let url = URL(string: lookup.url), url.scheme == "https" else { throw CitationFetchError.insecure }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: CitationLookup.timeout)
        for (name, value) in lookup.headers { request.setValue(value, forHTTPHeaderField: name) }
        let (bytes, response) = try await session.bytes(for: request)
        guard let http = response as? HTTPURLResponse else { throw URLError(.badServerResponse) }
        // A refused redirect comes back as the 3xx itself.
        if (300..<400).contains(http.statusCode) || http.url?.scheme != "https" { throw CitationFetchError.insecure }
        if http.expectedContentLength > Int64(CitationLookup.maxResponseBytes) { throw CitationFetchError.tooLarge }
        var data = Data()
        for try await byte in bytes {
            data.append(byte)
            if data.count > CitationLookup.maxResponseBytes { throw CitationFetchError.tooLarge }
        }
        return CitationLookup.Reply(status: http.statusCode, contentType: http.value(forHTTPHeaderField: "Content-Type"), body: data)
    }
}

/// Follows a redirect only to another HTTPS link.
final class HTTPSOnlyRedirects: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(request.url?.scheme == "https" ? request : nil)
    }
}

// MARK: - the sheet's state

@Observable
@MainActor
final class AddCitationState {
    enum Phase: Equatable {
        case idle
        case lookingUp
        /// An entry is shown and can be added.
        case ready
        /// Add or Cite Existing is running: a second Return or click does nothing.
        case adding
        /// The project already has this work (`existing`).
        case existing
    }

    var shown = false
    /// What was pasted or typed: a DOI, an arXiv id or link, or a BibTeX entry.
    var input = ""
    private(set) var phase: Phase = .idle
    private(set) var entry: CitationLookup.Entry?
    /// The new entry's key (editable).
    var key = ""
    private(set) var existing: CitationAdd.Existing?
    private(set) var targets = CitationAdd.Targets(files: [], declared: [], toCreate: nil, toCreateIsDeclared: false)
    /// The chosen `.bib` (one of `targets.files`).
    var target = ""
    private(set) var status = ""
    private(set) var statusIsProblem = false
    /// Evidence for tests: the URLs requested, and the summaries of what was added.
    private(set) var requested: [String] = []
    private(set) var added: [String] = []

    /// Replaced by tests with canned answers.
    @ObservationIgnored var fetcher: any CitationFetching = URLSessionCitationFetcher.shared
    @ObservationIgnored private var job: Task<Void, Never>?
    @ObservationIgnored private var taken: Set<String> = []
    /// The field indent of each `.bib` of `targets.files`, for the chosen one.
    @ObservationIgnored private var indents: [String: String] = [:]
    private var indent: String { indents[target] ?? "  " }
    @ObservationIgnored private unowned let model: ShellModel

    init(model: ShellModel) { self.model = model }

    /// The menu / palette command: opens the sheet, its field prefilled from
    /// the clipboard when that holds a DOI, an arXiv id or link, or a
    /// BibTeX entry. Reads the clipboard only; sends nothing.
    func present(clipboard: String? = NSPasteboard.general.string(forType: .string)) {
        guard model.liveShare.canEdit else {
            model.navigationNote = "A Live Share viewer cannot add citations."
            return
        }
        if let clipboard, CitationLookup.recognize(clipboard) != nil {
            input = clipboard.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        reset()
        shown = true
    }

    func close() {
        cancelLookUp()
        shown = false
    }

    private func reset() {
        job?.cancel()
        job = nil
        phase = .idle
        entry = nil
        existing = nil
        key = ""
        setStatus("")
    }

    private func setStatus(_ text: String, problem: Bool = false) {
        status = text
        statusIsProblem = problem
    }

    /// The field changed: what was shown no longer belongs to it.
    func inputChanged() {
        if phase != .idle, phase != .adding { reset() }
    }

    var recognized: CitationLookup.Input? { CitationLookup.recognize(input) }

    /// The line under the field: what the input is and where it will be looked up.
    var inputHint: String {
        switch recognized {
        case .identifier(let id)?:
            let host = id.isDOI ? "doi.org" : "export.arxiv.org"
            return "\(id.display): Look Up sends only this identifier to \(host)."
        case .bibtex?:
            return "A BibTeX entry: it is read here, nothing is sent."
        case nil:
            return input.isEmpty ? "Paste a DOI, an arXiv identifier or link, or a BibTeX entry."
                : "Not a DOI, an arXiv identifier or link, or a BibTeX entry."
        }
    }

    var keyIssue: String? {
        guard phase == .ready else { return nil }
        return CitationAdd.keyProblem(key.trimmingCharacters(in: .whitespaces), taken: taken)
    }

    /// The entry as it will be written.
    var preview: String? {
        guard phase == .ready || phase == .adding, let entry else { return nil }
        return entry.bibtex(key: key.trimmingCharacters(in: .whitespaces), indent: indent)
    }

    var primaryTitle: String {
        switch phase {
        case .ready, .adding: return "Add"
        case .existing: return "Cite Existing"
        case .idle, .lookingUp:
            if case .bibtex? = recognized { return "Read Entry" }
            return "Look Up"
        }
    }

    var primaryEnabled: Bool {
        switch phase {
        case .lookingUp, .adding: return false
        case .ready: return keyIssue == nil && (!target.isEmpty || targets.toCreate != nil)
        case .existing: return true
        case .idle: return recognized != nil
        }
    }

    /// Return / the default button.
    func primary() async {
        switch phase {
        case .ready: await add()
        case .existing: await citeExisting()
        case .idle: await lookUp()
        case .lookingUp, .adding: break
        }
    }

    // MARK: look up

    /// Reads the project (open buffers and files on disk, off the main
    /// thread), then answers from it (the work is already in the project),
    /// from the pasted entry, or from the one request.
    func lookUp() async {
        job?.cancel()
        guard let input = recognized else {
            setStatus(CitationLookup.Problem.notRecognized.message, problem: true)
            return
        }
        phase = .lookingUp
        entry = nil
        existing = nil
        if case .identifier(let id) = input { setStatus("Looking up \(id.display)…") } else { setStatus("Reading the entry…") }
        let task = Task { await self.run(input) }
        job = task
        await task.value
    }

    /// Stops a lookup in flight; nothing is added.
    func cancelLookUp() {
        job?.cancel()
        job = nil
        if phase == .lookingUp {
            phase = .idle
            setStatus("Stopped; nothing was added.")
        }
    }

    private func run(_ input: CitationLookup.Input) async {
        let collected = await ProjectSearchSources.collectOffMain(root: model.project.projectRoot, open: model.projectSearchOpenSources())
        guard !Task.isCancelled else { return }
        let sources = collected.sources
        var found = CitationAdd.targets(in: sources)
        found.files = found.files.filter { model.project.readOnlyNote(for: $0) == nil }
        targets = found
        target = found.preferred ?? ""
        taken = CitationAdd.takenKeys(in: sources)
        let existingEntries = CitationAdd.existingEntries(in: sources)
        let result: CitationLookup.Entry
        switch input {
        case .identifier(let id):
            if let duplicate = CitationAdd.duplicate(of: id, in: existingEntries) { showExisting(duplicate); return }
            let request = CitationLookup.request(for: id)
            requested.append(request.url)
            FlashTeXLog.write("add citation: GET \(request.url)")
            do {
                let reply = try await fetcher.fetch(request)
                guard !Task.isCancelled else { return }
                switch CitationLookup.entry(from: reply, for: id) {
                case .success(let e): result = e
                case .failure(let p): fail(p.message); return
                }
            } catch {
                guard !Task.isCancelled, let problem = Self.problem(error, service: request.service) else { return }
                fail(problem.message)
                return
            }
        case .bibtex(let text):
            switch CitationLookup.parse(bibtex: text) {
            case .success(let e): result = e
            case .failure(let p): fail(p.message); return
            }
        }
        if let duplicate = CitationAdd.duplicate(of: result, in: existingEntries) { showExisting(duplicate); return }
        entry = result
        let style = CitationAdd.keyStyle(of: CitationAdd.entryKeys(in: sources))
        if let own = result.key, CitationAdd.keyProblem(own, taken: taken) == nil {
            key = own
        } else {
            key = CitationAdd.makeKey(for: result, style: style, taken: taken)
        }
        indents = [:]
        for source in sources where found.files.contains(source.path) { indents[source.path] = CitationAdd.fieldIndent(of: source.text) }
        phase = .ready
        setStatus(readyNote(result))
    }

    private func readyNote(_ entry: CitationLookup.Entry) -> String {
        var parts: [String] = []
        if targets.files.isEmpty, let create = targets.toCreate {
            parts.append("Add creates \(create).")
            if !targets.toCreateIsDeclared { parts.append(CitationAdd.declarationAdvice(for: create)) }
        } else if !target.isEmpty, !targets.declared.contains(target) {
            parts.append(CitationAdd.declarationAdvice(for: target))
        }
        if !entry.leftOut.isEmpty { parts.append("Left out: " + entry.leftOut.joined(separator: ", ") + ".") }
        if !entry.neutralized.isEmpty {
            parts.append("Written as text, not run: " + entry.neutralized.map { "\\" + $0 }.joined(separator: ", ") + ".")
        }
        return parts.joined(separator: " ")
    }

    private func showExisting(_ hit: CitationAdd.Existing) {
        existing = hit
        phase = .existing
        setStatus("The project already has this work: \(hit.key) in \(hit.path). Cite Existing puts \\cite{\(hit.key)} at the caret; nothing is added.")
    }

    private func fail(_ message: String) {
        phase = .idle
        setStatus(message, problem: true)
        FlashTeXLog.write("add citation: " + message)
    }

    /// A failed request in words; nil when it was cancelled.
    static func problem(_ error: Error, service: String) -> CitationLookup.Problem? {
        if error is CancellationError { return nil }
        if let e = error as? CitationFetchError { return e == .insecure ? .insecure : .tooLarge }
        if let u = error as? URLError {
            switch u.code {
            case .cancelled: return nil
            case .notConnectedToInternet, .networkConnectionLost, .dataNotAllowed, .internationalRoamingOff: return .offline
            case .timedOut: return .timedOut(service)
            default: return .unreachable(service)
            }
        }
        return .unreachable(service)
    }

    // MARK: add

    /// Appends the entry to the chosen `.bib` (or creates the file), then
    /// puts the citation at the caret. A failure leaves the entry shown.
    func add() async {
        guard phase == .ready, let entry else { return }
        let newKey = key.trimmingCharacters(in: .whitespaces)
        if let why = CitationAdd.keyProblem(newKey, taken: taken) {
            setStatus("Refused: \(why).", problem: true)
            return
        }
        guard model.liveShare.canEdit else {
            setStatus("A Live Share viewer cannot add citations.", problem: true)
            return
        }
        phase = .adding
        defer { if phase == .adding { phase = .ready } }
        // Where the citation goes, as it is now (adding to a .bib may open it as a tab).
        let citeAt = (path: model.activePath, text: model.activeText, caret: model.caretUTF16)
        let bibtex = entry.bibtex(key: newKey, indent: indent)
        let path: String
        var created = false
        if targets.files.isEmpty {
            guard let create = targets.toCreate else { return }
            if let why = createBib(create, bibtex: bibtex) {
                setStatus("Not added: \(why).", problem: true)
                return
            }
            path = create
            created = true
        } else {
            path = target
            guard let current = currentText(of: path) else {
                setStatus("Not added: \(path) could not be read as UTF-8 text.", problem: true)
                return
            }
            guard let plan = CitationAdd.appendEdits(path: path, text: current, entry: bibtex) else { return }
            let outcome = await model.applyProjectEdits([plan], actionName: "Add Citation")
            guard outcome.changed == [path] else {
                setStatus("Not added: " + (outcome.skipped.isEmpty ? "\(path) was not changed" : outcome.skipped.joined(separator: "; ")) + ".", problem: true)
                return
            }
        }
        let cite = await insertCitation(newKey, at: citeAt)
        var summary = "\(created ? "Created \(path) with" : "Added") \(newKey)\(created ? "" : " to \(path)")\(cite)."
        if created, !targets.toCreateIsDeclared { summary += " " + CitationAdd.declarationAdvice(for: path) }
        added.append(summary)
        model.navigationNote = summary
        FlashTeXLog.write("add citation: " + summary)
        setStatus(summary)
        phase = .idle
        shown = false
    }

    /// Cites the key the project already has for this work.
    func citeExisting() async {
        guard phase == .existing, let hit = existing else { return }
        phase = .adding
        let cite = await insertCitation(hit.key, at: (model.activePath, model.activeText, model.caretUTF16))
        let summary = "\(hit.key) is already in \(hit.path); nothing was added\(cite)."
        added.append(summary)
        model.navigationNote = summary
        setStatus(summary)
        phase = .idle
        shown = false
    }

    /// `\cite{key}` at the caret of the document `at` names (or the key in
    /// the cite command the caret is in): what happened, as the end of a sentence.
    private func insertCitation(_ key: String, at: (path: String, text: String, caret: Int)) async -> String {
        let (path, text) = (at.path, at.text)
        if CitationKeys.isBibFile(path) { return "; the active document is a .bib, so no \\cite was inserted" }
        let insertion = CitationAdd.citeInsertion(key: key, in: text, caret: at.caret)
        guard let edit = insertion.edit else { return "; it is already cited where the caret is" }
        guard let plan = ProjectSearch.FileEdits.make(path: path, text: text, edits: [edit]) else { return "" }
        let outcome = await model.applyProjectEdits([plan], actionName: "Add Citation")
        guard outcome.changed == [path] else {
            return "; the citation was not inserted (" + (outcome.skipped.isEmpty ? "\(path) was not changed" : outcome.skipped.joined(separator: "; ")) + ")"
        }
        return insertion.intoExistingList ? " and added the key to the \\cite at the caret" : " and inserted \\cite{\(key)} at the caret"
    }

    /// The `.bib` as the app holds it: the open buffer, else the file.
    private func currentText(of path: String) -> String? {
        if let open = model.documents.first(where: { $0.path == path }) { return open.text }
        guard let root = model.project.projectRoot, case .file(let url) = ProjectDocuments.rootedFile(path, under: root),
              let data = try? Data(contentsOf: url) else { return nil }
        return String(exactUTF8: data)
    }

    /// Writes a new `.bib` holding the entry; never over an existing file.
    /// Nil when written, else why not.
    private func createBib(_ path: String, bibtex: String) -> String? {
        if model.liveShare.isActive || model.liveShare.guest != nil {
            return "a new file cannot be created during a Live Share session; create \(path) first, then add the entry"
        }
        guard let root = model.project.projectRoot else { return "save the document first: a new .bib needs a project folder" }
        guard case .file(let url) = ProjectDocuments.rootedFile(path, under: root) else { return "\(path) is not under the project folder" }
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data((bibtex + "\n").utf8).write(to: url, options: [.withoutOverwriting])
        } catch {
            return FileManager.default.fileExists(atPath: url.path) ? "\(path) already exists; look up again to add to it"
                : "\(path) could not be written: \(error.localizedDescription)"
        }
        return nil
    }
}

extension CitationLookup.Identifier {
    var isDOI: Bool { if case .doi = self { return true } else { return false } }
}

extension ShellModel {
    private static var addCitationKey = 0
    /// The Add Citation sheet's state (see `AddCitationState`).
    var addCitation: AddCitationState {
        if let existing = objc_getAssociatedObject(self, &Self.addCitationKey) as? AddCitationState { return existing }
        let state = AddCitationState(model: self)
        objc_setAssociatedObject(self, &Self.addCitationKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }
}

// MARK: - the sheet

/// The field (prefilled from the clipboard), what it was recognised as,
/// then the entry with its key and target file, and the buttons. Return
/// runs the default button: Look Up, then Add.
struct AddCitationSheet: View {
    @Environment(ShellModel.self) var model
    @FocusState private var focus: Field?
    static let identifier = "citation.add"

    enum Field: Hashable { case input, key }

    var body: some View {
        @Bindable var state = model.addCitation
        VStack(alignment: .leading, spacing: DS.Space.m) {
            Text("Add Citation").font(.title2.bold())
            TextField("DOI, arXiv identifier or link, or a BibTeX entry", text: $state.input, axis: .vertical)
                .lineLimit(1...6)
                .textFieldStyle(.roundedBorder)
                .font(DS.Fonts.mono)
                .focused($focus, equals: .input)
                .accessibilityLabel("DOI, arXiv identifier or link, or BibTeX entry")
                .accessibilityIdentifier(Self.identifier + ".input")
                .onSubmit { Task { await state.primary() } }
                .onChange(of: state.input) { _, _ in state.inputChanged() }
            Text(state.inputHint)
                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            if let preview = state.preview {
                HStack(spacing: DS.Space.m) {
                    Text("Key").accessibilityHidden(true)
                    TextField("Citation key", text: $state.key)
                        .textFieldStyle(.roundedBorder).font(DS.Fonts.mono)
                        .focused($focus, equals: .key)
                        .accessibilityLabel("Citation key")
                        .accessibilityIdentifier(Self.identifier + ".key")
                        .onSubmit { Task { await state.primary() } }
                }
                if let issue = state.keyIssue {
                    Text(issue).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.severityWarning)
                }
                ScrollView {
                    Text(preview)
                        .font(DS.Fonts.monoSecondary)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(DS.Space.s)
                }
                .frame(minHeight: DS.Layout.diagnosticsListMinHeight, maxHeight: DS.Layout.sheetListMaxHeight)
                .background(RoundedRectangle(cornerRadius: DS.Radius.control).fill(.quaternary))
                .accessibilityElement(children: .combine)
                .accessibilityLabel("BibTeX to add: \(preview)")
                .accessibilityIdentifier(Self.identifier + ".preview")
                targetRow(state)
            }
            if !state.status.isEmpty {
                Text(state.status)
                    .font(DS.Fonts.secondary)
                    .foregroundStyle(state.statusIsProblem ? DS.Colors.severityWarning : DS.Colors.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier(Self.identifier + ".status")
            }
            HStack {
                if state.phase == .lookingUp {
                    ProgressView().controlSize(.small).accessibilityLabel("Looking up")
                    Button("Stop") { state.cancelLookUp() }
                        .accessibilityLabel("Stop the lookup")
                }
                Spacer()
                Button("Cancel") { state.close() }.keyboardShortcut(.cancelAction)
                Button(state.primaryTitle) { Task { await state.primary() } }
                    .keyboardShortcut(.defaultAction)
                    .disabled(!state.primaryEnabled)
                    .accessibilityIdentifier(Self.identifier + ".primary")
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.citationWindowMinWidth)
        .onAppear { focus = .input }
        .onDisappear { state.cancelLookUp() }
        .accessibilityIdentifier(Self.identifier)
    }

    @ViewBuilder
    private func targetRow(_ state: AddCitationState) -> some View {
        @Bindable var bound = state
        if state.targets.files.count > 1 {
            Picker("Add to", selection: $bound.target) {
                ForEach(state.targets.files, id: \.self) { Text($0).tag($0) }
            }
            .accessibilityLabel("Bibliography file to add to")
            .accessibilityIdentifier(Self.identifier + ".target")
        } else if let only = state.targets.files.first {
            Text("Adds to \(only)").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
        } else if let create = state.targets.toCreate {
            Text("No .bib in the project: Add creates \(create).").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
        }
    }
}
