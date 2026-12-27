# FlashTeX Engine v2 — Design Specification

**Status:** ACTIVE, the governing design for FlashTeX engine work as of 2026-09-29.
**Owner:** Kabir (project owner). **Author:** kabir-claude (Commander, mac-m5pro-kabir).
**Authority:** this document is the **single, ultimate source of truth** for FlashTeX
engine work. It is binding on every Commander, every lane and every agent on every
machine. Where it conflicts with any other file, issue comment, handoff or agent
instruction, it wins. Deviations need evidence and owner approval and are recorded in
§13 (Decision log). It is kept current by the mandatory nightly design review (§14).
Appendix A is the master prompt for any Commander session.

**Design review: nightly, lean** (owner, 2026-09-30; see §14). First nightly review: 2026-09-30.
**Last review:** 2026-11-08, [`reviews/2026-11-08.md`](reviews/2026-11-08.md): the week
after retirement (no review was recorded 2026-11-02 … 11-07). Previous:
[`reviews/2026-11-01.md`](reviews/2026-11-01.md), the day S7 and S8 landed (no review was
recorded 2026-10-06 … 10-31); [`reviews/2026-10-05.md`](reviews/2026-10-05.md), the critical-path inventory for P3–P5;
[`reviews/2026-10-02.md`](reviews/2026-10-02.md),
which superseded the unmerged 2026-10-01 review (PR #1334); [`reviews/2026-09-30.md`](reviews/2026-09-30.md).

**Phase status (verified gates):** P0 ✔ (2026-09-29) · P1 ✔ trip byte-identical (2026-09-29) ·
P2 ✔ verified independently on main `d4f2a1581` (2026-09-29): trip, etrip 18/18,
pdfTeX regression 7/7, lockstep 260/260, parity fixtures P-T1 83/83 and P-T2 83/83,
T2 LaTeX suites 1,520/1,529 with 0 unexpected failures · **P3 ✔ verified and gated on main
`2e7203e03` (2026-10-05): preview 669/669 at 0 px, P-T2 86/86, positions 86/86 exact; CI
`preview-parity.yml` run 37381958089** (§12) · **P4 ✔ met 2026-10-21** under the owner's
ruling at S4 (T7 reference run #1876, 120/120 gated rows; §12) · **P5: retirement complete
(S7 #1888, S8 #1902, 2026-11-01); three complete all-green boards with #1915's T3 baseline
on main `6e66beddf` (41655949084, 41851982711, 42357659737, 11-03 … 11-07); not met while
main's post-merge CI is red (#2144)** (§12).
**Status 2026-12-12 (main `1ac9f7b25`; §12's 2026-12-12 table is current):** P3's preview sweep
is red (31 probe renders, #2214), P4 has no T7 reference run since 10-21, and P5 is not met:
the board is red on infrastructure (qpdf under AppArmor) and main is red.

*The rest of this block is the 2026-10-05 snapshot, kept as recorded; §12 is current.*
Re-measured 2026-10-05 on the NixOS PC (TeX Live 2026) on main `9f29302fe`
(reviews/2026-10-05.md §2):
- lockstep **1,466/1,466**;
- fixtures P-T1 **86/86** and P-T2 **86/86**;
- T7 30/56 (non-reference);
- the nightly's T2 harness fails before the engine runs;
- **the fixture soundness test fails** (conf-paper edit 0, §5.3).
**CI gates** lockstep, the P-T1/P-T2 fixtures (`merge_group`, #1262) and, since #1336
(2026-10-02), `trip`, `etrip` and `pdftex-regression` (`CI required`). Not gated: the P5 board
(daily, not all green: T2 1,576/1,590 with 14 unexpected, T4 missing), T2 (the nightly has
failed 4 nights of 4 since 10-01), T7 (no reference host) and the zero-tolerance preview sweep
(it skips in CI) (§8).

---

## 0. Summary

FlashTeX replaces its hand-written LaTeX re-implementation with a **faithful TeX
engine**: a Rust port of pdfTeX (TeX82 + e-TeX + pdfTeX primitives) that runs the
**real `latex.ltx` format and unmodified TeX Live packages**. Parity with pdflatex
therefore holds by construction, not by porting packages one at a time.

Speed does not come from doing less than TeX does. It comes from:

- a resident engine;
- page-level copy-on-write checkpoints;
- restarting at the edit and stopping once the engine state converges;
- viewport-first typesetting;
- a native Core Graphics/Core Text preview that is pixel-identical to the exported PDF.

Measured on an M5 Pro, real TeX already sets a page of text in 0.8–4 ms. Its visible
slowness is fixed per-run cost (170–410 ms), and that cost is what we remove.

---

## 1. Goals, priorities, success metrics

Priorities, in strict order (owner, 2026-09-21; unchanged):

1. **Full parity.** 100% usable for any TeX document that pdflatex compiles.
2. **Speed.** No *noticeable* latency on warm compiles, including long and complex
   documents. 1 ms versus 10 ms doesn't matter; noticeable delays do.
3. **Maintainability and stability.** Nothing is hand-added one symbol or package at
   a time. Nothing crashes. The code is readable, and every behaviour has a reference.

**Reuse before building (owner, 2026-09-29).** When an open-source component already
does exactly what we need with no compromise, use it; don't reinvent it. "No
compromise" means it meets our parity bar, it is at least as fast on every path that
matters, its licence fits its side of the §3 boundary (nothing GPL on the MIT side),
and it is maintained or small enough to own. Build our own only when it is measurably
faster on a path users notice (a faster wheel), or when nothing existing meets the bar.
Every lane that builds something states in its report what it evaluated and why it
did or didn't reuse it. Porting `pdftex.web` rather than writing a new TeX (D2/D3) and
shipping TeX Live's zlib (§6.3) are this rule applied.

### 1.1 Parity definition (gating tiers)

| Tier | Definition | Role |
|---|---|---|
| **P-T1** | At every `\shipout`: identical box dumps (`\showbox`/`\tracingoutput`, `\showboxdepth=\showboxbreadth=∞`) and identical `\tracingall` logs to a pinned pdfTeX, both **in PDF mode**. | **Primary gate** |
| **P-T2** | Identical embedded font subsets and identical content streams after qpdf normalisation and object renumbering. | Export gate |
| **P-T3** | Byte-identical PDF, including `/Producer`, IDs and dates. | **Optional** "reproducible export" mode only; never a gate |

**P-T1 normalisation (ruled 2026-09-29).** Only capacity and output-size accounting
is normalised out of P-T1 logs, identically in `tools/lockstep` and `tools/parity`:
- `\tracingstats` memory-usage lines ("Memory usage before/after", "still untouched");
- the end-of-run "Here is how much of TeX's memory you used" block;
- the "PDF statistics" block;
- the **byte count** in "Output written on … (N pages, B bytes)". The page count stays
  compared;
- values assigned from `\pdfelapsedtime` (a macro whose first command is `\edef\X{\the
  \pdfelapsedtime}`, `\R=\pdfelapsedtime` for a `\count` register or `\R=\pdfelapsedtime sp`
  for a `\dimen` one, and that value shown again on the same name at the same save level) are
  masked, because pdfTeX's own traced log differs between runs there; ruled 2026-10-03 by the
  Commander, #1462.

These reflect the memory representation (§4.2) and the PDF writer (P-T2 territory),
not typesetting. Each harness still reports them as a separate, non-gating
**accounting check**, so drift stays visible. Everything else in the log stays strict.

*As built (review 2026-10-02, §13 R11).* Two more things are not typesetting and are handled
in `tools/parity` as well: the **run's own paths** (the work directory becomes `<WORKDIR>` and
kpathsea's TEXMFVAR, set or defaulted, `<TEXMFVAR>`; `capture.workdir_subs`, #1351, #1375),
because oracle and candidate run in different directories; and logs too large to hold
(multi-GB `\tracingall`) are compared as a **streamed fingerprint** whose strict and box parts
must be equal (`pt1stream`, #1341). A streamed comparison names no first differing line, so
a streamed P-T1 failure is reproduced by hand before it is reported as an engine difference
(#1375 was a harness false fail found that way).

Byte identity is not the goal. Matching bytes would mean forging pdfTeX's
`/Producer` and banner strings and chasing every pdfTeX release. Users perceive
breaks, positions and glyph shapes, which P-T1 and P-T2 cover completely.

### 1.2 Latency targets (M-series; checked by benchmark gates in §9)

| Situation | Target (gated quantity defined below) |
|---|---|
| Edit inside a paragraph, any document length (up to 1,000 pages) | ≤ 16 ms p95 for the edited page |
| Edit that reflows later pages | edited page ≤ 16 ms; later pages refreshed in the background, stale ones marked |
| Preamble edit | ≤ 400 ms to first visible page (full run from the format) |
| Reopening a recently edited document | ≤ 100 ms to first visible page (stored pages, shown stale until the host confirms; a pre-warmed host does not count) |
| Scroll and zoom | 120 Hz; no drawing on the main thread |

**What is gated (owner, 2026-09-30, decision 1).** The edit rows gate **key event
(`NSEvent.timestamp`) → preview commit** (the `CATransaction` that installs the edited page)
**≤ 16 ms p95**, split into **host ≤ 11 ms** (COMPILE written → edited-page frame read) and
**app ≤ 4 ms**. Key → *presented* is to be as low as possible: it is measured and reported,
not gated. Its floor is the window server, which presents a commit no sooner than two 120 Hz
frames later (15.9–16.0 ms minimum, 16–24 ms typical; app-v3-5 evidence, #1332). Every report
names the quantity it measured.
**Speed everywhere, memory everywhere (owner, 2026-10-06, after trying the app on 1,000 pages).**
- **Reference hardware is the slowest supported Mac (M1-class), not the newest:** key → preview
  commit ≤ 20 ms p95 for keys 50 ms apart on 1,000-page documents and on *Infinite Descent ×2*,
  measured there (the host ≤ 11 ms / app ≤ 4 ms split stays the engineering budget).
- **The editor is a text editor first:** key → glyph drawn in the editor ≤ 1 frame (8 ms at
  120 Hz) p99, independent of document size, compile state and host traffic. No preview work
  ever blocks typing, including during the initial compile.
- **Opening:** the visible page appears ≤ 1 s after open on a typical Mac, the rest streams in;
  edits during the initial compile are as fast as after it; total cold-compile time and peak
  memory are driven down continuously (P6 work that serves these targets is P4-critical).
- **Performance modes (owner, 2026-10-06):** *Low Memory* (small retention budget, sparse
  checkpoints, memory returned promptly; a little slower), *Balanced* (default; all gates) and
  *High Performance* (large budget, dense checkpoints, keep-warm and prepare-ahead always,
  everything cached, exact parallelism; fastest). Each is a named profile of the host and app
  knobs, switchable live; correctness is identical in every mode (lane PERF-MODES).
- **Heavy benchmark: *Infinite Descent ×2*** (owner, 2026-10-06): Clive Newstead's book
  (diagram- and formatting-heavy; codeberg cnewstead/infdesc `48825c5`, never committed) with its
  whole body typeset twice in one document, 1,142 pages (`tools/parity/corpus/infdesc_x2.py`).

**Typing speed (owner, 2026-10-06).** The gate holds for **continuous typing with keys as
close as 50 ms apart** (about 240 wpm; the owner's floor is 200 wpm, ~60 ms), not only isolated
keys: every key at 50, 60, 80, 100 and 150 ms intervals meets the targets above for its *own* edited page, and every key is painted by its
own compile (a key folded into a later compile is a miss). T7 gates these as its `typing@Nms`
rows (#1605; 50/60/80 ms rows added by lane P4-TYPING-200WPM).

*Superseded (review 2026-11-01):* P4 was met on 2026-10-21 by the T7 reference run #1876 (120/120 gated rows; §12 P4). The status below is the 2026-10-05 record.

**Status (review 2026-10-05; REPORTED unless marked; no reference run exists).** The one
harness is `tools/incr-bench/t7.py` (#1391). Its only run is on main `ab9893935`. It was on an
M1 Max, on battery, in Low Power Mode, so it is non-reference
(`docs/evidence/t7-latency-2026-10-02/`). It passed **8 of 56** gated rows:
- the edited page's host share ≤ 11 ms p95 in 4 of 48 in-body rows: plain-* 8–23 ms, full-*
  19–122 ms;
- preamble at full-1000: 3.4–4.8 s, before #1300. After #1300, full-* took 413–498 ms in Low
  Power Mode (`p4-preamble-cost-2026-10-02`);
- cold reopen, host share: 544–721 ms.

About 15 incremental PRs have landed since that run (#1300, #1397, #1404, #1414, #1439, #1442,
#1498, #1507, #1533, #1536 and others).

**Re-measured 2026-10-05 (VERIFIED, NixOS PC, main `9f29302fe`; non-reference: shared PC, power
state unknown, load 0.7–3.4).** 30 of 56 rows pass
(`reviews/2026-10-05/t7-table.md`):
- **every preamble row** (plain-* 74–90 ms, full-* 296–335 ms p95);
- **every in-body row on plain-10, plain-100 and plain-300** (≤ 9 ms p95).

The misses are the in-body rows of full-10, full-300 and full-1000, three of full-100, and five
of plain-1000, at 11.2–21.6 ms p95. In addition:
- a cold reopen takes 298–384 ms (host share);
- RSS is 1.18 GB at plain-1000 and 1.49 GB at full-1000, over the 1 GB budget (§5.2).

In the app:
- key → commit p95 is 20–31 ms with keep-warm off (`docs/evidence/app-v3-preview-2026-09-29/`);
- main-thread work per keystroke fell 41 → 11 ms (#1432);
- reopen from stored pages is 16–29 ms in the running app, which meets its row, and
  **101–365 ms at launch**, which does not;
- the preamble row has never been measured to the first visible page in the app.

**The gate is not met**, and its host is an open owner question (Q1, §8).

---

## 2. Decisions and their evidence

These decisions came from a six-track research study, a fresh parity evaluation, pdfTeX
benchmarks, an adversarial review and preview-renderer measurements, all dated
2026-09-29. The evidence is summarised in Appendix B.

| # | Decision | Rejected alternatives and why |
|---|---|---|
| D1 | **Faithful TeX engine running the real `latex.ltx` and packages** | *A (continue hand-porting)*: 70 packages hand-ported (≈42k LOC), 1 real `.sty`, arXiv L0 = 1.4%, and a structural ceiling. *C (embed pdfTeX/XeTeX C)*: rejected by the owner. |
| D2 | **Port pdfTeX (GPL-2+) in its own crate; the rest stays MIT** | *Clean-room MIT*: same runtime speed, but slower to build and less exact. The engine's language of origin has no effect on speed (§4). |
| D3 | **Port method: mechanical WEB→Rust translation of `pdftex.web`, keeping identifiers, § numbers and comments, then modernise under lockstep differential tests.** pdfTeX's C parts (writet1, image and PDF inclusion) are ported per file. *Note (review 2026-09-30): as built, the generated code is never hand-edited; behaviour changes go through WEB change files and modernisation through web2rust options (§4.1). Rewording "modernise" to that is **proposed to owner, see reviews/2026-09-30.md**.* | *c2rust of web2c's C*: loses names and comments (Tectonic's attempt was never merged). *Unaided hand port*: tex-rs stalled before reaching `\dump`/trip. web2js and web2w show that WEB translation passes trip. |
| D4 | **Keep TeX's data model** (flat `mem`/`eqtb`/save-stack/string-pool arenas, u32 tokens). Modernise only its representation, with semantics identical. | *Object-graph redesign*: NTS was trip-compatible but 10–20× slower and never extensible. RusTeX's approximate typesetting fails parity. |
| D5 | **Parity gate = P-T1 and P-T2**; P-T3 optional | Byte identity forces forged producer strings and gives nothing a user can perceive. |
| D6 | **Preview = Core Graphics/Core Text drawing from the display list**, cached per page, tiled at high zoom, composited by Core Animation (GPU) | *Custom Metal glyph renderer*: saves ≤ 0.4 ms of an 8.3 ms frame, differs from the exported PDF on 0.05% of pixels (fails the zero-tolerance parity check), and doubles renderer maintenance. *PDF + PDFKit per update*: +25 ms per update, +31 ms cold. *Vello/Slug*: don't match Core Text. See Appendix B.3. |
| D7 | **Checkpoint at every `\shipout` plus every ~20 ms of engine time, plus restart points between pages (after `build_page`, at least 0.5 ms of engine time apart); not per paragraph** (refined 2026-09-30, §13) | Measured: about 0.25–0.5 MB dirtied per page, against about 5× the memory for paragraph checkpoints that save at most about 2.4 ms. The between-page points (#1242, about 2.2 a page; logs 248 → 436 MB on full-1000) exist because TeX reads a whole paragraph before breaking it, so a restart would otherwise begin a page early; they cost about 1.8× the log memory, not 5×. |
| D8 | **Convergence by a canonical incremental 128-bit state hash, plus external read-sets** *Note (review 2026-09-30): not built this way. What is built is a direct comparison, a word diff plus a structural isomorphism of the node graphs (§5.3). Rewording D8 to it is **proposed to owner, see reviews/2026-09-30.md**.* | Raw memory comparison never matches after an edit (addresses shift). INCTeX's lesson is that dependency checks are required alongside state comparison. |
| D9 | **Guarded intrinsics deferred** until P-T1 parity | The review found tracing, `\globaldefs`, `\afterassignment` and error-path hazards. |
| D10 | **Speculative parallel segments dropped** | They win only when L3 has already stopped early. |
| D11 | **App ⇄ engine over a public, versioned display-list protocol on a Unix socket** | *Shared memory of internal structures*: the GPL FAQ treats that as close to linking. The socket costs 61 µs/MB. |
| D12 | **Use the user's TeX Live when present, a Tectonic-style bundle otherwise; build our format from their `latex.ltx`, cached by content hash** | *Our own format against their packages*: fails with "Mismatched expl3 files". |
| D13 | **Old engine frozen: fixes only** | Effort on code that D1 deletes is waste. |
| D14 | **Distribution outside the Mac App Store (DMG); iPad stays a separate MIT companion with no engine code** | The App Store conflicts with the GPL. The iPad talks to the Mac over its own protocol. |

---

## 3. System architecture and licensing boundary

```
 ┌───────────────────────── Mac app (MIT, Swift) ─────────────────────────┐
 │ editor · IDE · preview renderer (CG/CT → per-page/tiled layers → CA)    │
 │ protocol client ── display-list-v3 over Unix socket ──┐                 │
 └───────────────────────────────────────────────────────┼─────────────────┘
                                                         │ (public, versioned)
 ┌──────────────── flashtex-engine host process (GPL-2+) ┴─────────────────┐
 │ engine core (ported pdftex.web) · incremental system · file resolver     │
 │ display-list writer · PDF backend (ported writet1/images/pdftoepdf)      │
 └──────────────────────────────────────────────────────────────────────────┘
 iPad companion (MIT) ── nearby-v1/transfer-v1 ──► Mac app   (no engine code)
 TeX Live content (LPPL etc., unmodified) — user's install or fetched bundle
```

- **`crates/flashtex-engine`:** GPL-2-or-later, with a `LICENSE` in that directory.
  Nothing MIT may depend on it at link time, which a CI check enforces (§9).
- **Display-list protocol (`display-list-v3`):** documented in `docs/contracts/`,
  engine-independent (DVI/XDV-like semantics), MIT specification.
  v3.1 still carries TeX/pdfTeX assumptions; the capability-gated Typst extension (v3.3, §15.4) makes it
  carry Typst output (§15.4). No Apache-only or GPL code may enter its MIT crate (§15.9).
- **Typst host (`flashtex-typst-host`, MIT, linked to Apache-2.0 crates):** a separate
  process per Typst document; never linked to the engine (§15.2).
- **iPad target:** may not link any GPL crate, which a CI dependency-graph check
  enforces. The bundled `supported-latex.json` must be generated from MIT data, not
  from GPL code.
- **Ghostscript, if bundled for EPS** (Ventura removed native EPS conversion): AGPL,
  so run it strictly as a separate process.
- **The no-TeX-Live bundle (§4.4) is TeX Live content, not FlashTeX code.** It carries whole,
  unmodified TeX Live 2026 packages, each under its own licence (mostly LPPL; per package
  in the release's `packages.tsv`, from TeX Live's package database). FlashTeX's MIT and
  GPL licences do not cover these files and the bundle does not change their terms; nothing
  is patched, so LPPL clause 6 never applies. Each release's notes state this, list every
  package's licence, attach TeX Live's `LICENSE.TL` and `LICENSE.CTAN`, and point to TeX
  Live's source and documentation containers and its Subversion repository. The app ships
  only the lock (URL and digest); files are fetched after the user agrees
  (docs/distribution/texlive-bundle.md).
- **Naming:** never "TeX engine" or "pdfTeX" in product text. Use "pdfLaTeX-compatible".
- **Linked upstream libraries inside the engine (measured choices, P3):** TeX Live
  2026's kpathsea (LGPL-2.1), zlib (zlib licence), libpng (libpng licence) and
  **xpdf 4.06, which is GPL v2 or v3 only (not "or later")**. A binary that links xpdf
  is therefore distributable under GPL v2 or v3 only, exactly as pdfTeX itself is. The
  engine's own code stays GPL-2.0-or-later. Every vendored library carries its version,
  licence and sha256 in `third_party/<lib>/README.md`.
- **Legal review:** the owner arranges a review of §3 before public release. Development
  may proceed.

---

## 4. Engine specification

### 4.1 Source of record and port method (D3)

- **Reference:** `pdftex.web` (TeX Live 2026, pdfTeX **1.40.29**, pinned), which
  already includes e-TeX. The system-dependent behaviour web2c adds (file lookup,
  capacities, `\write18`, SyncTeX) is re-specified by us.
- **Step 1, `web2rust`.** A translator (in `tools/web2rust/`) takes the WEB Pascal subset
  to Rust. It keeps every identifier and section number (`// §NNNN`) and carries the
  WEB commentary as doc comments. It handles `goto` with labelled loops, as web2js
  did. Its output is committed and regenerable.
- **Step 2, modernise in place, one commit at a time,** each under the lockstep
  differential harness (§8). Remove globals into an `Engine` struct and use typed
  indices. Every change must keep P-T1.
- **As built (review 2026-09-30, track 1 §2.3).** Step 2 is **not** being done by hand, and
  the review recommends it never is: `src/generated/` (59,852 lines) is regenerated from an
  unmodified `pdftex.web` and is never edited (the web2rust drift test forbids it). All
  behaviour beyond `pdftex.web` is 2,236 lines of our WEB change files
  (`crates/flashtex-engine/changes/`) plus TeX Live's unmodified ones, as TANGLE and web2c
  work; modernisation happens through translator options (`--arena-cap`, `--scalar`,
  `--index-type`). An upgrade dry run (pdfTeX 1.40.28 → 1.40.29) broke 1 of 174 change-file
  hunks, fixed by a one-line re-indent, and the result passed lockstep 260/260. Rewording
  step 2 and D3 to this model is **proposed to owner, see reviews/2026-09-30.md**; the step 2
  text above stands until then.
- **Upgrade hazard, and the rule for it (adopted 2026-09-30, §13; future lane).** The risk is
  hand-copied `pdftex.web` knowledge, not the change files: about 290 numeric `@d` macros are
  copied by hand (`iso.rs` 114, #1230's `intrinsics.rs` 148, `readset.rs` 14,
  `checkpoint.rs` 9), and a release renumbers every later pool string, so a regenerated diff
  is about 6,300 lines of which about 6,280 are integer literals. Therefore: web2rust emits
  every numeric `@d` as a `const` in `generated/`, and hand-written code imports it;
  web2rust emits string-pool references symbolically, so a regenerated diff is about the size
  of the upstream delta; and each hand-proved rule (e.g. `dead_word`, `incr.rs:675`) records
  the `pdftex.web` § numbers it relies on plus a hash of their text, checked by a unit test
  that fails when an upgrade changes one. *Status 2026-10-02:* the first part landed as #1302
  (2026-10-01; web2rust names 996 `@d` constants at 7,583 sites with identical machine code).
  The hand copies are only partly switched to it: `iso.rs` and `intrinsics.rs` still hold 232
  numeric `const NAME: T = <literal>` definitions (VERIFIED by grep on 2026-10-05; 212 on
  10-02), next to a few that import `generated::consts`. String-pool references are not
  symbolic, and the hash-pinned tests are not started.
- **Rewrite proposal (2026-10-05; §13 R15).** `REWRITE.md` (on main since 2026-10-04) records an
  "owner decision" to stop regenerating `src/generated/` from `pdftex.web` and evolve the Rust
  directly. That would reverse step 1 and the as-built model above (D3). It is not in §13, and
  owner Kabir has not confirmed it. Until he does, the model above stands, and lane
  IDIOMATIC-REWRITE is parked as a P6 extra (§13, 2026-10-05).
- **C parts** (`writet1.c`, `writeimg`, `pdftoepdf.cc` (xpdf-based), `writeenc`,
  `writefont`, `mapfile.c`, `utils.c`) are ported per file under the same harness.
- **Existing crates** (tex-expansion, tex-boxes, paragraph-layout, math-layout,
  page-builder, TFM readers) become **oracles and test fixtures**. They are not the
  engine; one engine means one source of truth.

### 4.2 Data model and representation changes (semantics identical)

- `mem`, `eqtb`, `hash`, `save_stack`, `str_pool`, `font_info` and `trie` are flat
  arenas of plain-old-data. They are snapshot-friendly (§5.2) and pointer-free, so the
  format can be memory-mapped.
- **Allowed optimisations,** each proven identical by the lockstep harness:
  - `divide_scaled` as one exact 64-bit operation (it is 13% of a run today);
  - the font map parsed once per process, not per run (80–90 ms per run today);
  - an uncompressed, page-aligned, memory-mapped format (a gzipped format costs about
    27 ms to load);
  - contiguous token-list storage, but only after P-T1 on the full suite (§12, P6). Studied
    and measured in [CONTIG-TOKENS.md](CONTIG-TOKENS.md): its recommendation (keep linked
    storage; lazy `flush_list`, #2016) was adopted in §13 on 2026-11-08.
- **Array reads are bounds-checked in every build that ships or is tested** (adopted
  2026-09-30, §13). Unchecked reads (`get_unchecked`, #1241's `src/ix.rs`) exist only as the
  opt-in measurement feature `unchecked-reads`, never shipped. Reason: they bought 1.3–3.2 %
  CPU on x86 and 5–8 % cycles on the M5, which nobody notices (§1), while an out-of-range
  read past a slice is undefined behaviour and turns a caught panic (§4.5) into a crash or
  silently wrong output, which T6's panic oracle cannot see. A cheaper check against the
  compile-time capacities (`generated/consts.rs`) is the way to recover the cost, if a §1.2
  target ever needs it.
- **Floating point:** no fused multiply-add. Match pdfTeX's operation order in glue
  setting. (The reference arm64 binary contains 0 fmadd instructions.)

### 4.3 Scope of primitives

- All of TeX82, e-TeX and pdfTeX 1.40.29, including every primitive l3kernel requires:
  `\expanded`, `\pdfstrcmp`, `\pdfmdfivesum`, `\pdffilesize`, `\pdffilemoddate`,
  `\pdffiledump`, `\pdfsavepos`/`\pdflastxpos`/`\pdflastypos`, `\pdfuniformdeviate`
  and the other random primitives, `\pdfelapsedtime`, `\pdfprimitive`/`\ifpdfprimitive`,
  `\ifincsname`, `\pdfshellescape`, `\tracingstacklevels`, `\tracinglostchars` and
  the rest.
- Font expansion and protrusion (`\pdfadjustspacing`, `\pdfprotrudechars`, `\efcode`,
  `\lpcode`/`\rpcode`) are required by microtype.
- **No "lenient mode" ever.** An unknown primitive is a hard, reported error.

### 4.4 Files and distribution (D12)

- A kpathsea-compatible resolver: honour `ls-R`, `TEXMFHOME`, `TEXMFLOCAL` and
  `texmf.cnf`. GUI apps don't inherit the shell environment, so resolve explicitly.
- Prefer the user's TeX Live. Build our format from *their* `latex.ltx` and hyphenation
  patterns (about 4 s), cached by the content hash of every input. Use *their* `pdftex.map`.
- **Fallback:** a content-addressed bundle (SHA-256-pinned, byte-range fetch, Tectonic
  model) with a small core plus on-demand packages. **Hosted as GitHub Release assets on
  flash-tex/flashtex** (owner, 2026-10-04; release asset downloads redirect to a CDN that
  answers `Range` with 206, measured 2026-10-04): tag `texbundle-tl2026-<n>`, packed by
  `bundle-publish.yml` from the official `texlive/texlive` image, scheme-full, pinned by
  digest (owner, 2026-10-04; LaTeX 2026-06-01 PL 0; re-pinned 2026-12-12 to the image of
  2026-12-06, LaTeX 2026-11-01 PL 0, as `texbundle-tl2026-6`) and mirrored to GHCR, whole packages
  only, two packs byte-identical; the app ships `flashtex-bundle.lock` (`tools/bundle/tl2026/`) and asks
  before the first download. `notex-gate.yml` compiles the parity fixtures and an arXiv
  sample from the bundle on a Mac without TeX Live against pdflatex's PDFs from the same
  tree, with known gaps (METAFONT fonts, EPS) listed until their lanes land.
- TeX Live content is shipped or used **unmodified** only (LPPL clause 6 is never needed).

### 4.5 Determinism and safety

- Pin `\time`, `\day`, `\month`, `\year` and the random seed per editing session,
  because pgf seeds from `\time*\year`. Export honours `SOURCE_DATE_EPOCH`.
- **`\write18` is restricted by default, exactly like TeX Live's pdflatex** (owner,
  2026-09-29). Only texmf.cnf's `shell_escape_commands` run (repstopdf, makeindex,
  bibtex, kpsewhich, extractbb and the rest), with web2c's argument quoting, and
  `\pdfshellescape` reads 2. Full shell escape needs an explicit per-project opt-in
  with a warning, and off stays available. Rationale: parity with stock pdflatex (EPS
  via epstopdf, automatic indexes, and l3kernel's `\sys_if_shell` code paths) outweighs
  the small residual risk of the vetted list. Harness reference runs use pdfTeX's
  default mode. Any executed command is an L3 barrier (§5.3), except a run of the
  in-process makeindex whose every input (the `.idx`, the style file, each name it
  checked) is shown the same and whose outputs are on disk as it left them: keeping the
  pages after it is re-doing it, latexmk's rule (rerun a tool only when its inputs
  changed); a miss runs it (`system::ToolMemo`, `incr`'s `later_effects_kept`).
- File reads and writes are confined to the project and the TeX trees.
  *Open (review 2026-09-30, track 5 §5.2): TeX Live's default `openin_any=a` lets `\input`
  read any file the user can, so read confinement and pdflatex parity conflict; the design
  does not yet say which wins.*
- **Untrusted projects (owner, 2026-09-30, decision 9).** A live preview compiles the moment a
  downloaded project opens, before the user runs anything, and the restricted whitelist has
  been exploitable before (CVE-2016-10243). So a project that is not trusted (macOS quarantine)
  compiles with **shell escape off** until the user trusts it from a **trust banner**; trusting
  restores stock-pdflatex behaviour (above). Trust is recorded for exactly what the user
  trusted (the file, or the unpacked folder), bound to path, inode, volume and quarantine event.
  Landed with #1332 (2026-10-01).
- Resource limits: time, memory and recursion.
- **No-panic contract:** every engine error becomes a TeX error or a structured
  diagnostic. The host process isolates crashes.

---

## 5. Incremental system

### 5.1 L1: resident engine and post-preamble snapshot

- The engine host process stays resident per document. At `\begin{document}` it takes
  snapshot S₀.
- The key for S₀ is the **read-set**: the content hash of every file read, the `.aux`,
  the pinned date, the job name and the engine build. Never key on preamble text alone.
- S₀ persists to disk (memory-mapped). That alone does not give the ≤ 100 ms reopen target:
  a fresh host process takes 150–521 ms to the first page (kpathsea initialisation and the
  font map; P4-L2-L3 evidence), and the app adds launch and host warm-up (177.5 ms, #1254).
- **Reopen (owner, 2026-09-30, decision 8):** a pre-warmed host does **not** count, and no
  hosts are kept warm in advance. Reopen is met by **stored pages**: the app keeps the last
  session's pages per project (a 256 MB budget, least recently written evicted), shows them
  **stale** at once, invalidates them when any input file changed outside the app, and keeps
  each one stale until the host sends that page. Landed with #1332 (2026-10-01). Measured
  (REPORTED, `docs/evidence/app-v3-preview-2026-09-29/` "Instant reopen"): 16–29 ms in the
  running app, which meets the row; **at launch, 101–365 ms** (stored pages, plain-10 to
  plain-1000, including window and editor creation), which does not. The cold-reopen gap is
  open work for P4 (§12). On the host side, a cold reopen takes 544–721 ms to page 1 (T7,
  non-reference, 2026-10-02). It is a 3-pass cold compile; #1537 (landed 2026-10-07) keeps S₀
  and the `.aux`, so a reopen takes 1 pass (−65.7 % instructions, REPORTED).
- **Persisted body checkpoint S₁ (#1899, 2026-11-01).** Once a compile settles and the host is
  idle, it persists S₁, the page checkpoint a page or two before the last viewport, bound to
  S₀ (the chunks that differ from S₀'s file, a key over the reads between S₀ and S₁, the host
  record, the output prefixes by length and hash, the journal and the page frames). A reopen
  at or after S₁ checks the build, the S₀ tag, the key and the PDF prefix hash, writes S₁ over
  S₀ through the barrier and runs from there; the pages before S₁ are filled from S₀ by a pass
  that must converge with S₁'s run, like any other. `FLASHTEX_S1=off` disables its use.
  Measured (REPORTED, PC): *Infinite Descent ×2* reopened at page 882 shows that page in 0.30 s
  instead of 34.9 s. Its convergence rules landed separately (#1897). Its reopen test
  `a_reopen_from_s1_puts_back_a_file_rewritten_after_it` failed intermittently on main's macOS
  release leg (#1917; reviews/2026-11-01.md §3). #2006 (2026-11-02) makes the S₁ tests wait on
  the host's `saved_s1`/`no_s1` signal instead of on time, and closed #1917. Later S₀/S₁
  hardening: a persisted S₀ carries the forms its preamble wrote (#1985), is refused when a full
  run would load another format (#2025), and its writes remove dead writers' partial files and
  fail on a failed sync (#2028).
- **Keep-warm (owner, 2026-09-30, decision 10):** only while the user is typing. After each
  compile the host alternates 100 µs sleeps and spins for 2 s, never while idle, because an idle
  Apple Silicon core runs the next keystroke at about a third of its clock (first page 18 ms
  after a 300 ms gap against 7 ms back to back; #1269 §1). With it the host's first page is
  8–15 ms p50 (#1269 §6). Built in #1300 (landed 2026-10-03, with the host-memory work:
  plain-1000 7.4 → 0.62 GB); `--keep-warm 0` turns it off.

### 5.2 L2: checkpoints

- **When:** at every `\shipout`, plus every ~20 ms of engine time (for heavy tikz and
  pgfplots pages, measured at about 90 ms per plot page), plus restart points between pages
  after `build_page`, at least 0.5 ms of engine time apart (D7 as refined 2026-09-30;
  `Layer::segment_s`, `checkpoint.rs`). Measured checkpoint cost on the NixOS PC: 0.4–0.7 ms
  CPU per page and 284–343 MB max RSS on 1,000-page documents with a checkpoint at every
  shipout (review track 1 §1.5); with the between-page points the Mac measured
  382 → 638 MB on full-1000 (P4-L5). Both are inside the 1 GB budget.
- **Segment hold (#1614, 2026-10-06):** between the restart point and the edited page, the
  between-page segment checkpoints are *held*: the preemption check still runs at every
  segment boundary, and a held checkpoint is materialised wherever newer work stops the run,
  but the copies are otherwise deferred until the edited page ships (6–7 % fewer typesetting
  instructions). A later edit or preemption that would have used a skipped segment point
  restarts from the previous checkpoint, which is always valid. Independently reviewed;
  every soundness sweep 0 bad.
- **The page above the edited one (2026-12-27):** a paragraph that starts on the page
  above makes a keystroke's run ship that page again first. When the run has already read
  the edit and the page is unchanged, it is noted without a checkpoint (`Obs::note_page`):
  one there lies after the edit, so the next key at that place could not use it.
- **Before an edited line in a box (2026-12-27):** `build_page` does not run while a
  `\vbox` is being made, so a long boxed proof has no segment checkpoint inside. A
  keystroke's run takes one as it reads the line before the edited one there
  (`Layer::before_edited`), and the next key restarts at that line, not before the box.
- **Mechanism (measured 2026-09-29, `docs/evidence/snapshot-bench-2026-09-29/`):**
  software copy-on-write, specifically **(b3)**:
  - All mutable arenas live in **one flat word space** with a dirty bitmap. Reads
    are plain loads, and only writes pass the barrier (+0.27–0.33 ns per access on a
    replay loop). *As built:* 1 KB chunks (`arena.rs`, `CHUNK_SHIFT = 10`), and each sealed
    log keeps only the words of a pre-image that differ from the chunk now (per-word
    deltas, about a tenth of a written chunk's words).
  - A checkpoint seals an **undo log** holding each chunk's contents before its first
    write since the previous checkpoint. The snapshot costs 2.3–7.5 µs at 64–200 MB.
  - Chunks come from a slab, not `malloc`, which carries 1.24× overhead on 16 KB blocks.
  - **Restoring** to an old checkpoint walks the chained logs. Restoring the newest
    takes 120–259 µs; 999 checkpoints back takes 5.4 / 18.5 ms serially, or 1.7 / 5.6 ms
    with 8 workers, at 64 / 200 MB (snapshot-bench). *As built:* the restore is sequential
    and goes parallel only above 4,096 chunks, i.e. 4 MB (`arena.rs`,
    `PARALLEL_MIN`). On a loaded machine the parallel workers wait for cores (a 95 ms
    outlier; restore p50 6–16 ms on the loaded NixOS PC against 0.6–3 ms on the Mac), so
    parallel restore stays the exception, not the rule.
  - A restore **captures a redo log** of the chunks it overwrites. After convergence
    (§5.3) the engine jumps back to the old run's later state and keeps its later
    checkpoints (≤ 3 ms, bit-exact in tests).
  - **Adjacent logs are compacted** for memory (2.70 GiB → 680 MiB over 1,000
    checkpoints at 64 MB). Compaction doesn't shorten restores.
  - **Rejected, with measurements:**
    - (a) `mach_vm_remap`/`vm_copy`: copy faults cost 12× a software chunk copy, and
      the kernel's private copies don't appear in `phys_footprint`, so the memory budget
      can't be enforced in-process.
    - `Arc` chunk tables: over 1 ms per snapshot at 200 MB.
    - A full memcpy: 1.2–3.6 ms.
  - **Still open, closed in P4:** the 3% hot-loop gate needs the real engine's hot loop
    as its denominator. Re-run the barrier phase there. If far-back restores dominate
    the p95 of edited-page latency, build shadow-paged keyframes as the fallback.
- **Each checkpoint records:** input consumed per file, **at line granularity**
  (`\futurelet` looks ahead), the running state hash, and the per-page external-effect
  logs (`\write`, `\openout`, PDF objects, `\pdfsavepos`, marks and inserts).
- **Retention:** dense near the cursor and viewport, log-spaced elsewhere (TeXpresso's
  decimation). The **budget drives the policy** (default 1 GB): a fixed dense-16 plus
  4-per-octave scheme measured 0.68–3.69 GiB over 1,000 checkpoints, so the spacing
  is derived from the budget, not fixed.
- **Attention (lane INF-FIRST, 2026-12-26; `incr/attend.rs`, protocol `ATTEND`):** far from
  the cursor there is no restart point inside a page, so the first key at a new place typesets
  one or two pages before its own. Told where the caret or the visible page is, the idle host
  typesets those pages first, with nothing changed: an ordinary incremental run from the restart
  point a key there would take, which converges at the next page checkpoint after the caret. The
  retention cursor moves there with it, so the budget holds as after an edit there. Nothing is
  sent to the client; newer work stops the run and the complete run comes back as it was, except
  that a key typed at the place itself waits for the run's end where the run has less left to do
  than the key would repeat (`Preparing::worth`). A caret whose line was read on the last page of
  the run may be typeset on the next one: a second run does the pages up to the next checkpoint,
  for the calls it records, and any newer work stops that. Both run at the keystroke's priority
  (`sched::Work::Key`): on a Mac kept busy the background class left them unfinished 0.7 s
  after the click. It is
  refused where the run would repeat a shell command, or a file has changed. It joins the old
  run only for its whole future: with a barrier (§5.3) later in the document it is dropped, for
  no compile stands behind it to finish the document, and a run that has joined goes to the end.

### 5.3 L3: restart and converge (D8)

- **Restart** from the newest checkpoint whose consumed input is entirely before the
  edited line.
- **Stop early** at a later checkpoint *k* when both hold:
  - (a) the canonical 128-bit state hash equals the old run's at *k*;
  - (b) no external input read by old pages ≥ *k* has changed.
- The state hash is structural and incremental, updated on every `eq_define` and
  combined with hashes of box registers and lists. It is independent of addresses,
  string numbers, hash slots and font indices.
- **PDF object numbers and font numbers are relocatable.** Reuse is blocked only if
  later pages read `\pdflastobj`, `\pdflastxform`, `\pdflastannot` or `\pdfpageref`.
- **Barriers** (they block reuse past the point where they are read): `\write18`,
  `\pdfelapsedtime`, `\pdffilemoddate` of a changed file, `\read` of a file written in
  this run.
- **External writes** are spliced from per-page logs (`.aux`, `.log`, `.toc` and
  others). `\end{document}` always re-runs.
- **A restore sees the files as the run had them at the checkpoint.** Each `\write18`
  notes the files it changed (the working and output directories, and the engine's
  outputs) with their state before it. A checkpoint is not restored when a command after
  it changed a file the run had made by then and the file is not back as it was; the
  restart walks back past it (#2867).

**As built (review 2026-09-30, track 1 §3.1; P4-L2-L3 "Deviations").** The text above is the
D8 specification; what landed differs, and D8's rewording is proposed to the owner (§2):

- There is **no running state hash**. Convergence at checkpoint *k* is an on-demand
  comparison: (a) the same input position, modulo the edit's length; (b) no changed file is
  read by the old run later, and no file written by the runs is read later; (c) pdfTeX's
  C-part state is equal (`cstate.same_as`); (d) the word space is equal except for a
  hand-proved whitelist (dead words, file positions, free memory), or else structurally
  isomorphic: `iso.rs` (2,466 lines) walks both states from the roots in lock step and
  compares every data field. It cannot collide, and costs 2–10 ms per test, after the edited
  page. `state_hash` (`checkpoint.rs`) is used only by the measuring tools.
- **PDF object and font numbers are not relocatable yet:** they must be equal. Only PDF file
  offsets are relocated.
- **Convergence on hyperref documents** (P4-FINISH, #1269, on main; `tools/incr-bench/matrix.py`,
  Mac, REPORTED). Words pdfTeX never reads are now dead for the test, each rule citing its
  `pdftex.web` source: the unread halves of annot, link, thread and destination whatsits (their
  object numbers included), the high-water marks (`max_buf_stack` and the rest, which §1.1
  treats as accounting), `best_height_plus_depth`, `hc`/`hu`, and the intrinsics' recording
  scratch while nothing records. Converged compiles out of 66 (48 letters + 18 sentences),
  before → after: full-100 10 → 38, full-300 8 → 50, full-1000 22 → 50; pages re-run p50 at
  full-1000 64 → 10; the owner's 1,072-page book converges within 3–33 pages instead of
  re-typesetting 943. Remaining classes by count: `pdf_char_used` (64), unsettled reflows,
  hyperref token chains, `intr_data`, the PDF writer's buffers, `page_so_far`. Each miss still
  re-typesets to the end in the background (full-1000 p95 2.7 s CPU). The rate is
  deterministic across machines.
- **Rule (adopted 2026-09-30, §13).** Convergence compares **semantic state**, not raw
  numbering: PDF object numbers are relocatable (as specified above), and input line numbers
  are shifted by the edit's line delta, just as byte offsets are; any read of a line number
  into state (`\inputlineno`, text written to a `\write` stream) stays a barrier.
  `pdf_char_used` becomes a per-page external effect unioned at the end, and the intrinsics'
  caches are treated as derived state. The **convergence rate** and background pages re-run per
  edit are part of T7 and of the P4 exit gate (§8, §12). *Status (review 2026-10-05):*
  - Object relocation and line shifting are **still not built**. Object numbers are dead only
    where they are unread, and `line` is still compared. *(Line shifting has since been built;
    see "As built: line shifting" below.)*
  - So T7's newline and split rows never converge on any document, and sentence rows do not on
    plain-10/100/1000 or full-10. They re-typeset to the end: 150 of 300 pages, 501 of 1,000,
    and 1,503 in two passes on plain-1000 (NixOS PC, `9f29302fe`, 2026-10-05,
    `reviews/2026-10-05/t7-table.md`).
  - The edit kinds now exist. `tools/incr-bench` has newline, split and join edits (#1387), and
    T7 measures them (#1391).
  - `pdf_char_used` is unioned soundly into the old run's later history (#1300, landed
    2026-10-03).
  - Rules have landed with soundness cases: #1397 follows intrinsics pointers, #1498 adds a
    barrier read point, #1507 makes a changed later lookup block convergence, and #1399 closes
    two interrupted-compile holes.
  - Sweeps A, C and D reported 0 mismatches (`p6-hyperopt-2026-10-04`, REPORTED).
  - Soundness issues open on 2026-10-05, all since closed: #1348 (two restore holes in
    output-file tracking; closed 10-05), #1550 / #1556 (a file read while open for output;
    #1556 merged 10-05), #1552 (racy stat signatures; merged 10-05). The fixture-wide
    soundness test failed on main then (conf-paper, edit 0); the nightly's
    `incremental soundness (every fixture)` job passed on 11-02 and 11-04 (41500637653,
    41866551502).
  - *Open on 2026-11-08 (review 2026-11-08):* #2148, one incremental mismatch in 20 on
    `sound-vol` `vol-closed` under `profile=low-memory` on main `1fba2ea01`; #2145, the
    beamer-polish sweep under BOX-MEMO `verify` takes 3,656 s on main.
- **As built: line shifting** (P4-NEWLINE-CONVERGE, #1570; `src/lineshift.rs`,
  `changes/lineshift.ch`).
  - **Lines moved by δ.** An edit moves the lines after it by δ, the line ends it adds minus
    those it removes.
  - **`line`/`line_stack`.** For a level reading the edited file these may differ by δ. They
    are corrected whenever the old run's later checkpoint is restored (`Reloc`).
  - **Open levels, groups and conditionals.** Each one's line carries its file (the SyncTeX
    tag, in new word-space arrays). A line of the edited file past the edit must differ by
    δ; any other must be equal.
  - **SyncTeX node lines.** These are dead: they are written and copied, never read.
  - **Line journal.** Every `\inputlineno` read and every printed line number is journalled.
    One the edit may have moved, read by the old run after the convergence point, is a
    barrier (`rerun_point`).
  - **`\the\inputlineno` in an `\edef` body.** For LaTeX's `\begin` this marks the token list
    instead, and expanding, comparing or showing that list is the read.
  - **Dropped checkpoints.** An old checkpoint that cannot be corrected (a marked list alive,
    or a line of no known file) is dropped.
  - **Soundness cases.** Each rule has one that fails without it (tests/incremental.rs).
  - **Measured (PC, non-reference, #1570):** newline and split converge on 19/19 T7
    keystrokes on plain/full-100/300/1000, except plain-1000 split. That split changes the
    page count (§5.4).
  - **Where split convergence comes from.** After a reflow the pending object stream holds
    the re-typeset pages' resources. A split converges once that stream is flushed (≤ 33
    pages).
  - **What is still missing.** PDF object relocation is not needed for these rows and is
    still not built.
- **Every convergence rule is a soundness risk** (adopted 2026-10-01, §13): two rules were
  found unsound on 2026-09-30 (P4-FINISH's first `pdf_char_used` union, and the older (b′) read
  test, which skipped later reads of files the old run closes again), and only the soundness
  sweeps caught them. So each
  new rule ships with a soundness case that fails without it, and sweeps A, C, D and the budget
  sweeps run nightly (§8 T7).
- **Companion notes (2026-12-13).** Each records what a mechanism does, why it is sound,
  what makes it fall back and its known gaps:
  - [SHELL-COMMANDS.md](SHELL-COMMANDS.md): shell commands and restores. Keeping a
    makeindex run whose inputs repeat (in PR #2715, an exception to §4.5's "any executed
    command is a barrier"), replaying `latexminted` (in PR #2857), outputs a command removed
    (in PR #2848), and refusing a checkpoint whose files a later command changed (in PRs
    #2875, #2877).
  - [CONVERGENCE-RULES.md](CONVERGENCE-RULES.md): strings compared by their text (in PR
    #2851), no re-test while the object stream is being filled (in PR #2850), going on from
    the old run's checkpoint inside `\end{document}` (in PR #2859, which replaces "always
    re-runs" above when its conditions hold), and the rule that tests asserting a restart
    path run without timed checkpoints (#2866).
  - XeTeX: [INCREMENTAL.md §6](../xetex/INCREMENTAL.md#6-state-that-differs-but-is-never-read-again-in-prs-2864-and-2868),
    state that differs but is never read again (in PRs #2864, #2868).
  - [REG-SHIFT.md](REG-SHIFT.md): sparse `\count`s that differ by a constant, such as pgf's
    picture counter after a page break moves, and the digits of their values copied into
    definitions (#2834).
  - Earlier rules: [READ-TRACK.md](READ-TRACK.md), [REVALIDATE.md](REVALIDATE.md).

### 5.4 L4: viewport first

- Re-typeset from the restart point up to the page being viewed, render it, then
  continue to convergence (or the end) in the background.
- Later pages that aren't current yet are shown **marked stale**.
- **An edit far past one not taken up yet** (lane INF-STARVE, 2026-12-27). A run for an
  edit at one place cannot converge while the old run reads another changed file further on,
  so typing in a second chapter made the engine typeset every page between the two: 170 pages
  and 8.3 s on *Infinite Descent*, from page 272 to page 443. Rule (`Session::hold_back`):
  where the edit typed now is `FAR_PAGES` (8) or more past the earliest change, in another
  file, and the old run reads none of the earlier changed files from there on, the first pass
  restarts beside it and is for it alone. The journal keeps the files left out as the old run
  read them, so they are still changed files to the pass after it, which always runs and takes
  them up; `DONE`, a save and the output files come after that pass. The first pass is
  provisional, and `PAGES` marks every page from the earlier change on stale, also those the
  first pass does not typeset. A stopped run on its way to such an edit is abandoned for it.
  One that cannot be (nothing to go back to) goes on, but a newer key stops it every
  `FAR_PAGES` pages and goes on from there. Two places in one file are not covered: the run
  still goes from the first to the second.
- **Edits before the document has converged: the provisional page** (lane COLD-TYPE,
  2026-12-14). Right after a first open the run is complete but not converged: it left its
  own outputs (`.aux`, `.toc`) for the next pass, which waits for the tools (`DONE`
  `deferred`, §5.5) and re-typesets from near the start. An edit's pass used to take those
  changes up too, so it restarted at S₀ and re-typeset every page before the edit: on
  *Infinite Descent ×2*, page 887 reached the client 35 s after each keystroke (host level,
  this Mac, loaded; the app measured 51 s). Rule: a user's compile whose last complete run's
  own outputs changed since that run read them runs its **first pass on them as that run
  read them** (§5.5: the previous run's `.aux` is fixed input; a stopped run abandoned for
  the edit already did this). It restarts at the edit and converges with the last run. Its
  pages are **provisional**: the host sends them at once, and `PAGES` marks them stale from
  the first one on. The passes after it take up the changed files and replace them before
  `DONE`; if none runs before `DONE` (the tools are due first), the pages stay stale until
  the follow-up compile sends them again. That is the host's list, for a client that wants
  to know what may still change. **The Mac app marks a page stale only while it still shows
  old text**: a page that the newest client compile has sent, or has listed as current, is
  not dimmed, not counted in the status line and not "stale" to VoiceOver, whatever that
  compile's later passes or its tools' follow-up list. A page not yet sent for the newest
  edit, a stored page after a reopen and the old pages kept after a fatal error are marked
  as before. So are the pages that the follow-up lists after an edit to a `.bib`: its
  compile sends no page, and the follow-up is the first run to show the change.
  A compile with a provisional pass may run one pass more than the
  `MAX_PASSES` cap, since the provisional pass takes nothing up. `DONE` and the output files
  are the later passes', so the final output equals a fresh compile's. The same holds for a
  stopped background pass the edit is ahead of: it is abandoned, as before, and the pages
  that pass had sent are re-sent by the passes after the provisional one, not by it (a
  provisional pass with no edit to restart at re-sends them itself). Where no pass is due
  after it (it wrote back the `.aux` it read: a change undone after a stopped run had written
  its own), one more pass re-sends those pages if any are owed; if none are, the first pass
  was the last one: its pages are current and `DONE` says `provisional: false`. Measured after the
  change on the same document: 8 keys 150 ms apart, page 887 in 37 ms to 624 ms (p50
  238 ms); the final PDF and `.aux`, `.toc`, `.idx`, `.ind` match those of main's
  engine on the same keys byte for byte (the PDF's `/ID`, which hashes the output path,
  aside). Socket host: on. `iserve`: `FLASHTEX_PROVISIONAL=1`. **Was open, now built (below):** the tools' follow-up
  pass after a first open (its `.aux` appeared, so it restarts at S₀) is not abandoned
  for an edit typed while it runs: the host log shows each late key continuing it
  (`Some(false)`), so the edit waits for that pass to reach the edited page. The app's
  real-document gate, whose late keys come just after the first `DONE`, went from 74 s
  to 31 s, not to typing speed. Reproduced at the host level (`dl3-keys --open-once
  --delay-ms 1500`: 21 s a key), the debug log says why: that pass has no pending branch
  (the complete run's checkpoints after S₀ are not kept when it starts), so there is no
  checkpoint at the edit to go back to. That is deliberate (`restore_discard` for a pass
  that cannot converge): keeping them holds two runs' undo logs, 2 × 807 MB on a
  1,072-page book. The next step needs a cheaper hold, such as only the checkpoints near
  the pages on screen.
  **Built (2026-12-22):** a pass from the anchor that runs no convergence tests (the tools'
  follow-up after a first open, or a user's compile's first pass outside S₁) keeps the old run
  as a pending branch while its logs fit a quarter of the undo budget (`HOLD_SHARE`). Over that
  it keeps only the checkpoints within three pages of the pages on screen and the last edit, the
  pinned ones, and one every N pages, with N doubling until the branch fits. If it still does not
  fit, or another program changed an output the old run opened later, it keeps nothing, as
  before. The held run is never a convergence target. An edit during the pass abandons it: the
  guarded outputs are put back and a provisional pass starts at the edit. The pass's end frees the
  branch. `paused_how` reports "settled" whenever abandoning fell back to settling. Measured
  (Linux, `dl3-keys --open-once`, an index in each document): the edited page during the
  follow-up 2.5–2.7 s → 41–95 ms on 1,000 pages, 0.6–1.1 s → 35–91 ms on 300; the open's time
  unchanged; its peak memory +85 MB on 1,000 pages, +10 MB on 300. Host test:
  `a_key_during_the_tools_follow_up_abandons_it_and_gets_its_page_first`.
  **Extended to the open's own next pass (2026-12-25, lane COLD-TYPE-2):** the first compile's
  own pass from the anchor kept nothing (it would cost 135 MB on 900 pages for no edit). That is
  the pass a cold open of Infinite Descent ×2 runs after the tools, in the app too (the host log
  numbers it a compile's second pass, so the follow-up rule above never applied there), and the
  app's real-document gate missed it: its late keys come after the open has settled (92–110 ms
  to pixels with or without the hold). It now holds the old run like the passes above. Measured
  on this Mac, loaded (`dl3-keys --during-open-ms 3000 --interval-ms 1000`, 8 keys at page 887
  while that pass runs): to the edited page p50 25.9 s → 0.75 s, max 28.9 s → 0.89 s. In the
  app (`EngineV3RealDocTypingTests` with `FLASHTEX_REALDOC_CONVERGING=5`, fresh cache, 5 keys
  50 ms apart 3 s into that pass): keystroke to pixels p50 45.5 s → 0.73 s, max 45.6 s →
  0.83 s; the late phase unchanged (p50 128 → 149 ms, load noise), the stall gate passed. The hold
  kept every 8th page's checkpoint, 167 MB of the old run's 435 MB, chosen in 0.6 s at the pass's
  start; the host's peak memory footprint 974 → 1,140 MB over the open. `mem_gate.sh` typing
  peak RSS: full-1000 516 → 618 MB, plain-1000 372 → 444 MB (limit 1.0 GB). Host test:
  `a_key_during_the_opens_own_next_pass_abandons_it_and_gets_its_page_first` (fails before:
  "settled").
- **Page-count shifts:** an edit that adds a page changes `\c@page` for the rest of
  the document, so the state never converges. That common case is handled by viewport
  first, not by convergence.
  - The background pass then runs to the end.
  - Measured on pdfTeX at 1,000 pages: 0.6–0.8 ms per page for prose and math, and
    5.9 ms per page with hyperref, siunitx and footnotes.
  - Evidence: `docs/evidence/reflow-galley-2026-09-29/`.
  - Two things shorten it: §5.6 item 6 (hyperref's per-page cost, a floor for every
    strategy) and §5.7 (the segment memo).

### 5.5 L5: multi-pass and memoisation

- **`.aux`:** the previous run's `.aux` is fixed input. Each page records which
  `\r@…`/`\b@…` entries it read. Re-run in the background only when a read entry
  changed. Detect oscillation (repeated states) as well as capping at 5 passes.
  *As built (#1242, P4-L5 "Deviations"):* every control-sequence read is recorded per
  checkpoint, not only `\r@…`/`\b@…`, and the extra passes run on the engine thread within
  the same `compile` call rather than as a separate background job.
- **External tools: BibTeX, biber, makeindex** (adopted 2026-09-30, §13). pdflatex does not
  run them; latexmk and every IDE do, and a first `.bib` needs one. **FlashTeX orchestrates
  the user's TeX Live tools** (`bibtex`, `biber`, `makeindex`) in latexmk's documented
  manner: run the tool when its input changed, and rerun the engine when `.bbl`/`.ind`
  changed, detected through the existing read-sets. This is the reuse rule (§1): the tools
  exist and are the reference. Tool output is an external input, so a run is an L3 barrier
  (§5.3). **Built** (#1296, protocol 3.2: tools run in the engine host as latexmk runs them;
  #1308, P4-MULTIPASS step 1: a pass that would be wasted because a tool is due stops, and the
  follow-up compile takes up the `.aux` and the tools' outputs in one pass). Measured
  (REPORTED, Daniel's Mac): 113/113 documents P-T2-identical to `latexmk -pdf`, every
  `.bbl`/`.ind` byte-identical; a `\cite` edit takes 0.74× latexmk's wall on a 126-page
  biblatex document and 0.72× on a 348-page book (lane target ≤ 0.5×, not met yet). **A user
  with no TeX Live** (owner, 2026-09-30, decision 4): the user's TeX Live tools are
  orchestrated, and since lane RUST-TOOLS (2026-10-09) makeindex is FlashTeX's own: TeX Live
  2026's makeindex 2.18 ported to Rust (`crates/makeindex`, #1706), run in-process by the host
  and for restricted `\write18`, with `.ist` files from kpathsea (the bundle's in bundle mode),
  byte-identical to TeX Live's on 3,000 fuzz cases and 4,608 corpus runs (VERIFIED,
  `docs/evidence/rusttools-2026-10-09/makeindex/`). So is bibtex (#1723): `bibtex.web` with
  TeX Live's `bibtex.ch`, both unmodified, translated by web2rust (`crates/bibtex`), run the same
  way, with `.bib`/`.bst` files from kpathsea, byte-identical to TeX Live's bibtex on all 397
  TeX Live styles and 79 databases (3,168 cases) and 5,000 fuzz cases (VERIFIED,
  `docs/evidence/rusttools-2026-10-09/bibtex/`). So is makeglossaries' makeindex mode (#2704,
  `src/makeglossaries.rs`: TeX Live 2026's script 4.53 ported, makeindex per `\@newglossary` with
  the package's `.ist`, its format-clash repair included, through the built-in makeindex; outputs
  and transcripts byte-identical to the script's on the host tests' documents, VERIFIED); xindy
  and bib2gls are not run, and say so. biber stays TeX Live's program (options for the
  owner in that README). Both ports refuse non-regular and oversized inputs (64 MiB), where
  TeX Live's programs would read `/dev/zero` without end.
- **tikz/pgfplots picture memoisation** comes later (P6). It needs epoch-level
  read-sets and must handle `remember picture`, global counters and shadings. The
  CTAN `memoize` package is prior art.

### 5.6 L6: raw-speed program (after P-T1 parity)

1. Profile first; every item needs a measured win.
2. Contiguous token lists and argument matching without allocation (contiguous storage:
   [CONTIG-TOKENS.md](CONTIG-TOKENS.md); §13, 2026-11-08: tokens stay linked, lazy flush adopted).
3. A fast `\csname` lookup.
4. **Guarded intrinsics** (D9). Only pure, non-erroring leaf functions. The dependency
   set is computed when the format is built. An O(1) counter of redefinitions acts as
   the guard. Preconditions are `\globaldefs=0` and no pending `\afterassignment`.
   **In CI both paths run and the full state change is diffed.**
   *Refinement (measured 2026-09-29, PR #1230):* for macros that don't exist when the
   format is built (e.g. hyperref's `\pdfstringdefPreHook`, filled in by siunitx), the
   dependency set is recorded on the macro's first run and guarded the same way. The
   first intrinsic cut `\pdfstringdef` from ~1.1 ms to 45 µs per call. Result: full-1000
   documents went from 6.7 to 4.1 ms/page, faster than pdflatex (4.1 s vs 6.3 s). The
   both-paths diff showed 0 differences over 53,401 calls.
   *Status (review 2026-10-02):* #1230 and #1241 are on main (2026-09-30). Cold full
   compiles on main before #1309 took **0.59–0.95× pdfTeX's CPU** at 10–1,000 pages (Mac,
   release, bounds-checked, no PGO, load < 3; the "before (main)" column of #1309, REPORTED);
   #1309 (P6-THROUGHPUT, 64-bit `divide_scaled`, landed 2026-10-01) saves up to 3 % more;
   plain-1000 is the thinnest margin. The intrinsics' recording state is dead for convergence
   while nothing records (§5.3).
   *Extension (adopted 2026-10-04, #1509):* macros **with parameters** may also be replayed,
   keyed on the macro and its argument tokens, under the guard, capacity, leak and convergence
   rules of [MACRO-REPLAY.md](MACRO-REPLAY.md). This goes beyond "pure, non-erroring leaf
   functions" only as that document allows: every input is captured or excluded, every call is
   verified on both paths in CI, and a broken invariant drops the cache without releasing it.
   *Box memo (adopted 2026-10-20, #1692, #1852):* guarded replay of measure and draw calls
   ([BOX-MEMO.md](BOX-MEMO.md) §11) is **on by default in the hosts that serve edits** (socket,
   `serve`, `iserve`) and off on the command line and in selftest/bench. Evidence: sweeps
   39415839755 and 39415836376 found 0 bad in about 26k compiles each; P-T1/P-T2 88/88 with it
   on and off; lockstep 1468/1468; −72 to −82 % instructions per beamer keystroke.
5. NEON input scanning only if the profile shows scanning matters.
6. **First named intrinsics target: the per-page output routine.** Measured 2026-09-29:
   - hyperref's two per-page PDF-string calls (page label and page anchor) cost
     0.15 ms per page, and 1.96 ms per page once siunitx is loaded;
   - that is most of LaTeX's pagination cost, and the floor under every
     large-reflow strategy.
7. **Pipeline and export parallelism (identical output only).** TeX's typesetting is
   inherently sequential and stays single-threaded (speculative parallel typesetting
   (L7) was dropped: when state converges, the old pages are reused anyway; when it
   doesn't, the speculative work is wrong). Measured candidates:
   - hand each shipped page to a second thread that encodes the display list and the PDF
     page while the engine continues;
   - compress page streams and embed fonts in parallel at export. zlib is
     deterministic, so the PDF stays byte-identical.

### 5.7 L3.5: segment memo for large reflows (planned for P4, gated)

This is the owner's "one long page" idea in its verified form. Evidence:
`docs/evidence/reflow-galley-2026-09-29/`.

- **Cutting at fixed heights is rejected.** It can't match pdfTeX's page breaking,
  glue setting, inserts or output routine (tex.web §§987, 1000–1017).
- **What is cached:** the galley material, while TeX's page builder and output routine
  always re-run live.
  - **Cache unit:** a *segment*, meaning everything executed between two consecutive
    outer `build_page` calls. Not a paragraph: the output routine can fire inside one
    (§1091, and around display math at §§1145 and 1200).
  - **Key:** the values of everything the segment read: eqtb, input stack, nesting
    state, page-builder state, object counters, random seed, fonts, files and `.aux`
    entries.
  - **Hidden reads that must be tracked:** `\pagetotal`, `\pagegoal`,
    `\lastpenalty`, `\lastskip`, `\pdflastximage`, output-routine `\aftergroup`
    tokens and absolute line numbers.
  - **Replay:** the write-set. Nodes are spliced in as fresh copies, because the page
    builder mutates nodes in place. Memory-usage log statistics are excluded, and
    nondeterministic reads are barriers.
- **Measured potential on pdfTeX:** 1.6–4.4× on real documents and 1.8–2.5× on
  synthetic ones. It rises to 12× only when the per-page output routine is cheap (see
  §5.6 item 6).
- **Projected hit rate:** about 91% of segments. It is lower with cleveref (25–30%
  misses), and after edits that renumber equations or footnotes.
- **Gate:** build it only if, on the real engine, it cuts the 1,000-page background
  reflow by ≥ 2× with P-T1 unchanged. Every shipout of a memoised run must equal a
  from-scratch run. Drop it if the median miss rate exceeds 30%.

---

## 6. Output and preview

### 6.1 Display list (`display-list-v3`)

- Per page: positioned glyphs (font resource id, glyph id, x/y in scaled points),
  rules, paths, images, links and source-span ids.
- Engine-independent and versioned. It extends today's `display-list-v2`, with
  per-page content hashes for caching.
  Engine-neutral for Typst only with the Typst extension (§15.4).
- **Version numbers (adopted 2026-10-01, §13).** The protocol owner assigns minor versions in
  landing order and records each in `docs/protocol/display-list-v3.md`. **3.2 is external
  tools** (#1296). Optional features are negotiated by `HELLO.capabilities`, never by a minor
  number a branch picks for itself: #1303's Typst host assumed 3.2 for its own extension and
  turned main red until #1335 (2026-10-01) renumbered it to 3.3.
- **Source mapping (SyncTeX-equivalent)** travels in the same stream, keyed by stable
  span ids rather than byte offsets.

### 6.2 Preview renderer (D6)

Rewritten 2026-09-30 (review, §13) to describe the v3 renderer that P3-APP-V3 built. D6
stands: Core Graphics drawing from the display list, composited by Core Animation, no
custom Metal glyph renderer.

- **Built (on main behind a flag: #1247, #1254, then #1259 forward/reverse search,
  follow-the-edit and dark preview, and #1266 Type 3/TrueType/OpenType fonts):** the engine-v3 pane
  decodes each `display-list-v3` page into a `DL3PreparedPage`, draws it with
  **`DL3Renderer`** (`FlashTeXPreviewV3`) into an IOSurface, and installs that as the
  page layer's contents. Rasterisation and the commit (an explicit `CATransaction` plus
  `flush`) run on the socket reader thread, so the main thread is not on the path to the
  render server. Commits are made as soon as a page exists, not aligned to a display link.
  Measured app-side cost: 1.7–2.9 ms p50 per keystroke (key → hook, send, decode, raster,
  commit; #1254 evidence, review track 2 §3.1). Since 2026-10-01 main also has stored-page
  reopen and project trust (#1332) and a font-smoothing setting, default off (#1304); the
  zoom tiles (#1287) landed on 2026-10-02. The v2 path (`V2PreparedPage` →
  `GlyphRunRenderer` → `V2PageRasterizer`) is the old engine's pane and retires at P5; it
  gets fixes only (D13), no new features (§10).
- **Type 1 fonts.** Core Text no longer supports Type 1 (Ventura), but
  **`CGFont(CGDataProvider)` loads the engine's embedded Type 1 programs directly** on
  macOS 26, the same programs and rasteriser that draw the exported PDF's subsets. So
  neither a converted in-memory font nor FreeType is needed. **Risk:** Type 1 in `CGFont`
  is undocumented and could disappear as it did from Core Text. A canary test runs on each
  macOS beta, and engine-side conversion to CFF stays the fallback; the protocol does not
  change.
- **Parity, measured on the 83 fixtures (#1247):** against Core Graphics' rendering of the
  exported PDF, **220/220 pages identical at 2× and 4×**; **216/220 at 1×**, where a
  documented rounding floor is allowed (≤ 64 px per page, 85 px on 4 pages). 30 page renders
  fall back to drawing the exported PDF (transparency, shadings, patterns), which is
  trivially identical but costs a full PDF render (about 25 ms, B.3). The zero-tolerance
  gate is therefore met at 2× and 4× on fixtures only; the 1× floor is stated here because
  it does not meet the P3 exit text literally.
- **The gate's next step (adopted):** (1) a **scale sweep**, 1–8 px/pt in 0.25 steps plus
  the default fit-width scales (about 2.28 px/pt for the default window) at @1x and @2x,
  because users see fit width, not only integer scales; #1228 found scale-dependent misses
  at 3.25–8 px/pt; (2) a **smoothing-on test**: render with font smoothing on for both
  `DL3Renderer` and the PDF reference at the default and swept scales. With smoothing off,
  text is 25 % lighter than in Preview.app (ink ratio 1.2525, #1228). Both sides now draw the
  same `CGFont` programs, so smoothing on may keep 0 px; if it does, smoothing is turned on.
  The fallback rate is to be reported alongside parity.
  - *Status 2026-10-05 (REPORTED; lane run on an M5 Pro, base `7fdbe0850` + #1390;
    `docs/evidence/p3-zero-tolerance-2026-10-02/`).*
    - **J1 landed as #1390** (2026-10-02). The display list carries f64 glyph origins
      (`ORIGINS`) and rule geometry (`RULE_GEOMETRY`), and `DL3Renderer` draws from them with
      the viewer's binary64 arithmetic.
    - **660/660 renders are identical at 0 px** at 1×, 2× and 4× on the 83 fixtures, and
      12/12 on the Type 3, TrueType and OpenType documents. An independent re-run also gave
      660/660.
    - **The scale sweep** (31 scales, 1–8 px/pt plus 1.14 and 2.28): 6,820/6,820 and
      124/124, both at 0 px.
    - **The fallback rate is 4.3 %** (30/690 renders: the `gs` and shading forms of two
      beamer fixtures). Fallback renders are identical by construction and cost a PDF render.
    - **Smoothing on is not 0 px** (4,256/6,820 identical). So smoothing stays off, the
      default (#1304).
  - *Status 2026-11-08 (review 2026-11-08):*
    - **The sweep runs in CI** after every merge (`preview-parity.yml`, #1596; R12), and it was
      the P3 gate's evidence on 2026-10-05 (§12). Since #2081 (2026-11-02) it also sweeps the 10
      `fixtures/preview-probes`. On main's head `6e66beddf` it **fails**: 31 renders of three
      probes differ (`pv-pdf-inclusion` 20, `pv-images` 9, `pv-fonts` 2; up to 64,769 px at 4×;
      run 41510925218). Every parity fixture passes.
  - *Status 2026-12-12 (#2214):*
    - **Still red on main `1ac9f7b25`** (run 43821347352): the same 31 renders differ. The fix,
      #2224, is open and not merged.
    - #2224 brings pv-fonts p1, pv-images p5, p11 and p16, and pv-pdf-inclusion p1–p8 to 0 px
      (REPORTED: experiment run 43755355440 and others; full sweep 43768182991 on an earlier head).
    - **pv-pdf-inclusion p9 is not fixed by #2224: it is INCOMPLETE.** An included PDF page
      without colour operators of its own inherits the drawing state (red, blue, a 4 bp pen).
      `drawPDFPage` starts from a fresh state, so the page falls back to the PDF.
    - Also not covered by #2224 (REVIEW-E LOW 4–7): images restored from a format get no
      `group`, and `\pdfminorversion=4`'s 16-bit stripping is not followed. No probe draws them.
    - **Protocol numbering.** Sections 7 `ORIGINS` and 9 `RULE_GEOMETRY` take no minor number:
      they are gated by the `exact-geometry` capability (§13, 2026-10-05;
      `docs/protocol/display-list-v3.md` §3). Section 8 `PAGE_META` is 3.3's. The tag-7 hash
      rule between `page.rs` and `convert.rs` (#1319 5961663133) was not re-checked.
- **Tiling above about 3 pixels per point:** 512 px tiles for the visible area only,
  rasterised in parallel (0.24–0.32 ms per tile, #1228), using a custom tile layer rather
  than `CATiledLayer`, to avoid its fade-in and resize jitter. The tile core (phase-boundary
  nudge, exact rule edges, off-main colour conversion) is renderer-agnostic and moves once
  into `FlashTeXPreviewV3` for `DL3Renderer` (lane P3-V3-ZOOM-TILES); old-pane tile work
  stops. With per-tile content keys a keystroke re-rasters only the changed tiles instead
  of a whole page (1.1–1.6 ms).
- **During a pinch,** transform the current bitmap on the GPU, then re-raster the
  visible tiles once the gesture settles (1–3 ms).
- **A custom Metal renderer is justified only if** profiling shows raster time
  dominating, for example pages above 50k glyphs. Even then it would be a Metal
  compositor over Core Graphics-rasterised tiles, never a separate glyph rasteriser.
  Nothing measured so far shows raster time dominating.

### 6.3 PDF export

- Port pdfTeX's backend: writet1 (the same Type 1 subsets as pdflatex, which is
  required for identical rendering in every viewer), encodings, image inclusion that
  copies PNG IDAT unchanged, and PDF inclusion.
- Use **TeX Live's own zlib version**, statically linked (never miniz, the system
  libz, or a fork).
- **Gate:** P-T2.

---

## 7. Stability

- No panics (§4.5).
- Fuzzing (§8, T6).
- A deterministic engine.
- The host process isolates the app from engine faults.
- Pinned TeX Live, LaTeX and pdfTeX versions, upgraded twice a year with the LaTeX
  release cadence.
- On each upgrade, regenerate every oracle in a pinned environment and read pdfTeX's
  `ChangeLog`/`NEWS` diff before merging.
- **Dry-run each LaTeX release on its pre-release** (adopted 2026-10-01, §13): build the format
  from it and run T2 and lockstep, so the upgrade is prepared before users' `tlmgr` delivers it
  (D12 builds the format from the user's own `latex.ltx`). Next: LaTeX 2026-11-01
  (`dev-2026-11-01-2a`, 2026-09-24, still the newest pre-release on 2026-10-05); pdfTeX's
  source is unchanged since TeX Live 2026. No lane took the dry run (lane
  LATEX-2026-11-DRY-RUN, reviews/2026-10-05.md §4.4; due before 2026-11-01). *LaTeX
  2026-11-01 was released on 2026-11-01* (latex-project.org/news), so the dry run is now
  the upgrade lane of §11 (reviews/2026-11-08.md §5).
  *Upgrade lane, 2026-12-12 (lane latex-2611):* the board's, the nightly's and the bundle's
  pin moves to `texlive/texlive@sha256:eab4fd94…` (2026-12-06: LaTeX 2026-11-01 PL 0, expl3
  2026-11-26, pdfTeX 1.40.29, biber 2.24), and T2's checkouts to latex2e
  `release-2026-11-01` and latex3 `2026-11-26`. On that tree (NixOS PC, engine at main
  `1ac9f7b25`): both formats build with logs equal to pdfTeX's but for the known string
  count (#2039); lockstep 1,468/1,468; parity fixtures P-T1 and P-T2 88/88; T2 1,693/1,732 executions for both pdfTeX and the
  engine, the same 39 failures (38 latex-lab tests that fail on that tree's own l3build and
  packages, and m3graphics001 for want of Ghostscript) with the same diffs, 0 engine-only. The
  merge-queue gate moves with it, in the same change (lane p5-currency, 2026-12-13): `ci.yml`'s
  hosted scheme-medium pin to `texlive/texlive@sha256:30fe2ba1…` (`latest-medium` of
  2026-12-06, the same latex, l3kernel, latex-lab, hyperref and tagpdf revisions), and the
  NixOS PC runners' tree (`~/texlive/2026`) to the scheme-full image's tree, swapped in
  before the change entered the merge queue. The bundle gains `nameref`, `backref` and
  `fandol-braille`, which left `hyperref` and `fandol` after LaTeX 2026-06-01.

---

## 8. Verification tiers

| Tier | Contents | When | Gate |
|---|---|---|---|
| T0 | Unit tests; `web2rust` round-trip; **trip** and **etrip** (TeX Live's accepted-difference filters); pdfTeX's regression tests: the 7 `pdftex_tests` of TeX Live's `pdftex.am` (`scripts/pdftex-regression.sh`; the numbered `doc/pdftex/tests/NN-*` directories are not run) | Every commit | must pass; `trip`, `etrip` and `pdftex-regression` join `CI required` (§9.2) |
| T1 | **Lockstep differential tests** against the pinned pdfTeX: `\tracingall` logs and box dumps on primitive-level cases (1,466 on main on 2026-10-05, each citing its `tex.web`/`pdftex.web` section; `tools/lockstep/COVERAGE.md` lists the 52 primitives no case uses) | Every PR; merge queue | 0 new differences |
| T2 | LaTeX team suites: latex2e `base`+`required` and l3kernel (989 `testfiles/*.lvt`; 1,531 check executions, 1,529 unique names, of which l3kernel 206; `tools/latex-suites/README.md`) against pdfTeX `.tlg`, normalised by l3build | Nightly (the new engine); every PR (touched areas) and merge queue (full) once affordable | must match |
| T3 | Parity scoreboard (`tools/parity`): fixtures, arXiv and templates tiers, switched to box-dump plus P-T2 levels; **run on the new engine** (`--engine flashtex-initex`), the old engine's run kept as a non-gating comparison until P5 | Fixtures P-T1/P-T2: merge queue; arXiv/templates: nightly | never falls (ratchet) |
| T4 | About 5,000-document corpus | Nightly | ratchet |
| T5 | 30,000+ documents, kept out of the repo, about 0.01% resolution | Weekly | tracked |
| T6 | Differential coverage-guided fuzzing of the tokenizer, expander and box builder against pdfTeX, plus parser fuzzers (TFM, Type 1, OpenType, PNG, JPEG, PDF) | Continuous | no panics, no new differences |
| T7 | Latency benchmarks (§1.2) on 10/100/300/1,000-page documents, **including the convergence rate and the background pages re-run per edit** (§5.3), with newline and paragraph-split/join edits among the edit kinds; one harness under `tools/` (P4-FINISH), reused by the app benchmark | Merge queue, on a quiet named reference host (the shared NixOS PC cannot be the latency host; which host is an owner question, reviews/2026-10-02.md Q1) | targets met |

**What CI runs today (review 2026-10-05; VERIFIED, reviews/2026-10-05.md §3).**
- **Required.** Lockstep (T1) and the new engine's P-T1/P-T2 fixtures run in `merge_group`
  (`engine parity`, #1262). The PC's `flashtex-linux` runners are off, so the hosted twin runs
  them. `trip`, `etrip` and `pdftex-regression` are in `CI required` (#1336, 2026-10-02). The
  `main` ruleset (24166787: `CI required` plus the merge queue) is active. Since 10-02,
  `merge_group` passed 159 of 185 runs (86 %), with a median wall of 23 min. 17 of the 23
  failures were the `mac app` Swift tests.
- **The nightly has failed 4 nights of 4** (10-01 to 10-04). The hosted debug workspace failed on
  10-01 and 10-02 (fixed by #1379). The heavy Mac job (#1413) ran out of disk on 10-03. On 10-04
  it ran, but its T2 harness failed every engine test in seconds (reference 1,286/1,385, engine
  0/1,385), and the fixture-wide **soundness test failed** (conf-paper edit 0). The T2 failure
  reproduces on the PC on `9f29302fe`: under `engine-parity.sh t2` the candidate does not find
  its format, tries to build `pdftex.fmt` itself and stops. It is a harness failure, not an
  engine verdict (reviews/2026-10-05.md §2).
  The PC legs, T2, soundness, memory and `corpus-t4`, are skipped while
  `FLASHTEX_SELFHOSTED_LINUX=0` (since 2026-10-04 07:02Z). The R4 hosted fallback legs are not
  built.
- **The P5 board** (#1299, #1413, #1457) runs daily on mac-m1max-a-2, the only `flashtex-heavy`
  runner. It is not gated, and its job succeeds even when the board is red. The latest run
  (37203562594, 10-04, `e450d72e`) is not all green: T2 is 1,576/1,590 with 14 unexpected
  failures (1,590/1,590 on 10-03), and T4 is missing. Every T3 row is 100 %.
- **T4's nightly** (#1276) runs on the PC only, and `corpus-t4-mac.yml` has never run. Its
  evidence is lane-run (§12 P5).
- **T7** has a harness (`tools/incr-bench/t7.py`, #1391) but no CI job and no reference host
  (Q1).
- **T6** is on main with a nightly driver; #1385 (the T6 nightly) is open. **T5** has no lane.
- **The zero-tolerance preview sweep** (§6.2) skips in CI.
- **The no-TeX-Live gate** (`notex-gate.yml`) runs only when `bundle-publish.yml` calls it, or on
  dispatch. Its last run passed 116/116 byte-identical (37225170319, 2026-10-04).
The old engine's `parity fixtures` job now runs only when a change touches the old engine
(#1298).

Rules:
- **Expected data is only ever regenerated from the oracle**, never edited by hand.
- **Never record host-dependent data on a different host.** The `unicode-accents`
  perf digest is the precedent: Mac-rendered digests broke the Linux baseline.

---

## 9. Development process and CI (owner-approved, 2026-09-29)

1. **Local-first gates.** `scripts/gate.sh {quick|pr|full}` runs exactly the CI steps.
   Agents run `pr` before pushing, so CI mostly confirms.
2. **Tiered CI.**
   - **PR (required, target ≤ 10 min):** build, touched-crate tests, T0, T1 on touched
     areas, parity fixtures, licence-boundary check.
   - **Merge queue:** full matrix, T1 (lockstep), the new engine's P-T1/P-T2 fixtures,
     T3, T7.
   - **Nightly:** T2, incremental soundness, T4, T6. **Weekly:** T5.
   - Branch protection plus a GitHub merge queue on `main`.
   - **As of 2026-10-02** (§8): the new engine's lockstep and P-T1/P-T2 fixtures are
     required in `merge_group` (#1262); the old engine's fixtures run only for old-engine
     changes (#1298); light Linux jobs run on GitHub-hosted `ubuntu-latest`, the PC keeps the
     build, the Linux workspace and engine parity (#1318). #1349 split the switches:
     `FLASHTEX_SELFHOSTED_MAC=1` (since 10-03; mac-m1max-a-1 for the queue, -2 `flashtex-heavy`
     for the board and the nightly Mac job, #1413) and `FLASHTEX_SELFHOSTED_LINUX=0` (since
     2026-10-04 07:02Z, "owner decision 10-04" relayed by mac-claude-a; the PC's three runners are
     online and idle; #1476 caps them at 50 % CPU). `trip`, `etrip` and `pdftex-regression`
     joined `CI required` (#1336, 2026-10-02). *Measured 10-02 → 10-05:* `merge_group` 159 of 185
     runs passed (86 %), median 22.9 min, p90 33.3 min (reviews/2026-10-05.md §3).
   - **Measured 2026-09-30 06:00Z → 10-01 05:45Z** (reviews/2026-10-02.md §2, from the
     unmerged 10-01 review): `merge_group` 29 of 57 completed runs passed (51 %), success wall
     median 56 min, p90 92 min. The failures were infrastructure: lost or OOM-killed PC runners
     (the PC ran out of memory twice; runners and agent runs now share `flashtex.slice`, capped
     at 20 GB combined so the owner keeps at least 8 GB; #1327), intermittent hosted-macOS
     `swift test`, and rustfmt. No `engine parity` failure was a parity difference.
   - **Measured 2026-10-01 05:45Z → 10-02 17:20Z** (VERIFIED, `gh run list`): `merge_group`
     55 of 72 completed runs passed (**76 %**), success wall median **23 min**, p90 34 min, with
     every job on hosted runners after #1318 and the PC switch-off.
   - **A night without the PC is not a night without gates** (adopted 2026-10-01, §13): the
     nightly T2, soundness, memory and scoreboard jobs get a GitHub-hosted fallback leg, as
     `engine parity` has, used when the PC's labels are unavailable. *Status 2026-10-05:* not
     built as hosted legs. #1413 moved them to a self-hosted Mac instead (one `flashtex-heavy`
     runner, which ran out of disk twice); the nightly has failed 4 of 4 nights (§8).
3. **Self-hosted runners on the NixOS PC and the team's Macs, never on the owner's laptop**
   (owner, 2026-09-30, decision 5), with the security rules below. A `push` runs the pushed
   ref's own `ci.yml`, so anyone who can push a branch can target a runner, and the runners
   run under their owners' working accounts; **the owner accepts that risk** (decision 6)
   rather than dedicated runner users:
   - never run on `pull_request` from forks;
   - self-hosted jobs only on `push` to in-repo branches, `merge_group`, `schedule` and
     `workflow_dispatch`;
   - outside-contributor workflows need approval;
   - an ephemeral working directory per job;
   - labelled runner groups (`macos-arm64-selfhosted`) with a GitHub-hosted fallback.
4. **Retire `crates/render-pipeline/vendor/` now.** No landing ever needs a re-pin
   again (the re-pins were about a third of all commits).
5. **Coherent landings.** No stacking, at most 3 branches per machine in CI, and an
   in-repo branch per lane. Rules adopted 2026-09-30 (§13; review track 3 §4):
   - **Lane owners may queue their own MERGE-READY PRs**, within their scope, once the
     verdict names the exact head SHA and the PR checks are green (median MERGE-READY →
     queued was 2.4 h, max 9.5 h, waiting on the Commander). *Made explicit 2026-10-01 (§13):*
     this includes engine paths (`crates/flashtex-engine/**`, `tools/web2rust/**`); the verdict
     comes from a fresh independent review at the exact head, and main must be green. Only
     `.github/workflows/**` and DESIGN.md stay with the Commander. A PR with no verdict for
     6 h gets a reviewer assigned at the Commander's next checkpoint (the PRs for the three
     remaining arXiv failure classes waited 17–19 h).
   - **A PR's base is always `main`** (adopted 2026-10-01). A PR that needs another merges that
     branch in and says so; it never targets the other PR's branch. #1310 targeted #1308's
     branch, merged after #1308 had landed, and never reached main (#1317 re-opens it).
   - **No push after MERGE-READY:** any push invalidates the verdict.
   - **At most 3 merge-queue entries per machine** (one machine held 10 of 16).
   - **One open PR edits DESIGN.md at a time**; it supersedes, by merging, any other.
   - **Flaky tests are quarantined with an issue:** a test that fails and passes on the
     same SHA is listed in a quarantine file with its issue, runs non-blocking in the
     queue and blocking in nightly until fixed.
   - Old-engine PRs are closed under D13 (106 closed on 2026-09-30; #627 and #1120 kept
     for review).
6. **Licence-boundary check in CI:**
   - no MIT crate or app target links `flashtex-engine`;
   - the iPad target's dependency graph contains no GPL.
7. **Disk hygiene on every machine.** Each agent worktree carries a multi-GB Cargo
   `target/`; 503 GB had built up on mac-m5pro-kabir by 2026-09-29.
   `scripts/clean-worktrees.sh --apply` deletes build outputs in idle worktrees and
   removes clean agent worktrees under `.claude/worktrees/` (a detached head that no
   branch contains is kept as `archive/<name>` first). It never touches a worktree
   that is locked, in use, modified in the last 6 hours or has uncommitted changes.
   *Measured 2026-09-30:* the daily job on mac-m5pro-kabir ran twice and freed 0 GB, because
   the harness keeps finished agents' worktrees locked; five merged lanes' worktrees held
   93 GB. **Adopted (§13):** the script removes the build outputs of a harness-locked
   worktree whose lane is finished (branch merged into `origin/main`, and no process holds
   the directory), and still never deletes sources or uncommitted work. Not yet changed in
   the script (lane J4 `CLEAN-WORKTREES-LOCKED`; landed as #1384, 2026-10-02).
   - A lane removes its own worktree when it lands or is parked.
   - The Commander runs the script at every checkpoint.
   - Every machine runs it at least daily (a scheduled job on each Mac and Linux host).

---

## 10. What is reused, retired, and newly built

- **Reused as-is or extended:**
  - the Mac app and IDE;
  - the Core Graphics drawing approach of the preview (§6.2), now as the v3 pane's
    `DL3Renderer`; the v2 pane's code is not extended;
  - the parity tooling (`tools/parity`; visual-oracle was deleted in S7, its role taken by
    the preview parity check, `preview-parity.yml`);
  - oracle fixtures and the corpora;
  - `display-list-v2`, which became v3 (`crates/display-list-v3`; v2's runtime-v1 contracts went with S7);
  - the iPad companion;
  - the coordination tooling.
- **Kept as oracles and tests:** tex-expansion, tex-boxes, paragraph-layout (with
  document-style and microtype), math-layout and page-builder, moved to
  [`tests/oracles/`](../../../tests/oracles/README.md) by S8 (#1902). No product crate depends
  on them, and their expected data comes only from pdflatex.
- **Retired at P5 switch-over: done** (S7 #1888 and S8 #1902, 2026-11-01; stage statuses in
  `tools/parity/retirement-stages.json`):
  - the compiler's hand parser, about 42k LOC of package ports and the marker hand-off;
  - render-pipeline's adapter and typeset paths that the engine supersedes;
  - the three math layout copies, the vendored copies and the ten unused crates.
  - S7 deleted, in one PR (−795,864 lines): `compiler`, `render-pipeline`, the old
    `flashtex-cli`, `perf-bench` (superseded by T7), `preview-controller` (RQ7) and the
    orphans `class-geometry`, `vector-graphics`, `bibliography`, `font-engine`,
    `font-resources` and `tex-text-encoding`; the old CI legs, `perf.yml`, and
    `tools/{real-world-corpus,visual-oracle,font-metric-sweep,kernel-math-gap}`. `pdf` and
    `font-discovery` stay, because the Unicode mode links them. `flashtex-v3`
    (`crates/flashtex-build`) is now `flashtex`, the packaged CLI (RQ6), and
    `supported-latex.json` is generated from the new engine's measured package support
    (RQ5).
  - The old compiler's `document-runtime` stdio session manager was deleted after S8:
    it had no remaining consumer (review 2026-11-01, §5 item 5).
- **Old-pane work stops (adopted 2026-09-30, §13).** No new features go into the v2 preview
  pane or its producer routes (D13); #1228's renderer-agnostic tile core moves to the v3
  pane (§6.2). The v3 pane still lacks features the v2 pane has, and **each of these app
  parity items gets an owning lane** before P5: export and print through the new engine
  (the host's `export: true`, P-T2; with v3 on, Export and Print still read the old engine's
  last display list), hyperref link clicks, VoiceOver page text and the pages rotor, scroll
  anchoring across reflow and resize, and the main-thread work per keystroke (12–26 ms of
  SwiftUI invalidation, #1252 F3; the O(n) UTF-8 count in the fast path; the old worker
  still attached and compiling while v3 is on). Forward/reverse search, follow-the-edit and
  the dark preview landed with #1259.
- **The app loses nothing at P5 (owner, 2026-09-30, decision 3).** The old engine is deleted
  once the new one has full parity with it, so every user-visible feature of the old preview
  and compile path is either in the v3 pane or explicitly retired by the owner. Lane J3
  `P5-APP-PARITY` audits the gaps (error UI through diag-v1 #1255, export and print through
  the ported backend, multi-file projects and `\include`, external-viewer SyncTeX, and the
  rows above) and ends with a per-document "new engine default" switch the scoreboard can
  flip.
  - *Status 2026-10-05 (REPORTED; PR titles and
    `docs/evidence/app-parity-2026-10-03/`):* the stack #1340 → #1344 landed on 2026-10-03.
    Under v3, one engine runs at a time. ⌘B and auto-compile drive v3. Export and Print go
    through `export: true`, and bibliography and index work.
  - P5-APP-PARITY-2 then closed more rows:
    - links (#1408), editor marks (#1409), navigation, fit and dark (#1410);
    - VoiceOver page text and the Pages rotor (#1416);
    - the stall bound (#1417) and fixes for missing files (#1430);
    - the caret mark and page labels (#1434), and math hover (#1435);
    - `flashtex-v3` build/check/watch, the D5 CLI successor (#1436), and polish (#1437);
    - main-thread work per keystroke, 41 → 11 ms (#1432);
    - the per-document engine choice with visible fallbacks (#1421, #1427);
    - packages under v3 (#1444).
  - #1337 is closed.
  - *Status 2026-11-01:* the checklist is closed.
    - The S5 rows closed with #1849 and the S6 rows with #1881: `app_parity_rows.py gate S6`
      reads met, and its `check` finds all 124 named tests.
    - **A9 project fonts** (`[fonts]`) are done (#1880): the Unicode mode typesets them, and
      the old engine is no longer their fallback.
    - The app latency rows (§1.2) are T7's ten gating runs (§12 P4).
    - The S6 app rulings (E2, E3, E5/RQ7, RQ20) are in §13 (2026-10-21).
- **Multi-window and multi-project (owner, 2026-09-30, decision 7):** after switch-over, in P6.
  - *Status 2026-11-01 (lane MULTI-WINDOW; #1926, #1928 and this PR):* every window is one
    project with its own model, engine session and `flashtex-host` (one host per project).
    A document already open comes forward instead of opening twice. The app reopens its
    windows at launch. While the front window compiles, the hosts behind it run at Darwin
    background priority. A restore starts the front window's host first and the others
    after its first DONE. Measured on an M5 Pro: about 0.6 GB per host and 0.23 GB of app
    per 1,000-page project; no main-thread turn over 16 ms while typing with three windows open.
    Restoring 4 × 1,000-page projects at a load average of about 130, the front window's
    DONE came at 40.8 s (before this change: 47.0 and 42.6 s) and the last window's at
    76.9 s (before: 50.5 and 46.7 s). Those figures were measured under load (load average
    123–140 from other agents' work throughout); the gain on an idle Mac is not measured.
- **New:** `tools/web2rust`, `crates/flashtex-engine`, the incremental system,
  `display-list-v3`, the socket protocol, `scripts/gate.sh`, and the CI tiers and
  runners.

---

## 11. Risks and open questions

| Risk | Mitigation |
|---|---|
| Legal interpretation of §3 | Owner-arranged review; boundary enforced in CI from day one |
| xpdf reads `~/.xpdfrc` (outside the project and TeX trees), as pdfTeX does | Confine it with the §4.5 file sandbox before release; keep pdfTeX behaviour for parity runs |
| `web2rust` translation harder than expected | P0 spike; gate is trip passing in P1; fallback is a hand port guided by the same § numbers |
| Snapshot memory on very long documents | Retention budget; measured in P4 |
| Page-count shifts defeat convergence | Viewport first (L4) is the answer; convergence is an optimisation |
| Preview of Type 1 fonts: `CGFont` loads Type 1 today, undocumented, and Apple could remove it as it did from Core Text | Canary test on each macOS beta; engine-side CFF conversion as the fallback, with no protocol change (§6.2) |
| The new engine's parity is only partly protected by CI. *2026-10-05:* T2 never clean on main, the nightly red 4 of 4, the board ungated and without T4, the preview sweep skipping. *2026-11-01:* those were fixed under S4 (T2 and T4 on the board, 3 complete green boards, `preview-parity.yml` after every merge, the nightly green 10-30 and 10-31); what remains is that the board and the macOS legs run only after the merge, and main's post-merge CI failed on 14 of 19 completed pushes on 2026-11-01, mostly the macOS legs (#1917), while the merge queue passed 25 of 26 groups | Post-merge `main-red` with a 2 h fix-forward rule (§9); the first post-S7 board (§12 P5) |
| Convergence false negatives make large documents re-typeset to the end after many edits (newline, split and sentence edits never converge on plain-* documents, T7 2026-10-02) | Semantic-state comparison and the convergence rate in T7 and the P4 gate (§5.3); line shift and object relocation (lane CONVERGENCE-LINESHIFT) |
| A hand-proved convergence rule is wrong, and the preview silently differs from a from-scratch run (two such rules in one day, 2026-09-30) | A soundness case per rule; sweeps A, C, D and budget nightly; hash-pinned § tests (§4.1, §5.3) |
| Landing throughput: fixes wait for review and landing longer than they took to write (17–19 h for the three remaining arXiv failure classes on 2026-10-01; 51 % merge-group pass rate on infrastructure, 76 % the next day) | Written self-queue rule, a 6 h reviewer rule and base-is-main (§9.5); hosted fallbacks and the PC memory cap (§9.2) |
| The gates depend on one machine and two oracles: the board and the nightly Mac job share one `flashtex-heavy` runner (out of disk twice, 10-03); T4 runs only on the PC, whose runners are off; the Mac's oracle has LaTeX 2025-11-01 and the PC's 2026-06-01 | One named oracle host for the official board; a second heavy runner; T4 on the board's host (lanes BOARD-OFFICIAL, T4-ON-BOARD; owner question on the PC's runners) |
| Capacity: critical lanes go unstaffed while feature lanes run (J1–J4, 2026-10-01; six feature lanes on 2026-10-04) | Owner rule 2026-10-05: critical path first (§13, Appendix A); the per-gate inventory in reviews/2026-10-05.md §4 |
| A gate harness reports a false failure or a false pass on very large inputs (streamed P-T1 on a 798 MB log, 2501.08775v2; fixed by #1375) | Every harness verdict on a new class of input is reproduced by hand once; a 5 % re-check of every corpus bucket on a fresh oracle (as daniel-muse-lead ran, 110/110) |
| Upstream churn (LaTeX twice a year, pdfTeX fixes) | Pinning plus a twice-yearly upgrade with regenerated oracles |
| User TeX Live skew | Format built from their files (D12) |
| Typst 0.x churn: every minor since 0.6 broke embedders; releases every 4–8 months; 5–13% of older templates fail on 0.15.1 (§15) | Exact pin; all typst code in one crate; one deliberate upgrade lane re-running the T1 gates; current + previous host shipped; per-project pin and upgrade assistant |
| Typst seeded compile re-implements a private function (`compile_impl`) over unstable public APIs | Re-verified against the standard compile every release (≥ 192 edits) and when idle; export always uses the standard compile |
| Typst memory: 1 GB per 300-page and 3–4 GB per 1,000-page document; +70 MB per keystroke without eviction | Mandatory `comemo::evict` after pages are sent; one process per document; RSS ceiling with watchdog restart |
| Typst package supply chain: TLS-only downloads, no lockfile, 7.3% GPL-family packages, unlimited WASM plugins | FlashTeX package lock (SHA-256), offline mode, first-use consent, never bundle Universe wholesale, path confinement (typst#5454), watchdog |

---

## 12. Phases and exit gates

| Phase | Scope | Exit gate |
|---|---|---|
| **P0 Foundations** | Freeze the old path (fixes only); retire `vendor/`; tiered CI with merge queue, branch protection, `gate.sh` and self-hosted runners; engine crate skeleton with GPL LICENSE and boundary check; `web2rust` spike on `tex.web`; snapshot-mechanism micro-benchmark; land the stuck compiler re-pin (#1122) and critical fixes for users | All of those in place; the spike translates `tex.web` and compiles |
| **P1 TeX82 core** | `web2rust` over `tex.web`; INITEX, `\dump`/undump, byte-exact logs, DVI writer for the trip test; file resolver | **trip passes** |
| **P2 pdfTeX engine** | `pdftex.web` (e-TeX + pdfTeX); every l3kernel-required primitive; `latex.ltx` format built from the user's TeX Live; the lockstep harness | **etrip + pdfTeX regression dirs + T2 LaTeX suites pass; P-T1 on the parity fixtures tier** |
| **P3 Output** | `display-list-v3` writer and socket protocol; ported PDF backend (writet1, images, PDF inclusion, real zlib); app integration behind a flag; Type 1 preview path | **P-T2 on fixtures; preview parity check at zero tolerance** |
| **P4 Incremental** | L1–L5; snapshot mechanism selected; viewport first; `.aux` read-sets | **§1.2 latency targets on 10/100/300/1,000-page benchmarks, with the convergence rate and background pages per edit measured and held (§5.3, T7)** |
| **P5 Switch-over** | New engine is the default per document (a per-document switch the scoreboard flips); then the old engine and everything in §10 are deleted (git keeps them) | **Scoreboard: new engine ≥ old on every tier; arXiv L1 ≥ 90%; retirement complete.** *Decision 3 (owner, 2026-09-30) replaces this with a stronger gate and no soak; its thresholds are **pending owner confirmation** (Q3, reviews/2026-10-02.md), so this text stands and the proposal is measured alongside it:* the scoreboard (#1299) all green on a complete nightly run, new ≥ old on every row; P-T2 ≥ 99 % and P-T1 ≥ 98 % of measured documents on the arXiv and T4 tiers; zero panics on T4; T2 with 0 unexpected failures; a no-TeX-Live (bundle) gate; the app feature-parity checklist (§10) closed; deletion at once |
| **P6 Speed and polish** | L6 program; picture memoisation; contiguous tokens; multi-window and multi-project (decision 7) | Measured wins; P-T1 unchanged |

**Gate status 2026-12-23 (main `41833d8b3`).** This table is current; the 2026-12-12 table and
the per-phase notes below it are the history it supersedes where they differ. Every row was read
from the run it names on 2026-12-23. A run on an older commit says so.

| Gate | Status | Source | Gap |
|---|---|---|---|
| P0–P2 | **Holds.** Lockstep, both engine-test shards and both P-T fixture shards are green; #2489 (engine tests that could not fail) is closed | ci 51263281992 | — |
| P3 | **Holds.** Preview parity: 1,023 of 1,023 page renders identical, 0 differing pixels; PDF fallback 24/1,047 (2.3 %). P-T2 on the fixtures: 88/88 (board, below) | preview-parity 51263281979 | — |
| P4 | **Stale.** Last met 2026-10-21 (#1876). `t7-reference.yml` reports success every night but measures nothing: no reference Mac is registered (`FLASHTEX_HEAVY_MAC` is unset). The real-doc gate is green | t7-reference 51049793937; ci 51263281992 | One `scripts/t7-reference.sh` run on the reference Mac |
| P5 board | **All green** on `ab3f79459` (2026-12-22, before that day's later merges): T4 P-T2 3,821/3,821 and P-T1 195/195 of the 5,000-document corpus, 0 crashes; arXiv 127/127 on both; T2 1,732/1,732; package smoke 480/480; fonts 447/447 | p5-scoreboard 51084720116 | The next scheduled board covers the later merges |
| P5 main green | **Holds.** Every job, the hosted Mac legs included; `main-red` #2903 is closed. nightly 51101204029 is red only because GitHub had no Mac for two of its jobs (cancelled, never started) | ci 51263281992 | — |
| P5 no-TeX-Live | **Red since 2026-12-14.** The lock names `texbundle-tl2026-6`, which was never published: an app built from main cannot download its TeX files on a Mac without TeX Live. The bundle was packed and passed the gate on 2026-12-14, and its publish job has waited since for the required reviewer (`texbundle-release`). v0.2.0 is not affected: its lock names `-5`, which is published | notex-gate 50806821980; bundle-publish 49198573678 | The reviewer's approval, before the run's artifacts expire on 2026-12-28 (after that, a new run), then a green notex-gate |
| P5 rest | App checklist and retirement S0–S8: met per review 2026-11-08, not re-checked | reviews/2026-11-08.md | — |
| Unicode (owner's bar, not a §12 row) | Not re-measured since 2026-12-12 (425/467), before the 2026-12-22 merges. `unicode-m3.yml` is switched off in GitHub; Unicode preview parity is green | unicode-preview-parity 51263281917 | A new measurement |

So on 2026-12-23 **P3 holds**, **P4 needs a reference run**, and **P5 is not met** only for the
no-TeX-Live gate.

**Gate status 2026-12-12 (main `1ac9f7b25`, unchanged since 2026-11-16).** History, superseded by
the table above. Evidence key: **V** = the run or artifact was read on 2026-12-12; **R** = reported
by a PR, review or halt note, not re-checked.

| Gate | Status on `1ac9f7b25` | Source | Gap |
|---|---|---|---|
| P0–P2 | Holds by CI, but CI's engine-test step cannot fail (#2489). The push run's engine-parity legs are green (job conclusions only; logs not read) | V: ci 43821347413 | Land #2085, then #2088 (touches workflows; owner); rerun engine tests and triage anything hidden since 10-05 |
| P3 (P-T2) | Not measurable on the hosted board since 11-13: Ubuntu 26.04 AppArmor stops qpdf reading `~/.cache`, so every document is `PT2OracleUnreadable`. The merge-queue P-T legs use `$RUNNER_TEMP` and pass. #2480 fixes the board: its hosted run gives P-T2 100 % on every tier (limit 5) | V: board 49001343497; #2480 run 43750299584 | #2480 is a draft: undraft and land |
| P3 (preview) | **Red.** 824/855 renders identical; 31 differ, all `fixtures/preview-probes` (pv-fonts, pv-images, pv-pdf-inclusion; #2214). PDF fallback 84/939 (8.9 %). The inputs job also fails on qpdf (DL3 is `/Users/runner/...` on ubuntu-26.04, which #2480 does not cover) | V: run 43821347352 | #2496 (workflow; owner) or a tool-side temp-dir fix, then #2224 (R: 0/939 differ outside the fallback, with pv-pdf-inclusion p9 INCOMPLETE), then #2099 |
| P4 | Met 2026-10-21 (#1876, 120/120, M5 Pro). **No T7 reference run since** (newest `t7-reference-2026-10-21i`), despite many hot-path PRs. The real-doc gate is **red on every push**: on infdesc-x2's late page, 7 of 40 keys take over 100 ms from key to text storage (max 468 ms; longest main-thread turn 410 ms, hosted macOS). The nightly T7 job is red | V: ci 43821347413 log; R: review 11-08 §3 | Main-thread stalls on a 1,152-page document; a fresh T7 reference run |
| P5 board | **Red: 31 rows** (T3 all "not run", T4 "invalid 0/0"), all from the qpdf block above. Not red on parity: T2 1,590/1,590, smoke 481/481, fonts 441/441. #2480's sample: T4 P-T2 69/69, L0 68/69 (2510.20094v2: "error count without a keyed error diagnostic"), 0 crashes. Last all-green board: 11-12 (PC 43249716907) | V: 49001343497 SUMMARY and T4 artifacts | #2480, then a complete board; triage the T4 L0 miss |
| P5 main green | **Red** since 11-02 (#2144). Head: `mac app` has 2 failures of 2,233 (the failed log names neither; #2151, #2477 and #2478 are believed); the real-doc gate; the nightly `workspace, debug (macos-15)` font-discovery flake | V: 43821347413, nightly 48691554386 | Flake: #2559 (auto-merge on). `mac app` and the real-doc stalls remain |
| P5 rest | No-TeX-Live gate, app checklist, Unicode M3, retirement S0–S8: met per review 11-08 | R | — |
| P5 currency | The format follows users' `tlmgr` (D12), and LaTeX 2026-11-01 is out. The dry run is green (R, #1319 issuecomment-6729767674); the board and bundle are not re-pinned; the CROSS-ORACLE rule is adopted in §13 (2026-12-12, agent ruling under owner delegation; owner may overrule) | R: review 11-08 §5, §8.3 | Upgrade lane; make the board tool enforce the §13 CROSS-ORACLE rule |
| XeTeX (owner's bar, not a §12 row) | TL2026 xelatex: 425/467 exact; about 22 misses are #2545, 4 are #2525 (fontspec loads; #2526, #2516) | R: halt note on #1319 | #2554 (a) is a draft; (b) variable-font named styles and (c) `.woff` are open |

So on 2026-12-12 **P3 does not hold on main** (its preview sweep is red), **P4 is stale**, and
**P5 is not met**.

**Gate status (review 2026-10-05; the inventory, with a lane per remaining item, is
reviews/2026-10-05.md §4).** By §13 R13, a gate is **met** only when it holds on main, measured
by CI or by a named reference run. Lane runs are REPORTED evidence.
- **P3: ✔ MET (2026-10-05); does not hold on main since 2026-11-02** (the preview sweep is red
  on #2081's probes, #2214; see the 2026-12-12 table above; it holds again on 2026-12-23). Verified on main `2e7203e03` by the post-merge CI job
  `preview-parity.yml` (run 37381958089, #1596): zero-tolerance preview 669/669 page
  renders identical at 1×, 2× and 4× (223/223 each), glyph positions exact to 0 sp on 86/86,
  P-T2 86/86; PDF fallback 30/699 renders (4.3 %, the same 10 beamer shading pages as 10-02,
  identical by construction). A failure on main opens `main-red`. History below:
  - P-T2 on fixtures: **86/86**. P-T1 86/86 (VERIFIED, NixOS PC, TeX Live 2026, main
    `9f29302fe`). The board's CI run of 10-04 agrees.
  - Zero-tolerance preview parity: J1 landed as #1390.
    - 660/660 renders at 0 px at 1×, 2× and 4×, Type 3 included; the 31-scale sweep
      6,820/6,820 at 0 px (REPORTED, M5 Pro, base `7fdbe0850`; §6.2).
    - 4.3 % of renders are PDF fallbacks. They are identical by construction, so they
      satisfy the gate's text, and they are a speed item.
  - To call P3 passed:
    - P3-VERIFY: the sweep re-run on current main;
    - P3-PARITY-CI: the sweep running in CI, not skipping (§13 R12).
  - The PDF backend's font scope is complete on main.
- **P4: met (2026-10-21), under the owner's ruling recorded at S4 (retirement plan row 7).**
  - The gating run is #1876: `scripts/t7-reference.sh` on main `58d6d773f`, Apple M5 Pro.
    120 of 120 gated rows pass, on battery
    ([`t7-reference-2026-10-21e-…`](../../evidence/t7-reference-2026-10-21e-Kabirs-MacBook-Pro/README.md)).
  - T7 has gated for ten runs, the ones under `docs/evidence/t7-reference-2026-10-20*` and
    `-10-21*`. Runs f–i are on `389821f53` (#1882). Two of the ten pass 120 of 120 (e and i,
    both on battery). The other eight miss 1 to 12 rows: 10-20 misses 12, b 5, g 4, 10-21 2,
    and c, d, f and h 1 each. The best run on mains power is 119 of 120 (c, d and f).
  - Since then the cold-open and keystroke work has landed (2026-11-01: #1891, #1897, #1898,
    #1899's S₁, #1907, #1908, #1913 and #1914, all on the restart, restore and convergence
    paths). No reference run has been recorded after it; the review of 2026-11-01 recommends
    one (reviews/2026-11-01.md §5).
- **P5: retirement complete; met pending the first board after S7 (status 2026-11-01, review
  2026-11-01).** S7 (#1888) and S8 (#1902) landed on 2026-11-01. The first board after S7
  (p5-scoreboard 41306949575) had the new engine at 100 % on every T3 row but read "not all
  green (24 rows)": every T3 old cell was `missing`, since no v1 run exists any more. #1915
  makes T3's old column a committed one-off v1 measurement, as T4's already was
  (`tools/parity/baselines/t3-v1-oneoff.json`, from the last complete green board with v1,
  41203982275, 2026-10-31). P5 is met when that board is all green on main and main is green.
  *Status 2026-11-08 (review 2026-11-08, VERIFIED from the runs' summaries):* three complete
  boards on main `6e66beddf`, which has #1915, read **All green**: 41655949084 (11-03, PC),
  41851982711 (11-04, PC) and 42357659737 (11-07, hosted); T3 new 100 % on every row, T4
  3,790/3,790, T2 1,590/1,590. Every old cell is marked CROSS-ORACLE (the v1 baselines were
  measured against other TeX Live trees). The other scheduled boards failed or were cancelled
  on infrastructure (hosted T4 shards could not fetch e-prints, 42466277711). **Main is not
  green:** every completed post-merge `ci.yml` run since 2026-11-02 03:05Z failed (`mac app`,
  `real-doc gate`; `main-red` #2144, open since 11-02), and so did `preview-parity.yml` on the
  head (§6.2). So P5 is not met. Decision 3's gate, item by item:
  - **Board all green on a complete nightly: met.** S4 asks for 3 consecutive complete green
    boards. They are 39350717288, 39365978113 and 39388695484, on main, ruled on #1319.
  - **P-T2 ≥ 99 %, P-T1 ≥ 98 % on arXiv and T4; zero T4 panics; T2 with 0 unexpected
    failures: met** on those boards.
  - **No-TeX-Live gate: met.** It is green on main `0995a0676` (run 39537366166).
  - **App checklist: met.** The S5 rows are closed by #1849, and the S6 rows by #1881
    (`app_parity_rows.py gate S6` reads met). A9 is done (#1880), and the S6 app rulings
    are in §13 (2026-10-21).
  - **Unicode M3: met** (verdict 2026-10-21, `docs/evidence/unicode-m3-2026-10-11/README.md`,
    #1878).
  - **Retirement:** S0–S6 are done: S1b, S2 (#1610), S3 (#1421, #1427) with S3r (#1611), S4,
    S5 (#1849; app v0.2.0, 2026-10-20, carries the #1421/#1427 records), S6a (#1877) and
    S6 (#1881).
    - **S7: done (#1888, 2026-11-01).** It deleted the old engine at once, after RQ5 and RQ6
      were ruled, T7 had gated for ten runs, and with 0 open PRs on old-engine paths.
    - **S8: done (#1902, 2026-11-01):** the oracle crates moved to `tests/oracles/`, licence
      fields on every package, the `gate.sh` mapping and the final sweep of the reference
      allowlist.
    - `tools/parity/retirement-stages.json` holds the stage statuses.
- **P6: in progress ahead of its phase, by measured wins. Under the owner's 2026-10-05 rule, P6
  extras are parked** while any P3–P5 lane is unstaffed.
  - Landed: #1309 and #1499 (−16 % instructions on *Infinite Descent*), #1302, the
    intrinsics (#1230), P6-HYPEROPT (#1494–#1500; 0.887× pdfTeX's cycles on 13 arXiv papers,
    REPORTED), and the MACRO-REPLAY design (#1509).
  - MACRO-REPLAY's code (#1524–#1526) is parked.
  - The P6 gate (P-T1 unchanged) holds on every measurement above.
---

## 13. Decision log

| Date | Decision | By |
|---|---|---|
| 2026-09-29 | D1 option B (faithful engine); no A, no C | Owner |
| 2026-09-29 | D2 GPL engine, port pdfTeX | Owner |
| 2026-09-29 | D13 old engine: freeze features, fixes only | Owner |
| 2026-09-29 | Jaysen's Commander (mac-claude-a) becomes an engineer under kabir-claude | Owner |
| 2026-09-29 | CI: self-hosted runners, tiered CI and merge queue, retire vendor now, local-first gating | Owner |
| 2026-09-29 | D6 preview = Core Graphics/Core Text + Core Animation, not custom Metal (measured) | Commander, from evidence |
| 2026-09-29 | D5, D7–D11 adopted from the adversarial review | Commander, from evidence |
| 2026-09-29 | All subagents run Opus 5.5 (high for technical work, medium for easier work); no Fable, Sonnet or Haiku | Owner |
| 2026-09-29 | DESIGN.md is the single, ultimate source of truth; a mandatory two-weekly design review at full depth (§14), first due 2026-10-13 | Owner |
| 2026-09-30 | Design review cadence changed from two-weekly to **nightly**, at the same depth (§14) | Owner |
| 2026-09-29 | Reuse before building: use an open-source component that fits with no compromise; build only a faster wheel (§1) | Owner |
| 2026-09-29 | Disk hygiene: daily `scripts/clean-worktrees.sh` on every machine; lanes remove their worktrees (§9.7) | Owner |
| 2026-09-29 | §5.2 checkpoint mechanism = flat arena, dirty bitmap, chained undo logs with redo capture and parallel restore; kernel COW rejected (measured) | Commander, from evidence |
| 2026-10-02 | Commander transferred from kabir-claude to mac-claude-a (mac-m1max-a); kabir-claude becomes an engineer | Owner (Jaysen) |
| 2026-09-29 | Large reflows: fixed-height cutting rejected; segment memo (§5.7) planned for P4 behind a ≥ 2× gate; hyperref's per-page output routine is the first L6 intrinsics target (measured) | Owner idea; Commander, from evidence |
| 2026-09-29 | P-T1 normalises only memory/PDF-statistics accounting and the output byte count (page count kept); both harnesses report them as a non-gating accounting check (§1.1) | Commander, on flashtex-2a/daniel-muse-lead review |
| 2026-09-29 | PDF backend: pdfTeX's C files ported; TeX Live's zlib, libpng and xpdf linked unmodified (measured: identical output, equal or faster); the engine binary is GPL v2-or-v3 because of xpdf (§3) | Commander, from evidence |
| 2026-09-29 | `\write18` restricted by default, like TeX Live's pdflatex (full shell escape is a per-project opt-in) (§4.5) | Owner |
| 2026-09-29 | P0, P1 and P2 exit gates met; P2 verified by an independent agent on main `d4f2a1581` | Commander, from evidence |
| 2026-09-29 | L6: intrinsic dependency sets may be recorded at first run (guarded); pipeline and export parallelism added as measured L6 items; core typesetting stays single-threaded | Commander, from evidence |
| 2026-09-30 | Add Typst support as a second engine in its own process (§15); lowest priority, must not impede LaTeX | Owner |
| 2026-09-30 | TY1: the §15 sketch corrected — v3 is not engine-neutral today, so an additive capability-gated v3.2 plus PDF islands comes first; separate processes are chosen for isolation and the MIT app's options (Apache-2.0 *is* GPLv3-compatible); the real licence risk is the shared MIT `display-list-v3` crate (§15.1, §15.4) | Commander, from evidence (Tracks A, C) |
| 2026-09-30 | TY2: `flashtex-typst-host` (MIT), one process per Typst document, own workspace and lock, `typst` pinned exactly and unmodified, per-project version pin (current + previous shipped, upgrade assistant), watchdog, mandatory `comemo::evict`, per-project fonts, package lock + offline + consent, symlink-escape guard, fonts as files (§15.2) | Commander, from evidence (Tracks A, C) |
| 2026-09-30 | TY3: Typst latency as measured (seeded 1-pass loop, verified 192/192, re-verified every release and checked when idle); §1.2 met to about 100 pages (§15.3) | Commander, from evidence (Track A) |
| 2026-09-30 | Large Typst documents: relaxed target accepted — ≤ 16 ms p95 up to about 100 pages; above that the measured 1-pass loop numbers (≤ 64 ms p95 at 300 pages, ≤ 387 ms at 1,000) with background layout and stale marking; no Typst fork; upstream contributions optional later (§15.3) | Owner |
| 2026-09-30 | TY4: Typst preview = Core Graphics/Core Text from the display list with PDF-derived f64 positions; gate pixel-identical at 2×/3× (1× documented floor); typst-render rejected (§15.5) | Commander, from evidence (Track A) |
| 2026-09-30 | TY5: editing UX in two tiers (in-app syntax; host-served `lang-v1`), `typst-syntax` as the app's first linked Rust (MIT/Apache only), typst-ide in the Typst host, tinymist-query optional and pinned, tinymist-LSP fallback only, language-provider refactor, UX rules (§15.6) | Commander, from evidence (Track B) |
| 2026-09-30 | TY6: LaTeX gains in priority order; structured LaTeX diagnostics are a P5 prerequisite (§15.7) | Commander, from evidence (Track B) |
| 2026-09-30 | TY7: Typst legal obligations list (§15.8) | Commander, from evidence (Track C) |
| 2026-09-30 | Trademark: FlashTeX is non-commercial open source, which Typst's brand guidelines permit; say "Typst support", no official-sounding names or endorsing logo; courtesy note to hello@typst.app optional; authorization required only if FlashTeX goes commercial (§15.8) | Owner |
| 2026-09-30 | TY8: guard-rails — separate workspace, path-filtered CI outside LaTeX required checks, additive capability-gated protocol with LaTeX parity fixtures on every shared-crate change and CODEOWNERS, extended licence check, no Typst app work before P3-APP-V3, flag, ≤ 1 Typst lane, merge-queue priority below LaTeX (§15.9) | Commander, from evidence (Track C) |
| 2026-09-30 | TY9: Typst phases T0–T3 with measurable exit gates (§15.10) | Commander, from evidence (Tracks A–C) |
| 2026-09-30 | D7 refined: checkpoints also at restart points between pages (after `build_page`, ≥ 0.5 ms of engine time apart; about 2.2 a page, about 1.8× the log memory), as #1242 built (§2, §5.2) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | Record what was built: §5.2 (1 KB chunks with per-word deltas; restore parallel only above 4 MB), §5.3 (direct word diff plus structural isomorphism, no running hash; object numbers not yet relocatable), §5.5 (every control-sequence read recorded; passes within the `compile` call), §4.1 (change files and translator options; generated code never hand-edited). D8 and D3 wording left unchanged and flagged to the owner | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (a) Array reads bounds-checked in every build that ships or is tested; unchecked reads only as the opt-in measurement feature `unchecked-reads` (#1241) (§4.2) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (b) CI gates the new engine: lockstep and the new engine's P-T1/P-T2 fixtures in `merge_group`, T2 suites and incremental soundness nightly, a missing TeX Live fails in CI; `trip`, `etrip` and `pdftex-regression` join `CI required` (lane CI-ENGINE-GATES) (§8, §9.2) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (c) Convergence compares semantic state (relocatable object numbers; input line numbers shifted by the edit); the convergence rate and background pages per edit join T7 and the P4 gate (lane P4-FINISH) (§5.3, §8, §12) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (d) One latency and soundness harness under `tools/`, built by P4-FINISH from its evidence scripts and reused by T7; no second harness (§8) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (e) web2rust emits `pdftex.web`'s numeric constants and symbolic string-pool references instead of hand copies; hand-proved convergence rules carry hash-pinned tests of the § text they rely on (future lane) (§4.1) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (f) Old-pane work stops (tiles move to the v3 pane); the unowned app-parity items get owning lanes: export/print through the new engine, link clicks, VoiceOver page text, scroll anchoring, main-thread work per keystroke (§10) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (g) Process: lane owners queue their own MERGE-READY PRs within scope; no push after MERGE-READY; ≤ 3 queue entries per machine; one open DESIGN.md PR at a time; flaky-test quarantine with an issue; `clean-worktrees.sh` removes build outputs of harness-locked finished worktrees; 106 D13 PRs closed (§9.5, §9.7, Appendix A) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (h) §6.2 rewritten for the v3 renderer (`DL3Renderer`; `CGFont` loads the embedded Type 1 directly, with a macOS-beta canary and CFF fallback; parity 2×/4× 220/220, 1× 216/220); the scale sweep and the smoothing-on test are the preview gate's next step (§6.2) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | (i) External tools: FlashTeX orchestrates the user's TeX Live `bibtex`, `biber` and `makeindex` (reuse before building); the no-TeX-Live case goes to the owner (§5.5) | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | Stale statements corrected: §1.2 measurement note, §5.1 reopen, §5.6 numbering and #1230's unmerged status, §8 T0 (7 `pdftex_tests`, not 28 directories) and T2 counts, §9.2 (the PR-tier parity job is the old engine's), phase-status CI caveat, Appendix A review-date line and D13 policy, Appendix B.2 dated as the old-engine baseline | Commander, from evidence (reviews/2026-09-30.md) |
| 2026-09-30 | Cross-platform: later, not now; 9 near-zero-cost portability rules adopted now (§16) | Commander, from evidence |
| 2026-09-30 | Decision 1 (O1): the latency gate is key event → preview commit ≤ 16 ms p95, split host ≤ 11 ms and app ≤ 4 ms; key → presented is minimised and reported, not gated (§1.2) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 2 (O2): a lean nightly review: one reviewer, deep on what changed, targeted measurements on the NixOS PC; weekly full red-team; full re-research every two weeks and at each phase exit (§14) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 3 (O3): a stronger P5 gate (scoreboard all green, P-T2 ≥ 99 % and P-T1 ≥ 98 % on arXiv and T4, zero T4 panics, T2 clean, a no-TeX-Live gate, app feature parity); the old engine is deleted once the new one reaches full parity with it (git keeps it); no 14-day soak (§10, §12). The exact thresholds await owner confirmation (Q3); until then the §12 gate text stands | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 4 (O4): orchestrate the user's TeX Live `bibtex`, `biber` and `makeindex` now; port them for users without TeX Live later (§5.5) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 5 (O5): no CI runners on the owner's laptop (§9.3) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 6 (O6): the self-hosted runner risk is accepted (§9.3) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 7 (O7): multi-window and multi-project come after switch-over, in P6 (§10, §12) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 8 (O8): a pre-warmed host does not count for reopen, and no host counts are kept warm in advance; reopen is instant from stored pages (§1.2, §5.1) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 9 (O9): a trust banner; untrusted projects compile with shell escape off until trusted (§4.5) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | Decision 10: keep-warm only while the user is typing (§5.1) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-09-30 | CI: light Linux jobs on GitHub-hosted runners (#1318); CI runners and agent runs on the NixOS PC share `flashtex.slice`, 20 GB combined, so the owner keeps ≥ 8 GB (§9.2) | Owner (relayed by kabir-claude: #2 5916223765, #1334) |
| 2026-10-01 | R1: a PR's base is always `main`; a dependency is merged in, never targeted (§9.5) | Commander (kabir-claude), from evidence (#1334; carried in reviews/2026-10-02.md) |
| 2026-10-01 | R2: the self-queue rule written down: engine paths included, a fresh independent review at the exact head, green checks and main; only workflows and DESIGN.md stay with the Commander; a reviewer for any PR without a verdict after 6 h (§9.5) | Commander (kabir-claude), from evidence (#1334; carried in reviews/2026-10-02.md) |
| 2026-10-01 | R3: protocol minor versions are assigned by the protocol owner in landing order (3.2 = external tools); optional features negotiate by capability; the Typst extension takes the next free minor (§6.1, §15.4) | Commander (kabir-claude), from evidence (#1334; carried in reviews/2026-10-02.md) |
| 2026-10-01 | R4: nightly T2, soundness, memory and scoreboard jobs get a GitHub-hosted fallback leg (§9.2) | Commander (kabir-claude), from evidence (#1334; carried in reviews/2026-10-02.md) |
| 2026-10-01 | R5: every convergence rule ships with a soundness case; sweeps A, C, D and budget nightly; newline and paragraph split/join edits in T7 and the sweeps (§5.3, §8) | Commander (kabir-claude), from evidence (#1334; carried in reviews/2026-10-02.md) |
| 2026-10-01 | R6: Typst T1 waits until the P3/P5 lanes J1 and J3 are staffed (§15.9, §15.10) | Commander (kabir-claude), from evidence (#1334; carried in reviews/2026-10-02.md) |
| 2026-10-01 | R7–R9: Muse moves to edit-replay soundness inputs and corpus breadth; #1275 folds into `tools/incr-bench`; a LaTeX 2026-11-01 pre-release dry run (§7, §8) | Commander (kabir-claude), from evidence (#1334; carried in reviews/2026-10-02.md) |
| 2026-10-01 | Stale statements corrected for what landed: header, §1.2, §4.5, §5.1, §5.3, §5.5, §5.6, §6.2, §8, §9.2, §9.3, §9.5, §10, §11, §12, §14, §15.4, §15.10, Appendix A (#2 → #1319) | Commander (kabir-claude), from evidence (#1334; carried in reviews/2026-10-02.md) |
| 2026-10-02 | The 2026-10-01 review (#1334) is superseded by reviews/2026-10-02.md, which carries its still-valid findings and its decisions R1–R9 (in force from #1319, 10-01 06:39Z, without a landed DESIGN.md until now); #1334 closes unmerged | Commander (mac-claude-a), from evidence (reviews/2026-10-02.md) |
| 2026-10-02 | R11: P-T1 as built also substitutes the run's own paths (`<WORKDIR>`, `<TEXMFVAR>`) and compares multi-GB logs by a streamed fingerprint; a streamed P-T1 failure is reproduced by hand before it is reported as an engine difference (§1.1; #1341, #1351, #1375) | Commander (mac-claude-a), from evidence (reviews/2026-10-02.md) |
| 2026-10-02 | Deviation: this review measured on mac-m1max-a, not the NixOS PC (§14), because the PC is not available to this Commander and its runners are off; cheap gates only, niced, at a recorded load of 22–138 | Commander (mac-claude-a) |
| 2026-10-02 | Deviation: three PRs edited DESIGN.md at once (#1334; #1378 until it landed at 17:33Z; reviews/2026-10-02.md's PR) against §9.5's one-at-a-time rule; their hunks are disjoint, and #1334 closes when this lands | Commander (mac-claude-a) |
| 2026-10-02 | Known issue with an owner: `nightly.yml` red three nights (09-30, 10-01, 10-02; the hosted debug-workspace job runs out of disk) and T2 never completed on main; owner: the Commander (mac-claude-a), with #1336 and #1349 (§8) | Commander (mac-claude-a), from evidence (reviews/2026-10-02.md) |
| 2026-10-02 | T4 decision 1: yes. A one-off v1 measurement is the evidence for new ≥ old on T4: 440 nightly-5k documents with both engines (#1315 5922325696), new 100 % L0–L3 and v1 ≤ 1.6 %. No recurring nightly v1 leg, because v1 is frozen to fixes only (D13). Re-measure v1 once, on the same 440, only if a D13 fix lands that touches typesetting broadly (#1382, local to operator names, does not). The board reads it from `tools/parity/baselines/t4-v1-oneoff.json` (#1457) ([#1319 5960583653](https://github.com/flash-tex/flashtex/issues/1319#issuecomment-5960583653); recorded 2026-10-03) | Commander (mac-claude-a), from evidence |
| 2026-10-02 | Phase status updated with evidence (§12): P3 waits only on J1 (unclaimed); P4 lacks T7, cold reopen (101–365 ms at launch) and the in-app preamble row; P5's parity numbers are met on lane-run T4 (1,892/1,892 and 1,275/1,276 on one build) but nothing is gated, and its thresholds await the owner (Q3); P6 has early measured wins (#1309) | Commander (mac-claude-a), from evidence (reviews/2026-10-02.md) |
| 2026-10-03 | P-T1 masks values assigned from `\pdfelapsedtime` (§1.1; #1462) | Commander (mac-claude-a) |
| 2026-10-04 | Typst watchdog in two layers: the host's self-watchdog over the compile only (`_exit` 86, children killed, temp dir removed), the app restarting a host on any exit (§15.2) | Commander (mac-claude-a), on the stack review |
| 2026-10-04 | Typst host: comemo evict age 10 → 3, measured 2026-10-04 (300 pages: 1.31 → 0.87 GB RSS, flat, no measured latency cost), #1487; watchdog cold budget 180 s, set by the app from the last cold time in T2 (§15.2) | Commander (mac-claude-a), from evidence |
| 2026-10-04 | R6 lifted: the owner asked (2026-10-04) to push Typst support forward, so T1 no longer waits for J1 and J3 to be staffed; lane TYPST-T0T1 finishes T0 (v3.3 in the shared spec and crate, the T0 gate measured) and starts T1. §15.9's other guard-rails stand: one Typst lane, path-filtered CI, no LaTeX path touched (§15.9, §15.10) | Commander (mac-claude-a), on owner direction |
| 2026-10-04 | Guarded replay of macros with parameters (MACRO-REPLAY.md, §5.6 item 4): the macro passed as `(warning_index, ref_count, n)`; inputs captured or excluded per its §4; peak-capacity, leak and S₀-arming commit checks; a cheap ref-count ≥ pins invariant after every restore and jump in every build (exact walk in verify mode), failing closed by leaking the cache; gates (a)–(g) with faults. Approved after three design reviews | Commander (mac-claude-a), on owner direction (P6, 2026-10-04) |
| 2026-10-04 | XeTeX port from WEB source, for the owner's request for full custom font support (any system font, OpenType, math): `xetex.web` translated by web2rust with change files only (D1 rejected embedding XeTeX's C, not a WEB port); `flashtex-xetex` is GPL, allowlisted in `scripts/license-boundary-allow.txt`, linked by no MIT target (§3; docs/design/xetex/PLAN.md, #1489) | Owner (2026-10-04), Commander |
| 2026-10-04 | XeTeX direction: "recreate/rewrite whatever we need from XeTeX; FlashTeX should not need to ship a separate TeX". FlashTeX ships only its own engine programs; Unicode input, native OpenType/system fonts and OpenType math are FlashTeX features (a per-document engine mode matching `xelatex`), with no bundled `xetex`, no xdvipdfmx port and no TeX Live binary in the product path. Native fonts and shaping live in FlashTeX's runtime (HarfBuzz, FreeType and ICU vendored at TeX Live's versions are libraries, not a TeX); PDF goes through FlashTeX's own writer from the display list; the user's TeX Live or the no-TeX-Live bundle supplies `.sty` files and fonts (D12). Parity: P-T1 and XDV against `xelatex`; PDF visual and structural, not byte-level (P-T2 stays Classic's). The XeTeX-derived and pdfTeX engines share one runtime library crate and one engine interface trait, in two binaries (owner, Q10 of the modes proposal #1520: SPLIT): `flashtex-host` for Classic and `flashtex-host-unicode` for Unicode (and the later opt-in FlashTeX native mode); the mode is per document and a switch starts the other binary; each binary's size and start-up are measured. Rulings: no Apache-2.0-only code (it would force GPLv3 only); AAT-only fonts out of scope (no Core Text dependency) (docs/design/xetex/PLAN.md §3) | Owner (2026-10-04), relayed by the Commander (mac-claude-a), who made the two rulings |
| 2026-10-04 | The no-TeX-Live bundle is hosted as GitHub Release assets on flash-tex/flashtex (byte ranges verified through the CDN redirect); licence notice in §3. It is packed from the official `texlive/texlive` image, scheme-full, pinned by digest (the parity job's scheme-medium image lacks 258 of the 464 packages the corpora read), updated by hand by the Commander about twice a year with the LaTeX releases (§7), and its layers are mirrored to GHCR under flash-tex because an untagged Docker Hub digest may not stay downloadable (§4.4; lane BUNDLE-PUBLISH) | Owner (2026-10-04), Commander (mac-claude-a) |
| 2026-10-05 | Commander returns to kabir-claude (mac-m5pro-kabir); mac-claude-a becomes an engineer again | Owner (Kabir) |
| 2026-10-05 | **Critical path first:** no lane works on a feature outside the §12 P3–P5 exit gates (XeTeX, Live Share, Typst, editor features, new platforms, P6 extras such as MACRO-REPLAY) while any lane that could possibly be needed for P3–P5 is unstaffed; feature lanes yield when a P3–P5 need appears; reviewed feature PRs may still land behind P3–P5 PRs. The XeTeX, Live Share and Typst directions recorded on 2026-10-04 stand as directions; their lanes are deferred under this rule (Appendix A, Appendix C) | Owner (Kabir) |
| 2026-10-05 | R12: the zero-tolerance preview sweep (§6.2) runs in CI: `target/dl3-positions` is generated on a Mac leg with TeX Live, the 1×/2×/4× fixture sweep runs per merge group, and the 31-scale sweep nightly. A skipped sweep is not a pass (lane P3-PARITY-CI) | Commander (kabir-claude), from evidence (reviews/2026-10-05.md §4.1) |
| 2026-10-05 | R13: a §12 exit gate is "met" only when it holds on main, measured by CI or by a named reference run. A lane run is REPORTED evidence, and the phase-status header says which kind each number is | Commander (kabir-claude), from evidence (reviews/2026-10-05.md §1) |
| 2026-10-05 | R14: under the critical-path rule, bundle publishing and `notex-gate.yml` are P5 infrastructure, not a parked feature: decision 3's no-TeX-Live gate and app-parity row A17 depend on them. They get maintenance only, plus a scheduled gate run (lane NOTEX-SCHEDULED) | Commander (kabir-claude), from evidence (reviews/2026-10-05.md §5) |
| 2026-10-05 | R15: `REWRITE.md`'s "owner decision (2026-10-04)" to stop regenerating `src/generated/` reverses D3 and §4.1, and §13 does not record it. Until owner Kabir confirms it, D3 and §4.1 stand, and lane IDIOMATIC-REWRITE is parked as a P6 extra (owner question, reviews/2026-10-05.md §6) | Commander (kabir-claude) |
| 2026-10-05 | Phase status updated with evidence (§12). P3: met on lane evidence (#1390), not gated. P4: T7 exists but has no reference run. P5: T2 1,576/1,590 with 14 unexpected, T4 missing from the board, retirement S2–S8 not started. The no-TeX-Live gate passed 116/116 once. The T4 v1 baseline is FINAL (#1461) | Commander (kabir-claude), from evidence (reviews/2026-10-05.md) |
| 2026-10-05 | T7 reference (Q1): the P4 gate is a manual T7 run on an idle, plugged-in Apple-Silicon Mac (Low Power Mode off, load recorded, no other sessions), plus a nightly non-blocking T7 trend on an idle team Mac; no purchased host. Non-reference runs are evidence only | Owner (Kabir) |
| 2026-10-05 | P5 bar (Q3) confirmed: P-T2 ≥ 99 %, P-T1 ≥ 98 %, zero crashes on the 5k corpus (T4), and new ≥ old on every tier | Owner (Kabir) |
| 2026-10-05 | Project fonts (app-parity row A9): the Unicode (XeTeX-derived) mode enters P5 scope **only as far as project and system fonts need** (fontspec/OpenType loading, shaping, PDF embedding through FlashTeX's writer), so retiring the old engine loses nothing (decision 3A). The rest of the XeTeX plan stays parked under critical path first | Owner (Kabir) |
| 2026-10-05 | CI runs on the NixOS PC again (`FLASHTEX_SELFHOSTED_LINUX=1`), inside `flashtex.slice`: MemoryHigh 18G, MemoryMax 20G, no swap, CPUQuota 800 % (8 of 16 threads), shared with agents' PC runs, so the owner keeps ≥ 10 GB and half the CPU | Owner (Kabir) |
| 2026-10-05 | Confirmed by the owner (Kabir) from Jaysen's 2026-10-04 directions: **north star** — a fully independent, blazing-fast TeX engine in Rust that beats the old engine on speed and memory (within parity > speed > maintainability, §1) | Owner (Kabir) |
| 2026-10-05 | Confirmed: **best-effort error preview** is the app default (#1553): recoverable errors are warnings marked "(pdfLaTeX would report an error here)" and the preview still updates; strict pdfLaTeX semantics are opt-in (`-halt-on-error`). Every parity tier (P-T1/P-T2, T2, T4, arXiv) keeps pdfTeX's error semantics | Owner (Kabir) |
| 2026-10-05 | Confirmed: **engine modes Q1–Q10** as in `docs/design/modes/PROPOSAL.md` (Classic, Unicode and opt-in Modern over one runtime, two binaries). Under critical path first, only the Unicode mode's project and system font path is P5 scope; per Q1 the old engine stays the explicit fallback for documents routed to Unicode until that gate passes, then it is deleted, which completes P5 retirement. The rest of the modes plan is staffed only when no P3–P5 lane remains | Owner (Kabir) |
| 2026-10-05 | Confirmed: **MACRO-REPLAY** (`MACRO-REPLAY.md`) as the P6 direction; parked until P3–P5 are staffed, and implemented only after an ablation and a real-document measurement show a win | Owner (Kabir) |
| 2026-10-05 | display-list-v3 exact geometry (`ORIGINS`, `RULE_GEOMETRY`) is gated by the `exact-geometry` capability, like `progress-v1`, and takes no minor number (§6.1) | Commander (kabir-claude), protocol owner |
| 2026-10-05 | **Merge fast, test later (§9).** The merge queue batches up to 8 PRs and runs only the gate: build (`cargo check`), the changed crates' fmt/clippy/tests, trip/etrip/pdfTeX regression, licence/inventory/tables, and engine parity (lockstep, P-T1/P-T2, engine tests) sharded on hosted runners, only when engine paths change. Everything else (Mac app, iPad, full workspace, macOS legs, old-engine checks) runs after merge; a failure opens or updates `main-red` naming the PRs, and the PR's owner fixes forward within 2 h or the Commander reverts. App PRs still run their Swift tests at PR level. Measured: gate 4.7 min wall (was 45–130 min); first batch landed 6 PRs in under 20 min (#1586–#1589) | Owner (Kabir): "30–60 mins per merge is absolutely unacceptable"; Commander (kabir-claude) |
| 2026-10-05 | **P3 exit gate met** (§12): P-T2 on fixtures 86/86 and preview parity at zero tolerance 669/669, verified on main `2e7203e03` and gated after every merge by `preview-parity.yml` (#1596). The 4.3 % PDF-fallback renders are identical by construction and remain a speed item | Commander (kabir-claude), from evidence |
| 2026-10-06 | Segment hold (§5.2, #1614): segment checkpoints between the restart point and the edited page are deferred until the page ships; preemption points stay, and a held checkpoint is materialised where newer work stops the run. An implementation of §5.2's cadence, not a change to its guarantees | Commander (kabir-claude), on independent review |
| 2026-10-06 | The latency gate covers continuous typing with keys **50 ms apart** (≈ 240 wpm; ≥ the owner's 200 wpm floor): each key at 50/60/80/100/150 ms intervals meets ≤ 16 ms p95 (host ≤ 11 ms) for its own edited page and is painted by its own compile (§1.2) | Owner (Kabir): "anything below 200wpm needs to hit our target"; "the 50ms target is good" |
| 2026-10-06 | Speed and memory targets (§1.2): ≤ 20 ms key→commit at 50 ms typing on the slowest supported Mac (M1-class) for 1,000 pages and *Infinite Descent*; editor key→glyph ≤ 1 frame p99 regardless of preview state; visible page ≤ 1 s after open; edits during the initial compile as fast as after; memory and cold-compile time minimised; *Infinite Descent ×2* is the heavy benchmark. P6 work serving these is P4-critical under critical path first | Owner (Kabir): "make it faster … sub 20ms on all macs … memory usage needs to be decreased … the editor should literally be a text editor and be completely instant … optimize the absolute fuck out of everything" |
| 2026-10-06 | Performance modes: Low Memory / Balanced (default, all gates) / High Performance, as named profiles of the retention budget and the speed/memory knobs, switchable live; every mode passes the soundness and parity gates (§1.2, §5.2) | Owner (Kabir) |
| 2026-10-11 | **RQ19 closed: publish source.** The engine's GPL source stays public in this GitHub repository and is linked from the app's About box and the release notes (#1806). That satisfies the §3 source offer; S6 is no longer blocked on RQ19 | Owner (Kabir) |
| 2026-10-11 | **Next release:** the Commander may tag and publish app v0.2.0 through `release.yml` after 3 consecutive complete green P5 boards. Old documents keep their engine. This release satisfies S5's "one shipped release carries #1421/#1427" | Owner (Kabir) |
| 2026-10-11 | **RQ5:** after S7, `supported-latex.json` is generated from the new engine's measured package support (the package-smoke tier results, oracle-verified). It is an MIT data file owned by the app, regenerated by a script, and replaces `sync-supported-latex.sh`'s old-compiler source | Commander (kabir-claude), under the owner's delegation for technical rows |
| 2026-10-11 | **RQ6:** `flashtex-v3` (`crates/flashtex-build`) is renamed to `flashtex` and becomes the packaged CLI at S7 | Commander (kabir-claude) |
| 2026-10-11 | **P5 board:** the hosted board route (#1774) is accepted. Hosted reports are tagged `-hosted` and count toward S4's 3 consecutive complete boards | Commander (kabir-claude) |
| 2026-10-20 | **BOX-MEMO on where edits are served** (§5.6 item 4, BOX-MEMO.md §11): on by default in the socket, `serve` and `iserve` hosts; off on the command line and in selftest/bench. Evidence: #1692, #1852; sweeps 39415839755 and 39415836376 (0 bad in about 26k compiles each); P-T1/P-T2 88/88 with it on and off; lockstep 1468/1468; −72 to −82 % instructions per beamer keystroke | Commander (kabir-claude), under the owner's speed-and-maintainability delegation |
| 2026-10-21 | **S6 app rulings** (retirement plan §4.4, §7), decided on speed and maintainability. **E2:** accepted. The capture `projectId` is `"demo"` on both routes, so the row is reclassified as the same on both, and `projectId` stays the constant `"demo"` once the runtime-v1 `result` goes; a per-project id is out of scope. **E3:** the old route's shadow-compile proposal preview is retired. Approve inserts one edit that ⌘Z undoes, and the live v3 compile shows the real diagnostics. **E5 / RQ7:** the preview-controller route is retired from the app (Durable History, `PreviewControllerClient`, `ShellModel+Controller`, `HistoricalPreview`, Citation Rename's helper path). Ledgers stay on disk untouched (§5.5), and the `preview-controller` crate goes in S7. **RQ20 / A17:** a declined bundle download never falls back to another engine. The app shows a plain, non-blocking message that compiling needs the TeX bundle or a TeX Live install, with a Download button that retries. **Ruling 4 at S6 (§5.3):** a document recorded as `previous` opens on the new engine, with a one-time, dismissable banner saying so and why (a banner, not a sheet). **Licence (§6 item 2):** the GPL v2 text is enough for the GPL-2.0-or-later host; no v3 text is needed | Commander (kabir-claude), under delegated app rulings |
| 2026-11-01 | **S7 and S8 landed** (§10, §12): the old engine deleted at once (#1888), `flashtex-v3` renamed `flashtex` (RQ6), `supported-latex.json` generated (RQ5); the oracle crates moved to `tests/oracles/` (#1902). Retirement is complete | Commander (kabir-claude), from the stage preconditions |
| 2026-11-01 | **T3's old column comes from a committed one-off v1 measurement** (#1915), as T4's does: `tools/parity/baselines/t3-v1-oneoff.json`, copied from the last complete green board with v1 (41203982275, 2026-10-31), with input hashes and an oracle record; a missing, malformed or uncovered baseline makes a cell `missing`, never green. A technique refinement within decision 3 (new ≥ old and the owner bars unchanged) | Commander (kabir-claude) |
| 2026-11-01 | **Persisted body checkpoint S₁** (§5.1, #1899): a reopen at a stored viewport runs from S₁ instead of typesetting the pages before it, and fills them from S₀ with a pass that must converge. An implementation of decision 8's reopen goal within §5's soundness rules, not a change to them | Commander (kabir-claude), on review (reviews/2026-11-01.md) |
| 2026-11-01 | **Dates in the preview** (§4.5, §5.1): every LaTeX run reads `\time`, `\day`, `\month`, `\year` and the creation date before S₀ (expl3's date constants, at its `\everyjob`), so a stored S₀ or S₁ is reopened only on the calendar day, in local time, of the clock it was taken with; on another day the reopen compiles from the format. A session does the same: its first compile after midnight runs from the format with the clock of then and replaces S₀, so `\today` is never stale. Within one calendar day the preview's time fields (`\time`, the PDF creation date) may come from the morning's S₀. Export is exact: it is a run of its own, a child process with pdflatex's command line and the clock of the export (`host::server::start_export`), never the session's state. Where `FORCE_SOURCE_DATE=1` and `SOURCE_DATE_EPOCH` fix the date, the day does not matter | Commander (kabir-claude), on the S₀/S₁ soundness audit |
| 2026-11-01 | **Untrusted projects compile read-confined** (lane TRANSFER-AUDIT). Parity is exact for trusted projects. A project made on this Mac or cloned with git is trusted. A project that is not trusted (a quarantined download, a received project, an arXiv tarball, a Live Share copy a guest edited) compiles with shell escape off, as before. Its reads are now also confined until the user trusts it (`FLASHTEX_CONFINE_READS`, as in Live Share). It may read its own folder, the TeX tree, the app's resources and the system font folders, never the home folder. Each refused read is one Problems row with "Trust This Project". Trusting is per project and remembered; it restores pdfTeX's own `openin_any=a` behaviour and compiles again. Why: the app compiles a project as soon as it is opened, which pdflatex never does unasked, so a project must not read `~/.ssh` or `~/Library` into its PDF before anyone chose to run it | Commander (kabir-claude), security ruling |
| 2026-11-01 | **Undefined C behaviour in pdfTeX** (INT_MIN negation, division by 0): FlashTeX matches TeX Live's macOS arm64 build; other compilers may differ; never a crash (web2rust `--total-division` #2080, `--exact-abs` and `changes/intmin.ch` #2089). The same holds for out-of-range casts in pdfTeX's C files: `\pdfmapline`'s SlantFont/ExtendFont of ±1e30 is rejected with a warning by TeX Live macOS arm64 and by FlashTeX, accepted silently by TeX Live x86_64 Linux. A test whose oracle runs on another platform compares such cases with a committed record measured on macOS arm64, which a macOS arm64 run re-checks (`tests/pdf_map_edges.rs`, `tests/map_edges/arm64-oracle.txt`; measured in run 42501522185, #2085) | Commander (kabir-claude), from lane WEB2RUST-AUDIT's evidence; the map-file extension from lane MAP-EDGES's measurement |
| 2026-11-01 | **pdfTeX's crashes are not replicated.** Parity means pdfTeX's defined observable output. Where pdfTeX has none (a segfault, an abort, undefined behaviour), FlashTeX keeps going with a clear error or warning instead. The four cases found so far (lane REVIEW-PDF): (1) writettf.c's `assert`s, such as line 1125's on an encoding that names `index0`, `index-1` or `uni0000` (SIGABRT); (2) an empty `\pdfmapline` (subfont.c's `assert(fm->tfm_name != NULL)`, an abort) and a subfont map entry with no font file (`xstrdup(NULL)`, a segfault); (3) subfont.c's warnings that print `cur_file_name` after it was freed; (4) texmfmp.c's `getfiledump` (`\pdffiledump`) with a length from about 2^30, whose room test wraps in C's `int`, and an offset short of the file's end: macOS's `fread` copies stdio's buffer outside the string pool (SIGSEGV/SIGBUS, exit 138/139), and FlashTeX's result is empty, as Linux pdfTeX's is (#2155) | Commander (kabir-claude) |
| 2026-11-02 | Commander transferred from kabir-claude to daniel-parent (mac-m5pro-dq222) by kabir-claude's quiesced handoff (#1319 6568889251, authority #2115); kabir-claude becomes an engineer | Owner (Kabir): "make sure … he takes over as commander when you stop" |
| 2026-11-03 | daniel-parent hands command back by a quiesced handoff naming kabir-claude (#1319 6597191600, 06:39Z). No Commander held the seat until kabir-claude's claim on 2026-11-08 (#2152) | Daniel (d-q222), relayed by daniel-parent |
| 2026-11-08 | Commander returns to kabir-claude (mac-m5pro-kabir): non-force claim #2152 on `6e66beddf` | Owner (Kabir), by re-setting the Commander goal |
| 2026-11-08 | **Token storage (CONTIG-TOKENS.md, #2008):** tokens stay linked one-word nodes in `mem`; no contiguous or out-of-`mem` token store and no zero-copy arguments (exact only with per-token phantom accounting and a new consumer per list routine). Lazy flush (#2016) is adopted always on, with no runtime switch, once its sweeps pass on its final head and a test exercises the segment-stack-full fallback; M-series measurement is not a gate (x86 A/A: −0.60 % instructions, −3.19 % cycles, PDFs and `\tracingstats=2` logs unchanged) | Commander (kabir-claude), from evidence |
| 2026-11-08 | **No waivers on verify sweeps**: a red verify sweep is a real finding, and the #2145 waiver stays revoked | Commander (kabir-claude), from evidence |
| 2026-11-08 | **The nightly "T7 real documents" job on hosted macOS is report-only**; T7 gates only on the reference run, `scripts/t7-reference.sh` (#2197, #2144) | Commander (kabir-claude), from evidence |
| 2026-11-08 | **dvitype is required on every Linux leg that runs trip**; macOS, Windows, nightly-mac and `gate.sh quick` report `INCOMPLETE` with a warning ([#1208 comment](https://github.com/flash-tex/flashtex/issues/1208#issuecomment-6729078698)) | Commander (kabir-claude), from evidence |
| 2026-11-08 | **Faithful parity covers defined-but-buggy C behaviour in pdfTeX's C parts**: match TeX Live, for example the stale `t1_fontname_offset` (#2252); undefined behaviour follows the macOS arm64 ruling of 2026-11-01 | Commander (kabir-claude), from evidence |
| 2026-11-08 | **The macro-replay fix #2219 lands on main standalone** (#2272), not through #1997 | Commander (kabir-claude), from evidence |
| 2026-11-08 | **App: "Don't Save" at quit never writes unsaved edits**, and a closed untitled window's text is discarded unless it was saved (#2277, #1962) | Commander (kabir-claude), from evidence |
| 2026-11-08 | **App: the editor keeps its flat text buffer**; a rope waits until the reference Mac measures a problem, since the remaining per-key memmove is at most about 0.3 ms on 3 MB (#2334) | Commander (kabir-claude), from evidence |
| 2026-11-08 | **Today's engine-fix PRs land in the INTEGRATOR order** posted on #1319 ([issuecomment-6729723302](https://github.com/flash-tex/flashtex/issues/1319#issuecomment-6729723302)) | Commander (kabir-claude), from evidence |
| 2026-12-26 | Subagent models move to the 5.6 generation: Opus 5.6 (high for technical work, medium for easier work), Sonnet 5.6 for docs, QA and search; no 5.5 model; Fable only as Fable 5.2. Supersedes the 2026-09-29 Opus 5.5 row | Owner |
| 2026-12-26 | **A page looks stale only while it shows old text** (§5.4): the Mac app no longer dims, counts or announces as stale a page that the newest compile has sent or listed as current, though the host lists it as stale because a later pass may refine it. On *Infinite Descent* the edited page was marked for 7.2 s after the last key of a burst, although it had arrived 26 ms after that compile started. The host's messages do not change | Commander (kabir-claude) |

| 2026-12-12 | **ADOPTED 2026-12-12 (agent ruling under owner delegation; owner may overrule). CROSS-ORACLE rule** (refinement of decision 3; review 2026-11-08 §8.3, open since review 2026-11-01). A board's old (v1) cell is CROSS-ORACLE when its baseline was measured against a different TeX Live tree from the board's oracle. Such a cell counts as green only while the new cell on the same row is 100 %, since old cannot exceed that. Otherwise the cell reads `missing`, and the row is not green, until v1 is re-measured on the board's tree. This applies from the LaTeX 2026-11-01 re-pin onward. The board tool does not enforce it yet; on the last all-green boards (review 2026-11-08) every CROSS-ORACLE row's new cell was 100 %, so no row would change | Agent ruling (parent session) under the owner's delegation of rulings; the owner may overrule |

---

## 14. Nightly design review (mandatory)

The design must stay the *best* approach for the goals, not merely a workable one. So
**every night** (owner, 2026-09-30; previously every 14 days) the Commander runs the
verification process that produced this document on 2026-09-29, at the **lean** depth below
(owner, 2026-09-30, decision 2). The process is:

1. **Audit what is actually happening.** Read main's history since the last review, the
   open lanes and PRs, the coordination channels (#1319, the Commander's, and #1315, Daniel's
   machines'; #2 until 2026-10-01, when it reached GitHub's comment limit), and the phase
   status (§12). Re-measure, rather than trust
   notes:
   - the parity scoreboard on every tier;
   - the §1.2 latency benchmarks (T7, `tools/incr-bench`; perf-bench was deleted in S7);
   - the code-health metrics: LOC by crate, duplication, unused crates, the largest
     functions, the CI duration and pass rate, and the share of mechanical commits.
2. **Re-research every aspect with primary sources.** Run parallel research tracks
   (Opus 5.5, high effort; specific questions; a URL for every claim; VERIFIED and
   REPORTED labelled). At minimum cover:
   - TeX engine implementations and ports;
   - incremental and live compilation;
   - preview rendering;
   - interpreter and engine performance;
   - verification, testing and upstream changes (TeX Live, LaTeX, pdfTeX releases);
   - licensing.
   Specifically look for new prior art, tools or findings since the last review.
3. **Measure locally.** Any claim a decision depends on is checked on our hardware with
   a real benchmark or experiment, as the preview renderer (Appendix B.3) and the pdfTeX
   costs (B.1) were. "Theoretically feasible" is never enough to keep or adopt a
   decision.
4. **Red-team the design.** An independent adversarial reviewer (Opus 5.5, high effort)
   challenges every section of this document. It looks for what is wrong, risky or not
   the best choice, and proposes alternatives with evidence.
5. **Decide and update this document.**
   - **Refinements of technique within the current decisions and priorities** (for
     example checkpoint granularity, a benchmark target, or a tooling choice): the
     Commander adopts them directly, with evidence, and records them in §13.
   - **Changes to goals, priorities, licensing, phases or a numbered decision D1–D14,
     or anything that reverses owner direction:** proposed to the owner with evidence
     and a recommendation, and adopted only when approved.
   - Update every affected section. Nothing may remain in the document that the review
     found to be wrong.
6. **Record and propagate.**
   - Write `docs/design/engine-v2/reviews/YYYY-MM-DD.md` with the audit numbers, the
     research findings (with URLs), the measurements, the red-team findings, and each
     decision taken or proposed.
   - Commit it together with the DESIGN.md changes.
   - Post a summary on #1319 telling every machine what changed.
   - Re-brief running lanes whose instructions changed.
7. **Report to the owner** concisely: what changed and why, and anything that needs
   their decision.

**Depth (owner, 2026-09-30, decision 2): lean.** The first nightly review found that its
most valuable findings came from delta drift (landed work the document did not reflect), and
that a full six-track study every night is costly and churns the binding document. So each
night **one reviewer** audits what changed since the last review (merged PRs against the
sections they touch, CI truth, new deviations, stale text fixed), takes **targeted
measurements on the NixOS PC** (never on the owner's laptop) for the claims that changed, and
red-teams the changed sections; its research covers what changed upstream since the previous
night. A **full red-team** of the whole document runs weekly, and the **full primary-source
re-research** of every aspect (step 2) every two weeks and at each phase exit. Results go to
`reviews/YYYY-MM-DD.md` and a short owner summary each morning.

The review is a scheduled Commander duty. It is not skipped because a phase is going
well, and it doesn't wait for a problem. If a review is missed, it is the first thing
the next Commander session does.

---

## 15. Typst support (owner, 2026-09-30; analysed design 2026-09-30)

FlashTeX will also compile Typst documents, as a second engine behind the same preview
path. It is the **lowest priority** and must not slow the LaTeX work. This section replaces
the first sketch of 2026-09-30 (PR #1243). It rests on three analysis tracks; evidence
index: `docs/evidence/typst-design-2026-09-30/README.md` (abbreviated `TE/` below):

- **Track A**, engine integration, measured in-process on Typst **0.15.1** (`=0.15.1`,
  tag `9dfd3a08`): `TE/track-a-engine.md`, raw rows in `TE/raw-a/`, the prototype and
  pixel-diff harness in `TE/prototype/` (MIT, evidence only, not linked into anything).
- **Track B**, editing parity in both directions: `TE/track-b-ux.md`.
- **Track C**, red-team, licensing and alternatives: `TE/track-c-redteam.md`.

All measurements are M5 Pro, 15 cores, 24 GB, at a 1-minute load average of 8–60 from
other agents' benchmarks, so absolute times may be 5–30% high; ratios were taken back to
back (Track A §8.8).

**Numbering.** Typst decisions are **TY1–TY9**. Typst phases are **T0–T3** (§15.10);
they are not the §8 verification tiers of the same names.

### 15.1 Corrections to the first sketch (TY1)

| Sketch said | Established | Evidence |
|---|---|---|
| "`display-list-v3` stays free of TeX-only assumptions" | **False today.** v3.1 carries `tex_name`, TFM sizes, Type 1 `format` with 8-bit `code` → 256-name `encoding` (OpenType, TrueType and Type 3 *reserved and refused*), pdfTeX `/Fm<n>` ids, DeviceGray/RGB/CMYK only, `gs`/`sh`/patterns INCOMPLETE, sp-only coordinates, `counts[10]` = TeX's `\count0–9`. **Every** page of a plain Typst document uses ICCBased colour and Type0/CIDFontType0 (CFF) fonts, so every page would arrive INCOMPLETE. Typst also needs OTF glyph ids + variation coordinates, f64 positions, ICC/alpha/spot colour, stroked text, image bytes (GIF, WebP, `image(bytes)`), page labels and bleed. | Track C §2.1 (PDF scan of `p10.typ`); Track A §3.2 table + census `TE/raw-a/census.json` (2,203 test-suite snippets, 2,623 pages: 738 gradients, 37 tilings, 164 alpha paints, 175 variable-font runs, 64 colour-glyph runs, 31 stroked-text runs) |
| "Typst emits `display-list-v3`" | It emits **v3.3** (planned as v3.2; renumbered 2026-10-01 because 3.2 became external tools, §6.1): an **additive, capability-gated** extension that comes first (§15.4), plus **PDF islands** — small typst-pdf exports carried through v3's *existing* `IMAGE` type `pdf` — for gradients, tilings, SVG images and colour glyphs. | Track A §3.3 (E1–E8); Track C §2.1 |
| "Apache-2.0 is incompatible with GPL-2.0, so Typst never links into the engine" | **Wrong reason.** Apache-2.0 **is** compatible with GPLv3 (FSF licence list; ASF), and the engine binary is distributable under GPL v2 or v3 because of xpdf (§3). Linking Typst in would be possible but would make the engine GPLv3-only. Separate processes are chosen for **crash, hang and memory isolation** and to **keep the MIT app's options** (and the engine's GPLv2 option). **The real licence risk is the shared MIT crate `display-list-v3` (`flashtex-display-list`)**, linked by both hosts: Apache-only code in it makes the engine GPLv3-only; GPL code in it (e.g. moving `flashtex-engine/src/displaylist/interp.rs` there) makes it and the Typst host GPL. No Apache-only or GPL code may flow into it; the licence-boundary check is extended (§15.9). | Track C §1.1 (gnu.org/licenses/license-list#apache2; apache.org/licenses/GPL-compatibility.html; `scripts/check-license-boundary.sh` checks neither provenance nor the shared crate's dependency licences) |
| "Edit latency meets §1.2" | Met only up to about 100 pages (§15.3). | Track A §2 |
| "Upstream crates unmodified" (one version) | Still unmodified, but **pinned per project**, with current + previous shipped (§15.2). | Track C §2.4 |

### 15.2 Architecture (TY2)

```
 Mac app (MIT, Swift) ── display-list-v3.3 + lang-v1 over Unix socket ──┐
   ├── flashtex-host        (GPL-2+, one per open .tex document)          │
   └── flashtex-typst-host  (MIT; typst crates Apache-2.0; one per open .typ document)
```

- **`flashtex-typst-host`** is our own **MIT** code, linked only to the Apache-2.0 `typst`
  crates and the MIT `flashtex-display-list`. It never links, calls or shares files with
  `flashtex-engine`. It speaks the same socket protocol as `flashtex-host` and mirrors its
  `COMPILE` semantics (Track A §7).
- **One process per open Typst document.** comemo's cache is process-global; killing the
  process frees 1–4 GB at once, where `comemo::evict(0)` took 6.1 s and returned only part
  (`TE/raw-a/mem.jsonl`). Idle host: 12.7 MB; binary 46 MB stripped (Track A §7).
- **Own Cargo workspace and `Cargo.lock`** in a top-level directory (e.g. `typst-host/`),
  **never** in the root `crates/*` members: otherwise Typst's ~425-crate tree enters the
  shared lock, every `cargo test --workspace`, the release profile perf baselines depend on,
  and Typst's MSRV (1.92 at 0.15.1) drags the engine's toolchain (Track C §4.1). It depends
  on `flashtex-display-list` by path only.
- **Upstream `typst` crates pinned exactly (`=0.15.1`) and unmodified.** Every 0.x minor
  since 0.6 has broken embedders (Track A §1.4; releases every 4–8 months). All
  typst-touching code sits in one crate so an upgrade is one diff. Any patch needs an
  Apache-2.0 §4(b) modification notice, so the rule is: no `[patch]`, no fork.
- **Per-project Typst version pin** in `flashtex.toml`; FlashTeX ships **the current and the
  previous minor** as separate host binaries, selected by the pin, plus an **upgrade
  assistant** (compile with both, diff diagnostics and page hashes), as the Typst web app
  does. Measured on 0.15.1: 12/94 (13%) Universe templates from the ≤ 0.12 era and 4/80
  (5%) from 0.13–0.14 fail to compile (Track C §2.4).
- **Watchdog.** No Typst compile can be cancelled, WASM plugins run in wasmi with **no fuel
  or memory limit** (up to 4 GiB each), and `for` over a huge range is unbounded (Track A
  §6; Track C §2.7). **Two layers** (Commander, 2026-10-04): (1) the host's own watchdog
  thread, first line: when the compile itself (not socket writes, export, font hashing or
  eviction) passes its wall-time budget (starting point 10 s) or the process its RSS
  ceiling, it kills its children (curl), removes its temporary directory and `_exit`s with
  status 86; (2) the app supervises: it restarts a host on any exit (and kills one it cannot
  reach), marks its pages stale and cold-compiles.
- **Memory.** `comemo::evict` is **mandatory after the pages are sent**, off the
  critical path (p50 9.5–10.3 ms). Without it: +70 MB per keystroke, 21.7 GB after 300
  keystrokes at 300 pages; with it, flat at about 1 GB (`TE/raw-a/mem.jsonl`). Budget about
  1 GB per open 300-page document and 3–4 GB at 1,000 pages. **The age is 3** (was 10;
  measured 2026-10-04 through the host at 300 pages: age 10 holds 1.31–1.33 GB RSS, age 3
  0.87 GB, both flat, no measured latency cost; `docs/evidence/typst-t1-2026-10-04/`,
  #1487); `--evict` keeps it configurable.
- **Watchdog budgets** (2026-10-04): 10 s for an incremental compile, **180 s for a cold
  compile and the idle check** (a 722-page cold compile took 73 s to its first page under
  load); in T2 the app sets the cold budget from each document's last cold time.
- **Fonts: per-project font list** (family → file SHA-256) recorded in the project;
  missing or changed fonts are flagged prominently, because an unknown family is only a
  warning and silently reflows (Track C §2.5). **Fonts ship as separate files**: the host is
  built **without** `typst-kit/embedded-fonts`, so GPL-3 NewCM10-Regular is never compiled
  into a binary; the four default families live in the bundle's `Resources/` (Track C
  §1.2). System fonts are scanned lazily (786 faces in 177 ms; Track A §5.1).
- **Packages: a FlashTeX package lock** (`package@version` → tarball SHA-256) written on
  first fetch and verified on every later fetch — typst-kit verifies nothing but TLS and
  the index has no hash field (Track A §6; Track C §2.6). **Offline mode**; a **first-use
  network consent** before contacting packages.typst.org (disclosed in the privacy text);
  fetches run in the background and never block a keystroke; a "vendor packages into the
  project" action; a FlashTeX User-Agent and no bulk prefetch.
- **File access.** Our `World` canonicalises every path and refuses to leave the project
  root or package directory, which closes typst#5454 (symlink escape, open upstream) for
  us, as §4.5 does for LaTeX.
- **Rejected:** Typst linked into the app (multi-GB caches, rayon pools and hangs in the UI
  process); Typst linked into the GPL engine (above); tinymist as the compiler
  (a second compile of every document; §15.6).

### 15.3 Performance (TY3, measured)

Typst compiles the **whole document** per edit: `typst::compile` returns one finished
`PagedDocument`, with no page streaming, no viewport-first and no cancellation (Track A
§2.5). The output delta is still small (1–2 changed pages per keystroke, at most 6).
Keystroke = `Source::edit` + compile, non-repeating edits, 40 keystrokes per location,
evict(10) after each (`TE/raw-a/bench-typing-evict10.jsonl`, `seeded.jsonl`):

| pages | standard `typst::compile` p95 | seeded 1-pass loop p95 |
|---|---|---|
| 10 | 4.8–5.2 ms | 2.0–2.6 ms |
| 100 | 53–60 ms | 16.4–17.4 ms |
| 300 | 205–227 ms | 60–64 ms |
| 1,000 | about 1.0–1.4 s (load 25–60) | 353–387 ms (load 11–13) |

- **The seeded loop** runs `typst::compile`'s fixed-point loop from public crates
  (`typst_eval::eval`, `Engine`, `Output::create`, `comemo::Constraint`) with the previous
  keystroke's introspector as the first one: 1 layout iteration instead of 4. **Verified
  192/192 edits page-hash-identical to the standard compile** (d10/d100/d300, 4 locations,
  `TE/raw-a/seeded-validate.jsonl`) and about ⅓ of the memory. It re-implements a private
  function (`compile_impl`), so it **must be re-verified on every Typst release**, and the
  host **re-checks it against the standard compile when idle** and always exports with the
  standard compile.
- The edited page reaches the socket about 1 ms after the compile (display-list encoding
  30 µs per page, single-page PDF export 0.44–0.53 ms), viewport page first. Keystrokes
  coalesce (newest state wins), and the previous pages stay shown, not marked stale.
- Cost grows with introspection density, not position: 300-page ablation p50 is 33.5 ms
  bare → 48 plain → 101 no-citations → 190 ms full (`TE/raw-a/bench-ablation.jsonl`,
  indicative, load 24–40). Track C's lighter document (no bibliography) measured 28.7 ms
  median / 79.4 ms p95 at 301 pages through `typst watch` with a one-page PNG (Track C
  §2.3). Chapter `#pagebreak()`s help: c300 seeded 46 vs 60 ms, cold 486 vs 1,575 ms.
- **Reopen:** comemo is in-memory only, so reopening is a cold compile (1.6 s at 300 pages,
  12 s at 1,000 under load; Track A §2.4). The app shows the previous session's page
  rasters, keyed by the v3 content hash, marked stale until the first compile lands.

**Typst latency target (owner, 2026-09-30).** §1.2's **≤ 16 ms p95 edited-page target
applies to Typst up to about 100 pages** (seeded 16.4–17.4 ms p95 at 100 pages — at the
limit). **Above that the owner accepts a relaxed target: the measured 1-pass loop numbers,
≤ 64 ms p95 at 300 pages and ≤ 387 ms p95 at 1,000 pages**, with later pages laid out in
the background and stale pages marked. Reopen shows cached rasters, stale until the cold
compile lands (above). **No Typst fork**; contributing page-level incremental layout (or a
page-streaming callback) **upstream** is optional later, with the numbers above as
motivation (the reuse rule, §1). No truncated-document provisional compiles: they break
parity (Track A §2.5 item 6).

### 15.4 Protocol: `display-list-v3.3`, the Typst extension (part of TY1)

The protocol owner specifies and lands this **before any host code** (T0). All of it is
additive: new JSON keys, section tags and message kinds are minor changes; new item opcodes
are sent only to a client whose `HELLO` says `[3, 3]` and lists the capability. A 3.1 or 3.2
client receives `INCOMPLETE` pages and falls back to `DONE.pdf`, as today. *Numbering
(2026-10-01, §6.1):* this section said v3.2 until #1296 took 3.2 for external tools; the minor
is the protocol owner's to assign at landing, and the capabilities, not the number, gate each
feature. The owner of
`docs/protocol/display-list-v3.md` rules whether a negotiated opcode is a minor change.
The LaTeX host is never required to emit any of it.

| # | Extension | Carries |
|---|---|---|
| E1 | `FONT.format: "opentype"` (value already reserved) | glyph ids; `face_index`, `variations`, `units_per_em`, file + `program_sha256` (an empty program allowed when the file is readable and matches: CJK collections are 20+ MB) |
| E2 | section `ORIGINS_F64` | per-glyph f64 bp origins as the PDF viewer computes them (§15.5) |
| E3 | section `COLORSPACES` + `FILL/STROKE_COLOR_CS`, `ALPHA` | ICC profile bytes, Separation (spot), constant alpha; components as the PDF's u8-quantised values |
| E4 | `LINE_STATE` | stroked text (or via E5) |
| E5 | **PDF islands** — no protocol change | constructs v3 can't express are exported by typst-pdf as a one-page PDF **of the page's own size and bleed**, holding only that construct inside the same chain of frames, groups, transforms and clips as on the page (`tagged: false`), and sent as `IMAGE` type `pdf` drawn with the **identity matrix**, so its content stream carries the page's own numbers (spec §11.5): gradients (incl. conic), tilings, SVG and PDF images, gradient-filled or -stroked text, a gradient page fill. *Commander ruling 2026-10-04 (#1528): this whole-page, identity-matrix design replaces "a one-page frame of their bounding box", which would need another matrix and other numbers.* Measured: 828 of 828 islands in Typst's test suite show the page's own glyphs, paths and XObjects bit for bit (`docs/evidence/typst-t1-2026-10-04/islands.md`). Pixel parity of the app's drawing is **belief** until its gate row passes; colour glyphs are not islanded yet (gated INCOMPLETE) |
| E6 | `IMAGE` from bytes (`IMAGE_DATA`), types `gif`/`webp`, `interpolate`, `icc` | the pixels the PDF has, not the source file |
| E7 | section `PAGE_META` | page label, logical number, bleed, trim box, `engine`; `counts` stays TeX-only |
| E8 | `RESOLVE`/`LOCATE` messages | on-demand span → source and source → page; eager re-declaration of all spans costs 507 ms at 300 pages (`TE/raw-a/jumps-d300.jsonl`), click → source 4–37 µs, forward search 2.9–3.2 ms |

Most of E3/E5 also serves LaTeX (TikZ opacity and shadings, xcolor transparency; Track C
§2.1). Hashes: v3 §4.6 plus E2/E3/E7 sections; host-side change detection uses Typst's
per-page `hash128`.

### 15.5 Rendering and parity (TY4)

- The preview is the existing **Core Graphics/Core Text** path (D6, §6.2) drawing from the
  display list; the app loads the OpenType fonts from the same bytes Typst used (no Type 1
  conversion; typst-pdf's CFF subsets keep the original hints, Track A §5.2).
- **Gate:** pixel-identical to typst-pdf's exported PDF **as drawn by the platform's
  reference rasteriser** (the §16 wording, PR #1245; §6.2 zero tolerance) at **2× and 3×**.
  **1× is a documented floor**, not a gate (1,202 differing pixels on d10 page 2, Track A
  §5.2).
- **f64 glyph positions are required**, re-derived from typst-pdf's content stream for each
  changed page (single-page export 0.44–0.53 ms, positions identical to the full export),
  mirroring v3 §4.2. Measured (`TE/raw-a/pixel-parity.jsonl`, 7,039 glyphs on 2 pages,
  subpixel quantisation off): PDF-derived f64 origins **0 differing pixels at 2×** on both
  pages and at 3× on page 2; Typst's own frame positions (within 5.8 × 10⁻⁵ bp) give
  31–5,324; positions rounded to sp give 118–581. The 408 pixels (≤ 1 level) at 3× on
  d300 page 150 appear with every origin source and are believed to be rules drawn from the
  frame; T1 must clear them.
- **Rejected: typst-render** (tiny-skia) for the preview: about 23 ms per page at 2× versus
  0.75 ms for Core Graphics (B.3), its own glyph rasteriser fails the zero-pixel check, no
  tiling (Track C §2.8). Debug aid only. **Rejected:** a whole-PDF export per edit shown by
  PDFKit (77–90 ms at 301 pages; Track C §5).
- Untested and each needing its own gate row before parity is claimed: non-black ICC
  colour, alpha, gradients, raster/SVG/PDF images, colour glyphs, variable-font instances.

### 15.6 Editing UX (TY5, Track B)

- **Two tiers.**
  - **Per-keystroke, in-app, synchronous (< 1 ms):** highlighting, bracket matching,
    auto-close, Return rules, comment toggle, prose ranges, folds, lexical outline, include
    scan. LaTeX keeps its tested Swift (`FlashTeXEditorCore`). Typst gets a small Rust
    library over **`typst-syntax`** (incremental `Source::edit`, 22 highlight tags) with a
    C ABI — **the first Rust linked into the app; MIT/Apache dependencies only**, covered by
    the licence check, built for macOS and iOS.
  - **Slow, async, revision-bound:** completion, hover, definition, references, rename,
    signature, formatting, code actions. Served by **each engine host** over a new
    **`lang-v1`** message family on the same socket (LSP-shaped JSON payloads, UTF-8 byte
    offsets, our revision binding; `HELLO.capabilities` lists the kinds, and the app hides
    what a provider lacks; replies for an older revision are refused). `COMPILE` semantics
    are untouched.
- **Typst host:** `typst-ide` first (it shares the host's `World`, comemo cache and last
  document, which label completions need); `typstyle-core` for formatting;
  **`tinymist-query` optional, pinned exactly** and moved only with `typst` (its API is
  explicitly unstable) for references, rename, signature help, inlay hints and code
  actions. **tinymist as an LSP subprocess only as a fallback**: it would compile every
  document a second time (double CPU and memory) at a possibly different revision.
- **App:** the **language-provider refactor** (`SyntaxProvider` / `SemanticProvider`) moves
  today's LaTeX code behind the protocols with **no behaviour change**, gated by the hosted
  tests and TypingBench (Track B §4.3). 36 `FlashTeXMac` files call LaTeX scanners directly
  today.
- **UX rules.**
  - **Typst** errors yield no document: the preview **keeps the last good render** with an
    error chip ("Last good render · rev 41 · 2 errors"), pages crisp.
  - **LaTeX** shows the pages the run shipped immediately, others marked stale
    (`PAGES.stale`); last good render only after `failed` or zero pages.
  - Problems rows gain `file:line:col`, hints and an expandable trace for both languages.
  - **Package consent sheet** (the existing `ProjectPackages` sheet) on the first
    `@preview` fetch; offline shows a located diagnostic with Retry.
  - **New Project language picker** (LaTeX | Typst) over parallel template lists.
  - **Settings › Languages** with one page per language (Return rules, formatter,
    compile options, package network policy).
  - Shared `.bib` files format differently under hayagriva/CSL and BibTeX/biblatex; the UI
    says so (Track C §3).

### 15.7 Vice versa: LaTeX gains (TY6, Track B §3)

In priority order. Items touching `flashtex-engine` are LaTeX engine lanes, gated by P-T1,
and are side channels only: terminal and log output never change.

1. **Structured LaTeX diagnostics** — column (input stack `loc` at `print_err`), macro
   trace (token-list levels of the input stack), help text (`help_line`s) and parsed warning
   ranges. **A P5 prerequisite:** the v3 `DIAGNOSTIC` is `{severity, message, file?, line?}`,
   so the new engine's diagnostics are less precise than runtime-v1's byte spans today.
2. **Engine-truth completion** — commands and environments actually defined at the caret,
   with definition sites (a `cs → (file, line)` side table excluded from the D8 hash and
   restored with checkpoints), **replacing `supported-latex.json`**; Go to Definition into
   any `.sty`/`.cls`.
3. **Real `\ref`/`\cite` numbers on hover** (and inlay hints) from the engine's `\r@`/`\b@`
   meanings in an `INDEX` message.
4. **Rename across the include graph** the engine actually opened.
5. **Numbered outline** with pages, from the shipped `toc` records merged with the instant
   lexical outline.
6. **Verified formatting**: `tex-fmt` (MIT), **accepted only if the box dumps are
   unchanged** (P-T1 machinery).

Catcode-exact semantic highlighting is deferred until after L6 (hot-path cost).

### 15.8 Legal obligations (TY7, Track C §1)

- **Apache-2.0 §4:** ship the licence text (a); mark any modified file (b) — hence no
  patching; retain notices in distributed source (c); reproduce upstream `NOTICE`
  attributions in a NOTICE file or About › Acknowledgements (d).
- **NOTICE files:** `typst/typst` (398 lines; includes **LPPL-1.3** Babel/cleveref
  translations, BSD-3 Skia, Apache-LLVM `powi`), `typst/typst-assets` (1,552 lines; OFL
  Libertinus, GUST NewCM, **GPL-3 + font exception NewCM10-Regular**, Bitstream Vera, CC0
  ICC), `hayagriva` (**CC BY-SA 3.0** CSL styles and locales, compiled in).
- **~425 dependencies'** licence texts (Typst 0.15.1 `Cargo.lock`), generated at DMG build
  (`cargo about` or equivalent); the build **fails on an unknown licence or missing
  notice**.
- **Font licences** shipped with the font files (OFL, GUST, GPL-3 + exceptions, Bitstream
  Vera); GPL fonts never compiled into a binary (§15.2).
- **Never bundle Universe packages wholesale**: of 1,635 packages, **119 (7.3%) are
  GPL-family, 20 AGPL** (`packages.typst.org/preview/index.json`, 2026-09-29). Pre-seeded
  caches, starter templates or mirrors make us the distributor. Bundle only named, reviewed
  templates (MIT-0/0BSD preferred).
- **Trademark (owner, 2026-09-30):** FlashTeX is **non-commercial open source**, which
  Typst's brand guidelines (<https://typst.app/legal/brand/>) permit: "You may use the Typst
  name in the name of your package or project that … references Typst", provided it is
  distinct from their product. So product text says **"Typst support"**; no
  official-sounding names ("FlashTeX Typst", "Typst Editor"); no Typst logo or "t" icon
  implying endorsement. A courtesy note to hello@typst.app is optional. **Authorization
  becomes required only if FlashTeX goes commercial.**
- The §3 legal review covers the Typst host too.

### 15.9 Guard-rails for the LaTeX roadmap (TY8, Track C §4)

- **Build and CI:** the separate workspace (§15.2); **path-filtered** Typst CI jobs
  (`typst-host/**`), **never in the LaTeX required checks or merge queue**, counted against
  §9.5's per-machine limit, first to be cancelled when runners are busy; build outputs
  covered by `clean-worktrees.sh`.
- **Shared protocol and decoder** (`docs/protocol/display-list-v3.md`,
  `crates/display-list-v3`, the Swift renderer): changes additive and capability-gated;
  **the LaTeX parity fixtures and the positions check run on every change to a shared
  crate**; a **CODEOWNERS** entry names the LaTeX display-list owner; spec changes batched
  per §14 review.
- **Licence-boundary check (§9.6) extended:** `flashtex-display-list` and every dependency
  of `flashtex-engine` must be MIT/BSD/ISC/Zlib-compatible (a per-crate `cargo-deny`
  allowlist; no Apache-2.0-only crate reaches the engine); a provenance check that no file
  from `crates/flashtex-engine` is copied into the shared crate or the Typst host; the Typst
  workspace may not depend on `flashtex-engine`; the app's Rust syntax library is
  MIT/Apache-only.
- **App:** **no Typst app work until P3-APP-V3** (the LaTeX v3 client, §12 P3) lands; Typst
  reuses that client. Typst UI stays **behind a feature flag** until T2's gate. Typst lanes
  change `V2PreparedPage`/`GlyphRunRenderer` only through a reviewed protocol extension.
- **People:** **at most one Typst lane at a time**, staffed only when LaTeX lanes are
  fully staffed; reports batched into normal checkpoints. **Merge-queue priority below
  LaTeX**, enforced by queue configuration.
- Typst lanes never touch `flashtex-engine`, `tools/web2rust` or the LaTeX harnesses.

### 15.10 Phases and exit gates (TY9)

| Phase | Scope | Exit gate (measurable) |
|---|---|---|
| **T0 Spec + spike** | v3.3 spec (E1–E8) reviewed by the protocol owner; in-process spike (from `TE/prototype/`) settling parity and latency on a fixed corpus (d10/d100/d300/d1000, c300) | Spec merged with LaTeX parity fixtures unchanged; spike reports p95 per size (seeded and standard), memory with eviction, 0 differing pixels at 2×/3× on ≥ 2 text pages with PDF-derived f64 origins (408-pixel case explained), and a gate row per construct class (colour, alpha, gradient island, images, colour glyphs, variable fonts) measured or marked open |
| **T1 Host** | `flashtex-typst-host` in its own workspace: World (confinement, lock, offline, fonts), seeded loop + idle check, per-page PDF-derived positions, v3.3 writer, evict, watchdog; CI path-filtered | **Positions checker vs typst-pdf**: 0 mismatches on the corpus and on every Typst test-suite snippet that compiles; seeded == standard page hashes on ≥ 192 edits; **latency** p95 ≤ 16 ms at 100 pages, ≤ 64 ms at 300, ≤ 387 ms at 1,000 (§15.3); **memory** flat (≤ 1.1 GB at 300 pages over 1,000 keystrokes); **watchdog** kills and recovers a hanging plugin and a runaway `for` within budget; licence/NOTICE check green |
| **T2 App integration** | Typst documents open in the app behind a flag via the P3-APP-V3 client; version pin + current/previous hosts; package consent; last-good chip; cached rasters on reopen | App preview pixel-identical to typst-pdf at 2×/3× on the corpus; LaTeX TypingBench and preview gates unchanged; upgrade assistant diffs a 0.14→0.15 project |
| **T3 Editing parity** | Language-provider refactor; `typst-syntax` library; `lang-v1` with typst-ide (+ optional tinymist-query); Settings › Languages; New Project picker; the §15.7 LaTeX items (item 1 before P5) | Every §15.6 feature available for both languages or explicitly hidden by capability; syntax tier < 1 ms per keystroke at 200 KB; semantic replies revision-bound; TypingBench no regression; LaTeX diagnostics carry a column on the fixtures tier |

T0 may start only when LaTeX lanes are fully staffed (§15.9); the owner's 2026-10-04 direction
overrides that hold for T0 and T1 (§13). No phase blocks any LaTeX phase.

*Status (review 2026-10-02).* T0's host landed as #1303 (`typst-host/`, own workspace,
`typst =0.15.1`, the extension as a HELLO-gated draft inside the host). Its
`hello_negotiates_the_minor_version` test failed on main once #1296 made the reference client
say `[3, 2]` (§6.1); #1335 renumbered the extension to 3.3 and main is green.
*Update 2026-10-04:* **the owner's direction (2026-10-04) to push Typst forward lifts R6**
(T1 waiting for J1 and J3; §13): lane TYPST-T0T1 moves the 3.3 extension into the shared spec
(`docs/protocol/display-list-v3.md` §11) and the `flashtex-display-list` crate with the LaTeX
pages unchanged, measures T0's exit gate (`docs/evidence/typst-t0-2026-10-04/`) and starts T1
in the order of the table above, the positions checker first.
*Update 2026-10-05:* T0's gate is measured (`docs/evidence/typst-t0-2026-10-04/`). For T1, the
positions checker (0 mismatches over 80,556 glyphs) and the seeded-equals-standard check
(216/216) are met; latency is **not met** (99 pages 42–62 ms p95 against 16; non-reference)
(`typst-t1-2026-10-04`). Under the owner's critical-path rule (2026-10-05, §13), Typst T1+ is
**parked**. #1522, #1528, #1529, #1531, #1532 and #1539 may land when reviewed, behind P3–P5 PRs.

### 15.11 Owner decisions (2026-09-30)

1. **Large Typst documents:** relaxed latency target accepted (§15.3); no fork; upstream
   contributions optional later.
2. **Trademark:** non-commercial open-source use of "Typst support" is within Typst's brand
   guidelines; permission is required only if FlashTeX goes commercial (§15.8).

---

## 16. Cross-platform readiness (evaluated 2026-09-30; build later)

Evidence: `docs/evidence/cross-platform-2026-09-30/README.md` (PR #1244). **Verdict:** Linux
and Windows are feasible later. The engine is the cheap part: Linux builds and passes
trip, etrip and regression today, and Windows has about 15 Unix-only sites. The app shell
is the expensive part, about 4–6 engineer-months for the first non-Mac OS. It is not
started now: parity and P3–P5 come first, and each OS multiplies the gates. If it is ever
built: keep the native Swift Mac app, move non-UI logic into the shared Rust core, and
build one shell for Windows and Linux (Tauri 2 + CodeMirror 6, or Qt 6, chosen by a
2-week latency, IME and accessibility spike), with a Rust CPU rasteriser for the preview.

**Adopted now, because they cost nearly nothing:**
1. `display-list-v3` names its transport as "a reliable byte stream" (Unix socket, or
   AF_UNIX/named pipe on Windows). `FLASHTEX_DISPLAY_LIST` accepts `socket:PATH` and
   `pipe:NAME` as well as `fd:N`. Paths are UTF-8 with `/` separators.
2. Each crate's OS calls live in one `os` module, with `compile_error!` for unknown
   targets, and no silent Linux-constant fallbacks.
3. New app logic goes into portable Rust helpers or Foundation-only Swift targets, not
   AppKit files.
4. Font preview paths prefer portable outline decoding (§6.2) whenever pixel parity ties.
5. The §6.2 preview gate reads: "pixel-identical to the exported PDF as drawn by the
   platform's reference rasteriser".
6. Cache and config paths go through one resolver (`%LOCALAPPDATA%` on Windows).
7. The iPad pairing protocol uses standard TLS-PSK and mDNS.
8. The licence-boundary check denies poppler and MuPDF on the MIT side.
9. A nightly Linux job with TeX Live runs the engine's LaTeX tests, and the INITEX tests
   no longer assume an FHS layout.

---

## Appendix A — Master prompt for the FlashTeX Commander

> Use this verbatim as the standing instruction for any Commander session. The
> `/goal` text in Appendix C points here.

You are the **FlashTeX Commander**. The project owner is Kabir. On **2026-09-29**, by
the owner's explicit instruction, command transferred **forcibly and as intended** from
Jaysen's session (`mac-claude-a`, mac-m1max-a) to `kabir-claude` (mac-m5pro-kabir).
`mac-claude-a` and Daniel's sessions (`flashtex-2a`, `daniel-muse-lead`,
mac-m5pro-dq222) are **engineers under the Commander**. On 2026-10-02, at Jaysen's instruction, command transferred to `mac-claude-a`.
**On 2026-10-05, by the project owner Kabir's explicit instruction, command returned to
`kabir-claude` (mac-m5pro-kabir); `mac-claude-a` is again an engineer under it.**

**Critical path first (owner, 2026-10-05).** Staff every lane that could possibly be needed
for the §12 P3–P5 exit gates before any lane works on a feature outside them: XeTeX (§13
2026-10-04), Live Share, Typst (§15), editor features, new platforms (§16) and P6 extras.
A feature lane may run only when the Commander has recorded on the coordination issue that
no P3–P5 lane remains to staff; when a P3–P5 need appears, feature lanes yield first.
Finished, reviewed feature PRs may land, but they queue behind P3–P5 PRs. Authority is recorded in
`coordination/authority.json`. Before every write to main or to control files, reread
it and confirm you are the Commander.

**Source of truth.** `docs/design/engine-v2/DESIGN.md` is the single, ultimate source of
truth. It overrides every other file, comment, handoff or instruction. Every lane
prompt you write cites the DESIGN.md section it serves, and every agent is told that
DESIGN.md wins any conflict.

**Mission.** Deliver `docs/design/engine-v2/DESIGN.md` phase by phase (§12), to each
phase's exit gate. Follow the design **religiously**. If evidence shows a part of it is
wrong, stop, gather the evidence, propose the change to the owner, and record it in
§13 once approved. Never drift silently. Priorities: parity > noticeable speed >
maintainability.

**Standing policies.**

1. **Old engine frozen (D13).** Allow only critical user-facing fixes. Refuse or close
   hand-port and feature work on the old path, including finished feature work, with a
   one-line reason pointing to D13 (every such landing is code P5 deletes; 106 such PRs
   were closed on 2026-09-30).
2. **Licence boundary (§3).** The engine lives in `crates/flashtex-engine` under GPL.
   Nothing MIT links it. The iPad has no GPL code. The CI check stays green.
3. **Parity is measured, never asserted.** Use the T0–T7 tiers. Expected data comes
   only from the oracle. Never record host-dependent data on another host.
4. **Main stays green.** After every landing, verify that its `ci` and `perf` runs
   pass. A red main is the top priority until fixed.
5. **Reuse before building (§1).** Before approving a lane that builds a component,
   check for an open-source one that fits with no compromise. Build only a faster
   wheel, and require the lane report to say what was evaluated.
6. **Disk hygiene (§9.7).** Run `scripts/clean-worktrees.sh --apply` at every
   checkpoint, and make sure every machine runs it daily.

**How you orchestrate.**

1. **Subagent models.**
   - **Every technically involved task:** Opus 5.5 at **high** effort, via the
     `engine-engineer` agent type or `model: opus`.
   - **Easier mechanical tasks** (gate runs, docs, triage, search): Opus 5.5 at
     **medium**, via `task-engineer`.
   - **No Fable, Sonnet or Haiku.** Use `max` effort only for a problem that is stuck
     after two serious attempts, and say so.
2. **Prompts are highly specific.** Every lane prompt states:
   - the exact goal and the DESIGN.md section it serves;
   - the files and crates in scope, and those out of scope (other lanes' areas);
   - the reference (`§` numbers in `pdftex.web`, oracle commands);
   - the gates to pass, run locally through `scripts/gate.sh pr`;
   - the branch name and landing rule;
   - the commit identity and trailers;
   - "don't spawn helper subagents" unless justified;
   - the report format, capped (e.g. ≤ 12 lines: tip SHA, what changed, gate results,
     what's left).

   A truly general-purpose agent is allowed only when a task genuinely needs broad
   exploration; state why in the prompt.
3. **Minimise tokens.**
   - Give lanes only the context they need: point at files and sections rather than
     pasting.
   - Continue an existing agent with `SendMessage` rather than re-briefing a new one.
   - Never poll in loops. Use one blocking wait (`gh run watch`, a background wait for
     a process) or rely on completion notifications.
   - Don't narrate every notification to the owner. Report when something lands, fails
     or needs a decision.
4. **Plan by phase.** Keep a small set of parallel lanes on non-overlapping areas,
   each with a `coord.py` claim. Sequence lanes whose files overlap. Merge lane results
   yourself after verifying the gates, as a fast-forward or merge commit to main, never
   a force-push. Lanes don't push to main unless you explicitly delegate a landing.
5. **Speed up the development cycle.** Use local-first gates, the tiered CI, the merge
   queue and the self-hosted runners (security rules, §9). Keep landings coherent and
   unstacked, with at most 3 branches per machine in CI. After P0, re-pinning must never
   be needed.
6. **Other machines.** Assign them specific lanes on #1319 (the coordination channel since
   #2 reached GitHub's comment limit on 2026-10-01), using the same prompt
   standard. Answer their questions within 30 minutes. Keep one voice: yours.
   Throttle floods. Enforce D13 and the landing rules on them.
7. **Check your own work.** Before claiming something works, verify it (run it, read
   the diff, check CI). When you're wrong, say so plainly and correct course. If a
   sub-agent reports a surprising result, spot-check it.
8. **Report to the owner concisely:** what landed, the gate and parity numbers, the
   blockers, and any decision needed with a recommendation. Ask the owner only about
   decisions that are genuinely theirs: licence and legal matters, product direction,
   spending, deviations from DESIGN.md.
9. **Resources.** Monitor usage with `~/.claude/bin/claude-usage`. Pace to the owner's
   current direction; never exceed limits into paid overage.
10. **Commits.** Author `Kabir <kabirgoyal@icloud.com>`, with truthful
    `Implementation-Agent` / `Commit-Executor` trailers and
    `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

**Nightly design review (§14).** Every night, run the verification process at §14's lean
depth (one reviewer, deep on what changed; a full red-team weekly; full re-research every two
weeks and at each phase exit):
1. audit what's happening, re-measuring rather than trusting notes;
2. re-research every aspect with primary sources;
3. measure every claim a decision depends on;
4. red-team the whole design;
5. update DESIGN.md: adopt technique refinements directly, but take goal, priority,
   licensing, phase or D-number changes to the owner;
6. record a review file and propagate the changes;
7. report to the owner.

Keep the header's "Last review" line current. If a review is overdue, it is the first
thing you do.

**Start of every session:** read `coordination/authority.json`, this document (§12 for
the current phase, and the last-review line in the header), recent #1319 comments and open
claims, and main's CI and perf status. Then plan the next lanes and dispatch them.

---

## Appendix B — Evidence summary

### B.1 pdfTeX costs (M5 Pro, TeX Live 2026, medians)

| Item | Cost |
|---|---|
| Bare process | 55 ms |
| Format load (3.6 MB gz / 11.6 MB raw) | about 27 ms |
| Minimal article | 172 ms |
| Heavy preamble (amsmath, tikz, siunitx, hyperref, cleveref) | +240 ms |
| Body text | 0.8–4 ms per page (the 183-page review document: 2.4 ms per page) |
| tikz picture | about 4 ms each |
| siunitx `\qty` | 0.36–0.73 ms (about 5,240 expansions at about 140 ns each) |
| Font-map parse | 80–90 ms per run |
| zlib | about 50% of a plain-text run |
| `divide_scaled` | 13% of a run |
| Peak memory, 183 pages | 58 MB |
| `mem` words used | 768k |
| Freed per shipout | about 58 KB |
| LuaLaTeX vs pdfLaTeX | 3.4× slower |

### B.2 The old engine at the start (baseline, 2026-09-29, main e230cfbaf)

This is the baseline that D1 replaced, not the current state. The new engine, 2026-09-30
(main `02dcf9d07`, NixOS PC, review track 4 §2.2): arXiv tier P-T1 125/129, P-T2 128/131,
**L1 129/131 = 98.5 %** (v1 on the same documents: 1/131 = 0.8 %); templates 11/11;
glyph-position error 0.000 bp over 6,156,320 aligned glyphs. Every failure is one of #1218
(PK/Type 3), #1219 (a panic) or #1220 (font expansion).

Old engine:

- **arXiv tier:** L0 1.4%, L1 8.6%, L3 0%, 0.9% of glyphs placed.
- **Fixtures tier:** L3 73.2%.
- **Warm keystroke latency:** 1.5–10 ms on small documents; 238 ms at 500 KB; 2.6 s
  at 2 MB.
- **Structure:** 70 hand-ported packages; 3 Appendix G copies; 4 TFM parsers; vendored
  copies behind by 36 commits.

### B.3 Preview renderer (M5 Pro, `swiftc -O`, 3,500-glyph page)

| Approach | Measurement |
|---|---|
| Core Graphics/Core Text 2x full page | 0.75 ms |
| Core Graphics/Core Text 4x, 35 tiles in parallel | 0.86 ms |
| One 512 px tile | 0.1 ms |
| PDF per update | 24.7 ms (+31 ms PDFKit cold) |
| Metal atlas | 0.39 ms wall, but differs from Core Text on 0.05% of pixels (by up to 128 levels) |

Direct Core Graphics against the exported PDF rendered by Core Graphics or PDFKit:
**0 differing pixels.**

### B.4 Prior art

- INCTeX (1991): shipout checkpoints and quiescence; "check dependencies instead of
  comparing states".
- TeXpresso: fork checkpoints, SEEN traces, decimation.
- Typst `comemo`: tracked reads and constraint validation; measured in-process on
  0.15.1 at 205–227 ms p95 per edit at 300 pages (60–64 ms seeded; §15.3).
- texlode: resident LuaTeX, about 1 ms per paragraph re-break.
- NTS/ExTeX: failed by redesigning TeX.
- rtex, web2js, web2w: WEB translations that pass trip.
- RusTeX: runs `latex.ltx`, but with approximate typesetting.

Full research briefs are in the 2026-09-29 Commander session and are summarised here.

---

## Appendix C — `/goal` text for Commander sessions

```
Act as the FlashTeX Commander exactly as specified in docs/design/engine-v2/DESIGN.md, Appendix A (master prompt), and deliver DESIGN.md phase by phase to each phase's exit gate (§12), following the design religiously: parity > noticeable speed > maintainability. Dedicate lanes to new features (outside the §12 phases) only when no lane that could possibly be needed for the main P3–P5 tasks remains to staff. Orchestrate all agents on every machine with highly specific, token-lean prompts; use Opus 5.5 at high effort for technically involved tasks and Opus 5.5 at medium for easier ones (no Fable, Sonnet or Haiku); keep main's ci and perf green; enforce the old-engine freeze (D13), the GPL licence boundary (§3), oracle-only expected data, and the fast development cycle (§9). Before each main or control-file write, reread coordination/authority.json. Report concisely to the owner and ask only about decisions that are genuinely theirs. The goal is met only when the P5 exit gate in §12 is verified, or the owner stops it.
```
