//! A TFM font with no virtual font, no font map entry, no font program and
//! no PK file stops xdvipdfmx when a page first selects it (dvi.c's
//! `dvi_locate_font`: `pdf_font_findresource` gives -1, then `ERROR`).
//! TeX Live 2026 (`xetex -ini`, MacTeX, 2026-12-26) on this input, with
//! only tests/data/type1's `ftxbox.tfm` in the working directory and
//! `MKTEXPK=0`, exits 1, prints "Error 256 (driver return code)
//! generating output" and on the standard error
//!
//! ```text
//!
//! xdvipdfmx:fatal: Cannot proceed without .vf or "physical" font for PDF output...
//!
//! No output PDF file written.
//! ```
//!
//! The writer used to draw nothing for the font and write the PDF (the
//! `ifsym` clock font of sexam's `exam_with_wexam_ar-DZ`, a bitmap font,
//! before its PK file was made).

use std::path::PathBuf;
use std::process::Command;

const INPUT: &str =
    "\\catcode`\\{=1 \\catcode`\\}=2\n\\font\\x=ftxbox\n\\shipout\\hbox{\\x Hpb}\n\\end\n";

#[test]
fn a_font_with_nothing_to_draw_it_stops_the_driver_as_xdvipdfmx_stops() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-pkmiss-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/type1");
    std::fs::copy(data.join("ftxbox.tfm"), dir.join("ftxbox.tfm")).unwrap();
    std::fs::write(dir.join("m.tex"), INPUT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("MKTEXPK", "0")
        .env_remove("FLASHTEX_CONFINE_READS")
        .args(["-ini", "-interaction=nonstopmode", "m.tex"])
        .output()
        .expect("run flashtex-xetex");
    let err = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}\n{err}");
    assert!(
        err.contains(
            "\nxdvipdfmx:fatal: Cannot proceed without .vf or \"physical\" font for PDF output...\n\nNo output PDF file written.\n"
        ),
        "{err}"
    );
    assert!(
        stdout.contains("Error 256 (driver return code)"),
        "{stdout}"
    );
    let pdf = std::fs::read(dir.join("m.pdf")).unwrap_or_default();
    assert!(!pdf.windows(4).any(|w| w == b"%%EO"), "a PDF was written");
    let _ = std::fs::remove_dir_all(&dir);
}
