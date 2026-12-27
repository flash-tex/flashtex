import Foundation
import ObjectiveC
import Observation

/// The files in the project's folder, for the Project tree to show those the
/// document does not use too. Listed off the main thread when the project
/// opens and when files come or go; typing and saving never list anything.
@MainActor
@Observable
final class ProjectFolderFiles {
    /// Rows for every file, in Finder's order, made with the listing: with
    /// thousands of files that is not work for a tab switch.
    private(set) var items: [ProjectFileTree.Item] = []
    /// The folder holds more files than `limit`.
    private(set) var incomplete = false
    /// The figures the last compile drew (`ProjectDocuments.watchGraphics`).
    private(set) var figuresUsed: Set<String> = []

    nonisolated static let idPrefix = "file:"
    nonisolated static let limit = ProjectSearchSources.maxFiles

    @ObservationIgnored private var root: URL?
    @ObservationIgnored private var watcher: EngineV3ProjectWatcher?
    @ObservationIgnored private var listing: Task<Void, Never>?
    /// Paths that changed since the listing under way began.
    @ObservationIgnored private var changed: Set<String>?
    /// Listings made (tests).
    @ObservationIgnored private(set) var listings = 0

    func use(_ figures: Set<String>) { if figuresUsed != figures { figuresUsed = figures } }

    /// Follows `folder` (nil: no project folder yet).
    func follow(_ folder: URL?) {
        guard folder != root else { return }
        root = folder
        listing?.cancel()
        listing = nil
        changed = nil
        items = []
        incomplete = false
        watcher = folder.flatMap { root in
            EngineV3ProjectWatcher(root: root, latency: 0.5) { [weak self] paths in
                MainActor.assumeIsolated { self?.filesChanged(paths) }
            }
        }
        if folder != nil { list(after: nil) }
    }

    private func filesChanged(_ paths: [String]) {
        if listing != nil { changed = (changed ?? []).union(paths) } else { list(after: Set(paths)) }
    }

    /// Lists the folder again unless every path of `changed` is as listed
    /// (a save replaces a file, which is no news here).
    private func list(after changed: Set<String>?) {
        guard let root else { return }
        let known = Set(items.map(\.path))
        listing = Task { [weak self] in
            let found = await Task.detached(priority: .utility) { () -> (items: [ProjectFileTree.Item], incomplete: Bool)? in
                if let changed, !Self.isNews(changed, known: known, root: root) { return nil }
                return Self.list(root)
            }.value
            guard let self, !Task.isCancelled else { return }
            if let found {
                listings += 1
                if items != found.items { items = found.items }
                if incomplete != found.incomplete { incomplete = found.incomplete }
            }
            listing = nil
            if let more = self.changed { self.changed = nil; list(after: more) }
        }
    }

    /// Waits for the listing under way (tests).
    func settled() async { while let listing { await listing.value } }

    nonisolated static func isNews(_ paths: Set<String>, known: Set<String>, root: URL) -> Bool {
        let base = root.standardizedFileURL.resolvingSymlinksInPath().path + "/"
        return paths.contains { path in
            guard path.hasPrefix(base) else { return true }
            let rel = String(path.dropFirst(base.count))
            if known.contains(rel) { return !FileManager.default.fileExists(atPath: path) }
            var folder: ObjCBool = false
            let exists = FileManager.default.fileExists(atPath: path, isDirectory: &folder)
            return !exists ? known.contains { $0.hasPrefix(rel + "/") } : folder.boolValue || isShown(rel)
        }
    }

    /// Everything but what a compile leaves behind.
    nonisolated static func isShown(_ path: String) -> Bool { FileTypeStyle.of(path: path) != .generated }

    /// Every file under `root`, at most `limit`: not hidden ones, nor inside
    /// packages or build folders, nor what a compile leaves behind.
    nonisolated static func list(_ root: URL) -> (items: [ProjectFileTree.Item], incomplete: Bool) {
        let base = root.standardizedFileURL.resolvingSymlinksInPath()
        guard let files = FileManager.default.enumerator(at: base, includingPropertiesForKeys: [.isDirectoryKey],
                                                         options: [.skipsHiddenFiles, .skipsPackageDescendants]) else { return ([], false) }
        var found: [String] = []
        let prefix = base.path + "/"
        for case let url as URL in files {
            let path = url.standardizedFileURL.path
            guard path.hasPrefix(prefix) else { continue }
            let rel = String(path.dropFirst(prefix.count))
            if (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true {
                if ProjectSearchSources.skippedTopFolders.contains(rel) { files.skipDescendants() }
                continue
            }
            guard isShown(rel) else { continue }
            if found.count == limit { return (rows(found), true) }
            found.append(rel)
        }
        return (rows(found), false)
    }

    private nonisolated static func rows(_ paths: [String]) -> [ProjectFileTree.Item] {
        // By name: each folder's files then arrive at the tree in its order.
        paths.map { ($0, ($0 as NSString).lastPathComponent) }.sorted { ProjectFileTree.precedes($0.1, $1.1) }.map { path, _ in
            let style = FileTypeStyle.of(path: path), elsewhere = opensElsewhere(path)
            let open = elsewhere ? "double-click to open it in its own app" : "click to open"
            return .init(path: path, row: SidebarTree.Row(
                id: idPrefix + path, icon: style.systemImage, iconColor: style.nsColor, title: path, dimmed: true,
                tooltip: "Not used by the document — \(open)", accessibilityLabel: "\(path), not used by the document",
                selectionActivates: false, needsDoubleClick: elsewhere))
        }
    }

    /// Figures and PDFs are not text: the editor cannot show them.
    nonisolated static func opensElsewhere(_ path: String) -> Bool {
        switch FileTypeStyle.of(path: path) {
        case .image, .pdf: true
        default: false
        }
    }
}

extension ShellModel {
    private static var folderFilesKey = 0
    /// Every file of the project's folder (ProjectFolderFiles).
    var folderFiles: ProjectFolderFiles {
        if let existing = objc_getAssociatedObject(self, &Self.folderFilesKey) as? ProjectFolderFiles { return existing }
        let state = ProjectFolderFiles()
        objc_setAssociatedObject(self, &Self.folderFilesKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }
}
