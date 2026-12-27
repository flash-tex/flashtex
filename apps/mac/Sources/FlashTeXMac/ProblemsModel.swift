import Foundation
import FlashTeXProtocol

/// The Problems of one compile result, finished (APP-MAIN-THREAD): its
/// rows and everything the Problems panel, the status bar and VoiceOver
/// derive from them, made once where the rows are made (off the main
/// thread for a long document, `EngineV3ProblemsPipeline`).
///
/// Immutable: the main thread publishes a new one as one assignment and
/// tells two apart by identity (`===`), never by comparing thousands of rows.
/// A long book's compile reply cost the main thread ~25 ms of row
/// conversion, grouping and counting at every DONE while the author typed.
final class ProblemsModel: @unchecked Sendable {
    /// The rows, TeX's then the tools' (what `ShellModel.displayedDiagnostics` returns).
    let diagnostics: [RuntimeV1.Diagnostic]
    /// The texts the rows' byte offsets are in (the compile's).
    let texts: [String: String]
    /// The texts of the files rows are in that no tab has open, as the
    /// compile read them (the project copy): their rows' line labels.
    let unopenedTexts: [String: String]
    /// The rows' line labels: an index of each text a row is in.
    let lines: EditorDiagnostics.Lines
    /// The listing order the groups were sorted by (`EditorDiagnostics.groups`).
    let documentOrder: [String]
    /// Every group, errors first, then warnings, then FlashTeX gaps.
    let groups: [EditorDiagnostics.Group]
    /// `groups` of each severity, in that order (the panel's severity filter).
    let errorGroups: [EditorDiagnostics.Group]
    let warningGroups: [EditorDiagnostics.Group]
    /// Errors and warnings that are not gaps, and the gaps (`EditorDiagnostics.counts`).
    let counts: (errors: Int, warnings: Int, gaps: Int)
    /// "3 errors, 1 warning" (`EditorDiagnostics.spokenSummary`).
    let spokenSummary: String
    /// Whether any row has a mechanical fix (the caret's Tab fix looks no further otherwise).
    let hasFixes: Bool
    /// Whether any row is an error (the editor marks' result status).
    let hasErrors: Bool
    /// The error to name when one is named, an index into `diagnostics`:
    /// the first. Under best effort only what stopped the run is an error.
    let mainError: Int?
    /// The first error TeX went on after: what a compile that failed names
    /// when nothing in it is an error (its errors left no page).
    let firstRecovered: Int?
    /// The packages and classes the rows say were not found (`ProjectPackagesState.unresolvedNames`).
    let unresolvedPackages: [String]
    /// The files the rows are in.
    let paths: Set<String>
    /// Two models with the same `look` list the same rows with the same words
    /// and line numbers: at most their byte offsets differ, as they do after
    /// every key typed. The list on screen then stays as it is.
    let look: Look
    final class Look: Sendable {}
    /// A group's place in `groups` by its id.
    private let positions: [String: Int]

    /// `last`: the model before this one, whose `look` this one takes when its rows look the same.
    init(diagnostics: [RuntimeV1.Diagnostic], texts: [String: String], documentOrder: [String],
         unopenedTexts: [String: String] = [:], last: ProblemsModel? = nil) {
        self.diagnostics = diagnostics
        self.texts = texts
        self.unopenedTexts = unopenedTexts
        self.documentOrder = documentOrder
        let paths = Set(diagnostics.compactMap { $0.source?.path })
        self.paths = paths
        let lines = EditorDiagnostics.Lines(indexing: texts.merging(unopenedTexts) { open, _ in open }, paths: paths)
        self.lines = lines
        let groups = EditorDiagnostics.groups(of: diagnostics, documentOrder: documentOrder)
        self.groups = groups
        errorGroups = groups.filter { $0.severity == .error }
        warningGroups = groups.filter { $0.severity == .warning }
        let counts = EditorDiagnostics.counts(diagnostics)
        self.counts = counts
        spokenSummary = EditorDiagnostics.spokenSummary(counts)
        hasFixes = diagnostics.contains { $0.help?.replacement != nil || $0.suggestion != nil }
        mainError = diagnostics.firstIndex { $0.severity == .error }
        hasErrors = mainError != nil
        firstRecovered = hasErrors ? nil : diagnostics.firstIndex { EngineV3ErrorPolicy.isRecovered(message: $0.message) }
        unresolvedPackages = ProjectPackagesState.unresolvedNames(in: diagnostics)
        positions = Dictionary(groups.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { a, _ in a })
        let same = last.map { last in
            last.groups == groups && last.diagnostics.elementsEqual(diagnostics) { Self.looksSame($0, in: last.lines, $1, in: lines) }
        }
        look = same == true ? last!.look : Look()
    }

    /// Whether a row shows the same for `a` as for `b`.
    private static func looksSame(_ a: RuntimeV1.Diagnostic, in aLines: EditorDiagnostics.Lines,
                                  _ b: RuntimeV1.Diagnostic, in bLines: EditorDiagnostics.Lines) -> Bool {
        func sameLine(_ a: RuntimeV1.SourceRange, _ b: RuntimeV1.SourceRange) -> Bool {
            let line = aLines.line(ofByte: a.startByte, in: a.path)
            // (without a line the row names the bytes)
            return a.path == b.path && line == bLines.line(ofByte: b.startByte, in: b.path) && (line != nil || a == b)
        }
        switch (a.source, b.source) {
        case (nil, nil): break
        case (let x?, let y?): guard sameLine(x, y) else { return false }
        default: return false
        }
        // The offsets of its labels and its fix are read from the latest model (`current`).
        func words(_ d: RuntimeV1.Diagnostic) -> RuntimeV1.Diagnostic {
            var d = d
            d.source = nil
            d.labels = d.labels?.map { .init(source: .init(path: $0.source.path, startByte: 0, endByte: 0), text: $0.text, primary: $0.primary) }
            d.help?.replacement?.startByte = 0
            d.help?.replacement?.endByte = 0
            return d
        }
        return words(a) == words(b)
    }

    /// Occurrence `k` of `group`, a row of `shown`, as this model has it;
    /// nil when this model's rows do not look like `shown`'s.
    func current(_ k: Int, of group: EditorDiagnostics.Group, in shown: ProblemsModel) -> RuntimeV1.Diagnostic? {
        look === shown.look ? diagnostics[group.occurrences[k]] : nil
    }

    static let empty = ProblemsModel(diagnostics: [], texts: [:], documentOrder: [])

    /// The groups the panel lists under a severity filter (nil: all).
    func groups(_ severity: RuntimeV1.Severity?) -> [EditorDiagnostics.Group] {
        switch severity {
        case nil: return groups
        case .error?: return errorGroups
        case .warning?: return warningGroups
        }
    }

    /// What the panel says when its severity filter hides every row, nil when it hides none or some.
    func emptyFilterText(_ severity: RuntimeV1.Severity?) -> (title: String, detail: String)? {
        guard let severity, !diagnostics.isEmpty, groups(severity).isEmpty else { return nil }
        let n = diagnostics.count, hidden = severity == .error ? "warning" : "error"
        return (severity == .error ? "No errors" : "No warnings", "\(n) \(hidden)\(n == 1 ? " is" : "s are") hidden by the filter.")
    }

    /// The group with `id`, nil when this result has none.
    func group(id: String?) -> EditorDiagnostics.Group? {
        guard let id, let i = positions[id] else { return nil }
        return groups[i]
    }

    /// The text the byte offsets of the rows in `path` are in: the one their
    /// compile read, open in a tab or not. nil when it is not known.
    func text(of path: String) -> String? { texts[path] ?? unopenedTexts[path] }

    /// Where occurrence `k` of `group`, a row of `shown`, is in this model:
    /// its place in this model's group of the same id, or nil when this
    /// result no longer has that problem at that text.
    ///
    /// Two results number their rows and offsets apart (each is its own
    /// compile's), so an index of one never names a row of the other: the
    /// occurrence is the one with the same severity, code and message over
    /// the same text, its range carried across the edit between the two
    /// compiles. A range the edit touched is another text, so not found.
    func occurrence(_ k: Int, of group: EditorDiagnostics.Group, from shown: ProblemsModel) -> Int? {
        carrying(from: shown).occurrence(k, of: group)
    }

    /// `occurrence(_:of:from:)` for several rows of `shown`: the edit in each file is found once.
    func carrying(from shown: ProblemsModel) -> Carrier { Carrier(old: shown, new: self) }

    final class Carrier {
        private let old: ProblemsModel, new: ProblemsModel
        private var regions: [String: SourceMapping.ChangedRegion?] = [:]

        fileprivate init(old: ProblemsModel, new: ProblemsModel) { self.old = old; self.new = new }

        func occurrence(_ k: Int, of group: EditorDiagnostics.Group) -> Int? {
            guard group.occurrences.indices.contains(k) else { return nil }
            guard let now = new.group(id: group.id) else { return nil }
            // (the same rows on the same lines, moved by an edit: the same places)
            if old.look === new.look { return now.occurrences.indices.contains(k) ? k : nil }
            guard old.diagnostics.indices.contains(group.occurrences[k]) else { return nil }
            let was = old.diagnostics[group.occurrences[k]].source
            var target = was // an unsourced row stays one
            if let was {
                guard let moved = carried(was) else { return nil }
                target = moved
            }
            let places = now.occurrences.indices.filter { new.diagnostics[now.occurrences[$0]].source == target }
            // The same message twice over one text: the first stays the first.
            let ordinal = group.occurrences[..<k].count { old.diagnostics.indices.contains($0) && old.diagnostics[$0].source == was }
            return places.isEmpty ? nil : places[min(ordinal, places.count - 1)]
        }

        /// `source` in the new result's text; nil when the edit touched it.
        private func carried(_ source: RuntimeV1.SourceRange) -> RuntimeV1.SourceRange? {
            guard let region = region(source.path) else { return source }
            switch SourceMapping.rebase(start: source.startByte, end: source.endByte, across: region) {
            case .unchanged: return source
            case .rebased(let start, let end): return .init(path: source.path, startByte: start, endByte: end)
            case .overlapsEdit: return nil
            }
        }

        /// The edit between the two results' texts of `path`; nil when they
        /// are the same (or one is not known: only the same range matches).
        private func region(_ path: String) -> SourceMapping.ChangedRegion? {
            if let found = regions[path] { return found }
            var region: SourceMapping.ChangedRegion?
            if let a = old.text(of: path), let b = new.text(of: path), !a.sameBytes(as: b) {
                region = SourceMapping.changedRegion(from: a, to: b)
            }
            regions[path] = .some(region)
            return region
        }
    }

    /// The line labels over `texts`: this model's own when they are its
    /// texts (a compile's rows and texts arrive together), else an index made
    /// here (the texts came after the rows: a fixture, a document opened).
    func lines(over texts: [String: String]) -> EditorDiagnostics.Lines {
        texts == self.texts ? lines : EditorDiagnostics.Lines(indexing: texts.merging(unopenedTexts) { open, _ in open }, paths: paths)
    }
}

/// What the app says about the last compile: its counts, whether it worked
/// and the error to go to. The one source for the Problems panel, the status
/// bar and the preview (`ShellModel.compileSummary`), so no two of them can
/// disagree.
struct CompileSummary: Equatable {
    enum State: Equatable {
        /// Nothing is compiling and nothing has been.
        case notCompiled
        /// The first compile has not finished: nothing is known yet. A later
        /// compile keeps the last result's state until it has its own.
        case compiling
        case succeeded
        /// TeX stopped and wrote no PDF.
        case failed
    }
    /// Where `mainError` is.
    struct Place: Equatable {
        var message: String
        /// nil when TeX named no place in the project.
        var path: String?
        var line: Int?
    }

    var state: State
    var errors = 0, warnings = 0, gaps = 0
    /// The document compiled ("main.tex").
    var mainFile: String
    /// Pages are on screen: a failed compile's are the ones before it.
    var hasPages: Bool
    /// The error that stopped the compile; `ShellModel.goToMainError` goes to it.
    var mainError: Place?

    /// The compile's state in a few words; nil when it worked.
    var line: String? {
        switch state {
        case .notCompiled: return "Not compiled yet"
        case .compiling: return "Compiling\u{2026}"
        case .succeeded: return nil
        case .failed: return "Couldn\u{2019}t typeset \(mainFile)." + (hasPages ? " The preview shows the last good pages." : "")
        }
    }
}

extension ShellModel {
    /// The last compile, for everything that says how it went. Its parts are
    /// change-only, so a view that reads it is not drawn again by typing.
    var compileSummary: CompileSummary {
        let problems = problems
        let state: CompileSummary.State
        switch resultStatus {
        case .failed: state = .failed
        case .some: state = .succeeded
        case nil: state = chrome.compiling ? .compiling : .notCompiled
        }
        let error = (problems.mainError ?? (state == .failed ? problems.firstRecovered : nil)).map { problems.diagnostics[$0] }
        return CompileSummary(state: state, errors: problems.counts.errors, warnings: problems.counts.warnings, gaps: problems.counts.gaps,
                              mainFile: (chrome.entryPath as NSString).lastPathComponent, hasPages: chrome.hasResult,
                              mainError: error.map { d in
                                  .init(message: d.message, path: d.source?.path,
                                        line: d.source.flatMap { problemsLines.line(ofByte: $0.startByte, in: $0.path) })
                              })
    }
}
