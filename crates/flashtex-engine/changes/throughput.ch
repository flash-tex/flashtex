% changes/throughput.ch -- faster routines that compute exactly what
% pdftex.web's compute (DESIGN.md section 4.2, "allowed optimisations, each
% proven identical by the lockstep harness"; section 5.6 L6; lane
% P6-THROUGHPUT, docs/evidence/p6-throughput-2026-09-30/).
%
% Each change carries its proof of identity in the comment above it. None
% changes a result, a side effect or an error; the lockstep, trip, etrip
% and parity gates check that.
%
% [1] get_next (section 363): the external-file part out of line.
%
% get_next runs once per token, and nearly all tokens of a LaTeX run come
% from token lists. Its external-file part (reading characters, scanning
% control-sequence names, moving to the next line) is most of its code:
% compiled together, get_next was 1,269 instructions, 246 without it, and
% the smaller routine retires 3% fewer instructions on the full-300
% benchmark (docs/evidence/p6-throughput-2026-09-30/). So that part becomes
% the function get_next_file, with the same statements in the same order,
% and get_next calls it. Its three ways out are its result: 0 for its
% `goto restart' (get_next goes to restart), 1 for its `return' (a \read
% line has finished: get_next returns), 2 for falling through (get_next
% goes on to the alignment test). Its locals k, cat, c, cc, d are the ones
% get_next declared for it; the token-list part uses only t; both parts
% assign each local before reading it, so where they live changes nothing.
% Nothing else refers to the labels switch, reswitch, start_cs and found.
%
% [3] get_next (section 363): a fast path for a token list's next token.
%
% Measured first by hand on the generated code (P6-HYPEROPT,
% docs/evidence/p6-hyperopt-2026-10-04/): most tokens of a LaTeX run come
% from a token list, and get_next's prologue and epilogue (seven register
% pairs, the constants its restart loop keeps) cost as much as its token-list
% part. So get_next becomes a small routine, inlined into its callers
% (web2rust-*.args: --inline get_next=always), that handles the common cases
% itself and leaves the rest, unchanged, to get_next_slow (the routine of [1],
% renamed; --inline get_next_slow=never). The fast path handles a token from
% a token list (state=token_list, loc<>null) that is
%   - a control sequence whose eq_type is below outer_call (so not outer and
%     not dont_expand) and is not tab_mark..car_ret while align_state=0, or
%   - a character token whose command is not out_param (which expands a
%     parameter) and is not tab_mark while align_state=0 (a character token's
%     command is at most car_ret=out_param only for those two, section 364).
% It decides from mem[loc] and eqtb[t-cs_token_flag] alone (each read once,
% as one word: the same reads [1]'s routine makes, before the stores),
% changing nothing, and in those
% cases does exactly what [1]'s routine does for them, in its order: for a
% control sequence cur_cs, loc, cur_cmd, cur_chr, then the read-set hook
% (changes/readset.ch); for a character cur_cs:=0, loc, cur_cmd, cur_chr and
% the align_state step of a brace (section 357); section 364's alignment test
% does not apply (its condition is excluded above); then the exit's
% intrinsics hook (changes/intrinsics.ch). In every other case it calls
% get_next_slow on the unchanged state, which then does exactly what the
% routine did. So the two compute the same in every case.
%
% encTeX (enctex2.ch [24.357]): while |write_noexpanding| is true (a \write
% expanded with \mubyteout above 2, only with `-enc'), a control sequence
% of a token list that \mubyte marked becomes \relax with chr 256 in
% get_next's token-list part. Then no token is taken by [3]'s fast path or
% read in place by [4]-[7]: every token goes to get_next_slow (or get_next,
% get_token), as before these changes. [4] and [6] read |write_noexpanding|
% once, into a local, before their loops: only write_out assigns it
% (enctex2.ch [53.1370]), and nothing pass_text or a group's get_token runs
% ships a page or writes (get_next expands nothing; its errors and the
% terminal only print). Measured on the PC (perf, instructions:u, the cold
% open of Infinite Descent x2): with the test in the loops pass_text was
% 10.2 G and macro_call 7.7 G above the engine without encTeX. The local |p| of that test is
% get_next_slow's; enctex2.ch's other new locals (|i|, |j|, |mubyte_incs|,
% |p|, [24.341]) are get_next_file's, where enctex2.ch's file part uses
% them.
%
% [4] pass_text (section 494): skipped tokens of a token list, read by a run.
%
% pass_text skips the text of a false conditional: for each token it calls
% get_next and looks at cur_cmd (and at cur_chr for fi_or_else). Most of
% that text comes from token lists (macro bodies). flashtex_skip_run
% (src/argcopy.rs), called before each get_next on a token list, makes whole
% rounds of the loop at once and returns the level l after them. While no
% intrinsic and no box is being recorded, it reads a token that [3]'s fast
% path would take: loc moves on, a brace steps align_state, and l goes up at
% an if_test and down at a \fi, as section 494 does it. It stops before
%   - a fi_or_else at level 0, which ends the skipping;
%   - a control sequence whose eq_type is outer_call or more;
%   - a command tab_mark..car_ret (car_ret=out_param), whatever align_state
%     is: these are rare here, and get_next sees what each of them is;
%   - a control sequence the read-set has not noted yet;
%   - the end of the list.
% get_next reads the token it stops at, as before. cur_cs, cur_cmd and
% cur_chr are not stored for the tokens the run reads: pass_text looks at
% them only right after get_next, and it leaves with the three set by the
% get_next of the fi_or_else that ends it.
%
% [5] macro_call (section 392): a delimited argument's tokens, read in place.
%
% Section 392 ends a stored token with incr(m) and, when info(r) is not a
% match or end_match token (the parameter is delimited), goto continue.
% Only a fall-through of section 397 reaches that point with a token
% stored (397 aborts when s=null and s<>r, and otherwise leaves r=s), so
% there s<>null and r=s: no partial match of the delimiter is in effect.
% From continue, a token get_token returns that is not the delimiter's first
% token d=info(r), not par_token and not a brace takes the same steps
% again: 397 does nothing (s=r), 392's \par and brace tests fail, 398 stores
% it (its space test needs info(r) to be a match token), incr(m), and back
% to continue. So here, at that point and while no intrinsic is being
% recorded, the following tokens of a token list that [3]'s fast path would
% take (loc<>null; a control sequence whose eq_type is below outer_call and
% not tab_mark..car_ret while align_state=0; a character token that is not
% out_param and not tab_mark while align_state=0) are read in place:
%   - one that is neither d, par_token nor a brace: loc moves on, the
%     read-set hook runs for a control sequence as in [3], and the token is
%     stored and counted as 398 and 392 do (fast_store_new_token takes the
%     same node as store_new_token: both are get_avail's code, display-list
%     hook included, and link(q) is null after either), incr(m);
%   - d, par_token or a brace: [3]'s fast path is done here, with its stores
%     in its order (cur_cs, loc, cur_cmd, cur_chr, the read-set hook; a
%     brace's align_state step), and get_token's last step, cur_tok:=tt
%     (cs_token_flag+cur_cs for a control sequence, cur_cmd*@'400+cur_chr
%     for a character: tt in both cases); then the scan goes on right after
%     continue's get_token (found1).
% Any other token, and the end of a list, goes to continue, as before:
% get_token reads it from the unchanged state. For a token stored in place,
% cur_cs, cur_cmd, cur_chr and cur_tok are not stored: nothing reads them
% before the next token sets all four (the loop runs no other code; [3]'s
% exit hook runs only while a recording is in progress; get_token sets them
% before it reads them). get_token's no_new_control_sequence:=false ...
% true is not done for a token read in place; it is true outside get_token
% and \csname's own lookup, so the pair changes nothing here. An undelimited
% parameter never reaches the loop, so its cost is unchanged.
%
% [6] macro_call (section 425): a group's tokens read in place.
%
% The profile of the edited page on Infinite Descent (P6-ENGINE-SPEED) put
% macro_call first (20 %), most of it the loop of section 425 that copies
% a braced argument token by token: per token fast_store_new_token, then
% get_token, which runs get_next and packs cur_tok. A token of a token list
% that [3]'s fast path would take (state=token_list, loc<>null, no intrinsic
% recording; a control sequence whose eq_type is below outer_call and not
% tab_mark..car_ret while align_state=0; a character token that is not
% out_param and not tab_mark while align_state=0) is here read in place,
% except par_token, which goes to get_token as before: loc moves on, the
% read-set hook runs for a control sequence, a brace steps align_state, as
% in [3]; cur_tok is the token itself, which is what get_token computes
% from cur_cs (t-cs_token_flag) or from cur_cmd and cur_chr (t div 256,
% t mod 256); no_new_control_sequence is true, as get_token leaves it. The
% loop's own tests (par_token, the brace counts) then see the same cur_tok.
% cur_cs, cur_cmd and cur_chr are not stored for a token read in place:
% nothing reads them in the loop (fast_store_new_token and the tests read
% cur_tok), and when the loop ends on a token read in place, which is then
% the right brace that closes the group, they are set to what get_token
% would have left (cur_cs=0, the brace's command and character). Every
% other token goes to get_token with the state get_token would have found.
%
% [7] scan_toks (section 477): a body's tokens, read in place.
%
% The same for the body of a definition or a token list that is not
% expanded: each token get_token returns that is not a brace (cur_tok <
% right_brace_limit) and whose command is not mac_param is stored
% (store_new_token(cur_tok)) and the loop goes on. While no intrinsic is
% being recorded, such a token of a token list that [3]'s fast path would
% take is read in place (loc moves on, the read-set hook runs for a control
% sequence, fast_store_new_token as in [5]); a brace or a mac_param token
% (a character, or a control sequence whose eq_type is mac_param) that [3]
% would take is read as [3] and get_token read it, and the loop goes on
% after get_token (found1). intr_weak (changes/intrinsics.ch) is read only
% while a recording is in progress, so not setting it here changes nothing.
% Every other token and the end of a list go to get_token, as before.
%
% [12] macro_call (section 425): the tokens of a group stored by the run.
%
% flashtex_arg_run (src/argcopy.rs) is called where the loop of section 425
% has stored cur_tok and p is the last word of the argument. It makes whole
% rounds of [6]'s loop: it takes the next token t of the token list while [6]
% (with changes/boxmemo.ch's test during a recording) would read t in place,
% t is not the brace that closes the group, the read-set has noted t's
% control sequence, and the free list is not empty; it steps loc, align_state
% and (for the caller, which adds what align_state changed by) unbalance as
% [6] does, and stores t. It stops before any other token, which the loop
% then treats as before. Two things are done otherwise:
%   - The words. A round's fast_get_avail(q) pops q off the free list and
%     sets link(q):=null, and link(p):=q follows it in the next line. Popped
%     one after another, q's link was the next round's q before the pop, so
%     after both assignments every word but the last holds the link it had.
%     The run leaves those links alone and assigns the first (link of the p
%     it was given), the last (null) and, where the free list's segment ends
%     (changes/lazyflush.ch: get_avail then pops the next from seg_stack, as
%     the run does), the link from one segment to the next. The words, their
%     order and what they hold are the same.
%   - cur_tok is not stored, as nothing reads it before the loop's next token
%     assigns it; no_new_control_sequence is set as [6] sets it.
% dl_new_node does nothing for these words (scanner_status is matching).
%
% [13] scan_toks (section 477): a body's tokens stored by the run.
%
% flashtex_text_run (src/argcopy.rs) is [12]'s run for the body of a
% definition or a token list: it is called before each token of the body
% that comes from a token list, with p the last word stored, and makes whole
% rounds of the loop of section 477. When the body is not expanded it takes
% what [7] reads in place and stores. When it is (xpand), a token whose
% command is at most max_command leaves the loop of section 478 at once and
% x_token makes the same cur_tok of it, so those are taken, and no others.
% A mac_param, the brace that closes the body, and what get_next treats
% specially end the run. The words are the ones store_new_token would take
% ([12]). It does nothing while a box or an intrinsic is being recorded.
%
% [14] \csname and \ifcsname (sections 372, 374): a name by runs.
%
% flashtex_name_run takes the characters of the name that come from a token
% list, up to the first control sequence, brace, tab_mark or out_param, as
% [12] does: for each of them get_x_token returns with cur_cs=0 and the token
% is stored. flashtex_name_chars then copies the list's characters to the
% buffer as section 374 does. Where one would go past pk_buf_stack
% (changes/stackpeak.ch) it returns -1 and section 374's own loop runs from
% the start: only that loop moves the high-water mark or reports an
% overflow.
%
% [2] divide_scaled (section 689): one 64-bit division, not a digit loop.
%
% Precondition: m > 0 when the division runs. The sign handling makes m
% non-negative and pdf_error stops m = 0, except for m = -2^31, which
% m := -m leaves negative and the m >= max_integer div 10 test lets
% through; there the original's 10*r can overflow and the two versions
% may differ. The proof below assumes m > 0; the review of this change
% (#1309) found m = -2^31 unreachable from pdfTeX's callers.
%
% pdftex.web computes q and r by long division, one decimal digit per step:
% q := s div m; r := s mod m, then dd times q := 10*q + (10*r) div m;
% r := (10*r) mod m. By induction each step leaves 10^k*s = q*m + r with r
% of the sign of s and |r| < m (Pascal's div and mod truncate, as C's and
% Rust's do), which is the truncating division of 10^k*s by m; that holds
% too when s is still negative after s := -s (s = -2^31). So after dd steps
% q and r are the quotient and remainder of one truncating division of
% s*ten_pow[dd] by m, which is computed here in 64 bits, exactly: |s| <=
% 2^31 and ten_pow[dd] <= 10^9, so |t| < 2^61. Where the 32-bit original
% overflows it wraps q modulo 2^32; here q is reduced modulo 2^32 where
% divide_scaled's result is stored (web2rust's 64-to-32-bit conversion is
% `as i32`), and every later operation on q or on the result (incr, sign*q)
% is an addition or a multiplication, which commute with that reduction.
% r is the same value in both (|r| < m < 2^31/10, so 2*r does not overflow
% in either), and so is scaled_out. A dd outside 0..9 stops at ten_pow[dd]
% in both: the original's loop has no effect before it gets there. The
% errors (m = 0, m too big) are tested first in both.
%
% [9] read_buffer (enctex2.ch, part 54/encTeX): what it does without
% \mubytein, inlined (web2rust-*.args: --inline read_buffer=always,
% --inline read_buffer_slow=never).
%
% get_next reads every character of a file through read_buffer (enctex2.ch
% [24.343], [24.354], [24.356]), and without \mubytein (mubyte_in=0, every
% run without `-enc') read_buffer sets mubyte_skip and mubyte_token to 0,
% mubyte_keep to 0 if it was positive, and returns buffer[i], i unchanged:
% its first statements, then the `return' of `if mubyte_in = 0'. Here
% read_buffer does just that, and otherwise calls read_buffer_slow, which
% is enctex2.ch's routine (its result a local named as enctex2.ch names
% the function's, returned at exit), whose first statements then store
% the same values again and whose test of mubyte_in fails as before. Both
% read the same variables and store the same values in the same order
% where they differ only by stores that repeat a store.
%
% [8] search_string (tex.ch's string recycling, changes/filenames.ch): the
% scan of the pool by a routine written by hand, src/strsearch.rs.
%
% end_name calls search_string for the area, name and extension of every
% file name it scans, and its loop tests the length of every string below
% the one searched for, tens of thousands in a LaTeX format: 13.6 M
% instructions per keystroke on full-10 letter@start (T7-CONV,
% docs/evidence/t7-conv-2026-10-20/). flashtex_search_pool(search,len)
% returns what the loop leaves in result: it tests s = search-1 down to
% 256 in the same order and returns the first s with length(s)=len and
% str_eq_str(s,search), else 0. It compares the lengths of 16 strings at
% a time, with no early exit, and looks string by string only inside a
% block where one has length len, newest first, so the strings compared
% with str_eq_str are the loop's, in its order. Neither writes anything.
% len=0 is still answered here (""); s, the loop's variable, goes.
%
% [9] id_lookup (section 259): a direct-mapped index in front of the chain
% walk (DESIGN.md section 5.6 item 3, a fast \csname lookup; lane L6,
% docs/design/engine-v2/L6.md section 4, E2; src/csindex.rs).
%
% A LaTeX format holds tens of thousands of multiletter names in
% hash_prime=8501 chains, so a lookup walks several entries, each a
% dependent load of hash and str_start. flashtex_csx_find(j,l) looks the
% name buffer[j..j+l-1] up in an index outside the word space (Globals'
% host field) that maps a fingerprint of a name to the location the walk
% returned for it before; it returns that location p only if p's text in
% the current state is that name, character for character, and 0 otherwise,
% when the walk runs as before and flashtex_csx_note(j,l,p) records where
% it ended (found or inserted; never undefined_control_sequence).
%
% Proof that a nonzero answer is the walk's. The walk returns the first
% location in the chain from h(name)+hash_base whose text is the name. A
% location in the hash proper (hash_base..hash_base+hash_size-1 and web2c's
% hash_extra region) gets its text only from section 260's insertion, at the
% end of the chain the walk from h(name) has just searched without finding
% the name, and a next field is set only from 0, so whatever a chain reached
% it still reaches. (BOX-MEMO's replays enter names where section 260 would,
% src/boxmemo.rs bm_new_cs_placeable; readset.rs only takes a name out of
% its chain, linking its predecessor past it, and clears its text, and
% renumbers strings without changing their characters: every other name
% stays where the walk finds it.) So in every state at most one such
% location holds a given name, and it is on the walk from h(name), which
% returns it. The index holds only
% locations the walk returned, which are in the hash proper (the frozen and
% font-identifier locations, whose texts repeat real names, are never
% returned by it), so an index location whose text is the name is the walk's
% answer, in every state: after a restore, a convergence jump, a format
% loaded or restored, or a name removed, the check reads the state as it is
% now. Neither routine writes the word space; the hooks after found
% (read-sets, BOX-MEMO, intrinsics) run as before, with the same j, l, p.
%
% [10] scan_general_text (section 1683): a balanced text's tokens, read in
% place.
%
% e-TeX's \detokenize and \unexpanded (the_toks), \showtokens, \scantokens
% and pdfTeX's string primitives absorb their balanced text here, token by
% token: get_token, then a brace test, then store_new_token(cur_tok). On
% the 13 e-prints of arxiv-2025-01 shard 0/12 the loop was 2.6 % of the
% engine's instructions (lane THROUGHPUT). As in [7], while no intrinsic
% and no box memo is being recorded, a token of a token list that [3]'s
% fast path would take (loc<>null; a control sequence whose eq_type is
% below outer_call and not tab_mark..car_ret while align_state=0; a
% character token that is not out_param and not tab_mark while
% align_state=0) and that is not a brace (tt>=right_brace_limit; every
% control sequence token is) is read in place: loc moves on, the read-set
% hook runs for a control sequence as in [3], and the token is stored as
% the loop stores it (store_new_token(tt): get_token's cur_tok is tt for
% both kinds of token). Such a token takes no other step of the loop: its
% brace test fails. cur_cs, cur_cmd, cur_chr and cur_tok are not stored
% for it: the loop reads only cur_tok and cur_cmd, each right after the
% get_token that sets it, and the procedure ends only on a brace, which
% get_token reads (from the state it would have found), so they are what
% the original leaves whenever they are read. get_token's
% no_new_control_sequence:=false ... true is not done; it is true outside
% get_token and \csname's own lookup, so the pair changes nothing here.
% get_next's exit hooks (flashtex_intr_next, flashtex_bm_next) run only
% while a recording is in progress, when every token goes through
% get_token. Every other token, and the end of a list, goes to get_token
% as before.

% [11] sort_dest_names (section 794): the sort by a routine written by
% hand, src/pdftex/destsort.rs.
%
% At the end of every run, the named destinations are sorted for the
% /Dests name tree by a quicksort comparing names with str_less_str, which
% reads each name's escapes at every comparison: 26 M instructions per
% keystroke on infdesc-x2's late page (6,385 names), which a resident host
% sorts again at every keystroke. flashtex_sort_dest_names(l,r) reads each
% name of dest_names[l..r] once into the characters str_less_str compares
% (get_next_char, the same statements) and sorts the entries by those, in
% str_less_str's order (character by character; a name that is a
% beginning of another first). If no two names read the same, that order
% is total and the quicksort, which sorts correctly, leaves the same and
% only sorted sequence: the routine writes it and returns true, and
% sort_dest_names returns. If two read the same, it writes nothing and
% returns false, and the quicksort runs as before. l>=r: one entry or
% none, which the quicksort leaves as it is; true. Neither writes
% anything but dest_names[l..r]. tests: destsort::tests compares the two
% on random tables of escaped names.

@x [18] m.259 l.6566 - id_lookup: a direct-mapped index in front of the chain walk [9]
@p function id_lookup(@!j,@!l:integer):pointer; {search the hash table}
label found; {go here if you found it}
var h:integer; {hash code}
@!d:integer; {number of characters in incomplete current string}
@!p:pointer; {index in |hash| array}
@!k:pointer; {index in |buffer| array}
begin @<Compute the hash code |h|@>;
p:=h+hash_base; {we start searching here; note that |0<=h<hash_prime|}
loop@+begin if text(p)>0 then if length(text(p))=l then
    if str_eq_buf(text(p),j) then goto found;
  if next(p)=0 then
    begin if no_new_control_sequence then
      p:=undefined_control_sequence
    else @<Insert a new control sequence after |p|, then make
      |p| point to it@>;
    goto found;
    end;
  p:=next(p);
  end;
@y
@p function flashtex_csx_find(@!j,@!l:integer):pointer; external;
procedure flashtex_csx_note(@!j,@!l:integer;@!p:pointer); external;
function flashtex_arg_run(@!p:pointer;@!n:halfword):pointer; external;
function flashtex_text_run(@!p:pointer;@!n:halfword;@!x:boolean):pointer; external;
function flashtex_name_run(@!p:pointer):pointer; external;
function flashtex_name_chars(@!r:pointer):integer; external;
function id_lookup(@!j,@!l:integer):pointer; {search the hash table}
label done, {go here when the walk has found or entered the name}
  found; {go here if you found it}
var h:integer; {hash code}
@!d:integer; {number of characters in incomplete current string}
@!p:pointer; {index in |hash| array}
@!k:pointer; {index in |buffer| array}
begin p:=flashtex_csx_find(j,l);
if p<>0 then goto found;
@<Compute the hash code |h|@>;
p:=h+hash_base; {we start searching here; note that |0<=h<hash_prime|}
loop@+begin if text(p)>0 then if length(text(p))=l then
    if str_eq_buf(text(p),j) then goto done;
  if next(p)=0 then
    begin if no_new_control_sequence then
      begin p:=undefined_control_sequence; goto found;
      end
    else @<Insert a new control sequence after |p|, then make
      |p| point to it@>;
    goto done;
    end;
  p:=next(p);
  end;
done: flashtex_csx_note(j,l,p);
@z

@x [24] m.363 l.8501, enctex2.ch [24.341] - get_next: the external-file part out of line.
@p procedure get_next; {sets |cur_cmd|, |cur_chr|, |cur_cs| to next token}
label restart, {go here to get the next input token}
  switch, {go here to eat the next character from a file}
  reswitch, {go here to digest it again}
  start_cs, {go here to start looking for a control sequence}
  found, {go here when a control sequence has been found}
  exit; {go here when the next input token has been got}
var k:0..buf_size; {an index into |buffer|}
@!t:halfword; {a token}
@!i,@!j: 0..buf_size; {more indexes for encTeX}
@!mubyte_incs: boolean; {control sequence is converted by mubyte}
@!p:pointer;  {for encTeX test if noexpanding}
@!cat:0..max_char_code; {|cat_code(cur_chr)|, usually}
@!c,@!cc:ASCII_code; {constituents of a possible expanded code}
@!d:2..3; {number of excess characters in an expanded code}
begin restart: cur_cs:=0;
if state<>token_list then
@<Input from external file, |goto restart| if no input found@>
else @<Input from token list, |goto restart| if end of list or
  if a parameter needs to be expanded@>;
@y
@p function get_next_file:integer; {|get_next|'s external-file part:
  0 means |goto restart|, 1 means |return|, 2 means go on}
label restart, {go here to get the next input token}
  switch, {go here to eat the next character from a file}
  reswitch, {go here to digest it again}
  start_cs, {go here to start looking for a control sequence}
  found, {go here when a control sequence has been found}
  exit; {go here when the next input token has been got}
var k:0..buf_size; {an index into |buffer|}
@!i,@!j: 0..buf_size; {more indexes for encTeX}
@!mubyte_incs: boolean; {control sequence is converted by mubyte}
@!p:pointer;  {for encTeX test if noexpanding}
@!cat:0..max_char_code; {|cat_code(cur_chr)|, usually}
@!c,@!cc:ASCII_code; {constituents of a possible expanded code}
@!d:2..3; {number of excess characters in an expanded code}
begin get_next_file:=1;
@<Input from external file, |goto restart| if no input found@>;
get_next_file:=2; return;
restart: get_next_file:=0;
exit:end;
@#
procedure get_next_slow; {|get_next| where its fast path [3] does not apply}
label restart, {go here to get the next input token}
  exit; {go here when the next input token has been got}
var @!t:halfword; {a token}
@!p:pointer;  {for encTeX test if noexpanding}
begin restart: cur_cs:=0;
if state<>token_list then
  case get_next_file of
  0: goto restart;
  1: return;
  othercases do_nothing
  endcases
else @<Input from token list, |goto restart| if end of list or
  if a parameter needs to be expanded@>;
@z

@x [24] m.363 - get_next: a fast path for a token list's next token.
exit: if intr_rec_on then flashtex_intr_next;
end;
@y
exit: if intr_rec_on then flashtex_intr_next;
end;
@#
procedure get_next; {sets |cur_cmd|, |cur_chr|, |cur_cs| to next token}
var @!t:halfword; {a token}
@!n:pointer; {the rest of the list}
@!q:pointer; {the control sequence of |t|}
@!c:integer; {its command code, or $-1$: |get_next_slow| reads it}
@!e:halfword; {its |equiv|}
begin c:=-1;
if state=token_list then if loc<>null then
  begin t:=info(loc); n:=link(loc);
  if t>=cs_token_flag then
    begin q:=t-cs_token_flag; c:=eq_type(q); e:=equiv(q);
    if (c>=outer_call)or((c<=car_ret)and(c>=tab_mark)and(align_state=0))
      or write_noexpanding then
      c:=-1
    else  begin cur_cs:=q; loc:=n; cur_cmd:=c; cur_chr:=e;
      if rs_on then if not rs_seen[q] then flashtex_cs_read(q);
      end;
    end
  else  begin c:=t div @'400;
    if (c=out_param)or((c=tab_mark)and(align_state=0)) then c:=-1
    else  begin cur_cs:=0; loc:=n; cur_cmd:=c; cur_chr:=t mod @'400;
      if c=left_brace then incr(align_state)
      else if c=right_brace then decr(align_state);
      end;
    end;
  end;
if c<0 then get_next_slow
else if intr_rec_on then flashtex_intr_next;
end;
@z

@x [25] m.372 - a name's characters taken from a token list by the run [14]
repeat get_x_token;
@y
repeat if state=token_list then p:=flashtex_name_run(p);
get_x_token;
@z

@x [25] m.372 - ... and put in the buffer by it
j:=first; p:=link(r);
while p<>null do
@y
j:=flashtex_name_chars(r);
if j>=0 then p:=null
else  begin j:=first; p:=link(r);
  end;
while p<>null do
@z

@x [25] m.389 l.9326 - macro_call: a delimited argument's tokens, read in place [5]
procedure macro_call; {invokes a user-defined control sequence}
label exit, continue, done, done1, found;
@y
procedure macro_call; {invokes a user-defined control sequence}
label exit, continue, done, done1, found, found1;
@z

@x [25] m.389 l.9341 - macro_call: tokens read in place [5] [6]
@!match_chr:ASCII_code; {character used in parameter}
@y
@!match_chr:ASCII_code; {character used in parameter}
@!tt:halfword; {a token read in place}
@!c:integer; {its command code}
@!d:halfword; {the first token of the delimiter}
@!ft:halfword; {a token read in place [6]}
@!fq:pointer; {the control sequence of |ft|}
@!fc:integer; {its command code}
@!in_place:boolean; {the last token was read in place}
@!wn:boolean; {|write_noexpanding|, which a group's tokens cannot change}
@!as:integer; {|align_state| before a run of tokens [12]}
@z

@x [25] m.392 l.9402 - macro_call: a delimited argument's tokens, read in place [5]
continue: get_token; {set |cur_tok| to the next token of input}
if cur_tok=info(r) then
@y
continue: get_token; {set |cur_tok| to the next token of input}
found1: if cur_tok=info(r) then
@z

@x [25] m.392 l.9418 - macro_call: a delimited argument's tokens, read in place [5]
incr(m);
if info(r)>end_match_token then goto continue;
if info(r)<match_token then goto continue;
@y
incr(m);
if (info(r)>end_match_token)or(info(r)<match_token) then
  begin if not intr_rec_on then if not write_noexpanding then
    begin d:=info(r);
    loop@+  begin if state<>token_list then goto continue;
      if loc=null then goto continue;
      tt:=info(loc);
      if tt>=cs_token_flag then
        begin c:=eq_type(tt-cs_token_flag);
        if c>=outer_call then goto continue;
        if (c<=car_ret)and(c>=tab_mark)and(align_state=0) then goto continue;
        if (tt=d)or(tt=par_token) then
          begin cur_cs:=tt-cs_token_flag; loc:=link(loc); cur_cmd:=c;
          cur_chr:=equiv(cur_cs);
          if rs_on then if not rs_seen[cur_cs] then flashtex_cs_read(cur_cs);
          cur_tok:=tt; goto found1;
          end;
        loc:=link(loc);
        if rs_on then if not rs_seen[tt-cs_token_flag] then
          flashtex_cs_read(tt-cs_token_flag);
        end
      else  begin c:=tt div @'400;
        if c=out_param then goto continue;
        if (c=tab_mark)and(align_state=0) then goto continue;
        if (tt=d)or(tt<right_brace_limit) then
          begin cur_cs:=0; loc:=link(loc); cur_cmd:=c; cur_chr:=tt mod @'400;
          if c=left_brace then incr(align_state)
          else if c=right_brace then decr(align_state);
          cur_tok:=tt; goto found1;
          end;
        loc:=link(loc);
        end;
      fast_store_new_token(tt); incr(m);
      end;
    end;
  goto continue;
  end;
@z

@x [25] m.425 l.9519 - macro_call: a group's tokens read in place [6]
begin unbalance:=1;
@^inner loop@>
loop@+  begin fast_store_new_token(cur_tok); get_token;
  if cur_tok=par_token then if long_state<>long_call then
    @<Report a runaway argument and abort@>;
  if cur_tok<right_brace_limit then
    if cur_tok<left_brace_limit then incr(unbalance)
    else  begin decr(unbalance);
      if unbalance=0 then goto done1;
      end;
  end;
done1: rbrace_ptr:=p; store_new_token(cur_tok);
end
@y
begin unbalance:=1; wn:=write_noexpanding;
@^inner loop@>
loop@+  begin fast_store_new_token(cur_tok);
  if state=token_list then
    begin as:=align_state; p:=flashtex_arg_run(p,unbalance);
    unbalance:=unbalance+align_state-as;
    end;
  in_place:=false;
  if state=token_list then if loc<>null then if not intr_rec_on then
    if not wn then
    begin ft:=info(loc);
    if ft>=cs_token_flag then
      begin if ft<>par_token then
        begin fq:=ft-cs_token_flag; fc:=eq_type(fq);
        if (fc<outer_call)and((fc>car_ret)or(fc<tab_mark)or(align_state<>0)) then
          begin loc:=link(loc); in_place:=true;
          if rs_on then if not rs_seen[fq] then flashtex_cs_read(fq);
          end;
        end;
      end
    else  begin fc:=ft div @'400;
      if (fc<>out_param)and((fc<>tab_mark)or(align_state<>0)) then
        begin loc:=link(loc); in_place:=true;
        if fc=left_brace then incr(align_state)
        else if fc=right_brace then decr(align_state);
        end;
      end;
    end;
  if in_place then
    begin cur_tok:=ft; no_new_control_sequence:=true;
    end
  else  begin get_token;
    if cur_tok=par_token then if long_state<>long_call then
      @<Report a runaway argument and abort@>;
    end;
  if cur_tok<right_brace_limit then
    if cur_tok<left_brace_limit then incr(unbalance)
    else  begin decr(unbalance);
      if unbalance=0 then goto done1;
      end;
  end;
done1: if in_place then
  begin cur_cs:=0; cur_cmd:=cur_tok div @'400; cur_chr:=cur_tok mod @'400;
  end;
rbrace_ptr:=p; store_new_token(cur_tok);
end
@z

@x [27] m.473 l.11456 - scan_toks: a body's tokens, read in place [7]
label found,continue,done,done1,done2;
@y
label found,continue,done,done1,done2,done3,found1;
@z

@x [27] m.473 l.11462 - scan_toks: a body's tokens, read in place [7]
@!hash_brace:halfword; {possible `\.{\#\{}' token}
@y
@!hash_brace:halfword; {possible `\.{\#\{}' token}
@!tt:halfword; {a token read in place}
@!c:integer; {its command code}
@z

@x [27] m.477 - scan_toks: a body's tokens stored by the run [13]
loop@+  begin if xpand then @<Expand the next part of the input@>
@y
loop@+  begin if state=token_list then
    begin c:=align_state; p:=flashtex_text_run(p,unbalance,xpand);
    unbalance:=unbalance+align_state-c;
    end;
  if xpand then @<Expand the next part of the input@>
@z

@x [27] m.477 - scan_toks: a body's tokens, read in place [7]
  else begin intr_weak:=true; get_token; intr_weak:=false;
    end;
@y
  else begin if not intr_rec_on then if not write_noexpanding then
      loop@+  begin if state<>token_list then goto done3;
        if loc=null then goto done3;
        tt:=info(loc);
        if tt>=cs_token_flag then
          begin c:=eq_type(tt-cs_token_flag);
          if c>=outer_call then goto done3;
          if (c<=car_ret)and(c>=tab_mark)and(align_state=0) then goto done3;
          if c=mac_param then
            begin cur_cs:=tt-cs_token_flag; loc:=link(loc); cur_cmd:=c;
            cur_chr:=equiv(cur_cs);
            if rs_on then if not rs_seen[cur_cs] then flashtex_cs_read(cur_cs);
            cur_tok:=tt; goto found1;
            end;
          loc:=link(loc);
          if rs_on then if not rs_seen[tt-cs_token_flag] then
            flashtex_cs_read(tt-cs_token_flag);
          end
        else  begin c:=tt div @'400;
          if c=out_param then goto done3;
          if (c=tab_mark)and(align_state=0) then goto done3;
          if (tt<right_brace_limit)or(c=mac_param) then
            begin cur_cs:=0; loc:=link(loc); cur_cmd:=c; cur_chr:=tt mod @'400;
            if c=left_brace then incr(align_state)
            else if c=right_brace then decr(align_state);
            cur_tok:=tt; goto found1;
            end;
          loc:=link(loc);
          end;
        fast_store_new_token(tt);
        end;
    done3: intr_weak:=true; get_token; intr_weak:=false;
    found1: end;
@z

@x [28] m.494 l.11812 - pass_text: skipped tokens of a token list, read in place [4]
@p procedure pass_text;
label done;
var l:integer; {level of $\.{\\if}\ldots\.{\\fi}$ nesting}
@!save_scanner_status:small_number; {|scanner_status| upon entry}
begin save_scanner_status:=scanner_status; scanner_status:=skipping; l:=0;
skip_line:=line;
loop@+  begin get_next;
@y
@p function flashtex_skip_run(@!l:integer):integer; external;
procedure pass_text;
label done;
var l:integer; {level of $\.{\\if}\ldots\.{\\fi}$ nesting}
@!save_scanner_status:small_number; {|scanner_status| upon entry}
@!wn:boolean; {|write_noexpanding|, which skipping cannot change}
begin save_scanner_status:=scanner_status; scanner_status:=skipping; l:=0;
skip_line:=line; wn:=write_noexpanding;
loop@+  begin if state=token_list then if not wn then l:=flashtex_skip_run(l);
  get_next;
@z

@x [42] m.689 l.15826 - divide_scaled: one 64-bit division.
var q, r: scaled;
    sign, i: integer;
@y
var q, r, t: longinteger;
    sign: integer;
@z

@x [42] m.689 l.15842 - divide_scaled: one 64-bit division.
    q := s div m;
    r := s mod m;
    for i := 1 to dd do begin
        q := 10*q + (10*r) div m;
        r := (10*r) mod m;
    end;
@y
    t := s;
    t := t * ten_pow[dd];
    q := t div m;
    r := t mod m;
@z

@x [32f] m.794 l.19919 - sort_dest_names: the sort by a routine written by hand [11]
procedure sort_dest_names(l, r: integer); {sorts |dest_names| by names}
var i, j: integer;
    s: str_number;
    e: dest_name_entry;
begin
    i := l;
@y
function flashtex_sort_dest_names(@!l,@!r:integer):boolean; external;
procedure sort_dest_names(l, r: integer); {sorts |dest_names| by names}
label exit;
var i, j: integer;
    s: str_number;
    e: dest_name_entry;
begin
    if flashtex_sort_dest_names(l, r) then return;
    i := l;
@z

@x [32f] m.794 l.19943 - sort_dest_names: the sort by a routine written by hand [11]
    if i < r then
        sort_dest_names(i, r);
end;
@y
    if i < r then
        sort_dest_names(i, r);
exit: end;
@z

@x [53a] m.1683 - scan_general_text: a balanced text's tokens, read in place [10]
procedure scan_general_text;
label found;
@y
procedure scan_general_text;
label found, done;
@z

@x [53a] m.1683 - scan_general_text: a balanced text's tokens, read in place [10]
@!unbalance:halfword; {number of unmatched left braces}
begin s:=scanner_status; w:=warning_index; d:=def_ref;
@y
@!unbalance:halfword; {number of unmatched left braces}
@!tt:halfword; {a token read in place}
@!c:integer; {its command code}
begin s:=scanner_status; w:=warning_index; d:=def_ref;
@z

@x [53a] m.1683 - scan_general_text: a balanced text's tokens, read in place [10]
loop@+  begin get_token;
  if cur_tok<right_brace_limit then
    if cur_cmd<right_brace then incr(unbalance)
@y
loop@+  begin if not intr_rec_on then if not bm_rec_on then
    loop@+  begin if state<>token_list then goto done;
      if loc=null then goto done;
      tt:=info(loc);
      if tt>=cs_token_flag then
        begin c:=eq_type(tt-cs_token_flag);
        if c>=outer_call then goto done;
        if (c<=car_ret)and(c>=tab_mark)and(align_state=0) then goto done;
        loc:=link(loc);
        if rs_on then if not rs_seen[tt-cs_token_flag] then
          flashtex_cs_read(tt-cs_token_flag);
        end
      else  begin c:=tt div @'400;
        if c=out_param then goto done;
        if (c=tab_mark)and(align_state=0) then goto done;
        if tt<right_brace_limit then goto done;
        loc:=link(loc);
        end;
      store_new_token(tt);
      end;
  done: get_token;
  if cur_tok<right_brace_limit then
    if cur_cmd<right_brace then incr(unbalance)
@z

@x [53a] \.{\\ifcsname} - a name's characters taken from a token list by the run [14]
  repeat get_x_token;
@y
  repeat if state=token_list then p:=flashtex_name_run(p);
  get_x_token;
@z

@x [53a] \.{\\ifcsname} - ... and put in the buffer by it
m:=first; p:=link(n);
while p<>null do
@y
m:=flashtex_name_chars(n);
if m>=0 then p:=null
else  begin m:=first; p:=link(n);
  end;
while p<>null do
@z

@x enctex2.ch [54/enc\TeX] - read_buffer: what it does without \mubytein, inlined [9]
function read_buffer(var i:integer):ASCII_code;
var p: pointer;
    last_found: integer;
    last_type: integer;
begin
  mubyte_skip := 0; mubyte_token := 0;
  read_buffer := buffer[i];
@y
function read_buffer_slow(var i:integer):ASCII_code;
var p: pointer;
    last_found: integer;
    last_type: integer;
    read_buffer: ASCII_code; {the result, as enctex2.ch names it}
begin
  mubyte_skip := 0; mubyte_token := 0;
  read_buffer := buffer[i];
@z

@x enctex2.ch [54/enc\TeX] - read_buffer: what it does without \mubytein, inlined [9]
      mubyte_skip := -1;
    end;
    if mubyte_start and (i >= start) then mubyte_start := false;
    return;
  end;
exit: end;
@y
      mubyte_skip := -1;
    end;
    if mubyte_start and (i >= start) then mubyte_start := false;
    return;
  end;
exit: read_buffer_slow := read_buffer;
end;
@#
function read_buffer(var i:integer):ASCII_code;
begin if mubyte_in = 0 then
  begin mubyte_skip := 0; mubyte_token := 0;
  if mubyte_keep > 0 then mubyte_keep := 0;
  read_buffer := buffer[i];
  end
else read_buffer := read_buffer_slow(i);
end;
@z

@x [54] tex.ch's search_string: the scan by flashtex_search_pool [8]
function search_string(@!search:str_number):str_number;
label found;
var result: str_number;
@!s: str_number; {running index}
@!len: integer; {length of searched string}
begin result:=0; len:=length(search);
if len=0 then  {trivial case}
  begin result:=""; goto found;
  end
else  begin s:=search-1;  {start search with newest string below |s|; |search>1|!}
  while s>255 do  {first 256 strings depend on implementation!!}
    begin if length(s)=len then
      if str_eq_str(s,search) then
        begin result:=s; goto found;
        end;
    decr(s);
    end;
  end;
found:search_string:=result;
@y
function flashtex_search_pool(@!search:str_number;@!len:integer):str_number;
  external;
function search_string(@!search:str_number):str_number;
label found;
var result: str_number;
@!len: integer; {length of searched string}
begin result:=0; len:=length(search);
if len=0 then  {trivial case}
  begin result:=""; goto found;
  end
else result:=flashtex_search_pool(search,len);
found:search_string:=result;
@z
