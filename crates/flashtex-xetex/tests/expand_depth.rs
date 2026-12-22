//! A chain of `\expandafter`s nests `expand` once per link. TeX Live's
//! XeTeX stops at `expand_depth` (10000) with "TeX capacity exceeded, sorry
//! [expansion depth=10000]"; the program must get there too, not overflow
//! its stack on the way (with the token routines inlined into `expand` and
//! `macro_call`, a main thread's 8 MB overflowed near depth 7000).

use std::path::PathBuf;
use std::process::Command;

fn scratch(n: usize) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "flashtex-xetex-expand-depth-{n}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let mut s = String::from("\\catcode`\\{=1 \\catcode`\\}=2 \\endlinechar=-1\n\\def\\a{");
    for _ in 0..n {
        s.push_str("\\expandafter\\relax\n");
    }
    s.push_str("\\relax}\\a\n\\message{[CHAIN DONE]}\n\\end\n");
    std::fs::write(d.join("t.tex"), s).unwrap();
    d
}

/// The run's exit status and log.
fn run(n: usize) -> (Option<i32>, String) {
    let d = scratch(n);
    let o = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&d)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env_remove("FLASHTEX_CONFINE_READS")
        .args(["-ini", "-no-pdf", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let log = std::fs::read_to_string(d.join("t.log")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    (o.status.code(), log)
}

#[test]
fn a_chain_deeper_than_expand_depth_stops_at_expand_depth() {
    let (code, log) = run(12000);
    assert!(
        log.contains("! TeX capacity exceeded, sorry [expansion depth=10000]."),
        "exit {code:?}\n{log}"
    );
    assert_eq!(code, Some(1), "{log}");
}

#[test]
fn a_chain_just_below_expand_depth_completes() {
    let (code, log) = run(9990);
    assert!(log.contains("[CHAIN DONE]"), "exit {code:?}\n{log}");
    assert_eq!(code, Some(0), "{log}");
}
