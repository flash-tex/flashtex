% changes/throughput.ch -- faster routines that compute exactly what
% xetex.web's compute: the pdfTeX engine's changes/throughput.ch [1] and [3]
% (lane P6-THROUGHPUT, docs/evidence/p6-throughput-2026-09-30/ and
% docs/evidence/p6-hyperopt-2026-10-04/) [1], [3], [4], [5], [6], [7] and
% [9], hunk for hunk where xetex.web has the same text. Each change carries its proof of identity in the comment
% above it; none changes a result, a side effect or an error.
%
% XeTeX differences: a character token is t div max_char_val and t mod
% max_char_val (not @'400); get_next's external-file part has XeTeX's
% locals (c, lower, d, sup_count) and label not_exp; get_next's exit hook
% is changes/intrinsics.ch's flashtex_intr_next (while intr_rec_on), as in
% the pdfTeX engine, so the tokens read in place [4]-[7] are read so only
% while no recording is in progress (intr_rec_on false; a verify check is
% a recording too); XeTeX has no read-set hook (the pdfTeX engine's
% changes/readset.ch) and no write_noexpanding.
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
% intrinsics hook (changes/intrinsics.ch, flashtex_intr_next). In every other case it
% calls get_next_slow on the unchanged state, which then does exactly what
% the routine did. So the two compute the same in every case.
%
% [4] pass_text: skipped tokens of a token list, read in place.
%
% pass_text skips the text of a false conditional: for each token it calls
% get_next and looks at cur_cmd (and at cur_chr for fi_or_else). Here,
% while intr_rec_on is false, a token of a token list that [3]'s fast
% path would take is read in place: loc moves on, a brace steps
% align_state as in [3], and cur_cs, cur_cmd and cur_chr are not stored. A
% control sequence whose command is fi_or_else or if_test, and every other
% token, goes to get_next, as before. So cur_cmd and cur_chr hold what
% pass_text's own get_next would have left whenever they are read:
% pass_text reads them only right after get_next, and it leaves with the
% three set by the get_next of the fi_or_else that ends it. Nothing between
% two tokens reads them: the loop runs no other code, and get_next's exit
% hook runs only while intr_rec_on, when every token goes through
% get_next. A token not read in place leaves the state as get_next found
% it.
%
% [5] macro_call: a delimited argument's tokens, read in place.
%
% The section that ends a stored token with incr(m) and, when info(r) is
% not a match or end_match token (the parameter is delimited), goto
% continue, is reached with a token stored only by a fall-through of
% `Contribute the recently matched tokens...' (which aborts when s=null and
% s<>r, and otherwise leaves r=s), so there s<>null and r=s: no partial
% match of the delimiter is in effect. From continue, a token get_token
% returns that is not the delimiter's first token d=info(r), not par_token
% and not a brace takes the same steps again: the contribution does
% nothing (s=r), the \par and brace tests fail, `Store the current token'
% stores it (its space test needs info(r) to be a match token), incr(m),
% and back to continue. So here, at that point and while intr_rec_on is
% false, the following tokens of a token list that [3]'s fast path would
% take are read in place:
%   - one that is neither d, par_token nor a brace: loc moves on, and the
%     token is stored and counted as those sections do (fast_store_new_token
%     takes the same node as store_new_token: both are get_avail's code,
%     display-list hook included, and link(q) is null after either),
%     incr(m);
%   - d, par_token or a brace: [3]'s fast path is done here, with its stores
%     (cur_cs, loc, cur_cmd, cur_chr; a brace's align_state step), and
%     get_token's last step, cur_tok:=tt (cs_token_flag+cur_cs for a
%     control sequence, cur_cmd*max_char_val+cur_chr for a character: tt in
%     both cases); then the scan goes on right after continue's get_token
%     (found1).
% Any other token, and the end of a list, goes to continue, as before:
% get_token reads it from the unchanged state. For a token stored in place,
% cur_cs, cur_cmd, cur_chr and cur_tok are not stored: nothing reads them
% before the next token sets all four. get_token's
% no_new_control_sequence:=false ... true is not done for a token read in
% place; it is true outside get_token and \csname's own lookup, so the pair
% changes nothing here. An undelimited parameter never reaches the loop.
%
% [6] macro_call: a group's tokens read in place.
%
% The loop that copies a braced argument token by token does, per token,
% fast_store_new_token, then get_token. A token of a token list that [3]'s
% fast path would take (and intr_rec_on false) is here read in place,
% except par_token, which goes to get_token as before: loc moves on, a
% brace steps align_state, as in [3]; cur_tok is the token itself, which
% is what get_token computes from cur_cs (t-cs_token_flag) or from cur_cmd
% and cur_chr (t div max_char_val, t mod max_char_val);
% no_new_control_sequence is true, as get_token leaves it. The loop's own
% tests (par_token, the brace counts) then see the same cur_tok. cur_cs,
% cur_cmd and cur_chr are not stored for a token read in place: nothing
% reads them in the loop, and when the loop ends on a token read in place,
% which is then the right brace that closes the group, they are set to
% what get_token would have left (cur_cs=0, the brace's command and
% character). Every other token goes to get_token with the state get_token
% would have found.
%
% [7] scan_toks: a body's tokens, read in place.
%
% The same for the body of a definition or a token list that is not
% expanded: each token get_token returns that is not a brace (cur_tok <
% right_brace_limit) and whose command is not mac_param is stored
% (store_new_token(cur_tok)) and the loop goes on. While intr_rec_on is
% false, such a token of a token list that [3]'s fast path would take is
% read in place (loc moves on, fast_store_new_token as in [5]); a brace or
% a mac_param token (a character, or a control sequence whose eq_type is
% mac_param) that [3] would take is read as [3] and get_token read it, and
% the loop goes on after get_token (found1). Every other token and the end
% of a list go to get_token, as before.
%
% [10] end_token_list: a macro's argument goes free without a walk.
%
% flush_list walks a list to its last cell, counting, then puts it in front
% of avail. macro_call knows an argument's last cell and its number of cells
% (`cells') when it has made it: flashtex_param_note keeps them,
% flashtex_param_push puts them beside param_stack, and
% flashtex_param_flush(k) does with them what flush_list(param_stack[k])
% does: link(last):=avail; avail:=first; dyn_used:=dyn_used-cells. Nothing
% changes an argument's cells while it is on param_stack. The numbers are
% outside the word space and are forgotten at every restore; an argument
% without them (or while intr_churn is true) goes to flush_list.
% (src/param_tails.rs, which checks them against the walk in a debug build.)
%
% [11] macro_call: runs of an argument's tokens, copied to the free cells in
% order.
%
% fast_store_new_token takes the first cell a of avail and leaves
% avail=link(a), link(p)=a. So a run of k stored tokens takes the first k
% cells of avail, and the links between them, which macro_call would set,
% are there already: a run needs only each cell's info, then link(p) of the
% cell before the run, link(last):=null, avail, loc, and k added to m,
% cells and dyn_used. The tokens taken are those [5] (a delimited
% parameter) and [6] (a group) read in place and store, but for the ones
% that end the run: [5]'s d, par_token and braces, [6]'s par_token and the
% brace that closes the group. These, the end of the list and the end of
% avail are left for [5] and [6] as they were. state, the commands and
% par_token do not change within a run. Only while scanner_status=matching
% (then the display list's hook of get_avail does nothing) and intr_churn
% is false (its hook does nothing).
%
% [9] id_lookup: a direct-mapped index in front of the chain walk (the
% pdfTeX engine's [9]; src/csindex.rs).
%
% flashtex_csx_find(j,l) looks the name buffer[j..j+l-1] up in an index
% outside the word space (Globals' host field) that maps a fingerprint of a
% name to the location the walk returned for it before; it returns that
% location p only if the name is plain (below) and p's text in the current
% state is the name, and 0 otherwise, when the walk runs as before and
% flashtex_csx_note(j,l,p) records where it ended (found or inserted; never
% undefined_control_sequence; never for a name that is not plain).
%
% XeTeX's buffer holds code points and its pool UTF-16: a code point at or
% above "10000 is stored as two surrogates, so the walk compares the text's
% length with ll (l plus one per such code point) and str_eq_buf compares
% each such code point with two pool units. The index takes only plain
% names: l>0 and every code point below "D800 or in "E000.."FFFF (no
% surrogate, nothing above the BMP). For a plain name ll=l and str_eq_buf
% compares unit for unit, so `p's text is the name' (length(text(p))=l and
% the units equal, text(p) a pool string, >="10000) is the walk's own test
% for p, and the UTF-16 of a plain name is the name itself. A name that is
% not plain, among them a single character above "FFFF (get_next's and
% \csname's id_lookup(loc,1)), \csname's id_lookup(first,0) (its test reads
% buffer[first] when the list is empty), and every name with a character
% above "FFFF or a surrogate, is looked up by the walk alone, as before.
%
% Proof that a nonzero answer is the walk's. The walk returns the first
% location in the chain from h(name)+hash_base whose text passes its test.
% A location in the hash proper (hash_base..hash_base+hash_size-1 and the
% hash_extra region) gets its text only from the insertion, at the end of
% the chain the walk from h(name) has just searched without finding the
% name, and from primitive, which replaces that text by a string of the
% same units; a next field is set only from 0, so whatever a chain reached
% it still reaches. Two names can have the same UTF-16 (a lone surrogate
% pair "D800 "DC00 and the code point "10000) and so hash into two chains
% with one text each; but a plain name's text has no surrogate unit, and
% every name whose UTF-16 has none is plain, so no other name has a plain
% name's text. So in every state at most one such location holds a plain
% name, and it is on the walk from h(name), which returns it. The index
% holds only locations the walk returned, which are in the hash proper (the
% frozen and font-identifier locations, whose texts repeat real names, are
% never returned by it), so an index location whose text is the name is the
% walk's answer in every state: after a restore, a convergence jump, or a
% format loaded. Neither routine writes the word space.

@x xetex.web - id_lookup: a direct-mapped index in front of the chain walk [9]
@p function id_lookup(@!j,@!l:integer):pointer; {search the hash table}
label found; {go here if you found it}
var h:integer; {hash code}
@!d:integer; {number of characters in incomplete current string}
@!p:pointer; {index in |hash| array}
@!k:pointer; {index in |buffer| array}
@!ll:integer; {length in UTF16 code units}
begin @<Compute the hash code |h|@>;
p:=h+hash_base; {we start searching here; note that |0<=h<hash_prime|}
ll:=l; for d:=0 to l-1 do if buffer[j+d]>=@"10000 then incr(ll);
loop@+begin if text(p)>0 then if length(text(p))=ll then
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
procedure flashtex_param_note(@!n:integer;@!e:pointer;@!len:integer);
  external;
procedure flashtex_param_push(@!k,@!n:integer); external;
procedure flashtex_param_flush(@!k:integer); external;
function id_lookup(@!j,@!l:integer):pointer; {search the hash table}
label done, {go here when the walk has found or entered the name}
  found; {go here if you found it}
var h:integer; {hash code}
@!d:integer; {number of characters in incomplete current string}
@!p:pointer; {index in |hash| array}
@!k:pointer; {index in |buffer| array}
@!ll:integer; {length in UTF16 code units}
begin p:=flashtex_csx_find(j,l);
if p<>0 then goto found;
@<Compute the hash code |h|@>;
p:=h+hash_base; {we start searching here; note that |0<=h<hash_prime|}
ll:=l; for d:=0 to l-1 do if buffer[j+d]>=@"10000 then incr(ll);
loop@+begin if text(p)>0 then if length(text(p))=ll then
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

@x xetex.web - end_token_list: an argument goes free at once [10]
        flush_list(param_stack[param_ptr]);
@y
        flashtex_param_flush(param_ptr);
@z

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
else if intr_rec_on then flashtex_intr_next;
end;
@z

@x xetex.web - macro_call: a delimited argument's tokens, read in place [5]
procedure macro_call; {invokes a user-defined control sequence}
label exit, continue, done, done1, found;
@y
procedure macro_call; {invokes a user-defined control sequence}
label exit, continue, done, done1, done2, done3, found, found1;
@z

@x xetex.web - macro_call: tokens read in place [5] [6]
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
@!cells:integer; {the cells stored for the current parameter [10]}
@!a:pointer; {the next free cell [11]}
@!l:pointer; {the next token's cell [11]}
@!k:integer; {tokens copied [11]}
@!al:integer; {|align_state| [11]}
@z

@x xetex.web - macro_call: the arguments' last cells go with them [10]
  for m:=0 to n-1 do param_stack[param_ptr+m]:=pstack[m];
@y
  for m:=0 to n-1 do param_stack[param_ptr+m]:=pstack[m];
  flashtex_param_push(param_ptr,n);
@z

@x xetex.web - macro_call: count an argument's cells [10]
  p:=temp_head; m:=0;
  end;
@y
  p:=temp_head; m:=0; cells:=0;
  end;
@z

@x xetex.web - macro_call: a delimited argument's tokens, read in place [5]
continue: get_token; {set |cur_tok| to the next token of input}
if cur_tok=info(r) then
@y
continue: get_token; {set |cur_tok| to the next token of input}
found1: if cur_tok=info(r) then
@z

@x xetex.web - macro_call: a delimited argument's tokens, read in place [5]
incr(m);
if info(r)>end_match_token then goto continue;
if info(r)<match_token then goto continue;
@y
incr(m);
if (info(r)>end_match_token)or(info(r)<match_token) then
  begin if not intr_rec_on then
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
          cur_tok:=tt; goto found1;
          end;
        loc:=link(loc);
        end
      else  begin c:=tt div max_char_val;
        if c=out_param then goto continue;
        if (c=tab_mark)and(align_state=0) then goto continue;
        if (tt=d)or(tt<right_brace_limit) then
          begin cur_cs:=0; loc:=link(loc); cur_cmd:=c;
          cur_chr:=tt mod max_char_val;
          if c=left_brace then incr(align_state)
          else if c=right_brace then decr(align_state);
          cur_tok:=tt; goto found1;
          end;
        loc:=link(loc);
        end;
      fast_store_new_token(tt); incr(cells); incr(m);
      if avail<>null then if scanner_status=matching then if not intr_churn then
        begin a:=avail; l:=loc; k:=0; al:=align_state; link(p):=a;
        while (l<>null)and(a<>null) do
          begin tt:=info(l);
          if tt>=cs_token_flag then
            begin c:=eq_type(tt-cs_token_flag);
            if c>=outer_call then goto done2;
            if (c<=car_ret)and(c>=tab_mark)and(al=0) then goto done2;
            if (tt=d)or(tt=par_token) then goto done2;
            end
          else  begin if tt<right_brace_limit then goto done2;
            if tt=d then goto done2;
            c:=tt div max_char_val;
            if c=out_param then goto done2;
            if (c=tab_mark)and(al=0) then goto done2;
            end;
          info(a):=tt; p:=a; a:=link(a); l:=link(l); incr(k);
          end;
        done2: link(p):=null; avail:=a; loc:=l;
        m:=m+k; cells:=cells+k; dyn_used:=dyn_used+k;
        end;
      end;
    end;
  goto continue;
  end;
@z

@x xetex.web - macro_call: count an argument's cells [10]
store_new_token(cur_tok);
end

@ A slightly subtle point arises here: When the parameter delimiter ends
@y
store_new_token(cur_tok); incr(cells);
end

@ A slightly subtle point arises here: When the parameter delimiter ends
@z

@x xetex.web - macro_call: count an argument's cells [10]
    repeat store_new_token(info(t)); incr(m); u:=link(t); v:=s;
@y
    repeat store_new_token(info(t)); incr(cells); incr(m); u:=link(t); v:=s;
@z

@x xetex.web - macro_call: a group's tokens read in place [6]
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
begin unbalance:=1;
@^inner loop@>
loop@+  begin fast_store_new_token(cur_tok); incr(cells);
  if state=token_list then if not intr_rec_on then if avail<>null then
    if scanner_status=matching then if not intr_churn then
      begin a:=avail; l:=loc; k:=0; al:=align_state; link(p):=a;
      while (l<>null)and(a<>null) do
        begin tt:=info(l);
        if tt>=cs_token_flag then
          begin if tt=par_token then goto done3;
          c:=eq_type(tt-cs_token_flag);
          if c>=outer_call then goto done3;
          if (c<=car_ret)and(c>=tab_mark)and(al=0) then goto done3;
          end
        else if tt<right_brace_limit then
          begin if tt<left_brace_limit then
            begin incr(unbalance); incr(al);
            end
          else  begin if unbalance=1 then goto done3;
            decr(unbalance); decr(al);
            end;
          end
        else  begin c:=tt div max_char_val;
          if c=out_param then goto done3;
          if (c=tab_mark)and(al=0) then goto done3;
          end;
        info(a):=tt; p:=a; a:=link(a); l:=link(l); incr(k);
        end;
      done3: link(p):=null; avail:=a; loc:=l; align_state:=al;
      cells:=cells+k; dyn_used:=dyn_used+k;
      if k>0 then no_new_control_sequence:=true;
      end;
  in_place:=false;
  if state=token_list then if loc<>null then if not intr_rec_on then
    begin ft:=info(loc);
    if ft>=cs_token_flag then
      begin if ft<>par_token then
        begin fq:=ft-cs_token_flag; fc:=eq_type(fq);
        if (fc<outer_call)and((fc>car_ret)or(fc<tab_mark)or(align_state<>0)) then
          begin loc:=link(loc); in_place:=true;
          end;
        end;
      end
    else  begin fc:=ft div max_char_val;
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
  begin cur_cs:=0; cur_cmd:=cur_tok div max_char_val;
  cur_chr:=cur_tok mod max_char_val;
  end;
rbrace_ptr:=p; store_new_token(cur_tok); incr(cells);
end
@z

@x xetex.web - macro_call: an argument's last cell and length [10]
  p:=link(temp_head); pstack[n]:=link(p); free_avail(p);
  end
else pstack[n]:=link(temp_head);
incr(n);
@y
  p:=link(temp_head); pstack[n]:=link(p); free_avail(p);
  flashtex_param_note(n,rbrace_ptr,cells-2);
  end
else  begin pstack[n]:=link(temp_head); flashtex_param_note(n,p,cells);
  end;
incr(n);
@z

@x xetex.web - scan_toks: a body's tokens, read in place [7]
label found,continue,done,done1,done2;
@y
label found,continue,done,done1,done2,done3,found1;
@z

@x xetex.web - scan_toks: a body's tokens, read in place [7]
@!hash_brace:halfword; {possible `\.{\#\{}' token}
@y
@!hash_brace:halfword; {possible `\.{\#\{}' token}
@!tt:halfword; {a token read in place}
@!c:integer; {its command code}
@z

@x xetex.web - scan_toks: a body's tokens, read in place [7]
loop@+  begin if xpand then @<Expand the next part of the input@>
  else  begin intr_weak:=true; get_token; intr_weak:=false;
    end;
@y
loop@+  begin if xpand then @<Expand the next part of the input@>
  else begin if not intr_rec_on then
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
            cur_tok:=tt; goto found1;
            end;
          loc:=link(loc);
          end
        else  begin c:=tt div max_char_val;
          if c=out_param then goto done3;
          if (c=tab_mark)and(align_state=0) then goto done3;
          if (tt<right_brace_limit)or(c=mac_param) then
            begin cur_cs:=0; loc:=link(loc); cur_cmd:=c;
            cur_chr:=tt mod max_char_val;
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

@x xetex.web - pass_text: skipped tokens of a token list, read in place [4]
@p procedure pass_text;
label done;
var l:integer; {level of $\.{\\if}\ldots\.{\\fi}$ nesting}
@!save_scanner_status:small_number; {|scanner_status| upon entry}
begin save_scanner_status:=scanner_status; scanner_status:=skipping; l:=0;
skip_line:=line;
loop@+  begin get_next;
@y
@p procedure pass_text;
label done, continue;
var l:integer; {level of $\.{\\if}\ldots\.{\\fi}$ nesting}
@!save_scanner_status:small_number; {|scanner_status| upon entry}
@!t:halfword; {a token}
@!q:pointer; {the control sequence of |t|}
@!c:integer; {its command code}
begin save_scanner_status:=scanner_status; scanner_status:=skipping; l:=0;
skip_line:=line;
loop@+  begin continue:
  if state=token_list then if loc<>null then if not intr_rec_on then
    begin t:=info(loc);
    if t>=cs_token_flag then
      begin q:=t-cs_token_flag; c:=eq_type(q);
      if (c<outer_call)and((c>car_ret)or(c<tab_mark)or(align_state<>0)) then
        begin if (c<>fi_or_else)and(c<>if_test) then
          begin loc:=link(loc);
          goto continue;
          end;
        end;
      end
    else  begin c:=t div max_char_val;
      if (c<>out_param)and((c<>tab_mark)or(align_state<>0)) then
        begin loc:=link(loc);
        if c=left_brace then incr(align_state)
        else if c=right_brace then decr(align_state);
        goto continue;
        end;
      end;
    end;
  get_next;
@z
