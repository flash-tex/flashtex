import Foundation

/// The keyboard workflow as data: every app action a screen-reader user can
/// reach, its shortcut(s) exactly as the README table spells them, the menu it
/// lives in, and a discoverable description. The UI can render this as an
/// "Accessibility help" list; the test target checks it against the README.
public enum AccessibilityCommand: String, CaseIterable, Equatable {
    case editorPreferences, checkForUpdates
    case openLaTeXFile, newProject, newWindow, newFile, renameFile, moveFile, projectFonts, save, saveAs, close, showInFinder
    case compile, stopCompile
    case exportPDF, exportAccessiblePDF, exportWebPage, printDocument, printSource, compareWith, versionHistory, checkBeforeSubmitting, packageForSubmission
    case pinInsertionPoint, openCaptureProposal, submitSampleCapture, convertCapture, nearbyCompanion
    case restoreDiscardedBuffer
    case undo
    case commandPalette, toggleProject, toggleOutline, togglePreview, toggleProblems, toggleCaptures, present
    case zoomIn, zoomOut, actualSize, fitWidth, fitPage, toggleDarkPreview, increaseEditorFontSize, decreaseEditorFontSize, resetEditorFontSize
    case texpandCommand
    case completion, completionList, toggleComment, duplicateLine, duplicateLineUp, moveLineUp, moveLineDown, deleteLine, joinLines, sortLinesAscending, sortLinesDescending, trimTrailingWhitespace, reindentLines, reindentDocument, signatureHelp, toggleVimKeybindings
    case fold, unfold, foldAll, unfoldAll
    case nextTab, previousTab
    case goToMatching, nextDiagnostic, previousDiagnostic, nextOccurrence, previousOccurrence, copyDiagnosticsAsText, revealCaretInPreview
    case goToDefinition, goToSymbol, goToLine, goToPage, nextPage, previousPage, selectEnvironment, wrapInEnvironment, changeEnvironment, editTable, renameSymbol, addCitation
    case boldSelection, emphasizeSelection, underlineSelection, wrapInCommand
    case selectPreviewItemSource
    case accessibilityHelp
    case find, findAndReplace, findInProject, findNext, findPrevious, useSelectionForFind, jumpToSelection

    public struct Entry: Equatable {
        public var command: AccessibilityCommand
        public var title: String
        /// Shortcut spellings as in the README ("⌘⇧]", "Esc", "⌃Space", "Click preview text").
        public var shortcuts: [String]
        public var menu: String
        public var description: String
        /// What must be true for the command to be enabled, or nil if always.
        public var requires: String?
        /// The menu item's title exactly as `FlashTeXMacApp`/`NavigationCommands`
        /// wire it (`Button("…")`), or nil for commands that are not menu items
        /// (editor keys, a preview click). The test target reads the shell
        /// source and checks the title and its `keyboardShortcut` agree.
        public var menuItem: String?

        public init(command: AccessibilityCommand, title: String, shortcuts: [String], menu: String,
                    description: String, requires: String? = nil, menuItem: String? = nil) {
            self.command = command; self.title = title; self.shortcuts = shortcuts; self.menu = menu
            self.description = description; self.requires = requires; self.menuItem = menuItem
        }

        /// What the palette and the help window call it: the menu item's own
        /// name, so that one command has one name on screen.
        public var name: String { menuItem ?? title }

        /// One line for a help list: "Next Problem — ⌘' (Navigate): …".
        public var helpLine: String {
            "\(name) — \(shortcuts.joined(separator: " or ")) (\(menu)): \(description)"
                + (requires.map { " Requires \($0)." } ?? "")
        }
    }

    public var entry: Entry {
        switch self {
        case .openLaTeXFile:
            return Entry(command: self, title: "Open LaTeX file", shortcuts: ["⌘O"], menu: "File",
                         description: "Opens a .tex file or a project folder in a window of its own, with its own engine; this window if it holds only the untouched untitled document. A document already open, as a project's entry or as one of its open files, brings its window forward instead of opening twice.",
                         menuItem: "Open LaTeX File…")
        case .newProject:
            return Entry(command: self, title: "New Project", shortcuts: ["⌘⌥N"], menu: "File",
                         description: "Opens the New Project sheet: choose a folder, a project name and a template (Blank article, Article with sections, Report with chapters, Homework sheet); the files are written under <folder>/<name>, main.tex opens as the entry document and its include tree shows in the sidebar. Existing files are never overwritten without confirmation.",
                         menuItem: "New Project…")
        case .newWindow:
            return Entry(command: self, title: "New Document", shortcuts: ["⌘N"], menu: "File",
                         description: "Opens an untitled document in a window of its own. Every window is its own project, with its own editor, preview, Problems and engine; the app reopens the windows that had files at its next launch.",
                         menuItem: "New Document")
        case .newFile:
            return Entry(command: self, title: "New File", shortcuts: ["⌃⌘N"], menu: "File",
                         description: "Opens the New File sheet (also the sidebar's + button and the project row's context menu): a rooted .tex name, subfolders allowed, never above the project root; “Insert \\input at the caret” (on by default while the entry document is active) posts one undoable edit, then the new file opens in a tab.",
                         requires: "a saved entry document (a project root)",
                         menuItem: "New File…")
        case .renameFile:
            return Entry(command: self, title: "Rename file", shortcuts: ["File > Rename…"], menu: "File",
                         description: "Opens the Rename sheet for the active document (also “Rename…” in a project row's context menu): a rooted name, subfolders allowed, never above the project root; the file keeps its extension unless another is typed. References are rewritten as by Move To…: one undoable edit per open document, closed documents of the include tree on disk. Refused for the entry document, with unsaved edits, or onto an existing file.",
                         requires: "a saved entry document (a project root) and an active document that is not the entry",
                         menuItem: "Rename…")
        case .moveFile:
            return Entry(command: self, title: "Move file", shortcuts: ["File > Move To…"], menu: "File",
                         description: "Opens the Move to… sheet for the active document (also “Move to…” in a project row's context menu; dragging a row onto another row moves it into that row's folder, onto the tree's empty space to the project root): a rooted folder, never above the project root; every \\input, \\include, \\includegraphics, \\bibliography, \\addbibresource and \\lstinputlisting that resolved to the file is rewritten — one undoable edit per open document, closed documents of the include tree on disk. Refused for the entry document, with unsaved edits, or onto an existing file.",
                         requires: "a saved entry document (a project root) and an active document that is not the entry",
                         menuItem: "Move To…")
        case .projectFonts:
            return Entry(command: self, title: "Project fonts", shortcuts: ["File > Project > Project Fonts…"], menu: "File",
                         description: "Opens the Project Fonts sheet: the manifest's [fonts] table as four rows — Text, Math, Sans, Mono — each a searchable picker over the installed families the engine's own index finds (the Math row lists the families with an OpenType MATH table), with a sample line in the chosen family and “Class default” first. Apply writes the table into flashtex.toml (created from the template when absent; nothing is written for “Class default” everywhere without a manifest) and the preview recompiles. The document's own \\setmainfont, \\setmathfont, \\setsansfont and \\setmonofont still win.",
                         requires: "a saved entry document (a project root)",
                         menuItem: "Project Fonts…")
        case .save:
            return Entry(command: self, title: "Save", shortcuts: ["⌘S"], menu: "File",
                         description: "Saves the entry document as UTF-8; the editor header says “edited” while unsaved.",
                         menuItem: "Save")
        case .saveAs:
            return Entry(command: self, title: "Save As", shortcuts: ["⌘⇧S"], menu: "File",
                         description: "Saves the entry document under a new name.",
                         menuItem: "Save As…")
        case .close:
            return Entry(command: self, title: "Close", shortcuts: ["⌘W"], menu: "File",
                         description: "Closes the active tab; with only the entry document open, closes the window (asking about unsaved edits). File › Close Window closes the window whatever tabs are open.",
                         menuItem: "Close")
        case .showInFinder:
            return Entry(command: self, title: "Show in Finder", shortcuts: ["⌘⌥R"], menu: "File",
                         description: "Reveals the active document's file in Finder, selected (also “Reveal in Finder” in a sidebar row's context menu; right-click the project tree's empty space for the project folder itself). Nothing happens for a file that is not on disk.",
                         requires: "a saved entry document (a project root)",
                         menuItem: "Show in Finder")
        case .compile:
            return Entry(command: self, title: "Compile now", shortcuts: ["⌘B"], menu: "File",
                         description: "Compiles the current buffers now (and restarts the engine after it stopped); with auto-compile on, edits also compile as they are typed.",
                         requires: "the engine running",
                         menuItem: "Compile")
        case .stopCompile:
            return Entry(command: self, title: "Stop compile", shortcuts: ["⌘."], menu: "File",
                         description: "Ends a compile that runs too long (an endless macro loop, say); the next edit or ⌘B compiles again.",
                         requires: "a compile running",
                         menuItem: "Stop Compile")
        case .exportPDF:
            return Entry(command: self, title: "Export PDF", shortcuts: ["⌘⇧E"], menu: "File",
                         description: "Writes the PDF pdflatex would write for the editor's text, from the engine's export run; the destination is replaced atomically, and a file changed on disk since you chose it is kept.",
                         requires: "the engine ready with pages",
                         menuItem: "Export PDF…")
        case .exportAccessiblePDF:
            return Entry(command: self, title: "Export accessible PDF", shortcuts: ["File > Export > Export Accessible PDF…"], menu: "File",
                         description: "Saves the paper as it is in the editor as a tagged PDF (PDF/UA), which a screen reader can read in order and by headings, and lists what only its author can give: descriptions of the pictures, a title, tables' headings, headings that skip a level. Return on one goes to its line, or its page in the preview; the list is kept for the next. The paper is not changed.",
                         requires: "a saved document",
                         menuItem: "Export Accessible PDF…")
        case .exportWebPage:
            return Entry(command: self, title: "Export as web page or e-book", shortcuts: ["File > Export > Export as Web Page or E-Book…"], menu: "File",
                         description: "Saves the paper as it is in the editor as a file to read on a screen: a web page whose text fits a phone as well as a wide window, an e-book (EPUB), or a web page with the PDF's pages as they are, from which slides can be shown. Each is one file that needs nothing else. The paper is not changed.",
                         requires: "a saved document",
                         menuItem: "Export as Web Page or E-Book…")
        case .printDocument:
            return Entry(command: self, title: "Print", shortcuts: ["⌘P"], menu: "File",
                         description: "Prints the compiled document PDF — the same exact bytes Export PDF… writes — through the system print panel; page size follows the PDF.",
                         requires: "the engine ready with pages",
                         menuItem: "Print…")
        case .present:
            return Entry(command: self, title: "Present", shortcuts: ["⌃⌘P"], menu: "View",
                         description: "Shows the document's PDF as slides on a full screen: the next slide with Space, → or a click, the previous with ←, a number and Return to go to a slide, B for a black screen, Esc to end. On a second display, or with S, the speaker's window shows the current and next slide, the \\note text of the slide and a clock.",
                         requires: "the engine ready with pages",
                         menuItem: "Present")
        case .printSource:
            return Entry(command: self, title: "Print Source", shortcuts: ["File > Print Source…"], menu: "File",
                         description: "Prints the editor text with line numbers in a monospaced font from a copy of the buffer, so the live editor layout is untouched.",
                         requires: "an open document",
                         menuItem: "Print Source…")
        case .compareWith:
            return Entry(command: self, title: "Compare with an earlier version", shortcuts: ["File > Compare With…"], menu: "File",
                         description: "Compares the document as it is in the editor, unsaved changes included, with the last commit, another commit that touched the project, or another file or folder: the changes are listed (added, removed, changed; renumbered and moved apart) beside the PDF with them marked, a click scrolls to one, and Save Marked PDF… keeps the PDF. Nothing in the project is written.",
                         requires: "a saved document",
                         menuItem: "Compare With…")
        case .versionHistory:
            return Entry(command: self, title: "Version history of this file", shortcuts: ["File > Version History…"], menu: "File",
                         description: "Lists the active file's earlier saved texts by day, kept on this Mac each time it is opened or saved, and shows line by line what the editor's text changed of the chosen one. Restore This Version puts it back as one undoable edit.",
                         requires: "a saved document",
                         menuItem: "Version History…")
        case .checkBeforeSubmitting:
            return Entry(command: self, title: "Check before submitting", shortcuts: ["File > Check Before Submitting…"], menu: "File",
                         description: "Typesets the paper as it is in the editor and lists what TeX does not say: words written twice, notes and filler left in, figures and tables the text never refers to, labels before their caption, fonts that are not embedded, Type 3 fonts and pictures with too few pixels, with undefined references and lines that stick out. Return on one goes to its line, or its page in the preview; the list is kept for the next. Nothing is written.",
                         requires: "a saved document",
                         menuItem: "Check Before Submitting…")
        case .packageForSubmission:
            return Entry(command: self, title: "Package for submission", shortcuts: ["File > Export > Package for Submission…"], menu: "File",
                         description: "Saves the paper's source as a ZIP or .tar.gz for arXiv or a journal: the files the paper reads as it is in the editor, the bibliography bibtex made and styles from your own TeX tree, without the comments if you like. The archive is typeset by itself first and saved only if it gives the same pages; the sheet then lists what went in, what was left out and anything to know before submitting.",
                         requires: "a saved document",
                         menuItem: "Package for Submission…")
        case .pinInsertionPoint:
            return Entry(command: self, title: "Pin insertion point", shortcuts: ["⌘⌥P"], menu: "File",
                         description: "Captures from your iPad or iPhone go where the caret is now, wherever you move it later; the capture bar says where.",
                         menuItem: "Pin Insertion Point")
        case .openCaptureProposal:
            return Entry(command: self, title: "Open capture proposal", shortcuts: ["File > Captures > Open Capture Proposal…"], menu: "File",
                         description: "Opens a saved capture so you can review its LaTeX; Return in the sheet inserts it, as one edit you can undo.",
                         menuItem: "Open Capture Proposal…")
        case .toggleCaptures:
            return Entry(command: self, title: "Toggle Captures inspector", shortcuts: ["⌘⇧I"], menu: "View",
                         description: "Shows or hides the Captures panel: each drawing or photo your iPad or iPhone sent, its LaTeX, and buttons to insert, edit or reject it. Opening it does not make this Mac visible on the network: Turn On in the panel does.",
                         menuItem: "Toggle Captures")
        case .submitSampleCapture:
            return Entry(command: self, title: "Submit sample capture", shortcuts: ["⌘⇧U"], menu: "File",
                         description: "Sends a PNG or JPEG you choose, as if it came from your iPad, to try the conversion to LaTeX.",
                         requires: "image conversion on (File > Captures > Turn On Conversion)",
                         menuItem: "Submit Sample Capture…")
        case .convertCapture:
            return Entry(command: self, title: "Convert capture", shortcuts: ["⌘⌥G"], menu: "File",
                         description: "Converts the latest capture to LaTeX and opens it for review.",
                         requires: "a received capture",
                         menuItem: "Convert Capture")
        case .nearbyCompanion:
            return Entry(command: self, title: "Nearby Companion", shortcuts: ["⌘⇧N"], menu: "File",
                         description: "Opens the window where you pair an iPad or iPhone with this Mac: turn on nearby connections, show a pairing code (or its QR image), and choose what each paired device may do. Return shows or resumes a code; Esc cancels it.",
                         menuItem: "Nearby Companion…")
        case .undo:
            return Entry(command: self, title: "Undo", shortcuts: ["⌘Z"], menu: "Edit",
                         description: "Undoes the last edit, including an approved capture insertion.")
        case .commandPalette:
            return Entry(command: self, title: "Command palette", shortcuts: ["⌘⇧P"], menu: "View",
                         description: "Opens the palette: scope tabs for Files, Sections, Labels, Citations and every command in this table with its menu and shortcut; type to filter, Tab cycles scopes, ↑/↓ choose, Return opens or runs, Esc closes. Editor keys and the preview click are listed as hints only.",
                         menuItem: "Command Palette…")
        case .toggleProject:
            return Entry(command: self, title: "Toggle Project tree", shortcuts: ["View > Toggle Project"], menu: "View",
                         description: "Shows or hides the project tree in the sidebar, as the rail's Project button does.",
                         menuItem: "Toggle Project")
        case .toggleOutline:
            return Entry(command: self, title: "Toggle Outline", shortcuts: ["View > Toggle Outline"], menu: "View",
                         description: "Shows or hides the outline of the active document in the sidebar, as the rail's Outline button does.",
                         menuItem: "Toggle Outline")
        case .togglePreview:
            return Entry(command: self, title: "Toggle Preview", shortcuts: ["View > Toggle Preview"], menu: "View",
                         description: "Shows or hides the preview; the editor takes its width. In a window too narrow for both, the two change places.",
                         menuItem: "Toggle Preview")
        case .toggleProblems:
            return Entry(command: self, title: "Toggle Problems panel", shortcuts: ["⌘⇧M"], menu: "View",
                         description: "Shows or hides the Problems panel under the editor and preview: the grouped diagnostics list with a severity filter, jump, in-row detail and Fix…; the rail's Problems toggle and the status bar counts open it too.",
                         menuItem: "Toggle Problems")
        case .zoomIn:
            return Entry(command: self, title: "Zoom in preview", shortcuts: ["⌘="], menu: "View",
                         description: "Multiplies preview zoom by 1.25 (up to 4x fit width); pages wider than the pane scroll horizontally. Pinching on the preview and the header's + button do the same.",
                         menuItem: "Zoom In")
        case .zoomOut:
            return Entry(command: self, title: "Zoom out preview", shortcuts: ["⌘-"], menu: "View",
                         description: "Divides preview zoom by 1.25 (down to 0.25x fit width); the header's − button does the same.",
                         menuItem: "Zoom Out")
        case .actualSize:
            return Entry(command: self, title: "Actual size preview", shortcuts: ["⌘0"], menu: "View",
                         description: "Sets one PDF point to one screen point (100 %) when the 0.25x…4x zoom bounds permit it.",
                         menuItem: "Actual Size")
        case .fitWidth:
            return Entry(command: self, title: "Fit width preview", shortcuts: ["⌘9"], menu: "View",
                         description: "Resets the preview zoom to 1x so the widest page fits the pane width (the default); a double-click beside the text on a page does the same.",
                         menuItem: "Fit Width")
        case .fitPage:
            return Entry(command: self, title: "Fit page preview", shortcuts: ["⌘⇧9"], menu: "View",
                         description: "Zooms so the tallest page's full height fits the pane (within the 0.25x…4x bounds); also in the preview header on hover.",
                         menuItem: "Fit Page")
        case .toggleDarkPreview:
            return Entry(command: self, title: "Toggle dark preview", shortcuts: ["View > Toggle Dark Preview"], menu: "View",
                         description: "Draws the preview pages dark or light; pictures keep their colours and exports are unaffected.",
                         menuItem: "Toggle Dark Preview")
        case .increaseEditorFontSize:
            return Entry(command: self, title: "Increase editor font size", shortcuts: ["⌘⌥="], menu: "View",
                         description: "Grows the editor font by 1 pt (up to 36 pt); the gutter and highlighting follow. The size is the Settings font-size preference, so it persists. Pinching over the editor does the same.",
                         menuItem: "Increase Editor Font Size")
        case .decreaseEditorFontSize:
            return Entry(command: self, title: "Decrease editor font size", shortcuts: ["⌘⌥-"], menu: "View",
                         description: "Shrinks the editor font by 1 pt (down to 8 pt); the gutter and highlighting follow and the preference persists.",
                         menuItem: "Decrease Editor Font Size")
        case .resetEditorFontSize:
            return Entry(command: self, title: "Reset editor font size", shortcuts: ["⌘⌥0"], menu: "View",
                         description: "Restores the editor font to the default 13 pt (the Settings font-size preference).",
                         menuItem: "Reset Editor Font Size")
        case .completion:
            return Entry(command: self, title: "Completion Popup", shortcuts: ["Esc", "⌃Space"], menu: "Editor",
                         description: "Lists supported commands, \\end{…} for open environments, labels, citation keys and document words for the token at the caret; the list never takes the keyboard from the editor.")
        case .completionList:
            return Entry(command: self, title: "Completion List Keys", shortcuts: ["↑", "↓", "Tab", "⇧Tab", "Page Up", "Page Down", "Home", "End", "Return"], menu: "Editor",
                         description: "While the completion list is open: ↑/↓ choose the candidate (⇧Tab also moves up; wrapping; VoiceOver announces “n of m: candidate, kind, origin”), Page Up/Page Down move by a screenful of rows and Home/End go to the first/last row (never wrapping), Tab, Return or Enter inserts it over the typed token, Esc closes without inserting; typing narrows the list and any other caret move closes it.",
                         requires: "an open completion list")
        case .signatureHelp:
            return Entry(command: self, title: "Signature Help", shortcuts: ["⌘⇧Space"], menu: "Editor",
                         description: "Shows the signature of the command whose argument the caret is in; also opens on `{`/`[` typed after a command name. `}`, Esc, or leaving the argument closes it.")
        case .toggleVimKeybindings:
            return Entry(command: self, title: "Toggle Vim keybindings", shortcuts: ["⌃⌘V"], menu: "View",
                         description: "Switches the source editor's modal Vim emulation (normal/insert/visual modes, motions, operators, text objects, registers, marks, `/` search and `:` commands) on or off; the same as the Settings switch. A Vim status line at the bottom of the editor pane shows -- NORMAL -- / -- INSERT -- / -- VISUAL -- and the `:` command line.",
                         menuItem: "Toggle Vim Keybindings")
        case .toggleComment:
            return Entry(command: self, title: "Toggle Comment", shortcuts: ["⌘/"], menu: "Editor",
                         description: "Toggles a `% ` line comment on every line the selection touches: all commented lines are uncommented, otherwise the non-blank lines are commented; one undo step.")
        case .duplicateLine:
            return Entry(command: self, title: "Duplicate Line", shortcuts: ["⌥⇧↓"], menu: "Editor",
                         description: "Copies the line the caret is on — or every line the selection touches — below itself, leaving the caret or selection on the copy so the key repeats; one undo step. The Overleaf shortcut; ⇧⌘D remains Go to Matching.",
                         menuItem: "Duplicate Line")
        case .duplicateLineUp:
            return Entry(command: self, title: "Duplicate Line Up", shortcuts: ["⌥⇧↑"], menu: "Editor",
                         description: "Copies the line the caret is on — or every line the selection touches — above itself, leaving the caret or selection on the copy so the key repeats; one undo step.",
                         menuItem: "Duplicate Line Up")
        case .moveLineUp:
            return Entry(command: self, title: "Move Line Up", shortcuts: ["⌘⌥↑"], menu: "Editor",
                         description: "Moves every full line the selection touches up one line as one undo step, a no-op on the first line. ⌥⌘[ remains Previous Occurrence.",
                         menuItem: "Move Line Up")
        case .moveLineDown:
            return Entry(command: self, title: "Move Line Down", shortcuts: ["⌘⌥↓"], menu: "Editor",
                         description: "Moves every full line the selection touches down one line as one undo step, a no-op on the last line. ⌥⌘] remains Next Occurrence.",
                         menuItem: "Move Line Down")
        case .deleteLine:
            return Entry(command: self, title: "Delete Line", shortcuts: ["⌃⌘K"], menu: "Editor",
                         description: "Deletes every full line the selection touches as one undo step.",
                         menuItem: "Delete Line")
        case .joinLines:
            return Entry(command: self, title: "Join Lines", shortcuts: ["⌃J"], menu: "Editor",
                         description: "Joins the selection's lines, or the caret's line with the next, with a single space. Every non-last line is right-trimmed and a trailing % is dropped only when it ends that line; every line after the first is left-trimmed.",
                         menuItem: "Join Lines")
        case .sortLinesAscending:
            return Entry(command: self, title: "Sort Lines Ascending", shortcuts: ["Editor > Sort Lines Ascending"], menu: "Editor",
                         description: "Sorts the full lines the selection touches ascending with a stable, locale-aware compare, as one undo step.",
                         menuItem: "Sort Lines Ascending")
        case .sortLinesDescending:
            return Entry(command: self, title: "Sort Lines Descending", shortcuts: ["Editor > Sort Lines Descending"], menu: "Editor",
                         description: "Sorts the full lines the selection touches descending with a stable, locale-aware compare, as one undo step.",
                         menuItem: "Sort Lines Descending")
        case .trimTrailingWhitespace:
            return Entry(command: self, title: "Trim Trailing Whitespace", shortcuts: ["Editor > Trim Trailing Whitespace"], menu: "Editor",
                         description: "Removes trailing spaces and tabs from every line of the document, leaving verbatim bodies and a line that is only \\\\ plus spaces unchanged.",
                         menuItem: "Trim Trailing Whitespace")
        case .reindentLines:
            return Entry(command: self, title: "Re-indent Lines", shortcuts: ["⌃I"], menu: "Edit",
                         description: "Reindents the selected lines, or the caret's line when nothing is selected, with LaTeX-aware rules (environments, braces, verbatim bodies, the document exception) as one undo step. ⌃I is Xcode's re-indent and is not Tab; Vim does not bind it. ⌘⇧I remains Toggle Captures.",
                         menuItem: "Re-indent Lines")
        case .reindentDocument:
            return Entry(command: self, title: "Re-indent Document", shortcuts: ["Edit > Re-indent Document"], menu: "Edit",
                         description: "Applies the same LaTeX-aware reindent rules as Re-indent Lines to the whole buffer as one undo step.",
                         menuItem: "Re-indent Document")
        case .fold:
            return Entry(command: self, title: "Fold", shortcuts: ["⌘⌥←"], menu: "Editor",
                         description: "Folds the innermost \\begin{…}…\\end{…} environment or sectioning block at the caret: the first line stays visible with an inline … placeholder; the hidden characters stay in the buffer.",
                         menuItem: "Fold")
        case .unfold:
            return Entry(command: self, title: "Unfold", shortcuts: ["⌘⌥→"], menu: "Editor",
                         description: "Unfolds the innermost folded region at the caret.",
                         menuItem: "Unfold")
        case .foldAll:
            return Entry(command: self, title: "Fold All", shortcuts: ["⌘⌥⇧←"], menu: "Editor",
                         description: "Folds every foldable environment and sectioning block in the buffer.",
                         menuItem: "Fold All")
        case .unfoldAll:
            return Entry(command: self, title: "Unfold All", shortcuts: ["⌘⌥⇧→"], menu: "Editor",
                         description: "Unfolds every folded region in the buffer.",
                         menuItem: "Unfold All")
        case .goToMatching:
            return Entry(command: self, title: "Go to matching", shortcuts: ["⌘⇧D"], menu: "Navigate",
                         description: "Goes to the matching \\begin/\\end or \\label/\\ref for the command under the caret; misses are explained in the footer.",
                         menuItem: "Go to Matching \\begin/\\end or \\label/\\ref")
        case .goToDefinition:
            return Entry(command: self, title: "Go to definition", shortcuts: ["⌃⌘J"], menu: "Navigate",
                         description: "Goes to the \\newcommand/\\def/\\DeclareMathOperator/\\newenvironment definition of the command or environment under the caret (in any open document; ⌘-click does the same); on a citation key, its .bib entry; labels and files keep their Go to Matching routes.",
                         menuItem: "Go to Definition")
        case .goToSymbol:
            return Entry(command: self, title: "Go to symbol", shortcuts: ["⌘⇧T"], menu: "Navigate",
                         description: "Opens the symbol picker: fuzzy search over every heading, environment and label of the project (the open documents and the files they include); ↑/↓ choose, Return goes there, Esc closes.",
                         menuItem: "Go to Symbol…")
        case .goToLine:
            return Entry(command: self, title: "Go to line", shortcuts: ["⌘L"], menu: "Navigate",
                         description: "Opens a field for a 1-based line, line:column, or +N/−N relative to the caret; out-of-range numbers clamp, invalid text shows an inline hint. Return puts the caret there and centres it, Esc cancels. Typing :42 in the Commands list jumps directly.",
                         menuItem: "Go to Line…")
        case .goToPage:
            return Entry(command: self, title: "Go to page", shortcuts: ["⌘⌥L"], menu: "Navigate",
                         description: "Turns the page count in the status bar into a field: type a page number, or a front-matter number such as xii, and Return puts that page at the top of the preview; Esc closes it. The caret stays where it is.",
                         requires: "a preview showing the document",
                         menuItem: "Go to Page…")
        case .nextPage:
            return Entry(command: self, title: "Next page", shortcuts: ["Navigate > Next Page"], menu: "Navigate",
                         description: "Puts the next page at the top of the preview, as Page Down does while the preview has the keyboard.",
                         requires: "a preview showing the document",
                         menuItem: "Next Page")
        case .previousPage:
            return Entry(command: self, title: "Previous page", shortcuts: ["Navigate > Previous Page"], menu: "Navigate",
                         description: "Puts the top of this page, then the previous page, at the top of the preview, as Page Up does while the preview has the keyboard.",
                         requires: "a preview showing the document",
                         menuItem: "Previous Page")
        case .selectEnvironment:
            return Entry(command: self, title: "Select environment", shortcuts: ["⌘⇧A"], menu: "Navigate",
                         description: "Selects the innermost \\begin{X}…\\end{X} around the caret (nesting and unbalanced text tolerated); again selects the enclosing one. The caret on a \\begin or \\end also highlights its partner like a bracket.",
                         menuItem: "Select Environment")
        case .wrapInEnvironment:
            return Entry(command: self, title: "Wrap selection in environment", shortcuts: ["⌘⇧W"], menu: "Navigate",
                         description: "Asks for an environment name (suggestions: common ones, then those the document uses) and wraps the selection in \\begin{X}…\\end{X} — whole lines as an indented block, otherwise inline — as one undoable edit with the caret at the body.",
                         menuItem: "Wrap Selection in Environment…")
        case .boldSelection:
            return Entry(command: self, title: "Bold selection", shortcuts: ["⌘⇧B"], menu: "Edit",
                         description: "Wraps the selection in \\textbf{…} (\\mathbf{…} when the caret is in math mode) as one undoable edit, the caret after the closing brace; with nothing selected the caret lands between the braces and the } is typed over. ⌘B is Compile.",
                         menuItem: "Bold")
        case .emphasizeSelection:
            return Entry(command: self, title: "Emphasize selection", shortcuts: ["⌘I"], menu: "Edit",
                         description: "Wraps the selection in \\emph{…} (\\mathit{…} when the caret is in math mode) as one undoable edit, the caret after the closing brace; with nothing selected the caret lands between the braces.",
                         menuItem: "Emphasize")
        case .underlineSelection:
            return Entry(command: self, title: "Underline selection", shortcuts: ["⌘U"], menu: "Edit",
                         description: "Wraps the selection in \\underline{…} as one undoable edit, the caret after the closing brace; with nothing selected the caret lands between the braces.",
                         menuItem: "Underline")
        case .wrapInCommand:
            return Entry(command: self, title: "Wrap selection in command", shortcuts: ["⌘⌥W"], menu: "Edit",
                         description: "Asks for a command name (suggestions: common text and math commands, then the macros the document defines) and wraps the selection in \\name{…} as one undoable edit; the caret lands after the closing brace, or between the braces when nothing was selected.",
                         menuItem: "Wrap Selection in Command…")
        case .changeEnvironment:
            return Entry(command: self, title: "Change environment", shortcuts: ["⌃⌘E"], menu: "Editor",
                         description: "Opens a field prefilled with the innermost environment name around the caret; Return rewrites both the \\begin{name} and matching \\end{name} as one undoable edit, preserving a trailing star, optional arguments and any following arguments. Typing inside either name updates the partner live. Refused (beep and VoiceOver) in a verbatim body or when the pair is unbalanced.",
                         menuItem: "Change Environment…")
        case .editTable:
            return Entry(command: self, title: "Edit table", shortcuts: ["⌃⌘B"], menu: "Editor",
                         description: "Inside a tabular, tabular*, tabularx, tabulary, array or longtable, opens it as a grid: edit cells (Tab, Shift-Tab, Return and the up and down arrows move between cells), add, delete and move rows and columns, set a column's alignment, toggle the rule above or below a row, and paste tab- or comma-separated text. Text the grid does not understand (comments, \\multirow, \\rowcolor, \\cline, \\\\[2pt]) is kept as written. Apply is one undoable edit that changes only what you changed. Elsewhere it inserts a new table of the size you choose. Refused in a read-only file and for a Live Share viewer.",
                         menuItem: "Edit Table…")
        case .texpandCommand:
            return Entry(command: self, title: "Expand abbreviation or edit structure", shortcuts: ["⌃⌘T"], menu: "Editor",
                         description: "Inside a matrix, tabular, cases or align environment, toggles TeXpand's grid editor over it; elsewhere opens the abbreviation prompt at the caret (type enum3 or fig>img+cap and press Return). With a selection the prompt wraps it; a bare * makes one item per selected line. Needs TeXpand on in Settings › Abbreviations.",
                         menuItem: "Expand Abbreviation or Edit Structure…")
        case .renameSymbol:
            return Entry(command: self, title: "Rename symbol", shortcuts: ["⌘⇧R"], menu: "Navigate",
                         description: "Renames the \\label key (every \\ref/\\eqref/\\pageref/\\autoref/\\cref use) or the user command (every \\foo, word-boundary aware, comments and verbatim skipped) under the caret across the open documents: Plan shows the per-file counts, Apply is one undoable edit per document. On a citation key (any \\cite-family command, \\nocite, a \\bibitem or a .bib entry) it renames the entry and every use across the project's files, refusing a key that exists or that BibTeX does not allow.",
                         menuItem: "Rename Symbol…")
        case .addCitation:
            return Entry(command: self, title: "Add citation", shortcuts: ["⌃⌘C"], menu: "Editor",
                         description: "Opens the Add Citation sheet, prefilled from the clipboard when it holds a DOI, an arXiv identifier or link, or a BibTeX entry (ordinary Paste is unchanged). Look Up (Return) sends only the identifier over HTTPS to doi.org or export.arxiv.org (a pasted BibTeX entry is read locally) and shows the cleaned entry with an editable key and the .bib it goes to; Add (Return) appends it to that file and puts \\cite{key} at the caret, or just the key when the caret is inside a cite command's braces. A work the project already has (same DOI or arXiv id) is cited with its existing key instead.",
                         menuItem: "Add Citation…")
        case .nextTab:
            return Entry(command: self, title: "Next tab", shortcuts: ["⌘⇧]"], menu: "Navigate",
                         description: "Shows the next open document in the tab bar, the first after the last.",
                         menuItem: "Next Tab")
        case .previousTab:
            return Entry(command: self, title: "Previous tab", shortcuts: ["⌘⇧["], menu: "Navigate",
                         description: "Shows the previous open document in the tab bar, the last before the first.",
                         menuItem: "Previous Tab")
        case .nextDiagnostic:
            return Entry(command: self, title: "Next problem", shortcuts: ["⌘'"], menu: "Navigate",
                         description: "Goes to the next problem of the project in the Problems panel's order (wrapping), selects its row and says which of how many it is; problems without a place in the source are passed over.",
                         requires: "a compile result",
                         menuItem: "Next Problem")
        case .previousDiagnostic:
            return Entry(command: self, title: "Previous problem", shortcuts: ["⌘⇧'"], menu: "Navigate",
                         description: "Goes to the previous problem of the project in the Problems panel's order (wrapping).",
                         requires: "a compile result",
                         menuItem: "Previous Problem")
        case .nextOccurrence:
            return Entry(command: self, title: "Next occurrence", shortcuts: ["⌘⌥]"], menu: "Navigate",
                         description: "Steps to the next place of the diagnostics panel's selected group (else the group under the current diagnostic), wrapping within the group; the row then reads “k of n”.",
                         requires: "the diagnostics panel (a result with diagnostics)",
                         menuItem: "Next Occurrence")
        case .previousOccurrence:
            return Entry(command: self, title: "Previous occurrence", shortcuts: ["⌘⌥["], menu: "Navigate",
                         description: "Steps to the previous place of the selected group, wrapping within the group.",
                         requires: "the diagnostics panel (a result with diagnostics)",
                         menuItem: "Previous Occurrence")
        case .copyDiagnosticsAsText:
            return Entry(command: self, title: "Copy diagnostics as text", shortcuts: ["⌘⌥C"], menu: "Edit",
                         description: "Copies the selected diagnostics row as “path:line: error/warning: message” lines (every place of a grouped row; all diagnostics when nothing is selected); ⌘C does the same while the list has the keyboard.",
                         requires: "the diagnostics panel (a result with diagnostics)",
                         menuItem: "Copy Diagnostics as Text")
        case .revealCaretInPreview:
            return Entry(command: self, title: "Reveal caret in preview", shortcuts: ["⌘⇧J"], menu: "Navigate",
                         description: "Scrolls the preview to the caret's place on the page and flashes it.",
                         requires: "a preview showing the document",
                         menuItem: "Reveal Caret in Preview")
        case .restoreDiscardedBuffer:
            return Entry(command: self, title: "Restore Discarded Buffer", shortcuts: ["Edit > Restore Discarded Buffer"], menu: "Edit",
                         description: "Brings back the unsaved text replaced by a Discard decision when another file was opened; the restored buffer stays unsaved.",
                         requires: "a discarded buffer from this session",
                         menuItem: "Restore Discarded Buffer")
        case .accessibilityHelp:
            return Entry(command: self, title: "Help window", shortcuts: ["Help > FlashTeX Accessibility Help"], menu: "Help",
                         description: "Opens the Accessibility Help window: focus order, what VoiceOver reads in each pane, and every command in this table.",
                         menuItem: "FlashTeX Accessibility Help")
        case .selectPreviewItemSource:
            return Entry(command: self, title: "Go to the Source of a Preview Item", shortcuts: ["Click preview text"], menu: "Preview",
                         description: "Puts the caret at the item's source in the editor; with VoiceOver, use the “Go to source” action on the item.",
                         requires: "a compile result")
        case .editorPreferences:
            return Entry(command: self, title: "Settings", shortcuts: ["⌘,"], menu: "FlashTeX",
                         description: "Opens the editor preferences (the system Settings item): font family and size, wrapping, tab width and indent style, appearance, auto-close braces, completion list, Restore Defaults; Tab walks the controls top to bottom, ⌘W closes and the editor keeps the keyboard.")
        case .checkForUpdates:
            return Entry(command: self, title: "Check for updates", shortcuts: ["FlashTeX > Check for Updates…"], menu: "FlashTeX",
                         description: "Asks GitHub Releases for the newest FlashTeX and shows the installed and available versions with the release notes; Download opens the release page in the browser, Skip This Version silences the background check for that version. Nothing is downloaded or installed by the app. The background check is Settings > Updates (off by default, at most once a day).",
                         menuItem: "Check for Updates…")
        case .find:
            return Entry(command: self, title: "Find", shortcuts: ["⌘F"], menu: "Edit",
                         description: "Opens the source editor's find bar (AppKit's built-in incremental search) over the focused document.",
                         menuItem: "Find…")
        case .findAndReplace:
            return Entry(command: self, title: "Find and Replace", shortcuts: ["⌘⌥F"], menu: "Edit",
                         description: "Opens the find bar already showing its Replace row; a replacement goes through the editor's normal undoable edit path, so ⌘Z undoes it and the preview recompiles.",
                         menuItem: "Find and Replace…")
        case .findInProject:
            return Entry(command: self, title: "Find in project", shortcuts: ["⌘⇧F"], menu: "Edit",
                         description: "Searches every open document (unsaved text included) and the project's .tex, .bib, .sty and .cls files, with Match Case, Whole Word and Regular Expression toggles; results are grouped by file with the line number and the line, ↑/↓ move, Return or a click opens the file at the match. Replace (⌘Return) changes every selected match, previewed in its row ($1 inserts a regular-expression group): one undoable edit per open document; files that are not open are rewritten on disk, never when they changed since the search.",
                         menuItem: "Find in Project…")
        case .findNext:
            return Entry(command: self, title: "Find Next", shortcuts: ["⌘G"], menu: "Edit",
                         description: "Selects the next find-bar match in the focused editor, from the text or from the find bar's search field (where Return does the same).",
                         menuItem: "Find Next")
        case .findPrevious:
            return Entry(command: self, title: "Find Previous", shortcuts: ["⌘⇧G"], menu: "Edit",
                         description: "Selects the previous find-bar match in the focused editor, from the text or from the find bar's search field (where Shift-Return does the same).",
                         menuItem: "Find Previous")
        case .useSelectionForFind:
            return Entry(command: self, title: "Use Selection for Find", shortcuts: ["⌘E"], menu: "Edit",
                         description: "Sets the focused editor's current selection as the find bar's search string.",
                         menuItem: "Use Selection for Find")
        case .jumpToSelection:
            return Entry(command: self, title: "Jump to Selection", shortcuts: ["⌘J"], menu: "Edit",
                         description: "Scrolls the focused editor's current selection into view and centers it.",
                         menuItem: "Jump to Selection")
        }
    }

    public static var entries: [Entry] { allCases.map(\.entry) }

    /// Every shortcut spelling in the table (README parity).
    public static var allShortcuts: Set<String> { Set(entries.flatMap(\.shortcuts)) }

    /// Lines for an "Accessibility help" list, in menu order.
    public static var helpLines: [String] { entries.map(\.helpLine) }
}

/// Keyboard focus order of the main window's panes and why it is that way.
///
/// The order is the view order of the main window (mac-ui-redesign): a
/// `NavigationSplitView` whose sidebar is `WorkspaceSidebar`
/// (WorkspaceSidebar.swift: Project, Outline, Problems sections) and whose
/// detail is an `HSplitView` of `EditorPane` (document tabs, source text
/// view, capture bar, bridge bar) and `PreviewPane` (pages), then the
/// `ProblemsPanel` (ProblemsPanel.swift: grouped diagnostics) under both.
/// SwiftUI's Tab cycle and VoiceOver's VO-Right follow that tree, so each
/// pane names the container and the source marker that places it; the test
/// target reads those files and fails when the panes are reordered without
/// updating this table.
public enum FocusOrder {
    public struct Pane: Equatable {
        public var name: String
        public var contents: String
        public var rationale: String
        /// The view type the pane lives in (`WorkspaceSidebar`, `EditorPane`, `PreviewPane`, `ProblemsPanel`).
        public var container: String
        /// Text that places the pane inside `container`'s body, in order.
        public var sourceMarker: String
        /// File under `apps/mac/Sources/FlashTeXMac` that declares `container`.
        public var sourceFile: String

        public init(name: String, contents: String, rationale: String, container: String, sourceMarker: String, sourceFile: String = "ContentView.swift") {
            self.name = name; self.contents = contents; self.rationale = rationale
            self.container = container; self.sourceMarker = sourceMarker; self.sourceFile = sourceFile
        }
    }

    public static let panes: [Pane] = [
        Pane(name: "Tool rail",
             contents: "One toggle per tool window: Project, Outline, and — in the bottom group — Problems (⌘⇧M). Each reads its name and selected state; toggling shows or hides that tool window.",
             rationale: "Leads the window because it decides what the window shows; it is the keyboard path to every tool window, so no panel is reachable only by mouse.",
             container: "ContentView", sourceMarker: "ToolRail("),
        Pane(name: "Sidebar",
             contents: "The tool column. Project: every open member as a row (“main.tex, entry, edited, active”; bibliography members say so) plus not-yet-open \\input/\\include targets (“chapter1.tex, not open, included from main.tex; activate to open”). Stacked under it when shown (it ships collapsed), Outline: Sections, Environments and Labels of the active buffer as disclosure groups, each row “section Title, line n”. In both, ↑/↓ show the file or place and the keyboard stays in the list; Return or a click moves it to the text. Problems counts moved to the status bar; the list is the bottom panel.",
             rationale: "Answers “where am I in the project” before editing; every row is a button that drives an existing operation (switch, open include, select) so nothing is reachable only by mouse.",
             container: "WorkspaceSidebar", sourceMarker: "ProjectSection()", sourceFile: "WorkspaceSidebar.swift"),
        Pane(name: "Tabs",
             contents: "One tab per open document (“main.tex, entry, edited”), the active one selected; a Detach button on non-entry members; then the Project menu (open \\input/\\include targets, save or detach a member, bibliography kinds), the kind indicator and the byte/UTF-16 counts.",
             rationale: "Directly above the editor because a tab changes what the editor shows; switching goes through ProjectDocuments so each document keeps its caret.",
             container: "EditorPane", sourceMarker: "DocumentTabBar()"),
        Pane(name: "Editor",
             contents: "Source text view, labelled with the file's name and kind. Caret moves announce line and column.",
             rationale: "Editing is the primary task; the caret drives caret sync, diagnostics at caret, and every Navigate command.",
             container: "EditorPane", sourceMarker: "SourceEditorView("),
        Pane(name: "Capture bar",
             contents: "Pin insertion point, the pinned anchor, and the review button for queued proposals; one group whose value reads the anchor and proposal count. Present once the capture flow is in play (an anchor pinned, proposals queued, or the Captures inspector open); absent at rest.",
             rationale: "Directly under the editor because pinning starts from the caret; the bar's value is what a capture proposal will insert against.",
             container: "EditorPane", sourceMarker: "CaptureBar()"),
        Pane(name: "Bridge bar",
             contents: "Capture bridge status, the pinned bridge destination, the latest capture's state, and a Convert button when a capture is received.",
             rationale: "Status text with at most one button; it follows the capture bar because a received capture is converted, then reviewed, from the same place.",
             container: "EditorPane", sourceMarker: "BridgeBar()"),
        Pane(name: "Preview",
             contents: "The “PDF preview” group (value: the page under the top of the view), then pages in reading order; each page is a landmark (“Page n of m, k lines”) whose value is its text, each line a group or static text with a “Go to source” action; the Pages rotor lists every page of the document, built or not. Page Down / Page Up step pages when the pane has focus; a completed compile is announced.",
             rationale: "Follows the editor column so a user can check what the last edit produced, page by page, without leaving the keyboard.",
             container: "PreviewPane", sourceMarker: "PreviewV3Pane("),
        Pane(name: "Problems",
             contents: "Header with counts, a severity filter (All / Errors / Warnings) and Hide; then the list of the compile result's diagnostics, identical ones folded into one row: “Diagnostic n of m: Error/Warning: message, 12 places, 3 of 12, main.tex line 41”, the recovery note as the value, “Go to source” when it has a source. ↑/↓ select a row, Return jumps to its current occurrence, Esc returns the keyboard to the editor, ⌘C copies the selection as path:line: message lines.",
             rationale: "Comes after the preview because the preview is still shown when errors exist; diagnostics refine, not replace, it. View > Toggle Problems (⌘⇧M) hides and shows it.",
             container: "ProblemsPanel", sourceMarker: "problemsList(", sourceFile: "ProblemsPanel.swift"),
    ]

    /// Non-focusable status text around the panes, in view order, so the help
    /// can say what VoiceOver reads when it walks the whole window.
    public static let statusLines: [String] = [
        "Toolbar: in the title bar, Compile (⌘B), the project's name, Export PDF (⌘⇧E) and the Captures inspector toggle. The command palette (⌘⇧P) has every other command; the zoom, Dark Preview and chapter focus are in the View menu.",
        "Preview HUD (over the pages): a quiet compile spinner and the engine's state line (preparing the format, stale pages, a failure) when they apply; the page indicator on pointer-over and briefly after scrolling.",
        "Status bar (bottom): the breadcrumb, then the last navigation note, the stale-diagnostics note, or the preview-click hint; the word count, the keystroke-to-page latency, the Classic/Unicode mode, the editor revision (with View > Show Preview Debug Status), error and warning counts (a button that shows the Problems panel); capture notes and the export progress on the right.",
    ]

    /// "Sidebar → Tabs → Editor → Capture bar → Bridge bar → Preview → Problems"
    public static var description: String { panes.map(\.name).joined(separator: " → ") }

    /// Full help text: order plus rationale for each pane.
    public static var helpLines: [String] {
        panes.enumerated().map { i, p in "\(i + 1). \(p.name): \(p.contents) \(p.rationale)" }
    }
}

/// Keyboard focus order inside each secondary panel window. SwiftUI's Tab
/// cycle follows the view tree, so each control names the source text that
/// declares it (in `sourceFile`, in this order); the test target reads the
/// panel source and fails when a control is added, removed or reordered
/// without updating this table, and when a control has no spoken name.
public enum PanelFocusOrder {
    public struct Control: Equatable {
        /// What VoiceOver says when Tab lands on the control.
        public var name: String
        /// Text that declares the control in `Panel.sourceFile`, in order.
        public var sourceMarker: String
        /// When the control is present/enabled, or nil if always.
        public var when: String?

        public init(name: String, sourceMarker: String, when: String? = nil) {
            self.name = name; self.sourceMarker = sourceMarker; self.when = when
        }
    }

    public struct Panel: Equatable {
        public var name: String
        public var windowTitle: String
        public var command: AccessibilityCommand
        /// Where keyboard focus lands when the window opens.
        public var initialFocus: String
        /// How the window closes from the keyboard and where focus returns.
        public var closing: String
        public var controls: [Control]
        /// File under `apps/mac/Sources/FlashTeXMac` that declares the controls.
        public var sourceFile: String

        public var helpLine: String {
            "\(name) (\(command.entry.shortcuts.joined(separator: " or "))): opens with focus on \(initialFocus). Tab order: "
                + controls.map { $0.name + ($0.when.map { " (\($0))" } ?? "") }.joined(separator: " → ") + ". \(closing)"
        }
    }

    public static let panels: [Panel] = [
        Panel(name: "Settings", windowTitle: "Settings", command: .editorPreferences,
              initialFocus: "the search field; the list of panes follows, then the selected pane",
              closing: "⌘W closes the window; the editor text view is first responder again.",
              controls: [
                Control(name: "Panes", sourceMarker: "List(selection: $selection)"),
                Control(name: "Appearance (segments)", sourceMarker: "Picker(\"Appearance\"", when: "in General"),
                Control(name: "Autosave", sourceMarker: "Toggle(\"Autosave\"", when: "in General"),
                Control(name: "Check for updates automatically", sourceMarker: "Toggle(\"Check for updates automatically\"", when: "in General"),
                Control(name: "Restore Default Settings", sourceMarker: "Button(\"Restore Default Settings…\"", when: "in General"),
                Control(name: "Restore Defaults", sourceMarker: "Button(\"Restore Defaults\"", when: "in General, to confirm"),
                Control(name: "Font family", sourceMarker: "Picker(\"Family\"", when: "in Editor"),
                Control(name: "Font size (slider)", sourceMarker: "Slider(value: $prefs.fontSize", when: "in Editor"),
                Control(name: "Font size (stepper)", sourceMarker: "Stepper(value: $prefs.fontSize", when: "in Editor"),
                Control(name: "Line height (slider)", sourceMarker: "Slider(value: $prefs.lineHeight", when: "in Editor"),
                Control(name: "Font ligatures", sourceMarker: "Toggle(\"Font ligatures\"", when: "in Editor"),
                Control(name: "Wrap long lines", sourceMarker: "Toggle(\"Wrap long lines\"", when: "in Editor"),
                Control(name: "Line numbers", sourceMarker: "Toggle(\"Line numbers\"", when: "in Editor"),
                Control(name: "Relative line numbers", sourceMarker: "Toggle(\"Relative line numbers\"", when: "in Editor"),
                Control(name: "Highlight current line", sourceMarker: "Toggle(\"Highlight current line\"", when: "in Editor"),
                Control(name: "Show invisible characters", sourceMarker: "Toggle(\"Show invisible characters\"", when: "in Editor"),
                Control(name: "Tab width", sourceMarker: "Stepper(value: $prefs.tabWidth", when: "in Editor"),
                Control(name: "Indent with (segments)", sourceMarker: "Picker(\"Indent with\"", when: "in Editor"),
                Control(name: "Auto-close brackets & math", sourceMarker: "Toggle(\"Auto-close brackets & math\"", when: "in Typing"),
                Control(name: "Show completion list", sourceMarker: "Toggle(\"Show completion list\"", when: "in Typing"),
                Control(name: "Check spelling", sourceMarker: "Toggle(\"Check spelling\"", when: "in Typing"),
                Control(name: "Vim keybindings", sourceMarker: "Toggle(\"Vim keybindings\"", when: "in Typing"),
                Control(name: "Preview follows the caret", sourceMarker: "Toggle(\"Preview follows the caret\"", when: "in Preview"),
                Control(name: "Highlight the caret's line in the preview", sourceMarker: "Toggle(\"Highlight the caret's line in the preview\"", when: "in Preview"),
                Control(name: "Auto-compile after edits", sourceMarker: "Toggle(\"Auto-compile after edits\"", when: "in Compile"),
                Control(name: "Stop at the first error", sourceMarker: "Toggle(\"Stop at the first error\"", when: "in Compile"),
              ],
              sourceFile: "SettingsView.swift"),
        Panel(name: "Nearby Companion", windowTitle: "Nearby Companion", command: .nearbyCompanion,
              initialFocus: "Show Pairing Code (Return); focus follows the pairing state: the code while it is shown or verified, Resume when interrupted, Dismiss on paired/error, Cancel while receiving",
              closing: "Esc cancels the current pairing step (or dismisses a banner); ⌘W closes the window; the editor text view is first responder again. The whole pairing is keyboard-only: Return shows or resumes a code, Esc cancels it.",
              controls: [
                Control(name: "Allow nearby devices to connect (switch)", sourceMarker: "Toggle(\"Allow nearby devices to connect\""),
                Control(name: "Dismiss", sourceMarker: "accessibilityIdentifier(\"nearby.pairing.dismiss\")", when: "after an error"),
                Control(name: "Show New Code", sourceMarker: "showCodeButton(title: \"Show New Code\")", when: "after an error"),
                Control(name: "Dismiss", sourceMarker: "accessibilityIdentifier(\"nearby.pairing.dismiss\")", when: "paired banner"),
                Control(name: "Cancel receiving", sourceMarker: "accessibilityLabel(\"Cancel receiving\")", when: "receiving a capture"),
                Control(name: "Show Pairing Code / Show New Code", sourceMarker: "Button(title) { controller.showCode() }", when: "idle, paired, error or expired"),
                Control(name: "Pairing code (spoken as digits in pairs; ⌘C copies it; a QR image of the same payload sits beside it)", sourceMarker: "accessibilityIdentifier(\"nearby.pairing.code\")", when: "code shown or verifying"),
                Control(name: "Copy code", sourceMarker: "Button(\"Copy code\")", when: "code shown or verifying"),
                Control(name: "Cancel pairing", sourceMarker: "accessibilityLabel(\"Cancel pairing\")", when: "code shown or verifying"),
                Control(name: "Resume", sourceMarker: "accessibilityIdentifier(\"nearby.pairing.resume\")", when: "interrupted, code still valid"),
                Control(name: "Cancel interrupted pairing", sourceMarker: "accessibilityLabel(\"Cancel interrupted pairing\")", when: "interrupted, code still valid"),
                Control(name: "Dismiss", sourceMarker: "accessibilityIdentifier(\"nearby.pairing.dismiss\")", when: "interrupted, code expired"),
                Control(name: "Show New Code", sourceMarker: "showCodeButton(title: \"Show New Code\")", when: "interrupted, code expired"),
                Control(name: "Permission for <companion> (pop-up: Captures allowed / View only)", sourceMarker: "Picker(\"Permission\"", when: "one per paired companion"),
                Control(name: "Forget <companion>", sourceMarker: "Button(\"Forget\")", when: "one per paired companion"),
                Control(name: "Show Captures", sourceMarker: "Button(\"Show Captures\")"),
                Control(name: "Clear refused captures", sourceMarker: "Button(\"Clear\")", when: "after a refused capture"),
              ],
              sourceFile: "NearbyView.swift"),
    ]

    public static var helpLines: [String] { panels.map(\.helpLine) }
}
