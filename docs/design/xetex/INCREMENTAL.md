# Unicode mode: how the XeTeX engine recompiles after a key

What `flashtex-host-unicode` does today, checked against the code on 2026-12-27. The code is in
`crates/flashtex-xetex/src`: `resident.rs` (where a run starts and what a stopped run leaves),
`ckpt.rs` (checkpoints), `conv.rs` and `iso.rs` (joining the last run), `regtrack.rs` and
`lineshift.rs` (two of the join's rules), `s0file.rs` (the state on disk), `host/` (the socket, the
passes and the tools). How the pdfTeX engine does it is [KEYSTROKE.md](../engine-v2/KEYSTROKE.md).
The terms are the same; the code is separate and does less (see "What it lacks").

## 1. In short

1. The Mac app sends the edit to the host. One engine thread serves the whole process and does one
   run at a time.
2. The run starts from the newest state kept from an earlier run that had read nothing of the
   change: a page of the document, the end of the preamble, or the loaded format.
3. The edited page is typeset and sent first.
4. The run goes on until its state equals the last run's at the same page. It then takes over the
   last run's later pages. If that never happens, it typesets to the end.
5. More passes follow while a file such as the `.aux` changed. Then `DONE` is sent.

An export is always a new process that compiles from the format. It uses none of this.

## 2. What is kept

**The format point.** The first run keeps the state right after the format is loaded. A later run
of the same command line restores it, while the format file is unchanged.

**S₀, the state at `\begin{document}`.** It holds TeX's memory, the open files and how far they were
read, the bytes of the files being written, the terminal's text, and the shaping state of each font.
It is used again only while everything read before it is the same: the files, what was looked up, the
clock, the command line, and the font directories when the preamble named a font by its name. S₀ is
not taken when a page was shipped or a shell command ran in the preamble, or when a pipe is open.

**S₀ on disk.** With `--s0-cache DIR` or `FLASHTEX_S0_CACHE`, S₀ is written once the host has been
idle for 50 ms, and the write stops when a request comes. The file holds only the 16 KB pieces that
differ from the state after the format, which all documents of that format share in one `.xs0base`
file. Fonts, encoding maps and maths assemblies are made again from what they were loaded from. A
reopened document starts at S₀ when its key, its fonts and its shared base still hold.

**A checkpoint after every page.** It holds the changes to TeX's memory since the one before, the
lengths of the output files, the pages shipped so far (shared, not copied) and the positions in the
logs of section 4. There is none inside a page.

**The budget.** The format point, S₀ and the newest page always stay, and so does the restart point
during its run. Over the budget, every page within `dense` pages of the last edit stays. The others
are thinned, at wider distances farther out, until they fit in half the budget.

| Mode | Budget | `dense` |
|---|---|---|
| Low Memory | 32 MiB | 4 pages |
| Balanced (default) | 1 GiB | 16 pages |
| High Performance | a quarter of the memory, 1 to 4 GiB | 512 pages |

**What the client holds.** Per connection, the host remembers every page and form it sent, and every
font program. A frame the client already has is not written again.

## 3. Where a run starts

The newest page checkpoint is taken for which all of this holds:

- every changed file was unread by then, or was read only up to its first changed byte and is
  still open;
- no earlier file lookup now finds another file;
- no shell command ran after S₀;
- the output files are as the engine left them, or can be put back.

If there is none, the run starts at S₀, then at the format point, then from nothing. A restore that
fails falls back in the same order. A font directory changed since a font named only in the body was
loaded drops the pages but not S₀.

Four things would send most keys far back, so they have rules of their own:

- **A chapter whose size LaTeX asked for.** LaTeX asks for a file's size before `\input`, so an edit
  in a chapter changes something read before the chapter began. The first such key starts there,
  shows that the size made no difference, and then goes to the page beside the edit. After that a
  key goes there at once, while the size has the same number of digits, and a later pass
  checks it. The check is not needed for files the runs write themselves.
- **A `.aux` the last run rewrote.** The key's run takes such files as the last run read them, so it
  can start beside the edit. A full pass that reads the new ones follows. Because S₀ depends on the
  `.aux`, that pass starts at the format point. The last run is set aside meanwhile and put back
  if a key stops the pass. After a reopen there is no format point: the pass starts from nothing in
  an engine of its own, and the last run's engine is the one set aside. In Low Memory, or when its
  checkpoints hold more than 256 MB (`ASIDE_BYTES`), it is dropped instead.
- **An earlier edit that no complete run has taken up**, 8 pages or more before this one
  (`FAR_PAGES`). The first run leaves it out and the next one takes it up.
- **A stopped run with nothing to go back to.** What it wrote is kept with its checkpoints, so that
  the next run can go on from one of its pages (#3419).

## 4. Joining the last run

At a page past the edit, after the typed page is out, the new run's state is compared with the last
run's state at the same page. The comparison (`iso.rs`) walks both states from their roots and
compares every field. It is prepared only where the last run went at least 3 pages past the restart,
and made at most 8 times a run.

Equal means the same open files at the same places (moved by the edit), the same number of shell
commands, the same memory apart from values nothing reads again, and no file changed that the last
run read later. Then the run takes the last run's state and pages, and typesets on from the last
page the last run can lend. `\end{document}` always runs again.

Some values may differ. The run then takes over only the pages before the last run first uses them:

- **Line numbers.** A typed or removed new line moves every later line. A moved line counts as
  equal, and each page taken over has its lines put right when it is restored. A checkpoint whose
  lines cannot be put right is dropped. The first moved line that is read or printed ends the
  reuse. An Overfull box prints its lines, so a run joins only up to the next one.
- **`history`**, TeX's worst warning so far. It only rises and nothing reads it before the end. The
  pages taken over get the larger of the new run's value and what the last run raised it to later.
- **`\count`, `\dimen`, `\skip` and `\muskip` registers 0 to 255, sparse `\count` and `\dimen`
  registers, and macros.** xeCJK and expl3 leave such values behind after a key, and later text sets
  them before it reads them. `changes/regtrack.ch` logs every use, definition and restore of them,
  and `regtrack::follow` takes the differing value through the last run's log: a local definition
  saves it, the group's end brings it back, a use stops the reuse. A pointer cannot be written into
  every kept state, so each page taken over carries a correction that any restore of it applies
  (`PageCk::fix`). Box and token registers and sparse skip registers have no such rule.
- **A line read but not used yet** (`dormant.rs`).

The registers, the macros and the unread line are set aside only where the join keeps at least as
many pages as it typesets again.

A page kept from the last run keeps its click positions: a source position keeps its number for as
long as the engine lives and moves with its line. An undone run puts them back from a copy.

OpenType maths makes a character only to ask for its glyph and never frees it. Such a character is
marked after its last use (`iso::DEAD_NODE_WORD`), and the comparison skips it.

## 5. What a newer key stops

The engine looks for newer work between commands, at macro calls, at input lines, at pages and
inside the comparison.

- A **newer key** waits until the page typed on is out, or 3 pages have come out unchanged
  (`PROTECT_PAGES`). A comparison never makes it wait.
- A **cancel** or a closed connection stops the run at once.
- A stopped run puts the output files back, and the last complete run's checkpoints return. If it
  had already joined the last run, it counts as complete.

## 6. Passes and tools

Another pass follows when an `.aux`, `.toc`, `.lof`, `.lot`, `.out`, `.nav`, `.snm`, `.vrb`, `.loa`
or `.thm` file changed, or when a run left something out (section 3). At most 5 passes and 5 rounds
of tools are made. bibtex, biber or makeindex, when due, runs before the next pass.

## 7. What it lacks

Compared with the pdfTeX engine, the Unicode engine has:

- no checkpoint inside a page, so a key typesets its page from the top;
- no going back to a stopped run's own checkpoint while the last run's later pages stay;
- no preparation of the place clicked on (`ATTEND`) or of the next key;
- no stored pages for a reopen, only S₀, so a reopen typesets from `\begin{document}`;
- no remembered boxes and pictures;
- no rule for a counter shifted by a constant;
- no `includeonly`; and `viewport` only decides when `PAGES` is sent, not what is typeset first.

Known gap: the column the log has reached can differ after a warning, and such a key typesets to
the end.

## 8. Limits

| Name | Value | At the limit |
|---|---|---|
| `MAX_PASSES`, `MAX_ROUNDS` (`host/compile.rs`) | 5, 5 | no more passes, no more tool rounds |
| `PROTECT_PAGES` (`resident.rs`) | 3 pages | a newer key may stop the run |
| `FAR_PAGES` (shared with the pdfTeX engine) | 8 pages | an earlier edit is left for the next run |
| Comparisons in a run (`conv.rs`) | 8 | the run typesets to the end |
| `regtrack::CAP` | 8,388,608 events a run | the register rule refuses |
| `conv::MAX_TOKS` | 65,536 tokens in one macro | that macro's rule refuses |
| Shared base file unused (`s0file::BASE_GRACE`) | 24 hours | it is deleted |
| Tool timeout (`--tool-timeout`) | 120 s | the tool is stopped |

## 9. Switches

None is a setting in the app.

| Switch | Default | Effect |
|---|---|---|
| `FLASHTEX_S0_CACHE` | none | the folder for S₀ files (`--s0-cache`) |
| `FLASHTEX_PROFILE` | `balanced` | `low-memory`, `balanced`, `high-performance` |
| `FLASHTEX_BUDGET`, `FLASHTEX_DENSE` | the mode's | bytes, pages |
| `FLASHTEX_UNICODE_INPROCESS` | on | `0`: every run is a new process, with nothing kept. The comparison path |
| `FLASHTEX_UNICODE_SPARES`, `_SPARE_CAP`, `_SPARE_TTL` | on, 2, 120 s | only with `INPROCESS=0`: processes started ahead with the format loaded |
| `FLASHTEX_UNICODE_FORMAT_POINT`, `_S0`, `_PAGES` | on | `0`: that kind of checkpoint is not used |
| `FLASHTEX_UNICODE_CONV` | on | `0`: never join the last run; `measure`: compare without joining |
| `FLASHTEX_REGTRACK`, `FLASHTEX_DORMANT` | on | `off`: that rule is not used |
| `FLASHTEX_SOURCE_MAP` | on | `0`: no click positions |
| `FLASHTEX_FSWATCH` | on | `off`: files are checked one by one |
| `FLASHTEX_HOST_QOS` | user-interactive | `default`: macOS chooses the priority |
| `FLASHTEX_UNICODE_DEBUG`, `_CONV_DEBUG`, `_CHECKMEM`, `_MEMSTAT`, `FLASHTEX_ISO_TRACE`, `FLASHTEX_ISO_WATCH` | off | debugging output |

## 10. How it is checked

- `crates/flashtex-xetex/tests/host.rs` compares pages, output files and logs after an edit with a
  new compile of the same text. Each rule of section 4 has a case that fails without it.
- `tools/incr-bench/unicode.py --verify` does so for every key of a bench document, and
  `tools/incr-bench/unicode_reopen.py` for a reopen.
- `.github/workflows/sweeps-unicode.yml` runs longer edit sequences.
