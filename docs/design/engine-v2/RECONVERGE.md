# RECONVERGE: converging again after a barrier

Lane incr-6, #2834. Code: `Session::reconverge_from` and the jump in `Session::after_run`
(`crates/flashtex-engine/src/incr.rs`). Test: `a_run_converges_again_after_a_barrier`
(`tests/incremental.rs`).

## 1. The problem

A convergence (DESIGN.md §5.3) keeps the old run's pages from the convergence point on, up to
the first barrier the old run meets later (`Obs::rerun_point`): an external effect whose inputs
changed, a read of a file the new run wrote, a moved line number, an object a renumbering
touches (OBJ-RENUMBER.md §3 item 5), a shifted register read another way (REG-SHIFT.md §5).
From the last page checkpoint before the barrier, `m`, the run used to go on live to the end of
the document and test nothing more.

On *Infinite Descent* x2 (1152 pages) every page-break edit in the first copy met such a barrier
in the second copy: the second copy places a destination the edit renumbered (old page 924), or
runs makeindex on an `.idx` with other page numbers (old page 1134). Everything after it was
typeset again: 228 pages for a `\vspace`, 364 for a `\newpage`.

A barrier is one place where the old run's future differs. A few pages after it, the two runs
usually agree again.

## 2. The rule

After a convergence at `k` whose old run meets a barrier, the jump puts its corrections into the
kept states from `k` up to `m` only, not into the old run's states after `m`. The run then goes
on live from `m` as a restart at `m` would (`incremental`, with the same old run), and tests
convergence again with the old run's checkpoints after `m`. When one of those tests passes, its
jump keeps the old run's pages from there, and so on: up to 64 times in one pass.

What the jump bounds to `[k, m]`:

- OBJ-RENUMBER's words (`Arena::set_upto`, each later pool stretch's too) and the `avl` entries
  in the records (`patch_records_upto`);
- REG-SHIFT's register value and digits, and the records' marks (`regshift::apply`'s `upto`);
- AUX-SHIFT's new meanings (`patch_kept`; AUX-SHIFT.md §5);
- the memory debt (#2309), and the diagnostics notes' line numbers (`move_lines_in`).

What it still puts into every later state, since it holds whatever the old run does:

- input positions (`redo_to_remapped_with`) and the records' output lengths;
- PDF file positions: the states after `m` get the jump's position step without its line
  shifts, and without the position overrides of the rows OBJ-RENUMBER puts in
  (`objrows::overrides_outside`: there the old run's states hold their own objects);
- the font characters used and `history`: every state from the convergence point on, those after
  the barrier too, holds them as they are for the document now (`Globals::carry_used_chars`,
  `src/marks.rs`: a character the new run lost is out of them up to its next use).

The run after the barrier takes from the run before it what describes the old run's end and the
edits (`Carry`): the line shifts as resolved at the first restart, the old run's end counts
(`last_byte_reads`, `matrix_uses`, `unset_reads`, its external effects), and the files that
changed while a run was stopped. Its edits are edits of nothing at each edit's end in the new
file: the old run's later input positions are the new file's already, so a test passes only
where they are past the change and equal.

## 3. Soundness

The old run's checkpoints after `m` are its own states, as it computed them, but for
corrections that hold for any state of it (positions in files whose bytes moved, the characters
used so far, `history`). A convergence test with one of them compares it with the live state as
the first test compared its own pair, and finds every difference again: a renumbering, a
shifted register, a moved line. What it then keeps is the old run's future from there, so the
same argument as for the first convergence applies, with three things a state does not hold:

1. **Files before the restart point.** `written_same` compares a file the runs write only from
   the restart point on, taking the bytes before it as equal. Before `m` they are the spliced
   file's: the new run's up to `k`, then the old run's. The old run's later external effects read
   the old run's own bytes there. So the output files open at `k` whose bytes up to `k` differ
   from the old run's (and the PDF file) are never "written the same" in the later tests
   (`Obs::recon_dirty`). On *infdesc-x2* the `\newpage` edit changes page numbers in the `.idx`
   before `k`; without this rule the second copy's index kept the old page numbers.
2. **Marked lists made before the barrier.** REG-SHIFT rewrote the digits of a list made before
   `m` in the states up to `m` only. In the old run's later states those cells after the list's
   first still hold the old digits. `toks_first`'s walk leaves macro bodies out and holds that
   only a body's first cell can change while anything refers to it, which a bounded rewrite
   breaks. It now walks every marked body (`iso::marked_head`), so the digits are compared and
   paired, and `regshift::analyze` checks the shift as for the first test.
3. **Line shifts.** The later states keep the old run's line numbers; the next test reads them
   through the same shifts as the first, and its jump puts its own shifts in from its
   convergence point.

Not done after a dormant line (READ-TRACK's corrections reach every later state), in an S₁
fill, after a preempted old run, or when an edit's place is not known.

## 4. Fixes found on the way

- `toks_first` walks again after the walk without the bodies fails, and REG-SHIFT's findings of
  the first walk were kept: every register was found twice ("`\count366` paired twice"), and
  the test failed. `iso::regshift_forget` clears them before a second walk. Under
  `FLASHTEX_TOKS_WALK=check`, which walks twice every time, REG-SHIFT never converged.

## 5. Effect on #2834 (measured, Mac, release, `flashtex-host iserve` on *infdesc-x2*)

Pages typeset = pages before each convergence + pages typeset live to the end.

| Edit | before | after | where it converged again |
|---|---:|---:|---|
| `\vspace{1cm}` at the start of series-sums.tex l.99 | 10 + 228 = 238 | 30 | 924 → 942, 1068 → 1070 |
| its undo | 9 + 228 = 237 | 29 | 924 → 942, 1068 → 1070 |
| `\newpage` there, pass 1 | 34 + 364 = 398 | 98 | 788 → 794, 904 → 920, 924 → 950, 1068 → 1072, 1134 → 1146 |

Each PDF equals the one with `FLASHTEX_RECONVERGE=0` (and that one a scratch run's).

## 6. Tests

`a_run_converges_again_after_a_barrier`, four documents, each edited on page 3 and moved back;
each converges again past page 20 and every compile equals scratch runs:

| Document | Barrier on page 20 | Mutation it catches |
|---|---|---|
| `recon_index_doc` | a link to a renumbered destination; makeindex on page 30 reads the edited entry | without `recon_dirty`: the PDF differs from scratch (the old index) |
| `renumber_doc(Link)` | the same link | — |
| `regshift_doc(Typeset)` | the shifted counter typeset | without `marked_head`: no convergence past page 20 |
| `regshift_doc(Copy)` | names made from it typeset | as `Typeset` |

`FLASHTEX_RECONVERGE=0` turns the rule off.
