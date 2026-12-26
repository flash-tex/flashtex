//! `x:bscale` and `x:escale` (spc_xtx.c): a scaling about the current
//! point without a gsave, undone by the factors `x:bscale` kept; a
//! `x:bscale` that fails still takes a slot, whose old factors the next
//! `x:escale` uses; a `x:escale` with none taken refuses a zero matrix.
//! The expected page contents are TeX Live 2026's `xetex -ini -no-pdf`
//! and `xdvipdfmx -z0` on this input (MacTeX, 2026-12-26). The writer
//! took both for unknown specials (pst-ode's title, `\scalebox` under
//! PSTricks' xdvipdfmx driver, came out at half its size).

use flashtex_pdf::reader::PdfFile;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{papersize=8.5in,11in}\kern10pt\special{x: bscale 2. 2. }\vrule width 2pt height 2pt\special{x:bscale 1 3}\kern3pt\vrule width 1pt height 1pt\special{x:escale}\special{x: escale}\kern5pt\vrule width 1pt height 1pt\special{x:bscale 0 1}\special{x:escale}\special{x:bscale 1 2}\special{x:escale}}
\shipout\hbox{\kern2pt\special{x:escale}\vrule width 1pt height 1pt}
\end
"#;

const PAGES: [&str; 2] = [
    "q 1 0 0 1 72 720 cm 0 G 0 g 2 0 0 2 -9.963 1.993 cm q 1.9925 w 10.959 -1.993 m 10.959 0 l S Q \
1 0 0 3 0 3.985 cm q .9963 w 15.442 -1.993 m 15.442 -.996 l S Q 1 0 0 .33333 0 -1.328 cm \
.5 0 0 .5 7.97 -.996 cm q .9963 w 21.42 -1.993 m 21.42 -.996 l S Q .5 0 0 .5 10.959 -.996 cm \
1 0 0 2 0 1.993 cm 1 0 0 .5 0 -.996 cm Q",
    "q 1 0 0 1 72 720 cm 0 G 0 g q .9963 w 2.491 -.996 m 2.491 0 l S Q Q",
];

#[test]
fn bscale_and_escale_scale_and_undo_it() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-bscale-{}", std::process::id()));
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
