import AppKit
import FlashTeXAccessibility
import FlashTeXProtocol
import os

/// Source-aware completion for the editor. `suggestions` is pure (no AppKit)
/// and works on UTF-8 bytes with the caret given in UTF-16 units, so it is
/// safe on non-ASCII text and on caret positions that are out of range or
/// inside a surrogate pair (those yield no suggestions, never a trap).
///
/// Sources, in rank order:
/// 1. `\end{X}` for every `\begin{X}` before the caret that is still open.
/// 2. Commands of the bundled vocabulary (`supported`; default list below),
///    the one spelled exactly as typed first, then in table order.
/// 3. Commands the document (or another open one) defines with
///    `\newcommand`/`\def`/`\DeclareMathOperator`/… (`declaredCommands`),
///    marked "declared in this document" — these rank right under the exact
///    spelling, whatever the index says.
/// 4. Commands typed elsewhere in the document that are not in `supported`,
///    marked "used in this document" (`usedInDocumentDetail`). The vocabulary
///    is what completion offers, not what the engine supports: a command
///    outside it still runs as pdfLaTeX runs it, so it is never called
///    unsupported.
/// 4. Environment names (after `\begin{`/`\end{`), labels (after `\ref{`) and
///    citation keys (after `\cite{`) seen in the document.
/// 5. Words longer than 3 characters from the document, frequency-ranked.
///
/// Rust-produced vocabulary (`Metadata`) is consumed only when it is bound to
/// the revision of the text being completed: a runtime-v1 `compile_result`
/// (its `revision` plus the diagnostics naming commands, references and
/// environments) and the project-index `complete` reply shape (labels,
/// citations and declared commands, bound to a `source_versions` map).
/// Metadata from an older revision than the caret's is refused, never shown.
enum Completion {
    enum Kind: Equatable { case command, environment, reference, citation, word }

    struct Suggestion: Equatable {
        /// Display form, e.g. `\section` or `naïve`.
        let label: String
        /// Text that replaces the partial token (`completionRange`).
        let insertText: String
        let kind: Kind
        let detail: String
        /// When set, accepting inserts this instead of `insertText` and places
        /// the caret inside it (one undoable edit).
        var snippet: Snippet? = nil
        /// A documentation line the origin supplies itself (a `.bib` record's
        /// author, year and title; BibScanner.swift). Nil means the pane derives one from the
        /// kind and name (`CompletionPopup.displayedDocumentation`).
        var documentation: String? = nil
        /// An installed font family (`\setmainfont{` and its kin): the row
        /// sets its label and a sample in that family (ProjectFonts.swift
        /// `FontSamples`), when the app has a face for it.
        var sampleFamily: String? = nil
    }

    /// Replacement text plus the caret position inside it and the further
    /// Tab stops, in UTF-16 units: the shared core's type, so a snippet the
    /// iPad builds is the Mac's value too (FlashTeXEditorCore/LaTeXVocabulary.swift).
    typealias Snippet = LaTeXSnippet

    static let maxSuggestions = 12
    /// Places under the cap kept for the project's and the text's own
    /// commands when the vocabulary alone would fill it (see `suggestions`).
    static let reservedDocumentRows = 3

    /// The completion vocabulary, decoded from `supported-latex.json` (schema
    /// `flashtex-supported-latex/1`), which `scripts/gen-supported-latex.py`
    /// generates from the new engine's measured package support with pdflatex
    /// as the oracle (`apps/mac/supported-latex/`, retirement plan RQ5). The
    /// file is bundled as the SwiftPM resource `Resources/supported-latex.json`;
    /// `gen-supported-latex.py check --installed` keeps the copy current,
    /// `CompletionTests.testBundledInventoryMatchesTheGenerator` compares the
    /// two by sha256 and `testVocabularyIsGeneratedFromTheInventory` checks
    /// every rendered command is offered exactly once. Nothing here is
    /// written by hand except the snippet overrides.
    enum Vocabulary {
        /// The shared core's mode (text or math), so the math filter is one rule.
        typealias Mode = LaTeXVocabulary.Mode

        /// The inventory's `origin`: which compiler table accepts the command.
        enum Origin: String, Equatable, Decodable {
            case textDispatch = "text_dispatch"
            case textStyle = "text_style"
            case textSize = "text_size"
            case mathStructure = "math_structure"
            case mathSymbol = "math_symbol"
            case mathOperator = "math_operator"
            case controlSymbol = "control_symbol"
            /// Executed by the expansion pass (`crate::expansion`): a
            /// TeX/LaTeX primitive or kernel macro of `flashtex-tex-expansion`
            /// (`\newcounter`, `\setcounter`, `\providecommand`, ...), never
            /// seen by the parser directly.
            case expansion = "expansion"
        }

        struct Entry: Equatable {
            /// Name without the leading backslash; `\\` is the name `\`.
            let name: String
            /// Argument shape shown after the name, e.g. `{key}` or `[options]{class}`.
            let arguments: String
            let description: String
            let mode: Mode
            let origin: Origin
            /// Rendered glyph for a math symbol.
            var glyph: String? = nil
            /// For a command the compiler accepts in both modes (`\textbf`,
            /// `\quad`): the math-mode behaviour, shown after the text one.
            var mathDescription: String? = nil
            /// The inventory's `requires_class`: the document class that
            /// defines the command (several comma-separated, as for the AMS
            /// classes' top matter), or nil when every class does. The compiler
            /// diagnoses `\frametitle` outside beamer and `\opening` outside
            /// letter exactly as pdflatex's "Undefined control sequence" does;
            /// see `offered(inClass:)` for what completion makes of that.
            var requiresClass: String? = nil
            /// False for a measured package command the vocabulary's
            /// annotations do not present (`LaTeXVocabulary.Command.annotated`):
            /// offered only when no annotated command matches (`commandSuggestions`).
            var annotated: Bool = true

            /// Whether completion offers this command in a document whose
            /// class is `documentClass` — the class the document itself
            /// declares, else the class of the project's root document
            /// (`commandSuggestions`), else nil.
            ///
            /// A universal command is offered everywhere; a class-scoped one
            /// is hidden only where the class is known and *different*, so
            /// `\fra` means `\frac` in an article and `\frametitle` in a
            /// beamer deck's own included slide file. Nil — no class in the
            /// text and no project root to read one from — hides nothing,
            /// which mirrors the compiler's `Command::offered_in_class`.
            /// Permissive is the safe reading there: two-thirds of the real
            /// `.tex` files in the corpora declare no `\documentclass`
            /// (included chapters and frames), and a strict rule would take
            /// `\frametitle` away from exactly the files that use it.
            func offered(inClass documentClass: String?) -> Bool {
                LaTeXVocabulary.classOffers(requiresClass, documentClass: documentClass)
            }

            var label: String { "\\" + name + arguments }

            /// The argument shape as an insertion: every `{…}` becomes `{}`,
            /// `[…]` optionals are dropped, and the caret lands in the first
            /// braces (`\section{|}`, `\frac{|}{}`, `\newcommand{|}{}`).
            /// Nil for commands without a braced argument.
            var snippet: Completion.Snippet? {
                LaTeXSnippets.argument(name: name, arguments: arguments)
            }
            var detail: String {
                switch mode {
                case .text: return mathDescription.map { description + " · in math: " + $0 } ?? description
                case .math: return "math · " + description
                }
            }
        }

        // MARK: hand-written overrides (applied on top of the inventory)

        /// Argument shapes that replace the inventory's `arguments` for the
        /// popup label and snippet. Every key must name an inventory command
        /// (`testVocabularyIsGeneratedFromTheInventory`). Empty today: the
        /// compiler's own shapes (`{num}{den}`, `[index]{x}`, …) are the
        /// snippet patterns.
        static let argumentOverrides: [String: String] = [:]

        /// Whole-snippet overrides for commands whose insertion is not the
        /// brace skeleton of their argument shape (shared with the iPad).
        static let snippetOverrides: [String: Completion.Snippet] = LaTeXSnippets.overrides

        // MARK: the inventory

        /// `flashtex-supported-latex/1`; only the fields the editor uses.
        struct Inventory: Decodable {
            struct Command: Decodable {
                let name: String
                let mode: Mode
                let origin: Origin
                let arguments: String
                let description: String
                var glyph: String? = nil
                let renders: Bool
                /// Absent for a universal command; the class name for one the
                /// compiler defines under that `\documentclass` alone
                /// (`crates/compiler/src/supported.rs`, `requires_class`).
                var requiresClass: String? = nil
                /// False for a measured package command the generator appends
                /// without an annotation (`LaTeXVocabulary.Command.annotated`).
                var annotated: Bool? = nil

                enum CodingKeys: String, CodingKey {
                    case name, mode, origin, arguments, description, glyph, renders, annotated
                    case requiresClass = "requires_class"
                }
            }
            struct Environment: Decodable {
                let name: String
                let mode: Mode
                let description: String
                /// The inventory's `requires_class`, as on `Command`: beamer's
                /// blocks, columns and overlay environments, letter.cls's `letter`.
                var requiresClass: String? = nil
                enum CodingKeys: String, CodingKey {
                    case name, mode, description
                    case requiresClass = "requires_class"
                }
            }
            /// One package-smoke document's verdict (`verdict` "equal": the
            /// new engine typesets it exactly as pdfLaTeX does).
            struct Package: Decodable, Equatable {
                let name: String
                var verdict: String? = nil
            }
            let schema: String
            let generator: String
            let compilerVersion: String
            let commands: [Command]
            let environments: [Environment]
            /// Every measured package with its verdict. A package outside this
            /// list is unknown, never unsupported.
            var packages: [Package]? = nil

            enum CodingKeys: String, CodingKey { case schema, generator, compilerVersion = "compiler_version", commands, environments, packages }

            static let schema = "flashtex-supported-latex/1"
            static let resourceName = "supported-latex"
            static let resourceExtension = "json"
        }

        /// The bundled inventory's bytes, read once at first use; nil (logged)
        /// when the resource is missing.
        private static let inventoryData: Data? = {
            do {
                return try loadInventoryData()
            } catch {
                FlashTeXLog.write("completion: supported-latex.json unavailable: \(error)")
                return nil
            }
        }()

        /// The bundled inventory, decoded once at first use. A missing or
        /// unreadable resource is logged and yields an empty vocabulary (the
        /// editor keeps working; `make-app.sh` and the tests refuse such a
        /// build).
        static let inventory: Inventory = {
            do {
                if let inventoryData { return try decodeInventory(inventoryData) }
            } catch {
                FlashTeXLog.write("completion: supported-latex.json unreadable: \(error)")
            }
            return Inventory(schema: Inventory.schema, generator: "", compilerVersion: "", commands: [], environments: [])
        }()

        /// The same bytes through the shared core's decoder: the command
        /// rows, their order and the math descriptions the iPad offers.
        static let shared: LaTeXVocabulary = {
            guard let inventoryData else { return .empty }
            do {
                return try LaTeXVocabulary(inventoryData: inventoryData)
            } catch {
                FlashTeXLog.write("completion: supported-latex.json unreadable: \(error)")
                return .empty
            }
        }()

        enum InventoryError: Error, CustomStringConvertible {
            case missing([String])
            case schema(String)
            var description: String {
                switch self {
                case .missing(let searched): return "resource not found; searched \(searched.joined(separator: ", "))"
                case .schema(let got): return "unexpected schema \(got); expected \(Inventory.schema)"
                }
            }
        }

        static func decodeInventory(_ data: Data) throws -> Inventory {
            let inventory = try JSONDecoder().decode(Inventory.self, from: data)
            guard inventory.schema == Inventory.schema else { throw InventoryError.schema(inventory.schema) }
            return inventory
        }

        /// `supported-latex.json` from the packaged app's `Contents/Resources`
        /// (where `make-app.sh` copies it) or from the SwiftPM resource bundle
        /// in either of its layouts. See `BundledResources` for why the inner
        /// bundle is resolved through `Bundle(url:)` rather than by appending
        /// a path — getting that wrong is what emptied the vocabulary under
        /// `swift test` (GH#704).
        static func loadInventoryData() throws -> Data {
            let name = Inventory.resourceName + "." + Inventory.resourceExtension
            let found = BundledResources.url(forResource: name, module: Bundle(for: VocabularyBundleMarker.self))
            guard let url = found.url else { throw InventoryError.missing(found.searched.map(\.path)) }
            return try Data(contentsOf: url)
        }

        // MARK: derived tables

        /// Every rendered command of the inventory, once each, in offer order:
        /// text-mode commands (dispatch, style and size, in file order), then
        /// math structures, operators and symbols (each in file order).
        /// A command the compiler accepts in both modes is one text entry
        /// carrying the math description; `control_symbol` contributes only
        /// `\\` (the math spacing symbols `\,` `\;` … are not completed).
        ///
        /// The shared core decides the rows and their order
        /// (`LaTeXVocabulary(inventoryData:)`), so the Mac and the iPad offer
        /// the same commands in the same order; only `argumentOverrides` is
        /// applied on top here.
        static let entries: [Entry] = shared.commands.map { c in
            Entry(name: c.name, arguments: argumentOverrides[c.name] ?? c.arguments, description: c.description,
                  mode: c.mode, origin: Origin(rawValue: c.origin) ?? .textDispatch, glyph: c.glyph,
                  mathDescription: c.mathDescription, requiresClass: c.requiresClass, annotated: c.annotated)
        }

        /// `math_symbol` commands with the glyph the compiler renders, in file order.
        static let symbols: [(String, String)] = entries.filter { $0.origin == .mathSymbol }.map { ($0.name, $0.glyph ?? "") }

        /// `math_operator` commands (`\sin` … `\sgn`), in file order.
        static let operatorNames: [String] = entries.filter { $0.origin == .mathOperator }.map(\.name)

        /// Text/display environments and the math grids the compiler accepts, in file order.
        static let environments: [String] = inventory.environments.map(\.name)

        /// The class each class-scoped environment needs (`requires_class`);
        /// a universal environment has no entry.
        static let environmentClasses: [String: String] = Dictionary(inventory.environments.compactMap { e in
            e.requiresClass.map { (e.name, $0) }
        }, uniquingKeysWith: { a, _ in a })

        /// `Entry.offered(inClass:)` for an environment name: hidden only
        /// where the class is known and different (`invisibleenv` is not
        /// offered in an article; unknown gates nothing).
        static func environmentOffered(_ name: String, inClass documentClass: String?) -> Bool {
            guard let required = environmentClasses[name], let documentClass else { return true }
            return required == documentClass
        }

        /// Each environment's inventory `description` (the popup's documentation line when no hand-written one exists).
        static let environmentDescriptions: [String: String] = Dictionary(inventory.environments.map { ($0.name, $0.description) },
                                                                         uniquingKeysWith: { a, _ in a })

        static let byName: [String: Entry] = Dictionary(entries.map { ($0.name, $0) }, uniquingKeysWith: { a, _ in a })
        static let names: [String] = entries.map(\.name)

        /// Entry for a name outside the table (a caller-supplied list).
        static func generic(_ name: String) -> Entry {
            Entry(name: name, arguments: "", description: "supported by this compiler", mode: .text, origin: .textDispatch)
        }
    }

    /// Anchors `Bundle(for:)` to this module for the inventory lookup.
    private final class VocabularyBundleMarker {}

    /// `\name` plus its argument shape as an insertion: every `{…}` of
    /// `arguments` becomes `{}`, `[…]` optionals are dropped, the caret lands
    /// in the first braces and Tab visits the later ones, then leaves. Nil
    /// when the shape has no braced argument. The rule behind the
    /// vocabulary's snippets (`Vocabulary.Entry.snippet`), the kernel's
    /// (`CommandDocs.kernel`) and a declared macro's (`Declaration.snippet`);
    /// the shared core's `LaTeXSnippets.skeleton`, as on the iPad.
    static func argumentSnippet(name: String, arguments: String) -> Snippet? {
        LaTeXSnippets.skeleton(name: name, arguments: arguments)
    }

    static let defaultSupported: [String] = Vocabulary.names

    /// Environments the compiler names explicitly; any other environment
    /// typesets its body as plain text with a warning.
    static let knownEnvironments = Vocabulary.environments

    /// Citation commands whose `{` argument completes citation keys (the
    /// project-index reference set in `crates/project-index/README.md`).
    static let citationCommands = ["cite", "citep", "citet", "citeauthor", "citeyear", "parencite", "textcite", "autocite", "nocite"]

    // MARK: token at the caret

    /// The partial token ending at the caret, as UTF-8 byte offsets into `text`.
    enum Token: Equatable {
        /// `\` followed by `name` (possibly empty, or `\` for `\\`).
        case command(name: String, start: Int, end: Int)
        /// A run of letters, with what immediately precedes it (`\begin{`, `\ref{`, …).
        case word(text: String, start: Int, end: Int, context: Context)

        /// `package`: `\usepackage{`/`\RequirePackage{`; `documentClass`:
        /// `\documentclass{`/`\LoadClass{` (a class name).
        enum Context: Equatable { case none, beginEnvironment, endEnvironment, reference, citation, label, package, documentClass, file, graphics, font }

        var start: Int {
            switch self { case .command(_, let s, _), .word(_, let s, _, _): return s }
        }
        var end: Int {
            switch self { case .command(_, _, let e), .word(_, _, let e, _): return e }
        }
    }

    /// Returns nil when the caret is not on a scalar boundary or there is no
    /// token immediately before it. `atLetter` makes `@` a letter of a
    /// control word (`\@ifnextchar` is one token inside `\makeatletter` and
    /// in a package file; `SyntaxHighlighter.atLetter(at:)` answers it).
    static func token(in text: String, caretUTF16: Int, atLetter: Bool = false) -> Token? {
        guard let caretByte = utf8Offset(of: caretUTF16, in: text) else { return nil }
        return withBytes(text) { b in token(in: b, caretByte: caretByte, atLetter: atLetter) }
    }

    private static func token(in b: UnsafeBufferPointer<UInt8>, caretByte: Int, atLetter: Bool = false) -> Token? {
        guard caretByte <= b.count, let p = b.baseAddress else { return nil }
        if let key = argumentKeyToken(in: b, caretByte: caretByte) { return key }
        let table = wordByteClass
        var start = caretByte
        var asciiLettersOnly = true
        while start > 0, table[Int(p[start - 1])] != 0 || (atLetter && p[start - 1] == UInt8(ascii: "@")) {
            if p[start - 1] >= 0x80 { asciiLettersOnly = false }
            start -= 1
        }
        if start == caretByte, caretByte >= 2, b[caretByte - 1] == backslash, b[caretByte - 2] == backslash {
            return .command(name: "\\", start: caretByte - 2, end: caretByte) // `\\`
        }
        if start > 0, b[start - 1] == backslash, asciiLettersOnly {
            let name = String(decoding: b[start..<caretByte], as: UTF8.self)
            return .command(name: name, start: start - 1, end: caretByte)
        }
        let context = context(in: b, before: start)
        // Right after an argument brace (`\ref{`, `\cite{`, …) an empty prefix
        // lists everything; elsewhere there must be letters before the caret.
        if start == caretByte { return context == .none ? nil : .word(text: "", start: start, end: caretByte, context: context) }
        let word = String(decoding: b[start..<caretByte], as: UTF8.self)
        guard word.unicodeScalars.allSatisfy({ $0.properties.isAlphabetic }) else { return nil }
        return .word(text: word, start: start, end: caretByte, context: context)
    }

    /// Commands whose argument is a label: LaTeX's, amsmath's, hyperref's,
    /// cleveref's (`\cref`, `\Cref`, ...), varioref's and nameref's. The
    /// cleveref ones were missing, so `\cref{` offered nothing (#2693).
    static let referenceCommands = ["ref", "eqref", "pageref", "autoref", "Autoref", "nameref", "Nameref",
                                    "cref", "Cref", "cpageref", "Cpageref", "labelcref", "labelcpageref",
                                    "crefrange", "Crefrange", "cpagerefrange", "Cpagerefrange", "namecref", "nameCref",
                                    "lcnamecref", "vref", "Vref", "vpageref", "fullref"]

    /// What the word starting at `start` completes, judged by the argument
    /// opener immediately before it.
    private static func context(in b: UnsafeBufferPointer<UInt8>, before start: Int) -> Token.Context {
        guard start > 0, b[start - 1] == UInt8(ascii: "{") else { return .none }
        // `\includegraphics[width=2cm]{`, `\usepackage[utf8]{`, `\cite[p.~3]{`:
        // one optional argument between the command and its brace is skipped
        // (single-line, unnested — the shapes these commands take).
        var end = start - 1
        if end > 0, b[end - 1] == UInt8(ascii: "]") {
            var j = end - 1
            while j > 0, b[j - 1] != UInt8(ascii: "["), b[j - 1] != UInt8(ascii: "\n"), b[j - 1] != UInt8(ascii: "{"), b[j - 1] != UInt8(ascii: "}") { j -= 1 }
            guard j > 0, b[j - 1] == UInt8(ascii: "[") else { return .none }
            end = j - 1
        }
        if endsWith(b, upTo: end, suffix: "\\begin") { return .beginEnvironment }
        if endsWith(b, upTo: end, suffix: "\\end") { return .endEnvironment }
        if endsWith(b, upTo: end, suffix: "\\label") { return .label }
        if referenceCommands.contains(where: { endsWith(b, upTo: end, suffix: "\\" + $0) }) { return .reference }
        if citationCommands.contains(where: { endsWith(b, upTo: end, suffix: "\\" + $0) }) { return .citation }
        if packageCommands.contains(where: { endsWith(b, upTo: end, suffix: "\\" + $0) }) { return .package }
        if classCommands.contains(where: { endsWith(b, upTo: end, suffix: "\\" + $0) }) { return .documentClass }
        // `\PassOptionsToPackage{options}{`: the name is the second braced
        // argument, so one `{…}` group (single-line, unnested) before this
        // brace is stepped over for these two only.
        if end > 0, b[end - 1] == UInt8(ascii: "}") {
            var j = end - 1
            while j > 0, b[j - 1] != UInt8(ascii: "{"), b[j - 1] != UInt8(ascii: "\n"), b[j - 1] != UInt8(ascii: "}") { j -= 1 }
            if j > 0, b[j - 1] == UInt8(ascii: "{") {
                if endsWith(b, upTo: j - 1, suffix: "\\PassOptionsToPackage") { return .package }
                if endsWith(b, upTo: j - 1, suffix: "\\PassOptionsToClass") { return .documentClass }
            }
        }
        if fileCommands.contains(where: { endsWith(b, upTo: end, suffix: "\\" + $0) }) { return .file }
        if graphicsCommands.contains(where: { endsWith(b, upTo: end, suffix: "\\" + $0) }) { return .graphics }
        if fontCommands.contains(where: { endsWith(b, upTo: end, suffix: "\\" + $0) }) { return .font }
        return .none
    }

    /// Commands whose `{` argument completes a project document path.
    static let fileCommands = ["input", "include"]

    /// Commands whose first `{` argument is a package name: the document's
    /// `\usepackage` and the package author's `\RequirePackage` family
    /// (`\PassOptionsToPackage{options}{name}` is matched on its second, in
    /// `context(in:before:)`).
    static let packageCommands = ["usepackage", "RequirePackage", "RequirePackageWithOptions"]

    /// Commands whose first `{` argument is a class name: `\documentclass`
    /// and the class author's `\LoadClass` family.
    static let classCommands = ["documentclass", "LoadClass", "LoadClassWithOptions"]

    /// Commands whose `{` argument completes an image file under the project root.
    static let graphicsCommands = ["includegraphics"]

    /// fontspec commands whose `{` argument is an installed font family
    /// (`crates/render-pipeline/src/fontspec.rs`); `\newfontfamily\cmd{` is
    /// not here because the bytes before its brace are the switch's name.
    static let fontCommands = ["setmainfont", "setsansfont", "setmonofont", "setmathfont", "setromanfont", "fontspec"]

    /// Argument keys are wider than words: `eq:main`, `knuth-84`, `ch/one.tex`,
    /// `amsmath` after a comma. Scanned back from the caret over key bytes to
    /// the argument opener (`{`, or `,` inside a list argument), and only kept
    /// when that opener belongs to a key-taking command; otherwise the plain
    /// word scan applies.
    private static func argumentKeyToken(in b: UnsafeBufferPointer<UInt8>, caretByte: Int) -> Token? {
        let table = wordByteClass
        var start = caretByte
        while start > 0 {
            let c = b[start - 1]
            let key = table[Int(c)] != 0 || (c >= 0x30 && c <= 0x39) || c == UInt8(ascii: ":") || c == UInt8(ascii: "-")
                || c == UInt8(ascii: "_") || c == UInt8(ascii: ".") || c == UInt8(ascii: "/") || c == UInt8(ascii: "+") || c == UInt8(ascii: "*")
            guard key else { break }
            start -= 1
        }
        guard start > 0 else { return nil }
        var opener = start
        if b[start - 1] == UInt8(ascii: ",") { // `\usepackage{a,b`, `\cite{k1,k2`: back to the brace
            var j = start - 1
            while j > 0, b[j - 1] != UInt8(ascii: "{"), b[j - 1] != UInt8(ascii: "\n"), b[j - 1] != UInt8(ascii: "}") { j -= 1 }
            guard j > 0, b[j - 1] == UInt8(ascii: "{") else { return nil }
            opener = j
        }
        let context = context(in: b, before: opener)
        switch context {
        case .reference, .citation, .label, .package, .documentClass, .file, .graphics, .font:
            let text = String(decoding: b[start..<caretByte], as: UTF8.self)
            guard text.utf8.allSatisfy({ $0 < 0x80 }) || text.unicodeScalars.allSatisfy({ $0.properties.isAlphabetic }) else { return nil }
            return .word(text: text, start: start, end: caretByte, context: context)
        case .none, .beginEnvironment, .endEnvironment:
            return nil
        }
    }

    // MARK: what typing opens on its own

    /// The token at the caret together with its UTF-16 start in the whole text.
    struct CaretToken: Equatable {
        /// What the caret is on. Read this for the token's *kind* — a control
        /// word, or a word and its argument context. Its `start`/`end` are
        /// UTF-8 offsets into the window `caretToken` read, **not** into the
        /// whole text; rebasing them would cost a scan of everything before
        /// the window, which is exactly what this type exists to avoid.
        /// `startUTF16` is the only offset that indexes the whole text.
        let token: Token
        /// UTF-16 offset of the token's first character (its `\` for a control
        /// word) in the whole text.
        let startUTF16: Int
    }

    /// How much text before the caret `caretToken` reads. Every token this
    /// file recognises is short — a control word, or an argument key plus the
    /// `\command{` opener that gives it meaning — so a window this wide gives
    /// the same answer as scanning the whole document, at a cost that does not
    /// grow with it. Only a pathological token (a `\cite{…}` key list longer
    /// than this) is missed, and the miss is one-sided: the list does not open
    /// by itself, ⌃Space still reads the whole text.
    static let caretTokenWindow = 1024

    /// The token at the caret, read from at most `window` UTF-16 units before
    /// it. This is the cheap main-thread gate for automatic completion: it is
    /// O(window), never O(document), so it may run on every keystroke.
    static func caretToken(in text: NSString, caretUTF16: Int, window: Int = caretTokenWindow, atLetter: Bool = false) -> CaretToken? {
        let caret = max(0, min(caretUTF16, text.length))
        var from = max(0, caret - max(1, window))
        if from > 0, from < text.length { from = text.rangeOfComposedCharacterSequence(at: from).location }
        guard from <= caret else { return nil }
        let slice = text.substring(with: NSRange(location: from, length: caret - from))
        guard let token = token(in: slice, caretUTF16: (slice as NSString).length, atLetter: atLetter),
              let ns = slice.nsRange(utf8Bytes: .init(path: "", startByte: token.start, endByte: token.end))
        else { return nil }
        return CaretToken(token: token, startUTF16: from + ns.location)
    }

    /// Whether typing should open the list without an explicit ⌃Space.
    ///
    /// Yes for a control word — including the `\` on its own, which lists the
    /// vocabulary — and for an argument key whose command gives it meaning
    /// (`\begin{`, `\end{`, `\ref{`, `\cite{`, `\label{`, `\usepackage{`,
    /// `\input{`). No for a plain prose word: `wordSuggestions` offers words
    /// counted from the document, which is worth asking for with ⌃Space and is
    /// noise over every fourth letter of a sentence.
    static func opensAutomatically(_ token: Token?) -> Bool {
        switch token {
        case .command: return true
        case .word(_, _, _, let context): return context != .none
        case nil: return false
        }
    }

    // MARK: fuzzy matching

    /// 0 exact, 1 prefix, 2 subsequence (the typed characters appear in order,
    /// `sbs` in `subsection`), nil no match. Subsequence matches need at
    /// least two typed characters.
    static func matchRank(_ candidate: String, prefix: String) -> Int? {
        if prefix.isEmpty { return 1 }
        if candidate == prefix { return 0 }
        if candidate.hasPrefix(prefix) { return 1 }
        guard prefix.utf8.count >= 2 else { return nil }
        var it = candidate.utf8.makeIterator()
        for p in prefix.utf8 {
            var found = false
            while let c = it.next() { if c == p { found = true; break } }
            if !found { return nil }
        }
        return 2
    }

    /// Items whose key matches `prefix`: the exact and prefix matches (in the
    /// given order) when there are any; otherwise the subsequence matches
    /// (`\ref{main}` → `eq:main` only when nothing starts with `main`), so a
    /// typed prefix never has fuzzy rows mixed under it.
    static func fuzzyFilter<T>(_ items: [T], prefix: String, key: (T) -> String) -> [T] {
        var strong: [T] = []
        var weak: [T] = []
        for item in items {
            switch matchRank(key(item), prefix: prefix) {
            case 0?, 1?: strong.append(item)
            case 2?: weak.append(item)
            default: break
            }
        }
        return strong.isEmpty ? weak : strong
    }

    // MARK: recently used

    /// What the author accepted from the list lately, most recent first, so
    /// `\t` offers `\textbf` above the inventory's `\tableofcontents` once it
    /// has been chosen once. Commands are kept by name (no backslash),
    /// environments by name; nothing else is remembered. In memory for the
    /// app's lifetime, per editor by default (`CompletingTextView.recentlyUsed`)
    /// and shared across documents by the hosted editor (`shared`).
    @MainActor
    final class RecentlyUsed {
        static let shared = RecentlyUsed()
        static let limit = 64
        private(set) var commands: [String] = []
        private(set) var environments: [String] = []

        func record(_ suggestion: Suggestion) {
            switch suggestion.kind {
            case .command where suggestion.insertText.hasPrefix("\\"):
                Self.push(String(suggestion.insertText.dropFirst()), onto: &commands)
            case .environment where !suggestion.label.hasPrefix("\\"):
                Self.push(suggestion.label, onto: &environments)
            default:
                break
            }
        }

        /// Forgets everything (tests that assert the inventory's own order on
        /// a hosted editor, which shares this store across the process).
        func removeAll() {
            commands = []
            environments = []
        }

        private static func push(_ name: String, onto list: inout [String]) {
            list.removeAll { $0 == name }
            list.insert(name, at: 0)
            if list.count > limit { list.removeLast(list.count - limit) }
        }
    }

    /// `supported` with the names in `recent` (most recent first) moved to
    /// the front; the rest keep their table order. `commandSuggestions` walks
    /// `supported` in order, so this is what ranks recent commands first
    /// without changing how they are matched.
    static func prioritising(_ supported: [String], recent: [String]) -> [String] {
        guard !recent.isEmpty else { return supported }
        let known = Set(supported)
        let first = recent.filter { known.contains($0) }
        guard !first.isEmpty else { return supported }
        let moved = Set(first)
        return first + supported.filter { !moved.contains($0) }
    }

    /// Where Page Up/Down (`pages` of `pageSize` rows) lands from `index` in
    /// a list of `count` rows: clamped to the ends, never wrapping.
    static func pagedSelection(from index: Int, pages: Int, pageSize: Int, count: Int) -> Int {
        guard count > 0 else { return 0 }
        return min(max(index + pages * max(1, pageSize), 0), count - 1)
    }

    /// UTF-16 range the chosen suggestion replaces: the token before the caret
    /// including a leading `\`, or an empty range at the caret.
    static func completionRange(in text: String, caretUTF16: Int, atLetter: Bool = false) -> NSRange {
        let length = (text as NSString).length
        let caret = max(0, min(caretUTF16, length))
        guard let token = token(in: text, caretUTF16: caret, atLetter: atLetter),
              let ns = text.nsRange(utf8Bytes: .init(path: "", startByte: token.start, endByte: token.end))
        else { return NSRange(location: caret, length: 0) }
        return ns
    }

    // MARK: math mode at the caret

    /// Whether the caret sits in math mode — inside `$…$`, `$$…$$`, `\\(…\\)`,
    /// `\\[…\\]` or a math environment.
    ///
    /// The answer comes from `SyntaxHighlighter`'s own lexer, which already
    /// owns this knowledge (delimiters, nesting depth, verbatim), so there is
    /// no second set of rules to drift. Pass the editor's in-sync model and it
    /// costs one line's worth of lexing; pass nil (tests, any caller without
    /// one) and the text is lexed whole.
    static func isMathMode(in text: NSString, caretUTF16: Int, highlighter: SyntaxHighlighter? = nil) -> Bool {
        guard text.length > 0 else { return false }
        var model = highlighter ?? SyntaxHighlighter()
        if highlighter == nil { model.reset(text) }
        guard model.length == text.length else { return false }
        return model.mode(at: caretUTF16, text: text).isMath
    }

    // MARK: suggestions

    /// Compatibility entry point: the caller asserts that `result` was compiled
    /// from `text` (it is bound as-is). Prefer `suggestions(in:caretUTF16:metadata:)`
    /// with metadata the caller has already bound to the caret's revision.
    static func suggestions(in text: String, caretUTF16: Int, result: RuntimeV1.CompileResult?,
                            supported: [String] = defaultSupported, projectClass: String? = nil) -> [Suggestion] {
        suggestions(in: text, caretUTF16: caretUTF16, metadata: result.map(Metadata.from), supported: supported, projectClass: projectClass)
    }

    /// `metadata` must already be bound to the revision of `text` (see
    /// `Metadata.bound(to:)`); unbound metadata is the caller's bug, never
    /// this function's to detect. `cancelled` is polled between scan phases
    /// so an off-main computation stops early; a cancelled call returns `[]`.
    /// `mathMode` says whether the caret is in math mode (`isMathMode`). The
    /// caller passes it because it can answer cheaply from the editor's own
    /// syntax model. It is a hard filter on the command list (`allows`):
    /// true hides the inventory's text-only commands, false hides its
    /// math-only ones, and nil — the default, a caller with no syntax model —
    /// filters nothing and keeps the plain text-mode order.
    /// `declaredElsewhere` names the macros the project's other open documents
    /// define (`declaredCommands` over each; the scheduler computes it
    /// off-main), offered as declared like the buffer's own.
    /// `bibliographyEntries` are the records of the project's `.bib` files
    /// read directly (`BibScanner.entries(for:)`, computed by the scheduler
    /// off-main when the caret is in `\cite{`), offered after the helper's keys.
    /// `projectClass` is the `\documentclass` of the project's root document
    /// (`ProjectDocuments.entryDocumentClass`, read on the main thread when
    /// the list is requested): what gates class-scoped commands when `text`
    /// itself declares no class — an included chapter or slide file. Nil, the
    /// default, is a file with no project, which gates nothing.
    /// `indentUnit` and `environmentRules` shape the environment skeletons
    /// (`environmentSnippet`): whether the body is indented, and what its
    /// first line starts with (EnvironmentEditingRules.swift).
    /// `fontFamilies` are the installed families `\setmainfont{` offers
    /// (`InstalledFonts.families`, listed by the job off-main and only when
    /// the caret is in that argument).
    /// `packageMode` says the author is writing a package or class — a
    /// `.sty`/`.cls` buffer, or the caret inside `\makeatletter` — so the
    /// kernel's authoring vocabulary (`EditorIntelligence.CommandDocs.kernel`)
    /// leads the command list; `atLetter` (the same source) makes `@` part of
    /// the typed token. `projectPackageFiles` are the project's `.sty`/`.cls`
    /// paths, offered first after `\usepackage{` and `\documentclass{`.
    static func suggestions(in text: String, caretUTF16: Int, metadata: Metadata?,
                            supported: [String] = defaultSupported, projectFiles: [String] = [],
                            graphicsFiles: [String] = [], recentEnvironments: [String] = [],
                            declaredElsewhere: [String] = [], mathMode: Bool? = nil,
                            bibliographyEntries: [BibScanner.Entry] = [], projectLabels: [ProjectLabels.Label] = [],
                            projectClass: String? = nil,
                            indentUnit: String = "", environmentRules: EnvironmentEditingRules = .conventional,
                            fontFamilies: [String] = [],
                            packageMode: Bool = false, atLetter: Bool = false, projectPackageFiles: [String] = [],
                            packageDeclarations: [PackageDeclaration] = [],
                            cancelled: () -> Bool = { false }) -> [Suggestion] {
        guard let token = token(in: text, caretUTF16: caretUTF16, atLetter: atLetter), !cancelled() else { return [] }
        let out: [Suggestion]
        switch token {
        case .command(let prefix, _, _):
            out = commandSuggestions(prefix: prefix, tokenStart: token.start, text: text, metadata: metadata, supported: supported,
                                     declaredElsewhere: declaredElsewhere, mathMode: mathMode, projectClass: projectClass,
                                     packageMode: packageMode, packageDeclarations: packageDeclarations, cancelled: cancelled)
        case .word(let prefix, _, _, let context):
            guard prefix.unicodeScalars.count >= 2 || context != .none else { return [] }
            switch context {
            case .beginEnvironment, .endEnvironment:
                out = environmentSuggestions(prefix: prefix, tokenStart: token.start, caretUTF16: caretUTF16, text: text,
                                             closing: context == .endEnvironment, metadata: metadata, recent: recentEnvironments,
                                             documentClass: documentClass(in: text) ?? projectClass,
                                             indentUnit: indentUnit, rules: environmentRules,
                                             packageEnvironments: packageDeclarations.filter { $0.declaration.kind == .environment })
            case .reference:
                out = referenceSuggestions(prefix: prefix, text: text, metadata: metadata, projectLabels: projectLabels)
            case .citation:
                out = citationSuggestions(prefix: prefix, text: text, metadata: metadata, bibliographyEntries: bibliographyEntries)
            case .label:
                out = labelSuggestions(prefix: prefix, tokenStart: token.start, text: text, metadata: metadata)
            case .package:
                out = packageSuggestions(prefix: prefix, projectPackageFiles: projectPackageFiles)
            case .documentClass:
                out = classSuggestions(prefix: prefix, projectPackageFiles: projectPackageFiles)
            case .file:
                out = fileSuggestions(prefix: prefix, files: projectFiles, detail: "project document")
            case .graphics:
                out = fileSuggestions(prefix: prefix, files: graphicsFiles, detail: "graphics file")
            case .font:
                out = fontSuggestions(prefix: prefix, families: fontFamilies)
            case .none:
                out = wordSuggestions(prefix: prefix, tokenStart: token.start, text: text)
            }
        }
        return cancelled() ? [] : out
    }

    /// `\setmainfont{` candidates: the installed families, matched on the
    /// typed prefix. A family with spaces (`Times New Roman`) completes from
    /// its first word; the whole name is inserted.
    private static func fontSuggestions(prefix: String, families: [String]) -> [Suggestion] {
        let names = fuzzyFilter(families, prefix: prefix) { $0 }
        return names.prefix(maxSuggestions).map {
            Suggestion(label: $0, insertText: $0, kind: .command, detail: "installed font family", sampleFamily: $0)
        }
    }

    /// Text-mode commands of the inventory that LaTeX nevertheless takes
    /// inside `equation`/`align`/`$…$`, so the math filter keeps them: the
    /// label/reference family (`\label{eq:main}` lives inside the
    /// environment it names) and `\\` (the row break of every math grid).
    static let mathAllowedTextCommands: Set<String> = LaTeXVocabulary.mathAllowedTextCommands

    /// Whether the vocabulary entry belongs in the list at the caret's mode:
    /// in math (`true`) the text-only commands are out, in text (`false`) the
    /// math-only ones are, and an unknown mode (nil) hides nothing. A command
    /// the compiler accepts in both modes (`\textbf`, `\quad`) is one text
    /// entry carrying a math description, so it stays either way.
    static func allows(_ entry: Vocabulary.Entry, mathMode: Bool?) -> Bool {
        LaTeXVocabulary.allows(name: entry.name, mode: entry.mode, acceptedInMath: entry.mathDescription != nil, mathMode: mathMode)
    }

    private static func commandSuggestions(prefix: String, tokenStart: Int, text: String, metadata: Metadata?,
                                           supported: [String], declaredElsewhere: [String], mathMode: Bool?,
                                           projectClass: String?, packageMode: Bool = false,
                                           packageDeclarations: [PackageDeclaration] = [], cancelled: () -> Bool) -> [Suggestion] {
        var out: [Suggestion] = []
        let scan = scanCommands(in: text, tokenStart: tokenStart, prefix: prefix)
        if cancelled() { return [] }
        // Writing a package or class: the kernel's authoring vocabulary
        // (`\ProvidesPackage`, `\DeclareOption`, `\@ifnextchar`, …) is what
        // the author means by `\P` or `\@i` here, so it leads the list in
        // its table order — the exact spelling still first. A name the
        // compiler's vocabulary also has (`\newcommand`, `\RequirePackage`)
        // takes the kernel row, with the authoring documentation. Only when
        // `packageMode` is on: a document author never sees these rows
        // above `\section`.
        var kernelRows: [Suggestion] = []
        if packageMode {
            for k in EditorIntelligence.CommandDocs.kernel where k.name.hasPrefix(prefix) {
                kernelRows.append(Suggestion(label: "\\" + k.name + k.arguments, insertText: "\\" + k.name, kind: .command,
                                             detail: "package authoring (LaTeX kernel)",
                                             snippet: argumentSnippet(name: k.name, arguments: k.arguments)))
            }
            // The exact spelling leads even here.
            if let i = kernelRows.firstIndex(where: { $0.insertText == "\\" + prefix }), i > 0 { kernelRows.insert(kernelRows.remove(at: i), at: 0) }
        }
        // The author's own macros (`\newcommand{\foo}`, `\def\foo`, …; see
        // `declaredCommands`), read from the buffer on every request so they
        // are "declared" from the keystroke that defines them — never "not
        // supported by the compiler" while the project index is still catching
        // up (or absent: an unsaved buffer has no index at all).
        let declaredHere = declarations(in: text).filter { $0.kind == .command }
        let mathFirst = mathMode == true
        // 1. Close environments still open at the caret.
        for open in scan.open.reversed() where "end".hasPrefix(prefix) {
            out.append(Suggestion(label: "\\end{\(open.name)}", insertText: "\\end{\(open.name)}", kind: .environment,
                                  detail: "closes \\begin{\(open.name)} at byte \(open.byte)"))
        }
        // 2. The compiler's documented vocabulary, then commands the project
        //    index saw declared at this exact revision. A project declaration
        //    wins over a static entry of the same name (the compiler expands
        //    the user's macro, not a builtin). Within the vocabulary the
        //    command spelled exactly as typed comes first (`\sec` before
        //    `\section`); the rest keep table order.
        //    In math mode the compiler's math commands float above the text
        //    ones — `\\alpha` and `\\approx` are what `\\a` means inside `$…$`,
        //    while the table's text-first order buries them under `\\addvspace`.
        //    The exactly-typed spelling and the project's own declarations stay
        //    on top of both, and in text mode the order is untouched.
        //    A known mode is also a filter (`allows`): inside `$…$` the
        //    text-only commands are hidden, in text the math-only ones are.
        //    The hidden rows are kept aside so a list the filter would empty
        //    falls back to them (`\ite` in math still offers `\item`) —
        //    something is always shown.
        var offered = Set<String>()
        for row in kernelRows { offered.insert(String(row.insertText.dropFirst())) }
        out += kernelRows
        let declared: [String: Metadata.Item] = Dictionary((metadata?.commands ?? []).filter { $0.definitions > 0 }.map { ($0.name, $0) },
                                                           uniquingKeysWith: { a, _ in a })
        let exact = supported.contains(prefix) ? [prefix] : []
        //    A class-scoped command (`Entry.requiresClass`) is filtered out of
        //    the vocabulary in a document of another class, so beamer's
        //    `\frametitle` and `\alert` cannot bury `\frac` and `\alpha` in
        //    an article — they lead on table order, being text entries, and
        //    no ranking within the list can undo that. The class is the one
        //    this text declares, else the project root's (`projectClass`: an
        //    included chapter or slide file declares none, and its root
        //    does), else unknown, which gates nothing (`Entry.offered`). The
        //    gate has no exceptions: neither the name typed out in full nor
        //    one the document already uses (3. below) brings `\email` back
        //    into an article, where pdflatex has no such command.
        let documentClass = documentClass(in: text) ?? projectClass
        func inThisClass(_ name: String) -> Bool {
            Vocabulary.byName[name]?.offered(inClass: documentClass) ?? true
        }
        /// 0 the exact spelling, 1 a project declaration, 2 a math command,
        /// 3 everything else. Only consulted when `mathMode` is on.
        var vocabulary: [(suggestion: Suggestion, rank: Int)] = []
        var hidden: [(suggestion: Suggestion, rank: Int)] = []
        // The measured package commands the vocabulary's annotations do not
        // present (`Entry.annotated` false: babel's `\frq`, xy's `\frm`) are
        // held back: they are offered only when no annotated command matches,
        // allowed or hidden by the mode, so `\fr` still means `\frac`. The
        // exact spelling is never held back.
        var annotatedMatched = false
        var unannotated: [(suggestion: Suggestion, rank: Int)] = []
        var unannotatedHidden: [(suggestion: Suggestion, rank: Int)] = []
        for name in exact + supported where name.hasPrefix(prefix) && inThisClass(name) && offered.insert(name).inserted {
            if let item = declared[name], let metadata {
                vocabulary.append((Suggestion(label: "\\" + name, insertText: "\\" + name, kind: .command,
                                              detail: item.detail(noun: "declared", revision: metadata.revision) + " · overrides the builtin"),
                                   name == prefix ? 0 : 1))
            } else {
                let entry = Vocabulary.byName[name] ?? Vocabulary.generic(name)
                let row = (Suggestion(label: entry.label, insertText: "\\" + name, kind: .command, detail: entry.detail,
                                      snippet: entry.snippet),
                           name == prefix ? 0 : entry.mode == .math ? 2 : 3)
                let allowed = allows(entry, mathMode: mathMode)
                if !entry.annotated && name != prefix {
                    if allowed { unannotated.append(row) } else { unannotatedHidden.append(row) }
                    continue
                }
                annotatedMatched = annotatedMatched || entry.annotated
                if allowed { vocabulary.append(row) } else { hidden.append(row) }
            }
        }
        if !annotatedMatched {
            vocabulary += unannotated
            hidden += unannotatedHidden
        }
        // The buffer's own declarations (then the other open documents') sit
        // right under the exact spelling and above the rest of the vocabulary:
        // with the list capped at `maxSuggestions`, a `\foo` the author just
        // defined must not be buried under the compiler's `\f…` entries. A
        // name the vocabulary already offers keeps its entry (`offered`), so
        // `\renewcommand{\vec}` still shows the compiler's `\vec` row.
        var declaredRows: [(suggestion: Suggestion, rank: Int)] = []
        // Rows: the buffer's own declarations (with their argument shape as
        // the snippet), the other open documents' (names only: the
        // scheduler hands the names), then the project's package and class
        // files' ("declared in mystyle.sty", with the shape).
        var rows: [(name: String, where_: String, snippet: Snippet?)] = declaredHere.map { ($0.name, "declared in this document", $0.snippet) }
        rows += declaredElsewhere.map { ($0, "declared in an open document", nil) }
        rows += packageDeclarations.filter { $0.declaration.kind == .command }.map { ($0.declaration.name, $0.detail, $0.declaration.snippet) }
        for row in rows where row.name.hasPrefix(prefix) && offered.insert(row.name).inserted {
            let name = row.name
            // Once the index has answered for this revision its line is the
            // richer one (file, use count); until then the buffer's.
            var detail = declared[name].flatMap { item in metadata.map { item.detail(noun: "declared", revision: $0.revision) } } ?? row.where_
            if let message = metadata?.diagnosticsByCommand[name] { detail += " — " + message }
            declaredRows.append((Suggestion(label: "\\" + name, insertText: "\\" + name, kind: .command, detail: detail, snippet: row.snippet), 1))
        }
        vocabulary.insert(contentsOf: declaredRows, at: vocabulary.first?.rank == 0 ? 1 : 0)
        func ordered(_ rows: [(suggestion: Suggestion, rank: Int)]) -> [Suggestion] {
            guard mathFirst else { return rows.map(\.suggestion) }
            // Stable: equal ranks keep the table order they were filled in.
            return rows.enumerated().sorted { a, b in
                a.element.rank != b.element.rank ? a.element.rank < b.element.rank : a.offset < b.offset
            }.map(\.element.suggestion)
        }
        out += ordered(vocabulary)
        let documentRowsStart = out.count
        if let metadata {
            for item in metadata.commands where item.name.hasPrefix(prefix) && item.name != prefix && offered.insert(item.name).inserted {
                out.append(Suggestion(label: "\\" + item.name, insertText: "\\" + item.name, kind: .command,
                                      detail: item.detail(noun: "declared", revision: metadata.revision)))
            }
        }
        // 3. Commands typed in the document that neither the vocabulary, the
        //    document (`declaredHere`) nor the project declares, with the
        //    engine's own diagnostic when it named the command at this
        //    revision. Never "unsupported": the vocabulary is not a list of
        //    what the engine runs.
        for name in scan.commands where !offered.contains(name) && inThisClass(name) {
            var detail = usedInDocumentDetail
            if let message = metadata?.diagnosticsByCommand[name] { detail += " — " + message }
            out.append(Suggestion(label: "\\" + name, insertText: "\\" + name, kind: .command, detail: detail))
        }
        // The project's and this text's own commands (2b and 3) come after
        // the vocabulary, but the cap must not cut them all: a `\new`
        // prefix alone matches a dozen vocabulary entries, and every new
        // inventory entry (`\newgeometry`) would push the author's own
        // `\newwidget` — with the compiler's diagnostic for it — out of
        // the list. Up to `reservedDocumentRows` of them keep a place,
        // taken from the end of the vocabulary.
        if out.count > maxSuggestions, documentRowsStart < out.count {
            let documentRows = out[documentRowsStart...]
            let keep = min(documentRows.count, Self.reservedDocumentRows)
            if documentRowsStart > maxSuggestions - keep {
                out = Array(out[..<(maxSuggestions - keep)]) + Array(documentRows.prefix(keep))
            }
        }
        // The mode filter must never leave the author with nothing: an
        // otherwise empty list shows the commands it hid.
        if out.isEmpty { out = ordered(hidden) }
        // 4. Fuzzy fallback: when nothing starts with the prefix, vocabulary
        //    commands whose name contains the typed characters in order
        //    (`\sbs` → `\subsection`), under the same mode filter with the
        //    same escape hatch, and the unannotated package commands only when
        //    no annotated one matches.
        if out.isEmpty, prefix.utf8.count >= 2 {
            for annotated in [true, false] where out.isEmpty {
                var fuzzyHidden: [Suggestion] = []
                for name in supported where out.count < maxSuggestions && !offered.contains(name)
                    && (Vocabulary.byName[name]?.annotated ?? true) == annotated
                    && inThisClass(name) && matchRank(name, prefix: prefix) == 2 {
                    offered.insert(name)
                    let entry = Vocabulary.byName[name] ?? Vocabulary.generic(name)
                    let row = Suggestion(label: entry.label, insertText: "\\" + name, kind: .command, detail: entry.detail, snippet: entry.snippet)
                    if allows(entry, mathMode: mathMode) { out.append(row) } else if fuzzyHidden.count < maxSuggestions { fuzzyHidden.append(row) }
                }
                if out.isEmpty { out = fuzzyHidden }
            }
        }
        return Array(out.prefix(maxSuggestions))
    }

    /// The detail of a command the document uses that the vocabulary does not
    /// list: unknown to completion, never "unsupported" (a command outside
    /// the vocabulary still runs as pdfLaTeX runs it).
    static let usedInDocumentDetail = "used in this document"

    /// The detail of a package package-smoke measured equal to pdfLaTeX.
    static let measuredPackageDetail = "package · typeset as pdfLaTeX does (package smoke test)"
    /// The detail of any other package: unknown, never "unsupported".
    static let packageDetail = "package"

    /// Packages the bundled inventory measured equal to pdfLaTeX (package-smoke).
    static let measuredPackages: [String] = (Vocabulary.inventory.packages ?? []).filter { $0.verdict == "equal" }.map(\.name)
    private static let measuredPackageSet = Set(measuredPackages)

    /// `\usepackage{` candidates: common CTAN package names (static), then
    /// every other package the inventory measured.
    static let knownPackages = [
        "amsmath", "amssymb", "amsthm", "amsfonts", "mathtools", "graphicx", "hyperref", "geometry", "inputenc", "fontenc",
        "babel", "xcolor", "color", "tikz", "pgfplots", "booktabs", "tabularx", "array", "multirow", "longtable", "enumitem",
        "natbib", "biblatex", "cite", "url", "listings", "minted", "float", "caption", "subcaption", "subfig", "setspace",
        "fancyhdr", "titlesec", "microtype", "lmodern", "fontspec", "unicode-math", "siunitx", "physics", "bm", "cleveref",
        "algorithm", "algorithmic", "algorithm2e", "verbatim", "comment", "todonotes", "lipsum", "parskip", "csquotes",
        "textcomp", "wrapfig", "adjustbox", "pdfpages", "xspace", "etoolbox", "ifthen", "calc", "times", "mathptmx",
    ]

    /// `\usepackage{`/`\RequirePackage{` candidates: the project's own
    /// `.sty` files first (`projectPackageFiles`, the paths the compiler
    /// resolves `\usepackage` against — a member, a file next to the entry,
    /// a `texinputs` directory, a resolved package), then the CTAN names.
    static func packageSuggestions(prefix: String, projectPackageFiles: [String] = []) -> [Suggestion] {
        var seen = Set<String>()
        let own = projectPackageFiles.filter { ($0 as NSString).pathExtension.lowercased() == "sty" }
            .map { path in (name: (ProjectManifest.packageDisplayName(path) as NSString).deletingPathExtension, file: ProjectManifest.packageDisplayName(path)) }
            .filter { seen.insert($0.name).inserted }
        let ownRows = fuzzyFilter(own, prefix: prefix) { $0.name }.map {
            Suggestion(label: $0.name, insertText: $0.name, kind: .command, detail: "package in this project · \($0.file)")
        }
        var listed = Set(knownPackages)
        let candidates = knownPackages + measuredPackages.filter { listed.insert($0).inserted }
        let names = fuzzyFilter(candidates.filter { !seen.contains($0) }, prefix: prefix) { $0 }
        return Array((ownRows + names.map {
            Suggestion(label: $0, insertText: $0, kind: .command,
                       detail: measuredPackageSet.contains($0) ? measuredPackageDetail : packageDetail)
        }).prefix(maxSuggestions))
    }

    /// `\documentclass{`/`\LoadClass{` candidates: the standard and common
    /// CTAN classes (static, like `knownPackages`).
    static let knownClasses = [
        "article", "report", "book", "letter", "beamer", "memoir", "amsart", "amsbook", "amsproc", "scrartcl", "scrreprt", "scrbook",
        "scrlttr2", "standalone", "IEEEtran", "acmart", "revtex4-2", "elsarticle", "llncs", "proc", "slides", "minimal", "exam",
        "moderncv", "tufte-handout", "tufte-book", "subfiles",
    ]

    /// `\documentclass{`/`\LoadClass{` candidates: the project's own `.cls`
    /// files first, then `knownClasses`.
    static func classSuggestions(prefix: String, projectPackageFiles: [String] = []) -> [Suggestion] {
        var seen = Set<String>()
        let own = projectPackageFiles.filter { ($0 as NSString).pathExtension.lowercased() == "cls" }
            .map { path in (name: (ProjectManifest.packageDisplayName(path) as NSString).deletingPathExtension, file: ProjectManifest.packageDisplayName(path)) }
            .filter { seen.insert($0.name).inserted }
        let ownRows = fuzzyFilter(own, prefix: prefix) { $0.name }.map {
            Suggestion(label: $0.name, insertText: $0.name, kind: .command, detail: "class in this project · \($0.file)")
        }
        let names = fuzzyFilter(knownClasses.filter { !seen.contains($0) }, prefix: prefix) { $0 }
        return Array((ownRows + names.map {
            Suggestion(label: $0, insertText: $0, kind: .command, detail: "document class")
        }).prefix(maxSuggestions))
    }

    /// `\input{`/`\include{` (project documents) and `\includegraphics{`
    /// (image files) candidates, matched on the path or its basename.
    private static func fileSuggestions(prefix: String, files: [String], detail: String) -> [Suggestion] {
        var seen = Set<String>()
        let unique = files.filter { seen.insert($0).inserted }
        let matched = fuzzyFilter(unique, prefix: prefix) { path in
            let base = path.split(separator: "/").last.map(String.init) ?? path
            return matchRank(path, prefix: prefix) != nil ? path : base
        }
        return matched.prefix(maxSuggestions).map {
            Suggestion(label: $0, insertText: $0, kind: .command, detail: detail)
        }
    }

    /// Image files `\includegraphics{}` can read under `root`, as project-relative
    /// paths in sorted order: graphicx's extensions (`graphicsExtensions`),
    /// hidden entries and package contents skipped, at most `limit` files and
    /// `visitLimit` directory entries walked so a root that is really a home
    /// directory costs a bounded scan, not a crawl. Runs off-main (the
    /// scheduler's job) and only when the caret is in a graphics argument.
    static func graphicsFiles(under root: URL, limit: Int = 500, visitLimit: Int = 5000) -> [String] {
        let extensions = Set(EditorIntelligence.graphicsExtensions)
        guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey],
                                                          options: [.skipsHiddenFiles, .skipsPackageDescendants]) else { return [] }
        let base = root.standardizedFileURL.path
        var out: [String] = []
        var visited = 0
        for case let url as URL in walker {
            visited += 1
            if visited > visitLimit || out.count >= limit { break }
            guard extensions.contains(url.pathExtension.lowercased()),
                  (try? url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true else { continue }
            let path = url.standardizedFileURL.path
            guard path.hasPrefix(base + "/") else { continue }
            out.append(String(path.dropFirst(base.count + 1)))
        }
        return out.sorted()
    }

    /// `documentClass` is the class the gate on class-scoped environments
    /// reads — the text's own `\documentclass`, else the project root's, else
    /// nil (`commandSuggestions` resolves commands the same way): beamer's
    /// `invisibleenv` is not offered in an article, and an unknown class
    /// gates nothing. The escape hatches match the commands': the name typed
    /// out in full, and an environment the document already opens or
    /// declares, are never hidden.
    private static func environmentSuggestions(prefix: String, tokenStart: Int, caretUTF16: Int? = nil, text: String, closing: Bool,
                                               metadata: Metadata?, recent: [String], documentClass: String?,
                                               indentUnit: String, rules: EnvironmentEditingRules,
                                               packageEnvironments: [PackageDeclaration] = []) -> [Suggestion] {
        var names: [String] = []
        if closing {
            names += openEnvironments(in: text, beforeByte: tokenStart).reversed().map(\.name)
        }
        let declared = declaredEnvironments(in: text)
        // The project's package and class files' `\newenvironment`/`\newtheorem`s
        // ("declared in mystyle.sty"), after the buffer's own.
        let fromPackages = Dictionary(packageEnvironments.map { ($0.declaration.name, $0.detail) }, uniquingKeysWith: { a, _ in a })
        let known = knownEnvironments.filter { $0 == prefix || Vocabulary.environmentOffered($0, inClass: documentClass) }
        let offered = Set(known + declared + fromPackages.keys)
        // Recently accepted names first (the environments this author keeps
        // opening), then the compiler's table, the document's declarations and
        // the names it already uses.
        names += recent.filter { offered.contains($0) }
        names += known
        names += declared
        names += packageEnvironments.map(\.declaration.name)
        names += documentEnvironments(in: text, excludingArgumentAt: caretUTF16)
        var seen = Set<String>()
        var out: [Suggestion] = []
        // Opening an environment inserts its body skeleton with the caret on
        // the (indented) middle line; closing stays the exact name.
        let indent = closing ? "" : lineIndent(in: text, beforeByte: tokenStart)
        for name in fuzzyFilter(names, prefix: prefix, key: { $0 }) where seen.insert(name).inserted {
            var detail = knownEnvironments.contains(name) ? "supported by this compiler"
                : declared.contains(name) ? "declared in this document"
                : fromPackages[name] ?? "seen in this document"
            if let message = metadata?.diagnosticsByEnvironment[name] { detail += " — " + message }
            let snippet = closing ? nil : environmentSnippet(name, indent: indent, unit: indentUnit, rules: rules)
            out.append(Suggestion(label: name, insertText: name + "}", kind: .environment, detail: detail, snippet: snippet))
        }
        return Array(out.prefix(maxSuggestions))
    }

    /// Body skeleton inserted after `\begin{` for `name`: the caret on the
    /// middle line — indented one `unit` when `rules` indent that body — or
    /// inside the first placeholder of a richer template (`figure`/`table`
    /// with `\centering`, `\caption{}` and `\label{}`), the later
    /// placeholders as Tab stops. The middle line starts with the rules'
    /// line template for the environment (`\item ` in a list, with the
    /// caret after it; `\item[] ` in a description, with the caret inside
    /// the brackets and a stop after them). Offsets are UTF-16 into the
    /// inserted text, which starts right after the `\begin{` the user typed.
    /// The shared core's `LaTeXSnippets.environment`, as on the iPad.
    static func environmentSnippet(_ name: String, indent: String, unit: String = "", rules: EnvironmentEditingRules = .conventional) -> Snippet {
        LaTeXSnippets.environment(name, indent: indent, unit: unit, rules: rules)
    }

    /// One candidate for `\label{`: a key derived from the enclosing
    /// `\section`/`\subsection` title (`sec:` + kebab-case), made unique against
    /// the document's labels and the project index's labels at this revision.
    private static func labelSuggestions(prefix: String, tokenStart: Int, text: String, metadata: Metadata?) -> [Suggestion] {
        let heading = enclosingHeading(in: text, beforeByte: tokenStart)
        let slug = heading.map { kebabCase($0.title) } ?? ""
        var taken = Set(labels(in: text))
        if let metadata { taken.formUnion(metadata.labels.map(\.name)) }
        // The key's prefix follows the innermost open environment (`fig:`
        // inside figure, `tab:` inside table, `eq:` inside a math display);
        // `sec:` for a heading's own label.
        let (kind, noun) = labelPrefix(forEnvironment: openEnvironments(in: text, beforeByte: tokenStart).last?.name)
        guard !slug.isEmpty || kind != "sec:" else { return [] }
        let base = kind + slug
        var out: [Suggestion] = []
        if !slug.isEmpty {
            var key = base
            var n = 2
            while taken.contains(key) { key = "\(base)-\(n)"; n += 1 }
            if matchRank(key, prefix: prefix) != nil {
                var detail = heading.map { kind == "sec:" ? "unique key for \\\($0.command){\($0.title)}" : "unique \(noun) key under \\\($0.command){\($0.title)}" }
                    ?? "unique \(noun) key"
                if key != base { detail += " (\(base) is taken)" }
                if let metadata { detail += " · checked against \(metadata.labels.count) project label\(metadata.labels.count == 1 ? "" : "s") · revision \(metadata.revision)" }
                out.append(Suggestion(label: key, insertText: key + "}", kind: .reference, detail: detail))
            }
        }
        if kind != "sec:", prefix.isEmpty || kind.hasPrefix(prefix) {
            out.append(Suggestion(label: kind, insertText: kind, kind: .reference, detail: "\(noun) key prefix"))
        }
        return out
    }

    /// Conventional label prefix and noun for the innermost open environment.
    static func labelPrefix(forEnvironment env: String?) -> (String, String) {
        let base = env.map { $0.hasSuffix("*") ? String($0.dropLast()) : $0 } ?? ""
        switch base {
        case "figure", "wrapfigure", "subfigure": return ("fig:", "figure")
        case "table", "tabular", "longtable": return ("tab:", "table")
        case "equation", "align", "gather", "multline", "flalign", "alignat", "eqnarray", "displaymath", "subequations":
            return ("eq:", "equation")
        case "lstlisting", "minted", "algorithm": return ("lst:", "listing")
        case "theorem", "lemma", "proposition", "corollary", "definition": return ("thm:", "theorem")
        default: return ("sec:", "section")
        }
    }

    private static func referenceSuggestions(prefix: String, text: String, metadata: Metadata?,
                                             projectLabels: [ProjectLabels.Label] = []) -> [Suggestion] {
        var seen = Set<String>()
        var out: [Suggestion] = []
        for label in labels(in: text) where matchRank(label, prefix: prefix) != nil && seen.insert(label).inserted {
            var detail = "\\label in this document"
            if let metadata, metadata.unresolvedReferences.contains(label) {
                detail += " — undefined when revision \(metadata.revision) compiled"
            }
            out.append(Suggestion(label: label, insertText: label + "}", kind: .reference, detail: detail))
        }
        // The project's other files, read directly (ProjectLabels.swift).
        for item in projectLabels where matchRank(item.name, prefix: prefix) != nil && seen.insert(item.name).inserted {
            out.append(Suggestion(label: item.name, insertText: item.name + "}", kind: .reference, detail: "\\label in \(item.path)"))
        }
        // Labels the project index knows from other documents of the project.
        if let metadata {
            for item in metadata.labels where matchRank(item.name, prefix: prefix) != nil && seen.insert(item.name).inserted {
                out.append(Suggestion(label: item.name, insertText: item.name + "}", kind: .reference,
                                      detail: item.detail(noun: "defined", revision: metadata.revision)))
            }
        }
        // Exact and prefix matches before subsequence matches, each in source order.
        return Array(fuzzyFilter(out, prefix: prefix, key: \.label).prefix(maxSuggestions))
    }

    /// `\cite{` candidates: `\bibitem` keys of this document, then the
    /// project index's citation keys. Where a key comes from is stated from
    /// the helper-declared document kinds bound to the same snapshot
    /// (`Metadata.documentKinds`), never inferred from a file name: a record
    /// in a declared bibliography, a `\bibitem` in a LaTeX source, a key the
    /// helper did not report a kind for, or a cited key with no definition
    /// (which says how to declare the .bib). Declared-bibliography records
    /// rank first among the index keys, unresolved keys last.
    /// Then the records `BibScanner` read straight from the project's `.bib`
    /// files (`@article · refs.bib`; author, year and title as documentation line): with
    /// no helper attached they are the only `.bib` keys there are; with one,
    /// the helper's row for a key wins and only gains the record's line.
    private static func citationSuggestions(prefix: String, text: String, metadata: Metadata?,
                                            bibliographyEntries: [BibScanner.Entry] = []) -> [Suggestion] {
        var seen = Set<String>()
        var out: [Suggestion] = []
        for key in bibitems(in: text) where matchRank(key, prefix: prefix) != nil && seen.insert(key).inserted {
            out.append(Suggestion(label: key, insertText: key + "}", kind: .citation, detail: "\\bibitem in this document"))
        }
        if let metadata {
            var ranked: [(rank: Int, suggestion: Suggestion)] = []
            for item in metadata.citations where matchRank(item.name, prefix: prefix) != nil && seen.insert(item.name).inserted {
                let (rank, detail) = citationDetail(item, metadata: metadata)
                ranked.append((rank, Suggestion(label: item.name, insertText: item.name + "}", kind: .citation, detail: detail)))
            }
            // Stable: the index's own (sorted) order within a rank.
            out += ranked.enumerated().sorted { a, b in a.element.rank != b.element.rank ? a.element.rank < b.element.rank : a.offset < b.offset }
                .map(\.element.suggestion)
        }
        if !bibliographyEntries.isEmpty {
            let byKey = Dictionary(bibliographyEntries.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
            for i in out.indices where out[i].documentation == nil {
                if let entry = byKey[out[i].label] { out[i].documentation = entry.documentation }
            }
            for entry in bibliographyEntries where matchRank(entry.key, prefix: prefix) != nil && seen.insert(entry.key).inserted {
                out.append(Suggestion(label: entry.key, insertText: entry.key + "}", kind: .citation, detail: entry.detail,
                                      documentation: entry.documentation))
            }
        }
        return Array(fuzzyFilter(out, prefix: prefix, key: \.label).prefix(maxSuggestions))
    }

    /// Rank (0 declared bibliography record, 1 `\bibitem` in a LaTeX source,
    /// 2 kind unknown, 3 unresolved) and detail text for an index citation.
    static func citationDetail(_ item: Metadata.Item, metadata: Metadata) -> (rank: Int, detail: String) {
        var s: String
        var rank: Int
        if item.definitions == 0 {
            rank = 3
            s = "cited but not defined in a declared bibliography source"
            if let declared = metadata.declaredBibliographies, declared.isEmpty {
                s += " (none declared)"
            }
        } else {
            let path = item.definedIn ?? "project"
            switch metadata.isDeclaredBibliography(item.definedIn) {
            case true?: rank = 0; s = "record in \(path) (declared bibliography)"
            case false?: rank = 1; s = "\\bibitem in \(path)"
            case nil: rank = 2; s = "defined in \(path) (kind not reported by this helper)"
            }
            if item.definitions > 1 { s += " (+\(item.definitions - 1) more)" }
        }
        if item.occurrences > 0 { s += " · \(item.occurrences)\(item.locationsTruncated ? "+" : "") use\(item.occurrences == 1 ? "" : "s")" }
        return (rank, s + " · revision \(metadata.revision)")
    }

    private static func wordSuggestions(prefix: String, tokenStart: Int, text: String) -> [Suggestion] {
        let counts = wordFrequencies(in: text, prefix: prefix, excludingTokenAt: tokenStart)
        let ranked = counts.sorted { a, b in a.value != b.value ? a.value > b.value : a.key < b.key }
        return ranked.prefix(maxSuggestions).map {
            Suggestion(label: $0.key, insertText: $0.key, kind: .word, detail: "\($0.value)× in this document")
        }
    }

    // MARK: document scans (UTF-8 bytes; only matches become Strings)

    struct OpenEnvironment: Equatable { let name: String; let byte: Int }

    /// One pass for the `\`-token case: environments still open before the
    /// token plus every distinct control word starting with `prefix` (the token
    /// itself excluded).
    static func scanCommands(in text: String, tokenStart: Int, prefix: String) -> (open: [OpenEnvironment], commands: [String]) {
        var stack: [OpenEnvironment] = []
        var commands: [String] = []
        var seen = Set<String>()
        let pre = Array(prefix.utf8)
        withBytes(text) { b in
            forEachCommand(in: b, upTo: b.count) { name, nameStart, arg in
                let byte = nameStart - 1
                if byte < tokenStart, let arg {
                    if bytes(name, equal: "begin") {
                        stack.append(OpenEnvironment(name: String(decoding: arg, as: UTF8.self), byte: byte))
                    } else if bytes(name, equal: "end") {
                        let env = String(decoding: arg, as: UTF8.self)
                        if let i = stack.lastIndex(where: { $0.name == env }) { stack.remove(at: i) }
                    }
                }
                guard byte != tokenStart, name.count >= pre.count,
                      pre.isEmpty || memcmp(name.baseAddress, pre, pre.count) == 0 else { return }
                let word = String(decoding: name, as: UTF8.self)
                if seen.insert(word).inserted { commands.append(word) }
            }
        }
        return (stack, commands)
    }

    /// `\begin{X}` before `byte` with no matching `\end{X}` before it, outermost first.
    static func openEnvironments(in text: String, beforeByte byte: Int) -> [OpenEnvironment] {
        var stack: [OpenEnvironment] = []
        withBytes(text) { b in
            let limit = min(byte, b.count)
            forEachCommand(in: b, upTo: limit) { name, nameStart, arg in
                guard let arg else { return }
                if bytes(name, equal: "begin") {
                    stack.append(OpenEnvironment(name: String(decoding: arg, as: UTF8.self), byte: nameStart - 1))
                } else if bytes(name, equal: "end") {
                    let env = String(decoding: arg, as: UTF8.self)
                    if let i = stack.lastIndex(where: { $0.name == env }) { stack.remove(at: i) }
                }
            }
        }
        return stack
    }

    /// The class of `\documentclass[options]{class}`, or nil when the text
    /// declares none — a fragment `\input` into a root file, or a bare
    /// snippet. Read from a document's own text, which is where this file
    /// learns every other structural fact about it (`scanCommands`,
    /// `openEnvironments`, `labels`). For an included file the project layer
    /// runs the same scan over the root document
    /// (`ProjectDocuments.entryDocumentClass`); the preview-controller's
    /// `document_kinds` records `latex` vs `bibliography`, never the class.
    ///
    /// Scanning stops at the first `\begin`: `\documentclass` is a preamble
    /// statement, so a later one is prose about LaTeX rather than this
    /// document's own declaration, and the scan stays proportional to the
    /// preamble rather than to the document. A `%` comment is skipped to the
    /// end of its line, so a commented-out declaration does not count.
    static func documentClass(in text: String) -> String? {
        withBytes(text) { b -> String? in
            guard let p = b.baseAddress else { return nil }
            let n = b.count
            let table = wordByteClass
            var i = 0
            while i < n {
                if p[i] == UInt8(ascii: "%") {
                    while i < n, p[i] != UInt8(ascii: "\n") { i += 1 }
                    i += 1
                    continue
                }
                guard p[i] == backslash else { i += 1; continue }
                var j = i + 1
                while j < n, table[Int(p[j])] == 1 { j += 1 }
                guard j > i + 1 else { i = j + 1; continue } // `\\`, `\%`, `\{`
                let name = UnsafeBufferPointer(start: p + i + 1, count: j - i - 1)
                if bytes(name, equal: "begin") { return nil } // the preamble ended without one
                guard bytes(name, equal: "documentclass") else { i = j; continue }
                var k = j
                func skipBlanks() {
                    while k < n, p[k] == UInt8(ascii: " ") || p[k] == UInt8(ascii: "\t") || p[k] == UInt8(ascii: "\n") { k += 1 }
                }
                skipBlanks()
                if k < n, p[k] == UInt8(ascii: "[") { // `[11pt,a4paper]` is optional
                    while k < n, p[k] != UInt8(ascii: "]") { k += 1 }
                    k += 1
                    skipBlanks()
                }
                guard k < n, p[k] == UInt8(ascii: "{") else { i = j; continue }
                let start = k + 1
                var end = start
                while end < n, p[end] != UInt8(ascii: "}"), p[end] != UInt8(ascii: "\n") { end += 1 }
                guard end < n, p[end] == UInt8(ascii: "}") else { i = j; continue }
                let cls = String(decoding: UnsafeBufferPointer(start: p + start, count: end - start), as: UTF8.self)
                    .trimmingCharacters(in: .whitespaces)
                return cls.isEmpty ? nil : cls
            }
            return nil
        }
    }

    /// Environments the document defines, in order: the first argument of
    /// `\newenvironment`, `\renewenvironment`, `\newtheorem` and `\newtheorem*`
    /// (`\newtheorem{lemma}{Lemma}` makes `lemma` an environment before it is
    /// ever used, which is when `\begin{lem` wants it).
    static func declaredEnvironments(in text: String) -> [String] {
        var out: [String] = []
        withBytes(text) { b in
            guard let p = b.baseAddress else { return }
            forEachCommand(in: b, upTo: b.count) { name, nameStart, arg in
                var group = arg
                if group == nil, bytes(name, equal: "newtheorem") {
                    // `\newtheorem*{name}`: the star sits between the name and the brace.
                    var j = nameStart + name.count
                    guard j + 1 < b.count, p[j] == UInt8(ascii: "*"), p[j + 1] == UInt8(ascii: "{") else { return }
                    j += 2
                    let start = j
                    while j < b.count, p[j] != UInt8(ascii: "}"), p[j] != UInt8(ascii: "{"), p[j] != backslash, p[j] != UInt8(ascii: "\n") { j += 1 }
                    guard j < b.count, p[j] == UInt8(ascii: "}") else { return }
                    group = UnsafeBufferPointer(start: p + start, count: j - start)
                }
                guard let group, !group.isEmpty,
                      bytes(name, equal: "newtheorem") || bytes(name, equal: "newenvironment") || bytes(name, equal: "renewenvironment")
                else { return }
                let env = String(decoding: group, as: UTF8.self)
                if !out.contains(env) { out.append(env) }
            }
        }
        return out
    }

    /// Commands the document defines, in order: the control sequence after
    /// `\newcommand`, `\renewcommand`, `\providecommand` (braced or bare,
    /// starred or not), `\DeclareMathOperator[*]`, `\DeclareRobustCommand`,
    /// the xparse `\…DocumentCommand` family, `\DeclarePairedDelimiter`,
    /// `\def`/`\gdef`/`\edef`/`\xdef` and `\let` — the same definers
    /// go-to-definition follows (`EditorNavigation.commandDefiners`), matched
    /// here on bytes so the scan costs what `declaredEnvironments` does.
    /// `\newcommand{\foo}{x}` makes `\foo` the author's macro from the
    /// keystroke that writes it: completion offers it as declared and never
    /// as merely "used in this document", before any index reply.
    /// The names of `declarations(in:)`'s commands.
    static func declaredCommands(in text: String) -> [String] {
        declarations(in: text).filter { $0.kind == .command }.map(\.name)
    }

    /// One macro or environment a source declares, with the argument shape
    /// its definer states: `\newcommand{\emphx}[1]` is one mandatory
    /// argument, `[2][x]` one optional then one mandatory, `\def\foo#1#2` two,
    /// `\NewDocumentCommand{\x}{o m m}` one optional and two mandatory. The
    /// shape is the completion snippet (`\emphx{|}`), so a macro from a
    /// package completes like a command of the compiler's vocabulary.
    struct Declaration: Equatable {
        enum Kind: Equatable { case command, environment }
        var name: String
        var kind: Kind
        /// Mandatory arguments (the optional one, when there is one, not counted).
        var mandatory: Int
        /// Whether the first argument is optional (`[…]`).
        var optional: Bool
        /// The defining command (`newcommand`, `def`, `newif`, `newtheorem`, …).
        var definer: String

        /// `\emphx{}` with the caret inside, Tab through the rest; nil for a
        /// macro without mandatory arguments, or an environment.
        var snippet: Completion.Snippet? {
            guard kind == .command, mandatory > 0 else { return nil }
            return Completion.argumentSnippet(name: name, arguments: String(repeating: "{}", count: mandatory))
        }
    }

    /// Every declaration of `text`, in order, one per (kind, name): the
    /// command definers of `declaredCommands`, `\newif\iffoo` (which
    /// declares `\iffoo`, `\footrue` and `\foofalse`), and the environment
    /// definers `\newenvironment`, `\renewenvironment`, `\newtheorem[*]` and
    /// `\NewDocumentEnvironment`. Bytes only, like the rest of the scans.
    static func declarations(in text: String) -> [Declaration] {
        var out: [Declaration] = []
        var seen = Set<String>()
        func add(_ d: Declaration) {
            if seen.insert((d.kind == .command ? "c:" : "e:") + d.name).inserted { out.append(d) }
        }
        withBytes(text) { b in
            guard let p = b.baseAddress else { return }
            let n = b.count
            let table = wordByteClass
            func skipSpaces(_ j: inout Int) { while j < n, p[j] == UInt8(ascii: " ") || p[j] == UInt8(ascii: "\t") { j += 1 } }
            /// `[…]` at `j` on one line: the inner bytes and the index after `]`.
            func bracket(at j: Int) -> (inner: Range<Int>, after: Int)? {
                guard j < n, p[j] == UInt8(ascii: "[") else { return nil }
                var k = j + 1
                while k < n, p[k] != UInt8(ascii: "]"), p[k] != UInt8(ascii: "\n") { k += 1 }
                guard k < n, p[k] == UInt8(ascii: "]") else { return nil }
                return (j + 1 ..< k, k + 1)
            }
            /// A balanced `{…}` at `j` (may span lines; `\{` is an escape).
            func group(at j: Int) -> (inner: Range<Int>, after: Int)? {
                guard j < n, p[j] == UInt8(ascii: "{") else { return nil }
                var k = j + 1, depth = 1
                while k < n {
                    if p[k] == backslash { k += 2; continue }
                    if p[k] == UInt8(ascii: "{") { depth += 1 } else if p[k] == UInt8(ascii: "}") { depth -= 1; if depth == 0 { return (j + 1 ..< k, k + 1) } }
                    k += 1
                }
                return nil
            }
            forEachCommand(in: b, upTo: n) { name, nameStart, _ in
                let definesCmd = definesCommand(name)
                let isNewif = bytes(name, equal: "newif")
                let definesEnv = bytes(name, equal: "newenvironment") || bytes(name, equal: "renewenvironment")
                    || bytes(name, equal: "newtheorem") || bytes(name, equal: "NewDocumentEnvironment")
                guard definesCmd || isNewif || definesEnv else { return }
                let definer = String(decoding: name, as: UTF8.self)
                var j = nameStart + name.count
                if j < n, p[j] == UInt8(ascii: "*") { j += 1 }
                skipSpaces(&j)
                let macro: String
                if definesEnv {
                    guard let g = group(at: j) else { return }
                    let raw = String(decoding: UnsafeBufferPointer(rebasing: b[g.inner]), as: UTF8.self).trimmingCharacters(in: .whitespaces)
                    guard !raw.isEmpty, !raw.contains("\\"), !raw.contains("\n"), !raw.contains("{") else { return }
                    macro = raw
                    j = g.after
                } else {
                    let braced = j < n && p[j] == UInt8(ascii: "{")
                    if braced { j += 1; skipSpaces(&j) }
                    guard j < n, p[j] == backslash else { return }
                    let start = j + 1
                    var k = start
                    while k < n, table[Int(p[k])] == 1 { k += 1 }
                    guard k > start else { return } // `\def\@x`, `\let\{`: not a completable control word
                    if braced {
                        var close = k
                        skipSpaces(&close)
                        guard close < n, p[close] == UInt8(ascii: "}") else { return }
                        j = close + 1
                    } else {
                        j = k
                    }
                    macro = String(decoding: UnsafeBufferPointer(start: p + start, count: k - start), as: UTF8.self)
                }
                if isNewif {
                    // `\newif\iffoo`: the switch and its two setters.
                    guard macro.hasPrefix("if"), macro.count > 2 else { return }
                    let base = String(macro.dropFirst(2))
                    for switchName in [macro, base + "true", base + "false"] {
                        add(Declaration(name: switchName, kind: .command, mandatory: 0, optional: false, definer: definer))
                    }
                    return
                }
                // The argument shape, by the definer's own syntax.
                var mandatory = 0, optional = false
                switch definer {
                case "def", "gdef", "edef", "xdef":
                    // The parameter text `#1#2` up to the body.
                    var k = j
                    while k < n, p[k] != UInt8(ascii: "{"), p[k] != UInt8(ascii: "\n") {
                        if p[k] == UInt8(ascii: "#"), k + 1 < n, p[k + 1] >= 0x30, p[k + 1] <= 0x39 { mandatory += 1 }
                        k += 1
                    }
                case _ where definer.hasSuffix("DocumentCommand") || definer == "NewDocumentEnvironment":
                    // xparse: `{o m m}` — `m r R v b` mandatory, `o O s t d D e E` optional.
                    skipSpaces(&j)
                    if let spec = group(at: j) {
                        for c in b[spec.inner] {
                            switch c {
                            case UInt8(ascii: "m"), UInt8(ascii: "r"), UInt8(ascii: "R"), UInt8(ascii: "v"), UInt8(ascii: "b"): mandatory += 1
                            case UInt8(ascii: "o"), UInt8(ascii: "O"), UInt8(ascii: "s"), UInt8(ascii: "t"), UInt8(ascii: "d"), UInt8(ascii: "D"),
                                 UInt8(ascii: "e"), UInt8(ascii: "E"): optional = true
                            default: break
                            }
                        }
                    }
                case "let", "DeclareMathOperator", "DeclarePairedDelimiter":
                    if definer == "DeclarePairedDelimiter" { mandatory = 1 } // `\abs{x}`
                default:
                    // `[n]` then an optional `[default]`.
                    skipSpaces(&j)
                    if let count = bracket(at: j) {
                        let digits = String(decoding: UnsafeBufferPointer(rebasing: b[count.inner]), as: UTF8.self).trimmingCharacters(in: .whitespaces)
                        if let value = Int(digits) {
                            mandatory = max(0, value)
                            j = count.after
                            skipSpaces(&j)
                            if bracket(at: j) != nil { optional = true; mandatory = max(0, mandatory - 1) }
                        }
                    }
                }
                add(Declaration(name: macro, kind: definesEnv ? .environment : .command, mandatory: mandatory, optional: optional, definer: definer))
            }
        }
        return out
    }

    /// A source the editor is not editing but whose declarations it offers:
    /// a package input (`ProjectDocuments.ImplicitDocument` shape) with its
    /// project path.
    struct SourceDocument: Equatable, Sendable {
        var path: String
        var text: String
    }

    /// One declaration of a package or class file, with the file it came
    /// from (`ProjectManifest.packageDisplayName`: `mystyle.sty`) and, when
    /// the engine reported the file's `\ProvidesPackage`, its description.
    struct PackageDeclaration: Equatable {
        var declaration: Declaration
        var file: String
        var path: String
        var description: String? = nil

        /// The completion row's detail: `declared in mystyle.sty — my macros`.
        var detail: String { "declared in \(file)" + (description.map { " — \($0)" } ?? "") }
    }

    /// Every declaration of every package document, one per (kind, name)
    /// across them all (the first file wins, as LaTeX's first definition
    /// does for `\newcommand`).
    ///
    /// With `records` -- the compile result's `metadata.packages`
    /// (`Metadata.packages`) -- the rows are the engine's own definitions,
    /// in loading then definition order: a `macro`, `conditional`,
    /// `math_operator`, `length` or `register` is a command, an
    /// `environment` or `theorem` an environment (a `counter` names no
    /// control sequence and is skipped); the argument shape is the engine's
    /// `arity`, less the optional first parameter when the definer declared
    /// one; `definer` is as given. Without records (a bare text view, an
    /// older producer, no result yet) the documents are scanned lexically
    /// (`declarations`), in document then source order.
    static func packageDeclarations(in documents: [SourceDocument], records: [RuntimeV1.PackageRecord]? = nil) -> [PackageDeclaration] {
        var seen = Set<String>()
        var out: [PackageDeclaration] = []
        func add(_ d: Declaration, file: String, path: String, description: String?) {
            if seen.insert((d.kind == .command ? "c:" : "e:") + d.name).inserted {
                out.append(PackageDeclaration(declaration: d, file: file, path: path, description: description))
            }
        }
        if let records {
            for record in records {
                let file = ProjectManifest.packageDisplayName(record.path)
                for d in record.definitions {
                    guard let declaration = declaration(of: d) else { continue }
                    add(declaration, file: file, path: record.path, description: record.provides?.description)
                }
            }
            return out
        }
        for doc in documents {
            let file = ProjectManifest.packageDisplayName(doc.path)
            for d in declarations(in: doc.text) { add(d, file: file, path: doc.path, description: nil) }
        }
        return out
    }

    /// The engine's definition as a `Declaration`, or nil for a kind that
    /// names no command or environment (`counter`) or an unknown one.
    static func declaration(of d: RuntimeV1.PackageRecord.Definition) -> Declaration? {
        let kind: Declaration.Kind
        switch d.kind {
        case "macro", "conditional", "math_operator", "length", "register": kind = .command
        case "environment", "theorem": kind = .environment
        default: return nil
        }
        // A LaTeX definer's `[default]`, or an xparse specification whose
        // first argument is optional (`o m`, `O{x} m`): the first parameter
        // is the optional one, not counted as mandatory.
        let optional = d.optionalDefault != nil || d.signature.first.map { $0 == "o" || $0 == "O" } == true
        return Declaration(name: d.name, kind: kind, mandatory: max(0, d.arity - (optional ? 1 : 0)), optional: optional, definer: d.definer)
    }

    /// Whether a control word is one of `EditorNavigation.commandDefiners`,
    /// compared on bytes (length first, so most words cost one comparison).
    @inline(__always) private static func definesCommand(_ name: UnsafeBufferPointer<UInt8>) -> Bool {
        switch name.count {
        case 3: return bytes(name, equal: "def") || bytes(name, equal: "let")
        case 4: return bytes(name, equal: "gdef") || bytes(name, equal: "edef") || bytes(name, equal: "xdef")
        case 10: return bytes(name, equal: "newcommand")
        case 11: return bytes(name, equal: "newcommandx")
        case 12: return bytes(name, equal: "renewcommand")
        case 14: return bytes(name, equal: "providecommand")
        case 18: return bytes(name, equal: "NewDocumentCommand")
        case 19: return bytes(name, equal: "DeclareMathOperator")
        case 20: return bytes(name, equal: "DeclareRobustCommand") || bytes(name, equal: "RenewDocumentCommand")
        case 22: return bytes(name, equal: "ProvideDocumentCommand") || bytes(name, equal: "DeclareDocumentCommand")
            || bytes(name, equal: "DeclarePairedDelimiter")
        default: return false
        }
    }

    /// Names of environments appearing in `\begin{…}` anywhere in the document.
    /// `excludingArgumentAt`: a UTF-16 caret whose own `\begin{…}` argument
    /// is skipped -- the half-typed name under the caret, which auto-close
    /// has already braced, is not "seen in this document" (#2807).
    static func documentEnvironments(in text: String, excludingArgumentAt caret: Int? = nil) -> [String] {
        var out: [String] = []
        for u in EditorNavigation.uses(in: text as NSString) {
            guard u.name == "begin", let arg = u.arg, !arg.isEmpty else { continue }
            if let caret, let r = u.argRange, r.location <= caret, caret <= NSMaxRange(r) { continue }
            if !out.contains(arg) { out.append(arg) }
        }
        return out
    }

    /// Arguments of `\label{…}` anywhere in the document, in order.
    static func labels(in text: String) -> [String] {
        var out: [String] = []
        withBytes(text) { b in
            forEachCommand(in: b, upTo: b.count) { name, _, arg in
                if let arg, bytes(name, equal: "label") { out.append(String(decoding: arg, as: UTF8.self)) }
            }
        }
        return out
    }

    struct Heading: Equatable { let command: String; let title: String }

    /// The last `\section{…}`/`\subsection{…}` whose backslash lies before
    /// `byte`. The title is the balanced brace group (nested braces allowed,
    /// stops at a newline), so `\section{The \emph{Best} Idea}` is read whole.
    static func enclosingHeading(in text: String, beforeByte byte: Int) -> Heading? {
        var found: Heading?
        withBytes(text) { b in
            guard let p = b.baseAddress else { return }
            forEachCommand(in: b, upTo: min(byte, b.count)) { name, nameStart, _ in
                guard bytes(name, equal: "section") || bytes(name, equal: "subsection") else { return }
                var j = nameStart + name.count
                guard j < b.count, p[j] == UInt8(ascii: "{") else { return }
                j += 1
                var depth = 1
                let start = j
                while j < b.count, depth > 0, p[j] != UInt8(ascii: "\n") {
                    if p[j] == UInt8(ascii: "{") { depth += 1 } else if p[j] == UInt8(ascii: "}") { depth -= 1 }
                    j += 1
                }
                guard depth == 0 else { return }
                let title = String(decoding: UnsafeBufferPointer(start: p + start, count: j - 1 - start), as: UTF8.self)
                found = Heading(command: String(decoding: name, as: UTF8.self), title: title)
            }
        }
        return found
    }

    /// `The \emph{Best} Idea!` → `the-best-idea`: control words and braces are
    /// dropped, letters and digits (any script) are lowercased, every other run
    /// becomes one hyphen, and the result is trimmed.
    static func kebabCase(_ title: String) -> String {
        var cleaned = ""
        var skippingCommand = false
        for ch in title {
            if ch == "\\" { skippingCommand = true; continue }
            if skippingCommand {
                if ch.isLetter { continue }
                skippingCommand = false
            }
            if ch == "{" || ch == "}" { continue }
            cleaned.append(ch)
        }
        var out = ""
        var pendingHyphen = false
        for ch in cleaned.lowercased() {
            if ch.isLetter || ch.isNumber {
                if pendingHyphen, !out.isEmpty { out.append("-") }
                pendingHyphen = false
                out.append(ch)
            } else {
                pendingHyphen = true
            }
        }
        return out
    }

    /// Leading spaces/tabs of the line containing `byte`.
    static func lineIndent(in text: String, beforeByte byte: Int) -> String {
        withBytes(text) { b in
            guard let p = b.baseAddress else { return "" }
            var lineStart = min(byte, b.count)
            while lineStart > 0, p[lineStart - 1] != UInt8(ascii: "\n") { lineStart -= 1 }
            var j = lineStart
            while j < b.count, p[j] == UInt8(ascii: " ") || p[j] == UInt8(ascii: "\t") { j += 1 }
            return String(decoding: UnsafeBufferPointer(start: p + lineStart, count: j - lineStart), as: UTF8.self)
        }
    }

    /// Keys of `\bibitem{…}` anywhere in the document, in order. `\bibitem[x]{key}`
    /// is not matched (the brace does not follow the name); the project index
    /// covers that form.
    static func bibitems(in text: String) -> [String] {
        var out: [String] = []
        withBytes(text) { b in
            forEachCommand(in: b, upTo: b.count) { name, _, arg in
                if let arg, bytes(name, equal: "bibitem") { out.append(String(decoding: arg, as: UTF8.self)) }
            }
        }
        return out
    }

    /// Control words typed anywhere in the document that start with `prefix`,
    /// first occurrence first, excluding the one being typed (whose `\` is at
    /// `excludingTokenAt`).
    static func documentCommands(in text: String, excludingTokenAt tokenStart: Int, prefix: String = "") -> [String] {
        var out: [String] = []
        var seen = Set<String>()
        let pre = Array(prefix.utf8)
        withBytes(text) { b in
            forEachCommand(in: b, upTo: b.count) { name, nameStart, _ in
                guard nameStart - 1 != tokenStart, name.count >= pre.count,
                      pre.isEmpty || memcmp(name.baseAddress, pre, pre.count) == 0 else { return }
                let word = String(decoding: name, as: UTF8.self)
                if seen.insert(word).inserted { out.append(word) }
            }
        }
        return out
    }

    /// Words (letters only, more than 3 characters) starting with `prefix`
    /// (ASCII case-insensitive), counted. The word under the caret is not counted.
    static func wordFrequencies(in text: String, prefix: String, excludingTokenAt tokenStart: Int) -> [String: Int] {
        var counts: [String: Int] = [:]
        let lowered = prefix.utf8.map { c -> UInt8 in (c >= 0x41 && c <= 0x5A) ? c + 0x20 : c }
        guard let lower = lowered.first else { return counts }
        let upper: UInt8 = (lower >= 0x61 && lower <= 0x7A) ? lower - 0x20 : lower
        withBytes(text) { b in
            guard let p = b.baseAddress else { return }
            let table = wordByteClass
            let n = b.count
            // Jump between occurrences of the prefix's first byte (either case) with
            // memchr; only words starting there are walked byte by byte.
            var nextLower = next(lower, in: p, from: 0, count: n)
            var nextUpper = upper == lower ? n : next(upper, in: p, from: 0, count: n)
            while true {
                let start = min(nextLower, nextUpper)
                guard start < n else { break }
                var from = start + 1
                if start == 0 || table[Int(p[start - 1])] == 0 { // at a word start
                    var i = start + 1
                    var ascii = p[start] < 0x80
                    while i < n, table[Int(p[i])] != 0 { if p[i] >= 0x80 { ascii = false }; i += 1 }
                    from = i
                    // Cheap rejections first: length, control words (`\foo`), the token itself.
                    if i - start > 3, start != tokenStart, start == 0 || p[start - 1] != backslash,
                       hasPrefixCaseInsensitive(p, start: start, end: i, prefix: lowered) {
                        let word = String(decoding: UnsafeBufferPointer(start: p + start, count: i - start), as: UTF8.self)
                        // ASCII words are letters by construction; others are checked scalar by scalar.
                        if ascii || (word.unicodeScalars.count > 3 && word.unicodeScalars.allSatisfy({ $0.properties.isAlphabetic })) {
                            counts[word, default: 0] += 1
                        }
                    }
                }
                if nextLower < from { nextLower = next(lower, in: p, from: from, count: n) }
                if nextUpper < from { nextUpper = next(upper, in: p, from: from, count: n) }
            }
        }
        return counts
    }

    // MARK: revision-bound metadata from Rust producers

    /// Completion vocabulary produced by a Rust worker for one exact editor
    /// revision. Everything is bounded (`Limits`) and carries the revision it
    /// was produced for; `bound(to:)` is the only way to obtain metadata for a
    /// caret, and it refuses any other revision.
    struct Metadata: Equatable {
        enum Origin: Equatable {
            /// runtime-v1 `compile_result` for `projectId`.
            case compileResult(projectId: String)
            /// preview-controller `complete` reply, bound to the helper's
            /// per-document `source_versions` map (ledger revisions, not the
            /// editor revision; the caller maps between them).
            case projectIndex(sourceVersions: [String: Int])
        }

        /// One project-index name with its location counts (locations
        /// themselves are not retained; the helper caps them at 100 and flags
        /// truncation, which is preserved).
        struct Item: Equatable {
            let name: String
            let definitions: Int
            let occurrences: Int
            let locationsTruncated: Bool
            /// Project-relative path of the first definition, when any.
            let definedIn: String?

            func detail(noun: String, revision: Int) -> String {
                var s: String
                if definitions == 0 {
                    s = "unresolved in the project index"
                } else {
                    s = "\(noun) in \(definedIn ?? "project")"
                    if definitions > 1 { s += " (+\(definitions - 1) more)" }
                }
                if occurrences > 0 { s += " · \(occurrences)\(locationsTruncated ? "+" : "") use\(occurrences == 1 ? "" : "s")" }
                return s + " · revision \(revision)"
            }
        }

        enum Limits {
            /// Matches the helper's `limit` upper bound and location cap.
            static let maxItemsPerCategory = 100
            /// project-index bounds keys to 4096 bytes; longer names are dropped.
            static let maxNameBytes = 4096
            /// Largest `complete` reply decoded (100 items × 200 locations × ~80 B
            /// is ~1.6 MB; the helper frame limit is 16 MiB).
            static let maxReplyBytes = 4 << 20
            static let maxDiagnostics = 256
            static let maxMessageCharacters = 512
        }

        enum DecodeError: Error, Equatable {
            case tooLarge(bytes: Int)
            case malformed(String)
            /// The reply's `source_versions` differ from the versions the caller
            /// queried with: the helper answered for another snapshot.
            case staleSourceVersions(expected: [String: Int], got: [String: Int])
        }

        let origin: Origin
        /// Editor revision this metadata describes.
        let revision: Int
        var labels: [Item] = []
        var citations: [Item] = []
        var commands: [Item] = []
        /// First diagnostic message naming `\name`, keyed by name (no backslash).
        var diagnosticsByCommand: [String: String] = [:]
        /// `environment 'X' is not implemented; …` messages keyed by `X`.
        var diagnosticsByEnvironment: [String: String] = [:]
        /// Keys from `undefined reference 'key'` diagnostics.
        var unresolvedReferences: Set<String> = []
        /// The result's `metadata.packages`: what each project `.sty`/`.cls`
        /// defined, with the engine's spans (`RuntimeV1.PackageRecord`).
        /// Empty when the producer sent none (no package files, an older
        /// producer): `packageDeclarations(in:records:)` then scans the
        /// package texts instead.
        var packages: [RuntimeV1.PackageRecord] = []
        /// Some cap in `Limits` dropped data.
        var truncated = false
        /// Document kinds exactly as the helper's `snapshot` reported them
        /// for these `source_versions` (`latex` / `bibliography`), keyed by
        /// project path. Nil when no snapshot was bound (compile-result
        /// metadata, or a helper without `document_kinds`): the kind of a
        /// path is then unknown, never inferred from its name or text.
        var documentKinds: [String: String]?

        /// Whether `path` is a declared bibliography source at this snapshot:
        /// `true`/`false` when the helper reported a kind for exactly that
        /// path, nil when it did not (no snapshot bound, or the path is not
        /// in `document_kinds`) — unknown is never turned into a guess.
        func isDeclaredBibliography(_ path: String?) -> Bool? {
            guard let documentKinds, let path, let kind = documentKinds[path] else { return nil }
            return kind == "bibliography"
        }

        /// Declared bibliography paths at this snapshot (sorted); nil when unknown.
        var declaredBibliographies: [String]? {
            documentKinds.map { $0.filter { $0.value == "bibliography" }.keys.sorted() }
        }

        /// The metadata when it was produced for exactly `revision`, else nil.
        /// A nil `revision` (the editor has not told the view its revision)
        /// binds nothing.
        func bound(to revision: Int?) -> Metadata? {
            guard let revision, revision == self.revision else { return nil }
            return self
        }

        /// Vocabulary from the compiler's own result: the revision, its
        /// diagnostics and its `metadata.packages`.
        static func from(_ result: RuntimeV1.CompileResult) -> Metadata {
            var m = Metadata(origin: .compileResult(projectId: result.projectId), revision: result.revision)
            m.packages = result.metadata?.packages ?? []
            var used = 0
            for d in result.diagnostics {
                guard used < Limits.maxDiagnostics else { m.truncated = true; break }
                let message = d.message.count > Limits.maxMessageCharacters
                    ? String(d.message.prefix(Limits.maxMessageCharacters)) + "…" : d.message
                if let key = quoted(after: "undefined reference '", in: d.message) {
                    if m.unresolvedReferences.insert(key).inserted { used += 1 }
                } else if let env = quoted(after: "environment '", in: d.message) {
                    if m.diagnosticsByEnvironment[env] == nil { m.diagnosticsByEnvironment[env] = message; used += 1 }
                } else if let bs = d.message.firstIndex(of: "\\") {
                    let name = d.message[d.message.index(after: bs)...].prefix { $0.isASCII && $0.isLetter }
                    if !name.isEmpty, m.diagnosticsByCommand[String(name)] == nil {
                        m.diagnosticsByCommand[String(name)] = message
                        used += 1
                    }
                }
            }
            return m
        }

        /// Decodes a preview-controller `complete` reply payload
        /// (`{"source_versions": {path: revision}, "completions": [...]}`) for
        /// one `category` into metadata bound to `editorRevision`, the editor
        /// revision at which `expectedSourceVersions` was the current snapshot.
        /// A reply for other source versions is refused as stale.
        static func decodeProjectIndexReply(_ data: Data, category: Kind, editorRevision: Int,
                                            expectedSourceVersions: [String: Int]) throws -> Metadata {
            guard data.count <= Limits.maxReplyBytes else { throw DecodeError.tooLarge(bytes: data.count) }
            let reply: ProjectIndexReply
            do { reply = try JSONDecoder().decode(ProjectIndexReply.self, from: data) }
            catch { throw DecodeError.malformed("\(error)") }
            guard reply.sourceVersions == expectedSourceVersions else {
                throw DecodeError.staleSourceVersions(expected: expectedSourceVersions, got: reply.sourceVersions)
            }
            var m = Metadata(origin: .projectIndex(sourceVersions: reply.sourceVersions), revision: editorRevision)
            var items: [Item] = []
            var seen = Set<String>()
            for c in reply.completions {
                guard items.count < Limits.maxItemsPerCategory else { m.truncated = true; break }
                guard c.name.utf8.count <= Limits.maxNameBytes, !c.name.isEmpty else { m.truncated = true; continue }
                guard seen.insert(c.name).inserted else { continue }
                items.append(Item(name: c.name, definitions: c.definitions.count, occurrences: c.occurrences.count,
                                  locationsTruncated: c.locationsTruncated, definedIn: c.definitions.first?.path))
            }
            switch category {
            case .reference: m.labels = items
            case .citation: m.citations = items
            case .command: m.commands = items
            case .environment, .word: throw DecodeError.malformed("project index has no \(category) category")
            }
            return m
        }

        /// Decodes a preview-controller `snapshot` reply payload
        /// (`{"project_id", "source_versions", "membership_generation",
        /// "document_kinds": {path: "latex"|"bibliography"}}`) into metadata
        /// carrying only the declared kinds, bound to `editorRevision`. Refused
        /// (thrown) for other source versions or an unknown kind value; a
        /// reply without `document_kinds` (older helper) binds no kinds.
        static func decodeProjectIndexSnapshot(_ data: Data, editorRevision: Int,
                                               expectedSourceVersions: [String: Int]) throws -> Metadata {
            guard data.count <= Limits.maxReplyBytes else { throw DecodeError.tooLarge(bytes: data.count) }
            let reply: ProjectIndexSnapshot
            do { reply = try JSONDecoder().decode(ProjectIndexSnapshot.self, from: data) }
            catch { throw DecodeError.malformed("\(error)") }
            guard reply.sourceVersions == expectedSourceVersions else {
                throw DecodeError.staleSourceVersions(expected: expectedSourceVersions, got: reply.sourceVersions)
            }
            var m = Metadata(origin: .projectIndex(sourceVersions: reply.sourceVersions), revision: editorRevision)
            if let kinds = reply.documentKinds {
                for (path, kind) in kinds where kind != "latex" && kind != "bibliography" {
                    throw DecodeError.malformed("unknown document kind \(kind) for \(path)")
                }
                m.documentKinds = kinds
            }
            return m
        }

        /// Combines metadata produced for the same revision (compile-result
        /// diagnostics plus one or more project-index categories). Nil when the
        /// revisions differ: metadata never straddles revisions.
        func merged(with other: Metadata) -> Metadata? {
            guard other.revision == revision else { return nil }
            var m = self
            m.labels = Self.union(labels, other.labels)
            m.citations = Self.union(citations, other.citations)
            m.commands = Self.union(commands, other.commands)
            m.diagnosticsByCommand.merge(other.diagnosticsByCommand) { mine, _ in mine }
            m.diagnosticsByEnvironment.merge(other.diagnosticsByEnvironment) { mine, _ in mine }
            m.unresolvedReferences.formUnion(other.unresolvedReferences)
            if m.packages.isEmpty { m.packages = other.packages } // only the compile result carries them
            m.truncated = truncated || other.truncated
            switch (documentKinds, other.documentKinds) {
            case (nil, let k?): m.documentKinds = k
            case (let mine?, let k?): m.documentKinds = mine.merging(k) { mine, _ in mine }
            default: break
            }
            return m
        }

        private static func union(_ a: [Item], _ b: [Item]) -> [Item] {
            var seen = Set(a.map(\.name))
            return a + b.filter { seen.insert($0.name).inserted }
        }

        private static func quoted(after prefix: String, in message: String) -> String? {
            guard let r = message.range(of: prefix) else { return nil }
            let rest = message[r.upperBound...]
            guard let close = rest.firstIndex(of: "'") else { return nil }
            let key = rest[..<close]
            return key.isEmpty ? nil : String(key)
        }

        /// Wire shape of the helper's `snapshot` reply payload (the fields used).
        struct ProjectIndexSnapshot: Decodable {
            let sourceVersions: [String: Int]
            let documentKinds: [String: String]?
            enum CodingKeys: String, CodingKey { case sourceVersions = "source_versions", documentKinds = "document_kinds" }
        }

        /// Wire shape of the helper's `complete` reply payload.
        struct ProjectIndexReply: Decodable {
            struct Location: Decodable {
                let path: String
                let revision: Int
                let startByte: Int
                let endByte: Int
                enum CodingKeys: String, CodingKey { case path, revision, startByte = "start_byte", endByte = "end_byte" }
            }
            struct Item: Decodable {
                let name: String
                let definitions: [Location]
                let occurrences: [Location]
                let locationsTruncated: Bool
                enum CodingKeys: String, CodingKey { case name, definitions, occurrences, locationsTruncated = "locations_truncated" }
            }
            let sourceVersions: [String: Int]
            let completions: [Item]
            enum CodingKeys: String, CodingKey { case sourceVersions = "source_versions", completions }
        }
    }

    // MARK: byte helpers

    static let backslash = UInt8(ascii: "\\")

    /// 256-entry table: 1 for ASCII letters, 2 for every non-ASCII byte
    /// (multi-byte scalars stay whole; matches are re-checked as alphabetic
    /// scalars before use), 0 otherwise. A raw pointer keeps debug-build
    /// scans free of array bounds checks and retain/release traffic.
    static let wordByteClass: UnsafePointer<UInt8> = {
        let table = UnsafeMutablePointer<UInt8>.allocate(capacity: 256)
        for c in 0..<256 {
            let letter = (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A)
            table[c] = letter ? 1 : (c >= 0x80 ? 2 : 0)
        }
        return UnsafePointer(table)
    }()

    static func isWordByte(_ c: UInt8) -> Bool { wordByteClass[Int(c)] != 0 }

    /// Index of the next `byte` at or after `from`, or `n` (vectorised libc scan).
    @inline(__always) static func next(_ byte: UInt8, in p: UnsafePointer<UInt8>, from: Int, count n: Int) -> Int {
        guard from < n, let hit = memchr(p + from, Int32(byte), n - from) else { return n }
        return UnsafePointer<UInt8>(hit.assumingMemoryBound(to: UInt8.self)) - p
    }

    @inline(__always) static func nextBackslash(_ p: UnsafePointer<UInt8>, from: Int, count n: Int) -> Int {
        next(backslash, in: p, from: from, count: n)
    }

    /// Calls `body` for each control word `\name` (and its `{arg}` when one
    /// immediately follows) whose backslash lies before `limit`.
    /// `name` is the control word's bytes (decode with `String(decoding:as:)`
    /// only when needed — most callers compare against a few literals first).
    static func forEachCommand(in b: UnsafeBufferPointer<UInt8>, upTo limit: Int,
                               _ body: (_ name: UnsafeBufferPointer<UInt8>, _ nameStart: Int, _ arg: UnsafeBufferPointer<UInt8>?) -> Void) {
        guard let p = b.baseAddress else { return }
        let n = min(limit, b.count), total = b.count
        let table = wordByteClass
        var i = nextBackslash(p, from: 0, count: n)
        while i < n {
            let nameStart = i + 1
            var j = nameStart
            while j < total, table[Int(p[j])] == 1 { j += 1 }
            guard j > nameStart else { i = nextBackslash(p, from: min(j + 1, total), count: n); continue } // `\\`, `\{`, …
            let name = UnsafeBufferPointer(start: p + nameStart, count: j - nameStart)
            var arg: UnsafeBufferPointer<UInt8>?
            if j < total, p[j] == UInt8(ascii: "{") {
                var k = j + 1
                while k < total, p[k] != UInt8(ascii: "}"), p[k] != UInt8(ascii: "{"), p[k] != backslash,
                      p[k] != UInt8(ascii: "\n") { k += 1 }
                if k < total, p[k] == UInt8(ascii: "}") {
                    arg = UnsafeBufferPointer(start: p + j + 1, count: k - j - 1)
                    j = k + 1
                }
            }
            body(name, nameStart, arg)
            i = nextBackslash(p, from: j, count: n)
        }
    }

    @inline(__always) static func bytes(_ b: UnsafeBufferPointer<UInt8>, equal literal: StaticString) -> Bool {
        b.count == literal.utf8CodeUnitCount && memcmp(b.baseAddress, literal.utf8Start, b.count) == 0
    }

    private static func endsWith(_ b: UnsafeBufferPointer<UInt8>, upTo end: Int, suffix: String) -> Bool {
        let s = Array(suffix.utf8)
        guard end >= s.count else { return false }
        for (k, c) in s.enumerated() where b[end - s.count + k] != c { return false }
        return true
    }

    private static func hasPrefixCaseInsensitive(_ p: UnsafePointer<UInt8>, start: Int, end: Int, prefix: [UInt8]) -> Bool {
        guard end - start >= prefix.count else { return false }
        var k = 0
        while k < prefix.count {
            var c = p[start + k]
            if c >= 0x41 && c <= 0x5A { c += 0x20 }
            if c != prefix[k] { return false }
            k += 1
        }
        return true
    }

    /// UTF-8 offset of a UTF-16 caret, or nil when out of range or inside a
    /// surrogate pair.
    static func utf8Offset(of caretUTF16: Int, in text: String) -> Int? {
        // A negative location traps inside Foundation; past-the-end and
        // surrogate-interior locations already come back as nil. Avoid
        // `utf16.count`, which is O(n) on a freshly built native string.
        guard caretUTF16 >= 0 else { return nil }
        return text.utf8ByteRange(of: NSRange(location: caretUTF16, length: 0))?.start
    }

    /// Runs `body` over the string's UTF-8 bytes without copying when the
    /// string is already contiguous (native Swift strings are).
    static func withBytes<R>(_ text: String, _ body: (UnsafeBufferPointer<UInt8>) -> R) -> R {
        var copy = text
        return copy.withUTF8(body)
    }
}

// MARK: - Off-main candidate computation

/// Computes candidates off the main thread and delivers them on the main run
/// loop only while the request is still current. `cancel()` (every text change
/// or caret move) and any newer `schedule` invalidate the pending job: its
/// result is refused at delivery and never reaches the view. The keystroke
/// path therefore only copies the text and enqueues; it never scans.
@MainActor
final class CompletionScheduler {
    struct Request {
        var text: String
        var caretUTF16: Int
        /// Already bound to the revision of `text` (`Metadata.bound(to:)`).
        var metadata: Completion.Metadata?
        var supported: [String] = Completion.defaultSupported
        /// Project document paths offered after `\input{` and `\include{`.
        var projectFiles: [String] = []
        /// Directory whose image files `\includegraphics{` offers; walked by
        /// the job, and only when the caret is in that argument.
        var graphicsRoot: URL? = nil
        /// Recently accepted commands and environments, most recent first
        /// (`Completion.RecentlyUsed`); they rank first.
        var recentCommands: [String] = []
        var recentEnvironments: [String] = []
        /// The project's other open documents, as text: their
        /// `\newcommand`/`\def` macros are offered as declared
        /// (`Completion.declaredCommands`; scanned by the job, and only when
        /// the caret is on a command).
        var otherDocuments: [String] = []
        /// The project's `.bib` files (`BibScanner.Sources`): read and parsed
        /// by the job, and only when the caret is in a `\cite{` argument.
        /// Nil (a bare text view) reads nothing.
        var bibliography: BibScanner.Sources? = nil
        /// The project's other files' `\label`s (`ProjectLabels.Sources`):
        /// read by the job, and only when the caret is in a reference argument.
        var labels: ProjectLabels.Sources? = nil
        /// Whether the caret is in math mode (`Completion.isMathMode`), decided
        /// on the main thread where the editor's syntax model is in sync; nil
        /// when no model answered (a bare text view), which filters nothing.
        var mathMode: Bool? = nil
        /// The `\documentclass` of the project's root document
        /// (`ProjectDocuments.entryDocumentClass`), read on the main thread
        /// when the list is requested: gates class-scoped commands in a
        /// file that declares no class of its own. Nil (a bare text view, a
        /// file with no project) gates nothing.
        var projectClass: String? = nil
        /// What one indent level is (`EditorPreferences.indentString`) and
        /// the environment rules (`EditorPreferences.environmentRules`): the
        /// environment skeletons are built with them.
        var indentUnit: String = ""
        var environmentRules: EnvironmentEditingRules = .conventional
        /// The engine whose `--list-fonts` is what `\setmainfont{` offers
        /// (`InstalledFonts.lister`), asked on the main thread and run by
        /// the job off-main once per launch. Nil offers no families.
        var fontLister: URL? = nil
        /// The author is writing a package or class (a `.sty`/`.cls` buffer,
        /// or the caret inside `\makeatletter`): the kernel vocabulary leads
        /// (`Completion.suggestions(packageMode:)`). Decided on the main
        /// thread from the editor's syntax model, like `mathMode`.
        var packageMode = false
        /// `@` is a letter of the token at the caret (the same source).
        var atLetter = false
        /// The project's `.sty`/`.cls` paths (`ShellModel.projectPackageFiles`):
        /// offered first after `\usepackage{` and `\documentclass{`.
        var projectPackageFiles: [String] = []
        /// The project's package and class files with their text
        /// (`ShellModel.packageDocumentsForEditor`): their `\newcommand`s,
        /// `\def`s, `\newif`s and `\newenvironment`s are offered as declared
        /// in that file (`Completion.packageDeclarations`; scanned by the
        /// job, and only when the caret is on a command or an environment
        /// name).
        var packageDocuments: [Completion.SourceDocument] = []
        /// The last compile result's `metadata.packages`
        /// (`CompletingTextView.compileResult`): when present, the rows come
        /// from the engine's own definitions and `packageDocuments` are not
        /// scanned (`Completion.packageDeclarations(in:records:)`). Nil when
        /// the result carried none.
        var packageRecords: [RuntimeV1.PackageRecord]? = nil
    }

    struct Outcome: Equatable {
        let generation: Int
        let caretUTF16: Int
        /// UTF-16 range the items replace, computed from the request's text.
        let range: NSRange
        let items: [Completion.Suggestion]
        /// Wall time of the off-main scan.
        let computeMs: Double
        /// Time the job waited on the queue before the scan started.
        var queuedMs: Double = 0
        /// `MonotonicClock` stamp taken when the scan finished, so the
        /// consumer can measure the run-loop delivery lag.
        var computedAtNs: UInt64 = 0
    }

    struct Statistics: Equatable {
        var scheduled = 0
        /// Outcomes handed to the caller.
        var delivered = 0
        /// Outcomes that reached the main thread after their job was cancelled
        /// or superseded, and were dropped.
        var refusedStale = 0
        /// Jobs cancelled (explicitly or by a newer request) before delivery.
        var cancelled = 0
    }

    /// Runs one job somewhere off the main thread. The default is a serial
    /// user-initiated queue; tests inject an executor that holds jobs so the
    /// order of caret moves and job completion is deterministic.
    typealias Executor = (@escaping @Sendable () -> Void) -> Void

    /// Cancellation flag shared with the running job; polled between scan phases.
    final class Job: @unchecked Sendable {
        let generation: Int
        private let cancelledFlag = OSAllocatedUnfairLock(initialState: false)
        init(generation: Int) { self.generation = generation }
        var isCancelled: Bool { cancelledFlag.withLock { $0 } }
        func cancel() { cancelledFlag.withLock { $0 = true } }
    }

    private(set) var generation = 0
    private(set) var statistics = Statistics()
    private(set) var pending: Job?
    private let execute: Executor

    init(executor: Executor? = nil) {
        if let executor {
            execute = executor
        } else {
            let queue = DispatchQueue(label: "flashtex.completion", qos: .userInitiated)
            execute = { queue.async(execute: $0) }
        }
    }

    /// Enqueues `request`; `deliver` runs on the main run loop with the outcome
    /// unless the job was cancelled or superseded first. Returns the job's
    /// generation.
    @discardableResult
    func schedule(_ request: Request, deliver: @escaping @MainActor (Outcome) -> Void) -> Int {
        cancelPending()
        generation += 1
        let job = Job(generation: generation)
        pending = job
        statistics.scheduled += 1
        let scheduledAt = MonotonicClock.nowNs()
        execute { [weak self] in
            let t0 = MonotonicClock.nowNs()
            let range = Completion.completionRange(in: request.text, caretUTF16: request.caretUTF16, atLetter: request.atLetter)
            var graphics: [String] = []
            var fontFamilies: [String] = []
            var declaredElsewhere: [String] = []
            var packageDeclarations: [Completion.PackageDeclaration] = []
            var bibliographyEntries: [BibScanner.Entry] = []
            var projectLabels: [ProjectLabels.Label] = []
            if !job.isCancelled {
                switch Completion.token(in: request.text, caretUTF16: request.caretUTF16, atLetter: request.atLetter) {
                case .word(_, _, _, .graphics)?:
                    if let root = request.graphicsRoot { graphics = Completion.graphicsFiles(under: root) }
                case .word(_, _, _, .font)?:
                    fontFamilies = InstalledFonts.families(tool: request.fontLister)
                case .word(_, _, _, .reference)?:
                    if let sources = request.labels { projectLabels = ProjectLabels.labels(for: sources, cancelled: { job.isCancelled }) }
                case .word(_, _, _, .citation)?:
                    if let sources = request.bibliography { bibliographyEntries = BibScanner.entries(for: sources, cancelled: { job.isCancelled }) }
                case .command?:
                    declaredElsewhere = request.otherDocuments.flatMap(Completion.declaredCommands)
                    packageDeclarations = Completion.packageDeclarations(in: request.packageDocuments, records: request.packageRecords)
                case .word(_, _, _, .beginEnvironment)?, .word(_, _, _, .endEnvironment)?:
                    packageDeclarations = Completion.packageDeclarations(in: request.packageDocuments, records: request.packageRecords)
                default: break
                }
            }
            let items = job.isCancelled ? [] : Completion.suggestions(in: request.text, caretUTF16: request.caretUTF16,
                                                                     metadata: request.metadata,
                                                                     supported: Completion.prioritising(request.supported, recent: request.recentCommands),
                                                                     projectFiles: request.projectFiles, graphicsFiles: graphics,
                                                                     recentEnvironments: request.recentEnvironments,
                                                                     declaredElsewhere: declaredElsewhere, mathMode: request.mathMode,
                                                                     bibliographyEntries: bibliographyEntries,
                                                                     projectLabels: projectLabels,
                                                                     projectClass: request.projectClass,
                                                                     indentUnit: request.indentUnit,
                                                                     environmentRules: request.environmentRules,
                                                                     fontFamilies: fontFamilies,
                                                                     packageMode: request.packageMode, atLetter: request.atLetter,
                                                                     projectPackageFiles: request.projectPackageFiles,
                                                                     packageDeclarations: packageDeclarations,
                                                                     cancelled: { job.isCancelled })
            let t1 = MonotonicClock.nowNs()
            let outcome = Outcome(generation: job.generation, caretUTF16: request.caretUTF16, range: range, items: items,
                                  computeMs: Double(t1 - t0) / 1e6, queuedMs: Double(t0 - scheduledAt) / 1e6, computedAtNs: t1)
            Self.onMain { [weak self] in
                MainActor.assumeIsolated { [weak self] in
                    guard let self else { return }
                    // Stale refusal: only the exact current, uncancelled job is delivered.
                    guard !job.isCancelled, job.generation == self.generation, self.pending === job else {
                        self.statistics.refusedStale += 1
                        return
                    }
                    self.pending = nil
                    self.statistics.delivered += 1
                    deliver(outcome)
                }
            }
        }
        return job.generation
    }

    /// Invalidates the pending job (if any) and every outcome computed so far.
    func cancel() {
        cancelPending()
        generation += 1
    }

    private func cancelPending() {
        guard let job = pending, !job.isCancelled else { return }
        job.cancel()
        statistics.cancelled += 1
        pending = nil
    }

    /// Head-of-run-loop delivery: a plain
    /// `DispatchQueue.main.async` waits for AppKit to reach the dispatch port.
    nonisolated private static func onMain(_ block: @escaping @Sendable () -> Void) {
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue, block)
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }
}

// MARK: - Session state and popup

/// The completion list shown for one token. Owned by `CompletingTextView`;
/// the popup only renders it.
struct CompletionSession: Equatable {
    var items: [Completion.Suggestion]
    /// UTF-16 range the chosen item replaces.
    var range: NSRange
    var selectedIndex: Int
    /// Scheduler generation the items were computed for; any text change or
    /// caret move since then has advanced it.
    var generation: Int
    /// Editor revision the metadata was bound to (nil: no metadata used).
    var metadataRevision: Int?

    var selected: Completion.Suggestion? { items.indices.contains(selectedIndex) ? items[selectedIndex] : nil }
}

/// Where the completion list and the argument help go around the line being
/// typed: on opposite sides of it when both fit, so neither covers the line or
/// the other. Screen coordinates, y up.
struct PopupPlacement {
    enum Side {
        case above, below
        var opposite: Side { self == .above ? .below : .above }
    }
    /// The caret's line.
    var line: NSRect
    /// The part of the caret's display the panels may use.
    var visible: NSRect

    init(line: NSRect, visible: NSRect) {
        self.line = line
        self.visible = visible
    }

    /// One display: all of it, and the part clear of the menu bar and Dock.
    struct Display: Equatable {
        var frame: NSRect
        var visible: NSRect
    }

    /// The display is the one the caret is on, which for a window across two
    /// displays need not be `own`, the window's. A caret past the edge of
    /// every display goes with `own`; a window on none (the hosted tests')
    /// has no edges to keep inside.
    init(line: NSRect, own: Display?, displays: @autoclosure () -> [Display]) {
        let caret = NSPoint(x: line.minX, y: line.midY)
        let display = own?.frame.contains(caret) == true ? own : displays().first { $0.frame.contains(caret) } ?? own
        self.init(line: line, visible: display?.visible ?? .infinite)
    }

    @MainActor
    init(line: NSRect, parent: NSWindow) {
        func display(_ s: NSScreen) -> Display { Display(frame: s.frame, visible: s.visibleFrame) }
        self.init(line: line, own: parent.screen.map(display), displays: NSScreen.screens.map(display))
    }

    private static let listGap: CGFloat = 2
    private static let helpGap: CGFloat = 4

    private func room(_ side: Side) -> CGFloat {
        side == .above ? visible.maxY - max(line.maxY, visible.minY) : min(line.minY, visible.maxY) - visible.minY
    }

    private func frame(_ size: NSSize, x: CGFloat, _ side: Side, of edge: NSRect, gap: CGFloat) -> NSRect {
        NSRect(x: min(max(x, visible.minX), max(visible.minX, visible.maxX - size.width)),
               y: side == .above ? max(edge.maxY + gap, visible.minY) : min(edge.minY - gap, visible.maxY) - size.height,
               width: size.width, height: size.height)
    }

    /// The list's frame for `rows` rows over `extra` points of footer: under
    /// the line, or on the side `keeping` names while the list is open, or
    /// else where it fits. With room on neither side it shows fewer rows.
    func list(rows: Int, rowHeight: CGFloat, extra: CGFloat, width: CGFloat, keeping: Side?) -> (frame: NSRect, side: Side) {
        var height = CGFloat(rows) * rowHeight + extra
        let first = keeping ?? .below
        let sides: [Side] = [first, first.opposite]
        let side = sides.first { room($0) >= height + Self.listGap } ?? (room(.above) > room(.below) ? .above : .below)
        height = min(height, max(1, ((room(side) - Self.listGap - extra) / rowHeight).rounded(.down)) * rowHeight + extra)
        return (frame(NSSize(width: width, height: height), x: line.minX, side, of: line, gap: Self.listGap), side)
    }

    /// The argument help's frame: across the line from `list`, or past the
    /// list when that side is too small. Without a list, on the side
    /// `keeping` names, above the line at first. Nil when it fits nowhere.
    func help(size: NSSize, x: CGFloat, avoiding list: NSRect?, keeping: Side?) -> (frame: NSRect, side: Side, beyondList: Bool)? {
        let listSide: Side? = list.map { $0.minY >= line.maxY ? .above : .below }
        let first = listSide?.opposite ?? keeping ?? .above
        for side in [first, first.opposite] {
            let beyond = side == listSide
            let spot = frame(size, x: x, side, of: beyond ? list ?? line : line, gap: Self.helpGap)
            if spot.minY >= visible.minY, spot.maxY <= visible.maxY { return (spot, side, beyond) }
        }
        return nil
    }
}

/// Keeps a floating panel's layer-backed chrome in step with the effective
/// appearance.
///
/// `CALayer` takes `CGColor`s, which carry no appearance: they are resolved
/// once, from whatever appearance is current when they are assigned. The
/// panels are built before they are attached to a window, so a colour set in
/// `init` is resolved against the *application's* appearance rather than the
/// window's, and it then never changes when the user (or the system) switches
/// between light and dark. That left the documentation pane painted with the
/// dark `windowBackgroundColor` while its text used the light `labelColor`,
/// which is the unreadable combination the owner reported.
///
/// Text colours are unaffected: `NSTextField.textColor` holds the dynamic
/// `NSColor` and resolves it at draw time, which is why only the chrome was wrong.
@MainActor
final class PopupChrome {
    private weak var view: NSView?
    private var observation: NSKeyValueObservation?

    init(view: NSView?) {
        self.view = view
        observation = view?.observe(\.effectiveAppearance, options: [.new]) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.refresh() }
        }
    }

    /// Resolves the surface and border colours against the view's current
    /// appearance and applies them.
    func refresh() {
        guard let view, let layer = view.layer else { return }
        view.effectiveAppearance.performAsCurrentDrawingAppearance {
            // The raised floating surface of the Islands palette, not
            // the stock window ground (DS.Palette).
            layer.backgroundColor = DS.NSColors.raised.cgColor
            layer.borderColor = DS.NSColors.componentBorder.cgColor
        }
    }
}

/// A row of the completion list. The panel never becomes key, but its list has
/// the keyboard while it is open, so the chosen row is always drawn focused.
private final class CompletionTableRowView: NSTableRowView {
    private var hovering = false { didSet { if hovering != oldValue { needsDisplay = true } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    override func prepareForReuse() {
        super.prepareForReuse()
        hovering = false
    }

    override func mouseEntered(with event: NSEvent) { hovering = true }
    override func mouseExited(with event: NSEvent) { hovering = false }

    override func drawSelection(in dirtyRect: NSRect) {
        DS.NSColors.selectionFocused.setFill()
        bounds.fill()
    }

    override func drawBackground(in dirtyRect: NSRect) {
        super.drawBackground(in: dirtyRect)
        if hovering, !isSelected {
            DS.NSColors.hover.setFill()
            bounds.fill()
        }
    }
}

/// Non-activating list under the caret. Never becomes key, so it cannot take
/// keyboard focus from the editor (or from another app in tests).
final class CompletionPopup: NSPanel, NSTableViewDataSource, NSTableViewDelegate {
    private let table = NSTableView()
    /// Documentation pane under the list: the selected candidate's kind,
    /// origin and — for commands/environments — its syntax (IntelliSense style).
    private var chrome: PopupChrome?
    private let docTitle = NSTextField(labelWithString: "")
    private let docBody = NSTextField(wrappingLabelWithString: "")
    private let docHint = NSTextField(labelWithString: "↑↓ choose · ⇥ or ⏎ insert · esc close")
    private let docSeparator = NSBox()
    private(set) var items: [Completion.Suggestion] = []
    /// The side of the line the open list is on; it stays there while typing
    /// narrows it.
    private var side = PopupPlacement.Side.below
    /// How wide the rows' name column is (`CompletionRowView.nameWidth`).
    private var nameWidth = CompletionRowView.defaultNameWidth
    static let rowHeight: CGFloat = DS.Row.completion
    static let width: CGFloat = DS.Layout.completionWidth
    static let docHeight: CGFloat = DS.Layout.completionDocHeight

    init() {
        super.init(contentRect: NSRect(x: 0, y: 0, width: Self.width, height: Self.rowHeight * 4 + Self.docHeight),
                   styleMask: [.nonactivatingPanel, .borderless], backing: .buffered, defer: false)
        isFloatingPanel = true
        hidesOnDeactivate = false
        level = .popUpMenu
        hasShadow = true
        isReleasedWhenClosed = false
        isExcludedFromWindowsMenu = true
        animationBehavior = .none
        let column = NSTableColumn(identifier: .init("completion"))
        column.width = Self.width - 4
        table.addTableColumn(column)
        table.headerView = nil
        table.rowHeight = Self.rowHeight
        table.intercellSpacing = NSSize(width: 0, height: 0)
        table.style = .plain
        table.selectionHighlightStyle = .regular
        table.allowsEmptySelection = false
        table.allowsMultipleSelection = false
        table.refusesFirstResponder = true
        table.focusRingType = .none
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.action = #selector(rowClicked(_:))
        table.doubleAction = #selector(rowDoubleClicked(_:))
        table.setAccessibilityLabel(CompletionAccessibility.listLabel) // FlashTeXAccessibility
        table.setAccessibilityHelp(CompletionAccessibility.listHelp)
        let scroll = NSScrollView(frame: NSRect(x: 0, y: Self.docHeight, width: Self.width, height: Self.rowHeight * 4))
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.autoresizingMask = [.width, .height]
        scroll.borderType = .noBorder
        scroll.drawsBackground = false
        contentView?.addSubview(scroll)
        // Documentation pane (fixed height, pinned to the bottom).
        let doc = NSView(frame: NSRect(x: 0, y: 0, width: Self.width, height: Self.docHeight))
        doc.autoresizingMask = [.width, .maxYMargin]
        docSeparator.boxType = .separator
        docSeparator.frame = NSRect(x: 0, y: Self.docHeight - 1, width: Self.width, height: 1)
        docSeparator.autoresizingMask = [.width, .minYMargin]
        doc.addSubview(docSeparator)
        docTitle.font = DS.NSFonts.header
        docTitle.textColor = .labelColor
        docTitle.lineBreakMode = .byTruncatingTail
        docTitle.frame = NSRect(x: 10, y: Self.docHeight - 17, width: Self.width - 20, height: 15)
        docTitle.autoresizingMask = [.width, .minYMargin]
        doc.addSubview(docTitle)
        docBody.font = DS.NSFonts.secondary
        docBody.textColor = DS.NSColors.textSecondary
        docBody.maximumNumberOfLines = 2
        docBody.lineBreakMode = .byTruncatingTail
        docBody.cell?.truncatesLastVisibleLine = true
        docBody.frame = NSRect(x: 10, y: 14, width: Self.width - 20, height: 28) // two whole lines
        docBody.autoresizingMask = [.width, .minYMargin]
        doc.addSubview(docBody)
        docHint.font = DS.NSFonts.secondary
        docHint.textColor = DS.Palette.textSecondary
        docHint.frame = NSRect(x: 10, y: 2, width: Self.width - 20, height: 13)
        docHint.autoresizingMask = [.width, .minYMargin]
        doc.addSubview(docHint)
        doc.setAccessibilityElement(true)
        doc.setAccessibilityRole(.group)
        doc.setAccessibilityLabel("Completion documentation")
        contentView?.addSubview(doc)
        contentView?.wantsLayer = true
        contentView?.layer?.cornerRadius = DS.Radius.panel
        contentView?.layer?.borderWidth = DS.Size.hairline
        backgroundColor = .clear
        isOpaque = false
        // The chrome colours are re-resolved on every appearance change; see
        // `PopupChrome`. A CGColor taken here would be frozen against whatever
        // appearance was current at init.
        chrome = PopupChrome(view: contentView)
        chrome?.refresh()
    }

    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    /// The table's selected row, for tests and evidence.
    var selectedRow: Int { table.selectedRow }
    /// The list's table, for accessibility read-back in tests.
    var accessibilityTable: NSTableView { table }
    /// The documentation pane's current title/body, for tests.
    var documentation: (title: String, body: String) { (docTitle.stringValue, docBody.stringValue) }

    /// How many rows the list shows at once — what one Page Up/Down moves
    /// by. Read from the table's visible height once the panel has been laid
    /// out; before that (a session whose panel is not up yet) it is the
    /// list's maximum, which is also its usual height.
    var visibleRows: Int {
        let height = table.enclosingScrollView?.documentVisibleRect.height ?? 0
        let rows = Int(height / Self.rowHeight)
        return rows > 0 ? rows : Completion.maxSuggestions
    }

    /// Shows (or refreshes) the list by the line `placement` names. While the panel is
    /// already on screen for the same parent, only what changed is touched:
    /// the rows reload only when the items differ, the frame moves only when
    /// the caret rect did, and the window is not re-ordered — each of those is
    /// a window-server round trip that the typing-through-the-list path would
    /// otherwise pay on every keystroke.
    func show(items: [Completion.Suggestion], selected: Int, at placement: PopupPlacement, parent: NSWindow) {
        update(items: items, selected: selected)
        let onScreen = isVisible && self.parent === parent
        let (target, side) = placement.list(rows: min(items.count, Completion.maxSuggestions), rowHeight: Self.rowHeight,
                                            extra: 4 + Self.docHeight, width: Self.width, keeping: onScreen ? self.side : nil)
        self.side = side
        if frame != target { setFrame(target, display: false) } // drawn once, by the display cycle that shows it
        if self.parent !== parent {
            self.parent?.removeChildWindow(self)
            parent.addChildWindow(self, ordered: .above)
        }
        if !onScreen { orderFront(nil) }
        if items.indices.contains(selected) { table.scrollRowToVisible(selected) } // a list cut short to fit the screen
    }

    /// Replaces the rows only when they changed; a pure selection move (arrow
    /// keys) selects the row without reloading the table.
    func update(items: [Completion.Suggestion], selected: Int) {
        updatingSelection = true
        let typed = items != self.items
        if typed {
            self.items = items
            nameWidth = CompletionRowView.nameWidth(for: items)
            table.reloadData()
        }
        if items.indices.contains(selected) {
            if table.selectedRow != selected {
                table.selectRowIndexes(IndexSet(integer: selected), byExtendingSelection: false)
            }
            table.scrollRowToVisible(selected)
            showDocumentation(for: items[selected])
            announceSelection(items[selected], index: selected, total: items.count, typed: typed)
        }
        updatingSelection = false
    }

    func hide() {
        if parent != nil { parent?.removeChildWindow(self) }
        if isVisible { orderOut(nil) }
        spoken.reset()
        items = []
        table.reloadData()
    }

    // MARK: mouse

    /// A click on a row chooses it; a double-click accepts it. The panel is
    /// non-activating, so clicks never move keyboard focus off the editor.
    var onChoose: (Int) -> Void = { _ in }
    var onAccept: (Int) -> Void = { _ in }
    private var updatingSelection = false

    /// Test hook for the table's click/double-click actions.
    func click(row: Int, double: Bool = false) {
        guard items.indices.contains(row) else { return }
        if double { onAccept(row) } else { onChoose(row) }
    }

    @objc private func rowClicked(_ sender: Any?) {
        let row = table.clickedRow
        guard row >= 0 else { return }
        click(row: row)
    }

    @objc private func rowDoubleClicked(_ sender: Any?) {
        let row = table.clickedRow
        guard row >= 0 else { return }
        click(row: row, double: true)
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !updatingSelection, table.selectedRow >= 0 else { return }
        onChoose(table.selectedRow)
    }

    func numberOfRows(in tableView: NSTableView) -> Int { items.count }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        let id = NSUserInterfaceItemIdentifier("completion-row")
        let view = (tableView.makeView(withIdentifier: id, owner: nil) as? CompletionTableRowView) ?? CompletionTableRowView()
        view.identifier = id
        return view
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let id = NSUserInterfaceItemIdentifier("row")
        let view = (tableView.makeView(withIdentifier: id, owner: nil) as? CompletionRowView) ?? {
            let v = CompletionRowView(frame: NSRect(x: 0, y: 0, width: Self.width, height: Self.rowHeight))
            v.identifier = id
            return v
        }()
        view.configure(items[row], nameWidth: nameWidth)
        return view
    }

    /// "\section, command, supported by this compiler" — what VoiceOver reads for a row.
    static func spokenLabel(_ s: Completion.Suggestion) -> String {
        CompletionAccessibility.rowLabel(label: s.label, kind: s.kind.accessibilityKind, detail: spokenDetail(s))
    }

    /// A citation is chosen by who wrote it, when and its title, then its file.
    private static func spokenDetail(_ s: Completion.Suggestion) -> String {
        guard s.kind == .citation, let line = s.documentation else { return s.detail }
        return line + ", " + s.detail
    }

    private let spoken = SpokenChoice()

    /// "n of m: …" when the choice changes (the panel never takes focus, so this is the only cue).
    private func announceSelection(_ s: Completion.Suggestion, index: Int, total: Int, typed: Bool) {
        spoken.chose("\(s.kind) \(s.label)", typed: typed) {
            CompletionAccessibility.selectionAnnouncement(index: index, total: total, label: s.label,
                                                          kind: s.kind.accessibilityKind, detail: Self.spokenDetail(s))
        }
    }

    private func showDocumentation(for s: Completion.Suggestion) {
        var doc = Self.documentationPane(for: s)
        if let line = Self.displayedDocumentation(for: s) { doc.body = line + (s.kind == .citation ? "\n" : " ") + doc.body } // CommandDocs (mac-syntax-highlight) or the inventory
        docTitle.stringValue = doc.title
        // A citation's title gets two lines. The rest keep to one, which costs
        // less to draw on every key typed through the list.
        let wrapping: NSLineBreakMode = s.kind == .citation ? .byWordWrapping : .byTruncatingTail
        if docBody.lineBreakMode != wrapping { docBody.lineBreakMode = wrapping }
        docBody.stringValue = doc.body
    }

    /// The documentation pane's text for a candidate: its syntax (a command's
    /// label has its arguments already, `\frac{num}{den}`)
    /// and a sentence built from the kind and the candidate's origin (`detail`).
    static func documentationPane(for s: Completion.Suggestion) -> (title: String, body: String) {
        switch s.kind {
        case .command: return (s.label, "Command · \(s.detail).")
        case .environment: return (s.label, "Environment · \(s.detail). Completes the \\end for an open \\begin.")
        case .reference: return ("\\ref{\(s.label)}", "Label · \(s.detail). Defined in this project; Go to Matching (⌘⇧D) jumps between \\label and \\ref.")
        case .citation: return ("\\cite{\(s.label)}", "Citation key · \(s.detail).")
        case .word: return (s.label, "Word · \(s.detail). A word already used in the document.")
        }
    }

    /// `\section  cmd · supported by this compiler` — label in the editor's
    /// monospaced font, kind and detail in the secondary colour (kept for
    /// tests and the accessibility layer; the rows draw the same parts).
    /// `[icon] \section  cmd · supported by this compiler — a numbered section
    /// heading` — a kind icon (SF Symbol tinted like the token's syntax
    /// colour), the label in the editor's monospaced font, kind and detail in
    /// the secondary colour, then the documentation line (EditorIntelligence's
    /// CommandDocs) in the tertiary colour, truncated by the row. One text
    /// field per row: the accessibility tree keeps a single cell.
    static func attributed(_ s: Completion.Suggestion) -> NSAttributedString {
        let out = NSMutableAttributedString()
        if let image = s.kind.icon {
            let attachment = NSTextAttachment()
            attachment.image = image
            attachment.bounds = NSRect(x: 0, y: -3, width: 14, height: 14)
            out.append(NSAttributedString(attachment: attachment))
            out.append(NSAttributedString(string: " "))
        }
        out.append(NSAttributedString(string: s.label, attributes: [
            .font: DS.NSFonts.monoCandidate, .foregroundColor: DS.Palette.textPrimary,
        ]))
        out.append(NSAttributedString(string: "  \(s.kind.badge) · \(s.detail)", attributes: [
            .font: DS.NSFonts.secondary, .foregroundColor: DS.Palette.textSecondary,
        ]))
        // A font family: the sample line in that family (ProjectFonts.swift).
        if let family = s.sampleFamily, let font = FontSamples.nsFont(family: family, size: 12) {
            out.append(NSAttributedString(string: " — " + ProjectFontsState.sampleText, attributes: [
                .font: font, .foregroundColor: DS.Palette.textSecondary,
            ]))
        }
        if let doc = displayedDocumentation(for: s) {
            out.append(NSAttributedString(string: " — \(doc)", attributes: [
                .font: DS.NSFonts.secondary, .foregroundColor: DS.Palette.textTertiary,
            ]))
        }
        return out
    }

    /// One documentation line for a command or environment suggestion: the
    /// hand-written `CommandDocs` line when there is one (it is the better
    /// text), otherwise the compiler inventory's own description as a
    /// sentence — so every implemented command has a line, not only the
    /// ~90 written by hand. Nil for keys, words, and names neither knows.
    static func documentation(for s: Completion.Suggestion) -> String? {
        handWrittenDocumentation(for: s) ?? inventoryDocumentation(for: s)
    }

    /// The same two tiers by name, for the hover (`EditorIntelligence.quickInfo`):
    /// the hand-written line for `\name` when there is one, else the inventory's.
    static func documentation(forCommand name: String) -> String? {
        EditorIntelligence.CommandDocs.documentation(for: name) ?? inventoryLine(forCommand: name)?.line
    }

    /// `documentation(forCommand:)` for a `\begin{name}` (starred names included).
    static func documentation(forEnvironment name: String) -> String? {
        EditorIntelligence.CommandDocs.environmentDocumentation(for: name) ?? inventoryLine(forEnvironment: name)?.line
    }

    /// `documentation(for:)` unless it would only repeat the origin column:
    /// a row/pane built from the vocabulary already carries the inventory
    /// description as its `detail`, so the inventory line is shown only when
    /// the detail does not (a caller-supplied suggestion, a declared name).
    static func displayedDocumentation(for s: Completion.Suggestion) -> String? {
        if let own = s.documentation { return own } // the origin's own line (a .bib record's author, year and title)
        if let hand = handWrittenDocumentation(for: s) { return hand }
        guard let (line, description) = inventoryLine(for: s), !s.detail.contains(description) else { return nil }
        return line
    }

    /// The `CommandDocs` line (EditorIntelligence.swift), the hand-written tier.
    static func handWrittenDocumentation(for s: Completion.Suggestion) -> String? {
        switch s.kind {
        case .command:
            return EditorIntelligence.CommandDocs.documentation(for: commandName(of: s))
        case .environment:
            return EditorIntelligence.CommandDocs.environmentDocumentation(for: environmentName(of: s))
        case .reference, .citation, .word:
            return nil
        }
    }

    /// The inventory tier: `\section{...}: numbered section heading; starred
    /// form unnumbered.` from the command's `description` (and, for a command
    /// the compiler accepts in both modes, its math description), or the
    /// environment's `description`.
    static func inventoryDocumentation(for s: Completion.Suggestion) -> String? { inventoryLine(for: s)?.line }

    private static func inventoryLine(for s: Completion.Suggestion) -> (line: String, description: String)? {
        switch s.kind {
        case .command: return inventoryLine(forCommand: commandName(of: s))
        case .environment: return inventoryLine(forEnvironment: environmentName(of: s))
        case .reference, .citation, .word: return nil
        }
    }

    private static func inventoryLine(forCommand name: String) -> (line: String, description: String)? {
        guard let entry = Completion.Vocabulary.byName[name] else { return nil }
        var line = entry.label + ": " + entry.description
        if let math = entry.mathDescription { line += "; in math: " + math }
        return (sentence(line), entry.description)
    }

    /// The environment's own inventory entry, or — for a starred name the
    /// inventory lists only unstarred — the base entry, marked unnumbered.
    private static func inventoryLine(forEnvironment name: String) -> (line: String, description: String)? {
        if let description = Completion.Vocabulary.environmentDescriptions[name] {
            return (sentence("\\begin{\(name)}: " + description), description)
        }
        guard name.hasSuffix("*"), let description = Completion.Vocabulary.environmentDescriptions[String(name.dropLast())] else { return nil }
        return (sentence("\\begin{\(name)}: " + description) + " Starred: unnumbered.", description)
    }

    private static func sentence(_ text: String) -> String {
        text.last.map { ".!?".contains($0) } == true ? text : text + "."
    }

    /// The command a suggestion stands for, without its backslash. The label
    /// carries the argument shape (`\section{...}`), which is why the lookup
    /// goes through the insertion (`\section`) — a label-only suggestion (a
    /// test's) is stripped of its shape instead.
    private static func commandName(of s: Completion.Suggestion) -> String {
        let bare = s.insertText.hasPrefix("\\") ? s.insertText : s.label
        guard bare.hasPrefix("\\") else { return bare }
        let name = String(bare.dropFirst())
        let stem = name.prefix { $0 != "{" && $0 != "[" }
        return stem.isEmpty ? name : String(stem) // `\{`'s name is `{`: a symbol stays whole
    }

    private static func environmentName(of s: Completion.Suggestion) -> String {
        s.label.replacingOccurrences(of: "\\begin{", with: "").replacingOccurrences(of: "\\end{", with: "")
            .replacingOccurrences(of: "}", with: "")
    }
}

/// One completion row: a tinted SF Symbol for the kind, the candidate in the
/// editor's monospaced font, and the origin/detail column on the right — one
/// accessibility element whose description is `CompletionPopup.spokenLabel`.
final class CompletionRowView: NSView {
    private let icon = NSImageView()
    private let label = NSTextField(labelWithString: "")
    private let detail = NSTextField(labelWithString: "")

    override init(frame: NSRect) {
        super.init(frame: frame)
        icon.imageScaling = .scaleProportionallyDown
        icon.frame = NSRect(x: 8, y: 4, width: 16, height: 16)
        icon.autoresizingMask = [.maxXMargin]
        addSubview(icon)
        label.font = DS.NSFonts.monoCandidate
        label.textColor = .labelColor
        label.lineBreakMode = .byTruncatingMiddle // files and labels alike at the start differ at the end
        label.frame = NSRect(x: 30, y: 4, width: Self.defaultNameWidth, height: 16)
        label.autoresizingMask = [.maxXMargin]
        addSubview(label)
        detail.font = DS.NSFonts.secondary
        detail.textColor = DS.NSColors.textSecondary
        detail.alignment = .right
        detail.lineBreakMode = .byTruncatingMiddle
        detail.frame = NSRect(x: 254, y: 4, width: frame.width - 264, height: 16)
        detail.autoresizingMask = [.width]
        addSubview(detail)
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    override func accessibilityChildren() -> [Any]? { nil }
    override func isAccessibilityElement() -> Bool { true }

    static let defaultNameWidth: CGFloat = 220
    private static let characterWidth = ("0" as NSString).size(withAttributes: [.font: DS.NSFonts.monoCandidate]).width

    /// The name column for `items`. Citation keys take only the width the
    /// longest one needs, which leaves the rest to author, year and title.
    static func nameWidth(for items: [Completion.Suggestion]) -> CGFloat {
        guard !items.isEmpty, items.allSatisfy({ $0.kind == .citation }) else { return defaultNameWidth }
        let longest = items.reduce(0) { max($0, $1.label.count) }
        return min(defaultNameWidth, (CGFloat(longest) * characterWidth).rounded(.up) + 8)
    }

    func configure(_ s: Completion.Suggestion, nameWidth: CGFloat = defaultNameWidth) {
        if label.frame.width != nameWidth {
            label.frame.size.width = nameWidth
            detail.frame = NSRect(x: label.frame.maxX + 4, y: 4, width: bounds.width - label.frame.maxX - 14, height: 16)
        }
        icon.image = NSImage(systemSymbolName: s.kind.symbolName, accessibilityDescription: nil)
        icon.contentTintColor = s.kind.tint
        // A font family draws its name and the sample in its own face
        // (ProjectFonts.swift `FontSamples`); every other row keeps the
        // editor's monospaced face. `stringValue` resets an attributed value.
        if let family = s.sampleFamily, let font = FontSamples.nsFont(family: family, size: 12) {
            label.attributedStringValue = NSAttributedString(string: s.label, attributes: [.font: font, .foregroundColor: NSColor.labelColor])
            let sample = NSMutableAttributedString(string: ProjectFontsState.sampleText + "  ", attributes: [.font: font, .foregroundColor: DS.NSColors.textSecondary])
            sample.append(NSAttributedString(string: "\(s.kind.badge) · \(s.detail)", attributes: [.font: DS.NSFonts.secondary, .foregroundColor: DS.NSColors.textSecondary]))
            detail.attributedStringValue = sample
        } else {
            label.font = DS.NSFonts.monoCandidate
            label.stringValue = s.label
            detail.font = DS.NSFonts.secondary
            if s.kind == .citation, let line = s.documentation {
                detail.alignment = .natural
                detail.stringValue = line // cut in the middle, so titles that differ at the end still differ
            } else {
                detail.alignment = .right
                detail.stringValue = "\(s.kind.badge) · \(s.detail)"
            }
        }
        setAccessibilityLabel(CompletionPopup.spokenLabel(s)) // FlashTeXAccessibility
    }
}

extension Completion.Kind {
    /// The accessibility layer's spelling of the kind (spoken "label" for `.reference`).
    var accessibilityKind: CompletionAccessibility.Kind {
        switch self {
        case .command: return .command
        case .environment: return .environment
        case .reference: return .reference
        case .citation: return .citation
        case .word: return .word
        }
    }

    var badge: String {
        switch self {
        case .command: return "cmd"
        case .environment: return "env"
        case .reference: return "ref"
        case .citation: return "cite"
        case .word: return "word"
        }
    }

    /// SF Symbol and tint the completion rows draw for the kind.
    var symbolName: String {
        switch self {
        case .command: return "chevron.left.forwardslash.chevron.right"
        case .environment: return "curlybraces"
        case .reference: return "tag"
        case .citation: return "quote.bubble"
        case .word: return "textformat.abc"
        }
    }

    var tint: NSColor {
        switch self {
        case .command: return .systemPurple
        case .environment: return .systemOrange
        case .reference: return .systemTeal
        case .citation: return .systemGreen
        case .word: return .secondaryLabelColor
        }
    }

    /// SF Symbol per kind, tinted like the token's syntax colour (SyntaxTheme).
    var icon: NSImage? {
        let (symbol, color): (String, NSColor) = switch self {
        case .command: ("chevron.left.forwardslash.chevron.right", SyntaxTheme.command)
        case .environment: ("curlybraces", SyntaxTheme.environment)
        case .reference: ("tag", SyntaxTheme.reference)
        case .citation: ("book.closed", SyntaxTheme.reference)
        case .word: ("textformat.abc", NSColor.secondaryLabelColor)
        }
        let config = NSImage.SymbolConfiguration(pointSize: 11, weight: .medium).applying(.init(paletteColors: [color]))
        return NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?.withSymbolConfiguration(config)
    }
}

// MARK: - NSTextView integration

/// `NSTextView` with its own completion session: candidates are computed off
/// the main thread by `CompletionScheduler`, shown in `CompletionPopup`, and
/// chosen with ↑/↓, inserted with Tab or Return/Enter, dismissed with Esc. Any caret
/// move or text change that is not the user's own typing through the list
/// closes the session and cancels in-flight work. Esc and ⌃Space open the
/// list. Rust metadata (`compileResult`, `accept(projectIndex:)`) is used only
/// when bound to `editorRevision`, which the owner sets on every update.
final class CompletingTextView: NSTextView {
    /// The key being typed (`keyDown`), nil between key presses.
    private var keyBeingTyped: String?

    /// macOS's "Add period with double-space" (#2706; System Settings ▸
    /// Keyboard ▸ Text Input, on by default) is the text input system
    /// replacing the space before a second typed space with ". ". NSTextView
    /// has no switch for it (unlike smart quotes, dashes and text
    /// replacement, which `SourceEditorView` turns off), and in TeX source it
    /// puts periods into aligned columns, code listings and the two spaces
    /// after a sentence. The spaces typed are kept.
    override func insertText(_ string: Any, replacementRange: NSRange) {
        let text = (string as? String) ?? (string as? NSAttributedString)?.string
        if keyBeingTyped == " ", text == ". ", replacementRange.location != NSNotFound, replacementRange.length == 1,
           NSMaxRange(replacementRange) <= (self.string as NSString).length,
           (self.string as NSString).substring(with: replacementRange) == " " {
            super.insertText("  ", replacementRange: replacementRange)
            return
        }
        super.insertText(string, replacementRange: replacementRange)
    }

    /// Runs `body` as if inside the keyDown of `key` (tests).
    func typingKeyForTesting(_ key: String, _ body: () -> Void) {
        keyBeingTyped = key
        defer { keyBeingTyped = nil }
        body()
    }

    /// Live Share: the session's typing undo step ends where AppKit's does
    /// (a capture insertion, an auto-closed pair's own step).
    override func breakUndoCoalescing() {
        super.breakUndoCoalescing()
        (delegate as? SourceEditorView.Coordinator)?.liveShareBreakUndoCoalescing()
    }

    /// Live Share: the session file's local-only undo stack. The text view's
    /// own undo is off in a session (`allowsUndo`, which makes `undoManager`
    /// nil, so AppKit registers no typing undo anywhere); ⌘Z and Edit ▸ Undo
    /// reach the session's stack through `undo:`/`redo:` below. Outside a
    /// session neither is answered here and everything is AppKit's.
    var liveShareUndoManager: UndoManager? { (delegate as? SourceEditorView.Coordinator)?.liveShare.link?.undoManager }
    @objc func undo(_ sender: Any?) {
        if let m = liveShareUndoManager { m.undo(); return }
        vim.closeInsertUndoGroup() // an open vim insert group would make undo() raise (#2690 review)
        undoManager?.undo()
    }
    @objc func redo(_ sender: Any?) {
        if let m = liveShareUndoManager { m.redo(); return }
        vim.closeInsertUndoGroup()
        undoManager?.redo()
    }
    /// A vim insert session's undo group is open (per-event grouping off):
    /// NSUndoManager's undo/redo raise at grouping level 1 then, so Edit ▸
    /// Undo is answered here and closes the group first.
    private var vimInsertUndoOpen: Bool { vimActive && vim.insertUndoGroupOpen }
    /// Only a Live Share session or an open vim insert group answers
    /// `undo:`/`redo:` here; otherwise they travel the responder chain as before.
    override func responds(to aSelector: Selector!) -> Bool {
        if aSelector == #selector(undo(_:)) || aSelector == #selector(redo(_:)) { return liveShareUndoManager != nil || vimInsertUndoOpen }
        return super.responds(to: aSelector)
    }
    var compileResult: RuntimeV1.CompileResult? {
        didSet { resultMetadata = compileResult.map(Completion.Metadata.from) }
    }
    var supportedCommands = Completion.defaultSupported
    /// Project document paths for `\input{`/`\include{` (the owner sets them).
    var projectFiles: [String] = []
    /// The project root whose image files `\includegraphics{` offers, asked
    /// on the main thread when the list is requested; nil (a bare text view,
    /// an unsaved buffer) offers none.
    var graphicsRoot: () -> URL? = { nil }
    /// The engine whose `--list-fonts` fills `\setmainfont{`
    /// (`InstalledFonts.lister`), asked on the main thread when the list is
    /// requested; nil (a bare text view) offers no families.
    var fontLister: () -> URL? = { nil }
    /// The project's other open documents, asked on the main thread when the
    /// list is requested (`ShellModel.editorHoverContext`'s texts); their
    /// macros are offered as declared. A bare text view has none.
    var otherDocuments: () -> [String] = { [] }
    /// The project's `.bib` files for `\cite{` (`ShellModel.bibliographySources`),
    /// asked on the main thread when the list is requested and read by the
    /// job off-main. A bare text view has none.
    var bibliographySources: () -> BibScanner.Sources? = { nil }
    /// The project's other files, for `\ref{`/`\cref{` labels (`ShellModel.labelSources`).
    var labelSources: () -> ProjectLabels.Sources? = { nil }
    /// The `\documentclass` of the project's root document
    /// (`ProjectDocuments.entryDocumentClass`), asked on the main thread when
    /// the list is requested: what gates beamer's and letter's commands in an
    /// included file that declares no class itself. A bare text view has no
    /// project, and nil gates nothing.
    var projectDocumentClass: () -> String? = { nil }
    /// The project for TeXpand (root file, packages, config); nil in a bare view.
    var texpandProject: () -> TeXpandProject? = { nil }
    /// Accepted commands and environments, ranked first on the next open. A
    /// bare text view keeps its own; the hosted editor installs the shared one.
    ///
    /// `lazy`, as `folds` and `scheduler` are: `NSTextView.init(frame:)`
    /// calls `init(frame:textContainer:)`, and each of the two Swift
    /// initializers runs this class's property initializers, so an object
    /// made by an initializer expression was made twice and the first one
    /// was never released (leaks(1): one RecentlyUsed, EditorFoldStore and
    /// CompletionScheduler with its dispatch queue per editor). A lazy
    /// property's storage starts empty, so nothing is made until first use.
    lazy var recentlyUsed = Completion.RecentlyUsed()
    /// Whether the caret is in math mode, answered by the owner from its
    /// in-sync `SyntaxHighlighter` (`SourceEditorView`), which costs one
    /// line's lexing. Unwired — a bare text view in a test — it answers nil:
    /// the list keeps the plain text-mode order and hides nothing
    /// (`Completion.allows`).
    var mathModeAtCaret: (Int) -> Bool? = { _ in nil }
    /// Whether the author is writing a package at the caret and whether `@`
    /// is a control-word letter there, answered by the owner from the same
    /// syntax model (`SyntaxHighlighter.atLetter(at:)`, `Language.package`).
    /// Unwired: a document, where `\@` is a control symbol.
    var packageContextAtCaret: (Int) -> (packageMode: Bool, atLetter: Bool) = { _ in (false, false) }
    /// The project's `.sty`/`.cls` paths (`ShellModel.projectPackageFiles`),
    /// asked on the main thread when the list is requested; what
    /// `\usepackage{`/`\documentclass{` offer first. A bare text view has none.
    var projectPackageFiles: () -> [String] = { [] }
    /// The project's package and class files with their text
    /// (`ShellModel.packageDocumentsForEditor`), asked on the main thread
    /// when the list is requested and scanned by the job off-main; their
    /// macros are offered as declared in that file. A bare text view has none.
    var packageDocuments: () -> [Completion.SourceDocument] = { [] }
    /// Code folding (EditorFolding.swift): hidden ranges stay in the storage.
    private(set) lazy var folds = EditorFoldStore() // lazy: see `recentlyUsed`

    // MARK: paste an image (PasteImage.swift)

    /// Handles Paste when the pasteboard holds an image rather than text:
    /// the owner (`SourceEditorView.Coordinator.pasteImage`) saves it into
    /// the project and inserts a figure, returning true. False (no image, the
    /// feature off, an unsaved document) lets the ordinary paste run, so a
    /// plain-text paste is exactly AppKit's. Unwired (a bare text view): nil.
    var imagePasteHandler: ((NSPasteboard) -> Bool)?
    /// The pasteboard Paste reads; tests substitute a private named one so a
    /// run never touches the user's clipboard.
    var imagePasteboard: () -> NSPasteboard = { .general }

    override func paste(_ sender: Any?) {
        if isEditable, let handler = imagePasteHandler, handler(imagePasteboard()) { return }
        super.paste(sender)
    }

    /// Handles a drop of image files (from Finder) at a character index: the
    /// owner (`SourceEditorView.Coordinator.dropImages`) saves and inserts
    /// them like a paste, returning true. False — text, any non-image file,
    /// the feature off — lets AppKit's ordinary drop run unchanged.
    var imageDropHandler: ((NSPasteboard, Int) -> Bool)?

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if isEditable, let handler = imageDropHandler, sender.draggingSource == nil,
           PasteImage.droppedImageFiles(on: sender.draggingPasteboard) != nil {
            let index = characterIndexForInsertion(at: convert(sender.draggingLocation, from: nil))
            if handler(sender.draggingPasteboard, index) { return true }
        }
        return super.performDragOperation(sender)
    }

    /// A plain-text view disables Paste for a pasteboard with no text on it;
    /// an image the image paste would take enables it.
    override func validateUserInterfaceItem(_ item: NSValidatedUserInterfaceItem) -> Bool {
        // Live Share: Edit ▸ Undo/Redo name and enable the session's stack.
        if let m = liveShareUndoManager ?? (vimInsertUndoOpen ? undoManager : nil),
           item.action == #selector(undo(_:)) || item.action == #selector(redo(_:)) {
            let undo = item.action == #selector(undo(_:))
            (item as? NSMenuItem)?.title = undo ? m.undoMenuItemTitle : m.redoMenuItemTitle
            return undo ? m.canUndo : m.canRedo
        }
        if item.action == #selector(paste(_:)), isEditable, imagePasteHandler != nil,
           PasteImage.wouldHandle(imagePasteboard()) { return true }
        return super.validateUserInterfaceItem(item)
    }

    /// Whether a mechanical fix hint is showing at the caret (the owner
    /// answers from `ShellModel.caretFix`). Only Esc is handled here; Tab
    /// accepts the fix in `SourceEditorView.handleTab`, after this view has
    /// had its say on completion and snippet placeholders. Unwired — a bare
    /// text view in a test — it says no and Esc keeps its old meaning.
    var caretFixVisible: () -> Bool = { false }
    var dismissCaretFix: () -> Void = {}

    // MARK: snippet tab stops (Snippets: Tab / ⇧Tab between placeholders, Esc leaves)

    /// Absolute UTF-16 placeholder positions of the last inserted snippet
    /// still being filled in, in Tab order (the last one is the snippet's
    /// end); empty when no snippet is active. Kept aligned with edits.
    private(set) var snippetStops: [Int] = []
    /// Placeholder length at each stop (parallel to `snippetStops`): Tab
    /// selects the placeholder so typing replaces it (TeXpand's defaults).
    /// Kept aligned with edits: typing inside a placeholder grows it.
    private(set) var snippetStopLengths: [Int] = []
    /// Index into `snippetStops` of the placeholder the caret last jumped to
    /// (-1: still at the snippet's caret position).
    private(set) var snippetStopIndex = -1
    /// Start of the active snippet (edits before it shift everything).
    private var snippetStart = 0
    /// Length of the placeholder at the snippet's caret position.
    private var snippetStartLength = 0
    var isSnippetActive: Bool { !snippetStops.isEmpty }

    /// Moves the caret to the next (`delta` 1) or previous (-1) placeholder;
    /// past the last one the snippet ends. Returns false when no snippet is active.
    @discardableResult
    func moveSnippetStop(by delta: Int) -> Bool {
        guard isSnippetActive else { return false }
        let next = snippetStopIndex + delta
        guard next >= -1 else { return true }
        guard next < snippetStops.count else { endSnippet(); return true }
        snippetStopIndex = next
        let target = next == -1 ? snippetStart : snippetStops[next]
        let selected = next == -1 ? snippetStartLength : (next < snippetStopLengths.count ? snippetStopLengths[next] : 0)
        let length = (string as NSString).length
        guard target + selected <= length else { endSnippet(); return true }
        applyingCompletion = true
        setSelectedRange(NSRange(location: target, length: selected))
        lastCaret = selectedRange()
        applyingCompletion = false
        if next == snippetStops.count - 1 { endSnippet() } // the end stop: the snippet is done
        return true
    }

    func endSnippet() {
        snippetStops = []
        snippetStopLengths = []
        snippetStopIndex = -1
    }

    /// Whether `selection` is exactly the placeholder of a snippet stop
    /// (Tab selected it), which keeps the snippet going.
    private func isSelectedPlaceholder(_ selection: NSRange) -> Bool {
        if selection == NSRange(location: snippetStart, length: snippetStartLength) { return true }
        return snippetStops.indices.contains { k in
            selection == NSRange(location: snippetStops[k], length: k < snippetStopLengths.count ? snippetStopLengths[k] : 0)
        }
    }

    /// TeXpand's commit (TeXpandEditor.swift): the expansion replaces the
    /// literal abbreviation as one undo step and starts the snippet session.
    func insertTeXpandSnippet(_ snippet: LaTeXSnippet, replacing range: NSRange) {
        insertSnippet(snippet, replacing: range, kind: .command, actionName: "Expand Abbreviation")
    }

    /// Edits shift the stops after them (typing at a placeholder keeps the
    /// placeholder at the start of the typed text); an edit spanning a stop
    /// drops the snippet (its placeholders no longer mean anything).
    private func shiftSnippetStops(edit range: NSRange, replacementLength: Int) {
        guard isSnippetActive else { return }
        let delta = replacementLength - range.length
        if NSMaxRange(range) < snippetStart || (range.length > 0 && NSMaxRange(range) == snippetStart) {
            snippetStart += delta
            snippetStops = snippetStops.map { $0 + delta }
            return
        }
        if range.location < snippetStart { endSnippet(); return }
        // An edit inside a placeholder (typing over its selection, or more
        // after it) resizes it, so ⇧Tab selects what was typed there. A
        // bare stop (length 0, the completion snippets') stays a caret.
        func resized(_ stop: Int, _ length: Int) -> Int {
            length > 0 && range.location >= stop && NSMaxRange(range) <= stop + length ? max(0, length + delta) : length
        }
        snippetStartLength = resized(snippetStart, snippetStartLength)
        var shifted: [Int] = []
        var lengths: [Int] = []
        for (k, stop) in snippetStops.enumerated() {
            let length = k < snippetStopLengths.count ? snippetStopLengths[k] : 0
            if NSMaxRange(range) < stop || (range.length > 0 && NSMaxRange(range) == stop) { shifted.append(stop + delta); lengths.append(length) }
            else if range.location >= stop { shifted.append(stop); lengths.append(resized(stop, length)) }
            else { endSnippet(); return }
        }
        snippetStops = shifted
        snippetStopLengths = lengths
    }

    override func shouldChangeText(inRanges affectedRanges: [NSValue], replacementStrings: [String]?) -> Bool {
        let ok = super.shouldChangeText(inRanges: affectedRanges, replacementStrings: replacementStrings)
        if ok, affectedRanges.count > 1, let strings = replacementStrings, strings.count == affectedRanges.count,
           allowsUndo, let manager = undoManager, !manager.isUndoing, !manager.isRedoing {
            let edits = zip(affectedRanges.map(\.rangeValue), strings.map { ($0 as NSString).length }).sorted { $0.0.location < $1.0.location }
            registerReplayMarker(MultiPlaceStep(ranges: edits.map(\.0), lengths: edits.map(\.1)), on: manager)
        }
        return ok
    }

    override func shouldChangeText(in affectedCharRange: NSRange, replacementString: String?) -> Bool {
        if vimActive { vim.willChangeText() } // an insert session is one undo step (VimMode.swift)
        let ok = super.shouldChangeText(in: affectedCharRange, replacementString: replacementString)
        if blockStepPending {
            blockStepPending = false
            if ok { markStep(ranges: [affectedCharRange], lengths: [(replacementString as NSString?)?.length ?? 0], selectionBefore: blockStepSelection) }
            blockStepSelection = nil
        }
        if ok { shiftSnippetStops(edit: affectedCharRange, replacementLength: (replacementString as NSString?)?.length ?? 0) }
        if ok { texpandEditor?.willChange(affectedCharRange, replacement: replacementString) } // the exact edit TeXpand sees (TeXpandEditor.swift)
        if ok { editTailWillChange(affectedCharRange, replacement: replacementString) } // EditorEditTail.swift
        return ok
    }

    // MARK: undo of a change made in several places (#2681)

    /// A change made in several places at once (Replace All): its ranges in
    /// the text before it, ascending, and each replacement's length.
    struct MultiPlaceStep: Equatable {
        var ranges: [NSRange]
        var lengths: [Int]
        /// What the user had selected, for undo to select again. nil or
        /// empty: undo leaves a caret.
        var selectionBefore: NSRange?

        init(ranges: [NSRange], lengths: [Int]) { (self.ranges, self.lengths) = (ranges, lengths) }

        /// `edits`, ascending as `FileEdits` keeps them.
        init(_ edits: [ProjectSearch.Edit]) {
            self.init(ranges: edits.map { NSRange(location: $0.location, length: $0.length) }, lengths: edits.map(\.text.utf16.count))
        }

        /// Where the replacements are in the text after the step.
        var replacements: [NSRange] {
            var delta = 0
            return zip(ranges, lengths).map { range, length in
                defer { delta += length - range.length }
                return NSRange(location: range.location + delta, length: length)
            }
        }

        /// Where `caret` in the text after the step is in the text before it
        /// (an undo); a caret inside a replacement goes to its start.
        func caretBefore(_ caret: Int) -> Int {
            // One block (Sort Lines, Re-indent): a caret inside keeps its
            // offset into the block, so it stays near the line it was on.
            if ranges.count == 1, let range = ranges.first, let length = lengths.first,
               caret > range.location, caret < range.location + length {
                return range.location + min(caret - range.location, range.length)
            }
            var delta = 0
            for (range, length) in zip(ranges, lengths) {
                let start = range.location + delta
                if start + length <= caret { delta += length - range.length } else if start < caret { return range.location } else { break }
            }
            return caret - delta
        }

        /// Where `caret` in the text before the step is in the text after it
        /// (a redo); a caret inside a replaced range goes to its replacement's end.
        func caretAfter(_ caret: Int) -> Int {
            if ranges.count == 1, let range = ranges.first, let length = lengths.first,
               caret > range.location, caret < NSMaxRange(range) {
                return range.location + min(caret - range.location, length)
            }
            var delta = 0
            for (range, length) in zip(ranges, lengths) {
                if NSMaxRange(range) <= caret { delta += length - range.length } else if range.location < caret { return range.location + delta + length } else { break }
            }
            return caret + delta
        }
    }

    /// Set by a command that rewrites a block in one edit (Sort Lines,
    /// Re-indent): its undo and redo leave a caret, not the block selected
    /// (#2771: undoing Re-indent Document selected three quarters of a
    /// chapter in vim NORMAL, and the next `i` + key replaced it).
    var blockStepPending = false
    /// With `blockStepPending`: the selection a command (Toggle Comment, Wrap
    /// in Environment) was used on, which its undo gives back.
    var blockStepSelection: NSRange?

    /// The step being registered leaves a caret when undone and redone, or
    /// `selectionBefore` when undone.
    func markStep(ranges: [NSRange], lengths: [Int], selectionBefore: NSRange? = nil) {
        guard allowsUndo, let manager = undoManager, !manager.isUndoing, !manager.isRedoing else { return }
        var step = MultiPlaceStep(ranges: ranges, lengths: lengths)
        step.selectionBefore = selectionBefore
        registerReplayMarker(step, on: manager)
    }

    /// The step an undo or redo in progress replays, and the caret before it.
    private var replayStep: MultiPlaceStep?
    private var replayCaret: Int?
    /// The undo manager whose undo/redo notifications are observed.
    private var replayObserved: (manager: UndoManager, tokens: [NSObjectProtocol])?

    /// Rides in the step's undo group: replayed with it, it names the step
    /// (and registers itself again for the opposite direction).
    private func registerReplayMarker(_ step: MultiPlaceStep, on manager: UndoManager) {
        observeReplays(on: manager)
        manager.registerUndo(withTarget: self) { tv in
            tv.replayStep = step
            tv.registerReplayMarker(step, on: manager)
        }
    }

    private func observeReplays(on manager: UndoManager) {
        guard replayObserved?.manager !== manager else { return }
        replayObserved?.tokens.forEach { NotificationCenter.default.removeObserver($0) }
        let center = NotificationCenter.default
        let starts = [NSNotification.Name.NSUndoManagerWillUndoChange, .NSUndoManagerWillRedoChange].map { name in
            center.addObserver(forName: name, object: manager, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.replayCaret = self?.selectedRange().location; self?.replayStep = nil }
            }
        }
        let ends = [(NSNotification.Name.NSUndoManagerDidUndoChange, true), (.NSUndoManagerDidRedoChange, false)].map { name, undo in
            center.addObserver(forName: name, object: manager, queue: nil) { [weak self] _ in
                MainActor.assumeIsolated { self?.replayEnded(undo: undo) }
            }
        }
        replayObserved = (manager, starts + ends)
    }

    /// Undoing Replace All made AppKit select from the first match to the
    /// last (the whole file for matches spread through it): the editor
    /// jumped to its top, vim went to VISUAL, and the next key replaced all
    /// of it; a redo left the caret after the last match. The caret stays
    /// where the user had it instead, moved by the replacements before it.
    private func replayEnded(undo: Bool) {
        defer { replayStep = nil; replayCaret = nil }
        guard let step = replayStep, let caret = replayCaret else { return }
        let moved = undo ? step.caretBefore(caret) : step.caretAfter(caret)
        var at = NSRange(location: min(max(0, moved), (string as NSString).length), length: 0)
        if undo, let before = step.selectionBefore, NSMaxRange(before) <= (string as NSString).length {
            at = NSRange(location: before.location, length: vimActive ? 0 : before.length) // with vim on, a selection is VISUAL mode
        }
        setSelectedRange(at)
        scrollRangeToVisible(at)
    }

    // MARK: signature help (SignatureHelp.swift)

    private lazy var signaturePanel = SignatureHelpPanel()
    /// The panel (created on first use), for tests and evidence.
    var signatureHelpPanel: SignatureHelpPanel { signaturePanel }
    var isSignatureHelpVisible: Bool { signaturePanel.info != nil }
    private(set) var lastSignatureInfo: SignatureHelp.Info?

    /// ⌘⇧Space: show help for the argument the caret is in (nothing when it
    /// is not inside one).
    func requestSignatureHelp() {
        refreshSignatureHelp(open: true)
        VoiceOver.say(signaturePanel.info?.spoken ?? "The caret is not in an argument.")
    }

    func hideSignatureHelp() { if isSignatureHelpVisible { signaturePanel.hide() } }

    /// Recomputes the help for the caret: `open` (⌘⇧Space, or a `{`/`[` just
    /// typed after a command name) shows it; otherwise a visible panel
    /// follows the caret within the argument and closes once it leaves.
    private func refreshSignatureHelp(open: Bool) {
        guard !hasMarkedText(), let window else { hideSignatureHelp(); return }
        let caret = selectedRange()
        guard caret.length == 0, let info = SignatureHelp.info(in: string, caretUTF16: caret.location) else {
            hideSignatureHelp()
            return
        }
        lastSignatureInfo = info
        guard open || isSignatureHelpVisible else { return }
        if !open, let shown = signaturePanel.info, shown == info {
            // With the list open, `showPopup` places both.
            if session == nil, signaturePanel.mayCover(caret: caret.location) { placeSignatureHelp() }
            return
        }
        signaturePanel.show(info, caret: caret.location, at: placementAtCaret(in: window),
                            avoiding: popupFrameIfOpen, parent: window)
    }

    private func placementAtCaret(in window: NSWindow) -> PopupPlacement {
        let line = firstRect(forCharacterRange: NSRange(location: selectedRange().location, length: 0), actualRange: nil)
        return PopupPlacement(line: line, parent: window)
    }

    private var popupFrameIfOpen: NSRect? { session != nil && popup.isVisible ? popup.frame : nil }

    private func placeSignatureHelp() {
        guard isSignatureHelpVisible, let window else { return }
        signaturePanel.place(caret: selectedRange().location, at: placementAtCaret(in: window), avoiding: popupFrameIfOpen)
    }

    // MARK: ⌘/ line comment

    /// ⌥⇧↓ / ⌥⇧↑: copy the line (or every line the selection touches) below or
    /// above itself, leaving the caret on the copy. One undo step, like
    /// `toggleLineComment`. A menu key equivalent and `keyDown` must not both
    /// apply the same event: `performKeyEquivalent` consumes it, and a second
    /// call with that event's timestamp is ignored.
    private var lastDuplicateEventTimestamp: TimeInterval = -.infinity
    private var lastDuplicateEventKeyCode: UInt16 = 0

    func duplicateLines(below: Bool, event: NSEvent? = nil) {
        if let ev = event ?? Self.duplicateChordEvent(NSApp.currentEvent) {
            if ev.timestamp == lastDuplicateEventTimestamp, ev.keyCode == lastDuplicateEventKeyCode { return }
            lastDuplicateEventTimestamp = ev.timestamp
            lastDuplicateEventKeyCode = ev.keyCode
        }
        guard !hasMarkedText() else { return }
        let sel = selectedRange()
        guard let (edit, selection) = EditorKeyHandling.duplicateLinesEdit(in: string, range: sel, below: below) else { return }
        breakUndoCoalescing()
        insertText(edit.replacement, replacementRange: edit.range)
        setSelectedRange(selection)
        undoManager?.setActionName(selection.length > 0 || sel.length > 0 ? "Duplicate Lines" : "Duplicate Line")
        breakUndoCoalescing()
    }

    /// ⌥⇧↓ / ⌥⇧↑, the chord both `keyDown` and the Editor menu bind.
    private static func duplicateChordEvent(_ event: NSEvent?) -> NSEvent? {
        guard let event else { return nil }
        let modifiers = event.modifierFlags.intersection([.command, .option, .control, .shift])
        guard modifiers == [.option, .shift], event.keyCode == 125 || event.keyCode == 126 else { return nil }
        return event
    }

    /// Toggles `% ` on every line the selection touches (one undo step).
    func toggleLineComment() {
        guard !hasMarkedText() else { return }
        let text = string as NSString
        let sel = selectedRange()
        guard let edit = EditorIntelligence.toggleComment(in: text, selection: sel) else { return }
        breakUndoCoalescing()
        blockStepPending = true
        blockStepSelection = sel
        insertText(edit.replacement, replacementRange: edit.range)
        (blockStepPending, blockStepSelection) = (false, nil)
        setSelectedRange(edit.selection)
        undoManager?.setActionName("Toggle Comment")
        breakUndoCoalescing()
    }

    /// Revision of `string` as the owner (ShellModel) counts it. Nil until the
    /// owner sets it, and nil binds no metadata: candidates then come from the
    /// document text alone, never from a result of unknown age.
    var editorRevision: Int?

    private(set) var resultMetadata: Completion.Metadata?
    private(set) var projectIndexMetadata: Completion.Metadata?

    /// Accepts metadata decoded from the helper's `complete` reply. Refuses
    /// (returns false) metadata older than the one already held; equal
    /// revisions merge (one reply per category).
    @discardableResult
    func accept(projectIndex metadata: Completion.Metadata) -> Bool {
        if let held = projectIndexMetadata {
            if metadata.revision < held.revision { return false }
            if let merged = held.merged(with: metadata) { projectIndexMetadata = merged; return true }
        }
        projectIndexMetadata = metadata
        return true
    }

    /// Metadata bound to `editorRevision`, merged across producers. Nil when
    /// nothing was produced for exactly this revision.
    var boundMetadata: Completion.Metadata? {
        let r = resultMetadata?.bound(to: editorRevision)
        let p = projectIndexMetadata?.bound(to: editorRevision)
        switch (r, p) {
        case (let r?, let p?): return r.merged(with: p)
        case (let r?, nil): return r
        case (nil, let p?): return p
        case (nil, nil): return nil
        }
    }

    /// Replaceable so tests can inject a manual executor.
    lazy var scheduler = CompletionScheduler() // lazy: see `recentlyUsed`
    private(set) var session: CompletionSession?
    var isCompletionActive: Bool { session != nil }
    /// Called when the list opens or closes, not while typing narrows it.
    var completionActiveChanged: () -> Void = {}

    enum CloseReason: Equatable { case accepted, escape, caretMoved, textChanged, noCandidates, resignedFirstResponder }
    private(set) var lastCloseReason: CloseReason?
    /// Latest outcome presented, for evidence (compute time off-main).
    private(set) var lastOutcome: CompletionScheduler.Outcome?
    /// Evidence for the last delivered outcome: run-loop lag from the end of
    /// the scan to `present`, and the time `present` spent (session + popup).
    private(set) var lastDeliveryLagMs: Double = 0
    private(set) var lastPresentMs: Double = 0

    /// The popup's mouse actions route back here (a click chooses, a
    /// double-click accepts); the session stays the single source of truth.
    private lazy var popup: CompletionPopup = {
        let p = CompletionPopup()
        p.onChoose = { [weak self] in self?.selectCompletion(at: $0) }
        p.onAccept = { [weak self] in self?.selectCompletion(at: $0); self?.acceptSelectedCompletion() }
        return p
    }()
    private var typingThroughSession = false
    private var applyingCompletion = false
    private var lastCaret: NSRange?
    private var storageObserver: NSObjectProtocol?

    // MARK: automatic completion (typing opens the list; no ⌃Space needed)

    /// How long typing must pause before the list opens on its own. The wait
    /// is what keeps the automatic list cheap: the scan reads the whole
    /// document, so one burst of typing must cost one scan, not one per
    /// keystroke. Narrowing an already-open list stays immediate.
    var automaticCompletionDelay: TimeInterval = 0.05
    private var automaticTimer: Timer?
    /// Typing is waiting to open the list.
    var hasPendingAutomaticCompletion: Bool { automaticTimer != nil }
    /// Lists opened by typing alone, for tests and evidence.
    private(set) var automaticOpenCount = 0
    /// True only while a key event this view received is being delivered to
    /// AppKit, so a text change that follows is known to be the user typing.
    /// A programmatic replacement (a document switch, the owner's paste) is
    /// not a key event and never opens the list.
    private var typingKey = false
    /// Whether the text change in progress is a keystroke the user typed
    /// (TeXpand arms only on typed characters).
    var isTypingKeystroke: Bool { typingKey || typingThroughSession }
    /// UTF-16 start of the token Esc dismissed the list for. Typing more of
    /// that same token must not bring it back; any other token, or a caret
    /// move, re-arms the automatic open. ⌃Space and Esc always work.
    private var escapeSuppressedTokenStart: Int?

    /// Whether `event` types a character, as opposed to a shortcut, a
    /// deletion, or a navigation/function key. Deleting back through a word
    /// must not pop the list open, so only insertion arms it.
    static func typesACharacter(_ event: NSEvent) -> Bool {
        guard event.modifierFlags.intersection([.command, .control]).isEmpty,
              let characters = event.characters, !characters.isEmpty else { return false }
        for scalar in characters.unicodeScalars {
            // Control characters (Return, Tab, Esc, Delete) and the private-use
            // range AppKit gives arrows and function keys never type text.
            if scalar.value < 0x20 || scalar.value == 0x7F { return false }
            if (0xF700...0xF8FF).contains(scalar.value) { return false }
        }
        return true
    }

    /// The token at the caret, read from a bounded window (O(window), never
    /// O(document)) so this may run on every keystroke.
    private var caretToken: Completion.CaretToken? {
        guard let storage = textStorage else { return nil }
        let caret = selectedRange()
        guard caret.length == 0 else { return nil }
        // `mutableString` is the storage's own NSString, not a bridged copy.
        return Completion.caretToken(in: storage.mutableString, caretUTF16: caret.location,
                                     atLetter: packageContextAtCaret(caret.location).atLetter)
    }

    /// Arms the automatic open after a typed character. Nothing is scanned
    /// here: the token at the caret decides, and it is read from a window.
    private func scheduleAutomaticCompletion() {
        cancelAutomaticCompletion()
        guard EditorPreferences.shared.completionPopup, !hasMarkedText() else { return }
        guard texpandEditor?.isCapturing != true else { return } // TeXpand's preview replaces the list (PLAN §9.1)
        let token = caretToken
        if escapeSuppressedTokenStart != nil, escapeSuppressedTokenStart != token?.startUTF16 {
            escapeSuppressedTokenStart = nil // a different token: Esc's dismissal is spent
        }
        guard escapeSuppressedTokenStart == nil, Completion.opensAutomatically(token?.token) else { return }
        let timer = Timer(timeInterval: max(0, automaticCompletionDelay), repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.fireAutomaticCompletion() }
        }
        automaticTimer = timer
        // `.common`, so the list still opens while a scroll or menu tracks.
        RunLoop.main.add(timer, forMode: .common)
    }

    private func cancelAutomaticCompletion() {
        automaticTimer?.invalidate()
        automaticTimer = nil
    }

    /// Fires a pending automatic open now instead of when its timer would.
    /// Tests use it to stay synchronous; nothing in the app calls it.
    func flushAutomaticCompletion() {
        guard automaticTimer != nil else { return }
        cancelAutomaticCompletion()
        fireAutomaticCompletion()
    }

    private func fireAutomaticCompletion() {
        automaticTimer = nil
        // The caret may have moved, or the token ended, while the timer waited.
        guard escapeSuppressedTokenStart == nil, Completion.opensAutomatically(caretToken?.token) else { return }
        automaticOpenCount += 1
        requestCompletion()
    }

    /// Records the token Esc dismissed, so typing more of it stays quiet.
    private func suppressAutomaticCompletionForCurrentToken() {
        cancelAutomaticCompletion()
        escapeSuppressedTokenStart = caretToken?.startUTF16
    }

    // Editor-intelligence hooks (SourceEditorView's coordinator sets them; EditorIntelligence.swift).
    /// ⌘-click on a character index; return true to consume the click.
    var commandClickHandler: ((Int) -> Bool)?
    /// Draws under the text (current-line band) after the background.
    var backgroundDecorator: ((NSRect) -> Void)?
    /// GH74: SourceEditorView's coordinator sets this so a snippet's
    /// placeholder closer (`\section{}`) is tracked for overtype the same as
    /// a hand-typed `{` (EditorKeyHandling.swift). Called with the UTF-16
    /// offset of the closer, once, right after `insertSnippet` places the caret.
    var onCloserInserted: ((Int) -> Void)?
    /// The other half of `onCloserInserted`: answers whether the UTF-16 offset
    /// still holds a closer this editor inserted and the user has not passed
    /// (SourceEditorView's `pendingClosers`). Nil outside the hosted editor,
    /// where nothing is auto-closed.
    var isPendingCloser: ((Int) -> Bool)?

    override func mouseDown(with event: NSEvent) {
        if event.modifierFlags.contains(.command), !event.modifierFlags.contains(.shift), event.clickCount == 1,
           let handler = commandClickHandler, !hasMarkedText() {
            let point = convert(event.locationInWindow, from: nil)
            let index = characterIndexForInsertion(at: point)
            if index >= 0, index < (textStorage?.length ?? 0), handler(index) { return }
        }
        super.mouseDown(with: event)
    }

    override func drawBackground(in rect: NSRect) {
        super.drawBackground(in: rect)
        backgroundDecorator?(rect)
    }

    /// Draws over the text (error-lens messages at line ends; ErrorLens.swift).
    var foregroundDecorator: ((NSRect) -> Void)?

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        foregroundDecorator?(dirtyRect)
        folds.drawPlaceholders(in: dirtyRect, textView: self)
        texpandEditor?.draw(dirtyRect) // capture region and expansion preview (TeXpandEditor.swift)
        MainThreadProbe.editorDrew() // key → glyph drawn (EditorInstantTests); one Bool test when off
    }

    /// Scroll view + text view pair, like `NSTextView.scrollableTextView()`
    /// but with this subclass as the document view.
    static func scrollable() -> NSScrollView {
        let scroll = scrollableTextView()
        if let tv = scroll.documentView as? CompletingTextView {
            EditTailLayoutManager.install(in: tv) // EditorEditTail.swift
            return scroll
        }
        // Fallback if AppKit did not instantiate the subclass.
        let tv = CompletingTextView(frame: scroll.contentView.bounds)
        tv.autoresizingMask = [.width]
        tv.isVerticallyResizable = true
        tv.isHorizontallyResizable = false
        tv.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        tv.textContainer?.widthTracksTextView = true
        tv.textContainer?.containerSize = NSSize(width: scroll.contentView.bounds.width, height: CGFloat.greatestFiniteMagnitude)
        scroll.documentView = tv
        EditTailLayoutManager.install(in: tv)
        return scroll
    }

    deinit {
        if let storageObserver { NotificationCenter.default.removeObserver(storageObserver) }
        replayObserved?.tokens.forEach { NotificationCenter.default.removeObserver($0) }
        automaticTimer?.invalidate()
    }

    // MARK: synchronous AppKit completion API (kept for callers and tests)

    override var rangeForUserCompletion: NSRange {
        Completion.completionRange(in: string, caretUTF16: selectedRange().location)
    }

    /// Synchronous candidates for `charRange` (bound metadata only). The popup
    /// never uses this path; it exists for AppKit callers and tests.
    override func completions(forPartialWordRange charRange: NSRange,
                              indexOfSelectedItem index: UnsafeMutablePointer<Int>) -> [String]? {
        index.pointee = 0
        // The range came from `rangeForUserCompletion`; the text may have changed
        // since (or the caller may pass anything). Never index past the string.
        let text = string
        guard charRange.location != NSNotFound, charRange.location >= 0, charRange.length >= 0,
              NSMaxRange(charRange) <= (text as NSString).length else { return nil }
        let items = Completion.suggestions(in: text, caretUTF16: NSMaxRange(charRange), metadata: boundMetadata,
                                          supported: supportedCommands, projectClass: projectDocumentClass(),
                                          indentUnit: EditorPreferences.shared.indentString,
                                          environmentRules: EditorPreferences.shared.environmentRules)
        return items.isEmpty ? nil : items.map(\.insertText)
    }

    /// AppKit calls this with the chosen string; the default implementation
    /// replaces `charRange`. Guard the range the same way so a stale range can
    /// never splice text at the wrong place.
    override func insertCompletion(_ word: String, forPartialWordRange charRange: NSRange,
                                   movement: Int, isFinal flag: Bool) {
        guard charRange.location != NSNotFound, charRange.location >= 0, charRange.length >= 0,
              NSMaxRange(charRange) <= (string as NSString).length else { return }
        super.insertCompletion(word, forPartialWordRange: charRange, movement: movement, isFinal: flag)
    }

    /// Inserts a palette symbol at the current selection through the same
    /// guarded, undoable replacement used by plain completions.
    func insertSymbol(_ command: String) {
        guard !command.isEmpty, !hasMarkedText() else { return }
        applyingCompletion = true
        insertPlainCompletion(command, replacing: selectedRange())
        applyingCompletion = false
        scheduler.cancel()
        if session != nil { close(.accepted) }
    }

    // MARK: session lifecycle

    /// Esc (AppKit's `cancelOperation:` → `complete:`) and ⌃Space land here.
    override func complete(_ sender: Any?) { requestCompletion() }

    /// Copies the text and enqueues the scan; the popup opens (or refreshes)
    /// when the outcome is delivered and still current.
    func requestCompletion() {
        guard EditorPreferences.shared.completionPopup else { return } // preference: list disabled
        observeStorageIfNeeded()
        let caret = selectedRange()
        guard caret.length == 0, !hasMarkedText() else { return }
        lastCaret = caret
        let metadata = boundMetadata
        let packageContext = packageContextAtCaret(caret.location)
        var request = CompletionScheduler.Request(text: string, caretUTF16: caret.location, metadata: metadata,
                                                  supported: supportedCommands, projectFiles: projectFiles,
                                                  graphicsRoot: graphicsRoot(), recentCommands: recentlyUsed.commands,
                                                  recentEnvironments: recentlyUsed.environments, otherDocuments: otherDocuments(),
                                                  bibliography: bibliographySources(), mathMode: mathModeAtCaret(caret.location),
                                                  projectClass: projectDocumentClass(),
                                                  indentUnit: EditorPreferences.shared.indentString,
                                                  environmentRules: EditorPreferences.shared.environmentRules,
                                                  fontLister: fontLister(),
                                                  packageMode: packageContext.packageMode, atLetter: packageContext.atLetter,
                                                  projectPackageFiles: projectPackageFiles(), packageDocuments: packageDocuments())
        // The engine's definitions when the last result carried them, whatever
        // its revision: names and shapes do not move with document edits.
        request.packageRecords = compileResult?.metadata?.packages
        request.labels = labelSources() // paths and buffer references; the job reads files only in a reference argument
        scheduler.schedule(request) { [weak self] outcome in
            self?.present(outcome, metadataRevision: metadata?.revision)
        }
        // First use: build the panel now, while the scan runs off-main, so the
        // delivery path only has to fill and show it.
        if session == nil { _ = popup }
    }

    private func present(_ outcome: CompletionScheduler.Outcome, metadataRevision: Int?) {
        let t0 = MonotonicClock.nowNs()
        lastOutcome = outcome
        lastDeliveryLagMs = outcome.computedAtNs == 0 ? 0 : Double(t0 &- outcome.computedAtNs) / 1e6
        defer { lastPresentMs = Double(MonotonicClock.nowNs() - t0) / 1e6 }
        // The scheduler refused other generations; the caret must also still
        // be where the request was made and the range must fit the text.
        let caret = selectedRange()
        guard caret.length == 0, caret.location == outcome.caretUTF16,
              NSMaxRange(outcome.range) <= (string as NSString).length else { return }
        guard !outcome.items.isEmpty else {
            if session != nil { close(.noCandidates) }
            return
        }
        var selected = 0
        if let current = session?.selected, let i = outcome.items.firstIndex(where: { $0.label == current.label }) {
            selected = i // the same item stays chosen while typing narrows the list
        }
        let opens = session == nil
        session = CompletionSession(items: outcome.items, range: outcome.range, selectedIndex: selected,
                                    generation: outcome.generation, metadataRevision: metadataRevision)
        if opens { completionActiveChanged() }
        showPopup()
    }

    private func showPopup() {
        guard let session, let window else { return }
        let placement = placementAtCaret(in: window)
        popup.show(items: session.items, selected: session.selectedIndex, at: placement, parent: window)
        if isSignatureHelpVisible {
            signaturePanel.place(caret: selectedRange().location, at: placement, avoiding: popup.frame)
        }
    }

    func close(_ reason: CloseReason) {
        lastCloseReason = reason
        if reason == .escape { suppressAutomaticCompletionForCurrentToken() } else { cancelAutomaticCompletion() }
        guard session != nil else { return }
        session = nil
        completionActiveChanged()
        popup.hide()
        if isSignatureHelpVisible, signaturePanel.isBeyondList {
            // Back beside the line. Later, because this can run inside a text
            // edit, when the layout must not be asked where the caret is.
            DispatchQueue.main.async { [weak self] in self?.placeSignatureHelp() }
        }
    }

    func moveSelection(by delta: Int) {
        guard let s = session, !s.items.isEmpty else { return }
        selectCompletion(at: (s.selectedIndex + delta + s.items.count) % s.items.count)
    }

    /// Page Up/Down: moves by the rows the list shows at once
    /// (`CompletionPopup.visibleRows`), clamped to the ends — unlike ↑/↓, a
    /// page never wraps, so a second Page Down at the bottom stays there.
    func moveSelection(byPages pages: Int) {
        guard let s = session, !s.items.isEmpty else { return }
        selectCompletion(at: Completion.pagedSelection(from: s.selectedIndex, pages: pages, pageSize: popup.visibleRows, count: s.items.count))
    }

    /// Drops the session's selection (to an index no item has) so tests can
    /// check that a list with nothing selected hands keys back to the editor
    /// instead of eating them. No app path produces this state today; the
    /// guard in `keyDown` exists so a future one cannot swallow Return.
    func dropSessionSelectionForTesting() {
        guard var s = session else { return }
        s.selectedIndex = -1
        session = s
    }

    func selectCompletion(at index: Int) {
        guard var s = session, s.items.indices.contains(index) else { return }
        s.selectedIndex = index
        session = s
        popup.update(items: s.items, selected: index)
    }

    /// The list window (created on first use), for tests and evidence.
    var completionPopup: CompletionPopup { popup }

    /// Replaces the session's range with the selected item, as one undoable
    /// edit, and closes the list. Refused when the text or caret changed since
    /// the items were computed.
    func acceptSelectedCompletion() {
        guard let s = session, let item = s.selected else { return }
        guard !hasMarkedText() else { return } // IME composition owns the text until it ends
        guard s.generation == scheduler.generation, NSMaxRange(s.range) <= (string as NSString).length,
              selectedRange() == NSRange(location: NSMaxRange(s.range), length: 0) else {
            close(.textChanged)
            return
        }
        applyingCompletion = true
        let range = rangeConsumingStaleCloser(s.range, inserting: item.snippet?.text ?? item.insertText)
        if item.kind == .environment, let name = renamedEnvironmentSpan(for: s.range) {
            // Inside the name of an existing `\begin{…}` … `\end{…}` pair: the
            // accepted name replaces the whole name (not only the typed prefix),
            // without the body skeleton or a second `}`; linked editing renames
            // the partner in the same undo step (EditorChangeEnvironment.swift).
            breakUndoCoalescing()
            insertText(item.label, replacementRange: name)
            undoManager?.setActionName("Rename Environment")
            breakUndoCoalescing()
        } else if let snippet = item.snippet {
            insertSnippet(snippet, replacing: range, kind: item.kind)
        } else if range.length != s.range.length {
            // AppKit's `insertCompletion` recomputes the range it replaces from
            // `rangeForUserCompletion` (the bare token) instead of using the one
            // it is handed, so a grown range never reaches the storage through
            // it — measured: the stale `}` survived as `\end{itemize}}`. This
            // one goes in directly, with the same effect and one undo step.
            insertPlainCompletion(item.insertText, replacing: range)
        } else {
            insertCompletion(item.insertText, forPartialWordRange: range, movement: NSReturnTextMovement, isFinal: true)
        }
        applyingCompletion = false
        recentlyUsed.record(item)
        scheduler.cancel()
        close(.accepted)
    }

    /// The name span of a balanced `\begin{name}` … `\end{name}` pair that
    /// holds the completion range `range`, when there is one: accepting an
    /// environment there renames it rather than opening a new one. A name
    /// whose `}` this editor auto-inserted is being typed right now (a nested
    /// `\begin{itemize` can pair with the outer `\end{itemize}`): that one
    /// still gets its skeleton.
    private func renamedEnvironmentSpan(for range: NSRange) -> NSRange? {
        LinkedEnvironmentEditing.completionRenameSpan(for: range, in: string as NSString) {
            isPendingCloser?($0) == true
        }
    }

    /// The session range, grown by one unit when an auto-inserted closer sits
    /// immediately after it and `inserted` supplies that closer itself. Without
    /// this the editor's `}` survives the replacement and strands itself past
    /// the completion: `\begin{` auto-closes, `proof` is accepted as
    /// `proof}\n\n\end{proof}`, and the buffer ends `\end{proof}}` (GH#2).
    /// Only offsets the editor is still tracking are eaten, so a brace the user
    /// typed is never removed and `pendingClosers` keeps its invariant: every
    /// tracked offset points at a closer this editor inserted and the user has
    /// not yet passed (the delegate drops this one as the edit overlaps it).
    private func rangeConsumingStaleCloser(_ range: NSRange, inserting inserted: String) -> NSRange {
        let end = NSMaxRange(range)
        let ns = string as NSString
        guard end < ns.length, isPendingCloser?(end) == true,
              let closer = ns.substring(with: NSRange(location: end, length: 1)).first,
              EditorKeyHandling.supersedesTrackedCloser(inserted, closer: closer) else { return range }
        return NSRange(location: range.location, length: range.length + 1)
    }

    /// What `insertCompletion(_:forPartialWordRange:movement:isFinal:)` does —
    /// replace the range, leave the caret after the word, one undo step — for
    /// the range this view chose rather than the one AppKit would recompute.
    private func insertPlainCompletion(_ word: String, replacing range: NSRange) {
        breakUndoCoalescing()
        guard shouldChangeText(in: range, replacementString: word) else { return }
        textStorage?.replaceCharacters(in: range, with: word)
        didChangeText() // registers the undo step, fires textDidChange
        undoManager?.setActionName("Insert Completion")
        setSelectedRange(NSRange(location: range.location + (word as NSString).length, length: 0))
        breakUndoCoalescing()
    }

    /// One undo step: the typed partial token is closed off first so ⌘Z
    /// removes exactly the snippet and restores the token.
    private func insertSnippet(_ snippet: Completion.Snippet, replacing range: NSRange, kind: Completion.Kind, actionName: String? = nil) {
        breakUndoCoalescing()
        guard shouldChangeText(in: range, replacementString: snippet.text) else { return }
        textStorage?.replaceCharacters(in: range, with: snippet.text)
        didChangeText() // registers the undo step, fires textDidChange
        undoManager?.setActionName(actionName ?? (kind == .environment ? "Insert Environment" : "Insert Snippet"))
        let caret = range.location + snippet.caretUTF16
        // Tab stops (absolute) for the placeholders after the caret's; set
        // before the selection so a selected first placeholder keeps them.
        snippetStart = caret
        snippetStartLength = snippet.caretLength
        snippetStops = snippet.stops.map { range.location + $0 }
        snippetStopLengths = snippet.stops.indices.map { snippet.stopLength($0) }
        snippetStopIndex = -1
        let wasApplying = applyingCompletion
        applyingCompletion = true
        setSelectedRange(NSRange(location: caret, length: snippet.caretLength))
        applyingCompletion = wasApplying
        breakUndoCoalescing()
        lastCaret = selectedRange()
        refreshSignatureHelp(open: true) // `\frac{|}{}`: the argument pattern is useful right away
        if let offset = EditorKeyHandling.programmaticCloser(in: snippet.text, insertedAt: range.location, caretUTF16: caret) {
            onCloserInserted?(offset) // e.g. `\section{}`'s `}` overtypes instead of doubling
        }
    }

    // MARK: TeXpand (TeXpandEditor.swift)

    /// Created on the first keystroke; nil in a view nobody has typed in.
    private(set) var texpandEditor: TeXpandEditor?
    var texpand: TeXpandEditor {
        if let t = texpandEditor { return t }
        let t = TeXpandEditor(textView: self)
        texpandEditor = t
        return t
    }

    // MARK: Vim keybindings (VimMode.swift)

    /// The modal state machine; consulted only while `isVimEnabled`.
    private(set) lazy var vim: VimMode = {
        let v = VimMode(textView: self)
        v.onStateChange = { [weak self] in self?.vimStateChanged() }
        return v
    }()
    /// Tests pin the preference per view; nil follows `EditorPreferences.shared.vimKeybindings`.
    var vimEnabledOverride: Bool? { didSet { applyVimPreference(isVimEnabled) } }
    var isVimEnabled: Bool { vimEnabledOverride ?? EditorPreferences.shared.vimKeybindings }
    private var vimActive = false
    /// Whether vim keybindings are on (SourceEditorView's pending edits leave
    /// a caret, not a selection, for vim: #2718).
    var isVimActive: Bool { vimActive }
    /// The edit in progress whose redraw below the edited paragraph is
    /// deferred (EditorEditTail.swift).
    var editTail: EditTailState?
    /// Edits whose deferred redraw below the paragraph was dropped (tests, evidence).
    var editTailDroppedCount = 0
    /// Every rect passed on to be redrawn (tests).
    var onInvalidate: ((NSRect) -> Void)?
    /// The line-number gutter, redrawn when the edit in progress turns out to
    /// have moved lines (SourceEditorView's textDidChange; EditorEditTail.swift).
    weak var gutterAfterEdit: LineNumberGutter?
    /// Depth of `needsDisplay`/`setNeedsDisplay(_:)` calls: invalidations
    /// that did not come from the layout manager are never deferred.
    private(set) var externalInvalidations = 0

    /// The preference changed (EditorPreferences.apply): enter normal mode, or drop back to plain editing.
    func applyVimPreference(_ on: Bool) {
        guard on != vimActive else { return }
        vimActive = on
        if on { vim.activate() } else { vim.deactivate() }
        vimStateChanged()
    }

    private func vimStateChanged() {
        insertionPointColor = NSColor.textColor
        setNeedsDisplay(bounds)
    }

    /// Esc in insert mode closes what the editor's Esc would have (the list, a snippet, signature help).
    func dismissCompletionForVim() {
        if session != nil { scheduler.cancel(); close(.escape) }
        endSnippet()
        hideSignatureHelp()
    }

    /// Normal/visual mode: a block over the character under the caret.
    override func drawInsertionPoint(in rect: NSRect, color: NSColor, turnedOn flag: Bool) {
        guard vimActive, vim.wantsBlockCaret else { super.drawInsertionPoint(in: rect, color: color, turnedOn: flag); return }
        var r = rect
        r.size.width = vimBlockWidth()
        if flag {
            color.withAlphaComponent(0.45).setFill()
            r.fill()
        } else {
            setNeedsDisplay(r.insetBy(dx: -1, dy: -1), avoidAdditionalLayout: true)
        }
    }

    // MARK: edit tail (EditorEditTail.swift)

    override var needsDisplay: Bool {
        get { super.needsDisplay }
        set {
            externalInvalidations += 1
            defer { externalInvalidations -= 1 }
            super.needsDisplay = newValue
        }
    }

    override func setNeedsDisplay(_ invalidRect: NSRect) {
        externalInvalidations += 1
        defer { externalInvalidations -= 1 }
        super.setNeedsDisplay(invalidRect)
    }

    override func viewWillDraw() {
        editTailFlush() // an edit that never reached didChangeText: redraw what it deferred
        super.viewWillDraw()
    }

    override func setNeedsDisplay(_ rect: NSRect, avoidAdditionalLayout flag: Bool) {
        let rect = editTailFilter(rect)
        guard !rect.isNull else { return }
        onInvalidate?(rect)
        var r = rect
        if vimActive, vim.wantsBlockCaret { r.size.width += vimBlockWidth() }
        super.setNeedsDisplay(r, avoidAdditionalLayout: flag)
    }

    private func vimBlockWidth() -> CGFloat {
        let f = font ?? NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)
        let caret = selectedRange().location
        let s = string as NSString
        if caret < s.length, s.character(at: caret) != 0x0A {
            return max(2, (s.substring(with: NSRange(location: caret, length: 1)) as NSString).size(withAttributes: [.font: f]).width)
        }
        return max(2, (" " as NSString).size(withAttributes: [.font: f]).width)
    }

    // MARK: events

    /// Consumes ⌥⇧↓ / ⌥⇧↑ before the Editor menu's key equivalent can fire
    /// the same chord a second time. `keyDown` still handles the chord when
    /// the event never goes through `performKeyEquivalent` (hosted tests).
    /// A window that opens with the editor takes keys in it (#2713): with
    /// nothing else focused (the window itself is the first responder) the
    /// editor becomes it, so typing after opening a file from Finder goes
    /// into the file instead of nowhere. A field or view the user (or the
    /// window) already focused keeps the focus.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        takeFreeKeyboard()
    }

    /// A hidden editor has no keyboard: keys would change text nobody sees
    /// (EditorVisibility.swift). Shown again, it takes it if nothing else has it.
    override func becomeFirstResponder() -> Bool { !isHiddenOrHasHiddenAncestor && super.becomeFirstResponder() }
    override func viewDidHide() {
        super.viewDidHide()
        if let window, window.firstResponder === self { window.makeFirstResponder(nil) }
    }
    override func viewDidUnhide() {
        super.viewDidUnhide()
        takeFreeKeyboard()
    }

    private func takeFreeKeyboard() {
        guard let window, window.firstResponder === window || window.firstResponder == nil else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, let window = self.window, window.firstResponder === window || window.firstResponder == nil,
                  self.isEditable || self.isSelectable else { return }
            window.makeFirstResponder(self)
        }
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if hasMarkedText() { return super.performKeyEquivalent(with: event) }
        let modifiers = event.modifierFlags.intersection([.command, .option, .control, .shift])
        if modifiers == [.option, .shift], event.keyCode == 125 || event.keyCode == 126 {
            duplicateLines(below: event.keyCode == 125, event: event)
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    /// AppKit hides the pointer after the key's edit is in the text and on
    /// its way to the engine, not before it (PointerHiding.swift).
    override func keyDown(with event: NSEvent) {
        PointerHiding.afterKey { handleKeyDown(event) }
    }

    private func handleKeyDown(_ event: NSEvent) {
        keyBeingTyped = event.charactersIgnoringModifiers
        defer { keyBeingTyped = nil }
        _ = texpand // TeXpand watches edits from the first keystroke (off: it only checks the switch)
        if hasMarkedText() { super.keyDown(with: event); return } // IME composition owns the keys (mac-editor-accessibility)
        if vimActive, let key = VimMode.Key(event: event), vim.handle(key) { return } // VimMode.swift: normal/visual keys, Esc in insert
        if vimActive, vim.dropsOptionCharacter(event) { return } // #2724: NORMAL/VISUAL never type ⌥ characters
        if event.modifierFlags.contains(.control), event.charactersIgnoringModifiers == " " {
            requestCompletion()
            return
        }
        let modifiers = event.modifierFlags.intersection([.command, .option, .control, .shift])
        if modifiers == [.command, .shift], event.charactersIgnoringModifiers == " " { // ⌘⇧Space: signature help
            requestSignatureHelp()
            return
        }
        if modifiers == .command, event.charactersIgnoringModifiers == "/" { // ⌘/: toggle line comment
            toggleLineComment()
            return
        }
        // ⌥⇧↓ / ⌥⇧↑: duplicate the line(s) down/up (the Overleaf shortcut).
        // This takes the key from AppKit's extend-selection-by-paragraph
        // binding, which no LaTeX editor's users reach for and which ⇧↓ and
        // ⌥↓ still cover between them. `performKeyEquivalent` also consumes
        // this chord so an Editor-menu key equivalent cannot apply it twice.
        if modifiers == [.option, .shift], event.keyCode == 125 || event.keyCode == 126 {
            duplicateLines(below: event.keyCode == 125, event: event)
            return
        }
        guard session != nil else {
            let plain = event.modifierFlags.intersection([.command, .option, .control]).isEmpty
            // TeXpand (PLAN §9.5): a capture takes Tab before snippet stops,
            // the caret fix and indentation; Esc ends a capture first.
            if plain, event.keyCode == 48, !event.modifierFlags.contains(.shift), texpand.tab() { return }
            if plain, event.keyCode == 53, texpand.escape() { return }
            if plain, event.keyCode == 48, isSnippetActive { // Tab / ⇧Tab between snippet placeholders
                moveSnippetStop(by: event.modifierFlags.contains(.shift) ? -1 : 1)
                return
            }
            if plain, event.keyCode == 53, isSnippetActive || isSignatureHelpVisible { // Esc leaves the snippet / closes the help
                endSnippet()
                hideSignatureHelp()
                return
            }
            // Esc takes the caret-fix hint down (and with it Tab's claim on the
            // key) before Esc's other meaning, opening the completion list.
            if plain, event.keyCode == 53, caretFixVisible() {
                dismissCaretFix()
                return
            }
            // Esc opens the list (AppKit's own `cancelOperation:` → `complete:`
            // binding is not reliable outside a key window, so it is explicit).
            if event.keyCode == 53, plain {
                requestCompletion()
            } else {
                // A typed character arms the automatic open (`textChanged`);
                // everything else (deletion, navigation, Return) does not.
                // Vim normal/visual mode never arms it: those modes consume
                // every key `Key.init` accepts, so what still reaches here
                // (arrows, ⌃-chords Vim declined) is never inserted text.
                typingKey = Self.typesACharacter(event) && (!vimActive || vim.mode == .insert)
                super.keyDown(with: event)
                typingKey = false
            }
            return
        }
        if event.modifierFlags.contains(.command) {
            // Shortcuts (⌘Z, ⌘A, …) act on the editor, never on the list.
            scheduler.cancel()
            close(.caretMoved)
            super.keyDown(with: event)
            return
        }
        // A session with nothing selected must not swallow keys — least of all
        // Return and Tab, which the editor owns. Close it and pass the event on.
        guard session?.selected != nil else {
            close(.noCandidates)
            super.keyDown(with: event)
            return
        }
        switch event.keyCode {
        case 125: moveSelection(by: 1) // ↓
        case 126: moveSelection(by: -1) // ↑
        case 48 where event.modifierFlags.contains(.shift): moveSelection(by: -1) // ⇧Tab, like ↑
        case 121: moveSelection(byPages: 1) // Page Down: a screenful of rows, stopping at the last
        case 116: moveSelection(byPages: -1) // Page Up: a screenful up, stopping at the first
        case 115: selectCompletion(at: 0) // Home: the first row
        case 119: selectCompletion(at: (session?.items.count ?? 1) - 1) // End: the last row
        case 48, 36, 76: acceptSelectedCompletion() // Tab, Return, Enter
        case 53: scheduler.cancel(); close(.escape) // Esc
        case 123, 124: // ←, → leave the token
            close(.caretMoved)
            super.keyDown(with: event)
        default:
            // Ordinary typing (and Delete) narrows or widens the list: the
            // keystroke goes to the editor unchanged and a fresh scan is queued.
            typingThroughSession = true
            super.keyDown(with: event)
            typingThroughSession = false
            if session != nil {
                if texpandEditor?.isCapturing == true { close(.textChanged) } else { requestCompletion() }
            }
        }
    }

    override func setSelectedRanges(_ ranges: [NSValue], affinity: NSSelectionAffinity, stillSelecting stillSelectingFlag: Bool) {
        super.setSelectedRanges(ranges, affinity: affinity, stillSelecting: stillSelectingFlag)
        if vimActive, !stillSelectingFlag { vim.selectionDidChange(selectedRange()) } // a mouse selection enters visual mode
        guard !typingThroughSession, !applyingCompletion else { return }
        let caret = selectedRange()
        if isSnippetActive, (caret.length != 0 && !isSelectedPlaceholder(caret)) || caret.location < snippetStart || caret.location > (snippetStops.last ?? 0) { endSnippet() }
        if !stillSelectingFlag { texpandEditor?.selectionChanged() }
        if isSignatureHelpVisible { refreshSignatureHelp(open: false) }
        if !typingKey {
            // Moving the caret (click, arrow, Find) abandons a pending open and
            // spends Esc's dismissal: the list may open again where the caret is.
            cancelAutomaticCompletion()
            escapeSuppressedTokenStart = nil
        }
        guard let last = lastCaret, caret != last else { return }
        lastCaret = caret
        scheduler.cancel()
        if session != nil { close(.caretMoved) }
    }

    override func didChangeText() {
        super.didChangeText()
        textChanged()
        signatureHelpAfterTextChange()
        texpandEditor?.applyPendingCommit() // an instant atom, ligature or auto fraction the keystroke completed
        editTailDidChange() // EditorEditTail.swift: the text below the paragraph is redrawn only if it changed
    }

    /// TeXpand's auto-preamble (M6): `\usepackage` lines at `location`. The
    /// caller groups it with the expansion's undo step.
    func insertTeXpandPreamble(_ text: String, at location: Int) {
        let range = NSRange(location: location, length: 0)
        guard shouldChangeText(in: range, replacementString: text) else { return }
        textStorage?.replaceCharacters(in: range, with: text)
        didChangeText()
    }

    /// TeXpand's inline commit (instant atoms, ligatures): replace `range`
    /// as its own undo step and keep the caret where it was, shifted.
    func replaceTeXpandText(_ range: NSRange, with text: String, actionName: String) {
        let caret = selectedRange()
        breakUndoCoalescing()
        guard shouldChangeText(in: range, replacementString: text) else { return }
        textStorage?.replaceCharacters(in: range, with: text)
        didChangeText()
        undoManager?.setActionName(actionName)
        let delta = (text as NSString).length - range.length
        let location = caret.location >= NSMaxRange(range) ? caret.location + delta : min(caret.location, range.location + (text as NSString).length)
        setSelectedRange(NSRange(location: location, length: 0))
        breakUndoCoalescing()
    }

    /// A `{` or `[` just typed after a command name opens the help; any other
    /// change updates or closes a visible panel (`}` typed: the caret leaves
    /// the argument).
    private func signatureHelpAfterTextChange() {
        guard !applyingCompletion else { return }
        let caret = selectedRange()
        var justOpened = false
        if caret.length == 0, caret.location >= 1, let storage = textStorage, caret.location <= storage.length {
            let c = (storage.string as NSString).character(at: caret.location - 1)
            justOpened = c == 0x7B || c == 0x5B
        }
        if justOpened || isSignatureHelpVisible { refreshSignatureHelp(open: justOpened && EditorPreferences.shared.completionPopup) }
    }

    // MARK: VoiceOver rotor (EditorRotor.swift)

    /// The diagnostic marks the owner draws over this view, asked on the main
    /// thread when the Diagnostics rotor is searched or the caret's custom
    /// content is read (`SourceEditorView` wires its painter). A bare text
    /// view has none.
    var diagnosticMarks: () -> [EditorDiagnostics.Mark] = { [] }

    /// Headings/environments/diagnostics rotor search over this view's text
    /// and marks; created on first use so views that never reach VoiceOver
    /// pay nothing.
    private(set) lazy var rotorSearch = EditorRotorSearch(textView: self, marks: { [weak self] in self?.diagnosticMarks() ?? [] })

    override func accessibilityCustomRotors() -> [NSAccessibilityCustomRotor] {
        rotorSearch.rotors + super.accessibilityCustomRotors()
    }

    /// Programmatic replacement (`string =`, the owner's `replaceCharacters`)
    /// does not call `didChangeText`; the storage notification covers it.
    private func observeStorageIfNeeded() {
        guard storageObserver == nil, let storage = textStorage else { return }
        storageObserver = NotificationCenter.default.addObserver(forName: NSTextStorage.didProcessEditingNotification,
                                                                 object: storage, queue: nil) { [weak self] note in
            guard let storage = note.object as? NSTextStorage, storage.editedMask.contains(.editedCharacters) else { return }
            self?.textChanged()
        }
    }

    private func textChanged() {
        guard !typingThroughSession, !applyingCompletion else { return }
        scheduler.cancel()
        if session != nil { close(.textChanged) }
        // Typing opens the list on its own; a programmatic replacement (a
        // document switch, the owner's paste) only cancels a pending open.
        if typingKey { scheduleAutomaticCompletion() } else { cancelAutomaticCompletion() }
    }

    override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok, session != nil { scheduler.cancel(); close(.resignedFirstResponder) }
        if ok { cancelAutomaticCompletion(); hideSignatureHelp(); texpandEditor?.focusLost() }
        return ok
    }
}

/// The installed font families `\setmainfont{` completes with, as the
/// new engine's own catalog sees them (`flashtex-host-unicode
/// --list-fonts`, the catalog Unicode mode's `\setmainfont{…}` and
/// `[fonts]` resolve against, crates/flashtex-xetex
/// `FontCatalog::family_names`; app-parity row A9), so what the list offers
/// is what the compile finds. AppKit's font panel would list Core Text's
/// view of the machine instead, which differs for `FLASHTEX_FONT_DIRS` and
/// a bundle's fonts. Listed once per launch by the completion job, off-main,
/// the first time the caret is in a font argument; nil or a missing binary
/// offers nothing.
enum InstalledFonts {
    /// The program that lists the families: Unicode mode's host.
    @MainActor static func lister() -> URL? {
        EngineV3.locateHost(mode: .unicode)
    }

    private static let lock = NSLock()
    nonisolated(unsafe) private static var cached: (URL, [String])?
    nonisolated(unsafe) private static var cachedMath: (URL, [String])?

    nonisolated static func families(tool: URL?) -> [String] {
        guard let tool else { return [] }
        lock.lock(); defer { lock.unlock() }
        if let (url, names) = cached, url == tool { return names }
        let names = list(tool: tool, flag: "--list-fonts")
        cached = (tool, names)
        return names
    }

    /// The families with a face carrying an OpenType `MATH` table
    /// (`--list-math-fonts`): what the Fonts sheet's Math row offers
    /// (ProjectFonts.swift). Same caching as `families`.
    nonisolated static func mathFamilies(tool: URL?) -> [String] {
        guard let tool else { return [] }
        lock.lock(); defer { lock.unlock() }
        if let (url, names) = cachedMath, url == tool { return names }
        let names = list(tool: tool, flag: "--list-math-fonts")
        cachedMath = (tool, names)
        return names
    }

    /// Runs the tool with a bounded wait; an unresponsive or failing tool
    /// yields an empty list (and is retried next time).
    private nonisolated static func list(tool: URL, flag: String, timeout: TimeInterval = 10) -> [String] {
        let p = Process()
        p.executableURL = tool
        p.arguments = [flag]
        let stdout = Pipe()
        p.standardOutput = stdout
        p.standardError = FileHandle.nullDevice
        // The drain publishes under a lock: the bounded waits below can
        // expire while it is still reading.
        let drained = Drained()
        let group = DispatchGroup()
        group.enter(); DispatchQueue.global().async { drained.put(stdout.fileHandleForReading.readDataToEndOfFile()); group.leave() }
        do { try p.run() } catch { return [] }
        let waiter = DispatchGroup()
        waiter.enter(); DispatchQueue.global().async { p.waitUntilExit(); waiter.leave() }
        if waiter.wait(timeout: .now() + timeout) == .timedOut { p.terminate() }
        if group.wait(timeout: .now() + 5) == .timedOut, p.isRunning { kill(p.processIdentifier, SIGKILL) }
        guard !p.isRunning, p.terminationStatus == 0 else { return [] }
        return String(decoding: drained.read(), as: UTF8.self).split(separator: "\n").map(String.init).filter { !$0.isEmpty }
    }

    private final class Drained: @unchecked Sendable {
        private let lock = NSLock()
        private var data = Data()
        func put(_ d: Data) { lock.lock(); data = d; lock.unlock() }
        func read() -> Data { lock.lock(); defer { lock.unlock() }; return data }
    }
}
