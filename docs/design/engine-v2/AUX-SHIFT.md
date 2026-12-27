# AUX-SHIFT: converging when only `.aux`-defined meanings changed

Lane **incr-8** (2026-12-26), after incr-7's finding on #2834. This note extends DESIGN.md §5.3
(restart and converge) and §5.5 (L5 read-sets). DESIGN.md stays the source of truth: where the
two disagree, DESIGN.md wins and this note is wrong.

Figures marked **measured** were taken on the Mac (release builds, `flashtex-host iserve`, the
outputs compared byte for byte with a cold compile of the same files). Figures marked **belief**
are not measured.

## 1. The problem

An edit that adds or removes a page changes the page count the `.aux` stores
(`\gdef\@abspage@last{592}`) and the labels that count pages (`\r@LastPage`, lastpage's
`\lastpage@lastpage`). The second pass reads the new `.aux`; L5 restarts it at the first read of
a changed entry. On *Infinite Descent* that read is on page 1: the LaTeX kernel compares the
count with the page number at every shipout (`latex.ltx`, `\int_compare:nNnT \@abspage@last =
\g_shipout_readonly_int`). Every convergence test then found the old run's states holding the old
count, and the second pass typeset the whole book again (**measured**: 12.6 s of a 12.9 s compile
for two pages added near the end, against 0.33 s for the first pass). A first open's third pass
does the same for the label pages its second pass moved (lane open-2: 34 s of 89 s on ×2).

## 2. The rule

Let the convergence test at old checkpoint *k* find that the states differ only in the meanings
of **flagged** control sequences (§3), each a macro of the same type in both states, its body
held by that control sequence alone. The old run's future from *k*, run on the new state, does
what it did on the old one, with the new meanings in place of the old, up to its first interval
that

- **sees** one of them: any use of the meaning other than the two below, and any assignment to it;
- **compares** one with an answer its new value would change; or
- did not **track** one (the journal of §3 cannot say).

The two uses that are not seeing:

- **Token only.** A read while a macro's arguments are matched or a conditional's skipped text is
  passed (`scanner_status` `matching`, `skipping`), or by `id_lookup` (`\csname`, `\ifcsname`):
  these use the token and, through `\outer`, the type, which is the same in both states.
  `\csname`'s later use of the meaning is a `get_next` read of its own.
- **An outcome.** The macro's body is decimal digits, it is expanded, and one `scan_int` consumes
  exactly those digits, directly or through a `\numexpr` of that one factor, as an operand of
  `\ifnum`. The journal keeps the relation, the other operand and the answer; under the new value
  (also digits, at most 2^31-1) the comparison gives the same answer, or the interval is a barrier.

That interval is a barrier like a moved line number (`Obs::rerun_point`): the old run's pages are
kept up to the last page checkpoint before it, and the run goes on live from there and tests
convergence again (RECONVERGE.md).

## 3. The journal (`changes/auxshift.ch`, `src/auxread.rs`)

**Flagged names.** At the `.aux` close, the control sequences whose `eqtb` word the `.aux` read
changed (multi-letter names). Then the target of every `\edef` or `\xdef` whose body saw a
flagged name is flagged too (*derived*: `\PreviousTotalPages`). So is every name a restore's
correction puts in that the set lacks (`flag_patched`): an `.aux` a stopped compile cut short
has no page count, and the pass that puts it in closes no `.aux` read. A set of flagged names
has an id (a hash of names and slots); the sets live for the process (`SETS`), and the flagged
slots are a bitmap outside the word space (`Globals::host.ax`), put back from the id at every
restore, jump and reattach (`lineshift::restore`). A flagged name's `rs_seen` stays false, so
every read reaches `flashtex_cs_read`/`flashtex_id_read`.

**Per interval**, in the line record (`lineshift::Rec`, so that it follows the checkpoints
through every restore, jump, pass and thinning as the line, object and register journals do):
`names` seen; `outs`, the comparisons; `gens`, the sets the interval tracked throughout (the set
at its start: a name derived during an interval is not tracked by it); `gen`, the set at its end.

A name is journaled once an interval (`auxread::Held`, cleared at every checkpoint and
restore): LaTeX's scratch macros are flagged too, since the `.aux` read changes them, and a page
reads those thousands of times. Without it an ordinary key in *Infinite Descent* cost 4 to 6%
more instructions.

**The outcome hooks** run only while a digit macro's read waits (`ax_armed`):

- `ax_note` (the read): the body is digits and `\tracingmacros` is off: the read waits, with the
  body's head and digit nodes; otherwise it is seen. A waiting read that is not compared by the
  next read of a flagged name or the next checkpoint is seen.
- `scan_int`: each digit of a decimal constant without a radix prefix is checked to be the
  waiting body's next, read from that body's input level (`macro`, the body's head, the control
  sequence as its name), the first also when `scan_expr` backed it up (`ax_back_pre`,
  `ax_backed`: the backed-up node is the one `back_input` made of the token just read from the
  body). The value is tagged when all its digits are the body's, all of them, in order.
- `scan_expr`: one factor and no subexpression: the result keeps the factor's tag.
- `\ifnum`: the operands' tags; one of them the waiting read's: the comparison is journaled, and
  the read is done.

## 4. The test (`crate::incr`, `crate::iso`)

`aux_exempt` collects the flagged slots whose `eqtb` word differs, and those whose word is the
same but whose body has a differing node (a body rebuilt at the same place); each a macro of the
same type in both states with a different meaning, saved by no open group and marked by no
line or register journal. `iso::with_exempt` leaves their bodies out of the structural walk
(each must be held only by its control sequence). `auxread::first_read` finds the barrier from
the old run's records after *k*, with the new values of the digit macros.

**A checkpoint that already holds a correction.** After a jump (§5) every kept checkpoint holds
new meanings that only a restore puts in, so its stored state is not what the old run's later
pages saw. `Obs::patched_at` gives the correction, and `aux_exempt` works with three meanings of
each flagged name: the *stored* one, the one *seen* (the correction over the stored one) and the
*live* one. The entry is left out of the walk when stored and live differ; it is new for the
barrier and the jump when seen and live differ. An edit undone gives stored = live and
seen != live: nothing to leave out, but the later reads still count. The test refuses a held
meaning it cannot compare exactly (a name no longer flagged, a shared body, a saved or marked
one, another type, a local one), and it refuses a corrected checkpoint for which this comparison
did not run. Refusing every corrected checkpoint, as L5 alone did, made the first plain key
after a catch-up typeset the rest of the document.

## 5. The jump

The new meanings go into every kept state from *k* to the barrier's checkpoint (or the run's
end) through `defpatch`, which a restore of one of them applies (`readset::apply_patch`), as L5
does for the checkpoints before its restart point. `patch_kept` keeps one composed correction per
checkpoint and shares it between the checkpoints that held the same ones.

**When.** From the first jump on, the document before the pass is gone, and the pass cannot be given
up any more. Stopped by a key typed further on, it could not converge before the file typed in
either, and typeset every page up to there first (*Infinite Descent*, 170 pages further on: 1.6 to
2 s). So a pass jumps only when little is left: the stretches of the old run that read a changed
name have at most 40 pages together, each stretch counted as 5 more (`Obs::work_after`). From then
on newer work waits for its end, about 0.3 s (`Obs::sees_out`). Until then it typesets live, and a
key gives it up as it does a pass without this rule. `FLASHTEX_AUX_JOIN_LEFT` sets another limit.

## 6. Native writers

BOX-MEMO and intrinsic replays report their recorded reads through `flashtex_cs_read`
(seen), and their assignments go through `eq_define` (seen).

## 7. Soundness

Let O and N be the states at *k*. Outside the flagged meanings they are equal (the rest of the
test). Step through the old run's future from O and from N together, up to the barrier. A step
that touches no flagged name reads equal values and does the same. A token-only read reads the
same token and type. An outcome read pushes the body (a different list of digits, allocating
nothing), its digits go into one `scan_int` and nowhere else (the level is consumed whole, then
popped), the `\ifnum` answers the same; no other step is possible on that level. No assignment
to a flagged name happens before the barrier. So each kept state is the old run's with the new
meanings, which is what the jump builds.

## 8. Tests

`tests/incremental.rs`, `changed_aux_entries_converge`: 40 pages, a page added on page 36 and
removed again, an edit on page 10 in between (a restore of a state the jump rewrote); every
compile equals scratch runs. Variants: nothing else reads the count (no barrier before the last
pages); `\ifnum` with the same answer (none); with another answer, `\@abspage@last` typeset,
`\PreviousTotalPages` typeset (a barrier at page 20); a label that moves and its `\pageref` on
page 34 (a barrier there). With `FLASHTEX_AUX_SHIFT=0` no variant's second pass keeps pages.
The plain edits in between are one pass of fewer than 12 pages.

- `the_first_key_after_a_catch_up_typesets_a_few_pages`: a key before, just after and far after
  the page that was added, after the catch-up and after the undo's: fewer than 10 pages each.
- `a_key_during_the_catch_up_equals_scratch_runs`: the second pass stopped at every point
  before its first jump, then a key or the undo; not stopped after it.
- `a_second_pass_with_much_left_does_not_jump_yet`: 22 stretches that read a label that moves; the
  first jump comes after page 50.
- `every_read_of_a_changed_aux_entry_is_seen`: 27 ways to read an entry whose value goes from 99
  to 100, each a barrier.
- `packages_that_read_the_aux_equal_scratch_runs`: `\include`, lastpage, varioref, hyperref,
  cleveref, a bibliography and a list of figures in one book.

## 9. Effect (measured)

Release build, Mac, `flashtex-host iserve`; an edit adding two pages near the end of
`book/latex/latex.tex` (`\clearpage\null\clearpage` twice), then its undo. Seconds per pass.
Every compile's PDF, log and `.aux` equal a cold compile's of the same files.

| Document, edit | before (pass 1, pass 2) | after (pass 1, pass 2) |
|---|---|---|
| infdesc (592 pages), add 2 pages | 0.33, 12.6 | 0.30, 0.39 |
| infdesc, undo | 0.17, 12.6 | 0.27, 0.35 |
| infdesc ×2 (1,152 pages), add 2 pages | 17.8, 41.4 | 17.7, 37.5 |
| infdesc ×2, undo | 24.3, 43.3 | 19.7, 35.7 |

The same edits with the output folder outside the project, as the app has it, counted in pages
typeset by all passes together (2026-12-27; "before" is main with #3226):

| infdesc, two pages added, taken out, added, taken out | before | after |
|---|---|---|
| near the end (`book/latex/latex.tex`) | 618, 614, 618, 614 | 46, 52, 56, 52 |
| in the middle (`book/number-theory/divisibility.tex`) | 944, 940, 944, 940 | 772, 772, 777, 772 |

The first key after such an edit typesets 4 to 13 pages, before, just after and far after it. An
ordinary key costs 1.0% to 1.8% more instructions.

On ×2 the second pass still typesets most of the second copy: its labels' pages move, and the
`\ref`s on nearly every page see them (§10). A first open of ×2 is unchanged for the same
reason: its third pass restarts at page 0 for 2,880 label entries, keeps the first 20 pages, and
then finds a `\ref` of a moved label in nearly every interval (pass 3: 44.4 s and 39.1 s with
AUX-SHIFT, 43.2 s and 44.0 s without, alternating runs at a load average of 17 to 25: no change
the noise would show).

## 10. Gaps

- `\ifcase`, `\ifodd`, `\ifdim`, `\numexpr` with operators, and a digit macro typeset or written
  are seen.
- A label's entry (`\r@...`: number, page, title, anchor) is one meaning: a `\ref` that uses
  only the number sees the page too. On a book whose page count changed near the start, every
  `\ref` after it is a barrier. Tracking which part of the body reaches the page would need the
  journal to follow tokens through macro arguments (`\@firstoffive`).
- An added or removed label is not covered: the hash table changes, and the pass typesets on.
- A checkpoint that holds a correction is not saved for a warm reopen until it is typeset again.
- `\def` bodies (scanned without expansion) see the names in them.
