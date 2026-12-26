# Unicode mode from XeTeX: plan and phase S0 results

Owner request (2026-10-04): full custom font support -- any system font,
OpenType, and OpenType math. **Owner decision (2026-10-04):** "recreate/rewrite
whatever we need from XeTeX; FlashTeX should not need to ship a separate TeX".
FlashTeX therefore ships **its own engine programs only**: two FlashTeX binaries over one shared runtime (§3.3). XeTeX's capabilities
(Unicode input, native OpenType and system fonts, OpenType math) become
FlashTeX features, selected per document as an engine mode, matching
`xelatex`. There is no bundled `xetex` binary, no second TeX distribution, no
xdvipdfmx port and no TeX Live binary in the product path.

The typesetting core comes from `xetex.web`, ported the way the pdfTeX engine
was (`docs/design/engine-v2/DESIGN.md` D1, D3, §4.1): `tools/web2rust`
translates the unmodified `xetex.web` with WEB change files (phase S0, done).
XeTeX's C/C++ layer is not linked. What it does is rewritten in FlashTeX's
runtime (§3.1): fonts and shaping, and output through the display list and
FlashTeX's own PDF writer (§3.2). `.sty` files and fonts come from the user's
TeX Live when present and from the no-TeX-Live bundle (GitHub Release assets)
otherwise (D12, §3.4). The preview carries native glyphs as
`FONT.format: "opentype"` (DESIGN.md §15.4, E1). DESIGN.md governs; the owner
decision is its §13 row of 2026-10-04.

Lane: XETEX-S0 (mac-claude-a), #1489. Crate: `crates/flashtex-xetex`. This
revision (S1–S3 for the owner decision): branch
`agent/mac-claude-a/xetex-plan-v2`. The mode switch and its UX across the
Classic (pdfTeX), Unicode (this plan) and Modern (Typst) modes belong to the
engine-modes proposal (#1520); this plan covers only what the Unicode mode needs from
the engine and how it shares one runtime and one engine interface with the pdfTeX engine
(§3.3).

## 1. What the spike found (2026-10-04)

- `xetex.web` is 34,428 lines (TeX Live 2026, XeTeX 0.999998, e-TeX 2.6).
- `web2rust` tangled it and stopped at §744 (a local `const` section).
- 84% of the pdfTeX engine's change-file hunks match `xetex.web` as written.
- The C/C++ layer is about 10.7k lines, over HarfBuzz 12.3.2, FreeType
  2.14.1, ICU, TECkit and Graphite2.
- Risks: glyph metrics through FreeType; the shaping version lock (output
  depends on the exact HarfBuzz/FreeType); C pointers kept in `mem` (native
  word nodes' glyph arrays, `font_layout_engine`); XDV output.

## 2. Architecture and licensing

- `crates/flashtex-xetex` (GPL-2.0-or-later, its own `LICENSE` with XeTeX's
  MIT notice): `src/generated/` (74,253 lines, never edited) is web2rust's
  translation of `third_party/xetex/xetex.web` (unmodified, pinned at
  `tags/texlive-2026.1`, `third_party/xetex/README.md`) with the change files
  of `changes/` (3,136 lines, `changes/README.md`).
- It **shares the pdfTeX engine's runtime through its public interface**,
  changing nothing in `crates/flashtex-engine`: the word space (`arena`), the
  checked array index (`ix`), the command-line parser (`cli`), the run's
  configuration and kpathsea (`system::configure`, `find_input`,
  `find_file`, `runsystem`), dates and MD5. XeTeX's own system layer is
  `src/system.rs` (Pascal's file model, XeTeX's Unicode input files and
  `input_line`, the routines tex.ch and xetex.ch supply) and
  `src/xetex_ext.rs` (XeTeX's C parts; MIT code, ported).
- It is **excluded from the root workspace** (`exclude` in `Cargo.toml`), with
  its own `Cargo.lock`, so its build never slows the workspace's builds and
  gates; `scripts/gate.sh` treats it as a standalone crate (clippy and tests
  only when its files change). Its translation is still checked on every run
  of web2rust's tests (`tests/drift.rs`, second test). S3 brings it into the workspace, behind the same engine interface as
  the pdfTeX engine, in a binary of its own (§3.3).
- DESIGN.md §3: change files only on `xetex.web` (its e-TeX notice forbids
  modified copies); XeTeX's MIT code may be ported; nothing MIT links the
  crate. `scripts/license-boundary-allow.txt` lists `flashtex-xetex` with the
  reason (a GPL executable and workspace of its own); the boundary check is
  clean. HarfBuzz (MIT), FreeType (FTL or GPL-2), ICU (Unicode licence),
  TECkit (LGPL-2.1 or CPL) and Graphite2 (LGPL-2.1 or MPL) are all usable on
  the GPL side of §3; which of them can also be shared on the MIT side is
  §3.1's question. No Apache-2.0-only code is used (§3.2).

## 3. Phases and acceptance gates

| Phase | Scope | Acceptance gate |
|---|---|---|
| **S0** (done, #1489) | web2rust translates `xetex.web` into `crates/flashtex-xetex`; TFM fonts only; native fonts, TECkit, ICU, Graphite and pictures stubbed as "not found"; XDV for TFM text | P-T1 (box dumps + `\tracingall` log) and exit status equal to TeX Live 2026's `xetex -no-pdf` on the plain-TeX lockstep cases that need no pdfTeX primitive plus XeTeX-specific ones (target about 200); XeTeX's own tests (`xetex-*.test`) pass; XDV byte-identical after the two normalisations; pdftex.web's translation byte-identical (drift test). **Met: §4.** |
| **S1** Native fonts in FlashTeX's runtime | The engine side of §3.1: the handle and state work of §4.7; `find_native_font`, `XeTeXFontInst`/`XeTeXLayoutInterface`'s metrics and shaping, native word nodes and their glyph-info arrays, `\XeTeXglyph*`, `\XeTeXfeature*`, `\XeTeXinterchartoks` classes, `define_native_font` and the glyph records in XDV; font lookup by file name (bundle, TeX Live, project) and by name through the platform-free index (§3.1); TECkit mappings (`mapping=tex-text`), input encodings and normalisation, `\XeTeXlinebreaklocale` | P-T1 + XDV equal to `xetex -no-pdf` (font path normalised, §4.7) on a native-font corpus: plain-TeX cases with OpenType fonts by file name (Latin Modern and TeX Gyre OTF from TeX Live), then by name, then `xelatex` documents with `fontspec` against `xelatex -no-pdf`; a test that fails when a pinned shaping or metrics library changes version; the pdfTeX engine's lockstep unchanged |
| **S2** OpenType math, pictures, and output | OpenType math (`XeTeXOTMath.cpp`: the `MATH` table, variants, assemblies, kerns, `\Umath...` with OpenType fonts); pictures (`XeTeX_pic.c`: PNG, JPEG, BMP, PDF bounds, `\XeTeXpicfile`, `\XeTeXpdffile`); Graphite2 (AAT through Core Text on macOS, §3.1); the **output path of §3.2**: `ship_out` to `display-list-v3` (native glyph runs as `FONT.format: "opentype"`), and FlashTeX's PDF writer from the display list, with the `\special`s that the `xetex`/`xdvipdfmx` drivers of real packages emit | P-T1 + XDV equal on `unicode-math` documents (amsmath + unicode-math with Latin Modern Math, STIX Two, Libertinus Math) and on `\XeTeXpicfile`/`graphicx` documents; **PDF parity against `xelatex`'s PDF, visual and structural (§3.5), not byte-level**, on the same corpus plus hyperref, xcolor and TikZ documents |
| **S3** Shared runtime, Unicode binary, product integration | §3.3: a shared runtime crate and one FlashTeX engine trait over both translated engines, **two binaries (`flashtex-host` for Classic, `flashtex-host-unicode` for Unicode), the mode chosen per document, a switch starting the other binary**; the incremental system (§5 of DESIGN.md) for Unicode-mode documents (checkpoints include the handle tables, §4.7); the `xelatex` format built by FlashTeX from `latex.ltx` (D12, §3.4); the no-TeX-Live bundle's Unicode-mode files; the preview and Export/Print through the host | The S1 and S2 corpora at P-T1/XDV in the host, incremental (edit replay equal to a cold run); PDF parity (§3.5) on the same corpora in the host; a no-TeX-Live gate (bundle only, no TeX Live on the machine) for Unicode mode; DESIGN.md §1.2's latency targets for Unicode-mode documents; each binary's size, start-up and memory measured (§3.3); `flashtex-host` unchanged after the runtime split: P-T1 lockstep, P-T2, the web2rust drift test, and its size and start-up |

### 3.1 Fonts and shaping in FlashTeX's runtime (S1)

- **What is rewritten, from XeTeX's MIT source:** `XeTeX_ext.c` (native word
  nodes, glyph-info arrays, `make_font_def`, `make_xdv_glyph_array_data`,
  feature and variation parsing of the font name), `XeTeXFontInst.cpp` and
  `XeTeXLayoutInterface.cpp` (metrics, shaping calls, glyph bounds),
  `XeTeXFontMgr.cpp`'s name matching (full name, PostScript name, family plus
  style, `/B` `/I` `/BI`, the `:` and `/` options), and `XeTeXOTMath.cpp`
  in S2. The functions the change files already declare (`changes/ext.ch`) stay
  the interface; S0's integer handles become handles into tables that the
  runtime owns and that checkpoints save with the word space (§4.7).
- **Reuse before building (DESIGN.md §1):** shaping uses **HarfBuzz** and
  metrics **FreeType**, vendored at TeX Live 2026's exact versions (HarfBuzz
  12.3.2, FreeType 2.14.1, sha256-pinned like `third_party/zlib`), because
  XeTeX's output depends on them and no other implementation meets the parity
  bar (rustybuzz follows a different HarfBuzz version: a belief to confirm
  before S1 relies on it). TECkit's mapping engine is vendored or ported for
  `.tec` files (`tex-text.tec` comes from the bundle or TeX Live); ICU for
  encodings, normalisation and line breaking is pinned the same way, at the
  version TeX Live 2026 builds with.
- **Vendored (S1):** [`third_party/harfbuzz`](../../../third_party/harfbuzz/README.md) and [`third_party/freetype`](../../../third_party/freetype/README.md), built by `crates/flashtex-xetex/fontlibs`, and [`third_party/teckit`](../../../third_party/teckit/README.md) (TECkit 2.5.13's engine, used under its LGPL-2.1-or-later option, with TeX Live's zlib), built by `crates/flashtex-xetex/teckit`; and [`third_party/icu`](../../../third_party/icu/README.md) (ICU 78.2's bidi sources, not built: `crates/flashtex-xetex/src/native/ubidi` ports them, for the direction runs of `measure_native_node`); all pinned by `crates/flashtex-xetex/tests/pinned_libs.rs`. A TFM font's `:mapping=` goes through tex.ch's ML\TeX `effective_char` as in TeX Live (`changes/tex-mltex.ch`).
- **Font lookup, platform-free.** XeTeX asks Core Text (macOS) or fontconfig
  (elsewhere) for the installed fonts; FlashTeX does not. A name is resolved
  by XeTeX's own matching rules, rewritten, over a platform-free index of the
  installed and project fonts (`crates/font-discovery` is the existing
  candidate: it already reads `name`, `OS/2` and `MATH` with no platform API).
  A name then resolves to the same face as `xelatex` whenever both see the
  same set of font files; where Core Text or fontconfig enumerate a different
  set, the difference is measured, not assumed away (§5).
- **One font system for every mode.** The index, font loading and the font
  resources of the display list and the PDF writer are shared with the
  Classic and Modern modes (the engine-modes proposal). Shaping stays per
  mode: Unicode mode shapes exactly as XeTeX does, with the pinned HarfBuzz.
- **AAT fonts through Core Text on macOS** (2026-12-25, replacing the
  Commander's 2026-10-04 ruling that left them to HarfBuzz). XeTeX on macOS
  lays out a font found by name with AAT when `/AAT` asks for it or when the
  font has no `GSUB` or `GPOS` table (Times, Menlo, Helvetica Neue, Courier,
  Hoefler Text and other system fonts), through Core Text. The port does the
  same with the same Core Text calls (`crates/flashtex-xetex/src/native/aat.rs`,
  a port of `XeTeX_mac.c`): Core Text is the system's, not a vendored copy,
  so the output matches `xelatex` on the same Mac. Elsewhere such a font is
  shaped by HarfBuzz as any other font. The 14 documents of the TL 2026
  xelatex set that differed only by this became equal; the gate is
  `crates/flashtex-xetex/tests/aat_oracle.rs` on a hosted Mac. Vendoring
  HarfBuzz, FreeType and ICU is not shipping a separate TeX: they are
  libraries.
- **Licensing (§3 of DESIGN.md; a belief until the §3 legal review):**
  HarfBuzz (MIT), FreeType (FTL), ICU (Unicode licence) and the font index
  (MIT) can live on the MIT side and so be shared with the Typst host; TECkit
  (LGPL-2.1 or CPL) and Graphite2 (LGPL-2.1 or MPL-2.0) are linked only into
  the GPL engine. Code ported from xetex.web's change files stays in the GPL
  crate.

### 3.2 Output: display list and FlashTeX's PDF writer (S2)

- `ship_out` in Unicode mode emits `display-list-v3` (DESIGN.md §6.1), as the
  pdfTeX engine's display-list writer does: native glyph runs carry glyph ids
  and `FONT.format: "opentype"` (E1), with `face_index`, variations and the
  font file's digest. The preview needs nothing else (DESIGN.md §6.2).
- **PDF comes from the display list through FlashTeX's own writer**, not from
  XDV and not from xdvipdfmx. The writer is new: the pdfTeX engine's backend
  (DESIGN.md §6.3) writes from its own `ship_out` and keeps doing so for
  Classic mode, where P-T2 binds. The Unicode-mode writer reuses that
  backend's pieces where they apply: TeX Live's zlib, and PNG inclusion that
  copies IDAT unchanged. PDF pages are included as form XObjects by
  `flashtex_pdf::images` (`crates/pdf`'s own PDF reader), not by the pdfTeX
  engine's `pdftoepdf`, which writes through that engine's globals. It adds
  OpenType embedding (CFF and TrueType subsets, `face_index`, variations) and
  `ToUnicode` maps. `pdf-writer`, `krilla` and `subsetter` were evaluated and
  not used (§4B).
- **Licence rule (Commander ruling, 2026-10-04): no Apache-2.0-only code.**
  It would force the binary to GPLv3 only (xpdf already limits it to GPL v2
  or v3, §3 of DESIGN.md). Reused code is MIT, BSD, or dual MIT/Apache-2.0
  used under MIT.
- **Specials.** Real packages pick the `xetex` or `xdvipdfmx` driver
  (`xetex.def`, `hxetex.def`, `l3backend-xetex.def`, `pgfsys-xetex.def`,
  xcolor) and talk to the output through dvipdfmx's `\special` language
  (`pdf:bann`/`eann`, `pdf:dest`, `pdf:outline`, `pdf:docinfo`, `pdf:image`,
  `pdf:literal`, `color push`/`pop`, `x:` specials, `papersize`). FlashTeX
  interprets that language in the display list and the writer, from its
  documentation and measured behaviour, and does not port xdvipdfmx. The set
  is closed by counting the specials the S2 and S3 corpora emit; an unknown
  special is a structured diagnostic, never a silent drop.
- XDV stays as the **parity instrument**: `xetex.web`'s own DVI code writes it
  when asked (lockstep and tests), and the product path does not.

### 3.3 One engine interface, two binaries (S3)

Owner ruling on the engine-modes proposal's Q10 (2026-10-04): **SPLIT**, two
FlashTeX engine programs rather than one. Classic is `flashtex-host`;
Unicode mode (and later the FlashTeX native mode, §3.6) is a second binary,
for example `flashtex-host-unicode`. Both are FlashTeX's own builds over one
shared runtime library crate; neither is `xetex` or xdvipdfmx.

- **A shared runtime crate.** What both engines use moves out of
  `crates/flashtex-engine` into a runtime library crate: the word space
  (`arena`), the checked index (`ix`), `cli`, the resolver and kpathsea set-up,
  dates and MD5, the host's socket protocol, the incremental machinery
  (checkpoints, convergence, memoisation, macro replay), the display-list
  writer and diagnostics. The font system of §3.1 and the PDF writer of §3.2
  sit beside it, so a fix lands once for both binaries.
- **The engine interface trait is kept.** Both translated engines are
  web2rust output of the same shape (a `Globals` word space, `tex_body`,
  `ship_out`), and both implement one FlashTeX engine trait: start a job from
  a configuration, run to the next `\shipout` or checkpoint, save and restore
  state (the word space plus each engine's side tables: for Unicode mode the
  handle tables of §4.7), emit display-list pages and diagnostics. The host
  code, the incremental system, the display-list writer and the PDF export are
  written once against the trait and instantiated per binary.
- **Two binaries, the mode per document.** `flashtex-host` links only the
  pdfTeX engine; `flashtex-host-unicode` links only the XeTeX-derived engine,
  so Classic's binary, size and start-up do not change with Unicode's
  libraries (HarfBuzz, FreeType, ICU, TECkit, Graphite2). The app starts the
  binary the document's mode names (the engine-modes proposal, #1520, owns the
  manifest key, detection and the switch); **a mode switch starts the other
  binary**. This also keeps kpathsea's process-wide configuration
  (`crates/flashtex-runtime/src/resolver.rs`: one resolver per process) to one
  program name per binary (`xetex` for Unicode: `TEXINPUTS.xetex`,
  `OPENTYPEFONTS` etc.).
- **Measured for each binary at S3:** the binary's size, its cold start-up
  (process start to the first protocol reply, and to the first page of a
  warm-format document), and its resident memory, with Classic's numbers
  before and after the runtime split reported side by side.
- **What has to move first, without changing the pdfTeX engine's output:**
  the shared runtime above into its own crate; the `flashtex-xetex` crate into
  the root workspace (it is excluded today, §2); every process-wide `static`
  of both engines into per-engine state (§4.7 for this crate; the pdfTeX
  engine has 49 `static`/`thread_local!` lines outside `generated/`, not yet
  classified as mutable or constant). Each step is a refactor gated by the
  pdfTeX engine's P-T1 lockstep, P-T2 and the drift test.

### 3.4 Files: the format and the bundle (S3)

- The `xelatex` format is built by FlashTeX's Unicode mode from `latex.ltx`
  (TeX Live's `xelatex.ini` and its hyphenation patterns), cached by content
  hash, as D12 does for pdflatex. No format from TeX Live is loaded, and no TeX
  Live binary runs.
- The no-TeX-Live bundle must carry what Unicode-mode documents read: the
  `xetex`/`xdvipdfmx` drivers, fontspec, unicode-math, polyglossia and their
  dependencies, `tex-text.tec` and the other TECkit mappings, and the OpenType
  fonts the defaults name (Latin Modern and Latin Modern Math, TeX Gyre). Its
  manifest gets a Unicode-mode section checked by the S3 no-TeX-Live gate.
- **The bundle's fonts by name, with no TeX Live (owner direction, #1783;
  a deliberate difference from macOS xelatex).** In bundle mode,
  `\setmainfont{TeX Gyre Pagella}` finds the bundle's OpenType and TrueType
  fonts by family, style and full name, as xelatex finds TeX Live's fonts
  on Linux and Windows through fontconfig; macOS xelatex's Core Text search
  does not see TeX Live's trees, so there the same document sets nothing.
  `texbundle.py pack --font-index-tool` has `flashtex-host-unicode
  --bundle-font-index` write the names of every face it packs
  (`fontmgr::catalog::write_bundle_font_index`, the names the catalog reads
  from the files) to `texmf-var/fonts/misc/flashtex/flashtex-xetex-fonts.json`,
  FlashTeX's own generated file in the core range. The engine appends those
  faces after the installed ones (`bundle_faces`), so an installed font of the
  same name wins, and fetches a face's file when a lookup selects its
  family. With a TeX Live the bundle is not used and lookups are unchanged
  (macOS xelatex's behaviour).

### 3.5 Parity targets

- **P-T1 and XDV, against `xelatex`/`xetex -no-pdf`.** Box dumps and the
  `\tracingall` log at every `\shipout`, with DESIGN.md §1.1's normalisation,
  and the XDV byte for byte after the two normalisations of §4.2 (the
  preamble's date comment, and the font file's path in `define_native_font`).
  This is the primary gate for Unicode mode, as P-T1 is for Classic.
- **PDF: visual and structural, not byte-level.** Without xdvipdfmx, font
  subsets, object order and compression legitimately differ. Structural: the
  same page count and page boxes; per page the same glyphs (font by
  PostScript name and face, glyph id) at the same positions within
  xdvipdfmx's output precision (a belief to measure: positions rounded to
  0.01 bp); the same links, destinations, outline entries and document
  information; the same images and their placement; the same colours.
  Visual: both PDFs rasterised by one rasteriser (Core Graphics, as the
  preview gate does, DESIGN.md §6.2) at 2×, with 0 differing pixels as the target and
  any floor measured and stated, as DESIGN.md §6.2 states its 1× floor.
- Byte-level PDF parity (P-T2) stays Classic mode's export gate and is not a
  Unicode-mode target.

### 3.6 After S3: the FlashTeX native mode

A **"FlashTeX" native mode** is planned after the modes proposal's M3
(Unicode in the product), specified in the engine-modes proposal (#1520). It
is opt-in and FlashTeX-only, built on the Unicode core and shipped in the
Unicode binary: the project's `[fonts]` applied automatically, modern
defaults, single-pass cross-references, and output pinned to a FlashTeX
version. It does not match any other engine by design, so it never replaces
Unicode mode's `xelatex` parity, and S1–S3 add nothing for it beyond keeping
the engine trait and the runtime crate open to a third configuration.

## 4. Phase S0 results (2026-10-04)

All numbers below are **verified** (measured on mac-m1max-a, MacTeX 2026 as
the oracle) unless marked otherwise.

### 4.1 What compiles

- `web2rust` translates the whole of `xetex.web` with the 17 change files:
  1,721 sections, 203,413 tokens, 1,427 pool strings, 449 routines into
  `src/generated/` (`scripts/xetex-regenerate.sh`). The crate builds in
  release and debug, clippy-clean (`-D warnings`) and rustfmt-clean.
- Native fonts, TECkit, ICU, Graphite and pictures are stubs that answer as
  TeX Live's XeTeX does when nothing is found (`src/xetex_ext.rs`); the C
  pointers `xetex.web` keeps (glyph-info arrays in `mem`, layout engines,
  mappings, OpenType assemblies, picture paths) are integer handles
  (`changes/ext.ch`), which is the model S1 fills in.

### 4.2 P-T1 and XDV against `xetex -no-pdf`

`scripts/xetex-lockstep.sh` (tools/xetex-lockstep):

| set | cases | P-T1 log + exit status equal | XDV identical after normalisation |
|---|---|---|---|
| tools/lockstep cases with no pdfTeX-only primitive (`suite.txt`, selected by `--select`: 1308 of 1464; 156 use a pdfTeX-only primitive) | 1308 | 1308 | 1308 of 1308 |
| XeTeX-specific cases (`tools/xetex-lockstep/cases`) | 53 | 53 | 53 of 53 |
| XeTeX's own tests (bug73, ctrlsym, filedump; format dump and load included) | 3 | 3 (also equal to the committed `.log`) | n/a |
| **total** | **1364** | **1364** | **1361 of 1361** |

The spike named two XDV normalisations, the preamble's date comment and a
native font's path. The harness implements the first; the second is S1 work
(below), since S0 writes no `define_native_font` record. With
`SOURCE_DATE_EPOCH` pinned, the first changes no byte in S0 either. The XDV is written by `xetex.web`'s own DVI
code (S0 needed no separate writer); byte identity holds through the
preamble, `set`/`fnt_def` records, the postamble and the 223 padding.

### 4.3 web2rust changes, and pdftex.web unchanged

Each is something pdftex.web never does (`tools/web2rust/README.md`, "What
xetex.web needs beyond pdftex.web"): a local `const` section; C's bare
`break`; `addressof(x)` as a `var` argument; `--first-string 65536` (the
numbering of Omega's `otangle`, which TeX Live tangles xetex.web with); and
the unary-minus-before-`and` clash, refused like the other C/Pascal
precedence clashes. Proof that pdfTeX is unchanged: `cargo test --release -p
web2rust` passes, including `tests/drift.rs`, which regenerates
`crates/flashtex-engine/src/generated/` and `pdftex.pool` from pdftex.web and
compares them byte for byte with the committed ones.

### 4.4 Review against TeX Live's own program

The WEB the change files produce was diffed against TeX Live's merged XeTeX
WEB (`tie` of xetex.web, tex.ch0, tex.ch, the feature files, SyncTeX's,
xetex.ch, char-warning-xetex.ch and tex-binpool.ch). It found, beyond what
the lockstep cases had caught: XeTeX's one-word SyncTeX layout (box nodes 8
words, not pdfTeX's 9); web2c's identity `hi`/`ho` (XeTeX's `min_halfword` is
negative); the string-pool dump of `str_start` (only the pool strings'
starts); the empty trie's size `max_hyph_char`; and two tex.ch bug fixes,
[25.369] (`\noexpand\endwrite`) and [26.449] (`\mkern` with a non-mu
dimension). All are in the change files now.

**Finding for the pdfTeX engine (not changed by this lane):** neither tex.ch
fix [25.369] nor [26.449] is re-specified in `crates/flashtex-engine/changes/`
(pdftex.web has the pre-fix text, TeX Live's pdftex gets the fixes from
tex.ch). **Measured** for [26.449]: on the input of
`tools/xetex-lockstep/cases/x053-mkern-nonmu.tex` with tools/lockstep's
prelude and invocation, TeX Live's pdftex and the engine (main at
f2012b591) differ: the engine reports `Illegal unit of measure (mu
inserted)` and `Dimension too large` after `\mkern\dimen0`, and its box is
9127.08324pt wide where pdftex's is 26.74988pt. For [25.369] the input of
`x052-noexpand-endwrite.tex` gives equal logs, so a difference there is
still only a belief. The fix is a one-hunk change each in the engine's
`web2c.ch` (the XeTeX port's `web2c.ch` has both), plus a lockstep case.

### 4.5 Speed (measured, load-sensitive)

INITEX with every tracing switch on (the lockstep invocation), median of 11
runs: `001-edef-basic` xetex 1.10 s, port 1.31 s; `x001-utf8-text` xetex
0.99 s, port 1.65 s; `089-mathcode-class` xetex 1.56 s, port 1.70 s. INITEX
is not the product path, and S0 adds none of the engine's optimisations; the
gap is a belief to be profiled in S1 (first suspect: the terminal written a
byte at a time while `\tracingonline` copies the whole trace to it).

### 4.6 Not done in S0 (by design)

`crates/flashtex-xetex/changes/README.md`, "Not re-specified": native
fonts, TECkit, ICU encodings, pictures, the output driver (`-no-pdf` is the
only mode), tex.ch's hashed `\hyphenation` table, ML\TeX, encTeX, source
specials, SyncTeX output, `\XeTeXinputencoding` on the terminal level. None
can show in a TFM-only document that does not name them.

### 4.7 Required in S1 (from the review of #1489)

- **Handles are engine state.** The handle allocator of `changes/ext.ch`'s
  C pointers (a counter and a free list, with the tables behind it: glyph-info
  arrays, layout engines, mappings, OpenType assemblies, picture paths) is
  saved and restored with the word space, so a checkpoint (DESIGN.md §5.2)
  restores the handles the `mem` words it restores refer to.
- **No process-wide state.** `static PROTRUSION` (`src/xetex_ext.rs`, hz.cpp's
  protrusion codes), `START` (the run's start time) and the statics of
  `src/system.rs` (`FIRST_LINE`, `NO_PDF`, `TERMINATING`, `TEX_INPUT_TYPE`,
  `FULL_NAME_OF_FILE`) move into per-engine state, so a resident host can run
  several engines and restore one.
- **The XDV font-path normalisation is implemented** in
  `tools/xetex-lockstep/run.py`: the file name inside each
  `define_native_font` record is replaced by its base name before the
  comparison (the record's other bytes stay compared), with a test.

## 4A. Phase S2 part 1 (2026-10-06): OpenType math and pictures

Verified on mac-m1max-a against TeX Live 2026's `xetex`/`xelatex -no-pdf`:

- **OpenType math** (#1645): `XeTeXOTMath.cpp` ported over the vendored
  HarfBuzz's math API (`src/native/otmath.rs`). Cases `o001`-`o010` (Latin
  Modern, STIX Two and Libertinus Math in plain TeX) and xelatex `l007`-`l009`
  (amsmath + unicode-math): P-T1 and XDV equal. One engine fix found by
  them: xetex.ch [49.1222] (`x054`).
- **Pictures** (stacked on #1645): `XeTeX_pic.c`, `pdfimage.cpp` and the PNG,
  JPEG and BMP header scanners ported (`src/pic.rs`); PDF page boxes read
  through the pdfTeX engine's xpdf with pplib's rules; `kpse_pict_format`
  added to the shared resolver (`Format::Pict`, no change for Classic: the
  format was already initialised there). Cases `p001`-`p006` and xelatex
  `l010` (graphicx): P-T1 and XDV equal. One engine fix: `pic_page` is
  printed as a signed 16-bit value, as in TeX Live.
  Since #2494 a PDF picture's page count and boxes are read through pplib
  itself (`third_party/pplib`, TeX Live's, vendored; `crates/flashtex-xetex/pplib`
  with `pdfimage.cpp` over it), not through xpdf: pplib refuses damaged files
  that xpdf repairs (a wrong or missing `startxref`, bytes before `%PDF-` or
  after `%%EOF`), so XeTeX reports "Unable to load picture or PDF file" for
  them (16 figures of arXiv 2501.07069v1). Case `p007`. xpdf still reads the
  included page for the output.
- **Graphite2**: done. TeX Live 2026's Graphite2 1.3.14 is vendored
  unmodified (`third_party/graphite2`) and built with HarfBuzz as TeX Live
  builds it (`HAVE_GRAPHITE2`), so a `/GR` font is shaped by HarfBuzz's
  `graphite2` shaper. `src/native/graphite.rs` ports
  `XeTeXLayoutInterface`'s Graphite feature queries and XeTeX_ext.c's
  `findGraphiteFeature`/`readFeatureNumber` (features by label or number in
  the font name). It is used under its GPL-2.0-or-later option (§2,
  DESIGN.md §3). TeX Live's Graphite line breaking never runs: it needs
  `hb_graphite2_font_get_gr_font`, which HarfBuzz 12.3.2 answers with NULL,
  so `\XeTeXlinebreaklocale "G"` breaks with ICU there and here.
  `\XeTeXfeaturename`/`\XeTeXselectorname` print nothing in TeX Live 2026
  (xetex.web passes its command code, 35 or 36, where XeTeX_ext.c expects 8
  or 9); the port keeps that. Cases `n024`, `n025` use TeX Live's
  `AwamiNastaliq-Regular.ttf` and `Doulos_SIL_Regular.ttf` (TeX Live's
  Charis SIL has no Graphite tables).

**What part 2 (the output path of §3.2) needs.** XDV stays the parity
instrument; the product path needs:

1. A display-list writer for this engine's `ship_out` (the pdfTeX engine's
   `src/displaylist/` is tied to its own `ship_out`): native word and glyph
   nodes as glyph runs (ids and positions from the glyph-info handles),
   `FONT.format: "opentype"` with `face_index`, variations and the font
   file's digest; picture nodes as image records (path, page, box,
   transform); rules, boxes and `\special`s as for Classic.
2. A PDF writer over that display list: OpenType embedding (CFF and
   TrueType subsets, `face_index`, variations) with `ToUnicode` from the
   clusters; PNG (IDAT copy), JPEG (pass-through), BMP (decoded) and PDF
   pages (form XObjects, `flashtex_pdf::images`). `pdf-writer`, `krilla` and
   `subsetter` are to be evaluated first (MIT or dual MIT/Apache-2.0 used
   under MIT; no Apache-2.0-only code).
3. The dvipdfmx `\special` language the drivers emit (`xetex.def`,
   `l3backend-xetex.def`, `hxetex.def`, `pgfsys-xetex.def`, xcolor):
   `pdf:image`, `pdf:literal`/`content`, `color push`/`pop`,
   `pdf:bann`/`eann`, `pdf:dest`, `pdf:outline`, `pdf:docinfo`,
   `papersize`, `x:`; the set closed by counting the specials of the S2/S3
   corpora, unknown ones reported as diagnostics.
4. The PDF parity harness of §3.5 against `xelatex`'s PDF (structural, and
   visual at 2× through Core Graphics), on this corpus plus hyperref, xcolor
   and TikZ documents.

## 4B. Phase S2 part 2 (2026-10-09): the display list

Lane XETEX-S2b. **Design (lane decision, for review):** `ship_out` already
writes each page as XDV into its DVI buffer whatever the output; TeX Live's
xetex, without `-no-pdf`, pipes that stream to xdvipdfmx and calls `fflush`
after each page. FlashTeX's binary, without `-no-pdf`, gives the DVI file a
memory sink instead of a pipe, and at that `fflush` reads the page's bytes
into a `display-list-v3` page (`crates/flashtex-xetex/src/out`). The XDV
stream is the engine's interface to its output, as pdfTeX's content stream
is Classic's (DESIGN.md §6.1); no XDV file is written, `xetex.web` is not
changed, and the PDF is written from the display list (next PR). What the
display list cannot carry (the operators of an `UNSUPPORTED` item,
`@resources`, whole annotation dictionaries) is kept beside it for the
writer.

- Native glyph runs: `FONT.format: "opentype"` with `glyph_ids`, face
  index, `units_per_em` and the file's digest (spec §11.1); the size,
  `extend` and `slant` are in each glyph's matrix. TFM fonts: Classic's
  `type1` resource from `pdftex.map` (the map TeX Live's `dvipdfmx.cfg`
  names).
- dvipdfmx's `\special` language from its documentation and measured
  behaviour (`src/out/special.rs`, not ported): `color push`/`pop`,
  `pdf:bcolor`/`ecolor`/`scolor`, `pdf:code`/`literal`/`content`/
  `bcontent`/`econtent`, `pdf:btrans`/`etrans`, `x:gsave`/`grestore`/
  `scale`/`rotate`, `pdf:image`, `pdf:bxobj`/`exobj`/`uxobj`, `pdf:obj`/
  `put`/`close`/`stream`/`fstream`, `pdf:ann`/`bann`/`eann`, `pdf:dest`,
  `pdf:outline`, `pdf:docinfo`, `pdf:docview`, `pdf:pagesize`/`papersize`,
  `background`, map lines. Unknown specials are counted by first word and
  reported. Measured and matched: dvipdfmx strokes a rule whose smaller
  side is at most 5 bp, rounds the MediaBox to 0.01 bp but puts the page
  origin at the unrounded height, and breaks a link at the end of the box
  it began in.
- **Verified** (mac-m1max-a, TeX Live 2026 as oracle): link rectangles of
  `d01-hyperref` and of links broken across lines and pages: 15/15 equal to
  xdvipdfmx's within 0.001 bp; named destinations 9/9 within its 0.01 bp
  `@xpos`/`@ypos`; glyph ids equal to xdvipdfmx's CIDs. `-no-pdf` is
  unchanged: P-T1 lockstep 1413/1413, XDV 1410/1410, xelatex cases
  10/10.

**The PDF writer** (`src/out/pdf.rs`) writes the PDF from the display list
plus that supplement, with no new dependency: native fonts as
`Type0`/`Identity-H` with CID = glyph id (CFF: a CID-keyed subset,
TrueType: glyph ids kept in place), TFM fonts as Type 1 subsets, by the
MIT subsetters of `crates/pdf`; `ToUnicode` as xdvipdfmx writes it (see
below); PNG `IDAT` copied with
its colour space (`iCCP`, `sRGB`, `gAMA`/`cHRM` as dvipdfmx writes them),
JPEG passed through with its ICC profile, PDF pages as forms; links,
destinations, outline, document information and catalog entries; streams
compressed by TeX Live's zlib. `pdf-writer`, `krilla` and `subsetter` are
MIT OR Apache-2.0 (checked in their `Cargo.toml`), so usable under the
ruling, but not used: `pdf-writer` and `krilla` write numbers as `f32`,
and `subsetter` renumbers glyphs (its CIDs are not the font's glyph ids);
FlashTeX's own subsetters keep them. Each glyph is placed at TeX's exact
position (10⁻⁵ bp), not with xdvipdfmx's rounding.

**Verified** with `tools/xetex-pdfparity` (#1708) against `xelatex` on 14
cases (l001–l010, hyperref, xcolor, TikZ, colorlinks): every glyph matched
(17,247), positions within 0.001 bp of the XDV (max 0.000009 bp); 3
structural differences, all `ToUnicode` code-point choices where two code
points map to one glyph (l004, l007, l008); 0 unknown specials. **Measured
visual floor at 2× (not 0 px):** 31,597 px over 14 cases (l005 20,142 over
5 pages, the others 44–4,270), max channel delta 128. Belief, from the XDV
check: the floor is xdvipdfmx's rounding (Td to 0.001 bp, integer TJ kerns
over rounded widths: up to 0.005 em, measured in #1708), which moves glyph
edges against ours; matching it to 0 px would mean writing xdvipdfmx's
rounding instead of TeX's positions.

**Ruling (Commander, mac-claude-a, 2026-10-09, on #1712):** the PDF gate
of Unicode mode is the documented tolerance, not 0 px: against `xelatex`'s
PDF, structural parity with glyph positions within 0.01 bp + 0.005 em;
and FlashTeX's own glyph positions within 0.001 bp of TeX's XDV. FlashTeX
does not copy xdvipdfmx's rounding to chase 0 px: §3.5 asks for visual and
structural parity, not byte-level, and these positions are closer to TeX's
than xdvipdfmx's. `tools/xetex-pdfparity/run.py --baseline` gates on it,
with each case's pixel count and its known `ToUnicode` differences as the
baseline (#1708).

After review (#1710, #1712): files named by specials (`pdf:fstream`,
`pdf:image`) are read only through the confined resolver
(`FLASHTEX_CONFINE_READS`, tested); an unreadable page fails the run; the
PDF is byte-identical across runs with `SOURCE_DATE_EPOCH` (tested); a font
whose `OS/2` `fsType` forbids embedding is written without its program, with
a warning; CID-keyed CFF fonts (CJK) are drawn by CID, subset by FlashTeX's
own CID-keyed subsetter (`src/out/cffcid.rs`: glyphs renumbered with their
CIDs, unreached subroutines emptied in place) with the font's `ROS` as
`CIDSystemInfo`, as xdvipdfmx writes them (a whole font, if one cannot be
subset, has no subset tag); `/Flags` and `/StemV` come from the face.
Verified: plain-XeTeX HaranoAji Mincho and Gothic against `xetex`: 46/46
glyphs matched, 322 px at 2×.

**`ToUnicode` (lane M3-EXPORT, 2026-10-12)** is a port of xdvipdfmx's
(`src/out/tounicode.rs`, `src/out/agl.rs`; `type0.c`, `tt_cmap.c`,
`tt_gsub.c`, `agl.c`, `pdfencoding.c` of TeX Live 2026). A font of a standard
Adobe collection (Adobe-GB1, -CNS1, -Japan1, -Korea1: Fandol, HaranoAji) has
none, as xdvipdfmx writes none (viewers read the collection); until this
lane FlashTeX wrote one. Any other native font's text comes from, in turn:
its `cmap` read backwards (the highest code point; private-use,
presentation-form, CJK-compatibility and Kangxi-radical code points only as
a fallback, so 日 is U+65E5, not U+2F47); the single, alternate and ligature
substitutions of the `GSUB` lookups some feature lists (not those only a
contextual lookup reaches: Amiri's positional forms have no text in
xdvipdfmx's PDF either); the glyph's name (`post`, or a name-keyed CFF
charset) through the Adobe Glyph List, which xdvipdfmx loads from
`texglyphlist.txt`, `pdfglyphlist.txt` and `glyphlist.txt` (so `parenleft.v1`
reads `(`; the `MATH` variants are no longer used); then the fallback code
points. A Type 1 (TFM) font's text is its encoding's names through the same
list (`visiblespace` is U+2423), and it has no `ToUnicode` when a used name
has none. Measured before the port, by a prototype of the same algorithm
against xelatex's PDFs of the 49-case corpus: 243 of 248 native fonts and
33 of 33 Type 1 fonts equal; the other 5 were math fonts whose local copies
were another version than the CI image's. The no-TeX-Live bundle does not
ship TeX Live's `glyphlist` package, so there the name step finds nothing,
as xdvipdfmx without those files.

## 4C. Phase S3, stage 1 (2026-10-09): `flashtex-host-unicode`, cold

Lane XETEX-S3. **Ordering (lane decision, for review):** §3.3 moves the
shared runtime out of `crates/flashtex-engine` first. The Commander's
instruction for this stage is that Classic stays untouched, so stage 1
builds the Unicode host **beside** Classic's, in this crate, over the
pdfTeX engine's public interface only (`flashtex-engine` gains nothing,
changes nothing). The runtime extraction, the engine trait and the
resident, incremental engine for Unicode (§5 of DESIGN.md) are the next
stages; they change Classic's code under its gates and need that go-ahead.

- `flashtex-host-unicode --socket PATH` (`src/host`) speaks
  `display-list-v3` (§6 of the protocol) as `flashtex-host` does: `HELLO`
  (capabilities `compile`, `cancel`, `diagnostics`, `font-programs`,
  `font-formats`, `have-fonts`, `export`, `external-tools`,
  `halt-on-error`, `buffers`, `edits`), `COMPILE` (buffers and edits applied
  first; a newer one supersedes the running one), `CANCEL`, `BYE`. Each
  compile runs the engine in full as a child of the host invoked as
  `xelatex`, its pages streamed through a socket of its own; `.aux`-type
  changes give further passes (latexmk's rule, up to 5), each pass's
  pages replacing the previous; bibtex, biber and makeindex then run as
  latexmk would (`external_tools: auto`), with follow-up compiles; 3.3
  items a client did not accept are left out and the page flagged
  INCOMPLETE. `DONE` says `mode: cold`.
- Formats are FlashTeX's own: `xelatex.fmt` built by the engine as
  fmtutil does (`-ini -etex xelatex.ini`), cached under the engine build
  and validated against everything the INITEX run read and looked up.
- **Verified** (mac-m1max-a, TeX Live 2026): `flashtex-v3 build` with
  `FLASHTEX_HOST=flashtex-host-unicode` builds all 15 cases of
  `tools/xetex-pdfparity` (l001–l010, d01–d05) in 1.0–2.3 s each, and the
  PDFs equal `xelatex`'s structurally as the #1708 gate's baseline does
  (every glyph matched; the known `ToUnicode` differences). Format cache:
  12 s to build, 87 ms to validate on a hit. `tests/host.rs` (two passes,
  OpenType fonts on the wire, an edit and its diagnostic, export, cancel).
  Release binary 6.3 MB (Classic's `flashtex-host` unchanged, not linked).

**`[fonts]` (stage 1b, modes PROPOSAL.md §4.5).** `src/host/fonts.rs`
turns the manifest's roles into hook code on the engine's first line
(`\AddToHook{class/after}` loads `fontspec` and sets text/sans/mono;
`\AddToHook{begindocument/before}` loads `unicode-math` and sets the math
font only when the document has not loaded `unicode-math`), each role an
`info` diagnostic and a log line; a name with a TeX special character is
refused with a warning. The oracle is `xelatex` on that same first line.
**Verified** (mac-m1max-a): three documents with `[fonts]` = Times New
Roman / Arial / Courier New / STIX Two Math against `xelatex` on the same
line: 0 structural differences, 65/65 glyphs, max 0.023 bp; the
document's `\setmainfont{Georgia}` wins over the role, and a document
that loads `unicode-math` keeps Latin Modern Math. `tests/host.rs` covers
the role, the info line, the refused name and the document's precedence.

**Cold path (lane XETEX-FAST, 2026-10-10).** Hot spares (`src/host/spare.rs`):
the host keeps the next run of a document's command started and stopped
just after the format is loaded, and lets it go at the next compile if
nothing it read has changed; the font map is indexed instead of parsed;
children run without the resolver's memo. Output byte-identical with and
without spares (PDF, log, display list). What remains slow, and the plan for
the incremental Unicode host after R2: `INCREMENTAL.md`.

## 5. Risks carried into S1–S3

| risk | mitigation |
|---|---|
| Glyph metrics through FreeType (heights, depths, italic corrections, bounding boxes) | Rewrite `XeTeXFontInst.cpp`/`XeTeXLayoutInterface.cpp`'s metrics against the vendored FreeType; compare every `\XeTeXglyphbounds`, `\fontcharht` etc. with xetex in lockstep cases |
| Shaping version lock: shaped output depends on HarfBuzz's exact version (and line breaking on ICU's) | Vendor HarfBuzz 12.3.2, FreeType 2.14.1 and TeX Live 2026's ICU as TeX Live builds them (sha256 in `third_party/<lib>/README.md`); a test pins the versions; an upgrade is a lane of its own with a lockstep run against the matching TeX Live | (ICU: see the next row)
| ICU deviation (lane M3-PANIC, #1816, accepted by the Commander 2026-10-12): ICU's code is **not** vendored, only TeX Live 2026's compiled line-break tables (`third_party/icu`: `line*.brk` from `libs/icu`'s ICU 78.2 data, sha256-pinned by `tests/pinned_libs.rs`), run by a Rust port of ICU's `RuleBasedBreakIterator` (`handleNext`, the forward break and dictionary caches, `UCPTrie`) in `src/native/linebreak.rs`. ICU's dictionary engines are ported (#2432, `src/native/dictbe.rs`: `ThaiBreakEngine`, `LaoBreakEngine`, `BurmeseBreakEngine`, `KhmerBreakEngine`, `PossibleWord`, `BytesDictionaryMatcher` and `BytesTrie` over ICU's own `.dict` files from `icudt78l.dat`, no LSTM, like TeX Live's data; sources of record in `third_party/icu/icu-src`; ICU4X's `icu_segmenter` is no longer used); other SA scripts get no breaks (ICU's `UnhandledEngine`). Bidi (`ubidi`) is the RTL lane's, not this one's | **Evidence** (run 38208911857): 287 of 287 words cut as TeX Live's xetex cuts them (`linebreak_xetex.tsv`, written by `tools/xetex-linebreak/probe.py`: 47 chosen over root, zh, zh_TW, ja, ko, `lb=`, Thai, Lao, Khmer, Myanmar, Tibetan, Hebrew, Arabic, Devanagari, emoji and format characters, plus 240 random words over ten locales); lockstep case `n023-linebreak-locale` equal (P-T1 + XDV). ICU4X's own line rules were rejected: they differed on 4 of 37 words. Dictionary engines (#2432, 2026-11-15): 150 more Thai words and 120 Lao, Khmer and Myanmar ones that are not whole dictionary words (fragments, misspellings, numbers, punctuation, PAIYANNOI, MAIYAMOK, random strings) cut as TeX Live 2026's xetex cuts them: 557 of 557; under ICU4X 110 Thai and 91 of the 120 others differed |
| C pointers in `mem` | Handles (S0's model): the runtime owns the glyph arrays; `copy_native_glyph_info`/`free_native_glyph_info` map to copy/free of a handle; checkpoints (DESIGN.md §5.2) snapshot the handle tables with the word space (§4.7) |
| XDV for native fonts (`define_native_font`, glyph arrays, `set_text_and_glyphs`) | `make_font_def` and `make_xdv_glyph_array_data` rewritten from XeTeX_ext.c, compared byte for byte with the path normalised |
| Font lookup by name without Core Text or fontconfig picks another face than `xelatex` | XeTeX's matching rules rewritten over the platform-free index (§3.1); P-T1 cases use fonts by file name first; name lookups are measured against `xelatex` on a named set of macOS and TeX Live fonts, and every difference is reported with the two candidate faces |
| PDF parity without xdvipdfmx: the `\special` language is large and partly undocumented | The set is closed by measurement on the S2/S3 corpora (§3.2); structural comparison (§3.5) names the first differing object; unknown specials are diagnostics |
| Splitting out the shared runtime changes the pdfTeX engine | Each step of §3.3 is a refactor gated by the pdfTeX engine's P-T1 lockstep, P-T2 and the drift test, and by `flashtex-host`'s size and start-up; the two binaries never share a process, so never kpathsea state |
| Build time: a second 74k-line generated crate in the workspace | Measure the workspace build with `flashtex-xetex` in it before S3 moves it; keep the path-filtered gate (§2) until the number is known |
