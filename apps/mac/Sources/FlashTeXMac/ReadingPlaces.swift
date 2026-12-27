import Foundation

/// Where you were in each file, kept when its tab or window closes and the
/// app quits, so opening it again goes back there: the caret, and for a
/// project's entry file the page in view.
///
/// The preview's stored pages (EngineV3Snapshot) hold a caret and a page too,
/// but only those of the last compile, for one tab, and only while no file of
/// the project changed. Whichever of the two is newer is used.
@MainActor
final class ReadingPlaces {
    struct Place: Codable, Equatable {
        /// The caret, a UTF-16 offset.
        var caret: Int
        /// The text around the caret, which finds the place again after the
        /// file was changed outside the app.
        var near: String
        /// UTF-16 length of the part of `near` before the caret.
        var lead: Int
        /// The preview's page (0-based).
        var page: Int?
        var saved: Date

        @MainActor init(caret: Int, page: Int?, in text: String, saved: Date = Date()) {
            let ns = text as NSString
            let caret = ProjectDocuments.clamp(NSRange(location: caret, length: 0), to: text).location
            let around = ns.rangeOfComposedCharacterSequences(for: NSRange(location: max(0, caret - Self.context),
                                                                           length: min(ns.length, caret + Self.context) - max(0, caret - Self.context)))
            self.caret = caret
            near = ns.substring(with: around)
            lead = caret - around.location
            self.page = page
            self.saved = saved
        }

        private static let context = 32

        /// The caret in `text`: the same offset while the text around it is
        /// the same, else the nearest place with that text, else the offset.
        @MainActor func caret(in text: String) -> Int {
            let ns = text as NSString, length = (near as NSString).length, start = caret - lead
            if start >= 0, start + length <= ns.length, ns.substring(with: NSRange(location: start, length: length)) == near { return caret }
            let middle = min(max(0, start), ns.length)
            let after = ns.range(of: near, options: .literal, range: NSRange(location: middle, length: ns.length - middle))
            let before = ns.range(of: near, options: [.literal, .backwards], range: NSRange(location: 0, length: min(ns.length, middle + length)))
            let found = [before, after].filter { $0.location != NSNotFound }.min { abs($0.location - start) < abs($1.location - start) }
            return ProjectDocuments.clamp(NSRange(location: found.map { $0.location + lead } ?? caret, length: 0), to: text).location
        }
    }

    static let key = "FlashTeX.readingPlaces"
    /// Files remembered; the ones left longest ago go first.
    static let limit = 400

    private let defaults: UserDefaults
    private lazy var places: [String: Place] = defaults.data(forKey: Self.key)
        .flatMap { try? JSONDecoder().decode([String: Place].self, from: $0) } ?? [:]

    init(defaults: UserDefaults) { self.defaults = defaults }

    subscript(url: URL) -> Place? { places[Self.name(url)] }

    private static func name(_ url: URL) -> String { url.standardizedFileURL.resolvingSymlinksInPath().path }

    /// Keeps the place in every file `model` has open.
    func note(_ model: ShellModel) {
        guard let root = model.project.projectRoot else { return }
        for doc in model.documents { note(doc.path, text: doc.text, in: model, root: root) }
        write()
    }

    /// Keeps the place in the tab `path`, which is about to close.
    func noteClosing(_ path: String, text: String, in model: ShellModel) {
        guard let root = model.project.projectRoot else { return }
        note(path, text: text, in: model, root: root)
        write()
    }

    private func note(_ path: String, text: String, in model: ShellModel, root: URL) {
        guard model.project.readOnlyNote(for: path) == nil,
              let caret = path == model.activePath ? model.caretUTF16 : model.project.carets[path]?.location else { return }
        let isEntry = path == model.project.entryPath
        let name = Self.name(isEntry ? model.documentURL ?? root.appendingPathComponent(path) : root.appendingPathComponent(path))
        // (a window closed before its first page came keeps the page it had)
        places[name] = Place(caret: caret, page: isEntry ? model.engineV3.pageInView ?? places[name]?.page : nil, in: text)
    }

    private func write() {
        if places.count > Self.limit {
            for (name, _) in places.sorted(by: { $0.value.saved < $1.value.saved }).prefix(places.count - Self.limit) { places[name] = nil }
        }
        if let data = try? JSONEncoder().encode(places) { defaults.set(data, forKey: Self.key) }
    }
}
