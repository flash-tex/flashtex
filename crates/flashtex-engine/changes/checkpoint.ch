% changes/checkpoint.ch -- the points where the incremental engine may take a
% checkpoint (DESIGN.md sections 5.1 and 5.2).
%
% A checkpoint captures the whole engine state, so it can only be taken where
% the Pascal program itself holds nothing on the (Rust) call stack that the
% state does not describe. That point is |big_switch| in |main_control|:
% between two commands, with every local of |main_control| dead. There the
% engine calls the hand-written |flashtex_checkpoint_hook| (src/checkpoint.rs)
% whenever |ckpt_request| is nonzero, and a restored run re-enters
% |main_control| at |big_switch| (|ckpt_resuming| skips \.{\\everyjob}, which
% the uninterrupted run inserted long before).
%
% The begin-document snapshot $S_0$ (section 5.1) is armed without looking at
% any token: the host names a control sequence (\.{\\document}, whose
% expansion LaTeX's \.{\\begin\{document\}} ends in); when |macro_call| pushes
% its body, the input level is remembered, and when |pop_input| goes below
% that level the body -- with everything it expanded to -- has been
% consumed, and the next |big_switch| takes $S_0$. When the host asks
% (|ckpt_on_arm|), the next |big_switch| after the body is pushed calls the
% hook as well: there, inside \.{\\document} and before it looks for the
% \.{.aux} file, a run with no \.{.aux} takes the anchor of the runs after
% it. None of this changes what the program computes: the new variables are
% read only by these tests and by the hook, and the hook itself only reads
% the state.
%
% Between shipouts, a checkpoint may be requested whenever |build_page| has
% moved the contributions to the current page (section 5.2's checkpoints
% every ~20 ms of engine time, placed where DESIGN.md section 5.7 cuts
% segments): the next |big_switch| is between two commands, usually just
% after a paragraph, so a restart there re-runs only the page's rest. The
% hook decides whether to take it (the host's minimum interval).
%
% READ-TRACK (docs/design/engine-v2/READ-TRACK.md): the test |pop_input|
% makes for the armed level also watches a dormant file level. At every
% checkpoint the host sets |dorm_level| to one above the innermost level that
% reads a file (when every level above it is a token list), and |pop_watch|
% to the larger of the two levels; |pop_input| below |pop_watch| does what
% the test did for the armed level and counts the watched level's return in
% |dorm_fired|, inline: a call there made every caller of |end_token_list|
% save registers (+0.9 to +5.3 per cent of instructions, READ-TRACK.md 6).
% |flashtex_level_opened| counts every new input level and every terminal
% line (both read |first|). The inline test is the same comparison as
% before; nothing here changes what the program computes.
%
% A macro that calls itself without end (\.{\\newcommand\{\}} in a beamer
% preamble, half typed) never comes to a checkpoint, where newer work could
% stop the run. |end_token_list|, which every such loop goes through, asks
% |flashtex_long_run| (one load of a flag the host's timer sets) and then
% |flashtex_end_long_run|, which leaves the run only if newer work has
% waited for it too long (src/checkpoint.rs, |LOOK|).
%
% GPL-2.0-or-later, like the rest of crates/flashtex-engine.

@x pdftex.web l.1848 - a line read from the terminal is counted (READ-TRACK)
begin update_terminal; {now the user sees the prompt for sure}
@y
begin flashtex_level_opened; update_terminal; {now the user sees the prompt for sure}
@z

@x pdftex.web l.8211 - leaving the armed input level requests the checkpoint; the watch (READ-TRACK)
@d pop_input==@t@> {leave an input level, re-enter the old}
  begin decr(input_ptr); cur_input:=input_stack[input_ptr];
  end
@y
@d pop_input==@t@> {leave an input level, re-enter the old}
  begin decr(input_ptr); cur_input:=input_stack[input_ptr];
  if input_ptr<pop_watch then
    begin if input_ptr<ckpt_arm_level then
      begin ckpt_arm_level:=0; ckpt_request:=2;
      end;
    if input_ptr<dorm_level then
      begin dorm_level:=0; incr(dorm_fired);
      end;
    if dorm_level>ckpt_arm_level then pop_watch:=dorm_level else pop_watch:=ckpt_arm_level;
    end;
  end
@z

@x pdftex.web l.8262 - a run that goes on without end is looked at
pop_input;
check_interrupt;
end;
@y
pop_input;
check_interrupt;
if flashtex_long_run then flashtex_end_long_run;
end;
@z

@x pdftex.web l.8324 (after changes/web2c-run.ch) - a new input level is counted (READ-TRACK)
incr(in_open); push_input; index:=in_open;
full_source_filename_stack[index]:=0;
@y
incr(in_open); push_input; index:=in_open;
full_source_filename_stack[index]:=0;
flashtex_level_opened;
@z

@x pdftex.web l.9360 - expanding the armed control sequence arms the checkpoint
begin_token_list(ref_count,macro); name:=warning_index; loc:=link(r);
@y
begin_token_list(ref_count,macro); name:=warning_index; loc:=link(r);
if ckpt_arm_cs<>null then if warning_index=ckpt_arm_cs then
  begin ckpt_arm_level:=input_ptr; ckpt_arm_cs:=null;
  if pop_watch<ckpt_arm_level then pop_watch:=ckpt_arm_level;
  if ckpt_on_arm<>0 then ckpt_request:=ckpt_on_arm;
  end;
@z

@x pdftex.web l.19817 - a checkpoint after every shipout, when asked (section 5.2)
@p procedure ship_out(p:pointer); {output the box |p|}
begin
    fix_pdfoutput;
    if pdf_output > 0 then
        pdf_ship_out(p, true)
    else
        dvi_ship_out(p);
end;
@y
@p procedure ship_out(p:pointer); {output the box |p|}
begin
    fix_pdfoutput;
    if pdf_output > 0 then
        pdf_ship_out(p, true)
    else
        dvi_ship_out(p);
    if ckpt_on_shipout<>0 then ckpt_request:=ckpt_on_shipout;
end;
@z

@x pdftex.web l.28119 - a checkpoint between shipouts, when asked (section 5.2)
@<Make the contribution list empty by setting its tail to |contrib_head|@>;
exit:end;
@y
@<Make the contribution list empty by setting its tail to |contrib_head|@>;
exit:if ckpt_on_segment<>0 then if ckpt_request=0 then if not output_active then
  ckpt_request:=ckpt_on_segment;
end;
@z

@x pdftex.web l.28751 - checkpoints are taken, and resumed, at |big_switch|
begin if every_job<>null then begin_token_list(every_job,every_job_text);
big_switch: get_x_token;@/
@y
begin if ckpt_resuming then ckpt_resuming:=false
else if every_job<>null then begin_token_list(every_job,every_job_text);
big_switch: if ckpt_request<>0 then flashtex_checkpoint_hook;
get_x_token;@/
@z

@x pdftex.web l.36719 - a destination's unset words read under a matrix are noted (lane REVIEW)
    pdf_dest_xyz:
        if matrixused then
@y
    pdf_dest_xyz:
        if flashtex_dest_matrixused then
@z

@x pdftex.web l.36729 - a destination's unset words read under a matrix are noted (lane REVIEW)
    pdf_dest_fitbh:
        if matrixused then
@y
    pdf_dest_fitbh:
        if flashtex_dest_matrixused then
@z

@x pdftex.web l.36737 - a destination's unset words read under a matrix are noted (lane REVIEW)
    pdf_dest_fitbv:
        if matrixused then
@y
    pdf_dest_fitbv:
        if flashtex_dest_matrixused then
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ The checkpoint layer's variables. They are zero when the engine is made,
and only the host (through |flashtex_checkpoint_hook|) sets them otherwise,
so an engine that is not asked for checkpoints never calls the hook.

@<Glob...@>=
@!ckpt_request:integer; {nonzero: call |flashtex_checkpoint_hook| at |big_switch|}
@!ckpt_arm_cs:pointer; {expanding this control sequence arms the checkpoint}
@!ckpt_arm_level:integer; {|input_ptr| with the armed body on top, or 0}
@!dorm_level:integer; {nonzero: |input_ptr| below it makes the watched file level current}
@!pop_watch:integer; {the larger of |ckpt_arm_level| and |dorm_level|}
@!dorm_fired:integer; {times the watched level became current again}
@!ckpt_resuming:boolean; {enter |main_control| at |big_switch|}
@!ckpt_on_shipout:integer; {nonzero: request a checkpoint after each shipout}
@!ckpt_on_segment:integer; {nonzero: request one after each |build_page|}
@!ckpt_on_arm:integer; {nonzero: request one when the armed body is pushed}

@ @<Declare the routines of pdf\TeX's C parts@>=
procedure flashtex_checkpoint_hook; external;
procedure flashtex_level_opened; external;
function flashtex_dest_matrixused:boolean; external;
function flashtex_long_run:boolean; external;
procedure flashtex_end_long_run; external;

@* \[55] Index.
@z
