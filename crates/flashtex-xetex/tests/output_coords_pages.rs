//! `pdf:bcontent`'s coordinate stack lasts across pages (specials.c's
//! `coords`, set up once for the document): a `pdf:bcontent` that a page
//! does not end leaves its point on the stack, and the next pages' rules
//! and glyphs are written less it, though their `q`/`cm` ended with the
//! page. The expected page contents are TeX Live 2026's `xetex -ini
//! -no-pdf` and `xdvipdfmx` on this input (MacTeX, 2026-12-26). The writer
//! started every page with an empty stack, so ecv-template's pages after
//! the first, whose portrait box ends with a `pdf:bcontent`, were placed
//! where TeX Live does not place them.

use flashtex_pdf::reader::PdfFile;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{papersize=8.5in,11in}\kern10pt\raise3pt\hbox{\special{pdf:bcontent}}\vrule width 2pt height 2pt}
\shipout\hbox{\kern4pt\vrule width 5pt height 5pt}
\shipout\hbox{\kern4pt\special{pdf:econtent}\vrule width 5pt height 5pt}
\shipout\hbox{\kern4pt\vrule width 5pt height 5pt}
\end
"#;

const PAGES: [&str; 4] = [
    "q 1 0 0 1 72 720 cm 0 G 0 g q 1 0 0 1 9.963 0 cm q 1.9925 w .996 -2.989 m .996 -.996 l S Q Q Q",
    "q 1 0 0 1 72 720 cm 0 G 0 g q 4.9813 w -3.487 -4.981 m -3.487 0 l S Q Q",
    "q 1 0 0 1 72 720 cm 0 G 0 g Q 0 G 0 g q 4.9813 w 6.476 -4.981 m 6.476 0 l S Q",
    "q 1 0 0 1 72 720 cm 0 G 0 g q 4.9813 w 6.476 -4.981 m 6.476 0 l S Q Q",
];

#[test]
fn an_unended_bcontent_moves_the_next_pages() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-coords-{}", std::process::id()));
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
    let got: Vec<String> = pdf
        .pages()
        .unwrap()
        .into_iter()
        .take(4)
        .map(|p| {
            String::from_utf8(pdf.page_content(p).unwrap())
                .unwrap()
                .trim()
                .to_string()
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(got, PAGES);
}
