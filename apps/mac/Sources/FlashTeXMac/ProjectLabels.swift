import Foundation

/// The `\label`s of a project's other files, for `\ref{`/`\cref{` completion
/// (#2693). The compile-result metadata carries no labels and the project
/// index that would have is not wired, so labels came only from the file
/// being edited: in a multi-file book almost every reference target was
/// missing. Read by the completion job off-main, and only when the caret is
/// in a reference argument.
enum ProjectLabels {
    struct Sources: Equatable, Sendable {
        /// The saved project's directory; nil (an unsaved buffer) reads nothing from disk.
        var projectRoot: URL? = nil
        /// The project's files in `\input`/`\include` order, the entry first
        /// (`ShellChrome.closure`), project-relative.
        var paths: [String] = []
        /// The open documents other than the edited one: read from their
        /// buffers, which may be ahead of the disk.
        var documents: [Document] = []
        /// The edited document's path: its labels come from its own buffer.
        var activePath: String = ""

        struct Document: Equatable, Sendable {
            var path: String
            var text: String
        }
    }

    struct Label: Equatable, Sendable {
        var name: String
        var path: String
    }

    /// Every label of the project's other files, in project order, each with
    /// the file it is in. Open buffers win over the disk; an unreadable file
    /// (gone, outside the root) is skipped.
    static func labels(for sources: Sources, cancelled: () -> Bool = { false }) -> [Label] {
        let open = Dictionary(sources.documents.map { ($0.path, $0.text) }, uniquingKeysWith: { first, _ in first })
        var seenPaths: Set<String> = [sources.activePath]
        var out: [Label] = []
        func scan(_ path: String, _ text: String) {
            out += Completion.labels(in: text).map { Label(name: $0, path: path) }
        }
        for path in sources.paths where seenPaths.insert(path).inserted {
            if cancelled() { return out }
            if let text = open[path] { scan(path, text); continue }
            guard let root = sources.projectRoot, case .file(let url) = ProjectDocuments.rootedFile(path, under: root),
                  let data = try? Data(contentsOf: url) else { continue }
            scan(path, String(decoding: data, as: UTF8.self))
        }
        // Open documents outside the include tree (a file opened on its own).
        for doc in sources.documents where seenPaths.insert(doc.path).inserted { scan(doc.path, doc.text) }
        return out
    }
}
