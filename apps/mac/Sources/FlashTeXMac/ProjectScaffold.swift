import AppKit
import ObjectiveC
import Observation
import FlashTeXProtocol
import FlashTeXEditorCore

/// Creating a multi-file project from scratch inside the IDE (lane
/// `mac-new-project`): File › New Project… (templates), New File… in the
/// project sidebar, "Create x.tex" for an `\input`/`\include` that does not
/// resolve, and Rename… / Delete… on sidebar rows.
///
/// Everything that decides *what* is written is pure and deterministic
/// (`ProjectTemplate`, `NewFilePath`, `MissingIncludeFix`, `ReferenceRewrite`)
/// so the tests run in temp directories with no panel. The model layer
/// (`ProjectDocuments` extension) writes through the same rooted-path
/// checks the multi-file lane applies (`ProjectIncludes.normalize`,
/// `ProjectDocuments.rootedFile`: no absolute paths, no `..`, no symlink),
/// opens the new document through `openDocument`, and hands every text
/// change to the editor as ONE `pendingEdit` per document — the reviewed,
/// undoable path capture insertions and quick fixes already use. Nothing
/// here writes into an open buffer behind the editor's back.

// MARK: - templates

/// What File › New Project… can create. Each template is `main.tex` plus
/// the members it `\input`s / `\include`s, so the sidebar shows the include
/// tree the moment the entry document opens.
enum ProjectTemplate: String, CaseIterable, Identifiable {
    case blankArticle, articleWithSections, exampleArticle, conferencePaper, reportWithChapters, thesis, homeworkSheet, lectureNotes, beamerPresentation, poster, letter, cv

    var id: String { rawValue }

    /// The template of `flashtex new` that this one is (PaperTemplates.swift).
    var sharedName: String? {
        switch self {
        case .blankArticle, .articleWithSections, .reportWithChapters, .homeworkSheet: nil
        case .exampleArticle: "article"
        case .conferencePaper: "conference"
        case .thesis: "thesis"
        case .lectureNotes: "notes"
        case .beamerPresentation: "talk"
        case .poster: "poster"
        case .letter: "letter"
        case .cv: "cv"
        }
    }

    var title: String {
        switch self {
        case .blankArticle: "Blank article"
        case .articleWithSections: "Article with sections"
        case .reportWithChapters: "Report with chapters"
        case .homeworkSheet: "Homework sheet"
        case .thesis: "Thesis"
        case .lectureNotes: "Lecture notes"
        case .beamerPresentation: "Beamer presentation"
        case .exampleArticle: "Article with examples"
        case .conferencePaper: "Conference paper"
        case .poster: "Poster"
        case .letter: "Letter"
        case .cv: "CV"
        }
    }

    var summary: String {
        switch self {
        case .blankArticle: "main.tex only: article class, one section to start typing in."
        case .articleWithSections: "main.tex with \\input{sections/introduction} and \\input{sections/methods}."
        case .reportWithChapters: "main.tex (report class) with \\include{chapters/introduction} and \\include{chapters/background}."
        case .homeworkSheet: "main.tex with the problem-sheet preamble (geometry, amsmath, amssymb, enumitem) and a \\problem macro."
        case .thesis: "main.tex (report class) with a file for each chapter, a title page, contents, an appendix and refs.bib."
        case .lectureNotes: "main.tex with a section for each lecture, and theorems, definitions and examples."
        case .beamerPresentation: "main.tex (beamer class) with example slides and notes for the speaker."
        case .exampleArticle: "main.tex and refs.bib, with an equation, a table and a citation to change or delete."
        case .conferencePaper: "main.tex and refs.bib: two columns, in IEEE's class."
        case .poster: "main.tex: A1 upright, in two columns of boxes."
        case .letter: "main.tex: one page, with both addresses."
        case .cv: "main.tex: experience, education and publications on one page."
        }
    }

    /// The entry document's path inside the project folder.
    static let entryPath = "main.tex"

    /// Files this template writes, entry first, as rooted relative paths and
    /// UTF-8 text. `name` is the project title as typed (TeX-escaped where
    /// it lands in the source).
    func files(projectName name: String) -> [(path: String, text: String)] {
        let title = Self.escapeTitle(name)
        switch self {
        case .blankArticle:
            return [(Self.entryPath, """
            \\documentclass{article}
            \\usepackage[margin=1in]{geometry}
            \\usepackage{amsmath,amssymb}

            \\title{\(title)}
            \\author{}
            \\date{\\today}

            \\begin{document}
            \\maketitle

            \\section{Introduction}

            \\end{document}

            """)]
        case .articleWithSections:
            return [(Self.entryPath, """
            \\documentclass{article}
            \\usepackage[margin=1in]{geometry}
            \\usepackage{amsmath,amssymb}

            \\title{\(title)}
            \\author{}
            \\date{\\today}

            \\begin{document}
            \\maketitle

            \\input{sections/introduction}
            \\input{sections/methods}

            \\end{document}

            """),
                    ("sections/introduction.tex", "\\section{Introduction}\n\n"),
                    ("sections/methods.tex", "\\section{Methods}\n\n")]
        case .reportWithChapters:
            return [(Self.entryPath, """
            \\documentclass{report}
            \\usepackage[margin=1in]{geometry}
            \\usepackage{amsmath,amssymb}

            \\title{\(title)}
            \\author{}
            \\date{\\today}

            \\begin{document}
            \\maketitle
            \\tableofcontents

            \\include{chapters/introduction}
            \\include{chapters/background}

            \\end{document}

            """),
                    ("chapters/introduction.tex", "\\chapter{Introduction}\n\n"),
                    ("chapters/background.tex", "\\chapter{Background}\n\n")]
        case .homeworkSheet:
            return [(Self.entryPath, """
            \\documentclass[11pt]{article}

            \\usepackage[T1]{fontenc}
            \\usepackage[utf8]{inputenc}
            \\usepackage[margin=1in]{geometry}
            \\usepackage{amsmath,amssymb,amsthm}
            \\usepackage[shortlabels]{enumitem}

            \\setlength{\\parindent}{0pt}
            \\setlength{\\parskip}{0.65em}
            \\setlist[enumerate]{leftmargin=*,itemsep=0.45em,topsep=0.35em}

            \\newcommand{\\N}{\\mathbb{N}}
            \\newcommand{\\Z}{\\mathbb{Z}}
            \\newcommand{\\Q}{\\mathbb{Q}}
            \\newcommand{\\R}{\\mathbb{R}}
            \\newcommand{\\problem}[2]{\\subsection*{Problem #1 \\hfill \\normalfont[#2 points]}}

            \\begin{document}
            \\pagestyle{empty}

            \\begin{center}
                {\\LARGE\\bfseries \(title)}\\\\[7pt]
            \\end{center}

            \\problem{1}{10}

            \\begin{enumerate}[(a)]
                \\item
            \\end{enumerate}

            \\end{document}

            """)]
        case .exampleArticle, .conferencePaper, .thesis, .lectureNotes, .beamerPresentation, .poster, .letter, .cv:
            return (PaperTemplates.all[sharedName ?? ""] ?? []).map { file in
                (file.path, file.text.replacingOccurrences(of: "{{title}}", with: title)
                    .replacingOccurrences(of: "{{author}}", with: "Your Name"))
            }
        }
    }

    /// The characters TeX would otherwise read as markup in a title.
    static func escapeTitle(_ s: String) -> String {
        var out = ""
        for c in s {
            switch c {
            case "\\": out += "\\textbackslash{}"
            case "{", "}", "$", "&", "#", "_", "%": out += "\\" + String(c)
            case "~": out += "\\textasciitilde{}"
            case "^": out += "\\textasciicircum{}"
            default: out.append(c)
            }
        }
        return out
    }
}

/// What the window holds when FlashTeX opens with no file
/// (`ShellModel.Startup.untitledDocument`): File › New Project…'s "Blank
/// article" entry document titled "Untitled" — the one source of that text —
/// with the caret on the empty line under `\section{Introduction}`, where
/// the first sentence goes. Never on disk until Save As….
enum UntitledDocument {
    static let path = ProjectTemplate.entryPath
    static let title = "Untitled"
    static let text = ProjectTemplate.blankArticle.files(projectName: title)[0].text
    /// UTF-16 offset of the line after `\section{Introduction}`.
    static let caretUTF16: Int = {
        let line = (text as NSString).range(of: "\\section{Introduction}\n")
        return line.location == NSNotFound ? 0 : NSMaxRange(line)
    }()
}

/// Writes a template into `<folder>/<name>` (pure file-system work; the
/// model then opens the entry document like ⌘O would).
enum ProjectScaffold {
    struct Created: Equatable {
        var root: URL
        var entry: URL
        var written: [String]
    }

    enum Failure: Error, Equatable {
        case badName(String)
        /// The project folder already holds these files; nothing was written.
        case wouldOverwrite([String])
        case io(String)

        var text: String {
            switch self {
            case .badName(let why): "project name: \(why)"
            case .wouldOverwrite(let paths): "\(paths.joined(separator: ", ")) already exist\(paths.count == 1 ? "s" : "") in that folder"
            case .io(let why): why
            }
        }
    }

    /// One folder segment: no separators, not `.`/`..`, no control characters.
    static func validateName(_ raw: String) -> Result<String, Failure> {
        let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty { return .failure(.badName("empty")) }
        if name == "." || name == ".." { return .failure(.badName("'\(name)' is not a folder name")) }
        if name.contains("/") || name.contains("\\") || name.contains(":") { return .failure(.badName("no path separators")) }
        if name.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) { return .failure(.badName("control character")) }
        return .success(name)
    }

    /// Files of `template` that already exist under `<folder>/<name>`
    /// (the ones a create would overwrite). Empty when the folder is new.
    static func conflicts(in folder: URL, name: String, template: ProjectTemplate) -> [String] {
        let root = folder.appendingPathComponent(name)
        return template.files(projectName: name).map(\.path).filter {
            FileManager.default.fileExists(atPath: root.appendingPathComponent($0).path)
        }
    }

    /// Creates `<folder>/<name>/…`. Existing files are refused unless
    /// `overwrite` (the sheet asks first); other files in the folder are
    /// left alone.
    static func create(in folder: URL, name rawName: String, template: ProjectTemplate, overwrite: Bool = false) -> Result<Created, Failure> {
        let name: String
        switch validateName(rawName) {
        case .success(let n): name = n
        case .failure(let f): return .failure(f)
        }
        let root = folder.appendingPathComponent(name, isDirectory: true)
        let existing = conflicts(in: folder, name: name, template: template)
        if !existing.isEmpty, !overwrite { return .failure(.wouldOverwrite(existing)) }
        let fm = FileManager.default
        var written: [String] = []
        do {
            for (path, text) in template.files(projectName: name) {
                let url = root.appendingPathComponent(path)
                try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                try text.write(to: url, atomically: true, encoding: .utf8)
                written.append(path)
            }
        } catch {
            return .failure(.io("could not write \(name): \(error.localizedDescription)"))
        }
        return .success(Created(root: root, entry: root.appendingPathComponent(ProjectTemplate.entryPath), written: written))
    }
}

// MARK: - new file names

/// The rooted `.tex` path a "New File…" name means. Subfolders are allowed
/// (`sections/results` → `sections/results.tex`); anything that leaves the
/// project root, is absolute, or names the entry document is refused.
enum NewFilePath {
    enum Failure: Error, Equatable {
        case invalid(String)
        case isEntry
        case exists(String)

        var text: String {
            switch self {
            case .invalid(let why): why
            case .isEntry: "main.tex is the entry document"
            case .exists(let p): "\(p) already exists"
            }
        }
    }

    /// `raw` normalized to a rooted `.tex` path — or a `.bib`, `.sty` or
    /// `.cls` path when the name says so (a package or class file gets its
    /// template, `PackageTemplate`); any other extension is completed with `.tex`.
    static func resolve(_ raw: String) -> Result<String, Failure> {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let path: String
        do { path = try ProjectIncludes.normalize(trimmed) }
        catch { return .failure(.invalid("\(error)")) }
        let withExt = path.hasSuffix(".tex") || isBibliography(path) || PackageTemplate.kind(of: path) != nil ? path : path + ".tex"
        if withExt == ProjectTemplate.entryPath { return .failure(.isEntry) }
        if withExt.split(separator: "/").last.map({ [".tex", ".bib", ".sty", ".cls"].contains($0) }) ?? true { return .failure(.invalid("empty file name")) }
        return .success(withExt)
    }

    static func isBibliography(_ path: String) -> Bool { (path as NSString).pathExtension.lowercased() == "bib" }

    /// Whether a line added at `caret` lands in the body of a main file:
    /// after its `\begin{document}`, before `\end{document}`. The first of
    /// each that is not in a comment counts, as TeX reads them.
    static func isInBody(_ text: String, caretUTF16 caret: Int) -> Bool {
        let ns = text as NSString
        func position(of command: String) -> NSRange {
            ns.range(of: "(?m)^(?:[^%\\n\\\\]|\\\\[^\\n])*?\\\\\(command)\\s*\\{document\\}", options: .regularExpression)
        }
        let begin = position(of: "begin")
        guard begin.location != NSNotFound, caret >= NSMaxRange(begin) else { return false }
        let end = position(of: "end")
        return end.location == NSNotFound || caret <= NSMaxRange(end) - ("\\end{document}" as NSString).length
    }

    /// The path `raw` gives the file at `old`: a name typed without an
    /// extension keeps the file's own; one typed with another is used as it
    /// is. Only letters count as an extension, so `chapter.2` has none.
    static func resolve(_ raw: String, renaming old: String) -> Result<String, Failure> {
        let path: String
        do { path = try ProjectIncludes.normalize(raw.trimmingCharacters(in: .whitespacesAndNewlines)) }
        catch { return .failure(.invalid("\(error)")) }
        let name = (path as NSString).lastPathComponent
        let typed = (name as NSString).pathExtension, own = (old as NSString).pathExtension
        if name.hasPrefix("."), typed.isEmpty { return .failure(.invalid("empty file name")) } // ".bib"
        let hasExtension = !typed.isEmpty && typed.allSatisfy(\.isLetter)
        let withExt = hasExtension || own.isEmpty ? path : path + "." + own
        return withExt == ProjectTemplate.entryPath ? .failure(.isEntry) : .success(withExt)
    }

    /// The `\input` argument for a rooted `.tex` path (`sections/a.tex` → `sections/a`).
    static func inputArgument(for path: String) -> String {
        path.hasSuffix(".tex") ? String(path.dropLast(4)) : path
    }

    /// The command that references a new file from the document that made
    /// it: `\input{sections/a}` for a `.tex` file, `\usepackage{mystyle}`
    /// for a `.sty` (the compiler resolves it by name next to the entry),
    /// nil for a `.cls` — a class is named by `\documentclass`, which the
    /// document already has — and for a `.bib`, which `\input` cannot read.
    static func referenceCommand(for path: String, kind: ProjectIncludes.Kind = .input) -> String? {
        if isBibliography(path) { return nil }
        switch PackageTemplate.kind(of: path) {
        case .package: return "\\usepackage{\(PackageTemplate.name(of: path))}"
        case .documentClass: return nil
        case nil: return "\\\(kind.rawValue){\(inputArgument(for: path))}"
        }
    }

    /// The `\input{…}` (or `\usepackage{…}`) line inserted at the caret, on its own line.
    /// Where a reference goes for a caret at `byte`: the caret itself at
    /// the start or end of a line, else the end of its line (#2718: with
    /// the caret inside `\input{chapters/part}` the insert split the
    /// argument and the compile failed). Byte offsets.
    static func lineBoundary(in text: String, atByte byte: Int) -> Int {
        let u = Array(text.utf8)
        guard byte > 0, byte < u.count, u[byte - 1] != 0x0A, u[byte] != 0x0A else { return min(max(byte, 0), u.count) }
        var end = byte
        while end < u.count, u[end] != 0x0A { end += 1 }
        return end
    }

    static func referenceText(for path: String, kind: ProjectIncludes.Kind = .input, into text: String, atByte byte: Int) -> String {
        Insertion.insertionText(referenceCommand(for: path, kind: kind) ?? "", into: text, atByte: byte)
    }
}

// MARK: - package and class templates

/// What File › New File… writes into a fresh `.sty` or `.cls` (and the
/// "Create mystyle.sty" quick fix on the compiler's missing-package
/// diagnostic, ProblemsPanel.swift): the ltclass preamble every package
/// and class starts with, with today's date in the `\Provides…` line.
/// A `.tex` gets no template (nil), as before.
enum PackageTemplate {
    enum Kind: Equatable { case package, documentClass }

    /// `.sty` → package, `.cls` → class, anything else nil.
    static func kind(of path: String) -> Kind? {
        switch (path as NSString).pathExtension.lowercased() {
        case "sty": return .package
        case "cls": return .documentClass
        default: return nil
        }
    }

    /// The name `\ProvidesPackage`/`\usepackage` use: the file name without
    /// its extension (`styles/mystyle.sty` → `mystyle`).
    static func name(of path: String) -> String {
        ((path as NSString).lastPathComponent as NSString).deletingPathExtension
    }

    /// `yyyy/mm/dd` as `\ProvidesPackage` wants it.
    static func dateStamp(_ date: Date = Date()) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateFormat = "yyyy/MM/dd"
        return f.string(from: date)
    }

    /// The template for `path`, nil when it is not a package or class file.
    static func text(for path: String, date: Date = Date()) -> String? {
        guard let kind = kind(of: path) else { return nil }
        let name = name(of: path)
        let stamp = dateStamp(date)
        switch kind {
        case .package:
            return """
            \\NeedsTeXFormat{LaTeX2e}
            \\ProvidesPackage{\(name)}[\(stamp) v1.0 \(name)]

            % Options: \\DeclareOption{name}{code}, then \\ProcessOptions.
            \\DeclareOption*{\\PackageWarning{\(name)}{Unknown option `\\CurrentOption'}}
            \\ProcessOptions\\relax

            % Packages this one needs.
            % \\RequirePackage{xcolor}

            % Definitions (\\@ is a letter here: no \\makeatletter needed).

            \\endinput

            """
        case .documentClass:
            return """
            \\NeedsTeXFormat{LaTeX2e}
            \\ProvidesClass{\(name)}[\(stamp) v1.0 \(name)]

            % Options not declared here go to the parent class.
            \\DeclareOption*{\\PassOptionsToClass{\\CurrentOption}{article}}
            \\ProcessOptions\\relax
            \\LoadClass{article}

            % Packages this class needs.
            % \\RequirePackage{geometry}

            % Definitions (\\@ is a letter here: no \\makeatletter needed).

            \\endinput

            """
        }
    }
}

// MARK: - missing includes

/// The compiler's diagnostic for an `\input`/`\include` it could not find
/// (`crates/compiler/src/parser.rs`: `included file not found: looked for
/// 'x' and 'x.tex'`) parsed back into the requested name, deterministically:
/// no heuristics, no other message shape matches.
enum MissingIncludeFix {
    static let prefix = "included file not found: looked for '"

    /// The requested name, or nil when `message` is not that diagnostic.
    static func requested(from shown: String) -> String? {
        // Best effort adds its note to a message (EngineV3ErrorPolicy.swift).
        let note = EngineV3ErrorPolicy.recoveredNote(engine: "") + ")" // whichever engine it names
        let message = shown.hasSuffix(note) ? shown.range(of: " (", options: .backwards).map { String(shown[..<$0.lowerBound]) } ?? shown : shown
        // TeX's wording under the engine-v3 preview (`latex/file-not-found`):
        // LaTeX Error: File `chap.tex' not found.
        if let file = ProjectPackagesState.texMissingFile(in: message) {
            guard file.hasSuffix(".tex"), file.count > 4 else { return nil }
            return String(file.dropLast(4))
        }
        // `\include` of a missing file under the engine-v3 preview (`latex/no-file`): No file chap.tex.
        if message.hasPrefix("No file "), message.hasSuffix(".tex."), message.count > "No file .tex.".count {
            let name = String(message.dropFirst("No file ".count).dropLast(".tex.".count))
            return name.contains(" ") ? nil : name
        }
        guard message.hasPrefix(prefix) else { return nil }
        let rest = message.dropFirst(prefix.count)
        guard let end = rest.range(of: "' and '") else { return nil }
        let name = String(rest[..<end.lowerBound])
        return name.isEmpty ? nil : name
    }

    struct QuickFix: Equatable {
        var argument: String
        var path: String
        var from: String
    }

    /// The "Create x.tex" quick fix for a diagnostic, when it is the
    /// compiler's missing-include error, the name is rooted, the file does
    /// not exist under `projectRoot`, and the diagnostic names its source.
    static func quickFix(for d: RuntimeV1.Diagnostic, projectRoot: URL?) -> QuickFix? {
        guard let argument = requested(from: d.message) else { return nil }
        return quickFix(for: argument, from: d.source?.path ?? ProjectTemplate.entryPath, projectRoot: projectRoot)
    }

    /// The same for `\input{argument}` in the file `from`.
    static func quickFix(for argument: String, from: String, projectRoot: URL?) -> QuickFix? {
        guard let root = projectRoot, let path = path(for: argument),
              case .file(let url) = ProjectDocuments.rootedFile(path, under: root),
              !FileManager.default.fileExists(atPath: url.path) else { return nil }
        return QuickFix(argument: argument, path: path, from: from)
    }

    /// What to offer for a missing file, in order: a file of that name that
    /// is elsewhere in the project (moved, or its move undone in the text
    /// only), then a new one.
    enum Choice: Equatable, Hashable {
        case use(String)
        case create(String)

        var title: String {
            switch self {
            case .use(let path): "Use \(path)"
            case .create(let path): "Create \(path)"
            }
        }
    }

    static func choices(for fix: QuickFix, places: [String]) -> [Choice] {
        places.map(Choice.use) + [.create(fix.path)]
    }

    /// The other files of the project with the missing file's name, in path
    /// order. Reads folders, at most `visitLimit` entries: call it off the main thread.
    static func places(for fix: QuickFix, under root: URL, visitLimit: Int = 20_000) -> [String] {
        let name = (fix.path as NSString).lastPathComponent
        let base = root.resolvingSymlinksInPath().path
        guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey],
                                                          options: [.skipsHiddenFiles, .skipsPackageDescendants]) else { return [] }
        var found: [String] = [], visited = 0
        for case let url as URL in walker {
            visited += 1
            if visited > visitLimit { break }
            let full = url.resolvingSymlinksInPath().path
            guard full.hasPrefix(base + "/") else { continue }
            let path = String(full.dropFirst(base.count + 1))
            if ProjectSearchSources.skippedTopFolders.contains(path) { walker.skipDescendants(); continue }
            guard url.lastPathComponent == name, path != fix.path, path != fix.from,
                  (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true else { continue }
            found.append(path)
        }
        return found.sorted()
    }

    /// The rooted `.tex` file "Create …" would write for `argument`
    /// (`x` → `x.tex`, `x.tex` → `x.tex`), nil when it is not rooted.
    static func path(for argument: String) -> String? {
        guard let first = try? ProjectIncludes.candidates(for: argument).first else { return nil }
        return first.hasSuffix(".tex") ? first : first + ".tex"
    }
}

// MARK: - rename: reference rewrite

/// What renaming a member changes in the open buffers: every literal
/// `\input`/`\include` whose rooted candidates contain the old path, in
/// every open document, as one grouped replacement per document (the
/// editor applies each as one undoable edit).
enum ReferenceRewrite {
    struct DocumentEdit: Equatable {
        var path: String
        /// UTF-8 byte range of the covering edit in that document's current text.
        var byteRange: Range<Int>
        var nsRange: NSRange
        var before: String
        var text: String
        var count: Int
    }

    /// Edits for renaming `oldPath` to `newPath` (both rooted `.tex` paths).
    /// `documents` are the open buffers. Deterministic: document order is
    /// the project order, references in source order.
    static func plan(oldPath: String, newPath: String, documents: [RuntimeV1.Document]) -> [DocumentEdit] {
        let newArgument = NewFilePath.inputArgument(for: newPath)
        var out: [DocumentEdit] = []
        for doc in documents {
            let hits = ProjectIncludes.scan(doc.text).filter { ref in
                ref.literal && ((try? ProjectIncludes.candidates(for: ref.argument))?.contains(oldPath) ?? false)
            }
            guard let first = hits.first, let last = hits.last else { continue }
            let bytes = Array(doc.text.utf8)
            let lo = first.argumentStartByte, hi = last.argumentEndByte
            var text = ""
            var cursor = lo
            for ref in hits {
                text += String(decoding: bytes[cursor..<ref.argumentStartByte], as: UTF8.self)
                // `\include{x.tex}` keeps its explicit extension; `\input{x}` stays bare.
                text += ref.argument.hasSuffix(".tex") ? newPath : newArgument
                cursor = ref.argumentEndByte
            }
            text += String(decoding: bytes[cursor..<hi], as: UTF8.self)
            guard let r = doc.text.rangeOfUTF8(start: lo, end: hi) else { continue }
            out.append(DocumentEdit(path: doc.path, byteRange: lo..<hi, nsRange: NSRange(r, in: doc.text),
                                    before: String(doc.text[r]), text: text, count: hits.count))
        }
        return out
    }
}

// MARK: - model operations

extension ProjectDocuments {
    enum CreateOutcome: Equatable {
        case created(path: String)
        case refused(String)
    }

    /// The rooted URL a new member would be written to, or why not.
    struct Refusal: Error, Equatable {
        var why: String
        /// Only captures that cannot be read are in the way: the user may go on without them.
        var unreadableCaptures = false
    }

    /// Also the destination check of a move (ProjectMove.swift).
    func newFileURL(_ path: String) -> Result<URL, Refusal> {
        guard let root = projectRoot else { return .failure(Refusal(why: "the entry document is not saved, so there is no project root; save it first (⌘S)")) }
        // Every existing ancestor must be a real directory under the root; the
        // leaf may not exist yet, so check the deepest existing prefix.
        var probe = root
        for segment in path.split(separator: "/").dropLast() {
            probe.appendPathComponent(String(segment))
            if let type = (try? FileManager.default.attributesOfItem(atPath: probe.path))?[.type] as? FileAttributeType, type == .typeSymbolicLink {
                return .failure(Refusal(why: "\(segment) is a symbolic link"))
            }
        }
        switch Self.rootedFile(path, under: root) {
        case .file(let url): return .success(url)
        case .refused(let why): return .failure(Refusal(why: why))
        }
    }

    /// New File…: writes `<root>/<path>` (empty, or `text`; a `.sty`/`.cls`
    /// with no text gets its `PackageTemplate`) and opens it as a member
    /// with `role`. Refuses an existing file, a path outside the root, and
    /// the entry document's name.
    @discardableResult
    func createDocument(_ rawPath: String, text given: String = "", role: ProjectDocument.Role = .opened) async -> CreateOutcome {
        let path: String
        switch NewFilePath.resolve(rawPath) {
        case .success(let p): path = p
        case .failure(let f): return noteCreate(.refused("cannot create \(rawPath): \(f.text)"))
        }
        let text = given.isEmpty ? (PackageTemplate.text(for: path) ?? "") : given
        if isOpen(path) { return noteCreate(.refused("cannot create \(path): it is already open")) }
        let url: URL
        switch newFileURL(path) {
        case .success(let u): url = u
        case .failure(let r): return noteCreate(.refused("cannot create \(path): \(r.why)"))
        }
        if FileManager.default.fileExists(atPath: url.path) { return noteCreate(.refused("cannot create \(path): it already exists (open it instead)")) }
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data(text.utf8).write(to: url, options: .withoutOverwriting) // a file made since the check above stays
        } catch {
            return noteCreate(.refused("cannot create \(path): \(error.localizedDescription)"))
        }
        switch await openDocument(path, role: role) {
        case .opened, .alreadyOpen: return noteCreate(.created(path: path))
        case .refused(let why): return noteCreate(.refused("created \(path) but could not open it: \(why)"))
        }
    }

    /// Posts `\input{name}` at the caret of the active document as one
    /// undoable edit (the editor applies it; `ShellModel.editApplied` folds
    /// it into the buffer). Returns why not when nothing was posted.
    @discardableResult
    func insertReferenceAtCaret(to path: String, kind: ProjectIncludes.Kind = .input) -> String? {
        if model.pendingEdit != nil { return "another edit is still pending in the editor" }
        let text = model.activeText
        guard let caret = model.caretByte else { return "the caret is not at a valid position" }
        let byte = NewFilePath.lineBoundary(in: text, atByte: caret)
        guard let ns = text.nsRange(utf8Bytes: .init(path: model.activePath, startByte: byte, endByte: byte)) else {
            return "the caret is not at a valid position"
        }
        model.pendingEdit = .init(path: model.activePath, nsRange: ns,
                                  text: NewFilePath.referenceText(for: path, kind: kind, into: text, atByte: byte),
                                  token: model.nextEditToken(), revision: model.editorRevision)
        return nil
    }

    /// New File… end to end: create, optionally insert the reference into
    /// the document that is active now, then switch to the new document
    /// once the reference edit has been applied (a switch is refused while
    /// an edit is pending, so the switch waits for the editor).
    func newFile(_ rawPath: String, insertReference: Bool) async -> CreateOutcome {
        let referencing = model.activePath
        // A `.sty` is referenced with `\usepackage{name}`; a `.cls` has no
        // reference to insert (the document's `\documentclass` names it).
        let insertReference = insertReference && NewFilePath.referenceCommand(for: (try? NewFilePath.resolve(rawPath).get()) ?? rawPath) != nil
        let outcome = await createDocument(rawPath, role: insertReference ? .included(from: referencing) : .opened)
        guard case .created(let path) = outcome else { return outcome }
        if insertReference, model.activePath == referencing {
            if let why = insertReferenceAtCaret(to: path) {
                noteStatus("created \(path); \\input not inserted: \(why)")
            } else {
                afterPendingEdit { [weak self] in self?.switchDocument(to: path) }
                return outcome
            }
        }
        switchDocument(to: path)
        return outcome
    }

    /// Create missing include: the file `\input{argument}` from `from`
    /// would resolve to, created empty and opened as included from there.
    func createMissingInclude(_ argument: String, from: String) async -> CreateOutcome {
        guard let path = MissingIncludeFix.path(for: argument) else {
            return noteCreate(.refused("cannot create a file for \\input{\(argument)}: not a rooted path"))
        }
        let outcome = await createDocument(path, text: "", role: .included(from: from))
        guard case .created(let created) = outcome else { return outcome }
        // You create the file to write it (#2714): it becomes the active
        // tab, and a compile clears the "No file ch7.tex" problem, which
        // otherwise stayed until the first keystroke in the new file.
        switchDocument(to: created)
        if model.engineV3Enabled { model.engineV3.compileNow(model: model, reason: "files") }
        return outcome
    }

    /// Makes the choice for a missing file and says what happened (`status`).
    /// `documents`: the files whose references change (`fix.from` when nil).
    func resolveMissingInclude(_ fix: MissingIncludeFix.QuickFix, _ choice: MissingIncludeFix.Choice, in documents: [String]? = nil) async {
        switch choice {
        case .create: _ = await createMissingInclude(fix.argument, from: fix.from)
        case .use(let place): await pointReferences(from: documents ?? [fix.from], to: place, insteadOf: fix.path)
        }
    }

    /// Changes the references in `documents` to the missing file `path` so
    /// they name `place`: one undoable edit each. No file is made or moved.
    private func pointReferences(from documents: [String], to place: String, insteadOf path: String) async {
        var changed: [String] = [], refused: [String] = []
        for document in documents {
            if let why = await pointReferences(in: document, to: place, insteadOf: path) {
                refused.append("\(document) still refers to \(path): \(why)")
            } else {
                changed.append(document)
            }
        }
        if !changed.isEmpty {
            refused.insert("\(changed.joined(separator: ", ")) now refer\(changed.count == 1 ? "s" : "") to \(place) (⌘Z there undoes it)", at: 0)
        }
        noteStatus(refused.joined(separator: "; "))
        guard !changed.isEmpty else { return }
        if model.engineV3Enabled { model.engineV3.compileNow(model: model, reason: "files") }
    }

    /// Nil when done, else why not.
    private func pointReferences(in document: String, to place: String, insteadOf path: String) async -> String? {
        guard let root = projectRoot, case .file(let url) = Self.rootedFile(place, under: root),
              FileManager.default.fileExists(atPath: url.path) else { return "\(place) is no longer there" }
        // Opened, so that the edit can be undone.
        if !isOpen(document), case .refused(let why) = await openDocument(document) { return why }
        let open = model.documents.filter { $0.path == document }
        guard let edit = ReferenceRewrite.planMove(oldPath: path, newPath: place, documents: open).first,
              let plan = edit.fileEdits(in: open, at: document) else { return "the reference is no longer in the text" }
        return model.editOpenDocument(plan, actionName: "Update Reference")
    }

    // MARK: rename / delete

    enum RenameOutcome: Equatable {
        case renamed(from: String, to: String, references: Int)
        case refused(String)
    }

    /// Whether `path` can be renamed or deleted now: not the entry, and not
    /// carrying unsaved edits (they would be lost or land in the wrong file).
    func changeRefusal(for path: String, unsavedIsFine: Bool = false) -> String? {
        if path == entryPath { return "\(path) is the entry document" }
        if let why = readOnlyNote(for: path) { return why }
        if let why = model.liveShareChangeRefusal(for: path) { return why }
        if !unsavedIsFine, isDirty(path) { return "\(path) has unsaved edits; save them first (⌘S)" }
        return nil
    }

    /// Rename…: the file and every reference to it, by Move's route
    /// (`relocate`, ProjectMove.swift): open documents are edited, closed ones
    /// of the include tree are rewritten on disk, and a rename that cannot
    /// finish changes nothing. ⌘Z takes all of it back. `reviewed`: the files the
    /// user was shown.
    func renameDocument(_ path: String, to rawNewPath: String, reviewed: MoveReferences? = nil, leavingCaptures: Bool = false) async -> RenameOutcome {
        unreadableCaptures = false
        if let why = changeRefusal(for: path) { return noteRename(.refused("cannot rename \(path): \(why)")) }
        let newPath: String
        switch NewFilePath.resolve(rawNewPath, renaming: path) {
        case .success(let p): newPath = p
        case .failure(let f): return noteRename(.refused("cannot rename \(path): \(f.text)"))
        }
        if newPath == path { return noteRename(.refused("cannot rename \(path): same name")) }
        let move = projectRoot.map { FileMove(from: path, to: newPath, root: $0, project: self) }
        switch await relocate(path, to: newPath, reviewed: reviewed, leavingCaptures: leavingCaptures, move: move) {
        case .success(let r):
            if let move { offerUndo(of: move, edited: r.updated.open) }
            return noteRename(.renamed(from: path, to: newPath, references: r.count), r)
        case .failure(let refusal): return noteRename(.refused("cannot rename \(path): \(refusal.why)"))
        }
    }

    enum DeleteOutcome: Equatable {
        case trashed(path: String)
        case refused(String)
    }

    /// Delete…: detaches the member (refused with unsaved edits) and moves
    /// its file to the Trash (`FileManager.trashItem`, recoverable in Finder).
    func deleteDocument(_ path: String) async -> DeleteOutcome {
        if let why = changeRefusal(for: path) { return noteDelete(.refused("cannot delete \(path): \(why)")) }
        guard let root = projectRoot else { return noteDelete(.refused("cannot delete \(path): no project root")) }
        let url: URL
        switch Self.rootedFile(path, under: root) {
        case .file(let u): url = u
        case .refused(let why): return noteDelete(.refused("cannot delete \(path): \(why)"))
        }
        guard FileManager.default.fileExists(atPath: url.path) else { return noteDelete(.refused("cannot delete \(path): no such file under the project root")) }
        if isOpen(path), case .refused(let why) = await detachDocument(path) { return noteDelete(.refused("cannot delete \(path): \(why)")) }
        do { try FileManager.default.trashItem(at: url, resultingItemURL: nil) }
        catch { return noteDelete(.refused("cannot delete \(path): \(error.localizedDescription)")) }
        return noteDelete(.trashed(path: path))
    }

    /// Runs `action` once the editor has consumed the current `pendingEdit`
    /// (applied or refused). Observation-based, so no polling.
    func afterPendingEdit(_ action: @escaping @MainActor () -> Void) {
        let model = self.model
        withObservationTracking { _ = model.pendingEdit } onChange: {
            Task { @MainActor [weak model] in
                guard let model else { return }
                if model.pendingEdit == nil { action() } else { self.afterPendingEdit(action) }
            }
        }
    }

    // MARK: status

    private func noteCreate(_ o: CreateOutcome) -> CreateOutcome {
        switch o { case .created(let p): noteStatus("created \(p)" + model.liveShareNewFileNote); case .refused(let why): noteStatus(why) }
        FlashTeXLog.write("project: " + status)
        return o
    }

    private func noteRename(_ o: RenameOutcome, _ done: Relocated = .init()) -> RenameOutcome {
        switch o {
        case .renamed(let f, let t, _): noteStatus("renamed \(f) to \(t)" + done.summary + ". ⌘Z takes the rename back.")
        case .refused(let why): noteStatus(why)
        }
        return o
    }

    private func noteDelete(_ o: DeleteOutcome) -> DeleteOutcome {
        switch o { case .trashed(let p): noteStatus("moved \(p) to the Trash"); case .refused(let why): noteStatus(why) }
        return o
    }
}
