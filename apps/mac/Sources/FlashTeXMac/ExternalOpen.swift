import AppKit
import Foundation

// Files opened from outside the app (#2578): a double-click in Finder, Open
// With, a drop on the Dock icon, `open -a FlashTeX paper.tex`. Info.plist
// declares the TeX types (CFBundleDocumentTypes, rank Alternate);
// `AppDelegate` takes the open-documents Apple event itself, so SwiftUI's
// WindowGroup never answers it with an empty window of its own, and hands
// the files to `ProjectWindows.openExternal`.
//
// A file that belongs to a project opens that project, showing the file: a
// chapter double-clicked in Finder compiles as part of its book, as it does
// when the book is open. Otherwise the file opens on its own.

enum ExternalOpen {
    /// What opens for a file from outside: the project's entry document, and
    /// the file itself as a member of it (its path under the entry's
    /// folder), nil when the file is the entry.
    struct Target: Equatable {
        var entry: URL
        var member: String?
    }

    /// How many folders up from the file a project is looked for: its own
    /// and its parent's (`chapters/one.tex` beside `main.tex`).
    static let foldersUp = 2
    /// Bytes read from a candidate to tell whether it is a main document
    /// and whether it names the file.
    static let headBytes = 256 * 1024
    /// `.tex` files looked at in one folder, at most.
    static let candidatesPerFolder = 64

    /// The project `file` belongs to, as the app would open it:
    /// 1. a file that declares `\documentclass` is a main document itself;
    /// 2. a `% !TEX root = …` line names the main document;
    /// 3. in the file's folder, then its parent's: the entry a
    ///    `flashtex.toml` names (`manifestEntry`, ProjectManifest.swift), else
    ///    the folder's only main document (one `.tex` declaring
    ///    `\documentclass`) that names the file (`\input{chapters/one}`,
    ///    `\include`, `\bibliography{refs}`, `\usepackage{style}`…);
    /// 4. else the file on its own.
    /// A project whose entry's folder does not hold the file is passed
    /// over: a project member lives under its entry's folder.
    static func target(for file: URL, manifestEntry: (URL) -> URL? = { _ in nil }) -> Target {
        let file = file.standardizedFileURL
        let alone = Target(entry: file, member: nil)
        let text = head(file)
        if declaresClass(text) { return alone }
        if let root = texRoot(text, of: file), FileManager.default.fileExists(atPath: root.path),
           let t = target(file, in: root) { return t }
        var dir = file.deletingLastPathComponent()
        let home = FileManager.default.homeDirectoryForCurrentUser.standardizedFileURL.path
        for _ in 0 ..< foldersUp {
            if FileManager.default.fileExists(atPath: dir.appendingPathComponent(ProjectManifest.fileName).path),
               let entry = manifestEntry(dir), let t = target(file, in: entry) {
                return t // (the file itself when the manifest names it as the entry)
            }
            let mains = mainDocuments(in: dir, naming: file)
            if mains.count == 1, let t = target(file, in: mains[0]) { return t }
            let parent = dir.deletingLastPathComponent()
            if dir.path == home || dir.path == "/" || parent.path == dir.path { break }
            dir = parent
        }
        return alone
    }

    /// `file` as a member of the project whose entry is `entry`, nil when
    /// it is not under the entry's folder.
    static func target(_ file: URL, in entry: URL) -> Target? {
        let entry = entry.standardizedFileURL
        if ProjectWindows.sameFile(entry, file) { return Target(entry: entry, member: nil) }
        guard let member = relativePath(of: file, under: entry.deletingLastPathComponent()) else { return nil }
        return Target(entry: entry, member: member)
    }

    /// `file`'s path below `folder` ("chapters/one.tex"), nil if outside it.
    static func relativePath(of file: URL, under folder: URL) -> String? {
        let f = file.standardizedFileURL.resolvingSymlinksInPath().pathComponents
        let d = folder.standardizedFileURL.resolvingSymlinksInPath().pathComponents
        guard f.count > d.count, Array(f.prefix(d.count)) == d else { return nil }
        return f.dropFirst(d.count).joined(separator: "/")
    }

    /// The first `headBytes` of a file as text ("" when unreadable).
    static func head(_ url: URL) -> String {
        guard let h = try? FileHandle(forReadingFrom: url) else { return "" }
        defer { try? h.close() }
        let data = (try? h.read(upToCount: headBytes)) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    /// An uncommented `\documentclass` (EngineV3Session.mainFile's rule).
    static func declaresClass(_ text: String) -> Bool {
        text.range(of: #"(?m)^[^%\n]*\\documentclass"#, options: .regularExpression) != nil
    }

    /// The main document a `% !TEX root = …` line in the first lines names.
    static func texRoot(_ text: String, of file: URL) -> URL? {
        for line in text.split(maxSplits: 20, omittingEmptySubsequences: false, whereSeparator: \.isNewline).prefix(20) { // "\r\n" is one Character
            let t = line.trimmingCharacters(in: .whitespacesAndNewlines) // CRLF files too
            guard t.hasPrefix("%") else { continue }
            let body = t.drop { $0 == "%" }.trimmingCharacters(in: .whitespaces)
            guard body.lowercased().hasPrefix("!tex root"), let eq = body.firstIndex(of: "=") else { continue }
            var name = body[body.index(after: eq)...].trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { return nil }
            if !name.lowercased().hasSuffix(".tex") { name += ".tex" }
            if name.hasPrefix("/") { return URL(fileURLWithPath: name).standardizedFileURL }
            return file.deletingLastPathComponent().appendingPathComponent(name).standardizedFileURL
        }
        return nil
    }

    /// The `.tex` files in `dir` (not `file`) that declare `\documentclass`
    /// and name `file` (`names`).
    static func mainDocuments(in dir: URL, naming file: URL) -> [URL] {
        guard let rel = relativePath(of: file, under: dir) else { return [] }
        let candidates = ((try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? [])
            .filter { $0.lowercased().hasSuffix(".tex") }
            .sorted()
            .prefix(candidatesPerFolder)
        return candidates.compactMap { name -> URL? in
            let url = dir.appendingPathComponent(name)
            guard !ProjectWindows.sameFile(url, file) else { return nil }
            let text = head(url)
            guard declaresClass(text) else { return nil }
            return names(text, rel) ? url : nil
        }
    }

    /// The macros whose last argument names a file of the project, and
    /// those whose first argument is the folder it is in (`\import{parts/}{intro}`).
    static let fileMacros = #"\\(input|include|includeonly|subfile|import|subimport|inputfrom|includefrom|subinputfrom|subincludefrom|bibliography|addbibresource|usepackage|RequirePackage|documentclass|LoadClass|includegraphics)\*?\s*(?:\[[^\]]*\])?\s*(?:\{([^}]*)\})?\s*\{([^}]*)\}"#
    static let folderFirst: Set<String> = ["import", "subimport", "inputfrom", "includefrom", "subinputfrom", "subincludefrom"]
    private static let fileMacroPattern = try? NSRegularExpression(pattern: fileMacros)

    /// Whether `text` names the file at `rel` (its path from the document's
    /// folder) in a file macro's argument, with or without its extension
    /// and a leading `./`: `\input{chapters/one}`, `\include{one}` beside
    /// it, `\import{parts/}{intro}`, `\bibliography{refs,other}`.
    static func names(_ text: String, _ rel: String) -> Bool {
        guard let re = fileMacroPattern else { return false }
        func stem(_ p: String) -> String {
            var p = p.trimmingCharacters(in: .whitespacesAndNewlines)
            while p.hasPrefix("./") { p.removeFirst(2) }
            let ext = (p as NSString).pathExtension.lowercased()
            return ["tex", "bib", "sty", "cls", "ltx", "dtx", "bbl"].contains(ext) ? (p as NSString).deletingPathExtension : p
        }
        let want = stem(rel)
        let ns = text as NSString
        for m in re.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
            let macro = ns.substring(with: m.range(at: 1))
            let first = m.range(at: 2).location == NSNotFound ? nil : ns.substring(with: m.range(at: 2))
            let last = ns.substring(with: m.range(at: 3))
            for item in last.split(separator: ",") {
                var path = String(item)
                if folderFirst.contains(macro), let folder = first {
                    let f = stem(folder)
                    path = f.isEmpty ? path : (f.hasSuffix("/") ? f : f + "/") + stem(path)
                }
                if stem(path) == want { return true }
            }
        }
        return false
    }

    /// The file URLs of an open-documents Apple event (its direct object:
    /// a list of files, or one file).
    static func fileURLs(in event: NSAppleEventDescriptor) -> [URL] {
        guard let direct = event.paramDescriptor(forKeyword: keyDirectObject) else { return [] }
        if direct.numberOfItems > 0 {
            return (1 ... direct.numberOfItems).compactMap { direct.atIndex($0)?.fileURLValue }
        }
        return direct.fileURLValue.map { [$0] } ?? []
    }
}

extension ProjectWindows {
    /// Opens files from outside the app (Finder, Open With, the Dock, `open
    /// -a`), each as `ExternalOpen.target` says: a window that already shows
    /// it comes forward on it; else its project opens (or comes forward)
    /// and shows it; the first goes into an untitled window that holds
    /// nothing (the launch window), so no empty window is left behind and
    /// none is made. For the launch: a file whose disk is slow opens later
    /// (`openExternalInBackground`). Returns where the others went and the model showing each.
    @discardableResult
    func openExternal(_ urls: [URL]) -> [(result: OpenResult, model: ShellModel?)] {
        for url in urls { FlashTeXLog.write("open from outside: \(url.path)") }
        let files = (reusableWindow ?? placeholder).files
        var late: [URL] = []
        let opened = zip(urls, FileWait.soon(urls, helper: files.helperCommand) { OutsideFile($0, $1) }).compactMap { url, found in
            if let found { return place(found, for: url) }
            late.append(url)
            return nil
        }
        if !late.isEmpty { openExternalInBackground(late) }
        return opened
    }

    /// `openExternal` while the app is running: each file is read first, off
    /// the main thread (FileWork.swift), one after another so that they open
    /// in the order they came.
    func openExternalInBackground(_ urls: [URL]) {
        Task { for url in urls { await openExternalWhenRead(url) } }
    }

    @discardableResult
    func openExternalWhenRead(_ url: URL) async -> (result: OpenResult, model: ShellModel?)? {
        FlashTeXLog.write("open from outside: \(url.path)")
        if isEntryOpen(url) { return open(url, from: nil) }
        let asker = reusableWindow ?? frontmost ?? placeholder
        let staysPut = movedOnSince()
        let found = await asker.fileWork.run("Opening \(url.lastPathComponent)…", helper: asker.files.helperCommand) { OutsideFile(url, $0) }
        guard let found else {
            asker.captureNote = "Stopped opening \(url.lastPathComponent)."
            return nil
        }
        // A project's window can have the file open already, as a chapter.
        if let (entry, path) = window(showing: url), staysPut(entry.model) { return bringForward(entry, path: path) }
        if case .success(let ready) = found.project, let (entry, path) = window(showing: ready.url), staysPut(entry.model) {
            if let member = found.member { _ = await entry.model.project.openDocument(member) } // a tab of its own, not shown
            return bringForward(entry, path: path)
        }
        return place(found, for: url)
    }

    /// Whether the user typed in a window, or went to another tab there, since
    /// this was called (a file was asked for): the window then stays as it is.
    func movedOnSince() -> (ShellModel) -> Bool {
        let places = entries.map { (model: $0.model, token: $0.model.navigationToken, revision: $0.model.editorRevision) }
        return { model in
            model.isComposing(model.activePath)
                || places.contains { $0.model === model && ($0.token != model.navigationToken || $0.revision != model.editorRevision) }
        }
    }

    /// Opens what was read for `url`, as `openExternal` says.
    private func place(_ found: OutsideFile, for url: URL) -> (result: OpenResult, model: ShellModel?) {
        if window(showing: url) != nil { return open(url, from: nil) }
        switch found.project {
        case .success(let ready):
            let opened = open(ready.url, from: reusableWindow, ready: ready)
            if case .failed = opened.result { FlashTeXLog.write("open from outside: not opened: \(lastOpenFailure ?? "")") }
            if let member = found.member, let model = opened.model { showMember(member, in: model) }
            return opened
        case .failure(let f):
            noteOpenFailure("Could not open \(url.lastPathComponent): \(f.why)", requester: reusableWindow)
            return (.failed(.readFailed), nil)
        }
    }

    /// The project a file from outside opens, read off the main thread, and
    /// the file's place in it (nil: it is the main file).
    private struct OutsideFile: Sendable {
        var project: Result<ProjectOnDisk, ProjectManifest.Failure>
        var member: String?

        init(_ url: URL, _ wait: FileWait) {
            var isDirectory: ObjCBool = false
            if FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory), isDirectory.boolValue {
                project = ProjectOnDisk.read(url, wait)
                return
            }
            let target = ExternalOpen.target(for: url) { try? ProjectOnDisk.entry(of: $0, wait).get() }
            project = ProjectOnDisk.read(target.entry, wait)
            member = target.member
        }
    }

    /// The window a file from outside opens into: an untitled one that
    /// holds nothing, the front one first.
    var reusableWindow: ShellModel? {
        if let f = frontmost, f.holdsNothing { return f }
        return byRecency.first { $0.model.holdsNothing }?.model
    }

    /// Opens `member` of `model`'s project (read from disk, as the sidebar
    /// opens it) and shows it.
    func showMember(_ member: String, in model: ShellModel) {
        if model.project.isOpen(member) {
            if model.activePath != member { _ = model.project.switchDocument(to: member) }
            return
        }
        model.navigationToken &+= 1
        let token = model.navigationToken, revision = model.editorRevision
        Task { @MainActor [weak model] in
            guard let model else { return }
            switch await model.project.openDocument(member) {
            // (Typed or went elsewhere while it was read: it is open, and you stay there.)
            case .opened, .alreadyOpen:
                if model.activePath != member, model.navigationToken == token, model.editorRevision == revision {
                    _ = model.project.switchDocument(to: member)
                }
            case .refused(let why): FlashTeXLog.write("open from outside: \(member) not shown: \(why)")
            }
        }
    }
}
