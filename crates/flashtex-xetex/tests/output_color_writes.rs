//! A colour stack write (`color push`/`pop`, a page's start) and the
//! display list's colour items must agree: the writer takes the written
//! colour as the one in effect, so the page builder tells the reader the
//! same. Before, a paint in the colour the reader was told before the
//! write got no FILL_COLOR and was written in the written colour
//! (x-review-3 on #2621: a coloured font after `color pop` drawn black,
//! a literal's red rectangle after a pop drawn black, and a page 2 literal
//! `0 g` overridden by the colour stack's red).
//!
//! Expected streams: TeX Live 2026 `xetex -ini -no-pdf` + `xdvipdfmx -z0`
//! (MacTeX 2026, 2026-12-13) on the same inputs, with the page origin of
//! TeX Live's default A4 paper (`72 769.89`; MacTeX's installer sets
//! letter, `72 720`).

use flashtex_pdf::reader::PdfFile;
use std::path::PathBuf;
use std::process::Command;

fn pages(name: &str, input: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!(
        "flashtex-xetex-color-writes-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fonts = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts");
    for f in ["lmmono10-regular.otf", "lmroman10-regular.otf"] {
        std::fs::copy(fonts.join(f), dir.join(f)).unwrap();
    }
    std::fs::write(dir.join("c.tex"), input).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "c.tex"])
        .output()
        .expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("c.pdf")).unwrap_or_else(|_| {
        panic!("no PDF: {}", String::from_utf8_lossy(&out.stderr));
    });
    let pdf = PdfFile::parse(&bytes).unwrap();
    let r = pdf
        .pages()
        .unwrap()
        .into_iter()
        .map(|p| String::from_utf8(pdf.page_content(p).unwrap()).unwrap())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// The non-stroking colour operator in effect before the token `at`
/// (`... rg`, `... g` or `... k`, with its operands).
fn fill_before(toks: &[&str], at: usize) -> String {
    let i = toks[..at]
        .iter()
        .rposition(|t| matches!(*t, "rg" | "g" | "k"))
        .expect("a fill colour");
    let n = match toks[i] {
        "rg" => 3,
        "g" => 1,
        _ => 4,
    };
    toks[i - n..=i].join(" ")
}

const HEAD: &str = "\\catcode`\\{=1 \\catcode`\\}=2\n\\font\\plain=\"[lmmono10-regular.otf]\"\n";

#[test]
fn a_coloured_font_after_a_pop_keeps_its_colour() {
    let input = format!(
        "{HEAD}\\font\\red=\"[lmroman10-regular.otf]:color=FF0000\"\n\
         \\shipout\\hbox{{\\special{{color push rgb 1 0 0}}\\plain X\\special{{color pop}}\\red A}}\n\\end\n"
    );
    let p = pages("a", &input);
    let want = " q 1 0 0 1 72 769.89 cm 0 G 0 g 1 0 0 RG 1 0 0 rg BT /F1 10 Tf 0 -11.27 Td[<0073>]TJ ET \
                0 G 0 g 1 0 0 RG 1 0 0 rg q /Xtx_Gs_00000001 gs  BT /F3 10 Tf 5.25 -11.27 Td[<001b>]TJ ET Q 0 G 0 g Q";
    assert_eq!(
        p[0].split_whitespace().collect::<Vec<_>>(),
        want.split_whitespace().collect::<Vec<_>>(),
        "{}",
        p[0]
    );
}

#[test]
fn a_literal_colour_after_a_pop_is_written() {
    let input = format!(
        "{HEAD}\\shipout\\hbox{{\\special{{color push rgb 1 0 0}}\\plain A\\special{{color pop}}\
         \\special{{pdf:code 1 0 0 rg 0 0 10 10 re f}}}}\n\\end\n"
    );
    // TL2026: `... ET 0 G 0 g 1 0 0 rg 0 0 10 10 re f Q`
    let p = pages("b", &input);
    let toks: Vec<&str> = p[0].split_whitespace().collect();
    let re = toks
        .iter()
        .position(|t| *t == "f")
        .expect("the rectangle's fill");
    assert_eq!(fill_before(&toks, re), "1 0 0 rg", "{}", p[0]);
}

#[test]
fn a_literal_colour_on_the_next_page_is_not_overridden() {
    let input = format!(
        "{HEAD}\\shipout\\hbox{{\\special{{color push rgb 1 0 0}}\\plain A}}\n\
         \\shipout\\hbox{{\\special{{pdf:code 0 g 0 0 10 10 re f}}\\plain B\\special{{color pop}}}}\n\\end\n"
    );
    // TL2026 page 2: ` q 1 0 0 1 72 720 cm 1 0 0 RG 1 0 0 rg 0 g 0 0 10 10 re f
    // BT /F1 10 Tf 0 -10.16 Td[<0022>]TJ ET 0 G 0 g Q` (rectangle and B black)
    let p = pages("c", &input);
    let toks: Vec<&str> = p[1].split_whitespace().collect();
    let re = toks
        .iter()
        .position(|t| *t == "f")
        .expect("the rectangle's fill");
    assert_eq!(fill_before(&toks, re), "0 g", "{}", p[1]);
    let tj = toks.iter().position(|t| t.ends_with("TJ")).expect("B");
    assert_eq!(fill_before(&toks, tj), "0 g", "{}", p[1]);
}
