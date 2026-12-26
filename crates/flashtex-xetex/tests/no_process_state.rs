//! The crate keeps no process-wide state (docs/design/xetex/PLAN.md §4.7):
//! what TeX Live's XeTeX keeps in C globals is per engine, in
//! `Globals::host` (src/state.rs). (The runtime shared with the pdfTeX
//! engine, `flashtex_engine::system`, still keeps the run's configuration
//! and resolver per process; that moves in phase S3, PLAN.md §3.3.) A
//! `static` item or a `thread_local!` in this crate's sources fails this
//! test; a constant is a `const`. A `static` declared in an `extern` block
//! is a foreign library's read-only constant (Core Text's attribute keys,
//! src/native/aat.rs), not state of this crate, and is allowed.

use std::path::Path;

fn scan(dir: &Path, hits: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            scan(&p, hits);
        } else if p.extension().is_some_and(|x| x == "rs") {
            let text = std::fs::read_to_string(&p).unwrap();
            let mut prev = "";
            let mut in_extern = false;
            for (i, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("").trim_start();
                if code.starts_with("extern \"C\" {") || code.starts_with("unsafe extern \"C\" {") {
                    in_extern = true;
                } else if in_extern && code.trim_end() == "}" {
                    in_extern = false;
                }
                let item = code
                    .strip_prefix("pub(crate) ")
                    .or_else(|| code.strip_prefix("pub "))
                    .unwrap_or(code);
                // (a program's global allocator holds no engine state)
                let allocator = prev.trim() == "#[global_allocator]";
                prev = line;
                if (item.starts_with("static ") && !allocator && !in_extern)
                    || code.contains("thread_local!")
                {
                    hits.push(format!("{}:{}: {}", p.display(), i + 1, line.trim()));
                }
            }
        }
    }
}

#[test]
fn no_static_or_thread_local_state() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut hits = vec![];
    scan(&src, &mut hits);
    assert!(
        hits.is_empty(),
        "process-wide state; move it into src/state.rs's Host:\n{}",
        hits.join("\n")
    );
}
