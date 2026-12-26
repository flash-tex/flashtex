# package-smoke

One small `.tex` per common LaTeX package (article class, one or two `\usepackage` lines, a handful of lines using the package's main commands), so the candidate engine can be compared with pdfTeX on real package usage (DESIGN §8 T3 breadth). MIT; inputs only, expected output always comes from pdfTeX 1.40.29 at run time.

- `*.tex`: 59 documents. Every one compiled cleanly with `pdflatex -interaction=nonstopmode -halt-on-error` in the default (restricted) shell mode when it was added: exit 0, no `! ` line, no undefined reference or citation. Written by Muse lanes (public technical content), re-run independently before landing. The `xkeyval` document is called `xkeyval-smoke.tex` because a job named `xkeyval.tex` shadows the package's own file when compiled directly.
- `smoke-a-manifest.json`, `smoke-b-manifest.json`: same schema (`packages` with file, package, pages and passes measured on pdfTeX; `skipped` with the reason). Skipped: `overpic` (needs an image argument), `preprint` (not installed).
- `run.py`: compares the candidate with pdfTeX (see below). `test_run.py`: its unit tests with fake engines (`python3 -m unittest discover -s tools/package-smoke`).

## What `run.py` checks

```sh
FLASHTEX_POOL=... FLASHTEX_FORMATS=... python3 tools/package-smoke/run.py --candidate BIN [DOC ...]
```

Each document is compiled twice, in the same fresh directory, by the candidate and by the reference (format pdflatex, lockstep `capture()`), and is `equal` only if on both passes: the exit codes agree; the compared transcripts agree, including the per-shipout box dumps (the runner sets `\tracingoutput` and the `\showbox` limits to the maximum in a small wrapper); both runs wrote a PDF that passes the lockstep integrity check (a run that writes none FAILS); and the PDFs are equal after `qpdf --qdf --object-streams=disable --deterministic-id` (P-T2; that `/ID` depends on content, not path, so nothing is stripped, and a missing or failing qpdf is a harness error). The reference must be pdfTeX 1.40.29. A missing, refusing or hanging candidate counts as DIFFERENT for that document. Exit status: 0 all equal, 1 some differ, 2 harness or usage error (unknown document name, empty selection, wrong reference version, qpdf missing or failing).

This is a comparison of transcripts, box dumps and PDFs, not the `tools/parity` P-T1/P-T2 numbers of the packages tier.


### PDF comparison is stricter than a trailer-only `/ID` strip

The PDFs are compared as qpdf's `--qdf` view with `--deterministic-id`. qpdf then writes an `/ID` that depends on the file content and not on its path, so nothing is stripped from the text. This is stricter than removing the second half of every `/ID [<hex> <hex>]` line: a content stream that merely contains an `/ID [<..> <..>]` literal is compared like any other content, and a change inside it is reported as DIFFERENT. Consequences:

- A candidate PDF that qpdf cannot read fails that document (`PDF unreadable by qpdf`), and the run continues.
- qpdf missing, timing out, or unable to read the *reference's* PDF is a harness error (exit 2).

## Result (candidate built from main `11d364f75`, pdfTeX 1.40.29, TeX Live 2026)

420 documents, 420 equal, against a candidate built from main `d809f9a79` (which includes #1265's PK/Type 3 port), pdfTeX 1.40.29 as the reference, TeX Live 2026. Before that port, 6 differed (`bbm`, `bold-extra`, `concmath`, `dingbat`, `ifsym`, `yfonts`): each loads a font that exists only as a bitmap (for example `bbm10`, `ifwea10`, `cmbcsc10`, `yinit`) and has no `pdftex.map` entry, so pdfTeX embeds it as Type 3 and the candidate aborted (issue #1218). The 420 documents are in seventeen manifests (`smoke-*-manifest.json`, all with the keys `packages` and `skipped`), each listing the packages it covers and the ones it skipped with the true reason.

Documents named `<pkg>-smoke.tex` exist for packages whose own files include `<pkg>.tex` (for example `xy`, `chemfig`, `pstricks`). The runner copies every document to `smoke-doc.tex`, so the suffix is not needed to avoid a clash; it only keeps the package's file name free. `pstricks-smoke.tex` and `pstricks-add-smoke.tex` are load-only: PSTricks drawing commands need the dvips route and are undefined in pdfLaTeX.

## Adding a package

Installed (`kpsewhich <pkg>.sty`), under 40 lines, no external files, no images, no bibliography or index, no `\write18`, compiles cleanly on pdfTeX after at most two honest fixes to your own file. Never edit a file to hide an error.

## Wave 4 and the sample behind it

`sample-400.json` lists the 400 paper IDs (a fixed, evenly spaced pick from `tools/parity/corpus/nightly-5k.json`) and the document frequency of every package they load. Every package used by seven or more of those documents already had a document. `smoke-g1` to `smoke-g4-manifest.json` add 64 documents for the most frequent installed packages that did not: 53 in `g1`-`g3` (the first 54 of the ranked long tail, less `lpic`) and 11 in `g4` (`mathscinet`, `pslatex`, `rawfonts`, `ucs`, `pst-plot`, `pst-grad`, `pst-math`, `pst-node`, `texdraw`, `luainputenc`, `lpic`, where `lpic` now has a real document using `example-image` from `mwe`). `g4` also lists what stays out and why (`auto-pst-pdf` needs shell escape; `babelbib` needs a BibTeX database; `pgflibrary*` are TikZ libraries, not packages). The `pst-*` documents only load the package, because pdfLaTeX cannot draw PostScript; the text is typeset. The e-prints themselves were fetched into a private cache, counted and deleted, and are not stored. The corpus is now 484 documents in 21 manifests.

## TeX Live example documents (`tl-*.tex`)

`tl-<package>.tex` are 454 example documents shipped in TeX Live 2026's `texmf-dist/doc/latex/<package>/`, copied unmodified (each keeps its own header and licence). `smoke-tl1-manifest.json` lists every one with its source path, sha256 and the package's catalogue licence from `tlpkg/texlive.tlpdb`; only packages whose licences are all LPPL, MIT, BSD, public domain, CC0, Apache 2, Knuth, OFL or CC BY were taken (no GPL, FDL or "other-free" files). Selection (lane pkg-wide, 2026-12-25): for each `doc/latex` package with no document here, the smallest single `.tex` with `\documentclass` (example/sample/demo/test names first) of at most 40 kB that inputs no other local file, includes no local image, loads no XeTeX/LuaTeX-only package and does not use shell escape; then kept only if pdfTeX compiled it cleanly on both passes in this runner's layout (exit 0, no `! ` line), the candidate built from main `bc024e38b` matched it on both passes (transcript, box dumps and qpdf-normalised PDF), the file is at most 20 kB, and it reads no file date, random number, embedded file or tagging UUID (documents whose own pdfTeX output changes from run to run). Of 969 packages tried, 631 compiled cleanly; 628 matched and 3 differed only through such run-to-run output (`duckuments`, `fcolumn`, `zugferd`).
