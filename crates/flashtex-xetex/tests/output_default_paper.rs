//! The paper of a page without a page size is `dvipdfmx.cfg`'s `p`, from
//! the first `dvipdfmx.cfg` along `$TEXMF/dvipdfmx` (src/out/cfg.rs), as
//! xdvipdfmx reads it: TeX Live 2026 on a Mac whose TeX Live has `tlmgr
//! paper letter` (TEXMFSYSCONFIG's `dvipdfmx.cfg` says `p letter`, over
//! TEXMFDIST's `p a4`) writes this input's page as `/MediaBox [0 0 612
//! 792]`. The writer looked in three of TEXMF's seven trees only and took
//! the first `p` of the file; with the configuration in TEXMFHOME, or a
//! later `p`, it gave A4.

use std::path::Path;
use std::process::Command;

const INPUT: &str =
    "\\catcode`\\{=1 \\catcode`\\}=2\n\\shipout\\hbox{\\vrule width 1bp height 1bp}\n\\end\n";

fn media_box(dir: &Path, envs: &[(&str, &Path)]) -> String {
    std::fs::write(dir.join("t.tex"), INPUT).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"));
    c.current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd");
    for v in [
        "TEXMF",
        "TEXMFCONFIG",
        "TEXMFVAR",
        "TEXMFHOME",
        "TEXMFLOCAL",
        "TEXMFSYSCONFIG",
        "TEXMFSYSVAR",
        "TEXMFDIST",
    ] {
        c.env_remove(v);
    }
    for (k, v) in envs {
        c.env(k, v);
    }
    let out = c
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let pdf = std::fs::read(dir.join("t.pdf"))
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stdout)));
    let text = String::from_utf8_lossy(&pdf);
    let at = text.find("/MediaBox [").expect("a MediaBox");
    let rest = &text[at + 11..];
    rest[..rest.find(']').unwrap()].trim().to_string()
}

fn tree(dir: &Path, name: &str, cfg: &str) -> std::path::PathBuf {
    let t = dir.join(name);
    std::fs::create_dir_all(t.join("dvipdfmx")).unwrap();
    std::fs::write(t.join("dvipdfmx/dvipdfmx.cfg"), cfg).unwrap();
    t
}

#[test]
fn the_default_paper_is_the_configurations() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-paper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // no configuration: libpaper's default, A4
    assert_eq!(media_box(&dir, &[]), "0 0 595.28 841.89");
    // the user's TEXMFHOME before the distribution's
    let home = tree(&dir, "home", "p letter\n");
    let dist = tree(&dir, "dist", "p a4\n");
    assert_eq!(
        media_box(&dir, &[("TEXMFHOME", &home), ("TEXMFDIST", &dist)]),
        "0 0 612 792"
    );
    // tlmgr's TEXMFSYSCONFIG before the distribution's; its last `p`
    let sys = tree(&dir, "sys", "p a4\np letter\n");
    assert_eq!(
        media_box(&dir, &[("TEXMFSYSCONFIG", &sys), ("TEXMFDIST", &dist)]),
        "0 0 612 792"
    );
    // a paper name beyond letter and A4
    let legal = tree(&dir, "legal", "p legal\n");
    assert_eq!(media_box(&dir, &[("TEXMFDIST", &legal)]), "0 0 612 1008");
    let _ = std::fs::remove_dir_all(&dir);
}
