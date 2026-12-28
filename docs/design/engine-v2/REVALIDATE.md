# READ-REVALIDATE: a read that left nothing behind does not hold the restart point back

This is the lane's design note. It extends DESIGN.md §5.3 (restart and converge). DESIGN.md
remains the source of truth: where the two disagree, DESIGN.md wins and this note is wrong. The
code is in `crates/flashtex-engine/src/revalidate.rs`, with the hooks in `incr.rs`
(`Session::revalidation`, `Obs::probe_test`, and the second restart in `Session::incremental`).

## 1. The problem (measured by lane FOCUS-CHAPTER, `docs/evidence/focus-chapter-2026-10-09/`)

#1724 made `\pdffilesize` and `\pdffilemoddate` reads of the whole file. That was required:
before it, a size kept in a macro outlived a change of the file. But LaTeX's `\include` and
`\includeonly` name each chapter through expl3's `\file_full_name:n`
(`expl3-code.tex` ~12560–12668), which calls `\pdffilesize` of the chapter for two things only:
- to test that the size is not blank;
- to compare `size(name.tex)` with `size(name)`, which is the same file.

Since #1724, every checkpoint after that read has "consumed" the chapter (§5.3: a restart point
consumed nothing changed). So an edit deep in a chapter restarts at the chapter's start: on a
986-page book, at page 478 for an edit on page 488. The focused job (`\includeonly`) restarts
at S₀, and its keystrokes lost their gain (edited page p50 104 ms).

## 2. The rule

Let **P0** be the restart point the ordinary test finds.

- **P1** is the first of these that serves: the old run's read points after P0 (§6.2), then its
  first page checkpoint after P0, which must lie within `revalidate::MAX_PAGES` = 2 pages of P0.
- **The window** is the reads the old run made between P0 and P1. They are the only part of the
  read journal the rule may set aside.
- **P2** is the newest checkpoint after P1 that meets both conditions:
  - it passes `consumed_nothing_changed` with the window left out (`window_journal` blanks
    those entries, keeping every index);
  - every stream it has open on a changed file is still before that file's change
    (`streams_before_edits`).

  P2 must be after P1, and at least one page past it when P1 is a page checkpoint; otherwise
  there is nothing to gain.

The restart at P2 may meet another read that holds it back, and then has a window of its own, up
to `revalidate::MAX_CHAIN` = 4 in one compile.

The run restarts at P0, as before. At P1 it compares itself with the old run's checkpoint P1,
which the restore at P0 detached into the pending branch. The comparison has two parts.

1. **Everything outside the engine's state** (`revalidate::same_since`):
   - every input stream at the same offset with the same lookahead, and every stream on a changed
     file still before the change;
   - every output stream (the PDF, the log, the `.aux` and other `\write` files) the same length,
     at its end, with the **same bytes since P0** (`pending_old_bytes`);
   - the terminal the same bytes since P0;
   - the same number of diagnostics notes and of external effects (`\write18`,
     `\pdfelapsedtime`);
   - the same read journal since P0: files (with their closes and the times read), lookups and
     outputs opened. After the second restart the journal is the old run's, so it must be this
     run's as well.
2. **The engine's state**, compared exactly as the convergence test compares it (§5.3 (c), (d)):
   - `cstate.same_as`, for pdfTeX's C parts;
   - `same_words` over the whole word space. It applies the convergence test's dead-word rules,
     the structural comparison (`crate::iso`) and the line shift. This covers the hash table and
     eqtb, so every control sequence l3 defines as it goes (`\__file_seen_...`, `\l__file_*`) is
     compared, along with every macro, register, box and token list.

   One difference from convergence: where `same_words` finds characters only one of the two runs
   has shipped (`marks::Changed`, which a jump carries into the old states), the comparison fails
   instead. The old states after P1 are kept as they are, with their journal of used characters, so
   the two runs must also have used the same characters between P0 and P1.

If both parts are equal, the run is abandoned (`Globals::reattach_pending`, the pending branch
back in place) and the compile restarts at **P2**, exactly as an ordinary restart there would
(`incremental`, with the old future kept for convergence). If either part differs, the run goes
on from P1 as the ordinary restart at P0. The work done so far is that restart's own, so nothing
is lost.

## 3. Why it is sound

The engine is deterministic: its state plus the bytes it reads next decide everything after.

- **At P1.** If the new run's state equals the old run's there, and so do the outputs and the
  journal, then the new run from P1 on does what the old run did, as long as it reads the same
  bytes.
- **From P1 to P2.** The old run read only what the new text has unchanged:
  - every read entry after P1 passes the ordinary rule;
  - every stream on a changed file is still before the change at P2;
  - lookups whose answer changed are after P2, by the ordinary `bad_lookup` rule. A changed lookup
    inside the window disables revalidation, because whether another one follows is unknown.

  So the old run's state at P2 is the new run's state at P2.
- **Before P1.** The reads in the window were re-executed by the new run against the new files.
  Whatever they did is in the new run's state, outputs, terminal and journal at P1, and those
  were compared.

The size, or a file date, kept in a macro, typeset on a page, or written to the log or the
`.aux` shows up in one of these, so the comparison fails. Where l3 only tested the size and
dropped it, nothing differs.

## 4. Cost and bounds

- **When it holds:** the pages from P0 to P1 (at most 2) are typeset twice. Add the comparison
  (the convergence test's 2–10 ms), the reattach (≤ 3 ms) and the restore at P2.
- **When it fails:** only the comparison is extra.
- **When there is no window**, which is every compile whose restart point is not held back by a
  read in the window, the cost is one journal clone and a binary search. Both are
  sub-millisecond.
- `FLASHTEX_REVALIDATE=off` turns the rule off.

## 5. Tests and evidence

- **The cases:** `tests/incremental.rs::a_size_read_that_left_nothing_does_not_hold_the_restart_back`
  is an `\include` book with edits deep in chapter 3. Every compile equals scratch runs.

  | case | revalidated |
  |---|---|
  | only `\include`'s lookup | true |
  | the size compared with `\ifnum` | true |
  | typeset on the chapter's first page (the state is equal; the page bytes differ) | false |
  | written to the log with `\typeout` (only the log and terminal differ) | false |
  | kept in a macro printed later | false |
  | the chapter's date kept | false |
  | typeset on a page of its own before the chapter (the second read, `\include`'s, is outside the window) | no window |

- **Each comparison is needed.** With the state comparison disabled, "kept" gives a PDF unlike
  scratch. With the output and terminal comparisons disabled, "written to the log" gives a log
  unlike scratch.
- **Evidence:** the measurements and sweeps are in the pull request.

## 6. Revision 2: the comparison at a read point (lane LATE-EDIT, 2026-11-01)

### 6.1 The problem (measured)

*Infinite Descent* ×2, a letter on its late page (0-based 887, `x2/book/real-numbers/inequalities.tex`
line 110; t7's `letter@x2-late`). The section is `\input` just after a `\newpage`, so P0 is the
page checkpoint before the `\input` and P1 is the end of the section's first page.

- **Every keystroke typeset that page again** (a TikZ number line and a list), compared the whole
  state at its end, reattached, and only then restarted near the edit. The host's DONE
  `stages.edited_instr_k`, counted from the last restore, showed 205 M instructions to the edited
  page. From the compile's start (`stages.to_edited_instr_k`, added here) it was about
  1,070 M (M5 Pro, loaded; instruction counts do not move with load).
- **The keystroke after the first at a new place** failed the comparison on a destination's unset
  words (§6.3) and went on from P0: 7 pages re-typeset and about 2 G instructions to the edited
  page.

### 6.2 P1 at a read point

- **The point.** `Point::FileRead` is a checkpoint taken at the first `build_page` after the body
  read one of the user's files whole for a value (`\pdffilesize`, `\pdffilemoddate`;
  `Globals::note_value_read`), whatever the time since the last checkpoint. Both runs reach it at
  the same place when they run alike: it depends on nothing but what the run did. Retention
  (`thin`) keeps these checkpoints as it keeps the preamble's line checkpoints. Only the first
  `FILE_READ_POINTS` = 4 whole reads of a file ask for one (the journal, cut back at every
  restore, counts them), so a document that reads a size in a loop keeps a few per file; LaTeX
  takes a file's size once or twice per `\input` or `\include`. The engine's own outputs (the
  `.aux` and `.toc` that `\end{document}` and `\tableofcontents` read; `system::is_own_output`)
  ask for none: what a run reads of one changes with every pass.
- **The rule.** The candidates for P1 are, in order, the old run's read points between P0 and the
  page checkpoint, then the page checkpoint, as before. The first candidate for which the window
  P0..P1 covers the changed file's reads (P1 passes `consumed_nothing_changed` with it left out)
  and some later checkpoint P2 passes too is taken.
- **The comparison** is the same as at a page (§2): the outputs, terminal and journal since P0,
  the C parts, the whole word space. The new run's read point with as many reads made as the old
  run's P1 had is the place compared (`Probe::at`); one with more reads, or a shipout, before it
  ends the probe as a failed comparison, and the run goes on from P0 as an ordinary restart.
- **Why it is as sound.** §3 holds for any checkpoint both runs take at the same point of their
  execution; a page's end was only the first such point the old run kept. A read point is
  another: if the runs reached it differently, the comparison of input positions, journal and
  state fails.

Also: when no word of the space differs and the only chunks either run wrote since P0 that the
comparison has not compared are the display list's side table's, those chunks are compared word
for word (`same_words`). Equal, every node's source position is the old run's, which is all the
structural comparison would check; its walk of the live structures took 15 ms there with nothing
to explain.

### 6.3 A destination's unset words

`\pdfdest` leaves the words `do_dest` writes at the shipout unset: they hold whatever the memory
held, which differs between runs that allocated differently (`crate::iso`). They are read only
with a `\pdfsetmatrix` in effect (`matrix_uses` counts each time `matrixused` is true).

Revision 2 left them out of the comparison when the old run's record at P2 had the same
`matrix_uses` as at P1. **That was unsound (review of #1908, lane REVIEW).** From P2 the run is
live from the old run's state, with the old run's words in every destination still in it. A
destination kept past P2 (in a box register, a float) and shipped later under a matrix reads them,
where a scratch run reads its own. `a_kept_destination_shipped_under_a_matrix_after_a_revalidation`
measured `/XYZ 160.667` against scratch's `-3920.03`, in two cases:

- the old run had the matrix after P2;
- no run had a matrix until the edit put one in.

The second case means no check of the old run can tell whether the words are dead. #1925
compared them again; §8 replaces that with a detector, and revision 2's rule holds again.

### 6.4 Tests

- `a_size_read_that_left_nothing_does_not_hold_the_restart_back`: the cases that held still hold,
  now at the read point (`revalidated_at_read`). Where the chapter itself reads its size again
  at its start, the first window can now hold at the read point after `\include`'s read, and a
  second window, from there, fails at the chapter's own read; whether a checkpoint lies between
  the two reads depends on the segment checkpoints' timing, so those cases are allowed either
  way. Every compile equals scratch runs.
- `a_revalidation_leaves_out_what_a_destination_never_set`: a destination kept in a box register
  past the comparison, made where a scratch box of the size's parity was dropped; every keystroke
  revalidates, and with a matrix in effect after the comparison none does.
- `a_kept_destination_shipped_under_a_matrix_after_a_revalidation` (review of #1908): the same
  destination shipped after the edit under a half turn, the matrix there before the edit or put in
  by it; every compile equals scratch runs.

## 7. Line shifts at a revalidated restart point (lane LOG-PARITY, #1896)

An edit that moves lines (DESIGN.md §5.3 rule (c), `crate::lineshift`) is compared at `P1` with
its shift: a line the state holds (a group's, a paragraph's, a conditional's) of the edited file
from the shift's `after` on must be the old run's + δ. The restart at `P2` restored the old run's
state unchanged, which is right only while no such line exists there. A chain of windows makes
one: the first restarts in the edited file's first reading, before the edit; the next holds over
the end of that reading (past the edit) and the whole read of a second reading, and restarts in
the second, before its edit. The group the first reading began below the edit then kept its old
line, and the log printed it at `\end` (`### semi simple group (level 1) entered at line 121`;
a scratch run 122).

- **The correction** (`Session::held_shifts`, after the reattach). Every old checkpoint from `P0`
  to `P2` where each stream on an edited file is before its edit (`streams_before_edits`, as `P2`
  is) and the shift can be put right (`Shift::dirty`) owes the held lines' shift
  (`Shift::held_only`: no input level's line moves, since those levels are before the edit). It
  goes into the checkpoint's `Reloc`, so every restore applies it, `P2`'s first. The other
  checkpoints are dropped, as a convergence drops the dirty ones. The old run's diagnostics from
  `P0` to `P2` move too (`diag::move_lines_in`).
- **The barrier.** What the old run read or printed of a moved line in (`P1`, `P2`] is not put
  right: the comparison fails then, as `line_barrier` stops a convergence's reuse. So does a dirty
  `P2`.
- **At a read point** the comparison corrects the old run's lines by that checkpoint's `Reloc`, as
  at a page (#1895's first fix, lost in its revert).
- **Test:** `a_revalidated_restart_in_a_second_reading_moves_the_first_readings_lines`, with one
  name and with two (a link), each newline followed by an edit late in the document that
  restarts from the corrected checkpoints. Every compile equals scratch runs.

## 8. Memory a scratch run would hold otherwise (lane REVIEW, 2026-11-01)

### 8.1 The problem (measured)

pdfTeX reads words it never set in one place only (`crate::iso`): `do_dest` under a
`\pdfsetmatrix` passes a destination's width, height and depth to `set_rect_dimens`, and
`\pdfdest` sets those for `fitr` only. The other kinds hold whatever the variable-size memory held
before `get_node`. A run whose memory differs from a scratch run's there ships other coordinates.
Three ways reach such a read, each measured against scratch runs:

- **READ-REVALIDATE** (§6.3): `/XYZ 160.667` against `-3920.03`.
- **The convergence test.** It leaves the words out when the old run's future has no matrix in
  effect. The jump keeps the old run's checkpoints, and a later compile that puts a matrix around a
  kept destination's shipout restarts at one of them. Measured: the PDF was 71,965 bytes against
  scratch's 71,964.
- **A BOX-MEMO replay.** It neither makes nor frees its call's scratch nodes, so a destination
  made next lies where the normal path's scratch box was. In INITEX with `FLASHTEX_BOXMEMO=on`
  the PDF was 2,767 bytes against 2,779 with it off. In the host the PDF was 60,486 bytes against
  60,481.

### 8.2 The detector

- **The mark.** `pdftex::garbage` says that this run's memory may hold, in such words, what a
  scratch run would not. It is part of every checkpoint's host record (`ExtRecord::garbage`),
  so restores, the convergence jump, persisted S₀ and S₁ carry it. Two things set it:
  - a comparison that held while the variable-size memory differed (`same_words`'s
    `LO_DIFFERED`): free cells, dead cells, nodes at other addresses, a destination's unset
    words, `rover`. It marks the old run's records and end (`Globals::taint_pending`,
    `carry_garbage`), which the compile goes on from;
  - a BOX-MEMO replay (`bm_replay`).

  One-word memory (`hi_mem_min` on) is left out, because a one-word node is
    written whole when it is made.
- **The read.** changes/checkpoint.ch makes `do_dest`'s three `matrixused` calls
  `flashtex_dest_matrixused`. When a matrix is in effect, that call counts the read
  (`pdftex::unset_reads`, also in the record) and, with the mark set, flags it.
- **The redo.** A pass that flagged a read is run again from the format
  (`Session::garbage_redo`, `cold_reason` "a destination's unset words were read ..."), with
  BOX-MEMO off for the rest of the session so that later compiles do not redo themselves again.
  A run from the format clears the mark.
- **What the comparisons keep without running it.** The pages of the old run a comparison keeps
  are not run again, so they cannot flag a read:
  - the convergence test, which keeps the old run's pages to its end, fails when the memory
    differed and the old run read such words after the convergence point;
  - READ-REVALIDATE, which keeps them from P1 to P2, fails when the old run read such words after
    P1, there or later: the run from P2 would likely read them too and redo the compile, while the
    run from P0 has a scratch run's memory.

### 8.3 Free cells (suspected, not reproduced)

A comparison that drops free cells differing between the runs, and a destination allocated there
later, is the same read. A probe of 8 documents (four scratch boxes toggled before a page break,
two places of destinations under a matrix after it) converged every time and equalled scratch.
Every free cell those comparisons dropped lay in one-word memory, which no unset word comes from.
Variable-size differences, should any arise, set the mark like any other.

### 8.4 A line's unset glue

With font expansion on (`\pdfadjustspacing`, microtype's default), pdfTeX leaves a second kind of
word unset. `hpack` works out how far a line's fonts must stretch or shrink and returns, counting
on packing the line again; when that ratio rounds to 0 it does not, and the line's `glue_sign`,
`glue_order` and `glue_set` stay what its node held before. The line is then output with them.

Here there is no redo: such lines are too common for a run from the format each time (126 in a
document made of nearly full lines). The preview sets them without stretch or shrink instead
(changes/unsetglue.ch, `flashtex_glue_unset`), so they do not depend on the edits before. An export
and the command line keep pdfTeX's words. A run there that replayed a call before it read any (D9,
or BOX-MEMO switched on) starts over at its end without replays (`capacity::note_unset`), and so
does one that read a destination's unset words. That would make many exports run twice (2406.11852v2: 10
to 19 s), so D9 does not replay there while font expansion is on (`flashtex_intr_call`). It saves
nothing on such a document unless siunitx is loaded, where it saves about 1 ms per heading.

**So the preview can differ from the PDF on such a line, where pdfTeX itself outputs a leftover.**
Counted in from-scratch exports on 12-27 (each equal to TeX Live's PDF): one such line in 39 pages
of ordinary generated text and one in 2406.11852v2, neither visibly different; none in HW1, the
21-242 practice sheet, the circuits exam, 2402.16428v3 and Infinite Descent; 126 in a document made
to provoke them, 7 with a leftover that is not zero, 1 visibly different.

Tests (tests/boxmemo.rs): `a_line_whose_glue_pdftex_leaves_unset_does_not_show_a_replay`,
`a_command_line_run_that_reads_unset_glue_after_a_replay_starts_over`.

### 8.5 Tests

All of these equal scratch runs:

- `a_kept_destination_shipped_under_a_matrix_after_a_revalidation`: in (a) of §6.3 the
  revalidation fails and the run goes on from P0. (b) is redone from the format. The keystrokes
  between them, with no matrix, revalidate.
- `a_destination_kept_past_a_convergence_shipped_later_under_a_matrix`: converges, and the next
  compile, which puts the matrix in, is redone.
- `a_destination_shipped_under_a_matrix_after_a_box_memo_replay`: redone, then BOX-MEMO stays off.
- `a_revalidation_leaves_out_what_a_destination_never_set` holds again (§6.4).
- `a_link_broken_across_lines_does_not_stop_convergence`,
  `beamer_navigation_actions_converge` and `beamer_fragile_frames_restart_near_and_converge`
  still converge.

Each of the three failed without the redo (verified with the redo switched off; (a) then still
revalidated).

**Outside a host session** (`FLASHTEX_BOXMEMO=on` on the command line, a developer mode) nothing
redoes the run. Such a read after a replay still differs from a run with BOX-MEMO off.

## 9. Revision 5: the first key far from the last one (lane INF-FIRST, 2026-12-26)

The first key typed at a place in *Infinite Descent* (592 pages) that nothing was typed near
before restarted up to 17 pages before its own page. A checkpoint near the edit was there each
time: the revalidation that would have let the run restart from it failed, for two reasons that
were not differences between the runs.

- **P0 a page before the read's page.** Far from the retention cursor one page checkpoint in
  `far` = 2 is kept (DESIGN.md §5.2), so for one parity P0 lies a page before the page whose
  shipout precedes the read of the chapter's size. A read point "after page *n*" (§6.2) comes
  after page *n*'s own shipout; the probe gave up at that shipout ("past the old run's read
  point"). It now waits for the read point through page *n* and gives up at page *n* + 1.
- **`link(hold_head)`.** Like `link(temp_head)` it is dead between two commands and was still
  walked as a list of nodes. After a page it most often points at the last template of the
  running head's alignment (`fire_up` nulls it, the output routine's `\halign` sets it): token
  cells, whose source positions in the display list's side table are what the memory held before
  (tokens are given none). The states were the same and the comparison failed with "a node's
  source position differs". `iso.rs` (`roots`) gives, use by use, why nothing reads it before
  writing it. The convergence test shares the comparison, so it converges sooner too.

With only those two, P0 stayed a page early for one parity, and every key in such a chapter
typeset that page before the comparison (on the ×2 book's modular-arithmetic chapter 572 M
instructions a key instead of 316 M; before, the failed first key had left checkpoints there).
Retention (`thin`) now keeps the page checkpoint just before each read point, as it keeps the
read point: the two are used together. It does not depend on the parity any more.

Tests: `a_far_revalidation_starts_at_the_page_before_the_read` (both parities) and
`a_running_heads_template_on_a_scratch_head_does_not_hold_convergence`.

## 10. The comparison after the run (lane INF-STEADY, 2026-12-26)

On a book whose chapters are read with `\include`, every keystroke made the comparison of §2
before it restarted near the edit: a restore to P0, the window to P1, the comparison and the old
run back, all before the edited page. Typing in one place makes the same comparison with the same
answer each time.

**The rule.** When the last keystroke's comparison held for the same P0 and P1, the next one
restarts at P2 at once, sends the edited page, and makes the comparison when its first pass is
complete, before the compile is reported done (`Session::owed`, `compare_owed`). It does so only
where all of these hold (`Session::trusts`); otherwise the comparison comes first, as before:

- the compile is in its first pass;
- P1 is a read point (§6.2) with no page between P0 and P1, so no shipped page is in question;
- P1's kept state has no correction of `.aux` meanings waiting (AUX-SHIFT.md §5);
- the edit changes no file's line count (§7 takes the window's lines from the comparison);
- the window read no file that this pass takes as an earlier run read it;
- no other window's comparison is still owed.

**When it fails.** The size or the date shows after all. The pages from P0 on are made again by a
pass that restarts there, before the compile is done, so the finished compile is still a scratch
run's. The edited page may have been sent once from the old state by then, and is sent again. The
next keystroke compares first.

**A stopped run.** What it owes stays owed while the run is kept, and is dropped with a run that
is abandoned.

Test: `a_comparison_after_the_run_finds_a_size_that_shows_after_all`.
