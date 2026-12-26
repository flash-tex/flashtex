% changes/memroom.ch -- how much main memory a recorded call's normal path
% takes (#2503, #2532; docs/design/engine-v2/BOX-MEMO.md, "Room in main
% memory"; src/capacity.rs). Applied last; changes nothing the program
% computes.
%
% A replay (an intrinsic's, D9, or a BOX-MEMO call's) builds only what the
% call leaves; the call's normal path also takes its scratch: the tokens of
% its arguments, its backed-up tokens, its temporary lists and nodes. Where
% the free lists do not hold that scratch, the normal path takes new words
% (|get_avail| lowers |hi_mem_min|, |get_node| raises |lo_mem_max|) and the
% replay does not, so the end-of-job statistics ("words of memory") and the
% point where "main memory size" stops the run differ from pdfTeX's.
%
% While a recording is in progress (|intr_rec_on| or |bm_rec_on|; neither
% records inside the other or replays inside a recording) these counters
% measure its normal path, from where |cap_probe| set them to zero:
%   - |mr_dyn|: one-word nodes taken less those given back; |mr_dyn_peak|
%     its highest value. Every one-word node is taken by |get_avail| or
%     |fast_get_avail| and given back by |free_avail| or |flush_list|
%     (changes/lazyflush.ch (2) lists every routine that moves |avail|), so
%     the peak is how far into the free list the normal path goes: it takes
%     no new word where the free list holds that many nodes (a pop never
%     grows memory, and only the list's length decides when |get_avail|
%     grows it).
%   - Nodes that may be older than the recording are not counted back
%     (|mr_hold|): whether they are freed, and how many, depends on
%     reference counts and on old values, which no key holds. They are a
%     location's old value that |eq_destroy| or |sa_destroy| forgets when
%     its level is at most the level the recording began at (|mr_level|: a
%     value of a deeper level was made inside a group the call opened,
%     since every group's |unsave| puts back what it assigned), and a token
%     list |delete_token_ref| frees that the recording did not make
%     (|flashtex_mr_held|: the recording notes the reference counts it
%     makes, |mr_list|). Everything else a call frees is its own or what its
%     key holds: its scratch, its arguments, the bodies it expands. So the
%     peak is never less than the peak of the call made anywhere its key
%     holds.
%   - |mr_var|: the most words of one free block the call's variable-size
%     nodes cover at once (|flashtex_mr_get|, |flashtex_mr_free|). Section
%     125 takes each node from the top of a free block, and |rover| stays
%     at that block, so a call's nodes taken from one block lie below its
%     top in the order taken; a freed node gives its words back to the
%     block only when every node taken after it is free too (section 127
%     merges a block with the free blocks right above it). So the block
%     loses the words of the nodes taken up to the last one still held,
%     counted from the call's start: |mr_var| is the highest such sum, and
%     a node not taken in the recording gives nothing back. Where the free
%     ring holds one stretch of at least |mr_var+2| free words, every
%     |get_node| of the call finds room (section 127 takes a block of |s+2|
%     words or more), so no word is added; nodes the call takes from other
%     blocks leave that stretch only larger.
% An offer replays only where both hold (|cap_room_ok|); elsewhere the call
% runs for real, which is always pdfTeX's.
%
% Outside recordings each hook is one test of two booleans; |flush_list|
% walks the list it frees only inside a recording.
%
% GPL-2.0-or-later, like the rest of crates/flashtex-engine.

@x pdftex.web l.3134 (after changes/displaylist.ch) - get_avail: a recording counts the node
dl_new_node(p);
get_avail:=p;
@y
dl_new_node(p); mr_take;
get_avail:=p;
@z

@x pdftex.web l.3143 (after changes/lazyflush.ch) - free_avail: a recording counts it back
  begin link(#):=avail; avail:=#;
  end
@y
  begin link(#):=avail; avail:=#; mr_give(1);
  end
@z

@x pdftex.web l.3155 (after changes/lazyflush.ch) - fast_get_avail: a recording counts the node
  else  begin avail:=link(#); link(#):=null;
    dl_new_node(#);
@y
  else  begin avail:=link(#); link(#):=null;
    dl_new_node(#); mr_take;
@z

@x pdftex.web l.3166 (after changes/lazyflush.ch) - flush_list: a recording counts the list back
begin if p<>null then
  if link(p)=null then
@y
begin if intr_rec_on or bm_rec_on then if mr_hold=0 then
  begin r:=p;
  while r<>null do
    begin decr(mr_dyn); r:=link(r);
    end;
  end;
if p<>null then
  if link(p)=null then
@z

@x pdftex.web l.3227 (after changes/displaylist.ch) - get_node: a recording counts the words
dl_new_node(r);
@y
dl_new_node(r);
if intr_rec_on or bm_rec_on then flashtex_mr_get(r,s);
@z

@x pdftex.web l.3293 (after changes/boxmemo.ch) - free_node: a recording counts it back
node_size(p):=s; link(p):=empty_flag;
@y
if intr_rec_on or bm_rec_on then flashtex_mr_free(p,s);
node_size(p):=s; link(p):=empty_flag;
@z

@x pdftex.web l.4513 (after changes/boxmemo.ch) - delete_token_ref: a list the recording did not make is not counted back
  begin ls_free(p); if bm_on then flashtex_bm_freed(p);
  flush_list(p);
@y
  begin ls_free(p); if bm_on then flashtex_bm_freed(p);
  if flashtex_mr_held(p) then
    begin incr(mr_hold); flush_list(p); decr(mr_hold);
    end
  else flush_list(p);
@z

@x pdftex.web l.7144 - eq_destroy: an old value is not counted back
var q:pointer; {|equiv| field of |w|}
begin case eq_type_field(w) of
@y
var q:pointer; {|equiv| field of |w|}
@!held:boolean; {|w| may be older than the recording in progress}
begin held:=eq_level_field(w)<=mr_level;
if held then incr(mr_hold);
case eq_type_field(w) of
@z

@x pdftex.web l.7151 - eq_destroy: an old value is not counted back
othercases do_nothing
endcases;
end;
@y
othercases do_nothing
endcases;
if held then decr(mr_hold);
end;
@z

@x pdftex.web l.11465 - scan_toks: a reference count the recording made
warning_index:=cur_cs; def_ref:=get_avail; token_ref_count(def_ref):=null;
@y
warning_index:=cur_cs; def_ref:=get_avail; token_ref_count(def_ref):=null;
mr_list(def_ref);
@z

@x pdftex.web l.11598 - read_toks: a reference count the recording made
def_ref:=get_avail; token_ref_count(def_ref):=null;
@y
def_ref:=get_avail; token_ref_count(def_ref):=null;
mr_list(def_ref);
@z

@x pdftex.web l.37640 - scan_general_text: a reference count the recording made
def_ref:=get_avail; token_ref_count(def_ref):=null; p:=def_ref;
@y
def_ref:=get_avail; token_ref_count(def_ref):=null; p:=def_ref;
mr_list(def_ref);
@z

@x pdftex.web l.39927 - sa_destroy: an old value is not counted back
procedure sa_destroy(@!p:pointer); {destroy value of |p|}
begin if sa_index(p)<mu_val_limit then delete_glue_ref(sa_ptr(p))
else if sa_ptr(p)<>null then
  if sa_index(p)<box_val_limit then flush_node_list(sa_ptr(p))
  else delete_token_ref(sa_ptr(p));
end;
@y
procedure sa_destroy(@!p:pointer); {destroy value of |p|}
var held:boolean; {|p|'s value may be older than the recording in progress}
begin held:=sa_lev(p)<=mr_level;
if held then incr(mr_hold);
if sa_index(p)<mu_val_limit then delete_glue_ref(sa_ptr(p))
else if sa_ptr(p)<>null then
  if sa_index(p)<box_val_limit then flush_node_list(sa_ptr(p))
  else delete_token_ref(sa_ptr(p));
if held then decr(mr_hold);
end;
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ The main memory a recording's normal path takes (see the top of
\.{changes/memroom.ch}).

@d mr_take==if intr_rec_on or bm_rec_on then
    begin incr(mr_dyn);
    if mr_dyn>mr_dyn_peak then mr_dyn_peak:=mr_dyn;
    end
@d mr_give(#)==if intr_rec_on or bm_rec_on then
    if mr_hold=0 then mr_dyn:=mr_dyn-#
@d mr_list(#)==if intr_rec_on or bm_rec_on then flashtex_mr_list(#)

@<Glob...@>=
@!mr_dyn,@!mr_dyn_peak:integer; {one-word nodes a recording took less those
  it gave back, and its peak}
@!mr_var:integer; {words of variable-size nodes a recording took}
@!mr_hold:integer; {nodes freed now are not counted back when positive}
@!mr_level:integer; {|cur_level| where the recording began}

@ @<Set init...@>=
mr_dyn:=0; mr_dyn_peak:=0; mr_var:=0; mr_hold:=0; mr_level:=0;

@ @<Declare the routines of pdf\TeX's C parts@>=
procedure flashtex_mr_list(@!p:pointer); external;
procedure flashtex_mr_get(@!p:pointer;@!s:integer); external;
procedure flashtex_mr_free(@!p:pointer;@!s:integer); external;
function flashtex_mr_held(@!p:pointer):boolean; external;

@* \[55] Index.
@z
