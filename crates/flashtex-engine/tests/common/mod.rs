//! Shared by the integration tests that need a TeX Live installation.

/// What a test does where it would skip for want of TeX Live.
///
/// Locally, and on CI runners that have no TeX Live, it prints a line and the
/// test returns (a skip that reports as a pass). A CI job that is supposed to
/// have TeX Live sets `FLASHTEX_REQUIRE_TEXLIVE=1`, and then a missing TeX Live
/// fails the test: otherwise a runner whose TeX Live vanished, or whose PATH
/// lost it, turns every TeX Live test green without running one.
// write18.rs calls it only with the `kpathsea` feature.
#[allow(dead_code)]
pub fn no_texlive() {
    if std::env::var_os("FLASHTEX_REQUIRE_TEXLIVE").is_some_and(|v| v == "1") {
        panic!(
            "no TeX Live found, and FLASHTEX_REQUIRE_TEXLIVE=1 says this run must have one \
             (put TeX Live 2026's bin directory first on PATH)"
        );
    }
    eprintln!("no TeX Live found; skipping");
}

/// What a test does where TeX Live is there but lacks a file the test needs
/// (`what`: e.g. the fonts of one case): as [`no_texlive`], a skip locally,
/// a failure where `FLASHTEX_REQUIRE_TEXLIVE=1`, so a CI image without the
/// file fails the test instead of passing it unrun (#2489: on the hosted
/// image `ttf_tag_strncmp` and nine of `pdf_fonts2`'s twelve cases could
/// not run). Give the image the package (ci.yml's texlive-2026 `extra`).
#[allow(dead_code)]
pub fn not_installed(what: &str) {
    if std::env::var_os("FLASHTEX_REQUIRE_TEXLIVE").is_some_and(|v| v == "1") {
        panic!(
            "TeX Live lacks {what}, and FLASHTEX_REQUIRE_TEXLIVE=1 says this run must have it \
             (add its package to the texlive-2026 action's `extra` in ci.yml)"
        );
    }
    eprintln!("TeX Live lacks {what}; skipping");
}

/// A scratch directory that belongs to this test process alone:
/// `$TMPDIR/<prefix>-<pid>-<nanos>`, created here, so it never existed before.
///
/// The tests used to work in `$TMPDIR/<prefix>-<pid>` and keep whatever was
/// there, so a process that got a reused pid ran another build's `pdftex`
/// symlink and `pdflatex.fmt` (incremental.rs: every test then differed from
/// its scratch run). Directories of this prefix last modified over a day ago
/// are removed on the way, so finished runs do not pile up; no test run takes
/// that long.
#[allow(dead_code)]
pub fn fresh_dir(prefix: &str) -> std::path::PathBuf {
    let tmp = std::env::temp_dir();
    sweep_old(&tmp, prefix);
    loop {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = tmp.join(format!("{prefix}-{}-{nanos}", std::process::id()));
        match std::fs::create_dir(&d) {
            Ok(()) => return d,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("creating {}: {e}", d.display()),
        }
    }
}

/// Remove the `<prefix>-*` directories in `tmp` last modified over a day ago.
#[allow(dead_code)]
fn sweep_old(tmp: &std::path::Path, prefix: &str) {
    let Ok(rd) = std::fs::read_dir(tmp) else {
        return;
    };
    let lead = format!("{prefix}-");
    let day = std::time::Duration::from_secs(24 * 3600);
    for e in rd.flatten() {
        let name = e.file_name();
        if !name.to_str().is_some_and(|n| n.starts_with(&lead)) {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > day);
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Link `link` to `target`, which must be what it points to afterwards (a
/// silently failed link used to leave another build's engine in place).
#[allow(dead_code)]
#[cfg(not(unix))]
pub fn link_engine(target: &std::path::Path, link: &std::path::Path) {
    // No symbolic links without privileges on Windows: a fresh hard link or
    // copy, so the link is this build's engine by construction.
    let _ = std::fs::remove_file(link);
    flashtex_engine::os::link_executable(target, link)
        .unwrap_or_else(|e| panic!("linking {} to {}: {e}", link.display(), target.display()));
}

/// Link `link` to `target` (Unix: a symbolic link, checked).
#[allow(dead_code)]
#[cfg(unix)]
pub fn link_engine(target: &std::path::Path, link: &std::path::Path) {
    if std::fs::read_link(link).ok().as_deref() != Some(target) {
        let _ = std::fs::remove_file(link);
        std::os::unix::fs::symlink(target, link)
            .unwrap_or_else(|e| panic!("linking {} to {}: {e}", link.display(), target.display()));
    }
    assert_eq!(
        std::fs::read_link(link).ok().as_deref(),
        Some(target),
        "{} does not point to this build's engine",
        link.display()
    );
}

/// INITEX files that reach a capacity limit of TeX's inside a call of the
/// macro `m` (lane AUDIT-OVERFLOW, #2308), for BOX-MEMO's and D9's tests:
/// the call (`body`, then the part that needs room) runs three times with
/// room to spare, so it is recorded and replayed; then the room left is less
/// than it needs, and it runs once more. Each pair is (the start of the
/// message pdfTeX stops with, the file). The pool's call reads a macro of
/// `big` characters, after `fill` names of about 1004 characters leave
/// less room than that: 20000 and 6183, or 3000 and 6188 where the
/// recording keeps what the macro it reads holds (D9).
#[allow(dead_code)]
pub fn capacity_cases(m: &str, body: &str, big: usize, fill: usize) -> Vec<(&'static str, String)> {
    let h = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\%=14 \\scrollmode\n";
    let calls = format!("\\{m}\\{m}\\{m}\n");
    // the buffer: the call's `\csname` of a 50-letter name, on a line of
    // 199970 characters (buf_size=200000)
    let name = "a".repeat(50);
    let mut line = format!("\\{m}\\message{{[survived]}}%");
    line.push_str(&"x".repeat(199_970 - line.len()));
    let buffer = format!(
        "{h}\\def\\{name}{{}}\n\
         \\def\\{m}{{\\begingroup{body}\\expandafter\\ifx\\csname {name}\\endcsname\\relax\\fi\\endgroup}}\n\
         {calls}{line}\n\\end\n"
    );
    // the pool: the call's `\meaning` of `\big` (in `\pdfstrcmp`'s
    // argument, so that no recording keeps it) (pool_size=6250000)
    let pool = format!(
        "{h}\\def\\big{{{}}}\n\
         \\def\\{m}{{\\begingroup{body}\\ifnum\\pdfstrcmp{{\\meaning\\big}}{{}}=0 \\fi\\endgroup}}\n{calls}\
         \\def\\X{{{}}}\n\
         \\count1=0 \\def\\fill{{\\ifnum\\count1<{fill} \\advance\\count1 1 \
         \\expandafter\\let\\csname\\the\\count1 \\X\\endcsname\\relax \\expandafter\\fill\\fi}}\n\
         \\fill\\relax\\{m}\\message{{[survived]}}\n\\end\n",
        "y".repeat(big),
        "x".repeat(1000)
    );
    vec![
        (
            "! TeX capacity exceeded, sorry [buffer size=200000]",
            buffer,
        ),
        ("! TeX capacity exceeded, sorry [pool size=", pool),
    ]
}

/// What the command-line engine says on standard error when it starts over
/// without replays (`src/capacity.rs`, #2309).
#[allow(dead_code)]
pub const MEMORY_AGAIN: &str = "running again without replays";

/// The rerun's reason when the run stopped with `main memory size` (#2309's
/// second piece; `capacity::RAN_OUT`).
#[allow(dead_code)]
pub const MEMORY_RAN_OUT: &str = "main memory ran out after replayed calls";

/// The rerun's reason when the run ended within an eighth of main memory's
/// end without stopping (#2309's third piece; `capacity::NEARLY_RAN_OUT`).
#[allow(dead_code)]
pub const MEMORY_NEARLY: &str = "main memory nearly ran out (less than an eighth left)";

/// An INITEX file whose `main memory size` overflow comes later when calls
/// of the macro `m` were replayed (#2309): `defs` (which define `\m`),
/// three calls, `after` (what takes up the memory those calls freed), one
/// more call, which a replay makes without growing main memory as the call
/// does, and then `step` (what takes memory of the other kind: `\T`'s
/// 10,000 tokens in a macro after a call that makes nodes, a box of nodes
/// after one that makes tokens) until memory runs out, each step with its
/// number, `\count1`, in the log.
#[allow(dead_code)]
pub fn memory_drift_case(m: &str, defs: &str, after: &str, step: &str) -> String {
    memory_drift_case_to(m, defs, after, step, 10_000)
}

/// [`memory_drift_case`] with its steps stopped after `steps` and
/// `[survived]` in the log after them (#2309's `memdrift` probe).
#[allow(dead_code)]
pub fn memory_drift_case_to(m: &str, defs: &str, after: &str, step: &str, steps: usize) -> String {
    format!(
        "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6 \\catcode`\\%=14 \\scrollmode\n\
         {defs}\n\\{m}\\{m}\\{m}\n{after}\n\\{m}\n\
         \\def\\T{{{}}}\n\
         \\count1=0 \\def\\fill{{\\ifnum\\count1<{steps} \\advance\\count1 1 \\message{{\\the\\count1}}\
         {step}\\expandafter\\fill\\fi}}\n\
         \\fill\n\\message{{[survived]}}\n\\end\n",
        "t".repeat(10_000)
    )
}

/// The message [`memory_case`]'s file stops with.
#[allow(dead_code)]
pub const MEMORY_FULL: &str = "! TeX capacity exceeded, sorry [main memory size=5000000]";

/// An INITEX file that runs out of main memory inside a call of the macro
/// `m` (#2309), for BOX-MEMO's and D9's tests: `defs` (which define `\m`,
/// a call that needs 30,000 words or more), three calls with room to
/// spare, so it is recorded and replayed; `after` (what takes up the
/// variable-size memory those calls freed); `fill` macros of 10,000 tokens
/// (10,002 words each), which leave about 18,000 of the 5,000,000 words;
/// and one more call.
#[allow(dead_code)]
pub fn memory_case(m: &str, defs: &str, after: &str, fill: usize) -> String {
    format!(
        "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6 \\catcode`\\%=14 \\scrollmode\n\
         {defs}\n\\{m}\\{m}\\{m}\n{after}\n\
         \\def\\T{{{}}}\n\
         \\count1=0 \\def\\fill{{\\ifnum\\count1<{fill} \\advance\\count1 1 \
         \\expandafter\\edef\\csname m\\the\\count1\\endcsname{{\\T}}\\expandafter\\fill\\fi}}\n\
         \\fill\n\\relax\\{m}\\message{{[survived]}}\n\\end\n",
        "t".repeat(10_000)
    )
}
