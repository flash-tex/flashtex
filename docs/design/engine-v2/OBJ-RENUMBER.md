# OBJ-RENUMBER: converging when an edit renumbers PDF objects that the old run will not touch again

Lane **incr-4** (2026-12-13). This note extends DESIGN.md §5.3 (restart and converge), whose
"as built" text says: "PDF object and font numbers are not relocatable yet: they must be
equal." DESIGN.md stays the source of truth: where the two disagree, DESIGN.md wins and this
note is wrong.

Figures marked **measured** were taken on the Mac (main `64562e2d8d`, release build,
`flashtex-host iserve`, MacTeX TL2026 as the oracle). Figures marked **belief** are not
measured.

## 1. The problem (#2834)

A `\vspace{1cm}` on a new line 99 of `book/real-numbers/series-sums.tex` in *Infinite
Descent* ×2 (1,152 pages) restarts at page 370 and re-typesets the remaining 782 pages.

**The oracle's numbering (measured).** Two TL2026 pdflatex outputs, before and after the edit
(each one pass with converged auxiliary files):
- Objects 1–5271 have the same numbers in both.
- Objects 5272–5282 are permuted.
- Every object from 5283 on has the same number again.

In detail:
- One named destination moves from page 374 to page 375 (`theorem.9.3.13`). The old run
  numbered it 5272 and the new run 5282.
- The ten objects between shift down by one in the new run: a forward-referenced
  destination, five link annotations, page 375's resources, page 375 itself, its content
  stream, and one destination of page 375.
- Page 372 shows the same pattern on a smaller scale (5244 → 5242).

pdfTeX allocates a destination's number when it meets `\pdfdest` or a link that names it, and a
page's number when the page ships. A destination that moves across a page break therefore swaps
places with the page object. The total count does not change, so `obj_ptr` is equal again
after the page.

**What the convergence test sees (measured, a diagnostic build that reports every difference
instead of stopping at the first).** At every test from page 403 to the end, the states differ
only in object bookkeeping:

| part | differences |
|---|---|
| C part, `avl` | 11 entries: page keys 372 and 375, and nine named destinations (`page.352`, `page.355`, `proof.148`, `Item.361`, `theorem.9.3.13`, `theorem.I.3.6`, `.7`, `.8`, `.23`) |
| `obj_tab` | 21 words in 16 rows: 5236–5246, 5259, 5272–5282, 5295 (`obj_info`, `obj_link`, `obj_offset`) |
| `dest_names` | 3 words (the object numbers of three named destinations) |
| `str_pool`, `str_start` | 46 + 5 words: the destination names were made in another order (#2851's strings rule compares strings by their text) |

Rows 5259 and 5295 differ only in `obj_link`: they are pages 373 and 376, whose link points
to the page before them. Four of the destinations (`theorem.I.3.6`, `.7`, `.8`, `.23`) are
forward references made by links on pages 372–375. They are written much later: their
`\pdfdest` is in the book's second copy, on pages 907–930 (`theorem.I.3.8` is written with
page 927's object, 11952).

Nothing else differs. In particular:
- no box, whatsit or register holds a permuted number;
- the pending object stream holds none: it has been flushed by page 403.

## 2. Why not relocate the old run's later bytes

DESIGN.md's specification (§5.3, "PDF object numbers ... are relocatable") pictures the old
run's later output being renumbered. That is the wrong tool for this class of edit:
- **No shift is needed.** Numbers realign after the permuted window, and the old run's later
  pages are byte-identical to the new run's. What differs is a handful of rows in pdfTeX's
  tables that the old run's later pages never read, plus a few forward references that are
  written much later.
- **Renumbering written bytes is not exact.** Objects live in deflated object streams whose
  headers list numbers and offsets. Changing a number's digit count moves every later offset
  in the stream. A byte-identical result would need re-deflating with pdfTeX's exact zlib
  settings and re-laying-out every stream: a second PDF writer.
- **A constant shift is a different problem.** If an edit adds or removes objects, `obj_ptr`
  differs at every later page. Every later object would be renumbered, so every later page's
  bytes would change: there is nothing to keep. That class is out of scope here.

So the step is not "renumber the old future". It is: **converge modulo object rows the old
future never touches, and put the new run's rows in.**

## 3. The rule

At a convergence test at checkpoint *k*, after every existing rule has explained what it can,
let the remaining differences be:
- **R**: a set of `obj_tab` rows whose first or second word differs (`obj_info`/`obj_link`,
  `obj_offset`), or whose object-stream index (`obj_os_idx`) differs. The third word of a row
  in R (`obj_os_idx`, `obj_aux`) is put in with it;
- **K**: a set of `avl` keys (type and number or name) whose objects differ;
- **D**: a set of `dest_names` entries.

If nothing else differs, the test passes, provided all of these hold:

1. **Same allocation.** `obj_ptr` and `sys_obj_ptr` are equal. Every row in R is below them.
2. **Only plain rows.** In both states, every row in R is one of:
   - a page;
   - a pages node;
   - an unchained object (`obj_type_others`: annotations, content streams, resources);
   - a destination whose `obj_dest_ptr` is null, or that is already written, so only its
     being non-null is read (`pdf_fix_dest`; `iso::object`).

   Forms, images, raw objects, outlines, threads and fonts hold pointers into `mem` or
   `pdf_mem`, or numbers in the C part. A row of one of those types in R fails the test.
   A row's third word is set aside only with its row: an `obj_aux` difference in a row outside
   R stays with the structural walk, which fails as today if it cannot explain it.
3. **Same lists outside R.** For every object type, the type's list (`head_tab[t]`, then
   `obj_link`) is the same sequence of row numbers in both states once the rows in R are left
   out. `crate::iso`'s list walk is extended to skip R.
4. **Names resolve.** For a named row (`obj_info < 0`) or a `dest_names` entry, the name's text
   in the new state is a name in the old state's string pool. The word put into the old state
   is then the old pool's string number for that text. Without #2851's strings rule the pools
   must be equal, and nothing needs translating.

   Under the strings rule a renumbered destination can also keep its row and its string number
   while that number names another text in each pool (the names became strings in another
   order). Its words are equal, so the word comparison does not see it. The structural walk
   finds it (`iso::with_renumber`: a named row, or a `dest_names` entry, whose name's text
   differs) and adds it to R instead of failing (`objrows::add_renamed`), with the same type
   rule and the same journal.

   A renumbered row can also be in R for its position or its object stream alone, with the same
   word (link and string number) in both states. The structural walk leaves R's rows out, so it
   cannot find that the name's text differs. So the first word of every named row in R goes in,
   translated, whether or not it differs (`objrows::check`). Left out, the row kept another
   destination's name, and the next renumbering, which reads a name's old string from that row,
   gave one destination another's name (`sound-error` on full-100).

   **Pool boundaries.** A jump under the strings rule keeps one run's states up to the
   convergence point and another run's states after it. A string number can then name other
   texts on the two sides, and one translation cannot be right for both. Such a jump marks the
   first old-run record after the convergence point (`objrows::POOL_BREAK` in its journal). A
   later renumbering that puts names in counts the mark as a touch, so it stops there (a
   barrier). The `Named` case of the test caught this: without the mark, moving the
   destinations back wrote the Names tree with the names rotated. Since §10.5 the boundary is
   a touch only when the names cannot be put in in the other pool's numbering.
5. **The old future never touches them.** From *k* to the old run's end point, the old run:
   - never reads or writes a row in R (the `obj_tab` access journal, §4);
   - never looks up or inserts a key in K (the `avl` journal, §4).

   `dest_names` needs no journal: pdfTeX only appends to it (`append_dest_name`) and reads it
   at the end of the job (`sort_dest_names`, the Names tree), and that part of the end always
   re-runs: it comes after the last checkpoint the run may go on from (CONVERGENCE-RULES.md §3).
   The first touch is a barrier, like a moved line number: the old run's pages are kept up to the
   last page checkpoint before it, and the run goes on live from there (`Obs::rerun_point`).

**The jump.** It puts the new run's words for R and D (names translated by item 4) into every
state of the old run from *k* to the last page checkpoint before the barrier, or to the end
without one (`Arena::set_upto`). It puts the new run's `avl` entries for K into the same records
(`patch_records_upto`). The old run's checkpoints after the barrier keep their own words: the run
tests convergence against them again (RECONVERGE.md).

Two details of the jump, both found by the Mac sweep (§6):
- **Position overrides.** A checkpoint that outlived an earlier convergence carries that
  convergence's position overrides (`incr::Reloc`: the earlier new run's `obj_offset` words),
  and every restore writes them after the words the jump put in. So the jump makes each
  `obj_offset` word it puts in an override of its own correction step: the last override of a
  word wins, and later convergences shift it as they shift every position.
- **Offsets left to the corrections.** The test sets aside an `obj_offset` word that holds a
  file position in both runs (`incr::position_only`) for the position corrections. For a row in
  R the two values belong to different objects, so the word goes in with the row
  (`objrows::take_positions`).

**Soundness.** Let O be the old state at *k*, N the new one, and L the locations in R, K and D.
Everything outside L is equal (the existing test). The old future from *k* reads no location in
L (item 5). So, step by step, it reads the same values from O as it would from N, computes the
same thing, writes the same bytes, and leaves L untouched. A fresh run from N is therefore the
old future with L holding N's values, and that is exactly the state the jump builds. Two
details:
- **A permuted number in a plain location** (a register, a token list, a whatsit) is equal in
  both states, or the test fails. Equal numbers print as the same bytes. Using such a number
  to reach an object goes through a row read or an `avl` lookup, which item 5 journals.
- **The end of the job** reads every row (cross-reference table, Pages tree, Names tree). It
  re-runs from the patched state, so it sees N's rows.

**What the TeX side may observe.** The brief requires refusing whenever the TeX side has
observed a number that changes. The rule meets that without a separate tracker, because every
path to the TeX side is covered:
- `\pdflastobj`, `\pdflastxform`, `\pdflastximage`, `\pdflastannot` and `\pdflastlink` read
  scalars. A scalar is outside L, so it must be equal for the test to pass.
- `\pdfpageref` and `goto page` look the object up in `avl`, which is journalled.
- A number observed before *k* is in a register, a macro or an output file: it is state or an
  external effect, so it is compared as today.
- `\pdfrefobj n`, `\pdfrefxform n` and `useobjnum n` check the object through `obj_tab`
  (`pdf_check_obj` walks the type's list), which is journalled.

## 4. The journals

- **`obj_tab` accesses.**
  - The array becomes a watched array. web2rust emits `crate::objrows::Watched<obj_entry>` for
    `obj_tab`: a newtype over `Arr` whose `Index`/`IndexMut` note the row when it is below a
    threshold. The threshold is the row count at the last checkpoint, so new objects cost one
    compare.
  - The rows noted since the last checkpoint go into the checkpoint's record (sorted, without
    repeats), as `crate::lineshift` does with its line journal (`Rec::here`).
  - Engine-side reads that are not the engine running (the convergence test, `Reloc`, `iso`)
    go through `raw()`/`raw_mut()`, so they note nothing.
  - A BOX-MEMO call records the notes it made, and its replay makes them again
    (`lineshift::renote`), so a replay never skips a note. A call whose notes a checkpoint took
    while it ran is not recorded.
  - BOX-MEMO's replay reads (`bm_obj_is`, `bm_obj_dims`) go through `Index` and are noted: a
    replay is the engine running.
- **`avl` keys.** `avl_find_obj` and `avl_put_obj` note a 62-bit hash of (type, key). The two top
  bits say what kind of note it is (§10). A collision can only add a barrier. The hashes go into
  the same record.
- **Cost (belief).** A page touches few old rows: the previous page's row, the current pages
  node, re-used forms. The records grow by tens of words per page. Persisted S₁ records carry
  the journals, and an S₁ file of another version is not read.

## 5. Effect on #2834

**Measured** on the Mac (Infinite Descent ×2, the `\vspace` edit of #2834, this lane's
builds with #2851's strings rule merged in; without it the string pools' words differ and no
test gets this far):
- The PDF equals the TL2026 oracle byte for byte (md5 `eed22a1c…`, the same as
  `gui/oracle/vsp`).
- Before the rule, every test from page 403 on failed on the C part (`avl`). With the rule
  and #2851 (no rename step), the test at page 403 gets past the C part and the words, then
  fails in the
  structural walk on a renamed destination (`obj_info differs (string 86811 vs 86811)`): the
  same string number names another text in each pool.
- With the rename step (§3 item 4 extended, the follow-up on #2851) the objects pass too. The
  test at page 403, and every later one, now fails on an e-TeX register (a sparse-array
  `\count`) that holds a value 4 higher in the new run (3883 vs 3887 at page 403, 10057 vs
  10061 at page 1075). That is a real difference the TeX side holds, not an object number, and
  it is outside this rule. §8 explains it: pgf's picture counter, which
  [REG-SHIFT.md](REG-SHIFT.md) has set aside since 2026-12-25.

The belief below was written before the build.

### Belief before the build

- Today every test from page 403 on fails on the C part (`avl`). With the rule, the test at
  page 403 passes R, K and D.
- The first touch in the old future is the lookup of `theorem.I.3.6` (or `.7`, `.8`, `.23`),
  when its `\pdfdest` comes on page ~907. The old run's pages 403–906 are kept, and the run
  goes on live from there.
- The live run can converge again once those destinations are written and their object
  stream is flushed (≤ 100 objects, a few pages).
- The other barriers the test reports at page 403 (an external effect and a moved line number
  later in the old run, kept to checkpoint 3657) apply as well. Where they fall decides the
  final count.
- Pages 373–402 stay blocked by the line-number barrier (#2834 item 2); that is a separate
  problem.

## 6. Soundness cases

Planned (each must fail without its guard):

1. **Basic.** An annotation moves across a page break, and the page objects permute. The later
   pages converge, and the output equals a fresh compile.
2. **Lookup later.** The same, plus `\pdfpageref` of the moved page on a later page. Without
   the `avl` journal, the kept page would print the old number.
3. **Row touched later.** A `\count` holds a permuted object's number, and a later page uses
   it in `\pdfrefobj`. Without the access journal, the old row is read.
4. **Forward destination.** A link names a destination defined after the convergence point.
   Its `\pdfdest` must be a barrier.
5. **Typed row.** A form (`\pdfxform`) is in the permuted window. The test must refuse.

Built (`tests/incremental.rs`, `renumbered_objects_converge`). Two destinations move from the
end of page 2 to the top of page 3 and back, so they swap numbers with page 3's objects; every
edit is compared with a scratch compile:

| Variant | What it checks | Without its guard |
|---|---|---|
| `Nothing` | the later pages converge (at page 5) | with `FLASHTEX_OBJ_RENUMBER=off`: no convergence |
| `Link` | page 20's `goto num 7` looks the destination up (case 2/4) and is re-typeset live | without the `avl` journal: the PDF differs from scratch |
| `Annot` | page 20's `\pdfannot useobjnum 15` reads a permuted row (case 3) and is re-typeset live; in the other numbering pdfTeX stops there with "invalid object number" | without the row journal: the PDF differs from scratch (the old run's success is kept) |
| `Named` (with #2851) | named destinations whose names become strings in another order: rows and `dest_names` entries renamed between the pools are put in, translated | without the pool mark: the PDF differs from scratch (the Names tree's names rotated) |
| `NamedRow` | two named destinations share a row and a string number, one in each numbering, and the row differs only in its object stream | without the name put in: moving back lists one destination twice in the Names tree and drops the other |
| `Observe` | page 4 keeps `\pdfpageref 3` in a macro: the TeX side holds a changed number | (the test fails on the macro; no page converges) |

Case 5 (a typed row in the window) is refused by `objrows::check`; it has no test yet.

**Mac sweep** (`sound-*`, 11 gates, `-j 2`, `FLASHTEX_VERIFY_JUMP/OLDCACHE/PREPARED/RELOC`).
The first run found 4 mismatches, all from this rule (the same units pass with
`FLASHTEX_OBJ_RENUMBER=off`): a footnote's destination moved by an edit and back by its revert,
and the revert's PDF listed object 569 with the old run's file offset as its object stream.
That was the position-override hole above; with the fix the two units pass (refs-120: 40/40,
12 converged against 8 with the rule off; full-100: 38/38).

## 7. Out of scope

- A constant shift (`obj_ptr` differs); see §2.
- Font, image, form, raw-object, outline and thread rows in R.
- Permuted numbers held in a pending object stream (`pdf_os_*`): equality is required, so such
  a test waits for the flush.

## 8. The e-TeX register behind #2834 (2026-12-23)

Lane **converge-page-breaks** (2026-12-23), on Linux (main `7990cae61`, release builds,
`flashtex-host iserve`, TeX Live 2026 as the oracle). *Infinite Descent* itself could not be
fetched: this machine's network refuses `codeberg.org`. So everything **measured** here is on a
synthetic book with the same packages for its theorem boxes; what is said of *Infinite Descent*
is **belief**.

### 8.1 The document

Book class, T1, `tikz`, `framed`, `ntheorem` (`framed`, `thmmarks`, `hyperref`), `hyperref`.
Theorems and exercises are `\newshadedtheorem`s whose `\theoremframecommand` is a
`tikzpicture` with one unnamed node, as *Infinite Descent*'s are framed theorems with TikZ
backgrounds (docs/evidence/infdesc-2026-10-03). Twelve chapter files are `\input`, 189 pages.
The edit puts `\vspace{1cm}` in front of an `\begin{exercise}` line on page 31 (on the same
line, so no line moves: the line shift of §9 stays out of the way). No `.aux` entry changes.

### 8.2 What differs (measured)

- **The oracle.** Two pdflatex runs, before and after the edit: the text of every page from 36
  on is the same. `\pgf@picture@serial@count`, typed out after each page, is 3 lower in the new
  run from page 31 to the end (130 vs 127 after page 31, 805 vs 802 after page 189).
- **Why 3.** framed.sty draws the frame command more than once per box. Exercise 3.1.2 splits
  over pages 31 and 32 in the old run, and the frame is evaluated 6 times: `\MakeFramed`
  measures `\FrameCommand`, `\fb@put@frame` measures it again, then measures
  `\FirstFrameCommand` and draws the first piece, and after the page break measures and draws
  `\LastFrameCommand`. After the edit the box goes whole to page 32 (3 evaluations). Each
  evaluation is a `tikzpicture`, and each picture advances the counter.
- **The engine.** Once the test gets past `g` (CONVERGENCE-RULES.md §5), every test from page
  40 on fails on one sparse `\count`: `sa value differs (166 vs 163)` at page 40,
  `186 vs 183` at 48, `261 vs 258` at 64, `394 vs 391` at 96, `663 vs 660` at 160. These are
  the oracle's `\pgf@picture@serial@count` after the same pages, and `\meaning` gives
  `\count294`, the register in the message (iso.rs now names it).
- **Nothing else.** A probe build, not committed, that let this one value differ passed the
  test at page 40 (objects renumbered by §3), and its PDF was byte-identical to a scratch
  compile of the edited document.

*Infinite Descent* (belief): the same register. 3883 at page 403 is about 9.6 pictures a page,
which framed theorems, exercises and proofs drawn three or six times each give; +4 is a frame
that now splits (+3) and one more measurement, for example framed.sty's "box split at
beginning" path. Checking it needs the book: `\showthe\pgf@picture@serial@count` after page 403
in the two oracle runs.

### 8.3 Who reads it

pgf `basiclayer/pgfcorescopes.code.tex` l.19 allocates it; every `\pgfpicture` (l.209-210)
does `\global\advance\pgf@picture@serial@count by1` and
`\edef\pgfpictureid{pgfid\the\pgf@picture@serial@count}`. So the old run reads it at the next
picture after the convergence point, a page later at most, and puts its digits into
`\pgfpictureid`. From there the digits reach:

- **Global state**, from every named node: `\pgfnode`, `\pgfcoordinate` and `\pgffakenode`
  `\xdef\pgf@sh@pi@<name>{\pgfpictureid}` (`modules/pgfmoduleshapes.code.tex` l.76, 333, 439,
  1154). tikz-cd names every cell of its matrix, and `label`, `pin`, `fit` and `matrix` name
  nodes too.
- **Comparisons**: a coordinate in another picture compares the two pictures' ids with `\ifx`
  (l.561).
- **The `.aux`**: `remember picture` writes `\pgfsyspdfmark{pgfidN}{x}{y}`, and
  `\pgfsys@getposition` looks `\pgf@sys@pdf@mark@pos@pgfidN` up, as the `.aux` defined it
  (`systemlayer/pgfsys-pdftex.def` l.249-264).

The frame pictures above use none of these, so in this document the difference never shows. It
is still real TeX state that the old run reads at every later picture, and whether it shows
depends on what later pictures do.

### 8.4 What a sound rule would need (built since: [REG-SHIFT.md](REG-SHIFT.md))

A rule exists only in a narrow form. Let the convergence test find that the states differ only
in the values of sparse `\count` registers S, each by δ. The old run's future from *k* computes
the same with the new values in, if every access to a register of S there is one of:

- `\global\advance r by x`, with `x` not read from r. It reads and writes r, and
  (v + δ) + x = (v + x) + δ. Its values must keep their sign and stay far from overflow in
  both numberings: `delete_sa_ref` frees a leaf whose value is 0, and integer addition wraps.
- `\the r` read by `scan_toks` itself in a definition's body, as lineshift.rs confines
  `\the\inputlineno` (`ls_the_direct`): the digits go into that list and nowhere else. The
  list is marked; expanding, comparing or showing it is a barrier, and a marked list alive at
  a checkpoint makes the checkpoint dirty. The digits must have the same length in both
  numberings, so that both runs allocate the same nodes.

Anything else is a barrier, at the first checkpoint after it: `\the`, `\number` or `\ifnum` of
r elsewhere, an assignment, `\multiply`, a local `\advance` (`sa_save`, `sa_restore`),
`\tracingassigns` (`show_sa` prints the value), `\showthe`. At *k* no saved copy of r may be on
the save stack. The jump adds δ to r in every old checkpoint it keeps, whenever one is restored
(`incr::Reloc`), and later convergences carry it on.

What it would take:

- **A journal on every sparse `\count` access**, always on, because the old run cannot know
  which register a later edit shifts: `scan_something_internal` (pdftex.web l.10100, 10109),
  `do_register_command` (l.32075), `sa_w_def`, `gsa_w_def`, `sa_save`, `sa_restore`,
  `show_sa` and `delete_sa_ref`. pgfmath's counts are sparse in a large preamble, so it is a
  hot path. READ-TRACK.md §4 measured a one-bit read barrier on `eqtb` at +2-14 %.
- **The native writers and readers**: BOX-MEMO replays sparse assignments itself
  (`boxmemo.rs`, `sa_w_def`/`gsa_w_def` in its replay), and every intrinsic that reads a
  register would have to note it or refuse.
- **A persisted record field** for the journal (S₁ records), and the shift in `Reloc`.

Why it was not built then:

- **Its payoff stops at every later named node.** Every tikz-cd diagram expands
  `\pgfpictureid` into a global macro, so each one is a barrier, and the run hops from one to
  the next instead of converging. How many *Infinite Descent* has after page 403 is not known
  here. A rule that also followed the digits into `\pgf@sh@pi@<name>` and through `\ifx` would
  need a proof that ids made before and after the convergence point never compare equal. That
  is a property of pgf, not of the engine, and no engine-level check gives it.
- **Its cost and its surface.** A new always-on journal on the register path, ten hook sites
  and a shift carried through every later restore and S₁ record, for an uncertain gain.

So for #2834 the difference is real: the edit changes how many pictures the frames draw, and
the counter of pictures is read, at every later picture, into names that a document can make
visible. REG-SHIFT.md is the rule as built. It also follows the digits into copies and through
`\ifx`, which answers the first point: its threshold separates the ids made before the shift
from those made after it, and an `\ifx` whose answer could change is a barrier.

## 9. The line-shift barrier of #2834 (not built)

The first investigation of #2834 found a second obstacle for the edit as the issue made it, a
new line: every page checkpoint of the edited file is dirty (`lineshift::Shift::dirty`),
because a scratch macro (`\reserved@a` there) holds the digits of a moved line in a marked list
until a later definition replaces it, and the old run reads a moved line at the end of the
file (`LineRead { tag: 306, line: 778 }`). So `rerun_point` keeps no page, and the run goes on live past the end of the file. Which
of *Infinite Descent*'s macros sets `\reserved@a` so could not be checked here; the synthetic
book does not.

**Could such a checkpoint be the place to go on from?** Let the barrier be the old run's first
read or print of a moved line after the convergence point, and *m* a checkpoint before it whose
marked lists are all freed before the barrier's interval. The journal already says a list was
not used before the barrier: a use puts the list's line reads into the journal, and they are
moved lines, so the first use is the barrier or later. Freeing is not journalled, but a list
freed before checkpoint *c* is missing from *c*'s record (`Rec::taints`), so "missing from a
later record, by head, first token and reads" is a sound test. Going on live from *m* is then
correct for the pages after *m*: until the barrier the run does what the old run did, so it
frees each list before reading it.

**What that is not enough for.** The live run's checkpoints between *m* and the free hold the
stale list too, and their records describe its reads in the old numbering. A later compile
that restores one of them, for an edit before the free that reads the macro, would print the
old line. So the rule needs those checkpoints dropped, or marked never to be restored (a new
field in the record, persisted with S₁), and `rerun_point`, `old_end_dirty` and the
retention code taught the difference. That is more than this lane could test properly after
§8, and for #2834 it gained little alone: it would have kept the pages up to the barrier, but §8
then still sent the run on to the end of the book. The run now tests convergence again after a
barrier (RECONVERGE.md); the dirty checkpoints before it are still no place to go on from.

### 9.1 The line-shift family on ordinary documents (2026-12-23)

Lane **line-shift-converge** (2026-12-23), on Linux, from `8ae8b5537` (release builds,
`flashtex-host iserve`, TeX Live 2026 as the oracle). The method is CONVERGENCE-RULES.md §8's,
with the `newline` kind only: a sentence line is typed at three places of each document, each
compile is followed by its revert, and every compile is compared byte for byte with a scratch
compile. The documents are the six lecture notes of that survey (`gant11`, `gant17`, `gant21`,
`gant54`, `gant63`, `dsp03`) and fixtures/real-world/lmodern-report: 38 compiles. A build with
probes, not committed, printed every line read, every use of a marked list and every printed
line, with the macro being expanded, and the text of both lists wherever iso found a token
difference.

**Measured.** All 38 compiles equal a scratch compile. 13 converge, and 312 pages are typeset
past the earliest correct convergence. Product mode (`-interaction=nonstopmode
-file-line-error`) gives the same 38 results on these documents. The pages by cause, charged
as in CONVERGENCE-RULES.md §8:

| Pages | Cause | Where the digits come from | Read again? | What the reader does |
|---:|---|---|---|---|
| 148 | the barrier: the old run uses `\tikzcd@temp` (gant21 112, gant11 27, gant63 7, 2 shared) | `\tikzcd@arrow`: `\edef\tikzcd@temp{... \noexpand\def\noexpand\tikzcd@lineno{\the\inputlineno}}` (tikzlibrarycd.code.tex l.172-175), a confined read | at once: `\pgfutil@g@addto@macro\tikzcd@savedpaths` expands it (l.176) | copies the digits |
| 54 | "token differs (digit)" in `\tikzcd@savedpaths` (gant21 32, gant11 22) | that copy: a macro argument, `\toks@`, `\xdef` into the global macro, unmarked | expanded once, at `\endtikzcd` (l.164), inside a group; `\global\let` to empty at the next diagram's start (l.142) | `\def\tikzcd@lineno{N}`, local. Only the `\errmessage` that `\endtikzcd` redefines (l.161) prints it, on an error |
| 8 | "token differs (digit)" in `\@currenvline` (dsp03) | `\begin`: `\edef\@currenvline{\on@line}` (latex.ltx l.15956), a marked list | no: the next `\begin` replaces it | only `\@badend` prints it, on an error |
| 10 | the barrier: a line read outside a definition (dsp03 5, lmodern-report 3, gant11 2) | `\on@line` in `\GenericInfo`/`\GenericWarning` ("on input line N") | — | `\write`s it to the log |
| 1 | "token differs (digit)" (gant17) | not traced | | |

Of the other 91 pages, 68 wait for the object stream (`pdf_os_buf`, `pdf_ptr`), 12 for the
`.toc` the runs write (dsp03) and 3 for a byte outside the structural comparison (gant21). The
last 8 are in three compiles that report no failed test and converged a few pages after the
earliest correct page (belief: no test was due before). So the line shift accounts for 221 of the 312 pages, and tikz-cd's
`\arrow` for 202 of those. Over all 38 compiles the probes counted 8 586 marked
`\tikzcd@temp` lists and 8 586 uses of them; 13 242 marked `\@currenvline` lists and no use;
and 16 marked lists of expl3's `\__hook_normalize_fn:nn` and 16 uses.

**An upper bound (measured, unsound by construction).** A probe build that treats a use of a
marked list as no event, ignores marks in `Shift::dirty` and lets iso accept any two differing
digit tokens converges 28 of the 38 compiles and wastes 148 pages (gant21 153 → 48, gant11
61 → 25, dsp03 30 → 10, gant17 20 → 17, gant54 and gant63 unchanged, lmodern-report 3 → 3).
It gives the same numbers in product mode, and all 38 outputs still equal a scratch compile,
which says nothing about soundness: the probe is wrong whenever the old run's future prints,
compares or computes with a copied digit, and these edits happen not to make it do so.
What it still waits for is the object stream (`os_wait`), which is real. So about 164 pages is
the most any rule for the line shift can give here.

### 9.2 What a sound rule would need (not built)

No rule smaller than following each digit is enough for tikz-cd. The barrier there is a use,
not a list left unread. The overwritten-before-read barrier of §9 does not apply, and
accepting `\tikzcd@savedpaths` alone still leaves the next `\arrow` as the barrier. The
`\@currenvline` case alone (8 pages) has a narrow rule: iso accepts a marked list whose digit
runs spell its reads in the two numberings, of equal length, and the jump rewrites them in the
restored checkpoint. It is too small to build for itself.

The rule that covers tikz-cd marks token nodes, not lists. What follows is its soundness
argument, and the reason it is not built here.

**The marks.** A node holding a digit of a line read carries a mark: the read (file tag and
line) and the digit's index. Every confined read is marked, because the run cannot know which
lines a later edit moves. The confined read marks the nodes `str_toks` makes for it, which
is what `Taint` marks today. The marks are kept per checkpoint (`Rec`) and persisted with S₁,
which means new versions of S₀ and S₁.

**Copies.** A copy marks its new node like the source. `get_next`, fetching from a token list,
notes the mark of `loc`'s node. Only named sites may then copy `cur_tok`, and only while
`cur_tok` is still the fetched token: `store_new_token(cur_tok)` in `scan_toks` (both loops,
`\edef` included) and in `macro_call`'s argument scan, and `the_toks`'s node copy. Anything
else done with a fetched marked token counts as an observation, recorded at the next
`get_next` or at the next checkpoint record. That covers `\csname`, `scan_int` and all
arithmetic, `\if`/`\ifcat`, typesetting, a token saved by `\afterassignment`, `\aftergroup`,
`\futurelet` or `\expandafter`, `back_input`, and the digit after `#`. So a missed site leaves
a barrier, not a wrong page.

**Readers that do not go through `get_next`.** Each is an observation when it meets a marked
node:

- `show_token_list`: `\write`, `\special`, `\message`, `\meaning`, `\detokenize`,
  `\scantokens`, `\pdfstrcmp` and the `\pdfescape...` primitives;
- `\ifx` comparing two bodies;
- `\uppercase` and `\lowercase`, which rewrite `info` in place;
- `macro_call` matching against a marked delimiter in a parameter text;
- `macro_call` comparing a fetched marked token with a delimiter that is a digit.

A comparison with a delimiter that is not a digit is safe: no digit token equals it.

**Observations and their effects.**

| Observation | Effect | Verdict |
|---|---|---|
| print: typeset, `\write`, `\message`, the log | different characters, glyphs, `.aux`, `.toc`, log text | barrier at the first checkpoint after it |
| comparison: `\ifx`, `\if`, delimiter matching, `\pdfstrcmp` | different branch | barrier |
| arithmetic: `scan_int`, `\numexpr`, `\ifnum` | different value | barrier |
| length change (99 → 100) | another number of nodes, so different `mem` pointers after it | the convergence test fails: iso accepts marked digits only with equal digit counts |
| `\special`, `\pdfliteral`, `\write` | the list waits in a whatsit; expanded or printed at shipout | an observation at shipout, so the checkpoints holding it can still be restored and rewritten |
| SyncTeX | node lines come from `line`, not from tokens | handled by `Shift::relocate` as now |
| copy only, then freed or overwritten | nothing observable | the case this rule is for |

**Iso and the jump.** At the convergence point iso accepts two differing digit tokens only if
both nodes are marked by the same read and index, the old and new lines differ as the shift
says (`held_ok`), and both digits are the digit at that index of their line, of equal length.
`Shift::dirty` uses the observations, not the marks. When an old checkpoint is restored,
`Reloc::apply` rewrites every marked node of a moved read to the new line's digit and moves
the mark's line.

**Why it is not built here.**

- **Clearing marks is on the allocation path.** A node freed and reused keeps a stale mark,
  and a stale mark rewrites a digit that is not a line: a wrong page. LAZY-FLUSH frees lists
  without walking them, so marks must be cleared where nodes are allocated: `get_avail` and
  the `fast_get_avail` copies inlined at about 100 sites of the generated code, through the
  `seg_stack` path too.
- **`get_next` gets a test on every token fetched from a list**, plus a pending check on every
  call. These are the engine's hottest paths. The cost was not measured.
- **Native paths read and write token nodes without `get_next`.** BOX-MEMO replays, the
  intrinsics' replayed assignments (belief: a replayed `\def` installs the recorded body;
  today a line read aborts the recording), and every Rust reader of `mem` token lists would
  each have to carry marks, or refuse. None of them is inventoried here.
- **Persistence and verification**: new versions of the S₀ and S₁ records, marks across
  `Reloc` composition and S₁ reopen, and sweeps with the four verification switches that can
  catch a stale mark only if an edit happens to reuse the node.

The payoff is real: at most 164 of the 312 pages here, and 202 of the 221 line-shift pages
are tikz-cd's. The soundness of the rule rests on an inventory of every
reader of token nodes in the engine, generated and native. That inventory is the delicate
part and could not be done in this lane, so the rule stays unbuilt. Until it is built, every
`\arrow` after the convergence point stays a barrier, and so do the digits left in
`\tikzcd@savedpaths`.

## 10. Lookups that observe only existence (built: changes/objexist.ch, lane incr-5)

With REG-SHIFT ([REG-SHIFT.md](REG-SHIFT.md)) the vspace edit of #2834 converges at page 390,
and the old run's pages were kept only up to page 421. Two barriers were left, and neither
observed anything that differs between the two runs.

### 10.1 A link to a renumbered destination by name

The first touch of K was a lookup of `theorem.I.3.8`, a destination the edit renumbered, by a
link on a later page (`\pdfstartlink ... goto name{theorem.I.3.8}`, hyperref's `\hyperlink`).
`write_action` calls `get_obj(obj_type_dest, id, 1)` for it, but a named action is written by
name (`/D (theorem.I.3.8)`): the object number is not used. The lookup's only effect is to
create the object when the name is missing. So it observes whether the key exists, not what it
maps to. The same holds for a named thread action.

**The rule.** `objrows_exist(true)` before those two `get_obj` calls makes the `avl` lookup
note `avl_exist_note(h)` instead of `avl_note(h)` (`crate::lineshift::note_avl_key`; the flag
is taken by the one lookup, and cleared by `objrows_exist(false)`, a restore and a new job).
The convergence test counts an exist note as a touch only for a key of K that is in one state
alone (`KeyDiff::this == 0 || other == 0`): only there can the answer differ. An insertion
(`pdf_create_obj` after a lookup that found nothing) is noted as before
(`note_avl_put`).

### 10.2 A destination placed twice

The next touch, at old page 924, was `\pdfdest name{theorem.I.3.8}` again: *infdesc-x2* includes
the book twice, so the second copy places every destination again. pdfTeX finds the
duplicate as `\pdfdest` is scanned: `find_obj`, then `obj_dest_ptr(k) <> null`, and a duplicate
is dropped with a warning that names it by its name or number, never by its object. That scan
observes only whether the key exists and whether its row's `obj_dest_ptr` is null, whichever
branch it takes. `do_dest` makes the same check at shipout, and observes the same when it
finds a duplicate (a copied destination node).

**The rule.** `objrows_mark` before the check and `objrows_dup` after it turn the notes made in
between into duplicate notes: `avl_dup_note(h)` for the key, `row_dup_note(k)` for the row
(`Globals::objrows_dup`). The convergence test counts them as touches only where the two
states can answer differently (`objrows::dup_touches`):
- a row of R whose `obj_dest_ptr` is null in one state and not in the other;
- a key of K in one state alone, or whose two rows answer that differently.

**Soundness.** Between the convergence point and the check, the old run neither wrote the row
nor inserted the key (either would be an ordinary touch, and earlier), so the check reads in
the old run what the old state held at the convergence point. The test compares that with what
the new state holds there. Where both say the same, a fresh run from the new state takes the
same branch, prints the same warning and drops the same node. A row of R that the key maps to
in both states is covered by the row's note, and a key that maps to different rows by the
key's note.

### 10.3 A box report's line

With 10.1 and 10.2 a third barrier showed: a box report ("Underfull \hbox ... in paragraph at
lines 226--230") printed a line of no known file. `pack_begin_line` is a copy of a semantic
level's `mode_line` that `line_break` and `fin_align` make for the box reports, so its file is
that level's. changes/lineshift.ch now records it as the copy is made (`ls_pack_tag :=
ls_nest_tag[nest_ptr]`), and `ls_box_lines` journals the line with its file. A box report of a
file the edit did not touch is then no barrier. Checkpoints where `pack_begin_line` may hold a
moved line stay dirty (`lineshift::marks`): nothing corrects the copy.

### 10.4 Effect on #2834

**Measured** (Mac, release builds, `flashtex-host iserve` on *infdesc-x2*, 1152 pages; pages
typeset = pages run to the convergence + pages after `rerun_from`, which the run typesets live
after the jump):

| Edit | main | REG-SHIFT | + §10 |
|---|---:|---:|---:|
| `\vspace{1cm}` on a new line, series-sums.tex l.98 | 782 | 750 | 248 |
| its undo | 782 | 764 | 262 |
| `\vspace{1cm}` at the start of l.99 (no new line) | 782 | not measured | 238 |
| its undo | 782 | not measured | 781; 237 with §10.5 |

The PDFs equal main's. What is left:
- **Old page 924**: the second copy of the book places `theorem.I.3.7` for the first time (the
  first copy only links to it), and the destination's object is written with its number. That
  is a real touch: the page's bytes differ between the runs (§2).
- **An undo that converges before the edit's own convergence point** (the l.99 edit converges at
  page 380, its undo at 379) met the pool boundary the first jump left at page 380 (§3 item 4)
  and kept no page: 781 pages. §10.5 removes that barrier: 237 pages, and the PDF equals the
  original's.
- **`\newpage`** converges at page 404 but keeps the old run only to page 788, where the first
  copy reads its index: the `.idx` the run writes has other page numbers, so makeindex's output
  differs (a real effect). Its second pass reads an `.aux` with other page numbers from the
  start and runs cold (1152 pages).

RECONVERGE.md (lane incr-6) goes past both barriers: the run tests convergence again after
each, against the old run's later checkpoints, which the jump leaves as the old run had them.
`\vspace` 238 → 30 pages, its undo 237 → 29, `\newpage` 398 → 98 (first pass).

### 10.5 Names past a pool boundary (built, lane incr-5)

A jump between runs whose string pools differ (#2851's strings rule) keeps the new run's states
up to the convergence point and the old run's from there, and marks the record of the first
old-run state (`POOL_BREAK`, §3 item 4): from there on a string number names another text. A
later renumbering that puts names in counted that mark as a touch. An undo after an edit
converges where the edit's run and the original run meet, often a page before the edit's own
convergence point, so its first touch was that mark and it kept no page.

**The rule.** For each pool boundary after the convergence point and before the first touch,
the test translates the names again for the states from that boundary on
(`objrows::translate_at`): the same rule as §3 item 4, with that stretch's own `avl` (its
first checkpoint's record) and its own `obj_info` words (read from the old run's state there,
`Globals::pending_old_chunks`). A name the stretch lacks fails, and the boundary is then a touch
as before. The jump puts the words for the first stretch in from the convergence point on, then
each later stretch's from its first checkpoint on (`Arena::set_upto`, later calls overriding
later states).

**Soundness.** Within a stretch the pool only grows, so a string number names the same text in
every state of it. The words put into a stretch are the new run's, with each name the string of
the same text in that stretch's pool, which is what §3 item 4 requires of the whole kept run.
The `avl` entries hold texts, not string numbers, so they go in unchanged.

**Tests.** `renumbered_objects_converge`: moving the named destinations back in `Named` and
`NamedRow` converges before the first jump's boundary. Without the stretches' words (the jump
putting the first stretch's in everywhere) moving back in `Named` differs from a scratch
compile; with the boundary a touch, as before, `NamedRow` converges only at page 10.

