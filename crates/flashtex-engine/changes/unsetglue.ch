% changes/unsetglue.ch -- a line whose glue setting |hpack| leaves unset.
%
% Under \pdfadjustspacing, |hpack| is called with |m=cal_expand_ratio| for
% each line of a paragraph. When the line must stretch or shrink and has no
% infinite glue to do it, |hpack| computes |font_expand_ratio| and returns
% before it sets |glue_sign|, |glue_order| and |glue_set|, for the line is
% packed again with expanded fonts. But not when the ratio rounds to 0, that
% is, when the line misses its width by less than a two-thousandth of what
% its fonts can give: then the box keeps what its words held before
% |get_node| took them, and the line is output with that.
%
% So the line depends on where nodes lie and what the free ones hold, which
% is not a scratch run's in the resident engine: after a BOX-MEMO replay, or
% a jump to an old run (docs/design/engine-v2/REVALIDATE.md, 8). Its preview
% therefore sets such a line without stretching or shrinking
% (|flashtex_glue_unset|, src/pdftex/mod.rs). The command line and an export
% leave the words alone, as pdfTeX does.
%
% GPL-2.0-or-later, like the rest of crates/flashtex-engine.

@x pdftex.web l.21152 - a line that is to stretch by next to nothing
    font_expand_ratio := divide_scaled(x, font_stretch, 3);
    return;
@y
    font_expand_ratio := divide_scaled(x, font_stretch, 3);
    if font_expand_ratio=0 then flashtex_glue_unset(r);
    return;
@z

@x pdftex.web l.21213 - a line that is to shrink by next to nothing
    font_expand_ratio := divide_scaled(x, font_shrink, 3);
    return;
@y
    font_expand_ratio := divide_scaled(x, font_shrink, 3);
    if font_expand_ratio=0 then flashtex_glue_unset(r);
    return;
@z

@x the new declaration goes at the end of part 54
@* \[55] Index.
@y
@ @<Declare the routines of pdf\TeX's C parts@>=
procedure flashtex_glue_unset(@!r:pointer); external;

@* \[55] Index.
@z
