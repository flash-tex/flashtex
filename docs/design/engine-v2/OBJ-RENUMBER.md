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
   destinations back wrote the Names tree with the names rotated.
5. **The old future never touches them.** From *k* to the old run's end point, the old run:
   - never reads or writes a row in R (the `obj_tab` access journal, §4);
   - never looks up or inserts a key in K (the `avl` journal, §4).

   `dest_names` needs no journal: pdfTeX only appends to it (`append_dest_name`) and reads it
   at the end of the job (`sort_dest_names`, the Names tree), and the end always re-runs. The
   first touch is a barrier, like a moved line number: the old run's pages are kept up to the
   last page checkpoint before it, and the run goes on live from there (`Obs::rerun_point`).

**The jump.** It puts the new run's words for R and D (names translated by item 4) into every
kept state of the old run from *k* on (`Arena::set_from`, as READ-TRACK puts a dormant line's
words in). It puts the new run's `avl` entries for K into every kept record
(`patch_records_after`). The old run's checkpoints after the barrier are not kept, as with
every barrier.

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
  - A BOX-MEMO call that touched an old row is not replayed (`lineshift::journal_mark` counts
    the row notes), so a replay never skips a note.
  - BOX-MEMO's replay reads (`bm_obj_is`, `bm_obj_dims`) go through `Index` and are noted: a
    replay is the engine running.
- **`avl` keys.** `avl_find_obj` and `avl_put_obj` note a 64-bit hash of (type, key). A
  collision can only add a barrier. The hashes go into the same record.
- **Cost (belief).** A page touches few old rows: the previous page's row, the current pages
  node, re-used forms. The records grow by tens of words per page. Persisted S₁ records carry
  the journals. A record without them (an older S₁) counts as "touched everything", so the
  rule does not apply.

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
  10061 at page 1075). That is a real difference the TeX side holds, not an object number;
  #2834 does not converge until it is explained. It is outside this rule.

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
