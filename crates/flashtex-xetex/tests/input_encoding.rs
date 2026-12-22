//! `\XeTeXinputencoding` with an ICU converter's name: XeTeX_ext.c's
//! `getencodingmodeandinfo` opens it with `ucnv_open` (ICU matching the
//! name with its punctuation and case ignored) and `input_line` converts
//! each line with it. The port knew only XeTeX's built-in names, so
//! `UTF-8`, `cp1252`, `latin1` and the like were "Unknown encoding" and
//! read as raw bytes (TL's xesearch manual says
//! `\XeTeXinputencoding=cp1252`; texinfo.tex says `"UTF-8"`).
//!
//! The expected log is TeX Live 2026's `xetex -ini -etex -no-pdf` for the
//! same input (MacTeX 2026, measured 2026-12-12): windows-1252 0x80 is
//! U+20AC and 0x81 U+0081; KOI8-R 0xC1 is U+0430; ill-formed UTF-8 is
//! U+FFFD for each maximal subpart (`E2 82` one, `F0 80` two, `ED A0 80`
//! three), a sequence cut by the end of the line too.

use std::path::PathBuf;
use std::process::Command;

fn input() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"\\catcode`\\{=1 \\catcode`\\}=2\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"=cp1252\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x80][\\number`\x81][\\number`\xe9]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"Latin-1\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x80]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"KOI8-R\"\n");
    b.extend_from_slice(b"\\message{[\\number`\xc1]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"UTF-8\"\n");
    b.extend_from_slice(
        b"\\message{[\\number`\xc3\xa9][\\number`\xe2\x82][\\number`\xf0\x80][\\number`\xed\xa0\x80][\\number`\xf0\x9f\x98\x80]}\n",
    );
    b.extend_from_slice(b"\\message{[\\number`\xe2\x82\n");
    b.extend_from_slice(b"]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"no-such-encoding\"\n");
    b.extend_from_slice(b"\\message{[\\number`\xe9]}\n");
    b.extend_from_slice(b"\\end\n");
    b
}

/// xetex's log after `(./enc.tex ` (the run here prints the name as the
/// cwd resolver gives it, `(enc.tex `).
const WANT: &str =
    "[8364][129][233] [128] [1072] [233][65533][65533\u{fffd}][65533\u{fffd}\u{fffd}][128512]
[65533]
Unknown encoding `no-such-encoding'; reading as raw bytes

 [233] )
No pages of output.
";

fn run_dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("flashtex-xetex-enc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn icu_converters_read_lines_as_xetex_does() {
    let dir = run_dir();
    std::fs::write(dir.join("enc.tex"), input()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args([
            "-ini",
            "-etex",
            "-no-pdf",
            "-interaction=nonstopmode",
            "enc.tex",
        ])
        .output()
        .expect("run flashtex-xetex");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    let log = String::from_utf8_lossy(&std::fs::read(dir.join("enc.log")).unwrap()).into_owned();
    let (_, rest) = log
        .split_once("enc.tex ")
        .unwrap_or_else(|| panic!("no input line in the log:\n{log}"));
    assert_eq!(rest, WANT, "log:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}
