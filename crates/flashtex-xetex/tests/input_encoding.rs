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

fn run_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("flashtex-xetex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn icu_converters_read_lines_as_xetex_does() {
    let dir = run_dir("enc");
    std::fs::write(dir.join("enc.tex"), input()).unwrap();
    let out = run(&dir, "enc.tex");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    let log = String::from_utf8_lossy(&std::fs::read(dir.join("enc.log")).unwrap()).into_owned();
    let (_, rest) = log
        .split_once("enc.tex ")
        .unwrap_or_else(|| panic!("no input line in the log:\n{log}"));
    assert_eq!(rest, WANT, "log:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `flashtex-xetex -ini -etex -no-pdf` on `file` in `dir`.
fn run(dir: &std::path::Path, file: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-etex", "-no-pdf", "-interaction=nonstopmode", file])
        .output()
        .expect("run flashtex-xetex")
}

/// Lines in ICU's multi-byte converters ([`flashtex_xetex::icu_mbcs`]):
/// GBK, GB 18030, EUC-KR, Big5, Shift_JIS, EUC-JP and two aliases, with
/// illegal and unassigned sequences, bytes ICU reads again (`\x81\x7f` in
/// GBK is U+FFFD then the invalid ^^?, `\x8f\xa1A` in EUC-JP U+001A twice)
/// and sequences cut by the end of the line.
fn mb_input() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"\\catcode`\\{=1 \\catcode`\\}=2\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"GBK\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x81@][\\number`\x80][\\number`\xff][\\number`\x81\x7f][\\number`\xd6\xd0]}\n");
    b.extend_from_slice(b"\\message{[\\number`\x81\n");
    b.extend_from_slice(b"]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"gb18030\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x810\x810][\\number`\x900\x810][\\number`\x815\xf47][\\number`\x841\xa49][\\number`\x810\x81A][\\number`\xe32\x9a6]}\n");
    b.extend_from_slice(b"\\message{[\\number`\x810\x81\n");
    b.extend_from_slice(b"]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"EUC-KR\"\n");
    b.extend_from_slice(
        b"\\message{[\\number`\xb0\xa1][\\number`\x81][\\number`\xff][\\number`\xa1A]}\n",
    );
    b.extend_from_slice(b"\\message{[\\number`\xb0\n");
    b.extend_from_slice(b"]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"Big5\"\n");
    b.extend_from_slice(
        b"\\message{[\\number`\xa4@][\\number`\x81@][\\number`\xa1\x7f][\\number`\xf9\xfe]}\n",
    );
    b.extend_from_slice(b"\\message{[\\number`\xa4\n");
    b.extend_from_slice(b"]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"Shift_JIS\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x82\xa0][\\number`\xb1][\\number`\x81\xa1][\\number`\xfd][\\number`\x81 ]}\n");
    b.extend_from_slice(b"\\message{[\\number`\x88\n");
    b.extend_from_slice(b"]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"EUC-JP\"\n");
    b.extend_from_slice(b"\\message{[\\number`\xa4\xa2][\\number`\x8e\xb1][\\number`\x8f\xb0\xa1][\\number`\x8f\xa1\xa1][\\number`\x8f\xa1A][\\number`\x8e\xe0]}\n");
    b.extend_from_slice(b"\\message{[\\number`\x8f\xb0\n");
    b.extend_from_slice(b"]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"windows-936\"\n");
    b.extend_from_slice(b"\\message{[\\number`\xd6\xd0]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"x-sjis\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x82\xa0]}\n");
    b.extend_from_slice(b"\\end\n");
    b
}

/// TeX Live 2026's xetex's log after `(./mb.tex` for [`mb_input`] (MacTeX
/// 2026, measured 2026-12-12).
const MB_WANT: &str = "
! Text line contains an invalid character.
l.3 ...umber`\u{4e02}][\\number`\u{20ac}][\\number`\u{f8f5}][\\number`\u{fffd}^^?
                                                  ][\\number`\u{4e2d}]}
A funny symbol that I can't read has just been input.
Continue, and I'll forget that it ever happened.

[19970][8364][63733][65533][20013] [65533]
[128][65536][59335][65535][655330\u{4e04}][65533] [65533] [44032][129][26][26A] [26]
! Text line contains an invalid character.
l.15 \\message{[\\number`\u{4e00}][\\number`\u{eeb8}][\\number`\u{fffd}^^?
                                                 ][\\number`\u{2593}]}
A funny symbol that I can't read has just been input.
Continue, and I'll forget that it ever happened.

[19968][61112][65533][9619] [65533] [12354][65393][9632][26][26] [26]
[12354][65393][19970][65533][26^^ZA][162] [65533] [20013] [12354] )
No pages of output.
";

#[test]
fn icu_multibyte_converters_read_lines_as_xetex_does() {
    let dir = run_dir("mbcs");
    std::fs::write(dir.join("mb.tex"), mb_input()).unwrap();
    let out = run(&dir, "mb.tex");
    let stderr = String::from_utf8_lossy(&out.stderr);
    // the invalid ^^? characters are errors, as in xetex
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    let log = String::from_utf8_lossy(&std::fs::read(dir.join("mb.log")).unwrap()).into_owned();
    let (_, rest) = log
        .split_once("(mb.tex")
        .unwrap_or_else(|| panic!("no input line in the log:\n{log}"));
    assert_eq!(rest, MB_WANT, "log:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lines in ICU's ISO-2022 converters ([`flashtex_xetex::icu_iso2022`]),
/// windows-949 and cp949. Each line is read from the converter's initial
/// state: the line after `ESC $ B $ 3` reads `$N` as ASCII, not JIS X 0208.
/// `ISO_2022,locale=ja,version=2` is ISO-2022-JP-2 (`ESC $ ( C` is KS X
/// 1001 there); an illegal escape is U+FFFD and its bytes after ESC are
/// read again. cp949, and so ISO-2022-KR, reads 0x5C as U+20A9 (the won
/// sign, made an escape character here so the file can go on).
fn iso_input() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"\\catcode`\\{=1 \\catcode`\\}=2 \\catcode\"20A9=0\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"ISO-2022-JP\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x1b$B$3\x1b(B][\\number`\x1b(J\\]}\n");
    b.extend_from_slice(b"\\message{[\\number`\x1b$B$3\n");
    b.extend_from_slice(b"$N][\\number`\x1b$Z1]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"ISO_2022,locale=ja,version=2\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x1b$(C0!\x1b(B]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"ISO-2022-CN\"\n");
    b.extend_from_slice(b"\\message{[\\number`\x1b$)A\x0e0!\x0f][\\number`\x1b$*H\x1bN!!]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"windows-949\"\n");
    b.extend_from_slice(b"\\message{[\\number`\xb0\xa1][\\number`\x81\x41]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"cp949\"\n");
    b.extend_from_slice(b"\\message{[\\number`\xb0\xa1][\\number`\\\\]}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"ISO-2022-KR\"\n");
    b.extend_from_slice(b"\x1b$)C\n");
    b.extend_from_slice(b"\\message{[\\number`\x0e0!\x0f][\\number`\\\\]}\n");
    b.extend_from_slice(b"\\end\n");
    b
}

/// TeX Live 2026's xetex's log after `(./iso.tex` for [`iso_input`]
/// (MacTeX 2026, measured 2026-12-12).
const ISO_WANT: &str = " [12371][165] [12371$N][65533$Z1] [44032] [21834][20034]
[44032][44034] [44032][8361] [44032][8361] )
No pages of output.
";

#[test]
fn icu_iso2022_converters_read_each_line_from_the_start() {
    let dir = run_dir("iso2022");
    std::fs::write(dir.join("iso.tex"), iso_input()).unwrap();
    let out = run(&dir, "iso.tex");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    let log = String::from_utf8_lossy(&std::fs::read(dir.join("iso.log")).unwrap()).into_owned();
    let (_, rest) = log
        .split_once("(iso.tex")
        .unwrap_or_else(|| panic!("no input line in the log:\n{log}"));
    assert_eq!(rest, ISO_WANT, "log:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A line ended by a bare CR, then an ISO-2022 line that converts to nothing
/// (only an escape sequence): XeTeX_ext.c's `input_line` tests `skipNextLF`
/// against the line's first raw byte, so that line is an empty line (a
/// `\par`), not the LF of a CRLF. The same for such a line at the end of
/// the file. TeX Live 2026's xetex (MacTeX 2026) logs `a P b c P`.
#[test]
fn an_iso2022_line_converting_to_nothing_after_a_cr_is_a_line() {
    let dir = run_dir("iso2022-cr");
    let mut b = Vec::new();
    b.extend_from_slice(b"\\catcode`\\{=1 \\catcode`\\}=2 \\def\\par{\\message{P}}\n");
    b.extend_from_slice(b"\\XeTeXinputencoding \"ISO-2022-JP\"\n");
    b.extend_from_slice(b"\\message{a}\r\x1b(B\n\\message{b}\r\x1b$B\x1b(B\n\\message{c}\r\x1b(B");
    std::fs::write(dir.join("cr.tex"), b).unwrap();
    let _ = run(&dir, "cr.tex");
    let log = String::from_utf8_lossy(&std::fs::read(dir.join("cr.log")).unwrap()).into_owned();
    let (_, rest) = log
        .split_once("(cr.tex ")
        .unwrap_or_else(|| panic!("no input line in the log:\n{log}"));
    assert!(rest.starts_with("a P b c P)"), "log:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}
