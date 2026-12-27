# The project manifest: `flashtex.toml`

**Status:** shipped with slice S2 of
[packages, fonts and the project manifest](../proposals/packages-fonts-manifest.md)
(2026-09-19). Owner: mac-claude-a. `[fonts]` applies (slice S4, the same
day): the Mac app and the CLI apply it in
Unicode mode (see [`[fonts]` in the app](#fonts-in-the-app)). `[packages]` applies (slice S3, the same day):
local libraries, the per-user package cache and consent-gated fetches from
CTAN — see [Packages](#packages).

A FlashTeX project is a folder with an entry document. That is all the
engine needs, and **without a manifest nothing described here happens**:
`flashtex build main.tex` and *File › Open* behave exactly as they always
have — the entry's folder is the project root, `\input`/`\include` resolve
under it, the PDF lands next to the entry. The manifest is for what a folder
cannot say by itself: which file is the entry when you open the folder,
extra directories of `.sty`/`.cls` files to search, where output goes, the
project's fonts, and the package policy.

The file is `flashtex.toml`, at the project root. Every key is optional.
Create one with *File › Project › Create flashtex.toml…*
in the app, which writes this template, with your actual entry filled in:

```toml
# flashtex.toml — the FlashTeX project manifest (docs/user/project-manifest.md).
# Every key is optional. Without this file FlashTeX behaves exactly as the
# defaults below describe; a key it does not know is a warning, never an error.

[project]
entry = "main.tex"   # the document to compile (default: the file you open)
texinputs = []    # extra directories searched after the project directory for .sty/.cls/.tex/.bib/.def/.clo, e.g. ["styles", "../shared-macros"]
# output = "build"  # where the PDF and auxiliary files go, relative to this file (default: next to the entry)

[fonts]   # font families by role; overrides nothing the document itself sets (\setmainfont, \usepackage{lmodern}, …)
# text = "Latin Modern Roman"
# math = "Latin Modern Math"
# mono = "Latin Modern Mono"
# sans = "Latin Modern Sans"

[packages]
source = "ctan"   # where a package that is not in the project or the cache may be fetched from: "ctan", "none" (never fetch) or a registry URL
fetch = "ask"     # when \usepackage names such a package: "ask" (once per project), "always" or "never"
pin = {}          # exact versions, e.g. { siunitx = "3.3.24" }
path = {}         # local libraries, e.g. { mylib = "../mylib" } — a directory with its own [library] manifest

# [library]        # only when this directory *is* a library other projects reference
# name = "mylib"
```

## Where FlashTeX looks for it

Starting at the entry document's folder, FlashTeX looks for `flashtex.toml`
there, then in each parent folder, and stops at the first folder that
contains a `.git` entry (a repository is the outermost plausible project) or
at the filesystem root. The folder the manifest is found in is the
**project root** for the CLI: an entry in `paper/main.tex` still sees
`styles/` beside the manifest. A manifest above a `.git` boundary — a stray
`~/flashtex.toml` — never governs a checkout beneath it.

## Keys

| Key | Meaning | Default |
|---|---|---|
| `[project] entry` | The document to compile, relative to the manifest's folder. Used when you give FlashTeX a folder (`flashtex build .`, *Open… › a folder*); naming a `.tex` file always wins. | the file you open; for a folder without one, its only `.tex` file (two or none is an error, never a guess) |
| `[project] texinputs` | Directories searched after the project folder, in order, relative to the manifest's folder. Every `.sty`, `.cls`, `.tex`, `.bib`, `.def` and `.clo` file **directly** in each (no recursion, like `TEXINPUTS` without `//`) joins the document set the engine sees, after the entry's own include closure. A directory under the root keeps its real paths (`styles/mystyle.sty`); one you explicitly place outside it (`../shared-macros`) is presented at the stable virtual path `texinputs/<index>/<file>`, `<index>` being its position in this list. Absolute paths, `~`, backslashes and colons, and `"."` are ignored with a warning. | `[]` |
| `[project] output` | Where the PDF (and, later, auxiliary files) go, relative to the manifest's folder; created on demand. `-o` on the command line still wins. | next to the entry (`<entry>.pdf`) |
| `[project] mode` | Which engine typesets the project: `"classic"` (pdfLaTeX-compatible) or `"unicode"` (XeLaTeX-compatible: `fontspec`, `unicode-math`, OpenType fonts). `flashtex` runs `flashtex-host` for Classic and `flashtex-host-unicode` for Unicode. Precedence, highest first: `flashtex --mode`, `FLASHTEX_MODE`, this key, a `% !TEX program = xelatex` (or `pdflatex`; `xetex` is Unicode with plain XeTeX's format) line among the main file's leading comments, Classic. `"flashtex"` is reserved for FlashTeX's own mode and is an error in this version; any other value is a warning and Classic, and then a `% !TEX program` line does not choose instead. A `% !TEX program = lualatex` line is a warning (LuaTeX is not supported) and Classic. The manifest is looked for up to the repository's root, never in the home directory or a directory others may write. | unset (Classic) |
| `[fonts] text`, `math`, `mono`, `sans` | The installed font family each role defaults to — `text` is the body (`\rmdefault`), `sans` is `\textsf`/`\sffamily`, `mono` is `\texttt`/`\ttfamily`, `math` is the OpenType math font (`flashtex-host-unicode --list-fonts` lists the families Unicode mode finds), set with `unicode-math`'s `\setmathfont` at `\begin{document}` unless the document loads `unicode-math` itself. Applied in Unicode mode only, as `xelatex` would apply the equivalent fontspec setup (see [`[fonts]` in the app](#fonts-in-the-app)). Names resolve as XeTeX resolves them. Precedence, highest first: a local `\fontspec` group, the document's `\setmainfont`/`\setsansfont`/`\setmonofont`, this table, the class default. Set it from *File › Project › Project Fonts…* in the app or by hand. | unset (Latin Modern / Computer Modern) |
| `[packages] source` | Where a package that is neither in the project, a local library nor the cache may be fetched from: `"ctan"` (the CTAN JSON API and `mirrors.ctan.org`), `"none"` (never fetch, whatever `fetch` says) or a registry URL serving the CTAN archive layout (`<url>/macros/latex/contrib/<name>/`). See [Packages](#packages). | `"ctan"` |
| `[packages] fetch` | What happens when `\usepackage` names such a package: `"ask"` — the app shows one consent sheet per project, the CLI never fetches; `"always"` — fetch without asking (what the sheet writes when you tick *Remember*); `"never"` — use only what is cached (what *Never for this project* writes). | `"ask"` |
| `[packages] pin` | Exact versions, `{ siunitx = "3.3.24" }`: the cached copy of that version is used, and a fetch that would bring another version is refused naming both (CTAN keeps only the current version). Never written by a build. For a registry URL the version is the content hash the fetch reported. | `{}` |
| `[packages] path` | Local libraries, `{ mylib = "../mylib" }`: a directory (relative to this file, `..` allowed, no absolute path or `~`) whose own `flashtex.toml` says `[library] name = "mylib"`. Its `.sty`/`.cls`/`.def`/`.clo` files resolve before the cache and the network, at `packages/mylib/<file>`; a directory or file reached through a symbolic link is refused with a diagnostic. Git URLs are not supported: a library is a directory. | `{}` |
| `[library] name` | Only for a directory that *is* a library other projects reference; it must repeat the key those projects use in `path`. | absent |

Whatever the manifest says that this version of FlashTeX does not understand
— an unknown key or section, a known key of the wrong type, an unexpected
value for `source`/`fetch` — is a **warning** naming the key
(`fonts.serif: unknown key; ignored`), never an error: a manifest written
for a newer FlashTeX still builds on an older one. Only a file that is not
valid TOML stops the build, because nothing past a syntax error can be
trusted; the error names the line and column where the parser stopped.

In the Mac app, the warnings and a syntax error are rows in the Problems
panel at their line of `flashtex.toml`. While the file is not valid TOML,
the app keeps the settings it last read from it (the defaults, if it never
read a valid one) and the error row says so; it does not fall back to
Classic and the defaults behind your back.

## Packages

`\usepackage{x}` is still the truth for what is loaded; `[packages]` says
*where from*. A package the compiler models is never resolved (its built-in
model wins); one the project supplies (next to the entry, in `texinputs`)
is read from there. For everything else, FlashTeX looks, in order:

1. in the **local libraries** of `[packages] path`;
2. in the **per-user package cache** — `~/Library/Application
   Support/FlashTeX/packages` on macOS, `${XDG_CACHE_HOME:-~/.cache}/flashtex/packages`
   on Linux, `%LOCALAPPDATA%\FlashTeX\packages` on Windows, or
   `FLASHTEX_PACKAGE_CACHE` — laid out as `<name>/<version>/<files>` plus a
   `manifest.json` recording the source URL, the fetch time and each file's
   SHA-256 (a copy that no longer matches is refused);
3. at the **source**, only as `fetch` allows: for CTAN, the package's
   record from `https://ctan.org/json/2.0/pkg/<name>` (its version and
   archive path) and the directory listing at
   `https://mirrors.ctan.org<path>/`, from which only the `.sty`, `.cls`,
   `.def`, `.clo` and `.cfg` files are fetched. Asking costs those two
   metadata requests; no package file moves before you say yes.

Resolved files reach the engine as documents at `packages/<name>/<file>`,
after the entry's closure and the `texinputs` files, so a project file of
the same name always wins. A package that ships only `.dtx`/`.ins` sources
(`lipsum`, `microtype`, `siunitx` — most of CTAN) has them fetched too and
unpacked with FlashTeX's own docstrip (an interpreter of the `.ins`
language, not a TeX run, so nothing fetched is executed); the generated
`.sty`/`.cls`/`.def`/`.cfg` are what gets cached, each marked with the
batch file and sources it came from. A package whose `.dtx` installs itself without a `.ins`, or whose
batch file needs more TeX than docstrip's commands, is reported as *needs
docstrip* with the reason; run `tex name.ins` yourself and put the `.sty`
in the project. Offline, everything cached or in a library keeps working.

## What each tool does with it

**CLI.** `flashtex build`, `check` and `watch` take a `.tex` file, a
folder (its only `.tex` file), or nothing (the current folder). The CLI reads
the manifest for `[project] mode` only, to choose the engine host
(`flashtex-host` for Classic, `flashtex-host-unicode` for Unicode); Unicode
mode's host applies `[fonts]` as in the app. The host reads the project's
files and your TeX Live directly; the CLI fetches no packages and writes
nothing into the manifest. See
[The `flashtex` command line](compiler.md).

**The Mac app.** *File › Open LaTeX File…* (⌘O) accepts
a folder: the entry is `[project] entry`, else the folder's only `.tex`
file. The `.sty`/`.cls`/`.def`/`.clo` files next to the entry and every file
under `texinputs` show in the sidebar's Project tree as dimmed rows with the
class/style icon and are part of every compile so the engine can read
them; click one to open it as a project member. The app's project
root is the entry's folder, so a `texinputs` directory beside a manifest
*above* the entry (`proj/flashtex.toml`, `proj/styles/`, entry
`proj/paper/main.tex`) is read like an outside directory — compiled, listed,
not openable in place. *File › Project › Create flashtex.toml…* writes the template
next to the entry and opens it; `.toml` buffers are coloured as plain text
with comments. *File › Project › Project Fonts…* (also in the command palette) edits
the `[fonts]` table as four rows — Text, Math, Sans, Mono — each a
searchable picker over the families the engine's own index finds, with a
sample line in that family and *Class default* first; Apply writes the
table (creating the file from the template when there is none, and writing
nothing for *Class default* everywhere without one) and the preview
recompiles (the table applies in Unicode mode; see below). The manifest is
read — and its `[fonts]` table rewritten — by the project-files helper
(one parser and one writer for the CLI, the helper and the app; the rest
of the file is kept byte for byte); without the helper a folder still opens
through its only `.tex` file and the status bar says the manifest was not
read. Packages a compile cannot find are resolved through the same helper
(below); resolved files show under a dimmed *Packages* group in the sidebar.
Nothing is ever fetched without the consent sheet or a remembered `always`.

**The app's engine** (`flashtex-host`, pdfLaTeX-compatible) reads your TeX
Live (or the TeX bundle) and a copy of the project, never the manifest or the
network. It finds, in this order: the project's own files (the entry's folder first), the
`texinputs` files, then the packages below, then TeX Live, as
`TEXINPUTS=.:` would. The app writes each of those package files, with the
text the project-files helper delivered, into the session's private copy
(`~/Library/Caches/FlashTeX/engine-v3/projects/…/packages`, read-only) and
links it by name; nothing reaches the engine from the package cache or a
library directly. Only three kinds are given to it: the `[packages] pin`
versions, every `[packages] path` library, and packages its TeX reported
missing. Any other cached copy is not: TeX Live's copy wins.

Before the first compile, and whenever the manifest changes, the pins and
libraries are resolved from the libraries and the cache only (no network),
and the compile waits for that (and for the manifest to be read), so the
pinned copy and the library come first. If the helper fails or does not
answer, what was resolved before is kept and it is asked again after 1, 2,
4 … 60 s. A pinned version that is not cached is offered like a missing
package, and TeX Live's copy is used until it arrives (the window says so).

**Nothing is sent to the package source before you agree.** A package
neither TeX Live nor the project has stops TeX with ``LaTeX Error: File
`x.sty' not found.``: its Problems row offers *Create x.sty* and *Fetch x…*.
The libraries and the cache are asked first (offline); what they lack is
listed in the consent sheet by name only. *Look Up* asks the source for its
version and files (fetching nothing); *Fetch* fetches it into the cache and
recompiles. A mistyped or private package name never leaves your Mac unless
you click one of them. *Not Now* asks again only through *File › Fetch
Missing Packages…*; *Never for This Project* writes `fetch = "never"`, and
ticking *Remember* on Fetch writes `fetch = "always"`, the standing consent:
such a package is fetched at once.

<a id="fonts-in-the-app"></a>**`[fonts]` in the app** is applied in Unicode mode (`mode =
"unicode"`, a `% !TEX program = xelatex` line, or detected, as below), as `xelatex` would apply
the equivalent fontspec setup: `text`, `sans` and `mono` become
`\setmainfont`, `\setsansfont` and `\setmonofont` once the class is loaded,
and `math` becomes `unicode-math`'s `\setmathfont` at `\begin{document}`
unless the document loads `unicode-math` itself. The document's own font
commands still win, and each role applied is a `FlashTeX [fonts]:` line in
the log. Names resolve as XeTeX resolves them: the fonts installed on the
machine and `FLASHTEX_FONT_DIRS`; the project's `fonts/` folder is not
searched by name (as with `xelatex`), and a font file name TeX Live finds
(say `texgyrepagella-regular.otf`) loads that file. Changing the table (the Fonts sheet or an
edit) compiles again, and the sheet lists the families Unicode mode finds
(`flashtex-host-unicode --list-fonts`). Classic mode is pdfLaTeX-compatible
and does not apply `[fonts]`. A project with `[fonts]` whose mode nothing
sets (no `[project] mode`, no `% !TEX program` line, no `FLASHTEX_MODE`) is
therefore typeset in Unicode mode, decided in memory: `flashtex.toml` is not
written, and the status bar's mode item says "Detected: …". So is a document
that uses fontspec, unicode-math, `\setmainfont` and the like. A mode you set
is kept: a project set to Classic stays Classic and its `[fonts]` table is not
applied (the mode item warns when the document needs Unicode fonts).
