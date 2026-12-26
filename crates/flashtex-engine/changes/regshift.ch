% changes/regshift.ch -- REG-SHIFT: the journal of e-TeX's sparse \count
% registers that lets the incremental engine converge when an edit shifts a
% counter the rest of the document only advances and copies (lane INCR-5,
% docs/design/engine-v2/REG-SHIFT.md, #2834). Applied after
% changes/boxmemo.ch; its @x lines match the text the earlier change files
% leave.
%
% Nothing here changes what the program computes: every hook calls the
% hand-written module src/regshift.rs, which only keeps a journal outside
% the word space. The hooks that changes/lineshift.ch already has
% (|ls_the_direct|, |ls_toks_done|, |ls_use|, |ls_show|, |ls_free|) call
% REG-SHIFT's too. Here:
%
% * |scan_toks|, before it expands a macro in a body (|rs_def_expand|) and
%   before its own \.{\\the} (|rs_tail|): where the tokens that follow will
%   go in the definition being scanned.
% * a sparse register's value fetched (|rs_read|): a confined read (the
%   \.{\\the} of a definition's body) or any other.
% * |do_register_command| on a sparse register (|rs_reg_cmd|) and the value
%   it assigns (|rs_reg_set|).
% * \.{\\ifx}'s comparison of two macros' lists, and its answer
%   (|ls_use_ifx|, |rs_ifx|).
% * |sa_restore| and |show_sa| on an element (|rs_touch|).

@x pdftex.web l.10098 (after changes/boxmemo.ch) - a sparse register's value read
  begin if bm_rec_on then flashtex_bm_sa_read(m);
  cur_val_level:=sa_type(m);
  if cur_val_level<glue_val then cur_val:=sa_int(m)
@y
  begin if bm_rec_on then flashtex_bm_sa_read(m);
  cur_val_level:=sa_type(m);
  if cur_val_level<glue_val then
    begin rs_read(m); cur_val:=sa_int(m);
    end
@z

@x pdftex.web l.10109
    else if cur_val_level<glue_val then cur_val:=sa_int(cur_ptr)
@y
    else if cur_val_level<glue_val then
      begin rs_read(cur_ptr); cur_val:=sa_int(cur_ptr);
      end
@z

@x pdftex.web l.11545 (after changes/lineshift.ch) - scan_toks expands in a body
  if cur_cmd<>the then expand
  else  begin ls_the_begin(macro_def); q:=the_toks;
@y
  if cur_cmd<>the then
    begin rs_def_expand(macro_def,p); expand;
    end
  else  begin ls_the_begin(macro_def); rs_tail(p); q:=the_toks;
@z

@x pdftex.web l.12041 (after changes/lineshift.ch) - \ifx: two lists compared
begin ls_use(cur_chr); ls_use(equiv(n));
p:=link(cur_chr); q:=link(equiv(n)); {omit reference counts}
@y
begin ls_use_ifx(cur_chr); ls_use_ifx(equiv(n));
p:=link(cur_chr); q:=link(equiv(n)); {omit reference counts}
@z

@x pdftex.web l.12049
  b:=((p=null)and(q=null));
  end;
@y
  b:=((p=null)and(q=null));
  rs_ifx(cur_chr,equiv(n),b);
  end;
@z

@x pdftex.web l.31990 (after changes/boxmemo.ch) - a sparse register's command
if bm_rec_on then if q<>register then flashtex_bm_reg_loc(l,e);
@y
if bm_rec_on then if q<>register then flashtex_bm_reg_loc(l,e);
if e then rs_reg_cmd(l,q,a);
@z

@x pdftex.web l.32037 - ... and the value it assigns
if p<glue_val then sa_word_define(l,cur_val)
@y
if p<glue_val then
  begin if e then rs_reg_set(l,q,a,cur_val);
  sa_word_define(l,cur_val);
  end
@z

@x pdftex.web l.39689 - show_sa prints an element
begin begin_diagnostic; print_char("{"); print(s); print_char(" ");
@y
begin rs_touch(p); begin_diagnostic; print_char("{"); print(s); print_char(" ");
@z

@x pdftex.web l.40009 - sa_restore restores an element
begin repeat p:=sa_loc(sa_chain);
@y
begin repeat p:=sa_loc(sa_chain); rs_touch(p);
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ @<Declare the routines of pdf\TeX's C parts@>=
procedure rs_read(@!p:pointer); external;
procedure rs_reg_cmd(@!l:pointer;@!q:integer;@!a:integer); external;
procedure rs_reg_set(@!l:pointer;@!q:integer;@!a:integer;@!v:integer); external;
procedure rs_touch(@!p:pointer); external;
procedure rs_def_expand(@!d:boolean;@!t:pointer); external;
procedure rs_tail(@!t:pointer); external;
procedure rs_ifx(@!p:pointer;@!q:pointer;@!b:boolean); external;
procedure ls_use_ifx(@!p:pointer); external;

@* \[55] Index.
@z
