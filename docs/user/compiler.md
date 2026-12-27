# The `flashtex` command line, and building from source

`flashtex` builds, checks and watches a LaTeX project on FlashTeX's engine,
the same engine the Mac app's preview runs. It is pdfLaTeX-compatible by
default (the PDF it writes is the one pdflatex writes) and
XeLaTeX-compatible in Unicode mode.

```sh
flashtex new article my-paper           # a paper to start from; flashtex new alone lists the templates
flashtex build main.tex                 # main.pdf next to it: the PDF pdflatex writes
flashtex build paper -o out.pdf         # a directory: its one file with \documentclass, or main.tex
flashtex build main.tex --mode unicode  # Unicode mode (XeTeX): fontspec, unicode-math, system fonts
flashtex build main.tex --no-tools      # without bibtex, biber and makeindex
flashtex check main.tex [--json]        # TeX's diagnostics: file:line:col: severity: message; exit 1 on an error
flashtex watch main.tex [--interval MS] # rebuild on every change, one warm engine; Ctrl-C stops
flashtex preview main.tex --open        # the pages in a web browser, updated as you save
flashtex lsp                            # a language server: FlashTeX in VS Code, Neovim, Helix, Emacs…
flashtex diff old.tex new.tex [-o d.pdf] # what changed, marked on the new PDF; exit 0 same, 1 different
flashtex diff --git HEAD~3 [main.tex]   # a revision against the working tree, the repository untouched
flashtex web main.tex                   # the paper as one web page, main.html
flashtex web main.tex --reflow          # as text that fits the screen; -o main.epub: an e-book
flashtex accessible main.tex            # a tagged PDF for screen readers, and what is left for you to do
flashtex image main.tex --figure fig:a -o a.svg  # one figure, a formula or a page as SVG or PNG
flashtex bib main.tex [-o cited.bib]     # what is wrong with the works it cites; a .bib of just those
flashtex count [main.tex]               # how many words, by section; no TeX needed
flashtex missing [main.tex] [--install] # packages it loads that this TeX Live lacks, and what installs them
flashtex fmt [main.tex|refs.bib|dir] [--check]   # indent and tidy the source, without changing the PDF
flashtex build main.tex --no-progress   # no progress line (also: --progress, -q/--quiet)
flashtex licenses                       # the licences and the engine's GPL source offer
flashtex --version
```

`flashtex` (crates/flashtex-build) is MIT and holds no engine code. It
starts an **engine host** as a separate program and talks to it over the
display-list-v3 socket, as the Mac app does (DESIGN.md §3):
`flashtex-host` (crates/flashtex-engine, a translation of pdfTeX) for
Classic mode and `flashtex-host-unicode` (crates/flashtex-xetex, a
translation of XeTeX) for Unicode mode. The hosts are GPL-2.0-or-later; see
[Licences and source](#licences-and-source).

Until retirement stage S7 this program was called `flashtex-v3`, and
`flashtex` was the old engine's command line (crates/flashtex-cli), which
was deleted with that engine (DESIGN.md §10, row D5; RQ6). The old CLI's
`supported`, `worker`, `fonts`, `manifest`, `packages` and `install-cli`
subcommands, its `--font-dir`, `--v2`, `--timing` and `--strict` flags, its
`flashtex-check/1` report and its helper binaries (`flashtex-render`,
`flashtex-compiler`, `flashtex-pdf`, `flashtex-pdf-exact`) went with it.

## What each command does

- `new` makes a folder with a paper to start from; see
  [Starting a paper](#starting-a-paper).
- `build` compiles as latexmk would. It runs bibtex, biber and makeindex
  when the document needs them, and as many passes as the `.aux` asks for.
  The PDF is byte-identical to pdflatex's apart from the dates and the
  document ID. Only the PDF goes
  into the project: the `.aux`, `.log` and the rest go to a fresh private
  directory under the system's temporary directory (mode 0700 on Unix),
  removed at the end, so concurrent runs never share one. The PDF goes to
  `-o`, else next to the main file.
- `check` compiles and prints TeX's diagnostics (`diag-v1`) as
  `file:line:col: severity: message`, or one JSON object a line with
  `--json`. It also reports the external tools: what bibtex, biber or
  makeindex found (`I didn't find a database entry for "knuth"`), a failed one
  as an error, and one the document needs but that could not run (its database
  is missing) as a warning.
- `watch` keeps one warm host for the session and builds again when a
  source changes (checked every `--interval` ms, default 500, settled for
  200 ms); the PDF it writes is not a source. A save made while a build runs
  is built next, and a host that crashes is started again at the next build.
- `preview` shows the document in a web browser and updates it as you save;
  see [A live preview in the browser](#a-live-preview-in-the-browser).
- `image` makes pictures of pages, figures and formulas; see
  [As a picture](#a-page-a-figure-or-a-formula-as-a-picture).
- `lsp` is for editors to start, not people; see
  [In your editor](#in-your-editor).
- `diff` typesets two versions and shows what changed on the pages; see
  [Comparing two versions](#comparing-two-versions).
- `pack` makes the archive to submit a paper with, and typesets it to prove
  it; see [Packing a paper for submission](#packing-a-paper-for-submission).
- `proofread` lists what to look at before a paper goes out that TeX does
  not say; see [Proofreading a paper](#proofreading-a-paper).
- `accessible` writes a PDF that a screen reader can read; see
  [An accessible PDF](#an-accessible-pdf).
- `count` counts the words, by section; see
  [Counting words](#counting-words).
- `fmt` indents and tidies `.tex` files in place; see
  [Formatting the source](#formatting-the-source).
- `licenses` prints this program's licence, the hosts' licences and where
  their source is; `licenses --third-party` prints the licences of the Rust
  crates `flashtex` links.
- `--version` prints `flashtex <version> (<revision>)`.

The target is a `.tex` file, a directory (its one file with
`\documentclass`, or `main.tex`), or nothing (the current directory).

Exit status: 0 on success, 1 on a TeX error or when no PDF was written, 2
for a usage error. `diff` follows diff(1) instead: 0 when the versions are
the same, 1 when they differ, 2 for trouble; `fmt --check`, `proofread`
and `accessible` likewise: 1 when a file would change, or when something was found; `count`
gives 1 when there are more words than `--limit`.

### Starting a paper

```sh
flashtex new                            # what there is to start from
flashtex new talk my-talk
flashtex new thesis ~/thesis --title 'On X' --author 'Ada Müller'
flashtex new ~/group-template my-paper  # a folder of your own
```

The templates are `article`, `conference` (two columns, in IEEE's class),
`thesis` (a file for each chapter), `homework`, `notes`, `talk` (Beamer),
`poster` (A1), `letter` and `cv`. Each is a short document that typesets
without a warning, with one of each thing you are likely to need, such as an
equation, a table and a citation, to change or delete. With no template named
it is an `article`. The title is the folder's name unless `--title` says another.

A template can also be a folder of your own, such as your group's: all its
files are copied but those that start with a point (`.git`). In its `.tex`,
`.bib`, `.sty` and `.cls` files, `{{title}}` and `{{author}}` become the title
and the name.

Nothing is ever written over: when one of the files is there already, `new`
says which and writes none.

### A live preview in the browser

```sh
flashtex preview                       # prints the address to open
flashtex preview paper.tex --open      # and opens it in the default browser
flashtex preview --editor "subl"       # a double click opens the place in Sublime Text
flashtex preview --port 8000           # the same port each time, for an SSH tunnel
```

`preview` is the Mac app's preview for every other system: keep your own
editor, save, and the page changes in the browser, on Linux, Windows and
macOS and over SSH. It keeps one engine host for the session and typesets
again from the page you edited, so most edits show in well under a second,
in long documents too. Nothing is written into the project. Ctrl-C ends it.

- **The pages** are drawn from the PDF the engine wrote, sharp at any zoom.
  Their text can be selected, copied and found with the browser's own find,
  and links and references work.
- **Double-click a word** to see the file and line it was typed in, and to
  open it in your editor. `--editor` takes a command: `code`, `cursor`,
  `subl`, `zed`, `emacsclient`, `gvim`, `kate`, `texstudio` and JetBrains'
  are given the line in their own way; any other gets `+LINE FILE`, or
  whatever you write with `{file}`, `{line}` and `{column}`
  (`--editor "my-open {file} {line}"`). Without `--editor`, a preview started
  in VS Code's terminal opens VS Code. `--editor none` opens nothing.
- **Follow edits** (on by default) scrolls to the place you just changed and
  marks it.
- **Errors and warnings** are listed with their file and line; click one to
  go there. While TeX cannot make a page, the last good pages stay.
- **PDF** downloads the file `flashtex build` would write.
- **Present**, for pages wider than high (as beamer makes them), shows them one
  at a time, full screen, with the keys and the speaker's window of
  [a talk on the web](#as-a-web-page). Your notes are in it, and what you save
  shows on the slide it is on, so a talk can be put right while you rehearse
  it, or a minute before.

The preview answers only this computer (127.0.0.1), and only at the address
it prints, which holds a random key; anyone who has that address on this
computer can read the document, so do not share it. The address changes each
time.
From another machine, use a tunnel: `ssh -L 8000:localhost:8000 server`, run
`flashtex preview --port 8000` there, and open the address it prints in the
browser here.

It shows what is saved, not what is typed and not yet saved: turning on your
editor's auto-save makes it follow your typing, and so does running it from
the editor itself:

### As a web page

```sh
flashtex web                           # paper.html next to paper.tex
flashtex web paper.tex -o site/index.html --title "My paper"
```

`flashtex web` writes the document as one web page: a single file to put on
your site, send by e-mail or open on a phone. The pages look as in the PDF,
since they are drawn from the one `flashtex build` writes, sharp at any zoom,
and as wide as the screen allows. Their text can be selected, copied and
found; links and references work; with `hyperref`, a **Contents** menu lists
the sections. Printing it gives the document's own pages.

The file holds everything it needs: it loads nothing over the network, and
it works where scripts are turned off. It is larger than the PDF (a page of
text is 50 to 110 KB, a third of that as web servers send it). The title is
the PDF's own (`pdftitle`), else what `\title` says, else the file's name.
The page also says which language it is in, so that screen readers pronounce
it right and browsers offer to translate it: hyperref's `pdflang`, else the
main language you load with babel, polyglossia or ctex.

To put a paper on GitHub Pages, for instance, run
`flashtex web paper.tex -o docs/index.html` and commit the file.

**A talk** (pages wider than high, as beamer makes them) has a **Present**
button: one slide at a time, full screen, in any browser, with nothing to
install and no network. Links between slides work, a presenter's remote does,
and so do taps and swipes on a phone. `talk.html#slide-5` opens the show at
the fifth slide.

| Key | |
|---|---|
| Space, →, ↓, Page Down, Return, click | Next |
| ⇧Space, ←, ↑, Page Up, Delete, right click | Previous |
| Home / End | First / last slide |
| a number, then Return | Go to that slide |
| B or . / W or , | Black / white screen; the next key brings the slide back |
| S | Open or close the speaker's window |
| T / R | Pause / reset its clock |
| F | Full screen on or off |
| Esc | End the show |

The speaker's window has this slide, the next one, a clock and your notes.
With a projector: press S, drag the window with the slides to the projector
and press F there; the keys work in both windows. The notes are the
`\note{…}`s in the source, matched to slides as in the
[Mac app](gui.md#presenting-slides). `flashtex web` puts them in the file only
when you ask: whoever has the page could read them.

```sh
flashtex web talk.tex                  # to give away: no notes in it
flashtex web talk.tex --notes -o my-talk.html   # to speak from
```

### A page that reflows, and an e-book

```sh
flashtex web paper.tex --reflow        # paper.html: text as wide as the screen
flashtex web paper.tex -o paper.epub   # an e-book, for a reader or a phone
```

On a phone the pages of a PDF are too wide to read. `--reflow` writes the
paper as an ordinary web page: the text fills the screen at any size, the
reader's browser makes the letters larger, and it is dark where the reader's
system is. It is one file, as above, that loads nothing. An output that ends in
`.epub` is an e-book (EPUB 3) with a file for each chapter or section.

- Headings, lists, theorems, tables, footnotes, listings, algorithms, contents
  and references are what they are in the paper, since LaTeX itself says so:
  the paper is typeset with its tags, as
  [`accessible`](#an-accessible-pdf) does, and your own macros need no
  translation. The paper itself is not changed.
- **Formulas and pictures** are drawn as in the PDF, as large as the text around
  them. Copying some text from the web page copies its formulas as LaTeX, and a
  screen reader is given the same.
- **Figures and tables** stand after the paragraph that first mentions them,
  footnotes at the end with a link back.
- What the paper fixes to a page's look is left to the reader: the fonts, page
  breaks, page numbers and hyphens. A reference by page (`\pageref`) still says
  the PDF's page.
- The language is the paper's own, or `--lang TAG`, and the title as for the pages.

It needs what `accessible` needs, TeX Live 2025 or later, and cannot take
Beamer's slides. LaTeX's tags take time: a paper with many formulas is
typeset several times slower than by `build`. Packages that do not know of tags
yet may lose their text or report an error; `web` says so, with the page.

For an editor, `--overlay LIST` takes some files' text as it is not saved yet,
as for [`diff`](#comparing-two-versions), with or without
`--reflow`, and `--progress` prints a line as each stage begins
(`flashtex: web: typesetting`, `… reading`).

### A page, a figure or a formula as a picture

```sh
flashtex image paper.tex --figure fig:setup -o setup.svg
flashtex image --math '\int_0^\infty e^{-x^2}\,dx' -o integral.png
flashtex image talk.tex --pages 1,4-6 -o slide.png
flashtex image plot.pdf -o plot.svg
```

For slides, a web page, a poster or a message. The ending of `-o` says what to
write. An **SVG** has the letters as shapes, so it needs no fonts and is sharp at
any size. A **PNG** has 300 dots an inch, or `--dpi N`, and says so in the file, so
that a word processor shows it as large as on paper. `--transparent` leaves out
the white behind it.

- `--figure LABEL` takes one figure or table of the paper, by its `\label`, without
  its caption. A part of a figure (`subfigure`) can have its own.
- `--math FORMULA` and `--tex LATEX` typeset what you give them. In a paper's folder,
  or after its name, they do so with its packages, macros and fonts; elsewhere
  with amsmath, amssymb, graphicx and xcolor. Write `'…'` around it, not `"…"`, so
  that the shell leaves the backslashes alone.
- Otherwise it takes the pages, all or `--pages 1,4-6`, each in a file of its own
  when there are several: `slide-01.png`. `--crop` leaves out the empty space
  around what a page has; its page number is part of that. A PDF that is there
  needs no TeX.

A figure or a formula is typeset by itself, after the paper's preamble: what the
paper defines or counts after `\begin{document}` is not known there, so a `\ref`
or `\cite` inside it is not resolved. When TeX finds an error in it, no picture is
written. The paper itself is never changed. The exit status is 0, or 1 when
there was an error.

### In your editor

`flashtex lsp` puts the engine into any editor that speaks the Language
Server Protocol. The document is typeset while you type, before you save, so
that TeX's own errors and warnings appear on the lines they are about. It
also gives:

- **completion** of labels (with the section or caption they stand for),
  citation keys (with author, year and title), commands and environments of
  LaTeX, of the packages you load and of your own, files and packages;
- **format document** (and selection): what `flashtex fmt` does, by the
  editor's own indentation settings, in `.bib` files too;
- **quick fixes**: load the package a command or environment is of, change a
  misspelled command, environment, label or citation key to the one that was
  meant, write `\_` for a `_` in the text, and in VS Code
  [install what is missing](#installing-what-is-missing);
- **proofreading as you write**: of what
  [`flashtex proofread`](#proofreading-a-paper) finds, all that the text
  itself shows. A word written twice, a `\label` before its `\caption` and
  `"quotes"` that print the wrong way round are marked, each with a quick
  fix; figures the text never mentions and notes left in are only hinted at,
  as a paper being written has some. The initialization option
  `"proofread": false` turns it off, and this too:
- **the bibliography checked as you write it**: in the `.bib` files, what
  [`flashtex bib`](#checking-the-bibliography) finds, with quick fixes for a missing
  comma, a bare `&` and `et al.`;
- **hover** on a reference, a citation or a command to see what it is, and on
  a formula or a reference to one to see it typeset, or on a picture's file
  name or a reference to its figure to see the picture and its size, where
  the editor shows pictures (VS Code; another client asks for them with the initialization
  option `"pictures": true`);
- **the printed numbers**: what a reference, a citation or a label prints
  (`3`, `(2.1)`, `[4]`, `Knuth 1984`) is shown after it, where the editor
  shows inlay hints, and with the page on hover and in completion. It follows
  the typing. The initialization option `"numbers": false` turns the hints
  off; citations made by biblatex have none;
- **go to definition**, **find references** and **rename** for labels and
  citation keys, across all files of the document;
- an **outline** of sections, with each one's words, figures, tables and slides, and **folding** of
  the preamble, sections, environments and long comments;
- **links** from the names of files (chapters, pictures, bibliographies, your
  own packages) to the files;
- the **live preview**, in the browser as with `flashtex preview`, but
  following what you type and not only what you save. A double click on the
  page goes to the place in the editor.

The document's main file is the one with `\documentclass`: the file itself,
or one in its folder or the four above it. When it is not found or it is the
wrong one, start the file with a line such as `% !TEX root = ../main.tex`.

Four commands can be bound to keys: `flashtex.preview` opens the preview,
`flashtex.showInPreview` goes to the cursor's place in it,
`flashtex.build` writes the PDF next to the main file, and `flashtex.export`
another file: with a second argument `{"to": "web"}` a
[page that reflows](#a-page-that-reflows-and-an-e-book), with `epub` an e-book,
with `pages` a [web page of the pages](#as-a-web-page), and with `accessible` an
[accessible PDF](#an-accessible-pdf) (`"headerRows": 1` when each table's first
row is its headings). `{"to": "compare"}` marks
[what changed](#comparing-two-versions) since the last commit, or since
`"since"`, a commit, tag or branch, or `"with"`, another main file, and answers
with the changes and their lines; `{"to": "pack"}` makes the
[archive to submit](#packing-a-paper-for-submission), `"stripComments": true`
without the comments. Each is of the text as it is in the editor.
Nothing else is ever written into your project. The options are those of `build` (`--mode`,
`--no-tools`, `--host`), `--port N` for the preview's port, and `--preview`
to open the preview with each document.

**Neovim** (0.11 or later), in `init.lua`:

```lua
vim.lsp.config('flashtex', {
  cmd = { 'flashtex', 'lsp' },
  filetypes = { 'tex', 'plaintex', 'bib' },
  root_markers = { '.git' },
})
vim.lsp.enable('flashtex')

local function flashtex(command)
  return function()
    local at = vim.lsp.util.make_position_params(0, 'utf-16')
    vim.lsp.buf_request(0, 'workspace/executeCommand', { command = command, arguments = { at } })
  end
end
vim.keymap.set('n', '<leader>lv', flashtex('flashtex.preview'))
vim.keymap.set('n', '<leader>ls', flashtex('flashtex.showInPreview'))
```

**Helix**, in `languages.toml`:

```toml
[language-server.flashtex]
command = "flashtex"
args = ["lsp", "--preview"]

[[language]]
name = "latex"
language-servers = ["flashtex"]
```

**Emacs** (29 or later, with Eglot), in `init.el`; `M-x eglot` in a `.tex`
file then starts it:

```elisp
(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs
               '((latex-mode LaTeX-mode tex-mode bibtex-mode) . ("flashtex" "lsp" "--preview"))))
```

**VS Code** has an extension, [`editors/vscode`](../../editors/vscode/README.md),
with the preview in a panel beside the source. It is not in the Marketplace
yet; build and install it with:

```sh
cd editors/vscode
npm ci
npm run package
code --install-extension flashtex-*.vsix
```

### Comparing two versions

```sh
flashtex diff old.tex new.tex             # two files: new-diff.pdf next to new.tex
flashtex diff v1/ v2/ -o changes.pdf      # two project directories
flashtex diff --git HEAD~3                # HEAD~3 against the working tree, in the current directory
flashtex diff --git v1.0 paper/main.tex   # a tag against the working tree's paper/main.tex
flashtex diff old.tex new.tex --json      # one JSON object a change, for scripts
```

`diff` builds both versions as `build` does (bibtex and the rest included;
the two in parallel), then compares them **on the typeset pages**, word by
word in reading order, so it sees what a reader sees: a sentence that
reflows the next fifty pages is one change, not fifty pages of them.

The output is the NEW version's PDF exactly as `build` writes it, with the
changes appended as standard PDF annotations (an incremental update: the
original bytes come first, untouched, and its links, outline and metadata
keep working). Preview, Acrobat, browsers and other viewers show them, and
they can be hidden, listed or removed like any reviewer's comments:

- **yellow highlight**: an added or changed word; a changed one's note says
  what it was (`Was: …`);
- **red caret**: something removed, the removed text in its note;
- **blue highlight**: a number that looks renumbered, not edited (an
  equation, section, figure, citation or page number, as an insertion
  shifts them);
- **orange frame**: a figure added or changed (`Figure changed: a.png →
  b.png`), with a caret where one was removed.

The summary on stdout gives the number of changes, then one line a change
(its page, its file and line in the new version, the old text and the new,
shortened):

```text
4 changes: 2 changed, 1 removed, 1 figure changed
page 1, main.tex:12: removed: "This sentence will be deleted entirely from the text."
page 1, main.tex:15: changed: "+" → "−"
page 1, results.tex:7: changed: "7" → "9"
page 1, results.tex:18: figure changed: img-a.png → img-b.png
```

Renumbered lines come last, at most ten of them. Passages that only moved
(a float or a footnote placed elsewhere, the same words) are counted in a
note and not marked. `--json` prints one object a line instead:
`{"kind","page","boxes":[{"page","rect":[x0,y0,x1,y1]}],"old","new","old_page","file","line"}`,
with `kind` one of `added`, `removed`, `changed`, `renumbered`, `moved`,
`figure added`, `figure removed`, `figure changed`. Boxes are in PDF points
from the page's lower-left corner, the way annotation rectangles are. A
change in what a class or a tool makes, such as the table of contents, has no
`file` and `line`.

What is compared, and what is not:

- The text as typeset, ligatures spelled out (ﬁ is `fi`), math symbols by
  their names in the font, accents combined. Fonts with no Unicode map are
  read by their glyph names. Hyphenated words are joined across lines,
  columns and pages, so a word hyphenated in one version and not the other
  is no change.
- Chinese and Japanese, written without spaces, are compared character by
  character, so one changed character is one change, not its line.
  Right-to-left text (Hebrew, Arabic) is compared, and reported, in
  reading order.
- Text turned by a quarter or half (a rotated label or table, vertical
  Chinese or Japanese) is read along its own direction, so its words are
  words. At any other angle it is compared letter by letter.
- Running heads, feet and page numbers are recognised (a line at the top
  or bottom of the page set apart from the text that recurs or holds the
  page's number) and left out, so they never count as changes.
- Images are compared by content (a hash of the file, and which page of a
  PDF image) and by their size on the page, not by where they are or what
  the file is called: a figure that floats to another page, or a file
  renamed with the same content, is no change.
- Not compared: colours, fonts and sizes (a word made bold is the same
  word), positions (a paragraph moved by a page is the same), vector
  graphics (TikZ drawings are compared by their text only), and
  annotations.

**Unicode mode** (XeLaTeX documents: fontspec, unicode-math, polyglossia,
xeCJK) is compared too, but the words are read differently: the engine's
export there sends no display list, so `diff` reads them from the PDF
itself, its pages' text operators, each glyph's text from its font's
`/ToUnicode` map (a ligature's several letters; Arabic contextual forms as
their letters) and its width from the font's `/W`. So in Unicode mode:

- a glyph the PDF gives no Unicode text for is compared by its font and
  glyph id (`⟨Font:123⟩`), and `diff` says how many there were;
- an included image is named by its size (`an image 85×85 pt`), not its
  file; an included PDF or drawing with no text is one image, and the text
  of one with text is compared as text;
- page numbers are told apart by the PDF's page labels (hyperref writes
  them), else by position;
- refused, with a message and exit 2: fonts with any encoding but
  `Identity-H` and `Identity-V` (vertical writing), which XeTeX does not
  write but other producers may; Unicode is never guessed.

Text TeX could not typeset (a missing font is a TeX error, its text left
out of the PDF) is not there to compare; the TeX-errors warning on stderr
says so.

`--git REV` compares REV against the working tree. REV is anything
`git rev-parse` reads (`HEAD`, `HEAD~3`, `v1.0`, a branch, a commit); it is
never read as an option, so `--git --output=x` is an error. The revision's
files are copied out with `git cat-file` into a private temporary directory
and built there: the repository, its index, its working tree and its
stashes are never touched, and nothing is written to `.git`. They are the
files as Git stores them: submodules are left out, and a file kept in Git
LFS is only its pointer. The target
(default: the current directory) is resolved in the working tree and the
same path is used in REV; a target missing in REV, a directory that is not
in a Git repository, or an unknown revision is an error (exit 2).

Options: `-o`/`--output` (default `<main>-diff.pdf` next to the new main
file), `--json`, `--mode`, `--no-tools`, `--host` as for `build`, and
`-q`/`--quiet` to drop the `flashtex: wrote …` line on stderr. The two
versions must each build to a PDF; TeX errors in either are reported as
warnings on stderr and the comparison goes ahead with what was typeset.

For an editor (the Mac app's **File › Compare With…** uses them):

- `--overlay LIST` compares the new version as an editor holds it, unsaved
  edits included. LIST is a file of pairs, each part ended by a NUL byte:
  a path relative to the new version's folder, then a file holding that
  path's text. The new version is compiled from a private copy of its
  folder (links to its files, and to the files beside it, with the listed
  ones written in), removed at the end: nothing in the project is written.
  A path that is absolute, has `..` or names `.git` is an error (exit 2);
  one not on disk is added (a file not saved yet). With `--git`, REV still
  comes from the project's repository.
- `--old-overlay LIST` does the same for the old version. Naming the project
  twice, `flashtex diff paper.tex paper.tex --old-overlay LIST`, compares it
  with earlier texts of its own files. Not with `--git`.
- `--progress` prints a line on stderr as each stage starts or ends:
  `flashtex: diff: preparing`, `typesetting`, `typeset OLD` and
  `typeset NEW` (in the order they finish), `comparing`, `marking`.
- SIGINT, SIGTERM or SIGHUP end the run with its hosts, and remove its
  private directories.

The comparison costs little next to the two builds, which run in parallel:
for two 510-page versions it took about 0.1–0.2 s of a 10 s run, against
about 9.5 s for one `build`.

### Packing a paper for submission

```sh
flashtex pack                                  # paper.zip next to paper.tex
flashtex pack paper.tex -o source.tar.gz       # a .zip, .tar.gz or .tgz
flashtex pack --strip-comments                 # without the comments
flashtex pack --add README.md --add data.csv   # with files the paper does not read
```

`pack` makes the archive arXiv and journals ask for: the paper's source,
with the files its compile really read and nothing else. It typesets the
paper as `build` does, asks TeX for the list of files it read, and packs:

- the project's own files, under their paths, `.bib` and `.bst` included;
- what bibtex, biber and makeindex made (`.bbl`, `.ind`), so that nobody
  needs to run them again;
- styles and other files from your own TeX tree (`~/texmf`), which others
  do not have. TeX Live's own files are left out.

Then it **typesets the archive's files by themselves** in a private
directory, without running bibtex or any other tool, and writes the archive
only if that gives the same pages, no new error, and reads nothing else
from this computer. So a paper that depends on a file outside the project,
by its full path say, is caught here and not by the submission system.

The list on stdout names every file packed, then those of the project the
paper does not use. Warnings go to stderr: comments left in the source,
names with characters arXiv refuses, a program the paper runs through
`\write18` (submission systems do not run any), LaTeX asking for another
run.

`--strip-comments` takes the comments out of the project's `.tex` files:

- a comment on a line of its own goes with its line; one after text leaves
  its `%`, which TeX needs to skip the line's end;
- the `comment` environment (of the `comment` and `verbatim` packages) and
  anything after `\end{document}` go too;
- a `%` that is not a comment stays: `\%`, and those in `\verb`, `\url`,
  `verbatim`, `lstlisting`, `minted` and environments the paper defines like
  them; so do `% !TEX` lines;
- a file that gives `%` another meaning (`\catcode`) is left as it is, with
  a warning. Text inside `\iffalse … \fi` stays.

Your own files are never changed. If the paper comes out different without
its comments, nothing is written.

In Unicode mode, fonts set in `flashtex.toml` are refused: only FlashTeX
reads that file, so set them in the paper instead.

Files above the paper's folder (`../figures/plot.pdf`) are packed with
their paths, so the main file then sits in a folder of the archive; `pack`
says so, as some systems want it at the top.

`--json` prints one object: `archive`, `bytes`, `pages`, `files` (each a
`path`, `bytes` and `from`: `project`, `tool`, `tree` or `added`),
`left_out`, `comments`, `comments_removed` and `warnings`. The exit status
is 0 when the archive was written, 1 when not, 2 for a usage error.

For an editor, `--overlay LIST` packs the project with some files' unsaved
text, as `diff` compares it, and `--progress` prints `flashtex: pack:
typesetting` and `flashtex: pack: checking` on stderr as those start.

### Proofreading a paper

```sh
flashtex proofread                # the paper in this folder
flashtex proofread paper.tex --dpi 300
```

`proofread` typesets the paper as `build` does, writes nothing, and lists
what a reader, a referee or a publisher would trip over:

```text
paper.tex:52: the reference fig:setup is not defined: it prints as ??
paper.tex:31: the text never refers to this figure (fig:photo)
sections/intro.tex:4: “the the”: the word is there twice
page 3: photo.png has 640 × 480 pixels for 6.0 × 4.5 inches: 107 dots per inch
page 4: plot.pdf: a Type 3 font (DejaVuSans): some publishers refuse them; in Matplotlib set pdf.fonttype to 42
5 things to look at.
```

From TeX's own report:

- errors;
- references and citations that print as question marks, labels defined
  twice;
- lines that stick out into the margin by 5 pt or more.

From the paper's own `.tex` files, comments, formulas and verbatim text left
out:

- a word written twice in a row, also over the end of a line;
- notes and filler left in: `TODO`, `FIXME`, `XXX`, `TBD`, `???`, `\todo`,
  `\lipsum`, `[citation needed]`, the `draft` option, `showkeys`;
- figures and tables with a caption that the text never refers to, or that
  have no label (not in Beamer slides);
- a `\label` before its `\caption`, whose `\ref` gives the section's number;
- in the bibliography: what BibTeX found missing (`knuth84 has no journal`,
  a warning otherwise only in its log), and a work cited under two keys, so
  that the list has it twice;
- `"word"`, which prints two closing quotation marks (English only: `"` is
  a shorthand in German and others).

From the PDF:

- fonts that are not embedded, and Type 3 fonts, with the figure they come
  from;
- pictures with fewer than 150 dots per inch at the size they are printed
  (`--dpi N` for another limit).

The rules stay silent where they cannot be sure, so an empty list does not
prove there is nothing left; spelling and grammar are not looked at.

`--json` prints one object a line: `kind`, `message`, and where it is known
`file` and `line`, or `page`. The kinds are `error`, `undefined`,
`label-twice`, `in-the-margin`, `repeated-word`, `leftover`, `unmentioned`,
`label-before-caption`, `bibliography`, `quotation-mark`,
`font-not-embedded`, `type-3-font` and `low-resolution`. `--overlay LIST`
reads some files' unsaved text, as `diff` does, and `--progress` prints
`flashtex: proofread: typesetting` and `flashtex: proofread: reading` on
stderr.

### An accessible PDF

```sh
flashtex accessible paper.tex       # paper-accessible.pdf
flashtex accessible paper.tex -o out.pdf --title "On trees" --header-rows 1
```

An ordinary PDF is only marks on a page. In a *tagged* one each heading, list,
table, formula and picture is named as what it is, so that a screen reader can
read the paper out in order and jump about in it. Many universities, funders and
public bodies ask for one, usually by the name of the standard, PDF/UA.

LaTeX can write such a PDF, when a paper opens with the right
`\DocumentMetadata`. `accessible` typesets the paper so from a private copy: the
paper itself is not changed. It marks the lines that LaTeX leaves without a tag
(in tables, over footnotes) as decoration, writes the PDF, and lists what only
you can give:

```text
the PDF has no title, which is what a reader hears first: \title{…} and \maketitle give it one, or --title
paper.tex:31: plot.pdf has no description: \includegraphics[alt={what it shows}]… (or artifact, when it is only decoration)
page 2: a heading of level 3 right after one of level 1: a reader who goes by headings looks for the missing one
pages 3 and 4: nothing says which cells of this table are its headings: --header-rows 1 when each table's first row is
pages 1, 2 and 5: “Knuth, 1984” is #00ff00 on white, a contrast of 1.3 to 1, and small text needs 4.5: #008a00 has it
5 things left to do.
```

- **Pictures** need a description in words, `alt={…}`, for `\includegraphics` and
  for `\begin{tikzpicture}` alike. It stays in the paper; an ordinary build
  ignores it. `artifact` in its place says that a picture is only decoration.
- **Tables**: `--header-rows N` says that the first N rows of every table are its
  headings.
- **The language** is the one the paper gives to babel or polyglossia, else
  English; `--lang en-GB` says another. A reader's voice depends on it.
- **Colours**: text must stand out from what is behind it for people who see
  less well, or read in the sun. The contrast is counted as the web's rules
  (WCAG 2, level AA) do, from 1 to 21: text needs 4.5, and large text 3. All text
  from 14 points on counts as large here; the rules say so of bold text only, and
  of other text from 18 points on. Links are often the culprits: `\hypersetup{citecolor=…}`. Text on a picture or
  a shading is not judged, nor is a watermark.
- It also names errors that only this PDF has (some packages do not know of tags
  yet), text or drawings left without a tag, and fonts that are not embedded or
  do not say which characters they have.

A paper that has a `\DocumentMetadata` of its own is typeset as that says, and
then `--lang`, `--title`, `--header-rows` and `--standard` belong there. The PDF
is meant for PDF/UA-1; `--standard ua-2` is the newer standard, for PDF 2.0.
LaTeX spaces some things a little differently with tags on, so lines and pages
can break elsewhere than in the ordinary PDF.

No program can tell whether a description is a good one, or whether the order
makes sense, so an empty list does not prove that a PDF is accessible. A checker
such as veraPDF or PAC says whether it keeps to the standard. This takes TeX Live
2025 or later, or FlashTeX's own packages, and Beamer's slides cannot be tagged yet.
LaTeX keeps all the tags of a paper in TeX's memory, which is too small for a book of
some hundred pages full of formulas; its chapters fit, one at a time (`\includeonly`).

Some things that fail with LaTeX's tags are made to work: `\begin{enumerate}[(a)]`
and enumitem's `shortlabels`, commutative diagrams (tikz-cd) in a displayed
formula, a `proof` environment that ntheorem defines, and siunitx's `S` columns, whose
numbers were read out with a line from elsewhere.

`--json` prints one object a line: `kind`, `message`, and where it is known
`file` and `line`, or `page`. The kinds are `error`, `no-title`,
`no-description`, `heading-level`, `table-headings`, `untagged`,
`font-not-embedded`, `font-without-text` and `low-contrast`. The exit status is 0 when nothing
is left to do, 1 when something is, and 2 when no PDF was written. `--overlay
LIST` reads some files' unsaved text, as `diff` does, and `--progress` prints
`flashtex: accessible: typesetting` and `flashtex: accessible: reading` on
stderr. In the Mac app this is *File › Export › Export Accessible PDF…*.

### Checking the bibliography

```sh
flashtex bib                      # the paper in this folder
flashtex bib paper.tex -o cited.bib
flashtex bib refs.bib             # a database alone; no TeX needed
```

With a paper, `bib` typesets it as `build` does, so that TeX itself says what
is cited, and looks at the works in the `.bib` files the paper reads:

```text
paper.tex:7: knuht84 is cited and in no database: is it knuth84?
refs.bib:12: a comma is missing after the title of lamport94
refs.bib:20: jones01 and jones2001 are the same work
refs.bib:31: smith99 has no journal and no year
refs.bib:42: the title of hopper52 has a bare &: write \&
80 works, 68 of them cited; 5 things to look at.
```

- works cited that no database has, with the key that was probably meant, and
  a key cited in two spellings (`Knuth84` and `knuth84`), of which BibTeX takes
  one; and works that a `crossref` names and no database has;
- what cannot be read: a comma, a brace or a value that is missing, or a `%`
  comment inside an entry, which stops BibTeX (Biber reads past it);
- a key that is there twice, also in two files, and one work under two keys:
  the same DOI, or the same kind, title, authors and year;
- in the works cited: fields that both BibTeX's styles and biblatex need for a
  work of that kind; `&`, `%`, `#`, `_` or `^` without a backslash in what is
  printed; and lists of names with `et al.` or commas in place of `and`.

`-o FILE` writes a database of just the works the paper cites, for a
co-author or a journal: each as it is typed and in the same order, with the
works they refer to (`crossref`, `xref`, `xdata`, `related`) and the
`@string`s and `@preamble`s they need. The paper's own files are never changed,
and a database it reads is refused as `FILE`. `--unused` lists the works that
are not cited, which are no fault and do not count as one.

`--json` prints one object a line: `kind`, `message`, and where it is known
`file` and `line`. The kinds are `undefined`, `syntax`, `missing-comma`,
`key-twice`, `same-work`, `missing-field`, `special-character`, `names` and
`unused`. The exit status is 0 when nothing was found, 1 when something was, and
2 in trouble.

### Counting words

```sh
flashtex count                      # the paper in this folder
flashtex count main.tex --limit 8000 --without tables,captions,appendix
```

```text
21  words
11    in the text
 2    in tables
 4    in headings
 2    in captions
 2    in footnotes
 3  in the abstract (of these)
 5  in the appendix (of these)
 1  formula

 9  First
 5    Inside
 4  Second
 5  Proofs
```

The sources are read and nothing is typeset, so no TeX is needed. Files that
the paper reads with `\input`, `\include`, `\subfile`, `\import` and
`\subimport` are counted where they stand; one that is not found is named on
stderr. A section's number has those of its subsections in it.

What prints as prose counts. These do not: the preamble, with its `\title`;
comments; formulas, which are counted by themselves; listings and `\verb`; TikZ
drawings; the bibliography; and what a command only sets, such as `\label`,
`\vspace` or the columns of a table. What your own commands are given counts
once, whatever they do with it. `don't`, `well-known`, `3.14` and `G\"odel` are
one word each, and every Chinese, Japanese or Korean character is one, as
texcount has it. (texcount leaves tables out unless told otherwise; here they
count, and `--without tables` leaves them out.)

`--without` leaves out any of `tables`, `headings`, `captions`, `footnotes`,
`abstract` and `appendix` (all that is after `\appendix`). With `--limit N` the exit
status is 1 when there are more words than that. `-q` prints the one number,
and `--json` one object: `words`, `text`, `tables`, `headings`, `captions`, `footnotes`,
`formulas`, `displayed`, `abstract`, `appendix`, `sections` (each with its
`title`, `level`, `file`, `line` and `words`) and `files`.

In an editor, [the language server](#in-your-editor) shows each section's
words in the outline.

### Installing what is missing

```sh
flashtex missing                    # the paper in this folder
flashtex missing main.tex --install
```

```text
main.tex needs 4 files that this TeX does not have:

  IEEEtran.cls            ieeetran
  siunitx.sty             siunitx
  tikzlibrarycd.code.tex  tikz-cd
  lab-macros.sty          (of no TeX Live package)

To install them:

  sudo apt install texlive-publishers texlive-science texlive-pictures
```

TeX stops at the first file it cannot find. This names them all at once, with
the TeX Live package that has each: classes, packages, bibliography styles,
TikZ and pgfplots libraries, beamer themes and babel's languages, in the paper
and in the project's own files it reads. When nothing of that is missing the
paper is typeset, for what a package itself loads or a font it needs. What the
paper looks for first with `\IfFileExists` is left out.

The command is the one for the TeX Live in use: `tlmgr install`, with `sudo`
where the installation is not yours to change (TeX Live, MacTeX, BasicTeX);
`apt` on Debian and Ubuntu, `dnf` on Fedora, `zypper` on openSUSE and `pacman`
on Arch. `--install` runs it, and looks again until nothing is missing. On
NixOS the packages to add are named.

`--json` prints one object: `missing` (each with its `file`, `package` and
`collection`, `null` where no package has it) and `install`, the command as a
list of words or `null`. The exit status is 0 when nothing is missing, 1 when
something is, and 2 in trouble.

`build`, `check`, `preview` and the [language server](#in-your-editor) name the
package and the command with the error of a missing file. Which package has
which file is a table in the program, made from TeX Live 2026 and Ubuntu's
index: nothing is looked up on the network.

### Formatting the source

```sh
flashtex fmt                       # every .tex file in this folder and those in it
flashtex fmt main.tex chapters     # these files and folders
flashtex fmt --check               # writes nothing; exit 1 if a file would change (for CI)
flashtex fmt --indent 4            # 4 spaces a step, or `tab`; 2 unless said
flashtex fmt - < in.tex > out.tex  # as a filter
flashtex fmt refs.bib              # a bibliography
```

It names each file it changes. Only white space that TeX does not read is
changed, so the PDF stays the same:

- each line is indented by what it is in, as the Mac app's *Re-indent
  Document* does: one step in an environment (not `document`) and in a group
  that is left open, and one more for the lines under an `\item`;
- spaces at the ends of lines go, and of several blank lines one stays.

Lines are never broken or joined. Listings and other text that is typeset as
it stands is left alone, with the line of its `\end`; environments of your own
made of such ones (`\lstnewenvironment`, `\newtcblisting`,
`\newenvironment{code}{\verbatim}…`) are found when the `.tex`, `.sty` or
`.cls` file that makes them is in the file's folder or the one above. A file
that changes what a space means (`\obeyspaces`, `\catcode`) is left as it is,
and `fmt` says so. Files are UTF-8 or any other encoding that has ASCII in it.

A `.bib` file is formatted when it is named, not with its folder, as Zotero
and other programs write theirs anew in their own way. Each field gets a line
of its own, `=` signs that are in line with one another stay so, and of
several blank lines between two entries one stays. Only white space that
BibTeX and Biber do not read is changed: the values stay as they stand, and so
does an entry that cannot be read or has a `%` comment in it
([`flashtex bib`](#checking-the-bibliography) says what is wrong with those).

In an editor, [the language server](#in-your-editor) does the same for Format
Document.

### The mode

The mode picks the host, highest first:

1. `--mode classic|unicode`;
2. `$FLASHTEX_MODE`;
3. the manifest's `[project] mode` ([`flashtex.toml`](project-manifest.md));
4. a `% !TEX program = xelatex` (or `TS-program`) line among the main file's
   leading comments: `xelatex` is Unicode, `xetex` Unicode with plain
   XeTeX's format, `pdflatex` Classic;
5. Unicode, when the preamble needs it: it loads fontspec, unicode-math,
   polyglossia, xeCJK or another package that stops under pdfTeX, itself or in a
   class, package or `\input` file of the project's own. This is the Mac app's rule.
   When it is a class of TeX Live's that loads one, `flashtex` says to add
   `--mode unicode`;
6. Classic.

Classic runs `flashtex-host` with the `pdflatex` format; Unicode runs
`flashtex-host-unicode` with `xelatex`. A program FlashTeX does not have
(LuaLaTeX) or a manifest value it does not know is a warning that says what
runs instead. When the mode does not come from the default, `build` says
which mode it chose and why on stderr.

### Finding the host and the TeX files

- The host is `--host PATH`, else `$FLASHTEX_HOST` (Unicode mode:
  `$FLASHTEX_HOST_UNICODE`), else the mode's host program beside
  `flashtex`, else on `PATH`. The engine's string pool is `$FLASHTEX_POOL`,
  else `pdftex.pool` beside the host.
- The host reads the TeX files (formats, classes, packages, fonts) from a
  **TeX Live** installation, through `kpsewhich` (D12); the one Debian and
  Ubuntu package (`texlive-latex-base` and so on) will do. Without one, it can
  use FlashTeX's **TeX bundle**, the pinned TeX Live 2026 tree the Mac app
  downloads: the lock `flashtex-bundle.lock` beside the host (the CLI
  tarball ships it), `$FLASHTEX_BUNDLE_LOCK`, or one in the per-user
  configuration directory (`~/Library/Application Support/FlashTeX/` on
  macOS, `~/.config/flashtex/` elsewhere) names it. Nothing is downloaded
  unless you allow it: `FLASHTEX_BUNDLE_ALLOW_FETCH=1`. After the first
  download it is cached, and `FLASHTEX_BUNDLE_OFFLINE=1` keeps the host from
  fetching anything more.
- When neither is there, the host says so, with what to set.

### Stopping

Ctrl-C or SIGTERM (Windows: Ctrl-C, Ctrl-Break, closing the console) stops
the host and removes the work directory. If `flashtex` is killed outright,
the host it started (`--once`) notices its parent is gone, removes its
socket and exits, and the next run (Unix) removes the work directory that
was left behind (also one a `flashtex-v3` of an older release left).

### Progress

When stderr is a terminal, `build`, `check` and `watch` show one status line
on stderr, redrawn in place about ten times a second, and a summary at the end:

```text
    Starting the engine host  0.7s
   Compiling thesis.tex  pass 2  [===========>                  ] 210/~541 pages  chapters/ch6.tex  8.8s  ETA 5.1s
     Running bibtex thesis.aux
    Finished thesis.pdf — 541 pages, 3 passes, 11.2s
```

- **pass**: the engine's passes over the document, counting a further pass
  for the `.aux` and the passes after bibtex, biber or makeindex (each tool
  has a `Running` line of its own). Every pass writes the PDF.
- **pages**: the pages the pass has shipped out, out of the last build's
  count (`~541`, kept in `flashtex/progress/` in the user's cache
  directory). Without a last build, a spinner and a count. The ETA is shown when the total is known.
- **the file**: the innermost `\input`, `\include` or package TeX is reading,
  relative to the project.
- **Finished**: the pages, the passes and the time, and the number of
  errors (printed above it) and warnings (`flashtex check` lists them).
- The line fits the terminal's width (it drops the ETA, then the bar, then
  shortens the file name). `NO_COLOR` turns the colour off; `TERM=dumb`
  turns the line off.
- **Not a terminal** (a pipe, CI, a script): no progress at all, so the
  output is byte for byte what it was without it (one `flashtex: wrote …`
  line). `--progress` asks for plain lines there instead (`flashtex:
  pass 2`, at most one more every 5 s, and the tools).
  `--no-progress` turns it off on a terminal; `-q`/`--quiet` turns it off and
  drops the line for a successful build (errors and warnings still print).
- Progress never goes to stdout (where `check` prints its diagnostics) and
  costs the build nothing measurable: it comes from the host's `progress-v1`
  heartbeat (display-list-v3 §6.8), sent at page checkpoints at most every
  250 ms, which `flashtex` asks for only when it shows progress.

## Install

The command line is independent of the Mac app; it runs on macOS (Apple
Silicon) and Linux (x86_64):

```sh
curl -fsSL https://flash-tex.github.io/flashtex/install-cli.sh | sh
```

It detects your OS/CPU, downloads the matching
`flashtex-cli-<version>-<platform>.tar.gz` from
[Releases](https://github.com/flash-tex/flashtex/releases), verifies it
against that release's `SHA256SUMS` (refusing on a mismatch), and installs
`flashtex`, its engine hosts and what they read beside them into
`~/.local/bin`, and the licences, the source offer and the README into
`~/.local/share/flashtex`. Flags: `--prefix DIR` (e.g. `/usr/local`, may
need sudo), `--version vX.Y.Z` (default: the latest release),
`--uninstall`. It also removes an older release's helpers
(`flashtex-render` and the rest) and fonts. For the Mac app instead (a
SwiftUI IDE on the same engine; it does not bundle this CLI), see
[Getting started](README.md#install).

The tarball, extracted by hand, works where it is; keep `bin/` together:

| Path | What |
|---|---|
| `bin/flashtex` | The CLI (MIT) |
| `bin/flashtex-host` | Classic mode's engine host (GPL-2.0-or-later) |
| `bin/flashtex-host-unicode` | Unicode mode's engine host (GPL-2.0-or-later), on macOS |
| `bin/pdftex.pool` | `flashtex-host`'s string pool |
| `bin/flashtex-bundle.lock` | The pinned TeX bundle, for a machine without TeX Live |
| `share/flashtex/LICENSE` | `flashtex`'s licence (MIT) |
| `share/flashtex/engine/` | The hosts' licences and the notices of what they link |
| `SOURCE.md` | Where the source of all of it is |

## Licences and source

`flashtex` is MIT. The engine hosts are free software under the GNU General
Public License, version 2 or later; they link TeX Live 2026's kpathsea,
zlib, libpng and xpdf (xpdf is GPL version 2 or 3 only, so the hosts are
distributed under GPL version 2 or 3), and Unicode mode's host also
HarfBuzz, FreeType, TECkit, pplib and ICU's data, vendored under `third_party/`.
Their complete corresponding source is this repository: every release
links the tree at its tag from its notes, attaches it as
`flashtex-<version>-source.tar.gz`, and `flashtex licenses` and the
tarball's `SOURCE.md` name it, as the Mac app's About panel does (RQ19).
`flashtex` never links a host, and no MIT crate may depend on one
(`scripts/check-license-boundary.sh`).

## Building from source

Requirements: a stable Rust toolchain from rustup (the CLI builds on macOS
and Linux), and TeX Live to typeset (or the bundle, above); for the Mac app,
macOS 14+ on Apple Silicon and Xcode Command Line Tools (Swift 6). Every
crate under `crates/` except `crates/flashtex-xetex` is a member of the root
Cargo workspace, so binaries land in the repository's `target/release/`
(resolve it with `scripts/crate-target-dir.sh <crate-dir>` rather than
hard-coding it):

```sh
git clone https://github.com/flash-tex/flashtex.git && cd flashtex
cargo build --release -p flashtex-build --bin flashtex          # the CLI
cargo build --release -p flashtex-engine --bin flashtex-host    # Classic mode's host, beside it
target/release/flashtex build main.tex -o /tmp/main.pdf        # needs TeX Live, or the bundle
(cd crates/flashtex-xetex && cargo build --release --bin flashtex-host-unicode)   # Unicode mode's host (its own workspace)
FLASHTEX_HOST_UNICODE=crates/flashtex-xetex/target/release/flashtex-host-unicode \
  target/release/flashtex build main.tex --mode unicode
scripts/ci/package-cli.sh 0.0.0-local macos-arm64 dist   # the CLI tarball, from the built binaries
scripts/ci/build-helpers.sh                              # the helpers the Mac app bundles (bridge, edit-ledger, project-files), release mode
apps/mac/scripts/make-app.sh --install --open            # packages FlashTeX.app into ~/Applications
```

`make-app.sh` bundles the helpers in `Contents/MacOS` and the engine hosts
in `Contents/Helpers` (it does not bundle `flashtex`; see
[packaging](../../apps/mac/docs/packaging.md)), and ad-hoc signs the bundle;
add `--dmg` for a disk image. `cargo test -p flashtex-build` runs the CLI's
end-to-end tests (`crates/flashtex-build/tests/cli.rs`, which compare its
PDFs with pdflatex's and so need TeX Live); `swift test` in `apps/mac` runs
the app's tests.

## Supported LaTeX

The engine is pdfTeX (Classic) or XeTeX (Unicode mode), translated from
their WEB sources, running TeX Live's own formats and packages, so a
document compiles as it does under pdflatex or xelatex with the same TeX
Live; the verification tiers (DESIGN.md §8) measure that. There is no list of
commands to check against. The Mac and iPad editors' completion vocabulary
(`supported-latex.json`) is generated from the engine's measured package
support (`apps/mac/scripts/gen-supported-latex.py`, RQ5).

## Troubleshooting

| What you see | What to do |
|---|---|
| `flashtex-host not found (--host PATH, $FLASHTEX_HOST, beside flashtex, or on PATH)` | Keep the tarball's `bin/` together, or point `--host` / `FLASHTEX_HOST` at the host |
| `flashtex-host-unicode not found …` in Unicode mode | Build or install Unicode mode's host (above), or set `FLASHTEX_HOST_UNICODE` |
| No TeX Live and no bundle | Install TeX Live (MacTeX on macOS), or set `FLASHTEX_BUNDLE_ALLOW_FETCH=1` to download the pinned bundle |
| `error: TeX did not start: …` | What the host needs first, such as TeX Live or its `pdflatex` format; nothing is wrong with the document |
| ``File `x.sty' not found`` | `flashtex missing` says which package has it, and all else the paper lacks |
| `file:line:col: error: …` from `check` | TeX's own error, as pdflatex would report it; the `.log` is not kept, so `check` is the way to read them |
| A warning that LaTeX asks for another run | `build` ran its pass limit and cross-references may still be off; run `build` again |
