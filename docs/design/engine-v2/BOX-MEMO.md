# BOX-MEMO: guarded replay of macro calls and environments

Lane **P6-INFDESC-PAGE** (Commander, 2026-10-06: "attributes Infinite Descent's 800 M-instruction
page and builds picture/box memoisation"). Status: **on in the engine host, for registered macros
and for whole environments** (§11.4, §19, §24). The host records in an edit's window, environments
also in the pages after it (§19.17), and replays everywhere. The command-line engine keeps it off
unless `FLASHTEX_BOXMEMO=on`. Revision 1 (the framed.sty prototype) is §2-§10, corrected where a
later section changed it; the later revisions follow in order.

It is DESIGN.md §12 P6's "picture memoisation" and §5.5's "tikz/pgfplots picture memoisation".
DESIGN.md stays the source of truth: where the two disagree, DESIGN.md
wins and this document is wrong.

**The governing rule** is MACRO-REPLAY's, unchanged: a replay must leave the engine in a state no
later computation can tell from the state the real expansion leaves, except for memory addresses and
memory-usage statistics (DESIGN.md §1.1). When anything the guard cannot vouch for is different, the
call is expanded for real. A replay is an optimisation, never a second implementation of TeX.

## Soundness hole classes (2026-11-08)

On 2026-11-08 the audit and fuzz lanes (REPLAY-HOLES, AUDIT-EXITS, AUDIT-WRITES, AUDIT-D9,
AUDIT-GROUPS, AUDIT-SPANS, AUDIT-XETEX-REPLAY, FUZZ-REPLAY with `tools/fuzz-replay`) filed about 25
replay and restore soundness holes, #2183–#2294, against BOX-MEMO, D9's intrinsics (MACRO-REPLAY.md),
spans (§19, #1997) and the XeTeX intrinsics verifier. Source:
`gh issue list --search "BOX-MEMO OR intrinsics OR span OR verify" --state all --limit 100`, and
each fix PR's body and diff. They fall into a few classes, and each class has one kind of guard.
Use the table to place a new site before writing it.

"No PR" means none was open on 2026-11-08.

| Class | Issues | Root cause | Guard (fix PR) | Test |
|---|---|---|---|---|
| **A read on an exit with no hook.** `get_next` pushes a list or inserts a template, then goes to `restart`, so neither hook sees the token. | [#2183](https://github.com/flash-tex/flashtex/issues/2183), [#2198](https://github.com/flash-tex/flashtex/issues/2198), [#2199](https://github.com/flash-tex/flashtex/issues/2199) | §364 (`&`/`\cr`/`\span` at `align_state=0`), §381 (a caller's `#n`), §362 (`\everyeof`). A list pushed at the recording's own level passes the `input_ptr < base` (`Level`) test, so a look-ahead takes in the caller's tokens as the call's. | Both hooks, `flashtex_intr_next` and `flashtex_bm_next`, run at each of these pushes, before the list is pushed, as at the exit (`changes/intrinsics.ch`, `changes/boxmemo.ch`; [#2187](https://github.com/flash-tex/flashtex/pull/2187), [#2209](https://github.com/flash-tex/flashtex/pull/2209), [#2217](https://github.com/flash-tex/flashtex/pull/2217)) | `tests/boxmemo.rs` `a_control_sequence_ending_an_alignment_entry_is_keyed`, `a_callers_parameter_read_past_the_call_is_not_the_calls`, `everyeof_read_past_the_call_is_not_the_calls`; `tests/intrinsics.rs` `a_callers_parameter_read_past_the_run_is_not_the_runs`, `everyeof_read_past_the_run_is_not_the_runs` |
| **A read inside a primitive, not at a hook.** | [#2226](https://github.com/flash-tex/flashtex/issues/2226), [#2267](https://github.com/flash-tex/flashtex/issues/2267) | `print_cs` (§262) reads a control symbol's `\catcode`; `\edef` runs `\detokenize` itself (§478), past `expand`'s hook. `\/` reads the italic correction of the tail from before the call. | `print_cs` reports `flashtex_intr_read(cat_code_base+...)` ([#2236](https://github.com/flash-tex/flashtex/pull/2236)). `flashtex_bm_command` refuses `\/` while the tail is the one from before the call, and a space under `\pdfadjustinterwordglue` there (`adjust_interword_glue` reads the tail's character); a call that leaves pdfTeX's `save_tail` at a node of its own is abandoned ([#2283](https://github.com/flash-tex/flashtex/pull/2283)) | `tests/intrinsics.rs` `a_printed_control_symbol_reads_its_characters_category`; `tests/boxmemo.rs` `an_italic_correction_of_the_tail_before_the_call_never_replays`, `a_space_adjusted_by_the_tail_before_the_call_never_replays` |
| **A write outside `eq_define`.** A recorder that logs only `eq_define`/`eq_word_define` misses words written directly. | [#2184](https://github.com/flash-tex/flashtex/issues/2184), [#2213](https://github.com/flash-tex/flashtex/issues/2213); XeTeX [#2259](https://github.com/flash-tex/flashtex/issues/2259), [#2262](https://github.com/flash-tex/flashtex/issues/2262) | `new_font`'s `common_ending` writes `eqtb[font_id_base+f]` and `font_id_text(f)`, as do `\letterspacefont` and `\pdfcopyfont`. `find_font_dimen` (§580) grows the last font on a `\fontdimen` *read*. | The recording is abandoned (`Command`) at `def_font`, `letterspace_font`, `pdf_copy_font` ([#2188](https://github.com/flash-tex/flashtex/pull/2188)). The growth makes the fonts' next version, named by `(-2, f, n)` (§11.5; [#2215](https://github.com/flash-tex/flashtex/pull/2215)). XeTeX: no PR | `tests/boxmemo.rs` `a_font_identifier_made_by_a_call_never_replays`; `tests/host_incremental.rs` `a_font_grown_by_a_parameter_read_has_another_version` |
| **A write to the enclosing list's fields.** The end check compared mode, nest level and tail only. | [#2222](https://github.com/flash-tex/flashtex/issues/2222), [#2261](https://github.com/flash-tex/flashtex/issues/2261), [#2266](https://github.com/flash-tex/flashtex/issues/2266), [#2268](https://github.com/flash-tex/flashtex/issues/2268) | `new_graf` (§1091) sets `prev_graf:=0`, even for an empty paragraph. `\over` on an empty math list, `\limits` and scripts change the tail noad in place; a missing letter sets the space factor. `\par\noindent` reuses the paragraph's head, so the tail check passes. | `bm_finish` compares `prev_graf` ([#2223](https://github.com/flash-tex/flashtex/pull/2223); XeTeX `intr_marks`, [#2292](https://github.com/flash-tex/flashtex/pull/2292)). The end frame holds `aux`, `eTeX_aux` and the tail noad's words; a changed scalar `aux` is kept and set on replay ([#2282](https://github.com/flash-tex/flashtex/pull/2282)). `\par` and a math shift at the call's own level in horizontal mode are refused ([#2284](https://github.com/flash-tex/flashtex/pull/2284)) | `tests/boxmemo.rs` `a_call_that_starts_an_empty_paragraph_never_replays`, `changes_a_call_makes_to_its_list_in_place`, `a_call_that_ends_its_paragraph_never_replays` |
| **Error count and history.** An error was seen only through what it leaves behind. | [#2234](https://github.com/flash-tex/flashtex/issues/2234), [#2294](https://github.com/flash-tex/flashtex/issues/2294) | An error answered at the terminal before the log opens, with `history` already `error_message_issued`, changes no output counter and no `history`. `end_graf` (§1096) sets `error_count:=0`, so the `(error_count, history)` end check holds after an error. | `error` (§82) abandons a D9 recording with `Why::Error` (`flashtex_intr_abort(5)`, [#2239](https://github.com/flash-tex/flashtex/pull/2239)). #2294: an entry whose call ends a paragraph replays only while `error_count` is 0 (§17) | `tests/intrinsics.rs` `an_error_answered_at_the_terminal_is_not_pure`; `tests/boxmemo.rs` `the_error_count_is_part_of_the_key` |
| **Key truncation.** A value too long to keep collapsed to a marker or was cut at a bound. | [#2194](https://github.com/flash-tex/flashtex/issues/2194), [#2258](https://github.com/flash-tex/flashtex/issues/2258) | Lists over `MAX_LIST` (65,536 tokens) and K2 shapes over 65,536 words were all kept as `-2`, so any two compared equal (K1, KR, K2). The XeTeX walks stopped at 1,000,000 tokens. | Over-long values are a `Long` miss or abandon the recording; never a key ([#2195](https://github.com/flash-tex/flashtex/pull/2195)). XeTeX walks go to the list's end, bounded by `mem.len()` only to stop a cycle ([#2278](https://github.com/flash-tex/flashtex/pull/2278)) | `tests/boxmemo.rs` `long_token_lists_are_never_keys`, `long_shapes_are_never_keys`; xetex `tests/intrinsics_verify.rs` `a_value_longer_than_a_million_tokens_is_compared_to_its_end` |
| **Identity by number or address.** A number or address names a thing only within one timeline or while it is held. | [#2219](https://github.com/flash-tex/flashtex/issues/2219), [#2227](https://github.com/flash-tex/flashtex/issues/2227) | A restore removes fonts made after its checkpoint, and the re-run may make another font at the same number; `bm_font_version` moved only when a loaded font changed. A sparse register's node freed by `delete_sa_ref` is reused for another register at the same address. | Every font creation calls `flashtex_bm_font_new(f)`, which changes the fonts' version ([#2272](https://github.com/flash-tex/flashtex/pull/2272)). A sparse-register watch record that stops holding is `WANT_NEVER` ([#2237](https://github.com/flash-tex/flashtex/pull/2237)) | `tests/incremental.rs` `a_call_measuring_a_font_loaded_at_another_fonts_number`; `tests/intrinsics.rs` `a_sparse_register_let_go_of_is_not_taken_back` |
| **Capacity-limit skips.** A replay does not run the normal path's overflow tests. | [#2265](https://github.com/flash-tex/flashtex/issues/2265), [#2308](https://github.com/flash-tex/flashtex/issues/2308), [#2309](https://github.com/flash-tex/flashtex/issues/2309) (main memory: §3, 'Room in main memory') | Near a capacity limit (grouping levels, input stack; the buffer, the pool, the string table; D9's stacks too) pdfTeX stops with `TeX capacity exceeded`; the replay went on. | The entry keeps how far the call takes the group level, `save_ptr`, `input_ptr`, `param_ptr` and `nest_ptr`; an offer replays only where every overflow test would hold ([#2281](https://github.com/flash-tex/flashtex/pull/2281)). A recording puts markers in the dead memory above `first`, `pool_ptr` and `str_ptr`; the first one left bounds what the call wrote, and an offer needs that much room (`src/capacity.rs`); D9 keeps the stacks' bounds too ([#2318](https://github.com/flash-tex/flashtex/pull/2318)) | `tests/boxmemo.rs` `a_replay_keeps_the_normal_paths_capacity_errors`, `a_replay_keeps_the_buffers_and_the_pools_overflows`; `tests/intrinsics.rs` `a_replay_keeps_the_normal_paths_capacity_errors` |
| **Span key gaps** (§19). The span key held less than the replay writes back. | [#2185](https://github.com/flash-tex/flashtex/issues/2185), [#2201](https://github.com/flash-tex/flashtex/issues/2201), [#2202](https://github.com/flash-tex/flashtex/issues/2202) | `force_eof` (`\endinput`) was not in the key. A one-line span wrote the recorded line, including text before `\begin`, back to the buffer. A recording that reached its file's end under `\everyeof` did not record the end or set `eof_seen` on replay. | `force_eof` keyed ([#1997](https://github.com/flash-tex/flashtex/pull/1997) at `d9fc04dd6`). `SpanEnd::buf` kept only when the span read a line ([#2206](https://github.com/flash-tex/flashtex/pull/2206)). A changed `eof_seen` abandons the span, `SpanEof` ([#2207](https://github.com/flash-tex/flashtex/pull/2207)) | `tests/boxmemo.rs` `spans_after_an_endinput_on_their_line_are_not_replayed`, `spans_on_one_line_keep_the_text_before_them`, `spans_that_reach_the_files_end_are_not_replayed` |
| **A side table keyed by address.** REG-SHIFT's marks say which digits of a macro came from a counter; the key holds only the tokens. | (found by reading, 2026-12-26) | A call recorded where a name was typed by hand (no mark) is replayed where the same name was made from the counter: its journal says nothing of the counter, and the names it copies carry no mark. | A replay whose macros are not marked as the recording's were sees every register (`bm_marked_same`, REG-SHIFT.md §6). | `tests/incremental.rs`, `a_replay_journals_the_counters_its_call_reads` (`Literal`) |
| **Verifier false negative** (a wrong replay passes). | [#2203](https://github.com/flash-tex/flashtex/issues/2203), [#2225](https://github.com/flash-tex/flashtex/issues/2225), [#2258](https://github.com/flash-tex/flashtex/issues/2258) | XeTeX's `flashtex_intr_switch` ran the check before looking at the call's own `rec.bad`. When both paths left an `eqtb` list at the same node (both `get_avail` from the same checkpointed free list), only its reference count was compared. | A check whose real path is not replayable is a `not_replayable` difference ([#2205](https://github.com/flash-tex/flashtex/pull/2205)). A list at the same node is compared by its tokens and count; the test-only fault `FLASHTEX_INTRINSICS_FAULT=token` proves the verifier catches a wrong replay ([#2235](https://github.com/flash-tex/flashtex/pull/2235)). #2258: see key truncation | xetex `tests/intrinsics_verify.rs` `a_check_whose_real_path_is_not_replayable_is_no_pass`; `tests/intrinsics.rs` `verify_compares_a_list_at_the_same_node_by_its_tokens` |
| **Verifier false positive** (a correct replay fails). | [#2210](https://github.com/flash-tex/flashtex/issues/2210), [#2264](https://github.com/flash-tex/flashtex/issues/2264) | A body whose last tokens only expand is used up inside `big_switch`'s `get_x_token`, which ran the next command before the check's state N was taken (§15 is the pdfTeX side). `post_line_break`, `box_end` and displays leave `link(adjust_head)` dangling; `iso.rs` walked it. | XeTeX compares at the body's end ([#2212](https://github.com/flash-tex/flashtex/pull/2212)). The adjust heads' links are dead while both `adjust_tail` and `pre_adjust_tail` are null, as `temp_head`'s are (`scratch_heads_dead`, [#2289](https://github.com/flash-tex/flashtex/pull/2289)) | xetex `tests/intrinsics_verify.rs` `a_body_ending_in_an_expansion_is_not_kept`; `tests/boxmemo.rs` `material_left_at_the_adjust_heads_is_dead` |

Test paths are under `crates/flashtex-engine/` unless marked "xetex" (`crates/flashtex-xetex/`).
The XeTeX intrinsics are off by default (`FLASHTEX_INTRINSICS`), so their holes block promotion.

**The lessons.**
- The hooks see what goes through them. Every `goto restart`, every primitive that reads state
  itself, and every write that is not `eq_define` is a place a hook can miss. Find them by grepping
  the WEB, not by reading the hook.
- Compare what TeX may read later, not what a call usually changes. An end check of mode, level and
  tail missed `prev_graf`, `aux`, the tail noad and `error_count`.
- A key value is exact or the offer is a miss. A marker, a cut or a hash that can collide is a
  false hit.
- A number or address is an identity only on one timeline and while held. Across a restore or a
  free, use a version.
- The verifier needs its own tests in both directions: a fault it must catch (false negative) and
  a correct replay it must pass (false positive, dead state).

### Before adding a new replay or recording site

1. **List every exit.** Grep the WEB section for `goto restart`, `back_input`, `begin_token_list`
   and pushes of the input stack. Each one runs both hooks before it pushes, or abandons the
   recording.
2. **List every read.** Include reads inside primitives (`print_cs`, `\the` inside `\edef`, the
   tail behind `\/`) and look-aheads past the body. Each one is keyed, at a hook, or refused.
3. **List every write.** Grep for direct stores to `eqtb`, font arrays, `cur_list` fields and
   globals such as `error_count`, not just `eq_define`. Each is logged and replayed, compared at
   the end, or refused.
4. **Never truncate a key.** A value too long to keep is a `Long` miss, never a marker or a cut.
5. **Name things by version, not by number or address,** wherever a restore or a free can reuse
   the number.
6. **Keep the normal path's failures.** Capacity limits, errors and `history` must stop or abandon
   a replay exactly where the normal path would.
7. **Write the probe first.** It fails off against on (or verify) on main and passes with the
   guard; revert the guard and check that it fails again, as #2281–#2284 report.
8. **Test the verifier both ways.** A fault injection it must catch, and a correct replay with
   dead state it must pass.
9. **Run the fuzzer and the verify sweeps.** `tools/fuzz-replay` (#2250) and the sweeps with
   `boxmemo=verify` (§7) on the final head. A red verify sweep is a finding, never a waiver.
10. **Add a row here** with the issue, the fix PR and the test.

## 1. Why (measured)

`docs/evidence/p6-infdesc-page-2026-10-06/` has the measurements. Instructions per keystroke window,
from the restore to the edited page's shipout, on *Infinite Descent*:

- **The windows.** They are 125–850 M instructions. TikZ pictures are 45–75 % of them, and the
  output routine is 8–46 %.
- **The largest single item is framed.sty's `\fb@sizeofframe`.** It is 14–44 % of each window and
  40.5 % of all macro time in a cold pass. To learn how much a frame adds, it draws the whole frame
  (here a TikZ picture) around a 5 in rule in a box. It keeps two `\global` dimensions and throws
  the box away. It runs at least twice per framed environment, at 37–40 M instructions per call.
- **One call (pdflatex `\tracingassigns`).** It makes 623 global assignments, and no node leaves the
  call. Two of them depend on where the call is: pgf's picture serial (`\count367`, N → N+1) and
  `\pgf@sh@pi@box` = `pgfid`N+1. While a user types, the call at the same place sees the same N.

MACRO-REPLAY cannot take it, since its recordings refuse boxes, dimensions and typesetting. The
boundary agreed on #1319 (2026-10-06) splits the work:
- MACRO-REPLAY replays expansion-only macros;
- BOX-MEMO takes calls that build nodes;
- while a BOX-MEMO recording runs, no macro replay or intrinsics recording starts inside it (a
  BOX-MEMO replay may, §23), and a BOX-MEMO replay skips the inner calls entirely;
- BOX-MEMO never starts inside an intrinsics recording.

## 2. The unit: a *measure call*

A **measure call** is a call of a registered macro, with or without parameters. (Two other units came
later: a *draw call*, which may append nodes to its list, §10.3, and a *span*, a whole environment,
§19.) It qualifies when:
1. `big_switch`'s own `get_x_token` calls it, with no `expand` in progress (`bm_at_switch` and
   `expand_depth_count=0`), so `main_control` executes all of its body. D9's `intr_at_switch` is
   stricter than needed here: it is cleared by any expansion in the same `get_x_token`, such as the
   `\fi` just before `\fb@sizeofframe` in `\MakeFramed`;
2. it is balanced: groups, conditionals, `align_state` and the nest are at the end what they were at
   the start;
3. **no node it makes reaches a list outside it**: every list it builds is inside a box it discards
   before the end;
4. its only lasting effects are its assignments and groups (§4.3) and `last_badness`.

`\fb@sizeofframe#1` is the case that matters:

```tex
\begingroup \setbox\z@\vbox{... #1{\hbox{\vrule ...}} ...}%
\global\fb@frw\wd\z@ \global\fb@frh\ht\z@ \endgroup
```

**Registration.** Calls are offered by name, like D9's `\pdfstringdefPreHook`.
- The default list is `DEFAULT_NAMES` (`src/boxmemo.rs`; revision 1's was `fb@sizeofframe`);
  `FLASHTEX_BOXMEMO_NAMES` overrides it.
- A registered macro is marked in `bm_cand[p]` (word space) when the format is loaded, or when the
  name is entered into the hash.
- Naming a candidate only offers it: the guard and the recording decide. No LaTeX is re-implemented.

**The call site.** `macro_call`, right after `@<Feed the macro body and its parameters to the
scanner@>` (tex.web §389):

```
@<Feed the macro body and its parameters to the scanner@>;
if bm_on then if bm_at_switch then if expand_depth_count=0 then
  if bm_cand[warning_index] then
    flashtex_bm_call(n,save_scanner_status,save_warning_index);
exit: ...
```

At that point the body is the top input level, and its `n` arguments are `param_stack[param_ptr-n ..
param_ptr)`. Everything before the hook runs the same on both paths:
- the parameter scan and its errors;
- `\tracingmacros`;
- the "conserve stack space" pops;
- D9's and MACRO-REPLAY's own call sites (which come earlier, before `begin_token_list`).

A **replay** pops the body level with `end_token_list`, exactly as `get_next` does once the body is
used up (it also flushes the parameters and reports the level to the profiler). It then makes the
recorded effects. MACRO-REPLAY's call site, before `begin_token_list`, is a different line from this
one, so the two change files do not collide.

## 3. The guard: what a recording read must hold again

A call is replayed only if the **key** holds now. The key is checked by value, in full, on every
offer: a hash only picks the entries to compare (§6), so it cannot collide (D8's lesson).

| part | what | how it is captured |
|---|---|---|
| K1 | the macro's meaning and its arguments | `eqtb[warning_index]` by content, and each argument's tokens |
| K2 | every `eqtb` entry from `glue_base` to `eqtb_size` (glue, local, int and dimen regions) **except the registers** (boxes: below; the others: KR) | **conservatively**: all of them, at the call. Pointer values are taken by content: glue specs by their five fields (the static ones by which they are), token lists by their tokens, `\parshape` by its words. Typesetting reads parameters directly (`hpack` reads `\hbadness`, `append_to_vlist` reads `\baselineskip`, ...); the conservative snapshot covers every such implicit read without a hook per site |
| K3 | the meaning of every control sequence the recording read before writing it | precisely: `get_next`'s delivered `cur_cs`, `\csname`/`\ifcsname` look-ups (the D9 read points, with BOX-MEMO's own hooks), and the active character a math character of math code `"8000` stands for (tex.web §1152 reads its meaning directly). By content: macros by their tokens, the rest by `(eq_type, equiv)`. A control sequence read only as a token (the one being defined, an argument, a body not expanded, a skipped text) is kept by its kind only, one only named, protected by `\noexpand` or copied by a `\let` by being a macro, and one assigned before anything read it is not kept: §17 |
| KR | the `\count`, `\dimen`, `\skip`, `\muskip` and `\toks` registers, e-TeX's sparse ones (above 255) included | precisely: each register the recording read before it assigned it, by value (§10.1, §17). (Revision 1 kept all of them, the sparse ones as K4, which is empty now) |
| K5 | the fonts and the hyphenation exceptions | two **version words** in the word space, `bm_font_version` and `bm_hyph_version`. The hyphenation's gets a fresh, never-reused number at every change; the fonts' is named by its parent and the change, so that the same changes give the same version (§11.5), and a key holds it without the changes that only make or link stretched fonts, unless the call saw one (§29). The changes are every `\fontdimen` assignment, every `\fontdimen` read that adds parameters to the last font loaded (tex.web §580: `\dimen0=\fontdimen30\f` grows `\f` as an assignment would; lane AUDIT-WRITES), `\hyphenchar`, `\skewchar`, pdfTeX font-code (`\efcode`, `\lpcode`, `\rpcode`, ...), `\pdfcopyfont`/`\letterspacefont` and `\hyphenation`. A restore takes them back with the arrays they describe, and since a number is never given to another state, a version names exactly one. A font made (`read_font_info`, pdfTeX's expanded, letter-spaced and copied fonts) at a number where this thread made another font before (another timeline: an edit's restore took that one away) is a change too, named by the number and by what the font is; the first font at each number is not (and stays the first), so a cold run's font loads cost no hits (lane AUDIT-SPANS, #2219; test `a_call_measuring_a_font_loaded_at_another_fonts_number`). **What a font is** is an exact key, compared in full and interned as the versions are, never a hash (`bm_font_key`, lane F-FONTKEY): its name and area by their characters; every entry the font arrays hold for it as its maker left it (sizes, check sum, the `\hyphenchar` and `\skewchar` a load takes from the defaults, boundary characters, the bases as places in `font_info`, pdfTeX's type and expansion entries, a virtual font's local fonts); and every word of `font_info` made for it, which for a font read or copied is all of it, the ligature and kerning program, the kerns and the extensible recipes included (neither a name nor a check sum pins those: test `a_call_kerning_in_a_copy_of_a_font_that_differs_only_in_its_kerns`), and for an expanded font its widths, italic corrections and kerns (the rest is its parent's, named by its place). **Linking an expanded font into a font's list** (`get_expand_font`, when the list has no font of that ratio) is a change too, named by the two fonts and the ratio: `load_expand_font` may find the font another font of the same name and size made (a font and its `\pdfcopyfont` copy) and hand it over, back link and code tables, with no font made. A recording that links one is abandoned (`FontLinks`): the links are no operation a replay makes (lane F-FONTKEY; test `a_call_that_takes_over_another_fonts_expanded_fonts`) |
| K7 | names `\ifcsname` looked up and did not find; box registers read while void | each is still absent or undefined, and still void |
| K6 | the context | `\globaldefs = 0`, no pending `\afterassignment`, `error_count = 0` for a call that ends a paragraph and for any recording (§17), the mode, the list's `aux`, `interaction`, and pdfTeX's number of color stacks (`colorstackused`: `\pdfcolorstack <n>` checks `n` against it, and a restore can take a stack away). Tracing parameters are in K2, and a macro call's recording that printed anything is abandoned (§4.1; a span's: §32). `font_ptr` is in the key of a call that saw a stretched font (`Entry::stretched`, §29): pdfTeX makes an expanded font when a line first needs its ratio (`auto_expand_font`), with no control sequence for K3 to see, so a call recorded after another paragraph made those fonts would otherwise replay after a restore took them away, skipping the fonts the normal path makes there (lane AUDIT-VF; test `a_call_that_makes_expanded_fonts_after_their_maker_is_gone`). A call that read a `true` dimension needs the recording's `mag_set` (`Entry::mag_set`): `prepare_mag` does nothing once that is `\mag`, which K2 holds; before that it sets it, and the recording is abandoned (`Mag`) |
| K8 | room in main memory (#2309) | **not keyed, checked at the run's end**: the free lists are in no key, and no entry bounds a call's main memory ("Room in main memory" below). A `main memory size` is kept by running again without replays when a run that replayed stops with it or ends within an eighth of main memory's end. **Known divergence** (the Commander's ruling, §21): a drift over `mem_max/8` while the replaying run stays below 7/8 is not caught ([#2532](https://github.com/flash-tex/flashtex/issues/2532)) |

**Box registers** are in the key only when read. A box register the recording reads is one of these:
- one it wrote first: no input;
- one that is void when read, such as LaTeX's `\voidb@x`. Its voidness becomes part of the key
  (K7);
- one read for its dimensions or its kind, or moved into the output: its type, dimensions and shift
  are part of the key (§10.3);
- in a span, one copied, or whose dimensions are assigned (§19.6).

Any other box read abandons the recording. Reads are `fetch_box` (`\box`, `\copy`, `\unhbox`, `\vsplit`, `\wd`, `\ifvoid`,
...), `\leftmarginkern`/`\rightmarginkern` and `\showbox`. So `\fb@sizeofframe`'s `\@tempboxa`,
which holds the edited theorem, never invalidates it.

**Why this is enough.** A TeX run is a deterministic function of its state and its input. The
recorded call reads input only from its own levels: the body and the argument lists, in K1. It
reads state only through:
- `eqtb` (K2 and K3);
- the registers (KR);
- the fonts and the hyphenation exceptions (K5);
- the box registers, as above;
- the nest and the page builder, which it may not touch (§4.1);
- the scalars and C-part state, which §4.1 forbids or §4.3 lists.

What it builds in `mem` is reachable only from those. Anything else it could read is refused in §4.1.

**Room in the buffer, the pool and the string table** (lane AUDIT-OVERFLOW, #2308). A replay does
not run the call, so it puts no `\csname` name in the buffer above `first`, and nothing in the pool
or the string table for a moment (`\the`, `\meaning`, `\pdfstrcmp`). The key holds no position in
them. A call recorded with room to spare would therefore replay where its normal path stops with
`TeX capacity exceeded`.

The call writes each of these arrays from its pointer up, with no gap. At its start, a recording
puts a marker (a value TeX never stores there) 0, 1, 2, 4, ... places above each pointer, in dead
memory. The first marker still there at the end bounds how far up the call went (`src/capacity.rs`).
An offer replays only where each overflow test would pass with that bound on top of the pointers as
they are now, with 64 characters to spare in the pool (a `str_room` may ask for more than is then
written) and three strings in the string table (`end_name` asks for three whatever it makes). A
recording that wrote an array's last place, or came within that slack of the pool's or the string
table's top, is abandoned. D9 does the same, and also keeps #2265's bounds on the stacks.

**Room in main memory** (#2309, the Commander's ruling there). A replay builds none of the call's
nodes and scans none of its tokens, so a call recorded with room to spare could replay where its
normal path stops with `main memory size`. No entry bounds the call's main memory: what the normal
path needs depends on the free lists, which no key holds, and a bound that holds whatever they are
needs counts kept at every allocation (`get_avail`, `get_node`), which every compile would pay for,
replaying or not (#2502's first piece, dropped). The run is checked instead, once, at its end
(§21): where the normal path would have stopped at a replayed call, `hi_mem_min - lo_mem_max` there
was less than the call takes, and that room only shrinks, so the run ends with less. A call that
takes less than an eighth of main memory is caught that way; a larger one is part of §21's residual.

A *later* `main memory size` does not fire where pdfTeX's does either: the normal path grows
`lo_mem_max` (or lowers `hi_mem_min`) for good and a replay does not, in verify mode too. The
ruling's second half covers that: a run that replayed anything and then stops with `main memory
size` is thrown away and made again without replays, so that this overflow only ever reaches the
log from the normal path.
- Nothing is added to the allocator. The overflow is seen at the run's end, by §21's check:
  `get_avail` stops with it when `hi_mem_min <= lo_mem_max` (tex.web §120), `get_node` when
  `lo_mem_max+2 >= hi_mem_min` (§125), so such a run ends with at most two words of room, far below
  an eighth (`capacity::FULL_ROOM`, which also picks the message: "ran out", not "nearly ran out").
- **The hosts** (`incr::Session`, `host::Session`): when a run ended with that overflow and the
  thread's engines had replayed anything since the last run from the format (a state opened from S₀
  or S₁ counts as "had"), the document is compiled again from the format with replays and
  recordings off (`capacity::take_rerun`; the report's `cold_reason` says so). Replays come back
  with the first compile that ends without that overflow, so a document that keeps failing is not
  compiled twice each time. The ruling allows a rerun from the last checkpoint before the first
  replay; no checkpoint records its history of replays yet, so this is "from the start".
- **The command-line engine** has no checkpoint to go back to. It starts over at the run's end
  (`system::exit_process`): the same command line with `FLASHTEX_BOXMEMO=off FLASHTEX_INTRINSICS=off`
  (`exec` on Unix, under the name it was called by), with one line on standard error. The files the
  first attempt wrote and a document reads again (all but the log, PDF and DVI) are first put back
  as they were before it, and those it made are removed (`system::put_back_first`): the second run
  reads the `.aux` the first one read, not the one it wrote. What the first attempt printed on the terminal (the overflow's
  message too), and what it ran through `\write18`, stays done.
- `FLASHTEX_MEM_RERUN=0` turns the rule off. Verify mode is not covered: it reports the drift.

A document pdfTeX stops on with `main memory size` can fit here because replays left it the room:
then nothing overflows. The ruling's third piece, the near-limit fallback, and the divergence it
leaves are in §21 (K8).

## 4. Recording

A recording is the normal expansion, observed. It starts at the hook when no valid entry's key holds,
and runs with `bm_rec_on`.

### 4.1 Refusals

Any of these abandons a macro call's recording. The call then stays an ordinary call, and is offered
again later (§11.5 and §19.15 say when it is recorded again). A span may do more: §19, §24, §32, §34
and §35 say what.
- **Input.** Reading a token from below the body's level (D9's `Why::Level`). A file or pseudo-file
  level at or above it (`\input`, `\scantokens`, `\read`, `\endinput`).
- **Box registers.** Reading what the key does not hold of one it did not write (§3). Leaving a box
  in one with `\global`, or, at the call's own group level, a box that is not the call's alone (§16).
- **The outer list.** A node appended at the call's nest level, except in horizontal and internal
  vertical mode (§10.3). `\unskip`, `\unkern`, `\unpenalty` or `\lastbox` there, `\lastskip`, `\lastpenalty`, `\lastkern` or
  `\lastnodetype` read there, `\prevdepth`, `\spacefactor` or `\prevgraf` read or set at or below
  it, or a mode change of that level. Any command run while a list below the call's level is the
  current one, after the call ended its own paragraph (`\par\noindent` sets the enclosing vertical
  list's `prev_graf` to 0 and may append `\parskip` there, with `nest_ptr`, the mode and `tail` back
  as they were; #2449).
  Leaving the call's nest level is refused where it happens
  (`pop_nest`), even when the level is pushed again before the end: on an empty paragraph,
  `init_math` pops it and `push_math` pushes the display at the same level, `after_math` appends the
  display below and `resume_par` pushes the paragraph again, with the same head (#2495).
- **The tail before the call.** `\/` reads the tail of its list (tex.web §1113). As the first thing a
  draw call appends, it reads a node from before the call, which no key holds (lane AUDIT-GROUPS,
  #2267). After the call's own nodes it reads only those. A space under `\pdfadjustinterwordglue`
  is the same: `adjust_interword_glue` widens the glue by the `\knbscode`, `\stbscode` and
  `\shbscode` of the character at the tail (REVIEW-D on #2283), so it too is refused before the
  call's first node.
- **`save_tail`** (pdfTeX's auto kerns, `\pdfappendkern` and `\pdfprependkern`). For a space after
  an auto kern, `adjust_interword_glue` finds the character before the kern through the global
  `save_tail`. The main loop sets it to null at each word's first character and to the node before
  each auto kern. Whether it is null at the call is part of the key (`Context::save_tail_null`).
  A call that leaves it at a node of its own is abandoned (`SaveTail`): a replay would make that
  node somewhere else. A call that leaves it null where it was not is replayed with that
  (`Entry::clear_save_tail`).
- **The page builder.** `\pagegoal` and the other `\page...` dimensions, `\deadcycles`,
  `\insertpenalties`, `\interactionmode`. At the end, the page and contribution lists, `page_so_far`,
  `last_glue`/`last_penalty`/`last_kern`, `output_active` and `insert_penalties` must be as at the
  start.
- **The paragraph it is in ending.** `\par`, or a display's `$$`, in the paragraph the call was made
  in (lane AUDIT-GROUPS, #2268). `pop_nest` frees the paragraph's head, and the next paragraph's
  `push_nest` takes the same node back from `get_avail`. The end check would then find the same list,
  while the lines and `\parskip` went to the enclosing one.
- **Marks.** `\topmark` and its kind (D9's `Why::Mark`). A `\vsplit` that changes the split marks or
  e-TeX's `disc_ptr` (checked at the end).
- **Saved discards.** e-TeX's `\pagediscards` and `\splitdiscards`, at any level. They read
  `disc_ptr`, which no key holds: a call recorded while it was empty would otherwise be replayed
  once a `\vsplit` or a page break has kept items there.
- **`last_item` reads outside an allowlist.** The allowlist: `\eTeXversion`, `\pdftexversion`, the
  `\...expr` scanners, `\fontchar..`, `\gluestretch` and its kind; `\inputlineno`,
  `\currentgrouplevel` and `\currentgrouptype`, which then join the key. Refused, among others:
  `\badness`, `\pdflastxpos`, the `\pdflast...` family, `\pdfrandomseed`, `\pdfelapsedtime`,
  `\pdfshellescape` and the `\currentif...` family.
- **Expandable primitives outside an allowlist** (D9's list plus `\fontname`, `\pdfstrcmp` and
  `\jobname`, which joins the key, §20).
  Refused: the file primitives (`\pdffilesize`, `\pdffilemoddate`, `\pdfmdfivesum`, `\pdffiledump`),
  the random and time ones, `\pdfpageref`, `\pdfximagebbox`, `\pdfcolorstackinit`, `\ifeof`.
- **Extensions outside an allowlist.** The allowlist is the non-immediate whatsits: `\write`,
  `\openout`, `\closeout`, `\special`, `\setlanguage`, `\pdfliteral`, `\pdfcolorstack` (not `init`),
  `\pdfsetmatrix`, `\pdfsave`, `\pdfrestore` and `\pdfsavepos` (an `\openout` or `\pdfsavepos` only in
  a box the call discards: an output that holds one is refused, `WhatsitKind`); links, and existing
  forms and images (§11.3). `\immediate` and every other PDF object, annotation, destination, outline
  or catalog command are refused.
- **Assignments that change K5's arrays** (`\fontdimen`, `\hyphenchar`, `\skewchar`, the pdfTeX font
  codes, `\hyphenation`). A new font (`font_ptr`, `fmem_ptr` changed), and a new string that is not a
  new control sequence's name (§12.3). `\font`, `\letterspacefont` and `\pdfcopyfont` even when they
  name a font already loaded: they make the identifier just defined the font's own
  (`eqtb[font_id_base+f]`, `font_id_text(f)`, which `\the\font` and box displays show) outside
  `eq_define` (#2184).
- **A change to the save stack below the call.** What the call adds to it at its own level must be
  its local assignments' entries and `\aftergroup` tokens (§18.3).
- **A value too long to key.** A token list longer than 65,536 tokens, or a shape longer than
  65,536 words, is not kept as a key value. A call is never offered for replay when its body, an
  argument, `\parshape` or an e-TeX penalty array is that long (a `Long` miss). A recording is
  abandoned when it reads a `\toks` register that long. Each such value used to be one marker,
  which every other over-long value matched (#2194).
- **Output of any kind** in a macro call (log and terminal length, `file_offset`, `term_offset`; a
  span's: §32). Errors (`history`,
  `error_count`). `\shipout`, `\end`, `\dump`, interaction-mode changes.
- **pdfTeX's C-part state** (`src/pdftex/`, `CState`). No check at the end compares it, and none
  is cheap:
  - There is no write counter.
  - `with_state` is entered by reads too: `colorstackused` runs at every xcolor colour.
  - `CState::same_as` at each recording's end would encode the PDF writer's state.

  The guarantee rests instead on what the allowed commands and expansions reach (lane
  AUDIT-WRITES, 2026-11-08, from every call from `src/generated/` into `src/pdftex/`):
  - `\pdfcolorstack`'s `colorstackused`. Its first call sets up the stacks; every reader does
    that first, so whether it ran shows only to the convergence test, which is conservative.
  - `\pdfescapestring`, `\pdfescapename`, `\pdfescapehex` and `\pdfunescapehex`. They touch
    only the string pool, which the string counters check.
  - Font expansion's `ext_xn_over_d`, which is pure (a warning would be output).
  - `pdfassert`.
  - `\pdfstartlink`'s `pdf_new_objnum`, whose `avl_put_obj` the replay makes again (§11.3).

  Every other C-part write happens at `\shipout` or `\immediate`, or behind a command or
  expansion this list refuses: images, `\pdfmapfile`/`\pdfmapline`, `\pdfcolorstackinit`,
  `\pdfannot` (`find_obj`; so is `\pdfdest`, which a span may use, keyed by name, §24), `\pdffontname` and kin (`pdf_init_font`),
  `\pdfmatch`, the file and date primitives, and `\pdfresettimer`. The exception is a font made
  by expansion or `\letterspacefont` (`allocvffnts`), which the `Fonts` check refuses.
- **A restore while the recording runs** (§6).

### 4.2 The end

A recording ends at `big_switch` once every input level from the body's on is used up (D9's
`rec_exhausted`). It commits only if all of these are as they were at the start:
- `cur_level`, and the save stack but for what the call's own assignments added (§4.1);
- `cond_ptr`/`if_limit`/`cur_if`/`if_line`;
- `align_state`, `nest_ptr`, the mode, `tail` (a draw call or a span moves it: §10.3, §19),
  `scanner_status` and `after_token`;
- the list's `prev_graf`, which `new_graf` sets to 0 even for an empty paragraph that appends
  nothing (`\noindent\par`, tex.web §1091; lane AUDIT-WRITES, #2222);
- the string and hash counters, but for new control sequences (§12.3), and the font counters;
- the output counters and the page-builder state of §4.1 (a span's and a block's: §32, §24).

**The list in place** (lane AUDIT-GROUPS, #2266). Some commands change the call's list without
appending to it:
- `\over` on an empty math list sets `incompleat_noad` (tex.web §1181);
- `\limits` sets the tail op noad's subtype (§1159);
- `^` and `_` fill the tail noad's scripts (§1176, §1186);
- a letter the font lacks sets `space_factor` (§1034).

The end check therefore also compares the list's `eTeX_aux` and, in math mode, its `aux` and the
words of its tail noad. Any of these that changed abandons the recording (`OuterList`). Any other
`aux` is a scalar, `\spacefactor` or `\prevdepth`: the entry keeps it, and every replay sets it.

### 4.3 The effects: an operation log, as D9 keeps one

A recording keeps every `eqtb` and sparse-register assignment and every group, in order, at every
level, exactly as D9 does: `Begin(c)` (`new_save_level`), `End` (`unsave`), and `Def`/`Sa` with
the routine (`eq_define`, `eq_word_define`, `geq_define`, `geq_word_define`, `sa_def`, `sa_w_def`,
`gsa_def`, `gsa_w_def`) and the value. Replaying the whole log, local assignments inside the call's
own groups included, reproduces the `eqtb`, the save stack and the sparse registers the normal path
leaves, sharing included, because the same routines run on the same values.

A value is kept **by value**, never by address:
- an integer or dimension, or an `equiv` that is not a pointer the assignment made (a font, a
  `\chardef`, `\relax`);
- a glue specification made for the assignment (reference count null, as `new_spec` makes it), by
  its five fields, or one of the static specifications (`zero_glue` and kin), whose reference
  count the assignment takes;
- a token list made for the assignment (`\def`, `\edef`, `\toks`), by its tokens;
- `\let` and `\futurelet`: the meaning of the control sequence just read (`cur_cs`, D9's
  `K_LETCS`), *as it is at the replay*. A `\global\let` therefore shares the very list the normal
  path would share, so `iso.rs` pairs nodes one to one and the verifier's reference counts agree;
- a `\parshape` made for the assignment, by its words;
- glue shared with a register, a parameter or a font's interword glue, by where it is taken from
  (§11.3);
- a box, by its nodes, where it is still in its register when the call ends (§16, §19.18).

Anything else abandons the recording: a shared glue or token list from another source, or e-TeX's
penalty shapes. Box assignments in the call's own groups are not logged: they are undone before it
ends.

**Scalars.** `last_badness` is written by every `hpack`/`vpack` and read by `\badness`, which a
recording refuses. Its final value is part of the entry, and the replay sets it. The verifier (§7)
reports any other scalar that differs.

## 5. Replay

1. `end_token_list` pops the body and its parameters.
2. With `rs_on`, the L5 read-set is told about the macro, every K3 control sequence, every assigned
   control sequence and every `\let` source, as D9's `intr_report_reads` does.
3. The log is replayed in order through `new_save_level`, `unsave`, `eq_define` and the rest, and
   e-TeX's `find_sa_element(t,n,true)` with the `sa_def` family. That gives the `eq_destroy` of
   old values, D9's watch reports (`flashtex_intr_touch`) and the save-stack entries. A recording
   made with tracing on printed something, so it never committed. What is replayed is the log
   shortened to its net effect (§12.5, §18.1).
4. The nodes a draw call or a span appended are rebuilt on the current list (§10.3), and its `aux` is
   set.
5. `last_badness` is set, if the call packed a box (§11.6).

The log of a `\fb@sizeofframe` around a TikZ frame holds a few thousand operations. Its replay
costs a few M instructions, against 37–40 M for the call.

**Room on TeX's stacks** (lane AUDIT-GROUPS, #2265). A replay pushes no input level, macro
parameter or semantic level, and makes fewer groups than the call, while the key holds no stack
position. A call recorded with room to spare would therefore replay where its normal path stops with
`TeX capacity exceeded`, at 255 grouping levels or 10000 input levels, for example.

An entry keeps how far above the call's start its normal path takes each stack, as the overflow
tests check them:
- the deepest `cur_level` at which it opens a group;
- `save_ptr`, `input_ptr`, `param_ptr` and `nest_ptr`, bounded by the statistics' high-water marks
  at the call's end (`max_save_stack` & co.): exact when the call raised the mark, more than enough
  when it did not. `save_ptr` gets two words more for each local assignment, at the call's own
  level or in one of its groups, for as long as that group is open (§19.14: the most at once,
  `save_words_more`). Such an assignment saves nothing where the location's level is
  the current one or the same pointer is assigned again (e-TeX's "reassigning"), one word for a
  location at `level_zero` (a control sequence never defined) and two for any other (tex.web
  §276–§277). The key holds no location's level and no pointer.

An offer replays only where every limit would hold. Otherwise it is a miss (`Room` in the
statistics), and the normal path runs, and overflows as pdfTeX does. Where it does not overflow
(the bound was more than enough), the call is recorded again with the room it takes from there.

## 6. Storage, checkpoints and restores

- **Where the entries live.** In Rust, outside the word space (`src/boxmemo.rs`), per macro.
  - There are up to 1,024 variants per macro, least recently used dropped first, within a total
    cap of 64 MB (revision 1: 64; a beamer slide makes about 360-710 `\colorlet` calls, §11).
  - Each variant carries a 64-bit hash of K1 and the context, through which an index finds the
    variants to compare (§11.2). The hash only filters candidates; the full comparison decides.
  - Of the variants whose whole key holds, the most recently used is replayed.
  - Why so many: a page of *Infinite Descent* measures a dozen frames, each with its own key, and a
    typed letter alternates between two states of each; a beamer slide's calls are hundreds.
- **Why outside the word space.** An edit's restore rolls the word space back to before the edited
  window, which would delete every recording made in it. Out here they survive, and they stay sound
  because the guard checks every value in full.
- **Values, not addresses.** An entry holds no address into `mem`. Token lists, glue specs,
  arguments and nodes are kept by value; what entries have in common is held once (§28).
- **Where recordings are made.** Replays are allowed everywhere. Where recording is allowed depends
  on the caller:
  - On the command line, anywhere.
  - In the host, only inside an edit's window, from the engine's resumption after the restore to
    the edited page's shipout (`boxmemo::record_window`, set by `incr.rs`). Those are the calls the
    next keystroke runs again. Spans also in the pages after it (§19.17).
  - Never in a cold pass, but for the macros of `RECORD_ANYWHERE` (§12.2, §14): few of its calls hit
    (§10.2), and recording one costs about 1.7× the call.
- **Restores.** A restore abandons a recording that is open (a preempted compile, the convergence
  test's own restores). `Globals::fill_scalars` calls `boxmemo::after_restore`.
- **`bm_rec_on`, `bm_at_switch` and the version words** are in the word space.
  - A convergence test at a checkpoint taken while a recording is open sees `bm_rec_on` differ
    from an old run that was not recording, so it does not converge there. That is conservative.
  - The version words only name states. The convergence test treats them as dead (`incr.rs`
    `dead_word`): the arrays they name are compared themselves.
  - A version is a number of the process that took it (each process counts from 1). A stored S₀ or
    S₁ holds its writer's, so a process that opens one names the state it read afresh
    (`boxmemo::opened`, from `host::read_s0` and `host::s1::File::load_into`). Without that the
    stored number was one this process gave another state, at the first font change after an open
    at the latest, and a call recorded before the change replayed after it (lane F-FONTKEY; test
    `a_stored_s0s_font_version_is_not_one_of_the_opening_process`).
- **Checkpoints inside a recording are fine.** A segment or timed checkpoint in the middle of a
  recording is an ordinary checkpoint. A later restore to it finds `bm_rec_on` true and the Rust
  recorder gone, and `after_restore` clears the flag.
- **Definition sites.** A replayed `\def` or `\xdef` of a macro notes its definition site as the
  normal path's did (`diag::dg_def_replayed`: the innermost file level's line, no column, because
  the `\def` was read from the call's body), so a DIAG's macro chain and go-to-definition are a
  fresh run's (#2440; a D9 intrinsic's replayed definitions do the same). Until then a replay left
  the macro without one.

## 7. Verification

`FLASHTEX_BOXMEMO=verify` runs both paths for every call the guard admits and compares the whole
engine state. As built (`src/boxmemo.rs` `bm_verify_full`):

1. Where the call is admitted, take a checkpoint C.
2. Run the normal path under a verifying recording. If the recording is abandoned, the guard let
   through an impure call: that counts as a difference.
3. When the body is used up (`big_switch`), the op-log check runs: the normal path's operation log
   and `last_badness` against the entry's (an entry with replays in it: §23). Then the used-up input levels are popped and a
   checkpoint N is taken.
4. Restore C, which keeps N in the pending branch. Replay, and do what `macro_call`'s exit did on
   the normal path (`scanner_status`, `warning_index`).
5. Compare the replay's state I with N using **the convergence test's own comparison**
   (`incr::same_state`, which is `same_words` with the structural comparison `iso.rs`):
   - every word of the word space either path wrote;
   - dead words and free cells aside;
   - nodes allocated in other places compared structurally;
   - pdfTeX's C-part state.
6. The run goes on from I. C is dropped.

Before comparing, the replay's state takes the normal path's values of what each command writes
before it reads. Each item is cited:
- D9's scratch list: the scanner's result registers, `def_ref`, `long_state`, the
  pseudo-printing state, `dig`, `trick_buf`, `pstack`, and `big_switch`'s two flags.
- `remainder`. `x_over_n` and `xn_over_d` set it (tex.web §106, §107), and it is read only right
  after (§458, §461, §716, §717).
- `hpack` and `vpack`'s `total_stretch` and `total_shrink`. Each pack zeroes all four orders first
  (§650, §668).
- `link(hold_head)`, made null on both paths. The alignment preamble scan (§779–§784),
  `init_span` (§789), `fin_col` (§808), `reconstitute` (§905) and the hyphenation loop
  (§913–§918) each set it before reading it. Between two commands it is a dangling pointer to cells
  either path may have reused. The convergence test already treats `temp_head` and `backup_head`
  the same way.
- `mlist_to_hlist`'s `cur_style`, `cur_size`, `cur_mu` and `mlist_penalties` (lane AUDIT-MATH),
  held dead with `cur_mlist` (`iso.rs` `DEAD_SCALARS`):
  - every caller sets `cur_style` and `mlist_penalties` right before the call: `after_math`
    (§1194, §1196, §1199), `clean_box` (§720), and a nucleus's sub-mlist (§754);
  - the conversion sets `cur_size` and `cur_mu` from `cur_style` (§703) before it reads them;
  - all of this happens within the one command that ends the formula.

  A replayed call that typesets a formula leaves them as the last formula *before* the call ended.

Each of these was found by the verifier as a false positive on *Infinite Descent*. Once covered, 0
differences remained.

- **In the host** (revision 2) the full-state check is off. Each admitted call's operation log,
  output and `last_badness` are still compared with the normal path's (`bm_verified`, steps 2–3).
  - The admission checkpoint C stays the base of the state the run continues from, so it cannot be
    dropped after the comparison. In the host every verification left one among the restart
    points, with no page count, and a compile interrupted by the next edit restarted there.
  - Its restore also replaced the edit's pending branch, so a verified compile never converged.
- Inside an alignment, the comparison takes the preamble (`link(align_head)`: tabskip glue and
  alignrecords, which the walk does not know) by its words. Neither path made it
  (`iso::align_by_words`).
- `FLASHTEX_BOXMEMO_VERIFY_FAIL=1` exits with status 3 at the first difference. The sweeps run with
  both settings (`tools/incr-bench/sweeps.py`).

## 8. Gates

1. **Both paths, diffed.** `verify` over the parity fixtures, the lockstep corpus, the soundness
   sweeps' documents and *Infinite Descent*, with **0 differences**.
2. **P-T1/P-T2 unchanged with BOX-MEMO on.** Every engine PDF is byte-identical to pdflatex's.
3. **Soundness sweeps A, C and D** with BOX-MEMO on, plus the typing sweep on *Infinite Descent*
   (letters, sentences, newline, split/join): 0 mismatches against from-scratch runs.
4. **Faults** (`FLASHTEX_BOXMEMO_FAULT`, tests only): `swap-let` and `swap-glue` swap which control
   sequence shares which list, or which register shares which glue. **Each must be caught by the
   full-state verifier.**
5. **Measured.** Instructions per edited-page window on *Infinite Descent ×2*, typing@50ms, with
   BOX-MEMO off against on, and the convergence rate unchanged (T7's held rates).

## 9. Gain (measured by the prototype)

Evidence: `docs/evidence/p6-infdesc-page-2026-10-06/boxmemo/`. It records instructions per
keystroke window on *Infinite Descent*, with the same engine run off and on.

| site | off | on | Δ |
|---|---:|---:|---:|
| equivalence-relations:430 (theorem body) | 857 M | 749 M | −13 % |
| equivalence-relations:426 (prose) | 126 M | 86 M | −32 % |
| sets:195 | 665 M | 375 M | −44 % |
| discrete-probability-spaces:13 | 246 M | 167 M | −32 % |

- **Replay cost.** A replay costs 0.5–2 M instructions against 37–40 M for the call (the
  `\fb@sizeofframe` share that remains). That was the K2 snapshot, the comparison and the operation
  log, a few thousand `eq_define`s (cheaper since: §11.2, §12.4, §12.5).
- **The first keystroke at a place** records, which costs about +30 % per call (+11 to +32 % for
  that window). Every later keystroke there replays.

**A cold pass gains nothing** but for a few macros (§12.2, §14). Every call misses, for the reasons
§10.2 measured. That is why the host records only in an edit's window.

## 10. Later phases

### 10.1 Registers keyed precisely (built)

Primitives never read the `\count`, `\dimen`, `\skip`, `\muskip` and `\toks` registers behind the
scenes. Every read is explicit:
- `scan_something_internal`: `\the`, `\number`, `\ifnum`, `\ifdim`, and every scanned quantity;
- `\advance`, `\multiply`, `\divide`;
- the `\toks` copy, which the recording refuses.

The exception is box registers, which §3 handles.

So K2 now leaves registers out, e-TeX's sparse registers included (K4 is empty). The recording keeps
**KR**: each register it read, by value, at its first read. Hooks: `Fetch a register`, `Fetch a
token list`, `assign_int` & co. naming a register, and `do_register_command`.

A register the call first **assigned globally** is not an input when it is read later.
- A *local* assignment is undone when its group ends, so a later read sees the old value. That old
  value was keyed when the assignment was made; since 2026-12-26 it is kept aside, and keyed only
  by such a read (§17).
- Control sequences follow the same rule. The old meaning that a global assignment overwrites is
  not an input, because the replay's own `geq_define` handles whatever is there, as the normal path
  did.

Effect: calls hit wherever the registers they actually read agree. In-window hits went from 6 to 54
on `framed-tikz-theorems`, with 0 full-verify differences.

### 10.2 Phase 2, cold-pass hits: measured, and not reachable by keying

The debug run (`FLASHTEX_BOXMEMO_DEBUG`, `key differs` lines) looked at consecutive
`\fb@sizeofframe` calls in one pass. With precise registers they still differ:

- **pgf's picture serial.** A sparse `\count`, read by its `\advance` and printed into
  `\pgfpictureid`.
- **pgf's leftovers from the previous picture, read before they are written:**
  - `\pgfsyssoftpath@lastmoveto`, the last move-to of the previous path;
  - `\pgf@sh@pi@box`, the picture of the previous `box` node;
  - `\font@name`;
  - `\if@endpe`;
  - `\dimen0`.
- **The environment kind** (`\FrameCommand`, `\@currenvir`). This only multiplies the variants,
  which is fine.

A key built from reads therefore cannot match across calls in one pass. Making it match would mean
proving that these reads do not affect the result: taint tracking of the values from the read to
every use (comparisons, `\csname`, arithmetic), through token lists copied by `\edef` and by macro
arguments. That is research-scale, with a soundness argument of its own. (§17's moved counters do it
for a counter that is only advanced and printed, such as the picture serial.)

**Recommendation:** do not pursue phase 2 for now. Typing, the P4 target, already hits, because the
same call at the same place reads the same leftovers keystroke after keystroke. For cold passes,
COLD-OPEN's levers (the anchor, pass-2 reuse) and P6-ENGINE-SPEED's interpreter work are worth more.

### 10.3 Phase 3: draw calls

These are calls that append nodes to the current list, such as the frame command inside
`\centerline`'s `\hbox`, first in restricted horizontal mode only.

How a draw call is recorded and replayed:
- **The recorded fragment.** The nodes between the list's tail at the start and at the end are the
  output. They are serialised by value, following `copy_node_list`'s node formats (tex.web §206,
  pdfTeX's whatsits). A replay makes every node at the place of the call, as the normal path does; a
  span keeps each node's own source position (§19.4).
- **The box register the call moves** (`\box\@tempboxa`, the theorem's content) **is a hole.**
  - It is keyed by its type, width, height, depth and shift.
  - At replay, that node is spliced into the rebuilt fragment where the recording found it.
  - `\copy`, `\unhbox` and `\unvbox` of a box not made by the call abandon the recording, because
    they read its contents (a span may copy one: §19.6).
  - So does anything else that reads the hole's contents or changes it, since a replay splices the
    register's box in as it is (lane AUDIT-MATH):
    - `\copy` or `\unhcopy` of a register the call wrote whose box is or holds the hole, and
      `\unhbox` of the hole itself (`\setbox2\box9\unhbox2`);
    - `\lastbox` taking the hole back off a list;
    - the hole freed (`flush_node_list`, as when a register set to it or to a box around it is set
      again): a box made later can take its address, and the end would take it for the hole
      (lane DRAFTS-BM2);
    - a hole the normal path left with other dimensions or another shift than the key's
      (`\raise`, `\lower`, `\moveleft` and `\moveright` set its shift in `box_end`, tex.web
      §1076);
    - a box moved in math mode. It becomes a noad's `sub_box`: `make_scripts` widens and shifts
      it (§756), `make_op` shifts it (§750), `clean_box` frees the kern of a box that is a
      character and a kern (§721), and `rebox` frees it.

    `\unhbox` and `\unvbox` of a box the call made around the hole still replay: they move the
    hole node and don't read it.

    So does `\wd`, `\ht` or `\dp` assigned to such a box (2026-12-26): it changes the box around
    the hole, which the recorded output holds as it is at the end of the call. Assigned to the hole
    itself, it is refused. pgf's `\pgfsys@hboxsynced` gives the box around every node's text no size,
    so before this no framed.sty frame drawn with a TikZ node replayed.
- **The rest of the outer list is untouched.** `space_factor` (box_end sets it to 1000) and the
  voided register are also recorded and replayed. The mode does not change.
- **The page builder never runs.** In horizontal mode and in a `\vbox` it cannot.
- **Also in a paragraph and in a `\vbox` (2026-12-26).** A registered macro may append to an
  unrestricted horizontal list too, as spans do: cleveref's `\@cref` puts a reference's links
  and text there. And to an internal vertical one: geometry's `\Gm@pageframes`. The list's `aux`
  (space factor and language; `prev_depth`) is in the context, and its new value is replayed. A call
  that ends the paragraph or displays a formula is refused at that command (`Command`). One right
  after a character is expanded by the main loop's look-ahead (tex.web §1038), and not offered. A character the call ends with is finished (its ligature and
  kern) before the call's last token, as for spans.
- **Gates** are those of §8, plus the full verifier, which compares the appended nodes structurally.

Expected gain, from the Step 1 profiles: frame draws are 9–25 % of a window and `tikzcd` 24–30 %
where present.

Candidates picked automatically, by a cost threshold in the macro profiler instead of by name, were an
idea here and are not built.

## 11. Revision 2: beamer (lane T7-BEAMER, 2026-10-20)

Every beamer row of T7 missed §1.2 (PR #1850's evidence). A frame's body is a macro argument,
typeset at `\end{frame}`, so an edit in it restarts at the frame's start and the whole slide is
typeset again: about 200 M instructions per key on the default theme (beamer-5) and 457 M on
Madrid (beamer-30), against pdfTeX's 134 M and 312 M per such slide (x86 callgrind, NixOS PC). No
interpreter speed-up reaches 11 ms there; the slide's templates are the cost.

### 11.1 Where the slide's instructions go (measured, the edit window)

`FLASHTEX_MACRO_PROFILE_CLOCK=instr` with roots (each instruction charged to the innermost listed
macro), letter@middle, NixOS PC:

| | beamer-5 | beamer-30 |
|---|---:|---:|
| xcolor's `\XC@col@rlet` (beamer's `\usebeamercolor` calls `\colorlet` ~8 times) | 60 % (363 calls) | 49 % (709 calls) |
| pgfmath | 13 % | 16 % |
| the output routine, inclusive (headline, sidebars, navigation symbols, footline) | 90 % | 54 % |
| Madrid's block (`\beamerboxesrounded` and its end), inclusive | - | 38 % |

### 11.2 Cheap hits

At revision 1 a hit cost about as much as a `\colorlet` (100 K instructions): every offer built
K2 (2,250 values), hashed it, and copied K3's macros to compare them. Now:
- **An index.** The variants of a macro are found by the hash of K1 and the context.
- **K2 in place.** K2 is compared against each kept K2 as it is walked, run by run (a fixed plan of
  `eqtb` runs of one kind), stopping at the first difference; the variants recorded in the same
  state share one K2 (an `Rc`), compared once per offer. Nothing is built for a hit.
- **K3 in place.** A macro's meaning is compared token by token in `mem`.
- **Local groups elided.** A replay skips every group whose operations are all local
  (`compress_groups`, §12.5): its `unsave` restores each location to the word it held (tex.web §283),
  and e-TeX's "reassigning" saves nothing, so the group's net effect on `eqtb`, the sparse
  registers and the save stack is nothing. It leaves only free-list order and the usage statistics,
  which DESIGN.md §1.1 counts as accounting and the convergence test treats as dead. The full
  operation log is kept in verification mode only (§26).

### 11.3 Draw calls that beamer's templates make (phase 3, §10.3, built for these)

`\@oddhead` (headline, sidebars, navigation symbols) and `\@oddfoot` (footline) are draw calls in
`\hb@xt@\textwidth{...}`. They needed:
- **Links.** `\pdfstartlink` makes an object (`pdf_new_objnum`). That object is a *relative effect*:
  the recording notes the objects the call made (they must be consecutive, and nothing else may
  make one), the fragment refers to them by index, and a replay makes its own in the same order
  (`pdf_new_objnum` again, so pdfTeX's tables and its C part see the same calls) and writes them
  into the rebuilt nodes; `\pdflastlink` follows. A link's action structure is kept by value, its
  token lists as `delete_action_ref` owns them. `\pdflastlink` read inside a call still refuses it.
- **Forms and images.** `\pdfrefxform` and `\pdfrefximage` copy the object's dimensions into the
  node. Each object the call referred to joins the key: it must still be in its type's list
  (`pdf_check_obj`'s walk) with the same dimensions.
- **Shared glue.** A specification shared with a sparse skip register (`Spec::Sparse`) or with a
  font's interword glue (`font_glue[f]`: an interword space, or beamer's `\beamer@lastskip=\lastskip`
  after one; the font glue's fields join the key), and `\skip=\lastskip` of a glue the call made
  itself (beamer's `\reset@color`: only the call's own nodes share it, so a replay makes it fresh and
  shares it from then on as the normal path does).
- **The current list's `aux`** at the call is part of the context: a draw call's first space reads
  `\spacefactor`.
- **The verifier** compares fragments in the bits the program reads (`boxfrag::meaningful`: a word
  holding one `scaled` leaves its other half as `get_node` found it; an action's unused fields), and
  reports the first difference.

### 11.4 On by default where edits are served, and what is offered

BOX-MEMO is on in the hosts that serve edits (`flashtex-host --socket`, `serve`, `iserve`;
`set_default_on`) unless `FLASHTEX_BOXMEMO=off`. The command-line engine and the host's other tools
(`selftest`, which compares resumed runs word for word, `bench`, `open`, `layout`) keep it off. In
the host it records only in an edit's window (§6 has the exceptions) and replays anywhere; the store
is at most 64 MB (32 MB until §19.24), the macro bodies of the keys interned once (a 58-page Madrid deck: +57 MB peak RSS over a mixed
T7 session, 245 MB against 188 MB).

`DEFAULT_NAMES`: framed.sty's and ntheorem's (revision 1), `XC@col@rlet`, `pgfmathsetlength`,
`pgf@process`, `pgfpoint`, `@oddhead`, `@oddfoot`, `beamer@typesetheadorfoot` and
`beamer@@tmpl@frametitle`; §12.1, §16, §18.5, §22 and §27 add more, and the list in `src/boxmemo.rs`
is the whole. Naming a macro only offers it; the guard decides. What still refused in this revision
(measured): Madrid's block ends (`\unskip` of the outer list, and the shadow's
`\immediate\pdfobj`), `\beamer@calculateheadfoot` (a box register set at the call's level), the
first frame's font loads.

### 11.5 Font versions named by their changes, and abandoned keys

- **Font versions.** Revision 1 gave the fonts a fresh version at every `\fontdimen` or
  `\hyphenchar` & co. An edit's window that loads a font (NFSS sets the new font's `\hyphenchar`)
  then reached a new version at every keystroke, and no call after it ever hit (beamer-30's first
  block frame: 667 M instructions a key). Now a version is named by its parent and the change
  (`next_version`, an interned table): the same changes from the same version reach the same
  version, and equal versions still name equal font arrays. The base is named by the format file
  (`format_version`: its path, length, modification time and identity), so every load of the same file
  starts from the same version.
- **Doomed entries.** An abandoned recording's key, as far as it read, is kept: the same reads take
  the call to the same refusal, so a call matching it runs for real, unrecorded, and the calls
  inside it are offered (a recording would have refused them). beamer's
  `\beamer@typesetheadorfoot`, which makes a shading object on a deck's first block frame, no
  longer hides its `\colorlet` calls.

### 11.6 Two holes the verify sweep found (fixed in revision 1's code too, #1692)

- **A `\csname`'s location.** K3 kept the meaning at the location a `\csname` led to, not that
  the name leads there. A name's place in the hash depends on the order names were made in
  (tex.web §260: a colliding name takes the next free slot), so after an edit that makes names
  in another order (sweep C's labels and sections) the same `\csname` leads elsewhere. Now the
  name and its location are part of the key (`Meaning::Name`). Found: framed-tikz-theorems,
  `\fb@sizeofframe`'s operation 1380 defined location 65499 where the normal path defined 65500.
- **`last_badness` of a call that packs nothing.** It was always set by a replay, to the value
  the recording ended with, though a call that packs no box leaves it as the state had it. Now it
  is kept only when the call packed (a hook in `hpack` and `vpackage`). Found: `\XC@col@rlet`
  replayed 19 where the normal path left 0.

### 11.7 Measured

`docs/evidence/t7-beamer-2026-10-20/`: T7's beamer rows, instructions per key to the edited page
(the gated quantity's engine share, load-independent), main against BOX-MEMO on, NixOS PC:
beamer-5 200 M → 37.5 M (−81 %) on every in-body and typing row, beamer-30 470 M → 132 M (−72 %),
its first block frame 486 M → 168 M (−65 %). Convergence is unchanged. 0 differences in verify
mode (host and command line).


## 12. Revision 3: more names, the intrinsics' first page, and new control sequences (lane T7-LAST12, 2026-10-20)

After revision 2, nine of beamer-30's rows and full-10 letter@start still missed §1.2 on the
reference Mac (PR #1855). Evidence: `docs/evidence/t7-last12-2026-10-20/`.

### 12.1 Names (measured, NixOS PC, `FLASHTEX_BOXMEMO_NAMES`)

Added to `DEFAULT_NAMES`, each measured alone and together on beamer-30 letter@middle (typesetting
instructions to the edited page, revision 2: 125 M):
- `pgf@parsefunc`, pgf's parse of a shading's colour function, which Madrid's block shadow runs
  four times a block (`\pgfdeclareradialshading` and kin declare their shading at every block,
  `pgfcoreshade.code.tex`): 107 M. The `\immediate\pdfxform` after the parse still runs for real;
  only the parse is replayed.
- `beamer@thc@docolor` and `beamer@thc@usecolor` (beamer's colour templates) and `pgfusepath`
  (a path's use: its PDF literals are a draw call's fragment, §11.3): together 101 M (−19 %).
- Tried and left out, no gain or a loss: `pgftransformcm` and `pgf@transformcm`, `pgf@sys@bp`,
  `pgfmathparse`, `XC@definec@lor`, `XC@mcolor`, `extractcolorspec`, `pgf@getrgbtuplewithmixin`,
  `\beamer@usebeamercolor` (offered since §18.5).

On beamer-30's first block frame (letter@start) the gain is smaller (161 M → 146 M): there the calls
make control sequences for the first time (`NewCs`, §4.1), as every keystroke on that frame does
again after its restore (§12.3), and the transition shading of the block's colours is made there
(`\pgfuseshading`, an `\immediate\pdfxform`).

### 12.2 `\pdfstringdefPreHook` taken from the intrinsics (adopted)

hyperref's hook, which siunitx fills (about 25 M instructions a call), is the guarded intrinsics'
first target (DESIGN.md §5.6 item 4): recorded at its first call and replayed at every later one.
Those recordings live in the word space (`intrinsics.rs`), so a keystroke on the page that makes
the first calls (page 0's output routine: full-10 letter@start) restores to before them and runs
the hook twice for real, recording it again each time: 146 M instructions to the edited page.

**First try, not adopted.** `pdfstringdefPreHook` in BOX-MEMO's `DEFAULT_NAMES`, with the
intrinsics leaving it unrecorded only in the host's edit window: 95 M (−35 %), but the run's
intrinsics state then differed from the old run's (one recording fewer). The convergence test
compares the intrinsics' recordings word for word (`Iso::intrinsics`), so a run with such an edit
no longer converged (`tests/incremental.rs`, `intrinsics_recorded_after_an_edit_converge`).

**Adopted: one owner per macro for the whole session.** Wherever BOX-MEMO is on and offers the
hook (`boxmemo::owns`: the hosts, or `FLASHTEX_BOXMEMO=on|verify`), the intrinsics never record it
(`intrinsics::config` leaves it out of their names), and BOX-MEMO records it anywhere, not only in
an edit's window (`RECORD_ANYWHERE`). Every run of the session then leaves the intrinsics' state
alike (no recording of the hook in any of them), so the convergence test is unchanged; BOX-MEMO's
entries live outside the word space and survive the restore. With BOX-MEMO off (the command line)
the intrinsics keep the hook as before. Measured (NixOS PC, T7 full-10, 19 keys each):
letter@start 145.7 M → 95.0 M instructions to the edited page (13.3 → 9.5 ms thread CPU), 19/19
converged; letter@middle unchanged (92.6 M, 93.5 M). `intrinsics_recorded_after_an_edit_converge`
and the rest of `tests/incremental.rs` and `tests/host_incremental.rs` pass with BOX-MEMO on (the
hosts' default) and off.

**A hole the verify sweep found** (sweep A, full-100, run 39509942631): on the command line's
verify mode (the whole state after each replay compared with the normal path's), a replay of the
hook on a page with a pending footnote "differed" in a page insertion record's `broken_ptr`. The
structural comparison (`iso.rs`, used by the convergence test too) followed `broken_ptr` and
`broken_ins` in every record, but pdfTeX reads them only when the record's type is `split_up`
(tex.web §986, §1021); an `inserting` record holds there what `get_node` left, which the
allocation order decides (and a replay's elided groups change it). They are now compared only for
`split_up` records. The case reproduced on the PC (its edited source, run twice) and passes after.

### 12.3 Calls that enter control sequences (`Op::NewCs`)

§4.1 refused a call that left a new string or control sequence: `\csname` of a name never made
before enters it (tex.web §259-260), and where it lands depends on the hash table as the run left it.
Such calls are the first use of something in the document (a colour's `\\color@...` name, a
shading's names, a block's colours on beamer-30's first block frame), and every keystroke on that
page restores to before it and makes them again, so they never hit (`NewCs`, 40 abandoned recordings
over a letter@start session).

- **Recording.** `id_lookup`'s hook for a new control sequence (`flashtex_bm_new_cs`) appends
  `Op::NewCs { p, name }` to the log, in order with the other operations, if no string was being
  built (`id_lookup` moves one up past the new name; else the recording is abandoned as before).
  The name's own lookups are not part of the key (the operation stands for them); its meaning at
  its first read (undefined) is.
- **The end.** The string and hash counters may have moved only for those: the call's strings are
  exactly the new names, one each, in order, with none being built at its start or end
  (`bm_strings_are_new_names`); anything else is still `NewCs`.
- **The offer.** Part of the key: each name is absent, and `id_lookup`'s search for a free
  location, made for each name in order without changing anything, ends where the recording's did
  (`bm_new_cs_placeable`: the bucket's chain, an occupied bucket's overflow to web2c's
  `hash_extra` (`hash_high`) or down from `hash_used`, room in the buffer). Then the replay's
  `id_lookup` makes the same string, the same hash entry and the same link as the normal path.
- **The replay** enters each name where the log has it, as `\csname` does (the name in the buffer
  above `first`, `id_lookup` with `no_new_control_sequence` false, tex.web §374), so the L5
  read-set, the intrinsics and BOX-MEMO hear of it from `id_lookup`'s own hooks; a location other
  than the one worked out stops the program (`assert`). A group holding a `NewCs` is never elided
  (§11.2): no `unsave` takes an entered name away.
- **Measured** (NixOS PC, instructions to the edited page): beamer-30 letter@start 149 M → 126 M
  (from 164 M before this lane); letter@middle unchanged (105 M). Verify mode in the host: 2,179
  calls verified on letter@start, 1,708 on letter@middle, 536 on beamer-5, 15 on full-10, no
  difference. The verifier compares the normal path's log, its `NewCs` operations included, with
  the entry's. On the command line no entry with a `NewCs` ever hits (the names stay made for the
  rest of the run); `tests/host_incremental.rs`
  (`a_replayed_call_enters_its_new_control_sequences_again`) runs the replay in the host and
  compares every page with a scratch compile.

### 12.4 Cheaper offers: meanings found equal, names at their location

After §12.1–§12.3, BOX-MEMO itself was 39 % of beamer-30's edit window (perf, frame pointers,
letter@middle): the key checks 21 % (K3's macro bodies compared token by token 15 %, K2 3 %, the
names' lookups 3 %) and the replays 15 %. Every offer compared every body its variants read, and a
slide's ~300 offers read the same few hundred xcolor, pgf and beamer macros.

- **Meanings found equal** (`Seen`). A body K3 found equal is kept with the location, its type and
  the list's reference count `e`: while `eqtb[p]` still holds that type and `e`, the tokens are
  still that body, and the walk is not made again. A macro's list does not change while it is
  referenced (TeX makes a new list for every definition); `delete_token_ref` freeing a list (its
  count reaching zero, the one place a referenced list is freed) takes the entries naming it with
  it (`flashtex_bm_freed`, a hook in changes/boxmemo.ch behind `bm_on`); a format load and another
  engine on the thread empty them all, and a restore does what the next item says. 93 % of K3's comparisons
  are answered so on beamer-30.
  Since 2026-12-27 a recording takes the bodies it keeps from these entries too, and adds those it
  copies out (`bm_meaning`).
- **Kept for the checkpoint restored again** (2026-12-27). Settled typing restores the same checkpoint
  C at every key, and emptying the entries there made each key walk some 1,250 bodies again
  (*Infinite Descent*). At a restore to the checkpoint the last run started from, an entry (p, t, e)
  now stays if C's `eqtb[p]` holds t and e and the list e was not freed between that run's restore
  and the entry (`Seen::freed`). The list was then alive at C and until the entry, so its tokens at
  C are the kept body. A kept checkpoint's state never changes but by `Arena::rewrite_span`
  (REG-SHIFT's digits), and `Arena::macros_rewritten` tells when that touched `mem`, `eqtb` or
  `hash`: the entries go then. A key also stops elsewhere (the end of the document, a page with a
  moved label), so a jump or another restore sets the entries aside, unused, until C is restored;
  4,096 bodies compared meanwhile, or an image read in, empty them.
- **Names found absent.** A name some call looked up and did not find is not looked up again in the
  runs from C, unless a name with its bit (`Seen::made`) was entered since the restore: names are
  only entered, never taken out, so a name absent later in a run was absent at C too.
- **Names at their location.** A `Meaning::Name` (§11.6) is the name `id_lookup` finds at `p`:
  for a location of the hash's chains that is the text there, compared in place (`id_lookup`
  enters a name only where it found none, in that name's chain; a location's text stays). The
  frozen locations, whose texts repeat names, are looked up as before.

### 12.5 Replays make each group's net effect

A replay made every operation of the recorded log but the groups whose operations are all local
(§11.2). Beamer's templates and pgf's `\pgf@process` (`{#1\global\pgf@x=\pgf@x...}`) do their
work in groups that end with global assignments, so their local assignments were made and undone
again: `\@oddhead` replayed 13,667 operations (0.55 ms), `\pgf@process` about 180 a call.

At its `unsave` a group puts back every location it assigned locally and keeps every location it
assigned globally, with the value of its *last* global assignment (`unsave` keeps a location of
level one, tex.web §283; a local assignment after the global one saved the global value, which
`unsave` puts back). So a group stands for one global assignment per location, the last one,
made where the group was (`compress_groups`); a group with none leaves nothing, as before. A
global value taken from the state (a `\let`'s meaning, a shared glue) is the one where the group
was when nothing in the group assigned what it reads before it, and is made there, before what the
group assigns after it. Otherwise the group is replayed as recorded, less its local assignments to
every location no such value in it reads (its `unsave` takes them back unread); a group that
assigns a sparse register globally or enters a control sequence stays whole. What changes besides
is what §11.2's elision changes: free-list order and the usage statistics.

`\@oddhead` now replays 3,051 operations, `\pgf@process` 3 or 4.

**Measured** (NixOS PC, T7 beamer-30, 19 keys; instructions to the edited page, p50; thread CPU):

| | letter@middle | letter@start |
|---|---:|---:|
| main (`9697ee948`) | 141.2 M | 164.2 M |
| §12.1–§12.3 | 104.8 M, 11.1 ms | 126.2 M |
| + §12.4's meanings | 104.1 M, 10.7 ms | — |
| + §12.5 and §12.4's names | 93.4 M, 9.7 ms | 113.7 M, 11.3 ms |

BOX-MEMO's share of the window fell from 39 % to 25 %.

**Correctness.** `cargo test --lib boxmemo` (the group rules, by case); `tests/boxmemo.rs` with
BOX-MEMO off, on and verify; on the command line (`FLASHTEX_BOXMEMO=verify`, which compares the
whole engine state after each replay with the normal path's) beamer-30: 6,133 replays, 0
differences, and the PDFs with BOX-MEMO off, on and verify byte-identical. The host's verify mode
compares the normal path's operation log with the entry's, not the replay, so §12.5 is checked by
the command line's full verifier and the sweeps' PDF comparisons.

## 13. Revision 4: a call's objects counted by `sys_obj_ptr`, K2 compared in blocks (lane T7-LETTERSTART, 2026-10-21)

The 2026-10-21 reference run (PR #1863) still missed beamer-30 letter@start: p50 9.7, p95 11.5 ms.
Its raw records show compute, not waiting: queue p50 0.02 ms, off-CPU 0.3 ms; 130 M instructions
to the page on the M5 against 108 M on letter@middle, and a second key at 258 M. Evidence:
`docs/evidence/t7-letterstart-2026-10-21/`.

### 13.1 A call's objects are counted by `sys_obj_ptr`

The first block frame's footline (`\beamer@typesetheadorfoot`, 22 M instructions a key in the
macro profile against 0.6 M on letter@middle's slide) was refused for good: its recording ended
with "Objects", though the only object it made was its navigation link's, which a replay makes
again (§11.3). The end of a recording counted the call's objects as `obj_ptr`'s rise. But
pdftex.web takes an object stream's number from `sys_obj_ptr` and leaves `obj_ptr` one behind
("object stream is not accessible to user", `pdf_os_prepare_obj`), until the next object made sets
`obj_ptr := sys_obj_ptr`. The shipout before that frame began an object stream, so the call's one
link moved `obj_ptr` by two, and the call looked as if it had made an object of its own. Every key
on the slide then ran the footline for real, and its inner calls were offered only from the second
key on, which is why that key recorded 87 of them (`\XC@col@rlet` and kin) and took twice as long.

A recording's frame now holds both counters. It commits when the objects made are exactly its
links' (`sys_obj_ptr` moved by their number, in order from its value at the start), and
`obj_ptr` ends where the normal path leaves it: unchanged with no object, equal to `sys_obj_ptr`
otherwise, which is also where a replay's `pdf_new_objnum` calls leave it, lag or none. Test:
`tests/boxmemo.rs` `links_recorded_after_an_object_stream_began` (refused before the change,
three hits after it, the PDF and log byte-identical with BOX-MEMO off, on and verify).

### 13.2 K2's runs of equivalents and integers compared 16 words at a time

`bm_k2_is` compared each word of K2's runs of `eqtb` (a few thousand at every offer) through an
iterator with an exit at each word: 6 % of the slide's typesetting. Both kinds compare a word's low
half; `low_halves_eq` XORs 16 words into one value before it tests, the same answer
(`low_halves_compare_as_the_word_by_word_loop` compares it with the loop).

### 13.3 What remains

The second key after the first edit on the first block frame still records a few calls
(`\pgf@parsefunc`, 4 of them, about 50 M instructions): the shading declarations around them make
a PDF object and are refused, and a call inside another call's recording is not recorded (since §23
it may be replayed there), so the inner calls are first recorded at the key after the refusal. Recording inner calls while an
outer one records would need a stack of recordings; not done.

## 14. Revision 5: `\pgf@parsefunc` recorded anywhere (lane T7-MARGIN, 2026-10-21)

§13.3's second key: on beamer-30's first block frame the key after the first edit still recorded
the block's four `\pgf@parsefunc` calls (about 50 M instructions, the row's slowest key and so its
p95 on the 2026-10-21b reference run). In the window they could not be recorded earlier: the
shading declarations around them are refused (their `\immediate\pdfxform`), and a call inside
another call's recording is not recorded.

`\pgf@parsefunc` is now one of `RECORD_ANYWHERE` (§12.2), so the host records it wherever it is
offered outside a recording, the open's cold run included: there each function is recorded where
it is first parsed, and every later key that parses it again, the second on a frame included, hits.
A cold run's calls of the same function hit too (Madrid declares the same four shadings at every
block). The intrinsics have no `\pgf@parsefunc`, so `owns` changes nothing for them.

Measured (NixOS PC, T7 beamer-30, two rounds of 19 keys, instructions to the edited page): letter@start
key 1 143 M → 93 M (the steady keys 92 M); the open's preamble row (a run from the format) 24.5 G →
24.1 G instructions for the whole compile, 5.29 G → 5.24 G to its first page, wall unchanged.
Evidence: `docs/evidence/t7-margin-2026-10-21/`.

## 15. Revision 6: a call whose last tokens only expand ends where its last level is popped (lane EDITED-PAGE, 2026-11-01)

**The problem (measured).** On *Infinite Descent* x2's late page (t7 `letter@x2-late`), 155 M
engine instructions typeset the edited page. The macro profile of that window (instruction clock,
roots) put about a third of it in the theorem frames:
- ntheorem's `\lemma@framecommand` and kin, offered as `*@framecommand`: each draws a TikZ
  picture around the theorem's box;
- `\fb@putboxa` around them, which carries the picture's `\end{tikzpicture}`, run after the
  frame command's own level is used up.

Every recording of a frame command was abandoned with `Level`. The body ends with
`\end{tikzpicture}`, and LaTeX's `\end` ends with tokens that only expand after its last
`\endgroup`: `\if@endpe ... \fi`, the `env/.../after` hook, `\if@ignore ... \fi`. Those levels
are used up inside `big_switch`'s `get_x_token`, not at `big_switch` (§4.2), so the same
`get_x_token` popped them and read the token after the call (`\centerline`'s `\hss`).

**The rule.** `get_next` reports a popped token list during a recording (`flashtex_bm_popped`,
`changes/boxmemo.ch`, after `end_token_list` in section 357). When it was the last of the call's
levels (`input_ptr` below the body's), the recording ends there (`bm_finish`, with §4.2's checks)
if `big_switch`'s own `get_x_token` popped it, that is, when all three hold:
- `bm_at_switch`;
- no `expand` in progress (`expand_depth_count = 0`);
- no macro's parameters being scanned (`scanner_status = normal`).

A read past the call anywhere else still abandons the recording (`Level`): a primitive's
look-ahead (a number's digits, a keyword), a macro's parameters, an expansion's scan.

**Why it is sound.** At that point the call has run every token of its body. The next token
`get_next` reads is the first after the call, and the next command reads it as it would after a
replay: the replay pops the body at `macro_call`, and the same `get_x_token` then reads on. The
expansions between the last command and the pop belong to the recording, and they are observed
as before (meanings read, conditionals, `\csname`). The state at that point is exactly the state
the normal path has when it goes on, and that is the state the recording is compared and
committed against.

**Tests** (`tests/boxmemo.rs`, off, on and verify, the full-state verifier included):
- `calls_ending_in_expansions_replay`: a draw call around a box it moves, followed by `\hss`, and
  a measure call, each ending in conditionals. They replay, with logs identical to the normal path.
- `a_tail_that_reads_past_the_call_never_replays`: the last expansion takes the next token as a
  parameter, or `\number` reads more digits. Neither replays.

**Measured.** M5 Pro, `letter@x2-late`, 8 keys, steady keys, with #1913 and #1914 applied:
- typesetting to the edited page: 155 M → 106 M;
- `edited_instr_k`: 173 M → 123 M;
- `to_edited_instr_k`: 324 M → 273 M.

What is left, by the profile:
- the output routine;
- fancyhdr's head and foot, refused by `OuterBox`: `\normalsize` sets `\strutbox` at the call's
  own level (`\size@update`);
- framed's `\MakeFramed`, which puts its pre-penalties and skips on the main vertical list;
- the text.

## 16. Revision 7: boxes left at the call's level, and box registers after a group (lane FANCYHDR, 2026-11-01)

**The problem (measured).** After §15, fancyhdr's head and foot (`\f@nch@head`, `\f@nch@foot`,
which `\@thehead` and `\@thefoot` reach through `\@oddhead`) were about 12 % of the edited page's
window on *Infinite Descent* x2's late page. Offered, each recording was abandoned with `OuterBox`:
`\f@nch@reset` runs `\normalsize` at the call's own level, and its `\size@update` sets `\strutbox`
there. The box outlives the call (to the end of the group the call is in), and a recording kept no
box value. The marks the head reads are not a refusal: LaTeX's `\rightmark` and `\leftmark` are
`\mark_use_first:nn` and kin, which read token-list variables the output routine filled
(`\g__mark_page_first_2e-right_tl`), so they are K3 meanings like any macro; `\topmark` and its kind
are never read.

**The rule.** A local `\setbox` at the call's own level is logged as an assignment like any other
(`Op::Def` of the box register, kind 0), with the box by its node (`Val::BoxNode`). When the call
ends (`bm_finish`, `bm_outer_boxes`), each such register is taken by value or the recording is
abandoned:
- its last assignment in the log must be the box the register holds now (`OuterBox`), or the
  register must be void because `\box` moved that box out (§27);
- the call moved no box out of a register it did not make and made no object (no hole, no link:
  `OuterBox`);
- the box refers to nothing outside itself but the static glue specifications
  (`boxfrag::self_contained`: no glue an `eqtb` entry, a sparse register or a font holds, no
  hole, no new object; `OuterBoxShared`), and its lists and specifications are its own
  (`frag_take`'s reference counts).

The box is then kept by value (`Val::Box`, a `boxfrag::Frag` of the one box node, taken at the end:
the call's own `\wd`, `\ht` and `\dp` changes to it are in it). A replay makes it fresh where the
assignment is replayed (`frag_make`) and `eq_define`s it as the normal path's `box_end` did, so the
save stack gets the same entry (or the same `eq_destroy` of the old box). An earlier assignment of
the same register at that level is replayed with the same box: the next one at the level destroys
it on both paths, and a fresh box is never e-TeX's "reassigning". The verifier compares such boxes
in the bits the program reads (`same_op`, `boxfrag::frag_diff`). Sparse box registers (above 255)
at the call's level are still refused.

**Why it is sound.** The register's old box is not an input: the assignment overwrites it, and
`eq_define` saves or destroys whatever is there on both paths. What the call reads of the new box
it made itself (it is one of `Rec::boxes`). The box a replay makes is the box the normal path left,
node for node, and refers to no state that the rest of the replay could change before it is made.

**A hole found on the way (fixed).** A box register the call set inside a group gets back, when
the group ends, the box it held where the group began. `Rec::boxes` kept such a register as the
call's own after the group, so a read after it (`{\setbox0\hbox{...}}\wd0`) was the register's box
of before the call, read unkeyed: with BOX-MEMO on, a later call replayed the first call's width
where the box had changed (reproduced on a 6-line file: off `[1.0pt] [5.0pt]`, on
`[1.0pt] [1.0pt]`). Now each group of the recording keeps `boxes` as it was where it began
(`box_stack`), and its `unsave` (`flashtex_bm_unsave`, before `unsave` runs) gives every register
it puts back (`bm_restored_boxes`: its save-stack entries, and e-TeX's `sa_chain` for sparse ones,
less those whose value is global, "retaining") the status it had then.

**Tests** (`tests/boxmemo.rs`, off, on and verify, the full-state verifier included):
- `boxes_set_at_the_calls_level_replay`: a draw call that sets a box register at its level,
  changes its width, sets it in a group, and sets another register twice; read in the same box
  after the call and shown after it. Replays, with logs identical.
- `boxes_at_the_calls_level_not_its_own_never_replay`: a hole (`OuterBox`), a register's glue
  (`OuterBoxShared`). Nothing replays.
- `a_box_made_in_a_group_is_not_the_calls_after_it`: the hole above, nested groups and sparse
  registers. Replays only where the box of before the call is the same.

**Names.** `DEFAULT_NAMES` adds `f@nch@head` and `f@nch@foot`, and cleveref's
`cref@constructprefix`. The macro profile of the window after the head and foot replayed
(instruction clock) put about a fifth of it in cleveref: every `\refstepcounter` and every `\label`
(through hyperref's `firstaid` hooks) makes the counter's prefix again, walking the reset lists
(`\cref@resetby`, `\cref@isinresetlist`, `\@whilesw`), 1-3 M instructions a call. The call makes
only assignments at its own level (`\@tempstack`, `\@tempa`, its result macro) and reads counters
and `\cl@...` lists, all in the key; it needed nothing new.

**Measured** (M5 Pro, engine-thread instructions, `letter@x2-late`: `dl3-keys --edit
x2/book/real-numbers/inequalities.tex --page 887 --kind letter --keys 8 --gap-ms 300`, one
`flashtex-host --socket`, steady keys 2-7; on main with §15):

| | §15 | + the head and foot | + `cref@constructprefix` |
|---|---:|---:|---:|
| `edited_instr_k` | 125 M | 113 M | 94-95 M |
| typesetting to the edited page (`typeset_instr_k`) | 107 M | 95 M | 77 M |
| `rerun_pages` | 3 | 3 | 3 |

The host's verify mode on the same keys compared 9,222 calls' operation logs with their normal
paths', no difference.

**Two verifier gaps the verify sweep found** (sweep A and budget-d with `boxmemo=verify`, the
command line's full-state verifier on the scratch runs; the PDFs with BOX-MEMO off and on were
byte-identical both times).

1. **pdfTeX's protrusion and expansion scratch** (proof-practice-21242: fancyhdr's head under
   microtype; `\@oddhead`, now recorded, breaks its `\parbox`es). A replay leaves the scalars below
   as they were before the call; the normal path leaves the call's last values. They join §7's
   scratch list (`Scratch`: the replay takes the normal path's values before the comparison),
   because every read follows a write on the same call path, inside one command. No read can see a
   value from before the call. The readers in the generated code (`src/generated/`, matching
   pdftex.web) are:
   - `last_leftmost_char`, `last_rightmost_char`: written only by `char_pw`, which sets the side's
     pointer (to null first) on every call. There are three readers:
     - try_break's "Calculate variations of marginal kerns" (body_6.rs). It runs under
       `pdf_protrude_chars > 1`, right after `total_pw` in the same block and under the same test.
       `total_pw` ends `left_pw(l) + right_pw(r)` on every path, so both are set.
     - post_line_break's right margin kern (`new_margin_kern(-w, last_rightmost_char, ...)`), right
       after `w := char_pw(p, right_side)`.
     - post_line_break's left margin kern, right after `char_pw(p, left_side)`.
   - `font_expand_ratio`: `hpack(.., cal_expand_ratio)` zeroes it as it starts and may compute it
     (`divide_scaled`). Every read is in `hpack(.., subst_ex_font)` (`do_subst_font`, the kern
     substitution). Its one caller is that same `hpack(cal_expand_ratio)`, just after it set the
     value.
   - `max_stretch_ratio`, `max_shrink_ratio`, `cur_font_step`: set as `line_break` starts ("Get
     ready to start line breaking", under `pdf_adjust_spacing > 1`). They are read only inside that
     `line_break`: by `check_expand_pars`, whose nine callers are all in `line_break` and its
     `try_break`, and by try_break's shortfall, both under the same test. Nothing in a line break
     assigns `\pdfadjustspacing`.
   - `scaled_out`: `divide_scaled`'s remainder. Each reader follows a `divide_scaled` with no other
     call in between:
     - `adv_char_width`;
     - `pdf_use_font`;
     - the text-matrix and string starts;
     - `pdf_set_origin` and `pdf_set_textmatrix`, after `pdf_print_bp`, which is
       `pdf_print_real(divide_scaled(...))`.

     The display list saves and restores it around its own use (`displaylist/mod.rs`).

   Test: `protrusion_around_a_replayed_call_is_the_normal_paths` (cmr10 with `\rpcode`,
   `\lpcode`, `\efcode`, `\pdffontexpand`, protrusion and expansion on, paragraphs broken before
   and after a call that breaks its own). It fails without the two protrusion pointers in the list
   (`last_leftmost_char: 0x4c4a29 -> 0x4c4a48`).
2. **The save stack walked as `show_save_groups` walks it** (full-100: cleveref's prefix under
   `\label` in `equation`). `iso.rs` stepped one nest level back up (`p += 1`) after a math group,
   a discretionary, a math choice and an insertion. pdftex.web's `show_save_groups` does that only
   for simple, semi-simple and `\noalign` groups. The other four own a nest level, and the walk has
   passed it. With the extra step, a math group in a display read the display's level as inline
   math under it, took the `$$` for an `\eqno` with a saved word, and misread every entry below.
   The convergence test shares the walk; there such a state compared as different (conservative).
   Test: `calls_in_math_groups_compare_their_save_stack`. It fails with the old walk (`save entry 2
   of type 104`).

## 17. Revision 8: K3 by first access (lane L6, 2026-11-01)

**The misses.** On full-100, BOX-MEMO hit 163 of `\pdfstringdefPreHook`'s 226 offers, and D9 198
(L6.md, lead 5). The debug run (`docs/evidence/l6-2026-11-01/raw/lead5/`) put half of the misses
on K3: the meanings of `\reserved@a` (112), `\reserved@b` (90) and `\l__cmd_tmpa_tl` (40). The
hook defines each of them before it reads them, as `\@ifnextchar` and `\tl_set:Nn` do. §3 says
that K3 keeps a meaning read *before* it is written, but `get_next`'s hook keyed every control
sequence it delivered. That includes the one `get_r_token` delivers for a `\def` or `\let`, which
comes before the assignment, so the old `\reserved@a` was keyed.

**The rule now, per recording, from the order of its accesses** (`SEEN_*` in `src/boxmemo.rs`):

- **A read of the meaning** (an expansion, a command, `\ifx`, ...) keys it in full, as
  before, if it is the first access, or the first since an `\endgroup` brought back the value the
  call found (below).
- **A macro only named, protected or copied** keys only that a macro is there, one that is not
  `\outer` (`Meaning::AnyMacro`). `\csname` and `\ifcsname` ask whether the name is defined,
  `\noexpand` whether its token expands, and a `\let` takes whatever macro it finds, which the replay's
  `\let` does too (`Val::LetCs`). Any other meaning is read in full. What a `\let` copied from before
  the call is remembered with the control sequence that got it (`Rec::copies_of`): once that one is read
  in full while it still holds the copy, the source's meaning at the call is part of the key. pgf's
  `\pgfinterruptpath` saves and restores `\pgfsyssoftpath@lastmoveto` this way, and a named node's
  `\pgf@sh@np@...` is built by `\noexpand` and `\csname`: keyed in full, both made framed.sty's
  measurement of a TikZ frame a miss after every picture of a new size.
- **A read only as a token** keys only whether the meaning is one of `token_matters`'s:
  `\outer`, `#`, `&` or `\cr`, `\if`, `\fi` (`Meaning::Token`). The token readers are:
  - `get_r_token`, the control sequence being defined;
  - `scan_toks` reading a parameter text or a body it does not expand (these set `intr_weak`, as
    for D9);
  - `macro_call` matching an argument (`scanner_status = matching`);
  - `pass_text` skipping (`skipping`).
- **An assignment** (`eq_define` & co.) to a control sequence whose meaning nothing read yet keeps
  the old `(eq_type, equiv)` aside (`Fast::pre`), out of the key.
- **After an assignment**, a read keys the meaning only if it is that kept value again.

**Why the replay needs no check for what an assignment overwrote.** The argument goes access by
access.
1. *Token readers.* Each of them looks only at `cur_tok`, which for a control sequence is
   `cs_token_flag` plus its location, never its meaning. That holds for `get_r_token`'s
   `cur_cs = 0` and frozen tests, the argument delimiters and `par_token`, and `scan_toks`'s
   storing. The exceptions all depend only on the meaning's kind, and that kind is the key:
   - `get_next`'s own `check_outer_validity` and alignment insertion (tex.web §336, §342);
   - `scan_toks`'s `cur_cmd = mac_param` (§476, §479);
   - `pass_text`'s `\if` and `\fi` (§494).
2. *Assignments.* `eq_define`, `eq_word_define`, `geq_define` and `geq_word_define` read the old
   entry only for their own bookkeeping: its level (save it or destroy it), and e-TeX's
   "reassigning" test (tex.web §277–279). A replay makes each assignment again through the same
   procedures (`Op::Def`), on the state at the replay. The normal path would do exactly that
   there, so the old value is not an input of the call.
3. *Reads after an assignment.* The entry holds one of two things:
   - a value the call made, which depends only on the call's own inputs, already in the key;
   - after an `\endgroup`, what `unsave` copied back from the save stack.

   The value copied back is the call's own (a level it assigned) or the one the call found. The
   one it found is the word kept in `pre`, bit for bit. So a read whose `(eq_type, equiv)` equals
   `pre` is keyed as a first read. Equality can make that test fire for a value the call made: a
   macro whose token list landed at a freed address is one way, and an assignment of the same
   word is another. That keys more than it must, which costs a hit and never makes one wrong.

**Registers** (lane INF-PAGE, 2026-12-26). They kept §10.1's rule at first, since the debug run found
no register in the misses. *Infinite Descent* has one: framed.sty puts the space left on the page in
`\dimen@` and then measures the frame, whose colours use `\dimen@` as scratch space in a group
(color's `\c@lor@arg`). Its old value was keyed there, so when the edited paragraph got a line more,
every frame below it on the page missed. Now a local assignment to a register that nothing read yet
keeps the old value aside (`Rec::reg_pre`), and a later read keys it only if it finds that value
again. The argument is the one above for assignments and for reads after them. The comparison is of
the value (a number, a glue specification's fields, a list's tokens), not of an address, so it too
can only key more than it must. After a global assignment, or one at the call's own level, reads
find the call's own value, as before. Tests: `a_register_a_group_assigns_first_is_not_keyed`,
`a_register_value_an_endgroup_brings_back_is_keyed`.

**Moved counters** (lane INF-PAGE, 2026-12-26). pgf numbers its pictures, so one picture more or less
on the page (a frame that now breaks across it is drawn again) changed the key of every frame below,
by that number alone. An entry whose key fails only in sparse `\count`s is now replayed with them
moved (`Moved`), where REG-SHIFT's journal of the call (REG-SHIFT.md §2, §6) says it only advances
the register, prints it into marked digits, or copies and compares those. That note's §7 is the
argument: each such step gives the moved result. Here every value the call has of the register moves
by the same amount, so four things are asked (`Replay::carries`, `bm_reg_moved`, `moved_ops`):
- the call does not see the register otherwise, and its own values keep their number of digits;
- it read no macro from before the call that holds digits of the register (that one keeps its own);
- the macros it read are marked as they were at the recording;
- each macro it leaves with such digits was made in the call from its tokens, not by a `\let`.

The replay adds the difference to the register's assignments and to the marked digits, and journals
the moved values. An entry whose whole key holds is always preferred. `FLASHTEX_BOXMEMO=verify`
compares moved replays with the normal path as it does any other. Tests:
`a_call_that_only_numbers_something_replays_at_another_number`,
`a_call_that_reads_its_number_never_replays_at_another`.

**Tokens read in place.** changes/throughput.ch's token loops read without `get_next`:
- [4] `pass_text`;
- [5] a delimited argument;
- [6] a braced argument;
- [7] a body that is not expanded.

They did so whenever D9 was not recording, so a BOX-MEMO recording never saw those control
sequences, and a body's `\x` that became a `#` between calls was replayed past. That hole predates
this revision, and #1977 (lane THROUGHPUT, `2a4cba429`) closed it: while a recording is in
progress the loops read through `get_next`, as they do for D9, so those control sequences reach K3 as
token reads (`skipping`, `matching`, `intr_weak`). Since §19.21, [5] to [7] read in place again the
tokens the key already covers.

A control sequence this revision leaves out of the key is always assigned in the call, so it was
first delivered as the assignment's target (`get_r_token`) or looked up. That delivery keeps a
token read for it, which covers what an in-place read of it could depend on.

**The regression test and the cost** (lane L6, #2064). The test
`a_token_that_turns_into_a_parameter_is_a_miss` gives a different log with BOX-MEMO on when the
loops are left as they were. The cost falls on recordings: E3's fit puts a recording at 0.80 M →
1.09 M instructions (run 41355152102). A run that records nothing is unchanged.

Reporting each control sequence from the loops instead (`if bm_rec_on then flashtex_bm_token(q)`
beside the read-set's hook) halved that. It cost every run 0.2–0.7 %, BOX-MEMO off included
(run 41357526880), so it was not kept.

**An assignment at the call's own level, or a global one, is final** (lane BEAMER-FRAME). What
the control sequence held before the call cannot come back inside the call after it: no group of
the call saved it, `unsave` at the end of the call's own groups restores the call's values, and
it keeps a global one (tex.web §282–283). So no later read keys it, and the value kept aside is
dropped. Comparing `(eq_type, equiv)` with the kept value was not enough. `\@ifnextchar`
defines `\reserved@b` at the call's level, and `eq_define` frees the old token list:
`flush_list` puts its head first on the free list (§123). The next `\def` of it in the same call
(`\usebeamercolor` calls `\@ifnextchar` again) then makes its list from those nodes, at the old
address. A read afterwards found "the old value back" and keyed the call's own meaning, which
missed at every later offer. On the frame-typeset stack (#1992, which offers
`\beamer@usebeamercolor`), this made beamer-visuals' edit windows re-record and abandon
`\usebeamercolor` every keystroke, and the calls inside it were not offered: 792 → 696 offers
and 668 → 571 hits a window, 172.9 → 246.2 M a keystroke (PC runs 41377417237, 41378361514). Test:
`a_meaning_defined_twice_at_the_call_level_is_not_keyed` (0 hits before the change, 3 after).

**Errors: what is offered while `error_count` is not 0** (sweep A in verify mode, beamer-polish). A call
that ends a paragraph sets `error_count` to 0 (`end_graf`, tex.web §1096): beamer's `\@oddhead`
does, in its `\parbox`es. A replay does not. The end check abandons a recording whose count
changed ("Error"), but an entry recorded at 0 cannot tell whether the call resets it. After an
edit that made errors (`\begin{frame}` mistyped: an undefined control sequence and "Too many }'s"),
the guard admitted `\@oddhead` with the count at 2. The normal path reset it, the replay would
have left it at 2, and the verifier's abandoned recording counted as a difference ("a verification
found a difference", exit 3, in the CI sweeps of #2041, #2064, #1992 and #2093). The count matters:
replayed after 99 scrolled errors, the next error is TeX's hundredth and ends the run. A call is
now replayed only while the count is 0 (K6, beside `\globaldefs` and `after_token`), where the
reset changes nothing, if it ended a paragraph: `end_graf` itself tells the recording
(`flashtex_bm_end_graf`, at its `error_count:=0`), and the entry keeps it (`ends_graf`). Any other
entry is replayed at any count: nothing else in a call that makes no error reads or writes it (an
error in the call abandons the recording). No call is recorded while the count is not 0: a call
that ends a paragraph would be abandoned there, and its doomed key, which does not hold the count,
would keep the same call from being recorded at 0. (Refusing every offer at a nonzero count lost
#2433's replay after "Infinite glue shrinkage found on current page".) This hole is older than this
revision; the higher hit rate of K3 by first access made a sweep reach it. Tests:
`a_call_that_ends_a_paragraph_is_not_replayed_after_an_error`,
`a_call_that_ends_no_paragraph_is_replayed_after_an_error`.

**Tests** (`tests/boxmemo.rs`, each off, on and verify identical):
- a `\def` of `\reserved@a` first, which hits whatever the document left there;
- a target passed as an argument (`\tl_set:Nn`'s shape), which hits;
- `\ifx\reserved@a` before the `\def`, and an `\edef` that reads its own target, which are keyed;
- a `\def` in a group of the call's own and a read after its `\endgroup`, which is keyed;
- an argument (`get_next`, `matching`) that becomes `\outer`, which is a miss; while it only
  changes meaning, it hits;
- a body's token, read in place, that turns into a `#`, which is a miss (`bm-inplace`);
- a call that ends a paragraph, offered after 99 scrolled errors, which is not replayed.

## 18. Revision 9: xkeyval's `\setkeys`, `\usebeamercolor`, and cheaper replays (lane BEAMER-FRAME, 2026-11-01)

After #1907 the metropolis demo deck (T7's real document `beamer-metropolis`, PR #1889) still spent
about 275 M instructions typesetting its Blocks frame, the letter@middle site, per keystroke
(`typeset_instr_k`, from the engine's resumption to the edited page's shipout). A sampling profile
of those windows alone (samply on the host, its samples cut to the `FLASHTEX_PERF_MARKS` intervals)
and the macro profile showed where:

- **xkeyval's `\setkeys`.** `\beamercolorbox` (metropolis's block titles and bodies, the frame
  title) calls it twice for its defaults and options, and `\usebeamercolor` & co. more: 39 calls a
  frame, 46 % of the window. Nothing offered it.
- **BOX-MEMO's own hits**, once it was offered: 30 % of the window. The replays made every
  operation of `\setkeys`' log (24 k a keystroke) and the offers' K3 checks went through a hash
  map per meaning.
- **`\usebeamercolor`** (eight `\colorlet`s and a `\color`) was refused: `\color` ends in
  `\ignorespaces` after the call's own `\fi`, and saves `\aftergroup\reset@color` at the call's
  level.

### 18.1 A run of fresh local values at the call's level is made as one

A replay at the call's own level made every assignment the call made. xkeyval defines its scratch
macros (`\XKV@tempa`, `\XKV@resa`, the key's name and family, ...) again for every key it sets.
`compress_call_level` (after §12.5's `compress_groups`) makes each run of local assignments of
*fresh* values (a token list, a glue specification or a `\parshape` made for the assignment) to one
location as its first assignment, with the value of the last. The first `eq_define` of the run
decides the location's save-stack entry (`eq_save` when it was last assigned at another level, else
`eq_destroy`); a fresh value is never e-TeX's "reassigning", so every later one finds the location at
the call's level and only destroys the run's previous value. The run thus leaves the save entry of
its first assignment, in its place among the others, and the value of its last; the values between
are made and freed again, which changes only the free lists and the usage statistics, as §11.2's
elision does. A run ends at anything else that touches or reads the location: an assignment of a
word or of a value from the state (either may be "reassigning"), a global one, a `\let` of it or a
glue it holds, a kept group that assigns it, a control sequence entered there, and an `End` or
`Begin` of the caller's group. Unit test: `a_run_of_fresh_local_values_is_its_first_assignment_with_its_last_value`.

### 18.2 `\fi`s before a trailing `\ignorespaces`

§11's trailer ends a recording at an `\ignorespaces` that would read past the body. When the
body's only tokens left are control sequences meaning `\fi` (`\else\color{#1}\fi`), the hook
expands them first, as `\ignorespaces`' own `get_x_token` would (each a `get_next` and an `expand`,
in the same order, with the recording's observers on), and then ends the recording; `main_control`
goes on with the `\ignorespaces`. The same holds at `big_switch`, whose `get_x_token` would expand
a body's last `\fi`s and read past it (`\usebeamercolor` without its optional argument): they are
expanded there and the recording ends. Anything else left is the normal path, as before.

### 18.3 `\aftergroup` at the call's level

`save_for_after` reports to the recording (`flashtex_bm_after`, changes/boxmemo.ch). A token saved
at the call's own level outlives the call (xcolor's `\set@color` saves `\reset@color`): it is
`Op::AfterGroup(t)`, made again by the replay's `save_for_after` in its place among the save-stack
entries, which `bm_saves_only` now accepts (`insert_token`). One saved in a group of the call is
inserted at that group's end, inside the call, as before.

### 18.4 Offers

- K3 takes the entries of §12.4 once per variant, not once per meaning, and finds a location's
  entry by index (`Seen::at`, a slot per location) instead of a hash map. Unit test:
  `meanings_found_equal_are_kept_by_location_until_their_list_goes`.
- KR is compared in place (`bm_reg_is`, a `\toks` register's tokens walked against the kept ones),
  not by making each register's value. Debug builds check it against the old comparison.

### 18.5 Names

`XKV@setkeys` and `\beamer@usebeamercolor` (the macro `\usebeamercolor` calls after its optional
argument) join `DEFAULT_NAMES`. Tried on the Blocks frame and left out (no gain, or refused):
`\ifbeamercolorempty` and `hook_use:n` (their last tokens read past the body), `beamer@masterdecode`
(a box register set at the call's level), `XC@mcolor`, `XC@display`, `colorlet`, `XC@colorlet`,
`pgfsys@transformcm`, `color@b@x`, `beamer@decodefind`, `IfHookEmptyTF`, `selectfont`,
`beamer@spacingcover`, `beamer@parsedactionenv`, `beamer@smuggle`, `pgf@sys@bp`, `beamer@colclose`,
`metropolis@block` (`\prevdepth`); `pgfkeys@@set` and `beamer@setbeamercolor` gain under 2 %.
Recording macro calls after the edited page as well (the pages re-typeset until convergence) was tried
and left out (spans are recorded there: §19.17): the next keystroke's window cost more (49 → 65 M at the start site) and its recordings
did not settle.

### 18.6 Measured

M5 Pro, T7 `beamer-metropolis` (PR #1889's harness on a measure-only checkout), the engine thread's
instructions, p50 of 19 measured keys. Instruction counts do not move with load; the machine ran at
load 50-170 throughout, so every wall time here is non-reference.

| site | main `df75c3a20` typeset / to the edited page | this revision | thread CPU to the edited page |
|---|---:|---:|---:|
| letter@middle (the Blocks frame) | 274.6 M / 287.3 M | **109.7 M / 122.4 M** (−57 %) | 27.5 ms (load 50) → 16.3 ms (load 105) |
| letter@start (the first fragile frame) | 68.0 M / 81.3 M | **48.3 M / 61.8 M** (−24 %) | 10.7 → 10.3 ms |

The steps, letter@middle, typesetting p50 of 5 keys: main 274.4 M; `XKV@setkeys` offered 147.9 M;
§18.1 128.1 M; KR in place 124.3 M; §18.2, §18.3 and `\beamer@usebeamercolor` 113.8 M; §18.4's
slots 110.0 M. Re-typeset pages and convergence are unchanged (2 and 5 pages; 19/19).

**Correctness.** `cargo test` `--lib boxmemo` and `tests/boxmemo.rs` (debug and release, which runs
off, on and verify and compares the logs and PDFs), `tests/incremental.rs` (87),
`tests/host_incremental.rs`, `tests/intrinsics.rs`, `tests/checkpoint.rs`. The command line in
verify mode (the whole engine state compared after every replay) on the metropolis deck: 4,390
replays, 0 differences, the PDF and log byte-identical with BOX-MEMO off, on and verify; on 41
copies of its Blocks frame: 15,310 replays, 0 differences. `soundness.py`, 20 trials (40 compiles)
each, every compile byte-identical to a run from scratch: beamer-fragile, -overlays, -default,
-visuals, -blocks-columns, -madrid and metropolis 0 bad (converged 19, 25, 20, 15, 1, 34, 21, as on
main), metropolis interleaved 43 compiles, 32 checked, 11 interrupted, 0 bad.

### 18.7 Runs inside kept groups, and overwritten global assignments

§18.1 folded runs at the call's own level only. On long-deck (T7's `long-deck`, the BOX-MEMO
coverage ranking of the edited page's window: checkpoints about 9 %, BOX-MEMO's own replays 9 %)
the most-replayed calls were the headline and footline: `\@oddhead` replayed 3,034 operations, of
which 1,940 made fresh token lists, most of them LaTeX's `\reserved@a` and `\reserved@b` defined
again and again inside the groups the headline keeps; pgf's protocol (`\pgf@sys@...`) is `\xdef`'d
again for every path command.

`compress_call_level` now keeps one run map per depth of the call's groups (a `Begin` opens one, an
`End` closes it; the `End` of the caller's group clears the call's level), so a run of fresh local
values to one location in a kept group is made as one, by §18.1's argument at that group's level. An
assignment of the location in a deeper group ends the runs outside it. A global assignment
(`geq_define`, `geq_word_define`) that a later global one of the same kind to the same location
overwrites is left out when nothing between them reads or assigns the location, enters a control
sequence there, or begins or ends a group: `geq_define` destroys the value it finds and puts its own
at level one with no save entry (tex.web §279; e-TeX's "reassigning" is the same in effect), so the
second leaves the same location whether or not the first was made, and the first's value would only
be made and freed. Unit test: `runs_inside_a_group_and_overwritten_global_assignments_are_left_out`.
`FLASHTEX_BOXMEMO_DUMP=1` prints each recording's replayed operations.

Operations a replay makes, before / after (the command line on long-deck): `\@oddhead` 3,034 → 1,262
(fresh lists 1,940 → 297), `\@oddfoot` 792 → 350, `\beamer@typesetheadorfoot` 732 → 319,
`\pgfusepath` 64 → 41.

**Measured** (the PC, push-triggered `throughput-ab.yml` run 41371502334, T7 harness of #1889 on
measure-only checkouts of `5a43b98f1` and `80c156610`, engines interleaved per site, edited-page
instructions p50 over 11 keys; instruction counts, not wall times):

| site | before | after | |
|---|---:|---:|---:|
| long-deck@middle | 42.4 M | 38.7 M | −8.7 % |
| long-deck@start | 43.3 M | 39.6 M | −8.5 % |
| beamer-madrid@middle | 67.7 M | 63.0 M | −6.9 % |
| beamer-madrid@start | 37.5 M | 33.9 M | −9.6 % |
| beamer-blocks-columns@end | 59.2 M | 56.6 M | −4.4 % |
| beamer-visuals@start | 176.2 M | 172.9 M | −1.9 % |

Re-typeset pages and BOX-MEMO's offers and hits are unchanged at every site.

**Correctness.** Verify mode in the host (the same run): 18,079 replays, 0 log differences. The
command line in verify mode, where every replay (of the folded operations) is followed by the whole
engine state compared with the normal path's (`bm_verify_full`): long-deck 13,322, beamer-madrid 343,
beamer-visuals 675, beamer-blocks-columns 25 replays, 0 differences; each PDF byte-identical with
BOX-MEMO off, on and verify.

## 19. Revision 10: spans, a picture read from its file (lane PICTURE-MEMO, 2026-11-01)

DESIGN.md §12 P6's picture memoisation for TikZ and pgfplots. On by default for `tikzpicture`,
`tikzcd`, `tabularx` (§31) and, as `*`, every environment that is a block (§24): `DEFAULT_SPANS`.
`FLASHTEX_BOXMEMO_SPANS` names others (empty: none); sweeps.yml takes it as `boxmemo_spans` (`none`:
none). A measure call (§2) is one macro whose arguments are its whole input; a picture is
not: `\begin{tikzpicture}` reads its body line by line from the file until `\end{tikzpicture}`.

### 19.1 The unit, its key, and what it reads and writes

A **span** is offered where LaTeX's `\begin` (`bm_span_cs`, marked at format load or when entered)
is called with an argument naming an offered environment, the level below it being a file's line, or
a macro's argument or body (§19.10), not the terminal, `\read` or a pseudo file, after the preamble. Its recording may
read that file level F. It ends when `\begin`'s body is used up and `cur_level` is back at the
call's: after `\end{tikzpicture}`'s `\endgroup`. The store's key is the environment's control
sequence; K1 adds the call's line number, `loc`/`limit` from the line's start, the state, the file's
index, `in_open` and the rest of the buffer's line. Each line `input_ln` reads into F is recorded
raw with its offset (a hook after `input_ln` in `next_line`). A variant whose key holds is taken only
if F's file is the same path and its next lines (`peek_lines`, a read then a seek back) are exactly
the recorded ones; else the span is read normally (the `spans_fall_back_when_the_file_changed` test
rewrites the file between inputs).

What a picture reads, and how each is held:
- macros, registers, parameters, fonts and their parameters, `\pgf*` state (all ordinary macros and
  registers: the picture serial `\pgf@picture@serial@count`, `\tikz@fig@count`, pgfmath's
  `\pgfmath@rnd@z`): K2, K3, KR as for every call (§3, §10.1, §12);
- its own lines: the key above; a data file it opens with `\openin` (pgfplots' `table`): its
  contents (§34); any other file (`\input`, an image) is refused (a file level above F at its first
  token; `\pdfximage` and `\pdffilesize` are not admitted);
- randomness: `\pdfuniformdeviate`, `\pdfnormaldeviate` and `\pdfsetrandomseed` are refused
  (`Expandable`, `Command`); pgfmath's own generator is a register and part of the key;
- page position: a span whose output holds a `\pdfsavepos` node is not recorded (`WhatsitKind`:
  `boxfrag` keeps no such node), so a `remember picture` picture is never memoised (test
  `spans_with_a_savepos_are_not_replayed`); `\pdflastxpos`/`\pdflastypos` are refused (`LastItem`);
  remember-picture's positions read elsewhere come from macros the `.aux` defined, meanings in K3;
- the page: `Page` and `OuterList` are refused as before (§4), but for blocks (§24); what it prints:
  §32;
- the group: `\currentgrouplevel` and `\currentgrouptype` put the call's `cur_level` and `cur_group`
  into the key (`Entry::group`; inside its own groups the call makes both).

What it writes: the op log (§5, §12.5), the nodes it appends (draw-call fragments, §10.3, now with
math noads), F's position (below), the line-shift journal and source positions (§19.4).

A span is not offered after an `\endinput` on its file's current line (`force_eof`: a figure's
`\ifdefined\figsoff\endinput\fi\begin{tikzpicture}`), whose normal path reads none of the
picture's other lines, and one inside which `\endinput` runs is abandoned (`ForceEof`). #2185,
found by REVIEW-A; test `spans_after_an_endinput_on_their_line_are_not_replayed`.

### 19.2 Fast-forwarding the file

A replay leaves F where the recording left it: the buffer's line from F's `start`, `loc`, `limit`,
`state`, `first`, `last`, `line` (`SpanEnd`), F's file advanced past the recorded lines
(`skip_lines`, each counting towards the next timed checkpoint as `input_ln` would). `max_buf_stack`
is the recording's high mark if it raised it; if not, the variant is taken only where
`max_buf_stack` is at least what it was at the recording's call (a restored checkpoint can leave it
lower), so a replay leaves the high mark the normal path would.

A span that read no line (it ends on the line it began on) leaves the buffer's line alone: the
text before the call is not in the key, and a replay that put the recorded run's back showed in
the next error's context on that line (`\show`'s "l.1 ..."; lane AUDIT-SPANS,
`spans_on_one_line_keep_the_text_before_them`).

A span whose recording reached its file's end is not kept (`SpanEof`): e-TeX's `\everyeof` keeps
the file open there (`eof_seen`, a fake empty line) and its tokens can end the picture, but the
recorded lines do not say the file ends after them (rewritten with a line more, the normal path
reads it inside the picture), and a replay would not set `eof_seen` (the normal path then closes
the file; a replay read `\everyeof` again). Lane AUDIT-SPANS,
`spans_that_reach_the_files_end_are_not_replayed`.

### 19.3 Paragraphs begun by a picture

`\begin{tikzpicture}` in vertical mode begins a paragraph (`\leavevmode`), which is open at the
span's end. LaTeX's `\everypar` (ltpara) calls `new_graf` twice. Inside a box, the recording keeps
the outer list's nodes the paragraph added (its `\parskip` glue: static, from eqtb, a sparse
register, or its own spec with its reference count) and the paragraph's `space_factor`/`prev_graf`;
a replay appends them, pushes the nest as `new_graf` did and replays the inner nodes. On the main
vertical list a hook at `new_graf` notes the page builder's run there; the replay runs `build_page`
at the same point. The recording is kept only if that run fired nothing and put no insertion on the
page, and the parameters it reads (`\vsize`, `\maxdepth`, `\tracingpages`, `\topskip`) are the same
at each run and at the end. A variant is taken there only when the run is sure to fire nothing
(`bm_page_quiet`: no forcing penalty, insertion or snap node among the contributions, no output
active, and at every legal breakpoint of tex.web §1000 the heights, depths and natural widths before
it, each at least 0, past the page's goal by at most the shrink before it, §1007); otherwise the
output routine would run before the picture, and the picture is read normally. (Until 2026-12-27 the
shrink and the breakpoints were left out: on a full page of *Infinite Descent* that shrinks to fit, a
picture of 640 M instructions was drawn again at every key.) `spans_begin_paragraphs` tests a box and the page with a `\parskip` that changes;
`spans_where_the_page_breaks` fails without the check (logs differ with BOX-MEMO on; verification
mode reports "normal path not pure").

**What that run reads, and how each is held.** The replay runs the page builder after the span's
whole log, with the values the log leaves, and offers the span where `bm_page_quiet` finds the page
quiet with the values at the call; the normal path ran it at `new_graf`. Every value it reads must
therefore be the same at the call, at the paragraph's start and at the span's end
(`SpanRec::params0`, `bm_page_params`), or the span is refused (`Page`):
- `eqtb`: `\vsize`, `\maxdepth` and `\topskip` (`freeze_page_specs`, the glue ahead of the first
  box); e-TeX's `\savingvdiscards` (an item discarded on an empty page goes to `page_disc` or is
  freed); and what its printing reads: `\tracingpages` (the goal, each break's cost),
  `\tracingonline` (`begin_diagnostic`) and `\newlinechar` (`print`, pdfTeX's "snap node being
  discarded" included). Before, only the first four were compared, at the paragraph's start and the
  end: a `\global\savingvdiscards=1` after `\indent` kept a skip in `\pagediscards` that pdfTeX
  frees (0 7 8 8 8 for 0 7 7 7 7), a `\newlinechar` set after `\indent` broke a break's printed
  cost, and a `\vsize` set before `\indent` let a replay that `bm_page_quiet` passed with the
  call's `\vsize` fire the output routine inside the replay;
- the page (`page_contents`, `page_so_far`, `page_tail`, `page_max_depth`, `last_glue`,
  `last_penalty`, `last_kern`, `last_node_type`, `insert_penalties`, the best break so far,
  `output_active`, `page_disc`): both paths run on the page as it is, which the span cannot change
  before the paragraph (`\pagegoal` and the like, `\insertpenalties`, `\deadcycles`,
  `\pagediscards` are refused commands; a page-builder run with contributions waiting is refused)
  nor after it (`Frame::page` and `Frame::marks`, which holds `page_disc` and `split_disc`, at the
  end);
- the contributions: those waiting at the call, as they are on both paths, and the span's
  paragraph skips, which are all it may add before the paragraph;
- an insertion's registers, `\holdinginserts`, `\vbadness`, `\vfuzz`, `\outputpenalty`,
  `\output`, box 255, the marks: read only when an insertion reaches the page or the output routine
  fires, which the recording refuses and `bm_page_quiet` rules out;
- an error, whose message shows the input stack (a replay's is not the normal path's): the only one
  this run can make is "Infinite glue shrinkage found on current page"; a span whose skips shrink
  infinitely is refused, and `bm_page_quiet` refuses waiting glue that does.

Tests (tests/boxmemo.rs): `spans_page_builder_keeps_the_discards_of_the_paragraph_start`,
`spans_page_builder_prints_with_the_newlinechar_of_the_paragraph_start`,
`spans_that_set_the_page_goal_before_the_paragraph_are_read_normally` and
`spans_whose_paragraph_skip_shrinks_infinitely_are_read_normally` fail without this;
`spans_that_set_the_max_depth_after_the_paragraph_starts_are_read_normally` passed before too.

That run, between the hook's two calls, is exempt from the page-builder rule for calls
(`flashtex_bm_build_page`, lane AUDIT-MATH #2544: a recording whose `build_page` finds
contributions waiting is refused), since the paragraph skip it takes is always waiting there and the
replay runs `build_page` again instead of keeping its result (`SpanRec::in_graf_page`). Any other
page-builder run in a span gets that rule.

### 19.4 Source positions and the line-shift journal

Nodes carry display-list source positions (SyncTeX tags and lines): the recording keeps each one
relative to F's first line (`SidePos::At`), the replay puts them back for the lines where the span
now is. tikz-cd reads `\inputlineno` (`\tikzcd@lineno`), which the line-shift journal records: the
entries a span made are kept as lines relative to its first and pushed again by the replay
(`journal_push`); a span whose entries are not all F's lines is not recorded.

The host's timed checkpoints (`FLASHTEX_TIMED_S`, 20 ms apart) are held back while a span records
(`boxmemo::span_recording`; a request already made waits for the first command after the span, and a replay's fast-forward over the span's lines asks for none, as the normal path's reads did not). A checkpoint's record takes
the journal's entries, and a span with a checkpoint inside could no longer tell its own: it was
abandoned (`LineShift`), and, verified, a span whose recording had seen no checkpoint disagreed with
the guard that let its replay through. On the PC, tikzcd-shaded-notes in verification mode with
letters typed after "that is constant": one such difference in each of three runs (at b14affac4 and
after the merge with main), none with the hold. Test: `spans_hold_timed_checkpoints_back`
(tests/incremental.rs), which fails without it.

### 19.5 Memory

pgfplots pictures log tens of thousands of operations. A span's entry keeps only the replay's
compressed operations (§12.5, with global assignments to sparse registers compressed too); the full
log is kept only in verification mode. A span's entry is at most `MAX_SPAN_BYTES` (8 MB, else `Large`),
so one plot cannot evict the store. Control sequences a span enters are hoisted to the front of its
replay (`new_cs_first`).

§12.5's `net` kept a group whole when a `\global\let\p\q` read a `\q` the group had assigned, which
pgfplots does throughout its outermost group: so every plot replayed its whole log. In a span's log
`net` now follows what each control sequence the group assigned holds (`cur`): such a `\let` takes
that value, as the normal path's `\let` takes the meaning `\q` has then. A list one `\let` shares
with another holder stays shared: the list made by the log's operation N is `Val::Shared(N, ..)`,
made at the first replayed operation naming N and shared (`add_token_ref`) at the others, so the
reference counts are the normal path's (the full-state verifier compares them; without the sharing it
found `token list reference count differs (1 vs 0)` on the test documents). A `\let` from a value
the log does not hold (an inner group's local one, a `\let` whose source changed since) kept
the group whole (§31 leaves fewer such cases). On 2501.08950v2 the plots' replays went from 9.7 k–105 k operations (1.1–8.9 MB, one too
large to keep) to 3.6 k–44 k (0.4–5.8 MB, all kept).

### 19.6 `\copy` of a box it did not make

TikZ copies boxes made outside the picture (node contents kept in `\pgfnodeparttextbox` and the
like). A `\copy` of a foreign register keys the register's contents (`kc`, its nodes walked as for
fragments) instead of refusing (`BoxContent`; contents a fragment cannot hold are refused with the
fragment's reason).

The copy itself is not kept as nodes: it is `Node::Copy`, made again at the replay by
`copy_node_list` of the register's box as it is then, so its nodes carry that box's SyncTeX tags as
on the normal path, and then given the words the call left on the copied box node (`box_end`'s
shift for `\raise`/`\lower`, a dimension assigned). Any other node of a span's output whose SyncTeX
tag is not the one `get_node` writes at the span's file level (`synctex_node_tag`), nor one the key holds
from a foreign box whose list the span copied (`\unhcopy`), is refused (`SyncTag`): it came from a box made elsewhere and taken apart. That tag is not the file's own
`synctex_tag` once the SyncTeX controller is off (from a first page shipped out with `\synctex` at
0): a file opened then keeps the node tag of the level that opened it (changes/synctex.ch, #2617).
Compared with `synctex_tag`, every span in such a file was refused, as in `spans_begin_paragraphs`. A dimension of a foreign box assigned in a span (amsmath's `\resetMathstrut@`,
`\ht\Mathstrutbox@\ht\z@`) is the operation `BoxDim`, with the box keyed as it was before; a
`BoxDim` after a copy of the same register is refused.

**A copy or a hole freed (2026-12-23, branch `claude/plot-reuse`).** Each hole and each copy must
be in the span's output exactly once, found there by its address (`Hole` otherwise). `free_node`
now calls `flashtex_bm_free_box` for every node of a box's size freed during a recording
(changes/boxmemo.ch); before, only `flush_node_list` did. A hole freed is refused (`HoleFreed`, as
before). A copy freed is left out of the span's copies.

- *The address gap.* A box node can be freed by `free_node` without `flush_node_list`:
  `\unhbox`/`\unvbox` of a register holding the copy (`unpackage` moves the list out and frees
  the box node, tex.web §1110), `rebox` in a formula (§715, for an operator's limits), and the other
  sites of `free_node(..., box_node_size)` (`hpack`'s font expansion, `make_op`, `make_scripts`,
  `\vsplit`, `fire_up`, the display routines, `\insert`/`\vadjust`). The next box node of that
  size takes the address, at once when the copy was the last node taken from the top of `rover`'s
  block (`get_node` merges the freed node back, tex.web §127). The output's box there was taken for the
  copy, and the replay put a fresh copy of the foreign box in its place, with the new box's words.
  `\setbox1\copy\fb \unhbox1 \hbox{y}` in a span gave a PDF different from a scratch run; on main
  too. A copy freed and not reused gave `Hole` (no replay).
- *Leaving the copy out is sound.* The normal path made the copy and freed it. That changed memory
  only, or moved the copy's list into the output, where its nodes are taken by value like any other.
  The copied contents stay keyed (`kc`), and a glue specification shared with the foreign box is
  refused (`SharedGlue`). The replay makes nothing for the freed copy.
- A hole cannot be moved out this way: `\unhbox` of a register that holds a hole is `BoxContent`,
  a hole in a formula is `MathHole`, `\lastbox` does not take a hole, and `\vsplit` is refused.
  The `HoleFreed` check on every path is a backstop.

Tests (tests/incremental.rs): `a_picture_whose_copy_of_a_foreign_box_frees_its_node_is_replayed`
(`\unhbox` and `rebox`, `on` mode, every compile compared with scratch runs; it fails without the
change, first with a PDF difference) and `a_picture_that_drops_a_copy_of_a_foreign_box_is_replayed`
(a copy freed by `flush_node_list` at a group's end; verification mode; `Hole` without the change).

A box register the call assigned is its own only while it holds the box the call put there
(`r.boxes` holds (register, box) pairs): after the group that assigned it ends it holds the caller's
box again, which is read and keyed as a foreign one. (Before, it stayed "the call's own", so a later
`\wd` or `\copy` of it was not keyed: a wrong replay, found by daniel-parent's review of #1997, in
registered macros too.) Lane FANCYHDR fixed the same hole on main (§16: `box_stack`, the registers a
group's `unsave` puts back); merged, both hold: an `unsave` sets a restored register's pairs to those
of where its group began, so a register made void by the call and given back its caller's void is
foreign again too. A box left at the call's own level (§16's `Val::Box`) is taken by value only if
the span copied no foreign box (its copies are holes).
A span is not ended where a level above the recording's base is popped (§15's `flashtex_bm_popped`):
it reads its file level, below the base, and ends at its environment's end, at the next command
(`flashtex_bm_switch`) or, since §19.14, where `big_switch`'s own `get_x_token` pops its last level
above F.

The full-state verifier now also compares the math
scratch scalars `cur_style`, `cur_size`, `cur_mu`, `mlist_penalties` and `head_info` (a push_nest
leaves garbage in `head_info` that a later `\vadjust` reads).

### 19.7 How a replay is proven equal

Verification mode (`FLASHTEX_BOXMEMO=verify`) runs every admitted span both ways: the command line
compares the whole engine state (`incr::same_state`, the scalars above, F's level and file offset)
from a checkpoint; the host compares the op logs, the fragment, `SpanEnd` (`same`: equal but for the
high mark, where each must leave the same one), the paragraph, the journal and the positions. Gates:
`tests/boxmemo.rs` (`spans_*`, off/on/verify logs and PDFs equal, `full_differences` 0); the
`FLASHTEX_BOXMEMO_SPANS` sweeps (sweeps.yml `boxmemo=on|verify|off`, `boxmemo_spans`).

### 19.8 Measured (this Mac, mac-m5pro-kabir, shared with other lanes' builds; CPU to the edited page)

picbench (iserve keystrokes, a type and a revert per key, three keys; every compile's PDF compared with
a scratch compile: 0 differences in every row), this branch at 73b09e755 with spans on against
origin/main at f53095ff2 (BOX-MEMO on in both):

- arXiv 2501.08950v2 (pgfplots, 27 pages), at "as we al": off 1.28 s, then 0.68–0.71 s a key; spans
  2.51 s for the first (recording), then 0.44–0.48 s a key.
- fixtures/real-world/tikzcd-shaded-notes, four edit points (ms, after the first two keys): 18–20 → 4–5;
  57–64 → 23–29; 57–62 → 21–24; 37–44 → 6–7. The first one or two keys at a point are slower (they
  record): up to 78 ms against 38.
- arXiv 2501.07239v1 (40 pictures, in figures far from the edit; at 205f8b049): 52–57 ms either way.
- arXiv 2501.07413v3 (65 pictures in tabulars; at 205f8b049): no span kept (the box-dimension refusal of §19.6),
  86–108 ms off, 99–115 ms on: the recording attempts cost about 10 %, within this machine's noise.
- The command line, verification mode, 2501.08950v2: 5 535 calls verified on the whole state (the registered macros: no picture repeats in one run), 0
  differences; the INITEX tests and four test documents (pictures inline, in display math, `center`,
  `minipage`, `figure`, tikz-cd): 0 full differences, PDFs identical to the base engine's.

### 19.9 Open

Nothing is left of this revision's list: a span whose F, a macro body, ends with `\end{..}` (§25),
`\scantokens` inside a picture (§35), a global box left non-void (§19.18), the plots' one group kept
whole, in most cases (§31).

### 19.10 A picture in a macro's argument or body

F may be a token list: a macro's argument (`\scalebox{0.8}{\begin{tikzpicture}..}`, a parameter
level), its body, or a backed-up or inserted list. The key is the line, the list's type and name and
`in_open`; a variant is taken only if the list's next tokens are the ones the recording read
(`SpanEntry::toks`). A replay moves `loc` past them. Reading a token list moves nothing in the
buffer or the file; the buffer's high mark is kept as for a file (§19.2), counted from 0.

A macro's body may hold its parameters (`out_param`, `#1`..`#9`): get_next pushes the argument,
`param_stack[limit + n - 1]` of F's level, as a list of its own (tex.web §359), and the picture reads
it. A picture drawn by a document's own `\newcommand` reads them so (the tikz paper's `\nuTree`
takes seven). Such a picture was refused (`SpanParam`). Now the arguments its `out_param` tokens name
are part of the key (`SpanEntry::params`: each parameter's number and tokens, once), and a variant is
taken only where F's level holds the same ones (`bm_span_params_hold`). What the picture does with
them is the recording's as for any list it reads. Refused still: an `out_param` in a list that is not
a macro's body, and an argument longer than `MAX_LIST`. A body whose picture is its last token is
popped before the picture ends: §25. F ended by `back_input` or
`macro_call` (tex.web §325, §390) is noticed there (`flashtex_bm_list_ended`), or the recording would
be wrong: a body
whose last token is `#3`, an argument that calls the same macro again, gets the new call's level at
F's place, with the same body and `param_start` and other arguments, which the end could not tell
from F (review; test `a_span_whose_macro_level_is_ended_for_another_call_is_not_kept`).

### 19.12 The whole-state verifier in the host (measurement only)

`FLASHTEX_BOXMEMO_FULL_VERIFY_HOST=1`, with `FLASHTEX_BOXMEMO=verify`, runs §7's whole-state verifier
(`bm_verify_full`) in the host too. **Measurement only: off by default, never set by the app.** Its
admission checkpoint is left among the host's restart points, which is why the host does not run it
(a restart point with no page count, a restore that replaced an edit's pending branch: the verify
sweep, beamer-fragile). A run with it may therefore restart wrongly, so it is only a gate when every
compile is also compared byte for byte with scratch runs (`incr_bench.py --verify`, the references with
BOX-MEMO off), which shows such damage as a failure.

Why: a span is never replayed in one command-line run, since pgf's picture serial is in every picture's
key (§9): the command-line verifier, the only whole-state one, sees none. In the host an edit's re-run
meets the same keys again.

It found one more difference, fixed: a replay's fast-forward over the span's lines
(`bm_span_forward`) asked for a timed checkpoint where the normal path's reads, held back (§19.4), had
not (`ckpt_request` 0 against 5). The fast-forward holds them back too, and a request made before a
span stays made until the first command after it, on both paths.

Measured on the NixOS PC at a111dee51, spans on, `FLASHTEX_BOXMEMO=verify`,
`FLASHTEX_BOXMEMO_VERIFY_FAIL=1`, this switch on, every compile's PDF (and, with incr_bench, its log,
`.aux`, `.out` and `.toc`) compared byte for byte with scratch command-line runs with BOX-MEMO off:

| Document, edits | compiles | equal to scratch | spans replayed and verified on the whole state | differences |
|---|---|---|---|---|
| tikzcd-shaded-notes, incr_bench seeds 1 and 2 (10 edits each, within 300 bytes of the first, each reverted) | 40 | 40 | 58 | 0 |
| arXiv 2501.08950v2, incr_bench seed 1 (stopped after 3 compiles: its edits, on page 6, replayed no picture) | 3 | 3 | 0 | 0 |
| arXiv 2501.08950v2, a letter typed and deleted after "as we al" and "positive dampening factors", 3 times each | 14 | 14 | 4 | 0 |

All calls verified on the whole state in the last row: 12 433 (`full_verified`), 0 differences.

### 19.13 `tikzcd` on by default (2026-11-08, 2026-12-22)

`DEFAULT_SPANS` held `tikzcd` alone at first. #2174 proposed `tikzpicture` too.

Measured on the NixOS PC (shared with other lanes' jobs; `picbench.py` iserve keystrokes, a letter
typed after the place and deleted again, four times, two rounds; the host's CPU to the edited page,
BOX-MEMO on; the steady keys are the 2nd to 4th), at #1997's head ff4c5467f, spans off → on:

| Document, place | first key | steady keys |
|---|---|---|
| arXiv 2501.08950v2 (pgfplots, 57 pages), "as we al" (page 27) | 2.30–2.39 s → 4.25–4.41 s | 1 046–1 230 → 678–754 ms |
| tikzcd-shaded-notes, "induces an equivalence" | 251–253 → 463 ms | 92–106 → 34–41 ms |
| tikzcd-shaded-notes, "that is constant" | 66–72 → 7 ms | 66–74 → 6–8 ms |
| tikzcd-shaded-notes, "The three descriptions" | 50 → 7–8 ms | 43–54 → 5–7 ms |
| tikzcd-shaded-notes, "Show that the composite" | 28–47 → 5 ms | 24–27 → 4–5 ms |
| tikzcd-shaded-notes, "Text after the diagram" | 100 → 195–198 ms | 34–40 → 5–6 ms |

A first key records the pictures it re-typesets: it costs more (up to 1.9×), once. Before the timed-checkpoint
hold (§19.4, measured at aaeddcc81), the same tikz-cd rows gained in one round and not in the next: a timed
checkpoint inside a span abandoned it.

Verification mode on the same host runs (spans on, two keys a place): 2501.08950v2 4 395 calls verified, the
tikz-cd notes 913, 0 differences, no `LineShift`. (The host's verifier compares outputs and logs, not the
whole state: `full_verified` 0 there; the whole-state comparison is the command line's and tests/boxmemo.rs's.)

**Again on 2026-12-22**, before it landed (main at c42db6a1b, Linux, `dl3-keys`, a letter typed and
deleted, ms to the edited page, spans off → on):

| Document | first key | later keys |
|---|---|---|
| tikzcd-shaded-notes, page 1 | 208 → 490 | 75–145 → 14–33 |
| a diagram typed in (two on the page) | 81–86 → 127–132 | the next 3 up to 1.7× slower, then the same |
| pgfplots, 8 pages of 2 plots, page 4 | 355 → 1,577 | 212–272 → **1,520–1,576, every key** |
| TikZ pictures with named nodes, 4 a page | 1,033 → 1,584 | no hit: the same, with noise |

A pgfplots picture is recorded again at every keystroke and no recording is ever replayed there; a
picture with named nodes seemed to be refused (§19.14 found the causes). So `tikzpicture` stayed off by
default until §19.16: before it could be on, a span whose recordings are not replayed had to stop being
recorded (§19.15).

### 19.14 Pictures recorded at every key (2026-12-23, branch `claude/tikz-spans`)

§19.13 left `tikzpicture` off because its recordings were not replayed. Measured on main at
714bffe9f (Linux, 4 cores; callgrind instructions per compile of `flashtex-host iserve`, a letter
typed and deleted at each place, `FLASHTEX_TIMED_S=100000`, segments and preamble lines off,
`FLASHTEX_BOXMEMO_SPANS=tikzpicture,tikzcd`, `FLASHTEX_BOXMEMO_DEBUG=1`), there were two causes,
neither the named nodes:

- **`Room`, every key.** A pgfplots plot makes 1.4–1.8·10^5 local assignments, and a TikZ picture
  with named nodes enough to pass the same limit. §5's bound gave two words of `save_ptr` to each,
  for the whole call: more than `save_size` (200 000). Every offer was a `Room` miss, the normal path did not
  overflow, and the call was recorded again (§5), 100–300 ms of compression a picture, at every key.
  The words an assignment may save on another path are popped by its group's `unsave` on either
  path, so the bound is now the most such words in the groups open at once (`save_words_more`):
  each local assignment counts two while its group, or the call's own level, is open. A log whose
  `End`s do not nest keeps the old count. Tests: `a_call_whose_inner_groups_save_much_replays`
  (fails with the old count) and `a_replay_keeps_the_save_stacks_overflow_of_nested_groups` (4 000
  assignments in two nested groups at 189 grouping levels of 1 024 saved words: the normal path
  overflows; fails with a bound that counts only the innermost group).
- **`Page`, a picture followed by a macro on its line.** `\end{tikzpicture}\end{center}`: the span
  ended only at the next command, after `big_switch`'s `get_x_token` had expanded `\end{center}`
  from F; its `\par` abandoned the recording (`Page`), and the next offers were `Doomed`. A span now
  also ends in `flashtex_bm_popped`, where that `get_x_token` pops the last level above F: F is the
  current level, `cur_level` is the call's, the pop is `big_switch`'s own read (`bm_at_switch`), no
  expansion is under way (`expand_depth_count` 0) and the scanner is normal. That is the state
  `flashtex_bm_switch` would find at the next command, with nothing read from F yet; a replay
  returns to the same `get_x_token`, which reads on from F. Tests:
  `spans_followed_by_a_macro_on_their_line_end_before_it` and
  `spans_end_only_where_nothing_reads_on`, whose four cases (`\end`'s last tokens read by an
  argument, a command's scan, `\romannumeral`'s expansion, and a macro around `\end{..}`) each fail
  when one of the five conditions is dropped: `full_differences` or the log, or no hit.

Recording a span also cost more than reading it. Three searches that a registered call keeps short
were linear in a picture's thousands of control sequences: `Fast::pre` (the values assigned before
they were read), K3's `Meaning::Token` and `Meaning::Name` look-ups, and `compress_groups_with`'s
sets (now `FastHasher`, never iterated where the order matters). Each is a set or map with the same
answers; together they took a plot's first key from 14.7 to 8.5 G instructions.

Measured (G instructions a compile; "first" is the first key typed, which records; "later" every
compile after it, a type and a delete at two places, two keys each; spans off is
`FLASHTEX_BOXMEMO_SPANS=` on main):

| Document, places | main, spans off: first, later | main, spans on | this branch, spans on |
|---|---|---|---|
| pgfplots, 6 plots on 3 pages; before a plot, between two | 4.03, 3.24–3.28 | 14.74, 14.62–14.64 | 8.51, 2.03–2.09 |
| TikZ, named nodes and edges, 16 pictures on 4 pages, `\begin`/`\end` on their own lines; before a picture, between two | 6.59, 4.22–5.52 | 15.70, 15.63–15.64 | 10.34, 2.65–2.68 |
| the same, each picture on one line inside `center` | 6.59, 4.21–5.52 | 10.13, 4.22–6.52 | 10.34, 2.65–2.68 |
| tikz-cd, 3 pages | 1.66, 0.89–1.03 | 4.08, 0.77–0.78 (`tikzcd` is on by default) | 2.75, 0.77–0.78 |
| fixtures/real-world/tikz-libraries (a `fit`/`backgrounds` figure) | 1.20, 0.45–0.50 | 1.86, 0.44–1.11 | 1.19, 0.44–1.07 |

The last picture is abandoned (`Command`: `font=\small\itshape` loads a font) and then `Doomed`,
cheap, on main as here. Verification mode (`FLASHTEX_BOXMEMO=verify`, `VERIFY_FAIL=1`) on these
documents, two keys at each place, each PDF compared with a scratch compile by main's engine: 0
differences, no verification difference; with `FLASHTEX_BOXMEMO_FULL_VERIFY_HOST=1` (one key a
place, the first four documents) 5–9 spans a compile verified on the whole state, 0 differences.

`tikzpicture` stayed off by default here: on these documents it paid from the second (TikZ) or fourth
(pgfplots) key, but the first key at a place still cost 1.6× (TikZ) to 2.1× (pgfplots) spans off,
and §19.13's real documents were not measured again.

`compress_groups_with` was still most of a first key's extra cost (3.1 of the 4.5 G on the pgfplots
page, 2.9 of 3.7 on the TikZ one: its `net` recomputed the groups inside one it could not fold at each
level; §19.15 and §19.22 cut it).

### 19.15 A span that is not replayed is recorded less (2026-12-23, branch `claude/tikz-default`)

§19.13's condition for `tikzpicture`. An edit inside a picture changes what its span reads at
every key, so no recording of it is ever replayed while the edit goes on; each one costs a
compression (100–300 ms a plot, §19.14) and store bytes. `bm_span_fruitful` now decides, at an
offer that missed, whether the span is recorded. It decides only that: the normal path runs
either way, so the output never depends on it, and it counts offers, never time.

- **Place and read.** A span's *place* is `(cs, span_place)`: its F without the text, i.e. the
  file's line, `loc - start`, `state`, `index` and `in_open` (a token list F: its line, `index`, name
  and `in_open`, and the arguments the rest of it names, §25), and the mode. What it *reads* is K1's hash with the hash of the lines `bm_span_pick`
  peeked. Typing on a picture's line changes the read, not the place; a picture that begins a
  paragraph in one mode and not in another is two places (`spans_begin_paragraphs` lost a hit
  without the mode).
- **The rule.** A place that has never been replayed is recorded at its first three misses
  (`FRUITLESS_FREE`); after `r` recordings without a hit it lets 2, 4, 8, then 16
  (`FRUITLESS_GAP`) offers go by between two recordings. So `n` missed offers at one place
  record it at most about `7 + n/17` times, however the picture is edited.
- **Settled.** When an offer reads what the previous offer at its place read, and not what its
  last recording read, it is recorded at once, gap or not: an edit inside the picture has
  stopped, and the next offer replays. This happens once until the place's next hit (an edit
  that changes the picture every second key would otherwise record every second key).
- **No name is given up for the session** (2026-12-27). A macro whose recordings are abandoned 64
  times with none kept is not recorded, and each edit forgives four of them, so it is tried again
  at the next one. An abandoned span counts at its place only (`Fruit::abandoned`): before, 64
  refused pictures anywhere turned every picture off until the host ended.
- **A hit forgets the place**, so a span that pays is recorded freely again. At most
  `FRUITLESS_PLACES` (4 096) places are kept; past that all are forgotten (they start free).

Why it keeps the spans that pay: a recording is replayed only at an offer that reads what it
read. A picture outside the edit reads the same at every key: its first miss is recorded, at the
first three, and the next key hits. Typing and deleting a letter inside a picture alternates two
reads: the first two misses record both, and the third offer hits. An edit inside that stops is
recorded at the second offer that reads its final text (settled). What it gives up: once a place
has used its free recordings and its settle, a text held for exactly two offers before it changes
again waits for the gap (`spans_whose_lines_settle_and_change_again_wait_for_the_gap`: 0 hits; 5
without the rule).

Tests (tests/boxmemo.rs), each failing when its condition is dropped:
`spans_that_never_hit_are_recorded_less_and_less` (24 misses: 6 recordings; the whole rule),
`spans_that_hit_are_always_recorded` (each value twice: 5 recordings, 5 hits; the hit that forgets
the place), `spans_edited_in_their_lines_are_recorded_once_the_lines_settle` (settled),
`spans_whose_settled_lines_miss_are_recorded_less_and_less` (twelve files with the same lines: the
guard on the last recording's read), `spans_edited_on_their_line_are_one_place` (a one-line picture
rewritten twelve times: 5 recordings; with K1's hash as the place, 12),
`spans_whose_lines_settle_and_change_again_wait_for_the_gap` (settled once), and
`spans_begin_paragraphs` (the mode). Over the other tests in tests/boxmemo.rs the stats with and
without the rule are the same.

Tried and not kept: making an abandoned span's place wait for the gap at once (a picture that
loads a font is abandoned at every key, `Command`, then `Doomed`). `spans_begin_paragraphs` and
`spans_where_the_page_breaks` lost hits: their first recordings are abandoned (`Fonts`, `Command`)
and the later ones pay.

**`compress_groups_with` keeps each group's net.** `net` was computed again for the groups inside
a group it could not fold, at each level; each is now made once (a map from a group's start to
its operations and the words they touch, `Done` or `Failed`; a folded group's inner entries are
dropped). The compressed log was the same: a test compared it with a copy of the old function on
20 000 random logs of nested groups (sparse and not; gone since §31 changed the rule), and a build that ran both on every recording compared 12 span logs of the scratch documents below
(pgfplots, both TikZ ones, tikz-cd): the same. A plot's first key went from 8.51 to 5.97 G
instructions.

### 19.16 `tikzpicture` on by default (2026-12-23, branch `claude/tikz-default`)

Measured at ffab78173 (the rule, without the default) with `FLASHTEX_BOXMEMO_SPANS=tikzpicture,tikzcd` against
`FLASHTEX_BOXMEMO_SPANS=` (Linux, 4 shared cores; `flashtex-host iserve`, `FLASHTEX_TIMED_S=100000`,
segments and preamble lines off). Callgrind instructions a compile, which do not depend on the
machine's load. *Outside*: a letter typed and deleted at each place (first is the first key, which
records; later every compile after it). *Inside*: ten letters typed one after another inside a
picture (`--grow`; every key changes the picture), then deleted, then a letter typed and deleted.

| Document | outside: first, off → on | outside: later, off → on | inside: 4th–10th letters, off → on | inside: all 10 letters |
|---|---|---|---|---|
| pgfplots, 6 plots on 3 pages (scratch) | 4.03 → 5.97 (1.48×) | 3.25–3.27 → 2.03–2.08 | 25.94 → 23.66 (−9 %) | +1 % |
| TikZ, named nodes, 16 pictures (scratch) | 6.41 → 8.15 (1.27×) | 4.22–5.49 → 2.65–2.68 | 40.30 → 26.39 (−35 %) | −19 % |
| tikz-cd, 3 pages (scratch) | 1.63 → 2.08 (1.27×) | 0.89–1.02 → 0.77–0.78 | 8.06 → 7.40 (−8 %) | +2 % |
| fixtures/real-world/tikz-libraries | 1.18 → 1.19 | 0.44–0.50 → 0.45–1.07 (median 1.01×) | 5.31 → 5.42 (+2 %) | +8 % |
| fixtures/preview-probes/pv-alpha | 0.44 → 0.44 | 0.24–0.29 → 0.25–0.32 (median 1.12×) | 1.71 → 1.81 (+6 %) | +8 % |
| fixtures/preview-probes/pv-shading | — | — | 0.46 → 0.46 (+1 %) | +6 % |
| fixtures/preview-probes/pv-smask | 0.44 → 0.43 | 0.20–0.30 → 0.20–0.30 (median 1.05×) | 1.07 → 1.06 (−1 %) | +1 % |
| fixtures/real-world/framed-tikz-theorems | 1.63 → 1.62 | 0.76–1.20 → 0.77–1.22 (median 1.03×) | 3.58 → 3.70 (+3 %) | +3 % |
| fixtures/real-world/tikzcd-shaded-notes | 2.80 → 3.21 (1.15×) | 1.64–1.89 → 1.21–1.52 (median 0.74×) | 11.76 → 11.22 (−5 %) | +3 % |
| fixtures/beamer-v3/tikz-overlays | 1.49 → 1.54 | 0.98–2.22 → 0.99–2.24 (median 1.01×) | 26.63 → 27.25 (+2 %) | +5 % |

The seven fixtures are every one under fixtures/ that uses TikZ, pgfplots or tikz-cd; all build here
(framed-tikz-theorems with framed.sty, which TeX Live here lacks, added to `TEXINPUTS`). Spans off
is off for `tikzcd` too. An edit
inside a picture costs most at its first keys, which are recorded (the free three); from the
fourth it is within −35 % to +6 %. The fixtures' pictures gain little: pv-alpha's is abandoned at
every key (`Command`: `\font`, a font loaded inside it) and then `Doomed`; its later keys cost
1–8 % more, in the incremental host's state comparison (`incr::free_cells`, `statediff::words`),
not in BOX-MEMO (a belief from one profile of one key, not traced further). CPU time (the same
runs without callgrind, two at once on the shared cores) follows the instructions outside a
picture (pgfplots later keys 645 → 291 ms median, TikZ 907 → 411 ms); inside a picture it is
noisy: two paired runs of the pgfplots document gave 4 022 → 3 621 and 3 748 → 3 812 ms for the
4th–10th letters.

Memory (peak RSS of the host, `VmHWM`, after the whole run; BOX-MEMO's store bytes and entries at
its end):

| Document | outside: RSS, store | inside: RSS, store |
|---|---|---|
| pgfplots (scratch) | 129 → 131 MB; 3.2 → 1.6 MB (726 → 4 entries) | 144 → 167 MB; 4.9 → 5.9 MB |
| TikZ, own lines (scratch) | 142 → 129 MB; 14.1 → 1.9 MB | 177 → 225 MB; 31.7 → 25.4 MB |
| TikZ, one line in `center` (scratch) | 145 → 127 MB; 14.1 → 1.9 MB | 176 → 237 MB; 31.7 → 25.4 MB |
| tikz-cd (scratch) | 108 → 104 MB; 3.9 → 0.7 MB | 114 → 116 MB; 5.1 → 3.4 MB |
| the seven fixtures | within +2 MB, except tikzcd-shaded-notes 124 → 115 MB | within +4 MB; store within +0.3 MB, or smaller |

Editing inside a TikZ picture raises the peak RSS by 48–61 MB (of 177) though the store is smaller:
the recordings' working memory, not what is kept (a belief; not traced). Traced in §19.17: it was
kept, each span's compressed log with room for its whole log.

Correctness: verification mode (`FLASHTEX_BOXMEMO=verify`, `VERIFY_FAIL=1`, `--check`: each PDF
compared with a scratch compile) on all of the runs above, eight letters inside: 0 PDF
differences, 0 verification differences (35–26 633 calls verified a run). With
`FLASHTEX_BOXMEMO_FULL_VERIFY_HOST=1` (whole state, four letters inside, one key outside) on the
pgfplots and TikZ documents, tikz-cd, tikz-libraries, the notes, pv-alpha, framed and overlays:
15–20 084 calls verified a run, 0 differences.

So `tikzpicture` is on by default: later keys gain on picture-heavy documents (1.2–2.1× fewer
instructions), an edit inside a picture costs at most a few percent from its fourth key, and the
first key costs at most 1.48×. On the real fixtures measured here it gains little and costs up to
a few percent.

### 19.17 Real documents; pictures after the edited page; a span's log without its spare room (2026-12-23, branch `claude/tikz-real`)

§19.16 measured scratch documents and the seven fixtures, not a real document. arXiv is not
reachable from this machine; these are lecture notes from two MIT-licensed GitHub repositories,
fetched for local measurement only (not committed): five of Multramate/IC-GANT's Imperial College
notes (article, amsthm, TikZ and tikz-cd: M3P11, 27 pages, 27 diagrams; M3P17, 52 pages, 61
TikZ pictures; M3P21, 49 pages, 10 pictures and 51 diagrams; M4P54, 46 pages, 7 and 27; M4P63,
46 pages, 54 diagrams) and lecture 3 of jkperin/DSP (beamer, 83 pages, 23 pictures with 44
pgfplots axes, 17 of them `\input` from files of their own; its `\def\EXTERNALIZE{1}` commented out,
its own `sign` function, which pgfmath now has, left out, one EPS image replaced by a rule).
TeX Live 2026 here lacks tikz-cd, pgfplots, beamer and a few packages; TeX Live 2023's were added
to `TEXINPUTS`. `flashtex-host iserve`, `FLASHTEX_TIMED_S=100000`, segments and preamble lines
off; a letter typed and deleted at two prose places a little before pictures, two keys each.

**What keeps pictures from being reused.** The statistics now count the spans' own offers, hits,
recordings, misses and abandoned recordings by reason (`span_*`), and `span_outside`, a miss not
recorded because the host's record window (`boxmemo::record_window`) was closed.
On main (659505152, with the counters only), over the eight edits of each document:

| Document | offers | hits | recorded | missed and not recorded: outside the window | other reasons |
|---|---|---|---|---|---|
| M3P17 (61 pictures) | 85 | 38 | 14 | 33 | none |
| M3P21 | 39 | 12 | 4 | 23 | none |
| M4P63 | 36 | 14 | 6 | 16 | none |
| M4P54 | 48 | 14 | 6 | 28 | none |
| M3P11 | 16 | 12 | 4 | 0 | none |
| DSP lecture 3 (beamer) | 65 | 0 | 0 | 65 | none |

The window closes at the edited page's shipout, but the host typesets the pages after it again until
the run converges (here 1–5 pages; on beamer every overlay of a frame), and the next keystroke
typesets them again with the same state. Those pictures were never recorded, so never replayed: on
the beamer lecture none of its pictures ever was. The known gaps (a font loaded inside a picture,
`Command`; a macro body ending with `\end{..}`, `SpanFile`) did not occur in these documents. They
do in the fixtures: framed-tikz-theorems abandons 21 recordings for `BoxContent`, 27 for `SpanFile`
and 3 for `Command` in two edits; pv-alpha, tikz-libraries, pv-smask and tikz-overlays 1–3 each for
`Command`, then `Doomed`; tikz-overlays 4 for `WhatsitKind`. By instructions, outside the window
is first by far on the real documents (below).

**The fix: spans are recorded after the edited page too.** `boxmemo::record_window_at_edited_page`
(incr.rs, where the edited page is out) closes the window and, if it was open, marks the rest of
the run as its tail (`TAIL`), where a span that missed is recorded as in the window; registered
calls are not. A cold run, an S₁ open and a pass after the first have no window (`record_window`
clears the tail). Beamer finds its edited page more than once in a run; a second find keeps the
tail. Recording changes only what is kept: the normal path runs either way. §19.15's rule still
bounds a place recorded without hits. Test: `spans_after_the_edited_page_are_recorded_and_replayed`
(tests/incremental.rs; a `\gdef` in the edit keeps the run from converging, the picture is on the
next page; verification mode with `VERIFY_FAIL`, every compile compared with scratch runs): 0
`verified` and 5 `span_outside` without the fix.

After it (same runs): M3P17 85 offers, 61 hits, 22 recorded, 2 outside; M3P21 39, 26, 9, 4; M4P63
36, 26, 10, 0; M4P54 48, 30, 14, 4; M3P11 unchanged; DSP 52 offers, 25 hits, 6 recorded, 9 outside,
and what is left there: pgfplots' global box (`GlobalBox`, §19.9) 2 abandoned and then 8 `Doomed`,
6 `Meanings`. The rest of the misses are each picture's first offer, which records it.

Callgrind instructions a compile (G; "first" is the first key typed at the first place, "later" the
median of the other seven; off is `FLASHTEX_BOXMEMO_SPANS=`, main is 659505152):

| Document | first: off, main, this | later: off, main, this |
|---|---|---|
| M3P17 | 2.28, 2.75, 3.59 | 1.74, 1.28, 0.53 |
| M3P21 | 3.26, 3.49, 5.20 | 2.62, 2.25, 0.92 |
| M4P63 | 9.51, 11.19, 15.05 | 3.24, 3.33, 0.67 |
| M4P54 | 7.58, 9.53, 10.72 | 4.42, 2.10, 1.06 |
| DSP lecture 3 | 9.75, 9.77, 15.23 | 9.20, 9.20, 4.79 (first place only) |

Later keys take 2–5× fewer instructions than main and than off (M4P63's first place: 10.1 off,
3.7 main, 0.65 here); the first key at a place costs 1.1–1.6× main's (1.4–1.6× off): it records
the tail's pictures too. On M4P54 the first key's revert still took 3.9 (main 4.8), the keys after
it 0.6–1.1. Measured with this branch before the shrink below, which changes no recording.

**Memory: a span's compressed log kept its room for the whole log.** Editing inside a picture of
§19.16's TikZ document (16 pictures with named nodes; ten letters typed, deleted, a letter typed and
deleted twice) took the peak RSS from 178 MB (spans off) to 214 MB on main and 296 MB with the tail
recorded, the store being 26–31 MB in all three. Massif on a build without jemalloc (heap 276 MB at
its peak, at the end, so kept, not working memory): 146 MB of it was allocated in
`compress_groups_with` under `bm_commit`, the span's `fast` log, whose `Vec::with_capacity` made room
for every operation of the recorded log, 10^4–10^5 a picture, of which a replay keeps a tenth or
less (`ops_bytes`, the store's count, sees only the length). A span's compressed log now drops that
room (`shrink_to_fit`; unit test `a_spans_compressed_log_keeps_no_room_for_what_it_left_out`). Peak
RSS of the same run: 191 MB (−105 MB; 23 MB below main, 13 above spans off). The rest of the
difference without jemalloc (226 MB) is jemalloc's retention, not traced further. On the real
documents the peak RSS with this branch is within ±13 MB of main's and 1–16 MB below spans off's,
except the beamer lecture: 201 MB on main, 200 off, 263 here (store 2.8 → 8.6 MB), 312 MB on a
build without jemalloc. Massif there (one place, two keys) puts the heap's peak, 178 MB, at the
commit of a pgfplots recording (main records none there), working memory: the recording's log (26 MB), `new_cs_first`'s whole
copy of it (25 MB), the compressed log (17 MB, then shrunk), and 17 MB of `diag`'s definition
sites. The rest of the 312 MB is not heap (the undo logs' own mappings, the allocator's): not
traced. Reordering the log in place where it is not kept (outside verification) would save the
copy: not done.

**Correctness.** Verification mode (`FLASHTEX_BOXMEMO=verify`, `VERIFY_FAIL=1`, every PDF compared
with a scratch compile with BOX-MEMO off) on the six documents and the seven fixtures (two keys at a
prose place, and for the fixtures four letters typed inside a picture): 0 PDF differences, 0
verification differences (before the shrink; with it, M3P17 and M3P21 again: 0, 61 and 26 span
replays compared, as many as the hits without verification). With
`FLASHTEX_BOXMEMO_FULL_VERIFY_HOST=1` as well (§19.12) on the six documents and the fixtures: 0 PDF, verification and whole-state differences, 953–7 670
calls compared whole a run. That mode's restart points change the runs: it compares only 3–64 span
replays a document, 0 on five of the fixtures (35 and 51 inside tikzcd-shaded-notes' and
tikz-overlays' pictures). The command-line verifier (`FLASHTEX_BOXMEMO=verify`, `--check`, no
host) was not run.

Left by this change, by value: pgfplots' global box (`GlobalBox`, then `Doomed`: the beamer lecture's
plots; §19.18); the first key's recording cost, larger since it records the tail (§19.21); on the
fixtures, `SpanFile` (§25), `BoxContent` (framed) and `Command` (a font loaded inside a picture).

### 19.18 A box a picture leaves in a register; the tail's cost (2026-12-23, branch `claude/plot-reuse`)

**A box a picture leaves in a register by a global assignment (design, written before the code).**
pgfplots assigns some of its boxes globally inside an axis and leaves one of them non-void when the
picture ends (§19.9: register 103 on 2501.08950v2). That was refused (`GlobalBox`). An abandoned
recording is kept under what it read as `Doomed`, so the same picture is not recorded again: on
§19.17's beamer lecture, 2 recordings abandoned and then 8 `Doomed` misses. A void one was already
replayed as a global void assignment at the end of the log.

The box is now kept by value, under five conditions; any other box left is still refused.

1. The recording is a span (registered calls keep the old rule).
2. The register is one of `eqtb`'s 256 (a sparse register's box is not kept by value).
3. At the span's end the register's value is at level one. A local value over it at the call's
   level would leave the global one in the caller's save stack.
4. The box is the span's own (`boxfrag::self_contained`):
   - none of the span's holes or copies of foreign boxes is in it (`GlobalBoxHole`);
   - no object the span made, and no glue specification an `eqtb` entry, a sparse register or a
     font holds, is in it;
   - no token list or action in it is shared with anything outside it;
   - every node carries the span's SyncTeX tag (`SyncTag`), as the span's output must.
5. The span did not read the register's box from before it: no hole, copy, box key or dimension
   assignment (`Op::BoxDim`) of that register.

The replay's log ends with one operation: `geq_define(box_base + n, box_ref, b)`, `b` a box made from
the kept fragment as the span's output is made (`frag_make`).

Why the state is equal.
- `geq_define` (tex.web §279) destroys the value it replaces and stores the new one at level one.
  On the normal path each global assignment of the register inside the span destroyed the box
  before it. A local assignment inside a group was undone at the group's end, its box destroyed by
  `unsave`, or kept back if a later global one made it level one.
- So after the span the register holds the last box at level one. Every box it held before, the
  one from before the span included, is freed, and nothing else holds one (5: not read; 4: the
  last box shares nothing).
- The replay frees the box from before the span at its end instead of at the first global
  assignment, and makes the box fresh. Only memory addresses and the free lists differ (DESIGN.md
  §1.1). What the span did with the box on the way (`\wd`, `\copy`, `\box`) is inside the span and
  replayed as its output and operations.
- e-TeX's "reassigning" never applies: the box is fresh.
- Terminal and log output (`\tracingassigns`) already abandons a recording (`Output`).
- The save stack is the same: the span's groups are all closed, and the caller's saved entries
  for the register are the same on both paths. `geq_define` leaves them, and their `unsave`
  retains the level-one value as it does after the normal path.

Test: `a_box_a_picture_leaves_in_a_register_globally_is_replayed` (tests/incremental.rs). Two
pictures assign a box register globally and leave it; the text copies it, reads its width and
consumes it. The test runs in verification mode with `VERIFY_FAIL`, each compile compared with a
scratch run.

**A copy the span drops (design).** With the box kept, the beamer lecture's two pictures were
refused at the next check (`Hole`). The span's copies of foreign boxes must each be in its output
exactly once (§19.6). pgfplots measures a label with amsmath's `\Mathstrutbox@` copied into it, and
then drops the measuring box, so the copy is in neither the output nor a box.

A copy freed during the recording is now dropped from the span's copies, on every path that frees
a box node. §19.6 ("A copy or a hole freed") gives the reasons and the tests. This was written
first for `flush_node_list` alone. The review asked about the other paths, and they had the address
gap: a wrong replay, on main too. That change now comes first on this branch, so that it can land
on its own.

**Measured (after the code).** The documents and runs are §19.17's: two prose places × two keys,
`--check`, jemalloc host. "4bd" is 4bd28839b (§19.17's end); "main" is 659505152.

Span statistics on the beamer lecture, over its eight edits:

| | offers | hits | recorded | left |
|---|---|---|---|---|
| 4bd | 52 | 25 | 6 | `GlobalBox` 2, `Doomed` 8, `Meanings` 6 |
| with the box kept, no copy dropped (a tree that is no longer a commit) | 59 | 30 | 6 | `Hole` 2, `Doomed` 10, `Meanings` 6 |
| with the dropped copy left out too | 59 | 40 | 8 | `Meanings` 6 |

M3P17, the only other document measured again, is unchanged (85 offers, 61 hits).

Callgrind instructions a compile at the lecture's first place, as in §19.17 (G; the first key
typed and reverted, then the second).

| | k0 typed | k0 revert | k1 typed | k1 revert |
|---|---|---|---|---|
| main | 9.77 | 9.20 | 9.21 | 9.17 |
| 4bd (before §19.17's shrink, which does not change instructions) | 15.23 | 6.20 | 4.76 | 4.79 |
| this branch | 14.37 | 6.47 | 3.18 | 3.17 |

**Peak RSS** (MB, the host's `VmHWM` over the run):

| | spans off | main | 4bd | this branch |
|---|---|---|---|---|
| DSP lecture 3 | 200 | 201 | 264 | 240 |
| M3P17 | 159 | 147 | 144 | 147 |
| §19.16's TikZ document, edited inside a picture | 178 | 215 | 193 | 181 |

- DSP lecture 3: 230 MB with the in-place reordering alone. It records two more pgfplots pictures
  with the box kept.
- M3P17: the peak is the cold run's.

Two things were tried and dropped:
- Making the compressed log's room as it grows, not for the whole log: no change in peak RSS
  (227 / 258 against 226 / 258 MB at the two places, measured with the read sets below). The room
  left untouched is not resident, a belief.
- A per-group set of reads made in the first pass: +25–28 MB at the peak, because each group holds
  its descendants' reads.

What the DSP peak still holds was not measured again. Before this branch (massif, §19.17) it was the
log itself (26 MB), its compressed form and `diag`'s definition sites (17 MB), which is not BOX-MEMO's
and was not looked at.

**The first key's cost.** On M3P21's first place, callgrind gives the first key 5.215 G at 4bd,
4.847 G here, 3.505 G on main (1.49× → 1.38× main). The revert is 1.047 / 1.062 / 2.369 G.

- The cut is the kept groups' read sets: the walk itself 0.148 → 0.005 G, the set inserts
  0.181 → 0.042 G. The in-place reordering adds 0.012 G.
- What is left of the 1.34 G over main is recording the tail's pictures:
  - `flashtex_bm_next` +0.62 G, the hook on every token a recording reads, which cannot be made much
    cheaper;
  - the commit +0.20 G, of which the compression is 0.15 G;
  - recording the assignments (`flashtex_bm_def`) +0.16 G;
  - running inside the pictures, for real, the registered calls that a replay would have served
    (`pass_text` +0.31 G and `macro_call` +0.16 G inclusive). This is a belief: it follows from
    recordings not nesting, and was not traced call by call.

**Verification** (the branch's head before the review below):
- Verification mode (`FLASHTEX_BOXMEMO=verify`, `VERIFY_FAIL=1`, `--check`) on the six documents
  and the seven fixtures (in 13 runs): exit 0, 0 PDF and 0 verification differences.
- The same with `FLASHTEX_BOXMEMO_FULL_VERIFY_HOST=1`: also 0 whole-state differences, 248–7 670
  calls compared whole a run.
- How many span replays verification compares on the beamer lecture:
  - 8 in plain verification mode;
  - 11 with only spans recorded (`FLASHTEX_BOXMEMO_NAMES=`);
  - 21 with the whole-state verifier.
- Verification kept each span's log within the store's 32 MB, so few of the lecture's 40 hits were
  compared. That is the next part.

**Verification compares the lecture's replays (review).** Verification keeps each span's whole log,
which a run without it drops. The store counted those logs against its 32 MB, and a pgfplots axis's
log is of that order (a belief, from §19.17's massif), so the store evicted most of the lecture's
pictures. Now:
- each entry notes the part of its size that only verification keeps (`verify_bytes`, its whole log);
- the store's budget (32 MB then, 64 MB since §19.24) leaves those logs out, and with them it is
  512 MB (`over_budget`), so a verification run keeps the entries a run without it keeps;
- outside verification `verify_bytes` is 0;
- a new statistic, `span_verified_boxes`, counts the compared span replays whose log ends by
  assigning a box kept by value.

Tests: `the_stores_budget_leaves_out_the_logs_only_verification_keeps` (lib); the global-box test
also asserts that every replay it compares ends with the kept box.

The runs: jemalloc host, `--check` (each compile's PDF compared with a scratch run), two keys a
place. "On" is without verification; "verify" is `FLASHTEX_BOXMEMO=verify` with `VERIFY_FAIL=1`.
- The lecture at six places, 24 edits:
  - the two prose places;
  - typing inside an axis: the y label of `figs/pole_zero_freq_resp.tex`, and of
    `figs/pole_zero_freq_resp_pole.tex`;
  - the text right before each of those figures: the frame's question, and
    `\textbf{Effect of a pole:}`.
- M3P17 and M3P21 at §19.17's two places, 8 edits each.

| | hits (on) | compared (verify) | with a kept box | PDF differences | verify differences | peak RSS on / verify (MB) |
|---|---|---|---|---|---|---|
| DSP lecture 3 | 238 | 220 | 36 | 0 | 0 | 433 / 805 |
| M3P17 | 61 | 61 | 0 | 0 | 0 | 146 / 176 |
| M3P21 | 26 | 26 | 0 | 0 | 0 | 188 / 209 |

- Before, at the lecture's two prose places: 8 of 40 hits compared (11 with only spans recorded).
- The 18 the lecture does not compare: its verification run recorded more pictures than the run
  without it (62 against 43) and missed more on `Meanings` (88 against 62). Traced and fixed in
  §19.19: verification now compares all of them.
- The verification store reached 312 MB, of the 512 MB it may take.
- The seven fixtures in verification mode (13 runs): exit 0, 0 PDF and 0 verification differences,
  110 span replays compared. None has a kept box: no fixture uses pgfplots.
- A random-edit sweep in verification mode (`soundness.py`, replace, insert and delete, 30 trials)
  on a five-frame beamer document with four pgfplots axes, one of them `\input` from a file, and
  overlays: 60 compiles, all equal to scratch runs. The host compared 74 picture replays and
  19 112 replays of registered calls, with no difference.

**The address gap's cost** (§19.6's hook in `free_node`). Callgrind on M3P21's first key, typed at
its first place: `free_node` 0.021 → 0.023 G, the total 4.845 → 4.855 G. The rest of the difference
is in the restore (`Delta::apply_needed`, `memcpy`), which the change does not touch.

**Peak RSS with the axis edits**: 433 MB on against 246 MB with spans off, the store being 32 MB.
The rise comes at the reverts of the edits inside the first axis: 237 → 324 → 411 MB. Traced and
bounded in §19.19.

### 19.19 What a picture's recording holds; verification's order of use (2026-12-23, branch `claude/plot-reuse`)

The two open points of §19.18, measured on the DSP lecture with the place inside the first axis
(the y label of `figs/pole_zero_freq_resp.tex`), with 10 keys there: 20 alternating edits and
reverts, without `--check`, unless a run says otherwise. Peak RSS is the host's `VmHWM` (MB).

**Where the peak is.** The same peak ships on main: `VmHWM` after each revert, in MB.

| build | 1st revert | 2nd | 3rd | 4th | 5th–10th |
|---|---|---|---|---|---|
| main before the span work (659505152) | 251 | 251 | 251 | 251 | 251 (no span offered at these edits) |
| 4bd28839b (PR #2954's head) | 364 | 364 | 431 | 431 | 432–443 |
| main b841725e7 | 370 | 370 | 428 | 428 | 428–442 |
| this branch, before (3acb55832) | 363 | 363 | 418 | 418 | 432–442 |
| spans off | 240 | | | | 240 |

- Not a leak: it levels, and the RSS after each compile does not grow (280–360 MB on, 191–204 MB
  with spans off).
- The allocator keeps part of it: with jemalloc returning freed pages at once
  (`dirty_decay_ms:0,muzzy_decay_ms:0`), the RSS after each compile is 256–267 MB, 30–100 MB lower.
  The peak barely moves (410–415 MB), so the peak itself is live memory.
- Massif (glibc build, 2 keys): the live heap peaks at 203 MB on, about 90 MB with spans off.
- DHAT (same run): the heap peaks at 264 MB live, of which 170 MB is one recording's log being
  made: 100.7 MB of operation slots (a `Vec<Op>` of capacity 2^21) and 73 MB of the lists its
  assignments made (`bm_val`, 0.64·10^6 blocks).
- That recording is a picture whose global box ends up refused (`GlobalBoxHole`, found when the box
  is taken by value at the span's end). Its log had reached 1.8·10^6 operations; another refused
  so had reached 0.8·10^6. The logs that compress to entries reach 0.5·10^6 operations (40 MB), and
  their entries hold 2 MB.
- At commit, beside the log: the read-set locations, one per assignment before they were sorted
  down (22 MB at massif's peak), and the compression's copies (17 MB).
- Not the cause: checkpoints or pages kept because of spans (their sites are the same in both
  modes), and copies made while serializing (under 1 MB).

**The fix** (three commits):
- A recording's log is bounded as it is made: past `MAX_LOG_BYTES` (64 MB), the room of its operations
  and the lists they made, the recording was given up (`Log`); since §31 the log is shortened first. The
  log grows by doubling up to that room, not past it.
- At commit, the read-set locations are sorted down as they go, and are counted in the entry's
  bytes, which they were not. The compressed log and a call's kept log are kept without the spare
  room their making left.
- The cost in replays, on the 20 edits: 233 picture replays, against 241 before. All 8 come from
  counting the read-set locations: a full store evicts a little more. The bound itself moves none.

| | span replays | peak RSS on (MB) |
|---|---|---|
| before | 241 | 442 |
| the bound at 64 MB (shipped) | 233 | 327 |
| the bound at 48 MB | 233 | 321 |
| the bound at 32 MB | 200 | 301 |

- At 32 MB the logs of the larger axes (0.3–0.5·10^6 operations) are given up as well: on the six
  places of §19.18, 87 of the 239 replays are lost, for a peak of 302 MB.
- The aim of 250–280 MB is not reached without losing those replays. What is left is the logs that
  do compress to entries (up to 40 MB, live until the compression ends), the compression's copies,
  and a store that is full, where spans off keeps 4 MB.
- Reaching it without the loss would need a log that does not grow with the picture: compressing
  each inner group as it ends. That changes what the compression sees (its positions and its
  `touched` sets) and was not attempted.

**Verification's order of use.** In the host an admitted entry is re-recorded and compared, never
replayed: the full verifier, whose replay counted as a use, runs on the command line only. So the
entry's last use stayed where it was, and the store's LRU order went another way than without
verification. A full store then evicted other entries, and other variants were found. An admitted
entry is now marked used at admission, as a replay marks it. On the six places, the counters of
the two runs are now equal: 341 offers, 41 recorded, 58 `Meanings` misses, 37 `NotRecorded`,
7 `Doomed`.

**The runs after** (jemalloc host, `--check`):

| | hits (on) | compared (verify) | with a kept box | PDF differences | verify differences | peak RSS on / verify (MB) |
|---|---|---|---|---|---|---|
| DSP lecture 3, six places | 239 | 239 | 42 | 0 | 0 | 321 / 726 |
| M3P17 | 61 | 61 | 0 | 0 | 0 | 149 / 173 |
| M3P21 | 26 | 26 | 0 | 0 | 0 | 187 / 211 |

The 20 edits in the first axis: peak 327 MB, level from the fifth revert. The RSS after each compile
stays in 229–273 MB from the first revert on.

Tests:
- `a_picture_whose_log_outgrows_the_bound_is_given_up_as_it_is_made`: twenty thousand
  1000-token `\edef`s in a group, and a small picture beside it.
- `verification_in_the_host_keeps_the_variants_a_run_without_it_keeps`: 1024 variants of a macro,
  the first used again, then one more made.

Each fails without its change. The read-set and spare-room change has no such test: it changes
what memory is held, not what is kept or replayed.

### 19.20 Where the resident engine's memory goes; three cuts (2026-12-23, branch `claude/engine-memory`)

Measured on three documents in the socket host (jemalloc, release), driven as in §19.19:
- the DSP lecture with the place in the first axis (10 keys, 20 edits), and its six places (2 keys
  each);
- the DSP lecture with spans off (`FLASHTEX_BOXMEMO_SPANS=`), 10 keys;
- an article-like set of notes (`gant17`, M3P17, 51 pages, 3 keys at 2 places);
- a long book (`ra`, a real-analysis text, 139 pages, 3 keys at 2 places).

"Settled" is the RSS after the host's idle trim (`trim_caches`, then the allocator's purge) at the
end of the edits.

**Where it goes.** Attributed with a counting allocator by owner (a measurement build, not kept),
plus the host's own counters for the mappings; that build's RSS is about 10 MB above a plain one's.
In MB, after the edits:

| owner | DSP settled | DSP heap at its peak | gant17 settled | ra settled |
|---|---|---|---|---|
| binary and libraries (file-backed) | 16.0 | | 16.0 | 16.0 |
| TeX's arrays (word space, resident) | 32.7 | | 23.8 | 23.3 |
| undo-log slab (resident; chunks in use) | 14.6 (5.7) | | 7.7 | 9.4 |
| sealed undo logs (own mappings) | 26.1 | 36.4 (both rows) | 9.2 | 12.8 |
| undo logs, small (heap) | 1.5 | | 1.6 | 3.4 |
| prepared restore | 11.5 | 5.8 | 2.6 | 6.3 |
| branch, records, copy-on-write | 0.8 | 0.7 | 5.3 | 3.8 |
| convergence test (old chunks kept) | 0 | 12.2 | 0 | 0 |
| BOX-MEMO recording and store | 31.0 | 71.4 | 10.6 | 12.2 |
| BOX-MEMO commit and store | 28.5 | 57.5 | 1.1 | 2.3 |
| diagnostics (def sites, notes) | 23.2 | 23.2 | 12.7 | 8.6 |
| engine, other | 15.9 | 16.6 | 12.2 | 10.6 |
| allocator: C parts and headers | 12.0 | | 3.6 | 4.1 |
| allocator: held but free | 20.5 | | 7.3 | 7.6 |
| sum | 234.3 | 225.0 | 113.7 | 120.4 |
| RSS | 228 | (RSS peak 324) | 104 | 113 |

- The sums exceed the RSS by 6–10 MB: the attribution counts some pages twice (the counting
  allocator's tags against the allocator's own totals). Nothing large is unattributed.
- On ra the heap's peak (104.6 MB) is the convergence test's: 39.8 MB, 24 MB of it the spare room of
  the old checkpoints' kept chunks, one vector per checkpoint grown by doubling.
- On the DSP lecture the store held 122,000 token lists of 2.8 M tokens, of only 2,848 distinct ones
  (0.4 M tokens); the logs being made, up to 0.5 M operations, were the rest of the peak.

**The three changes** (one commit each):
1. The old checkpoints' kept chunks grow by blocks of 64, each made with room for them, and outside
   verification are kept from the rewind's own buffer; that buffer goes before the next is made.
2. When the host is idle, the undo-log slab gives the system back its pages whose chunks are all free
   (`Slab::give_back`, the pages mincore finds resident). A page given back is no longer resident, so
   a second trim with nothing newly freed makes one `mincore` call per 1 MB block and no `mmap`. On
   the DSP lecture the first trim after the edits gave back 2.1 MB in 1.3 ms (0.9 MB in 0.7 ms at
   the start); the second, nothing in 0.05–0.09 ms.
3. A log's token lists and K3's names are `Rc<[i32]>`, made without spare room and shared with every
   equal one of the store (`intern_lists`, pruned with the token bodies); an operation is 40 bytes,
   not 48. The store's budget still counted each list where it is held, and so kept the same entries
   (until §28). The bound on a recording's log (§19.19) is counted as the log was kept when it was set
   (`WholeLog`: 48-byte slots, lists as vectors grown by `push`), so the same recordings are given
   up at the same operation; on the DSP lecture every counter of the stats is the base's.

**Measured** (peak = `VmHWM` over the run / settled, MB; one run each, the DSP axis three runs at the
last):

| build | DSP axis | DSP six places | DSP spans off | gant17 | ra |
|---|---|---|---|---|---|
| main 4fd1c2591 | 315 / 217 | 313 / 217 | 239 / 165 | 144 / 105 | 171 / 111 |
| 1. old chunks in blocks | 310 / 217 | 301 / 217 | 224 / 165 | 141 / 105 | 156 / 110 |
| 2. slab given back | 310 / 215 | 302 / 215 | 224 / 163 | 147 / 102 | 159 / 107 |
| 3. lists held once | 273–275 / 194 | 271 / 193 | 222 / 161 | 146 / 101 | 159 / 105 |

- Peaks of runs that keep and replay the same move by about ±4 MB between runs (gant17: 140–147).
- The store's bytes and entries are the same in every build, on every document.
- The slab's share is 2–3 MB, not the 9 MB of free chunks: a page goes back only when all four of
  its chunks are free.

Instructions (callgrind, main against the three; "k0" is the first key at a new place, "k1" the
next):

| document | p0 k0 typed | p0 k0 revert | p0 k1 typed | p0 k1 revert | p1 k0 typed | p1 k1 typed |
|---|---|---|---|---|---|---|
| DSP axis | −0.70% | −0.08% | −0.14% | −0.18% | | |
| gant17 | −0.87% | −1.81% | −0.72% | +0.47% | −0.84% | +0.41% |
| ra | +0.39% | +0.10% | −2.68% | −0.11% | −0.34% | +0.02% |

The other reverts (gant17's p1: −1.69%, +0.01%; ra's p1: +0.57%, −0.50%) are in the same range. The
largest moves in either direction are the idle preparation's share (`apply_needed`,
`prepare_go_on`), which moves with timing between runs of one build.

**Correctness.** `--check` (every compile against a scratch one) on the DSP axis, its six places,
gant17 and ra: 0 PDF differences. Verification (`FLASHTEX_BOXMEMO=verify`, `--check`) on the same
four: 0 verification differences in 6,433, 14,371, 488 and 782 entries verified.

**Tried and dropped.**
- A span's log taken group by group as it is made: a group the compression folds is one net
  operation when it ends, and the commit's other reads of the whole log (save-stack words, read-set
  locations, shared font glue, box dimensions) are kept as it is made. Over the three cuts it gained
  about 6 MB on the DSP lecture, peak and settled (DSP axis 263–269 / 188 against 273–275 / 194; six
  places 268 / 188 against 271 / 193; nothing on the others), near the runs' own spread, for about
  850 changed lines in the log every replay is made from. Left out for that. (A first version counted
  `MAX_LOG_BYTES` on the log taken: a pgfplots axis given up at the bound ran to its end and was
  refused there, `GlobalBoxHole`, for 15 span replays instead of 42 and 8% more instructions on a
  revert.)
- Filtering the convergence test's word list in place, and making the state diff's words with their
  count: with and without them, the heap's peak and the test's own peak were the same to 0.1 MB.
- Packing the diagnostics' def sites: 12.5% of their table, not worth the change.
- Forgetting stale def sites: changes what a later error message names.

Tests:
- `kept_old_chunks_hold_no_more_than_a_block_besides`
- `the_slabs_free_pages_are_given_back`
- `the_stores_lists_are_held_once`
- `a_log_is_given_up_where_it_was_with_vectors`

### 19.21 The first key at a picture: what it costs, and three changes (2026-12-24)

A first key at a new place records the pictures it re-typesets (§19.14, and the tail's, §19.17): on
§19.17's M3P21 it took 4.86 G instructions against 3.28 spans off (1.48×). Measured in the socket
host (release, callgrind, driven as in §19.19), two places of two keys each, spans on and off
(`FLASHTEX_BOXMEMO_SPANS=`), on four documents:
- the DSP lecture (beamer, pgfplots), at two places in its text;
- M3P21 (article, TikZ and tikz-cd), two places;
- a scratch article of 16 TikZ pictures (`tikz4n`, 282 lines), two places;
- the real-analysis book (`ra`, §19.20), no pictures: the control.

**Where the first key's extra goes** (spans on less spans off, first key at the first place, the
code before these changes; G instructions and share of the extra):

| cause | DSP | M3P21 | tikz4n |
|---|---|---|---|
| first key, off → on | 9.75 → 14.38 | 3.28 → 4.86 | 6.46 → 10.40 |
| the hook at every token read (`flashtex_bm_next`, inclusive) | 1.83 | 0.69 | 1.58 |
| tokens throughput.ch reads in place, read by `get_next` during a recording | ≈0.55 | ≈0.22 | ≈0.94 |
| (the two above) | 52% | 57% | 64% |
| the commit (`bm_finish`) | 0.81 (18%) | 0.34 (21%) | 0.73 (18%) |
| – of which `compress_groups_with` | 0.47 | 0.23 | 0.53 |
| – of which sorting the read set's locations | 0.17 | 0.06 | 0.13 |
| assignments (`flashtex_bm_def`) | 0.72 (16%) | 0.22 (14%) | 0.49 (13%) |
| – of which copying macro lists (`bm_val`, a vector grown token by token) | 0.45 | 0.12 | 0.26 |
| – of which registers already known (`bm_note_reg`, SipHash and a search of the key) | 0.18 | 0.05 | 0.11 |
| meanings read (`bm_note_cs_seen`, K3) | 0.33 | 0.10 | 0.20 |
| names looked up (`flashtex_bm_id`) | 0.26 | 0.07 | 0.12 |
| box fragments, commands, expansions, the rest | ≈0.3 | ≈0.1 | ≈0 |

- On M3P21 the hook ran 14.7 M times at the first key; 8.1 M were characters and 5.1 M control
  sequences whose meaning the key already held, so 90% changed nothing; 46 instructions each, out
  of line, through a thread-local `RefCell`.
- §19.18's belief that `pass_text`'s and `macro_call`'s extra is the registered calls run for real
  inside the pictures is not borne out: both are called as often spans on as off (within 1%). Their
  extra is their own: the tokens throughput.ch reads in place go through `get_next` and the hook
  during a recording (the table's second row).

**The changes** (each keeps every recorded entry, every give-up point and every counter of the
stats: on all four documents, on and off, every compile's counters and the store's entries and
bytes are the base's):
1. The hook's test in place. Its state (`Fast`) is the engine's (`Globals::host`, outside the
   word space, which no restore or state diff touches), and `flashtex_bm_next` is inlined: a
   token from a token list at the body's level or above that is a character, or a control sequence
   that is not a mark and whose meaning the key holds, returns there; every other token takes the
   out-of-line `bm_next_slow`, the old body.
2. The bookkeeping at its cost: a macro's list counted, then made in one allocation (`bm_list`,
   which gives up where `bm_tokens` does); a name `id_lookup` found noted by its location (the
   name that leads to p is text(p)'s), copied only the first time; the registers written globally
   and those the key holds as sets of one word each (`RegId::key`); the read set's locations a
   list sorted once, or past 4,096 a bit set of eqtb's locations read in order (`LocSet`).
3. During a recording, throughput.ch's loops read a delimited argument [5], a group [6] and a
   definition's body [7] in place again, giving `get_next` every token `flashtex_bm_quiet` does
   not pass: it passes exactly those `flashtex_bm_next` would let go with nothing to do. [5] and
   [7] run a copy of their loop during a recording (a module of changes/boxmemo.ch), so that the
   loop outside one is the one it was; [6]'s test is written so that outside a recording it is
   the old one.

First key, G instructions (the idle restore preparation, the allocator and memset/memcpy left out:
they move with timing between runs of one build):

| | DSP p0 | DSP p1 | M3P21 p0 | M3P21 p1 | tikz4n p0 | ra p0 |
|---|---|---|---|---|---|---|
| base | 13.74 | 8.42 | 4.56 | 3.50 | 10.03 | 0.98 |
| 1. hook in place | 12.49 (−9.1%) | 7.75 | 4.03 (−11.8%) | 3.07 | 8.56 (−14.7%) | 0.97 |
| 2. bookkeeping | 11.91 (−13.3%) | 7.41 | 3.83 (−16.2%) | 2.92 | 8.04 (−19.9%) | 0.97 |
| 3. in-place loops | 11.60 (−15.6%) | 7.23 (−14.2%) | 3.72 (−18.5%) | 2.82 (−19.3%) | 7.84 (−21.8%) | 0.96 (−2.8%) |

In whole instructions, spans on against off: DSP 14.38 → 12.01 (off 9.75 → 9.71), 1.48× → 1.24×;
M3P21 4.86 → 3.94 (off 3.28 → 3.18), 1.48× → 1.24×; tikz4n 10.40 → 8.04 (off 6.46 → 5.91),
1.61× → 1.36×. The revert after the first key: DSP 6.50 → 5.65 (−13%).

**Later keys and reverts** (the same accounting; every compile after the first key at a place):
largest change +0.36% (M3P21 spans on, the first revert), the others +0.06% to +0.30% (DSP
+0.06–0.08%, tikz4n +0.10–0.13%, ra +0.15–0.20%, on and off); tikz4n spans off −3.9%, its
registered calls recording less. What remains is `macro_call`'s and `scan_toks`' one more test per
call and [6]'s per token (ra: +5.9 M of 713 M in `macro_call`). In whole instructions later keys
move by −5% to +4% between runs of any one build, all of it in the idle preparation's
`apply_needed`, the allocator, memset and memcpy.

**Memory** (`VmHWM` / settled after the idle trim, MB; one run each, the DSP lecture's two places
twice; "DSP axis" is 10 keys in a pgfplots axis's options):

| | DSP axis | DSP | M3P21 | tikz4n | ra |
|---|---|---|---|---|---|
| base | 231 / 167 | 205–209 / 163–164 | 164 / 116 | 94 / 70 | 160 / 105 |
| these changes | 231 / 167 | 207–208 / 163–164 | 164 / 116 | 92 / 69 | 158 / 105 |

The store's entries and bytes are the base's on every document.

**Correctness.** `--check` (every compile against a scratch one) on the DSP lecture, M3P21,
tikz4n and ra, two places of two keys: 0 PDF differences. Verification (`FLASHTEX_BOXMEMO=verify`,
`VERIFY_FAIL=1`, `--check`) on the same four: 0 PDF, 0 verification and 0 whole-state differences,
in 4,477, 188, 75 and 532 entries verified (40, 26, 54 and 0 of them spans).

**Tried and dropped.**
- Skipped conditional text [4] read in place during a recording, as [5]–[7]: 1–2% more off a first
  key (tikz4n 2.3%), but `pass_text`'s test, per token, cost 0.3–0.6% on every later key of every
  document, ra's included, even with the in-place block as a module written twice so that the code
  outside a recording was the old one's (the compiler keeps less of the loop in registers). With a
  test per token in [5] and [7] instead of a copy of the loop, later keys cost +0.6–0.9%.
  Tried again on 2026-12-24 without a test in the loop: `pass_text` called a function of its own
  before its `get_next`, during a recording only, that read ahead in place while the key held what
  it met. Less noise, spans on: the first key −0.65% (DSP) and −1.0% (M3P21), every later key and
  revert +0.05–0.16% (M3P21 spans off: +0.1–0.2%). Later keys are nearly all of typing, so it was
  dropped too.
- The read set as a bit set at every commit: ra's registered calls, many and small, paid 18.6 M a
  revert for clearing and reading it (+0.2%); hence the list below 4,096.
- A unit test of the hook's predicate alone: it would restate the code; the integration test below
  fails, through the verifier, when the predicate ignores what the key holds.

**Candidates** (each under about 3% of a first key, or a large rewrite of the log):
- `compress_groups_with`: 0.46 G of DSP's remaining 2.30 G extra (20%, 3.8% of the first key),
  0.22 of M3P21's 0.75, 0.52 of tikz4n's 2.14: the touched sets and per-group maps of `net_of`.
  Making it cheaper means compressing as the log is made, the rewrite §19.20 dropped. (Halved
  without it: §19.22.)
- What remains per token: the slow hook (0.35 G on DSP, K3's meanings 0.21 G of it). (Skipped
  text through `get_next`, `pass_text` +0.30 G, was tried twice: see above.)
- The registered calls' K3 meanings (`bm_meaning`'s vectors grown by push): about 1%.

Tests:
- `spans_read_in_place_only_what_their_key_holds`
- `the_read_set_locations_are_the_list_sorted_down_as_before`
- `a_registers_key_names_it_alone`
- `a_list_made_at_its_size_holds_what_bm_tokens_reads`

### 19.22 A span's log compressed without a set per group (2026-12-24)

`net_of` made two things for each group of a log: the set of every location the group assigned
(taken over by the group around it), and a map of what each holds now. Both are only ever asked
about a location that some value from the state reads: a `\let`'s source, or a glue's. Those are
few, and known from one pass over the log. So now:
- each such location's reads and assignments are listed by position once for the log, and "did this
  group assign it before here?" is a binary search in that list;
- the map of what a location holds is kept only for a `\let`'s sources;
- a local assignment to any other location, most of a picture's log, is passed over with one test;
- which box registers a group assigns is asked the same way (it was a scan of the whole group for
  each `BoxDim`).

The log it gave was the same operation for operation, by §19.15's comparison with the older function on
20,000 random logs, sparse and not. (§31 changed the rule since, and has its own test.)

`compress_groups_with` on the DSP lecture's first key: 0.47 → 0.24 G instructions. First key at
the first place, spans on, driven and counted as in §19.21 (less the noise named there):

| | DSP | M3P21 | tikz4n | ra |
|---|---|---|---|---|
| before | 11.60 | 3.72 | 7.84 | 0.96 |
| after | 11.37 (−1.9%) | 3.60 (−3.2%) | 7.53 (−4.0%) | 0.95 (−0.1%) |

At the second place DSP's first key costs 1.6% less and M3P21's 3.5%; DSP's first revert 1.5%.
Every other compile moves by at most 0.1%, except tikz4n's, of 0.25 G each: −0.8% to +0.8%.

### 19.23 Calls at a cell's start: `\ignorespaces`' look-ahead offers them (2026-12-26)

An array or tabular cell's u-template ends in `\ignorespaces` (LaTeX's `l`, `c` and `r` columns
put it before the cell's `#`), and `\ignorespaces` reads on with its own `get_x_token` loop until a token that is not a
space (tex.web §1045, §406). A picture or a registered macro at the cell's start was expanded by that
loop, not by `big_switch`'s `get_x_token`, so it was never offered (`bm_at_switch` false). LaTeX's
`\begin` is `\protected`, which does not stop `get_x_token`. A table of tikz pictures (the tikz
paper's figures put `\begin{tikzpicture}` in `tabular` cells) was typeset in full at every key.

The loop now runs with `bm_at_switch` set and `bm_in_ign` on (changes/boxmemo.ch), unless a
recording is already in progress: a body that runs `\ignorespaces` before its last command (an
`\else..\fi` still to come) is popped by that look-ahead, which then reads past the call, and must
be abandoned there (`Level`), not ended without the `\ignorespaces` (review; test
`a_call_whose_own_ignorespaces_reads_past_it_is_not_cut_short`). There two things
differ from `big_switch`, so such a call is keyed apart (`Context::ign`):

- the body's spaces before its first command are skipped, not run;
- the body's first command ends the loop, and the rest of the body runs in `main_control`; a body
  that runs no command leaves the loop reading on past the call.

A recording notes whether its normal path ran a command (`Entry::commanded`, set at
`flashtex_bm_command`). A replay of such a call sets `bm_ign_stop`, and the loop stops at its next
test whatever the token is, as `main_control` would have taken the token after the body. A call that
ran no command leaves the loop going. After the stop the rest of that `get_x_token` is
`big_switch`'s, so further offers there are not `ign`. The full verifier replays at the normal path's
end, after restoring the admission point, which was inside the loop: `Scratch` carries both flags
from the normal path, where the run goes on.

Offering pictures in cells also offered the big outer pictures of the tikz paper's figures, whose
recordings were abandoned: they write to the log (a stray `;` in `\nullfont`, `Output`; kept since §32)
or their log outgrows `MAX_LOG_BYTES` (`Log`; shortened since §31), after 360,000 to 830,000 operations. The doomed entry such an
abandon leaves did not stop them being recorded at every keystroke, because its key (everything read
up to the refusal) did not hold again. The place's `Fruit` now notes what an abandoned recording read
(`Fruit::abandoned`: K1, the context and F's next lines, the value §19.15 compares), and an offer
there that reads the same is not recorded. An edit inside the picture changes what it reads, and it is
recorded again. This decides only whether to record; the normal path runs either way. Test
`a_span_abandoned_at_its_place_is_not_recorded_again`.

Tests: `calls_after_ignorespaces_replay_there` (a registered macro whose body starts with a space,
with and without a command after it, and a picture, after `\ignorespaces` and at `big_switch`).

### 19.24 The store's budget: 64 MB (2026-12-26)

§19.10's arguments and §19.23's cells together make the tikz paper's tables of trees (pictures drawn
by a macro of the document, `\begin{tikzpicture}..#5..\end{tikzpicture}`, one per cell) recordable.
On its middle page (19-20) a keystroke then recorded 93 to 127 pictures, 34-49 MB of entries, every
time, and replayed none: the store's 32 MB budget evicted the oldest entries (least recently used)
before the next keystroke reached them. The page cost 1,243 M instructions to the edited page
against main's 128 M (72.7 against 9.3 ms). Neither change alone shows it, since each alone leaves
those pictures unrecorded.

`MAX_BYTES` is now 64 MB. `MAX_SPAN_BYTES` (8 MB), `MAX_LOG_BYTES` (64 MB) and `MAX_VERIFY_BYTES`
(512 MB) keep their values: they were derived from the old budget, and the measurements behind them
(§19.5, §19.18) still hold. On the Mac (release, 8 keys, instructions to the edited page and p50):

| tikz-paper | main | 32 MB store | 64 MB store | 128 MB store |
|---|---:|---:|---:|---:|
| middle | 128 M, 9.3 ms | 1,243 M, 72.7 ms | 129 M, 12.6 ms | 132 M, 10.6 ms |
| end | 2,044 M, 100 ms | 248 M, 24.9 ms | 250 M, 20.0 ms | 249 M, 20.0 ms |
| all of a key (with its later passes) at the middle | 41.0 G | 55.3 G | 7.3 G | 7.3 G |

Peak RSS was 933 MB on main and 940 MB with 64 MB (pgfplots-paper 407 MB and 412 MB with 128 MB):
these documents' stores stay under 64 MB. A document whose store fills can now hold up to 32 MB more
than before. 128 MB gained nothing more here.

## 20. Review 2026-11-01: four state reads no key held (lane REVIEW-BOXMEMO)

An adversarial pass over the state a recorded call can read found four reads that §3's key did not
hold: BOX-MEMO on gave another log or page than off.

What holds each now (landed 2026-12-12, lane t-bma; only item 2 is this review's code):

1. **Which font a number holds.** K5's version named the changes to the fonts' parameters, not the
   fonts. A font is known by its number (`cur_font`, a font identifier's `set_font`, a char node),
   and after a restore that loads fonts in another order, or in another document that the host
   serves from the same format, the same number is another font under the same version. (The host
   keeps one store for every document on its engine thread, and `format_version` gives every load
   of a format the same first version.) #2272 names the font by an exact key (`bm_font_key`; K5
   above). Test: `tests/host_incremental.rs`
   `a_replay_in_another_document_names_its_fonts_by_what_they_are`.
2. **The job name.** `\jobname` was allowed as a run's constant, unkeyed. In the host the store is
   shared by documents of other names. Now it is keyed when a recording expands it (`Entry::job`).
   Test: `a_replay_in_another_document_keys_the_job_name`.
3. **A font identifier's name.** `\string` of `\the\font` prints `font_id_text(f)`. `\font` of a
   font already loaded loads nothing and renames it there, writing `font_id_text` and
   `eqtb[font_id_base+f]` itself, not through `eq_define`. The name moves the fonts' version (#2518),
   and a recording that runs `\font`, `\letterspacefont` or `\pdfcopyfont` is abandoned (#2188).
   Test: `tests/boxmemo.rs` `a_font_identifiers_name_is_part_of_the_key`.
4. **e-TeX's discarded items.** `\pagediscards` and `\splitdiscards` move `disc_ptr[c]` into the
   current list and forget it. §4.2's end check saw them change, but a call recorded while there
   were none read their absence unkeyed. After a `\vsplit` saved a glue, it replayed an empty box
   and left the glue saved. A call that takes them is never recorded (#2311).

**Checked and held.** Each item below is held, or refused, by the code named:
- `eqtb`'s regions 3 to 6: K2, and KR for the registers.
- The meanings read: K3 and `Meaning::Name`. Box registers: K7, `kb`, `kc` and the holes; the group
  hole is #1927's and #2014's fix. Sparse registers: KR.
- `\fontdimen`, `\hyphenchar` and the font codes: K5. Hyphenation exceptions: their version.
- The free lists, `rover` and the `cur_*` scratch: §7's scratch list, or written before they are read.
- The input stack: `Level` and `File`. `\endlinechar` and `\everyeof` act only on file levels.
- `interaction` (K6), the error counts and `\deadcycles` (§4.2's frame); `\interactionmode` refused.
- The marks: `\topmark` and its kind refused, and `cur_mark` and the sparse marks in the frame.
- The page builder, `insert_penalties` and `output_active`: the frame and §4.1.
- `\lastskip` and kin: of the call's own lists only.
- The protrusion and expansion scalars: #1927's scratch.
- Refused: `\pdflastxpos` and kin, `\pdfrandomseed`, the random and time primitives, `\badness`.
  `\inputlineno` is keyed by `line`.
- Refused too: `\input` and `\endinput`, every PDF object but a link, `\message`, and an `\openout`
  whatsit in a fragment (`WhatsitKind`); and in a macro's own recording `\openin`, `\read`, `\ifeof`,
  `\scantokens` and `\immediate` (a span's: §34, §35).
- The string pool and the hash: §4.2's counters and `NewCs`.

**A name a recording prints (#2102).** A control sequence's name (`text(p)`) was held only for the
names a `\csname` looks up (§11.6). A call that prints a token of its body or its arguments
(`\string`, `\meaning`, `\detokenize`) reads the name at that token's location, and after a restore
that enters names in another order a location in the hash's overflow (`hash_used`'s descent) can
hold another name with the same meaning: `\qqXa` and `\qqaO` hash alike (1629 with `hash_prime`
8501). Now `print_cs` and `sprint_cs` report the names a recording prints
(`flashtex_bm_print_cs`), and their characters join the key, compared in place (`Entry::names`).
The format's names, the frozen primitives' and the call's own new names are left out; a font
identifier's name is always kept. Test: `tests/host_incremental.rs`
`a_replay_keys_the_names_it_prints`.

## 21. Revision 11: main memory near its end (#2309's ruling, lane DRAFTS-BM1, 2026-11-15)

§3's "Room in main memory" keeps a later overflow of a run that replayed (piece 2). #2502's piece 1,
a bound on each call's own main memory, is not built: its counts sat on every allocation, and this
section's end check covers a call smaller than an eighth of main memory. Piece 2 does not catch a document that
pdfTeX stops on with `main memory size` while a run with replays fits: a replay does not grow
`lo_mem_max` or lower `hi_mem_min` as the call's normal path does, so the replaying run uses less
of main memory and nothing overflows. The Commander's ruling on #2309 (2026-11-15) rejected
replaying the allocator's trace (option (b)) for now and added a third piece and a documented
residual.

**Piece 3, the near-limit fallback.** A run that replayed anything (as for piece 2: BOX-MEMO and D9
replays since the last run from the format, a state opened from S₀ or S₁ counting as one) and that
ends within an eighth of main memory's end is treated as one that ran out: it is made again from
the format with replays and recordings off, by piece 2's path, and that run is shipped.
- "Within an eighth": `hi_mem_min - lo_mem_max < mem_max/8` when the run ends
  (`Globals::flashtex_cap_run_end`, `src/capacity.rs`). That room only shrinks during a run:
  `get_avail` lowers `hi_mem_min` (tex.web §120), `get_node` raises `lo_mem_max` (§125), and
  nothing else writes them after `undump`. Its value at the end is therefore the run's peak use,
  `mem_max - (hi_mem_min - lo_mem_max)`, with nothing counted on the allocator's path.
- Where: the command-line engine checks in `system::exit_process`, the way out of a run's end, of
  `jump_out` and of `-halt-on-error` (not of the few that exit at once, a broken image say), and
  starts over as for piece 2; a resident engine checks
  in `catch_exit` after `run_to_end`/`resume_to_end` (not for a run its host paused), and the host
  runs the document again (`capacity::take_rerun`).
- Which piece fired is visible: piece 2's rerun (a run that ends with at most two words of room,
  `capacity::FULL_ROOM`) says "main memory ran out after replayed calls", piece 3's "main memory nearly ran out (less than an eighth left) after replayed calls"
  (`capacity::RAN_OUT`, `NEARLY_RAN_OUT`), on standard error for the command-line engine, in the
  report's `cold_reason` for `incr`, and in `host`'s report mode (`cold-after-memory`,
  `cold-after-memory-near`). The tests assert the reason, so a near-limit test cannot pass on
  piece 2 by accident (REVIEW-6 on #2502).
- A compile that converges (the Commander's ruling on #2502's item 4). The host stops the new run
  at the convergence point and keeps the old run's later states, whose `lo_mem_max` and
  `hi_mem_min` are the old run's: the structural comparison does not require them to be equal
  (`iso::scalar_covered` counts them as the allocator's bookkeeping). The run that finishes the pass
  from the old run's last checkpoint therefore ends with the old run's room, though the new run may
  have taken more of main memory by the convergence point. Each checkpoint now keeps its room and
  the run's *debt*, the words less room its history had than its allocator shows
  (`Globals::checkpoint`, `capacity::mem_debt`). A convergence adds the old run's room less the new
  run's at the convergence point to the debt of the old run's checkpoints from there on (`crate::incr`),
  a restore sets the run's debt to its checkpoint's, and the end check counts it
  (`hi_mem_min - lo_mem_max - debt < mem_max/8`). So a converged pass that replayed and came within
  an eighth of main memory's end is made again without replays, as one that did not converge is,
  and so is every later pass of the compile. A checkpoint read from S₀'s or S₁'s file has no room on
  record; a convergence with one of those adds nothing (the estimate a run from the format avoids).
- A converged pass with no replay behind it (#2566, lane D9-MEM, 2026-12-26). The debt is kept for
  every converged pass, but the rerun was asked only for runs that replayed; the old run's later
  pages still ran with the room the previous document left them, more than the edited one leaves,
  and pdfTeX could stop in them. A run that comes within an eighth with a debt above 0 now asks for
  the rerun too, replays or not (`capacity::take_rerun`, reason "main memory nearly ran out (less
  than an eighth left) in a converged compile"). `tests/incremental.rs`
  `a_converged_pass_that_ends_near_main_memorys_end_is_compiled_again` is the converged case below
  with BOX-MEMO and D9 off; without the change the edit's compile ships the old run's pages.
  Any pass of the compile can ask, not only the first that came near
  (`a_later_pass_that_converges_past_main_memorys_end_is_compiled_again`: the second pass takes the
  words a later page needs, and pdfTeX stops there). The second compile does not ask for a third:
  the passes of a document whose `.aux` alternates converge with a debt there too, and its result is
  shipped (`tests/host_incremental.rs`
  `passes_that_alternate_near_main_memorys_end_stop_in_the_host`). In a document
  that stays near the limit, each edit whose passes converge with a debt costs a compile from the
  format.
- Replays stay off until a compile ends below 7/8 of main memory (as after piece 2's overflow), so a
  document that stays near the limit is compiled once per edit, without replays, not twice.
- Cost: one extra compile from the format, once, for a document that uses more than 7/8 of main
  memory (4,375,000 of 5,000,000 words) after replays; one comparison per run otherwise.

**Tests.** `tests/boxmemo.rs` `a_run_that_replayed_and_ends_near_main_memorys_end_is_made_again`:
#2309's `memdrift` probe (`common::memory_drift_case_to`) stopped at step 480. With BOX-MEMO off it
stops at step 475 with `! TeX capacity exceeded, sorry [main memory size=5000000]`, exit 1; with the
fourth call replayed and without piece 3 it said `[survived]` and exited 0 (it would have run out at
487). With piece 3 the log and the exit status are the normal path's. `tests/incremental.rs`
`a_run_that_replayed_and_ends_near_main_memorys_end_is_compiled_again` is the host's case: without
piece 3 the edit's compile ends with status 0 and a PDF where the scratch run stops and removes it.
`a_converged_pass_that_replayed_and_ends_near_main_memorys_end_is_compiled_again` is the converged
case: the edit adds a box of about 660,000 words dropped again, so its two passes converge with a previous
run that ended with about 1,000,000 words of room; without the debt neither pass is checked against
the new run's room. `tests/intrinsics.rs`
`a_run_that_replayed_and_ends_near_main_memorys_end_is_made_again` is the command-line case with D9
on (REVIEW-6's item 2).

**Known divergences (accepted by the ruling).**
- A document that pdfTeX overflows only through a drift larger than an eighth of main memory
  (625,000 words), while the replaying run stays below 7/8, compiles here and not in pdfTeX. The
  drift seen so far is a few calls' worth (the probe: 12 steps of 10,002 words). Option (b), to
  measure and perhaps build later: [#2532](https://github.com/flash-tex/flashtex/issues/2532).
- Pieces 2 and 3 do not undo all of the first attempt's files. A PDF or DVI the first attempt wrote
  that the rerun never opens (it stops before its first shipout, say) stays as the first attempt
  left it (in a host, any output file); pdfTeX leaves it as it was before the compile. The command-line engine's first attempt
  has also printed on the terminal, and what it ran through `\write18` stays done.
- `FLASHTEX_MEM_RERUN=0` turns pieces 2 and 3 off; verify mode is not covered (it reports the
  drift).

## 22. LaTeX's maths fonts for a size (lane INF-FIRST, 2026-12-27)

`\mv@normal` and `\mv@bold` are offered. `\glb@settings` calls the maths version's macro at every
change of size in maths: it builds and looks up 33 font names (eleven families, three sizes each)
and leaves only assignments.

- **Why it repeats.** amsmath's `\text` sets its argument four times (`\mathchoice`). In the two
  small styles a formula inside it loads the maths fonts for that size, and the end of the group
  loads the outer size's again: four times a `\text`, twice that in an `align`, which typesets its
  rows once to measure them.
- **Why this macro and not its callers.** `\glb@settings` runs `\every@math@size`, where amsmath
  measures `\Mathstrutbox@`: a box, so the recording is refused (`BoxContent`). `\text@` with a formula
  in it is refused for the same reason.
- **What the key covers.** The sizes (`\tf@size`, `\sf@size`, `\ssf@size`) and every macro and name
  the call reads are in the key, so another size, maths version or font declaration is another
  entry. A call that loads a font for the first time is abandoned at `\font`, and one that would
  print (`\tracingassigns`) is abandoned as output. Under a nonzero `\globaldefs` it is not offered.
- **Measured** (*Infinite Descent*, page 273, 19 keys each, one binary with and without the names):
  182.2 M to 148.0 M instructions from the edit to the edited page.

Test: `tests/host_incremental.rs` `remembered_maths_fonts_are_the_ones_in_force`.

## 23. A remembered call replayed inside a recording (lane INF-PAGE, 2026-12-27)

No call used to be offered while another was being recorded, so recording a call drew every
picture and frame inside it again. Now a call whose key holds is replayed there (`bm_nest`); one that
misses runs as before and is not recorded.

- **What the recording is told.** Everything the inner entry's key holds is noted as read by the
  recording, unless the recording made it: meanings and names, registers, absent names, box registers,
  printed names, `\inputlineno`, the job name, the group, waiting contributions, forms and images, and
  the lines a span read of the recording's own file. The inner entry's stack and pool room is added to
  the depth the call is at.
- **What it does** goes through the same `eq_define`, `unsave` and list code as any command, with the
  recording's observers on. The value of an assignment is taken from the inner operation
  (`Fast::nest_val`), not worked out again from the state.
- **Refused:** an inner entry that copied a box made elsewhere or changed its dimensions, a picture
  that begins a paragraph on the main vertical list (except inside a block), and a counter that would
  have to be moved.
- **Verification.** An entry with replays in it (`Entry::nested`) holds their compressed operations,
  so its log is not compared operation by operation. What it leaves is: the output nodes, the span's
  end, and on the command line the whole engine state. Nothing is replayed inside a verification.

Test: `tests/boxmemo.rs` `blocks_replay_the_calls_in_them_while_they_are_recorded`.

## 24. Blocks: whole environments between paragraphs (lane INF-PAGE, 2026-12-27)

After an edit in a paragraph, the rest of its page is typeset again although nothing in it changed.
Most of that rest is environments: definitions, examples, proofs, lists. `*` in
`FLASHTEX_BOXMEMO_SPANS` (on by default) offers each of them as a span on the main vertical list. An
environment named there explicitly (`tikzpicture`, `tikzcd`) keeps §19's rules. Leaving `*` out
switches blocks off.

**Where.** `\begin` read from a line of a file, in vertical mode at the outermost level, on a page
that already has a box, with no contribution waiting, no insertion on the page and no output routine
running. `document` is never a block.

**The key** is a span's (§19: the lines, the line number, every meaning, register and parameter read,
`\prevdepth`) and what a block can see of the page before its first node: `\lastskip`, `\lastkern`,
`\lastpenalty`, `\lastnodetype`, `\prevgraf`. If it read `\pagetotal` or another page dimension, all
eight are in the key, with the maximum depth the page began with (`page_max_depth`: a deep box moves
the total by what is over it). So they are if a block replayed inside it (§23) has them in its key.

`\pdfdest` looks its name up where it is read: if a page has placed a destination of that name, it
complains and leaves nothing. The key holds each name looked up and what was found (`Entry::dests`).
Nothing is shipped out during a recording, so what was found is what the call would find. A `fitr`
destination keeps its width, height and depth; every other type's place is set when it is shipped.

**The page.** The page builder runs many times while a block is read. It keeps nothing between runs
but the page's own state, so one run over the same nodes leaves the same page, if it reads the same
parameters (checked at every run) and the page does not end. A recording in which it ends is given up.
At an offer, `bm_block_quiet` adds the block's nodes to the page's present sums as tex.web §1000 to §1007
do, and refuses the entry if any legal breakpoint would end the page. A replay appends the
nodes, runs the page builder once on those it took before, and leaves the rest waiting.

**What it leaves.** Assignments, `\everypar`, flags such as `\if@endpe` and `\if@nobreak`,
`\aftergroup` tokens, labels' `\write`s, link destinations and counters are the span's operations and
nodes. `\prevdepth` and `\prevgraf` are set. What it prints, an overfull box's report included, is kept
(§32). An error, a mark, an insertion or a float means the block is not recorded.

**When it is recorded.** At the second offer with the same text (`bm_block_settled`: a hash of its lines
up to `\end{name}`, at most 512). A block being edited is therefore never recorded, and the pictures and
frames in it are remembered by themselves first. A recording given up counts against its place, not
against the environment; one given up because the page ended may be tried again (§19.15's gaps).

**SyncTeX.** `get_node` stamps a node with the current line, so a span's rebuilt nodes all had the line
of its `\begin`. `SpanEntry::lines` keeps each node's own line, for every span.

Tests: `tests/boxmemo.rs` `blocks_*`, each run with memos off, on and in the whole-state verifier.

## 25. A picture that ends its macro's body (2026-12-27)

arXiv 2406.11852v2 draws 45 pgfplots axes in a `tabularx`, each by a macro of its own:
`\newcommand{\customBarPlotFour}[9]{ .. \begin{tikzpicture} .. \end{tikzpicture}% }`. Every key on
that page took 5 to 6 s. Read from the code:

- the macro is a document's own, not one of `DEFAULT_NAMES`: its call is never offered;
- the picture inside is a span on the macro's body, a token list F (§19.10). Nothing follows it in two
  of the five macros, so `macro_call`, when `\end` has read its argument, finds F used up and ends it
  (tex.web §390, "conserve stack space"). The recording was given up there (`SpanFile`) every time.

Now `flashtex_bm_list_ended` takes what the span read of F (the tokens it had left and the arguments
they name) and the span goes on. From then on the level at F's place is the span's own (`base` is F),
and the span ends where it would read a token of the level below. The recorded tokens are all F had, so
the case that made §19.10 refuse this (F ended for another call of the same macro at its place) is told
apart by its key. Not taken, and read normally as before: a list below that is used up too, which TeX
ends in the same step; and one whose SyncTeX fields are not F's.

An entry with `ended` is replayed only where F has those tokens and no more and the level below is not
used up. The replay moves F past them and ends it (`end_token_list`), as TeX did.

**Each plot is a place of its own.** §19.15 decides by the place whether a picture that missed is
recorded, and a place on a token list was the line and the macro. So the plots one macro draws shared
three tries, and one that can never be kept (the first in a document loads a font) stopped all the
others. The place now has the arguments the rest of the macro's body names. Typing in an argument makes
a new place at every key, so that one picture is recorded at every key.

Tests (tests/boxmemo.rs): `spans_that_are_the_last_of_a_macros_body_are_replayed`,
`a_span_that_cannot_be_kept_does_not_stop_the_next_of_its_macro`.

## 26. A call's log is not kept either (2026-12-27)

A span's entry has kept only the replay's compressed operations since §19.5. A call's entry still kept
its whole log as well, though only verification reads it: 32 bytes an operation and the token lists,
some 200 kB for a frame of *Infinite Descent* (6,400 operations). There the store was full (66.6 MB)
after ten places had been edited. Now:

- a call's log is kept only in verification mode, where it counts as `verify_bytes`;
- a call's log of more than `LARGE_CALL` (20,000) operations is compressed as a span's is (§19.5), so
  that a `\global\let` of what a group defined does not keep the group whole. Shorter ones are
  compressed as before;
- `MAX_SPAN_BYTES` (8 MB) holds for every entry, and the replay's operations of a call are counted.

Test: `calls_with_a_long_log_keep_only_what_they_leave` (tests/boxmemo.rs).

## 27. The watermark (2026-12-27)

draftwatermark sets, scales and rotates its text again behind every page. On *Infinite Descent* the
whole stamp was about an eighth of the output routine at page 193 (instruction clock, 4.6 of 36 M).
`DEFAULT_NAMES` now has `DraftwatermarkStdMark`, the scaled and rotated text.

`\draftwatermark@printwm` around it is not there. It ends in LaTeX's `\put`, which begins with
`\unskip`: at the call's own level that reads the list from before the call, and a recording is
refused.

**A box moved out again.** The mark is a `\rotatebox`: it sets box 0 at the call's own level, and
`\box0` in it moves the box out, which voids the register behind `eq_define`'s back. §16 refused that
(`OuterBox`). Now such a register is left void (`Val::Gone`): the replay assigns it an empty box, which
makes the save-stack entry the normal path's assignment made, and takes the box out again.
Assigning a void box instead would make no entry where the register was void before (e-TeX's
"reassigning"). A register that holds another box than the last one assigned is still refused.

Tests (tests/boxmemo.rs): `a_watermark_behind_every_page_replays`,
`a_box_the_call_moved_out_again_leaves_its_register_void`.

## 28. What the entries share (2026-12-27)

A store smaller than what one key needs keeps nothing: each entry is dropped just before it is asked for
again (§19.24). The plots paper 2406.11852v2 is one: `tabularx` typesets its tables several times, each
time with new node names, so that one key draws some 180 pgfplots pictures, and each was 0.92 MB.

One of them, as counted: token lists 290 kB, 7,300 operations 234 kB, 7,800 meanings 125 kB, the box and
the rest 270 kB. But they are nearly the same picture. Between two passes over one plot 12 of 8,051
operations differ; of the operations of 33 plots in pieces of 64, 7 % are distinct.

So the entries share what is equal (src/boxpool.rs):

- an entry's operations and its meanings are lists of pieces of 64 (`Pieces`), and its box is one
  value; a pool holds each distinct one once;
- the token lists and the macro bodies are in such a pool already (§19.20);
- the budget counts what the pools hold, once, and an entry's own part. Until now it counted a token
  list in every entry that holds it. An operation and a meaning count what they take (40 and 32 bytes,
  not 32 and 16);
- a replay takes the list of pieces, not the operations. Where counters moved, it sets the new values in
  its own copy.

The lists of the logs only verification keeps have their own pool, so that verification keeps the
entries a run without it keeps. `MAX_SPAN_BYTES` still limits an entry by its size with nothing shared.

Tests: `equal_pieces_are_held_and_counted_once` (src/boxpool.rs), `the_stores_lists_are_held_once`
(src/boxmemo.rs).

## 29. Stretched fonts are not part of a key (2026-12-27)

With font expansion (microtype), pdfTeX makes a copy of a font the first time a line needs it stretched or
shrunk by some ratio. Each such copy changed the fonts' version (K5) and `font_ptr`, which every key held.
So a letter typed in one paragraph, whose lines now stretch otherwise, changed the key of every picture
after it: in the plots paper 2406.11852v2 four settled keys of six put back none of some 180 pictures.

A picture that breaks no line does not see those copies. So the version has two forms:

- the **whole version** (`bm_font_version`), as before;
- its **main version** (`main_version`): the same without the changes that make a stretched font
  (`flashtex_bm_font_stretched`) or link it to its font (`flashtex_bm_font_set` with -4).

Every key holds the main version. An entry also lists stretched fonts (`Entry::stretched`), each with what it
is (`bm_stretched_is`: the font it copies, the ratio, and what was copied from that font when it was made),
and is put back only while each of them is there and still that. They are the ones its recording

- took for a line, made then or found (`expand_font`'s hook, `flashtex_bm_stretch`);
- has in its output or in a box it copied (`Frag::has_font`), which name a font by its number;
- got from an entry replayed inside it.

(Until §36 such an entry held the whole version and `font_ptr` instead: any copy more or less, anywhere before
it, kept it from being put back.)

Two states with one main version agree on whether a number is a stretched font's: a font made at a number
whose first font was of the other sort changes the main version too. A font's limits, step and `autoexpand`
decide how a paragraph breaks even where no line stretches, so `\pdffontexpand` names them in the main
version (`flashtex_bm_font_limits`). That is all it does to a font: the fresh version it also made, at each
run, kept every picture after a font loaded behind the edit from ever being put back.

Tests: `a_font_stretched_elsewhere_does_not_miss`, `a_fonts_limits_given_again_are_no_change`
(tests/boxmemo.rs).

## 30. A box left in a register keeps its lines (2026-12-27)

`Val::Box` made such a box again with every node at the place of the call. A macro call's nodes have that
place on the normal path too, but a span reads many lines: in `\begin{quote}`, with
`\global\setbox\mybox=\hbox{word}` on its third line, a click on "word" in a later `\copy\mybox` went to
the first. The page looked right. An operation of a span now keeps the box with its nodes' source positions
and SyncTeX fields (`KeptBox`), as the span's output has since §19.4.

Test: `a_box_a_picture_leaves_in_a_register_keeps_its_lines` (tests/host_incremental.rs).

## 31. Tables of pictures (2026-12-27)

The plots paper 2406.11852v2 has tables whose cells are pgfplots pictures, some 60 in one. Every picture
was put back by itself, about 1 ms each, twice (tabularx sets its table twice). `tabularx` is now a span, so
the whole table is put back at once: 0.9 to 3 ms. Four things stood in the way.

**The log's limit.** A replayed picture inside a recording logs its operations again, so a table's log
passed `MAX_LOG_BYTES`. A log that reaches the limit is now shortened on the spot (`Rec::shorten`): each
group that ended is put as its effect (§11.2, §19.5), and the recording goes on. What the end of a
recording reads of the whole log is kept before (`Cut`): the locations assigned, the fonts whose glue is
shared, the most save-stack words. A log still over half the limit after that is given up (`Log`).

**Groups kept whole.** `compress_groups_with` left a group as recorded when a `\let` in it read a location
that the group had assigned and whose value it did not follow. Now a value from the state means what the
state gave at the group's start:

- a location assigned only in inner groups that ended, and locally, holds that again;
- `\global\let\x\y` where `\y` was let to `\x` before puts `\x` back to its first meaning, which is
  `\x := \x`. pgf's scopes do this with `\pgf@strokecolor@global`, some 15,000 times in a table;
- one that reads the first meaning of a location the group has since assigned for good still keeps the
  group whole: the order of the assignments would matter.

One table went from 296,248 operations (26 MB) to 937 (3.5 MB).

Two faults of the old rule came out with the new test, which runs a random log and its short form on a
state by tex.web's rules (`a_shortened_log_does_what_the_whole_one_does`): inside a group kept whole, a
local `\setbox` was left out though a `\wd` in an inner group then changed that box, and so was a local skip
that a sparse register took its glue from.

**Protrusion's kerns.** A paragraph in a cell has microtype's `margin_kern_node`s at the ends of its lines.
`boxfrag` holds them now, each with its character.

**Names looked up.** A key names the control sequences its call looked for and did not find. Whether one
was entered since the last restore is asked of a filter, 1,024 bits, which a page of plots fills; every name
was then looked up in the hash. It has 65,536 bits now.

## 32. What a span prints (2026-12-27)

A table's `Underfull \hbox` reports went to the terminal and the log, and a recording that printed
anything was refused (`Output`). A span of a file now keeps the bytes it printed (`Said`) and prints them
again. They hold line numbers, but so does the key: a span is put back only at the line it was recorded at.

A replay needs the same `selector` and `history`, and the same place in the output's line (`file_offset`,
`term_offset`), or, where the text begins with a new line, any place but the first. The notes for the host
(`crate::diag`) are given again too, with their places in the terminal's text moved and the source positions
of a box's first and last characters by file and line (§19.4). Refused as before: an error, a command run,
a report in a token list's span (its trace shows the levels below; what makes no
note, as TikZ's "Missing character: There is no ; in font nullfont!", is kept), a report on the span's first line (the key holds that line only from the span on),
and one whose trace names a macro defined in the project (its place may move).

Tests: `a_table_whose_cells_assign_a_million_times_is_replayed` (tests/boxmemo.rs),
`a_table_put_back_prints_its_box_reports_again` and
`a_macros_picture_put_back_reports_its_missing_character_again` (tests/host_incremental.rs).

## 33. A macro's picture has the place of its call (2026-12-27)

A span whose F is a token list (§19.10: a macro's body, as `\end{exercise}`'s) reads no file, so on the
normal path every node it makes has one place: where the file was read up to at the call. Its key held
the line but not the file or the column, and its entry kept the places of the recording. On Infinite
Descent two exercises that end on line 477 of two chapters shared an entry, and a click in the second
went to the first; and text typed before a macro's picture on its line left the picture's column behind.
The pages looked right.

An entry of such a span now keeps `SidePos::Here` for a node at the call's place (`SpanRec::here`), and
its replay gives the node the place of the call going on. The contents of a foreign box it copies are
keyed the same way: a box made at the place of the call then must be made there now. A span that reads
its file has the file and the column in its key, and keeps its places as they are.

Test: `a_macros_picture_put_back_has_the_place_of_its_call` (tests/host_incremental.rs).

## 34. Pictures that read a data file (2026-12-27)

pgfplots reads a table with `\openin`, `\read` and `\ifeof`, and writes "PGFPlots: reading {file}" to the
log with `\immediate\write-1`. All four were refused, so a plot of a `.csv` was drawn again at every key.

- **The streams.** A span may use input streams if all 16 are closed when it first does, and at its end
  (`Rec::files`); an offer of its entry needs them closed too. So what it does to them leaves nothing
  behind, and `\read` takes lines only from files the span opened itself.
- **The files are part of the key**: each `\openin`'s name, and what the file held, byte for byte, or that
  it was not found. An offer looks each up again and reads it. A file the run writes before the picture
  thus counts by what it holds at that point. A span whose files hold more than 1 MB together is refused.
- **A replay opens them again** (`Op::OpenIn`), as `scan_file_name` and `open_or_close_in` do: the name's
  strings are made in the same order, and the run's record of what it read has the file.
- **`\immediate\write` that only prints** (stream 16, 17, or one with no file open, which the key then
  holds) is part of what the span printed (§32).
- **What it writes to a file already open** is kept byte for byte and written again by a replay
  (`SpanEntry::wrote`): pgfplots' `legend to name` puts the legend in the `.aux` so. The stream must have a
  file open. In a macro's own recording, and to stream 18, a write is refused, as is every other
  `\immediate`.
- `\pdfdest`, which a `\label` in such a legend makes with hyperref, is keyed as a block's (§24).
- A note of such a print may name a macro the span's own lines define.

Tests: `a_picture_that_reads_a_data_file_is_keyed_by_what_it_holds`,
`what_a_picture_writes_to_an_open_file_is_written_again` and
`a_picture_with_a_link_target_is_replayed_until_a_page_has_the_name` (tests/boxmemo.rs),
`a_picture_that_reads_data_is_put_back_while_the_data_stays` and
`a_figure_whose_picture_prints_is_drawn_again_once_the_stream_is_a_file` (tests/host_incremental.rs).

## 35. Pictures whose text is scanned again (2026-12-27)

TikZ's `babel` library reads each node's text with `\scantokens`, which a recording refused. A span may
now run it: the pseudo file is made and closed inside the span, `\everyeof`, `\newlinechar` and the
category codes are in every key (K2), and its lines' text comes from tokens the key holds. What is left of
it is the buffer's `last` and high mark, which `SpanEnd` keeps. The nodes made there have SyncTeX tag 0.
Refused still: `\inputlineno` in it (`LineShift`), and `\tracingscantokens`. A macro's own recording runs
none.

Test: `a_picture_that_scans_its_text_again_is_replayed` (tests/boxmemo.rs).

## 36. Stretched fonts have numbers of their own (2026-12-27)

pdfTeX numbers fonts as they are made. When a paragraph no longer needs one of its stretched copies, every
font made after it gets another number: on the circuits exam, one key in eight kept all pictures behind the
paragraph from being put back, because the fonts loaded there had moved down by one.

So a copy made by `auto_expand_font` takes its number from the top of the range (`changes/font-numbers.ch`,
`src/fontnumbers.rs`), the same number each time for the same font and ratio, and the other fonts are numbered
among themselves. `FLASHTEX_FONT_NUMBERS=pdftex` turns it off. INITEX numbers every font as pdfTeX does, so a
format's fonts are 1, 2, ...

What pdfTeX does with a number stays as it is:

| Where the number shows | What is used |
|---|---|
| `/F<n>` in the pages and their resources, `\pdffontname`, the font numbers of a DVI file | `font_seq[f]`: the order the fonts were made in |
| the search for a font loaded before (`\font`, `tfm_lookup`), the merging of used characters at the end of the PDF, a DVI file's list of fonts | loops over `font_at`, the inverse of `font_seq` |
| "maximum internal font number", the log's count of fonts | `font_ptr`, still how many fonts there are. A number is free while its `font_seq` is 0, and a copy whose own number is taken gets the next free one, so the two ends meet at `font_max` fonts |
| `\fontdimen` past a font's last parameter, allowed for the last font only | `font_seq[f] < font_ptr` |
| the display list, which names fonts as the page's `/F<n>` does | `font_numbered` |

A copy that goes away still changes pdfTeX's numbers of the fonts after it. The pages after it must then be
written again with other `/F` names: `font_seq` and `font_at` are part of the state that convergence compares,
so the run does not converge before such a font and typesets those pages again.

Where a font's tables lie in `font_info` moves with the copies too. A font's key (`bm_font_key`) and the name
of a `\fontdimen` assignment therefore no longer hold addresses. Stored starting points (S0, S1) hold font
numbers, so their versions are raised.

A copy that pdfTeX reads from a TFM file of its own (`\pdffontexpand` without `autoexpand`) is numbered as
before.

A picture whose recording needs a stretched copy that does not exist yet is refused, because the replay
could not make it. The entry says which copy it lacked (`Entry::lacks`). Once that copy exists, the refusal no
longer counts and the picture is recorded again. Without this, the pictures refused at the first key stayed
refused.

Tests (tests/incremental.rs): `a_stretched_font_gone_renames_the_later_fonts_in_the_pdf_only`,
`a_picture_refused_for_a_stretched_font_is_recorded_once_there_is_one`.
