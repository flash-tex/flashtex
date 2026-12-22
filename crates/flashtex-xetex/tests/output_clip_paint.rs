//! A path that clips and is painted (`W S`, `W* f`, as TikZ's literals have
//! it) is written as one path, as the literal and so xdvipdfmx's content
//! stream have it, where its matrix only moves it; the port wrote it twice,
//! painted (`S`) and then clipping (`W n`), which renders the same but is
//! two paths to a reader (tikznef's pages). On a page at `\mag` 1000 the
//! literals are now copied as xdvipdfmx copies them, so the one under a
//! scaling matrix is one path too.

use flashtex_pdf::reader::PdfFile;
use std::process::Command;

const INPUT: &str = r"\catcode`\{=1 \catcode`\}=2 \pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{pdf:content 0.4 w 0 0 m 10 10 l 20 0 l W S}%
\special{pdf:content q 1 0 0 1 5 5 cm 0 0 m 10 10 l W* f Q}%
\special{pdf:content 2 0 0 2 0 0 cm 0 0 m 10 10 l W S}}
\end
";

#[test]
fn a_path_that_clips_and_is_painted_is_one_path() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-clippaint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("w.tex"), INPUT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "w.tex"])
        .output()
        .expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("w.pdf")).unwrap_or_else(|_| {
        panic!("no PDF:\n{}", String::from_utf8_lossy(&out.stdout));
    });
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    // xdvipdfmx's stream (TL 2023's xetex + xdvipdfmx 20220710, `-z 0`):
    // each literal as it is, under the page's `1 0 0 1 72 720 cm`, each
    // path written once, the scaled one too
    assert_eq!(
        content,
        " q 1 0 0 1 72 720 cm 0 G 0 g q 1 0 0 1 0 0 cm 0.4 w 0 0 m 10 10 l 20 0 l W S Q \
         q 1 0 0 1 0 0 cm q 1 0 0 1 5 5 cm 0 0 m 10 10 l W* f Q Q \
         q 1 0 0 1 0 0 cm 2 0 0 2 0 0 cm 0 0 m 10 10 l W S Q Q\n"
    );
    assert_eq!(content.matches("W n").count(), 0, "{content}");
    let _ = std::fs::remove_dir_all(&dir);
}
