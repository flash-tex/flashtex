import Foundation
import FlashTeXDisplayListV3
import FlashTeXProtocol

/// Makes the Problems panel's model from a compile's DIAGs and the tools'
/// DIAGNOSTICs (APP-MAIN-THREAD): the rows (`EngineV3Session.problems`),
/// then their groups and counts (`ProblemsModel`).
///
/// Typing in Infinite Descent ×2 (1,152 pages, thousands of box warnings)
/// answers each key with a compile, and making its rows cost the main thread
/// ~25 ms at every DONE. Here they are made on `queue` from inputs the main
/// thread copied at the DONE (value types: the compile's texts, the editor's
/// texts, the copy's roots), and the main thread only assigns the result.
///
/// A small job (a short document's few rows) runs where it is issued, when
/// no job is on the queue: the hop would cost more than the work, and the
/// rows are then published with the DONE as before. Jobs run in the order
/// issued, so the rows of a later DONE never give way to an earlier one's.
final class EngineV3ProblemsPipeline: @unchecked Sendable {
    nonisolated static let queue = DispatchQueue(label: "flashtex.engine-v3.problems", qos: .userInitiated)

    /// A DONE's rows to make: its DIAGs (diag-v1) or, without them, its DIAGNOSTIC messages.
    struct TeXInput {
        var diags: [DL3Diag]
        var diagnostics: [DL3JSON]
        /// The texts the compile read (`textsCompiled`).
        var texts: [String: String]
        /// The editor's texts by path, for a file the compile's texts lack.
        var documents: [String: String]
        var roots: [String]
        var mode: EngineV3ErrorPolicy.Mode
        var engine: String
    }

    struct Job {
        /// A DONE's rows; nil keeps the last DONE's (a tool finished).
        var tex: TeXInput?
        /// Drop the last DONE's rows first (another project, the session stopped).
        var clearTeX: Bool
        /// The tool cycle's DIAGNOSTICs (bibtex, biber, makeindex).
        var tools: [DL3JSON]
        /// An untrusted project's refused reads (`EngineV3Session.blockedReadProblems`), listed first.
        var blocked: [RuntimeV1.Diagnostic] = []
        var documents: [String: String]
        var roots: [String]
        /// The texts of the compile the rows are of (`ShellModel.compiledDocuments`): their line labels.
        var texts: [String: String]
        /// The listing's paths, which the groups are sorted by.
        var documentOrder: [String]
        /// The DONE's outcome, shown with its rows (nil: not a DONE's job).
        var status: RuntimeV1.Status? = nil
        /// Once published: VoiceOver says the counts; the package scan runs (a DONE's).
        var announce = false
        var scanPackages = false

        /// This job and a later one, as one: the later one's inputs, the
        /// last DONE's rows of either, and what either waits to do once published.
        func merged(with later: Job) -> Job {
            var m = later
            // The later DONE's rows replace this one's; a later clear drops them.
            if later.tex == nil, !later.clearTeX { m.tex = tex }
            m.clearTeX = clearTeX || later.clearTeX
            m.status = later.status ?? status
            m.announce = announce || later.announce
            m.scanPackages = scanPackages || later.scanPackages
            return m
        }

        /// Whether the job is cheap enough to run where it is issued (about a
        /// millisecond): few rows, little text to search, no file to read.
        /// Each macro in a row's trace is a search of the texts for its
        /// definition (`EngineV3DiagPresent.definition`), so they count: two
        /// dozen rows in a 57 KB chapter took 20 to 70 ms of the main thread
        /// at every DONE, and the next key waited for them.
        var isSmall: Bool {
            let rows = (tex.map { $0.diags.count + $0.diagnostics.count } ?? 0) + tools.count
            guard rows <= Self.smallRows else { return false }
            guard let tex, rows > 0 else { return true }
            let bytes = tex.texts.values.reduce(0) { $0 + $1.utf8.count }
            // (an error's place is looked for in its file's text, `EngineV3Mistake`; one that names no file, in the chapters')
            guard !tex.diags.contains(where: { EngineV3Mistake.readsChapters($0.code) }) else { return false }
            let searches = tex.diags.reduce(1) { $0 + $1.trace.filter { $0.kind == "macro" }.count + ($1.severity == "error" ? 1 : 0) }
            guard bytes * searches <= Self.smallSearchBytes else { return false }
            // A row in a file no tab has open reads it from the copy (`EngineV3CopyTexts`).
            return Set(tex.diags.compactMap(\.file)).allSatisfy { file in
                let path = EngineV3Session.relativeToCopy(file, roots: tex.roots)
                return path.hasPrefix("/") || tex.texts[path] != nil || tex.documents[path] != nil
            }
        }
        static let smallRows = 64
        /// The texts' size times the searches of them.
        static let smallSearchBytes = 256 * 1024
    }

    private let lock = NSLock()
    /// The last DONE's rows (`Job.tex` nil keeps them).
    private var texRows: [RuntimeV1.Diagnostic] = []
    /// The last model made: returned again when a job's rows are the same,
    /// so the main thread sees the same object and publishes nothing.
    private var last = ProblemsModel.empty

    /// Jobs run on the main thread and off it (tests: a long book's are off it).
    var runs: (onMain: Int, offMain: Int) { lock.lock(); defer { lock.unlock() }; return counted }
    private var counted = (onMain: 0, offMain: 0)

    /// Makes the job's model (any thread; jobs are run one at a time, in order).
    func run(_ job: Job) -> ProblemsModel {
        let main = Thread.isMainThread
        lock.lock(); if main { counted.onMain += 1 } else { counted.offMain += 1 }; lock.unlock()
        var tex: [RuntimeV1.Diagnostic]?
        let copy = EngineV3CopyTexts(roots: job.tex?.roots ?? job.roots)
        if let t = job.tex {
            tex = t.diags.isEmpty
                ? EngineV3Session.problems(t.diagnostics, documents: t.documents, roots: t.roots, texts: t.texts, mode: t.mode, engine: t.engine,
                                           copyTexts: copy)
                : EngineV3Session.problems(diags: t.diags, documents: t.documents, roots: t.roots, texts: t.texts, mode: t.mode, engine: t.engine,
                                           copyTexts: copy)
        }
        let tools = job.tools.isEmpty ? [] : EngineV3Session.problems(job.tools, documents: job.documents, roots: job.roots)
            .map { EngineV3Explain.placingToolRow($0, texts: job.texts) }
        lock.lock()
        if job.clearTeX { texRows = [] }
        if let tex { texRows = tex }
        let rows = job.blocked + texRows + tools
        let previous = last
        lock.unlock()
        // A row in a file no tab has open (#2819) is labelled by its line in
        // the copy's text, as the row was mapped: "ch3.tex line 52", not
        // "ch3.tex bytes 6947..<6960".
        var unopened: [String: String] = [:]
        for path in Set(rows.compactMap { $0.source?.path }) where job.texts[path] == nil {
            if let text = copy.text(path) { unopened[path] = text }
        }
        if previous.diagnostics == rows, previous.documentOrder == job.documentOrder, previous.texts == job.texts,
           previous.unopenedTexts == unopened { return previous }
        let made = ProblemsModel(diagnostics: rows, texts: job.texts, documentOrder: job.documentOrder, unopenedTexts: unopened, last: previous)
        lock.lock(); last = made; lock.unlock()
        return made
    }
}
