//! A TFM font with no font map entry and no virtual font is drawn by the
//! Type 1 program of the same name when there is one, before the PK
//! bitmaps (pdffont.c's `pdf_font_findresource`: with no map entry the
//! TFM's name is the font file, tried as Type 1 first). TeX Live 2026's
//! `xetex -ini` + xdvipdfmx (MacTeX, 2026-12-26) on this input, with only
//! tests/data/type1's `ftxbox.tfm` and `ftxbox.pfb` in the working
//! directory (no `pdftex.map` entry), embeds `/BaseFont /NBYUCW+FTXBox`,
//! a `/Type1` font with `/FirstChar 72 /LastChar 112` and a `/FontFile3`.
//! The writer went straight to the PK bitmaps and drew nothing (cryst's
//! `cryst.tfm`, whose `cryst.pfb` no map lists).

use flashtex_pdf::reader::{Obj, PdfFile};
use std::path::PathBuf;
use std::process::Command;

const INPUT: &str =
    "\\catcode`\\{=1 \\catcode`\\}=2\n\\font\\x=ftxbox\n\\shipout\\hbox{\\x Hpb}\n\\end\n";

#[test]
fn a_tfm_font_with_no_map_entry_uses_the_type1_program_of_its_name() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-t1nomap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/type1");
    for f in ["ftxbox.pfb", "ftxbox.tfm"] {
        std::fs::copy(data.join(f), dir.join(f)).unwrap();
    }
    std::fs::write(dir.join("m.tex"), INPUT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("MKTEXPK", "0")
        .args(["-ini", "-interaction=nonstopmode", "m.tex"])
        .output()
        .expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("m.pdf")).unwrap_or_default();
    let fonts = PdfFile::parse(&bytes)
        .ok()
        .map(|pdf| {
            let page = pdf.pages().unwrap()[0];
            pdf.page_fonts(page)
                .values()
                .map(|f| {
                    let name = |k: &str| f.get(k).and_then(Obj::as_name).map(str::to_string);
                    let num = |k: &str| f.get(k).and_then(Obj::as_number).map(str::to_string);
                    (
                        name("Subtype"),
                        name("BaseFont"),
                        num("FirstChar"),
                        num("LastChar"),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    assert_eq!(
        fonts.len(),
        1,
        "{fonts:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (subtype, base, first, last) = &fonts[0];
    assert_eq!(subtype.as_deref(), Some("Type1"));
    assert!(
        base.as_deref().is_some_and(|b| b.ends_with("+FTXBox")),
        "{base:?}"
    );
    assert_eq!(
        (first.as_deref(), last.as_deref()),
        (Some("72"), Some("112"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}
