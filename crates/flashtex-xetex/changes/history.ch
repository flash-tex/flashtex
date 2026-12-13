% changes/history.ch -- where a run raises |history|, for the convergence
% test (lane xe-incr; src/conv.rs's |Raise|).
%
% |history| only rises during a run: |begin_diagnostic| (when the
% diagnostic goes to the log alone) and the warnings about groups and
% conditionals that end in another file raise it to |warning_issued|,
% |error| to |error_message_issued|. Nothing reads it before the run ends
% but |confusion| and the fatal stops, which end the run. After an edit
% the new run's |history| can differ from the old run's at a page
% checkpoint where all else is the same: a first warning typed, or the
% only one taken out. The old run's later states are the new run's with
% |history| at the larger of the new run's and every level the old run
% raised it to since. These hooks count the raises (|flashtex_warned|, with
% the level), so that each page checkpoint knows them; they change nothing
% the program computes.
%
% GPL-2.0-or-later, like the rest of crates/flashtex-xetex.

@x xetex.web l.2125 - |error| raises |history| to |error_message_issued|
begin if history<error_message_issued then history:=error_message_issued;
@y
begin flashtex_warned(error_message_issued);
if history<error_message_issued then history:=error_message_issued;
@z

@x xetex.web l.6237 - |begin_diagnostic| raises |history| to |warning_issued|
  begin decr(selector);
  if history=spotless then history:=warning_issued;
@y
  begin decr(selector);
  flashtex_warned(warning_issued);
  if history=spotless then history:=warning_issued;
@z

@x xetex.web l.32903 - a group ended in another file
  print(" of a different file"); print_ln;
  if tracing_nesting>1 then show_context;
  if history=spotless then history:=warning_issued;
@y
  print(" of a different file"); print_ln;
  if tracing_nesting>1 then show_context;
  flashtex_warned(warning_issued);
  if history=spotless then history:=warning_issued;
@z

@x xetex.web l.32938 - a conditional ended in another file
  print_if_line(if_line); print(" of a different file"); print_ln;
  if tracing_nesting>1 then show_context;
  if history=spotless then history:=warning_issued;
@y
  print_if_line(if_line); print(" of a different file"); print_ln;
  if tracing_nesting>1 then show_context;
  flashtex_warned(warning_issued);
  if history=spotless then history:=warning_issued;
@z

@x xetex.web l.32974 - a file ended inside a group or conditional
if tracing_nesting>1 then show_context;
if history=spotless then history:=warning_issued;
@y
if tracing_nesting>1 then show_context;
flashtex_warned(warning_issued);
if history=spotless then history:=warning_issued;
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ @<Declare the routines of \XeTeX's C parts@>=
procedure flashtex_warned(@!l:integer); external;
  {|history| is raised to at least |l| here (src/conv.rs)}

@* \[55] Index.
@z
