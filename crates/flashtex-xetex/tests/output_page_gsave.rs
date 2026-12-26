//! A page's own `q` (`pdf_dev_bop`'s gsave) is on dvipdfmx's graphics
//! state stack: a `pdf:econtent` (or `pdf:etrans`, `x:grestore`) with
//! nothing else saved pops it, writing `Q`, and dvipdfmx's CTM is then the
//! initial state's, without the page's origin, for `@xpos`/`@ypos` and
//! annotation rectangles; a second one finds nothing ("Too many
//! grestores") and writes nothing. The writer took the state of the last
//! literal `q` instead when the page had one (ecv-template's portrait box,
//! pgf's `q -1 0 0 -1 0 0 cm q` then `pdf: econtent`, put its section
//! destinations at the page's origin), and the second `econtent` wrote a
//! `Q`. Expected: TeX Live 2026's `xetex -ini -no-pdf` and `xdvipdfmx`
//! on this input (MacTeX, 2026-12-26).

use flashtex_pdf::reader::{Obj, PdfFile};
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{papersize=8.5in,11in}\special{pdf:code q q q}\kern10pt\special{pdf:econtent}\kern20pt\raise30pt\hbox{\special{pdf:dest (a) [@thispage /XYZ @xpos @ypos null]}}\special{pdf:econtent}\kern7pt\raise3pt\hbox{\special{pdf:dest (b) [@thispage /XYZ @xpos @ypos null]}\special{pdf:ann width 10pt height 5pt depth 1pt << /Subtype /Link /A << /S /URI /URI (x) >> >>}}\vrule width 2pt height 2pt\special{pdf:code Q}}
\shipout\hbox{\special{pdf:outline 1 << /Title (a) /Dest (a) >>}\special{pdf:outline 1 << /Title (b) /Dest (b) >>}}
\end
"#;

const PAGE: &str = "q 1 0 0 1 72 720 cm 0 G 0 g q q q Q 0 G 0 g 0 G 0 g q 1.9925 w 37.858 -29.888 m 37.858 -27.895 l S Q Q";

fn num(o: &Obj) -> String {
    o.as_number().unwrap_or("?").to_string()
}

#[test]
fn econtent_with_nothing_saved_pops_the_pages_own_gsave() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-pagegs-{}", std::process::id()));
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
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    assert_eq!(content.trim(), PAGE);
    // the destinations' points and the link's rectangle
    let mut dests = Vec::new();
    let mut rects = Vec::new();
    for o in pdf.objects.values() {
        let Some(d) = o.as_dict() else {
            if let Some([_, Obj::Name(n), x, y, ..]) = o.as_array() {
                if n == "XYZ" {
                    dests.push((num(x), num(y)));
                }
            }
            continue;
        };
        if let Some(r) = d.get("Rect").and_then(Obj::as_array) {
            rects.push(r.iter().map(num).collect::<Vec<_>>());
        }
        if let Some(Obj::Array(a)) = d.get("Dest").map(|o| pdf.resolve(o)) {
            if let [_, Obj::Name(n), x, y, ..] = a.as_slice() {
                if n == "XYZ" {
                    dests.push((num(x), num(y)));
                }
            }
        }
    }
    dests.sort();
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(dests, [s("29.89", "0"), s("36.86", "-26.9")]);
    assert_eq!(rects, [["36.862", "-27.895", "46.824", "-21.918"]]);
}
