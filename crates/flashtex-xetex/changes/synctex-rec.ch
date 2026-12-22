% changes/synctex-rec.ch -- the calls that write SyncTeX's file.
%
% changes/synctex.ch gives XeTeX SyncTeX's memory layout and \synctex. This
% file adds the recording calls of synctex-rec.ch0, synctex-e-rec.ch0 and
% synctex-xe-rec.ch3 (synctexdir/am/synctex.am's |xetex_ch_synctex|), at
% the same places: the file opened, the start and end of each sheet
% (|ship_out|), each box |hlist_out| and |vlist_out| output, void or not
% (a void box of an upwards vlist as synctex-xe-rec.ch3 records it, at its
% baseline), the point after each run of characters, each kern, math node,
% rule and glue of an hlist, and the end of the run. They call the
% controller, synctex.c, ported as flashtex_engine::synctex (the same code
% as the pdfTeX engine's; src/synctex.rs gives it XeTeX's node layout and
% output). It applies last, because TeX Live applies these files after
% xetex.ch, and its hunks match the WEB the earlier change files leave.
%
% GPL-2.0-or-later, like the rest of crates/flashtex-xetex.

@x synctex-rec.ch0: the controller learns of each file opened
@<Prepare new file {\sl Sync\TeX} information@>;
@<Read the first line of the new file@>;
@y
@<Prepare new file {\sl Sync\TeX} information@>;
synctex_start_input; {tell the {\sl Sync\TeX} controller}
@<Read the first line of the new file@>;
@z

@x synctex-rec.ch0: each hlist
while p<>null do @<Output node |p| for |hlist_out| and move to the next node,
  maintaining the condition |cur_v=base_line|@>;
@y
@<Start hlist {\sl Sync\TeX} information record@>;
while p<>null do @<Output node |p| for |hlist_out| and move to the next node,
  maintaining the condition |cur_v=base_line|@>;
@<Finish hlist {\sl Sync\TeX} information record@>;
@z

@x synctex-rec.ch0: the point after a run of characters
  until not is_char_node(p);
@y
  until not is_char_node(p);
  @<Record current point {\sl Sync\TeX} information@>;
@z

@x synctex-e-rec.ch0: kerns and math nodes (not margin kerns)
kern_node:cur_h:=cur_h+width(p);
math_node: @<Handle a math node in |hlist_out|@>;
@y
kern_node: begin
  @<Record |kern_node| {\sl Sync\TeX} information@>;
  cur_h:=cur_h+width(p);
end;
math_node: begin
  @<Record |math_node| {\sl Sync\TeX} information@>;
  @<Handle a math node in |hlist_out|@>;
end;
@z

@x synctex-rec.ch0: rules and glue
move_past: cur_h:=cur_h+rule_wd;
@y
move_past: begin
  cur_h:=cur_h+rule_wd;
  @<Record horizontal |rule_node| or |glue_node| {\sl Sync\TeX} information@>;
end;
@z

@x synctex-rec.ch0: a void box in an hlist
if list_ptr(p)=null then cur_h:=cur_h+width(p)
@y
if list_ptr(p)=null then begin
  @<Record void list {\sl Sync\TeX} information@>;
  cur_h:=cur_h+width(p);
end
@z

@x synctex-xe-rec.ch3: each vlist
if upwards then cur_v:=cur_v+depth(this_box) else cur_v:=cur_v-height(this_box);
top_edge:=cur_v;
while p<>null do @<Output node |p| for |vlist_out| and move to the next node,
  maintaining the condition |cur_h=left_edge|@>;
@y
@<Start vlist {\sl Sync\TeX} information record@>;
if upwards then cur_v:=cur_v+depth(this_box) else cur_v:=cur_v-height(this_box);
top_edge:=cur_v;
while p<>null do @<Output node |p| for |vlist_out| and move to the next node,
  maintaining the condition |cur_h=left_edge|@>;
@<Finish vlist {\sl Sync\TeX} information record@>;
@z

@x synctex-xe-rec.ch3: a void box in a vlist, recorded at its baseline
if list_ptr(p)=null then begin
    if upwards then cur_v:=cur_v-depth(p)-height(p) else cur_v:=cur_v+height(p)+depth(p);
  end
@y
if list_ptr(p)=null then begin
  if upwards then cur_v:=cur_v-depth(p) else cur_v:=cur_v+height(p);
  @<Record void list {\sl Sync\TeX} information@>;
  if upwards then cur_v:=cur_v-height(p) else cur_v:=cur_v+depth(p);
end
@z

@x synctex-rec.ch0: each sheet
@!old_setting:0..max_selector; {saved |selector| setting}
begin
if job_name=0 then open_log_file;
@y
@!old_setting:0..max_selector; {saved |selector| setting}
begin @<Start sheet {\sl Sync\TeX} information record@>;
begin
if job_name=0 then open_log_file;
@z

@x synctex-rec.ch0
@<Flush the box from memory, showing statistics if requested@>;
if ckpt_on_shipout<>0 then ckpt_request:=ckpt_on_shipout;
end;
@y
@<Flush the box from memory, showing statistics if requested@>;
if ckpt_on_shipout<>0 then ckpt_request:=ckpt_on_shipout;
end;
@<Finish sheet {\sl Sync\TeX} information record@>;
end;
@z

@x synctex-mem.ch0: the controller reads the command line
history:=spotless; {ready to go!}
main_control; {come to life}
final_cleanup; {prepare for death}
end_of_TEX: close_files_and_terminate;
@y
history:=spotless; {ready to go!}
@<Initialize synctex primitive@>
main_control; {come to life}
final_cleanup; {prepare for death}
end_of_TEX: close_files_and_terminate;
@z

@x synctex-rec.ch0: the end of the run
wake_up_terminal; @<Finish the \.{DVI} file@>;
if log_opened then
@y
wake_up_terminal; @<Finish the \.{DVI} file@>;
@<Close {\sl Sync\TeX} file and write status@>;
if log_opened then
@z

@x
@* \[55] Index.
@y
@ @<Declare the routines of \XeTeX's C parts@>=
{\.{flashtex\_engine::synctex}, through \.{src/synctex.rs}}
procedure synctex_reset; external;
procedure synctex_init_command; external;
procedure synctex_start_input; external;
procedure synctex_terminate(@!lo:boolean); external;
procedure synctex_sheet(@!m:integer); external;
procedure synctex_teehs; external;
procedure synctex_vlist(@!b:pointer); external;
procedure synctex_tsilv(@!b:pointer); external;
procedure synctex_void_vlist(@!q,@!b:pointer); external;
procedure synctex_hlist(@!b:pointer); external;
procedure synctex_tsilh(@!b:pointer); external;
procedure synctex_void_hlist(@!q,@!b:pointer); external;
procedure synctex_math(@!q,@!b:pointer); external;
procedure synctex_horizontal_rule_or_glue(@!q,@!b:pointer); external;
procedure synctex_kern(@!q,@!b:pointer); external;
procedure synctex_current; external;

@ The controller starts each run afresh.

@<Set init...@>=
synctex_reset;

@ synctex-mem.ch0: the controller reads the command line once \TeX\ is
ready to go (or at the first file opened, whichever comes first).

@<Initialize synctex primitive@>=
synctex_init_command;

@ synctex-rec.ch0's messages.

@<Close {\sl Sync\TeX} file and write status@>=
synctex_terminate(log_opened); {let the {\sl Sync\TeX} controller close its files}

@ @<Start sheet {\sl Sync\TeX} information record@>=
synctex_sheet(mag);

@ @<Finish sheet {\sl Sync\TeX} information record@>=
synctex_teehs;

@ @<Start vlist {\sl Sync\TeX} information record@>=
synctex_vlist(this_box);

@ @<Finish vlist {\sl Sync\TeX} information record@>=
synctex_tsilv(this_box);

@ @<Start hlist {\sl Sync\TeX} information record@>=
synctex_hlist(this_box);

@ @<Finish hlist {\sl Sync\TeX} information record@>=
synctex_tsilh(this_box);

@ @<Record void list {\sl Sync\TeX} information@>=
  if type(p)=vlist_node then begin
      synctex_void_vlist(p,this_box);
    end
  else begin
      synctex_void_hlist(p,this_box);
    end;

@ @<Record current point {\sl Sync\TeX} information@>=
synctex_current;

@ @<Record horizontal |rule_node| or |glue_node| {\sl Sync\TeX} information@>=
synctex_horizontal_rule_or_glue(p,this_box);

@ @<Record |kern_node| {\sl Sync\TeX} information@>=
synctex_kern(p,this_box);

@ @<Record |math_node| {\sl Sync\TeX} information@>=
synctex_math(p,this_box);

@* \[55] Index.
@z
