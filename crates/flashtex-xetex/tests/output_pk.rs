//! A TFM font with no Type 1 program and no map entry (Concrete's ccr6) is
//! drawn from its PK bitmaps as a Type 3 font, as xdvipdfmx draws it
//! (pkfont.c, `src/out/pkfont.rs`); the port drew nothing ("no font map
//! entry"). Needs TeX Live for ccr6.tfm; skipped without. The PK file is
//! `src/out/testdata/ccr6.600pk` (some glyphs of TL2026's mktexpk output),
//! found in the working directory as kpathsea finds PK files there.

use flashtex_pdf::reader::{Obj, PdfFile};
use std::path::PathBuf;
use std::process::Command;

const INPUT: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\pdfpagewidth=612bp \\pdfpageheight=792bp
\\font\\x=ccr6 \\shipout\\hbox{\\x Dae,gx\\char39=[-W}
\\end
";

#[test]
fn a_font_without_an_outline_program_is_drawn_from_its_pk_file() {
    if flashtex_engine::resolver::discover_texlive().is_none() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-pk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/out/testdata");
    std::fs::copy(data.join("ccr6.600pk"), dir.join("ccr6.600pk")).unwrap();
    std::fs::write(dir.join("i.tex"), INPUT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("MKTEXPK", "0")
        .args(["-ini", "-interaction=nonstopmode", "i.tex"])
        .output()
        .expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("i.pdf")).unwrap_or_else(|_| {
        panic!("no PDF:\n{}", String::from_utf8_lossy(&out.stdout));
    });
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let fonts = pdf.page_fonts(pages[0]);
    let f = *fonts.values().next().unwrap();
    assert_eq!(f.get("Subtype").and_then(Obj::as_name), Some("Type3"));
    let nums = |k: &str| -> Vec<String> {
        pdf.resolve(f.get(k).unwrap())
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o.as_number().unwrap().to_string())
            .collect()
    };
    // xdvipdfmx 20260317 (TL2026): /FontMatrix[.020075 0 0 .020075 0 0]
    assert_eq!(
        nums("FontMatrix"),
        ["0.020075", "0", "0", "0.020075", "0", "0"]
    );
    assert_eq!(nums("FontBBox"), ["2", "-13", "59", "36"]);
    assert_eq!(f.get("FirstChar").and_then(Obj::as_number), Some("39"));
    assert_eq!(f.get("LastChar").and_then(Obj::as_number), Some("120"));
    // each glyph procedure as xdvipdfmx writes it (the unit test's file)
    let want = std::fs::read_to_string(data.join("ccr6-type3.txt")).unwrap();
    let want = want.split("Differences").next().unwrap();
    let procs = pdf.resolve(f.get("CharProcs").unwrap()).as_dict().unwrap();
    let mut got = String::new();
    for name in want.lines().filter_map(|l| l.split_once(" /").map(|p| p.1)) {
        let p = pdf.decode_stream(pdf.resolve(&procs[name])).unwrap();
        let code = u8::from_str_radix(&name[1..], 16).unwrap();
        got.push_str(&format!("{code} /{name}\n"));
        match p.windows(3).position(|w| w == b"ID ") {
            Some(k) => {
                let (head, rest) = (&p[..k + 3], &p[k + 3..]);
                let end = rest.len() - b"\nEI\nQ".len();
                got.push_str(&String::from_utf8_lossy(head));
                for b in &rest[..end] {
                    got.push_str(&format!("{b:02x}"));
                }
                got.push_str(&String::from_utf8_lossy(&rest[end..]));
            }
            None => got.push_str(&String::from_utf8_lossy(&p)),
        }
        got.push('\n');
    }
    assert_eq!(procs.len(), 11);
    assert_eq!(got, want);
    let _ = std::fs::remove_dir_all(&dir);
}
