//! Specials that few documents have, and what xdvipdfmx does with them:
//! `x:renderingmode` and the overlays, colours outside 0 to 1, map files,
//! an image's own dictionary entries, a page an included PDF file does not
//! have, `landscape`; and `\XeTeXgenerateactualtext`, and numbers at the end
//! of a range. The expected output is TeX Live 2026's xetex + xdvipdfmx's
//! for the same input.

use flashtex_pdf::reader::{Obj, PdfFile};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `input` (after the braces' category codes) run in a directory with
/// `files` (name, bytes) and the font `lmmono10-regular.otf`.
fn run(tag: &str, input: &str, files: &[(&str, Vec<u8>)]) -> (Dir, Output) {
    let dir = Dir(std::env::temp_dir().join(format!("flashtex-rare-{tag}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let put = |name: &str, data: &[u8]| std::fs::write(dir.0.join(name), data).unwrap();
    put(
        "lmmono10-regular.otf",
        &repo("apps/mac/Fonts/lmmono10-regular.otf"),
    );
    for (name, data) in files {
        put(name, data);
    }
    let input = format!(
        "\\catcode`\\{{=1 \\catcode`\\}}=2\n\\pdfpagewidth=612bp \\pdfpageheight=792bp\n{input}\n\\end\n"
    );
    put("t.tex", input.as_bytes());
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir.0)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env_remove("FLASHTEX_CONFINE_READS")
        .args(["-ini", "-etex", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    (dir, out)
}

fn repo(path: &str) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read(root.join(path)).unwrap()
}

/// The PDF's page contents, white space collapsed.
fn pages(tag: &str, input: &str, files: &[(&str, Vec<u8>)]) -> Vec<String> {
    let (dir, out) = run(tag, input, files);
    let bytes = std::fs::read(dir.0.join("t.pdf")).unwrap_or_default();
    let pdf = PdfFile::parse(&bytes)
        .unwrap_or_else(|_| panic!("no PDF: {}", String::from_utf8_lossy(&out.stderr)));
    let words = |c: Vec<u8>| {
        let c = c.iter().map(|&b| b as char).collect::<String>();
        c.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    pdf.pages()
        .unwrap()
        .into_iter()
        .map(|p| words(pdf.page_content(p).unwrap()))
        .collect()
}

#[test]
fn rendering_modes_overlays_and_out_of_range_colours() {
    let got = pages(
        "x",
        r#"\font\x="[lmmono10-regular.otf]" at 20pt \x
\shipout\hbox{\special{x:renderingmode 1 0.3 w}A\special{x:renderingmode 0}B%
\special{x:renderingmode 9}\special{x:initoverlay one}%
\special{x:clipoverlay one}C\special{x:clipoverlay two}D\special{x:clipoverlay all}E%
\special{pdf:direct 1 0 0 rg}\special{pdf:bxobj @f width 0pt height 9pt}F\special{pdf:exobj}}
\shipout\hbox{\special{color push rgb 255 0 0}A\special{color push gray 1.0000001}B%
\special{color push hsb 0 1 1.5}C\special{color push cmyk 0 1e-1 0 0}D%
\special{color push spot Foo 2}E\special{color rgb 0 0 1}F\special{color gray -0.1}G}"#,
        &[],
    );
    assert_eq!(
        got,
        [
            "q 1 0 0 1 72 720 cm 0 G 0 g 1 Tr 0.3 w \
             BT /F1 19.9253 Tf 0 -20.244 Td[<001b>]TJ ET 0 Tr \
             BT /F1 19.9253 Tf 10.461 -20.244 Td[<0022>]TJ ET Q q \
             BT /F1 19.9253 Tf 20.922 -20.244 Td[<002a>]TJ ET Q q 0 0 m W n \
             BT /F1 19.9253 Tf 31.382 -20.244 Td[<002e>]TJ ET Q q \
             BT /F1 19.9253 Tf 41.843 -20.244 Td[<0031>]TJ ET \
             BT /F1 19.9253 Tf 52.304 -20.244 Td[<0036>]TJ ET Q",
            "q 1 0 0 1 72 720 cm 0 G 0 g 0 G 0 g \
             BT /F1 19.9253 Tf 0 -20.244 Td[<001b>]TJ ET 0 G 0 g \
             BT /F1 19.9253 Tf 10.461 -20.244 Td[<0022>]TJ ET 0 G 0 g \
             BT /F1 19.9253 Tf 20.922 -20.244 Td[<002a>]TJ ET 0 0.1 0 0 K 0 0.1 0 0 k \
             BT /F1 19.9253 Tf 31.382 -20.244 Td[<002e>]TJ ET 0 G 0 g \
             BT /F1 19.9253 Tf 41.843 -20.244 Td[<0031>]TJ ET 0 0 1 RG 0 0 1 rg \
             BT /F1 19.9253 Tf 52.304 -20.244 Td[<0036>]TJ ET 0 G 0 g \
             BT /F1 19.9253 Tf 62.765 -20.244 Td[<003a>]TJ ET Q",
        ]
    );
}

/// The font `foo` and its map file.
fn foo() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (
            "foo.tfm",
            repo("apps/mac/Fonts/texmf/fonts/tfm/public/cm/cmr10.tfm"),
        ),
        (
            "m.map",
            b"% own\nfoo my lmmono10-regular -s .2 % dvipdfm\n".to_vec(),
        ),
        (
            "my.enc",
            format!("/My [ /A /B {}] def\n", "/.notdef ".repeat(254)).into_bytes(),
        ),
    ]
}

/// `\pdfmapfile{+m}` with a line of dvipdfm's format: `foo` is drawn by the
/// OpenType font, slanted. (It was ignored, and there was no PDF.)
#[test]
fn a_map_file_of_the_documents_own() {
    let got = pages(
        "map",
        r"\font\f=foo \shipout\hbox{\special{pdf:mapfile +m}\f\char0\char1}",
        &foo(),
    );
    assert_eq!(
        got,
        ["q 1 0 0 1 72 720 cm 0 G 0 g BT /F0 9.9626 Tf 1 0 .2 1 0 -6.808 Tm[(\\000\\001)]TJ ET Q"]
    );
}

/// The entries after `pdf:image`'s file name (graphics' `interpolate` and
/// `decodearray`) are the image's, which is another image than the same
/// file's without them.
#[test]
fn an_images_own_dictionary_entries() {
    let input = r"\shipout\hbox{%
\special{pdf:image width 9bp height 9bp (p.jpg) <</Decode[1 0 1 0 1 0]/Interpolate true>>}%
\special{pdf:image width 9bp height 9bp (p.jpg)}%
\special{pdf:image width 9bp height 9bp (p.jpg) << /Decode [1 0 1 0 1 0] /Interpolate true >>}}";
    let jpg = repo("crates/flashtex-engine/tests/images/jpg-rgb.jpg");
    let (dir, _) = run("dict", input, &[("p.jpg", jpg)]);
    let pdf = std::fs::read(dir.0.join("t.pdf")).unwrap();
    let count = |s: &str| pdf.windows(s.len()).filter(|w| *w == s.as_bytes()).count();
    assert_eq!(count("/Subtype /Image") + count("/Subtype/Image"), 2);
    assert_eq!(count("/Interpolate true"), 1);
    assert_eq!(count("/Decode ["), 1);
}

/// xdvipdfmx stops at a page the PDF file does not have: no PDF.
#[test]
fn a_page_that_is_not_there() {
    let one = {
        let (dir, _) = run("one", r"\shipout\hbox{\vrule width9ptheight9pt}", &[]);
        std::fs::read(dir.0.join("t.pdf")).unwrap()
    };
    let (dir, out) = run(
        "page",
        r"\shipout\hbox{\special{pdf:image page 9 (one.pdf)}}",
        &[("one.pdf", one)],
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!dir.0.join("t.pdf").exists() || !out.status.success());
    assert!(
        err.contains("Image inclusion failed for") && err.contains("(page=9)"),
        "{err}"
    );
}

/// The first page's sizes are the paper's, and `landscape` turns the first
/// page that has it.
#[test]
fn landscape_and_the_first_pages_width() {
    let input = r"\pdfpagewidth=0pt \pdfpageheight=0pt \def\p{\vrule width1ptheight1pt}
\shipout\hbox{\special{papersize=200bp,300bp}\special{pdf:pagesize width 100bp}\p}
\shipout\hbox{\p}\shipout\hbox{\special{landscape}\p}\shipout\hbox{\special{landscape}\p}";
    let (dir, _) = run("paper", input, &[]);
    let pdf = PdfFile::parse(&std::fs::read(dir.0.join("t.pdf")).unwrap()).unwrap();
    let side = |o: &Obj| o.as_number().unwrap().parse::<f64>().unwrap();
    let boxes: Vec<_> = (pdf.pages().unwrap().into_iter())
        .map(|p| pdf.get(p, "MediaBox").and_then(Obj::as_array).unwrap())
        .map(|b| [side(&b[2]), side(&b[3])])
        .collect();
    let (tall, wide) = ([100.0, 300.0], [300.0, 100.0]);
    assert_eq!(boxes, [tall, tall, wide, tall]);
}

/// `\XeTeXglyphbounds` takes the glyph number's low 16 bits.
#[test]
fn glyph_numbers_past_16_bits() {
    let input = r#"\font\x="[lmmono10-regular.otf]" at 20pt \x
\immediate\write16{<\the\XeTeXglyphbounds1 65572 >}
\immediate\write16{<\the\XeTeXglyphbounds1 36 >}"#;
    let (_dir, out) = run("glyph", input, &[]);
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    let got: Vec<&str> = out.lines().filter(|l| l.starts_with('<')).collect();
    assert_eq!(got, ["<1.16pt>", "<1.16pt>"], "{out}");
}

/// `\XeTeXgenerateactualtext`: each word's characters round its glyphs.
#[test]
fn actual_text() {
    let input = r#"\font\x="[lmmono10-regular.otf]" at 20pt \XeTeXgenerateactualtext=1
\shipout\hbox{\x A(\special{color push rgb 1 0 0}\char"3B1\special{color pop}}"#;
    assert_eq!(
        pages("actual", input, &[]),
        ["q 1 0 0 1 72 720 cm 0 G 0 g \
          /Span << /ActualText (A\\() >> BDC \
          BT /F1 19.9253 Tf 0 -20.244 Td[<001b0055>]TJ ET EMC 1 0 0 RG 1 0 0 rg \
          /Span << /ActualText (\u{fe}\u{ff}\\003\u{b1}) >> BDC \
          BT /F1 19.9253 Tf 20.922 -20.244 Td[<0000>]TJ ET EMC 0 G 0 g Q"]
    );
}

/// The character U+FFFF is the first number that is no character's to
/// `print` and is no string's either: it prints nothing. (It crashed.)
#[test]
fn the_character_ffff_is_missing() {
    let input = r#"\font\x="[lmmono10-regular.otf]" \tracinglostchars=1
\x\setbox0\hbox{\char"FFFF }"#;
    let (dir, out) = run("ffff", input, &[]);
    let log = std::fs::read(dir.0.join("t.log")).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let want = "Missing character: There is no  (U+FFFF) in font [lmmono10-regular.otf]!";
    assert!(log.contains(want), "{log}");
    assert_eq!(out.status.code(), Some(0), "{log}");
}

/// A `\mag` set after the first page is an error at the end of the run, and
/// changes no page.
#[test]
fn a_late_mag_changes_no_page() {
    let input = r#"\font\x="[lmmono10-regular.otf]" at 10pt
\shipout\hbox{\x a}\mag=2000 \shipout\hbox{\x a}"#;
    let page = "q 1 0 0 1 72 720 cm 0 G 0 g BT /F1 9.9626 Tf 0 -10.122 Td[<001c>]TJ ET Q";
    assert_eq!(pages("mag", input, &[]), [page, page]);
}

/// A MetaPost picture with text: one form, drawn with the document's fonts
/// and placed twice. (There was no picture at all.) The clip of an empty
/// picture hides nothing after it.
#[test]
fn a_metapost_picture_with_labels() {
    let mps = br"%!PS
%%BoundingBox: -1 -1 51 40
%%Creator: MetaPost
%%EndProlog
gsave newpath 0 0 moveto 9 0 lineto 9 9 lineto closepath clip
grestore
newpath 0 0 moveto 50 0 lineto stroke
13.5 33 moveto
(\000\001) foo 9.96265 fshow
gsave [0 1 -1 0 40 10] concat 0 0 moveto 1 0 0 setrgbcolor (\001) foo 4.98132 fshow grestore
showpage
";
    let mut files = foo();
    files.push(("fig.mps", mps.to_vec()));
    let input = r"\shipout\hbox{\special{pdf:mapfile +m}\special{pdf:image (fig.mps)}\special{pdf:image width 26bp (fig.mps)}}";
    let (dir, out) = run("mps", input, &files);
    let err = String::from_utf8_lossy(&out.stderr);
    let bytes = std::fs::read(dir.0.join("t.pdf")).expect(&err);
    let pdf = PdfFile::parse(&bytes).unwrap();
    let page = pdf.pages().unwrap()[0];
    let content = String::from_utf8(pdf.page_content(page).unwrap()).unwrap();
    assert_eq!(
        content.split_whitespace().collect::<Vec<_>>().join(" "),
        "q 1 0 0 1 72 720 cm 0 G 0 g 0 G 0 g q /Fm0 Do Q q .5 0 0 .5 0 0 cm /Fm0 Do Q Q"
    );
    let dict = |o: &Obj, k: &str| pdf.get(o.as_dict().unwrap(), k).unwrap().clone();
    let forms = dict(pdf.page_attr(page, "Resources").unwrap(), "XObject");
    let form = dict(&forms, "Fm0");
    let form = String::from_utf8(pdf.decode_stream(&form).unwrap()).unwrap();
    // TeX Live's: at 9.9626, `1 0 .2 1 13.5 33 Tm[(\000\001)]TJ`, and in the
    // space `0 1 -1 0 40 10 cm`, red, at 4.9813, `1 0 .2 1 0 0 Tm`; the size
    // is in the matrix here
    let words: Vec<&str> = form.split_whitespace().collect();
    let at = |p: &[&str]| words.windows(p.len()).position(|w| w == p);
    let label = at(&["9.96264", "0", "1.992528", "9.96264", "13.49999", "33"]);
    let red = at(&["1", "0", "0", "rg"]);
    let turned = at(&["0", "4.981305", "-4.981305", "0.996261", "39.99999", "10"]);
    assert!(label.is_some() && label < red && red < turned, "{form}");
    assert!(!words.contains(&"W"), "{form}");
}

/// A TFM font is asked for the low 16 bits of a character: "10000 is its
/// character 0. (It was missing.)
#[test]
fn a_character_past_16_bits_in_a_tfm_font() {
    let input = r#"\font\f=foo \tracinglostchars=1 \showboxdepth=9 \showboxbreadth=9
\f\setbox0\hbox{\char"10000 }\showbox0 "#;
    let (dir, _) = run("low", input, &foo());
    let log = std::fs::read(dir.0.join("t.log")).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    assert!(log.contains("\\hbox(6.83331+0.0)x6.25002"), "{log}");
    assert!(!log.contains("Missing character"), "{log}");
}

/// A virtual font whose own font has a TFM file and nothing to draw with is
/// an error, as xdvipdfmx's. (The text was left out without a word.)
#[test]
fn a_virtual_font_without_its_font() {
    let tfm = repo("apps/mac/Fonts/texmf/fonts/tfm/public/cm/cmr10.tfm");
    let size = [0u8, 0xA0, 0, 0]; // 10pt
    let mut vf: Vec<u8> = vec![247, 202, 0, 0, 0, 0, 0];
    vf.extend(size);
    vf.extend([243, 0, 0, 0, 0, 0, 0, 0x10, 0, 0]);
    vf.extend(size);
    vf.extend([0, 7]);
    vf.extend(b"nothing");
    vf.extend([1, 65, 0, 0, 0, 65]); // character A: its A
    vf.extend([248; 4]);
    let files = [
        ("virt.tfm", tfm.clone()),
        ("nothing.tfm", tfm),
        ("virt.vf", vf),
    ];
    let input = r"\font\f=virt \shipout\hbox{\f A}";
    let (_dir, out) = run("vf", input, &files);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("Cannot proceed without .vf or \"physical\" font for PDF output..."),
        "{err}"
    );
}
