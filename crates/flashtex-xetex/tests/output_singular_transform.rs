//! A transformation that cannot be inverted is not applied: dvipdfmx's
//! `pdf_dev_concat` refuses it ("Transformation matrix not invertible").
//! graphicx writes `x:scale 0 0` for a picture scaled to nothing
//! (simple-thesis-dissertation's sample figure); TeX Live 2026's xetex +
//! xdvipdfmx on this input draws both rules at their own size, with no
//! `cm` for either transformation (measured:
//! `q q 0 -20 10 20 re f Q Q ... q q 5 w 10 -17.5 m 40 -17.5 l S Q Q`). The
//! writer had concatenated the zero matrices, so nothing showed.

use flashtex_pdf::reader::PdfFile;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{pdf:btrans}\special{x:scale 0 0}\vrule width 10bp height 20bp\special{pdf:etrans}%
\special{pdf:btrans matrix 0 0 0 0 0 0}\vrule width 30bp height 5bp\special{pdf:etrans}}
\end
"#;

#[test]
fn a_singular_transformation_is_not_applied() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-singular-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.tex"), INPUT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let pdf = PdfFile::parse(&std::fs::read(dir.join("t.pdf")).unwrap()).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    // every `cm` keeps an invertible matrix
    let w: Vec<&str> = content.split_whitespace().collect();
    for (i, t) in w.iter().enumerate() {
        if *t == "cm" && i >= 6 {
            let n: Vec<f64> = w[i - 6..i - 2].iter().map(|x| x.parse().unwrap()).collect();
            assert!(
                (n[0] * n[3] - n[1] * n[2]).abs() > 1e-9,
                "singular cm: {content}\n{stdout}"
            );
        }
    }
    assert!(
        w.contains(&"f") && w.contains(&"S"),
        "both rules drawn: {content}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
