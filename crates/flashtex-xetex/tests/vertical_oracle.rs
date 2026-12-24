//! Vertical writing (`:vertical` native fonts, #2349) as xdvipdfmx writes
//! it: `/Identity-V` Type 0 fonts, a CFF font's two writing modes on one
//! CIDFont, `/DW2` and `/W2`, and text turned by its matrix
//! (`TEXT_WMODE_VH`, `src/out/pdfdev.rs`), in whole plain INITEX
//! documents.
//!
//! The test compares each page's content stream byte for byte, and each
//! Type 0 font: its `BaseFont` (less the subset tag), `Encoding`, CIDFont
//! (less its `FontDescriptor`, with which fonts share it) and ToUnicode
//! CMap. The document names its two fonts by the paths `kpsewhich` gives
//! (so both engines read the same files). The reference is TeX Live's own
//! `xetex` (which runs xdvipdfmx) when `FLASHTEX_XETEX_ORACLE` names one;
//! else the [`TEXLIVE`] summary pinned below (TeX Live 2026's `xetex`,
//! x86_64-linux), but only when the two font files have the SHA-256 it
//! was measured with. Needs TeX Live (its fonts); skipped without.
//!
//! [`cjk_fonts_against_the_oracle`] also compiles a document in IPA Gothic
//! (`/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf`, a TrueType font
//! with `vmtx`) and checks it against the oracle; it is skipped without
//! the oracle or the font.

use flashtex_pdf::reader::{render, Obj, PdfFile};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The document, `LM` and `DJ` standing for the two fonts' paths.
const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\font\lv="[LM]:vertical" at 10pt
\font\lh="[LM]" at 10pt
\font\lvx="[LM]:vertical;extend=1.2;slant=0.1" at 12pt
\font\dv="[DJ]:vertical" at 10pt
\font\dvb="[DJ]:vertical;embolden=2;color=AA0000" at 10pt
\font\dvs="[DJ]:vertical;slant=-0.2;extend=0.9" at 9pt
\def\l#1{\hbox{#1}}
\shipout\vbox{%
\l{\lv Vertical AVAT To Wa, 0123. \lh horizontal \lv again}
\l{\lvx extended slanted \dv DejaVu vertical \dvb bold red \dvs slanted}
\l{\dv kern\kern3pt ed\hskip 0pt plus 1fil \special{color push rgb 0 0 1}\lv blue\special{color pop}}
\l{\special{pdf:btrans rotate -90}\lv turned\special{pdf:etrans}\dv \XeTeXglyph 40 \XeTeXglyph 50 }
\l{\special{pdf:bann <</Type/Annot/Subtype/Link/Border[0 0 1]/A<</S/URI/URI(http://x)>>>>}\lv linked\special{pdf:eann}}
}
\shipout\hbox{\dv second page \lh mixed \lv in}
\end
"#;

/// The font files [`TEXLIVE`] was measured with (TeX Live 2026's Latin
/// Modern, Debian's `fonts-dejavu-core` 2.37, which its `kpsewhich`
/// finds).
const FONTS: &[(&str, &str)] = &[
    (
        "lmroman10-regular.otf",
        "1aa18cfefa58132c52ce5de70db1fd1154201c19cd2b2cdaffba4906a33e6852",
    ),
    (
        "DejaVuSans.ttf",
        "ae7b7855e115a5966d8b1b3f80f254ccc117ec86f9965e202ee2940453837280",
    ),
];

/// [`summary`] of TeX Live 2026's `xetex` on [`INPUT`] (x86_64-linux).
const TEXLIVE: &[&str] = &[
    "page 0:  q 1 0 0 1 72 769.89 cm 0 G 0 g BT /F1 9.9626 Tf 0 1 -1 0 0 -11.228 Tm[<006f>250<0032>556<0060>608<0069>611<0042>722<002b>556<001c>500<0048>1722<001b>250<006f>250<001b>250<0068>1278<0068>278<0051>1500<0071>-27<001c>499<002d>1722<0079>500<0052>500<006b>500<006a>500<0058>]TJ /F2 9.9626 Tf 1 0 0 1 268.991 -11.228 Tm[<003f00510060004200780051004d>27<0069001c0048>]TJ /F1 9.9626 Tf 0 1 -1 0 315.796 -11.228 Tm[<001c>500<003b>500<001c>500<0042>722<004d>]TJ /F1 11.9552 Tf .10001 1 -1.2 0 0 -27.591 Tm[<0032>556<0074>472<0069>611<0032>556<004d>444<002f>444<0032>556<002f>1444<0062>606<0048>722<001c>500<004d>444<0069>611<0032>556<002f>]TJ /F5 9.9626 Tf 0 1 -1 0 243.885 -27.591 Tm[<0027>229<0048>385<004d>722<0044>388<0039>316<0058>1366<0059>408<0048>385<0055>589<0057>608<004c>722<0046>450<0044>387<004f>]TJ ET 0.667 0 0 RG 0.667 0 0 rg q /Xtx_Gs_00000004 gs  BT 0 1 -1 0 0 0 Tm /F7 9.9626 Tf 2 Tr 0.199997 w -27.591 -403.288 Td[<0045>365<0052>388<004f>722<0047>]TJ 0 Tr ET Q 0 G 0 g 0.667 0 0 RG 0.667 0 0 rg q /Xtx_Gs_00000004 gs  BT /F7 9.9626 Tf 2 Tr 0.199997 w 0 1 -1 0 453.101 -27.591 Tm[<0055>588<0048>385<0047>]TJ 0 Tr ET Q 0 G 0 g BT /F9 8.9664 Tf -.19998 1 -.89999 0 492.951 -27.591 Tm[<0056>479<004f>722<0044>387<0051>366<0057>608<0048>385<0047>]TJ /F5 9.9626 Tf 0 1 -1 0 0 -42.285 Tm[<004e>420<0048>385<0055>589<0051>666<0048>385<0047>]TJ ET 0 0 1 RG 0 0 1 rg BT 0 1 -1 0 0 0 Tm /F1 9.9626 Tf -42.285 -62.765 Td[<0023>443<0048>722<006d>444<0032>]TJ ET 0 G 0 g q 0 -1 1 0 56.402 -56.402 cm BT /F1 9.9626 Tf 0 1 -1 0 0 -56.402 Tm[<0069>611<006d>444<0060>608<004d>444<0032>556<002f>]TJ ET Q 0 G 0 g BT /F5 9.9626 Tf 0 1 -1 0 59.776 -56.402 Tm[<00280032>]TJ ET BT 0 1 -1 0 0 0 Tm /F1 9.9626 Tf -70.519 0 Td[<0048>722<0042>722<004d>444<0046>472<0032>556<002f>]TJ ET Q\n",
    "page 0 /F1: /TAG+LMRoman10-Regular-Identity-V /Identity-V cidfont 0: /BaseFont /TAG+LMRoman10-Regular /CIDSystemInfo <</Ordering (Identity) /Registry (Adobe) /Supplement 0>> /DW 280 /Subtype /CIDFontType0 /Type /Font /W [27 [750 500] 35 [556] 43 [444] 45 [278] 47 [556] 50 [444] 59 [500] 63 [556] 66 [278] 70 [528] 72 [278] 75 [833] 77 [556] 81 [500 500] 88 [278] 96 [392] 98 [394] 104 [722 389 500 500] 109 [556] 111 [750] 113 [1028] 116 [528] 120 [444 500]]",
    "page 0 /F1 ToUnicode: /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /TAG+LMRoman10-Regular-UTF16 def\n/CMapType 2 def\n/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n29 beginbfchar\n<001B> <0041>\n<001C> <0061>\n<0023> <0062>\n<002B> <0063>\n<002D> <002C>\n<002F> <0064>\n<0032> <0065>\n<003B> <0067>\n<003F> <0068>\n<0042> <0069>\n<0046> <006B>\n<0048> <006C>\n<004B> <006D>\n<004D> <006E>\n<0051> <006F>\n<0052> <0031>\n<0058> <002E>\n<0060> <0072>\n<0062> <0073>\n<0068> <0054>\n<0069> <0074>\n<006A> <0033>\n<006B> <0032>\n<006D> <0075>\n<006F> <0056>\n<0071> <0057>\n<0074> <0078>\n<0078> <007A>\n<0079> <0030>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    "page 0 /F2: /TAG+LMRoman10-Regular-Identity-H /Identity-H cidfont 0: /BaseFont /TAG+LMRoman10-Regular /CIDSystemInfo <</Ordering (Identity) /Registry (Adobe) /Supplement 0>> /DW 280 /Subtype /CIDFontType0 /Type /Font /W [27 [750 500] 35 [556] 43 [444] 45 [278] 47 [556] 50 [444] 59 [500] 63 [556] 66 [278] 70 [528] 72 [278] 75 [833] 77 [556] 81 [500 500] 88 [278] 96 [392] 98 [394] 104 [722 389 500 500] 109 [556] 111 [750] 113 [1028] 116 [528] 120 [444 500]]",
    "page 0 /F2 ToUnicode: /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /TAG+LMRoman10-Regular-UTF16 def\n/CMapType 2 def\n/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n29 beginbfchar\n<001B> <0041>\n<001C> <0061>\n<0023> <0062>\n<002B> <0063>\n<002D> <002C>\n<002F> <0064>\n<0032> <0065>\n<003B> <0067>\n<003F> <0068>\n<0042> <0069>\n<0046> <006B>\n<0048> <006C>\n<004B> <006D>\n<004D> <006E>\n<0051> <006F>\n<0052> <0031>\n<0058> <002E>\n<0060> <0072>\n<0062> <0073>\n<0068> <0054>\n<0069> <0074>\n<006A> <0033>\n<006B> <0032>\n<006D> <0075>\n<006F> <0056>\n<0071> <0057>\n<0074> <0078>\n<0078> <007A>\n<0079> <0030>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    "page 0 /F5: /TAG+DejaVuSans /Identity-V cidfont 1: /BaseFont /TAG+DejaVuSans /CIDSystemInfo <</Ordering (Identity) /Registry (Adobe) /Supplement 0>> /CIDToGIDMap /Identity /DW 278 /DW2 [760 -1000] /Subtype /CIDFontType2 /Type /Font /W [39 [770 632] 50 [787] 57 [684] 68 [613] 70 [550 635 615] 74 [635] 78 [579] 81 [634 612 635] 85 [411 521 392 634 592]]",
    "page 0 /F5 ToUnicode: /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /TAG+DejaVuSans-UTF16 def\n/CMapType 2 def\n/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n6 beginbfchar\n<0027> <0044>\n<0028> <0045>\n<0032> <004F>\n<0039> <0056>\n<0044> <0061>\n<004A> <0067>\nendbfchar\n4 beginbfrange\n<0046> <0048> <0063>\n<004C> <004F> <0069>\n<0051> <0053> <006E>\n<0055> <0059> <0072>\nendbfrange\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    "page 0 /F7: /TAG+DejaVuSans /Identity-V cidfont 2: /BaseFont /TAG+DejaVuSans /CIDSystemInfo <</Ordering (Identity) /Registry (Adobe) /Supplement 0>> /CIDToGIDMap /Identity /DW 635 /DW2 [760 -1000] /Subtype /CIDFontType2 /Type /Font /W [72 [615] 79 [278] 82 [612] 85 [411]]",
    "page 0 /F7 ToUnicode: /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /TAG+DejaVuSans-UTF16 def\n/CMapType 2 def\n/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n6 beginbfchar\n<0045> <0062>\n<0047> <0064>\n<0048> <0065>\n<004F> <006C>\n<0052> <006F>\n<0055> <0072>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    "page 0 /F9: /TAG+DejaVuSans /Identity-V cidfont 3: /BaseFont /TAG+DejaVuSans /CIDSystemInfo <</Ordering (Identity) /Registry (Adobe) /Supplement 0>> /CIDToGIDMap /Identity /DW 278 /DW2 [760 -1000] /Subtype /CIDFontType2 /Type /Font /W [68 [613] 71 [635 615] 81 [634] 86 [521 392]]",
    "page 0 /F9 ToUnicode: /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /TAG+DejaVuSans-UTF16 def\n/CMapType 2 def\n/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n7 beginbfchar\n<0044> <0061>\n<0047> <0064>\n<0048> <0065>\n<004F> <006C>\n<0051> <006E>\n<0056> <0073>\n<0057> <0074>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    "page 1:  q 1 0 0 1 72 769.89 cm 0 G 0 g BT /F5 9.9626 Tf 0 1 -1 0 0 -11.228 Tm[<0056>479<0048>384<0046>450<0052>389<0051>366<0047>1365<0053>365<0044>388<004a>365<0048>]TJ /F2 9.9626 Tf 1 0 0 1 119.552 -11.228 Tm[<004b004200740032002f>]TJ /F1 9.9626 Tf 0 1 -1 0 149.161 -11.228 Tm[<0042>722<004d>]TJ ET Q\n",
    "page 1 /F1: /TAG+LMRoman10-Regular-Identity-V /Identity-V cidfont 0: /BaseFont /TAG+LMRoman10-Regular /CIDSystemInfo <</Ordering (Identity) /Registry (Adobe) /Supplement 0>> /DW 280 /Subtype /CIDFontType0 /Type /Font /W [27 [750 500] 35 [556] 43 [444] 45 [278] 47 [556] 50 [444] 59 [500] 63 [556] 66 [278] 70 [528] 72 [278] 75 [833] 77 [556] 81 [500 500] 88 [278] 96 [392] 98 [394] 104 [722 389 500 500] 109 [556] 111 [750] 113 [1028] 116 [528] 120 [444 500]]",
    "page 1 /F1 ToUnicode: /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /TAG+LMRoman10-Regular-UTF16 def\n/CMapType 2 def\n/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n29 beginbfchar\n<001B> <0041>\n<001C> <0061>\n<0023> <0062>\n<002B> <0063>\n<002D> <002C>\n<002F> <0064>\n<0032> <0065>\n<003B> <0067>\n<003F> <0068>\n<0042> <0069>\n<0046> <006B>\n<0048> <006C>\n<004B> <006D>\n<004D> <006E>\n<0051> <006F>\n<0052> <0031>\n<0058> <002E>\n<0060> <0072>\n<0062> <0073>\n<0068> <0054>\n<0069> <0074>\n<006A> <0033>\n<006B> <0032>\n<006D> <0075>\n<006F> <0056>\n<0071> <0057>\n<0074> <0078>\n<0078> <007A>\n<0079> <0030>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    "page 1 /F2: /TAG+LMRoman10-Regular-Identity-H /Identity-H cidfont 0: /BaseFont /TAG+LMRoman10-Regular /CIDSystemInfo <</Ordering (Identity) /Registry (Adobe) /Supplement 0>> /DW 280 /Subtype /CIDFontType0 /Type /Font /W [27 [750 500] 35 [556] 43 [444] 45 [278] 47 [556] 50 [444] 59 [500] 63 [556] 66 [278] 70 [528] 72 [278] 75 [833] 77 [556] 81 [500 500] 88 [278] 96 [392] 98 [394] 104 [722 389 500 500] 109 [556] 111 [750] 113 [1028] 116 [528] 120 [444 500]]",
    "page 1 /F2 ToUnicode: /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /TAG+LMRoman10-Regular-UTF16 def\n/CMapType 2 def\n/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n29 beginbfchar\n<001B> <0041>\n<001C> <0061>\n<0023> <0062>\n<002B> <0063>\n<002D> <002C>\n<002F> <0064>\n<0032> <0065>\n<003B> <0067>\n<003F> <0068>\n<0042> <0069>\n<0046> <006B>\n<0048> <006C>\n<004B> <006D>\n<004D> <006E>\n<0051> <006F>\n<0052> <0031>\n<0058> <002E>\n<0060> <0072>\n<0062> <0073>\n<0068> <0054>\n<0069> <0074>\n<006A> <0033>\n<006B> <0032>\n<006D> <0075>\n<006F> <0056>\n<0071> <0057>\n<0074> <0078>\n<0078> <007A>\n<0079> <0030>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    "page 1 /F5: /TAG+DejaVuSans /Identity-V cidfont 1: /BaseFont /TAG+DejaVuSans /CIDSystemInfo <</Ordering (Identity) /Registry (Adobe) /Supplement 0>> /CIDToGIDMap /Identity /DW 278 /DW2 [760 -1000] /Subtype /CIDFontType2 /Type /Font /W [39 [770 632] 50 [787] 57 [684] 68 [613] 70 [550 635 615] 74 [635] 78 [579] 81 [634 612 635] 85 [411 521 392 634 592]]",
    "page 1 /F5 ToUnicode: /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /TAG+DejaVuSans-UTF16 def\n/CMapType 2 def\n/CIDSystemInfo <<\n  /Registry (Adobe)\n  /Ordering (UCS)\n  /Supplement 0\n>> def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n6 beginbfchar\n<0027> <0044>\n<0028> <0045>\n<0032> <004F>\n<0039> <0056>\n<0044> <0061>\n<004A> <0067>\nendbfchar\n4 beginbfrange\n<0046> <0048> <0063>\n<004C> <004F> <0069>\n<0051> <0053> <006E>\n<0055> <0059> <0072>\nendbfrange\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
];

const IPA: &str = "/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf";

const CJK: &str = r#"\catcode`\{=1 \catcode`\}=2
\font\iv="[/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf]:vertical" at 10pt
\font\ih="[/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf]" at 10pt
\font\ivx="[/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf]:vertical;extend=0.9" at 10pt
\shipout\vbox{%
\hbox{\iv 縦書きの「テスト」、句読点。ー〜…（括弧）abc123}
\hbox{\ih 横書き、\iv 縦書き、\ivx 長体}
}
\end
"#;

fn sha256(path: &Path) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    Some(
        Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// Runs `engine` on `input` in a fresh `dir`; its PDF.
fn run(engine: &Path, dir: &Path, input: &str) -> Vec<u8> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("v.tex"), input).unwrap();
    let out = Command::new(engine)
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("TZ", "UTC")
        .args(["-ini", "-etex", "-interaction=nonstopmode", "v.tex"])
        .output()
        .expect("run the engine");
    std::fs::read(dir.join("v.pdf")).unwrap_or_else(|_| {
        panic!(
            "{} wrote no PDF: {}",
            engine.display(),
            String::from_utf8_lossy(&out.stdout)
        )
    })
}

/// A font name less its subset tag (`ABCDEF+`).
fn untag(name: &str) -> String {
    let b = name.as_bytes();
    if b.len() > 7 && b[6] == b'+' && b[..6].iter().all(u8::is_ascii_uppercase) {
        format!("TAG+{}", &name[7..])
    } else {
        name.to_string()
    }
}

/// `o` rendered, its references followed (but not into streams) and
/// its names untagged.
fn deep(pdf: &PdfFile, o: &Obj) -> String {
    match pdf.resolve(o) {
        Obj::Array(a) => format!(
            "[{}]",
            a.iter().map(|v| deep(pdf, v)).collect::<Vec<_>>().join(" ")
        ),
        Obj::Name(n) => format!("/{}", untag(n)),
        Obj::Dict(d) => format!(
            "<<{}>>",
            d.iter()
                .map(|(k, v)| format!("/{k} {}", deep(pdf, v)))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        other => render(other),
    }
}

/// Each page's content stream, and each of its Type 0 fonts: `BaseFont`,
/// `Encoding`, its CIDFont (numbered by the first font that has it) and
/// its ToUnicode CMap (subset tags taken out).
fn summary(bytes: &[u8]) -> Vec<String> {
    let pdf = PdfFile::parse(bytes).unwrap();
    let mut out = Vec::new();
    let mut cid_fonts: BTreeMap<u32, usize> = BTreeMap::new();
    let tag = |s: &str| -> String {
        s.split(' ')
            .map(|w| match w.strip_prefix('/') {
                Some(n) => format!("/{}", untag(n)),
                None => w.to_string(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    for (k, p) in pdf.pages().unwrap().into_iter().enumerate() {
        let content = pdf.page_content(p).unwrap();
        out.push(format!("page {k}: {}", String::from_utf8_lossy(&content)));
        for (name, f) in pdf.page_fonts(p) {
            if pdf.get(f, "Subtype").and_then(Obj::as_name) != Some("Type0") {
                continue;
            }
            let desc = &pdf
                .get(f, "DescendantFonts")
                .and_then(Obj::as_array)
                .unwrap()[0];
            let Obj::Ref(n, _) = desc else {
                panic!("an indirect CIDFont")
            };
            let next = cid_fonts.len();
            let no = *cid_fonts.entry(*n).or_insert(next);
            let cid = pdf.resolve(desc).as_dict().unwrap();
            let cid: String = cid
                .iter()
                .filter(|(k, _)| *k != "FontDescriptor")
                .map(|(k, v)| format!(" /{k} {}", deep(&pdf, v)))
                .collect();
            let tu = pdf
                .get(f, "ToUnicode")
                .map(|t| {
                    String::from_utf8_lossy(&pdf.decode_stream(pdf.resolve(t)).unwrap())
                        .into_owned()
                })
                .unwrap_or_default();
            out.push(format!(
                "page {k} /{name}: {} {} cidfont {no}:{cid}",
                deep(&pdf, pdf.get(f, "BaseFont").unwrap()),
                deep(&pdf, pdf.get(f, "Encoding").unwrap()),
            ));
            out.push(format!("page {k} /{name} ToUnicode: {}", tag(&tu)));
        }
    }
    out
}

fn texlive_bin() -> Option<PathBuf> {
    flashtex_engine::resolver::discover_texlive().map(|t| t.bin)
}

fn oracle() -> Option<PathBuf> {
    std::env::var_os("FLASHTEX_XETEX_ORACLE").map(PathBuf::from)
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "flashtex-xetex-vertical-{name}-{}",
        std::process::id()
    ))
}

fn assert_same(what: &str, ours: &[String], theirs: &[String]) {
    for (a, b) in ours.iter().zip(theirs) {
        assert_eq!(a, b, "{what}: FlashTeX's line, then the reference's");
    }
    assert_eq!(ours.len(), theirs.len(), "{what}: lines");
}

#[test]
fn vertical_fonts_write_what_xdvipdfmx_writes() {
    let Some(bin) = texlive_bin() else {
        eprintln!("skipped: no TeX Live");
        return;
    };
    let paths: Vec<String> = FONTS
        .iter()
        .map(|(file, _)| {
            let out = Command::new(bin.join("kpsewhich"))
                .arg(file)
                .output()
                .expect("run kpsewhich");
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            assert!(!p.is_empty(), "TeX Live has no {file}");
            p
        })
        .collect();
    let input = INPUT
        .replace("[LM]", &format!("[{}]", paths[0]))
        .replace("[DJ]", &format!("[{}]", paths[1]));
    let ours = summary(&run(
        Path::new(env!("CARGO_BIN_EXE_flashtex-xetex")),
        &scratch("ours"),
        &input,
    ));
    assert!(
        ours.iter().any(|l| l.contains("/Identity-V")),
        "the fonts are written vertical"
    );
    if let Some(oracle) = oracle() {
        let theirs = summary(&run(&oracle, &scratch("oracle"), &input));
        assert_same("against the oracle", &ours, &theirs);
        eprintln!("compared with {}", oracle.display());
    }
    let measured = FONTS
        .iter()
        .zip(&paths)
        .all(|((_, sum), p)| sha256(Path::new(p)).as_deref() == Some(*sum));
    if !measured {
        eprintln!("not compared with the pinned summary: the fonts are not the ones measured");
        return;
    }
    let pinned: Vec<String> = TEXLIVE.iter().map(|s| s.to_string()).collect();
    assert_same("against the pinned summary", &ours, &pinned);
    eprintln!("compared with the pinned summary");
}

#[test]
fn cjk_fonts_against_the_oracle() {
    if texlive_bin().is_none() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let Some(oracle) = oracle() else {
        eprintln!("skipped: no FLASHTEX_XETEX_ORACLE");
        return;
    };
    if !Path::new(IPA).exists() {
        eprintln!("skipped: no {IPA}");
        return;
    }
    let ours = summary(&run(
        Path::new(env!("CARGO_BIN_EXE_flashtex-xetex")),
        &scratch("cjk-ours"),
        CJK,
    ));
    let theirs = summary(&run(&oracle, &scratch("cjk-oracle"), CJK));
    assert_same("against the oracle", &ours, &theirs);
    eprintln!("compared with {}", oracle.display());
}
