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
    assert_eq!(page_streams(INPUT, "a"), expected);
}

/// The colour as dvipdfmx has it (review of #2668): white is tested on
/// the colour as given, before it is rounded to be written (`gray
/// 0.9996` is a background, written `1 g`); a colour of a `pdf:` special
/// with its space named (`/DeviceRGB [1 1 1]`) is never white and is
/// written `/DeviceRGB cs 1 1 1 sc`; and the rectangle is the page's size
/// as it is (`595.276`), where the MediaBox rounds it (`595.28`). The
/// streams are TeX Live 2023's `xetex -ini` + xdvipdfmx 20220710 (`-z
/// 0`) for this input, as the review's TeX Live 2026 ones.
const AS_GIVEN: &str = r#"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\font\a="[lmmono10-regular.otf]" at 10pt \a
\def\p#1{\shipout\hbox{\special{papersize=612bp,792bp}#1}}
\p{\special{background gray 0.9996}A}
\p{\special{background cmyk 0.0004 0 0 0}B}
\p{\special{background rgb 1 0 0}\special{pdf:bgcolor /DeviceRGB [1 1 1]}C}
\p{\special{pdf:bgcolor /DeviceRGB [0.123456 0 0.5]}D}
\p{\special{x:backgroundcolor /DeviceGray [0.5]}E}
\p{\special{pdf:bgcolor /DeviceCMYK [0 0 0 0]}F}
\p{\special{pdf:bgcolor [1 1 1]}G}
\shipout\hbox{\special{pdf:pagesize width 595.276bp height 841.89bp}\special{background rgb 1 0 0}H}
\end
"#;

#[test]
fn the_background_is_the_colour_and_the_size_as_given() {
    let bg = |c: &str| format!(" q {c} q n 0 0 612 792 re f Q Q\n");
    let expected = vec![
        vec![bg("1 g"), body("001b")],
        vec![bg("0 0 0 0 k"), body("0022")],
        vec![bg("/DeviceRGB cs 1 1 1 sc"), body("002a")],
        vec![bg("/DeviceRGB cs 0.123 0 0.5 sc"), body("002e")],
        vec![bg("/DeviceGray cs 0.5 sc"), body("0031")],
        vec![bg("/DeviceCMYK cs 0 0 0 0 sc"), body("0036")],
        vec![body("003a")],
        vec![
            " q 1 0 0 rg q n 0 0 595.276 841.89 re f Q Q\n".to_string(),
            " q 1 0 0 1 72 769.89 cm 0 G 0 g BT /F1 9.9626 Tf 0 -10.122 Td[<003e>]TJ ET Q\n"
                .to_string(),
        ],
    ];
    assert_eq!(page_streams(AS_GIVEN, "b"), expected);
}

/// Each page's content streams, in `/Contents` order.
fn page_streams(input: &str, tag: &str) -> Vec<Vec<String>> {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-bg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let font =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts/lmmono10-regular.otf");
    std::fs::copy(&font, dir.join("lmmono10-regular.otf")).unwrap();
    std::fs::write(dir.join("e.tex"), input).unwrap();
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
