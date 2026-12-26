//! A `pdf:image` whose file is not found stops xdvipdfmx (pdfximage.c's
//! `pdf_ximage_findresource`: `ERROR`, a warning only in dvipdfm's
//! compatibility mode). TeX Live 2026 (`xetex -ini`, MacTeX, 2026-12-25)
//! on this input exits 1, prints "Error 256 (driver return code)
//! generating output" and on the standard error
//!
//! ```text
//!
//! xdvipdfmx:fatal: Image inclusion failed. Could not find file: nosuch.png
//!
//! No output PDF file written.
//! ```
//!
//! naming the first missing file only. The writer used to leave the image
//! out and write the PDF (beamertheme-gotham's manual, whose pictures are
//! made by its build, was a PDF here and none in TeX Live).

use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{pdf:image width 10bp (nosuch.png)}}
\shipout\hbox{\special{pdf:image width 10bp (nosuch2.png)}}
\end
"#;

#[test]
fn a_missing_image_stops_the_driver_as_xdvipdfmx_stops() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-imgmiss-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("e.tex"), INPUT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env_remove("FLASHTEX_CONFINE_READS")
        .args(["-ini", "-interaction=nonstopmode", "e.tex"])
        .output()
        .expect("run flashtex-xetex");
    let err = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}\n{err}");
    assert!(
        err.contains(
            "\nxdvipdfmx:fatal: Image inclusion failed. Could not find file: nosuch.png\n\nNo output PDF file written.\n"
        ),
        "{err}"
    );
    assert!(!err.contains("nosuch2"), "{err}");
    assert!(
        stdout.contains("Error 256 (driver return code)"),
        "{stdout}"
    );
    let pdf = std::fs::read(dir.join("e.pdf")).unwrap_or_default();
    assert!(!pdf.windows(4).any(|w| w == b"%%EO"), "a PDF was written");
    let _ = std::fs::remove_dir_all(&dir);
}
