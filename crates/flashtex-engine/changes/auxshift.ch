% changes/auxshift.ch -- AUX-SHIFT: the journal of what the run does with
% the control sequences the .aux read defined, which lets the incremental
% engine keep an old run's later pages when only such meanings changed (the
% page count \@abspage@last, label pages; lane INCR-8,
% docs/design/engine-v2/AUX-SHIFT.md). Applied last; its @x lines match
% the text the earlier change files leave.
%
% Nothing here changes what the program computes: every hook calls the
% hand-written module src/auxread.rs, which only keeps a journal outside
% the word space, and the hooks in |scan_int|, |scan_expr| and \.{\\ifnum}
% run only while |ax_armed| (a read of a flagged macro whose body is
% digits waits to be compared). Here:
%
% * |scan_int|: each digit of a numeric constant (|ax_digit|: whether it is
%   the waiting body's next, read from it), and the end (|ax_int_end|: the
%   kind of value, the digits counted, the sign).
% * |scan_expr|: its first factor backed up and scanned (|ax_back_pre|,
%   |ax_backed|, |ax_take|), and the end (|ax_expr_end|).
% * \.{\\ifnum}: each operand's tag and the comparison's answer (|ax_cmp|).
% * \.{\\edef} and \.{\\xdef}: whether the body read a flagged name
%   (|ax_def_begin|, |ax_def_end|), which flags the definition too.
% * every assignment to a control sequence (|eq_define|, |geq_define|, a
%   group's end restoring one): |ax_write|.

@x pdftex.web l.7189 (after changes/intrinsics.ch) - an assignment to a flagged name
eq_level(p):=cur_level; eq_type(p):=t; equiv(p):=e;
if intr_watch[p]<>0 then flashtex_intr_touch(p);
@y
eq_level(p):=cur_level; eq_type(p):=t; equiv(p):=e;
if intr_watch[p]<>0 then flashtex_intr_touch(p);
ax_write(p);
@z

@x pdftex.web l.7221 (after changes/intrinsics.ch) - ... a global one
eq_level(p):=level_one; eq_type(p):=t; equiv(p):=e;
end;
if intr_watch[p]<>0 then flashtex_intr_touch(p);
@y
eq_level(p):=level_one; eq_type(p):=t; equiv(p):=e;
end;
if intr_watch[p]<>0 then flashtex_intr_touch(p);
ax_write(p);
@z

@x pdftex.web l.7300 (after changes/intrinsics.ch) - ... and a group's end restoring one
    eqtb[p]:=save_stack[save_ptr]; {restore the saved value}
    if intr_watch[p]<>0 then flashtex_intr_touch(p);
@y
    eqtb[p]:=save_stack[save_ptr]; {restore the saved value}
    if intr_watch[p]<>0 then flashtex_intr_touch(p);
    ax_write(p);
@z

@x pdftex.web l.10261 - scan_int: the digits and the kind of value
@!OK_so_far:boolean; {has an error message been issued?}
begin radix:=0; OK_so_far:=true;@/
@<Get the next non-blank non-sign token; set |negative| appropriately@>;
restart:
if cur_tok=alpha_token then @<Scan an alphabetic character code into |cur_val|@>
else if cur_tok=cs_token_flag+frozen_primitive then
  @<Reset |cur_tok| for unexpandable primitives, goto restart@>
else if (cur_cmd>=min_internal)and(cur_cmd<=max_internal) then
  scan_something_internal(int_val,false)
else @<Scan a numeric constant@>;
if negative then negate(cur_val);
end;
@y
@!OK_so_far:boolean; {has an error message been issued?}
@!ax_k:integer; {AUX-SHIFT: 1 a decimal constant, 2 a \.{\\numexpr}}
@!ax_q,@!ax_d:integer; {AUX-SHIFT: its digits from the waiting body, all}
begin radix:=0; OK_so_far:=true; ax_k:=0; ax_q:=0; ax_d:=0;@/
@<Get the next non-blank non-sign token; set |negative| appropriately@>;
restart:
if cur_tok=alpha_token then @<Scan an alphabetic character code into |cur_val|@>
else if cur_tok=cs_token_flag+frozen_primitive then
  @<Reset |cur_tok| for unexpandable primitives, goto restart@>
else if (cur_cmd>=min_internal)and(cur_cmd<=max_internal) then
  begin if (cur_cmd=last_item)and(cur_chr=eTeX_expr) then ax_k:=2;
  scan_something_internal(int_val,false);
  end
else @<Scan a numeric constant@>;
if negative then negate(cur_val);
if ax_armed then ax_int_end(ax_k,ax_q,ax_d,negative);
end;
@z

@x pdftex.web l.10314
begin radix:=10; m:=214748364;
if cur_tok=octal_token then
  begin radix:=8; m:=@'2000000000; get_x_token;
  end
else if cur_tok=hex_token then
  begin radix:=16; m:=@'1000000000; get_x_token;
  end;
@y
begin radix:=10; m:=214748364; ax_k:=1;
if cur_tok=octal_token then
  begin radix:=8; m:=@'2000000000; get_x_token; ax_k:=0;
  end
else if cur_tok=hex_token then
  begin radix:=16; m:=@'1000000000; get_x_token; ax_k:=0;
  end;
@z

@x pdftex.web l.10339
  else goto done;
  vacuous:=false;
@y
  else goto done;
  vacuous:=false; incr(ax_d);
  if ax_armed then if ax_digit(ax_q) then incr(ax_q);
@z

@x pdftex.web l.11868 - conditional: AUX-SHIFT's tags of \.{\\ifnum}'s operands
@!is_unless:boolean; {was this if preceded by `\.{\\unless}' ?}
@y
@!is_unless:boolean; {was this if preceded by `\.{\\unless}' ?}
@!ax_l,@!ax_r:integer; {AUX-SHIFT: the operands' tags}
@z

@x pdftex.web l.11959 - \ifnum: the operands' tags and the answer
begin if this_if=if_int_code then scan_int@+else scan_normal_dimen;
n:=cur_val; @<Get the next non-blank non-call...@>;
@y
begin ax_l:=0; ax_r:=0;
if this_if=if_int_code then
  begin scan_int; if ax_armed then ax_l:=ax_take;
  end
else scan_normal_dimen;
n:=cur_val; @<Get the next non-blank non-call...@>;
@z

@x pdftex.web l.11970
if this_if=if_int_code then scan_int@+else scan_normal_dimen;
case r of
"<": b:=(n<cur_val);
"=": b:=(n=cur_val);
">": b:=(n>cur_val);
end;
end
@y
if this_if=if_int_code then
  begin scan_int; if ax_armed then ax_r:=ax_take;
  end
else scan_normal_dimen;
case r of
"<": b:=(n<cur_val);
"=": b:=(n=cur_val);
">": b:=(n>cur_val);
end;
if (ax_l<>0)or(ax_r<>0) then ax_cmp(ax_l,n,r,ax_r,cur_val,b);
end
@z

@x pdftex.web l.31725 (after changes/diagnostics.ch) - \edef, \xdef: a body that read a flagged name
  e:=(cur_chr>=2); get_r_token; p:=cur_cs; dg_def_begin;
  q:=scan_toks(true,e);
@y
  e:=(cur_chr>=2); get_r_token; p:=cur_cs; dg_def_begin;
  if e then ax_def_begin;
  q:=scan_toks(true,e);
@z

@x pdftex.web l.31731 (after changes/diagnostics.ch)
  define(p,call+(a mod 4),def_ref); dg_def(def_ref);
@y
  define(p,call+(a mod 4),def_ref); dg_def(def_ref);
  if e then ax_def_end(p);
@z

@x pdftex.web l.38957 - scan_expr: its factors and its first's tag
@!q:pointer; {for stack manipulations}
begin l:=cur_val_level; a:=arith_error; b:=false; p:=null;
@y
@!q:pointer; {for stack manipulations}
@!ax_f,@!ax_t:integer; {AUX-SHIFT: factors and subexpressions, the first's tag}
begin l:=cur_val_level; a:=arith_error; b:=false; p:=null; ax_f:=0; ax_t:=0;
@z

@x pdftex.web l.38975
arith_error:=a; cur_val:=e; cur_val_level:=l;
end;
@y
arith_error:=a; cur_val:=e; cur_val_level:=l;
if ax_armed then ax_expr_end(ax_f,ax_t);
end;
@z

@x pdftex.web l.39023
if cur_tok=other_token+"(" then
  @<Push the expression stack and |goto restart|@>;
back_input;
if o=int_val then scan_int
@y
if cur_tok=other_token+"(" then
  begin incr(ax_f); @<Push the expression stack and |goto restart|@>;
  end;
if ax_armed then ax_back_pre;
back_input;
if ax_armed then ax_backed;
incr(ax_f);
if o=int_val then
  begin scan_int; if ax_armed then ax_t:=ax_take@+else ax_t:=0;
  end
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ AUX-SHIFT's routines (src/auxread.rs, see the top of changes/auxshift.ch).

@<Declare the routines of pdf\TeX's C parts@>=
function ax_armed:boolean; external;
function ax_digit(@!q:integer):boolean; external;
procedure ax_int_end(@!k,@!q,@!d:integer;@!n:boolean); external;
function ax_take:integer; external;
procedure ax_back_pre; external;
procedure ax_backed; external;
procedure ax_expr_end(@!f,@!t:integer); external;
procedure ax_cmp(@!l,@!n,@!r,@!rr,@!v:integer;@!b:boolean); external;
procedure ax_def_begin; external;
procedure ax_def_end(@!p:pointer); external;
procedure ax_write(@!p:pointer); external;

@* \[55] Index.
@z
