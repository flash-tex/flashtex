//! PSTricks as xdvipdfmx draws it (spc_dvips.c): a `pst:` special's
//! PostScript, after the `header=` files, is drawn by Ghostscript
//! (`dvipdfmx.cfg`'s `D` command) and the page placed with the CTM undone;
//! a `PST:` special with `PutBegin` moves what follows by the translation
//! Ghostscript computes (`calculate_PS`), until `PutEnd`.
//!
//! TeX Live 2026's xetex + xdvipdfmx (`-z 0`, MacTeX 2026, Ghostscript
//! 10.08.1, 2026-12-25) on this input writes the page below and a form
//! `/BBox [0 0 2384 3370]` (A0, the `D` command's paper) drawing
//! `820 7200 m 1120 7350 l` under `0.1 0 0 0.1 0 0 cm`: the line from
//! (82, 720), the special's point under the page's origin. The writer had
//! reported the specials as unknown, drawn nothing and not moved the rule.
//!
//! Needs Ghostscript (`gs`); without it the test says so and passes.

use flashtex_pdf::reader::PdfFile;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{header=h.pro}\kern10bp\raise20bp\hbox{\special{pst: newpath 0 0 moveto 30 15 lineto 0.5 setlinewidth stroke}}\kern5bp\special{PST: /qq 1 def}\special{PST: tx@Dict begin 10 5 PutBegin end}\vrule width 2bp height 3bp\special{PST: tx@Dict begin PutEnd end}\vrule width 1bp height 1bp}
\end
"#;

const HEADER: &str = "/tx@Dict 20 dict def
tx@Dict begin
/PutBegin { currentpoint } def
/PutEnd { } def
end
";

/// TeX Live 2026's `dvipdfmx.cfg` `D` line.
const CFG: &str = "D  \"rungs -q -dSAFER -dNOPAUSE -dBATCH -dEPSCrop -sPAPERSIZE=a0 -sDEVICE=pdfwrite -dCompatibilityLevel=%v -dAutoFilterGrayImages=false -dGrayImageFilter=/FlateEncode -dAutoFilterColorImages=false -dColorImageFilter=/FlateEncode -dAutoRotatePages=/None -sOutputFile='%o' -- '%i'\"\n";

fn have_gs() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join("gs"))
        .chain(["/usr/local/bin/gs", "/opt/homebrew/bin/gs"].map(std::path::PathBuf::from))
        .any(|p| p.is_file())
}

#[test]
fn pstricks_is_drawn_and_put_as_xdvipdfmx_does() {
    if !have_gs() {
        eprintln!("skipped: no Ghostscript (gs)");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-pst-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("cfg/dvipdfmx")).unwrap();
    std::fs::write(dir.join("t.tex"), INPUT).unwrap();
    std::fs::write(dir.join("h.pro"), HEADER).unwrap();
    std::fs::write(dir.join("cfg/dvipdfmx/dvipdfmx.cfg"), CFG).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("TEXMFDIST", dir.join("cfg"))
        .env_remove("TEXMFCONFIG")
        .env_remove("TEXMFSYSCONFIG")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap();
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    assert_eq!(
        content,
        " q 1 0 0 1 72 720 cm 0 G 0 g q 1 0 0 1 -72 -720 cm /Fm0 Do Q \
         1 0 0 1 10 5 cm q 2 w 16 -20 m 16 -17 l S Q 1 0 0 1 -10 -5 cm \
         q 1 w 17.5 -20 m 17.5 -19 l S Q Q\n",
        "{stdout}"
    );
    let res = pdf
        .page_attr(pages[0], "Resources")
        .and_then(|o| o.as_dict())
        .expect("resources");
    let xo = pdf
        .get(res, "XObject")
        .and_then(|o| o.as_dict())
        .expect("XObject");
    let f = xo.values().next().expect("the drawing");
    let d = pdf.resolve(f).as_dict().unwrap();
    let bbox: Vec<f64> = pdf
        .get(d, "BBox")
        .and_then(|o| o.as_array())
        .unwrap()
        .iter()
        .map(|v| v.as_number().unwrap().parse().unwrap())
        .collect();
    assert_eq!(
        bbox,
        [0.0, 0.0, 2384.0, 3370.0],
        "the drawing is an A0 page"
    );
    let data = String::from_utf8(pdf.decode_stream(f).unwrap()).unwrap();
    let words: Vec<&str> = data.split_whitespace().collect();
    assert!(
        words
            .windows(6)
            .any(|w| w == ["820", "7200", "m", "1120", "7350", "l"]),
        "the line from the special's point: {data}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `PST:` code with ` clip` (`\psclip`): spc_dvips.c's `parse_path` has
/// Ghostscript stroke the path in place of clipping, and `pdf_copy_clip`
/// copies the page's path into the content as a clip, under the inverse
/// of dvipdfmx's CTM (a closing `h` from Ghostscript's own `h`, then
/// ` W n`). TeX Live 2026 (xetex -ini + xdvipdfmx, gs 10.08.1, MacTeX,
/// 2026-12-25) writes this page for the input. The writer had reported
/// the clip as not supported and drawn nothing.
#[test]
fn a_pstricks_clip_is_copied_as_xdvipdfmx_copies_it() {
    if !have_gs() {
        eprintln!("skipped: no Ghostscript (gs)");
        return;
    }
    const CLIP_INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{header=h.pro}\kern10bp\raise20bp\hbox{\special{PST: newpath 0 0 moveto 30 0 lineto 30 15 rlineto 0 15 lineto closepath clip}}\special{PST: newpath 0 0 moveto 5.5 7.25 10 0 20.3 3 rcurveto closepath clip }\vrule width 2bp height 3bp}
\end
"#;
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-pstclip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("cfg/dvipdfmx")).unwrap();
    std::fs::write(dir.join("t.tex"), CLIP_INPUT).unwrap();
    std::fs::write(dir.join("h.pro"), "/tx@Dict 20 dict def\n").unwrap();
    std::fs::write(dir.join("cfg/dvipdfmx/dvipdfmx.cfg"), CFG).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("TEXMFDIST", dir.join("cfg"))
        .env_remove("TEXMFCONFIG")
        .env_remove("TEXMFSYSCONFIG")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap();
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    assert_eq!(
        content,
        " q 1 0 0 1 72 720 cm 0 G 0 g  10 0 m 40 0 l 70 15 l 10 15 l h W n  \
         10 -20 m 15.5 -12.75 20 -20 30.3 -17 c h W n q 2 w 11 -20 m 11 -17 l S Q Q\n",
        "{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
