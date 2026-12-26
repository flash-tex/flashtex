% changes/boxself.ch -- `\setbox n=\copy n' does not copy.
%
% expl3 sets a box's dimension with a copy of the box
% (\.{\\box\_set\_ht:Nn} is `\.{\\setbox}n\.{=\\copy}n \.{\\ht}n\.{=}...'), so that
% the change is local. LaTeX's \.{\\shipout} does it to the whole page twice
% for its background and twice for its foreground: with the freeing, a tenth
% to a fifth of what an edited page costs.
%
% When register |n| was set at the current level, |box_end|'s |define| (or
% |sa_def|) saves nothing: it frees the old list and puts the copy in its
% place. The list itself is then as good as its copy:
%   . |copy_node_list| makes the same nodes in the same order, every word
%     that anything reads equal, and raises each reference count that
%     |flush_node_list| of the old list lowers again;
%   . nothing can still point into the old list (|flush_node_list| would
%     leave it dangling).
% So the register is made void in place, at its level, as |change_box(null)|
% does for \.{\\box}, and |box_end| puts the list back. Only where nodes lie in
% |mem| differs, and the most memory in use.
%
% Not while a recording watches the registers, nor when the assignment is
% traced (`\.{\{changing \\box0=...\}}' shows the old value). Where nodes lie
% can show in two places, as after a BOX-MEMO replay (docs/design/engine-v2/
% BOX-MEMO.md): the memory statistics at the end of a log, and the words
% pdfTeX leaves unset in a destination, read under a \.{\\pdfsetmatrix}.
% |flashtex_box_self| (src/capacity.rs) therefore says yes only where BOX-MEMO
% may replay, in the pages that an edit's run typesets again, never on the
% command line; and it notes what a replay notes, so that a run which reads
% such a word or runs out of memory is made again without either.
%
% GPL-2.0-or-later, like the rest of crates/flashtex-engine.

@x pdftex.web l.29738 (after boxmemo.ch) - \copy: the list itself where a copy would replace it
copy_code: begin scan_register_num; fetch_box(q);
  if bm_rec_on then flashtex_bm_box_use(cur_val,4);
  cur_box:=copy_node_list(q);
  if bm_rec_on then flashtex_bm_copied(cur_val,cur_box);
@y
copy_code: begin scan_register_num; fetch_box(q);
  if bm_rec_on then flashtex_bm_box_use(cur_val,4);
  cur_box:=null;
  if q<>null then if box_context=box_flag+cur_val then
    if bm_on then if not bm_rec_on then if not intr_rec_on then
    if tracing_assigns<=0 then if flashtex_box_self then
      if cur_val<256 then
        begin if eq_level(box_base+cur_val)=cur_level then
          begin cur_box:=q; box(cur_val):=null;
          end;
        end
      else if sa_lev(cur_ptr)=cur_level then
        begin cur_box:=q; sa_ptr(cur_ptr):=null;
        end;
  if cur_box=null then cur_box:=copy_node_list(q);
  if bm_rec_on then flashtex_bm_copied(cur_val,cur_box);
@z

@x (after boxmemo.ch) - src/capacity.rs
procedure flashtex_bm_copied(@!n:integer;@!c:pointer); external;
@y
procedure flashtex_bm_copied(@!n:integer;@!c:pointer); external;
function flashtex_box_self:boolean; external;
@z
