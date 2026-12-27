% changes/lineshift.ch -- where the line-shift journal observes the engine
% (the pdfTeX engine's changes/lineshift.ch, for xetex.web; DESIGN.md
% section 5.3, rule (c); docs/design/xetex/INCREMENTAL.md): an edit that adds
% or removes line breaks moves every later line of its file by the same
% number, and the convergence test (src/conv.rs) allows for that. This file
% adds the calls that tell it where the old run printed or computed with a
% line number, and the variables that say which file each line the state
% holds is of, and nothing else: every routine is hand-written in
% src/lineshift.rs, only reads TeX's variables, never prints and never
% changes what the program computes.
%
% What each routine and variable is for is said in the pdfTeX engine's file,
% whose hunks these are, but for: |bad_utf8_warning|, which prints the line
% (xetex.web only); the condition stack's push with the source map's marks
% around its node; and the token uses, which are the register log's too
% (changes/regtrack.ch). The \.{\\ifx} hunk is applied after that log's.
%
% GPL-2.0-or-later, like the rest of crates/flashtex-xetex.

@x tex.ch [6.84] as web2c.ch has it - "E": the editor's line
  edit_line:=line;
@y
  edit_line:=line; ls_print_level(in_open);
@z

@x xetex.web - delete_token_ref: a list freed loses its taint
begin if token_ref_count(p)=null then flush_list(p)
@y
begin if token_ref_count(p)=null then
  begin ls_free(p); flush_list(p);
  end
@z

@x xetex.web - push_nest: the new level's line is of the current file
incr(nest_ptr); head:=get_avail; tail:=head; prev_graf:=0; mode_line:=line;
@y
incr(nest_ptr); head:=get_avail; tail:=head; prev_graf:=0; mode_line:=line;
ls_nest_tag[nest_ptr]:=synctex_tag;
@z

@x xetex.web - show_activities: a mode's line
  print(" entered at line "); print_int(abs(nest[p].ml_field));
@y
  ls_print_unknown(nest[p].ml_field);
  print(" entered at line "); print_int(abs(nest[p].ml_field));
@z

@x xetex.web - new_save_level: the group's line is of the current file
incr(cur_level); incr(save_ptr);
end;
@y
incr(cur_level); incr(save_ptr);
ls_grp_tag[cur_level]:=synctex_tag;
end;
@z

@x xetex.web - show_token_list: a list shown
@!n:ASCII_code; {the highest parameter number, as an ASCII digit}
begin match_chr:="#"; n:="0"; tally:=0;
@y
@!n:ASCII_code; {the highest parameter number, as an ASCII digit}
begin ls_show(p); match_chr:="#"; n:="0"; tally:=0;
@z

@x xetex.web - show_context: a file level's line
  if index=in_open then print_int(line)
@y
  ls_print_level(index);
  if index=in_open then print_int(line)
@z

@x xetex.web - check_outer_validity: where skipping began
    print("; all text was ignored after line "); print_int(skip_line);
@y
    ls_print_unknown(skip_line);
    print("; all text was ignored after line "); print_int(skip_line);
@z

@x xetex.web - macro_call: a list expanded
warning_index:=cur_cs; ref_count:=cur_chr; r:=link(ref_count); n:=0;
@y
warning_index:=cur_cs; ref_count:=cur_chr; ls_use(ref_count);
r:=link(ref_count); n:=0;
@z

@x xetex.web - scan_something_internal: \inputlineno
  input_line_no_code: cur_val:=line;
@y
  input_line_no_code: begin cur_val:=line; ls_line_read;
    end;
@z

@x xetex.web - the_toks: scan_toks's own \the of a definition
@!c:small_number; {value of |cur_chr|}
begin @<Handle \.{\\unexpanded} or \.{\\detokenize} and |return|@>;@/
get_x_token; scan_something_internal(tok_val,false);
@y
@!c:small_number; {value of |cur_chr|}
@!ls_mine:boolean; {this is |scan_toks|'s \.{\\the} in a definition's body}
begin ls_mine:=ls_the_take;
@<Handle \.{\\unexpanded} or \.{\\detokenize} and |return|@>;@/
get_x_token; if ls_mine then ls_the_direct;
scan_something_internal(tok_val,false);
@z

@x xetex.web - scan_toks: the list is complete
found: scanner_status:=normal;
@y
found: scanner_status:=normal; ls_toks_done(macro_def);
@z

@x xetex.web - scan_toks: its own \the
  else  begin q:=the_toks;
@y
  else  begin ls_the_begin(macro_def); q:=the_toks;
@z

@x xetex.web - push the condition stack: the line is of the current file
cond_ptr:=p; cur_if:=cur_chr; if_limit:=if_code; if_line:=line;
end
@y
cond_ptr:=p; cur_if:=cur_chr; if_limit:=if_code; if_line:=line;
incr(ls_cond_depth);
if ls_cond_depth<=ls_cond_size then ls_cond_tag[ls_cond_depth]:=synctex_tag;
end
@z

@x xetex.web - pop the condition stack
cur_if:=subtype(p); if_limit:=type(p); cond_ptr:=link(p);
@y
cur_if:=subtype(p); if_limit:=type(p); cond_ptr:=link(p); decr(ls_cond_depth);
@z

@x xetex.web, after changes/regtrack.ch - \ifx: two lists compared
p:=link(cur_chr); q:=link(equiv(n)); {omit reference counts}
@y
ls_use(cur_chr); ls_use(equiv(n));
p:=link(cur_chr); q:=link(equiv(n)); {omit reference counts}
@z

@x xetex.web - hpack: a box report's lines
dg_box_begin(r); if output_active then print(") has occurred while \output is active")
else  begin if pack_begin_line<>0 then
@y
dg_box_begin(r); if output_active then print(") has occurred while \output is active")
else  begin ls_box_lines; if pack_begin_line<>0 then
@z

@x xetex.web - vpackage: a box report's lines
dg_box_begin(r); if output_active then print(") has occurred while \output is active")
else  begin if pack_begin_line<>0 then {it's actually negative}
@y
dg_box_begin(r); if output_active then print(") has occurred while \output is active")
else  begin ls_box_lines; if pack_begin_line<>0 then {it's actually negative}
@z

@x xetex.web - bad_utf8_warning: the line it is on
    print(" at line ");
    print_int(line);
@y
    print(" at line ");
    ls_print_level(in_open); print_int(line);
@z

@x xetex.web - fin_align: the box reports' line is the alignment's
save_ptr:=save_ptr-2; pack_begin_line:=-mode_line;
@y
save_ptr:=save_ptr-2; pack_begin_line:=-mode_line;
ls_pack_tag:=ls_nest_tag[nest_ptr];
@z

@x xetex.web - line_break: ... and the paragraph's
begin pack_begin_line:=mode_line; {this is for over/underfull box messages}
@y
begin pack_begin_line:=mode_line; {this is for over/underfull box messages}
ls_pack_tag:=ls_nest_tag[nest_ptr];
@z

@x xetex.web - final_cleanup: an incomplete \if's line
    begin print(" on line "); print_int(if_line);
@y
    begin ls_print_unknown(if_line); print(" on line "); print_int(if_line);
@z

@x xetex.web - final_cleanup: the condition stack popped
  cond_ptr:=link(cond_ptr); free_node(temp_ptr,if_node_size);
@y
  cond_ptr:=link(cond_ptr); free_node(temp_ptr,if_node_size); decr(ls_cond_depth);
@z

@x xetex.web - print_group: a group's line
  print_int(saved(-1));
@y
  ls_print_unknown(saved(-1)); print_int(saved(-1));
@z

@x xetex.web - print_if_line: a conditional's line
@d print_if_line(#)==if #<>0 then
  begin print(" entered on line "); print_int(#);
@y
@d print_if_line(#)==if #<>0 then
  begin ls_print_unknown(#); print(" entered on line "); print_int(#);
@z

@x changes/synctex.ch - a file opened: which one its tag is
begin incr(synctex_tag_counter); synctex_tag:=synctex_tag_counter;
@y
begin incr(synctex_tag_counter); synctex_tag:=synctex_tag_counter;
if synctex_tag<=ls_tag_size then
  ls_tag_file[synctex_tag]:=full_source_filename_stack[in_open];
@z

@x changes/web2c-run.ch - print_file_line: a file level's line
    if level=in_open then print_int (line)
@y
    ls_print_level(level);
    if level=in_open then print_int (line)
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ The line-shift journal's routines (src/lineshift.rs, see the top of
changes/lineshift.ch).

@ Which file each open semantic level, group and conditional took its line
from: the SyncTeX tag of the input level that was being read when it began
(a file's, which token lists inherit; 0 in a \.{\\scantokens} pseudo
file). Nothing \TeX\ computes reads them; the incremental engine does, to
tell a line an edit moved from one it did not. Conditionals nested deeper
than |ls_cond_size| have none. |ls_tag_file| names the file of each tag, so
that a level, group or conditional begun in a file that is closed again is
still known to be that file's.

@d ls_cond_size=1000 {conditionals whose file is known}
@d ls_tag_size=65535 {files opened whose name is kept by their tag}

@<Glob...@>=
@!ls_nest_tag:array[0..nest_size] of integer; {|mode_line|'s file}
@!ls_grp_tag:array[0..max_quarterword] of integer; {a group's line's file}
@!ls_cond_tag:array[0..ls_cond_size] of integer; {a conditional's line's file}
@!ls_cond_depth:integer; {conditionals open}
@!ls_pack_tag:integer; {|pack_begin_line|'s file, when it is not 0}
@!ls_taints:integer; {definitions holding confined reads (the hooks' fast test)}
@!ls_taint_bits:integer; {a filter of their lists' locations (the hooks' second test)}
@!ls_the_def:boolean; {|scan_toks|'s \.{\\the} in a definition is next}
@!ls_def_reads:boolean; {the definition being scanned holds confined reads}
@!ls_tag_file:array[0..ls_tag_size] of str_number;
  {the full name of the file each SyncTeX tag was given to}

@ @<Set init...@>=
ls_cond_depth:=0;

@ @<Declare the routines of \XeTeX's C parts@>=
procedure ls_line_read; external;
procedure ls_the_begin(@!d:boolean); external;
function ls_the_take:boolean; external;
procedure ls_the_direct; external;
procedure ls_toks_done(@!d:boolean); external;
procedure ls_use(@!p:pointer); external;
procedure ls_show(@!p:integer); external;
procedure ls_free(@!p:pointer); external;
procedure ls_print_level(@!j:integer); external;
procedure ls_print_unknown(@!v:integer); external;
procedure ls_box_lines; external;

@* \[55] Index.
@z
