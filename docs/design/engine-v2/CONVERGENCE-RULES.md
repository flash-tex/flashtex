# Convergence rules: strings by text, the object stream, the kept end, untimed tests

Status: design record of convergence-test changes built on 2026-12-12 and 2026-12-13.
Written 2026-12-13 by lane docs-incr from each PR's description, review comments and diff.
DESIGN.md §5.3 governs; where this note and DESIGN.md disagree, DESIGN.md wins and this
note is wrong. PRs that had not merged when this was written are described "in PR #N" at
the head named below. Re-check the code after they land.

| Mechanism | PR | State on 2026-12-13 | Head read |
|---|---|---|---|
| Comparing strings by their text, and names that are never defined | #2851 | open | `8ae653f5ca` |
| Not re-testing while the object stream is being filled | #2850 | open | `8ee0ac7564` |
| Going on from the old run's checkpoint inside `\end{document}` | #2859 | open, stacked on #2715 | `9f83f327ad` |
| Tests that assert a restart path run without timed checkpoints | #2866 | merged (`441056730d`) | — |
| The shipping's glue pointer `g` is dead (§5, added 2026-12-23) | branch `claude/converge-page-breaks` | not merged | — |

The terms (checkpoint, old and new run, convergence test, jump, barrier, read journal) are
defined in [SHELL-COMMANDS.md §1](SHELL-COMMANDS.md#1-terms). One more:

- **Dead word.** A word of the engine's memory that pdfTeX will overwrite before it next
  reads it. The convergence test may ignore a dead word, because its value cannot affect
  anything later. Each dead-word rule cites the `pdftex.web` code that makes it dead
  (DESIGN.md §5.3, "Convergence on hyperref documents").

Every rule below follows DESIGN.md §5.3's standing policy: each new rule ships with a
soundness test that fails without it, and the soundness sweeps (every compile compared
with a compile from scratch) must stay at 0 bad.

## 1. Strings compared by their text (in PR #2851)

### What was wrong (#2835)

Changing a node's angle or fill colour inside a `tikzpicture` re-typeset the rest of a
beamer deck: 42 of 71 pages on the issue's `tikz-deck`. TikZ looks up a control sequence
for the new value inside the picture's group (for example
`\pgfutil@ifundefined{tikz@polar@dir@70}`) and never defines it. TeX enters the name in
its hash table anyway, which adds a string to the string pool. After that, the new run's
hash holds a name the old run lacks, and every later string has a different number in the
two runs, including beamer's destination names. No later state compared equal word for
word ("`pool_ptr` differs outside what the structural comparison reads").

### The rule

Where the string pools or the hash tables differ, the test now compares strings by their
text and hash entries slot by slot (`Iso::strings`, `Iso::strings_after` in `iso.rs`):

- **A name in only one run, or a slot whose name differs, must be undefined in both
  runs**, and nothing may refer to it: no token in a list the comparison visits, no
  save-stack entry, no scalar, no live word of the intrinsics' state.
- **Every string number the state holds must name the same text in both runs.** This
  covers names, destination names (`dest_names`), named objects (`obj_info`), input file
  names, fonts, hyphenation words, `\openout` nodes and every `str_number` global. A unit
  test (`strings_globals_are_listed`) checks that list against the generated declarations,
  so a new string-holding global cannot be missed silently.
- **A number below 256 is a single character and matches only itself.** `print` prints
  such a number as the character, but prints a longer string spelled `^^A` as three
  characters (pdftex.web §48, §59), so they are not interchangeable.
- **The string being built** (`str_pool[str_start[str_ptr]..pool_ptr]`) must be the same
  in both runs.
- **A token-list input level's `name` is compared only for a macro's level** (review fix
  `8ae653f5ca`). `begin_token_list` sets `name` only for a macro, and TeX reads it only
  there (pdftex.web §314); other token-list levels keep the value of the level below,
  which could differ by the number of dead strings.

### Why it is sound

TeX never exposes a string's number, only its text. An undefined name behaves the same
whether or not it is in the hash: a later `\csname` or `\ifcsname` finds it undefined
either way. The PR's review traced this through `id_lookup`, `\ifcsname`, `\ifdefined`
and `\ifx` on a name that exists in one run only (both see the same `eqtb` word), through
tex.ch's `search_string`/`slow_make_string` reusing a dead name's string for a file name
(every holder of that string is compared by text), and through the C parts (the AVL tree
of named objects, colour stacks and fonts copy bytes and keep no string numbers). A name's
position in the hash is never visible in output; only capacity limits depend on it.

So the old run's future is what the new run's would be. The one visible difference is the
end-of-run accounting (string and control-sequence counts, the "Here is how much of TeX's
memory you used" block), which DESIGN.md §1.1 ruling N2 reports but does not gate.

### What makes it fall back

Any check above that fails makes the test fail at that checkpoint, as before; the run
tests again later or typesets to the end. A passing test under the rule takes 5–10 ms
(PR #2851, Mac).

### Known gaps

- **pdfTeX's extra hash region.** If a dead name sits there, every name made after it
  takes another position, and the test fails as before. The PR's review notes that
  LaTeX's `\input`, `\include` or a font first loaded after the edit defines a new name,
  so this limit is reached first in most documents with later files.
- **Capacity.** The rule allows runs whose string or hash use differs by a few entries.
  That only matters for a document within that many entries of pdfTeX's capacity (500,000
  strings).

## 2. Not re-testing while the object stream is being filled (in PR #2850)

### What was wrong

A letter typed in a paragraph with a link (hyperref's `\ref`, `\href`, a citation) moves
the link's `/Rect`. With `\pdfobjcompresslevel` 2 (TeX Live's default) the link's
annotation waits in the **object stream** being filled, a buffer that pdfTeX writes out
only once it holds 100 objects. Until then no later state equals the old run's, so the
test failed on every page in between.

- **The schedule.** The run tested 1, 2, 4, 8 and 16 pages on (a back-off), each test
  about 20 ms on *Infinite Descent* ×2, and usually first passed long after the stream was
  written.
- **The written stream's leftovers.** After `pdf_os_write_objstream`, the written stream's
  entries stay in `pdf_os_objoff`/`pdf_os_objnum`, and its bytes in `pdf_os_buf` with
  length `pdf_os_ptr`. Nothing reads them again, but the test compared them, so it also
  failed right after the write until the next stream had as many objects.

### The rule (`crates/flashtex-engine/src/incr.rs`)

- **Dead entries** (`live_len`). `pdf_os_objnum`/`pdf_os_objoff` are live only for
  `0..=pdf_os_objidx`, and not at all while no stream is being filled (`os_stream_done`:
  `pdf_os_cur_objnum = 0`, out of object-stream mode). `pdf_os_buf` is dead then too.
- **Dead pointer** (`dead_word`). `pdf_os_ptr` is dead in object-stream mode (`pdf_ptr`
  is the pointer there, and leaving the mode sets it again) and once the stream is
  written.
- **Waiting** (`os_wait`). When a test fails only on the stream being filled (`OS_PENDING`:
  its buffer, its entries, its length), the run does not test again until the stream
  changes (`pdf_os_cntr` moves on, or the stream is written), and the miss does not count
  towards the back-off.

### Why it is sound

The dead-word rules follow pdftex.web: `pdf_os_prepare_obj` sets entry `pdf_os_objidx`
before `pdf_os_write_objstream` reads `0..=pdf_os_objidx`, and a new stream starts at index
0 with `pdf_ptr := 0`, so every word the rules ignore is overwritten before it is read.
`pdf_os_objidx`, `pdf_os_cntr`, the object table and `obj_ptr` are still compared, so an
edit that changes object numbering still fails the test (the PR's review).

The waiting rule only skips tests. Skipping a test never changes the output; it can miss
an earlier convergence but never admit a wrong one. A stream that is never written just
runs to the end.

### What makes it fall back, and gaps

Nothing new falls back: a failure on anything other than the pending stream is handled as
before. The cost of the rule is the convergence it may miss between the stream's change
and the next test. PR #2850 measured no loss on its five scenarios (instructions per key
fell 58.5 % and 65.6 % on the two *Infinite Descent* ×2 scenarios where the link mattered,
and were unchanged on the other three).

## 3. Going on from the old run's checkpoint inside `\end{document}` (in PR #2859)

### What was wrong

DESIGN.md §5.3 specified that `\end{document}` always re-runs. After a jump, the end ran
again from the old run's last page checkpoint, because it reads back the `.aux` the pages
wrote, and the convergence test does not compare that file. On *Infinite Descent* ×2 that
re-run was most of a late keystroke: 1.15 G of 2.37 G instructions (the `.aux` re-read with
thousands of `\newlabel`s, then hyperref's and pdfTeX's finish).

### What it does

When the end's inputs are the old run's, the end's state at each of its checkpoints is the
old run's too. So the run goes on from the old run's newest checkpoint inside the end
(`end_kept`), and only the rest of the end runs again.

`end_kept` keeps the end only when all of these hold:

- **The end's reads are the same** (`Obs::end_same`): the convergence test's own read
  checks pass for every read the old run made after its last page checkpoint
  (`written_same`, `reread_same`, `reopened_after` for files the runs write; no changed
  file; no file a command rewrote, `rewritten_since_read` from PR #2715). A letter typed
  into a paragraph leaves the `.aux` byte for byte the same; a section title changes it,
  and the end re-runs.
- Every lookup the end made gives the same answer now, including for a file the new run
  created before the convergence point.
- The end reads no file's date.
- No file the runs write is open for input at the last page.
- There is no line shift, no dormant line (READ-TRACK.md) and no changed lookup.
- The end has no external effect.
- The checkpoint is past the last page of a finished run: not a page checkpoint, and not
  an unfinished run kept by `settle_paused` (`Session::unfinished`).

Two supporting changes:

- **Checkpoints inside the end.** The end's re-run after a jump takes its checkpoints
  however far it is from the cursor (`Obs::in_end`). Retention used to take them only
  within `dense` pages of the cursor; a late edit on *Infinite Descent* ×2 is 250 pages
  from the end, so none existed.
- **Retention.** `thin` keeps the newest checkpoint in the end (`end_ck`).

Old file positions in the end's checkpoints are corrected by the relocation every old
checkpoint past the convergence point gets (`Session::reloc`).

### Why it is sound

The convergence test already showed that the state at the jump is the old run's. What it
does not cover is what the end reads after the last page: the `.aux` and other files,
lookups and dates. `end_kept` checks exactly those with the same tests the convergence
test uses for later reads. If every read gives the same bytes and every lookup the same
answer, the end computes the same states, so the old run's checkpoint inside the end is the
state the new run would reach. Effects and dates are refused outright, since they cannot be
shown to repeat.

This is why the PR is stacked on #2715: once a makeindex run can be kept, the end must not
read an `.ind` that a new-run command rewrote.

The PR's review traced `\@testdef`, `\include` sub-`.aux` files (closed before the
convergence point, or open at it), the `.toc`/`.out` written in the end, `\IfFileExists`
and `\openin` of a missing file, `\pdffilesize`/`\pdfmdfivesum`, `\write18` and
`\pdfelapsedtime` in the end, relocation of PDF positions, preempted end re-runs, and edits
in or after the end, and found no soundness problem.

### What makes it fall back

Any failed condition re-runs the end from the old run's last page checkpoint, as before.

### Known gaps (performance only, from the PR's review)

- `o2.in_end` is also set after a run kept by `settle_paused`. There the "end" run covers
  the rest of the document, so it takes every segment and timed checkpoint on every
  remaining page and `thin` then merges them away. Suggested: set `in_end` only once the run
  is past the old run's page count, or add `&& !self.unfinished`.
- `unfinished` is cleared only on the jump path. After a settle, a complete live run or a
  cold compile leaves it set, so the next convergence re-runs the end once more. Safe.
- `end_same` runs on every convergence test before the state comparison, and reads the whole
  `.aux` through `written_same`. It could run only after the state comparison passes.

## 4. Tests that assert a restart path run without timed checkpoints (#2866, merged)

### What failed

A merge-queue run on a heavily loaded runner failed
`a_kept_destination_shipped_under_a_matrix_after_a_revalidation`: the test asserted that a
compile did not revalidate (REVALIDATE.md), and it did.

### Cause: the test, not the engine

Besides page checkpoints, the engine takes **segment checkpoints** between pages and
**timed checkpoints** inside long pages, spaced in wall-clock time (`FLASHTEX_SEGMENT_S`,
0.5 ms; `FLASHTEX_TIMED_S`, 20 ms; DESIGN.md §5.2). On a slow machine the same work takes
longer, so the engine takes more checkpoints. Extra checkpoints inside page 7 gave a file
read its own small revalidation window, which held, and the compile reported
`revalidated: true`. Every compile still matched the scratch runs. Only which restart a
compile took depended on load.

### The rule

Any test that asserts **which restart point a compile took**, or compares restart fields
between hosts, must run the host with `UNTIMED` (`FLASHTEX_SEGMENT_S=off`,
`FLASHTEX_TIMED_S=0`; the constant in `crates/flashtex-engine/tests/incremental.rs`). Then
checkpoint placement depends only on the document, not on the machine's speed. Tests that
only compare output with a scratch run may keep the default checkpoints, and a test that
needs segment checkpoints to exercise its path (for example
`a_size_read_that_left_nothing_does_not_hold_the_restart_back`) must keep them and should
not assert a path that load can change.

#2866 applied `UNTIMED` to the revalidation test that failed,
`a_revalidation_leaves_out_what_a_destination_never_set` and
`the_recorder_leaves_the_journal_keys_alone`, joining
`structural_edits_equal_scratch_runs`, which already had the rule. No assertion was loosened.

### Evidence

On the Mac, with the test's host processes stopped for 21 ms out of every 21.3 ms (to mimic
a loaded runner), the old test failed 45 of 54 runs and the new one passed 54 of 54. Under
plain CPU contention the old test failed 1 of 25 and the new one passed 25 of 25 (#2866).

### Known gaps

Tests written later can miss the rule. The symptom is a path assertion (`revalidated`,
`restart_pages`, `restart_mid_page`, `pass_modes`) that fails only on loaded runners while
every output comparison passes.

## 5. The shipping's glue pointer `g` (branch `claude/converge-page-breaks`, 2026-12-23)

### What was wrong (#2834)

An edit that moves page breaks (a `\vspace`, a framed theorem that splits on another page)
leaves the two runs' memory allocated differently on the pages after it. Their states are then
equal only up to addresses, which the structural comparison allows. One pointer is compared as
a plain word: pdfTeX's global `g` (pdftex.web §620, "current glue specification"). Each page
leaves the last glue spec it shipped there, already freed. A LaTeX page often ends with the
interline glue before an empty footer, a spec allocated for that page, so after a reflow `g`
differs at most later tests. On the synthetic book of OBJ-RENUMBER.md §8 it was the first
difference at every test from page 40 on; on the same book with `\fbox` frames instead of TikZ
(no picture counter), the edit converged at page 58 with the rule and at 68 without it, and an
edit-and-revert on a 76-page version converged at pages 48 and 64 with it and never without it
(measured; the 76-page runs with untimed checkpoints).

### The rule (`incr::dead_word`)

`g` is a dead word. pdftex.web sets it from the glue node being shipped before every read, in
the same node's case: `round_glue` in `hlist_out`, `pdf_hlist_out` and `reverse` (then "Handle
a glue node for mixed direction typesetting", which reads it), and "Move down without
outputting leaders" in `vlist_out`, `pdf_vlist_out` and `get_vpos`. A scan of the generated
code finds no other read of the global, and in each of those procedures the first use is the
assignment. Checkpoints are taken only at `big_switch` (changes/checkpoint.ch), and a shipping
runs to its end inside the one command that called `ship_out`, so at a checkpoint no case that
reads `g` is under way.

### Its test

`the_last_glue_spec_shipped_does_not_hold_convergence_back` (tests/incremental.rs): each
page's footer ends in `\hskip\myskip`, so `g` holds that register's spec, and the edit sets the
register again to the same value on page 3, a new spec at another address. The edit and its
revert converge at page 4; without the rule every test fails on `g` and neither converges. Each
compile is compared with scratch runs.

### Known gaps

The other scratch globals of §620 (`c`, `f`, `rule_ht`, `rule_dp`, `rule_wd`, `lq`, `lr`) are
values, not addresses, and are equal once the pages are; they are still compared. XeTeX's
convergence test (crates/flashtex-xetex) was not changed.
