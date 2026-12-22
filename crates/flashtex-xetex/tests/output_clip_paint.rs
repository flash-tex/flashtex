//! A path that clips and is painted (`W S`, `W* f`, as TikZ's literals have
//! it) is written as one path, as the literal and so xdvipdfmx's content
//! stream have it, where its matrix only moves it; the port wrote it twice,
//! painted (`S`) and then clipping (`W n`), which renders the same but is
//! two paths to a reader (tikznef's pages). With a scaling matrix the
//! stroke cannot be written in stream space, and the two paths stay.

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
    let lines: Vec<&str> = content.lines().collect();
    // TL2026 xdvipdfmx: `0.4 w 0 0 m 10 10 l 20 0 l W S` under the page's
    // `1 0 0 1 72 720 cm`
    assert!(
        lines.contains(
            &"0.4 w 0 J 0 j 10 M [] 0 d 72 719.99999 m 82 729.99999 l 92 719.99999 l W S"
        ),
        "{content}"
    );
    assert!(
        lines.contains(&"77 724.99999 m 87 734.99999 l W* f"),
        "{content}"
    );
    // the scaled one: painted under its `cm`, then clipping
    assert_eq!(content.matches("W n").count(), 1, "{content}");
    assert_eq!(content.matches(" S Q").count(), 1, "{content}");
    let _ = std::fs::remove_dir_all(&dir);
}
