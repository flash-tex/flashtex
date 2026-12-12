//! A PNG that libpng rejects: pdfTeX's libpng handle has no error function,
//! so libpng's default one prints its message on stderr, once, before the
//! run stops with "libpng: internal error". The port's PNG pre-compression
//! worker decodes the same bytes on its own handle; its error must not
//! print a second copy. TeX Live 2026 `pdftex -ini` (MacTeX, macOS arm64)
//! on this document writes exactly `libpng error: IDAT: invalid block type`
//! on stderr. No TeX installation needed.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};

/// A 4x4 RGBA PNG (an alpha channel: decoded, not copied) whose IDAT is
/// not a deflate stream, with correct chunk CRCs.
fn bad_png() -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    }
    fn crc32(b: &[u8]) -> u32 {
        let mut c = !0u32;
        for &x in b {
            c ^= x as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut v, b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 4, 8, 6, 0, 0, 0]);
    chunk(&mut v, b"IDAT", b"\x78\x9c\xff\xff\xff\xff\xff\xff");
    chunk(&mut v, b"IEND", b"");
    v
}

#[test]
fn a_libpng_error_is_printed_once() {
    let d = common::fresh_dir("flashtex-png-error-once");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("bad.png"), bad_png()).unwrap();
    std::fs::write(
        d.join("t.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\pdfoutput=1 \\pdfcompresslevel=9\n\
         \\pdfximage{bad.png}\n\
         \\shipout\\hbox{\\pdfrefximage\\pdflastximage}\n\
         \\end\n",
    )
    .unwrap();
    let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool");
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .current_dir(&d)
        .env("FLASHTEX_POOL", pool)
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("SOURCE_DATE_EPOCH", "0")
        .stdin(Stdio::null())
        .output()
        .expect("run flashtex-initex");
    let term = String::from_utf8_lossy(&out.stdout);
    assert!(term.contains("libpng: internal error"), "{term}");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "libpng error: IDAT: invalid block type\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}
