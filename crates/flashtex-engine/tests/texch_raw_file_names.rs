//! File names that are not UTF-8, read (#2524): `\openin`, `\input`,
//! `\font`, `\pdfximage`, `\pdffilesize` and `\pdfmdfivesum file` of
//! `caf^^e9` and its kin (in INITEX without a TCX file: the byte `0xE9`),
//! and a file `\openout` wrote under such a name read back, in the working
//! directory and under `-output-directory`. web2c opens a name's own bytes;
//! this engine used to look for `caf\u{FFFD}` and stop with "I can't find
//! file". tests/texch_openout_bytes.rs has the write side.
//!
//! Linux only: macOS refuses such names (EILSEQ), so the files cannot even
//! be made there. Both engines run as `pdftex`; stdout and the log (after
//! the banner), the exit status and the names of the files left must be
//! pdfTeX's. Skips where there is no TeX Live (e.g. CI).
#![cfg(all(feature = "kpathsea", target_os = "linux"))]

mod common;

use flashtex_engine::resolver::find_texlive_bin;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Stdio};

const TEX: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\^=7 \\catcode`\\#=6
\\pdfoutput=1 \\pdfcompresslevel=0
\\immediate\\openout3=w^^e9.tex \\immediate\\write3{\\noexpand\\message{w-input}}\\immediate\\closeout3
\\openin4=caf^^e9 \\ifeof4 \\message{openin-eof}\\else \\read4 to\\x \\message{read:\\meaning\\x}\\fi \\closein4
\\openin4=w^^e9.tex \\ifeof4 \\message{w-eof}\\else\\message{w-open}\\fi \\closein4
\\input caf^^e9
\\input w^^e9.tex
\\message{size:\\pdffilesize{caf^^e9.tex}}
\\message{md5:\\pdfmdfivesum file{caf^^e9.tex}}
\\font\\f=cm^^e9 \\message{font:\\fontname\\f}
\\pdfximage{im^^e9.png}\\message{image:\\the\\pdflastximage}
\\shipout\\hbox{\\pdfrefximage\\pdflastximage}
\\end
";

/// A 1×1 grey PNG.
const PNG: [u8; 67] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x00, 0x00, 0x00, 0x00, 0x3a, 0x7e, 0x9b,
    0x55, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x01, 0x48, 0xaf, 0xa4, 0x71, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

#[derive(Debug, PartialEq)]
struct Out {
    code: Option<i32>,
    stdout: String,
    log: String,
    files: Vec<Vec<u8>>,
}

/// After the banner line, each byte that is not UTF-8 as `\xNN` (pdfTeX
/// prints an image's name as its bytes: `<./im\xe9.png (PNG copy)>`).
fn after_banner(b: &[u8]) -> String {
    let mut s = String::new();
    for c in b.utf8_chunks() {
        s.push_str(c.valid());
        for x in c.invalid() {
            s.push_str(&format!("\\x{x:02x}"));
        }
    }
    s.split_once('\n')
        .map(|(_, b)| b.to_string())
        .unwrap_or_default()
}

fn names(dir: &Path) -> Vec<Vec<u8>> {
    let mut files: Vec<Vec<u8>> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_encoded_bytes())
        .filter(|n| n.as_slice() != b"pdftex")
        .collect();
    files.sort();
    files
}

fn run(bin: &Path, dir: &Path, ours: bool, out_dir: Option<&str>) -> Out {
    std::fs::write(dir.join("t.tex"), TEX).unwrap();
    let at = |n: &[u8]| dir.join(OsStr::from_bytes(n));
    std::fs::write(at(b"caf\xe9.tex"), "\\message{cafe-input}\n").unwrap();
    std::fs::write(at(b"im\xe9.png"), PNG).unwrap();
    let tfm = find_texlive_bin()
        .unwrap()
        .join("kpsewhich")
        .to_str()
        .map(|k| Command::new(k).arg("cmr10.tfm").output().unwrap().stdout)
        .unwrap();
    let tfm = String::from_utf8(tfm).unwrap();
    std::fs::copy(tfm.trim(), at(b"cm\xe9.tfm")).unwrap();
    let mut args = vec!["-ini".to_string(), "-interaction=nonstopmode".to_string()];
    if let Some(o) = out_dir {
        std::fs::create_dir_all(dir.join(o)).unwrap();
        args.push(format!("-output-directory={o}"));
    }
    args.push("t.tex".into());
    let mut c = Command::new(bin);
    c.args(&args)
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if ours {
        c.env(
            "FLASHTEX_POOL",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool"),
        );
    }
    let out = c.output().unwrap();
    let logs = dir.join(out_dir.unwrap_or("."));
    let mut files = names(dir);
    if let Some(o) = out_dir {
        files.extend(names(&dir.join(o)).into_iter().map(|n| {
            let mut p = format!("{o}/").into_bytes();
            p.extend(n);
            p
        }));
    }
    Out {
        code: out.status.code(),
        stdout: after_banner(&out.stdout),
        log: after_banner(&std::fs::read(logs.join("t.log")).unwrap_or_default()),
        files,
    }
}

#[test]
fn non_utf8_names_are_read_by_their_bytes() {
    let Some(texbin) = find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-texch-raw-names");
    for out_dir in [None, Some("o")] {
        let tag = out_dir.unwrap_or("cwd");
        let (a, b) = (
            base.join(format!("ours-{tag}")),
            base.join(format!("tex-{tag}")),
        );
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
        }
        let ours = a.join("pdftex");
        common::link_engine(Path::new(env!("CARGO_BIN_EXE_flashtex-initex")), &ours);
        let x = run(&ours, &a, true, out_dir);
        let y = run(&texbin.join("pdftex"), &b, false, out_dir);
        for want in [
            "read:macro:->\\message {cafe-input}",
            "w-open",
            "(./caf^^e9.tex cafe-input)",
            "w-input",
            "font:cm^^e9",
            "image:1 [0 <./im\\xe9.png (PNG copy)>]",
        ] {
            assert!(
                y.log.contains(want),
                "pdftex's log ({tag}): {want}\n{}",
                y.log
            );
        }
        assert!(
            !x.files
                .iter()
                .any(|n| n.windows(3).any(|w| w == "\u{FFFD}".as_bytes())),
            "a file named with U+FFFD was written ({tag}): {:?}",
            x.files
        );
        assert_eq!(x, y, "non-UTF-8 names ({tag}) differ from pdftex");
    }
    let _ = std::fs::remove_dir_all(&base);
}
