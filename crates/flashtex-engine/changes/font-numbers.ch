% Numbers of stretched fonts (docs/design/engine-v2/BOX-MEMO.md \S36).
% Applied last; its @x lines match the text the earlier change files leave.
%
% pdfTeX numbers fonts as they are made, and with font expansion a paragraph
% makes a copy of its font for each ratio a line needs. An edit that takes one
% such copy away gives every font made after it another number, and no picture
% recorded with those fonts is ever put back.
%
% So a stretched copy (|auto_expand_font|) takes its number from the other end
% of the range (|flashtex_stretched_number|, 0: number it as pdfTeX does), and
% the other fonts are numbered among themselves. What pdfTeX does with a number
% is kept: |font_ptr| counts the fonts, |font_seq[f]| is the number pdfTeX gives
% font |f|, which is what is printed, and |font_at| is its inverse, by which
% every loop over the fonts goes. A number is free when its |font_seq| is 0, so
% the two ends meet at |font_max| fonts and not before.

@x pdftex.web l.11362 - \.{\\pdffontname} gives pdfTeX's number
        print_int(obj_info(pdf_font_num[ff]))
@y
        print_int(font_seq[obj_info(pdf_font_num[ff])])
@z

@x pdftex.web l.12901 - pdfTeX's numbers
@!font_ptr:internal_font_number; {largest internal font number in use}
@y
@!font_ptr:internal_font_number; {how many fonts there are}
@!font_seq:array[internal_font_number] of integer; {pdf\TeX's number of a font, 0 where there is none}
@!font_at:array[internal_font_number] of internal_font_number; {the font of each pdf\TeX\ number}
@!font_low:internal_font_number; {the last number |next_font_number| gave}
@z

@x pdftex.web l.12965
font_ptr:=null_font; fmem_ptr:=7;
@y
font_ptr:=null_font; fmem_ptr:=7; font_low:=null_font;
@z

@x pdftex.web l.13217 - an ordinary font takes the next free number
f:=font_ptr+1;
char_base[f]:=fmem_ptr-bc;
@y
f:=font_low+1; while font_seq[f]<>0 do incr(f);
char_base[f]:=fmem_ptr-bc;
@z

@x pdftex.web l.13435
fmem_ptr:=fmem_ptr+lf; font_ptr:=f; g:=f; goto done
@y
fmem_ptr:=fmem_ptr+lf; incr(font_ptr); font_low:=f;
font_seq[f]:=font_ptr; font_at[font_ptr]:=f; g:=f; goto done
@z

@x pdftex.web l.13507 - only the font made last can be given more parameters
    if f<font_ptr then cur_val:=fmem_ptr
@y
    if font_seq[f]<font_ptr then cur_val:=fmem_ptr
@z

@x pdftex.web l.14226 (after web2c.ch)
begin if f<=256+font_base then
  begin dvi_out(fnt_def1);
  dvi_out(f-font_base-1);
  end
else begin dvi_out(fnt_def1+1);
  dvi_out((f-font_base-1) div @'400);
  dvi_out((f-font_base-1) mod @'400);
  end;
@y
begin if font_seq[f]<=256+font_base then
  begin dvi_out(fnt_def1);
  dvi_out(font_seq[f]-font_base-1);
  end
else begin dvi_out(fnt_def1+1);
  dvi_out((font_seq[f]-font_base-1) div @'400);
  dvi_out((font_seq[f]-font_base-1) mod @'400);
  end;
@z

@x pdftex.web l.14681 (after web2c.ch)
if f<=64+font_base then dvi_out(f-font_base-1+fnt_num_0)
else if f<=256+font_base then
  begin dvi_out(fnt1); dvi_out(f-font_base-1);
  end
else begin dvi_out(fnt1+1);
  dvi_out((f-font_base-1) div @'400);
  dvi_out((f-font_base-1) mod @'400);
  end;
@y
if font_seq[f]<=64+font_base then dvi_out(font_seq[f]-font_base-1+fnt_num_0)
else if font_seq[f]<=256+font_base then
  begin dvi_out(fnt1); dvi_out(font_seq[f]-font_base-1);
  end
else begin dvi_out(fnt1+1);
  dvi_out((font_seq[f]-font_base-1) div @'400);
  dvi_out((font_seq[f]-font_base-1) mod @'400);
  end;
@z

@x pdftex.web l.15119
  begin if font_used[font_ptr] then dvi_font_def(font_ptr);
@y
  begin if font_used[font_at[font_ptr]] then dvi_font_def(font_at[font_ptr]);
@z

@x pdftex.web l.16199 - a font's name in the \.{PDF}
    pdf_print("/F");
    pdf_print_int(k);
@y
    pdf_print("/F");
    pdf_print_int(font_seq[k]);
@z

@x pdftex.web l.17411 - a stretched copy
function auto_expand_font(f: internal_font_number; e: integer): internal_font_number;
@y
function next_font_number(h: integer): internal_font_number;
{the number of a font made now, the |font_ptr|th: |h| if it is free, else the
next ordinary one}
begin
    if (h <= font_base) or (h > font_max) then
        h := font_base
    else if font_seq[h] <> 0 then
        h := font_base;
    if h = font_base then begin
        h := font_low + 1;
        while font_seq[h] <> 0 do
            incr(h);
        font_low := h;
    end;
    font_seq[h] := font_ptr;
    font_at[font_ptr] := h;
    next_font_number := h;
end;

function auto_expand_font(f: internal_font_number; e: integer): internal_font_number;
@z

@x pdftex.web l.17416
    k := font_ptr + 1;
    incr(font_ptr);
    if (font_ptr >= font_max) then
        overflow("maximum internal font number (font_max)", font_max);
    font_name[k] := expand_font_name(f, e);
@y
    incr(font_ptr);
    if (font_ptr >= font_max) then
        overflow("maximum internal font number (font_max)", font_max);
    k := next_font_number(flashtex_stretched_number(f, e));
    font_name[k] := expand_font_name(f, e);
@z

@x pdftex.web l.17501 - the first font of a name is the first made
var k: internal_font_number;
begin
    if fs <> 0 then begin
        for k := font_base + 1 to font_ptr do
            if (font_area[k] <> non_existent_path) and
@y
var k: internal_font_number;
    i: integer;
begin
    if fs <> 0 then begin
        for i := font_base + 1 to font_ptr do begin
            k := font_at[i];
            if (font_area[k] <> non_existent_path) and
@z

@x pdftex.web l.17509
               (font_size[k] = fs) then
            begin
                flush_str(s);
                tfm_lookup := k;
                return;
            end;
    end
    else begin
        for k := font_base + 1 to font_ptr do
            if (font_area[k] <> non_existent_path) and
               str_eq_str(font_name[k], s) then
            begin
                flush_str(s);
                tfm_lookup := k;
                return;
            end;
    end;
@y
               (font_size[k] = fs) then
            begin
                flush_str(s);
                tfm_lookup := k;
                return;
            end;
        end;
    end
    else begin
        for i := font_base + 1 to font_ptr do begin
            k := font_at[i];
            if (font_area[k] <> non_existent_path) and
               str_eq_str(font_name[k], s) then
            begin
                flush_str(s);
                tfm_lookup := k;
                return;
            end;
        end;
    end;
@z

@x pdftex.web l.17877 - a copy (\.{\\pdfcopyfont}) is numbered as an ordinary font
    k := font_ptr + 1;
    incr(font_ptr);
    if (font_ptr >= font_max) then
        overflow("maximum internal font number (font_max)", font_max);
    font_name[k] := font_name[f];
@y
    incr(font_ptr);
    if (font_ptr >= font_max) then
        overflow("maximum internal font number (font_max)", font_max);
    k := next_font_number(font_base);
    font_name[k] := font_name[f];
@z

@x pdftex.web l.19331
        pdf_print("/F");
        set_ff(info(k));
        pdf_print_int(ff);
@y
        pdf_print("/F");
        set_ff(info(k));
        pdf_print_int(font_seq[ff]);
@z

@x pdftex.web l.20098
for k := font_base + 1 to font_ptr do
    if font_used[k] and hasfmentry(k) and (pdf_font_num[k] < 0) then begin
@y
for l := font_base + 1 to font_ptr do begin
    k := font_at[l];
    if font_used[k] and hasfmentry(k) and (pdf_font_num[k] < 0) then begin
@z

@x pdftex.web l.20119
        end;
    end;
fixed_gen_tounicode := pdf_gen_tounicode;
@y
        end;
    end;
end;
fixed_gen_tounicode := pdf_gen_tounicode;
@z

@x pdftex.web l.32357
@!f:internal_font_number; {runs through existing fonts}
@y
@!f:internal_font_number; {runs through existing fonts}
@!i:integer; {pdf\TeX's number of |f|}
@z

@x pdftex.web l.32416
for f:=font_base+1 to font_ptr do
  if str_eq_str(font_name[f],cur_name)and str_eq_str(font_area[f],cur_area) then
@y
for i:=font_base+1 to font_ptr do
  begin f:=font_at[i];
  if str_eq_str(font_name[f],cur_name)and str_eq_str(font_area[f],cur_area) then
@z

@x pdftex.web l.32424 (after web2c.ch)
          then goto common_ending;
        end;
      end;
    end
@y
          then goto common_ending;
        end;
      end;
    end;
  end
@z

@x pdftex.web l.33101 - a format's fonts are all ordinary ones
make_pdftex_banner;
for k:=null_font to font_ptr do
@y
make_pdftex_banner; font_low:=font_ptr;
for k:=font_base+1 to font_ptr do
  begin font_seq[k]:=k; font_at[k]:=k;
  end;
for k:=null_font to font_ptr do
@z

@x changes/boxmemo.ch - the routine of src/fontnumbers.rs
function flashtex_bm_enabled:boolean; external;
@y
function flashtex_stretched_number(@!f:integer;@!e:integer):integer; external;
function flashtex_bm_enabled:boolean; external;
@z
