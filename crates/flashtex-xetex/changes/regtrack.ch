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
% GPL-2.0-or-later, like the rest of crates/flashtex-xetex.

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

@x after changes/intrinsics.ch - a local definition, for the register log (skips)
begin if intr_verify_on then flashtex_intr_op(1,p,t,e);
@y
begin if intr_verify_on then flashtex_intr_op(1,p,t,e);
if (p>=skip_base)and(p<local_base) then flashtex_reg_define_ptr(p,t,e,0);
@z

@x after changes/intrinsics.ch - a local word definition, for the register log
begin if intr_verify_on then flashtex_intr_op(2,p,w,0);
@y
begin if intr_verify_on then flashtex_intr_op(2,p,w,0);
if p>=count_base then flashtex_reg_define(p,w,0);
@z

@x after changes/intrinsics.ch - a global definition, for the register log (skips)
begin if intr_verify_on then flashtex_intr_op(9,p,t,e);
@y
begin if intr_verify_on then flashtex_intr_op(9,p,t,e);
if (p>=skip_base)and(p<local_base) then flashtex_reg_define_ptr(p,t,e,1);
@z

@x after changes/intrinsics.ch - a global word definition, for the register log
begin if intr_verify_on then flashtex_intr_op(10,p,w,0);
@y
begin if intr_verify_on then flashtex_intr_op(10,p,w,0);
if p>=count_base then flashtex_reg_define(p,w,1);
@z

@x after changes/web2c.ch - a restore at a group's end, for the register log
@<Store \(s)|save...@>=
if (p<int_base)or(p>eqtb_size) then
@y
@<Store \(s)|save...@>=
if (p>=count_base)or((p>=skip_base)and(p<local_base)) then flashtex_reg_restore(p);
if (p<int_base)or(p>eqtb_size) then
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

@x xetex.web l.28074 - \.{\\advance}, \.{\\multiply} and \.{\\divide} read the old value
found: if p<glue_val then@+if e then w:=sa_int(l)@+else w:=eqtb[l].int
@y
found: if (q<>register)and(not e) then flashtex_reg_read(l);
if p<glue_val then@+if e then w:=sa_int(l)@+else w:=eqtb[l].int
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
procedure flashtex_reg_restore(@!p:integer); external;
  {|unsave| restores or keeps |eqtb[p]|}

@* \[55] Index.
@z
