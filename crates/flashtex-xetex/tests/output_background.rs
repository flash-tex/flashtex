//! The page background (`background`, `pdf:bgcolor`, `x:backgroundcolor`)
//! as xdvipdfmx writes it (`pdf_doc_set_bgcolor`,
//! `doc_fill_page_background`): the colour lasts from its special's page
//! to the pages after it, white is no background, and a page with one
//! gets a content stream of its own before the page's,
//! `q <colour> q n 0 0 W H re f Q Q`. A spot colour (`spot NAME TINT`) is
//! written as `/NAME cs TINT sc`. The writer used to draw the background
//! inside the page's own stream, only on the special's page, white too,
//! and dropped a spot colour.
//!
//! The expected streams are TeX Live 2026's (`xetex -ini` through
//! xdvipdfmx, MacTeX 2026, 2026-12-13) for the same input; every page
//! sets its paper (`papersize=`), so that the default paper does not
//! matter.

use flashtex_pdf::reader::{Obj, PdfFile};
use std::path::PathBuf;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\font\a="[lmmono10-regular.otf]" at 10pt \a
\def\p#1{\shipout\hbox{\special{papersize=612bp,792bp}#1}}
\p{\special{background rgb 1 0.5 0}A}
\p{B}
\p{\special{pdf:bgcolor [0.2 0 0 0.1]}C}
\p{\special{background gray 1}D}
\p{\special{background spot Blue 0.25}E}
\p{\special{x:backgroundcolor 0.3}F}
\end
"#;

fn body(gid: &str) -> String {
    format!(" q 1 0 0 1 72 720 cm 0 G 0 g BT /F1 9.9626 Tf 0 -10.122 Td[<{gid}>]TJ ET Q\n")
}

#[test]
fn the_background_is_xdvipdfmxs_stream_before_the_page() {
    let bg = |c: &str| format!(" q {c} q n 0 0 612 792 re f Q Q\n");
    let expected = vec![
        vec![bg("1 0.5 0 rg"), body("001b")],
        vec![bg("1 0.5 0 rg"), body("0022")],
        vec![bg("0.2 0 0 0.1 k"), body("002a")],
        vec![body("002e")],
        vec![bg("/Blue cs 0.25 sc"), body("0031")],
        vec![bg("0.3 g"), body("0036")],
    ];
    assert_eq!(page_streams(), expected);
}

/// Each page's content streams, in `/Contents` order.
fn page_streams() -> Vec<Vec<String>> {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-bg-{}", std::process::id()));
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
    let mut pages = Vec::new();
    for page in pdf.pages().unwrap() {
        let refs = match page.get("Contents") {
            Some(Obj::Array(a)) => a.clone(),
            Some(o) => vec![o.clone()],
            None => vec![],
        };
        let streams = refs
            .iter()
            .map(|r| String::from_utf8(pdf.decode_stream(r).unwrap()).unwrap())
            .collect();
        pages.push(streams);
    }
    pages
}
