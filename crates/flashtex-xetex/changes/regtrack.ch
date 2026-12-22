% changes/regtrack.ch -- the accesses to the count and dimen registers 0..255
% (|eqtb|'s regions 5 and 6), and to the skip and muskip registers 0..255
% (region 3, glue pointers; lane xe-incr-2), for the convergence test (lane
% xe-incr; src/regtrack.rs, src/conv.rs).
%
% An edit can leave a register with another value than the last run had at a
% page checkpoint where everything else is the same: xeCJK keeps the last
% kern and bound of its punctuation in two dimen registers that a paragraph
% starting with full-width punctuation sets at the outer level and that no
% later text sets there again. The two runs then never compare equal and the
% edit typesets every page to the end. The old run's later pages are the new
% run's as long as the old run never reads the value it had there: these
% hooks tell the host every read of a register's value, every local and
% global word definition (with what the definition does with the old value:
% saves it, or not), and every restore of a saved value at a group's end,
% and the host logs them (|flashtex_reg_read|, |flashtex_reg_define|,
% |flashtex_reg_restore|). The convergence test follows the old run's log
% from the comparison point (src/regtrack.rs). None of this changes what the
% program computes: the hooks only read the state.
%
% A skip register's reads are its \.{\\skipdef} or \.{\\muskipdef} token's
% value (|assign_glue|, |assign_mu_glue|), the register command's (|glue_val|,
% |mu_val|), an insertion's \.{\\skip}, \.{\\advance} and |show_eqtb|; its
% definitions are |eq_define| and |geq_define| (e-TeX's test there compares
% the pointer), its restores |unsave|'s, as for the words.
%
% The reads are |count| and |dimen| (the register command's value, the
% shipout's \.{\\count0..9}, the page builder's insertion class), a
% \.{\\countdef} or \.{\\dimendef} token's value (|assign_int|,
% |assign_dimen| at a register's location), \.{\\advance}, \.{\\multiply}
% and \.{\\divide} (their old value), and |show_eqtb| (the tracing of
% definitions and restores). That is every use of |eqtb| at a register's
% location in xetex.web outside \.{INITEX}'s dump.
%
% A macro's meaning (|eqtb|'s regions 1 and 2, and the control sequences
% above |eqtb_size|; lane xe-incr-2) is read where the program uses its token
% list: |macro_call|, |print_meaning|, \.{\\ifx}, \.{\\let} and
% \.{\\futurelet}, the \.{\\protected} tests and |show_eqtb|. Its type
% alone is no read: the convergence test keeps a macro only where both runs
% give it the same type and level. A group's end is logged
% (|flashtex_reg_group_end|): there a definition the old run made to the
% value it had, which e-TeX does not save, comes back in the new run.
%
% e-TeX's sparse count and dimen registers (above 255; lane xe-incr-2) are
% elements in |mem|: their reads are the register command's value, a
% \.{\\countdef} or \.{\\dimendef} token's, \.{\\advance} and its
% kin, |show_sa|, and |delete_sa_ref|'s test for a value of zero; their
% definitions |sa_w_def| and |gsa_w_def|, their restores |sa_restore|'s.
%
% GPL-2.0-or-later, like the rest of crates/flashtex-xetex.

@x xetex.web l.5444 - |show_eqtb| reads a control sequence's meaning
begin sprint_cs(n); print_char("="); print_cmd_chr(eq_type(n),equiv(n));
@y
begin sprint_cs(n); print_char("="); flashtex_reg_read(n);
print_cmd_chr(eq_type(n),equiv(n));
@z

@x xetex.web l.5605 - |show_eqtb| reads a skip or muskip register
  begin print_esc("skip"); print_int(n-skip_base); print_char("=");
  print_spec(equiv(n),"pt");
  end
else  begin print_esc("muskip"); print_int(n-mu_skip_base); print_char("=");
  print_spec(equiv(n),"mu");
@y
  begin print_esc("skip"); print_int(n-skip_base); print_char("=");
  flashtex_reg_read(n); print_spec(equiv(n),"pt");
  end
else  begin print_esc("muskip"); print_int(n-mu_skip_base); print_char("=");
  flashtex_reg_read(n); print_spec(equiv(n),"mu");
@z

@x xetex.web l.6222 - |show_eqtb| reads a count register
print_char("="); print_int(eqtb[n].int);
@y
print_char("="); flashtex_reg_read(n); print_int(eqtb[n].int);
@z

@x xetex.web l.6407 - |show_eqtb| reads a dimen register
print_char("="); print_scaled(eqtb[n].sc); print("pt");
@y
print_char("="); flashtex_reg_read(n); print_scaled(eqtb[n].sc); print("pt");
@z

@x after changes/intrinsics.ch - a local definition, for the register log (skips, meanings)
begin if intr_rec_on then flashtex_intr_op(1,p,t,e);
@y
begin if intr_rec_on then flashtex_intr_op(1,p,t,e);
if (p<local_base)or(p>eqtb_size) then flashtex_reg_define_ptr(p,t,e,0);
@z

@x after changes/intrinsics.ch - a local word definition, for the register log
begin if intr_rec_on then flashtex_intr_op(2,p,w,0);
@y
begin if intr_rec_on then flashtex_intr_op(2,p,w,0);
if p>=count_base then flashtex_reg_define(p,w,0);
@z

@x after changes/intrinsics.ch - a global definition, for the register log (skips, meanings)
begin if intr_rec_on then flashtex_intr_op(9,p,t,e);
@y
begin if intr_rec_on then flashtex_intr_op(9,p,t,e);
if (p<local_base)or(p>eqtb_size) then flashtex_reg_define_ptr(p,t,e,1);
@z

@x after changes/intrinsics.ch - a global word definition, for the register log
begin if intr_rec_on then flashtex_intr_op(10,p,w,0);
@y
begin if intr_rec_on then flashtex_intr_op(10,p,w,0);
if p>=count_base then flashtex_reg_define(p,w,1);
@z

@x xetex.web l.7223 - a group's end, for the register log
cur_group:=save_level(save_ptr); cur_boundary:=save_index(save_ptr);
if eTeX_ex then decr(save_ptr)
@y
cur_group:=save_level(save_ptr); cur_boundary:=save_index(save_ptr);
if eTeX_ex then decr(save_ptr);
flashtex_reg_group_end
@z

@x after changes/web2c.ch - a restore at a group's end, for the register log
@<Store \(s)|save...@>=
if (p<int_base)or(p>eqtb_size) then
@y
@<Store \(s)|save...@>=
if (p>=count_base)or(p<local_base) then flashtex_reg_restore(p);
if (p<int_base)or(p>eqtb_size) then
@z

@x after changes/intrinsics.ch - \.{\\meaning} and \.{\\show} read a macro's text
begin if intr_rec_on then flashtex_intr_meaning;
print_cmd_chr(cur_cmd,cur_chr);
@y
begin if intr_rec_on then flashtex_intr_meaning;
flashtex_cs_read(cur_cs); print_cmd_chr(cur_cmd,cur_chr);
@z

@x xetex.web l.9360 - |macro_call| reads the macro's text
warning_index:=cur_cs; ref_count:=cur_chr; r:=link(ref_count); n:=0;
@y
flashtex_cs_read(cur_cs);
warning_index:=cur_cs; ref_count:=cur_chr; r:=link(ref_count); n:=0;
@z

@x xetex.web l.9809 - a \.{\\countdef} or \.{\\dimendef} token's value
assign_int: scanned_result(eqtb[m].int)(int_val);
assign_dimen: scanned_result(eqtb[m].sc)(dimen_val);
@y
assign_int: begin flashtex_reg_read(m); scanned_result(eqtb[m].int)(int_val);
  end;
assign_dimen: begin flashtex_reg_read(m); scanned_result(eqtb[m].sc)(dimen_val);
  end;
@z

@x xetex.web l.9811 - a \.{\\skipdef} or \.{\\muskipdef} token's value
assign_glue: scanned_result(equiv(m))(glue_val);
assign_mu_glue: scanned_result(equiv(m))(mu_val);
@y
assign_glue: begin flashtex_reg_read(m); scanned_result(equiv(m))(glue_val);
  end;
assign_mu_glue: begin flashtex_reg_read(m); scanned_result(equiv(m))(mu_val);
  end;
@z

@x xetex.web l.10181 - a sparse register's value (its \.{\\countdef} token)
  if cur_val_level<glue_val then cur_val:=sa_int(m)
@y
  if cur_val_level<glue_val then
    begin flashtex_sa_read(m); cur_val:=sa_int(m);
    end
@z

@x xetex.web l.10190 - a sparse register's value (the register command)
    else if cur_val_level<glue_val then cur_val:=sa_int(cur_ptr)
@y
    else if cur_val_level<glue_val then
      begin flashtex_sa_read(cur_ptr); cur_val:=sa_int(cur_ptr);
      end
@z

@x xetex.web l.10195 - the register command's value
int_val:cur_val:=count(cur_val);
dimen_val:cur_val:=dimen(cur_val);
@y
int_val:begin flashtex_reg_read(count_base+cur_val); cur_val:=count(cur_val);
  end;
dimen_val:begin flashtex_reg_read(scaled_base+cur_val); cur_val:=dimen(cur_val);
  end;
@z

@x xetex.web l.10197 - the register command's value (skips)
glue_val: cur_val:=skip(cur_val);
mu_val: cur_val:=mu_skip(cur_val);
@y
glue_val: begin flashtex_reg_read(skip_base+cur_val); cur_val:=skip(cur_val);
  end;
mu_val: begin flashtex_reg_read(mu_skip_base+cur_val); cur_val:=mu_skip(cur_val);
  end;
@z

@x xetex.web l.11520 - an expansion reads whether a macro is \.{\\protected}
  if cur_cmd>=call then
    if info(link(cur_chr))=protected_token then
      begin cur_cmd:=relax; cur_chr:=no_expand_flag;
      end;
@y
  if cur_cmd>=call then
    begin flashtex_cs_read(cur_cs);
    if info(link(cur_chr))=protected_token then
      begin cur_cmd:=relax; cur_chr:=no_expand_flag;
      end;
    end;
@z

@x xetex.web l.12022 - \.{\\ifx} reads both macros' texts
begin p:=link(cur_chr); q:=link(equiv(n)); {omit reference counts}
@y
begin flashtex_cs_read(n); flashtex_cs_read(cur_cs);
p:=link(cur_chr); q:=link(equiv(n)); {omit reference counts}
@z

@x xetex.web l.15197 - the shipout reads \.{\\count0} to \.{\\count9}
print_char("["); j:=9;
@y
for k:=0 to 9 do flashtex_reg_read(count_base+k);
print_char("["); j:=9;
@z

@x xetex.web l.23463 - the page's insertions, traced, read the class's \.{\\count}
      begin print_ln; print_esc("insert"); t:=qo(subtype(r));
@y
      begin print_ln; print_esc("insert"); t:=qo(subtype(r));
      flashtex_reg_read(count_base+t);
@z

@x xetex.web l.23786 - an insertion reads its class's \.{\\count} and \.{\\dimen}
n:=qo(n);
@y
n:=qo(n); flashtex_reg_read(count_base+n); flashtex_reg_read(scaled_base+n);
flashtex_reg_read(skip_base+n);
@z

@x xetex.web l.27650 - \.{\\let} and \.{\\futurelet} copy a macro's text
  if cur_cmd>=call then add_token_ref(cur_chr)
@y
  flashtex_cs_read(cur_cs);
  if cur_cmd>=call then add_token_ref(cur_chr)
@z

@x xetex.web l.28074 - \.{\\advance}, \.{\\multiply} and \.{\\divide} read the old value
found: if p<glue_val then@+if e then w:=sa_int(l)@+else w:=eqtb[l].int
@y
found: if (q<>register)and(not e) then flashtex_reg_read(l);
if (q<>register)and e then flashtex_sa_read(l);
if p<glue_val then@+if e then w:=sa_int(l)@+else w:=eqtb[l].int
@z

@x xetex.web l.32861 - |get_x_or_protected| reads whether a macro is \.{\\protected}
  if (cur_cmd>=call)and(cur_cmd<end_template) then
    if info(link(cur_chr))=protected_token then return;
@y
  if (cur_cmd>=call)and(cur_cmd<end_template) then
    begin flashtex_cs_read(cur_cs);
    if info(link(cur_chr))=protected_token then return;
    end;
@z

@x xetex.web l.33742 - a sparse register's element freed with its value zero
if sa_ref(q)<>null then return;
@y
if sa_ref(q)<>null then return;
flashtex_sa_read(q);
@z

@x xetex.web l.33783 - |show_sa| reads a sparse register
begin begin_diagnostic; print_char("{"); print(s); print_char(" ");
@y
begin flashtex_sa_read(p); begin_diagnostic; print_char("{"); print(s); print_char(" ");
@z

@x after changes/intrinsics.ch - a sparse word definition, for the register log
procedure sa_w_def(@!p:pointer;@!w:integer);
begin if intr_rec_on then flashtex_intr_abort(3);
@y
procedure sa_w_def(@!p:pointer;@!w:integer);
begin if intr_rec_on then flashtex_intr_abort(3);
flashtex_sa_define(p,w,0);
@z

@x after changes/intrinsics.ch - a global sparse word definition, for the register log
procedure gsa_w_def(@!p:pointer;@!w:integer); {global |sa_w_def|}
begin if intr_rec_on then flashtex_intr_abort(3);
@y
procedure gsa_w_def(@!p:pointer;@!w:integer); {global |sa_w_def|}
begin if intr_rec_on then flashtex_intr_abort(3);
flashtex_sa_define(p,w,1);
@z

@x xetex.web l.34101 - a sparse register's restore at a group's end
begin repeat p:=sa_loc(sa_chain);
@y
begin repeat p:=sa_loc(sa_chain); flashtex_sa_restore(p);
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ @<Declare the routines of \XeTeX's C parts@>=
procedure flashtex_reg_read(@!p:integer); external;
  {the value of |eqtb[p]| is read (src/regtrack.rs)}
procedure flashtex_reg_define(@!p,@!w,@!g:integer); external;
  {|eqtb[p]| is defined to |w|, globally if |g=1|}
procedure flashtex_reg_define_ptr(@!p,@!t,@!e,@!g:integer); external;
  {|eqtb[p]| (a skip register) is defined to |e| of type |t|, globally if |g=1|}
procedure flashtex_cs_read(@!p:integer); external;
  {control sequence |p|'s macro text is read}
procedure flashtex_sa_read(@!p:integer); external;
  {sparse register element |p|'s value is read}
procedure flashtex_sa_define(@!p,@!w,@!g:integer); external;
  {sparse register element |p| is defined to |w|, globally if |g=1|}
procedure flashtex_sa_restore(@!p:integer); external;
  {|sa_restore| restores or keeps sparse register element |p|}
procedure flashtex_reg_group_end; external;
  {|unsave| has ended a group}
procedure flashtex_reg_restore(@!p:integer); external;
  {|unsave| restores or keeps |eqtb[p]|}

@* \[55] Index.
@z
