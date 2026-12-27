% changes/boxmemo.ch -- BOX-MEMO: guarded replay of macro calls that typeset
% only what they throw away (docs/design/engine-v2/BOX-MEMO.md, lane
% P6-INFDESC-PAGE). Applied last; its @x lines match the text the earlier
% change files leave.
%
% Nothing here changes what the program computes. Every hook is behind
% |bm_on| (the feature is switched on: |FLASHTEX_BOXMEMO|) or |bm_rec_on|
% (a recording is in progress), both false unless the driver switched the
% feature on, and calls the hand-written module src/boxmemo.rs:
%
% * |macro_call|, once the body and its arguments are fed to the scanner:
%   a registered macro (|bm_cand|) that |big_switch|'s |get_x_token| calls
%   itself (|bm_at_switch|, and no |expand| in progress: so |main_control|
%   executes all of the body; unlike D9's |intr_at_switch|, an expansion
%   such as a \.{\fi} before it in the same |get_x_token| does not count) is offered to |flashtex_bm_call|, which either
%   replays a recorded call whose key holds -- it pops the body with
%   |end_token_list| and makes the recorded assignments through
%   |eq_define| & co., exactly what |main_control| executing the body would
%   leave -- or starts a recording, or does nothing.
%
% * |get_next|, once it has popped a used-up token list: a recording whose
%   last level that was, popped by |big_switch|'s own |get_x_token| (no
%   |expand| in progress and no macro's parameters being scanned), ends
%   there (|flashtex_bm_popped|), before the token after the call is read.
%
% * |bm_rec_on|: the recording's observers. The control sequences read
%   (|get_next|, |\csname|, |\ifcsname|, the active character a math
%   character of math code |"8000| stands for), the assignments and groups
%   (|eq_define|, |eq_word_define|, |geq_define|, |geq_word_define|, e-TeX's
%   |sa_def| family, |new_save_level|, |unsave|, |save_for_after|), the box
%   registers fetched,
%   the commands, expansions and internal quantities, conditionals popped,
%   the names printed (|print_cs|, |sprint_cs|: \.{\\string}, \.{\\meaning},
%   \.{\\detokenize}), and |prepare_mag|; src/boxmemo.rs abandons the recording at anything
%   outside its model. While a recording is in progress, the tokens that
%   changes/throughput.ch reads in place ([5] a delimited argument, [6] a
%   group, [7] a definition's body) are read so only where
%   |flashtex_bm_quiet| says |flashtex_bm_next| would have nothing to do
%   for them (a character, or a control sequence whose meaning the key
%   already holds, at the body's level or above); every other token goes
%   through |get_next| as before those changes, so that |flashtex_bm_next|
%   sees each control sequence that matters. [4] (skipped conditional
%   text) reads none in place during a recording, and [10] tests
%   |bm_rec_on| itself.
%   A control sequence |get_next| delivers to a caller that looks only at
%   the token (|intr_weak|, |matching|, |skipping|) is keyed by whether it
%   is \.{\\outer}, a \.\# or an alignment tab, or an \.{\\if} or \.{\\fi}
%   (BOX-MEMO.md \S17).
%
% * |bm_font_version|, |bm_hyph_version|: a fresh number whenever a loaded
%   font's parameters or the hyphenation exceptions change, so that a key
%   naming a version names one state of those arrays. A font made
%   (|read_font_info|, pdfTeX's expanded, letter-spaced and copied fonts)
%   at a number where another font was made before, in another timeline of
%   the incremental engine, is a change too (|flashtex_bm_font_new|, which
%   is given the font and the first word of |font_info| made for it: the
%   words from there to |fmem_ptr| are the font's own).
%   Which stretched fonts line breaking has made so far
%   (|flashtex_bm_font_stretched|, |flashtex_bm_font_set| with $-4$) matters
%   only to a recording that breaks lines with one (|flashtex_bm_stretch|);
%   a font's limits (|flashtex_bm_font_limits|) to every one.
%   A font identifier's name (|font_id_text|, which \.{\\string},
%   \.{\\meaning} and every printed token list show for the token
%   \.{\\the\\font} makes) is part of that state too: \.{\\font} of a
%   font loaded before gives it the new identifier's name
%   (|flashtex_bm_font_named|).
%
% GPL-2.0-or-later, like the rest of crates/flashtex-engine.

@x pdftex.web l.3293 - a box node a recording frees may be one of its holes or copies
begin node_size(p):=s; link(p):=empty_flag;
@y
begin if s=box_node_size then if bm_rec_on then flashtex_bm_free_box(p);
node_size(p):=s; link(p):=empty_flag;
@z

@x pdftex.web l.4513 (after changes/lineshift.ch) - a list freed takes BOX-MEMO's meanings found equal to it
  begin ls_free(p); flush_list(p);
@y
  begin ls_free(p); if bm_on then flashtex_bm_freed(p);
  flush_list(p);
@z

@x pdftex.web l.5044 - a recording that leaves its own semantic level is abandoned there
begin free_avail(head); decr(nest_ptr); cur_list:=nest[nest_ptr];
@y
begin free_avail(head); decr(nest_ptr); cur_list:=nest[nest_ptr];
if bm_rec_on then flashtex_bm_pop_nest;
@z

@x pdftex.web l.6585 (after changes/readset.ch) - a name looked up is a read, found or not
found: if rs_on then flashtex_id_read(j,l,p);
@y
found: if rs_on then flashtex_id_read(j,l,p);
if bm_rec_on then flashtex_bm_id(j,l,p);
@z

@x pdftex.web l.6601 (after changes/intrinsics.ch) - a new control sequence may be registered
if intr_on then flashtex_intr_new_cs(p);
@y
if intr_on then flashtex_intr_new_cs(p);
if bm_on then flashtex_bm_new_cs(p);
@z

@x pdftex.web l.6686 (after changes/enctex2.ch) - a name a recording prints is part of its key
procedure print_cs(@!p:integer); {prints a purported control sequence}
var q: pointer;
    s: str_number;
begin
@y
procedure print_cs(@!p:integer); {prints a purported control sequence}
var q: pointer;
    s: str_number;
begin if bm_rec_on then flashtex_bm_print_cs(p);
@z

@x pdftex.web l.6712 - ... by either printing procedure
procedure sprint_cs(@!p:pointer); {prints a control sequence}
begin if p<hash_base then
@y
procedure sprint_cs(@!p:pointer); {prints a control sequence}
begin if bm_rec_on then flashtex_bm_print_cs(p);
if p<hash_base then
@z

@x pdftex.web l.7122 (after changes/intrinsics.ch) - a recorded run opens a group
begin if intr_rec_on then flashtex_intr_group(c);
@y
begin if intr_rec_on then flashtex_intr_group(c);
if bm_rec_on then flashtex_bm_group(c);
@z

@x pdftex.web l.7183 (after changes/intrinsics.ch) - |eq_define| is recorded
begin if intr_rec_on then flashtex_intr_def(p,t,e,0);
@y
begin if intr_rec_on then flashtex_intr_def(p,t,e,0);
if bm_rec_on then flashtex_bm_def(p,t,e,0);
@z

@x pdftex.web l.7200 (after changes/intrinsics.ch) - |eq_word_define| is recorded
begin if intr_rec_on then flashtex_intr_def(p,0,w,1);
@y
begin if intr_rec_on then flashtex_intr_def(p,0,w,1);
if bm_rec_on then flashtex_bm_def(p,0,w,1);
@z

@x pdftex.web l.7219 (after changes/intrinsics.ch) - |geq_define| is recorded
begin if intr_rec_on then flashtex_intr_def(p,t,e,2);
@y
begin if intr_rec_on then flashtex_intr_def(p,t,e,2);
if bm_rec_on then flashtex_bm_def(p,t,e,2);
@z

@x pdftex.web l.7227 (after changes/intrinsics.ch) - |geq_word_define| is recorded
begin if intr_rec_on then flashtex_intr_def(p,0,w,3);
@y
begin if intr_rec_on then flashtex_intr_def(p,0,w,3);
if bm_rec_on then flashtex_bm_def(p,0,w,3);
@z

@x pdftex.web l.7236 - an \.{\\aftergroup} token saved at a recorded call's own level is part of it
begin if cur_level>level_one then
  begin check_full_save_stack;
  save_type(save_ptr):=insert_token; save_level(save_ptr):=level_zero;
@y
begin if bm_rec_on then flashtex_bm_after(t);
if cur_level>level_one then
  begin check_full_save_stack;
  save_type(save_ptr):=insert_token; save_level(save_ptr):=level_zero;
@z

@x pdftex.web l.7257 (after changes/intrinsics.ch) - a recorded run closes a group
begin if intr_rec_on then flashtex_intr_unsave;
@y
begin if intr_rec_on then flashtex_intr_unsave;
if bm_rec_on then flashtex_bm_unsave;
@z

@x pdftex.web l.7349 - \.{true} dimensions read and set |mag_set|
@p procedure prepare_mag;
begin if (mag_set>0)and(mag<>mag_set) then
@y
@p procedure prepare_mag;
begin if bm_rec_on then flashtex_bm_abort(1);
if (mag_set>0)and(mag<>mag_set) then
@z

@x pdftex.web l.8276 (after locnull-optimize.ch, unbalanced-braces.ch) - a span's token-list level F popped here is gone
begin while (loc=null)and(token_type<>v_template)
            and(token_type<>output_text) do
  end_token_list; {conserve stack space}
@y
begin while (loc=null)and(token_type<>v_template)
            and(token_type<>output_text) do
  begin if bm_rec_on then flashtex_bm_list_ended;
  end_token_list; {conserve stack space}
  end;
@z

@x pdftex.web l.8518 (after changes/throughput.ch) - every token a recording reads is reported
exit: if intr_rec_on then flashtex_intr_next;
end;
@y
exit: if intr_rec_on then flashtex_intr_next;
if bm_rec_on then flashtex_bm_next;
end;
@z

@x changes/throughput.ch [3] - ... on the fast path too
if c<0 then get_next_slow
else if intr_rec_on then flashtex_intr_next;
@y
if c<0 then get_next_slow
else begin if intr_rec_on then flashtex_intr_next;
  if bm_rec_on then flashtex_bm_next;
  end;
@z

@x pdftex.web l.8527 (after changes/intrinsics.ch) - ... and one that ends an alignment entry (#2183)
if cur_cmd<=car_ret then if cur_cmd>=tab_mark then if align_state=0 then
  begin if intr_rec_on then flashtex_intr_next;
@y
if cur_cmd<=car_ret then if cur_cmd>=tab_mark then if align_state=0 then
  begin if intr_rec_on then flashtex_intr_next;
  if bm_rec_on then flashtex_bm_next;
@z

@x pdftex.web l.8764 - a recording ends where |big_switch|'s |get_x_token| leaves its last level
  end_token_list; goto restart; {resume previous level}
@y
  end_token_list;
  if intr_rec_on then flashtex_intr_popped; {an intrinsic's read past its call}
  if bm_rec_on then flashtex_bm_popped;
  goto restart; {resume previous level}
@z

@x pdftex.web l.8782 (after changes/intrinsics.ch) - ... and a parameter's |out_param|: a caller's list would land at the recording's own level (#2198)
begin if intr_rec_on then flashtex_intr_next;
begin_token_list(param_stack[param_start+cur_chr-1],parameter);
@y
begin if intr_rec_on then flashtex_intr_next;
if bm_rec_on then flashtex_bm_next;
begin_token_list(param_stack[param_start+cur_chr-1],parameter);
@z

@x pdftex.web l.8836 (after changes/intrinsics.ch) - ... and the end of a file: its \.{\\everyeof} would land at the recording's own level (#2199)
      if intr_rec_on then flashtex_intr_next;
      begin_token_list(every_eof,every_eof_text); goto restart;
@y
      if intr_rec_on then flashtex_intr_next;
      if bm_rec_on then flashtex_bm_next;
      begin_token_list(every_eof,every_eof_text); goto restart;
@z

@x pdftex.web l.8836 - a span's recording keeps each line its file level reads
  begin if input_ln(cur_file,true) then {not end of file}
    firm_up_the_line {this sets |limit|}
@y
  begin if input_ln(cur_file,true) then {not end of file}
    begin firm_up_the_line; {this sets |limit|}
    if bm_rec_on then flashtex_bm_line_read;
    end
@z

@x pdftex.web l.8845 (after changes/intrinsics.ch)
    if intr_rec_on then flashtex_intr_next;
    begin_token_list(every_eof,every_eof_text); goto restart;
@y
    if intr_rec_on then flashtex_intr_next;
    if bm_rec_on then flashtex_bm_next;
    begin_token_list(every_eof,every_eof_text); goto restart;
@z

@x pdftex.web l.8961 (after changes/intrinsics.ch) - every expansion a recording makes is checked
reswitch: intr_at_switch:=false;
if intr_rec_on then flashtex_intr_expand;
@y
reswitch: intr_at_switch:=false;
if intr_rec_on then flashtex_intr_expand;
if bm_rec_on then flashtex_bm_expand;
@z

@x pdftex.web l.9010 - \.{\\noexpand}'s token: only that it is a macro matters, not which
get_token; scanner_status:=save_scanner_status; t:=cur_tok;
@y
bm_weak:=true; get_token; bm_weak:=false;
scanner_status:=save_scanner_status; t:=cur_tok;
@z

@x pdftex.web l.9117 (after changes/intrinsics.ch) - \.{\\csname} reads the meaning it tests
if intr_rec_on then flashtex_intr_read(cur_cs);
if eq_type(cur_cs)=undefined_cs then
@y
if intr_rec_on then flashtex_intr_read(cur_cs);
if bm_rec_on then flashtex_bm_read(cur_cs);
if eq_type(cur_cs)=undefined_cs then
@z

@x pdftex.web l.9349 - a registered macro may be replayed once its body is fed
@<Feed the macro body and its parameters to the scanner@>;
exit:scanner_status:=save_scanner_status; warning_index:=save_warning_index;
@y
@<Feed the macro body and its parameters to the scanner@>;
if bm_on then if bm_at_switch then if expand_depth_count=0 then
  if bm_cand[warning_index] then
    flashtex_bm_call(n,save_scanner_status,save_warning_index);
exit:scanner_status:=save_scanner_status; warning_index:=save_warning_index;
@z

@x pdftex.web l.9358 (after locnull-optimize.ch, unbalanced-braces.ch) - ... and here, before a macro at its place
while (loc=null)and(token_type<>v_template)
      and(token_type<>output_text) do
  end_token_list; {conserve stack space}
@y
while (loc=null)and(token_type<>v_template)
      and(token_type<>output_text) do
  begin if bm_rec_on then flashtex_bm_list_ended;
  end_token_list; {conserve stack space}
  end;
@z

@x changes/throughput.ch [5] - a recording reads in place only the tokens |flashtex_bm_next| would let pass
  begin if not intr_rec_on then if not write_noexpanding then
    begin d:=info(r);
@y
  begin if not intr_rec_on then if not write_noexpanding then if bm_rec_on then
    @<Read in place the tokens of a delimited argument that |flashtex_bm_quiet| passes@>;
  if not intr_rec_on then if not write_noexpanding then
    begin d:=info(r);
@z

@x changes/throughput.ch [6] - ... and of a group
  if state=token_list then if loc<>null then if not intr_rec_on then
    if not wn then
    begin ft:=info(loc);
@y
  if state=token_list then if loc<>null then if not(intr_rec_on or bm_rec_on)or
      ((not intr_rec_on)and flashtex_bm_quiet(info(loc))) then
    if not wn then
    begin ft:=info(loc);
@z

@x pdftex.web l.9740 (after changes/intrinsics.ch) - a recording fetches an internal quantity
if intr_rec_on then flashtex_intr_internal;
@y
if intr_rec_on then flashtex_intr_internal;
if bm_rec_on then flashtex_bm_internal;
@z

@x pdftex.web l.9787 - ... and its token register reads
    if m=mem_bot then
      begin scan_register_num;
      if cur_val<256 then cur_val:=equiv(toks_base+cur_val)
@y
    if m=mem_bot then
      begin scan_register_num;
      if bm_rec_on then flashtex_bm_reg_read(tok_val,cur_val);
      if cur_val<256 then cur_val:=equiv(toks_base+cur_val)
@z

@x pdftex.web l.9795
    else cur_val:=sa_ptr(m)
  else cur_val:=equiv(m);
  cur_val_level:=tok_val;
@y
    else  begin if bm_rec_on then flashtex_bm_sa_read(m);
      cur_val:=sa_ptr(m);
      end
  else cur_val:=equiv(m);
  cur_val_level:=tok_val;
@z

@x pdftex.web l.9952 - a box register's dimension read by a recording
begin scan_register_num; fetch_box(q);
if q=null then cur_val:=0 @+else cur_val:=mem[q+m].sc;
@y
begin scan_register_num; fetch_box(q);
if bm_rec_on then flashtex_bm_box_use(cur_val,1);
if q=null then cur_val:=0 @+else cur_val:=mem[q+m].sc;
@z

@x pdftex.web l.10098 - a recording's register reads are part of its key
begin if (m<mem_bot)or(m>lo_mem_stat_max) then
  begin cur_val_level:=sa_type(m);
@y
begin if (m<mem_bot)or(m>lo_mem_stat_max) then
  begin if bm_rec_on then flashtex_bm_sa_read(m);
  cur_val_level:=sa_type(m);
@z

@x pdftex.web l.10103
else  begin scan_register_num; cur_val_level:=m-mem_bot;
@y
else  begin scan_register_num; cur_val_level:=m-mem_bot;
  if bm_rec_on then flashtex_bm_reg_read(cur_val_level,cur_val);
@z

@x changes/throughput.ch [7] - ... and of a body
  else begin if not intr_rec_on then if not write_noexpanding then
      loop@+  begin if state<>token_list then goto done3;
@y
  else begin if not intr_rec_on then if not write_noexpanding then if bm_rec_on then
      @<Read in place the tokens of a body that |flashtex_bm_quiet| passes@>;
    if not intr_rec_on then if not write_noexpanding then
      loop@+  begin if state<>token_list then goto done3;
@z

@x pdftex.web l.11609 - a recording's \.{\read} takes a line of a file it opened
begin_file_reading; name:=m+1;
@y
if bm_rec_on then flashtex_bm_read_ln(m);
begin_file_reading; name:=m+1;
@z

@x changes/throughput.ch [4] - ... and the skipped text of a conditional
  if state=token_list then if loc<>null then if not intr_rec_on then
    if not wn then
    begin t:=info(loc);
@y
  if state=token_list then if loc<>null then if not(intr_rec_on or bm_rec_on) then
    if not wn then
    begin t:=info(loc);
@z

@x pdftex.web l.11842 (after changes/intrinsics.ch) - a recording never ends a conditional it did not begin
begin if intr_rec_on then flashtex_intr_pop_cond;
@y
begin if intr_rec_on then flashtex_intr_pop_cond;
if bm_rec_on then flashtex_bm_pop_cond;
@z

@x changes/web2c-run.ch - \.{\ifeof} in a recording asks only about streams
if_eof_code: begin scan_four_bit_int_or_18;
@y
if_eof_code: begin scan_four_bit_int_or_18;
  if bm_rec_on then flashtex_bm_eof(cur_val);
@z

@x pdftex.web l.11983 - a box register's kind tested by a recording
begin scan_register_num; fetch_box(p);
if this_if=if_void_code then b:=(p=null)
@y
begin scan_register_num; fetch_box(p);
if bm_rec_on then flashtex_bm_box_use(cur_val,2);
if this_if=if_void_code then b:=(p=null)
@z

@x pdftex.web l.13113 - a font made is named in the fonts' version when its number named another font before
done: if file_opened then b_close(tfm_file);
read_font_info:=g;
@y
done: if file_opened then b_close(tfm_file);
if bm_on then if g<>null_font then
  flashtex_bm_font_new(g,char_base[g]+font_bc[g]);
read_font_info:=g;
@z

@x pdftex.web l.13529 - a parameter read that adds parameters to the last font makes the fonts' next version
font_info[fmem_ptr].sc:=0; incr(fmem_ptr); incr(font_params[f]);
until n=font_params[f];
@y
font_info[fmem_ptr].sc:=0; incr(fmem_ptr); incr(font_params[f]);
until n=font_params[f];
if bm_on then flashtex_bm_font_set(-2, f, n, 0);
@z

@x pdftex.web l.17462 - ... and so is an expanded font made from another (its widths, italic corrections and kerns are its own, the rest its parent's)
    auto_expand_font := k;
@y
    if bm_on then flashtex_bm_font_stretched(k,width_base[k]);
    auto_expand_font := k;
@z

@x pdftex.web l.17591 - an expanded font linked into a font's list changes the fonts' version, and a recording that does it is abandoned (the links are no operation a replay makes)
    k := load_expand_font(f, e);
    pdf_font_elink[k] := pdf_font_elink[f];
    pdf_font_elink[f] := k;
@y
    if bm_rec_on then flashtex_bm_abort(2);
    k := load_expand_font(f, e);
    pdf_font_elink[k] := pdf_font_elink[f];
    pdf_font_elink[f] := k;
    if bm_on then flashtex_bm_font_set(-4, f, k, e);
@z

@x pdftex.web l.17609 - a recording that breaks lines with a stretched font depends on the ones made so far
    expand_font := get_expand_font(f, e);
end;
@y
    if bm_rec_on then flashtex_bm_stretch;
    expand_font := get_expand_font(f, e);
end;
@z

@x pdftex.web l.17624 - a font's limits are named in the fonts' version
        pdf_font_expand_ratio[f] := expand_ratio;
end;
@y
        pdf_font_expand_ratio[f] := expand_ratio;
    if bm_on then flashtex_bm_font_limits(f);
end;
@z

@x pdftex.web l.17816 - ... a letter-spaced one
    letter_space_font := k;
@y
    if bm_on then flashtex_bm_font_new(k,char_base[k]+font_bc[k]);
    letter_space_font := k;
@z

@x pdftex.web l.17839 - a font identifier's name is part of the fonts' version: a letter-spaced font's
    equiv(u):=f; eqtb[font_id_base+f]:=eqtb[u]; font_id_text(f):=t;
end;
@y
    equiv(u):=f; if bm_on then flashtex_bm_font_named(f,t);
    eqtb[font_id_base+f]:=eqtb[u]; font_id_text(f):=t;
end;
@z

@x pdftex.web l.17917 - ... and a copy
    copy_font_info := k;
@y
    if bm_on then flashtex_bm_font_new(k,char_base[k]+font_bc[k]);
    copy_font_info := k;
@z

@x pdftex.web l.17939 - ... a copied font's
    equiv(u):=f; eqtb[font_id_base+f]:=eqtb[u]; font_id_text(f):=t;
end;
@y
    equiv(u):=f; if bm_on then flashtex_bm_font_named(f,t);
    eqtb[font_id_base+f]:=eqtb[u]; font_id_text(f):=t;
end;
@z

@x pdftex.web l.20923 - a recording notes that it packed a box (it then set |last_badness|)
begin last_badness:=0; r:=get_node(box_node_size); type(r):=hlist_node;
@y
begin last_badness:=0; if bm_rec_on then flashtex_bm_packed;
r:=get_node(box_node_size); type(r):=hlist_node;
@z

@x pdftex.web l.21282
begin last_badness:=0; r:=get_node(box_node_size); type(r):=vlist_node;
@y
begin last_badness:=0; if bm_rec_on then flashtex_bm_packed;
r:=get_node(box_node_size); type(r):=vlist_node;
@z

@x pdftex.web l.28112 - a recording notes that it built the page (every caller: \.{\\par}, \.{\\penalty}, a box, an insertion)
begin if (link(contrib_head)=null)or output_active then return;
@y
begin if bm_rec_on then flashtex_bm_build_page;
if (link(contrib_head)=null)or output_active then return;
@z

@x pdftex.web l.28752 (after changes/intrinsics.ch) - |big_switch| ends recordings, marks its own expansions, and checks every command a recording runs
big_switch: if ckpt_request<>0 then flashtex_checkpoint_hook;
if intr_on then
  begin if intr_rec_on then flashtex_intr_switch;
  intr_at_switch:=true;
  end;
get_x_token; intr_at_switch:=false;@/
reswitch: @<Give diagnostic information, if requested@>;
if intr_rec_on then flashtex_intr_command;
@y
big_switch: if ckpt_request<>0 then flashtex_checkpoint_hook;
if intr_on then
  begin if intr_rec_on then flashtex_intr_switch;
  intr_at_switch:=true;
  end;
if bm_on then
  begin if bm_rec_on then flashtex_bm_switch;
  bm_at_switch:=true;
  end;
get_x_token; intr_at_switch:=false; bm_at_switch:=false;@/
reswitch: @<Give diagnostic information, if requested@>;
if intr_rec_on then flashtex_intr_command;
if bm_rec_on then flashtex_bm_command;
@z

@x pdftex.web l.29134 - |\ignorespaces|'s look-ahead offers the calls it expands, as |big_switch|'s |get_x_token| does
any_mode(ignore_spaces): begin
  if cur_chr = 0 then begin
    @<Get the next non-blank non-call...@>;
    goto reswitch;
  end
@y
any_mode(ignore_spaces): begin
  if cur_chr = 0 then begin
    {(not inside a recording: a body that runs \.{\ignorespaces} and whose
    level this look-ahead pops is abandoned, |flashtex_bm_popped|)}
    if bm_on and not bm_rec_on then
      begin bm_ign_stop:=false; bm_in_ign:=true;
      repeat bm_at_switch:=true; get_x_token; bm_at_switch:=false;
      until (cur_cmd<>spacer)or bm_ign_stop;
      bm_in_ign:=false; bm_ign_stop:=false;
      end
    else @<Get the next non-blank non-call...@>;
    goto reswitch;
  end
@z

@x pdftex.web l.29733 - every box context a recording makes is checked (\.{\\lastbox}, \.{\\vsplit})
@!n:halfword; {a box number}
begin case cur_chr of
@y
@!n:halfword; {a box number}
begin if bm_rec_on then flashtex_bm_begin_box;
case cur_chr of
@z

@x pdftex.web l.29735 - a box a recording moves out of its register
box_code: begin scan_register_num; fetch_box(cur_box);
  change_box(null); {the box becomes void, at the same level}
@y
box_code: begin scan_register_num; fetch_box(cur_box);
  change_box(null); {the box becomes void, at the same level}
  if bm_rec_on then flashtex_bm_box_use(cur_val,3);
@z

@x pdftex.web l.29738 - ... and a box a recording copies
copy_code: begin scan_register_num; fetch_box(q); cur_box:=copy_node_list(q);
@y
copy_code: begin scan_register_num; fetch_box(q);
  if bm_rec_on then flashtex_bm_box_use(cur_val,4);
  cur_box:=copy_node_list(q);
  if bm_rec_on then flashtex_bm_copied(cur_val,cur_box);
@z

@x pdftex.web l.29927 - a recording that starts a paragraph at its own level sets that list's |prev_graf| (|flashtex_bm_new_graf(2)|)
begin prev_graf:=0;
@y
begin if bm_rec_on then flashtex_bm_new_graf(2);
prev_graf:=0;
@z

@x pdftex.web l.29936 - a span's recording notes the paragraph it begins, before and after the page builder runs
if every_par<>null then begin_token_list(every_par,every_par_text);
if nest_ptr=1 then build_page; {put |par_skip| glue on current page}
@y
if every_par<>null then begin_token_list(every_par,every_par_text);
if bm_rec_on then flashtex_bm_new_graf(0);
if nest_ptr=1 then build_page; {put |par_skip| glue on current page}
if bm_rec_on then flashtex_bm_new_graf(1);
@z

@x pdftex.web l.29995 - a recording notes that it ended a paragraph (|end_graf| sets |error_count| to 0)
  error_count:=0;
@y
  error_count:=0; if bm_rec_on then flashtex_bm_end_graf;
@z

@x pdftex.web l.30170 - ... one whose list it copies (\.{\\unhcopy}, \.{\\unvcopy}), or moves (\.{\\unhbox}, \.{\\unvbox})
if c=copy_code then link(tail):=copy_node_list(list_ptr(p))
else  begin link(tail):=list_ptr(p); change_box(null);
@y
if c=copy_code then
  begin link(tail):=copy_node_list(list_ptr(p));
  if bm_rec_on then flashtex_bm_box_use(cur_val,7);
  end
else  begin link(tail):=list_ptr(p); change_box(null);
  if bm_rec_on then flashtex_bm_box_use(cur_val,6);
@z

@x pdftex.web l.30768 - a character of math code "8000 reads its active character's meaning
begin cur_cs:=cur_chr+active_base;
cur_cmd:=eq_type(cur_cs); cur_chr:=equiv(cur_cs);
@y
begin cur_cs:=cur_chr+active_base;
if bm_rec_on then flashtex_bm_read(cur_cs);
cur_cmd:=eq_type(cur_cs); cur_chr:=equiv(cur_cs);
@z

@x pdftex.web l.31632 (after changes/intrinsics.ch) - ... and every assignment
if intr_rec_on then flashtex_intr_command;
case cur_cmd of
@t\4@>@<Assignments@>@;
@y
if intr_rec_on then flashtex_intr_command;
if bm_rec_on then flashtex_bm_command;
case cur_cmd of
@t\4@>@<Assignments@>@;
@z

@x pdftex.web l.31749 - \.{\\let} copies a macro whatever its text is
    begin repeat get_token;
    until cur_cmd<>spacer;
    if cur_tok=other_token+"=" then
      begin get_token;
      if cur_cmd=spacer then get_token;
      end;
    end
@y
    begin bm_weak:=true;
    repeat get_token;
    until cur_cmd<>spacer;
    if cur_tok=other_token+"=" then
      begin get_token;
      if cur_cmd=spacer then get_token;
      end;
    bm_weak:=false;
    end
@z

@x pdftex.web l.31990 (after changes/intrinsics.ch) - \.{\\advance}, \.{\\multiply} and \.{\\divide} read the register
if intr_rec_on then if not e then if q<>register then flashtex_intr_read(l);
@y
if intr_rec_on then if not e then if q<>register then flashtex_intr_read(l);
if bm_rec_on then if q<>register then flashtex_bm_reg_loc(l,e);
@z

@x pdftex.web l.32213 - a span's recording assigns a dimension of a box it did not make
begin c:=cur_chr; scan_register_num; fetch_box(b); scan_optional_equals;
scan_normal_dimen;
if b<>null then mem[b+c].sc:=cur_val;
@y
begin c:=cur_chr; scan_register_num; fetch_box(b);
if bm_rec_on then flashtex_bm_box_use(cur_val,5);
scan_optional_equals;
scan_normal_dimen;
if bm_rec_on then flashtex_bm_box_dimen(c,cur_val);
if b<>null then mem[b+c].sc:=cur_val;
@z

@x pdftex.web l.32879 - new hyphenation exceptions are a new version of them
  else  begin new_hyph_exceptions; goto done;
@y
  else  begin if bm_on then flashtex_bm_hyph_changed;
    new_hyph_exceptions; goto done;
@z

@x pdftex.web l.32894 - a changed font parameter makes the fonts' next version, named by what changed
assign_font_dimen: begin find_font_dimen(true); k:=cur_val;
  scan_optional_equals; scan_normal_dimen; font_info[k].sc:=cur_val;
  end;
assign_font_int: begin n:=cur_chr; scan_font_ident; f:=cur_val;
  if n = no_lig_code then set_no_ligatures(f)
  else if n < lp_code_base then begin
    scan_optional_equals; scan_int;
    if n=0 then hyphen_char[f]:=cur_val@+else skew_char[f]:=cur_val;
  end
@y
assign_font_dimen: begin find_font_dimen(true); k:=cur_val;
  scan_optional_equals; scan_normal_dimen; font_info[k].sc:=cur_val;
  if bm_on then flashtex_bm_font_set(-1, k, 0, cur_val);
  end;
assign_font_int: begin n:=cur_chr; scan_font_ident; f:=cur_val;
  if n = no_lig_code then begin set_no_ligatures(f);
    if bm_on then flashtex_bm_font_set(n, f, 0, 0);
    end
  else if n < lp_code_base then begin
    scan_optional_equals; scan_int;
    if n=0 then hyphen_char[f]:=cur_val@+else skew_char[f]:=cur_val;
    if bm_on then flashtex_bm_font_set(n, f, 0, cur_val);
  end
@z

@x pdftex.web l.32899 - ... and so does a pdfTeX font code
    kn_ac_code_base: set_kn_ac_code(f, p, cur_val);
    end;
@y
    kn_ac_code_base: set_kn_ac_code(f, p, cur_val);
    end;
    if bm_on then flashtex_bm_font_set(n, f, p, cur_val);
@z

@x pdftex.web l.32378 (after the three changes above, whose numbers are an older file's) - ... and \.{\\font}'s, which renames a font loaded before (the null font when the file is not found)
common_ending: define(u,set_font,f); eqtb[font_id_base+f]:=eqtb[u]; font_id_text(f):=t;
@y
common_ending: define(u,set_font,f); if bm_on then flashtex_bm_font_named(f,t);
eqtb[font_id_base+f]:=eqtb[u]; font_id_text(f):=t;
@z

@x changes/web2c-run.ch - a file a recording opens is part of its key
  if kpse_in_name_ok and a_open_in(read_file[n]) then read_open[n]:=just_open;
@y
  if kpse_in_name_ok and a_open_in(read_file[n]) then read_open[n]:=just_open;
  if bm_rec_on then flashtex_bm_open_in(n);
@z

@x pdftex.web l.33519 (after changes/intrinsics.ch) - registered names are found once the format is loaded
  if intr_on then flashtex_intr_loaded;
@y
  if intr_on then flashtex_intr_loaded;
  if bm_on then flashtex_bm_loaded;
@z

@x pdftex.web l.34658 - so is \.{\\pdffontexpand}
  pdf_font_expand_code: @<Implement \.{\\pdffontexpand}@>;
@y
  pdf_font_expand_code: begin if bm_on then flashtex_bm_font_changed;
    @<Implement \.{\\pdffontexpand}@>;
    end;
@z

@x pdftex.web l.34446 - an existing form a recording refers to is part of its key
    pdf_depth(tail) := obj_xform_depth(cur_val);
end
@y
    pdf_depth(tail) := obj_xform_depth(cur_val);
    if bm_rec_on then flashtex_bm_obj_ref(obj_type_xform, cur_val);
end
@z

@x pdftex.web l.34705 - ... and so is an existing image
    pdf_depth(tail) := obj_ximage_depth(cur_val);
end
@y
    pdf_depth(tail) := obj_ximage_depth(cur_val);
    if bm_rec_on then flashtex_bm_obj_ref(obj_type_ximage, cur_val);
end
@z

@x pdftex.web l.34928 - a link's new object is a relative effect of a recording
    pdf_last_link := k;
@y
    pdf_last_link := k;
    if bm_rec_on then flashtex_bm_new_obj(k);
@z

@x pdftex.web l.36101 - a recording's \.{\write} only prints
old_setting:=selector; j:=write_stream(p);
@y
old_setting:=selector; j:=write_stream(p);
if bm_rec_on then flashtex_bm_write(j);
@z

@x pdftex.web l.36204 - ... and is all it does at once
begin get_x_token;
if cur_cmd=extension then begin
    if cur_chr<=close_node then
@y
begin get_x_token;
if bm_rec_on then flashtex_bm_immediate;
if cur_cmd=extension then begin
    if cur_chr<=close_node then
@z

@x pdftex.web l.38695 (after changes/intrinsics.ch) - \.{\\ifcsname} reads the meaning it tests
  if intr_rec_on then flashtex_intr_read(cur_cs);
  b:=(eq_type(cur_cs)<>undefined_cs);
@y
  if intr_rec_on then flashtex_intr_read(cur_cs);
  if bm_rec_on then flashtex_bm_read(cur_cs);
  b:=(eq_type(cur_cs)<>undefined_cs);
@z

@x pdftex.web l.39598 - a recording that fetches a box register is checked
@d fetch_box(#)== {fetch |box(cur_val)|}
  if cur_val<256 then #:=box(cur_val)
  else  begin find_sa_element(box_val,cur_val,false);
    if cur_ptr=null then #:=null@+else #:=sa_ptr(cur_ptr);
    end
@y
@d fetch_box(#)== {fetch |box(cur_val)|}
  begin if bm_rec_on then flashtex_bm_box(cur_val);
  if cur_val<256 then #:=box(cur_val)
  else  begin find_sa_element(box_val,cur_val,false);
    if cur_ptr=null then #:=null@+else #:=sa_ptr(cur_ptr);
    end;
  end
@z

@x pdftex.web l.39955 (after changes/intrinsics.ch) - e-TeX's sparse assignments are recorded
procedure sa_def(@!p:pointer;@!e:halfword);
  {new data for sparse array elements}
begin if intr_rec_on then flashtex_intr_abort(3);
@y
procedure sa_def(@!p:pointer;@!e:halfword);
  {new data for sparse array elements}
begin if intr_rec_on then flashtex_intr_abort(3);
if bm_rec_on then flashtex_bm_sa_def(p,e,0);
@z

@x pdftex.web l.39969 (after changes/intrinsics.ch)
procedure sa_w_def(@!p:pointer;@!w:integer);
begin if intr_rec_on then flashtex_intr_abort(3);
@y
procedure sa_w_def(@!p:pointer;@!w:integer);
begin if intr_rec_on then flashtex_intr_abort(3);
if bm_rec_on then flashtex_bm_sa_def(p,w,1);
@z

@x pdftex.web l.39988 (after changes/intrinsics.ch)
procedure gsa_def(@!p:pointer;@!e:halfword); {global |sa_def|}
begin if intr_rec_on then flashtex_intr_abort(3);
@y
procedure gsa_def(@!p:pointer;@!e:halfword); {global |sa_def|}
begin if intr_rec_on then flashtex_intr_abort(3);
if bm_rec_on then flashtex_bm_sa_def(p,e,2);
@z

@x pdftex.web l.39996 (after changes/intrinsics.ch)
procedure gsa_w_def(@!p:pointer;@!w:integer); {global |sa_w_def|}
begin if intr_rec_on then flashtex_intr_abort(3);
@y
procedure gsa_w_def(@!p:pointer;@!w:integer); {global |sa_w_def|}
begin if intr_rec_on then flashtex_intr_abort(3);
if bm_rec_on then flashtex_bm_sa_def(p,w,3);
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ BOX-MEMO's state (docs/design/engine-v2/BOX-MEMO.md). The recordings
themselves live in src/boxmemo.rs, outside the word space, so that an edit's
restore keeps them; the guard checks every value they depend on.

@<Glob...@>=
@!bm_on:boolean; {BOX-MEMO is switched on}
@!bm_rec_on:boolean; {a BOX-MEMO recording is in progress}
@!bm_at_switch:boolean; {|big_switch|'s |get_x_token| is running}
@!bm_weak:boolean; {|get_token|'s caller asks no more of a macro than that it is one}
@!bm_in_ign:boolean; {|\ignorespaces|'s look-ahead is running}
@!bm_ign_stop:boolean; {a replay there ended it, as its call's normal path does}
@!bm_cand:array[0..eqtb_top] of boolean; {a registered macro}
@!bm_font_version:integer; {names the state of the loaded fonts' parameters}
@!bm_hyph_version:integer; {names the state of the hyphenation exceptions}
@!bm_span_cs:pointer; {\.{\\begin}, when environments are offered as spans}

@ @<Set init...@>=
bm_rec_on:=false; bm_at_switch:=false; bm_weak:=false; bm_font_version:=0; bm_hyph_version:=0;
bm_in_ign:=false; bm_ign_stop:=false;
bm_span_cs:=0;
bm_on:=flashtex_bm_enabled;

@ During a recording, changes/throughput.ch's loop [5] reads in place only
the tokens for which |flashtex_bm_next| would have nothing to do once
|get_next| had read them; at any other token it goes on as it does at a
token it does not read in place. (A copy of that loop, so that the one
outside a recording is as it was.)

@<Read in place the tokens of a delimited argument that |flashtex_bm_quiet| passes@>=
begin d:=info(r);
  loop@+  begin if state<>token_list then goto continue;
    if loc=null then goto continue;
    tt:=info(loc);
    if not flashtex_bm_quiet(tt) then goto continue;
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
end

@ The same for loop [7].

@<Read in place the tokens of a body that |flashtex_bm_quiet| passes@>=
  loop@+  begin if state<>token_list then goto done3;
    if loc=null then goto done3;
    tt:=info(loc);
    if not flashtex_bm_quiet(tt) then goto done3;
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
    end

@ @<Declare the routines of pdf\TeX's C parts@>=
function flashtex_bm_enabled:boolean; external;
procedure flashtex_bm_loaded; external;
procedure flashtex_bm_new_cs(@!p:pointer); external;
procedure flashtex_bm_freed(@!p:pointer); external;
procedure flashtex_bm_pop_nest; external;
procedure flashtex_bm_free_box(@!p:pointer); external;
procedure flashtex_bm_call(@!n:integer;@!s:integer;@!w:pointer); external;
procedure flashtex_bm_group(@!c:group_code); external;
procedure flashtex_bm_unsave; external;
procedure flashtex_bm_after(@!t:halfword); external;
procedure flashtex_bm_def(@!p:pointer;@!t:quarterword;@!e:integer;@!k:integer); external;
procedure flashtex_bm_sa_def(@!p:pointer;@!e:integer;@!k:integer); external;
procedure flashtex_bm_next; external;
function flashtex_bm_quiet(@!t:halfword):boolean; external;
procedure flashtex_bm_popped; external;
procedure flashtex_bm_list_ended; external;
procedure flashtex_bm_expand; external;
procedure flashtex_bm_read(@!p:pointer); external;
procedure flashtex_bm_id(@!j:integer;@!l:integer;@!p:pointer); external;
procedure flashtex_bm_internal; external;
procedure flashtex_bm_pop_cond; external;
procedure flashtex_bm_switch; external;
procedure flashtex_bm_command; external;
procedure flashtex_bm_open_in(@!n:integer); external;
procedure flashtex_bm_read_ln(@!m:integer); external;
procedure flashtex_bm_eof(@!n:integer); external;
procedure flashtex_bm_immediate; external;
procedure flashtex_bm_write(@!j:integer); external;
procedure flashtex_bm_begin_box; external;
procedure flashtex_bm_box(@!n:integer); external;
procedure flashtex_bm_box_use(@!n:integer;@!k:integer); external;
procedure flashtex_bm_box_dimen(@!c:integer;@!v:integer); external;
procedure flashtex_bm_copied(@!n:integer;@!c:pointer); external;
procedure flashtex_bm_reg_read(@!t:integer;@!n:integer); external;
procedure flashtex_bm_sa_read(@!p:pointer); external;
procedure flashtex_bm_reg_loc(@!l:pointer;@!e:boolean); external;
procedure flashtex_bm_abort(@!r:integer); external;
procedure flashtex_bm_font_changed; external;
procedure flashtex_bm_font_set(@!n:integer;@!a:integer;@!b:integer;@!v:integer); external;
procedure flashtex_bm_font_new(@!f:integer;@!w:integer); external;
procedure flashtex_bm_font_stretched(@!f:integer;@!w:integer); external;
procedure flashtex_bm_font_limits(@!f:integer); external;
procedure flashtex_bm_stretch; external;
procedure flashtex_bm_font_named(@!f:integer;@!t:integer); external;
procedure flashtex_bm_hyph_changed; external;
procedure flashtex_bm_packed; external;
procedure flashtex_bm_build_page; external;
procedure flashtex_bm_end_graf; external;
procedure flashtex_bm_obj_ref(@!t:integer;@!n:integer); external;
procedure flashtex_bm_new_obj(@!n:integer); external;
procedure flashtex_bm_print_cs(@!p:integer); external;
procedure flashtex_bm_line_read; external;
procedure flashtex_bm_new_graf(@!k:integer); external;

@* \[55] Index.
@z
