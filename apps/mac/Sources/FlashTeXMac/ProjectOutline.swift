import Foundation

/// The Outline over the whole project: the sections of every file the main
/// file includes, in the order the document reads them. The file in the
/// editor lists its environments and labels too; the others their sections
/// and slides.
struct ProjectOutline: Equatable, Sendable {
    /// One item of one file.
    struct Entry: Equatable, Sendable {
        var path: String
        /// Its `name` is as printed (`DocumentOutline.onPage`).
        var item: DocumentOutline.Item
        /// Unique in the project. A slide's stays the same while text above
        /// it is typed, so an unfolded slide stays unfolded.
        var id: String
    }

    /// What one file adds, and where it includes others.
    struct File: Equatable, Sendable {
        var path = ""
        var entries: [Entry] = []
        var includes: [Include] = []
        /// The theorem-like environments it declares, and what each prints.
        var theorems: [String: String] = [:]
        /// Beyond `DocumentOutline.maxScannedUTF16`: not scanned.
        var tooLong = false

        struct Include: Equatable, Sendable { var at: Int; var argument: String }

        init() {}

        init(path: String, text: String) {
            self.path = path
            tooLong = text.utf16.count > DocumentOutline.maxScannedUTF16
            var slides = 0
            entries = DocumentOutline.scan(text).map { item in
                var item = item
                if item.kind != .label { item.name = (item.kind == .section ? item.title : item.name).map(DocumentOutline.onPage) }
                if item.isSlide { slides += 1 }
                return Entry(path: path, item: item, id: path + "#" + (item.isSlide ? "slide:\(slides)" : item.id))
            }
            if !tooLong { theorems = DocumentOutline.declaredTheorems(in: text) }
            let references = ProjectIncludes.scan(text).filter(\.literal)
            includes = zip(Self.utf16Offsets(ofBytes: references.map(\.startByte), in: text), references).map { .init(at: $0, argument: $1.argument) }
        }

        /// UTF-16 offsets of ascending UTF-8 offsets, in one pass.
        static func utf16Offsets(ofBytes bytes: [Int], in text: String) -> [Int] {
            var out: [Int] = [], at = 0, units = 0
            guard !bytes.isEmpty else { return [] }
            for byte in text.utf8 {
                if byte & 0xC0 != 0x80 {
                    if bytes[out.count] == at { out.append(units); if out.count == bytes.count { return out } }
                    units += byte >= 0xF0 ? 2 : 1
                }
                at += 1
            }
            return out
        }
    }

    var entryPath = ""
    var files: [String: File] = [:]
    /// Every file's `theorems`, those of the packages it loads too.
    private(set) var theorems: [String: String] = [:]
    /// The file each `\input`/`\include` argument names.
    var resolved: [String: String] = [:]
    /// Each file's text when it was scanned: only a changed one is scanned again.
    private var scanned: [String: Int] = [:]

    init() {}

    /// Reads the project's files. Off the main thread: a book's chapters
    /// that are not open are read from disk.
    init(_ inputs: ProjectDocuments.DiscoveryInputs, reusing last: ProjectOutline) {
        entryPath = inputs.entryPath
        let closure = ProjectDocuments.discoverClosure(inputs)
        for node in closure.nodes { if let path = node.resolvedPath { resolved[node.reference.argument] = path } }
        for path in [inputs.entryPath] + closure.paths + closure.packages where files[path] == nil {
            guard let text = ProjectDocuments.discoveryText(for: path, inputs) else { continue }
            let hash = text.hashValue
            scanned[path] = hash
            files[path] = last.scanned[path] == hash ? last.files[path] : File(path: path, text: text)
        }
        for file in files.values { theorems.merge(file.theorems) { a, _ in a } }
    }

    /// Every file's items in reading order, with `active` as it is in the
    /// editor now. A file the main file does not include is listed alone.
    func entries(active: File) -> [Entry] {
        var out: [Entry] = [], seen: Set<String> = []
        func add(_ entry: Entry) {
            if entry.path == active.path || entry.item.kind == .section || entry.item.isSlide { out.append(entry) }
        }
        func visit(_ path: String) {
            guard let file = path == active.path ? active : files[path], seen.insert(path).inserted else { return }
            var next = 0
            for include in file.includes {
                while next < file.entries.count, file.entries[next].item.utf16.location < include.at { add(file.entries[next]); next += 1 }
                if let child = resolved[include.argument] { visit(child) }
            }
            file.entries[next...].forEach(add)
        }
        visit(entryPath)
        return seen.contains(active.path) ? out : active.entries
    }
}

extension DocumentOutline.Item {
    /// A beamer slide.
    var isSlide: Bool { kind == .environment && title == "frame" }
}
