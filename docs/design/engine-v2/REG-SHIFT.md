# REG-SHIFT: converging when an edit shifts a counter the rest of the run only advances

Lane **incr-5** (2026-12-25), #2834. This note extends DESIGN.md §5.3 (restart and converge)
and builds the rule OBJ-RENUMBER.md §8.4 described and left unbuilt. DESIGN.md stays the
source of truth: where the two disagree, DESIGN.md wins and this note is wrong.

Figures marked **measured** were taken on the Mac (main `bc024e38b3` plus this change, release
builds, `flashtex-host iserve`, TeX Live 2026 as the oracle). Figures marked **belief** are not
measured.

## 1. The problem

A `\vspace{1cm}` on a new line 99 of `book/real-numbers/series-sums.tex` in *Infinite Descent*
×2 (1,152 pages) moves a page break on page ~372. framed.sty draws a theorem's frame once per
measurement and once per piece, so a box that now splits, or no longer does, draws a different
number of TikZ pictures. Every picture does (pgf `pgfcorescopes.code.tex`)

    \global\advance\pgf@picture@serial@count by1\relax
    \edef\pgfpictureid{pgfid\the\pgf@picture@serial@count}

and every named node (the theorem boxes' `(box)`) copies the id and compares it
(`pgfmoduleshapes.code.tex` l.76, l.561):

    \xdef\pgf@sh@pi@box{\pgfpictureid}
    \ifx\pgf@sh@pi@box\pgfpictureid ...

**Measured.** At page 390 the two runs differ in exactly two places: the counter (`\count366`,
a sparse e-TeX register: 3773 against 3777) and one digit of the current picture's id in
`\pgf@sh@pi@box`. Every later test failed on the counter. A probe build that let both differ (unsound)
converged at page 390, and its PDF equalled main's.

## 2. The rule

Let the convergence test at checkpoint *k* find that the states differ only in the values of
some sparse `\count` registers and in decimal digits inside **marks** (below). Each register
*r* differs by one δ_r. The old run's future, run on the new state, does what it did on the old
one with every value of *r* and every mark of *r* mapped by

    σ_r(v) = v + δ_r   if v ≥ T_r
    σ_r(v) = v         otherwise

provided every access to *r* in that future is one of:

- **`\global\advance r by x`**, where *x* is not read from *r* (reading it is an access of its
  own). (v + δ) + x = (v + x) + δ. Every value it gives must be **carried**: at least T_r,
  positive in both numberings (`delete_sa_ref` frees a leaf whose value is 0), and with the same
  number of digits in both (so that a later `\the` makes as many tokens, on as many nodes).
- **A confined read**: `\the r` read by `scan_toks`'s own `\the` in a definition's body, the
  way lineshift.rs confines `\the\inputlineno`. Its digits go into that definition and
  nowhere else. The definition gets a mark: where the digits are, the register, the value, and
  the nodes that hold them.
- **A copy**: `scan_toks` expanding, in a definition's body, a marked macro whose text is an
  empty parameter text and letters and other characters only. That copies the text and does
  nothing else; the new definition gets the marks, moved.
- **An invariant `\ifx`** of two macros, either marked: equal, with the same marks holding the
  same values (σ keeps them equal), or unequal at a token outside every mark (σ keeps them
  unequal). Any other answer could flip.

Anything else **sees** the register: `\the`, `\number`, `\ifnum` or `\showthe` of *r* outside
a confined read, an assignment, a local `\advance`, `\multiply`, `\divide`, `sa_restore`,
`show_sa` (`\tracingassigns`), expanding a marked macro outside a copy, showing it, an `\ifx`
that is not invariant, and a confined read whose digits do not land where they should.

The threshold T_r separates marks made before the shift, which both states hold unchanged, from
marks made after it, which follow it. The test needs one T_r with every unshifted mark below it
and every shifted mark, and the register itself, at or above it.

## 3. The journal (`changes/regshift.ch`, `src/regshift.rs`)

Always on, for every sparse `\count`, because the old run cannot know which register a later
edit will shift. Per checkpoint interval, in the line record (`lineshift::Rec::regs`, so that it
follows the checkpoints through every restore, jump, pass and thinning exactly as the line and
object journals do):

- `seen`: the registers seen in the interval (`ALL` for a BOX-MEMO replay that cannot tell, §6);
- `range`: per register, the lowest and highest value `\global\advance` gave it;
- `taints`: the marked lists alive at the checkpoint (shared between records while unchanged).

The hooks: the two places `scan_something_internal` fetches a sparse register's value
(`rs_read`), `do_register_command` on a sparse register and the value it assigns (`rs_reg_cmd`,
`rs_reg_set`), `scan_toks` before it expands in a body and before its own `\the` (`rs_def_expand`,
`rs_tail`), `\ifx`'s comparison of two macros and its answer (`ls_use_ifx`, `rs_ifx`),
`sa_restore` and `show_sa` (`rs_touch`), and those lineshift.ch already has (`ls_the_direct`,
`ls_toks_done`, `ls_use`, `ls_show`, `ls_free`). The marked lists' heads and first tokens are in
an exact bitmap in `Globals::host`, so a hook that finds none costs a load and a compare.

A mark is made only after its digits are checked: when the definition is complete
(`rs_toks_done`), the digits of the value must be the tokens at the mark's place. A read whose
digits are not there (a nested expansion moved them, two reads overlap) sees the register.

## 4. The test (`crate::iso`, `regshift::analyze`)

Under `iso::with_regshift` the structural walk collects, instead of failing:

- a sparse `\count` leaf whose value differs (register, old leaf, both values);
- for each pair of token lists either of which is marked: the marks' values, and digit tokens
  that differ inside marks both lists have in the same places (same offset, register and
  length). Marks in other places, or a list marked in one state only, are a mismatch.

`analyze` then accepts the states when, for every register that differs, every mark either
moved by δ or not at all, a T between the two groups exists, and the register's own old value is
carried. A marked list the walk did not pair must be the same list, with the same marks, in
both states (it is then unshifted). With no register differing, any differing mark value
fails, as it would without the rule. `FLASHTEX_REGSHIFT=0` turns the rule off (the journal is
kept).

## 5. The barrier and the jump (`crate::incr`)

**Barrier.** The old run's first interval after *k* that sees a shifted register, or whose
range for it holds a value the shift cannot carry (`regshift::first_touch`), is a barrier like a
moved line number (`Obs::rerun_point`): the old run's pages are kept up to the last page
checkpoint before it, and the run goes on live from there.

**Jump** (`regshift::apply`), after `redo_to_remapped_with` and before the restore of the
checkpoint the run goes on from. In every kept state from *k* on:

- the register's value word gets δ added (`Arena::map_from`);
- every mark of a shifted register whose value σ changes gets its digit tokens rewritten, in
  the states where its list lives: from the first record that holds it to the last of the run of
  records that do (`Arena::map_span`, new: the states before and after keep their words, since
  the nodes are something else there);
- every kept record's marks and ranges are mapped by σ. The record at *k* is the new run's
  after the jump, but the kept state there is the old run's (`redo_to_remapped_with` takes it
  over whole), so its marked lists become the old run's, mapped. A jump with no shift puts the
  old run's lists in too.

When the old run meets a barrier later, the jump puts the value, the digits and the records'
marks into the states up to the last page checkpoint before it only, and the run tests
convergence again after it (RECONVERGE.md). The old run's later states then hold a marked
list whose first cell is the same in both runs and whose later digits differ, so the
convergence test walks every body that holds a mark in full (`iso::marked_head`).

## 6. Native writers

- **BOX-MEMO** replays a call's assignments itself, so its replay runs no hook. The recording
  keeps what the hooks journaled during the call (`Globals::rs_log`, `regshift::Replay`): the
  registers it saw, the values its `\global\advance`s gave, and the marked macros it left, each by
  its control sequence and its marks' places. The replay journals the same and marks the macros
  again, their values read from the digits it made (`rs_replayed`). A marked macro held some other
  way than by a control sequence the replay defines sees its registers instead.

  The key says which tokens the macros the call read held, not whether they were marked: the same
  name typed by hand is no mark. A replay whose macros are not marked as the recording's were
  sees every register, and marks nothing. `FLASHTEX_BOXMEMO=verify` compares the replay's journal
  and marks with the normal path's (`rs_covers`).

  (Until 2026-12-26 a replay of any call that touched a sparse `\count` saw every register. After an
  edit that adds a picture on page ~130 of *Infinite Descent* the test accepted the shift on every
  page it tried, and refused to converge each time because the next page replays such a call: the
  run went on to the end, 445 pages. Measured: every refusal's record was an "every register" one.)
- **Intrinsics** (D9): a read or a register command on a sparse `\count`, or a use of a marked
  list, abandons a recording (`flashtex_intr_abort`), as lineshift does for its marks.

## 7. Soundness

Let O and N be the states at *k*. Outside the register leaves and the marked digits they are
equal (the rest of the test). Step through the old run's future from O and from N together.
A step that touches neither a shifted register nor a marked list reads equal values and does
the same. A step that does is one of §2's, each of which commutes with σ: an advance gives σ of
the old result; a confined read makes as many digit tokens (carried values keep their number of
digits) on the same nodes, so the new list is the old one with σ'd digits and a σ'd mark; a copy
copies them; an invariant `\ifx` answers the same; a free frees the same nodes. Node allocation
is the same throughout, since every list has the same length in both. So the state from N at
each later checkpoint before the barrier is σ of the state from O, which is what the jump
builds. A mark made before the shift and copied later keeps its value in both runs, and every
value made after *k* is carried, so at least T: σ maps each the right way.

## 8. Tests

`tests/incremental.rs`, `shifted_counters_converge`: each page draws two "pictures" the way pgf
numbers them, and an edit on page 3 draws two more (and is reverted). Between the two, an edit
on page 10 restarts from a state the jump rewrote. Every compile equals scratch runs.

| Variant | What follows | Checks |
|---|---|---|
| `Nothing` | nothing | converges at page 4, keeps the whole old run |
| `Typeset` | `\the` of the counter on page 20 | barrier: kept up to before page 20 |
| `Copy` | names copied on page 2 (before the shift) and 6 typeset on page 20 | barrier; the jump's digit rewrite (without it: the PDF differs) and the threshold |
| `Ifx` | an `\ifx` against a literal name the shift flips | barrier |
| `Local` | a local assignment | barrier |
| `Digits` | the counter crosses 99 to 100 on page 14 or 15 | barrier: kept up to before page 14 |

With `FLASHTEX_REGSHIFT=0` no variant converges; without the value's rewrite `Typeset` differs
from scratch; without the digits' rewrite `Copy` does.

## 9. Effect on #2834 (measured)

| Edit | Converged at (before → after) | Pages typeset (before → after) |
|---|---|---|
| `\vspace` on a new line | never → page 390 | 782 → 750 |
| its undo | never → page 404 | 782 → 764 |

Both PDFs equal main's (`c7685729…`, `b346c972…`). "Pages typeset" counts the pages before the
convergence (`rerun_pages`) and the pages the run then typesets live from `rerun_from` to the
end. The jump keeps pages 390–421 only: OBJ-RENUMBER's first touch (§3 item 5) is at the 36th
checkpoint after the convergence point, and the line-shift barrier (OBJ-RENUMBER.md §9) at the
65th. REG-SHIFT's own first barrier comes much later (the 455th). Those two are the next
blockers.

## 10. Gaps

- `\the\count366` by number, and `\number`, are not confined (they see the register). pgf uses
  the `\countdef`'d name.
- Marks are made only in definitions (`\edef`, `\xdef`); a token register assignment with the
  digits sees the register.
- `\ifx` between two ids that differ only inside their marks sees the register (σ is not
  checked for injectivity there).
- The record at a convergence point other rules leave as the new run's (`lineshift::Rec::taints`
  at *k*) is not corrected here.
