# Grammar-based parity fuzzer (fuzz-parity)

Differential fuzzing of FlashTeX's engine (`flashtex-initex`) against
pdfTeX on generated plain-TeX documents. MIT, Python 3 stdlib only (plus
`qpdf` for the P-T2 check when two PDFs differ in bytes). pdfTeX from TeX
Live is the oracle and only the oracle (DESIGN §13); nothing here is in
the product path.

`tools/fuzz` mutates seed cases; this tool instead *generates* whole
documents from a grammar aimed at corners the arXiv corpus rarely
reaches.

## Run

```sh
python3 tools/fuzz-parity/fuzz.py --candidate target/release/flashtex-initex \
    --seeds 0:500 --workers 2 --out /tmp/fzp --timeout 60
```

- `--seeds START:COUNT`: each seed is one document; `gen.generate(seed)`
  is a pure function of the seed (one `random.Random(seed)`), so a seed
  number plus the generator's revision is the whole test case.
- `--workers` is capped at 2.
- Exit 0 when every seed was equal (or `both-hang`/`both-signal`). Each non-equal seed is written to
  `OUT/<class>/<seed>/` (`doc.tex`, both normalised logs, `result.json`
  with the first difference); `OUT/summary.json` groups seeds by
  signature.

Each engine's `doc.tex` gets the same modification time (2001-09-09),
so `\pdffilemoddate{doc.tex}` is comparable.

`--formats DIR` (a directory holding the candidate's own
`pdflatex.fmt`) lets 15% of the documents be pdflatex documents;
`--latex` makes them all LaTeX.

Print one document: `python3 tools/fuzz-parity/gen.py 42`.

## What runs

Both engines run each document through the lockstep harness's
`capture()` (`tools/lockstep/run.py`): `-ini -etex`, nonstopmode without
`-halt-on-error` (so error recovery is compared too), max_print_line 1000,
error_line 254, `SOURCE_DATE_EPOCH=0`, `FORCE_SOURCE_DATE=1`, kpathsea's mktex scripts
off (`MKTEXTFM=0` & co.: a missing font is an error, not a METAFONT run), the same
`pdftex` argv[0], and shell escape off (`-cnf-line=shell_escape=f`). Each
engine gets its own directory. A document starts with
`\input plain` in INITEX (so `\patterns` are still allowed), sets
`\pdfoutput` (80% PDF, 20% DVI) and a random subset of the tracing
switches, `\showboxdepth`/`\showboxbreadth` and the interaction mode.

## What is compared (P-T1/P-T2, DESIGN §1.1)

In order; the first difference names the class:

| class | difference |
|---|---|
| `candidate-crash` | candidate died by a signal or exited 101 (panic) |
| `oracle-nondet` | the engines differed, and a second pdfTeX run differed from the first: pdfTeX is not repeatable on this input (uninitialised memory, e.g. a `\pdfcopyfont` font's DVI checksum), so there is nothing to match |
| `oracle-crash` | pdfTeX died by a signal and the candidate did not: nothing to match, but a pdfTeX bug to look at |
| `log` | the log after the lockstep normalisation (`compared_lines`: banner, paths, dates and the §1.1 accounting lines replaced by placeholders). It holds every `\showbox`, `\showlists`, `\show...` and tracing line and every shipped box |
| `rc` | exit codes |
| `output` | only one engine wrote a PDF/DVI |
| `pdf` | PDF bytes differ and `tools/parity` `compare_pt2` fails (qpdf-normalised content streams, fonts, resources, media boxes) |
| `dvi` | DVI bytes differ |
| `terminal` | stdout and stderr differ (after the same normalisation). kpathsea's `Not writing to`/`Not reading from` refusals are taken out first and compared as a list of their own (`kpse-msg`): the capture merges stderr into stdout, so where a refusal lands depends on when the engine last flushed stdout |
| `timeout` | one engine exceeded `--timeout` |

`equal-pt2` counts the seeds whose PDFs pass P-T2 but differ in bytes
(the two engines' PDFs are usually byte-identical, so these are worth a
look; P-T2 does not compare annotations, outlines or the catalog).

Two outcomes are not differences and do not fail a run: `both-hang`
(both engines exceeded `--timeout`) and `both-signal` (both died by the
same signal, in practice SIGXFSZ when a runaway loop fills the 64 MiB
output cap).

The signature is the class plus the first differing pair of lines with
digits masked, so one cause found at many seeds counts once.

## Grammar

`gen.py`, one method per area. A document is a preamble plus 4–14
independent chunks, each balanced on its own:

- paragraphs: `\parshape`, `\hangindent`/`\hangafter`, `\looseness`,
  `\emergencystretch`, `\lastlinefit`, tolerances, skips, the demerits and
  penalties, `\interlinepenalties`/`\clubpenalties`, `\pdfadjustspacing`,
  `\pdfprotrudechars` with `\rpcode`/`\lpcode`, `\pdfeachlinedepth`;
- hyphenation: `\patterns` for languages 1 and 2 in the preamble,
  `\hyphenation`, `\uchyph`, `\lefthyphenmin`/`\righthyphenmin`,
  `\hyphenchar`, `\exhyphenchar`, `\savinghyphcodes`, `\discretionary`,
  `\-`;
- math: `\mathchoice`, `\left`/`\middle`/`\right`, `\radical`, `\sqrt`,
  generalised fractions with and without delimiters, limits, `\nonscript`,
  `\mkern`/`\mskip`, style changes, the math spacing and delimiter
  parameters, `\fontdimen` changes of families 2 and 3, displays with
  `\eqno`/`\leqno`;
- vertical: `\vsplit` with `\splittopskip`/`\splitmaxdepth`, split marks,
  `\savingvdiscards`/`\pagediscards`/`\splitdiscards`, inserts,
  `\vadjust`, `\mark` and e-TeX `\marks`, `\leaders`/`\cleaders`/`\xleaders`
  (horizontal and vertical), output routines that show and ship boxes;
- alignments: `\halign`/`\valign` with `\span`, `\omit`, `\noalign`,
  `\tabskip`, `to`/`spread`, `\everycr`;
- characters and fonts: `\accent`, ligature/kern programs with
  `\noboundary` and `\/`, `\char` edge values, `\fontdimen` changes and
  extension, `\font ... at/scaled` edge sizes, `\pdffontexpand`,
  `\letterspacefont`, `\pdfcopyfont`, `\pdfnoligatures`, `\tagcode`,
  `\efcode`;
- expressions: `\numexpr`/`\dimexpr`/`\glueexpr`/`\muexpr` rounding and
  overflow, `\multiply`/`\divide`/`\advance` overflow, out-of-range
  dimensions and integers, `\gluestretch` and friends;
- strings: `\pdfstrcmp`, `\pdfescapestring`/`name`/`hex`, `\pdfunescapehex`,
  `\pdfmdfivesum`, `\detokenize`, `\unexpanded`;
- `\showbox`, `\showlists`, `\showthe`, `\showgroups`, `\showifs`,
  `\showtokens`, the tracing parameters, `\batchmode`/`\scrollmode`/
  `\nonstopmode`/`\interactionmode`, and a list of error-recovery inputs;
- pdfTeX objects and specials (`\pdfliteral`, `\pdfobj`, `\pdfxform`,
  links, destinations, outlines, `\pdfsavepos`, `\pdfcolorstack`), and
  file I/O (`\openout`/`\write`/`\openin`/`\read`/`\readline`,
  `\scantokens`, `\everyeof`);
- 8-bit and control characters through `\message`, `\write`, `\show`
  and `\tracinglostchars`, `\escapechar`/`\newlinechar`/`\endlinechar`
  edge values, lines longer than `max_print_line`;
- runs that end in a capacity overflow or a fatal error (rare, and last);
- pdfTeX's C parts and web2c (`web2cstuff`): `\pdfmatch` and
  `\pdflastmatch` (POSIX regex, invalid patterns), `\pdffilesize`,
  `\pdffiledump`, `\pdfmdfivesum file`, `\pdffilemoddate`, quoted and
  braced file names, `\tracingstacklevels`, `\showstream`,
  `\partokenname`/`\partokencontext`, `\lastnodetype`, `\pdfinsertht`,
  `\pdfcolorstackinit`, the interword-glue and kerning codes
  (`\knbscode` & co.), `\pdftracingfonts`, map files and lines;
- images and fonts at shipout (`media`): `\pdfximage` of TeX Live's
  mwe PDF, PNG and JPEG examples with sizes, pages, page boxes and the
  image parameters; virtual fonts (Times, Palatino, Helvetica); font
  expansion with and without `autoexpand`; `\letterspacefont`,
  `\pdfcopyfont`, protrusion; the ToUnicode and omit switches;
- e-TeX's less used parts (`etex`): TeX--XeT (`\TeXXeTstate`,
  `\beginL`/`\endR`, unmatched ends, displays, leaders and breaks in
  reversed text), `\fontcharwd` & co., `\parshapelength`/`indent`/`dimen`,
  `\currentgrouptype`/`\currentiftype`/`\currentifbranch`, the glue
  queries, `\lastlinefit`, discards, `\tracingnesting` across
  `\scantokens`, `\protected\edef`;
- the input file's own bytes (`rawbytes`): CR and CR LF line ends,
  trailing blanks, form feeds, NUL/DEL/8-bit bytes, `\endlinechar`,
  `\obeylines`, long lines;
- in a pdflatex document, LaTeX material (`latexstuff`, 40% of its
  chunks): sectioning and references, TikZ, colour, tabular/tabularx/
  longtable, listings, hyperref links, figures and `\includegraphics`,
  enumitem, amsmath, siunitx, soul/ulem, framed boxes, pdfpages,
  multicols, babel languages, 8-bit input; the preamble loads 0-4 of
  37 packages;
- what `changes/web2c.ch` re-specifies (`web2cch`): more than 256
  fonts (16-bit font numbers, DVI `fnt_def2`), repeated `\hyphenation`
  words, fonts at 2048pt or more, TFM names past 255 characters, `\mkern`
  and `\mskip` with non-mu units;
- the PDF writer (`pdfwriter`): object streams and files, reserved and
  reused object numbers, annotations, links of every kind, destinations,
  outlines, threads, the info/trailer/version keys, compression levels,
  page boxes and sizes, missing images, forms, colour stacks, and
  `openout_any`/`openin_any` (absolute, `..` and dot-file names).

With the mktex scripts off, a document that replaces the font map
(`\pdfmapfile{x.map}` without `+`) ends in pdfTeX's `Font cmr10 at 72 not
found`, in both engines alike.

Random numbers: every `\pdfuniformdeviate`/`\pdfnormaldeviate` the grammar
emits follows a `\pdfsetrandomseed`, and the preamble sets one too (pdfTeX seeds from the clock, and a deviate in an argument or a `\write` can be expanded before the `\pdfsetrandomseed` beside it runs).

## Terminal interaction

```sh
python3 tools/fuzz-parity/interact.py --candidate BIN --cases 0:300 --out /tmp/fzi
```

The capture above closes stdin, so error prompts and `\read16` only ever
see end of file. `interact.py` runs small INITEX documents of errors, in
each interaction mode, with a scripted stdin: help, deletions, `i`/`I`
insertions, `x`, `q`/`r`/`s`, `e`/`E` (with `TEXEDIT=true`), plain lines,
Control-D. It compares the exit code, stdout, stderr (on its own) and the log after the
banner. A case number is the whole test case.

## The alignment and output-routine grammar (`--grammar align`)

`gen_align.py` is a second grammar, aimed only at the parts of tex.web the
hand audits keep finding holes in: alignments (Part 37) and the page
builder and output routines (Parts 44-46). It serves both fuzzers:

```sh
python3 tools/fuzz-parity/fuzz.py --grammar align --candidate BIN --seeds 0:600 --workers 2 --out /tmp/fa
python3 tools/fuzz-parity/minimize.py --grammar align --candidate BIN --seed 123 --out min.tex
python3 tools/fuzz-replay/fuzz_replay.py run --grammar align --fonts --engine BIN --seeds 0-2999 --jobs 2 --nice --out /tmp/far
```

- **Parity documents** (`generate`): this tool's preamble, then 3-10
  chunks, each an alignment chunk or a page chunk. Alignments: `\halign`
  and `\valign` with `to`/`spread`; templates with `\hfil`, `\span`'d
  macros, `\tabskip` in u_j, two `#`s or none; periodic preambles;
  `\span`, `\omit`, `\noalign`, `\cr`, `\crcr`, a `\let`'d `\cr` or `&`,
  `\span\mycr` ending a preamble (a preamble does not expand macros);
  `\everycr`; nested alignments; display alignments; `\lastbox`,
  `\unskip`, `\vsplit` on the result; leaders, `\pdfsavepos` with a
  `\write` of the position, `\special` and `\pdfliteral` in cells; error
  recovery (a misplaced `&`, `\cr`, `\noalign`, `\omit`, extra tabs).
  Pages: output routines that show, split, copy, put back or ship
  `\box255`, read the marks (`\topmark` & co., e-TeX's `\marks`, the split
  marks), `\outputpenalty`, `\insertpenalties`, `\deadcycles` and the page
  dimensions, and set `\holdinginserts` or `\vsize`; page material with
  inserts and their `\count`/`\dimen`/`\skip`, plain.tex's footnotes and
  floats, marks, `\vadjust`, penalties down to -20000, `\pagediscards`.
  Material an output routine adds to the contributions (an insert, a mark,
  a copy of the page) is bounded by `\count6`, and an output routine that
  puts `\box255` back does not also ship it: either loops for ever.
- **Replay cases** (`generate_replay`): no plain.tex; `\measure` holds
  alignment or page items as a measure call (BOX-MEMO.md §2: local boxes in
  a group, results through `\global` registers), as a draw call (§10.3)
  made in `\hbox`es, `\halign` cells, an output routine or the main
  vertical list, or as a pure call (D9's kind) or a cell call made inside
  cells, templates and `\everycr`'s `\noalign`, after `\relax` (at a cell's
  start the `\omit` look-ahead, and after `\kern0pt` its look-ahead for a
  space, expand the call before `big_switch` sees it). The cases avoid
  errors and box warnings, which abandon a recording. Between calls the
  document changes `\everycr`, `\pre`, `\tabskip`, `\endrow`, the output
  routine, `\hsize` and `\vsize`.

## Minimise

```sh
python3 tools/fuzz-parity/minimize.py --candidate BIN --seed 123 --out min.tex
python3 tools/fuzz-parity/minimize.py --candidate BIN --tex OUT/log/123/doc.tex
```

ddmin over chunks, then lines, then space-separated tokens, keeping an
input only while it differs with the same class and signature (`--any`:
any difference).

## Smoke test

```sh
python3 -m unittest tools/fuzz-parity/test_fuzz_parity.py          # < 30 s
FUZZ_PARITY_CANDIDATE=BIN python3 tools/fuzz-parity/test_fuzz_parity.py
```

Generator determinism and shape, ddmin, and (with `pdftex` on PATH) the
oracle against itself on fixed seeds 0, 1, 2 and 7: the harness must call
two runs of one engine equal. With `FUZZ_PARITY_CANDIDATE` the candidate
is compared with the oracle on the same seeds.
