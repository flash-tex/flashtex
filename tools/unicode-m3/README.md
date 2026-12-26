# Unicode mode's M3 gate: harnesses

The M3 row of `docs/design/modes/PROPOSAL.md`'s milestone table ("Unicode in
the product") names the gate. This directory measures each criterion;
`.github/workflows/unicode-m3.yml` runs them on GitHub-hosted runners (Linux
with the pinned TeX Live 2026 as the oracle; macos-15, which has no TeX
Live, for the bundle-only run and Core Graphics). Expected results come
only from TeX Live's `xelatex`/`xetex`, never from FlashTeX.

Which runs do what (hosted macOS is the scarce runner): the macOS leg runs
on main, on a manual run (`gh workflow run unicode-m3.yml --ref <branch>`),
on a pull request labelled `full-ci`, and on a pull request or branch push
whose own files match the build job's `MAC_PATHS`; the `classic` job's six
fixed U3 commits are built on a manual run only (a push or pull request
builds this commit's `flashtex-host` alone). A branch push and its pull
request share one concurrency group, so one run tests a head.

| M3 criterion | harness |
|---|---|
| Unicode corpus (fontspec, unicode-math, polyglossia, xeCJK; Q2's corpus) at P-T1 100 % | `corpus.py assemble`, then `tools/xetex-lockstep/latex.py --cases-dir` (P-T1 + XDV against `xelatex -no-pdf`) |
| Export gate per Q2 | `tools/xetex-pdfparity/run.py --cases-dir --no-visual --pdf-dir` (structural, Linux), `visual.py` (Core Graphics at 2× and 3×, macOS) |
| §1.2 latency on xelatex bench documents | `latency.py` (instructions on hosted runners; wall time pending the reference Mac) |
| Incremental soundness sweeps on Unicode | `host_sweep.py` (the host's reuse between compiles: spares against cold); Unicode mode has no incremental engine to sweep yet |
| A no-TeX-Live run of the corpus from the bundle | `notex_corpus.py --mode notex` (macOS, sandboxed), compared with `--mode texlive` and with xelatex |
| `[fonts]` fixtures: P-T1 + XDV against xelatex on the effective source; precedence | `fonts-cases/` through `latex.py` (first line from `fonts_line`, expected and forbidden fonts per fixture), and `crates/flashtex-xetex/tests/host.rs` |
| Classic lockstep, P-T1/P-T2, latency, `flashtex-host` size and start-up unchanged | `host_startup.py` at each U3 merge and its first parent (the `classic` job); Classic's own gates in `ci.yml` |

`mode_gap.py` (`.github/workflows/unicode-mode-gap.yml`) is outside the M3
table: keystroke latency of the Unicode mode against the pdfTeX mode on T7's
120-page `full-120`, both hosts driven by `dl3-keys` on one machine.

## The corpus

`corpus.json`: the existing xelatex cases (`tools/xetex-lockstep/latex-cases`,
`tools/xetex-pdfparity/cases`), new ones in `cases/` (polyglossia with Latin,
Greek, Cyrillic, Hebrew and Arabic scripts; xeCJK and ctex with Chinese and
Japanese; fontspec by family name; unicode-math with four more math fonts;
beamer), TeX Live documentation sources (fontspec's and unicode-math's
examples, the unicode-math symbol list, polyglossia's manual, xeCJK's twelve
examples, the thuthesis template), fetched from tlnet's archive and pinned by
SHA-256, and the `[fonts]` fixtures of `fonts-cases/`. Fonts a document names
that TeX Live does not ship (Windows and Adobe CJK fonts) are rewritten to
TeX Live's own in the source both engines read (`cjk_subst`, `subst`).

```sh
python3 tools/unicode-m3/corpus.py list
python3 tools/unicode-m3/corpus.py assemble --out DIR --fonts-line crates/flashtex-xetex/target/release/examples/fonts_line
python3 tools/xetex-lockstep/latex.py --engine BIN --cases-dir DIR --json pt1.json
python3 tools/xetex-pdfparity/run.py --engine BIN --cases-dir DIR --no-visual --pdf-dir PDFS --json export.json
python3 tools/unicode-m3/summarize.py RESULTS-DIR
```

`u13-realdoc-paper` is a real document rather than a feature probe: one
paper that loads fontspec by family name, a project font from its own
`fonts/` folder (JetBrains Mono, OFL, copied from the app's resources by the
case's `files` entry: `[[repository glob, directory in the case], ...]`),
unicode-math, polyglossia with Greek, Hebrew and Arabic, xeCJK and hyperref
together. Its macOS counterpart on system fonts is
`tools/displaylist/unicode-cases/u14-realdoc-system.tex` (Unicode preview
parity).

`u14-bidi-numbers` probes ICU's bidi runs inside native words (#1777) on
TeX Live's own fonts (Amiri, David CLM), so the Linux oracle checks what
`l011-bidi-rtl` checks on macOS system fonts: European, Arabic-Indic and
Extended Arabic-Indic digits in right-to-left words, number separators and
terminators, signs and brackets, words with no strong character (whose
level comes from the font's script), and `\XeTeXinterwordspaceshaping` 0, 1
and 2. `p03-polyglossia-arabic` and `p04-polyglossia-hebrew` are the Unicode
corpus's documents of the same issue (`tools/xetex-corpus/docs`).

The `tl-*` cases (family `tl-doc`) are unmodified TeX Live 2026 documents
that need xelatex: bidi, bidi-atbegshi, eledmac, reledmac, eledform, ctex
through alterqcm, pgfornament-han's beamer sample, and others, one to two
per package. They come from the xe-pkg-wide lane, which compared 617
`doc/` and `source/` documents beyond uni-m3's 503 with xelatex. Each one
listed here met all of these conditions:
- compiled with no error on both passes, on its own in an empty directory;
- matched xelatex (MacTeX TL 2026) in log, box dumps, XDV and structural PDF;
- is at most 20 kB;
- reads no other local file, file date, random number or tagging UUID;
- comes from a package whose catalogue licences are all LPPL or CC BY.

Each case's `source` names the TeX Live path and licence. They run with
`trace: boxes` and `reference_clean`.

A case directory may set `trace` to `boxes` (box dumps at every `\shipout`,
no `\tracingall`) for documents too long to trace in full; the P-T1 results
say which cases were compared that way.

Fonts by name: on Linux xetex finds them through fontconfig and the port
through its own index, so the workflow gives both the same directories
(TeX Live's `fonts/opentype` and `fonts/truetype`, and `/usr/share/fonts`).
