//! Which PDF fonts xdvipdfmx makes, and their names (`/F{n}`, its font
//! cache's numbering), where one font program is used more than one way.
//!
//! * A TrueType font whose font map keys differ (`embolden`, `slant`,
//!   `extend`; not the size) is a font of its own for each key, with its
//!   own subset and name: with an Identity CMap,
//!   `pdf_font_cidfont_lookup_cache` never finds a TrueType CIDFont again.
//!   The writer drew all of them with the resource's one font and name.
//! * A TFM font whose map entry names the program and encoding of one
//!   loaded before (a slanted TFM of an upright one, `ptmro8r` and
//!   `ptmr8r`) is an alias of that font (`pdf_font_load_font` compares
//!   the font file and the encoding, not `slant` or `extend`): it draws
//!   with the first's font and name. The writer made a second font.
//!
//! The expected text objects and font names are TeX Live 2026's (`xetex
//! -ini` through xdvipdfmx, MacTeX 2026, 2026-12-13) for the same input.

use flashtex_pdf::reader::{Obj, PdfFile};
use std::path::{Path, PathBuf};
use std::process::Command;

const TRUETYPE: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\a="[jbm.ttf]" at 10pt \font\b="[jbm.ttf]:embolden=2" at 10pt
\font\c="[jbm.ttf]:slant=0.2" at 10pt \font\d="[jbm.ttf]" at 12pt
\shipout\hbox{\a AB\b BC\c CD\d DE\a E}
\end
"#;

const TRUETYPE_TEXT: &str = concat!(
    "BT /F1 9.9626 Tf 0 -12.194 Td[<0001001a>]TJ",
    " /F3 9.9626 Tf 2 Tr 0.199997 w 11.955 0 Td[<001a001b>]TJ",
    " /F5 9.9626 Tf 0 Tr 1 0 .2 1 23.91 -12.194 Tm[<001b0021>]TJ",
    " /F1 11.9552 Tf 1 0 0 1 35.866 -12.194 Tm[<00210025>]TJ",
    " /F1 9.9626 Tf 14.346 0 Td[<0025>]TJ ET",
);

const TFM: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\a=ptmr8r \font\b=ptmro8r \font\c=ptmr8r at 12pt
\shipout\hbox{\a AB\b AB\c C\a D}
\end
"#;

const TFM_TEXT: &str = concat!(
    "BT /F0 9.9626 Tf 0 -8.105 Td[(AB)]TJ",
    " /F0 9.9626 Tf 1 0 .167 1 13.838 -8.105 Tm[(AB)]TJ",
    " /F0 11.9552 Tf 1 0 0 1 27.676 -8.105 Tm[(C)]TJ",
    " /F0 9.9626 Tf 7.974 0 Td[(D)]TJ ET",
);

#[test]
fn truetype_font_map_keys_are_fonts_of_their_own() {
    let font = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/mac/Sources/FlashTeXMac/Resources/Fonts/JetBrainsMono-Regular.ttf");
    let (text, fonts) = run("tt", TRUETYPE, Some((&font, "jbm.ttf")));
    assert_eq!(text, TRUETYPE_TEXT);
    // three fonts, each with its own subset of the glyphs it draws
    assert_eq!(fonts.len(), 3, "{fonts:?}");
    assert_eq!(fonts[0].0, "F1");
    assert_eq!(fonts[1].0, "F3");
    assert_eq!(fonts[2].0, "F5");
    assert!(fonts
        .iter()
        .all(|(_, b)| b.ends_with("+JetBrainsMono-Regular")));
}

#[test]
fn a_slanted_tfm_of_the_same_program_is_an_alias() {
    if flashtex_engine::resolver::discover_texlive().is_none() {
        eprintln!("skipped: no TeX Live for ptmr8r");
        return;
    }
    let (text, fonts) = run("tfm", TFM, None);
    assert_eq!(text, TFM_TEXT);
    assert_eq!(fonts.len(), 1, "{fonts:?}");
    assert_eq!(fonts[0].0, "F0");
}

/// The first page's text object and its fonts (name, `/BaseFont`) of
/// `input` run by `flashtex-xetex -ini`, with `font` copied in as the name
/// given and the resolver confined to the directory, else TeX Live's.
fn run(tag: &str, input: &str, font: Option<(&Path, &str)>) -> (String, Vec<(String, String)>) {
    let dir =
        std::env::temp_dir().join(format!("flashtex-xetex-names-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("e.tex"), input).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"));
    cmd.current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .args(["-ini", "-interaction=nonstopmode", "e.tex"]);
    if let Some((f, name)) = font {
        std::fs::copy(f, dir.join(name)).unwrap();
        cmd.env("FLASHTEX_RESOLVER", "cwd");
    }
    let out = cmd.output().expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("e.pdf")).unwrap_or_else(|_| {
        panic!("no PDF: {}", String::from_utf8_lossy(&out.stderr));
    });
    let _ = std::fs::remove_dir_all(&dir);
    let pdf = PdfFile::parse(&bytes).unwrap();
    let page = pdf.pages().unwrap()[0];
    let content = String::from_utf8(pdf.page_content(page).unwrap()).unwrap();
    let (b, e) = (content.find("BT").unwrap(), content.rfind("ET").unwrap());
    let text = content[b..e + 2].to_string();
    let mut fonts = Vec::new();
    if let Some(Obj::Dict(res)) = pdf.get(page, "Resources") {
        if let Some(Obj::Dict(f)) = pdf.get(res, "Font") {
            for (k, v) in f {
                if let Obj::Dict(d) = pdf.resolve(v) {
                    let base = match pdf.get(d, "BaseFont") {
                        Some(Obj::Name(n)) => n.clone(),
                        _ => String::new(),
                    };
                    fonts.push((k.clone(), base));
                }
            }
        }
    }
    fonts.sort_by_key(|(k, _)| k[1..].parse::<u32>().unwrap_or(0));
    (text, fonts)
}
