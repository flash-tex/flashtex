# Unicode mode: from cold runs to an incremental host

Lane XETEX-FAST, 2026-10-10. A short design note: what makes a Unicode-mode
keystroke slow today, what landed in this lane, and how the Unicode host
becomes incremental after the runtime extraction (R2, PLAN.md §3.3). Nothing
here is implemented beyond §2. `docs/design/engine-v2/DESIGN.md` (§5) governs.

## 1. Where a keystroke goes today

`flashtex-host-unicode` (PLAN.md §4C) runs every compile as a new process
of the engine, from the format, to the end of the document. Measured on
mac-m1max-a (instructions retired, `/usr/bin/time -l`, warm `.aux`, best of
three; the machine was loaded, so instruction counts, not times, are the
measure here):

| document | whole run | process start to format loaded | the document |
|---|---:|---:|---:|
| article + amsmath + graphicx (Latin Modern OTF) | 1,918 M | 1,138 M (59 %) | 780 M |
| fontspec, `\setmainfont{Georgia}` | 4,003 M | 1,138 M + fonts' catalog 750 M | 2,115 M |
| unicode-math + amsmath | 8,072 M | 1,138 M (14 %) | 6,934 M |
| fontspec, 11 pages | 4,483 M | 1,145 M (26 %) | 3,338 M |

The first 1.1 G instructions are the same at every keystroke: the process
start, kpathsea's start-up (`texmf.cnf`, `ls-R`), `initialize` and
`init_prim` over XeTeX's Unicode-sized `eqtb`, and the undump of the 27 MB
`xelatex.fmt`. A document that names a system font adds the fonts' catalog
(a walk of the font directories, the name cache, about 750 M). The rest is
TeX itself running the preamble and the pages: for unicode-math, 86 % of the
run is `unicode-math`'s and `expl3`'s macros at `\usepackage` time, which only
a post-preamble snapshot (S₀) removes. TeX Live's `xelatex -no-pdf` spends
about the same (1,702 M, 3,387 M, 7,793 M and 3,732 M on these documents),
and its PDF goes through xdvipdfmx after that: FlashTeX's engine is not slow,
it is cold.

## 2. What landed in this lane (cold path)

- **Hot spares** (`src/host/spare.rs`): while a document is being compiled,
  the host keeps the next run started and stopped just after the format is
  loaded, and lets it go when the next compile comes, if nothing it read has
  changed (the command, the format file, the main file's `%&` line, and the
  font directories for a prepared catalog). This is the child-per-run
  counterpart of Classic's resident engine with `fmtimage` (#1750). Output is
  byte-identical (PDF, log, display list) with and without spares.
- **The font map is indexed, not parsed** (`src/out/fontmap.rs`): 46,000
  lines of `pdftex.map` are indexed by TFM name, and a line is parsed when its
  font is used.
- **Children run without the resolver's lookup memo**, which only pays off
  in a resident engine.

A spare holds about 200 MB while it waits, for at most
`FLASHTEX_UNICODE_SPARE_TTL` seconds (default 120): at most one a document
and two in all (`FLASHTEX_UNICODE_SPARE_CAP`), none in the Low Memory
performance mode (a switch to it ends the spare; the host now has
`profile-v1`). A spare is started exactly as the run it replaces: its key is
the whole command (arguments, so shell escape and the other compile
settings; directory; the host's environment, so read confinement, Live
Share roots and `openout_any`) and the external-tools setting. It costs no CPU
while it waits (DESIGN.md §5.1, decision 10, forbids spinning, not
residency) and none before the first compile of a document (decision 8:
nothing is kept warm in advance; the first compile is a cold one). Spares
end when the incremental host below replaces runs in their own processes.

## 3. What Classic's incremental machinery gives, and what is pdfTeX's

Reusable once R2 moves it into the shared runtime crate, because it works on
web2rust's word space and on files, not on pdfTeX's data structures:

- `arena.rs`: the flat word space, the dirty bitmap, undo and redo logs,
  compaction, `diff_branch`; `checkpoint.rs`'s sealing and restoring of the
  word space and of file positions.
- `incr.rs`'s session: changed-file detection (common prefix and suffix),
  the restart search by consumed input, retention under the budget, viewport
  first, the background finish, the `.aux` pass rules (§5.5) and external
  tools; `readset.rs`, `revalidate.rs`, `lookupproof.rs`, `hashcache.rs`,
  `texlines.rs` and `midline.rs` (input consumed by whole lines).
- `fmtimage.rs` (the format image) and the resident host's protocol code
  (`host/resident.rs`, `host/server.rs`).

pdfTeX's own, each needing a XeTeX counterpart written against `xetex.web`:

- **Change files.** `checkpoint.ch` (the hook at `big_switch`),
  `fmtimage.ch`, `lineshift.ch`, `readset.ch`, `throughput.ch` and the
  intrinsics (`intrinsics.rs`) are written against `pdftex.web`'s sections.
  `xetex.web` shares TeX's core but not its numbering or its extensions.
- **`iso.rs`** (structural comparison for convergence) walks pdfTeX's node
  layouts. XeTeX adds `native_word_node`, `glyph_node`, `pic_node` and
  `pdf_node` whatsits with handles in them, and a Unicode `eqtb`.
- **The dead-word whitelist** (`positions_only` and the rules citing
  `pdftex.web`) has to be redone from `xetex.web`, each rule with its
  soundness case (DESIGN.md §5.3, adopted 2026-10-01).
- **`CState`** (pdfTeX's C parts) becomes XeTeX's state outside the word
  space, next section.

## 4. What a XeTeX checkpoint must hold

- **The handle table** (`state.rs`'s `Handles`): glyph-info arrays, picture
  paths, and as `Other` the fonts' layout engines (FreeType face and size,
  HarfBuzz face and font, the font's feature and script settings), TECkit
  converters and OpenType math assemblies. Checkpoints already copy the
  table and share the objects (PLAN.md §4.7). Shared objects must not carry
  state that changes later answers: FreeType's glyph slot and HarfBuzz's
  shape-plan and table caches are caches (belief, to be tested by a
  soundness case that shapes the same word before and after a restore);
  TECkit converters are reset per conversion (`applymapping`) (belief, same).
- **The font manager** (`Host::font_mgr`): the catalog is immutable; the
  manager's maps fill as names are looked up and change later answers, so it
  is saved copy-on-write (already in `Saved`).
- **OS font references.** A checkpoint is valid only while the files it
  loaded are: every font file a run opened (path, size, times, inode) goes
  into the read-set, and for fonts found by name the font directories'
  identities too (the rule spares use, which is fontconfig's own). A changed
  font restarts before its `\font`.
- **The output** (`Host::out`, not saved yet): the display-list document
  (defined fonts and their resource ids, images, forms, named objects and
  the outline, pending map lines), the PDF writer's per-page records, and
  the XDV bytes of a page not yet read. It plays the part of Classic's
  external-effect log.
- Not saved, as now: the normalizers, `mapping_out_length`, the FreeType
  library, the start time (the run's).

## 5. Order of work after R2

1. **R2** (owned elsewhere): the shared runtime crate and the engine trait,
   with every process-wide `static` of the runtime made per-engine, and the
   engine's exits (`final_end`, `exit_process`) returning to the host instead
   of ending the process.
2. **A resident Unicode engine, cold runs in-process** (L1 without S₀): the
   engine runs on the host's thread from a fresh `Globals` per run, with the
   format image (`fmtimage.ch` for `xetex.web`) and the kpathsea and font
   catalogs kept in the process. Gate: P-T1 lockstep, XDV and the PDF parity
   baseline unchanged; spares removed.
   *Landed (lane XETEX-INCR, step 1), before R2:* `src/resident.rs`,
   `src/host/inproc.rs`. The engine is kept between runs, and the state
   right after the format load is a checkpoint (`changes/resident.ch`'s
   `flashtex_format_ready`) that later runs of the same command line and
   unchanged format file restore, then run the rest of the main program
   (`run_after_format`): no `fmtimage.ch`, no `initialize`/`init_prim` at
   all. The clock is the session's (as Classic's), the terminal and the
   output's reports are captured, exits unwind, and a run stops at its host's
   cancel (`flashtex_poll` between commands and at each macro call). The
   runtime is still per process, so one engine thread serves the process.
   Spares remain behind `FLASHTEX_UNICODE_INPROCESS=0`, as the comparison
   path; `tools/incr-bench/unicode.py --verify` compares every in-process
   compile with a from-scratch one in a process of its own.
3. **S₀** at `\begin{document}`, keyed by the read-set (font files and
   directories included). This is the step that matters for unicode-math.
   *Landed (lane XETEX-INCR, step 2):* `changes/checkpoint.ch` (Classic's
   arming at `\document` and the hook at `big_switch`, against `xetex.web`;
   `resume_main_control`), `src/ckpt.rs` (the record: every file global's
   stream, an output file's bytes so far being written back on a restore;
   the captured terminal; the run's state outside the word space; each
   layout engine's shaping state). The key is Classic's `host::Key`, checked
   by Classic's code, built from the same read journal (this engine's own
   opens now note their files: the output-directory shortcut, font files,
   `\filemoddate` and the other whole reads), plus the font directories
   when the preamble named a font. §4's two beliefs, tested
   (`ckpt::tests`): HarfBuzz/FreeType answers and TECkit conversions do
   not depend on what was asked before; but a layout engine keeps the last
   shaping's shaper and script, which `usingOpenType`/`usingGraphite` read,
   so the record keeps them and a restore puts them back. S₀ is refused
   when a page shipped before it (the output's state is not kept yet: step
   4), and when the preamble ran a shell command.
   *Persisted (lane UNICODE-POLISH):* with `--s0-cache DIR` (or
   `FLASHTEX_S0_CACHE`), a compile that took a new S₀ saves it to
   `DIR/<hash of the command line and directories>.xs0` after its `DONE`
   (`src/s0file.rs`; the engine thread copies the chunks out, a thread of
   its own writes them through a temporary file and a rename; Low Memory
   writes in place, with no copy). A host with no state for a document
   opens it: the nonzero chunks are mapped copy-on-write (Classic's v5
   layout), and the state outside the word space is made again: the handle
   table's objects from their recipes (a layout engine from its font file,
   face, size and options; a TECkit mapping from its file; glyph-info
   arrays, pictures' paths and OpenType assemblies as data), the font
   manager by making its lookups again over the catalog, the source map as
   it was at S₀. It is refused unless the command line, directories and
   format file are the same, S₀'s key holds (Classic's checks, the
   arm-window reads included), the font directories are unchanged, and
   every font and mapping file its objects are made from has the same
   content. *A delta against a base (lane UNICODE-FINISH):* a page of S₀
   equal, byte for byte, to the state after the format load is recorded as
   a reference to a base (`DIR/<hash of the format file, engine build and
   layout>.xs0base`, written once from the format point and shared by
   every document of the format), not stored; the S₀ file holds the pages
   that differ (3–16 MB where it held 90–102 MB), a reopen maps the rest
   from the base, and a base that is missing or made again (its nonce)
   refuses S₀. The writer thread compares, off the engine thread.
   `tools/incr-bench/unicode_reopen.py` checks a reopen after an
   edit in the body (from S₀), in the preamble and of a font file
   (refused) against a from-scratch compile, and times a cold open against
   a reopen.
4. **L2 checkpoints** at `\shipout` with §4's state, `checkpoint.ch` for
   `xetex.web`.
   *Landed (lane XETEX-INCR, step 3), with L3's restart (not its
   convergence):* after S₀, a checkpoint at the first `big_switch` after
   each shipout (`ckpt::PageCk`). It keeps the output's document (pages
   and forms shared, `Arc`), output files by length only (a restore cuts
   them back while `system::outside_change` says the engine's last write
   is what is there, and while no file open before the checkpoint was
   opened again after it), and the terminal by length. A compile whose S₀
   key holds restarts from the newest page checkpoint before what changed
   (`resident::Engine::restart_page`): every file read by then unchanged,
   but a file still open there may have changed after the bytes consumed
   (the edit's place against the user's files as the last run read them),
   and no lookup finds another file. The pages before it are sent again
   from the checkpoint's document (each page's frame made once, kept in
   its `Built`), then the run goes on to the end: no convergence yet, so
   the pages after the edit are typeset again (`done` grows with the
   document), but the edited page comes after a page or two.
   *Retention (lane UNICODE-POLISH):* the checkpoints are kept within the
   performance mode's budget (`ckpt::Retention`, `ckpt::thin`, Classic's
   `incr::thin` without segment checkpoints): the format point, S₀, the
   newest page's and the restart point stay; within `dense` pages of the
   last edit every page checkpoint stays; further out they are thinned
   log-spaced until what they hold (the word space's logs and the source
   map's side-table copies, `Globals::kept_bytes`) fits half the budget.
   Balanced and High Performance keep Classic's budgets (1 GiB and up);
   Low Memory keeps 32 MB (`ckpt::LOW_BUDGET`) and, like Classic's, a
   resident engine: it used to keep no engine between compiles (55 MB
   idle, 725 ms a keystroke on a 109-page fontspec document; now 210 MB
   and 15 ms). The source map's side table, once shared with checkpoints
   in 64 KB chunks (1.7 MB a page), is shared in 512-byte leaves under
   1 KB groups (0.15 MB a page), and a fresh run gives back the word
   space's pages that hold only zeros (77 MB, as Classic's idle trim
   does): Balanced holds 223 MB on that document where it held 540 MB.
5. **L3 restart and converge**: `iso.rs` for XeTeX's nodes, the dead-word
   rules from `xetex.web`, line shifting; a soundness case for every rule and
   the soundness sweep (incremental equal to cold, frame by frame).
   *Dead native characters (lane UNICODE):* `compute_ot_math_accent_pos`
   and `make_scripts`'s OpenType math kerning make a native character
   only to ask for its glyph and never free it (xetex.web leaks one node
   per accent or script in an OpenType math font). The nodes lie wherever
   the allocator put them, so after an edit every test failed on
   `mem[..] differs outside what the walk compared`, and a unicode-math
   document typeset all its later pages again (T7's `full-120` with
   fontspec and unicode-math: DONE 1.4 s after a keystroke in the middle).
   `changes/checkpoint.ch` fills such a node with `iso::DEAD_NODE_WORD`
   after its last use, and the test reads that word as garbage; the node
   stays allocated, so xetex's allocation and memory statistics are kept.
   *State that differs and is never read again (lane xe-incr):* two kinds of
   difference made an edit typeset to the end in real xelatex documents.
   `history` changes with a document's first warning (an Overfull box
   typed), or with its only warning taken out. It only rises during a run,
   and nothing reads it before the end. `conv::Raise` gives the old run's
   later states the larger of the new run's level and every level the old
   run raised it to since; `changes/history.ch` counts those raises at each
   page checkpoint. The second kind is `\count` and `\dimen` registers
   0..255 that an edit sets at the outer level and later text only sets
   inside groups, such as xeCJK's last punctuation kern and bound.
   `changes/regtrack.ch` logs every read, word definition and group-end
   restore of those registers. `regtrack::follow` takes the differing value
   through the old run's log: a save moves it to the save stack, the
   group's end puts it back, and a read stops it. The jump puts the new
   values in. Skip and muskip registers 0..255 (lane xe-incr-2) hold
   glue pointers: xeCJK's `\l__xeCJK_last_skip` (`\skip52`) holds
   `zero_glue` in one run and a specification of its own in the other
   after a CJK character typed at a paragraph's start. The log records
   their reads, `eq_define`s (with e-TeX's same-pointer test) and restores
   too. The test compares the old state as it would be with the new run's
   value in the register (`iso::Overlay`: the old value's reference
   dropped, the new one's taken; an own specification is put above
   `lo_mem_max`, which no state reads) and follows the register as above.
   The jump cannot put a pointer into every kept state (each would need its
   own allocation), so each page checkpoint it takes over keeps the old
   run's value with the new one as its fix (`PageCk::fix`, `regtrack::Fix`):
   a restore of the checkpoint (the jump's own, a later restart) puts the
   value in with `get_node` or `get_avail`, and a later test follows a fixed
   value whatever the words say. Macros get the same treatment: after a CJK
   keystroke xeCJK's and expl3's scratch token lists (`\l__exp_tmp_tl`,
   saved on the save stack at level 1, `\l__xeCJK_tmp_tl` and others)
   differ. The log records a macro's meaning where the program uses its
   tokens (`macro_call`, `\meaning`, `\ifx`, `\let`, the `\protected`
   tests), not where it only looks at its type, and the convergence test
   keeps a macro only where both runs give it the same type and level. A
   token list that other locations share is matched to the old state's list
   with the same tokens. The log also records each group's end: e-TeX does
   not save a definition to the value a location already has, so where the
   old run made that no-op definition and the new run would save its own
   value, the value comes back at the group's end (`regtrack::Loc::NewSlot`).
   e-TeX's sparse `\count` and `\dimen` registers above 255 (xeCJK's last
   penalty, an `\int`) are words in `mem`; the log knows each by its
   element's address, and the test sets one aside like a register 0..255
   where the element sits at the same address in both runs, up to a
   definition that one run saves and the other not: a sparse register's
   save is a node in `mem` (`sa_save`), made on the definition's line (lane
   fuzz-xe, found by the edit fuzz). Measured with
   8 CJK keystrokes at a quarter, half and three quarters of the ctex and
   xecjk documents, each verified against a fresh compile: before, 3.1 to
   17.2 pages typeset per key (54 to 162 ms); now 2.1 to 3.0 pages (60 to
   76 ms). Still open: the log's column (`term_offset`, `file_offset`) after a
   warning's lines.
   *Line shifting (lane inf-starve):* a typed or removed new line moves
   every later line of its file, and lines are in the state (`mode_line`,
   the groups', conditionals' and saved lines), so no run joined the last
   one after such a key. The pdfTeX engine's rule (c) (DESIGN.md §5.3)
   holds here too: `changes/lineshift.ch` logs where a run reads or prints
   a line and says which file each kept line is of; `src/lineshift.rs`
   shares `flashtex_engine::lineshift`'s rules. The test takes a line as
   equal where the edit's shift makes it so, and the jump goes no further
   than the last page before the old run reads or prints a moved line. A
   page kept from the old run owes the shift: a restore of its checkpoint
   puts the lines right (`lineshift::At::owes`), and a checkpoint whose
   lines cannot be put right is dropped. The source map's spans and files
   keep their numbers for as long as the engine lives, and the spans of an
   edited file move with its lines (`DlSource::move_lines`), so kept pages
   name the right lines with no renumbering; span numbers therefore differ
   from a fresh run's. Still open: an Overfull box prints its lines, so a
   run joins only up to the next one after the edit.
   A run stopped and undone puts the spans and definition sites back from
   a copy (`Globals::unfollow_lines`): moving them back by the undo is not
   the inverse.
6. **L4 viewport first and L5 passes**, as Classic has them.
   *Kept pages (lane UNICODE; protocol 3.1 `incremental`):* the host
   (`host::compile::Held`, per connection) remembers a digest of every page
   and form frame it sent the client, and the fonts whose programs it
   sent. With `STARTED.keep` (an incremental client, the same document), a
   frame the client holds is not sent again, a program it holds goes
   without its program, and `PAGES` says which pages are current (after the
   first page sent, at the `viewport`, complete before `DONE`). Before, every
   keystroke sent every page (about 15 MB on T7's `full-120`), and the
   edited page came after all those before it. The engine still makes and
   streams every frame to the host (from its cache before the restart point
   and after convergence); not making them, and typesetting the viewport
   first, are still to do.

## 6. State that differs but is never read again (in PRs #2864 and #2868)

Lanes xe-incr and xe-incr-2, 2026-12-12 and 2026-12-13; written up by lane docs-incr on
2026-12-13 from the PRs' descriptions, reviews and diffs (#2864 at `665c05338f`, #2868 at
`4d8cb23c13`, stacked on #2864; neither had merged). Item 5 of §5 above gets a short
paragraph on each from the PRs themselves; this section records why the rules are sound,
what makes them fall back and what is still open.

### The problem

The convergence test (Classic's DESIGN.md §5.3, item 5 above) asks whether the new run's
state at a page checkpoint equals the old run's there. In real xelatex documents an edit
often left a few values different for the rest of the run even though no later page reads
them. The test failed at every checkpoint, and the run typeset every page to the end:

- **`history`**, the run's worst warning level. Typing a document's first warning (an
  Overfull box), or removing its only one, changes it.
- **`\count` and `\dimen` registers 0..255.** xeCJK keeps its last punctuation kern and
  bound in `\dimen156`/`\dimen157`. A paragraph that starts with full-width punctuation
  sets them at the outer level; later text sets them only inside groups.
- **Skip and muskip registers 0..255** (glue pointers): xeCJK's last glue `\skip52` holds
  `zero_glue` in one run and a specification of its own in the other after a CJK character
  typed at a paragraph's start.
- **Macros**: expl3's and xeCJK's scratch token lists (`\l__exp_tmp_tl`, saved on the save
  stack, `\l__xeCJK_tmp_tl`, `\l__xeCJK_aligni_tl`).
- **e-TeX's sparse registers above 255**: xeCJK's last penalty
  (`\l__xeCJK_last_penalty_int`).

No register or control sequence is named in the code; the rules are general.

### The invariant

The old run's later pages are still the new run's as long as the old run never reads the
value that differs. If the new run's value is put in place of the old one, every later
state of the old run is what the new run would compute, up to the first event that reads
the location.

### `history` (#2864)

`history` only rises during a run, and nothing reads it before the run ends: only
`confusion` and the fatal stops read it, and they end the run. So the jump may take the old
run's later states with `history` set to the larger of the new run's level and every level
the old run raised it to since the checkpoint (`conv::Raise`). A new change file,
`changes/history.ch`, counts those raises at each page checkpoint, so the lower case (a
warning taken out) also works: the old run's later raises are known. The run's final
`history` is checked because the terminal's last line and the exit status read it.

### The register log (#2864, extended by #2868)

`changes/regtrack.ch` reports every read of a tracked location, every definition and every
restore at a group's end (`src/regtrack.rs`). The run's log keeps them in order, and each
page checkpoint records the log's length (`PageCk::regs`). `regtrack::follow` takes a
differing value through the old run's events from the comparison point:

- a local definition in a group saves it on the save stack, and the group's end puts it
  back;
- a definition at its own level, or a global one, ends it (the new value is gone, so the
  difference is too);
- a read stops it.

The jump goes on from the old run's last page checkpoint before the first read, with the
new values put in (`Arena::set_from`). What counts as a read:

- **Count and dimen registers 0..255** (#2864): every use of the value.
- **Skip and muskip registers 0..255** (#2868): reads, `eq_define`/`geq_define` (with
  e-TeX's same-pointer test) and restores. The comparison sees the old state as it would be
  with the new value in the register (`iso::Overlay`: the old value's reference dropped,
  the new one's taken, an own specification placed above `lo_mem_max`, which no state
  reads).
- **Macro meanings** (#2868, eqtb regions 1 and 2 and control sequences above
  `eqtb_size`): a read is logged where the program uses the token list (`macro_call`,
  `print_meaning`, `\ifx`, `\let`/`\futurelet`, the `\protected` checks, `show_eqtb`), not
  where it only checks the type. A kept macro must have the same type and level in both
  runs. A token list other locations share is matched to the old state's list with the same
  tokens.
- **Sparse count/dimen registers above 255** (#2868): elements in `mem`, known by address.
  Reads cover the value, the `\countdef` token, `\advance` and its kin, `show_sa` and
  `delete_sa_ref`'s zero test. A differing element at the same address in both runs is set
  aside like a register 0..255.

Two details keep this sound:

- **Group ends after a no-op definition** (#2868, `regtrack::Loc::NewSlot`). e-TeX does
  not save a definition to the value a location already has. Where the old run made such a
  no-op definition and the new run (with its different value) would save, the new run's
  value comes back at the group's end. Review found that `Log::read`'s de-duplication (a
  read right after a read is not logged again) dropped the read after such a group end;
  the fix (`b724c98a49`) clears the read bits, at each group end, of the locations that got
  a definition to their old value since the checkpoint.
- **Pointers cannot be written into every kept state.** A glue or token-list pointer would
  need its own allocation in each one. So each page checkpoint the jump takes over carries
  `regtrack::Fix` records (`PageCk::fix`), and any restore of that checkpoint (the jump's
  own, a later restart) puts the values in with `get_node`/`get_avail` and adjusts
  reference counts. A later test follows a fixed value whatever the words say.

### What makes it fall back

- Any read of a differing value before the next page checkpoint: the test fails there, as
  before.
- The log is capped at 2²³ events per run (`regtrack::CAP`, about 8 million); past the cap
  the rule refuses.
- A differing word of any other kind still refuses. #2864's review names box and toks
  registers among those (and skip and sparse registers, which #2868 then added).
- `FLASHTEX_REGTRACK=off` turns the log and the rule off.

### Cost and evidence

The register log adds 0.2–1.6 % instructions per keystroke (most on beamer, which uses
pgf's `\dimen` registers heavily) and about 17 MB of resident memory on a 101-page beamer
deck (#2864). Pages typeset per key fell from 35 to 2–3 on a `\label` edit in 44- and
45-page xeCJK and ctex documents (#2864, `tools/incr-bench/unicode.py --verify`), and from
3.1–17.2 to 2.1–3.0 on 8 CJK keystrokes at a quarter, half and three quarters of the ctex
and xecjk documents (#2868). Every compile in both measurements was compared with a fresh
compile: 0 mismatches. The host tests for each rule fail with `FLASHTEX_REGTRACK=off`, and
the read cases also fail on PDF differences when `follow` ignores reads (the PR's review).

### Still open

- **The log's column after a warning's lines** (`term_offset`, `file_offset`): real log
  state that can differ for the rest of the run. Those keys still typeset to the end.
- `\unless` before a macro reads its `\protected` flag through `print_cmd_chr` without the
  hook. Error path only; the macro is expanded right after, which logs a read (#2868's review,
  not fixed).
- For a shared macro list at another old address, `v_new` is compared with old-run
  pointers; as far as review traced, that only affects save-stack accounting.
