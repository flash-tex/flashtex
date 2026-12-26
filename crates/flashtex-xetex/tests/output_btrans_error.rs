//! A `pdf:btrans` whose transformation does not read (a key without its
//! value, such as simplecd.sty's `rotate \c@sc@backsheetspinerot`; a word
//! that is not a key; `scale` with an axis scale) is an error in
//! dvipdfmx's `spc_read_dimtrns_pdfm`, and `spc_handler_pdfm_btrans` then
//! saves nothing. Its `pdf:etrans` restores what was saved before it: on
//! a page, the page's own gsave, so what follows is drawn without the
//! page's origin. The writer saved and restored around the bad special
//! instead (simplecd's spine text and rules stayed in place). Expected:
//! TeX Live 2026's `xetex -ini -no-pdf` and `xdvipdfmx` on this input
//! (MacTeX, 2026-12-26).

use flashtex_pdf::reader::PdfFile;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{papersize=8.5in,11in}\kern10pt\special{pdf:btrans rotate \string\c@x }\vrule width 2pt height 3pt\special{pdf:etrans}\kern5pt\vrule width 1pt height 4pt}
\shipout\hbox{\kern10pt\special{pdf:btrans foo 2}\vrule width 2pt height 3pt\special{pdf:etrans}\kern5pt\vrule width 1pt height 4pt}
\shipout\hbox{\kern10pt\special{pdf:btrans scale 2 xscale 3}\vrule width 2pt height 3pt\special{pdf:etrans}\kern5pt\vrule width 1pt height 4pt}
\shipout\hbox{\kern10pt\special{pdf:btrans rotate 90}\vrule width 2pt height 3pt\special{pdf:etrans}\kern5pt\vrule width 1pt height 4pt}
\end
"#;

const BAD: &str = "q 1 0 0 1 72 720 cm 0 G 0 g q 1.9925 w 10.959 -3.985 m 10.959 -.996 l S Q Q 0 G 0 g q .9963 w 17.435 -3.985 m 17.435 0 l S Q";
const GOOD: &str = "q 1 0 0 1 72 720 cm 0 G 0 g q 0 1 -1 0 5.978 -13.948 cm q 1.9925 w 10.959 -3.985 m 10.959 -.996 l S Q Q 0 G 0 g q .9963 w 17.435 -3.985 m 17.435 0 l S Q Q";

#[test]
fn a_btrans_that_does_not_read_saves_nothing() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-btrans-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.tex"), INPUT).unwrap();
    Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let pdf = PdfFile::parse(&std::fs::read(dir.join("t.pdf")).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let pages: Vec<String> = pdf
        .pages()
        .unwrap()
        .into_iter()
        .map(|p| {
            String::from_utf8(pdf.page_content(p).unwrap())
                .unwrap()
                .trim()
                .to_string()
        })
        .collect();
    assert_eq!(pages, [BAD, BAD, BAD, GOOD]);
}
