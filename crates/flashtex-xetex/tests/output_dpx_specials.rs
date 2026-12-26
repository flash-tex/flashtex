//! Specials that write page content (`pdf:code`, `pdf:literal`,
//! `pdf:content`, `pdf:bcontent`/`pdf:econtent`, `pdf:btrans`/`pdf:etrans`,
//! `x:gsave`/`x:grestore`, `x:scale`, `x:rotate`): the page's content
//! stream is xdvipdfmx's, byte for byte. Their operators are copied as
//! they are, dvipdfmx's own `q`/`cm`/`Q` are written around them as
//! spc_pdfm.c and spc_xtx.c write them, and text under them is placed in
//! dvipdfmx's user space. The writer used to rewrite the operators as the
//! display list reads them (paths in stream space) and put text under a
//! transformation inside its own `q M cm`.
//!
//! The expected stream is TeX Live 2026's (`xetex -ini` through
//! xdvipdfmx, MacTeX 2026, 2026-12-13) for the same input, with the page
//! origin of TeX Live's default A4 paper (`72 769.89`; MacTeX's installer
//! sets letter, `72 720`). Two details it shows: `x:scale` and `x:rotate`
//! turn about the special's point not less `pdf:bcontent`'s origin, and
//! every colour reset after dvipdfmx's own `Q` is written, as TeX Live
//! 2026's `pdf_color_compare` never finds two colours equal.

use flashtex_pdf::reader::PdfFile;
use std::path::PathBuf;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{%
\special{pdf:bcontent}\special{pdf:code 1 0 0 RG 0 0 m 10 10 l S }%
\kern10bp\special{pdf:literal 0 0 m 5 5 l S}\special{pdf:content 0 0 m 1 1 l S}%
\special{pdf:btrans rotate 30}A\special{pdf:etrans}%
\special{x:gsave}\special{x:scale 2 3}A\special{x:grestore}%
\special{pdf:econtent}%
\special{x:gsave}\special{x:rotate 45}A\special{x:grestore}A}
\end
"#;

const EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g",
    // pdf:bcontent, pdf:code (its trailing space kept)
    " q 1 0 0 1 0 -10.122 cm 1 0 0 RG 0 0 m 10 10 l S ",
    // pdf:literal, pdf:content
    " 1 0 0 1 10 0 cm 0 0 m 5 5 l S 1 0 0 1 -10 0 cm",
    " q 1 0 0 1 10 0 cm 0 0 m 1 1 l S Q",
    // pdf:btrans rotate 30, text, pdf:etrans
    " q .86603 .5 -.5 .86603 1.34 -5 cm BT /F1 9.9626 Tf 10 0 Td[<001b>]TJ ET Q 0 G 0 g",
    // x:gsave, x:scale 2 3, text, x:grestore, pdf:econtent
    " q 2 0 0 3 -15.23 20.244 cm BT /F1 9.9626 Tf 15.23 0 Td[<001b>]TJ ET Q 0 G 0 g Q 0 G 0 g",
    // x:rotate 45 outside pdf:bcontent
    " q .70711 .70711 -.70711 .70711 -1.165 -17.433 cm",
    " BT /F1 9.9626 Tf 20.461 -10.122 Td[<001b>]TJ ET Q 0 G 0 g",
    " BT /F1 9.9626 Tf 25.691 -10.122 Td[<001b>]TJ ET Q\n",
);

/// An image clipped to its `bbox` under `pdf:btrans`, and one that is not:
/// `pdf_dev_put_image`'s ` q`, `cm`, ` n x y w h re W n`, ` /Im0 Do Q` in
/// dvipdfmx's user space, after which the text sets its font again.
const IMAGE_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{A%
\special{pdf:btrans rotate 10}\special{pdf:image bbox 0.5 0.5 1.5 2 clip 1 width 20bp (a.png)}\special{pdf:etrans}A%
\special{pdf:image width 10bp (a.png)}A}
\end
"#;

const IMAGE_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET",
    " q .98481 .17365 -.17365 .98481 -1.678 -1.062 cm",
    " q 40 0 0 40 -4.77 -20.122 cm n .25 .25 .5 .75 re W n /Im0 Do Q Q 0 G 0 g",
    " BT /F1 9.9626 Tf 5.23 -10.122 Td[<001b>]TJ ET",
    " q 10 0 0 10 10.461 -10.122 cm /Im0 Do Q",
    " BT /F1 9.9626 Tf 10.461 -10.122 Td[<001b>]TJ ET Q\n",
);

/// A 2x2 grey PNG.
/// A `pdf:literal` at `pdf:bcontent`'s own point moves the origin by
/// nothing, and xdvipdfmx writes no `cm` for it (`pdf_dev_concat` skips
/// the identity): the point less the coordinate is 0 exactly.
const LITERAL_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\kern 12.3pt A\special{pdf:bcontent}\special{pdf:literal /G0 gs}%
\kern3.3pt\special{pdf:literal 0 0 m}\special{pdf:econtent}}
\end
"#;

const LITERAL_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g",
    " BT /F1 9.9626 Tf 12.254 -10.122 Td[<001b>]TJ ET",
    " q 1 0 0 1 17.484 -10.122 cm /G0 gs",
    " 1 0 0 1 3.288 0 cm 0 0 m 1 0 0 1 -3.288 0 cm Q 0 G 0 g Q\n",
);

/// An opacity a special's operators set (`/a0 gs`) is theirs: nothing
/// is written for it before the glyph and the rule drawn after it.
const OPACITY_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\special{pdf:put @resources <</ExtGState <</a0 <</ca 0.5 /CA 0.5>>>>>>}%
\special{pdf:literal /a0 gs}A\vrule width 2pt height 2pt\special{pdf:literal direct q 0 0 m 1 1 l S Q}}
\end
"#;

const OPACITY_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g",
    " 1 0 0 1 0 -10.122 cm /a0 gs 1 0 0 1 0 10.122 cm",
    " BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET",
    " q 1.9925 w 6.227 -13.27 m 6.227 -8.13 l S Q q 0 0 m 1 1 l S Q Q\n",
);

/// Rules under a transformation are dvipdfmx's rules in its user space
/// (`pdf_dev_set_rule`), stroked or filled as anywhere else.
const RULE_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{pdf:btrans xscale 0.75 yscale 0.75}\kern3pt%
\vrule width 20pt height 1pt\vrule width 10pt height 8pt\special{pdf:etrans}%
\vrule width 2pt height 2pt}
\end
"#;

const RULE_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g q .75 0 0 .75 0 -1.993 cm",
    " q .9963 w 2.989 -7.472 m 22.914 -7.472 l S Q",
    " q 22.914 -7.97 9.963 7.97 re f Q Q 0 G 0 g",
    " q 1.9925 w 33.873 -7.97 m 33.873 -5.978 l S Q Q\n",
);

/// Fake bold inside a literal's `q`/`Q` (a pgf scope), normal text after
/// it: the literal's `Q` restores the text render mode, so the second
/// glyph is written as any other, `0 Tr` not repeated (x-review-3 on
/// #2665: it was drawn stroked, `2 Tr`, by the fallback's `Tm`).
const FAKEBOLD_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fb="[lmmono10-regular.otf]:embolden=1" at 10pt
\font\fn="[lmmono10-regular.otf]" at 10pt
\shipout\hbox{\special{pdf:code q}\fb A\special{pdf:code Q}\fn B}
\end
"#;

const FAKEBOLD_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g",
    " q BT /F1 9.9626 Tf 2 Tr 0.100006 w 0 -10.122 Td[<001b>]TJ 0 Tr ET Q",
    " BT /F1 9.9626 Tf 5.23 -10.122 Td[<0022>]TJ ET Q\n",
);

/// A page with `/Rotate 90` and its box at the origin, put under
/// `pdf:btrans` (graphicx's `angle` with a rotated poster, as
/// texproposal's): its form's `/Matrix` is xdvipdfmx's, so it is put as
/// dvipdfmx puts it, ` q`, the fitted matrix about the point, ` /Fm0 Do Q`.
/// The writer used to put any rotated page as the display list reads it
/// (the transformation folded into one `cm`). TeX Live 2026's xetex +
/// xdvipdfmx (`-z 0`, MacTeX 2026, 2026-12-25) for this input and
/// [`rotated_pdf`], at A4's origin.
const ROTATED_PDF_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{A\special{pdf:btrans rotate 90}\special{pdf:image width 20bp (r.pdf)}\special{pdf:etrans}A}
\end
"#;

const ROTATED_PDF_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET",
    " q 0 1 -1 0 -4.892 -15.352 cm q 2 0 0 2 5.23 -10.122 cm /Fm0 Do Q Q 0 G 0 g",
    " BT /F1 9.9626 Tf 5.23 -10.122 Td[<001b>]TJ ET Q\n",
);

/// A one-page PDF, 20 by 10 bp at the origin, `/Rotate 90`.
fn rotated_pdf() -> Vec<u8> {
    rotated_pdf_at("0 0 20 10", 90, "0 0 m 20 10 l S")
}

/// A rotated page 20 by 10 bp, its box away from the origin.
const ROTATED_AWAY_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{A\special{pdf:btrans rotate 90}\special{pdf:image width 20bp (r90.pdf)}\special{pdf:etrans}A\special{pdf:image width 20bp (r180.pdf)}A\special{pdf:image width 20bp (r270.pdf)}}
\end
"#;

const ROTATED_AWAY_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET",
    " q 0 1 -1 0 -4.892 -15.352 cm q 1.17647 0 0 1.17647 5.23 -10.122 cm /Fm0 Do Q Q 0 G 0 g",
    " BT /F1 9.9626 Tf 5.23 -10.122 Td[<001b>]TJ ET q 1 0 0 1 10.461 -10.122 cm /Fm1 Do Q",
    " BT /F1 9.9626 Tf 10.461 -10.122 Td[<001b>]TJ ET q 1.17647 0 0 1.17647 15.691 -10.122 cm /Fm2 Do Q Q\n",
);

/// A one-page PDF with the box `media`, `/Rotate rotate` and `content`.
fn rotated_pdf_at(media: &str, rotate: u32, content: &str) -> Vec<u8> {
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [{media}] /Rotate {rotate} /Resources << >> /Contents 4 0 R >>"
    );
    let stream = format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    );
    let objs: [&[u8]; 4] = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        page.as_bytes(),
        stream.as_bytes(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A spot colour on the colour stack (`color push spot NAME TINT`, as
/// xespotcolor pushes one): written as pdfcolor.c writes it, ` /NAME CS
/// tint SC /NAME cs tint sc`, at every reset, so a rule under it is in the
/// spot colour. The writer did not read the colour, so it pushed nothing
/// and the rule was black. TeX Live 2026's xetex + xdvipdfmx (`-z 0`,
/// MacTeX 2026, 2026-12-25) for this input, at A4's origin.
const SPOT_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\special{color push spot Blue 0.5}\vrule width 10bp height 5bp\special{color push gray 0}A\special{color pop}%
\special{color pop}A}
\end
"#;

const SPOT_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g /Blue CS 0.5 SC /Blue cs 0.5 sc q 0 -13.27 10 8.148 re f Q",
    " 0 G 0 g BT /F1 9.9626 Tf 10 -10.122 Td[<001b>]TJ ET /Blue CS 0.5 SC /Blue cs 0.5 sc",
    " 0 G 0 g BT /F1 9.9626 Tf 15.23 -10.122 Td[<001b>]TJ ET Q\n",
);

/// A render mode set by a literal (`1 Tr`, as styleitems' outlined item
/// labels under pgf's `pdf:bcontent`): the literal's bytes set it and
/// dvipdfmx writes its glyphs as any others, in its own user space. The
/// writer used to write such a glyph as the display list reads it (`1 Tr`
/// again, its line state, `Tm` in stream space), which put it off by the
/// `pdf:bcontent` origin. TeX Live 2026's xetex + xdvipdfmx (`-z 0`,
/// MacTeX 2026, 2026-12-25) for this input, at A4's origin.
const LITERAL_TR_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\kern5pt\special{pdf:bcontent}\kern3pt\special{pdf:code q 1 j 1 J 1 Tr 0.5 w}A\special{pdf:code Q}%
\special{pdf:econtent}B}
\end
"#;

const LITERAL_TR_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g q 1 0 0 1 4.981 -10.122 cm",
    " q 1 j 1 J 1 Tr 0.5 w BT /F1 9.9626 Tf 2.989 0 Td[<001b>]TJ ET Q Q 0 G 0 g",
    " BT /F1 9.9626 Tf 13.2 -10.122 Td[<0022>]TJ ET Q\n",
);

/// `x:scale` inside a form turns about the special's point in the form's
/// space: TeX Live 2026 draws A twice its size at the form's reference
/// point (its stream `q 2 0 0 2 -49.813 10.122 cm ... 49.813 -10.122 Td`
/// under `/Matrix [1 0 0 1 -49.813 10.122]`). The pivot was the point on
/// the page, so A went to (-49.8, 10.1), outside the form's box.
const FORM_SCALE_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\kern50pt\special{pdf:bxobj @b width 30pt height 20pt depth 0pt}%
\special{x:gsave}\special{x:scale 2 2}A\special{x:grestore}\special{pdf:exobj}\special{pdf:uxobj @b}}
\end
"#;

/// A scale that is not invertible writes no `cm` and leaves the CTM
/// alone, as pdf_dev_concat refuses it (graphicx's `\scalebox{0}`): TeX
/// Live 2026 draws A at full size and warns.
const SINGULAR_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\special{x:gsave}\special{x:scale 0 0}A\special{x:grestore}}
\end
"#;

const SINGULAR_EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g",
    " q BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET Q 0 G 0 g Q\n",
);

const PNG: [u8; 71] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x00, 0x00, 0x00, 0x00, 0x57, 0xdd, 0x52,
    0xf8, 0x00, 0x00, 0x00, 0x0e, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x68, 0x68, 0x60, 0x68,
    0x68, 0x00, 0x00, 0x06, 0x06, 0x02, 0x01, 0x2c, 0xc1, 0x50, 0xd7, 0x00, 0x00, 0x00, 0x00, 0x49,
    0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[test]
fn content_specials_are_written_as_xdvipdfmx_writes_them() {
    assert_eq!(page_content("specials", INPUT), EXPECTED);
}

#[test]
fn images_are_put_as_xdvipdfmx_puts_them_under_a_transformation() {
    assert_eq!(page_content("image", IMAGE_INPUT), IMAGE_EXPECTED);
}

#[test]
fn a_literal_at_the_contents_point_writes_no_cm() {
    assert_eq!(page_content("lit", LITERAL_INPUT), LITERAL_EXPECTED);
}

#[test]
fn an_opacity_the_operators_set_is_not_written_again() {
    assert_eq!(page_content("gs", OPACITY_INPUT), OPACITY_EXPECTED);
}

#[test]
fn rules_under_a_transformation_are_dvipdfmxs_rules() {
    assert_eq!(page_content("rule", RULE_INPUT), RULE_EXPECTED);
}

/// A form placed (`pdf:uxobj`) before it is made (`pdf:bxobj`, here on a
/// later page, as pgf's shadings in xetex are made) is reserved as
/// `pdf_ximage_reserve` reserves it: its `Fm` number is taken when it is
/// placed, it is placed unscaled (`pdf_ximage_scale_image`'s "maybe
/// reserved" case, so `width 20bp` does nothing), and it is drawn. The
/// writer used to say "no XObject" and draw nothing.
const RESERVED_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{A\special{pdf:uxobj @f}A\special{pdf:uxobj @g width 20bp}A}
\shipout\hbox{\special{pdf:bxobj @h width 4bp height 4bp}\special{pdf:code 0 0 m 1 1 l S}\special{pdf:exobj}%
\special{pdf:bxobj @f width 10bp height 10bp}\special{pdf:code 0 0 m 5 5 l S}\special{pdf:exobj}%
A\special{pdf:uxobj @f}\special{pdf:uxobj @h}A\special{pdf:uxobj @g}}
\shipout\hbox{\special{pdf:bxobj @g width 8bp height 6bp}\special{pdf:code 0 0 m 2 2 l S}\special{pdf:exobj}A\special{pdf:uxobj @g}}
\end
"#;

const RESERVED_EXPECTED: [&str; 3] = [
    concat!(
        " q 1 0 0 1 72 769.89 cm 0 G 0 g BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET",
        " q 1 0 0 1 5.23 -10.122 cm /Fm0 Do Q",
        " BT /F1 9.9626 Tf 5.23 -10.122 Td[<001b>]TJ ET",
        " q 1 0 0 1 10.461 -10.122 cm /Fm1 Do Q",
        " BT /F1 9.9626 Tf 10.461 -10.122 Td[<001b>]TJ ET Q\n",
    ),
    concat!(
        " q 1 0 0 1 72 769.89 cm 0 G 0 g 0 G 0 g 0 G 0 g",
        " BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET",
        " q 1 0 0 1 5.23 -10.122 cm /Fm0 Do Q q 1 0 0 1 5.23 -10.122 cm /Fm2 Do Q",
        " BT /F1 9.9626 Tf 5.23 -10.122 Td[<001b>]TJ ET",
        " q 1 0 0 1 10.461 -10.122 cm /Fm1 Do Q Q\n",
    ),
    concat!(
        " q 1 0 0 1 72 769.89 cm 0 G 0 g 0 G 0 g",
        " BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET",
        " q 1 0 0 1 5.23 -10.122 cm /Fm1 Do Q Q\n",
    ),
];

#[test]
fn a_form_placed_before_it_is_made_is_reserved() {
    assert_eq!(page_contents("reserved", RESERVED_INPUT), RESERVED_EXPECTED);
}

/// A name a `pdf:uxobj` reserved that a `pdf:image @name` then loads
/// (review of #2674): `pdf_ximage_load_image` fills the reserved entry, so
/// the image is that XObject, under the number the reservation took, and
/// the first page's `/Fm0` draws it. A name reserved and never made is
/// written as `null` ("Object @never used, but not defined. Replaced by
/// null."). TeX Live 2023's xetex + xdvipdfmx 20220710 (`-z 0`) for this
/// input: the streams, `/Fm0` of page 1 and `/Im0` of page 2 one image,
/// and page 3's `/Fm2` the null.
const RESERVED_IMAGE_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{pdf:uxobj @i}}
\shipout\hbox{\special{pdf:image @i width 10bp (a.png)}\special{pdf:uxobj @i}%
\special{pdf:bxobj @f width 5bp height 5bp}\special{pdf:code 0 0 m 1 1 l S}\special{pdf:exobj}\special{pdf:uxobj @f}}
\shipout\hbox{\special{pdf:uxobj @never}}
\end
"#;

const RESERVED_IMAGE_EXPECTED: [&str; 3] = [
    " q 1 0 0 1 72 720 cm 0 G 0 g q /Fm0 Do Q Q\n",
    concat!(
        " q 1 0 0 1 72 720 cm 0 G 0 g q 10 0 0 10 0 0 cm /Im0 Do Q",
        " q 2 0 0 2 0 0 cm /Im0 Do Q 0 G 0 g q /Fm1 Do Q Q\n",
    ),
    " q 1 0 0 1 72 720 cm 0 G 0 g q /Fm2 Do Q Q\n",
];

#[test]
fn a_reserved_name_an_image_loads_is_that_image() {
    let bytes = pdf_bytes("reserved-image", RESERVED_IMAGE_INPUT);
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let contents: Vec<String> = pages
        .iter()
        .map(|&p| String::from_utf8(pdf.page_content(p).unwrap()).unwrap())
        .collect();
    assert_eq!(contents, RESERVED_IMAGE_EXPECTED);
    let xobject = |page: usize, name: &str| {
        let res = pdf
            .page_attr(pages[page], "Resources")
            .and_then(|o| o.as_dict())
            .expect("resources");
        let xo = pdf
            .get(res, "XObject")
            .and_then(|o| o.as_dict())
            .expect("XObject");
        xo.get(name)
            .unwrap_or_else(|| panic!("no {name} on page {page}"))
            .clone()
    };
    let (fm0, im0) = (xobject(0, "Fm0"), xobject(1, "Im0"));
    assert_eq!(fm0, im0, "page 1's /Fm0 is page 2's /Im0");
    let subtype = pdf
        .resolve(&fm0)
        .as_dict()
        .and_then(|d| pdf.get(d, "Subtype"))
        .and_then(|s| s.as_name());
    assert_eq!(subtype, Some("Image"));
}

/// A second `pdf:image @name` of a file already loaded names nothing:
/// `pdf_ximage_load_image` returns the loaded entry as it is, its ident
/// the first load's, so `pdf:uxobj @j` reserves a form of that name
/// (`/Fm1`, never made) and draws it without a size. TeX Live 2026's
/// xetex + xdvipdfmx for this input.
#[test]
fn a_name_given_to_an_image_loaded_before_names_nothing() {
    let input = r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{pdf:image @i width 10bp (a.png)}\special{pdf:image @j height 20bp (a.png)}%
\special{pdf:uxobj @j width 3bp}\special{pdf:uxobj @i}}
\end
"#;
    assert_eq!(
        page_content("image-loaded-before", input),
        concat!(
            " q 1 0 0 1 72 720 cm 0 G 0 g q 10 0 0 10 0 0 cm /Im0 Do Q",
            " q 20 0 0 20 0 0 cm /Im0 Do Q q /Fm1 Do Q q 2 0 0 2 0 0 cm /Im0 Do Q Q\n"
        )
    );
}

/// The third page of [`RESERVED_IMAGE_INPUT`]: a name reserved and never
/// made is written as `null` (review of #2674), not as an empty form.
#[test]
fn a_reserved_name_never_made_is_null() {
    let bytes = pdf_bytes("reserved-null", RESERVED_IMAGE_INPUT);
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let fm = pdf
        .page_attr(pages[2], "Resources")
        .and_then(|o| o.as_dict())
        .and_then(|r| pdf.get(r, "XObject"))
        .and_then(|o| o.as_dict())
        .and_then(|x| x.values().next())
        .expect("page 3's XObject");
    assert_eq!(pdf.resolve(fm), &flashtex_pdf::reader::Obj::Null);
}

/// An image is one XObject for each name as the special wrote it and page
/// as given (`pdf_ximage_findresource`), not one for each file: `a.png`
/// and `./a.png` are two, and `page 0` is not the page a `pdf:image`
/// without `page` takes (1). TeX Live 2026's xetex + xdvipdfmx draw this
/// page with `/Im0`, `/Im1`, `/Im0`, `/Im2`. The writer keyed images by
/// the file found and took page 0 for page 1: it drew the fourth with
/// `/Im0`, and with the kpathsea resolver (which finds both names as
/// `./a.png`) the second too.
const IMAGE_IDENT_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{pdf:image width 10bp (a.png)}\special{pdf:image width 10bp (./a.png)}%
\special{pdf:image width 10bp (a.png)}\special{pdf:image width 10bp page 0 (a.png)}}
\end
"#;

#[test]
fn an_image_is_one_for_each_name_as_written() {
    let content = page_content("imgident", IMAGE_IDENT_INPUT);
    let drawn: Vec<&str> = content
        .split_whitespace()
        .filter(|w| w.starts_with("/Im"))
        .collect();
    assert_eq!(drawn, ["/Im0", "/Im1", "/Im0", "/Im2"], "{content}");
}

/// Forms made only of specials' operators (as pgf's shadings are) are
/// written as xdvipdfmx writes them: the colour in effect when the form
/// began, then the operators as on a page, in the page's user space; the
/// form's `/Matrix` moves its reference point (the point of `pdf:bxobj`)
/// to the origin and its `/BBox` is about that point (`pdf_doc_make_xform`,
/// to 0.001). The writer used to write them as the display list reads
/// them, `q 1 0 0 1 0 0 cm` around the operators, with the box at the
/// origin and no `/Matrix`. A form holding text is not covered here.
const FORMS_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\special{pdf:bxobj @s width 100bp height 100bp}\special{pdf:code /Sh sh}\special{pdf:exobj}%
\special{color push rgb 1 0 0}\kern3pt\special{pdf:bxobj @f width 10bp height 10bp depth 2bp}%
\special{pdf:code q 0 0 m 5 5 l S}\special{pdf:literal 1 1 m}\special{pdf:exobj}\special{color pop}%
A\special{pdf:uxobj @s}\special{pdf:uxobj @f}A}
\end
"#;

/// Each form: its name, `/BBox`, `/Matrix` and content stream.
type FormOut = (&'static str, [f64; 4], [f64; 6], &'static str);

const FORMS_EXPECTED: [FormOut; 2] = [
    (
        "Fm0",
        [0.0, -10.122, 100.0, 89.878],
        [1.0, 0.0, 0.0, 1.0, 0.0, 10.122],
        " 0 G 0 g /Sh sh",
    ),
    (
        "Fm1",
        [2.989, -12.122, 12.989, -0.122],
        [1.0, 0.0, 0.0, 1.0, -2.989, 10.122],
        concat!(
            " 1 0 0 RG 1 0 0 rg q 0 0 m 5 5 l S",
            " 1 0 0 1 2.989 -10.122 cm 1 1 m 1 0 0 1 -2.989 10.122 cm",
        ),
    ),
];

#[test]
fn forms_of_specials_are_written_as_xdvipdfmx_writes_them() {
    check_forms("forms", FORMS_INPUT, &FORMS_EXPECTED);
}

/// A form begun in a form (review of #2677): back in the outer form,
/// `pdf_doc_end_grabbing` resets the colour there (` 0 G 0 g`), so the
/// outer form has two. TeX Live 2023's xetex + xdvipdfmx 20220710 (`-z
/// 0`) for this input, as the review's TeX Live 2026 stream.
const NESTED_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\special{pdf:bxobj @o width 10bp height 10bp}\special{pdf:bxobj @i width 4bp height 4bp}%
\special{pdf:code 0 0 m 1 1 l S}\special{pdf:exobj}\special{pdf:code 0 0 m 5 5 l S}\special{pdf:exobj}%
\special{pdf:uxobj @o}A}
\end
"#;

const NESTED_EXPECTED: [FormOut; 1] = [(
    "Fm0",
    [0.0, -10.122, 10.0, -0.122],
    [1.0, 0.0, 0.0, 1.0, 0.0, 10.122],
    " 0 G 0 g 0 G 0 g 0 0 m 5 5 l S",
)];

#[test]
fn a_form_in_a_form_resets_the_outer_forms_colour() {
    check_forms("nested", NESTED_INPUT, &NESTED_EXPECTED);
}

/// A form begun inside the page's `pdf:bcontent` (review of #2677):
/// dvipdfmx's coordinate stack is one for the document, so the form's
/// reference point and the points of its specials are less the
/// `pdf:bcontent` origin (`spc_get_current_point`). The form was boxed
/// about the page's point, outside what it draws. TeX Live 2023's xetex +
/// xdvipdfmx 20220710 (`-z 0`) for this input; the review's TeX Live 2026
/// `/BBox`, `/Matrix` and page stream are the same.
const BCONTENT_FORM_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\kern20pt\special{pdf:bcontent}\kern30pt\special{pdf:bxobj @a width 10bp height 10bp}%
\special{pdf:code 0 0 m 5 5 l S}\kern2pt\special{pdf:literal 1 1 m}\special{pdf:exobj}%
\special{pdf:uxobj @a}\special{pdf:econtent}A}
\end
"#;

const BCONTENT_FORM_EXPECTED: [FormOut; 1] = [(
    "Fm0",
    [29.888, 0.0, 39.888, 10.0],
    [1.0, 0.0, 0.0, 1.0, -29.888, 0.0],
    " 0 G 0 g 0 0 m 5 5 l S 1 0 0 1 31.88 0 cm 1 1 m 1 0 0 1 -31.88 0 cm",
)];

#[test]
fn a_form_begun_inside_bcontent_is_about_its_origin() {
    check_forms("bcform", BCONTENT_FORM_INPUT, &BCONTENT_FORM_EXPECTED);
    assert_eq!(
        page_content("bcform-page", BCONTENT_FORM_INPUT),
        concat!(
            " q 1 0 0 1 72 769.89 cm 0 G 0 g q 1 0 0 1 19.925 -10.122 cm 0 G 0 g",
            " q 1 0 0 1 31.88 0 cm /Fm0 Do Q Q 0 G 0 g",
            " BT /F1 9.9626 Tf 51.806 -10.122 Td[<001b>]TJ ET Q\n"
        )
    );
}

/// A form holding text and a rule (one the display list writes, not made
/// only of specials' operators) is about its reference point too: its
/// `/BBox` offset by that point and `/Matrix` moving it to the origin, as
/// TeX Live 2026's xetex + xdvipdfmx write them for this input. Its
/// content is the display list's, moved to that point first (`cm`). It
/// used to have the box at the origin and no `/Matrix`, which
/// tools/xetex-pdfparity counts as a form missing and one extra.
const TEXT_FORM_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\kern3pt\special{pdf:bxobj @t width 20bp height 10bp depth 2bp}A\vrule width 4bp height 3bp\special{pdf:exobj}%
A\special{pdf:uxobj @t}}
\end
"#;

#[test]
fn a_form_holding_text_is_about_its_reference_point() {
    let forms = form_boxes("textform", TEXT_FORM_INPUT);
    let (bbox, matrix, content) = &forms["Fm0"];
    assert_eq!(bbox, &[2.989, -12.122, 22.989, -0.122]);
    assert_eq!(matrix, &[1.0, 0.0, 0.0, 1.0, -2.989, 10.122]);
    assert!(
        content.starts_with("1 0 0 1 2.989 -10.122 cm\n"),
        "{content}"
    );
}

/// A form of specials with colour specials in it (pgf's pictures boxed by
/// pdfbase, as biblatex-ext's): each colour push and pop, and
/// `pdf:econtent`, writes the colour stack's top into the form
/// (`pdf_dev_reset_color`), among the specials' bytes. The writer used to
/// write such a form as the display list reads it, the box at the origin
/// and no `/Matrix`. TeX Live 2026's xetex + xdvipdfmx (`-z 0`, MacTeX
/// 2026, 2026-12-25) for this input.
const COLOUR_FORM_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{\special{pdf:bxobj @c width 10bp height 10bp}\special{color push gray 0}\special{pdf:bcontent}%
\special{pdf:code q}\special{color push rgb 1 0 0}\special{pdf:code 0 0 m 5 5 l S}\special{color pop}%
\special{pdf:code Q}\special{pdf:econtent}\special{color pop}\special{pdf:exobj}%
\special{pdf:uxobj @c}A}
\end
"#;

const COLOUR_FORM_EXPECTED: [FormOut; 1] = [(
    "Fm0",
    [0.0, -10.122, 10.0, -0.122],
    [1.0, 0.0, 0.0, 1.0, 0.0, 10.122],
    concat!(
        " 0 G 0 g 0 G 0 g q 1 0 0 1 0 -10.122 cm q 1 0 0 RG 1 0 0 rg",
        " 0 0 m 5 5 l S 0 G 0 g Q Q 0 G 0 g 0 G 0 g",
    ),
)];

/// An empty form (powerdot's widget appearance, `pdf:bxobj` then
/// `pdf:exobj`): its box about the special's point, which `/Matrix` moves
/// to the origin, at any `\mag`. The writer wrote it as `[0 0 w h]` with
/// no `/Matrix`. TeX Live 2026's xetex + xdvipdfmx (`-z 0`, MacTeX 2026,
/// 2026-12-25) for this input, at `\mag` 2000 and 1000 alike.
const EMPTY_FORM_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2 \mag=2000
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\kern-30bp\raise40bp\hbox{\special{pdf:bxobj @f width 1.0pt height 1.0pt depth 0.0pt}\special{pdf:exobj}}\special{pdf:uxobj @f}}
\end
"#;

const EMPTY_FORM_EXPECTED: [FormOut; 1] = [(
    "Fm0",
    [-30.0, 0.0, -29.004, 0.996],
    [1.0, 0.0, 0.0, 1.0, 30.0, 0.0],
    " 0 G 0 g",
)];

#[test]
fn an_empty_form_is_about_its_point_as_xdvipdfmx_writes_it() {
    check_forms("emptyform2000", EMPTY_FORM_INPUT, &EMPTY_FORM_EXPECTED);
    check_forms(
        "emptyform1000",
        &EMPTY_FORM_INPUT.replace("\\mag=2000", ""),
        &EMPTY_FORM_EXPECTED,
    );
}

/// A spot colour pushed inside a form made only of specials: written in
/// the form as pdfcolor.c writes it, as on a page. TeX Live 2026's xetex +
/// xdvipdfmx (`-z 0`, MacTeX 2026, 2026-12-25) for this input.
const SPOT_FORM_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{pdf:bxobj @f width 10bp height 10bp}\special{color push spot Blue 0.5}\special{pdf:code 0 0 m 5 5 l S}\special{color pop}\special{pdf:exobj}\special{pdf:uxobj @f}}
\end
"#;

const SPOT_FORM_EXPECTED: [FormOut; 1] = [(
    "Fm0",
    [0.0, 0.0, 10.0, 10.0],
    [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    " 0 G 0 g /Blue CS 0.5 SC /Blue cs 0.5 sc 0 0 m 5 5 l S 0 G 0 g",
)];

#[test]
fn a_spot_colour_in_a_form_is_written_as_xdvipdfmx_writes_it() {
    check_forms("spotform", SPOT_FORM_INPUT, &SPOT_FORM_EXPECTED);
}

#[test]
fn a_form_with_colour_specials_is_written_as_xdvipdfmx_writes_it() {
    check_forms("colourform", COLOUR_FORM_INPUT, &COLOUR_FORM_EXPECTED);
}

/// Each form of `expected` among the first page's XObjects of `input`:
/// its `/BBox`, `/Matrix` and content stream.
fn check_forms(tag: &str, input: &str, expected: &[FormOut]) {
    let forms = form_boxes(tag, input);
    for &(name, bbox, matrix, content) in expected {
        let (b, m, c) = forms.get(name).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(b, &bbox, "{name}'s /BBox");
        assert_eq!(m, &matrix, "{name}'s /Matrix");
        assert_eq!(c, content, "{name}'s content");
    }
}

/// The first page's XObjects of `input` by name: each one's `/BBox`,
/// `/Matrix` and content stream.
fn form_boxes(
    tag: &str,
    input: &str,
) -> std::collections::HashMap<String, (Vec<f64>, Vec<f64>, String)> {
    let bytes = pdf_bytes(tag, input);
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let res = pdf
        .page_attr(pages[0], "Resources")
        .and_then(|o| o.as_dict())
        .expect("resources");
    let xo = pdf
        .get(res, "XObject")
        .and_then(|o| o.as_dict())
        .expect("XObject");
    let nums = |o: Option<&flashtex_pdf::reader::Obj>| -> Vec<f64> {
        o.and_then(|o| o.as_array())
            .unwrap_or(&[])
            .iter()
            .map(|v| v.as_number().unwrap().parse().unwrap())
            .collect()
    };
    xo.iter()
        .map(|(name, f)| {
            let d = pdf.resolve(f).as_dict().unwrap();
            let data = pdf.decode_stream(f).unwrap();
            (
                name.to_string(),
                (
                    nums(pdf.get(d, "BBox")),
                    nums(pdf.get(d, "Matrix")),
                    String::from_utf8_lossy(&data).into_owned(),
                ),
            )
        })
        .collect()
}

#[test]
fn a_literals_restore_restores_the_text_render_mode() {
    assert_eq!(page_content("fakebold", FAKEBOLD_INPUT), FAKEBOLD_EXPECTED);
}

/// Rotated pages whose box is away from the origin (`[5 7 25 17]`, at
/// 90, 180 and 270 degrees): their forms' `/Matrix` is pdfdoc.c's
/// `set_transform_matrix` (`[0 -1 1 0 -2 32]`, `[-1 0 0 -1 30 24]`,
/// `[0 1 -1 0 22 2]`) and each is put as dvipdfmx puts it. TeX Live 2026
/// xetex + xdvipdfmx (`-z 0`, MacTeX 2026, 2026-12-25) for this input, at
/// A4's origin. The writer wrote flashtex_pdf's `/Matrix` (less the box's
/// corner) and put such a page as the display list reads it.
#[test]
fn a_rotated_page_away_from_the_origin_is_put_as_xdvipdfmx_puts_it() {
    let bytes = pdf_bytes("rotated-away", ROTATED_AWAY_INPUT);
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    assert_eq!(content, ROTATED_AWAY_EXPECTED);
    let xo = pdf
        .page_attr(pages[0], "Resources")
        .and_then(|r| r.as_dict())
        .and_then(|r| pdf.get(r, "XObject"))
        .and_then(|x| x.as_dict())
        .unwrap();
    let matrix = |name: &str| -> Vec<String> {
        let d = pdf.resolve(&xo[name]).as_dict().unwrap();
        pdf.get(d, "Matrix")
            .and_then(|m| m.as_array())
            .unwrap()
            .iter()
            .map(|v| v.as_number().unwrap().to_string())
            .collect()
    };
    assert_eq!(matrix("Fm0"), ["0", "-1", "1", "0", "-2", "32"]);
    assert_eq!(matrix("Fm1"), ["-1", "0", "0", "-1", "30", "24"]);
    assert_eq!(matrix("Fm2"), ["0", "1", "-1", "0", "22", "2"]);
}

#[test]
fn a_rotated_page_at_the_origin_is_put_as_xdvipdfmx_puts_it() {
    assert_eq!(
        page_content("rotated-pdf", ROTATED_PDF_INPUT),
        ROTATED_PDF_EXPECTED
    );
}

#[test]
fn a_spot_colour_is_written_as_xdvipdfmx_writes_it() {
    assert_eq!(page_content("spot", SPOT_INPUT), SPOT_EXPECTED);
}

#[test]
fn glyphs_after_a_literals_render_mode_are_written_as_any_others() {
    assert_eq!(
        page_content("literal-tr", LITERAL_TR_INPUT),
        LITERAL_TR_EXPECTED
    );
}

#[test]
fn a_scale_that_is_not_invertible_writes_no_cm() {
    assert_eq!(page_content("singular", SINGULAR_INPUT), SINGULAR_EXPECTED);
}

#[test]
fn a_scale_in_a_form_turns_about_the_forms_point() {
    let forms = forms("formscale", FORM_SCALE_INPUT);
    let form = forms.first().expect("the form");
    // A's size (`/F1 s Tf`) and text matrix (`1 0 0 1 x y Tm`) in the
    // form's space: twice the size, at the form's reference point
    let toks: Vec<&str> = form.split_whitespace().collect();
    let tf = toks.iter().position(|t| *t == "Tf").expect("A's Tf");
    let tm = toks
        .iter()
        .position(|t| t.starts_with("Tm"))
        .expect("A's Tm");
    let num = |i: usize| toks[i].parse::<f64>().unwrap();
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    assert!(
        near(num(tf - 1), 2.0 * 9.9626) && near(num(tm - 2), 0.0) && near(num(tm - 1), 0.0),
        "{form}"
    );
}

/// The first page's content stream of `input` run by `flashtex-xetex -ini`.
fn page_content(tag: &str, input: &str) -> String {
    page_contents(tag, input).swap_remove(0)
}

/// Every page's content stream of `input` run by `flashtex-xetex -ini`.
fn page_contents(tag: &str, input: &str) -> Vec<String> {
    let bytes = pdf_bytes(tag, input);
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    pages
        .iter()
        .map(|&p| String::from_utf8(pdf.page_content(p).unwrap()).unwrap())
        .collect()
}

/// The PDF of `input` run by `flashtex-xetex -ini`.
fn pdf_bytes(tag: &str, input: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-dpx-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let font =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts/lmmono10-regular.otf");
    std::fs::copy(&font, dir.join("lmmono10-regular.otf")).unwrap();
    std::fs::write(dir.join("a.png"), PNG).unwrap();
    std::fs::write(dir.join("r.pdf"), rotated_pdf()).unwrap();
    for r in [90, 180, 270] {
        std::fs::write(
            dir.join(format!("r{r}.pdf")),
            rotated_pdf_at("5 7 25 17", r, "5 7 m 25 17 l S"),
        )
        .unwrap();
    }
    std::fs::write(dir.join("e.tex"), input).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "e.tex"])
        .output()
        .expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("e.pdf")).unwrap_or_else(|_| {
        panic!("no PDF: {}", String::from_utf8_lossy(&out.stderr));
    });
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

/// The forms' content streams of the first page of `input` run by
/// `flashtex-xetex -ini`.
fn forms(tag: &str, input: &str) -> Vec<String> {
    let bytes = pdf_bytes(tag, input);
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    pdf.page_attr(pages[0], "Resources")
        .and_then(|r| r.as_dict())
        .and_then(|r| pdf.get(r, "XObject"))
        .and_then(|x| x.as_dict())
        .map(|x| {
            x.values()
                .filter(|o| {
                    pdf.resolve(o)
                        .as_dict()
                        .and_then(|d| pdf.get(d, "Subtype"))
                        .and_then(|s| s.as_name())
                        == Some("Form")
                })
                .map(|o| String::from_utf8_lossy(&pdf.decode_stream(o).unwrap()).into_owned())
                .collect()
        })
        .unwrap_or_default()
}
