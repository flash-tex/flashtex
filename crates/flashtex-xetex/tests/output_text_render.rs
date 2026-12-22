//! A text rendering mode set by PDF operators outside a text object
//! (`pdf:code q 1 0 0 RG 1 j 1 J 1 Tr 0.5 w`): dvipdfmx writes the
//! operators as they are, so its glyphs are stroked in red, with round caps
//! and joins and a half-point line, until the `Q`. TeX Live 2026's xetex +
//! xdvipdfmx on this input writes
//! `q 1 0 0 RG 1 j 1 J 1 Tr 0.5 w BT ... [<001b>]TJ ET Q BT ... [<0022>]TJ ET`.
//! The writer copied `1 Tr` but kept the stroke colour and line state for
//! paths only, so the glyph was stroked black with a one-point line
//! (styleitems' outlined item labels, 284 glyphs).

use flashtex_pdf::reader::PdfFile;
use std::path::PathBuf;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\x="[lmmono10-regular.otf]" at 20pt
\shipout\hbox{\x\special{pdf:code q 1 0 0 RG 1 j 1 J 1 Tr 0.5 w}A\special{pdf:code Q}B}
\end
"#;

/// The state each `Tj` is shown in: (stroke colour, w, J, j, Tr).
#[derive(Clone, Debug, PartialEq)]
struct St {
    stroke: Vec<String>,
    w: String,
    cap: String,
    join: String,
    tr: String,
}

fn states(content: &str) -> Vec<St> {
    let mut st = St {
        stroke: vec!["0".into()],
        w: "1".into(),
        cap: "0".into(),
        join: "0".into(),
        tr: "0".into(),
    };
    let mut stack = Vec::new();
    let mut args: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let spaced = content.replace('<', " <").replace('(', " (");
    for t in spaced.split_whitespace() {
        let t = t.trim_end_matches("Tj");
        match t {
            "q" => stack.push(st.clone()),
            "Q" => st = stack.pop().unwrap(),
            "G" | "RG" | "K" => st.stroke = args.clone(),
            "w" => st.w = args[0].clone(),
            "J" => st.cap = args[0].clone(),
            "j" => st.join = args[0].clone(),
            "Tr" => st.tr = args[0].clone(),
            _ if t.starts_with('<') || t.starts_with('(') => out.push(st.clone()),
            _ if t.starts_with(|c: char| c.is_ascii_alphabetic()) => {}
            _ => {
                args.push(t.to_string());
                continue;
            }
        }
        args.clear();
    }
    out
}

fn content_of(input: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-tr{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let font =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts/lmmono10-regular.otf");
    std::fs::copy(&font, dir.join("lmmono10-regular.otf")).unwrap();
    std::fs::write(dir.join("t.tex"), input).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap_or_else(|_| {
        panic!("no PDF: {}", String::from_utf8_lossy(&out.stderr));
    });
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    content
}

#[test]
fn glyphs_follow_a_stroking_render_mode() {
    let content = content_of(INPUT, "");
    let s = states(&content);
    assert_eq!(s.len(), 2, "{content}");
    let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        (
            &s[0].stroke,
            s[0].w.parse::<f64>().unwrap(),
            &s[0].cap,
            &s[0].join,
            &s[0].tr
        ),
        (
            &v(&["1", "0", "0"]),
            0.5,
            &"1".to_string(),
            &"1".to_string(),
            &"1".to_string()
        ),
        "{content}"
    );
    assert_eq!(s[1].tr, "0", "{content}");
}

/// After an `embolden` font's glyph, dvipdfmx writes `0 Tr` at the next
/// font that is not bold: the mode `1 Tr` set before is gone, though its
/// `Q` has not come yet. TeX Live 2026's xetex + xdvipdfmx on this input:
/// `q 1 Tr BT ... [<001b>]TJ ... 2 Tr 0.399994 w ... [<0022>]TJ ... 0 Tr
/// ... [<002a>]TJ ET Q BT ... [<002e>]TJ ET`.
#[test]
fn a_bold_glyph_ends_a_stroking_render_mode() {
    let content = content_of(
        r#"\catcode`\{=1 \catcode`\}=2
\font\x="[lmmono10-regular.otf]" at 20pt
\font\b="[lmmono10-regular.otf]:embolden=2" at 20pt
\shipout\hbox{\x\special{pdf:code q 1 Tr}A\b B\x C\special{pdf:code Q}D}
\end
"#,
        "-bold",
    );
    let tr: Vec<String> = states(&content).into_iter().map(|s| s.tr).collect();
    assert_eq!(tr, ["1", "2", "0", "0"], "{content}");
}
