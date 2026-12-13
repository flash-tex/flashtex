% changes/throughput.ch -- faster routines that compute exactly what
% xetex.web's compute: the pdfTeX engine's changes/throughput.ch [1] and [3]
% (lane P6-THROUGHPUT, docs/evidence/p6-throughput-2026-09-30/ and
% docs/evidence/p6-hyperopt-2026-10-04/), hunk for hunk where xetex.web has
% the same text. Each change carries its proof of identity in the comment
% above it; none changes a result, a side effect or an error.
%
% XeTeX differences: a character token is t div max_char_val (not @'400);
% get_next's external-file part has XeTeX's locals (c, lower, d, sup_count)
% and label not_exp; get_next's exit hook is changes/intrinsics.ch's
% kind 18 (flashtex_intr_op(18,0,0,0) while intr_verify_on); XeTeX has no
% read-set hook (the pdfTeX engine's changes/readset.ch).
%
% [1] get_next: the external-file part out of line.
%
% get_next runs once per token, and nearly all tokens of a LaTeX run come
% from token lists. Its external-file part (reading characters, scanning
% control-sequence names, moving to the next line) is most of its code. So
% that part becomes the function get_next_file, with the same statements
% in the same order, and get_next calls it. Its three ways out are its
% result: 0 for its `goto restart' (get_next goes to restart), 1 for its
% `return' (a \read line has finished: get_next returns), 2 for falling
% through (get_next goes on to the alignment test). Its locals k, cat, c,
% lower, d, sup_count are the ones get_next declared for it; the
% token-list part uses only t; both parts assign each local before reading
% it, so where they live changes nothing. Nothing else refers to the labels
% switch, reswitch, start_cs, found and not_exp.
%
% [3] get_next: a fast path for a token list's next token.
%
% Most tokens of a LaTeX run come from a token list, and get_next's
% prologue and epilogue (the register pairs, the constants its restart loop
% keeps) cost as much as its token-list part. So get_next becomes a small
% routine, inlined into its callers (web2rust-default.args: --inline
% get_next=always), that handles the common cases itself and leaves the
% rest, unchanged, to get_next_slow (the routine of [1], renamed; --inline
% get_next_slow=never). The fast path handles a token from a token list
% (state=token_list, loc<>null) that is
%   - a control sequence whose eq_type is below outer_call (so not outer and
%     not dont_expand) and is not tab_mark..car_ret while align_state=0, or
%   - a character token whose command is not out_param (which expands a
%     parameter) and is not tab_mark while align_state=0 (a character token's
%     command is at most car_ret=out_param only for those two).
% It decides from mem[loc] and eqtb[t-cs_token_flag] alone (the same reads
% [1]'s routine makes, before the stores), changing nothing, and in those
% cases does exactly what [1]'s routine does for them: for a control
% sequence cur_cs, loc, cur_cmd, cur_chr; for a character cur_cs:=0, loc,
% cur_cmd, cur_chr and the align_state step of a brace; the alignment test
% does not apply (its condition is excluded above); then the exit's
% intrinsics hook (changes/intrinsics.ch, kind 18). In every other case it
% calls get_next_slow on the unchanged state, which then does exactly what
% the routine did. So the two compute the same in every case.

@x xetex.web - get_next: the external-file part out of line [1]
@p procedure get_next; {sets |cur_cmd|, |cur_chr|, |cur_cs| to next token}
label restart, {go here to get the next input token}
  switch, {go here to eat the next character from a file}
  reswitch, {go here to digest it again}
  start_cs, {go here to start looking for a control sequence}
  found, {go here when a control sequence has been found}
  not_exp, {go here when ^^ turned out not to start an expanded code}
  exit; {go here when the next input token has been got}
var k:0..buf_size; {an index into |buffer|}
@!t:halfword; {a token}
@!cat:0..max_char_code; {|cat_code(cur_chr)|, usually}
@!c:UnicodeScalar; {constituent of a possible expanded code}
@!lower:UTF16_code; {lower surrogate of a possible UTF-16 compound}
@!d:small_number; {number of excess characters in an expanded code}
@!sup_count:small_number; {number of identical |sup_mark| characters}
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
  not_exp, {go here when ^^ turned out not to start an expanded code}
  exit; {go here when the next input token has been got}
var k:0..buf_size; {an index into |buffer|}
@!cat:0..max_char_code; {|cat_code(cur_chr)|, usually}
@!c:UnicodeScalar; {constituent of a possible expanded code}
@!lower:UTF16_code; {lower surrogate of a possible UTF-16 compound}
@!d:small_number; {number of excess characters in an expanded code}
@!sup_count:small_number; {number of identical |sup_mark| characters}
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

@x after changes/intrinsics.ch - get_next: a fast path for a token list's next token [3]
exit: if intr_verify_on then flashtex_intr_op(18,0,0,0);
end;
@y
exit: if intr_verify_on then flashtex_intr_op(18,0,0,0);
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
    if (c>=outer_call)or((c<=car_ret)and(c>=tab_mark)and(align_state=0)) then
      c:=-1
    else  begin cur_cs:=q; loc:=n; cur_cmd:=c; cur_chr:=e;
      end;
    end
  else  begin c:=t div max_char_val;
    if (c=out_param)or((c=tab_mark)and(align_state=0)) then c:=-1
    else  begin cur_cs:=0; loc:=n; cur_cmd:=c; cur_chr:=t mod max_char_val;
      if c=left_brace then incr(align_state)
      else if c=right_brace then decr(align_state);
      end;
    end;
  end;
if c<0 then get_next_slow
else if intr_verify_on then flashtex_intr_op(18,0,0,0);
end;
@z
