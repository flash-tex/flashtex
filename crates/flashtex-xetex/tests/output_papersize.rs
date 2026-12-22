//! The paper of each page, as xdvipdfmx finds it before the page
//! (dvipdfmx.c's `do_dvi_pages`, dvi.c's `scan_special`): XeTeX starts
//! every page with `pdf:pagesize default` (no `\pdfpagewidth`), which is
//! the paper's size, and a `papersize` special sets the paper itself, for
//! its page and the pages after it. The writer took `default` for the
//! default paper (letter or A4), so a page after a `papersize` special
//! came out on the default paper.
//!
//! The expected sizes are TeX Live 2026's (`xetex -ini` through
//! xdvipdfmx, MacTeX 2026, 2026-12-13) for the same input: pages of 400
//! by 500, 400 by 500, 300 by 500 and 300 by 500 bp (its first two
//! inherit the `/Pages` MediaBox, the paper before the first page).

use flashtex_pdf::reader::{Obj, PdfFile};
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{papersize=400bp,500bp}\special{pdf:code 1 w}}
\shipout\hbox{\special{pdf:code 2 w}}
\shipout\hbox{\special{papersize=300bp,500bp}\special{pdf:code 3 w}}
\shipout\hbox{\special{pdf:code 4 w}}
\end
"#;

#[test]
fn a_papersize_special_is_the_paper_of_the_pages_after_it() {
    let sizes = page_sizes();
    assert_eq!(
        sizes,
        [
            [400.0, 500.0],
            [400.0, 500.0],
            [300.0, 500.0],
            [300.0, 500.0]
        ]
    );
}

/// Each page's MediaBox size.
fn page_sizes() -> Vec<[f64; 2]> {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-paper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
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
    let num = |o: &Obj| match o {
        Obj::Number(s) => s.parse::<f64>().unwrap(),
        _ => panic!("{o:?}"),
    };
    pdf.pages()
        .unwrap()
        .into_iter()
        .map(|page| {
            let Some(Obj::Array(b)) = pdf.get(page, "MediaBox") else {
                panic!("no MediaBox on the page");
            };
            [num(&b[2]) - num(&b[0]), num(&b[3]) - num(&b[1])]
        })
        .collect()
}
