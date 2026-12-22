% changes/synctex.ch -- SyncTeX: its memory layout, the \synctex parameter
% and the calls that write the .synctex file.
%
% TeX Live's pdfTeX includes SyncTeX: pdftexdir/am/pdftex.am applies
% |pdftex_ch_synctex| (synctexdir/am/synctex.am), that is synctex-def.ch0,
% synctex-mem.ch0, synctex-e-mem.ch0, synctex-e-mem.ch1, synctex-rec.ch0,
% synctex-rec.ch1, synctex-e-rec.ch0 and synctex-pdf-rec.ch2, with synctex.c
% behind them. They add the integer parameter \synctex (after e-TeX's, as
% synctex-e-mem.ch1 places it) and two words of source position, the file
% tag and the line, at the end of every box, rule, glue, kern, math and
% penalty node; and |get_node| writes the current tag and line into the last
% two words of every node of |medium_node_size| words or more.
%
% That layout shows beyond \tracingstats memory accounting. |get_node| does
% not clear a node, and a box that |hpack| makes with |m=cal_expand_ratio|
% and |font_expand_ratio=0| (a line under \pdfadjustspacing that needs no
% expansion) keeps whatever |glue_set|, |glue_sign| and |glue_order| its
% words held before, which \showbox prints. So the node sizes, the copies of
% the source-position words and the values |get_node| writes into them are
% re-specified here, hunk for hunk as those files make them (each change
% names its origin).
%
% So are the recording calls of synctex-rec.ch0, synctex-rec.ch1,
% synctex-e-rec.ch0 and synctex-pdf-rec.ch2, at the same places: the file
% opened, the start and end of each sheet (|dvi_ship_out|, and
% |pdf_ship_out| for a page or a form), each box |hlist_out|, |vlist_out|,
% |pdf_hlist_out| and |pdf_vlist_out| output, void or not, the point after
% each run of characters, each kern, math node, rule and glue of an hlist, a
% form used (|out_form|), and the end of the run. They call the controller,
% synctex.c, ported as src/synctex.rs; it reads |mem| and writes only
% \synctex (and, once it is off for a reason this file does not see, a file's
% |synctex_node_tag|, its counter and |synctex_state|). This file's ``Prepare
% new file'' section numbers the files \TeX\ opens with |start_input| 1, 2,
% ..., as synctex.c's |synctexstartinput| does, and that number is the file's
% tag (synctex.c gives tag 0 after $2^{32}-1$ files; this counter does not get
% there). synctex.c stops numbering once SyncTeX is off, which it is from the
% first page or form shipped out with \synctex=0, or from the start under
% `-synctex=0`: the files opened after that keep the tag of the level that
% opens them, and |get_node| writes that tag into the nodes made while they
% are read (|synctex_node_tag|). The line-shift journal (changes/lineshift.ch)
% goes on telling the files apart by |synctex_tag|, which keeps numbering them
% all.
%
% GPL-2.0-or-later, like the rest of crates/flashtex-engine.

@x pdftex.web l.3230 - synctex-rec.ch0: get_node writes the SyncTeX information
get_node:=r;
@y
@<Initialize bigger nodes with {\sl Sync\TeX} information@>;
get_node:=r;
@z

@x pdftex.web l.3409 - synctex-def.ch0, synctex-mem.ch0: box nodes are synchronized
@d hlist_node=0 {|type| of hlist nodes}
@d box_node_size=7 {number of words to allocate for a box node}
@y
@d synctex_field_size=2 {two integers for file tag and line}
@d sync_tag(#) == mem[#-synctex_field_size].int {the tag subfield}
@d sync_line(#) == mem[#-synctex_field_size+1].int {the line subfield}
@#
@d hlist_node=0 {|type| of hlist nodes}
@d box_node_size=7+synctex_field_size {number of words to allocate for a box node}
@z

@x pdftex.web l.3456 - synctex-mem.ch0: rule nodes are synchronized
@d rule_node_size=4 {number of words to allocate for a rule node}
@y
@d rule_node_size=4+synctex_field_size {number of words to allocate for a rule node}
@z

@x pdftex.web l.3495 - synctex-mem.ch0: math, glue, kern and penalty nodes are synchronized
@d small_node_size=2 {number of words to allocate for most node types}
@y
@d small_node_size=2 {number of words to allocate for most node types}
@d medium_node_size=small_node_size+synctex_field_size {number of words to
           allocate for synchronized node types like math, kern, glue and penalty nodes}
@z

@x pdftex.web l.3628 - synctex-mem.ch0
begin p:=get_node(small_node_size); type(p):=math_node;
@y
begin p:=get_node(medium_node_size); type(p):=math_node;
@z

@x pdftex.web l.3724 - synctex-mem.ch0
begin p:=get_node(small_node_size); type(p):=glue_node; subtype(p):=n+1;
@y
begin p:=get_node(medium_node_size); type(p):=glue_node; subtype(p):=n+1;
@z

@x pdftex.web l.3736 - synctex-mem.ch0
begin p:=get_node(small_node_size); type(p):=glue_node; subtype(p):=normal;
@y
begin p:=get_node(medium_node_size); type(p):=glue_node; subtype(p):=normal;
@z

@x pdftex.web l.3803 - synctex-mem.ch0
begin p:=get_node(small_node_size); type(p):=kern_node;
@y
begin p:=get_node(medium_node_size); type(p):=kern_node;
@z

@x pdftex.web l.3826 - synctex-mem.ch0
begin p:=get_node(small_node_size); type(p):=penalty_node;
@y
begin p:=get_node(medium_node_size); type(p):=penalty_node;
@z

@x pdftex.web l.4551 - synctex-mem.ch0: free nodes with proper size
    glue_node: begin fast_delete_glue_ref(glue_ptr(p));
      if leader_ptr(p)<>null then flush_node_list(leader_ptr(p));
      end;
    kern_node,math_node,penalty_node: do_nothing;
@y
    glue_node: begin fast_delete_glue_ref(glue_ptr(p));
      if leader_ptr(p)<>null then flush_node_list(leader_ptr(p));
        free_node(p, medium_node_size);
        goto done;
      end;
    kern_node,math_node,penalty_node:begin
        free_node(p, medium_node_size);
        goto done;
      end;
@z

@x pdftex.web l.4626 - synctex-rec.ch0: a copied box keeps its SyncTeX information
hlist_node,vlist_node,unset_node: begin r:=get_node(box_node_size);
@y
hlist_node,vlist_node,unset_node: begin r:=get_node(box_node_size);
  @<Copy the box {\sl Sync\TeX} information@>;
@z

@x pdftex.web l.4631 - synctex-rec.ch0: a copied rule keeps what get_node wrote
rule_node: begin r:=get_node(rule_node_size); words:=rule_node_size;
@y
rule_node: begin r:=get_node(rule_node_size); words:=rule_node_size-synctex_field_size;
  {{\sl Sync\TeX}: do not let \TeX\ copy the {\sl Sync\TeX} information}
  @<Copy the rule {\sl Sync\TeX} information@>;
@z

@x pdftex.web l.4640 - synctex-mem.ch0, synctex-rec.ch0
glue_node: begin r:=get_node(small_node_size); add_glue_ref(glue_ptr(p));
@y
glue_node: begin r:=get_node(medium_node_size); add_glue_ref(glue_ptr(p));
  @<Copy the medium sized node {\sl Sync\TeX} information@>;
@z

@x pdftex.web l.4643 - synctex-mem.ch0
kern_node,math_node,penalty_node: begin r:=get_node(small_node_size);
  words:=small_node_size;
  end;
@y
kern_node,math_node,penalty_node: begin r:=get_node(medium_node_size);
  words:=medium_node_size;
  end;
@z

@x pdftex.web l.5736 - synctex-e-mem.ch1: \synctex is the last integer parameter
@d int_pars=etex_int_pars {total number of integer parameters}
@y
@d synctex_code=etex_int_pars
@d int_pars=synctex_code+1 {total number of integer parameters}
@z

@x pdftex.web l.7693 - synctex-mem.ch0: each input level has a SyncTeX tag
  @!start_field,@!loc_field, @!limit_field, @!name_field: halfword;
  end;
@y
  @!start_field,@!loc_field, @!limit_field, @!name_field: halfword;
  @!synctex_tag_field: integer; {stack the tag of the current file}
  @!synctex_node_tag_field: integer; {stack the tag |get_node| writes}
  end;
@z

@x pdftex.web l.7711 - synctex-mem.ch0
@d name==cur_input.name_field {name of the current file}
@y
@d name==cur_input.name_field {name of the current file}
@d synctex_tag==cur_input.synctex_tag_field {{\sl Sync\TeX} tag of the current file}
@d synctex_node_tag==cur_input.synctex_node_tag_field
  {synctex.c's tag of the current file, which nodes get}
@z

@x pdftex.web l.8328 - synctex-rec.ch0: terminal input has tag 0
name:=0; {|terminal_input| is now |true|}
@y
name:=0; {|terminal_input| is now |true|}
@<Prepare terminal input {\sl Sync\TeX} information@>;
@z

@x pdftex.web l.12578 - synctex-rec.ch0: a new file gets a new tag
@<Read the first line of the new file@>;
end;
@y
@<Prepare new file {\sl Sync\TeX} information@>;
synctex_start_input; {give control to the {\sl Sync\TeX} controller}
@<Read the first line of the new file@>;
end;
@z

@x pdftex.web l.14647 - synctex-rec.ch0: hlist_out records the box it outputs
while p<>null do @<Output node |p| for |hlist_out| and move to the next node,
  maintaining the condition |cur_v=base_line|@>;
@y
@<Start hlist {\sl Sync\TeX} information record@>;
while p<>null do @<Output node |p| for |hlist_out| and move to the next node,
  maintaining the condition |cur_v=base_line|@>;
@<Finish hlist {\sl Sync\TeX} information record@>;
@z

@x pdftex.web l.14671 - synctex-rec.ch0: the point after a run of characters
  until not is_char_node(p);
@y
  until not is_char_node(p);
  @<Record current point {\sl Sync\TeX} information@>;
@z

@x pdftex.web l.14695 - synctex-e-rec.ch0, synctex-pdf-rec.ch2: kern and math nodes
margin_kern_node,
kern_node:cur_h:=cur_h+width(p);
math_node: @<Handle a math node in |hlist_out|@>;
@y
margin_kern_node:cur_h:=cur_h+width(p);
kern_node: begin
  @<Record |kern_node| {\sl Sync\TeX} information@>;
  cur_h:=cur_h+width(p);
end;
math_node: begin
  @<Record |math_node| {\sl Sync\TeX} information@>;
  @<Handle a math node in |hlist_out|@>;
end;
@z

@x pdftex.web l.14704 - synctex-rec.ch0: rules and glue
move_past: cur_h:=cur_h+rule_wd;
@y
move_past: begin
  cur_h:=cur_h+rule_wd;
  @<Record horizontal |rule_node| or |glue_node| {\sl Sync\TeX} information@>;
end;
@z

@x pdftex.web l.14709 - synctex-rec.ch0: a void box in an hlist
if list_ptr(p)=null then cur_h:=cur_h+width(p)
@y
if list_ptr(p)=null then begin
  @<Record void list {\sl Sync\TeX} information@>;
  cur_h:=cur_h+width(p);
end
@z

@x pdftex.web l.14855 - synctex-rec.ch0, synctex-rec.ch1: vlist_out records the box it outputs
save_loc:=dvi_offset+dvi_ptr; left_edge:=cur_h; cur_v:=cur_v-height(this_box);
top_edge:=cur_v;
while p<>null do @<Output node |p| for |vlist_out| and move to the next node,
  maintaining the condition |cur_h=left_edge|@>;
@y
save_loc:=dvi_offset+dvi_ptr; left_edge:=cur_h;
@<Start vlist {\sl Sync\TeX} information record@>;
cur_v:=cur_v-height(this_box);
top_edge:=cur_v;
while p<>null do @<Output node |p| for |vlist_out| and move to the next node,
  maintaining the condition |cur_h=left_edge|@>;
@<Finish vlist {\sl Sync\TeX} information record@>;
@z

@x pdftex.web l.14892 - synctex-rec.ch1: a void box in a vlist, at its baseline
if list_ptr(p)=null then cur_v:=cur_v+height(p)+depth(p)
@y
if list_ptr(p)=null then begin
  cur_v:=cur_v+height(p);
  @<Record void list {\sl Sync\TeX} information@>;
  cur_v:=cur_v+depth(p);
end
@z

@x pdftex.web l.14997 - synctex-rec.ch0: a DVI page is a sheet
@!old_setting:0..max_selector; {saved |selector| setting}
@y
@!old_setting:0..max_selector; {saved |selector| setting}
begin synctex_note_sheet; @<Start sheet {\sl Sync\TeX} information record@>;
@z

@x pdftex.web l.15021 - synctex-rec.ch0
@<Flush the box from memory, showing statistics if requested@>;
end;
@y
@<Flush the box from memory, showing statistics if requested@>;
end;
@<Finish sheet {\sl Sync\TeX} information record@>;
end;
@z

@x pdftex.web l.18784 - synctex-pdf-rec.ch2: pdf_hlist_out records the box it outputs
while p<>null do
    @<Output node |p| for |pdf_hlist_out| and move to the next node,
    maintaining the condition |cur_v=base_line|@>;
@y
@<Start hlist {\sl Sync\TeX} information record@>;
while p<>null do
    @<Output node |p| for |pdf_hlist_out| and move to the next node,
    maintaining the condition |cur_v=base_line|@>;
@<Finish hlist {\sl Sync\TeX} information record@>;
@z

@x pdftex.web l.18809 - synctex-pdf-rec.ch2
  until not is_char_node(p);
@y
  until not is_char_node(p);
  @<Record current point {\sl Sync\TeX} information@>;
@z

@x pdftex.web l.18822 - synctex-pdf-rec.ch2
margin_kern_node,
kern_node:cur_h:=cur_h+width(p);
math_node: @<Handle a math node in |hlist_out|@>;
@y
margin_kern_node:cur_h:=cur_h+width(p);
kern_node: begin
  @<Record |kern_node| {\sl Sync\TeX} information@>;
  cur_h:=cur_h+width(p);
end;
math_node: begin
  @<Record |math_node| {\sl Sync\TeX} information@>;
  @<Handle a math node in |hlist_out|@>;
end;
@z

@x pdftex.web l.18831 - synctex-pdf-rec.ch2
move_past: cur_h:=cur_h+rule_wd;
@y
move_past: begin
  cur_h:=cur_h+rule_wd;
  @<Record horizontal |rule_node| or |glue_node| {\sl Sync\TeX} information@>;
end;
@z

@x pdftex.web l.18836 - synctex-pdf-rec.ch2
if list_ptr(p)=null then cur_h:=cur_h+width(p)
@y
if list_ptr(p)=null then
  begin
    @<Record void list {\sl Sync\TeX} information@>;
    cur_h:=cur_h+width(p);
  end
@z

@x pdftex.web l.18935 - synctex-pdf-rec.ch2: pdf_vlist_out records the box it outputs
left_edge:=cur_h; cur_v:=cur_v-height(this_box); top_edge:=cur_v;
@y
left_edge:=cur_h;
@<Start vlist {\sl Sync\TeX} information record@>;
cur_v:=cur_v-height(this_box); top_edge:=cur_v;
@z

@x pdftex.web l.18937 - synctex-pdf-rec.ch2
while p<>null do
    @<Output node |p| for |pdf_vlist_out| and move to the next node,
    maintaining the condition |cur_h=left_edge|@>;
@y
while p<>null do
    @<Output node |p| for |pdf_vlist_out| and move to the next node,
    maintaining the condition |cur_h=left_edge|@>;
@<Finish vlist {\sl Sync\TeX} information record@>;
@z

@x pdftex.web l.18972 - synctex-pdf-rec.ch2
if list_ptr(p)=null then cur_v:=cur_v+height(p)+depth(p)
@y
if list_ptr(p)=null then begin
  cur_v:=cur_v+height(p);
  @<Record void list {\sl Sync\TeX} information@>;
  cur_v:=cur_v+depth(p);
end
@z

@x pdftex.web l.19144 - synctex-pdf-rec.ch2: a PDF page is a sheet, a form a nested one
@<(\pdfTeX) Ship box |p| out@>;
@y
synctex_note_sheet; {|synctexsheet| or |synctexpdfxform|}
pdf_output_value:=pdf_output; {{\sl Sync\TeX}: we assume that |pdf_output| is properly set up}
if shipping_page then synctex_sheet(mag) @+else synctex_pdfxform(p);
@<(\pdfTeX) Ship box |p| out@>;
if shipping_page then synctex_teehs @+else synctex_mrofxfdp;
@z

@x pdftex.web l.22327 - synctex-mem.ch0: the italic correction is a kern
    begin free_node(r,small_node_size); link(q):=null;
@y
    begin free_node(r,medium_node_size); link(q):=null;
@z

@x pdftex.web l.26545 - synctex-rec.ch0
  begin link(t):=new_kern(w); t:=link(t); w:=0;
@y
  begin link(t):=new_kern(w); t:=link(t); w:=0;
    sync_tag(t+medium_node_size):=0; {{\sl Sync\TeX}: do nothing, it is too late}
@z

@x pdftex.web l.33402 - synctex-mem.ch0: the controller reads the command line
history:=spotless; {ready to go!}
@y
history:=spotless; {ready to go!}
@<Initialize synctex primitive@>
@z

@x pdftex.web l.33438 - synctex-pdf-rec.ch2: no PDF file, no .synctex file
        remove_pdffile;
@y
        remove_pdffile;
		synctex_abort(log_opened);
@z

@x pdftex.web l.33465 - synctex-rec.ch0: the controller closes its file
if log_opened then
  begin wlog_cr; a_close(log_file); selector:=selector-2;
@y
@<Close {\sl Sync\TeX} file and write status@>;
if log_opened then
  begin wlog_cr; a_close(log_file); selector:=selector-2;
@z

@x pdftex.web l.36754 - synctex-pdf-rec.ch2: a form used
procedure out_form(p: pointer);
begin
@y
procedure out_form(p: pointer);
begin
  synctex_pdfrefxform(pdf_xform_objnum(p));
@z

@x pdftex.web l.38055 - synctex-e-rec.ch0
begin save_h:=cur_h; temp_ptr:=p; p:=new_kern(0); link(prev_p):=p;
@y
begin save_h:=cur_h; temp_ptr:=p; p:=new_kern(0);
sync_tag(p+medium_node_size):=0; {{\sl Sync\TeX}: do nothing, it is too late}
link(prev_p):=p;
@z

@x pdftex.web l.38067 - synctex-e-mem.ch0: |p| is a |math_node|
free_node(p,small_node_size);
cur_dir:=reflected; p:=new_edge(cur_dir,rule_wd); link(prev_p):=p;
@y
free_node(p,medium_node_size); {{\sl Sync\TeX}: p is a |math_node|}
cur_dir:=reflected; p:=new_edge(cur_dir,rule_wd); link(prev_p):=p;
@z

@x pdftex.web l.38126 - synctex-e-mem.ch0
  begin free_node(p,small_node_size); p:=l;
@y
  begin free_node(p,medium_node_size); p:=l;
@z

@x pdftex.web l.38178 - synctex-e-mem.ch0: |p| is a |kern_node|
begin free_node(p,small_node_size);
link(t):=q; width(t):=rule_wd; edge_dist(t):=-cur_h-rule_wd; goto done;
@y
begin free_node(p,medium_node_size); {{\sl Sync\TeX}: p is a |kern_node|}
link(t):=q; width(t):=rule_wd; edge_dist(t):=-cur_h-rule_wd; goto done;
@z

@x pdftex.web l.38217 - synctex-e-rec.ch0
  hlist_node,vlist_node: begin r:=get_node(box_node_size);
@y
  hlist_node,vlist_node: begin r:=get_node(box_node_size);
    @<Copy the box {\sl Sync\TeX} information@>;
@z

@x pdftex.web l.38226 - synctex-e-mem.ch0, synctex-e-rec.ch0
  kern_node,math_node: begin r:=get_node(small_node_size);
    words:=small_node_size;
    end;
  glue_node: begin r:=get_node(small_node_size); add_glue_ref(glue_ptr(p));
@y
  kern_node,math_node: begin
      words:=medium_node_size; {{\sl Sync\TeX}: proper size for math and kern}
      r:=get_node(words);
    end;
  glue_node: begin r:=get_node(medium_node_size); add_glue_ref(glue_ptr(p));
    @<Copy the medium sized node {\sl Sync\TeX} information@>;
@z

@x pdftex.web l.38301 - synctex-e-mem.ch0: drop unused label
label found,done;
@y
label done;
@z

@x pdftex.web l.38323 - synctex-e-mem.ch0
found:width(t):=width(p); link(t):=q; free_node(p,small_node_size);
@y
width(t):=width(p); link(t):=q; free_node(p,small_node_size);
@z

@x pdftex.web l.38334 - synctex-e-mem.ch0: no more |goto found|, and proper node size
    else  begin if m>min_halfword then decr(m)@+else goto found;
      type(p):=kern_node;
@y
    else  begin if m>min_halfword then decr(m)@+else begin
    width(t):=width(p); link(t):=q; free_node(p,medium_node_size);
    goto done;
  end;
      type(p):=kern_node;
@z

@x pdftex.web l.38553 - synctex-e-rec.ch0: a pseudo file has tag 0
else name:=18
@y
else begin
    name:=18;
    @<Prepare pseudo file {\sl Sync\TeX} information@>;
end
@z

@x pdftex.web l.40320 - new sections at the end of part 54
@* \[55] Index.
@y
@ synctex-mem.ch0's parameter \.{\\synctex}.

@d synctex==int_par(synctex_code)

@<Put each of \TeX's primitives into the hash table@>=
primitive("synctex",assign_int,int_base+synctex_code);@/
@!@:synctex_}{\.{\\synctex} primitive@>

@ @<Cases for |print_param|@>=
synctex_code:    print_esc("synctex");

@ synctex-rec.ch0: ``every node with a sufficiently big size is initialized
at creation time in the |get_node| routine with the current {\sl Sync\TeX}
information, whether or not the node is synchronized.'' Only the |int| half
of each of the two words is written.

@<Initialize bigger nodes with {\sl Sync\TeX} information@>=
if s>=medium_node_size then
begin
  sync_tag(r+s):=synctex_node_tag;
  sync_line(r+s):=line;
end

@ synctex-rec.ch0 and synctex-e-rec.ch0: input from the terminal, from
\.{\\read} or from a pseudo file has tag 0.

@<Prepare terminal input {\sl Sync\TeX} information@>=
begin synctex_tag:=0; synctex_node_tag:=0;
end

@ @<Prepare pseudo file {\sl Sync\TeX} information@>=
begin synctex_tag:=0; synctex_node_tag:=0;
end

@ synctex.c's |synctexstartinput| when no \.{-synctex} option was given:
every file that |start_input| opens gets the next number while SyncTeX is
not off. It is off from the first page or form shipped out with
\.{\\synctex} at 0 (|synctexsheet| or |synctexpdfxform| then fails to open
the \.{.synctex} file and calls |synctexabort|) to the end of the run; a
page or form shipped out with \.{\\synctex} not 0 opens the file, and
SyncTeX stays on. Once it is off |synctexstartinput| returns at once: the
new input level keeps the tag of the level below it, the one |start_input|
was called from, and the count stops. That tag, |synctex_node_tag|, is what
|get_node| writes into the nodes; a node's words hold it after the node is
freed, and a \.{\\pdfdest} made there reads them under a
\.{\\pdfsetmatrix} (|set_rect_dimens|). |synctex_tag| numbers every file
(the line-shift journal tells them apart by it, changes/lineshift.ch); the
two are the same until SyncTeX is off. Under \.{-synctex=0}, or after a file
it could not write, the controller is off without this state: at the next file
it takes the number back and sets |synctex_state| (|synctex_start_input|).

@d synctex_unknown=0 {no page or form shipped out yet}
@d synctex_on=1 {the first one was shipped out with \.{\\synctex} not 0}
@d synctex_is_off=2 {the first one was shipped out with \.{\\synctex} at 0}
@d synctex_note_sheet==if synctex_state=synctex_unknown then
    if synctex=0 then synctex_state:=synctex_is_off
    else synctex_state:=synctex_on

@<Glob...@>=
@!synctex_tag_counter:integer; {the tag of the last file opened}
@!synctex_node_counter:integer; {synctex.c's: the files it has numbered}
@!synctex_state:synctex_unknown..synctex_is_off; {whether SyncTeX is off}

@ @<Set init...@>=
synctex_tag_counter:=0; synctex_node_counter:=0; synctex_state:=synctex_unknown;
synctex_reset; {a new run: the controller forgets the last one}

@ @<Prepare new file {\sl Sync\TeX} information@>=
begin incr(synctex_tag_counter); synctex_tag:=synctex_tag_counter;
if synctex_state<>synctex_is_off then
  begin incr(synctex_node_counter); synctex_node_tag:=synctex_node_counter;
  end;
end

@ synctex-rec.ch0: a copy of a box or of a glue node gets the original's
{\sl Sync\TeX} information (the |int| halves of its two words); a copy of a
kern, math or penalty node copies it with the rest of the node; a copy of a
rule keeps what |get_node| wrote.

@<Copy the box {\sl Sync\TeX} information@>=
sync_tag(r+box_node_size):=sync_tag(p+box_node_size);
sync_line(r+box_node_size):=sync_line(p+box_node_size)

@ @<Copy the rule {\sl Sync\TeX} information@>=
do_nothing

@ @<Copy the medium sized node {\sl Sync\TeX} information@>=
sync_tag(r+medium_node_size):=sync_tag(p+medium_node_size);
sync_line(r+medium_node_size):=sync_line(p+medium_node_size)

@ The {\sl Sync\TeX} controller, synctex.c, is \.{src/synctex.rs}. It is
told about the run at the points TeX Live's synctex-*.ch files tell it
(synctex-mem.ch0, synctex-rec.ch0, synctex-rec.ch1, synctex-e-rec.ch0 and
synctex-pdf-rec.ch2): the file opened, the sheet (page or form) shipped
out, each box, the point after each run of characters, each kern, math
node, rule and glue of an hlist, and the end of the run. None of the
routines changes a variable of \TeX's except |synctex_init_command|, which
gives \.{\\synctex} the command line's value, and |synctex_start_input|,
which takes |synctex_node_tag| back when the controller is off and
|synctex_state| does not say so yet (synctex.c gives no tag then).

@<Declare the routines of pdf\TeX's C parts@>=
{\.{src/synctex.rs}}
procedure synctex_reset; external;
procedure synctex_init_command; external;
procedure synctex_start_input; external;
procedure synctex_terminate(@!lo:boolean); external;
procedure synctex_abort(@!lo:boolean); external;
procedure synctex_sheet(@!m:integer); external;
procedure synctex_teehs; external;
procedure synctex_pdfxform(@!q:pointer); external;
procedure synctex_mrofxfdp; external;
procedure synctex_pdfrefxform(@!objnum:integer); external;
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
