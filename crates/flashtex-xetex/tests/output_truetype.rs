//! TFM fonts whose map entry names a TrueType file are written as
//! xdvipdfmx writes them (truetype.c, `src/out/ttsimple.rs`): a simple
//! `/TrueType` font whose `FontFile2` is the font cut down to the glyphs
//! used, renumbered, with a new `cmap`. The port drew nothing ("not a
//! Type 1 font"). The expected values are TL2026 xetex + xdvipdfmx
//! 20260317's output for this document and map (the program's bytes are
//! compared through their SHA-256). Needs TeX Live for the fonts (Cuprum,
//! Clear Sans, Arvo); skipped without.

use flashtex_display_list::sha256::{hex, sha256};
use flashtex_pdf::reader::{Obj, PdfFile};
use std::process::Command;

/// A `pdftex.map` in the working directory replaces TeX Live's (kpathsea
/// finds map files in `.` first): a font with the TrueType's own Mac Roman
/// `cmap` (no `.enc`), slanted and extended ones, and `.enc` files whose
/// names need the font's `post` table, its Unicode `cmap` and the glyph
/// list.
const MAP: &str = "cprbn8t CuprumBold <Cuprum-Bold.ttf
cprmit8t CuprumItalique \" .3 SlantFont \" <Cuprum-Italic.ttf <T1-WGL4.enc
cprmn8t Cuprum \" 1.2 ExtendFont \" <Cuprum-Regular.ttf <T1-WGL4.enc
ClearSans-tlf-t1--base ClearSans \" AutoEnc_zxbkm4wuxvt6uis5gmkze5ljkg ReEncodeFont \" <[clr_zxbkm4.enc <ClearSans-Regular.ttf
Arvo-Italic-tlf-t1--base Arvo-Italic \" AutoEnc_fibviio3je342h7bb2fary5avc ReEncodeFont \" <[a_fibvii.enc <Arvo-Italic.ttf
";

const INPUT: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\pdfpagewidth=612bp \\pdfpageheight=792bp
\\font\\a=cprbn8t \\font\\e=cprmn8t \\font\\b=cprmit8t \\font\\c=ClearSans-tlf-t1--base \\font\\d=Arvo-Italic-tlf-t1--base
\\shipout\\hbox{\\e Ext \\a Cuprum Bold \\char\"C4\\char\"E9\\char\"FF \\b Slanted \\char\"C5\\char\"1C\\char\"1B \\c ClearSans \\char\"C5\\char\"E5 fi ffl \\char\"1C \\char\"1D \\d \\char\"1C\\char\"1D Italic \\char\"1F}
\\end
";

/// Per font: `BaseFont` after the tag, `FirstChar`, `LastChar`, the
/// non-zero `Widths` (code:width), `/Encoding`, the `FontFile2` program's
/// length and SHA-256 (first 16 digits), the ToUnicode CMap's SHA-256, and
/// the descriptor's `Flags`, `StemV` and `ItalicAngle`.
type Want = (
    &'static str,
    i64,
    i64,
    &'static str,
    Option<&'static str>,
    usize,
    &'static str,
    Option<&'static str>,
    [&'static str; 3],
);

const WANT: [Want; 5] = [
    (
        "Cuprum-Regular",
        69,
        120,
        "69:450 116:345 120:400",
        None,
        3993,
        "839c3b17178429aa",
        Some("4b23ea9b2f924e18"),
        ["6", "87", "0"],
    ),
    (
        "Cuprum-Bold",
        66,
        255,
        "66:530 67:455 100:495 108:260 109:740 111:480 112:490 114:360 117:505 196:340 233:475 255:305",
        Some("MacRomanEncoding"),
        5563,
        "2d79224cfe27b0f1",
        None,
        ["262150", "165", "0"],
    ),
    (
        "Cuprum-Italic",
        83,
        197,
        "83:445 97:465 100:470 101:430 108:230 110:475 116:345 197:510",
        None,
        4941,
        "c8465fcedbc5af87",
        Some("4b23ea9b2f924e18"),
        ["70", "87", "-12"],
    ),
    (
        "ClearSans",
        28,
        229,
        "28:558 29:566 67:645 83:599 97:537 101:528 102:309 105:250 108:258 110:568 114:396 115:484 197:629 229:537",
        None,
        10526,
        "676415a864c707d4",
        Some("cb8208f76d67b0bb"),
        ["6", "87", "0"],
    ),
    (
        "Arvo-Italic",
        73,
        116,
        "73:431 97:644 99:554 105:354 108:319 116:380",
        None,
        6978,
        "4f0ca04ec5f00f74",
        Some("23d7102342f7d470"),
        ["70", "87", "0"],
    ),
];

#[test]
fn a_map_entry_naming_a_truetype_file_is_a_truetype_font() {
    if flashtex_engine::resolver::discover_texlive().is_none() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-ttf-{}", std::process::id()));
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
    let stream_sha = |o: &Obj| {
        let data = pdf.decode_stream(pdf.resolve(o)).unwrap();
        (data.len(), hex(&sha256(&data))[..16].to_string())
    };
    let mut got = Vec::new();
    for f in fonts.values() {
        let base = f.get("BaseFont").and_then(Obj::as_name).unwrap();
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
        assert!(
            fd.get("Style").is_none(),
            "{base}: a simple font has no /Style"
        );
        got.push((
            f.get("Subtype").and_then(Obj::as_name).unwrap().to_string(),
            base.split_once('+').unwrap().1.to_string(),
            first,
            num(f.get("LastChar")).parse::<i64>().unwrap(),
            widths.join(" "),
            f.get("Encoding").and_then(Obj::as_name).map(str::to_string),
            stream_sha(fd.get("FontFile2").unwrap()),
            f.get("ToUnicode").map(|t| stream_sha(t).1),
            ["Flags", "StemV", "ItalicAngle"].map(|k| num(fd.get(k))),
        ));
    }
    got.sort_by_key(|g| WANT.iter().position(|w| w.0 == g.1));
    let want: Vec<_> = WANT
        .iter()
        .map(|w| {
            (
                "TrueType".to_string(),
                w.0.to_string(),
                w.1,
                w.2,
                w.3.to_string(),
                w.4.map(str::to_string),
                (w.5, w.6.to_string()),
                w.7.map(str::to_string),
                w.8.map(str::to_string),
            )
        })
        .collect();
    assert_eq!(got, want);
    let _ = std::fs::remove_dir_all(&dir);
}
