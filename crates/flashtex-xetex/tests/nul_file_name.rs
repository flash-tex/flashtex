//! A file name holding `^^@` (U+0000). TeX Live's XeTeX hands the name to
//! kpathsea and `fopen` as a C string, so it ends at the 0 byte
//! `pack_file_name` (or `gettexstring`) writes for `^^@`: `\input ^^@x.clo`
//! and `\openin` of it ask for "", which kpathsea completes to `.tex`
//! (LaTeX's `tools/.tex`, "File ignored"); `\openout` of `a^^@b.txt` writes
//! `a`; `\filesize{^^@x.clo}` is the size of that `.tex`; `\mdfivesum{a^^@b}`
//! is the MD5 of "a". Measured with TL 2026 xetex -ini on the same file.
//! kanbun's example (luatexja's `ltjtarticle` under xelatex) asks LaTeX for
//! `^^@ltjtsize10.clo`: TL's `\filesize` finds `tools/.tex` and the run goes
//! on; the port stopped on "File `^^@ltjtsize10.clo' not found".
//!
//! The working-directory resolver stands in for kpathsea: the directory
//! holds a `.tex` that leaves a marker.

use std::path::PathBuf;
use std::process::Command;

fn scratch() -> PathBuf {
    let d = std::env::temp_dir().join(format!("flashtex-xetex-nul-name-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(".tex"), "\\message{[DOT-TEX]}\n").unwrap();
    std::fs::write(
        d.join("t.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\^=7 \\catcode0=12\n\
         \\openin1=^^@foo.clo \\ifeof1 \\message{[EOF]}\\else \\message{[OPEN]}\\fi\n\
         \\immediate\\openout2=a^^@b.txt \\immediate\\write2{hi}\\immediate\\closeout2\n\
         \\message{[SIZE \\filesize{^^@x.clo}][MD5 \\mdfivesum{a^^@b}]}\n\
         \\input ^^@zzz.sty\n\
         \\end\n",
    )
    .unwrap();
    d
}

#[test]
fn a_name_ends_at_its_nul_as_a_c_string() {
    let d = scratch();
    let o = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&d)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env_remove("FLASHTEX_CONFINE_READS")
        .args(["-ini", "-no-pdf", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let log = String::from_utf8_lossy(&std::fs::read(d.join("t.log")).unwrap()).into_owned();
    let written = std::fs::read_to_string(d.join("a")).ok();
    let _ = std::fs::remove_dir_all(&d);
    assert!(
        log.contains("[OPEN]"),
        "{log}\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(log.contains("[DOT-TEX]"), "{log}");
    assert!(!log.contains("I can't find file"), "{log}");
    // the size of `.tex`; the MD5 of "a" (`strlen`)
    assert!(log.contains("[SIZE 20]"), "{log}");
    assert!(
        log.contains("[MD5 0CC175B9C0F1B6A831C399E269772661]"),
        "{log}"
    );
    assert_eq!(written.as_deref(), Some("hi\n"), "{log}");
}
