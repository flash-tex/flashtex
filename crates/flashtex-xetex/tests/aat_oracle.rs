//! AAT fonts against TeX Live's xetex on macOS: fonts that XeTeX on macOS
//! lays out through Core Text (no `GSUB` or `GPOS` table: Times, Menlo,
//! Helvetica Neue, Courier, Hoefler Text), in a plain INITEX job
//! ([`INPUT`]). The log (font type, fontdimens, the AAT feature queries,
//! feature warnings, glyph metrics, box dumps) and the XDV file must be
//! byte for byte the oracle's.
//!
//! The expected output is TeX Live's `xetex -ini -etex -no-pdf` on the same
//! Mac: `FLASHTEX_XETEX_ORACLE`, else `/Library/TeX/texbin/xetex`. The
//! fonts are macOS system fonts and the oracle is TeX Live, so the test is
//! macOS-only and `#[ignore]`d: run it with
//! `cargo test --release --test aat_oracle -- --ignored`, as
//! `.github/workflows/unicode-tounicode-mac.yml` does on a hosted Mac with
//! BasicTeX. A missing oracle or font fails it; it never passes by
//! skipping.
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\showboxdepth=100 \showboxbreadth=100 \tracingonline1
\font\h="Hoefler Text:Number Case=Upper Case Numbers;Ligatures=Rare Ligatures,!Common Ligatures,Bogus;Nofeat=1;tracking=0.5;color=FF000080" at 11pt
\font\t="Times:extend=1.2;slant=0.2;embolden=2;letterspace=3" at 9pt
\font\v="Helvetica Neue:vertical" at 12pt
\font\c="Courier/B" at 10pt
\font\s="Menlo" scaled 1200
\font\m="Menlo:letterspace=5" at 10pt
\font\T="Times" at 10pt
\font\k="Hoefler Text:tracking=5;tracking=0" at 10pt
\message{[type \the\XeTeXfonttype\h\the\XeTeXfonttype\t\the\XeTeXfonttype\v\the\XeTeXfonttype\c\the\XeTeXfonttype\s]}
\message{[n=\the\XeTeXcountfeatures\h]}
\def\feats#1{\ifnum#1<\XeTeXcountfeatures\h
  \count2=\XeTeXfeaturecode\h#1
  \message{[f#1: code \the\count2, excl \the\XeTeXisexclusivefeature\h\count2, sel \the\XeTeXcountselectors\h\count2, name (\XeTeXfeaturename\h\count2)]}
  \sels0
  \expandafter\feats\expandafter{\the\numexpr#1+1\relax}\fi}
\def\sels#1{\ifnum#1<\XeTeXcountselectors\h\count2
    \count4=\XeTeXselectorcode\h\count2 #1
    \message{[s \the\count4 def \the\XeTeXisdefaultselector\h\count2\count4 (\XeTeXselectorname\h\count2\count4)]}
    \expandafter\sels\expandafter{\the\numexpr#1+1\relax}\fi}
\feats0
\message{[ffbn=\the\XeTeXfindfeaturebyname\h "Ligatures"\relax, \the\XeTeXfindfeaturebyname\h "ligatures"\relax, \the\XeTeXfindfeaturebyname\h "nope"\relax]}
\message{[fsbn=\the\XeTeXfindselectorbyname\h 1 "Rare Ligatures"\relax]}
\h
\message{[glyphs=\the\XeTeXcountglyphs\h, cg=\the\XeTeXcharglyph"41, gi=\the\XeTeXglyphindex"A"\relax]}
\message{[bounds \the\XeTeXglyphbounds1 36 \the\XeTeXglyphbounds2 36 \the\XeTeXglyphbounds3 36 \the\XeTeXglyphbounds4 36]}
\message{[fd \the\fontdimen1\t, \the\fontdimen5\t, \the\fontdimen8\t ; \the\fontdimen1\h \the\fontdimen2\v]}
\message{[wd \the\fontcharwd\h`f, ht \the\fontcharht\h`f, dp \the\fontchardp\h`g, ic \the\fontcharic\t`f]}
\message{[gn=\XeTeXglyphname\h 36]}
\setbox0\hbox{\h Th 1234 fi fl office strict quick Zebra ç ł ẞ \char"4E2D. \XeTeXglyph 40 \/}
\showbox0 \shipout\box0
\setbox0\hbox{\t Th 1234 fi fl office strict quick, Zebra.\/ x}
\showbox0 \shipout\box0
\setbox0\hbox{\v Vertical text}
\showbox0 \shipout\box0
\setbox0\hbox{\c Bold Courier -- 1/2} \showbox0 \shipout\box0
\setbox0\hbox{\s scaled Menlo}\showbox0 \shipout\box0
\setbox0\hbox{\T שלום עולם and \m عربي}
\showbox0 \shipout\box0
\setbox0\hbox{\k ABCD}\showbox0 \shipout\box0
\XeTeXinterwordspaceshaping=2
\hsize=150pt \parfillskip=0pt plus 1fil \tolerance=10000 \pretolerance=-1
\setbox0\vbox{\noindent\T Some words that will be justified across a line and another line for testing the AAT path.\par}
\showbox0 \shipout\box0
\setbox0\vbox{\noindent\m Letterspaced words in Menlo justified here too, fine.\par}
\showbox0 \shipout\box0
\end
"#;

/// Runs `engine` on [`INPUT`] in a fresh `dir`: its log and XDV file.
fn run(engine: &Path, dir: &Path) -> (String, Vec<u8>) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("aat.tex"), INPUT).unwrap();
    let out = Command::new(engine)
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("TZ", "UTC")
        .args([
            "-ini",
            "-etex",
            "-no-pdf",
            "-interaction=nonstopmode",
            "-cnf-line=max_print_line=1000",
            "-cnf-line=error_line=254",
            "aat.tex",
        ])
        .output()
        .unwrap_or_else(|e| panic!("run {}: {e}", engine.display()));
    let log = std::fs::read_to_string(dir.join("aat.log")).unwrap_or_default();
    let xdv = std::fs::read(dir.join("aat.xdv")).unwrap_or_else(|e| {
        panic!(
            "{}: no XDV file ({e})\n{log}\n{}",
            engine.display(),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (log, xdv)
}

#[test]
#[ignore = "needs macOS's system fonts and TeX Live's xetex: \
            cargo test --release --test aat_oracle -- --ignored \
            (CI: unicode-tounicode-mac.yml)"]
fn aat_fonts_are_core_text_s() {
    let oracle = std::env::var_os("FLASHTEX_XETEX_ORACLE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/Library/TeX/texbin/xetex"));
    assert!(
        oracle.exists(),
        "no oracle at {} (set FLASHTEX_XETEX_ORACLE to TeX Live's xetex)",
        oracle.display()
    );
    let base = std::env::temp_dir().join(format!("flashtex-xetex-aat-{}", std::process::id()));
    let (want_log, want_xdv) = run(&oracle, &base.join("oracle"));
    // The oracle lays the fonts out with AAT (font type 1), or the test
    // tests nothing.
    assert!(
        want_log.contains("[type 11111]"),
        "the oracle did not load every font as AAT:\n{want_log}"
    );
    let (got_log, got_xdv) = run(
        Path::new(env!("CARGO_BIN_EXE_flashtex-xetex")),
        &base.join("flashtex"),
    );
    let (w, g): (Vec<&str>, Vec<&str>) = (want_log.lines().collect(), got_log.lines().collect());
    if let Some(i) = (0..w.len().max(g.len())).find(|&i| w.get(i) != g.get(i)) {
        panic!(
            "the logs differ at line {}:\n  xetex:    {:?}\n  FlashTeX: {:?}",
            i + 1,
            w.get(i),
            g.get(i)
        );
    }
    if let Some(i) =
        (0..want_xdv.len().max(got_xdv.len())).find(|&i| want_xdv.get(i) != got_xdv.get(i))
    {
        panic!(
            "the XDV files differ at byte {i} (sizes {} and {})",
            want_xdv.len(),
            got_xdv.len()
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}
