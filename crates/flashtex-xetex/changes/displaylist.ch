% changes/displaylist.ch -- where the display list's source map observes
% the engine (the pdfTeX engine's changes/displaylist.ch, for xetex.web).
%
% Unicode mode's display list (src/out) is read from the XDV stream
% `ship_out` writes. What the XDV stream cannot say is which node drew
% what, and where in the source that node came from. That is what this
% file adds, and nothing else: calls to routines of src/dlsource.rs that
% do nothing unless a display list was asked for, and that never change a
% variable of TeX's.
%
% * |dl_new_node(p)|, as a node is allocated (|get_avail|, |fast_get_avail|,
%   |get_node|): the node's source position (file, line, column), kept in
%   a side table indexed like |mem|.
% * |dl_copy(r,p)| in |copy_node_list|, and where XeTeX merges native words
%   into a new node at output (|hlist_out|) or packaging (|hpack|): the new
%   node keeps the position of the node it is made from.
% * |dl_hyph_begin(ha)| before a word is prepared for hyphenation (a native
%   word is split there, before |hyphenate|) and |dl_hyph_end| when the
%   attempt ends (|done1|): the nodes made meanwhile get the word's
%   position, not that of the paragraph's end.
% * |dl_token_begin| and |dl_token_end| around the allocations that never
%   become part of a list TeX ships (|back_input|'s token, the condition
%   stack's node, the characters of a \csname or \ifcsname name, the token
%   lists |str_toks_cat| and |the_toks| make). A token's cell becomes a
%   node only by being freed and allocated again, which notes it then, so
%   its entry is never read (nothing reads a token's entry: |dl_copy|,
%   |dl_hyph_begin| and |dl_node| read nodes' entries).
% * |dl_native_char| as the main loop collects a character of a native
%   word: whether it was read from the file's line itself, and where (a
%   native word's characters are then given their own columns).
% * |dl_node(p)| as |hlist_out| and |vlist_out| output node |p|: the
%   writer notes where the XDV stream is at that moment, so that what is
%   drawn from there on is attributed to |p|.
%
% XeTeX differences: the hyphenation hooks surround the native-word
% preparation as well as |hyphenate|; the two native-word merges; a native
% word's column is its first character's, found when it is measured
% (src/dlsource.rs, |set_native_metrics|).
%
% GPL-2.0-or-later, like the rest of crates/flashtex-xetex.

@x xetex.web l.3232 - get_avail: the display list notes the new node
get_avail:=p;
@y
dl_new_node(p);
get_avail:=p;
@z

@x xetex.web l.3252 - fast_get_avail: the display list notes the new node
  else  begin avail:=link(#); link(#):=null;
    @!stat incr(dyn_used);@+tats@/
    end;
@y
  else  begin avail:=link(#); link(#):=null;
    @!stat incr(dyn_used);@+tats@/
    dl_new_node(#);
    end;
@z

@x xetex.web l.3325 - get_node: the display list notes the new node
found: link(r):=null; {this node is now nonempty}
@y
found: link(r):=null; {this node is now nonempty}
dl_new_node(r);
@z

@x xetex.web l.4838 - copy_node_list: a copy keeps its original's place
  begin @<Make a copy of node |p| in node |r|@>;
  link(q):=r; q:=r; p:=link(p);
@y
  begin @<Make a copy of node |p| in node |r|@>;
  dl_copy(r,p);
  link(q):=r; q:=r; p:=link(p);
@z

@x xetex.web l.8228 - back_input: a backed-up token is not a node to note
p:=get_avail; info(p):=cur_tok;
if cur_tok<right_brace_limit then
@y
dl_token_begin; p:=get_avail; dl_token_end; info(p):=cur_tok;
if cur_tok<right_brace_limit then
@z

@x xetex.web l.9124 - \csname: the name's characters are not nodes to note
begin r:=get_avail; p:=r; {head of the list of characters}
b:=is_in_csname; is_in_csname:=true;
repeat get_x_token;
if cur_cs=0 then store_new_token(cur_tok);
@y
begin dl_token_begin; r:=get_avail; dl_token_end;
p:=r; {head of the list of characters}
b:=is_in_csname; is_in_csname:=true;
repeat get_x_token;
if cur_cs=0 then
  begin dl_token_begin; store_new_token(cur_tok); dl_token_end;
  end;
@z

@x xetex.web l.10917 - str_toks_cat: the tokens of a string are not nodes to note
p:=temp_head; link(p):=null; k:=b;
while k<pool_ptr do
@y
p:=temp_head; link(p):=null; k:=b; dl_token_begin;
while k<pool_ptr do
@z

@x xetex.web l.10934 - str_toks_cat: the tokens of a string are not nodes to note
pool_ptr:=b; str_toks_cat:=p;
@y
dl_token_end; pool_ptr:=b; str_toks_cat:=p;
@z

@x xetex.web l.10971 - the_toks: a copied token list is not a node to note
begin p:=temp_head; link(p):=null;
if cur_val_level=ident_val then store_new_token(cs_token_flag+cur_val)
else if cur_val<>null then
  begin r:=link(cur_val); {do not copy the reference count}
  while r<>null do
    begin fast_store_new_token(info(r)); r:=link(r);
    end;
  end;
the_toks:=p;
@y
begin p:=temp_head; link(p):=null; dl_token_begin;
if cur_val_level=ident_val then store_new_token(cs_token_flag+cur_val)
else if cur_val<>null then
  begin r:=link(cur_val); {do not copy the reference count}
  while r<>null do
    begin fast_store_new_token(info(r)); r:=link(r);
    end;
  end;
dl_token_end; the_toks:=p;
@z

@x xetex.web l.11817 - the condition stack's node is not a node to note
begin p:=get_node(if_node_size); link(p):=cond_ptr; type(p):=if_limit;
@y
begin dl_token_begin; p:=get_node(if_node_size); dl_token_end;
link(p):=cond_ptr; type(p):=if_limit;
@z

@x xetex.web l.14797 - hlist_out: a merged native word keeps the first one's place
        q:=new_native_word_node(native_font(r), cur_length);
@y
        q:=new_native_word_node(native_font(r), cur_length);
        dl_copy(q,r);
@z

@x xetex.web l.14845 - hlist_out: the display list notes each character
reswitch: if is_char_node(p) then
  begin synch_h; synch_v;
  repeat f:=font(p); c:=character(p);
@y
reswitch: if is_char_node(p) then
  begin synch_h; synch_v;
  repeat dl_node(p); f:=font(p); c:=character(p);
@z

@x xetex.web l.14872 - hlist_out: the display list notes each node
@ @<Output the non-|char_node| |p| for |hlist_out|...@>=
begin case type(p) of
@y
@ @<Output the non-|char_node| |p| for |hlist_out|...@>=
begin dl_node(p); case type(p) of
@z

@x xetex.web l.15061 - vlist_out: the display list notes each node
@ @<Output the non-|char_node| |p| for |vlist_out|@>=
begin case type(p) of
@y
@ @<Output the non-|char_node| |p| for |vlist_out|@>=
begin dl_node(p); case type(p) of
@z

@x xetex.web l.21505 - line_break: nodes made for hyphenation keep the word's position
  if l_hyf+r_hyf>max_hyphenatable_length then goto done1;
if is_native_word_node(ha) then begin
@y
  if l_hyf+r_hyf>max_hyphenatable_length then goto done1;
dl_hyph_begin(ha);
if is_native_word_node(ha) then begin
@z

@x xetex.web l.21515 - line_break: the hyphenation attempt ends
  hyphenate;
  end;
done1: end
@y
  hyphenate;
  end;
done1: dl_hyph_end; end
@z

@x xetex.web l.24400 - main_control: a native word's character read
collect_native:
  adjust_space_factor;
@y
collect_native:
  dl_native_char; adjust_space_factor;
@z

@x xetex.web l.30087 - hpack: a merged native word keeps the first fragment's place
      pp:=new_native_word_node(native_font(p), total_chars); { make new node for merged word }
@y
      pp:=new_native_word_node(native_font(p), total_chars); { make new node for merged word }
      dl_copy(pp,p);
@z

@x xetex.web l.32796 - \ifcsname: the name's characters are not nodes to note
if_cs_code:begin n:=get_avail; p:=n; {head of the list of characters}
  e:=is_in_csname; is_in_csname:=true;
  repeat get_x_token;
  if cur_cs=0 then store_new_token(cur_tok);
@y
if_cs_code:begin dl_token_begin; n:=get_avail; dl_token_end;
  p:=n; {head of the list of characters}
  e:=is_in_csname; is_in_csname:=true;
  repeat get_x_token;
  if cur_cs=0 then
    begin dl_token_begin; store_new_token(cur_tok); dl_token_end;
    end;
@z

@x xetex.web l.34414 - new sections at the end of part 54
@* \[55] Index.
@y
@ The display list's source map (src/dlsource.rs, see the top of
changes/displaylist.ch).

@<Declare the routines of \XeTeX's C parts@>=
procedure dl_new_node(@!p:pointer); external;
procedure dl_copy(@!r,@!p:pointer); external;
procedure dl_node(@!p:pointer); external;
procedure dl_hyph_begin(@!p:pointer); external;
procedure dl_hyph_end; external;
procedure dl_token_begin; external;
procedure dl_token_end; external;
procedure dl_native_char; external;

@* \[55] Index.
@z
