# Shell commands and the incremental engine

Status: design record of mechanisms built on 2026-12-12 and 2026-12-13. Written
2026-12-13 by lane docs-incr from each PR's description, review comments and diff.
DESIGN.md §4.5 and §5.3 govern; where this note and DESIGN.md disagree, DESIGN.md wins
and this note is wrong. Most of these PRs had not merged when this was written, so
their code is described "in PR #N" at the head named below. Re-check the code after
they land.

| Mechanism | PR | State on 2026-12-13 | Head read |
|---|---|---|---|
| Keeping a makeindex run whose inputs repeat | #2715 | open | `c9d561f05a` |
| Replaying a `latexminted` run whose inputs repeat | #2857 | open, queued | `2d499a94e4` |
| Outputs a command removed; scratch files in the output directory | #2848 | open | `0d4e56d547` |
| A restore refuses a checkpoint whose files a later command changed | #2875 | open | `74c50f4355` |
| The same check for subfolders and pipes | #2877 | open, stacked on #2875 | `9106926c14` |
| A restore refuses a checkpoint after an earlier compile's command (§7) | lane incr-audit | 2026-12-25 | this PR |
| A command whose inputs the run changed after it runs again (§8) | lane incr-audit-2 | 2026-12-26 | stacked on §7 |

## 1. Terms

- **Checkpoint.** A saved copy of the engine's whole state at a point in the run: at
  every page, and also between pages and at timed intervals (DESIGN.md §5.2).
- **Restore.** Putting the engine back to a checkpoint, so that a new compile after an
  edit starts there instead of at the top of the document. The checkpoint chosen is the
  **restart point**.
- **Old run** and **new run.** The old run is the previous compile, whose checkpoints and
  pages are kept. The new run is the compile after the edit.
- **Convergence test.** At a later checkpoint, the new run compares its state with the
  old run's state at the same place. If they are equal, and nothing the old run reads
  later has changed, the rest of the old run would happen again unchanged.
- **Jump.** After a passing test, the engine takes over the old run's later state,
  checkpoints and pages instead of typesetting them again.
- **External effect.** Something a run does outside its own memory that it cannot undo:
  a `\write18` shell command, a pipe (`\input|"cmd"`, `\openout|"cmd"`), a clock read.
  The engine keeps a list of them (`system::record_effect`), and each checkpoint
  records how long the list was there (`effects_len`).
- **Barrier.** An effect that stops convergence. Before these PRs every executed
  command was one (DESIGN.md §4.5, §5.3): the convergence test refused any checkpoint
  with a command after it, so the new run typeset everything up to the last command and
  ran each command again.
- **Read journal.** The engine's log of every file a run opened, looked up or tested,
  with each file's stat signature and content hash. The convergence test uses it to ask
  "has anything the old run reads later changed?"

The mechanisms below fall into two groups. §2 and §3 make a command cheaper or no longer
a barrier when its inputs repeat. §4 and §5 make restores correct and possible when a
command changes files the run made.

## 2. Keeping a makeindex run whose inputs repeat (in PR #2715)

### What it does

imakeidx runs makeindex through restricted `\write18` at `\printindex`. Because a command
was a barrier, a keystroke anywhere before an index typeset every page from the last
checkpoint before the command to the end. On *Infinite Descent* ×2 (four indexes) that was
about 190 ms of engine-thread CPU per key after the edited page was sent (PR #2715's
measurements on the NixOS PC: 431 ms before, 236 ms after, per letter key).

The PR applies latexmk's rule to the convergence test: re-run a tool only when its inputs
changed.

- FlashTeX runs makeindex in-process (`crates/makeindex`). The port now reports to its
  host every file it reads (with the bytes it got), every readability check
  (`access(R_OK)`) and its answer, every file it opens for writing, and every style-file
  lookup (`flashtex_makeindex::Host::note_read`, `note_access`, `note_write`).
- A `\write18` run of it stores a **tool memo** (`system::ToolMemo`) on its external
  effect: the style lookups and their answers, a hash of each file read, each
  readability answer, a hash of each file as the run left it, and the exit status.
- The convergence test gains `Obs::later_effects_kept`. When the old run made effects
  after the checkpoint being tested, they stop being a barrier if every one has a memo
  and would do the same now. Otherwise the effect stays a barrier, as before.
- Kept effects go back on the effects list with their memos (the reattach in
  `checkpoint.rs`), so the next keystroke tests them again.

### Where the names lead (#2796)

In the hosts, whose output directory is their own, a `\write18` makeindex works on the
output directory laid over the project's (`system::own_output_directory`,
`makeindex::EngineHost::over`): a relative name is read there first, then in the project's
directory, and written there. That is what `pdflatex` run in the project's directory
gives: the `.idx` the run just wrote, and an `.ind` the same pass reads. Each name not
found in the output directory is noted in the memo.

The engine run as `pdftex` does not do this, because TeX Live does not. With
`-output-directory=out`, TeX Live 2026's makeindex says "Input index file main.idx not
found.": it opens its files with `fopen`, and uses `TEXMF_OUTPUT_DIRECTORY` only to decide
which absolute names it may write.

The host's own makeindex rule (`host::external`) leaves an `.ind` the run's command made
from the final `.idx` and the run then read (`made_by_the_run`). Its makeindex has none of
the document's options, so the two would otherwise make the file in turns.

### Why it is sound

The rest of the convergence test already establishes that, from the checkpoint, the new
run would go on exactly as the old run did. So it would issue the same commands in the
same order. What remains is to show each command would produce the same result. For each
memo, in order:

- **Each file the tool read holds the same bytes now.**
  - A file the runs themselves write (the `.idx`) passes if it is open in both runs at
    the checkpoint with the same bytes (`written_same`: the jump appends the old run's
    later bytes to them, so the file ends up as the tool read it), or if it is open in
    neither and holds the read bytes now (a later rewrite by the run would write the same
    bytes, because the run goes on as the old one did).
  - A file an earlier memoised tool wrote must be what that tool left.
  - Any other file (the `.ist` style, a missing `main.idx`) must hash the same now, read
    the way the port reads it (`system::tool_read_hash`).
- **Each style lookup gives the same kpathsea answer now** (`makeindex::find_ist_now`),
  and each readability check the same answer.
- **The outputs are already on disk.** Every file the tools wrote must be on disk now as
  the last of them left it (`system::disk_hash`). A tool writing one of TeX's own
  outputs fails the check.
- **The tool is deterministic.** The port reads no clock and no environment beyond the
  process's fixed kpathsea configuration. A run that reads standard input, is refused a
  read or write, reads the transcript (`-p any`), or dies or loops (status below 0)
  keeps no memo.
- **What TeX sees of the tool is already kept.** pdfTeX gives the child its own stdout;
  the log only gets `runsystem(...)...executed safely (allowed).`, which is part of the
  old run's kept terminal output.

### A second check the PR adds: a file the new run's command rewrote

The PR's test found a soundness gap that does not depend on the memo. The convergence
test's list of changed files (`changed`) is fixed when the compile begins. imakeidx's
`\printindex` reads the `.ind` its makeindex has just written, and `theindex`'s
`\twocolumn` ships a page while that file is still open. So an index entry edited before
the index could converge on that page, and the old run's later pages kept the old index.

`Obs::rewritten_since_read` (the code calls it test (b'')) refuses a checkpoint when the
old run will later read a file that one of the new run's own commands has rewritten since
the old run read it. It runs only when the new run has issued a command since its restart.
It compares each such file's stat signature with the journal's, then its hash.

### What makes it fall back

Any failed check leaves the effect a barrier, and the new run goes on live from the last
page checkpoint before it, exactly as before the PR. Every command other than the
in-process makeindex has no memo and stays a barrier: bibtex through `\write18`,
kpsewhich, repstopdf, pipes, `mktex`, clock reads, and `latexminted` (which §3 handles
differently).

### Known gaps (from the PR's review)

- **A `.ind` already in `changed` when the compile begins** (for example after a paused
  run that ran makeindex was abandoned and its `.ind` stayed on disk) is skipped by
  `rewritten_since_read`. If the new run's makeindex rewrites it, the old pages after it
  may be kept with the old index. Main is unsound here too. The reviewer's suggested fix:
  drop `self.changed` from the skip list, and hash the content where `changes` zeroed
  the journal's hash. Not applied at `c9d561f05a`.
- **Lookups are not re-checked**, only reads. A file the new run's command created that
  the old run later only looks up (`\IfFileExists`) is not seen. Also true on main.
- **Hardening:** `memo_last_effect` attaches the memo to whatever effect is last when
  the tool returns. Attaching it by the index captured before the tool runs would be
  safer.

## 3. Replaying a `latexminted` run whose inputs repeat (in PR #2857)

### What it does

minted 3 runs `latexminted config` at a document's first `minted` block and `latexminted
cleanconfig` right after it. Each is a Python process of about 200 ms. An edit before that
block restarts the run before both commands, so both ran again on every such keystroke,
with the same inputs.

Unlike makeindex, `latexminted` is an outside program whose reads the engine cannot see.
So this mechanism does not change convergence. It saves only the process:
`crates/flashtex-engine/src/shellmemo.rs`, called from `system::runsystem` where the shell
would run the command, keeps what a run did, keyed by everything it reads. When a later
run of the same command finds the same key, the engine puts back what the first run left
instead of starting Python.

- **Which commands.** Only `config`, `cleanconfig` and `cleantemp` (`shellmemo::KEPT`),
  written exactly as minted writes them (`latexminted <sub> --timestamp <t> <md5>`, plain
  or quoted by the restricted shell). `highlight`, `styledef`, `clean` and `batch` read
  the cache directory, lexers and styles, so they always run live. So does any command
  line with `--debug`, shell syntax, or a word that needs quoting.
- **The key** hashes everything these subcommands read, per latexminted 0.7.0's source in
  TeX Live 2026:
  - the command line and the working directory;
  - the whole environment, and the user and group ids;
  - each TeX output root (the working directory, `TEXMF_OUTPUT_DIRECTORY`, and
    `TEXMFOUTPUT` from the environment or texmf.cnf) with its identity, owner and mode,
    and every `*.minted` file directly in it with its bytes;
  - the four `.latexminted_config` files (under `$XDG_CONFIG_HOME/latexminted` or
    `~/.config/latexminted`, `~`, `TEXMFHOME` and the working directory): their bytes,
    or the fact that each is absent;
  - the program: stat signatures of the `latexminted` the shell finds on `PATH`, every
    file beside it (its wheels), and the interpreter its `#!` line names.

  The subcommands read no clock: the timestamp is on the command line. If anything in
  the key cannot be read or settled, the command runs live and is not recorded. That
  includes a `TEXMFHOME` with braces or variables, a `*.minted` entry that is a link or a
  directory, and `BASH_ENV` or `ENV` being set.
- **Record.** A live run's terminal output is captured and passed on. Afterwards the
  `*.minted` files in the roots are compared with before. The record holds the files it
  wrote (with their bytes), the files it removed, its stdout, stderr and exit status.
  A run is not recorded if it exits non-zero, or if anything else directly in a root
  changed during it (a file, or a directory such as minted's `_minted` cache). That
  second rule catches a run that does more than the source says it does.
- **Replay.** On a key match the engine writes the recorded files (writes first, then
  removals), prints the output and returns the status. If a replay write fails, the
  command runs live. 64 records are kept per process (`RECORDS_MAX`).

### Why it is sound

- The replayed state is the recorded run's end state. The key covers every file and
  setting these subcommands read, so the same key means the same inputs. The program is
  deterministic on its inputs (no clock, no randomness, output paths fixed by the roots
  and the `md5` argument), so it would make the same changes. Those changes are only
  `*.minted` files in the roots: the "anything else changed" rule confirms it for each
  recorded run.
- **The command is still a barrier.** It is recorded as an external effect before it
  runs (`system::record_effect`), so the incremental engine treats a replay exactly like
  a live run. Convergence, restores and the barrier tests are unchanged.
- **It composes with §4.** `Globals::runsystem` lists the closed outputs before the
  command and notes those gone after it. A replay removes the data file inside that
  window, so the data file is noted as the command's doing, as after a live run.
- **It composes with the scratch-file rule (#2654).** The directory listing is taken in
  `note_barrier` before the command runs. The config file a replay writes is new to that
  listing, as a live run's would be, and `cleanconfig`'s replay removes it.

The PR's review checked the key against latexminted 0.7.0, latexrestricted 0.6.2 and
minted 3.8.0 as shipped in TeX Live 2026, and confirmed with a logging wrapper what a real
pdflatex run writes and deletes. It found no way for a replay to differ from a live run of
the same command on the same inputs.

### What makes it fall back

Every condition above that fails runs the command live: an unknown subcommand or command
line shape, an unreadable part of the key, a key never seen, a failed replay write, and
`FLASHTEX_SHELL_REPLAY=off`. Failed runs are never recorded, and records do not carry over
between processes, so not between projects either.

### Known gaps

- **Another job writing the same output directory during a live run** (a second document
  in the folder, or latexmk in a terminal): `record()` treats every `*.minted` change in a
  root as the run's own, so a later replay would rewrite or delete the other job's
  `_<otherMD5>.*.minted` files. latexminted itself only touches files named with its own
  md5. The reviewer suggested refusing to record when a changed file's name does not
  match the command's md5. Traced, not reproduced; not applied at `2d499a94e4`.
- **Not in the key:** the contents of texmf.cnf and the `kpsewhich` binary. latexminted
  re-runs `kpsewhich --var-value` each time, but the engine reads texmf.cnf only once per
  process anyway.
- **The edit before the first block still restarts before the commands.** The replay
  makes them cheap (0.7 s to 40 ms per key on the PR's 6-page fixture), but the pages
  between the restart point and the last command are still typeset again. Keeping them
  would need a memo like §2's, which needs the tool's reads.

## 4. Outputs a command removed (in PR #2848)

### What was wrong

minted 3 talks to `latexminted` through files. The run writes `_<hash>.data.minted` with
`\openout` and closes it; `\write18{latexminted config ...}` reads it, writes
`_<hash>.config.minted`, and deletes the data file. The run then `\input`s the config
file, and `latexminted cleanconfig` deletes it.

- **Every edit compiled from scratch.** A restore checks that every output file the old
  run opened after the checkpoint is still as the engine left it
  (`checkpoint::changed_outside`), because an abandon or a jump may put the old run's
  bytes back. The data file was gone, so the check reported "changed by another program".
- **Every compile ran five passes.** The scratch-file rule (#2654) treats a file that a
  command made and removed as unchanged, but only directly in the working directory. With
  an output directory (the app always has one), the config file went there, and each pass
  found it changed. Separately, cutting the journal back at a restart dropped the
  directory listing the scratch rule relies on.

### What it does

- **Files a command removed.** After each `\write18`, the engine checks the output files
  it had written and closed. Any the command removed are noted as the run's own doing
  (`system::note_removed_by_command`) until the engine writes the file again. A restore
  accepts such a file as gone. Its saved tail is the new `TailBytes::Absent`, and putting
  the old run back means removing the file:
  - an abandon (`reattach_pending`) removes it;
  - a jump removes it when the old run opened it after the convergence point;
  - a paused run's baseline removes it.

  A file open at the restore target must still be on disk with its bytes, as before. A
  jump at a point where such a file is open fails rather than guess; that point cannot
  pass the convergence test anyway, because the command that removed the file comes
  later and is a barrier.
- **Scratch files in the output directory.** `ReadLog::scratch` also accepts a file
  directly in the output directory. Before the run's first command, `note_barrier` lists
  that directory along with the working directory. `truncate_journal` keeps the listing
  when the part it keeps includes that first command (`effects_len > 0`); a run that
  restarts before the command lists again.

### Why it is sound

- Only files the engine closed, and that were on disk as it left them just before the
  command, count. If such a file is gone just after the command, the command removed it.
  "Gone" is then how the old run left the file, so putting the old run back means no
  file. The old run's bytes are never claimed: `pending_old_*` return nothing for it, so
  `written_same`, test (b') and `revalidate` treat the file as unknown.
- Commands stay barriers. The new run re-runs `latexminted` and converges only after its
  last command.
- The scratch rule is latexmk's "absent before, absent after" rule, and holds for the
  output directory with the same listing and tests. A file that existed before the
  commands and that they remove still counts as changed.

### Known gaps (from the PR's review)

- A paused run abandoned with an absent baseline is put back by `put_back` (bytes `None`)
  without `mark_removed_by_command`, so the next edit compiles cold. Speed only; belief,
  not run.
- The PR's `host_tools` test checks pass modes and that the temp files are gone, but does
  not compare output with a fresh compile.
- The review found an older, separate soundness bug: an output closed before a checkpoint
  and deleted by a later command. That is #2867, fixed by §5.

## 5. A restore refuses a checkpoint whose files a later command changed (in PRs #2875 and #2877)

### What was wrong (#2867)

A restore leaves the file system as the old run left it. A `\write18` after the restore
target may have removed or changed a file the run had made before the target. The
restore then ran the commands after the target on what that command left, while a run
from scratch makes the file again first.

Repro from the issue: page one `\openout`s `tool-data.txt` and closes it. A command on
page two tests for the file, writes `found` or `missing` to `flag.tex`, and removes
`tool-data.txt`. A cold compile says `found`. An edit on page two restored the checkpoint
after page one, ran the command again, and said `missing`. `checkpoint::changed_outside`
checked only files open at the target or opened after it.

### The rule

A checkpoint is restorable only if the files the run had made by then are as they were
there.

- **Each command notes what it changed** (#2875). Just before and after a `\write18`, the
  engine stamps (length, mtime, inode) the files in the working directory and the output
  directory, plus every output file the engine wrote. Files whose stamp differs, each with
  its stamp before the command, go on the command's external effect (`changed`, with
  `opens`, the count of output opens when it ran). Because the record sits on the effect,
  restores, abandons and jumps carry it with the effects list. A jump renumbers `opens`
  into the new run's numbering (`append_external_effects_at`).
- **The check** (`system::changed_by_command_since`). For each file a command after the
  target changed, take its first such change: what the file was just before it is what it
  was at the target. The checkpoint is refused when all of these hold:
  - the run made the file before the target (the engine wrote it, or an earlier command
    made or changed it);
  - the engine did not open the file again between the target and the command (the
    existing instance and tail logic owns that case);
  - the file is not back as it was.

  A checkpoint is also refused if a file a command made before the target was opened for
  output by the engine after the target, because no copy of the command's version is
  kept.
- **One rule for walking back and for refusing.** `checkpoint::unrestorable` combines
  `rewritten_since` and the new check. `Globals::restorable` uses it, so the restart point
  walks back past such a checkpoint (in the repro, to before page one's `\openout`)
  instead of compiling from scratch. `restore` and `restore_discard` refuse with the same
  reason.
- **Subfolders** (#2877). `command_scene` walks the whole trees of the working and output
  directories, not just their top level: minted's `_minted-*` folders, an `\include`'s
  outputs in a subfolder, anything a command makes deeper down. It does not follow
  symbolic links to directories, nor `.git`, `.hg` and `.svn`. An output directory inside
  the working directory is listed once. A subfolder whose own stamp is unchanged since its
  last listing keeps that listing, but every file in it is stamped again (review fix
  `9106926c14`; see the gaps below for why). The walk stops at 20,000 entries
  (`SCENE_MAX`); past that, a command's changes are unknown (`FsChange::unknown`) and
  every checkpoint before it is refused.
- **Pipes** (#2877). `\openout|"cmd"` and `\input|"cmd"` take a snapshot when the command
  starts (`run_popen`) and compare it when the pipe is waited for (`pipe_waited`, from
  `AlphaFile::close` and the XeTeX engine's close). No checkpoint is taken while a pipe
  is open (`AlphaFile::snapshot`), so every change lands before the next checkpoint. The
  engine may write its own files while the pipe's command runs; a file whose stamp is the
  engine's own last write, with no other program's change in between (`FOREIGN`), does
  not count as the command's change.

### Why it is sound

A restore is correct when the state it resumes from, memory and files, is what a run from
scratch would have at that point. Memory comes from the checkpoint. For files, a run from
scratch has, at the target, exactly the files the run had made by then, as they were then.
Files the run did not make (the project's own files, files a command made after the
target such as minted's cache or a later `.ind`) would be found as they are by a run from
scratch too, so they are left alone. For files the run made, the first later change by a
command records their state at the target; if any such file is not back to that state,
the restore would see something a run from scratch would not, so it is refused and the
restart walks back.

The PR's review checked renames (`mv X X.bak` is refused; moving it back keeps inode,
mtime and length, so it is correctly unchanged), a command before the checkpoint that
changes an output the engine reopens after it (`keep_instance` keeps no instance, so
`instances_at` refuses), mtime-only changes (refused, which is safe), an output rewritten
by another program between compiles (the compile goes cold and is correct), and the
`opens` renumbering on a jump.

### What makes it fall back

A refused checkpoint makes the restart walk back to an earlier one, and in the worst case
to the start. The walk limit and any unreadable tree make a command's changes unknown,
which refuses every checkpoint before that command.

A persisted S₀ or S₁ (the snapshots after the preamble, DESIGN.md §5.1) needs no record:
neither allows a command before it, and their restore writes back the files closed before
them.

### Known gaps

- **Coarse mtimes.** On file systems with coarse timestamps (HFS+ has 1 s, exFAT about
  10 ms), a same-length rewrite in place within the same tick keeps the stamp. This is
  true of every stamp check in the engine. Unverified.
- **A pipe that is never closed** (`\openin5=|"..."` without `\closein`) is never waited
  for, so a checkpoint before it stays restorable whatever its command removed. Traced,
  not run.
- **Cost of the subfolder walk.** The first version of #2877 skipped stamping files in an
  unchanged subfolder, except files the run already knew. Review found that a command
  that rewrites a file in place (`printf one > sub/val.tex`) does not change the folder's
  stamp, so its first rewrite was never seen and later ones were not either; the fix
  stamps every file again. #2877 measured the skip as saving a few ms per command for
  1,000 files in subfolders (minted key 37–41 ms without the skip, 30 ms with it); the
  cost of the fix was not measured.

## 6. How the mechanisms fit together

| Mechanism | Changes convergence? | Changes restores? | Off switch |
|---|---|---|---|
| makeindex memo (§2) | yes: a memoised command can stop being a barrier | no | none |
| latexminted replay (§3) | no: the command stays a barrier | no | `FLASHTEX_SHELL_REPLAY=off` |
| Removed outputs (§4) | no | yes: a file a command removed may be absent at a restore | none |
| Restore file checks (§5) | no | yes: a checkpoint may be refused | none |
| Earlier compiles' commands (§7) | no | yes: a checkpoint after one may be refused | none |

On a minted document the last three meet: #2848 makes the edits incremental at all, #2857 makes
the two commands before the first block cheap, and #2875/#2877 make restores across them
safe. Each of these PRs reports random edits of minted documents (`mintsound`: ordinary
text, a line of code in a block, a section title) on the stack it builds on, with 0
failures: 120 edits for #2857 (on #2715 + #2848), and 72 each for #2875 and #2877 (on
main + #2848 + #2857, plus #2875 for #2877). After each edit the held pages and `.aux`
must equal a fresh host's, and the exported PDF must match `latexmk -pdf` from TeX Live
2026 at DESIGN.md §1.1's P-T2 tier (the same font subsets and content streams after qpdf
normalisation and object renumbering).

## 7. A restore refuses a checkpoint after an earlier compile's command (lane incr-audit)

### What was wrong

A command reads files no journal lists: bibtex reads the `.bib`, a pipe reads whatever its
program reads. The convergence test treated a command as a barrier (§1), and the
preamble's commands made S₀ fail its key (`host::Key::check_fresh`). A restart point after a
command in the body was still accepted: the new run kept what the command did in the old
run. With no edit at all, the compile answered `unchanged`. A run from scratch runs the
command again on the files as they are now. Repro (`tests/incremental.rs`,
`a_write18_of_an_earlier_compile_runs_again`): page 2 runs `\immediate\write18{bibtex
refs-job}` on an `.aux` of the project's, page 4 inputs `refs-job.bbl`, and only `refs.bib`
is edited. The host kept the old `.bbl` and the old PDF.

### The rule

`system::stale_command_before(n)` returns the first of a checkpoint's first `n` external
effects that matches all of these:
- an earlier compile ran it: its `seq` is below the count `system::commands_stale_now` took
  when the current `Session::compile` began;
- it is a `write18`, `pipe-in` or `pipe-out`;
- it is not shown to give what it gave then.

`checkpoint::unrestorable` refuses a checkpoint after such a command, so
`Globals::restorable`, every restart-point search and every restore refuse it, and the
restart walks back to before the command, or the compile runs from scratch. The
`unchanged` early return asks the same question of the whole run.

Shown to give the same:
- the in-process makeindex (§2), when its style lookups, its reads and its readability
  checks are the same now, except for files the run had opened for output before the
  command (such as an `.idx` closed just before it): a checkpoint after the command has the
  same prefix of them. A file the run writes only after the command is compared (§8);
- minted's kept `latexminted` subcommands (§3, `shellmemo::kept`), when what they read that
  the run does not write before them is the same (`shellmemo::inputs_key`, kept with the
  effect at the run): the working directory, the environment, the ids, the roots, the
  `.latexminted_config` files, the program, and `config`'s data file unless the run wrote it
  before the command. The other `*.minted` files are not read: `config` removes them, and
  `cleanconfig` and `cleantemp` only remove.

The clock reads and mktex's font files are left alone. A run from scratch reads another
clock, and the journal lists the read of a made font.

### What it costs

A document whose body runs a command that is not exempt never answers `unchanged`. Each
compile restarts before the command's page and runs the command again, as a run from
scratch does. A `latexminted highlight` runs only on a cache miss. Once its block is in the
cache, the next compile that restarts before it runs no command, and later compiles are free
again. The XeTeX resident host already refused every page checkpoint after a command
(`restart_page`).

## 8. A command whose inputs the run changed after it runs again (lane incr-audit-2)

### What was wrong

§7 refuses a restore past an earlier compile's command whose inputs changed, but only at the
start of a compile. Within one compile, a command may read a file the run writes only on a
later page: makeindex reads an `.idx` that a later `\openout` truncates and writes again, or
a `cp`/`bibtex` reads such a file. The command reads what the run before left there. An edit
between the two changes what the later page writes, and a run from scratch on what the compile
left runs the command again on it (latexmk's next run). The compile ended after one pass, with
the command's result for the old file. The fuzz lane's shell-files document and
`tests/incremental.rs` `a_command_reading_a_file_a_later_page_writes_runs_again` (makeindex
on `other.idx`, bibtex on `refs-job.aux`) show it.

### The rule

At the end of each pass (`incr::Session::dirty`), `system::command_input_moved` looks at every
command of the run:
- a memoised makeindex: a file it read that the run had not opened for output before it and
  that holds other bytes now (`tool_inputs_changed`);
- a command whose reads are not known (not memoised, not a kept `latexminted`): each text
  file the run first opened for output after it (`ExternalEffect::held`, noted at
  `open_output_file` with the hash of what the file held just before that open) that holds
  other bytes at the end. The PDF, DVI, format and `.log` are not noted.
- a kept `latexminted` reads nothing the run writes after it.

If one is found, the pass is not the last: `commands_stale_now` marks the compile's commands
stale, and the next pass restarts before the command and runs it again, as the scratch chain's
next run does.

Not covered: an unknown command that reads a file a later *command* changes (the effects keep
only stamps of those).

### What it costs

A pass more where a command's input changed in the run, which the scratch chain also pays. A
document whose commands read only files written before them pays nothing; the check hashes
the noted files once per pass.
