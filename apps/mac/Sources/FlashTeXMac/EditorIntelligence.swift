import AppKit
import SwiftUI
import FlashTeXProtocol

/// Editor intelligence surfaced in the source editor (lane mac-syntax-highlight):
/// the token under a position (from the `SyntaxHighlighter` runs), quick-info
/// for hover (command documentation, reference/file keys, the diagnostics on
/// that position), ⌘-click definition targets (routed to the owner, who calls
/// the model's `Navigation` APIs), and the Return-key insertion (auto-indent,
/// `\begin{env}` closing). All pure; the AppKit pieces — the line-number
/// gutter and the hover popover — are at the end of the file.
enum EditorIntelligence {
    // MARK: tokens

    enum Token: Equatable {
        /// A control sequence (`\section`, `\alpha`); `name` without the backslash.
        case command(name: String, range: NSRange)
        /// A key inside a `\label`/`\ref`/`\cite`-like argument: one key of a
        /// comma-separated list, with the command that owns it.
        case reference(command: String, key: String, range: NSRange)
        /// A path inside `\input`/`\include`/`\includegraphics`-like arguments.
        case file(command: String, path: String, range: NSRange)
        /// An environment name inside `\begin{…}`/`\end{…}`.
        case environment(name: String, range: NSRange)

        var range: NSRange {
            switch self {
            case .command(_, let r), .reference(_, _, let r), .file(_, _, let r), .environment(_, let r): r
            }
        }
    }

    /// Lookups that lexed the whole text for want of a highlighter (tests).
    nonisolated(unsafe) private(set) static var wholeLexes = 0

    /// The token at `utf16` (a position on or inside it). `highlighter` must
    /// be in sync with `text`; a fresh one is built when nil (tests).
    static func token(in text: NSString, at utf16: Int, highlighter: SyntaxHighlighter? = nil) -> Token? {
        guard utf16 >= 0, utf16 < text.length else { return nil }
        var h = highlighter ?? SyntaxHighlighter()
        if highlighter == nil { h.reset(text); wholeLexes += 1 }
        guard h.length == text.length else { return nil }
        let lineRange = h.lineRange(h.line(at: utf16))
        let runs = h.runs(in: lineRange, text: text)
        guard let index = runs.firstIndex(where: { NSLocationInRange(utf16, $0.range) }) else { return nil }
        let run = runs[index]
        switch run.kind {
        case .command, .mathCommand:
            let s = text.substring(with: run.range)
            guard s.count > 1 else { return nil }
            return .command(name: String(s.dropFirst()), range: run.range)
        case .environment:
            return .environment(name: text.substring(with: run.range), range: run.range)
        case .reference, .file:
            // The owning command is the last command run before the opening brace.
            let owner = runs[..<index].last { $0.kind == .command || $0.kind == .mathCommand }
                .map { String(text.substring(with: $0.range).dropFirst()) } ?? ""
            if run.kind == .file {
                return .file(command: owner, path: text.substring(with: run.range).trimmingCharacters(in: .whitespaces), range: run.range)
            }
            // Comma-separated keys: the one under the position, trimmed.
            let arg = text.substring(with: run.range) as NSString
            var start = 0
            var found: NSRange?
            for i in 0...arg.length {
                if i == arg.length || arg.character(at: i) == 0x2C {
                    let r = NSRange(location: run.range.location + start, length: i - start)
                    if NSLocationInRange(utf16, r) || (i == arg.length && utf16 == NSMaxRange(r)) { found = r; break }
                    start = i + 1
                }
            }
            guard let raw = found else { return nil }
            let keyText = text.substring(with: raw)
            let trimmed = keyText.trimmingCharacters(in: .whitespaces)
            guard !trimmed.isEmpty, let sub = keyText.range(of: trimmed) else { return nil }
            let lead = keyText.utf16.distance(from: keyText.utf16.startIndex, to: sub.lowerBound.samePosition(in: keyText.utf16)!)
            return .reference(command: owner, key: trimmed, range: NSRange(location: raw.location + lead, length: (trimmed as NSString).length))
        default:
            return nil
        }
    }

    // MARK: inline math span (hover preview; lane mac-math-hover)

    /// The full span (delimiters included) of the enclosing inline formula
    /// (`$…$` or `\(…\)`) at `utf16`, or nil when the position is not inside
    /// one — including display math (`$$…$$`, `\[…\]`) and math environments,
    /// which the hover preview does not cover. `highlighter` must be in sync
    /// with `text`; a fresh one is built when nil.
    ///
    /// Bounded to at most two lines each way of `utf16`'s line: inline math
    /// never crosses a blank line (the lexer's rule), and a formula the hover
    /// preview shows spans at most two lines, so a wider search would only
    /// ever confirm "too many lines" — which this already reports as nil.
    static func inlineMathSpan(in text: NSString, at utf16: Int, highlighter: SyntaxHighlighter? = nil) -> NSRange? {
        guard utf16 >= 0, utf16 <= text.length else { return nil }
        var h = highlighter ?? SyntaxHighlighter()
        if highlighter == nil { h.reset(text) }
        guard h.length == text.length, h.lineCount > 0 else { return nil }

        let line0 = h.line(at: utf16)
        switch h.lineState(line0, text: text).mode {
        case .text, .inlineMath, .parenMath: break
        default: return nil // display math, a math environment, or verbatim: not inline
        }

        // A line at or before `line0`, within two lines of it, that starts in
        // plain text — a safe restart point, since no open formula's start
        // can cross a `.text`-mode line start.
        let lowest = max(0, line0 - 2)
        guard let ln1 = (lowest...line0).first(where: { h.lineState($0, text: text).mode == .text }) else { return nil } // already unclosed for 2+ lines
        let lastLine = min(h.lineCount - 1, line0 + 2)

        var open: (run: SyntaxHighlighter.Run, close: String)?
        for ln in ln1...lastLine {
            for r in h.runs(in: h.lineRange(ln), text: text) where r.kind == .mathDelimiter {
                let token = text.substring(with: r.range)
                if let o = open {
                    guard token == o.close else { continue } // a display delimiter or stray close: not our pair
                    let span = NSRange(location: o.run.range.location, length: NSMaxRange(r.range) - o.run.range.location)
                    if NSLocationInRange(utf16, span) {
                        let openLine = h.line(at: o.run.range.location)
                        guard ln - openLine <= 1 else { return nil } // spans more than two lines
                        return span
                    }
                    open = nil
                } else if token == "$" {
                    open = (r, "$")
                } else if token == "\\(" {
                    open = (r, "\\)")
                }
                // "$$", "\[", "\]", and a stray close with no opener: display math; ignored.
            }
        }
        return nil // no pair encloses `utf16` within the window (unclosed, or not inline math)
    }

    // MARK: quick info (hover)

    struct QuickInfo: Equatable {
        /// Monospaced headline (`\section`, `eq:main`, `ch/intro.tex`).
        var title: String
        /// What it is ("Command", "Label reference", …).
        var detail: String
        var documentation: String?
        /// Diagnostics at the position (message, then recovery/explanation lines).
        var diagnostics: [Diagnostic] = []
        /// The range the popover is anchored to.
        var range: NSRange

        struct Diagnostic: Equatable {
            var severity: RuntimeV1.Severity
            var message: String
            var lines: [String]
        }
    }

    /// `userDefinition` answers the user's own `\newcommand`/`\def` of a
    /// command name (ShellModel.definitionSummary); shown as a peek under
    /// the standard documentation.
    static func quickInfo(in text: NSString, at utf16: Int, marks: [EditorDiagnostics.Mark] = [],
                          highlighter: SyntaxHighlighter? = nil, userDefinition: (String) -> String? = { _ in nil },
                          context: HoverContext = .init()) -> QuickInfo? {
        let hits = marks.filter { NSLocationInRange(utf16, $0.nsRange) }
        let diagnostics = hits.map { m in
            QuickInfo.Diagnostic(severity: m.severity, message: m.shownMessage,
                                 lines: [m.recovery, m.explanation, m.carried?.line].compactMap { $0 })
        }.sorted { $0.severity == .error && $1.severity != .error }
        let token = token(in: text, at: utf16, highlighter: highlighter)
        switch token {
        case .command(let name, let range)?:
            let user = userDefinition(name)
            // The completion popover's resolver (CompletionPopup.documentation):
            // the hand-written line where one exists, else the compiler
            // inventory's, so every implemented command has a hover line.
            let doc = [CompletionPopup.documentation(forCommand: name), user.map { "Defined: " + $0 + " — ⌘-click to go there." }].compactMap { $0 }
            return QuickInfo(title: "\\" + name, detail: user != nil ? "User command" : CommandDocs.category(for: name),
                             documentation: doc.isEmpty ? nil : doc.joined(separator: "\n"), diagnostics: diagnostics, range: range)
        case .reference(let command, let key, let range)?:
            let isLabel = command == "label"
            let isCite = CommandDocs.citationCommands.contains(command)
            let detail = isLabel ? "Label" : isCite ? "Citation key" : "Label reference"
            // What the key points at, resolved from the buffer and the other
            // open documents (EditorHoverResolution.swift), above the
            // navigation hint — which is the part the reader already knew.
            var lines: [String] = []
            if isCite {
                if let entry = bibliographyEntry(forKey: key, in: text as String, context: context) {
                    lines.append(entry.summary)
                    if let path = entry.path { lines.append("in " + path) }
                } else {
                    lines.append("No bibliography entry found for this key.")
                }
                lines.append("⌘-click to go to the bibliography entry.")
            } else if isLabel {
                lines.append("Referenced with \\ref{\(key)}; ⌘-click a reference to come back here.")
            } else {
                if let target = labelTarget(forKey: key, in: text as String, context: context) {
                    lines.append(target.summary)
                } else {
                    lines.append("No \\label{\(key)} in this document or the open ones.")
                }
                lines.append("⌘-click to go to \\label{\(key)}.")
            }
            return QuickInfo(title: key, detail: detail, documentation: lines.joined(separator: "\n"),
                             diagnostics: diagnostics, range: range)
        case .file(let command, let path, let range)?:
            let detail = command == "includegraphics" ? "Graphics file" : ["usepackage", "RequirePackage"].contains(command) ? "Package"
                : command == "documentclass" ? "Document class" : "Input file"
            var doc: String?
            if command == "includegraphics" {
                doc = resolveGraphics(path, in: text as String, context: context).summary
            } else if ["input", "include", "subfile", "import", "subimport"].contains(command) {
                doc = "⌘-click to open the file."
            }
            return QuickInfo(title: path, detail: detail, documentation: doc, diagnostics: diagnostics, range: range)
        case .environment(let name, let range)?:
            return QuickInfo(title: name, detail: "Environment", documentation: CompletionPopup.documentation(forEnvironment: name),
                             diagnostics: diagnostics, range: range)
        case nil:
            guard let first = hits.first else { return nil }
            return QuickInfo(title: first.severity == .error ? "Error" : "Warning", detail: "Diagnostic", documentation: nil,
                             diagnostics: diagnostics, range: first.nsRange)
        }
    }

    // MARK: go to definition

    enum DefinitionTarget: Equatable {
        case label(key: String)
        case citation(key: String)
        case file(path: String, command: String)
        /// `\begin`/`\end` name: the matching partner.
        case environment(name: String)
        /// A control sequence: its `\newcommand`/`\def`/… definition (EditorNavigation.swift).
        case command(name: String)
    }

    /// What ⌘-click at `utf16` navigates to, or nil (plain text).
    static func definitionTarget(in text: NSString, at utf16: Int, highlighter: SyntaxHighlighter? = nil) -> DefinitionTarget? {
        switch token(in: text, at: utf16, highlighter: highlighter) {
        case .reference(let command, let key, _)?:
            return CommandDocs.citationCommands.contains(command) ? .citation(key: key) : .label(key: key)
        case .file(let command, let path, _)?:
            return .file(path: path, command: command)
        case .environment(let name, _)?:
            return .environment(name: name)
        case .command(let name, _)?:
            return name == "begin" || name == "end" ? nil : .command(name: name)
        default:
            return nil
        }
    }

    // MARK: Return key (shared: FlashTeXEditorCore/LaTeXEditing.swift)

    typealias NewlineInsertion = LaTeXEditing.NewlineInsertion
    typealias CommentToggle = LaTeXEditing.CommentToggle

    /// The Return-key insertion at `caret`; see `LaTeXEditing.newline`.
    static func newline(in text: NSString, caret: Int, indentUnit: String, closeEnvironments: Bool,
                        rules: EnvironmentEditingRules = .conventional, native: String? = nil) -> NewlineInsertion {
        LaTeXEditing.newline(in: text, caret: caret, indentUnit: indentUnit, closeEnvironments: closeEnvironments, rules: rules, native: native)
    }

    static func templateContinuation(in text: NSString, caret: Int, linePrefix prefix: String,
                                     rules: EnvironmentEditingRules) -> String? {
        LaTeXEditing.templateContinuation(in: text, caret: caret, linePrefix: prefix, rules: rules)
    }

    static func itemContinuation(inLinePrefix prefix: String) -> String? {
        LaTeXEditing.itemContinuation(inLinePrefix: prefix)
    }

    static func openingEnvironment(inLinePrefix prefix: String) -> String? {
        LaTeXEditing.openingEnvironment(inLinePrefix: prefix)
    }

    // MARK: ⌘/ line comment (shared)

    static func toggleComment(in text: NSString, selection: NSRange) -> CommentToggle? {
        LaTeXEditing.toggleComment(in: text, selection: selection)
    }

    static func occurrences(of needle: String, in text: NSString) -> Int {
        LaTeXEditing.occurrences(of: needle, in: text)
    }


    // MARK: command documentation

    enum CommandDocs {
        static let citationCommands: Set<String> = [
            "cite", "citep", "citet", "citeauthor", "citeyear", "citealp", "citealt", "nocite", "parencite", "textcite",
            "autocite", "footcite", "fullcite", "Cite", "Parencite", "Textcite", "Autocite",
        ]

        static func category(for name: String) -> String {
            if citationCommands.contains(name) { return "Citation command" }
            if SyntaxHighlighter.referenceCommands.contains(name) { return name == "label" ? "Label command" : "Reference command" }
            if kernelByName[name] != nil { return "Package-authoring command" }
            if SyntaxHighlighter.fileCommands.contains(name) { return "File command" }
            if SyntaxHighlighter.definitionCommands.contains(name) { return "Definition" }
            if name.count == 1, !(name.first?.isLetter ?? true) { return "Control symbol" }
            return "Command"
        }

        /// The hand-written line for `\name`: the document vocabulary first,
        /// then the package-authoring vocabulary (`kernel`).
        static func documentation(for name: String) -> String? { table[name] ?? kernelByName[name]?.documentation }

        /// One command of the package-authoring vocabulary (`kernel`).
        struct KernelCommand: Equatable {
            let name: String
            /// The argument shape as typed (`{package}[date]`), the source of
            /// the completion snippet (`Completion.argumentSnippet`).
            let arguments: String
            let documentation: String
        }

        /// What a `.sty`/`.cls` author types that a document author does not
        /// (ltclass.dtx, the `\makeatletter` kernel and the TeX primitives
        /// packages are written in), in the order completion offers them
        /// inside a package buffer: the file-level declarations, options,
        /// loading, conditionals, definitions, then messages. Each line is
        /// the hover's and the completion row's documentation. Kept apart
        /// from `table`: these are not in the compiler's inventory (it reads
        /// package files with its own expansion) and the drift gate on
        /// `table` must not see them.
        static let kernel: [KernelCommand] = [
            .init(name: "NeedsTeXFormat", arguments: "{LaTeX2e}", documentation: "\\NeedsTeXFormat{LaTeX2e}[date]: the format this file needs; the first line of a package or class."),
            .init(name: "ProvidesPackage", arguments: "{name}[date]", documentation: "\\ProvidesPackage{name}[yyyy/mm/dd vX.Y info]: names the package (must match the file) and its version line."),
            .init(name: "ProvidesClass", arguments: "{name}[date]", documentation: "\\ProvidesClass{name}[yyyy/mm/dd vX.Y info]: names the class (must match the file) and its version line."),
            .init(name: "ProvidesFile", arguments: "{name}[date]", documentation: "\\ProvidesFile{name}[info]: names any other file LaTeX loads (a .def, a .cfg)."),
            .init(name: "DeclareOption", arguments: "{option}{code}", documentation: "\\DeclareOption{option}{code}: what \\usepackage[option] runs; \\DeclareOption*{code} handles every other option (\\CurrentOption)."),
            .init(name: "CurrentOption", arguments: "", documentation: "The option being processed inside \\DeclareOption*{…}."),
            .init(name: "ExecuteOptions", arguments: "{options}", documentation: "\\ExecuteOptions{a,b}: runs the declared options' code as defaults, before \\ProcessOptions."),
            .init(name: "ProcessOptions", arguments: "", documentation: "\\ProcessOptions\\relax: runs the code of every option the user passed, in declaration order (\\ProcessOptions* in the order passed)."),
            .init(name: "OptionNotUsed", arguments: "", documentation: "Inside \\DeclareOption*: leaves the option unused so a later class can take it."),
            .init(name: "RequirePackage", arguments: "[options]{package}", documentation: "\\RequirePackage[options]{package}[date]: loads another package from inside a package or class (\\usepackage is for documents)."),
            .init(name: "RequirePackageWithOptions", arguments: "{package}", documentation: "\\RequirePackageWithOptions{package}: loads it with the options this package was given."),
            .init(name: "LoadClass", arguments: "[options]{class}", documentation: "\\LoadClass[options]{class}[date]: a class built on another one loads it here, after \\ProcessOptions."),
            .init(name: "LoadClassWithOptions", arguments: "{class}", documentation: "\\LoadClassWithOptions{class}: loads the parent class with every option this class was given."),
            .init(name: "PassOptionsToPackage", arguments: "{options}{package}", documentation: "\\PassOptionsToPackage{options}{package}: adds options for a package loaded later (avoids an option clash)."),
            .init(name: "PassOptionsToClass", arguments: "{options}{class}", documentation: "\\PassOptionsToClass{options}{class}: adds options for the class loaded by \\LoadClass."),
            .init(name: "@ifpackageloaded", arguments: "{package}{yes}{no}", documentation: "\\@ifpackageloaded{package}{yes}{no}: branches on whether the package is loaded (after \\begin{document}: \\AtBeginDocument)."),
            .init(name: "@ifclassloaded", arguments: "{class}{yes}{no}", documentation: "\\@ifclassloaded{class}{yes}{no}: branches on the document class."),
            .init(name: "@ifpackagewith", arguments: "{package}{options}{yes}{no}", documentation: "\\@ifpackagewith{package}{options}{yes}{no}: whether the package was loaded with those options."),
            .init(name: "IfFileExists", arguments: "{file}{yes}{no}", documentation: "\\IfFileExists{file}{yes}{no}: branches on whether LaTeX can find the file."),
            .init(name: "InputIfFileExists", arguments: "{file}{yes}{no}", documentation: "\\InputIfFileExists{file}{then}{else}: inputs the file when it exists (a .cfg override)."),
            .init(name: "AtEndOfPackage", arguments: "{code}", documentation: "\\AtEndOfPackage{code}: runs the code when the package finishes loading."),
            .init(name: "AtEndOfClass", arguments: "{code}", documentation: "\\AtEndOfClass{code}: runs the code when the class finishes loading."),
            .init(name: "AtBeginDocument", arguments: "{code}", documentation: "\\AtBeginDocument{code}: runs the code at \\begin{document}, after every package is loaded."),
            .init(name: "AtEndDocument", arguments: "{code}", documentation: "\\AtEndDocument{code}: runs the code at \\end{document}."),
            .init(name: "newcommand", arguments: "{\\name}[n]{body}", documentation: "\\newcommand{\\name}[n]{body}: defines a macro with n arguments (#1 … #n); an error if it exists."),
            .init(name: "DeclareRobustCommand", arguments: "{\\name}[n]{body}", documentation: "\\DeclareRobustCommand{\\name}[n]{body}: a macro safe in moving arguments (captions, headings); redefines silently."),
            .init(name: "def", arguments: "\\name{body}", documentation: "\\def\\name#1#2{body}: TeX's primitive definition with a parameter text; no check that \\name is free."),
            .init(name: "edef", arguments: "\\name{body}", documentation: "\\edef\\name{body}: defines \\name as the full expansion of body now."),
            .init(name: "gdef", arguments: "\\name{body}", documentation: "\\gdef\\name{body}: \\def, global."),
            .init(name: "xdef", arguments: "\\name{body}", documentation: "\\xdef\\name{body}: \\edef, global."),
            .init(name: "let", arguments: "\\name=\\other", documentation: "\\let\\name=\\other: \\name becomes what \\other is now (a copy, not a call)."),
            .init(name: "csname", arguments: "", documentation: "\\csname name\\endcsname: the control sequence built from the text in between (\\relax if undefined)."),
            .init(name: "endcsname", arguments: "", documentation: "Closes \\csname."),
            .init(name: "@namedef", arguments: "{name}{body}", documentation: "\\@namedef{name}{body}: \\def of the control sequence called name (built with \\csname)."),
            .init(name: "@nameuse", arguments: "{name}", documentation: "\\@nameuse{name}: calls the control sequence called name."),
            .init(name: "@ifundefined", arguments: "{name}{yes}{no}", documentation: "\\@ifundefined{name}{yes}{no}: branches on whether \\name is undefined (or \\relax)."),
            .init(name: "@ifnextchar", arguments: "x{yes}{no}", documentation: "\\@ifnextchar x{yes}{no}: peeks at the next token — how optional arguments are parsed."),
            .init(name: "@ifstar", arguments: "{starred}{plain}", documentation: "\\@ifstar{starred}{plain}: branches on a following * (a starred command variant)."),
            .init(name: "expandafter", arguments: "", documentation: "\\expandafter\\a\\b: expands \\b one step before \\a is read."),
            .init(name: "noexpand", arguments: "", documentation: "\\noexpand\\x: inside \\edef, keeps \\x unexpanded."),
            .init(name: "newif", arguments: "\\ifname", documentation: "\\newif\\ifname: declares a switch with \\nametrue, \\namefalse and \\ifname … \\else … \\fi."),
            .init(name: "ifx", arguments: "", documentation: "\\ifx\\a\\b … \\else … \\fi: true when the two tokens are the same (macros: same expansion)."),
            .init(name: "ifdefined", arguments: "", documentation: "\\ifdefined\\x … \\fi: true when \\x is defined (e-TeX)."),
            .init(name: "fi", arguments: "", documentation: "Closes an \\if…."),
            .init(name: "else", arguments: "", documentation: "The else branch of an \\if…."),
            .init(name: "relax", arguments: "", documentation: "Does nothing; ends a number or an argument scan (\\ProcessOptions\\relax)."),
            .init(name: "newtoks", arguments: "\\name", documentation: "\\newtoks\\name: a token register (\\name={…}, \\the\\name)."),
            .init(name: "newdimen", arguments: "\\name", documentation: "\\newdimen\\name: a dimension register."),
            .init(name: "newskip", arguments: "\\name", documentation: "\\newskip\\name: a glue register."),
            .init(name: "newcount", arguments: "\\name", documentation: "\\newcount\\name: a count register."),
            .init(name: "@tempdima", arguments: "", documentation: "Scratch dimension register (with \\@tempdimb, \\@tempdimc); never rely on it across macros."),
            .init(name: "@tempcnta", arguments: "", documentation: "Scratch count register (with \\@tempcntb)."),
            .init(name: "@tempboxa", arguments: "", documentation: "Scratch box register."),
            .init(name: "@empty", arguments: "", documentation: "The empty macro; compare with \\ifx\\x\\@empty."),
            .init(name: "@gobble", arguments: "", documentation: "\\@gobble{x}: discards one argument (\\@gobbletwo two)."),
            .init(name: "@firstofone", arguments: "", documentation: "\\@firstofone{x}: x (\\@firstoftwo, \\@secondoftwo pick one of two)."),
            .init(name: "PackageWarning", arguments: "{package}{text}", documentation: "\\PackageWarning{package}{text}: a warning on the terminal and in the log, with the line number (\\PackageWarningNoLine without)."),
            .init(name: "PackageError", arguments: "{package}{text}{help}", documentation: "\\PackageError{package}{text}{help}: stops with an error; help is shown on ?."),
            .init(name: "PackageInfo", arguments: "{package}{text}", documentation: "\\PackageInfo{package}{text}: a note in the log only."),
            .init(name: "ClassWarning", arguments: "{class}{text}", documentation: "\\ClassWarning{class}{text}: a warning with the line number (\\ClassWarningNoLine without)."),
            .init(name: "ClassError", arguments: "{class}{text}{help}", documentation: "\\ClassError{class}{text}{help}: stops with an error."),
            .init(name: "ClassInfo", arguments: "{class}{text}", documentation: "\\ClassInfo{class}{text}: a note in the log only."),
            .init(name: "typeout", arguments: "{text}", documentation: "\\typeout{text}: writes the text to the terminal and the log."),
            .init(name: "MessageBreak", arguments: "", documentation: "A line break inside a \\PackageWarning/\\PackageError text."),
        ]

        static let kernelByName: [String: KernelCommand] = Dictionary(kernel.map { ($0.name, $0) }, uniquingKeysWith: { a, _ in a })

        /// Standard LaTeX commands and environments the hover documents
        /// although the bundled vocabulary does not list them: control
        /// symbols (`\\`, `\,`, `\%`), which the probe does not measure,
        /// commands of classes other than article (`\chapter`, `\part`), and
        /// kernel commands the annotations do not present (`\def`,
        /// `\newline`). Every other `table` / `environments` key names a
        /// command or environment of the vocabulary
        /// (`Completion.Vocabulary.inventory`;
        /// `CompletionTests.testCommandDocsNameOnlyKnownCommands`), and a name
        /// listed here must leave the list once the vocabulary lists it.
        static let beyondCompiler: Set<String> = [
            "chapter", "part", "def", "newline", "\\", ",", "%", "$", "&", "#", "_", "{", "}",
        ]
        static let environmentsBeyondCompiler: Set<String> = [
            "abstract", "lstlisting", "minted", "theorem", "frame",
        ]

        static func environmentDocumentation(for name: String) -> String? {
            let base = name.hasSuffix("*") ? String(name.dropLast()) : name
            guard let doc = environments[base] else { return nil }
            return name.hasSuffix("*") ? doc + " Starred: unnumbered." : doc
        }

        static let environments: [String: String] = [
            "document": "The document body; everything typeset goes between \\begin{document} and \\end{document}.",
            "equation": "One numbered displayed equation.",
            "align": "Aligned equations, one per line, aligned at &; each line numbered.",
            "gather": "Centred displayed equations, one per line.",
            "multline": "One long equation split over lines: first line left, last line right.",
            "cases": "Piecewise definition with a left brace: value & condition rows.",
            "pmatrix": "Matrix in parentheses; rows end with \\\\, cells separated by &.",
            "bmatrix": "Matrix in square brackets.",
            "matrix": "Matrix without delimiters.",
            "itemize": "Bulleted list of \\item entries.",
            "enumerate": "Numbered list of \\item entries.",
            "description": "List of \\item[term] entries.",
            "figure": "Floating figure; use \\centering, \\includegraphics, \\caption and \\label inside.",
            "table": "Floating table; wrap a tabular in it with \\caption and \\label.",
            "tabular": "Table body: column spec such as {lcr}, cells separated by &, rows by \\\\.",
            "center": "Centred lines.",
            "abstract": "The abstract, typeset before the first section.",
            "verbatim": "Typeset exactly as written, in a monospaced font; no commands are interpreted.",
            "lstlisting": "Source-code listing (listings package); the language comes from the options.",
            "minted": "Source-code listing highlighted by Pygments (minted package).",
            "theorem": "A numbered theorem (declared with \\newtheorem).",
            "proof": "A proof, ended with a QED mark (amsthm).",
            "quote": "An indented quotation.",
            "tikzpicture": "A TikZ drawing.",
            "array": "Math-mode table with a column spec, like tabular.",
            "split": "Splits one numbered equation over aligned lines (inside equation).",
            "aligned": "Aligned block usable inside another math environment.",
            "subequations": "Numbers the equations inside as 1a, 1b, ….",
            "minipage": "A box of the given width in which paragraphs are typeset.",
            "frame": "Rule-bordered box around its body: \\fboxrule rule, \\fboxsep padding, in the current colour.",
            "comment": "Everything inside is skipped (comment package).",
        ]

        static let table: [String: String] = [
            "documentclass": "\\documentclass[options]{class}: the document type (article, report, book, beamer, …).",
            "usepackage": "\\usepackage[options]{package}: loads a package in the preamble.",
            "begin": "\\begin{env}: opens an environment; closed by the matching \\end{env}.",
            "end": "\\end{env}: closes the innermost open environment of that name.",
            "section": "\\section{title}: a numbered section heading. \\section* is unnumbered.",
            "subsection": "\\subsection{title}: a numbered subsection heading.",
            "subsubsection": "\\subsubsection{title}: a third-level heading.",
            "chapter": "\\chapter{title}: a chapter heading (report and book classes).",
            "part": "\\part{title}: a part heading, above chapters.",
            "paragraph": "\\paragraph{title}: a run-in heading.",
            "title": "\\title{text}: the document title, typeset by \\maketitle.",
            "author": "\\author{names}: the author line, typeset by \\maketitle; separate authors with \\and.",
            "date": "\\date{text}: the date for \\maketitle (\\today for the current date).",
            "maketitle": "Typesets the title block from \\title, \\author and \\date.",
            "tableofcontents": "Inserts the table of contents (needs a second run).",
            "label": "\\label{key}: names the current section, equation, figure or table for \\ref.",
            "ref": "\\ref{key}: the number of the labelled item.",
            "eqref": "\\eqref{key}: the equation number in parentheses (amsmath).",
            "pageref": "\\pageref{key}: the page of the labelled item.",
            "autoref": "\\autoref{key}: the item's type and number, e.g. \"Section 2\" (hyperref).",
            "cref": "\\cref{key}: the item's type and number (cleveref); \\Cref capitalises.",
            "cite": "\\cite[note]{keys}: cites bibliography entries by key.",
            "citep": "\\citep{keys}: parenthetical citation (natbib).",
            "citet": "\\citet{keys}: textual citation, \"Author (year)\" (natbib).",
            "bibliography": "\\bibliography{file}: the BibTeX database(s) and where the list is printed.",
            "bibliographystyle": "\\bibliographystyle{style}: the BibTeX style (plain, abbrv, alpha, …).",
            "input": "\\input{file}: inserts the file's contents here, as if typed.",
            "include": "\\include{file}: inserts the file on a new page; pairs with \\includeonly.",
            "includegraphics": "\\includegraphics[width=…]{file}: places an image (graphicx).",
            "caption": "\\caption{text}: the caption of a figure or table; put \\label after it.",
            "centering": "Centres the rest of the current group (use inside figure/table).",
            "textbf": "\\textbf{text}: bold.",
            "textit": "\\textit{text}: italic.",
            "emph": "\\emph{text}: emphasis (italic, upright inside italic).",
            "texttt": "\\texttt{text}: monospaced.",
            "textsc": "\\textsc{text}: small capitals.",
            "underline": "\\underline{text}: underlined.",
            "item": "\\item: the next list entry; \\item[label] gives it a custom label.",
            "footnote": "\\footnote{text}: a numbered footnote.",
            "newcommand": "\\newcommand{\\name}[n]{body}: defines a macro with n arguments (#1 … #n).",
            "renewcommand": "\\renewcommand{\\name}[n]{body}: redefines an existing macro.",
            "providecommand": "\\providecommand{\\name}{body}: defines the macro only if it does not exist.",
            "newenvironment": "\\newenvironment{name}{begin}{end}: defines an environment.",
            "newtheorem": "\\newtheorem{name}{Title}: declares a theorem-like environment.",
            "DeclareMathOperator": "\\DeclareMathOperator{\\name}{text}: an upright operator like \\sin.",
            "def": "\\def\\name{body}: TeX primitive macro definition (prefer \\newcommand).",
            "frac": "\\frac{num}{den}: a fraction.",
            "dfrac": "\\dfrac{num}{den}: a display-style fraction (amsmath).",
            "sqrt": "\\sqrt[n]{x}: a (nth) root.",
            "sum": "Summation sign; limits with _{…}^{…}.",
            "prod": "Product sign; limits with _{…}^{…}.",
            "int": "Integral sign; limits with _{…}^{…}.",
            "lim": "Limit operator; the subscript goes below in display style.",
            "infty": "∞",
            "alpha": "α", "beta": "β", "gamma": "γ", "delta": "δ", "epsilon": "ϵ", "varepsilon": "ε", "theta": "θ", "lambda": "λ",
            "mu": "μ", "pi": "π", "sigma": "σ", "phi": "ϕ", "varphi": "φ", "omega": "ω", "Omega": "Ω", "Delta": "Δ", "Sigma": "Σ",
            "cdot": "·  (multiplication dot)", "times": "×", "leq": "≤", "geq": "≥", "neq": "≠", "approx": "≈", "equiv": "≡",
            "in": "∈", "subset": "⊂", "subseteq": "⊆", "cup": "∪", "cap": "∩", "forall": "∀", "exists": "∃", "rightarrow": "→", "to": "→",
            "Rightarrow": "⇒", "leftarrow": "←", "Leftrightarrow": "⇔", "partial": "∂", "nabla": "∇", "pm": "±", "ldots": "…", "cdots": "⋯",
            "mathbb": "\\mathbb{R}: blackboard bold (amssymb).",
            "mathbf": "\\mathbf{x}: bold math.",
            "mathrm": "\\mathrm{d}: upright math.",
            "mathcal": "\\mathcal{L}: calligraphic capitals.",
            "text": "\\text{words}: text inside math (amsmath).",
            "left": "\\left( … \\right): delimiters sized to the content.",
            "right": "Closes a \\left delimiter.",
            "hat": "\\hat{x}: a hat accent.", "bar": "\\bar{x}: a bar accent.", "vec": "\\vec{x}: an arrow accent.",
            "operatorname": "\\operatorname{name}: an upright operator (amsmath).",
            "binom": "\\binom{n}{k}: a binomial coefficient (amsmath).",
            "quad": "A 1 em horizontal space.", "qquad": "A 2 em horizontal space.",
            "hspace": "\\hspace{length}: horizontal space.", "vspace": "\\vspace{length}: vertical space.",
            "newpage": "Starts a new page.", "clearpage": "Ends the page and flushes pending floats.",
            "noindent": "Suppresses the paragraph indent.",
            "linebreak": "Breaks the line (justified).", "newline": "Breaks the line (ragged).",
            "\\": "Line break; \\\\[length] adds vertical space.",
            "hline": "A horizontal rule in a tabular.",
            "toprule": "The top rule of a booktabs table.", "midrule": "A booktabs rule between header and body.", "bottomrule": "The bottom rule of a booktabs table.",
            "multicolumn": "\\multicolumn{n}{align}{text}: a cell spanning n columns.",
            "verb": "\\verb|text|: inline verbatim between any two identical delimiters.",
            "url": "\\url{address}: a typeset (and linked) URL.",
            "href": "\\href{url}{text}: a hyperlink (hyperref).",
            "today": "The current date.",
            "LaTeX": "The LaTeX logo.", "TeX": "The TeX logo.",
            "%": "A literal percent sign.", "$": "A literal dollar sign.", "&": "A literal ampersand.", "#": "A literal hash.",
            "_": "A literal underscore.", "{": "A literal left brace.", "}": "A literal right brace.", ",": "A thin space (math and text).",
            "setlength": "\\setlength{\\parameter}{length}: sets a length such as \\parindent.",
            "geometry": "\\geometry{options}: page margins (geometry package).",
            "graphicspath": "\\graphicspath{{dir/}}: where \\includegraphics looks for files.",
            "pagestyle": "\\pagestyle{style}: headers and footers (plain, empty, headings).",
            "onehalfspacing": "1.5 line spacing (setspace).", "doublespacing": "Double line spacing (setspace).",
        ]
    }
}

// MARK: - line-number gutter

/// Line numbers and diagnostic markers beside the editor (an `NSRulerView`
/// installed as the scroll view's vertical ruler). Line numbers come from
/// the syntax model's line table (binary search per visible line, never a
/// scan of the buffer); only the visible fragments are drawn.
@MainActor
final class LineNumberGutter: NSRulerView {
    /// Line index → worst severity on that line.
    private(set) var severities: [Int: RuntimeV1.Severity] = [:]
    /// Lines whose only marks are FlashTeX gaps (`EditorDiagnostics.isGap`):
    /// a faint grey tick, never a red or orange dot.
    private(set) var gapLines: Set<Int> = []
    /// Lines with a diagnostic that carries a mechanical fix (Tab at the
    /// caret applies it): ringed in the accent so the affordance is visible
    /// from the gutter, not colour-alone (the ring is a second shape).
    private(set) var fixLines: Set<Int> = []
    /// Current line (caret), highlighted in the gutter.
    var currentLine: Int? { didSet { if currentLine != oldValue { setNeedsRedraw() } } }
    /// Hybrid relative numbering for Vim users (`EditorPreferences.relativeLineNumbers`,
    /// off by default and independent of whether Vim keybindings are on).
    var relativeLineNumbers = false { didSet { if relativeLineNumbers != oldValue { setNeedsRedraw() } } }
    /// Line indices (0-based) that start a foldable region (EditorFolding.swift).
    var foldableLines: Set<Int> = [] { didSet { if foldableLines != oldValue { setNeedsRedraw() } } }
    /// Line indices that are currently folded.
    var foldedLines: Set<Int> = [] { didSet { if foldedLines != oldValue { setNeedsRedraw() } } }
    /// The pointer is over the gutter: the open folds' arrows are drawn then
    /// only (a folded line keeps its own always). Folding needs no pointer:
    /// Editor > Fold and Unfold (⌘⌥← and ⌘⌥→) act on the caret's region.
    private(set) var pointerInside = false {
        didSet { if pointerInside != oldValue, !foldableLines.isEmpty { setNeedsRedraw() } }
    }
    /// Toggle the fold whose header is this 0-based line.
    var onToggleFold: ((Int) -> Void)?
    /// Test seam, like `CaretFollow.enabledOverride`: a hosted editor reads the
    /// shared preferences, which a test cannot inject into. Set it in `setUp`
    /// and clear it in `tearDown`.
    nonisolated(unsafe) static var relativeOverride: Bool?
    /// The model that answers "which line is this offset on".
    var lineTable: (() -> SyntaxHighlighter)?
    private var digits = 2
    /// Counts the times the gutter has asked to be redrawn. `needsDisplay` is
    /// not observable from a test — AppKit re-dirties a view that is in a
    /// window, and ignores the flag on a view that is not — so the request
    /// itself is counted, which is the thing the caller controls.
    private(set) var redrawRequests = 0

    private func setNeedsRedraw() {
        redrawRequests += 1
        needsDisplay = true
    }

    /// Redraws after an edit that moved lines (SourceEditorView's
    /// textDidChange, CompletingTextView's edit tail); counted for tests.
    private(set) var editRedraws = 0
    /// Lines (or runs of lines) not labelled because they are folded (tests).
    private(set) var labelsSkippedAsFolded = 0
    /// Labels drawn by the last `drawHashMarksAndLabels` (tests).
    private(set) var labelsDrawn = 0
    /// Fold arrows drawn by the last `drawHashMarksAndLabels` (tests).
    private(set) var foldMarksDrawn = 0
    func redrawAfterEdit() {
        editRedraws += 1
        needsDisplay = true
    }

    /// The text view's width when last seen: the layout re-wraps when it
    /// changes, so every number moves (#2753).
    private var clientWidth: CGFloat?
    /// Redraws after the text view's width changed (tests, evidence).
    private(set) var resizeRedraws = 0

    /// A wider or narrower text view re-wraps its lines, so the numbers move
    /// to other rows. Nothing else redrew the gutter then: after a window
    /// grow it kept the old wrapping (numbers next to the wrong rows, past
    /// the last line) until the caret moved; scrolling copies the ruler's
    /// old pixels and redraws only the exposed strip (#2753).
    override var clientView: NSView? {
        didSet { if clientView !== oldValue { observe(clientView, instead: oldValue) } }
    }

    private func observe(_ view: NSView?, instead old: NSView?) {
        let center = NotificationCenter.default
        if let old { center.removeObserver(self, name: NSView.frameDidChangeNotification, object: old) }
        clientWidth = view?.frame.width
        guard let view else { return }
        view.postsFrameChangedNotifications = true
        center.removeObserver(self, name: NSView.frameDidChangeNotification, object: view) // once, however it was set
        center.addObserver(self, selector: #selector(clientFrameChanged(_:)), name: NSView.frameDidChangeNotification, object: view)
    }

    @objc private func clientFrameChanged(_ note: Notification) {
        guard let width = clientView?.frame.width, width != clientWidth else { return }
        clientWidth = width
        resizeRedraws += 1
        setNeedsRedraw()
    }

    init(scrollView: NSScrollView) {
        super.init(scrollView: scrollView, orientation: .verticalRuler)
        clientView = scrollView.documentView
        observe(clientView, instead: nil) // (property observers may not run from init)
        ruleThickness = 40
        // macOS 14+ defaults `clipsToBounds` to false, and the ruler's
        // full-bounds background/hairline fill can paint outside the scroll
        // view during layout passes — observed as the gutter separator
        // bleeding up through the document tab strip (owner report).
        clipsToBounds = true
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
    }

    @available(*, unavailable) required init(coder: NSCoder) { fatalError() }

    override func mouseEntered(with event: NSEvent) { pointerInside = true }
    override func mouseExited(with event: NSEvent) { pointerInside = false }

    var textView: NSTextView? { clientView as? NSTextView }

    /// Recomputes the marker per line from `marks` (errors win).
    func update(marks: [EditorDiagnostics.Mark]) {
        guard let table = lineTable?() else { return }
        var result: [Int: RuntimeV1.Severity] = [:]
        var gaps: Set<Int> = []
        var fixes: Set<Int> = []
        for mark in marks {
            guard mark.nsRange.location >= 0, mark.nsRange.location <= table.length else { continue }
            let line = table.line(at: mark.nsRange.location)
            if mark.hasFix { fixes.insert(line) }
            if mark.isGap { gaps.insert(line); continue }
            if result[line] != .error { result[line] = mark.severity }
        }
        if result != severities || gaps != gapLines || fixes != fixLines {
            severities = result; gapLines = gaps; fixLines = fixes; setNeedsRedraw()
        }
    }

    /// Left to right: the problem dots, the line numbers, and the fold
    /// arrows beside the text. The dot covered the arrow of a heading with a
    /// problem, which could not be seen or clicked then.
    static let dotColumn: CGFloat = 20
    static let dotFrame = (x: CGFloat(4), size: CGFloat(7))
    /// The ring around a dot whose problem has a fix: its gap and thickness.
    static let fixRing = (inset: CGFloat(2), width: CGFloat(1.5))
    static let foldColumn: CGFloat = 14

    /// Adjusts the width to the line count and the editor font.
    func layoutIfNeeded(lineCount: Int) {
        let wanted = max(2, String(lineCount).count)
        let font = numberFont
        let digitWidth = ("8" as NSString).size(withAttributes: [.font: font]).width
        let thickness = ceil(CGFloat(wanted) * digitWidth + Self.dotColumn + Self.foldColumn)
        if wanted != digits || abs(thickness - ruleThickness) > 0.5 {
            digits = wanted
            ruleThickness = thickness
            setNeedsRedraw()
        }
    }

    /// The label for logical line `line` (0-based), given the caret's line.
    ///
    /// Vim's hybrid `number` + `relativenumber`: the caret's own line keeps its
    /// absolute number, so you always know where you are, while every other
    /// line shows its distance in *logical* lines — the count `5j` and `3k`
    /// take. Plain `relativenumber` would print `0` on the current line, which
    /// is the less useful of the two and not what most people mean by this.
    /// Falls back to absolute numbering when there is no caret line.
    static func label(line: Int, currentLine: Int?, relative: Bool) -> String {
        guard relative, let current = currentLine, line != current else { return String(line + 1) }
        return String(abs(line - current))
    }

    var numberFont: NSFont {
        let size = max(9, (textView?.font?.pointSize ?? 13) - 1.5)
        return NSFont.monospacedDigitSystemFont(ofSize: size, weight: .regular)
    }

    override func drawHashMarksAndLabels(in rect: NSRect) {
        guard let tv = textView, let lm = tv.layoutManager, let container = tv.textContainer, let table = lineTable?() else { return }
        SyntaxTheme.gutterBackground.setFill() // the editor theme's gutter ground (EditorThemes.swift)
        bounds.fill()
        // Hairline separator.
        DS.NSColors.gutterHairline.setFill()
        NSRect(x: bounds.maxX - 1, y: bounds.minY, width: 1, height: bounds.height).fill()

        let visible = tv.visibleRect
        let glyphs = lm.glyphRange(forBoundingRect: visible, in: container)
        let chars = lm.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        let length = tv.textStorage?.length ?? 0
        guard table.length == length else { return }
        let font = numberFont
        let numberAttrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: SyntaxTheme.gutterText]
        let currentAttrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: SyntaxTheme.gutterCurrentText]
        var line = table.line(at: chars.location)
        labelsDrawn = 0
        foldMarksDrawn = 0
        let numberRight = bounds.maxX - Self.foldColumn
        let inset = tv.textContainerInset
        let folds = (tv as? CompletingTextView)?.folds
        while line < table.lineCount {
            let start = table.lineStarts[line]
            if start > NSMaxRange(chars) || (start == length && length > 0 && line > 0 && tv.textStorage?.string.hasSuffix("\n") == false) { break }
            // A folded line has no row of its own: its glyphs are null, and
            // the fragment it maps to is the next shown line's, so its number
            // was drawn over that line's (#2766). Skip to the first line
            // after the hidden text.
            if let folds, !folds.isEmpty, start < length, let end = folds.hiddenEnd(containing: start) {
                labelsSkippedAsFolded += 1
                guard end < length else { break }
                var next = table.line(at: end)
                if table.lineStarts[next] < end { next += 1 } // its start is hidden too: shown on the header's row
                line = max(next, line + 1)
                continue
            }
            let fragment: NSRect
            if start < length {
                let g = lm.glyphIndexForCharacter(at: start)
                guard g < lm.numberOfGlyphs else { break }
                fragment = lm.lineFragmentRect(forGlyphAt: g, effectiveRange: nil)
            } else {
                fragment = lm.extraLineFragmentRect
                if fragment.isEmpty { break }
            }
            let inText = fragment.offsetBy(dx: inset.width, dy: inset.height)
            let inRuler = convert(inText, from: tv)
            guard inRuler.maxY >= rect.minY - 20, inRuler.minY <= rect.maxY + 20 else {
                if inRuler.minY > rect.maxY + 20 { break }
                line += 1; continue
            }
            let label = Self.label(line: line, currentLine: currentLine, relative: relativeLineNumbers) as NSString
            let attrs = line == currentLine ? currentAttrs : numberAttrs
            let size = label.size(withAttributes: attrs)
            let baselineAdjust = (fragment.height - size.height) / 2
            label.draw(at: NSPoint(x: numberRight - size.width, y: inRuler.minY + baselineAdjust), withAttributes: attrs)
            labelsDrawn += 1
            if foldableLines.contains(line), pointerInside || foldedLines.contains(line) {
                drawFoldMark(folded: foldedLines.contains(line), midY: inRuler.midY)
                foldMarksDrawn += 1
            }
            if let severity = severities[line] {
                let d = Self.dotFrame.size
                let dot = NSRect(x: Self.dotFrame.x, y: inRuler.midY - d / 2, width: d, height: d)
                (severity == .error ? DS.NSColors.severityError : DS.NSColors.severityWarning).setFill()
                Self.problemMark(severity, in: dot).fill()
                if fixLines.contains(line) {
                    // Fix available: an accent ring around the dot (shape, not
                    // colour alone). Tab with the caret on the line applies it.
                    DS.NSColors.fixRing.setStroke()
                    let ring = NSBezierPath(ovalIn: dot.insetBy(dx: -Self.fixRing.inset, dy: -Self.fixRing.inset))
                    ring.lineWidth = Self.fixRing.width
                    ring.stroke()
                }
            } else if gapLines.contains(line) {
                DS.NSColors.gapDot.setFill()
                NSBezierPath(ovalIn: NSRect(x: Self.dotFrame.x + Self.dotFrame.size / 2 - 2, y: inRuler.midY - 2, width: 4, height: 4)).fill()
            }
            line += 1
        }
    }

    /// A problem's mark: a disc for an error, a triangle for a warning, so
    /// that the two differ in more than their colour.
    static func problemMark(_ severity: RuntimeV1.Severity, in box: NSRect) -> NSBezierPath {
        guard severity != .error else { return NSBezierPath(ovalIn: box) }
        let path = NSBezierPath() // (the ruler is flipped: minY is the top)
        path.move(to: NSPoint(x: box.midX, y: box.minY))
        path.line(to: NSPoint(x: box.maxX, y: box.maxY - 0.5))
        path.line(to: NSPoint(x: box.minX, y: box.maxY - 0.5))
        path.close()
        return path
    }

    /// Disclosure triangle beside the text: collapsed ▶ when folded, ▼ when open.
    private func drawFoldMark(folded: Bool, midY: CGFloat) {
        let r = NSRect(x: bounds.maxX - Self.foldColumn + 3, y: midY - 4, width: 8, height: 8)
        DS.NSColors.gutterGlyph.setFill()
        let path = NSBezierPath()
        if folded {
            path.move(to: NSPoint(x: r.minX + 1, y: r.minY + 1))
            path.line(to: NSPoint(x: r.maxX - 1, y: r.midY))
            path.line(to: NSPoint(x: r.minX + 1, y: r.maxY - 1))
        } else {
            path.move(to: NSPoint(x: r.minX + 1, y: r.minY + 2))
            path.line(to: NSPoint(x: r.maxX - 1, y: r.minY + 2))
            path.line(to: NSPoint(x: r.midX, y: r.maxY - 1))
        }
        path.close()
        path.fill()
    }

    override func mouseDown(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        guard p.x >= bounds.maxX - Self.foldColumn, let onToggleFold, let tv = textView, let lm = tv.layoutManager,
              let container = tv.textContainer, let table = lineTable?() else {
            super.mouseDown(with: event); return
        }
        let inText = convert(p, to: tv)
        let index = tv.characterIndexForInsertion(at: NSPoint(x: tv.visibleRect.minX + 1, y: inText.y))
        _ = (lm, container)
        let line = table.line(at: min(index, max(0, table.length - 1)))
        guard foldableLines.contains(line) else { super.mouseDown(with: event); return }
        onToggleFold(line)
    }
}

// MARK: - hover popover

/// Quick-info popover after the pointer rests on a token or diagnostic.
/// The owner installs it on the text view and answers `info(at:)`; the
/// popover closes on pointer exit, any key, text change or scroll.
@MainActor
final class HoverController: NSResponder {
    static let delay: TimeInterval = 0.45
    var info: (Int) -> EditorIntelligence.QuickInfo? = { _ in nil }
    /// Inline math preview (EngineV3MathHover.swift): the formula's cropped
    /// bitmap and its range, when `index` is inside one. Tried before `info`,
    /// so a formula's crop wins over a command's quick info inside it (e.g.
    /// `\alpha`); the owner's closure already applies the staleness and
    /// the "reads only the current bitmap" rule, so nil here just means "no
    /// preview" — hover falls back to `info`.
    var mathPreview: (Int) -> (image: CGImage, range: NSRange)? = { _ in nil }
    private weak var textView: NSTextView?
    private var trackingArea: NSTrackingArea?
    private var timer: Timer?
    private var popover: NSPopover?
    /// Range of the token the open popover describes.
    private(set) var shownRange: NSRange?
    /// Evidence for tests: infos presented.
    private(set) var presented: [EditorIntelligence.QuickInfo] = []
    /// Evidence for tests: math-preview ranges presented.
    private(set) var presentedMathPreviews: [NSRange] = []
    private var lastPoint: NSPoint = .zero

    func install(on tv: NSTextView) {
        textView = tv
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self, userInfo: nil)
        tv.addTrackingArea(area)
        trackingArea = area
    }

    override func mouseMoved(with event: NSEvent) {
        guard let tv = textView else { return }
        lastPoint = tv.convert(event.locationInWindow, from: nil)
        if let shownRange, let index = characterIndex(at: lastPoint), NSLocationInRange(index, shownRange) { return }
        dismiss()
        timer?.invalidate()
        let t = Timer(timeInterval: Self.delay, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.fire() } }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    override func mouseExited(with event: NSEvent) { timer?.invalidate(); dismiss() }

    func dismiss() {
        timer?.invalidate()
        guard let popover else { return }
        popover.close()
        self.popover = nil
        shownRange = nil
    }

    /// Character index under `point` (text-view coordinates), nil when the
    /// point is beside the text rather than on a glyph.
    func characterIndex(at point: NSPoint) -> Int? {
        guard let tv = textView, let lm = tv.layoutManager, let container = tv.textContainer else { return nil }
        let inContainer = NSPoint(x: point.x - tv.textContainerInset.width, y: point.y - tv.textContainerInset.height)
        var fraction: CGFloat = 0
        let glyph = lm.glyphIndex(for: inContainer, in: container, fractionOfDistanceThroughGlyph: &fraction)
        guard glyph < lm.numberOfGlyphs else { return nil }
        let rect = lm.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: container)
        guard rect.insetBy(dx: -2, dy: -2).contains(inContainer) else { return nil }
        return lm.characterIndexForGlyph(at: glyph)
    }

    private func fire() {
        guard let tv = textView, tv.window != nil, !tv.hasMarkedText(), let index = characterIndex(at: lastPoint) else { return }
        if let math = mathPreview(index) {
            presentMathPreview(math.image, range: math.range, in: tv)
        } else if let info = info(index) {
            present(info, in: tv)
        }
    }

    func present(_ info: EditorIntelligence.QuickInfo, in tv: NSTextView) {
        presentContent(Self.fittedHost(QuickInfoView(info: info)), range: info.range, in: tv)
        presented.append(info)
        if presented.count > 32 { presented.removeFirst(presented.count - 32) }
    }

    /// Anchors `controller`'s view over `range`, replacing whatever popover
    /// is open — the one hover-popover slot every hover surface shares (a
    /// math preview and quick info never show at once).
    func presentContent(_ controller: NSViewController, range: NSRange, in tv: NSTextView) {
        guard tv.layoutManager != nil, tv.textContainer != nil else { return }
        dismiss()
        let anchor = Self.anchorRect(for: range, in: tv, near: lastPoint)
        let p = NSPopover()
        p.behavior = .applicationDefined
        p.animates = false
        p.contentViewController = controller
        // The final size before `show` (#2802): placed for one size and then
        // resized, the popover kept a position meant for a taller one (up
        // to ~300 pt above the token in the editor's lower half).
        if controller.preferredContentSize.width > 0, controller.preferredContentSize.height > 0 {
            p.contentSize = controller.preferredContentSize
        }
        popover = p
        shownRange = range
        p.show(relativeTo: anchor, of: tv, preferredEdge: .maxY)
    }

    /// Popover content at its fitted size, fixed (#2802): a hosting
    /// controller's default sizing updates the popover's size after it is
    /// shown, and the popover then keeps the origin it chose for the first size.
    static func fittedHost<V: View>(_ view: V) -> NSHostingController<V> {
        let host = NSHostingController(rootView: view)
        host.sizingOptions = []
        let size = host.sizeThatFits(in: CGSize(width: 10_000, height: 10_000))
        host.preferredContentSize = NSSize(width: ceil(size.width), height: ceil(size.height))
        return host
    }

    /// Where the popover points (text-view coordinates): the line fragment
    /// of `range` under `point` (#2802). A token that wraps has a bounding
    /// box two lines tall and as wide as the text; the popover centred on
    /// that pointed away from the line the pointer is on.
    static func anchorRect(for range: NSRange, in tv: NSTextView, near point: NSPoint) -> NSRect {
        guard let lm = tv.layoutManager, let container = tv.textContainer else { return .zero }
        let origin = tv.textContainerOrigin
        let glyphs = lm.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
        var rects: [NSRect] = []
        lm.enumerateEnclosingRects(forGlyphRange: glyphs, withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0),
                                   in: container) { r, _ in rects.append(r.offsetBy(dx: origin.x, dy: origin.y)) }
        guard let first = rects.first else {
            return lm.boundingRect(forGlyphRange: glyphs, in: container).offsetBy(dx: origin.x, dy: origin.y)
        }
        return rects.first(where: { point.y >= $0.minY && point.y < $0.maxY }) ?? first
    }

    /// Records a presented math preview for `presentedMathPreviews` (evidence
    /// for tests); `presentedMathPreviews`'s setter is file-private, so
    /// `presentMathPreview(_:range:in:)` (EngineV3MathHover.swift) goes through this.
    func recordMathPreview(_ range: NSRange) {
        presentedMathPreviews.append(range)
        if presentedMathPreviews.count > 32 { presentedMathPreviews.removeFirst(presentedMathPreviews.count - 32) }
    }
}

/// Popover content: title, kind, documentation, diagnostics.
struct QuickInfoView: View {
    let info: EditorIntelligence.QuickInfo

    var body: some View {
        VStack(alignment: .leading, spacing: DS.Space.s) {
            // Side by side where both are short, else one under the other.
            // (by length: the popover is sized before a width is known)
            if info.title.count + info.detail.count <= 40 {
                HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) { title; detail }
            } else {
                VStack(alignment: .leading, spacing: DS.Space.xxs) {
                    title.lineLimit(3).fixedSize(horizontal: false, vertical: true)
                    detail.fixedSize(horizontal: false, vertical: true)
                }
            }
            if let doc = info.documentation {
                Text(doc).font(.callout).foregroundStyle(.primary).fixedSize(horizontal: false, vertical: true)
            }
            ForEach(Array(info.diagnostics.enumerated()), id: \.offset) { _, d in
                Divider()
                HStack(alignment: .top, spacing: DS.Space.s) {
                    Image(systemName: d.severity == .error ? "xmark.octagon.fill" : "exclamationmark.triangle.fill")
                        .foregroundStyle(d.severity == .error ? DS.Colors.severityError : DS.Colors.severityWarning)
                        .accessibilityLabel(d.severity == .error ? "Error" : "Warning")
                    VStack(alignment: .leading, spacing: DS.Space.xxs) {
                        Text(d.message).font(.callout).fixedSize(horizontal: false, vertical: true)
                        ForEach(Array(d.lines.enumerated()), id: \.offset) { _, line in
                            Text(line).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary).fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
        .padding(DS.Space.m)
        .frame(minWidth: DS.Layout.quickInfoMinWidth, maxWidth: DS.Layout.quickInfoMaxWidth, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Quick info: \(info.title), \(info.detail)")
    }

    private var title: Text { Text(info.title).font(.system(.body, design: .monospaced).weight(.semibold)) }
    private var detail: some View { Text(info.detail).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary) }
}
