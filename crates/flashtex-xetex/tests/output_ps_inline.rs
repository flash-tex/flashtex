//! Inline PostScript (`ps:`, `ps::`, `" `) drawn as xdvipdfmx draws it:
//! spc_dvips.c hands the code to mpost.c's interpreter, which draws with
//! the page's own graphics state (pdfdraw.c), so a `gsave` and a
//! transformation in one special last until another special undoes them,
//! with the text between drawn under them (rotate.sty, harpoon.sty), a
//! failed run closes what it saved (contour.sty's `Resolution`), and the
//! path and operand stack carry over to the next special. The writer used
//! to report the specials as unknown and draw nothing.
//!
//! The expected stream is TeX Live 2026's (`xetex -ini -no-pdf`, then
//! `xdvipdfmx -z 0 -p a4`, MacTeX 2026, 2026-12-26) for the same input.

use flashtex_pdf::reader::PdfFile;
use std::path::PathBuf;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\fa="[lmmono10-regular.otf]" at 10pt \fa
\shipout\hbox{A%
\special{ps:gsave currentpoint currentpoint translate 90 rotate neg exch neg exch translate}A\special{ps:currentpoint grestore moveto}A%
\special{ps: currentpoint currentpoint translate 2 1.5 scale neg exch neg exch translate}A%
\special{ps: currentpoint currentpoint translate 1 2 div 1 1.5 div scale neg exch neg exch translate}A%
\special{ps: gsave newpath 1 setlinejoin 1 setlinecap Resolution 72 div}A\special{ps: stroke /show /cntorigshow load def grestore }%
\special{" 0.5 setlinewidth 0 0 moveto 10 -5 lineto stroke [1 2] 0 setdash 0 0 3 0 90 arc stroke}A%
\special{ps::[begin] gsave}\kern7bp\special{ps:: currentpoint translate 1 0 0 setrgbcolor 0 0 moveto 4 4 rlineto stroke}\special{ps::[end] grestore}A}
\end
"#;

const EXPECTED: &str = concat!(
    " q 1 0 0 1 72 769.89 cm 0 G 0 g BT /F1 9.9626 Tf 0 -10.122 Td[<001b>]TJ ET",
    // rotate.sty's \rotate[r]: a gsave and a turn about the point, the
    // text under it, then `currentpoint grestore moveto`
    " q 1 0 0 1 5.23 -10.122 cm 0 -1 1 0 0 0 cm 1 0 0 1 -5.23 10.122 cm",
    " BT /F1 9.9626 Tf 5.23 -10.122 Td[<001b>]TJ ET Q",
    " BT /F1 9.9626 Tf 10.461 -10.122 Td[<001b>]TJ ET",
    // harpoon.sty: a scale with no gsave, undone by the next special
    " 1 0 0 1 15.691 -10.122 cm 2 0 0 1.5 0 0 cm 1 0 0 1 -15.691 10.122 cm",
    " BT /F1 9.9626 Tf 15.691 -10.122 Td[<001b>]TJ ET",
    " 1 0 0 1 20.922 -10.122 cm .5 0 0 .66667 0 0 cm 1 0 0 1 -20.922 10.122 cm",
    " BT /F1 9.9626 Tf 20.922 -10.122 Td[<001b>]TJ ET",
    // contour.sty: `Resolution` is unknown, the gsave closed; the stroke
    // paints the moveto of the next special's point, `load` is unknown
    " q n 1 j 1 J Q BT /F1 9.9626 Tf 26.152 -10.122 Td[<001b>]TJ ET 31.382 -10.122 m S",
    // `" `: about the point, in a gsave
    " q 1 0 0 1 31.382 -10.122 cm .5 w 0 0 m 10 -5 l S [ 1 2] 0 d",
    " 3 0 m 3 1.657 1.657 3 0 3 c S 1 0 0 1 -31.382 10.122 cm Q",
    " BT /F1 9.9626 Tf 31.382 -10.122 Td[<001b>]TJ ET",
    // `ps::` at the point `ps::[begin]` fixed, not the current one
    " q 1 0 0 1 36.613 -10.122 cm 1 0 0 RG 1 0 0 rg 0 0 m 4 4 l S Q",
    " BT /F1 9.9626 Tf 43.613 -10.122 Td[<001b>]TJ ET Q\n",
);

#[test]
fn inline_postscript_is_drawn_with_the_pages_graphics_state() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-ps-inline-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let font =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts/lmmono10-regular.otf");
    std::fs::copy(&font, dir.join("lmmono10-regular.otf")).unwrap();
    std::fs::write(dir.join("e.tex"), INPUT).unwrap();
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
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    assert_eq!(content, EXPECTED);
}
