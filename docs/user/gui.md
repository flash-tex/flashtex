# The FlashTeX Mac app

FlashTeX is a source editor with a live page preview. This guide walks through
the window, projects, editing, compiling, the preview, problems and fixes, PDF
export, capture conversion, the iPad companion window, Preferences, and ends with
the full keyboard-shortcut table. Everything here was checked against the app
sources (`apps/mac`) at the time of writing; where a feature is partial, the
text says so.

## The window

```
┌ Sidebar ────┬ Editor ─────────────────────┬ Preview ───────────────┐
│ Project     │ tabs: main.tex  chapter1.tex│ pages                  │
│ Outline     │ gutter │ source              │                        │
│ Problems    │        │                     │                        │
├─────────────┴─────────────────────────────┴────────────────────────┤
│ Problems panel (⌘⇧M): errors / warnings / not supported             │
├──────────────────────────────────────────────────────────────────────┤
│ status bar: § Introduction · 31 ms · Classic · 2 ⚠                   │
└──────────────────────────────────────────────────────────────────────┘
```

- **Sidebar** (left, drag to resize). *Project* lists the open files — the
  entry document first, an orange dot for unsaved changes — followed by
  greyed rows for every `\input`/`\include` target that exists on disk but
  is not open yet (click to open). *Outline* lists the project's sections (indented by
  level) and the slides, figures, tables and theorems of the active file with line numbers; click to jump. *Problems* shows error / warning /
  not-implemented counts; clicking one opens the panel filtered to it.
- **Editor** (middle) with a tab per open file. Closing a tab (×) only
  detaches the file for this session, and shows the tab beside it; includes are rediscovered from the entry
  document. The tab bar's *Project* menu lists the include tree, *Open All
  Includes*, and the file's kind.
- **Preview** (right): the rendered pages. The window's **title bar** holds
  Compile, the project's name, Export PDF and the Captures toggle; the
  preview's zoom, *Toggle Dark Preview* and *Focus Preview on This Chapter* are in
  the *View* menu.
- Each project has its own window, named for its entry file and project
  folder (`main.tex — thesis`) in the *Window* menu, the tab bar of merged
  windows, Mission Control and ⌘\` cycling.
- **Problems panel** (bottom, ⌘⇧M) and the **status bar** (where the caret
  is, the last note, a live word count of the whole document — the entry
  file and every file it includes, open in a tab or not — click it for a
  per-section breakdown popover, "M of N words" while there is a selection; it
  counts as `flashtex count` does, see
  [Counting words](compiler.md#counting-words) — the
  keystroke-to-page latency, the mode item (Classic or Unicode; see
  *Compiling*), and problem counts — click the counts to toggle the panel;
  *View › Show Preview Debug Status* adds the editor revision).
- **⌘⇧P** opens the command palette: every command with its shortcut; type to
  filter, Return runs.

## Projects and multi-file documents

A project is a folder with an **entry document** (`main.tex`) and the files it
pulls in with `\input{…}` / `\include{…}`. You can start one from scratch
without leaving the app, or open an existing `.tex` file.

### Creating a project from scratch

1. **File › New Project…** (⌘⌥N). Choose the folder the project folder goes
   in, type a name, and pick a template:
   - **Blank article** — `main.tex` only.
   - **Article with sections** — `main.tex` plus `sections/introduction.tex`
     and `sections/methods.tex` via `\input`.
   - **Report with chapters** — `report` class, `chapters/introduction.tex`
     and `chapters/background.tex` via `\include`.
   - **Homework sheet** — the problem-sheet preamble (geometry, amsmath,
     amssymb, amsthm, enumitem, `\N`/`\Z`/`\Q`/`\R`) with a
     `\problem{n}{points}` macro.
   - **Article with examples**, **Conference paper**, **Thesis**, **Lecture
     notes**, **Beamer presentation**, **Poster**, **Letter** and **CV** — short
     documents with one of each thing you are likely to need, to change or
     delete. They are the templates of
     [`flashtex new`](compiler.md#starting-a-paper).

   The files are written to `<folder>/<name>/`, `main.tex` opens as the entry
   document and the include tree is in the sidebar, every member opened in a
   tab. If the folder already holds a template file, FlashTeX asks before
   replacing it; other files in the folder are never touched.
2. **Add a file** with **New File…** (⌃⌘N, the sidebar's **+** button, or
   *New File…* in a project row's context menu). Type a name — subfolders are
   fine (`sections/results` becomes `sections/results.tex`); anything above
   the project root (`..`, absolute paths) is refused. With **Insert `\input`
   at the caret** checked (the default while the entry document is active)
   the reference is inserted at the caret as one undoable edit, then the new
   file opens in a tab. The New File items are enabled once the entry document
   is saved (a file needs a folder to live in).
3. **Type the reference first if you prefer.** Write `\input{chapters/two}`
   in any document: the sidebar shows `chapters/two.tex` as **missing —
   create**; click it and the empty file is created and opened. After a
   compile, the *Problems* row of TeX's ``LaTeX Error: File
   `chapters/two.tex' not found.`` (or `No file chapters/two.tex.` for an
   `\include`) offers **Create chapters/two.tex** — the same action. If the
   project has a file of that name in another folder (you moved it, then
   undid the change in the text), the row offers **Use** and its path first:
   that changes the reference, and makes no file. The sidebar's row asks
   the same question then.
4. **Rename… / Delete…** are in a member's context menu (not the entry);
   *File › Rename…* renames the active document.
   A capture still waiting to be inserted goes with the file. If the folder
   that keeps it can't be read, the file keeps its name and the sheet names
   the folder; *Rename Anyway* (*Move Anyway*) leaves the capture there.
   Rename moves the file and rewrites every `\input`/`\include` that
   points at it, and a package's own `\ProvidesPackage`. ⌘Z in the renamed
   file, in a document that names it, or in the tree takes the whole rename back. Delete moves the file to the Trash after detaching
   it; references to it show as *missing — create* again. Both are refused
   while the file (or, for Rename, a document that references it) has
   unsaved edits, so nothing is rewritten under you.
5. **Move** a file by dragging its row onto another row (it lands in that
   row's folder — the tree is flat, so a file row stands for its folder) or
   onto the tree's empty space (the project root); **Move to…** in the
   row's context menu, or *File › Move To…* for the active document, asks
   for the folder instead. Every `\input`, `\include`, `\includegraphics`,
   `\bibliography`, `\addbibresource` and `\lstinputlisting` that resolved
   to the file (with or without its extension, `./`-prefixed or not) is
   rewritten to the new path, and so is every `\usepackage`,
   `\RequirePackage`, `\documentclass` and `\LoadClass` that loads this
   `.sty` or `.cls` (a TeX Live package of the same name is left alone): open documents get the edit, and closed documents of the
   include tree and closed packages are rewritten on disk — the footer note lists both. ⌘Z in the moved
   file, in a document that names it, or in the tree takes the whole move back. A drop
   onto the file's own folder, onto a folder under it, or over an existing
   name is refused; so is moving the entry document.
6. **Bring files in** by dragging them from Finder onto the tree: they are
   copied into the folder you drop them on, or the project root on empty
   space. If a name is taken you are asked first (*Keep Both* numbers the
   copy; *Replace* moves the old file to the Trash). ⌘Z in the tree takes
   the copy back.

### Opening and working in a project

- **Open** a file with *File › Open LaTeX File…* (⌘O).
  It becomes the **entry document** (sent to the engine as `main.tex`,
  whatever its real name) and its folder becomes the project root. Open a
  **folder** instead and its [`flashtex.toml`](project-manifest.md) names
  the entry (`[project] entry`); without one, the folder's only `.tex` file
  is it — two or none is refused, naming them. If the current buffer is
  unsaved you are asked to Save / Discard / Cancel; a discarded buffer can be
  brought back with *Edit › Restore Discarded Buffer* until you quit.
  If the disk is slow, the status bar shows *Opening …* with **Cancel**, and
  you can go on typing: nothing in the window changes until the file has been
  read. *Save As…* works the same way; what you type while it saves stays as
  unsaved edits in the new file.
- **`\input{…}` and `\include{…}`** are scanned lexically (no macro
  expansion; `\input{\jobname}` is reported as non-literal). Targets resolve
  against the project root, `name.tex` before `name`, never above the root
  and never through symlinks. Resolved files show in the sidebar; open them
  (click, ⌘-click the command, or *Open All Includes*) to edit them. The
  engine compiles the whole project: chapters you never opened are read
  from disk, and an outside change to one (a git checkout, another editor)
  recompiles. An unopened include still shows as a greyed sidebar row;
  opening it makes its buffer (not disk) authoritative, and closing it
  reverts to reading disk.
- **Packages and classes.** The `.sty`/`.cls`/`.def`/`.clo` files next to
  the entry, and every file under the manifest's `texinputs` directories,
  show in the Project tree as greyed rows with the class/style icon and are
  part of every compile, so the engine can read a project-local
  `\usepackage{mystyle}`. Click one to open it. *File › Project ›
  Create flashtex.toml…* writes the commented manifest template next to
  the entry and opens it (coloured as plain text with comments). See
  [the project manifest](project-manifest.md).
- **Project Fonts.** *File › Project › Project Fonts…* (also in the command palette)
  sets the project's fonts globally — the manifest's `[fonts]` table — as
  four rows, Text, Math, Sans and Mono. Each row is a searchable picker over
  the families installed on the machine as the engine's own index finds
  them (the same names `\setmainfont{` completes with; the Math row lists
  only families with an OpenType MATH table), with a sample line set in the
  chosen family and *Class default* first. Apply writes the table into
  `flashtex.toml` — created from the template when there is none; *Class
  default* everywhere without a manifest writes nothing — and the preview
  recompiles with the new fonts. `[fonts]` applies in Unicode mode only: a
  project whose mode nothing sets is typeset in Unicode mode once it has a
  `[fonts]` table (see *Compiling*). A `\setmainfont`, `\setsansfont` or
  `\setmonofont` in the document still wins over the table, and a
  `\fontspec{…}` group wins locally. The `\setmainfont{` completion rows
  show the same sample in each family.
- **Packages.** When a compile stops on a package that neither TeX nor the
  project has (``LaTeX Error: File `x.sty' not found.``), FlashTeX looks it
  up in the manifest's local libraries and the per-user package cache first
  (no network) and then, under the manifest's `[packages] fetch` policy,
  offers to fetch it from CTAN: **one sheet per project** listing each
  package by name, with *Look Up* (asks CTAN for its version and files,
  fetching nothing), *Fetch*, *Not Now* and *Never for This Project* (which
  writes `fetch = "never"`); tick *Remember* and Fetch writes `fetch =
  "always"` so the sheet does not come back. Nothing is sent to CTAN without
  the sheet or that remembered answer. Fetched and library files are
  compiled from the cache — never from the project — and appear under a
  dimmed *Packages* group in the Project tree
  with their source in the tooltip; they cannot be opened as project files.
  *File › Project › Fetch Missing Packages…* asks again about anything declined. A
  package that ships only `.dtx`/`.ins` sources is unpacked with FlashTeX's
  docstrip after the fetch (the consent names the sources); one whose
  sources cannot be unpacked is reported as needing docstrip. See
  [the project manifest](project-manifest.md#packages).
- **Saving** (⌘S) is compare-and-replace: if the file changed on disk since
  it was read, you get *File › Resolve On-Disk Conflict…* with **Keep Editing /
  Reload / Overwrite File** instead of a silent overwrite. FlashTeX also watches
  open files and surfaces outside edits the same way; *File › Reload From
  Disk…* shows a line-count summary before importing.
- **Unsaved text is never lost silently.** Discarding, detaching, an external
  change or quitting without saving writes a snapshot under
  `~/Library/Application Support/FlashTeX/`; the next time you open that file,
  *File › Restore Unsaved Snapshot…* offers Restore / Discard Snapshot / Later.

## Editing

- **Syntax highlighting**: comments, commands, `\begin`/`\end` with
  environment names, math (`$…$`, `\[…\]`, math environments), numbers in
  math, dimmed braces, label/ref/cite keys, file arguments of
  `\input`/`\includegraphics`/`\usepackage`, `\newcommand`-defined names;
  verbatim is left plain. Colours follow the editor appearance (System /
  Light / Dark in Preferences).
- **Completion (IntelliSense)**: press **⌃Space** or **Esc** to open the list
  (it does not pop up on its own; typing narrows it once open). ↑/↓
  choose, Tab or Return inserts over the typed token as one undo step, Esc
  closes. Sources, in rank order: `\end{X}` for still-open environments;
  commands the engine supports (with snippets; the list is generated from the
  engine's measured package support, oracle-checked against pdflatex, by
  `apps/mac/scripts/gen-supported-latex.py`); commands used elsewhere in
  the document, marked "not supported by this compiler version"; environment
  names after `\begin{`; labels after `\ref{`/`\eqref{`/`\autoref{`; citation
  keys after `\cite{` (from `\bibitem` and from the project index when a
  bibliography is declared); package names after `\usepackage{`; the
  project's files after `\input{`/`\include{`/`\includegraphics{`; a suggested
  key after `\label{` (`fig:` inside a figure, `tab:` in a table, `eq:` in a
  math display, `sec:` plus the heading's words otherwise); document words
  longer than three characters. At most 12 entries. Exact and prefix matches
  come first; when nothing starts with what you typed, entries containing
  those letters in order are offered (`\sbs` finds `\subsection`).
- **Snippets**: a command with arguments is inserted with its braces and the
  caret in the first one (`\frac{|}{}`); **Tab** / **⇧Tab** move between the
  placeholders and out of the snippet, **Esc** leaves it. `\begin{itemize}`
  inserts the list with its first `\item`, `\begin{figure}` a figure skeleton
  (`\centering`, `\includegraphics`, `\caption`, `\label{fig:}`), `\begin{table}`
  a table skeleton; other environments an indented empty body line and the
  matching `\end`.
- **Completion opens on its own while you type** — you do not need ⌃Space:
  typing a control word (including a bare `\`, which lists the vocabulary) or
  an argument key for a command that has completions (`\begin{`, `\end{`,
  `\ref{`, `\cite{`, `\label{`, `\usepackage{`, `\input{`) opens the list a
  short pause (50 ms) after the keystroke, so one burst of fast typing costs
  one scan rather than one per character. A plain prose word does not open it
  on its own — word suggestions from the document are still available, just
  via explicit ⌃Space, since offering them on every letter would be noise.
  Esc dismisses the list for that token; typing more of the same token stays
  quiet. Turn the feature off with *Show completion list* in Preferences.
- **Signature help**: typing `{` after a command (or pressing **⌘⇧Space**
  inside a command's argument) shows the argument pattern with the current
  argument highlighted and a one-line description; it closes on `}`, Esc, or
  when the caret leaves the argument.
- **Typing helpers**: `{`, `[`, `$`, `\(` and `\[` are closed automatically and
  the closer is typed over, including a completion snippet's own placeholder
  closer like `\section{}`'s `}` (switch off with *Auto-close brackets &
  math* in Preferences); **Tab** indents (a multi-line selection: every line
  it touches; a caret or single-line selection: just inserts the indent
  unit) and **⇧Tab** always outdents the touched line(s), except while the
  completion list or a snippet's placeholders are active, when Tab/⇧Tab mean
  those instead; Return keeps the indentation and, after `\begin{env}`,
  follows the environment's rule (Settings › Environments): one indent
  level deeper unless the rule says flat (`document` by default), the
  body's line text (`\item ` in `itemize`/`enumerate`, `\item[] ` in
  `description`, `\bibitem{} ` in `thebibliography`), then `\end{env}`;
  Return on an entry line repeats that text (a bare `\item` line just
  breaks). The `\begin{` completion skeletons, Wrap in Environment and
  Re-indent follow the same rules;
  **⌘/** comments or uncomments the selected lines with `%`; the bracket or
  `$` pair around the caret is highlighted.
- **Hover**: rest the pointer on a token for about half a second to see what
  it is (command with documentation, label, citation key, file, package,
  environment) plus any diagnostic at that position with its recovery note
  and explanation. Resting the pointer on an inline formula (`$…$`, `\(…\)`)
  instead shows a small preview of the formula as already rendered, cropped
  out of the current preview page — nothing is re-rendered to show it, so it
  can go blank right after an edit until the preview catches up, and it
  doesn't cover display math (`$$…$$`, `\[…\]`) or math environments, or a
  formula split across more than two lines.
- **⌘-click** (or ⌘⇧D, *Navigate › Go to Matching*): `\ref{key}` → its
  `\label`; `\label` → cycles through its references; `\begin` ↔ `\end`;
  `\input{file}` → opens the file. On anything else the footer says the
  caret is not on a matchable command (user macros: *Go to definition*
  below).
- **Gutter**: line numbers, a red or orange dot on lines with an error or
  warning, a grey dot for something that is not supported. Inline underlines mark the
  exact span (red dotted = error, orange = warning); hovering shows the
  message. After you edit, underlines that overlap the edit are dropped, never
  drawn under the wrong text.
- **Auto-close**: typing `{` inserts `}` when the brace is code and followed by
  whitespace or a closer (Preferences › Auto-close brackets & math). Return
  auto-indents and closes `\begin{env}` with the matching `\end{env}`.
- **Find** (⌘F / ⌘⌥F): AppKit's native find bar in the source editor —
  incremental search as you type, with a Replace row (⌘⌥F) whose replacements
  are one undoable edit. **⌘G** / **⌘⇧G** find the next / previous match,
  from the find bar's field or from the text (Return / Shift-Return in the
  find bar's own field do the same); **⌘E** sets the
  current selection as the search string, **⌘J** re-centers it in view. The
  find bar searches the active file only.
- **Find in Project** (⇧⌘F, *Edit › Find › Find in Project…*, also in the
  command palette): searches every open document — its unsaved text, not the
  copy on disk — and every other `.tex`, `.bib`, `.sty`, `.cls` (and `.ltx`,
  `.dtx`, `.bst`, …) file under the project folder; generated files such as
  `.bbl` and `.aux`, hidden folders and `build/`, `out/`, `output/`,
  `node_modules/` are not searched. The toggles next to the field are
  **Match Case**, **Whole Word** (Unicode letters: `über` is not found in
  `überall`) and **Regular Expression**. Results are grouped by file, each
  with its line number and the line, the match highlighted; ↑/↓ move through
  them and Return or a click opens the file at the match. The search runs in
  the background as you type and stops at 2,000 matches, saying "First 2000
  matches shown" when there are more; a file that is not UTF-8 text or is
  over 8 MB is named as not searched. An invalid regular expression shows
  why under the field.
  The **Replace** toggle adds a replacement field and a checkbox on every
  match and file: each row then shows the change (the match tinted red,
  the new text in green), and **Replace All** / **Replace N Ticked** (⌘Return)
  applies the ticked ones; when the list was cut at 2,000 matches the button
  says **Replace These 2000**, and the rest are found again afterwards. In regular-expression mode `$1`…`$99` insert a
  group, `$&` (or `$0`) the whole match and `$$` a dollar sign; a backslash
  is always literal, so `\textit{$1}` means what it says. Open documents get
  one undoable edit each (⌘Z in that document undoes the whole replace);
  files that are not open are rewritten on disk, which ⌘Z cannot undo: open
  one and use *File › Version History…*, which has its text from before. A file
  that changed since the search — edited in the meantime, or on disk — is
  skipped and named, never overwritten; run the search again. In a Live Share
  session, files that are not open open as tabs so the change reaches the
  session, and a viewer cannot replace.
- **Environments**: a caret on `\begin{X}` or `\end{X}` highlights both ends
  like a bracket pair (nesting of the same name and stray `\end`s are
  tolerated). **⌘⇧A** (*Navigate › Select Environment*) selects the innermost
  environment around the caret and, pressed again, the enclosing one.
  **⌘⇧W** (*Wrap Selection in Environment…*) asks for a name — common
  environments first, then the ones the document already uses — and wraps
  the selection: whole lines become an indented block on their own lines,
  anything else is wrapped inline; one undoable edit, caret at the body.
- **Wrap in a command**: **⌘⇧B** (*Edit › Bold*), **⌘I** (*Emphasize*) and
  **⌘U** (*Underline*) wrap the selection in `\textbf{…}`, `\emph{…}` and
  `\underline{…}` — `\mathbf` and `\mathit` when the caret is in math mode
  — as one undoable edit with the caret after the closing brace; with nothing
  selected the caret lands between the braces and typing `}` steps over the
  one already there. **⌘⌥W** (*Wrap Selection in Command…*) asks for any
  command name (common ones first, then the document's own macros). ⌘B stays
  Compile.
- **Tables** (⌃⌘B, *Editor › Edit Table…*): with the caret inside a
  `tabular`, `tabular*`, `tabularx`, `tabulary`, `array` or `longtable`, a
  sheet shows the table as a grid. Type in a cell (what you type is LaTeX, as
  in the editor); Tab and Shift-Tab move to the next and previous cell,
  Return and the up and down arrows to the row below or above. The buttons
  above the grid add, delete and move rows (⌃⌥↑, ⌃⌥↓, ⌃⌥⇧↑, ⌃⌥⇧↓, ⌃⌥⌫) and
  columns (⌃⌥←, ⌃⌥→, ⌃⌥⇧←, ⌃⌥⇧→, ⌃⌥⇧⌫), set a column's alignment (l, c or r;
  a `p{…}`, `X` or other column stays as it is), and turn the rule above or
  below the current row on or off, written the way the table already writes
  them (`\hline`, or booktabs' `\toprule`, `\midrule` and `\bottomrule`).
  *Paste Cells* (⌘⇧V) pastes tab- or comma-separated text from a spreadsheet
  into the cells from the current one on, growing the table as needed; `&`,
  `%`, `$`, `#`, `_`, braces, `\`, `~` and `^` in it are escaped so they print
  as text. *Apply* (⌘Return) makes one undoable edit that changes only what
  you changed: comments, `\multirow`, `\rowcolor`, `\cline`, `\\[2pt]`,
  `\verb`, a nested table, longtable's `\endhead` and your own spacing stay
  exactly as written. A `\multicolumn` cell spans its columns in the grid;
  rules, comments and other pieces between rows are shown read-only. What the
  grid cannot do safely it refuses and says why — deleting or moving a column
  that a `\multicolumn` runs through, changing a column spec it cannot read,
  or cell text with a bare `&`, `\\`, an unbalanced brace or a `%` that would
  hide the rest of the row. With no table at the caret, the same command
  inserts a new one: choose rows, columns, alignment and rules. Booktabs rules
  and `tabularx` are offered when the document loads those packages; in a
  root document that does not, choosing one adds its `\usepackage` line to
  the preamble in the same undoable edit. Not available in a read-only file
  or to a Live Share viewer.
- **`\left` … `\right`**: in math mode, typing `\left(`, `\left[`,
  `\left\{`, `\left|` or `\left.` inserts the matching `\right…` after
  the caret; typing it by hand steps over the inserted one.
- **Go to definition** (⌘-click a `\foo`, or ⌃⌘J): goes to the
  `\newcommand`/`\renewcommand`/`\def`/`\let`/`\DeclareMathOperator`/
  `\NewDocumentCommand` (for `\begin{X}`: `\newenvironment`/`\newtheorem`)
  definition in whichever open document holds it, else in a file the
  document includes (`\input`/`\include`), which opens as a tab. Hovering a user command
  peeks its definition body under the standard documentation. On a citation
  key — of any natbib or biblatex cite command (`\citep[see][p.~3]{a,b}`,
  `\parencite`, `\textcite`, `\cites(…)[…]{a}{b}`, `\nocite`, …), or a
  `crossref` in a `.bib` — it opens the `.bib` entry.
- **Go to symbol** (⌘⇧T): a fuzzy picker over every heading, environment and
  label of the open documents and the files they include (an unopened one
  opens as a tab); Return goes there.
- **Rename symbol** (⌘⇧R, *Navigate › Rename Symbol…*): with the caret on a
  `\label{key}` or any `\ref`/`\eqref`/`\pageref`/`\autoref`/`\cref` use of it,
  or on a command defined by `\newcommand`/`\def`, *Plan Rename* lists the
  occurrences per open document (word-boundary aware — `\foo` never touches
  `\foobar` — comments and verbatim skipped; a name that already exists is
  refused) and *Apply* rewrites them: one undoable edit per document. Files
  of the `\input`/`\include` tree that are not open open as tabs and are
  renamed there (skipped, and named, if they changed on disk since the plan).
  With the caret on a **citation key** — in any cite command (optional
  arguments and several keys included, `\nocite` too), on a `\bibitem`, or on
  an entry's key in a `.bib` file — it renames the citation instead: *Plan
  Rename* lists every file of the project that uses or defines the key, open
  or not, and *Apply* changes the `.bib` entry, its `crossref`/`xref`/`xdata`/
  `related`/`entryset` mentions and every use (one undoable edit per open
  document; files that are not open are rewritten on disk unless they changed
  since the plan). A new key that is already a citation key (compared without
  case, as BibTeX does) or that holds a space or one of
  `" # % ' ( ) , = { } \` is refused. Keys in `%` comments and verbatim are
  left as they are, as with labels, and so is a spelling that differs only in
  case (`Knuth84` for `knuth84`); so is a key given to a command FlashTeX
  does not know to be a citation, such as your own `\mycite`. *Plan Rename*
  names the file and line of each of these, and any file it could not read.
- **Add citation** (⌃⌘C, *Editor › Add Citation…*, also in the command
  palette): copy a DOI (`10.1145/3313831.3376147`, `doi:…`,
  `https://doi.org/…`, or a publisher link with the DOI in it such as
  `https://dl.acm.org/doi/…`), an arXiv identifier or link
  (`arXiv:2101.00001v2`, `https://arxiv.org/abs/…` or `/pdf/…`,
  old-style `hep-th/9901001`) or a whole BibTeX entry, then choose the
  command: the sheet opens with it filled in (you can also type or paste into
  the field). Pasting into the editor is not changed: a pasted link is still
  just the link. **Look Up** (Return) fetches the entry and shows it as it
  will be written, with its key (editable) and the `.bib` file it goes to —
  a pop-up when the project has several, the ones the document names with
  `\bibliography{…}` or `\addbibresource{…}` first. **Add** (Return again)
  appends the entry to that file and puts `\cite{key}` at the caret; with the
  caret inside a cite command's braces (`\citep[p.~2]{knuth1984literate,|}`)
  it adds only the key to that list. If the project already has the work
  (an entry with the same DOI or arXiv identifier), nothing is fetched or
  added and **Cite Existing** cites that entry's key instead.
  - *The key* reads like `knuth1984literate` (first author, year, first
    title word). If most of the project's keys follow another pattern that
    is easy to tell (`Knuth1984`, `knuth:84`, `Knuth_1984`), the new key does
    too. It never repeats a key the project already uses, compared without
    case as BibTeX does (a `b`, `c`, … is appended).
  - *The file*: the entry is added at the end, after a blank line, with the
    file's own line endings (CRLF stays CRLF); nothing else in the file
    changes. An open `.bib` gets one undoable edit; one that is not open is
    rewritten only if it has not changed since it was read. When the project
    has no `.bib`, Add creates the one the document names, or `refs.bib`,
    and says what the document needs to print it (`\bibliographystyle{plain}`
    and `\bibliography{refs}` for BibTeX, or `\addbibresource{refs.bib}` and
    `\printbibliography` for biblatex). A Live Share viewer cannot add
    citations, and a read-only package file is never changed.
  - *What is kept*: the answer is read as exactly one entry (a reply with
    `@string`, `@preamble`, a second entry or unbalanced braces is refused)
    and only the usual fields are kept (author, editor, title, journal,
    booktitle, volume, number, pages, publisher, year, month, DOI, URL,
    eprint and a few more; the abstract, keywords and file links are left
    out and named). No field can hold TeX that does anything: an entry using
    `\input`, `\write`, `\csname`, `\catcode`, `\def` or the like, or TeX's
    `^^` notation, is refused; any other unknown command is written out as
    text. `&`, `%`, `#`, `_` and the HTML the services put in titles (`<i>`,
    `&amp;`, MathML) are turned into proper LaTeX, and capitals inside a title
    word (`DNA`, `LaTeX`, `COVID-19`) are braced so a style does not
    lower-case them. Accented names stay as the service sends them (UTF-8):
    LaTeX reads UTF-8 by default and biber handles it fully; with classic
    BibTeX and a style that abbreviates first names, an initial such as `É`
    may come out wrong, in which case write it as `{\'E}` in the `.bib`.
  - *What is sent where*: nothing leaves the Mac when the sheet opens, when
    you paste, or for a pasted BibTeX entry. **Look Up** sends one HTTPS
    request holding only the identifier — for a DOI to `https://doi.org/`
    (which hands it to the DOI's registration agency, usually Crossref or
    DataCite, asking for BibTeX), for an arXiv identifier to
    `https://export.arxiv.org/api/query?id_list=…` (the version number is
    dropped: the entry is for the paper). The request carries a generic
    User-Agent (`FlashTeX (citation lookup)`), no cookies, no account and
    no e-mail address; redirects that leave HTTPS are refused, the answer is
    read up to 256 KB, and the lookup gives up after 15 seconds (**Stop**
    ends it sooner). Not found, offline, a timeout and a busy or
    rate-limiting service each get their own message.
- **Outline** (sidebar): parts, chapters, sections and subsections nest by
  depth, with titles as they are printed; figures and tables show their
  caption, and theorem-like environments their kind and the name you gave
  them. The button in its header adds other environments and labels, or
  leaves something out, and remembers the choice. The list opens at the
  caret's section and follows it; clicking any row jumps to it.
- **Keys in the project tree and the outline**: ↑/↓ show each file or place while
  the keyboard stays in the list. Return or a click moves the keyboard to the
  text.
- **Error lens** (Preferences › *Show diagnostics inline*): each line with a
  diagnostic shows its message dimmed at the end of the line (errors only by
  default; a second toggle adds warnings), from the same marks as the gutter.
- **Editor font size**: ⌘⌥= / ⌘⌥- / ⌘⌥0 (8–36 pt, default 13), or pinch over
  the editor.

### Packages and classes

The project's own `.sty`/`.cls` files (next to the entry document, under a
`texinputs` directory of `flashtex.toml`, or resolved into the package
cache — see [project-manifest.md](project-manifest.md)) are part of the
editor's picture of the project, not just of the compile:

- **Package editing mode**: a `.sty`, `.cls`, `.def` or `.clo` buffer is
  lexed with `@` as a letter, so `\@ifnextchar` and `\@tempdima` are one
  command token for colouring, hover, ⌘-click and completion — as they are
  while LaTeX reads the file. In any other buffer the same holds between
  `\makeatletter` and `\makeatother`; outside it `\@` stays the control
  symbol it is in a document. The ltclass vocabulary (`\ProvidesPackage`,
  `\NeedsTeXFormat`, `\DeclareOption`, `\ProcessOptions`, `\RequirePackage`,
  `\LoadClass`, `\PassOptionsToPackage`, `\CurrentOption`,
  `\@ifpackageloaded`, `\AtEndOfPackage`, `\PackageWarning`/`\PackageError`,
  `\ClassWarning`, `\newif`, `\def`/`\let`/`\edef`, `\csname`…`\endcsname`,
  `\expandafter`, `\@namedef`/`\@nameuse`, the scratch registers, …) has
  one-line hover documentation everywhere and leads the completion list
  inside a package buffer (or inside `\makeatletter`), each entry with its
  argument snippet; a document never sees those rows above its own
  vocabulary.
- **Completing package and class names**: `\RequirePackage{` and
  `\PassOptionsToPackage{…}{` complete like `\usepackage{`, `\LoadClass{`
  like `\documentclass{`. Both offer the project's own files first
  ("package in this project · mystyle.sty"), then the common CTAN names or
  the standard classes.
- **Macros from packages are first-class**: commands and environments a
  project package declares (`\newcommand`, `\def`, `\DeclareRobustCommand`,
  `\NewDocumentCommand`, `\newif` switches, `\newenvironment`,
  `\newtheorem`) complete in every document with the detail "declared in
  mystyle.sty" and their argument shape as the snippet (`\emphx{|}` from
  `\newcommand{\emphx}[1]`; the buffer's own macros get the same). Hovering
  such a macro peeks its definition line and file. **Go to definition**
  (⌘-click, ⌃⌘J) on it opens the package at the definition: a `.sty` next
  to the entry opens as an ordinary member; a file that lives outside the
  project root (a `texinputs` directory, a resolved package) opens
  **read-only** with a strip above the editor saying where it really comes
  from — it is compiled from there and never saved, renamed or moved.
- **Problems inside a package** are listed with the package path and line;
  *Go to source* opens the package file (read-only when it is not a project
  file) at the span. The `\usepackage` line that loaded it gets a secondary
  mark — "mystyle.sty: 2 problems — loaded here" — in the gutter, the
  underline, the hover and the error lens, so the line to look under is
  visible from the document.
- **Missing-package quick fixes**: the row for ``LaTeX Error: File `X.sty'
  not found.`` offers **Create X.sty** — writes the package template
  (`\NeedsTeXFormat`, `\ProvidesPackage{X}[date v1.0 …]`, `\DeclareOption*`,
  `\ProcessOptions\relax`) next to the entry document and opens it; the next
  compile loads it — and **Fetch X…**, which opens the package consent
  sheet for that name (nothing is fetched until you agree there; see
  *Fetch Missing Packages…*). Several names fold into one menu.
- **New File…** (⌃⌘N) accepts a `.sty` or `.cls` name and writes the same
  template (`\ProvidesClass` + `\LoadClass{article}` for a class); a new
  package is referenced from the caret with `\usepackage{name}` when the
  insert toggle is on, a class with nothing (the document's
  `\documentclass` names it).

## Compiling

FlashTeX has one engine: `flashtex-host`, a pdfLaTeX-compatible TeX engine
that ships inside the app (`Contents/Helpers`) and runs as a separate
process. It compiles a private copy of the project in
`~/Library/Caches/FlashTeX/engine-v3/projects/`; your files are only written
when you save. Developer details:
[`apps/mac/docs/engine-v3-preview.md`](../../apps/mac/docs/engine-v3-preview.md).

- **TeX files.** The engine reads the LaTeX classes and packages of your
  TeX Live (MacTeX) installation. Without one it uses the pinned TeX bundle
  instead, which the app asks before downloading (*Download TeX Files*).
  With neither — no TeX Live, and no bundle or a declined download — the
  window shows a plain message, **"Compiling needs the TeX bundle or a TeX
  Live installation."**, with a **Download** button when a bundle is
  configured; the editor keeps working, and nothing else typesets the
  document. On first use the engine prepares the pdfLaTeX format (a few
  seconds; the pane says "Preparing the pdfLaTeX format…").
- **Auto-compile** (Settings › Compile › *Auto-compile after edits*, on by
  default) sends every edit to the engine at once; a newer edit supersedes
  the compile that is running, and the edited page arrives first. **⌘B** compiles on demand (*File › Compile*, the title bar's ▶);
  **⌘.** stops a compile that runs too long; *File › Show TeX Log* opens the
  last compile's `.log`. *Stop at the first error* (same settings section)
  makes TeX stop like `pdflatex -halt-on-error`; off, an error pdfLaTeX
  recovers from is shown as a warning and every page is shown. The
  keystroke-to-page latency is in the status bar.
- **Bibliographies, indexes and glossaries.** In a trusted project the
  engine runs its own bibtex, makeindex and makeglossaries, and biber, as
  latexmk would, and compiles again with what they made; their progress shows
  in the pane and the status bar.
- **Project trust.** A project downloaded or received from another computer
  compiles with shell escape off until you click *Trust This Project* above
  the pages; a project made on this Mac compiles with pdflatex's restricted
  shell escape. Until you trust it, it can read only its own folder, the TeX
  installation and installed fonts; Problems names each file it was refused.
- **Classic and Unicode mode.** Classic mode is pdfLaTeX-compatible; Unicode
  mode is XeLaTeX-compatible (`flashtex-host-unicode`, fontspec, system
  fonts, `[fonts]`). The status bar's mode item and *View › Mode for This
  Document* show the mode and where it comes from; choosing a mode there
  writes `[project] mode` to `flashtex.toml`. A document that uses fontspec,
  unicode-math, `\setmainfont` and the like, or a project whose
  `flashtex.toml` sets `[fonts]`, is typeset in Unicode mode when nothing
  sets its mode (no `[project] mode`, no `% !TEX program` line, no
  `FLASHTEX_MODE`): the mode item then says "Detected: …", and
  `flashtex.toml` is not written. A mode you set is kept, Classic included
  (Classic does not apply `[fonts]`); the mode item then shows a warning.
- **Documents typeset before.** A document FlashTeX's previous engine last
  typeset opens on this engine with a one-time notice over the preview
  ("This document is now typeset with the new engine."); *Dismiss* removes
  it for good.
- **Focus Preview on This Chapter** (*View*) compiles
  only the active chapter (`\includeonly`).
- `FLASHTEX_ENGINE_V3=0` in the environment launches the app with the
  engine off (an editor only).

## The preview

- **Pages** are drawn from the engine's display list exactly as Core
  Graphics draws the PDF pdflatex would write (`\includegraphics`, TikZ and
  everything else the engine typesets). A page the display list cannot
  express fully is drawn from the compile's PDF.
- **Zoom**: ⌘= / ⌘- step by ×1.25 between 25 % and 400 % of fit-width; ⌘9
  fits the widest page to the pane, ⌘⇧9 fits a whole page; ⌘0 shows 1 PDF
  point per screen point. The zoom in the status bar and pinch-to-zoom do the
  same. Wide pages scroll horizontally.
- **Go to a page**: click *Page 212 of 592* in the status bar, or press ⌘⌥L,
  type a number and press Return; Esc closes the field. Numbers count from the
  first page, as the status bar does. For front matter numbered in Roman, type
  the number on the page (`xii`). The caret stays where it is, and the preview
  stays on that page until you type or move the caret.
- **Copy text**: drag over text in the preview to select it, across pages if
  you like, and press ⌘C. Lines break where they do on the page, and a
  two-column page is read one column at a time. For the whole document,
  Control-click a page and choose *Select All* (or press ⌘A once you have
  selected something), then copy. Click, or press Esc, to deselect.
- **Click-to-source**: click any glyph in the preview to put the caret beside
  the source character it came from, opening an `\input`/`\include` file if
  it is not open yet. If you edited that region since the last compile the click is
  refused with "recompile to navigate" rather than going to the wrong text.
- **Caret sync**: the caret's line is marked on the page (a faint band, the
  caret's glyph tinted, a caret bar); *Navigate › Reveal Caret in Preview*
  (⌘⇧J) scrolls to the caret's glyph and flashes it.
- **The preview follows what you are editing** (Preferences › *Preview follows
  the caret*, on by default): shortly after you stop typing — and after the
  recompiled preview lands — the pane scrolls to the text the caret is in, but
  only when that text is off screen or within a line of an edge; anything
  already in view is left exactly where it is, so the preview never twitches
  while you type. Scrolling the preview yourself (wheel, trackpad, scroller)
  stops it following; it starts again on your next edit, or the moment the
  caret lands on a different line or page (moving it around within the same
  line does not wake it back up — that's still just reading). A caret that
  maps to nothing — a comment, the preamble, text the compiler has not laid
  out yet — moves nothing. Short hops are animated; long jumps, and "Reduce
  motion", are instant. ⌘⇧J always scrolls to the caret at once, whether or
  not the preference above is even on.
- **Dark preview** (*View › Toggle Dark Preview*): draws the pages dark on screen only
  (ink lightness inverted, images kept); exports are unaffected. Its initial
  state follows the editor appearance preference.
- **Stale pages**: while a compile is under way, pages it will change are
  slightly faded until they are current again.

## Problems and quick fixes

The Problems panel (⌘⇧M; also opened by the sidebar rows and the status-bar
counts) lists the diagnostics of the last compile — TeX's own messages, as
pdflatex prints them — grouped by identical message with a *Show: All /
Errors / Warnings* filter. Each row shows the message, a plain-language
explanation where one is known, TeX's help text, and an "N places" menu.

- **Go to source**: click a row or press Return; ⌘' / ⌘⇧' step through
  diagnostics from the editor, ⌘⌥] / ⌘⌥[ step through the places of the
  selected group.
- **Fix…** appears when there is a mechanical edit for that diagnostic (for
  example loading the package that defines an undefined command). It
  opens a *Suggested fix* sheet with Before / After; **Apply** performs one
  undoable edit, **Cancel** changes nothing. The fix is rebased byte-exactly
  onto the current text and refused if that region changed since the compile.
- **Copy Diagnostics as Text** (⌘⌥C, or ⌘C with the list focused) copies
  `path:line: error: message` lines for the selected row or all rows —
  handy for bug reports.

## PDF export

| Menu item | Shortcut | What it writes |
|---|---|---|
| **File › Export › Export PDF…** | ⌘⇧E | The PDF pdflatex would write for the editor's text, from a full run of the engine (with the resident run's `.aux`, so references are resolved). It waits for bibtex/biber/makeindex to settle first. Progress and Cancel in the status bar; the file is written atomically |
| File › Print… | ⌘P | Not an export, but the same bytes: the PDF above, through the system print panel |

There is one export route: the engine's. The export is the light-mode PDF
regardless of the dark-preview switch.

## Comparing with an earlier version

*File › Compare With…* (also in the command palette) shows what changed in
the document since an earlier version, marked on its PDF. Choose what to
compare with:

- **The last commit**, or **another commit**: a list of the recent commits
  that touched the project's folder (subject, short hash, date). Outside a Git
  repository, or without Git installed, these two are not offered and the
  sheet says why.
- **An earlier time**: a list of the times you opened or saved one of the
  project's files, by day. Every file is taken as it was then, from the
  versions FlashTeX keeps (see *Going back to an earlier version*), so "what
  have I changed since yesterday?" needs no Git. The end of the last day
  before today is chosen at first. Figures, and files never opened in
  FlashTeX, are taken as they are now.
- **Another file or folder**: an older copy of the main file, or a folder
  holding a copy of the project (its file at the same path as your main file is
  used when there is one).

The document is compared as it is in the editor: unsaved changes count, and
nothing in the project is written (the editor's text goes to the comparison
as private copies, removed afterwards). It runs `flashtex diff` (see
[the command line](compiler.md)), which typesets both versions; progress and
Cancel show while it runs, and closing the sheet or quitting stops it.

The answer is a list beside the PDF with the changes marked. Changes come by
page: added, removed and changed text and figures, each with its page and,
for a change, old → new. Renumbered labels (an equation that became (4)) and
passages that only moved are listed lighter, grouped apart. Clicking a change
scrolls the PDF to it and outlines it. *Go to Source*, or a double-click,
closes the sheet and goes to its line in the editor; *Compare With…* then shows
the list again. What a class makes, such as the table of contents, has no line.
*Save Marked PDF…* keeps the PDF. When
nothing differs the sheet says *No differences*; when a version cannot be
typeset it shows the command line's message.

Compare With… is not available for an unsaved new document, nor for an
untrusted project or a Live Share session (the other version would be
typeset without the read limits the editor's own compiles use; trust the
project first). Only open files under the main file's folder are compared
with their unsaved text; others are compared as saved.

## Going back to an earlier version

FlashTeX keeps a version of each file every time you open or save it
(autosave included), so a paragraph deleted yesterday is not gone, with or
without Git. *File › Version History…* (also in the command palette) lists
the versions of the file you are editing, by day. Choose one to see what has
changed since, line by line: − was in that version, + is in the editor now;
*Whole text* shows the unchanged lines too, and any line can be selected and
copied. **Restore This Version** puts the whole text back into the editor as
one edit: ⌘Z takes it back, and the text it replaced is kept as a version.

Fewer versions are kept as they get older: one every two minutes for the last
hour, every quarter of an hour for the last day, hourly for a month, daily
for a year, then weekly; and the first one. A file's versions take 64 MB at
most.

Versions stay on your Mac, readable by your account only, in
`~/Library/Application Support/FlashTeX/version-history`; nothing is written
in the project. The checkbox in the sheet stops keeping new ones, and *Delete
Versions…* deletes the ones of that file. A file you rename or move starts a
new history. Figures and other files that are not text are not kept, nor is
what you edit as a guest in someone else's Live Share session.

## Checking a paper before submitting it

*File › Check Before Submitting…* (also in the command palette) typesets the
paper as it is in the editor and lists what a reader, a referee or a
publisher would trip over and TeX does not say:

- words written twice in a row, notes and filler left in (`TODO`, `\todo`,
  `\lipsum`), quotation marks that print the wrong way round;
- figures and tables the text never refers to, and labels before their
  caption, which refer to the section instead;
- works in the bibliography with no journal, year or author, and works that
  are in it twice;
- fonts that are not embedded and Type 3 fonts, with the figure they come
  from, and pictures with too few pixels for the size they are printed at;
- references and citations that print as `?`, labels defined twice, and
  lines that stick out into the margin.

Click one to go to its line in the editor, or to its page in the preview.
The list stays: open the sheet again for the next, whose line is found even
if you have edited the file meanwhile, and choose *Check Again* when you are
through.

The checks stay silent where they cannot be sure, so an empty list is no
proof, and they do not look at spelling (the editor does) or grammar.
Nothing is written. It runs `flashtex proofread`; see
[the command line](compiler.md#proofreading-a-paper) for every rule. Like
Compare With…, it is not available for an unsaved new document, an untrusted
project or a Live Share session.

## An accessible PDF

*File › Export › Export Accessible PDF…* (also in the command palette) saves the paper
as a *tagged* PDF, in which each heading, list, table, formula and picture is
named as what it is, so that a screen reader can read it in order. Many
universities, funders and public bodies ask for one, usually by the name of
the standard, PDF/UA. The paper itself is not changed.

The sheet asks for what the paper may not say: its title, its language (as a
tag, like `en-GB`) and whether the first row or two of every table are its
headings. A paper with a `\DocumentMetadata` of its own says these there, and
is not asked.

After saving, the sheet lists what only you can add:

- pictures without a description: write one as `alt={…}`, for
  `\includegraphics` and `tikzpicture` alike;
- a missing title, tables without headings, headings that skip a level;
- errors that only this PDF has, and fonts that are not embedded.

Click one to go to its line in the editor, or to its page in the preview
(where this PDF's page can begin a little earlier or later: LaTeX spaces some
things differently with tags on). The list stays: open the sheet again for the
next, and choose *Export Again…* when you are through.

An empty list does not prove that a PDF is accessible: no program can tell
whether a description is a good one. Beamer's slides cannot be tagged yet. It
runs `flashtex accessible`; see [the command line](compiler.md#an-accessible-pdf).
Like Compare With…, it is not available for an unsaved new document, an
untrusted project or a Live Share session.

## A web page or an e-book

*File › Export › Export as Web Page or E-Book…* (also in the command palette) saves the
paper, with your unsaved changes, as one file to read on a screen:

- **a web page, as text that fits the screen**: easy to read on a phone, light
  or dark, with formulas and pictures drawn as in the PDF and the contents,
  references and footnotes as links;
- **an e-book** (EPUB), for an e-reader or a books app;
- **a web page with the pages as in the PDF**, from which slides can also be
  [shown full screen](compiler.md#as-a-web-page). The speaker's notes go into
  it only when you tick the box: whoever has the file can read them.

Give a title or a language (as a tag, like `en-GB`) where the paper does not
say its own. Once saved, *Open* shows the file, and the sheet lists LaTeX's
errors and anything that could not be put in it. The paper itself is not
changed.

The first two are made as the accessible PDF is, with LaTeX's own tags: they
need TeX Live 2025 or later, take longer for a paper with many formulas, and
are not for Beamer's slides, which are exported as pages. It runs `flashtex
web`; see [the command line](compiler.md#as-a-web-page). Like Compare With…, it
is not available for an unsaved new document, an untrusted project or a Live
Share session.

## Packaging a paper for submission

*File › Export › Package for Submission…* (also in the command palette) saves the
paper's source as one archive, the way arXiv and journals ask for it. Choose
a ZIP or a `.tar.gz`, and whether to **remove the comments** (anyone who
downloads a paper's source can read them; your own files keep them), then
where to save it.

The archive holds the files the paper really reads, with the bibliography
and index already made and any styles from your own TeX tree, and nothing
else. Before it is saved, its files are typeset by themselves: if they do
not give the same pages, or still need something from your Mac, nothing is
saved and the sheet says why. Afterwards the sheet lists what went in, which
files of the project were left out because the paper does not use them, and
anything to know before submitting, such as file names arXiv refuses.

The paper is packed as it is in the editor, unsaved changes included, and
nothing in the project is written. It runs `flashtex pack`; see
[the command line](compiler.md#packing-a-paper-for-submission) for the
details. Like Compare With…, it is not available for an unsaved new
document, an untrusted project or a Live Share session.

## Presenting slides

*View › Present* (⌃⌘P) shows the document's PDF full screen, one page at a
time; *Present from This Page* starts where the preview is. It works for any
document and is meant for beamer. The slides are the PDF *Export PDF…* would
write at that moment: edits made during the show appear the next time.

With two displays the slides go to the one FlashTeX is not on, and the
speaker's window fills the other: the current slide, the next one, a clock,
and the slide's notes. With one display the slides fill it, and S brings the
speaker's window up and puts it away.

| Key | |
|---|---|
| Space, →, ↓, Page Down, Return, click | Next |
| ⇧Space, ←, ↑, Page Up, Delete, right click | Previous |
| Home / End | First / last slide |
| a number, then Return | Go to that slide |
| B or . / W or , | Black / white screen; the next key brings the slide back |
| T / R | Pause / reset the clock |
| S | Swap the displays, or show and hide the speaker's window |
| Esc | End the show |

The notes are the frame's `\note{…}`s in the source, inside the frame or after
it, so the document needs no setting for them. FlashTeX matches pages to frames
by the source the slide's text comes from; where it cannot tell (a frame made
by your own macro, for example) it shows no note rather than a wrong one. If
the document uses `\setbeameroption{show notes on second screen=…}`, the
audience sees only the slide half of the page and the speaker's window shows
the notes half. Page transitions, embedded video and links on slides do
nothing while presenting.

## Capture conversion (the only model-backed feature)

FlashTeX has no built-in AI assistant: the editor stays unopinionated, and
third parties can add such features through the helper-process contract in
[`docs/extensibility.md`](../extensibility.md). The one model-backed feature
is **capture conversion**: a drawing or photo sent from the iPad companion is
converted to LaTeX/TikZ by the bridge helper and comes back as a *reviewed
proposal* — **nothing is inserted unless you approve it**.

- **Settings (⌘,) › Images & Captures › Capture conversion**: choose the
  provider (*None* — captures are kept but not converted — or *xAI*), paste
  the API key and *Save* it (login Keychain item
  `tech.jay3332.flashtex.ai.<provider>`, never a file; *Remove* deletes it),
  and pick the model. Environment overrides for one launch:
  `FLASHTEX_CONVERSION_PROVIDER`, `FLASHTEX_CONVERSION_MODEL`,
  `FLASHTEX_AI_API_KEY`.
- The key is handed only to the bridge helper's environment for the capture
  it converts; the app never calls a provider itself. Without a key, captures
  arrive, are journaled and shown as "not converted"; nothing leaves the Mac.
- Details and the provider seam: [`apps/mac/docs/capture-conversion.md`](../../apps/mac/docs/capture-conversion.md).

## The Nearby companion (iPad)

The **Captures** inspector (*View › Toggle Captures*, ⌘⇧I, or the toolbar's
Captures button) is where captures from [FlashTeXPad on an iPad](ipad.md)
arrive and get inserted. Opening it starts advertising this Mac (macOS asks
for Local Network permission once) and attaches the capture bridge; the two
status pills at the top say so. The Mac also advertises at launch once a
companion is paired, so the iPad reconnects without any click.

1. **Pairing code…** opens the Nearby Companion window (*File › Captures › Nearby
   Companion…*, ⌘⇧N) with a fresh 6-digit code valid for 120 s, shown as
   digits and as a QR code; *Copy code* copies the digits. Scan, type, or pick
   the Mac from the iPad's *Find nearby Macs* list and enter the code. The
   window also lists **paired companions** (a "connected" badge, a
   per-companion permission pop-up, **Forget**).
2. The insertion point is the caret — the caret as it is when you click
   **Insert at caret**, not where it was when the iPad connected. Keep typing,
   move around, relaunch the app: the capture still goes where the caret is.
   *File › Captures › Pin Insertion Point* (⌘⌥P) is an explicit override that stays put;
   the inspector's destination line says "(caret)" or "(pinned)". If an edit
   removes the pinned spot, the row says so and offers **Insert at caret**.
3. Every capture the iPad sends appears in the inspector immediately with its
   image, instruction and state — *received* → *converting* → *proposal
   ready* → *inserted* (or *rejected* / *failed*, with the reason). With a
   conversion provider configured (Preferences → Capture conversion) the
   conversion starts on receipt; without one the row offers **Convert**.
4. When the proposal is ready the row shows exactly what will be inserted,
   syntax-coloured, with a small "as display math / inline math / as is"
   indicator: a formula on its own line is wrapped in `\[ … \]`, one inside
   a sentence in `$ … $`, nothing is wrapped when the caret is already inside
   math or the proposal brings its own delimiters, and an environment (a TikZ
   picture, say) goes in as is on its own lines. Move the caret and the
   indicator follows. **Insert at caret** approves it: the bridge prepares the
   edit at the caret, verifies it, and inserts exactly one undoable edit (⌘Z).
   **Edit** changes the text first (the bridge refuses edited text —
   transfer-v1 inserts only the journaled proposal — so edit after inserting
   or reject and resend), **Review…** opens the full sheet (the LaTeX, the
   wrap and insertion preview, the destination, Approve / Reject),
   **Reject** discards it. The iPad's row shows
   "Inserted on Mac ✓".
5. **Clear N** removes finished rows. Without a bridge, captures wait in the
   inspector as *received* until **Attach bridge**.

Switches (environment, `=0` turns each off): `FLASHTEX_CAPTURE_AUTO_CONVERT`,
`FLASHTEX_CAPTURE_CARET_DESTINATION`, `FLASHTEX_CAPTURES_AUTO_ATTACH`,
`FLASHTEX_NEARBY_AUTO_ADVERTISE`.

Pairings live in `~/Library/Application Support/FlashTeX/pairs.json`
(owner-only permissions, not the Keychain). The transport is TLS 1.2 with a
pre-shared key derived from the code; the code is short, so pair on a network
you trust.

## Live Share (preview)

Off by default: turn it on in *Settings › Live Share*. *File › Start Live
Share Session…* shares the open project with other Macs on the same network
(or a second FlashTeX on this Mac); a guest pastes the single-use invitation
into *File › Join Live Share Session…* and the host approves them for editing
or viewing. Everyone edits the same text sources and each Mac compiles its own
preview; a guest works in a copy of the project under Application Support.

The project's files follow the host's folder while the session runs. A
source the host adds, renames, moves or deletes, in FlashTeX or with any
other program, is added, renamed or removed in every guest's copy within a
second or two, open tabs included, and a file changed on the host's disk (a
`git pull`, a script) reaches everyone too. That means every new `.tex`,
`.bib`, `.txt` or other source put in the folder is shared; the session
panel says so each time. Guests edit the shared files but cannot rename,
move or delete them, and a file a guest creates stays in that guest's copy.
If the host adds one with the same name, the guest's own is kept beside it
as `notes (my copy).tex`.

The host's figures (PDF, PNG, JPEG, JBIG2 and MetaPost `.mps` files in the
project folder) go to every guest, and again whenever the host changes,
adds or removes one. All of them go, used by the document or not: the
host's panel names them under **Sharing 12 figures**, so move a private PDF
out of the folder before you start. The guest's session panel shows **Receiving figures: 3
of 12** while they arrive, and its preview compiles once when a batch is
complete. Guests never send files to the host. Not shared: EPS and SVG
(converting them needs shell escape, which is off in sessions), dotfiles,
anything reached through a link, files in a top-level `build`, `out` or
`output` folder, the document's own PDF, and figures over the limits (50 MB
each, 500 figures, 512 MB in all). The host's panel lists under **Figures
not shared** each one left out and why.

## Preferences (⌘,)

| Setting | Default |
|---|---|
| Font family (installed monospaced fonts) and size 8–36 pt | System monospaced, 13 pt |
| Wrap long lines | on |
| Tab width 2–8, indent with spaces or tab | 4, spaces |
| Editor appearance: System / Light / Dark (also seeds the dark-preview switch) | System |
| Auto-close brackets & math | on |
| Show completion list (off disables both automatic-while-typing and explicit ⌃Space / Esc completion) | on |
| Vim keybindings (also View › Toggle Vim Keybindings, ⌃⌘V) | off |
| Preview follows the caret while you edit | on |
| Highlight the caret's line in the preview | on |
| Environments tab: indent inside environments the table does not name; per environment, whether the body is indented and what each new line starts with (add your own rows; *Conventional Rules* restores the shipped set) | everything indented except `document`; `\item ` in lists |
| Capture conversion: provider (None / xAI), key in Keychain, model | xAI (no-op until a key is added) |
| Check for updates automatically (once a day after launch; only speaks up when a newer release exists) | off |
| Restore Defaults | |

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| ⌘, | Settings / Preferences |
| FlashTeX › Check for Updates… | Installed vs newest GitHub release with its notes; *Download* opens the release page (nothing is installed by the app) |
| ⌘O | Open LaTeX file… (becomes the entry document) |
| ⌘⌥N | New Project… (folder, name, template; opens `main.tex` with its include tree) |
| ⌘N | New Document: an untitled document in a window of its own |
| ⌃⌘N | New File… (rooted `.tex` name; optional `\input` at the caret; also the sidebar's + and the project row's context menu) |
| File › Rename… | Rename file: the active document gets another name (also *Rename…* in a row's context menu); file references are rewritten |
| File › Move To… | Move file: the active document into another project folder (also *Move to…* in a row's context menu, or drag a row onto another row / the tree's empty space); file references are rewritten |
| ⌘S / ⌘⇧S | Save / Save As… |
| ⌘⌥R | Show in Finder (the active document; sidebar rows have *Reveal in Finder*, the tree's empty space *Reveal Project in Finder*) |
| ⌘⇧P | Command palette |
| ⌘B | Compile now |
| ⌘. | Stop compile |
| ⌘⇧E | Export PDF… (the engine's PDF) |
| File › Export › Export Accessible PDF… | A tagged PDF for screen readers, and what is left for you to add (see *An accessible PDF*) |
| File › Export › Export as Web Page or E-Book… | The paper to read on a phone, an e-reader or in a browser (see *A web page or an e-book*) |
| ⌘P | Print… (the same bytes) |
| ⌃⌘P | Present: the PDF as slides (see *Presenting slides*) |
| File › Compare With… | The editor's text against the last commit, another commit, or another file or folder, the changes listed beside the marked PDF (see *Comparing with an earlier version*) |
| File › Version History… | Earlier saved versions of this file, what changed since, and restoring one (see *Going back to an earlier version*) |
| File › Check Before Submitting… | What TeX does not say before a paper goes out: words twice, notes left in, figures never mentioned, fonts not embedded (see *Checking a paper before submitting it*) |
| File › Export › Package for Submission… | The paper's source as an archive for arXiv or a journal (see *Packaging a paper for submission*) |
| ⌘Z | Undo (including an applied fix or capture insertion) |
| Esc / ⌃Space | Open the completion list explicitly (it also opens on its own — see below) |
| ↑ ↓ / Tab or Return / Esc | While the list is open: choose / insert / close |
| Tab / ⇧Tab / Esc | After inserting a snippet: next / previous placeholder / leave |
| Tab / ⇧Tab | Otherwise: indent / outdent the touched line(s) |
| ⌘⇧Space | Signature help for the command whose argument the caret is in |
| ⌘F / ⌘⌥F | Find… / Find and Replace… (native find bar in the editor) |
| ⌘⇧F | Find in Project… (all open documents and project files; Match Case, Whole Word, Regular Expression; Replace with a preview of each change) |
| ⌘Return | In Find in Project: replace the selected matches |
| ⌘G / ⌘⇧G | Find next / previous match of the find bar's search |
| ⌘E / ⌘J | Use selection for Find / jump to (center) the current selection |
| ⌘/ | Comment or uncomment the selected lines |
| ⌘-click / ⌘⇧D | Go to matching `\label`↔`\ref`, `\begin`↔`\end`, open `\input` file |
| ⌘-click / ⌃⌘J | Go to definition of a `\newcommand`/`\def`/`\DeclareMathOperator`/`\newenvironment` symbol, or of a citation key (its `.bib` entry) |
| ⌘⇧T | Go to symbol… (fuzzy picker over headings, environments and labels of the open and included documents) |
| ⌘⇧A | Select environment (innermost `\begin`…`\end` around the caret; again widens) |
| ⌘⇧W | Wrap selection in environment… |
| ⌘⇧B / ⌘I / ⌘U | Bold / emphasize / underline: wrap the selection in `\textbf{}` / `\emph{}` / `\underline{}` (`\mathbf` / `\mathit` in math mode) |
| ⌘⌥W | Wrap selection in command… |
| ⌃⌘B | Edit table… (the table around the caret as a grid; a new table when there is none) |
| ⌘⇧R | Rename symbol (`\label` key or user command across the open documents and the include tree; a citation key across the project's files) |
| ⌃⌘C | Add citation… (a DOI, arXiv link or BibTeX entry from the clipboard: looked up, added to the project's `.bib`, `\cite{key}` at the caret) |
| ⌘⇧] / ⌘⇧[ | Next / previous tab |
| ⌘' / ⌘⇧' | Next / previous problem of the project |
| ⌘⌥] / ⌘⌥[ | Next / previous occurrence within the selected Problems group |
| View › Toggle Project / Toggle Outline / Toggle Preview | Show or hide the project tree, the outline or the preview |
| ⌘⇧M | Toggle Problems panel |
| ⌘⌥C | Copy diagnostics as text |
| ⌘⌥L | Go to page… in the preview |
| Navigate › Next Page / Previous Page | Step the preview a page |
| ⌘⇧J | Reveal caret in preview |
| Click preview text | Go to its source |
| Drag over preview text, then ⌘C | Select and copy it (⌘A first takes the whole document) |
| ⌘= / ⌘- | Zoom preview in / out (×1.25, 25–400 %) |
| ⌘0 / ⌘9 | Preview actual size / fit width |
| ⌘⌥= / ⌘⌥- / ⌘⌥0 | Editor font size larger / smaller / reset (13 pt) |
| ⌘⇧N | Nearby Companion… (pairing, captures) |
| ⌘⌥P | Pin insertion point (capture destination) |
| File › Captures › Open Capture Proposal… | Open a capture proposal file (review sheet; Return approves) |
| ⌘⇧I | Toggle the Captures inspector (iPad captures, proposals, Insert at caret) |
| ⌘⇧U | Submit sample capture… (PNG/JPEG through the bridge) |
| ⌘⌥G | Convert the latest received capture |
| Edit › Restore Discarded Buffer | Bring back text discarded when opening another file |
| File › Resolve On-Disk Conflict… / Reload From Disk… / Restore Unsaved Snapshot… | File-state recovery (see *Projects*) |
| View › Show Preview Debug Status | Status word and display-list identity in the preview header |
| Help › FlashTeX Accessibility Help | Focus order, what VoiceOver reads, every command above |

Everything in this table is also reachable from the command palette (⌘⇧P) and
is read by VoiceOver; *Help › FlashTeX Accessibility Help* documents the focus
order of each pane.

## Vim mode

Settings › Typing › *Vim keybindings* (or View › Toggle Vim Keybindings, ⌃⌘V)
turns the source editor modal. The status bar shows `-- NORMAL --`,
`-- INSERT --`, `-- VISUAL --` / `-- VISUAL LINE --`, and the `:` or `/` line
as you type it; the caret is a block outside insert mode.

**Supported**

- Modes: normal, insert (`i a I A o O s S c C`), visual (`v`), visual line (`V`),
  `r{char}`. Esc or ⌃[ returns to normal. Selecting with the mouse enters
  visual mode.
- Insert mode is the ordinary editor: input methods, dead keys, completion,
  snippets and signature help work as usual; only Esc is taken (and not while
  a composition is in progress). ⌘-shortcuts always work.
- Counts; motions `h j k l w b e W B E 0 ^ $ gg G { } ( ) f F t T ; , % H M L`,
  ⌃D ⌃U ⌃F ⌃B (`%` also jumps between `\begin` and `\end`).
- Visual-row motions `gj gk g0 g^ g$`: one *screen* row rather than one logical
  line. Line wrapping is on by default, so a wrapped paragraph is many rows but
  one line, and plain `j` jumps over all of it; `gj` moves the way the text
  looks. They keep their own remembered column, so mixing `j` and `gj` does not
  make either drift, and they take counts and operators (`3gj`, `dgj`). With
  wrapping off — or on a line that does not wrap — `gj` is exactly `j`.
- Operators `d c y > <` with motions, `dd cc yy >> <<`, and text objects
  `iw aw i( a( i[ a[ i{ a{ i" a" i$ a$` (inline math) and `ie ae` (LaTeX environment).
- `x X D C Y p P J u ⌃R . ~`, marks `m a` / `'a` / `` `a ``, registers `"a`–`"z`
  and `"+` / `"*` (system clipboard).
- `/` `?` search with incremental preview, `n N *` (smart-case; the term is
  shared with the find bar, so ⌘G continues it).
- `:w :q :q! :wq :x :e file :%s/a/b/g :s/a/b/ :noh :set nu :set nonu`.
- `u` / ⌃R are the editor's normal undo: one step per insert session, one per operator.

**Not yet**

- `.` does not repeat visual-mode changes; `o`/`cw` followed by typing are two undo steps.
- No `gu gU gq =`, no `ip ap it at iS aS` objects, no regular expressions in
  `/` and `:s` (literal text), no `:g`, macros (`q`), jump list (⌃O / ⌃I),
  block mode (⌃V), replace mode (`R`), or key mappings / `.vimrc`.
- Marks do not move with edits above them.

## Not yet supported

- Durable (ledger) undo history: it needed the preview-controller helper,
  which the app no longer runs. ⌘Z undoes within a session only, and a
  Find in Project replace in files that were not open is undone from
  *File › Version History…*, a file at a time.
- Notarization: the app is ad-hoc signed, hence the right-click › Open step on
  first launch of a browser download.
- Capture-conversion providers other than xAI (the provider seam is documented
  in `docs/extensibility.md`; an on-device model is a later goal).
