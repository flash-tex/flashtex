import Foundation

/// The files of the `\input`/`\include` tree that are not open (#2741): Go
/// to Definition, a reference jump, the hover, Go to Symbol and the command
/// palette look in them after the open documents. A macro in a preamble
/// split into `macros.tex` (the usual layout of a book or thesis) or a label
/// in an unopened chapter was not found when only the tabs were searched.
///
/// The review of #2749: every lookup walked the tree (`discoverClosure`,
/// which reads every unopened file) and read each file again, on the main
/// thread. Now the tree's paths are the chrome's closure, which is made off
/// the main thread (`ShellChrome.discoverClosureOffMain`), and the texts are
/// cached by stat (`UnopenedTreeCache`): a warm lookup costs one stat per
/// file. A direct walk is made only while no closure was made for the
/// project yet, and never on the main thread for the hover.
extension ShellModel {
    /// What a lookup of the unopened files reads, copied on the main actor
    /// (Sendable: it goes to the background fills).
    struct UnopenedTreeRequest: @unchecked Sendable {
        var root: URL
        /// The project (`ProjectDocuments.closureKey`).
        var key: String
        /// The chrome's closure paths when one was made for this project;
        /// nil: none yet, `inputs` is walked instead.
        var paths: [String]?
        var inputs: ProjectDocuments.DiscoveryInputs?
        var open: Set<String>
    }

    /// The project's key now; nil for an unsaved buffer (no root, no tree).
    func unopenedTreeKey() -> String? {
        guard let root = project.projectRoot else { return nil }
        return ProjectDocuments.closureKey(root: root, entryPath: project.entryPath)
    }

    /// The request for the project now. `walkInputs` false: no closure
    /// inputs are copied when the chrome has no closure for the project.
    func unopenedTreeRequest(walkInputs: Bool = true) -> UnopenedTreeRequest? {
        guard let root = project.projectRoot else { return nil }
        let key: String = ProjectDocuments.closureKey(root: root, entryPath: project.entryPath)
        let open: Set<String> = Set(documents.map(\.path))
        if chrome.closureKey == key {
            return UnopenedTreeRequest(root: root, key: key, paths: chrome.closure.paths, inputs: nil, open: open)
        }
        let inputs: ProjectDocuments.DiscoveryInputs? = walkInputs ? project.closureInputs() : nil
        return UnopenedTreeRequest(root: root, key: key, paths: nil, inputs: inputs, open: open)
    }

    /// The lookup itself, on any thread: the tree's paths (the closure, or a
    /// walk of the inputs), then the cache.
    nonisolated static func lookUpUnopenedTree(_ request: UnopenedTreeRequest, cache: UnopenedTreeCache,
                                               coldReads: Bool) -> UnopenedTreeCache.Lookup {
        let paths: [String]
        if let known = request.paths {
            paths = known
        } else if let inputs = request.inputs {
            paths = ProjectDocuments.discoverClosure(inputs).paths
        } else {
            paths = []
        }
        return cache.documents(paths: paths, root: request.root, key: request.key, open: request.open, coldReads: coldReads)
    }

    /// The include tree's unopened files and their texts, in the tree's
    /// order, on the main actor. `coldReads` (a jump the user asked for):
    /// a file not cached yet is read here, and without a closure for the
    /// project the tree is walked here; warm, one stat per file. Without
    /// `coldReads` (the hover): only what the cache holds, checked by stat;
    /// what is missing is filled in the background for the next lookup, and
    /// nothing is walked or read here.
    func unopenedTreeDocuments(coldReads: Bool = true) -> [(path: String, text: String)] {
        guard let request = unopenedTreeRequest(walkInputs: coldReads) else { return [] }
        if !coldReads, request.paths == nil {
            // No closure for the project yet (it is being made off the main
            // thread): the first such lookup fills the cache in the background.
            if !unopenedTree.holds(key: request.key) { fillUnopenedTreeInBackground() }
            return unopenedTree.cachedDocuments(key: request.key, open: request.open).map { ($0.path, $0.text) }
        }
        let lookup: UnopenedTreeCache.Lookup = Self.lookUpUnopenedTree(request, cache: unopenedTree, coldReads: coldReads)
        if lookup.missed > 0 { fillUnopenedTreeInBackground() }
        return lookup.documents.map { ($0.path, $0.text) }
    }

    /// The include tree's unopened files, with the walk (when no closure was
    /// made yet), the stats and the reads off the main actor. Empty when the
    /// project changed meanwhile.
    func unopenedTreeDocumentsOffMain() async -> [UnopenedTreeCache.Document] {
        guard let request = unopenedTreeRequest() else { return [] }
        let cache: UnopenedTreeCache = unopenedTree
        let lookup: UnopenedTreeCache.Lookup = await Task.detached(priority: .userInitiated) { () -> UnopenedTreeCache.Lookup in
            ShellModel.lookUpUnopenedTree(request, cache: cache, coldReads: true)
        }.value
        guard unopenedTreeKey() == request.key else { return [] } // another project since: dropped
        return lookup.documents
    }

    /// Fills the cache in the background (one fill at a time), for the
    /// hover's next lookup and after the tree changed.
    func fillUnopenedTreeInBackground() {
        guard unopenedTreeKey() != nil, unopenedTree.beginFill() else { return }
        let cache: UnopenedTreeCache = unopenedTree
        Task { @MainActor [weak self] in
            defer { cache.endFill() }
            guard let self else { return }
            _ = await self.unopenedTreeDocumentsOffMain()
        }
    }

    /// After the chrome made a new closure: a cache in use for this project
    /// is brought up to date in the background (files that joined the tree
    /// read, those that left it dropped), so the next jump finds it warm. A
    /// project whose lookups were never used is not read.
    func keepUnopenedTreeWarm() {
        guard let key = chrome.closureKey, key == unopenedTreeKey(), unopenedTree.holds(key: key),
              !unopenedTree.isCurrent(key: key, paths: chrome.closure.paths) else { return }
        fillUnopenedTreeInBackground()
    }
}
