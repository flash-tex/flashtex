//! Fonts XeTeX loads as native fonts that are not ordinary Unicode
//! OpenType fonts. Every expected value is what TeX Live 2026's xetex and
//! xdvipdfmx write for the same input. Needs TeX Live for the fonts;
//! skipped without.

use flashtex_pdf::reader::{Obj, PdfFile};
use std::process::Command;

/// `body` compiled without a format, beside a copy of TeX Live's
/// `marvosym.ttf` named `é.ttf`: the log's bytes, the PDF's `/BaseFont`s
/// without their tags, and the page's content stream.
fn compile(name: &str, body: &str) -> Option<(Vec<u8>, String, String)> {
    let Some(tl) = flashtex_engine::resolver::discover_texlive() else {
        eprintln!("skipped: no TeX Live");
        return None;
    };
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-nf-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let kpse = Command::new(tl.bin.join("kpsewhich"))
        .arg("marvosym.ttf")
        .output()
        .unwrap();
    let marvosym = String::from_utf8(kpse.stdout).unwrap();
    std::fs::copy(marvosym.trim(), dir.join("é.ttf")).expect("marvosym.ttf");
    let page = "\\catcode`\\{=1 \\catcode`\\}=2 \\pdfpagewidth=612bp \\pdfpageheight=792bp\n";
    std::fs::write(dir.join("i.tex"), format!("{page}{body}\n\\end\n")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("MKTEXTFM", "0")
        .args(["-ini", "-etex", "-interaction=nonstopmode", "i.tex"])
        .output()
        .expect("run flashtex-xetex");
    let log = std::fs::read(dir.join("i.log"))
        .unwrap_or_else(|_| panic!("no log:\n{}", String::from_utf8_lossy(&out.stderr)));
    let bytes = std::fs::read(dir.join("i.pdf")).expect("the PDF");
    let pdf = PdfFile::parse(&bytes).unwrap();
    let page = pdf.pages().unwrap()[0];
    let mut fonts: Vec<String> = pdf
        .page_fonts(page)
        .values()
        .map(|f| {
            f.get("BaseFont")
                .and_then(Obj::as_name)
                .unwrap()
                .to_string()
        })
        .map(|n| n.split_once('+').map_or(n.clone(), |(_, n)| n.to_string()))
        .collect();
    fonts.sort();
    let content = String::from_utf8_lossy(&pdf.page_content(page).unwrap()).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    Some((log, fonts.join(" "), content))
}

/// A font whose only `cmap` is a symbol one (Wingdings, Marvosym) was
/// refused, and its text missing from the PDF and the preview.
#[test]
fn a_symbol_fonts_glyphs_are_drawn() {
    let Some((_, fonts, content)) = compile(
        "symbol",
        "\\font\\a=\"[marvosym.ttf]\" \\shipout\\hbox{\\a \\XeTeXglyph20 \\XeTeXglyph 5}",
    ) else {
        return;
    };
    assert_eq!(fonts, "MarVoSym");
    assert!(content.contains("[<00140005>]TJ"), "{content}");
}

/// A font's PDF name is its PostScript name as the font has it: `_` and a
/// leading `.` were left out.
#[test]
fn a_native_fonts_pdf_name_keeps_its_punctuation() {
    let Some((_, fonts, _)) = compile(
        "names",
        "\\font\\a=\"[nkd04_playing_cards_index.ttf]\" \\shipout\\hbox{\\a A2}",
    ) else {
        return;
    };
    assert_eq!(fonts, "NKD04_Playing_Cards_Index");
}

/// XeTeX prints a file name's bytes as C's signed `char`s: one above 127
/// as `^^` and the byte 64 above it (`é` is C3 A9).
#[test]
fn a_file_names_bytes_print_as_xetex_prints_them() {
    let Some((log, ..)) = compile(
        "log",
        "\\XeTeXtracingfonts=1 \\font\\a=\"[é.ttf]\" \\shipout\\hbox{\\a \\XeTeXglyph 5}",
    ) else {
        return;
    };
    let want = b"\n -> ./^^\x03^^\xE9.ttf\n";
    assert!(
        log.windows(want.len()).any(|w| w == want),
        "{}",
        String::from_utf8_lossy(&log)
    );
}

/// Core Text gives XeTeX no font for the names of the system's own faces
/// (their PostScript names start with a dot), so `System Font` is not
/// loadable. AquaKana's PostScript name has no dot: it is found by that
/// name, though not by its full name `.Aqua Kana`.
#[cfg(target_os = "macos")]
#[test]
fn the_systems_own_faces_are_not_found_by_name() {
    let Some((log, ..)) = compile(
        "hidden",
        "\\font\\a=\".Aqua Kana\" \\font\\b=\"System Font\" \\font\\c=\"AquaKana\"
\\immediate\\write16{\\ifx\\a\\nullfont A\\fi\\ifx\\b\\nullfont B\\fi\\ifx\\c\\nullfont C\\fi.}
\\shipout\\hbox{}",
    ) else {
        return;
    };
    let log = String::from_utf8_lossy(&log);
    assert!(log.contains("\nAB.\n"), "{log}");
}

/// A Type 1 font named as a native font: its text was missing from the PDF
/// and the preview, and its kerns, which are in its AFM file, from the
/// paragraph.
#[test]
fn a_type1_font_is_a_native_font_with_its_afms_kerns() {
    let Some((log, fonts, content)) = compile(
        "type1",
        "\\font\\a=\"[cmr10.pfb]\" \\setbox0=\\hbox{\\a AVAWA. To}
\\immediate\\write16{ex \\the\\fontdimen5\\a, wd \\the\\wd0}
\\shipout\\box0",
    ) else {
        return;
    };
    let log = String::from_utf8_lossy(&log);
    assert!(log.contains("\nex 4.31pt, wd 53.32pt\n"), "{log}");
    assert_eq!(fonts, "CMR10-Identity-H");
    let want = "[<0043>111<0058>111<0043>111<0059>111<00430030>-332<0056>82<0071>]TJ";
    assert!(content.contains(want), "{content}");
}

/// A font without Core Text features (AppleGothic, AppleMyungjo) loaded
/// with any option ended the process.
#[cfg(target_os = "macos")]
#[test]
fn a_core_text_font_without_features_takes_options() {
    let Some((_, fonts, _)) = compile(
        "nofeatures",
        "\\font\\a=\"AppleMyungjo:script=hang\" \\shipout\\hbox{\\a \\char\"D55C}",
    ) else {
        return;
    };
    assert_eq!(fonts, "AppleMyungjo");
}
