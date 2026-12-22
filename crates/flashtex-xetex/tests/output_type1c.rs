//! TFM fonts whose map entry names an OpenType (CFF) file are written as
//! xdvipdfmx writes them (type1c.c, `src/out/type1c.rs`): a simple Type 1
//! font whose `FontFile3` is a `Type1C` program, the CFF cut down to the
//! glyphs used with its subroutines expanded. The port drew nothing. These
//! are TeX Live's only such fonts that ship (GFS Bodoni and GFS Didot, the
//! `md-gr*` map entries); the expected values are TL2026 xetex + xdvipdfmx
//! 20260317's output for this document and map, the programs compared
//! through their SHA-256 with the subset tag (which is in the CFF's Name
//! INDEX) masked. Needs TeX Live; skipped without.

use flashtex_display_list::sha256::{hex, sha256};
use flashtex_pdf::reader::{Obj, PdfFile};
use std::process::Command;

/// TeX Live's lines for these fonts, with ExtendFont and SlantFont added
/// (a `pdftex.map` in the working directory replaces TeX Live's).
const MAP: &str = "md-grbr7m GFSBodoni-Regular \" 1.15 ExtendFont \" <[a_py5znv.enc <<GFSBodoni.otf
md-grbri7m GFSBodoni-Italic \" .2 SlantFont \" <[a_2rwgaw.enc <<GFSBodoniIt.otf
md-grdr7m GFSDidot-Regular \" AutoEnc_45o73xtpuiy7upxsdrc7cwlagg ReEncodeFont \" <[a_45o73x.enc <<GFSDidot.otf
md-grdb7m GFSDidot-Bold <[a_py5znv.enc <<GFSDidotBold.otf
";

/// Every code of two of the fonts, so that whole charstring sets (with
/// their subroutine calls) are copied.
const INPUT: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\pdfpagewidth=612bp \\pdfpageheight=792bp
\\font\\a=md-grbr7m \\font\\b=md-grbri7m \\font\\c=md-grdr7m \\font\\d=md-grdb7m at 14pt
\\count1=0 \\def\\all{\\ifnum\\count1<256 \\char\\count1 \\advance\\count1 1 \\expandafter\\all\\fi}
\\shipout\\hbox{\\a abgdez ABGD 0123 ,.;: \\b abgdez ABG 99 \\c \\all \\d abgd ABGD \\count1=0 \\all}
\\end
";

/// Per font: the name after the tag, `FirstChar`, `LastChar`, the
/// `FontFile3` program's length and SHA-256 (tag masked; first 16 hex
/// digits), the ToUnicode CMap's SHA-256, the SHA-256 of the non-zero
/// `Widths` as `code:width` joined by spaces, of the `/Differences` (or the
/// encoding's name), and the descriptor's `StemV`, `Flags`, `ItalicAngle`
/// and the `/CharSet` string's length.
#[allow(clippy::type_complexity)]
const WANT: [(
    &str,
    i64,
    i64,
    usize,
    &str,
    &str,
    &str,
    &str,
    [&str; 3],
    usize,
); 4] = [
    (
        "GFSBodoni-Regular",
        48,
        122,
        2221,
        "dfa82185a364641f",
        "35eeecd7c4fa5978",
        "b8812eeedc23dedf",
        "ad3cff136bb98991",
        ["91", "6", "0"],
        84,
    ),
    (
        "GFSBodoni-Italic",
        65,
        122,
        1681,
        "d15100e29f0efd57",
        "9aef9b94a8475fbd",
        "542b3f78a3647287",
        "90861f48e3aea48a",
        ["93", "70", "-12"],
        18,
    ),
    (
        "GFSDidot-Regular",
        0,
        123,
        14526,
        "78203c2737810930",
        "b1a6607709ae1530",
        "73ec1f6453142e28",
        "a69e1f60650e61c6",
        ["87", "6", "0"],
        495,
    ),
    (
        "GFSDidot-Bold",
        0,
        123,
        13415,
        "08fb096e38b28fcb",
        "35eeecd7c4fa5978",
        "439b07edb3be4d92",
        "ad3cff136bb98991",
        ["165", "262150", "0"],
        365,
    ),
];

fn sha16(b: &[u8]) -> String {
    hex(&sha256(b))[..16].to_string()
}

#[test]
fn a_map_entry_naming_an_opentype_file_is_a_type1c_font() {
    if flashtex_engine::resolver::discover_texlive().is_none() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-otf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pdftex.map"), MAP).unwrap();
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
    let mut got = Vec::new();
    for f in fonts.values() {
        assert_eq!(f.get("Subtype").and_then(Obj::as_name), Some("Type1"));
        let base = f.get("BaseFont").and_then(Obj::as_name).unwrap();
        let (tag, name) = base.split_once('+').unwrap();
        let num = |o: Option<&Obj>| pdf.resolve(o.unwrap()).as_number().unwrap().to_string();
        let first: i64 = num(f.get("FirstChar")).parse().unwrap();
        let widths: Vec<String> = pdf
            .resolve(f.get("Widths").unwrap())
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, w)| w.as_number() != Some("0"))
            .map(|(i, w)| format!("{}:{}", first + i as i64, w.as_number().unwrap()))
            .collect();
        let fd = pdf
            .resolve(f.get("FontDescriptor").unwrap())
            .as_dict()
            .unwrap();
        let ff = pdf.resolve(fd.get("FontFile3").unwrap());
        assert_eq!(
            ff.as_dict()
                .and_then(|d| d.get("Subtype"))
                .and_then(Obj::as_name),
            Some("Type1C")
        );
        let mut program = pdf.decode_stream(ff).unwrap();
        let k = program
            .windows(6)
            .position(|w| w == tag.as_bytes())
            .expect("the tag in the Name INDEX");
        program[k..k + 6].copy_from_slice(b"TAGTAG");
        let tu = pdf
            .decode_stream(pdf.resolve(f.get("ToUnicode").unwrap()))
            .unwrap();
        let enc = pdf.resolve(f.get("Encoding").unwrap());
        let enc = match enc.as_name() {
            Some(n) => format!("/{n}"),
            None => {
                let d = enc.as_dict().unwrap();
                assert_eq!(
                    d.get("BaseEncoding").and_then(Obj::as_name),
                    Some("WinAnsiEncoding")
                );
                pdf.resolve(d.get("Differences").unwrap())
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|o| match o.as_name() {
                        Some(n) => format!("/{n}"),
                        None => o.as_number().unwrap().to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        };
        let charset = match pdf.resolve(fd.get("CharSet").unwrap()) {
            Obj::String(s) => s.len(),
            o => panic!("CharSet {o:?}"),
        };
        got.push((
            name.to_string(),
            first,
            num(f.get("LastChar")).parse::<i64>().unwrap(),
            program.len(),
            sha16(&program),
            sha16(&tu),
            sha16(widths.join(" ").as_bytes()),
            sha16(enc.as_bytes()),
            ["StemV", "Flags", "ItalicAngle"].map(|k| num(fd.get(k))),
            charset,
        ));
    }
    got.sort_by_key(|g| WANT.iter().position(|w| w.0 == g.0));
    let want: Vec<_> = WANT
        .iter()
        .map(|w| {
            (
                w.0.to_string(),
                w.1,
                w.2,
                w.3,
                w.4.to_string(),
                w.5.to_string(),
                w.6.to_string(),
                w.7.to_string(),
                w.8.map(str::to_string),
                w.9,
            )
        })
        .collect();
    assert_eq!(got, want);
    let _ = std::fs::remove_dir_all(&dir);
}
