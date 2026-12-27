//! A character node whose code reads negative, as web2c's texmfmem.h reads
//! `character` (a C `short`, web2rust's `--signed-field`), is measured and
//! shipped with no panic, as the information of no character (width,
//! height and depth 0). `hyphenate` starts the post-break text of a
//! discretionary in a font with a left boundary character with the
//! character `max_hyph_char`, here "9001 (a pattern of "9000); with the
//! font's `char_base` below 28671, `char_info` reads below `font_info`.
//! TeX Live 2026's `xetex -ini -no-pdf` (MacTeX, 2026-12-26,
//! SOURCE_DATE_EPOCH=0 FORCE_SOURCE_DATE=1) on `DOC`, with
//! tests/data/boundary's `ftxbc.tfm` (`pltotf ftxbc.pl`), shows the node as
//! `\f ???` of width 0 and writes `hyph.xdv`; the port's checked read of
//! `font_info` panicked in `try_break`.

use std::path::PathBuf;
use std::process::Command;

const DOC: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\^=7
\\lccode`a=`a \\lccode`b=`b \\lccode\"9000=\"9000
\\patterns{a1b ^^^^9000a}
\\font\\f=ftxbc \\f \\hyphenchar\\f=`-
\\hsize=1pt \\parindent=0pt \\pretolerance=-1 \\tolerance=10000
\\lefthyphenmin=1 \\righthyphenmin=1
\\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=1
\\setbox0\\vbox{ab ab\\par}\\showbox0
\\shipout\\box0
\\end
";

/// The last line of TeX Live's paragraph and its `\showbox`.
const BOX: &str = "Overfull \\hbox (5.0pt too wide) in paragraph at lines 8--8
\\f ???b

\\hbox(6.99998+0.0)x1.0
.\\f ???
.\\f b
.\\penalty 10000
.\\glue(\\parfillskip) 0.0
.\\glue(\\rightskip) 0.0

> \\box0=
\\vbox(17.99995+0.0)x1.0
";

#[test]
fn a_negative_character_reads_as_no_character() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-negchar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/boundary");
    std::fs::copy(data.join("ftxbc.tfm"), dir.join("ftxbc.tfm")).unwrap();
    std::fs::write(dir.join("t.tex"), DOC).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "-no-pdf", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap_or_default();
    assert!(log.contains(BOX), "{log}");
    let xdv = std::fs::read(dir.join("t.xdv")).unwrap_or_default();
    assert!(
        xdv == std::fs::read(data.join("hyph.xdv")).unwrap(),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
