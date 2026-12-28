# From a key press to a page

How FlashTeX recompiles while you type, as the code does it on 2026-12-27. This is the page to read
first. [DESIGN.md §5](DESIGN.md#5-incremental-system) has the reasons and measurements, and the notes
linked below explain single mechanisms. It covers the pdfTeX engine and its host (`flashtex-host`,
`crates/flashtex-engine`). Unicode mode is a separate, simpler engine:
[xetex/INCREMENTAL.md](../xetex/INCREMENTAL.md).

**The goal.** Once a document has settled, its pages, click positions, output files and log are
those of a compile from scratch of the same text. Everything below only decides how much work is
skipped on the way there.

**Known fault (2026-12-28).** With font expansion on (microtype), a line can keep the wrong word
spacing after the document has settled, in the preview and in the PDF the engine wrote. When such a
line misses its width by next to nothing, pdfTeX leaves its stretch unwritten, and the line shows
what that memory held before. A compile from scratch and a run that put a remembered box back, or
joined the last run, can hold different values there. #3449 removed the one trigger that a
document with ordinary text had shown. Two generated documents made of such lines still settle with a
wrong page. The fix is in work. `FLASHTEX_BOXMEMO=off` avoids only the part that comes from
remembered boxes.

## The short version

1. The app sends the typed bytes to the engine host, for every key, with no delay.
2. The host writes them to the file and finds what changed.
3. The engine goes back to the newest saved state that had read nothing of the change. That is often
   beside the letter typed.
4. It typesets from there. The page typed on is sent as soon as it is finished, and the app
   shows it.
5. After each page the engine compares its state with the last run's at the same page. When they are
   equal, the last run's later pages are still right, and it stops typesetting.
6. If a file such as the `.aux` changed, further passes follow. Then the compile is over (`DONE`).
7. While the user pauses, the host prepares the next key, then frees memory and saves the document's
   state for a fast reopen.

## Words used here

| Word | Meaning |
|---|---|
| **run** | One pass of TeX over the document, from wherever it starts |
| **last run** | The complete run whose pages the document shows |
| **checkpoint** | A saved state of the engine that it can go back to |
| **S₀** | The checkpoint at `\begin{document}` |
| **stored page** (S₁, or a *rung* in the code) | A page's checkpoint on disk, for a reopen |
| **converge** | To reach the last run's state again, so that its later pages stand |
| **barrier** | Something the last run did later that cannot be reused |
| **settled** | All passes and tools are done and nothing is owed |

## 1. The key reaches the engine

The app sends a `COMPILE` with the edit as bytes to replace (`EngineV3Session`). It does not wait
for a pause. The host (`host/resident.rs`) has one engine thread for the document. It writes the
edit to the file, as saving would, and then calls `Session::compile` (`incr.rs`), which works out
which files changed and where. If nothing changed and nothing is owed, nothing runs.

A click matters too. When the caret lands at a new place, the app sends `ATTEND`, and an idle host
typesets the pages a key there would need, before the key comes (`incr/attend.rs`). The result
is discarded except for the checkpoints and remembered boxes it leaves. A key typed there waits for
it only when that is quicker than starting over. After a reopen, the preparation from S₀ to the first
stored page is always waited for.

## 2. What is stored

**Checkpoints.** TeX's whole memory is one block (`arena.rs`). A checkpoint does not copy it. It
closes a log of what the memory held before each later change, so going back means undoing the log.
Beside that it keeps how far each file was read, the lengths of the output files, and pdfTeX's state
outside that block. Checkpoints are taken:

- at S₀, and after every page;
- between paragraphs, at least 0.5 ms of engine time apart;
- after 20 ms without one, for slow pages;
- between preamble lines, at least 1 ms apart;
- before the edited line inside a long box, where no paragraph ends on the page;
- after one of your files was read whole, at most 4 times a file, for section 3's re-checks.

Those between paragraphs are normally only noted and are taken when they are needed: near the
cursor, or where newer work stops the run.

**The journal.** Every file a run read or looked for, what was in it, and every file it wrote.

**Pages.** Each page's display list, kept by the host so that an unchanged page is not sent again.

**Remembered boxes and pictures** ([BOX-MEMO.md](BOX-MEMO.md)). The result of a macro call or of a
whole environment, with everything it read. If all of that is the same the next time, the result is
put back and TeX does not run it again. It covers a list of macros (headers, frames, colours, pgf
and beamer parts), TikZ pictures, `tabularx`, and any other environment that stands between
paragraphs. An edit's first run records them, from its restart on; the first open records almost
nothing. A picture is refused when it does something a replay could not repeat, such as raise an
error, load a font, run a command, ship a page, or read the clock or a random number.

**On disk**, beside the format cache: S₀ and the stored pages. The app also keeps the last
session's pages, to show them at once on a reopen.

**How much is kept.** The checkpoints share a budget. Every one stays within `dense` pages of the
cursor while the budget lasts. Farther out, page checkpoints are thinned to one in 2, 4 and so on.
S₀, the last page and the points at the start of the document always stay.

| Mode | Budget | `dense` | Far away, one page in |
|---|---|---|---|
| Low Memory | 96 MiB | 4 | 8 |
| Balanced (default) | 1 GiB | 16 | 2 |
| High Performance | a quarter of the memory, 1 to 4 GiB | 512 | 1 |

A mode changes speed and memory, never the result.

## 3. Where a run starts

**After an edit in the text**: the newest checkpoint that had read nothing of the change. Every
changed file must have been unread by then, or read only up to the change, or closed again before
it. No earlier file lookup may now give another answer, and no other program may have changed a
file the run had written by then.

These cases would otherwise go far back:

- **A file asked for as a whole**, such as LaTeX asking for a chapter's size before `\input`. The run
  repeats only the part that asked, checks that it ends in the same state, and then starts beside
  the edit. If the last key showed that already, the next key starts beside the edit at once and
  the check follows after the page ([REVALIDATE.md](REVALIDATE.md)).
- **A changed `.aux`**: only the reading of it is repeated. The run starts before the first page
  that used a changed entry.
- **An edit in the preamble**: the run starts at a preamble line, even in the middle of one. If the
  rest of the preamble then has nothing new to do, it is skipped.
- **An earlier edit that no complete run has taken up yet**, 8 pages or more before this one
  (`FAR_PAGES`), in the same file or another. The first pass is for the newest edit alone; the
  next takes up the rest.
- **Files the last run wrote and no later pass has read yet.** An edit's first pass reads them as the
  last run did, so it can start at the edit. Its pages are *provisional*: shown at once, and
  confirmed or replaced by the passes after it.

**From the format, the slow way**: at the first open without a stored state; when the preamble's key
fails and no preamble line serves; on a new calendar day (`\today`); when a font file in use
changed; when a run ran short of memory; when a result depended on memory TeX never set; when a
restore fails; and when the kept pages' output cannot be written, on a full disk for example.

## 4. When the old pages stay

At the end of a page, once the edit is behind and the page typed on is out, the engine compares its
state with the last run's at the same page (`Obs::test`, `iso.rs`). Both states are walked from
their roots and every value is compared. After a miss it waits longer before the next try: 1, 1, 2,
4, up to 64 pages.

They must agree on the open files and places in them, the output files, the number of shell commands
run, all of TeX's memory and pdfTeX's own state. The last run must not have read, later on, anything
that has changed since. If all of that holds, the engine jumps to the last run's final state. Its
later pages and checkpoints stay. Only the end of the document runs again.

Some differences do no harm, and each has its own rule and its own test:

| Difference | Rule | Switch, default |
|---|---|---|
| Values nothing reads again, addresses, free memory | ignored | |
| Line numbers after an added or removed line | moved by the edit; a moved line that is printed or read is a barrier | |
| A line read but not used yet | set aside until its first use ([READ-TRACK.md](READ-TRACK.md)) | `FLASHTEX_DORMANT`, on |
| PDF object numbers | may differ where the last run does not use the object again ([OBJ-RENUMBER.md](OBJ-RENUMBER.md)) | `FLASHTEX_OBJ_RENUMBER`, on |
| A counter higher or lower by the same amount everywhere | shifted in the later pages ([REG-SHIFT.md](REG-SHIFT.md)) | `FLASHTEX_REGSHIFT`, on |
| Meanings that only the `.aux` defines | set aside until used ([AUX-SHIFT.md](AUX-SHIFT.md)) | `FLASHTEX_AUX_SHIFT`, **off** |

At a **barrier** the old pages before it stay, the engine goes on typesetting from there, and it
looks for equality again after it ([RECONVERGE.md](RECONVERGE.md)). Barriers are a later shell
command, a later read of a file this run changed, a moved line that is printed, and the first use of
something set aside.

An edit that adds a page changes every later page number, so nothing converges and the rest is
typeset in the background.

## 5. When the next key comes too soon

The engine looks for newer work at pages, at the checkpoints between paragraphs and, when the host
says a key is waiting, at the next command.

- **The page typed on comes first.** A run for a key is not stopped until that page is out, or 3
  pages have come out unchanged (`PROTECT_PAGES`). So every key's own page reaches the screen, however
  fast the next one comes. A cancel stops it at any time.
- **It may finish joining the last run** if it started 3 pages or more before the edit: up to 4 more
  pages (`SETTLE_PAGES`), for as long again as the way there took, at least 30 ms.
- **A jump nobody can stop waits** for the next key when the user is typing and it would not be over
  in time.

What the next key does with a stopped run:

| The stopped run | Then |
|---|---|
| is not affected by the new key | goes on |
| has a checkpoint before the new edit | goes back to it, with the last run's pages still behind it (`incr/back.rs`), or stays as the document so far |
| has nothing useful before the new edit, or is 8 pages or more short of it | is dropped; the last complete run comes back, with its files |

## 6. How it settles

After a pass, another one follows when something that pass read has changed, when an edit was left
for later, or when pages of a dropped run are still owed. It stops when nothing changed, when the
files repeat an earlier state, after a fatal error, or after 5 passes (`MAX_PASSES`; a
provisional pass is not counted). The document's `PAGES` message says at every stage which pages are
current and which still show old text.

bibtex, biber, makeindex and makeglossaries run after `DONE`, when latexmk would run them. If their
output changed, the host compiles again by itself, for at most 5 rounds.

When the host is idle it does this, and any request interrupts it:

1. Right after `DONE`: work out the restore that the next key needs.
2. Stay warm for 2 s (High Performance 10 s), because an idle processor core is slow to start.
3. 2 s later (Low Memory 0.5 s, High Performance never): give free memory back to the system.
4. Then save S₀ and the stored pages.

## 7. Reopening a document

The app shows the last session's pages at once, marked stale. The host opens S₀ if its key holds: the
engine build, the command line, and every file read before it. It then opens the stored pages:
one before the pages last viewed, and others spread through the document, about 12 and at least 20
pages apart. A document of fewer than 5 pages has none.

A stored page is used only when what was read before it is unchanged and the output files up to it
are the ones it was saved with. The host then has all pages to show without typesetting, and a key
restarts at the stored page before it. In a document under 200 pages the checkpoints between the
stored pages are made again in the background. In a longer one they are not, so the first key at a
new place typesets from the stored page before it, unless a click there gave the host time to
prepare. That is why typing after a reopen is slower than after a first open (DESIGN.md §12, P4).

## 8. What is checked

- **Tests.** `tests/incremental.rs` and `tests/host_incremental.rs` compile an edit both ways and
  compare every page, output file and the log. Each rule of section 4 has a case that fails without
  the rule's guard.
- **Every fixture, nightly**: `scripts/engine-parity.sh soundness`.
- **Longer edit sequences, on request**: `sweeps.yml`, and `edit-fuzz.yml` for random edits.
- **Remembered boxes**: `FLASHTEX_BOXMEMO=verify` typesets each one as well and compares.
- **Speed**: `tools/incr-bench/t7.py`, run by `scripts/t7-reference.sh`. DESIGN.md §12 has the results.

If a result looks wrong, compile from scratch and compare, then switch the mechanisms of section 9
off one at a time.

## 9. Limits

| Name | Value | At the limit |
|---|---|---|
| `MAX_PASSES` | 5 | no more passes |
| `external::MAX_ROUNDS` | 5 | no more tool rounds |
| `PROTECT_PAGES` | 3 pages | a newer key may stop the run |
| `SETTLE_PAGES`, `SETTLE_LEAST` | 4 pages, 30 ms | the run stops without having joined |
| `FAR_PAGES` | 8 pages | the earlier edit is left for the next pass |
| `BRANCH_WINDOW`, `BRANCH_BLOCK` | 64 pages, 64 pages | behind a long run, one old checkpoint in 64 pages stays |
| `HOLD_SHARE`, `HOLD_PAGES` | a quarter of the budget, 3 pages | a pass from the start keeps only part of the last run, or none |
| `RECON_MAX` | 64 | no further tries after a barrier |
| `revalidate::MAX_PAGES`, `MAX_CHAIN` | 2 pages, 4 | the run starts farther back |
| `PRE_PATCH_MAX_WORDS`, `PRE_PATCH_RETRY` | 16,384 words, 8 keys | the rest of the preamble runs |
| `attend::NEAR`, `OPENING_PAGES` | 80 bytes, 4 pages | the key is not at the prepared place; a file's opening pages are not prepared |
| `LADDER_MIN_PAGES`, `LADDER_FILLS_BELOW` | 5 pages, 200 pages | section 7 |
| `LADDER_RUNGS`, `LADDER_MIN_SPACING` | about 12, 20 pages | the distance between stored pages |
| Remembered boxes: store, one entry, one log | 64 MiB, 8 MiB, 64 MiB | the least recently used goes; the entry is not kept; the recording is given up |
| Remembered boxes: failures | 64 in a row per macro, 4 forgiven per edit | that macro is not recorded for now |
| Remembered boxes: a block's `\end` | within 512 lines | the block is not recorded |
| Remembered boxes: data files | 1 MiB per picture | the picture is refused |

## 10. Switches

Environment variables of `flashtex-host`. None is a setting in the app. **Unset, everything is on**
unless the table says otherwise.

To choose a mode or its parts:

| Switch | Default | Values |
|---|---|---|
| `FLASHTEX_PROFILE` (`--profile`) | `balanced` | `low-memory`, `balanced`, `high-performance` |
| `FLASHTEX_BUDGET` (`--budget`) | the mode's | bytes |
| `FLASHTEX_DENSE`, `FLASHTEX_FAR` | the mode's | pages |
| `FLASHTEX_TIMED_S` (`--timed`), `FLASHTEX_SEGMENT_S`, `FLASHTEX_PREAMBLE_LINE_S` | 0.020, 0.0005, 0.001 | seconds; the last two also `off` |
| `FLASHTEX_S0_CACHE` (`--s0-cache`) | none; the app gives one | the folder for S₀ and the stored pages |
| `FLASHTEX_HOST_KEEP_WARM_MS` (`--keep-warm`) | 2000 (High Performance 10000) | ms, `0` off |
| `FLASHTEX_S1_LADDER` | `auto` | pages between stored pages, `off` |
| `FLASHTEX_S1_LADDER_FILLS_BELOW` | 200 | pages |

To switch one mechanism off:

| Switch | Off with | What goes |
|---|---|---|
| `FLASHTEX_BOXMEMO` | `off` | remembered boxes and pictures. `verify` checks them. On the command line they are off unless `on` |
| `FLASHTEX_BOXMEMO_NAMES`, `_SPANS` | an empty value | remembered macros; remembered environments. Otherwise a list that replaces the default one |
| `FLASHTEX_INTRINSICS` | `off` | the built-in versions of some LaTeX macros |
| `FLASHTEX_REVALIDATE` | `off` | the check of a file asked for as a whole |
| `FLASHTEX_DORMANT` | `off` | setting aside an unread line |
| `FLASHTEX_OBJ_RENUMBER` | `off` | renumbered PDF objects |
| `FLASHTEX_REGSHIFT` | `0` | shifted counters |
| `FLASHTEX_RECONVERGE` | `0` | trying again after a barrier |
| `FLASHTEX_NO_L5` | any value | the restart at the first use of a changed `.aux` entry |
| `FLASHTEX_NO_AUX_POINT` | any value | the checkpoints around the `.aux` |
| `FLASHTEX_PREAMBLE_MIDLINE`, `FLASHTEX_PREAMBLE_PATCH` | `off` | restarts inside a preamble line; skipping the rest of the preamble |
| `FLASHTEX_SEGMENT_HOLD`, `FLASHTEX_BOXED_POINTS` | `0` | only noting the checkpoints between paragraphs; the one inside a box |
| `FLASHTEX_BRANCH_WINDOW` | `off` | thinning the last run behind a long one |
| `FLASHTEX_S1`, `FLASHTEX_S1_FILL` | `off` | opening from stored pages; making the checkpoints between them |
| `FLASHTEX_NO_PREPARE` | any value | preparing the next key and the place clicked on |
| `FLASHTEX_NO_TRIM` | any value | giving free memory back |
| `FLASHTEX_SHELL_REPLAY` | `off` | putting back what a repeated `latexminted` command did |
| `FLASHTEX_FSWATCH` | `off` | the system's file notices; files are checked one by one |

Off unless set: `FLASHTEX_AUX_SHIFT=1` (section 4), and `FLASHTEX_PROVISIONAL=1` for the test command
`iserve` (the socket host always allows provisional passes). For debugging, `FLASHTEX_INCR_DEBUG=1`
prints every decision about starting, stopping and joining to standard error.

## 11. Where the code is

| File in `crates/flashtex-engine/src` | What it does |
|---|---|
| `host/server.rs`, `host/resident.rs` | the socket; the engine thread, its idle work, the page cache |
| `incr.rs` | the session: where to start, the comparison, the jump, the passes, the thinning |
| `incr/attend.rs`, `incr/back.rs` | preparing a place; going back inside a stopped run |
| `checkpoint.rs`, `arena.rs` | what a checkpoint is; the memory and its logs |
| `iso.rs` | comparing two states |
| `lineshift.rs`, `dormant.rs`, `objrows.rs`, `regshift.rs`, `auxread.rs`, `revalidate.rs`, `midline.rs` | one rule each |
| `boxmemo.rs`, `boxfrag.rs`, `boxpool.rs`, `intrinsics.rs`, `shellmemo.rs` | results put back instead of computed |
| `host/s0write.rs`, `host/s0cache.rs`, `host/s1.rs`, `host/pages.rs` | the state on disk |

The messages between app and host are in
[display-list-v3.md §6](../../protocol/display-list-v3.md#6-the-engine-host-and-its-socket).
