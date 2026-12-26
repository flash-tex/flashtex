% changes/objexist.ch -- OBJ-RENUMBER's journal tells a lookup that only
% asks whether a named destination or thread exists from one that reads its
% object (docs/design/engine-v2/OBJ-RENUMBER.md section 10, lane INCR-5,
% #2834). Applied after changes/boxmemo.ch.
%
% Nothing here changes what the program computes. |write_action| writes a
% named \.{goto} or \.{thread} action by name, and looks the name up only to
% make the object if it does not exist yet (|get_obj|); the object number
% it gets back is not used. |objrows_exist| (src/lineshift.rs) has the
% lookup noted as such, so that a destination an edit renumbered is not
% "touched" by a link to it that the old run writes later.
%
% \.{\\pdfdest} looks its destination up as it is scanned, and |do_dest|
% again as it is shipped out, to ignore one placed twice with a warning that
% names it (by name or number, not by its object). The scan observes only
% whether the key exists and whether its row's |obj_dest_ptr| is null, and
% so does |do_dest| when it finds a duplicate: |objrows_mark| and
% |objrows_dup| have their notes say so.

@x pdftex.web l.35122 - \pdfdest: a duplicate is found by key and row alone
    if pdf_dest_named_id(tail) <> 0 then begin
        i := tokens_to_string(pdf_dest_id(tail));
        k := find_obj(j, i, true);
        flush_str(i);
    end
    else
        k := find_obj(j, pdf_dest_id(tail), false);
    if (k <> 0) and (obj_dest_ptr(k) <> null) then begin
        warn_dest_dup(pdf_dest_id(tail), pdf_dest_named_id(tail),
                      "ext4", "has been already used, duplicate ignored");
        flush_node_list(tail);
        tail := q;
        link(q) := null;
    end;
@y
    objrows_mark;
    if pdf_dest_named_id(tail) <> 0 then begin
        i := tokens_to_string(pdf_dest_id(tail));
        k := find_obj(j, i, true);
        flush_str(i);
    end
    else
        k := find_obj(j, pdf_dest_id(tail), false);
    if (k <> 0) and (obj_dest_ptr(k) <> null) then begin
        objrows_dup;
        warn_dest_dup(pdf_dest_id(tail), pdf_dest_named_id(tail),
                      "ext4", "has been already used, duplicate ignored");
        flush_node_list(tail);
        tail := q;
        link(q) := null;
    end
    else objrows_dup;
@z

@x pdftex.web l.36386 - a named goto: the object is not used
            d := get_obj(obj_type_dest, pdf_action_id(p),
                         pdf_action_named_id(p) mod 2);
@y
            if (pdf_action_named_id(p) mod 2) = 1 then objrows_exist(true);
            d := get_obj(obj_type_dest, pdf_action_id(p),
                         pdf_action_named_id(p) mod 2);
            objrows_exist(false);
@z

@x pdftex.web l.36403 - a named thread: likewise
            d := get_obj(obj_type_thread, pdf_action_id(p),
                         pdf_action_named_id(p) mod 2);
@y
            begin if (pdf_action_named_id(p) mod 2) = 1 then objrows_exist(true);
            d := get_obj(obj_type_thread, pdf_action_id(p),
                         pdf_action_named_id(p) mod 2);
            objrows_exist(false);
            end;
@z

@x pdftex.web l.36707 - do_dest: a duplicate reads only that its row is set
    if pdf_dest_objnum(p) = null then
        k := get_obj(obj_type_dest, pdf_dest_id(p), pdf_dest_named_id(p))
    else
        k := get_obj(obj_type_struct_dest, pdf_dest_id(p), pdf_dest_named_id(p));
    if obj_dest_ptr(k) <> null then begin
@y
    objrows_mark;
    if pdf_dest_objnum(p) = null then
        k := get_obj(obj_type_dest, pdf_dest_id(p), pdf_dest_named_id(p))
    else
        k := get_obj(obj_type_struct_dest, pdf_dest_id(p), pdf_dest_named_id(p));
    if obj_dest_ptr(k) <> null then begin
        objrows_dup;
@z

@x the new sections go at the end of part 54
@* \[55] Index.
@y
@ @<Declare the routines of pdf\TeX's C parts@>=
procedure objrows_exist(@!b:boolean); external;
procedure objrows_mark; external;
procedure objrows_dup; external;

@* \[55] Index.
@z
