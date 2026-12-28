//! `flashtex-host-unicode` over its socket (spec §6), as the app and
//! the `flashtex` CLI use it: a xelatex document with fontspec and a cross
//! reference compiles in two passes, its pages arrive as display lists
//! with OpenType fonts, `DONE` names FlashTeX's PDF; an export compile; an
//! edit applied before the next compile; cancels, never lost; no engine
//! outlives the host. Needs TeX Live (the format is FlashTeX's own, built
//! from it); skipped without.

use flashtex_display_list::client::{Client, CompileRequest, Edit, Event};
use flashtex_display_list::json::Json;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A scratch directory for one test, `$TMPDIR/flashtex-host-NAME-PID`,
/// removed first if a crashed run left it. The tests of this file run in
/// parallel in one process, so two that took the same NAME would delete
/// each other's files and sockets, and a host started by one would answer
/// the other (`--once`: the second client finds it closed before `HELLO`).
/// A name is therefore taken once per process; a second taker panics.
fn scratch(name: &str) -> PathBuf {
    static TAKEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut taken = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        !taken.iter().any(|t| t == name),
        "two tests use the scratch directory {name:?}"
    );
    taken.push(name.to_string());
    let dir = std::env::temp_dir().join(format!("flashtex-host-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn texlive() -> bool {
    flashtex_engine::resolver::discover_texlive().is_some()
}

struct Host {
    child: Child,
    sock: PathBuf,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.sock);
    }
}

fn start(dir: &Path) -> Host {
    let sock = dir.join("h.sock");
    let child = Command::new(env!("CARGO_BIN_EXE_flashtex-host-unicode"))
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--once",
            "--accept-timeout",
            "600",
        ])
        .env("SOURCE_DATE_EPOCH", "0")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let t = Instant::now();
    while !sock.exists() {
        assert!(
            t.elapsed() < Duration::from_secs(600),
            "the host did not listen"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    Host { child, sock }
}

/// The events of compile `id` up to its `DONE`.
fn events(c: &mut Client, id: i64) -> (Vec<Event>, Json) {
    let mut ev = vec![];
    loop {
        let e = c.next_event().unwrap().expect("the host closed");
        if let Event::Done(j) = &e {
            if j.int_field("id") == Some(id) {
                return (ev, j.clone());
            }
        }
        ev.push(e);
    }
}

const DOC: &str = r#"\documentclass{article}
\usepackage{fontspec}
\setmainfont{texgyrepagella-regular.otf}
\begin{document}
\section{One}\label{one}
See section~\ref{one} on page~\pageref{one}.
\end{document}
"#;

#[test]
fn the_unicode_host_compiles_a_document() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("unicode");
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("main.tex"), DOC).unwrap();
    let h = start(&dir);
    let mut c = Client::connect(&h.sock).unwrap();
    assert_eq!(c.hello.str_field("protocol"), Some("display-list-v3"));
    let caps = c
        .hello
        .get("capabilities")
        .and_then(Json::as_array)
        .unwrap();
    assert!(caps.iter().any(|x| x.as_str() == Some("export")));

    // a compile: two passes (the reference), pages with OpenType fonts
    let out = dir.join("out");
    let mut r = CompileRequest::new(1, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out.to_string_lossy().into_owned());
    c.compile(&r).unwrap();
    let (ev, done) = events(&mut c, 1);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    assert_eq!(done.int_field("passes"), Some(2), "{done:?}");
    assert!(matches!(ev.first(), Some(Event::Started(_))));
    let fonts: Vec<_> = ev
        .iter()
        .filter_map(|e| match e {
            Event::Font(f) => Some(f.info.str_field("ps_name").unwrap_or("").to_string()),
            _ => None,
        })
        .collect();
    assert!(
        fonts.iter().any(|p| p == "TeXGyrePagella-Regular"),
        "{fonts:?}"
    );
    let pages = ev.iter().filter(|e| matches!(e, Event::Page(_))).count();
    assert_eq!(pages, 2, "one page a pass");
    let pdf = PathBuf::from(done.str_field("pdf").unwrap());
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    // the second pass resolved the reference
    let log = std::fs::read_to_string(out.join("main.log")).unwrap();
    assert!(!log.contains("undefined references"), "{log}");

    // an edit before the next compile, which then fails with a diagnostic
    let mut r = CompileRequest::new(2, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out.to_string_lossy().into_owned());
    r.buffers = vec![(
        "main.tex".into(),
        DOC.replace("See section", "\\undefinedmacro See"),
    )];
    c.compile(&r).unwrap();
    let (ev, done) = events(&mut c, 2);
    assert_eq!(done.str_field("status"), Some("error"), "{done:?}");
    let diag = ev
        .iter()
        .find_map(|e| match e {
            Event::Diagnostic(j) if j.str_field("severity") == Some("error") => Some(j.clone()),
            _ => None,
        })
        .expect("an error diagnostic");
    assert_eq!(diag.str_field("file"), Some("main.tex"));
    assert_eq!(diag.int_field("line"), Some(6));
    assert!(std::fs::read_to_string(proj.join("main.tex"))
        .unwrap()
        .contains("\\undefinedmacro"));

    // an export compile
    std::fs::write(proj.join("main.tex"), DOC).unwrap();
    let mut r = CompileRequest::new(3, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out.to_string_lossy().into_owned());
    r.export = true;
    c.compile(&r).unwrap();
    let (ev, done) = events(&mut c, 3);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    assert_eq!(done.str_field("mode"), Some("export"));
    assert!(
        !ev.iter().any(|e| matches!(e, Event::Page(_))),
        "an export sends no pages"
    );

    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A document that never ends (TeX loops until it is killed).
const LOOP: &str =
    "\\documentclass{article}\n\\begin{document}\nx\\loop\\iftrue\\repeat\n\\end{document}\n";

/// A project with `main.tex` = `text`, and its output directory.
fn project(dir: &Path, text: &str) -> (PathBuf, String) {
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("main.tex"), text).unwrap();
    (proj, dir.join("out").to_string_lossy().into_owned())
}

fn request(id: i64, proj: &Path, out: &str) -> CompileRequest {
    let mut r = CompileRequest::new(id, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out.to_string());
    r
}

/// Kills the host after `secs` unless the returned sender is dropped
/// first: a lost cancel then fails the test (the host closes) instead of
/// hanging it.
fn deadline(pid: u32, secs: u64) -> std::sync::mpsc::Sender<()> {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if rx.recv_timeout(Duration::from_secs(secs))
            == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        {
            eprintln!("deadline passed: killing the host");
            // SAFETY: kill(2) has no memory-safety preconditions.
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        }
    });
    tx
}

/// Every cancel ends its compile, whenever it comes (the review's race:
/// a cancel between the check and the engine's start found nothing to
/// kill, and the engine looped for ever), and a newer COMPILE supersedes
/// a running one the same way: runs in the host's own process (they stop
/// at their next poll, `crate::resident`) and runs in processes of their
/// own (killed).
#[test]
fn cancels_are_never_lost() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    for inproc in ["1", "0"] {
        cancels_are_never_lost_in(inproc);
    }
}

fn cancels_are_never_lost_in(inproc: &str) {
    let dir = scratch(&format!("cancel-{inproc}"));
    let (proj, out) = project(&dir, LOOP);
    let h = start_with(
        &dir,
        &[("FLASHTEX_UNICODE_INPROCESS", inproc)],
        &dir.join("host.err"),
    );
    let alarm = deadline(h.child.id(), 600);
    let mut c = Client::connect(&h.sock).unwrap();
    for i in 0..60i64 {
        c.compile(&request(i + 1, &proj, &out)).unwrap();
        // from at once to well after the engine started
        std::thread::sleep(Duration::from_micros((i as u64 % 12) * 1500));
        c.cancel(i + 1).unwrap();
        let (_, done) = events(&mut c, i + 1);
        assert_eq!(
            done.str_field("status"),
            Some("cancelled"),
            "compile {}: {done:?}",
            i + 1
        );
    }
    // superseded: a looping compile, then a newer one that ends. The newer
    // one is another file of the project: rewriting `main.tex` under the
    // looping compile (#2132) let that compile read an empty or partial
    // file, stop at once with a TeX error (`error`, ~2 ms) and so never be
    // superseded; or read the new document and end by itself.
    std::fs::write(
        proj.join("ends.tex"),
        "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n",
    )
    .unwrap();
    for i in 0..20i64 {
        let id = 100 + 2 * i;
        c.compile(&request(id, &proj, &out)).unwrap();
        std::thread::sleep(Duration::from_micros((i as u64 % 10) * 2000));
        let mut ends = CompileRequest::new(id + 1, proj.to_str().unwrap(), "ends.tex");
        ends.output_dir = Some(out.clone());
        c.compile(&ends).unwrap();
        let (_, done) = events(&mut c, id);
        assert_eq!(done.str_field("status"), Some("cancelled"), "{done:?}");
        let (_, done) = events(&mut c, id + 1);
        assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    }
    drop(alarm);
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A change that cannot be made (here past the end of the file) is an
/// `ERROR` of its compile even when a newer compile waits and that one is
/// skipped: the newer one lacks the change too, and nothing said so.
#[test]
fn a_change_that_fails_is_reported_when_a_newer_compile_waits() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("failed-change");
    let (proj, out) = project(&dir, LOOP);
    std::fs::write(
        proj.join("ends.tex"),
        "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n",
    )
    .unwrap();
    let h = start(&dir);
    let alarm = deadline(h.child.id(), 600);
    let mut c = Client::connect(&h.sock).unwrap();
    let mut skipped = 0;
    for i in 0..10i64 {
        let id = 1 + 3 * i;
        c.compile(&request(id, &proj, &out)).unwrap();
        let mut newer = CompileRequest::new(id + 1, proj.to_str().unwrap(), "ends.tex");
        newer.output_dir = Some(out.clone());
        let mut bad = newer.clone();
        bad.edits = vec![Edit {
            path: "ends.tex".into(),
            offset: 1_000_000,
            delete: 0,
            insert: "y".into(),
        }];
        c.compile(&bad).unwrap();
        newer.id = id + 2;
        c.compile(&newer).unwrap();
        let (ev, done) = events(&mut c, id + 1);
        skipped += (done.str_field("status") == Some("cancelled")) as i32;
        assert!(
            ev.iter().any(|e| matches!(e, Event::Error(j)
                if j.int_field("id") == Some(id + 1) && j.str_field("code") == Some("files"))),
            "no ERROR of compile {}: {done:?}",
            id + 1
        );
        let (_, done) = events(&mut c, id + 2);
        assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    }
    assert!(skipped > 0, "no compile was skipped");
    drop(alarm);
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The host's children (`pgrep -P`).
fn children_of(pid: u32) -> Vec<i32> {
    let o = Command::new("pgrep")
        .args(["-P", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect()
}

fn alive(pid: i32) -> bool {
    // SAFETY: kill(2) with signal 0 only checks.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// The host's exit status once `child` exits, within `secs` (else `None`,
/// and the child is still running).
fn exit_within(child: &mut Child, secs: u64) -> Option<std::process::ExitStatus> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if let Ok(Some(s)) = child.try_wait() {
            return Some(s);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// A host whose engine thread dies (a panic outside the engine's own run,
/// injected by the debug builds' `FLASHTEX_UNICODE_TEST_PANIC`) exits with
/// `inproc::FATAL_EXIT` (70), so that the app's restart starts a new one:
/// at a run, after that compile's `DONE` (`failed`, with the reason). (A
/// panic in an idle save of S₀ ends the engine thread the same way: the
/// next compile gets its `DONE` and the host then exits, see
/// `a_save_panic_still_answers_an_accepted_compile`.) Before, the host
/// stayed up with no engine thread and failed every later compile ("the
/// engine thread has ended").
#[test]
fn a_host_whose_engine_thread_dies_exits() {
    if !cfg!(debug_assertions) {
        eprintln!("skipped: the panic hook is in debug builds only");
        return;
    }
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("dies");
    // (the first compile is two runs, the second pass for its `.aux`; the
    // third run is the second compile's)
    {
        let what = "run:3";
        let sub = dir.join(what.replace(':', "-"));
        let (proj, out) = project(&sub, DOC);
        let cache = sub.join("s0");
        let mut h = start_with(
            &sub,
            &[
                ("FLASHTEX_UNICODE_TEST_PANIC", what),
                ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
            ],
            &sub.join("host.err"),
        );
        let mut c = Client::connect(&h.sock).unwrap();
        c.compile(&request(1, &proj, &out)).unwrap();
        let (_, done) = events(&mut c, 1);
        assert_eq!(done.str_field("status"), Some("ok"), "{what}: {done:?}");
        let shown = done.int_field("pages");
        assert!(shown >= Some(1), "{done:?}");
        if what.starts_with("run") {
            c.compile(&request(2, &proj, &out)).unwrap();
            let (ev, done) = events(&mut c, 2);
            assert_eq!(done.str_field("status"), Some("failed"), "{what}: {done:?}");
            // the preview keeps the last good pages (#2130)
            assert_eq!(done.int_field("pages"), shown, "{what}: {done:?}");
            assert!(
                ev.iter().any(|e| matches!(e, Event::Diagnostic(j)
                    if j.str_field("message").is_some_and(|m| m.contains("panicked")))),
                "{what}: the reason, as a diagnostic"
            );
        }
        let status = exit_within(&mut h.child, 120);
        let err = std::fs::read_to_string(sub.join("host.err")).unwrap_or_default();
        assert_eq!(
            status.and_then(|s| s.code()),
            Some(70),
            "{what}: the host did not exit as fatal: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save panic must not lose an accepted compile: the second compile,
/// sent after the idle save of S₀ panicked (the engine thread has ended),
/// still gets its `STARTED` and its `DONE` (`failed`, the engine thread
/// died), and only then does the host exit with `inproc::FATAL_EXIT` (70).
/// Before, the save panic called `fatal()` and the host exited at once,
/// so the accepted compile never got a `DONE`.
#[test]
fn a_save_panic_still_answers_an_accepted_compile() {
    if !cfg!(debug_assertions) {
        eprintln!("skipped: the panic hook is in debug builds only");
        return;
    }
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("savepanic");
    let (proj, out) = project(&dir, DOC);
    let cache = dir.join("s0");
    let err_path = dir.join("host.err");
    let mut h = start_with(
        &dir,
        &[
            ("FLASHTEX_UNICODE_TEST_PANIC", "save:1"),
            ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ],
        &err_path,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    c.compile(&request(1, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 1);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    let shown = done.int_field("pages");
    assert!(shown >= Some(1), "{done:?}");
    // the idle save panics (the engine thread ends): wait for its message,
    // not for the host's exit (after the fix it stays up for the compile)
    let t = Instant::now();
    loop {
        let err = std::fs::read_to_string(&err_path).unwrap_or_default();
        if err.contains("panicked") {
            assert!(err.contains("save:1"), "the save hook panicked: {err}");
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(120),
            "no save panic happened: {err}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // sent after the panic: accepted, then failed, then the host exits
    c.compile(&request(2, &proj, &out))
        .expect("the host took the second compile");
    let (ev, done) = events(&mut c, 2);
    assert!(
        matches!(ev.first(), Some(Event::Started(_))),
        "the second compile was accepted: {ev:?} {done:?}"
    );
    assert_eq!(done.str_field("status"), Some("failed"), "{done:?}");
    // the preview keeps the last good pages (#2130)
    assert_eq!(done.int_field("pages"), shown, "{done:?}");
    let status = exit_within(&mut h.child, 120);
    let err = std::fs::read_to_string(&err_path).unwrap_or_default();
    assert_eq!(
        status.and_then(|s| s.code()),
        Some(70),
        "the host did not exit as fatal: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A compile that `failed` keeps the pages the client shows (#2130): its
/// `DONE`'s `pages` is the last reported count, as the Classic host's
/// (`resident.rs`), and `typeset_pages` is 0. Before, `pages: 0` made the
/// app remove every page (`setCount(0, complete: true)`), so the preview
/// went blank until a later compile. (A failure the release builds can
/// make: an edit outside its file. The engine thread's death, debug
/// builds only, is `a_host_whose_engine_thread_dies_exits`.)
#[test]
fn a_failed_compile_keeps_the_pages_shown() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("keep");
    let three =
        "\\documentclass{article}\n\\begin{document}\na\\newpage b\\newpage c\n\\end{document}\n";
    let (proj, out) = project(&dir, three);
    let h = start(&dir);
    let alarm = deadline(h.child.id(), 600);
    let mut c = Client::connect(&h.sock).unwrap();
    let pages = |d: &Json| (d.int_field("pages"), d.int_field("typeset_pages"));
    c.compile(&request(1, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 1);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    assert_eq!(pages(&done), (Some(3), Some(3)), "{done:?}");
    let failing_in = |id: i64, main: &str| {
        let mut r = CompileRequest::new(id, proj.to_str().unwrap(), main);
        r.output_dir = Some(out.clone());
        r.edits = vec![flashtex_display_list::client::Edit {
            path: main.into(),
            offset: 1 << 20,
            delete: 0,
            insert: "x".into(),
        }];
        r
    };
    let failing = |id: i64| failing_in(id, "main.tex");
    c.compile(&failing(2)).unwrap();
    let (_, done) = events(&mut c, 2);
    assert_eq!(done.str_field("status"), Some("failed"), "{done:?}");
    assert_eq!(
        pages(&done),
        (Some(3), Some(0)),
        "the pages shown stay: {done:?}"
    );
    // a compile that ends sets the count; a later failure keeps that one
    std::fs::write(
        proj.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n",
    )
    .unwrap();
    c.compile(&request(3, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 3);
    assert_eq!(pages(&done), (Some(1), Some(1)), "{done:?}");
    c.compile(&failing(4)).unwrap();
    let (_, done) = events(&mut c, 4);
    assert_eq!(done.str_field("status"), Some("failed"), "{done:?}");
    assert_eq!(pages(&done), (Some(1), Some(0)), "{done:?}");
    // another document on the same connection: its own count, never
    // main.tex's (none yet), and main.tex's is still its own
    std::fs::write(proj.join("other.tex"), three).unwrap();
    c.compile(&failing_in(5, "other.tex")).unwrap();
    let (_, done) = events(&mut c, 5);
    assert_eq!(done.str_field("status"), Some("failed"), "{done:?}");
    assert_eq!(pages(&done), (Some(0), Some(0)), "{done:?}");
    c.compile(&failing(6)).unwrap();
    let (_, done) = events(&mut c, 6);
    assert_eq!(pages(&done), (Some(1), Some(0)), "{done:?}");
    drop(alarm);
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A PDF the disk cannot take (#1612, the Classic host's: a full disk,
/// then the next COMPILE seemed to hang) ends that compile with a `DONE`
/// that says so: `error`, with an error diagnostic naming the write (it
/// was a warning, and the app showed a compile with no PDF as recovered);
/// the host then serves the next COMPILE on the same connection. The PDF
/// is `/dev/full` (every write fails with ENOSPC); runs in the host's
/// process and in processes of their own.
#[cfg(target_os = "linux")]
#[test]
fn a_pdf_write_failure_leaves_the_host_serving() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    for inproc in ["1", "0"] {
        let dir = std::env::temp_dir().join(format!(
            "flashtex-host-diskfull-{}-{inproc}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let (proj, out) = project(&dir, DOC);
        let h = start_with(
            &dir,
            &[("FLASHTEX_UNICODE_INPROCESS", inproc)],
            &dir.join("host.err"),
        );
        let alarm = deadline(h.child.id(), 600);
        let mut c = Client::connect(&h.sock).unwrap();
        c.compile(&request(1, &proj, &out)).unwrap();
        let (_, done) = events(&mut c, 1);
        assert_eq!(done.str_field("status"), Some("ok"), "{inproc}: {done:?}");
        let pdf = PathBuf::from(&out).join("main.pdf");
        std::fs::remove_file(&pdf).unwrap();
        std::os::unix::fs::symlink("/dev/full", &pdf).unwrap();
        let mut r = request(2, &proj, &out);
        r.buffers = vec![(
            "main.tex".into(),
            DOC.replace("See section", "Read section"),
        )];
        c.compile(&r).unwrap();
        let (ev, done) = events(&mut c, 2);
        assert_eq!(
            done.str_field("status"),
            Some("error"),
            "{inproc}: {done:?}"
        );
        assert!(
            ev.iter().any(|e| matches!(e, Event::Diagnostic(j)
                if j.str_field("severity") == Some("error")
                    && j.str_field("message").is_some_and(|m| m.contains("writing")))),
            "{inproc}: the failed write, as an error: {ev:?}"
        );
        let _ = std::fs::remove_file(&pdf);
        let mut r = request(3, &proj, &out);
        r.buffers = vec![("main.tex".into(), DOC.into())];
        c.compile(&r).unwrap();
        let (_, done) = events(&mut c, 3);
        assert_eq!(done.str_field("status"), Some("ok"), "{inproc}: {done:?}");
        assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
        drop(alarm);
        c.bye().unwrap();
        drop(h);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A PDF FlashTeX's output refuses to write (`pdf::write` fails: here a
/// Type 1 font program that is not one) is no PDF either: the compile is
/// `error` with an error diagnostic, not a warning (the app showed it as
/// recovered). The project's own `cmr10.pfb`, found before TeX Live's, is
/// not a font.
#[test]
fn a_pdf_the_output_cannot_write_is_an_error() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-host-nopdf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (proj, out) = project(
        &dir,
        "\\documentclass{article}\n\\begin{document}\n\\font\\x=cmr10 \\x A\n\\end{document}\n",
    );
    std::fs::write(proj.join("cmr10.pfb"), b"not a Type 1 font\n").unwrap();
    let h = start(&dir);
    let alarm = deadline(h.child.id(), 600);
    let mut c = Client::connect(&h.sock).unwrap();
    c.compile(&request(1, &proj, &out)).unwrap();
    let (ev, done) = events(&mut c, 1);
    let errors: Vec<_> = ev
        .iter()
        .filter_map(|e| match e {
            Event::Diagnostic(j) if j.str_field("severity") == Some("error") => {
                j.str_field("message").map(str::to_string)
            }
            _ => None,
        })
        .collect();
    assert_eq!(done.str_field("status"), Some("error"), "{done:?} {ev:?}");
    assert!(
        errors.iter().any(|m| m.contains("CMR10")),
        "the refused PDF, as an error: {errors:?} {ev:?}"
    );
    drop(alarm);
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A CANCEL that names a compile already finished (or one never sent)
/// is dropped: it does not cancel a later compile that reuses the id.
#[test]
fn a_late_cancel_does_not_cancel_a_later_compile() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("latecancel");
    let (proj, out) = project(
        &dir,
        "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n",
    );
    let h = start(&dir);
    let alarm = deadline(h.child.id(), 600);
    let mut c = Client::connect(&h.sock).unwrap();
    c.compile(&request(7, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 7);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    c.cancel(7).unwrap(); // after its DONE
    c.cancel(99).unwrap(); // never sent
    c.compile(&request(7, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 7);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    drop(alarm);
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// However the host ends, its engine does not outlive it: the engine
/// watches the host's lifeline (`host/proc.rs`) and kills its group. (Runs
/// in processes of their own: an engine in the host's own process ends
/// with it.)
#[test]
fn no_engine_outlives_the_host() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    for (n, sig) in [(1, libc::SIGTERM), (2, libc::SIGKILL)] {
        let dir = scratch(&format!("orphan-{n}"));
        let (proj, out) = project(&dir, LOOP);
        let h = start_with(
            &dir,
            &[("FLASHTEX_UNICODE_INPROCESS", "0")],
            &dir.join("host.err"),
        );
        let mut c = Client::connect(&h.sock).unwrap();
        c.compile(&request(1, &proj, &out)).unwrap();
        let t = Instant::now();
        let kids = loop {
            let k = children_of(h.child.id());
            if !k.is_empty() {
                break k;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "no engine started");
            std::thread::sleep(Duration::from_millis(20));
        };
        // the engine is in its loop
        std::thread::sleep(Duration::from_millis(300));
        // SAFETY: kill(2) has no memory-safety preconditions.
        unsafe { libc::kill(h.child.id() as i32, sig) };
        let t = Instant::now();
        while kids.iter().any(|&k| alive(k)) {
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "signal {sig}: engine {kids:?} outlived the host"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(c);
        drop(h);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `[fonts]` (PROPOSAL.md §4.5): the manifest's text role replaces the
/// class's font, an `info` line says so (a name TeX cannot take is a
/// warning), and the document's own `\setmainfont` still wins.
#[test]
fn the_manifest_fonts_apply_and_the_document_wins() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("fonts");
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join(".git"), "").unwrap();
    std::fs::write(
        proj.join("flashtex.toml"),
        "[fonts]\ntext = \"texgyrepagella-regular.otf\"\nsans = \"bad}name\"\n",
    )
    .unwrap();
    let h = start(&dir);
    let mut c = Client::connect(&h.sock).unwrap();
    let out = dir.join("out");
    type Notes = Vec<(String, String)>;
    let mut fonts_of = |id: i64, doc: &str| -> (Vec<String>, Notes) {
        std::fs::write(proj.join("main.tex"), doc).unwrap();
        let mut r = CompileRequest::new(id, proj.to_str().unwrap(), "main.tex");
        r.output_dir = Some(out.to_string_lossy().into_owned());
        c.compile(&r).unwrap();
        let (ev, done) = events(&mut c, id);
        assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
        let mut fonts = vec![];
        let mut notes = vec![];
        for e in ev {
            match e {
                Event::Font(f) => fonts.push(f.info.str_field("ps_name").unwrap_or("").to_string()),
                Event::Diagnostic(j) if j.str_field("file") == Some("flashtex.toml") => {
                    notes.push((
                        j.str_field("severity").unwrap_or("").to_string(),
                        j.str_field("message").unwrap_or("").to_string(),
                    ))
                }
                _ => {}
            }
        }
        (fonts, notes)
    };
    let (fonts, notes) = fonts_of(
        1,
        "\\documentclass{article}\n\\begin{document}\nText.\n\\end{document}\n",
    );
    assert!(
        fonts.iter().any(|p| p == "TeXGyrePagella-Regular"),
        "{fonts:?}"
    );
    let applied = "FlashTeX [fonts]: \\setmainfont{texgyrepagella-regular.otf}";
    assert!(
        notes.contains(&("info".into(), applied.into())),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|(s, m)| s == "warning" && m.contains("fonts.sans")),
        "{notes:?}"
    );
    let log = std::fs::read_to_string(out.join("main.log")).unwrap();
    assert!(log.contains(applied), "the log says it");
    let (fonts, _) = fonts_of(
        2,
        "\\documentclass{article}\n\\usepackage{fontspec}\n\\setmainfont{texgyretermes-regular.otf}\n\\begin{document}\nText.\n\\end{document}\n",
    );
    assert!(
        fonts.iter().any(|p| p == "TeXGyreTermes-Regular"),
        "{fonts:?}"
    );
    assert!(
        !fonts.iter().any(|p| p == "TeXGyrePagella-Regular"),
        "{fonts:?}"
    );
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A host with `envs` set, its standard error in `err`.
fn start_with(dir: &Path, envs: &[(&str, &str)], err: &Path) -> Host {
    let sock = dir.join("h.sock");
    let child = Command::new(env!("CARGO_BIN_EXE_flashtex-host-unicode"))
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--once",
            "--accept-timeout",
            "600",
        ])
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .envs(envs.iter().copied())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(err).unwrap())
        .spawn()
        .unwrap();
    let t = Instant::now();
    while !sock.exists() {
        assert!(
            t.elapsed() < Duration::from_secs(600),
            "the host did not listen"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    Host { child, sock }
}

/// `--once`: a host whose starter goes while the formats are still made
/// ready (seconds, without a cache) goes too. It asked for its parent's id
/// only after that, so it took process 1 for its starter and stayed.
#[test]
fn a_host_goes_when_its_starter_went_before_it_listened() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("orphan");
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("h.sock");
    let out = Command::new("sh")
        .args([
            "-c",
            "\"$0\" --socket \"$1\" --once >/dev/null 2>&1 & echo $!; sleep 0.5",
        ])
        .arg(env!("CARGO_BIN_EXE_flashtex-host-unicode"))
        .arg(&sock)
        .env("FLASHTEX_FORMAT_CACHE_DIR", dir.join("formats"))
        .stderr(Stdio::null())
        .output()
        .unwrap();
    let pid = String::from_utf8(out.stdout).unwrap().trim().to_string();
    assert!(!sock.exists(), "the format was ready within half a second");
    let alive = || {
        Command::new("kill")
            .args(["-0", &pid])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    let t = Instant::now();
    let mut listened = None;
    while alive() {
        if sock.exists() {
            listened.get_or_insert_with(Instant::now);
        }
        // (once it listens it looks every 20 ms)
        let late = listened.is_some_and(|l| l.elapsed() > Duration::from_secs(20))
            || t.elapsed() > Duration::from_secs(600);
        if late {
            let _ = Command::new("kill").args(["-9", &pid]).status();
            panic!("the host outlived the process that started it");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!sock.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Hot spares (`host/spare.rs`): each run after the first takes the run
/// started ahead for it and writes what a run started then writes (the PDF
/// and the log, byte for byte, against a host without spares); a main file
/// whose first line becomes a `%&` line ends the spare instead, and a fresh
/// run does the compile.
#[test]
fn spares_stand_for_runs_only_while_what_they_read_is_unchanged() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("spares");
    // the PDF and the log after each of three compiles, and what the host said
    let run = |spares: &str| -> (Vec<(Vec<u8>, String)>, String) {
        // the same paths both times: the log names them
        let sub = dir.join("run");
        let _ = std::fs::remove_dir_all(&sub);
        let (proj, out) = project(&sub, DOC);
        let err = sub.join("host.err");
        let h = start_with(
            &sub,
            &[
                ("FLASHTEX_UNICODE_INPROCESS", "0"),
                ("FLASHTEX_UNICODE_SPARES", spares),
                ("FLASHTEX_UNICODE_SPARE_DEBUG", "1"),
            ],
            &err,
        );
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (id, text) in [
            (1, DOC.to_string()),
            (2, DOC.replace("See section", "Look at section")),
            (3, format!("%&xelatex\n{DOC}")),
        ] {
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text)];
            c.compile(&r).unwrap();
            let (_, done) = events(&mut c, id);
            assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
            let o = Path::new(&out);
            outs.push((
                std::fs::read(o.join("main.pdf")).unwrap(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
            ));
        }
        c.bye().unwrap();
        drop(h);
        let said = std::fs::read_to_string(&err).unwrap();
        (outs, said)
    };
    let (with, said) = run("1");
    let (without, said_without) = run("0");
    let fates: Vec<&str> = said
        .lines()
        .filter_map(|l| l.split_once(": spare "))
        .filter_map(|(_, f)| f.split_once(": ").map(|(_, why)| why))
        .collect();
    // compile 1's second pass and compile 2 take theirs; compile 3's main
    // file has a `%&` first line, so it runs afresh (one pass: the `.aux` is
    // unchanged)
    assert_eq!(
        fates,
        [
            "taken",
            "taken",
            "the format or the main file's first line changed",
        ],
        "{said}"
    );
    assert!(!said_without.contains(": spare "), "{said_without}");
    for (i, (a, b)) in with.iter().zip(&without).enumerate() {
        assert!(a.0 == b.0, "compile {}: the PDFs differ", i + 1);
        assert!(a.1 == b.1, "compile {}: the logs differ", i + 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spares follow the performance mode (protocol §6.9): none in Low Memory
/// (a spare holds about 200 MB), kept in Balanced, and a switch to Low
/// Memory ends the one there is.
#[test]
fn low_memory_keeps_no_spare() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("lowmem");
    let (proj, out) = project(&dir, DOC);
    let err = dir.join("host.err");
    let h = start_with(
        &dir,
        &[
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
            ("FLASHTEX_UNICODE_SPARE_DEBUG", "1"),
        ],
        &err,
    );
    let mut c = Client::connect_with(&h.sock, &[], Some("low-memory")).unwrap();
    let knobs = c.hello.get("profile").cloned().unwrap();
    assert_eq!(knobs.str_field("mode"), Some("low-memory"));
    assert_eq!(knobs.get("spare").and_then(Json::as_bool), Some(false));
    let compile = |c: &mut Client, id: i64| {
        c.compile(&request(id, &proj, &out)).unwrap();
        let (_, done) = events(c, id);
        assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    };
    compile(&mut c, 1);
    compile(&mut c, 2);
    let said = |e: &Path| std::fs::read_to_string(e).unwrap();
    assert!(!said(&err).contains(": spare "), "{}", said(&err));
    assert!(children_of(h.child.id()).is_empty(), "no spare waits");

    let switch = |c: &mut Client, mode: &str| -> Json {
        c.set_profile(mode).unwrap();
        loop {
            if let Event::Profile(j) = c.next_event().unwrap().expect("the host closed") {
                return j.get("profile").cloned().unwrap();
            }
        }
    };
    let knobs = switch(&mut c, "balanced");
    assert_eq!(knobs.get("spare").and_then(Json::as_bool), Some(true));
    compile(&mut c, 3);
    compile(&mut c, 4);
    assert!(said(&err).contains(": taken"), "{}", said(&err));
    assert_eq!(children_of(h.child.id()).len(), 1, "one spare waits");

    let knobs = switch(&mut c, "low-memory");
    assert_eq!(knobs.get("spare").and_then(Json::as_bool), Some(false));
    let t = Instant::now();
    while !children_of(h.child.id()).is_empty() {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "the spare outlived the switch to Low Memory"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A font file whose path is 256 bytes or longer: XDV keeps the path's
/// length in one byte (as XeTeX's), so the writer takes the engine's own
/// path (`page::Metrics::native_path`); before, its glyphs were dropped
/// without a word (a bundle cache under a long home directory).
#[test]
fn a_font_at_a_long_path_is_drawn() {
    let src = Path::new("/System/Library/Fonts/Supplemental/Georgia.ttf");
    if !texlive() || !src.is_file() {
        eprintln!("skipped: no TeX Live or no Georgia.ttf");
        return;
    }
    let dir = scratch("longpath");
    let mut fonts = dir.join("proj");
    while fonts.as_os_str().len() < 270 {
        fonts = fonts.join("a-rather-long-directory-name");
    }
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::copy(src, fonts.join("Georgia.ttf")).unwrap();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\
         \\setmainfont{{Georgia.ttf}}[Path={}/]\n\\begin{{document}}\nHello.\n\\end{{document}}\n",
        fonts.display()
    );
    let (proj, out) = project(&dir, &doc);
    let h = start(&dir);
    let mut c = Client::connect(&h.sock).unwrap();
    c.compile(&request(1, &proj, &out)).unwrap();
    let (ev, done) = events(&mut c, 1);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    let fonts: Vec<_> = ev
        .iter()
        .filter_map(|e| match e {
            Event::Font(f) => Some(f.info.str_field("ps_name").unwrap_or("").to_string()),
            _ => None,
        })
        .collect();
    assert!(fonts.iter().any(|p| p == "Georgia"), "{fonts:?}");
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// bibtex and makeindex are the engine's own ports (`host/proc.rs`,
/// `--run-tool flashtex:...`), so a bibliography and an index need no TeX
/// Live: their outputs equal TeX Live 2026's bibtex and makeindex on the
/// same document (fixtures/notex-tools, which `scripts/notex-host-check.sh`
/// checks for the pdfTeX host), and a follow-up compile reads them.
#[test]
fn bibtex_and_makeindex_are_built_in() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/notex-tools");
    let dir = scratch("tools");
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    for f in ["main.tex", "refs.bib"] {
        std::fs::copy(fx.join(f), proj.join(f)).unwrap();
    }
    let out = dir.join("out").to_string_lossy().into_owned();
    let h = start(&dir);
    let mut c = Client::connect(&h.sock).unwrap();
    let mut r = request(1, &proj, &out);
    r.external_tools = Some("auto".into());
    c.compile(&r).unwrap();
    // a DONE per compile (the first, then the follow-up the tools' outputs
    // ask for), and the rounds' end
    let mut ev = vec![];
    loop {
        let e = c.next_event().unwrap().expect("the host closed");
        let end = matches!(&e, Event::Tool(j) if j.str_field("event") == Some("settled"));
        if let Event::Done(j) = &e {
            assert_eq!(j.str_field("status"), Some("ok"), "{j:?}");
        }
        ev.push(e);
        if end {
            break;
        }
    }
    assert!(
        ev.iter().filter(|e| matches!(e, Event::Done(_))).count() >= 2,
        "no follow-up compile"
    );
    // a client drops the first compile's messages at the second's start
    // (spec §6.4: `"cause": "tools"`, in `STARTED` as in `DONE`)
    let causes = |of: fn(&Event) -> Option<&Json>| -> Vec<Option<String>> {
        (ev.iter().filter_map(of))
            .map(|j| j.str_field("cause").map(String::from))
            .collect()
    };
    let started = causes(|e| match e {
        Event::Started(j) => Some(j),
        _ => None,
    });
    let done = causes(|e| match e {
        Event::Done(j) => Some(j),
        _ => None,
    });
    assert_eq!(started, done);
    assert_eq!(started[0], None);
    assert!(started[1..].iter().all(|c| c.as_deref() == Some("tools")));
    // the tools run after the first pass, not after the `.aux` has settled
    let passes: Vec<Option<i64>> = (ev.iter())
        .filter_map(|e| match e {
            Event::Done(j) => Some(j.int_field("passes")),
            _ => None,
        })
        .collect();
    assert_eq!(passes, [Some(1), Some(2)]);
    let ran: Vec<(String, String)> = ev
        .iter()
        .filter_map(|e| match e {
            Event::Tool(j) if j.str_field("event") == Some("done") => Some((
                j.str_field("tool").unwrap_or("").to_string(),
                j.str_field("status").unwrap_or("").to_string(),
            )),
            _ => None,
        })
        .collect();
    for tool in ["bibtex", "makeindex"] {
        assert!(
            ran.iter().any(|(t, s)| t == tool && s == "ok"),
            "{tool} did not run cleanly: {ran:?}"
        );
    }
    for name in ["main.bbl", "main.blg", "main.ind", "main.ilg"] {
        let got = std::fs::read(Path::new(&out).join(name)).unwrap();
        let want = std::fs::read(fx.join("expected").join(name)).unwrap();
        assert!(got == want, "{name} differs from TeX Live's");
    }
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compiles in the host's own process (`crate::resident`; from the second
/// run on, from the state kept where the format is loaded, and an edit after
/// the preamble from S₀) write what runs in processes of their own write,
/// byte for byte: the PDF, the log and the `.aux`, over two passes, an edit
/// in the body, a preamble edit, an error, a fatal error (the engine
/// recovers from it) and an edit back; the same in Low Memory, whose
/// checkpoints are thinned to a tight budget (here to nothing but the
/// pinned ones: `FLASHTEX_BUDGET=1`), without S₀ (`FLASHTEX_UNICODE_S0=0`)
/// and without the kept state (`FLASHTEX_UNICODE_FORMAT_POINT=0`).
#[test]
fn compiles_in_the_host_process_write_what_runs_of_their_own_write() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("inproc");
    let texts = [
        DOC.to_string(),
        DOC.replace("See section", "Look at section"),
        DOC.replace("See section", "Look at section").replace(
            "\\begin{document}",
            "\\newcommand\\later{x}\n\\begin{document}",
        ),
        DOC.replace("See section", "\\undefinedmacro See"),
        DOC.replace("See section", "\\input{no-such-file} See"),
        DOC.to_string(),
    ];
    type Outs = Vec<(String, Vec<u8>, String, String, String)>;
    let run = |envs: &[(&str, &str)], profile: Option<&str>| -> Outs {
        // the same paths every time: the log names them
        let sub = dir.join("run");
        let _ = std::fs::remove_dir_all(&sub);
        let (proj, out) = project(&sub, DOC);
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect_with(&h.sock, &[], profile).unwrap();
        let mut outs = vec![];
        for (i, text) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (_, done) = events(&mut c, id);
            let o = Path::new(&out);
            outs.push((
                done.str_field("status").unwrap_or("").to_string(),
                std::fs::read(o.join("main.pdf")).unwrap_or_default(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
                std::fs::read_to_string(o.join("main.aux")).unwrap_or_default(),
                // where the compile's first run started
                done.get("starts")
                    .and_then(Json::as_array)
                    .and_then(|a| a.first())
                    .and_then(|s| s.as_str())
                    .unwrap_or("")
                    .to_string(),
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run(&[("FLASHTEX_UNICODE_INPROCESS", "0")], None);
    let statuses: Vec<&str> = own.iter().map(|o| o.0.as_str()).collect();
    assert_eq!(statuses, ["ok", "ok", "ok", "error", "error", "ok"]);
    let no_point = [("FLASHTEX_UNICODE_FORMAT_POINT", "0")];
    let no_s0 = [("FLASHTEX_UNICODE_S0", "0")];
    let tiny = [("FLASHTEX_BUDGET", "1")];
    for (what, envs, profile) in [
        ("in process", &[][..], None),
        ("in process, Low Memory", &tiny[..], Some("low-memory")),
        ("in process, no S0", &no_s0[..], None),
        ("in process, no kept state", &no_point[..], None),
    ] {
        let got = run(envs, profile);
        for (i, (a, b)) in got.iter().zip(&own).enumerate() {
            assert_eq!(a.0, b.0, "{what}: compile {}: the status", i + 1);
            assert!(a.1 == b.1, "{what}: compile {}: the PDFs differ", i + 1);
            assert_eq!(a.2, b.2, "{what}: compile {}: the logs differ", i + 1);
            assert_eq!(a.3, b.3, "{what}: compile {}: the .aux differs", i + 1);
        }
        let starts: Vec<&str> = got.iter().map(|o| o.4.as_str()).collect();
        if what == "in process" || what == "in process, Low Memory" {
            // the body edits go on from S₀; the preamble edits (one, then
            // its removal) run from the format and take a new S₀; the fatal
            // error's second pass read the `.aux` its first pass left, and
            // its S₀ stands for the edit back
            assert_eq!(
                starts,
                ["fresh", "s0", "format", "format", "s0", "s0"],
                "{what}"
            );
        } else if what == "in process, no S0" {
            assert_eq!(
                starts,
                ["fresh", "format", "format", "format", "format", "format"],
                "{what}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// S₀ is taken at the real `\begin{document}`, not where a package expanded
/// `\document` into a new definition to patch it (bidi does, for
/// polyglossia's right-to-left languages): an edit in the preamble after
/// the patch runs from the format, a body edit goes on from S₀, and every
/// compile writes what a run of its own writes.
#[test]
fn s0_is_not_taken_where_document_is_patched() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("patch");
    let doc = "\\documentclass{article}\n\\makeatletter\n\\expandafter\\def\\expandafter\\document\\expandafter{\\document\\relax}\n\\makeatother\n\\newcommand\\later{late}\n\\begin{document}\nA body, \\later.\n\\end{document}\n";
    let texts = [
        doc.to_string(),
        doc.replace("A body", "The body"),
        doc.replace("{late}", "{later}"),
    ];
    let run = |envs: &[(&str, &str)]| -> Vec<(Vec<u8>, String, String)> {
        let sub = dir.join("run");
        let _ = std::fs::remove_dir_all(&sub);
        let (proj, out) = project(&sub, doc);
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, text) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (_, done) = events(&mut c, id);
            let o = Path::new(&out);
            outs.push((
                std::fs::read(o.join("main.pdf")).unwrap_or_default(),
                std::fs::read_to_string(o.join("main.log")).unwrap_or_default(),
                done.get("starts")
                    .and_then(Json::as_array)
                    .and_then(|a| a.first())
                    .and_then(|s| s.as_str())
                    .unwrap_or("")
                    .to_string(),
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run(&[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    let got = run(&[]);
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert!(a.0 == b.0, "compile {}: the PDFs differ", i + 1);
        assert_eq!(a.1, b.1, "compile {}: the logs differ", i + 1);
    }
    let starts: Vec<&str> = got.iter().map(|o| o.2.as_str()).collect();
    assert_eq!(starts, ["fresh", "s0", "format"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Keys typed after a heading was changed, while the pass that takes up the
/// new `.aux` typesets everything again: each stops it and goes on from
/// beside itself, not from the format, and once they stop the new `.aux` is
/// taken up all the same, also where they left the text as it was. (hyperref
/// reads the size of its `.out` before it writes the file, and after.)
#[test]
fn a_key_does_not_wait_for_the_pass_that_reads_a_new_aux() {
    keys_while_a_new_aux_is_read("aux-waits", false);
}

/// The same in a document opened again from its persisted S₀, whose engine
/// has no point after the format load: the pass has an engine of its own.
#[test]
fn a_key_after_a_reopen_does_not_wait_for_that_pass() {
    keys_while_a_new_aux_is_read("aux-waits-reopened", true);
}

fn keys_while_a_new_aux_is_read(name: &str, reopened: bool) {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch(name);
    let para = "Words and more words that fill the page, again and again. ".repeat(60);
    let doc = |heading: &str, key: &str| {
        let body: String = (1..=120)
            .map(|i| {
                let (h, k) = match i {
                    60 => (heading, ""),
                    90 => ("Same", key),
                    _ => ("Same", ""),
                };
                format!("\\section{{{h}}}\\label{{s{i}}}\nPart{k} {i}. {para}\n\n")
            })
            .collect();
        format!(
            "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\usepackage{{hyperref}}\n\
             \\InputIfFileExists{{main.pre}}{{}}{{}}\\newwrite\\w\n\\begin{{document}}\n\
             See \\nameref{{s60}}.\n\\tableofcontents\n{body}\\immediate\\openout\\w=main.pre \
             \\immediate\\write\\w{{\\string\\def\\string\\was{{{heading}}}}}\\end{{document}}\n"
        )
    };
    let (proj, out) = project(&dir, &doc("Same", ""));
    let files = || ["pdf", "aux", "toc"].map(|e| std::fs::read(format!("{out}/main.{e}")).ok());
    let cache = dir.join("cache").to_string_lossy().into_owned();
    let env = |inproc: &'static str| {
        let mut e = vec![
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", inproc),
            ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
        ];
        if reopened {
            e.push(("FLASHTEX_S0_CACHE", &cache));
        }
        e
    };
    let log = dir.join("host.err");
    let starts = || -> Vec<String> {
        let notes = std::fs::read_to_string(&log).unwrap_or_default();
        let starts = notes
            .lines()
            .filter_map(|l| l.strip_prefix("[conv] start "));
        (starts.filter_map(|l| l.split(',').next()))
            .map(str::to_string)
            .collect()
    };
    let send = |c: &mut Client, id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.incremental = true;
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
    };
    let open = || {
        let h = start_with(&dir, &env("1"), &log);
        let mut c = Client::connect(&h.sock).unwrap();
        send(&mut c, 1, &doc("Same", ""));
        assert_eq!(events(&mut c, 1).1.str_field("status"), Some("ok"));
        (h, c)
    };
    let (mut h, mut c) = open();
    if reopened {
        c.bye().unwrap();
        // (it ends once S₀ is written)
        let t = Instant::now();
        while h.child.try_wait().unwrap().is_none() {
            assert!(t.elapsed() < Duration::from_secs(120), "still running");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(h);
        (h, c) = open();
        assert_eq!(starts(), ["s0: page 0"]);
    }
    let whole = if reopened {
        "fresh: page 0"
    } else {
        "format: page 0"
    };
    let first = starts().len();
    // (the client's pages; page 1 names the heading)
    let mut held = HeldPages { pages: vec![] };
    let mut firsts = vec![];
    let mut next = |c: &mut Client| {
        let e = c.next_event().unwrap().expect("the host closed");
        if held.one(&e) == Some(0) {
            firsts.push(held.pages[0]);
        }
        e
    };
    let mut from = starts().len();
    send(&mut c, 2, &doc("Other", ""));
    for (id, key) in [(3, "x"), (4, "xy"), (5, "")] {
        // the pass from the format that reads the heading's new `.aux`
        while !starts()[from..].iter().any(|s| s == whole) {
            let e = next(&mut c);
            assert!(!matches!(e, Event::Done(_)), "{e:?}");
        }
        from = starts().len();
        send(&mut c, id, &doc("Other", key));
        let status = loop {
            if let Event::Done(j) = next(&mut c) {
                break j.str_field("status").map(str::to_string);
            }
        };
        assert_eq!(status.as_deref(), Some("cancelled"));
    }
    let done = loop {
        if let Event::Done(j) = next(&mut c) {
            break j;
        }
    };
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    // (a key does not send page 1 again as it was)
    firsts.dedup();
    assert_eq!(firsts.len(), 1, "{firsts:?}");
    let got = files();
    c.bye().unwrap();
    drop(h);
    // (after each whole pass but the first compile's: a key)
    let starts = starts();
    let after = starts.iter().skip(first).skip_while(|s| *s != whole);
    let keys: Vec<&String> = after.filter(|s| *s != whole).collect();
    assert!(keys.len() >= 3, "{starts:?}");
    let pages = |s: &str| s.strip_prefix("page: page ")?.parse::<usize>().ok();
    assert!(
        keys.iter().all(|s| pages(s).is_some_and(|p| p > 30)),
        "{starts:?}"
    );

    let _ = std::fs::remove_dir_all(&out);
    let h = start_with(&dir, &env("0"), &dir.join("fresh.err"));
    let mut c = Client::connect(&h.sock).unwrap();
    send(&mut c, 1, &doc("Other", ""));
    assert_eq!(events(&mut c, 1).1.str_field("status"), Some("ok"));
    let want = files();
    c.bye().unwrap();
    drop(h);
    for (n, (g, w)) in ["PDF", ".aux", ".toc"].iter().zip(got.iter().zip(&want)) {
        assert!(
            g.is_some() && g == w,
            "the {n} differs from a fresh compile's"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A run stopped after it went over to the last one's pages, before the
/// document's end writes a file the preamble reads (beamer's `.nav`): the
/// next key goes on from a page. The file, not opened again by that run, was
/// taken for one another program had changed, and every page went.
#[test]
fn a_key_after_a_run_stopped_before_the_end_writes_its_files() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("stopped-at-end");
    let para = "Words and more words that fill the page, again and again. ".repeat(60);
    let doc = |heading: &str, key: &str| {
        let body: String = (1..=40)
            .map(|i| {
                let title = if i == 30 { heading } else { "Same" };
                let key = if i == 20 { key } else { "" };
                format!("\\section{{{title}}}\\label{{s{i}}}\n{para}{key}\n\n{para}\n\n")
            })
            .collect();
        format!(
            "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\usepackage{{hyperref}}\n\\InputIfFileExists{{main.pre}}{{}}{{}}\n\
             \\newwrite\\w \\newcount\\n\n\\begin{{document}}\n\
             See \\nameref{{s30}}.\n\\tableofcontents\n{body}\\clearpage\n\
             \\loop\\setbox0\\hbox{{a}}\\ifnum\\n<1000000 \\advance\\n1 \\repeat\n\
             \\immediate\\openout\\w=main.pre \\immediate\\write\\w{{\\string\\def\\string\\was{{{heading}}}}}\n\
             \\end{{document}}\n"
        )
    };
    let (proj, out) = project(&dir, &doc("Same", ""));
    let env = [
        ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
        ("FLASHTEX_UNICODE_INPROCESS", "1"),
        ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
    ];
    let log = dir.join("host.err");
    // (the notes of a kind since the first `n`)
    let notes = |kind: &str, n: usize| -> Vec<String> {
        let text = std::fs::read_to_string(&log).unwrap();
        let of = text.lines().filter_map(|l| l.strip_prefix(kind));
        of.skip(n).map(str::to_string).collect()
    };
    let wait = |kind: &str, n: usize, what: &str| {
        let t = Instant::now();
        while !notes(kind, n).iter().any(|l| l.starts_with(what)) {
            assert!(t.elapsed() < Duration::from_secs(120), "no {kind}{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let (start, jumped) = ("[conv] start ", "[conv] jumped at page ");
    let h = start_with(&dir, &env, &log);
    let mut c = Client::connect(&h.sock).unwrap();
    let mut typist = c.canceller().unwrap();
    let mut send = |id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.incremental = true;
        r.buffers = vec![("main.tex".into(), text.to_string())];
        typist.compile(&r).unwrap();
    };
    send(1, &doc("Same", ""));
    assert_eq!(events(&mut c, 1).1.str_field("status"), Some("ok"));
    // (another thread reads the pages, or the host waits for that)
    let reader = std::thread::spawn(move || {
        assert_eq!(events(&mut c, 4).1.str_field("status"), Some("ok"));
        c.bye().unwrap();
    });
    let n = notes(start, 0).len();
    send(2, &doc("Other", ""));
    // the pass that reads what the heading's run wrote
    wait(start, n, "format");
    let n = notes(jumped, 0).len();
    send(3, &doc("Other", "x"));
    wait(jumped, n, "");
    let n = notes(start, 0).len();
    send(4, &doc("Other", "xy"));
    wait(start, n, "");
    let next = notes(start, n);
    reader.join().unwrap();
    drop(h);
    assert!(next[0].starts_with("page"), "{next:?}");
}

/// A persisted S₀ (`--s0-cache`, `crate::s0file`): a host saves the
/// document's S₀ after its compile; a new host whose document was edited
/// in its body while closed goes on from it (no format, no preamble), and
/// writes what a from-scratch compile of the same directory writes (the
/// PDF, the log and the `.aux`, byte for byte); a font file the preamble
/// loaded, changed while closed, refuses it (from the start), and the
/// output is again a from-scratch compile's.
#[test]
fn a_reopened_document_goes_on_from_its_persisted_s0() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let find = |n: &str| {
        flashtex_engine::system::find_file(n, flashtex_engine::resolver::Format::OpenType)
            .expect("Latin Modern (TeX Live)")
    };
    let dir = scratch("reopen");
    let doc = "\\documentclass{article}\n\\usepackage{fontspec}\n\\font\\mine=\"[myfont.otf]\" at 11pt\n\\begin{document}\n\\section{One}\\label{one}\n{\\mine Our own font, ffi.} See section~\\ref{one}.\n\\end{document}\n";
    let (proj, out) = project(&dir, doc);
    // (the bytes, not `fs::copy`, which keeps the source's mode: TeX Live's
    // files are read-only in a Nix store, and the copy is overwritten below)
    let put_font = |name: &str| {
        std::fs::write(proj.join("myfont.otf"), std::fs::read(find(name)).unwrap()).unwrap()
    };
    put_font("lmroman10-regular.otf");
    let cache = dir.join("cache");
    let cache_s = cache.to_string_lossy().into_owned();
    let with_cache = [
        ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
        ("FLASHTEX_S0_CACHE", cache_s.as_str()),
    ];
    let scratch = [
        ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
        ("FLASHTEX_UNICODE_INPROCESS", "0"),
    ];
    let outs = |o: &Path| -> Vec<Vec<u8>> {
        ["main.pdf", "main.log", "main.aux"]
            .iter()
            .map(|n| std::fs::read(o.join(n)).unwrap_or_default())
            .collect()
    };
    // one compile by a new host; the host ends (and its S₀ is written)
    let compile = |envs: &[(&str, &str)], tag: &str| -> (String, String, Vec<Vec<u8>>) {
        let h = start_with(&dir, envs, &dir.join(format!("{tag}.err")));
        let mut c = Client::connect(&h.sock).unwrap();
        c.compile(&request(1, &proj, &out)).unwrap();
        let (_, done) = events(&mut c, 1);
        c.bye().unwrap();
        let mut h = h;
        let t = Instant::now();
        while h.child.try_wait().unwrap().is_none() {
            assert!(
                t.elapsed() < Duration::from_secs(120),
                "the host did not end"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let start = done
            .get("starts")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        (
            done.str_field("status").unwrap_or("").to_string(),
            start,
            outs(Path::new(&out)),
        )
    };
    // a compile by a host with the cache, and the same from scratch from
    // the same output directory
    let against_scratch = |what: &str| -> String {
        let o = Path::new(&out);
        let before: Vec<(PathBuf, Vec<u8>)> = std::fs::read_dir(o)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
            .collect();
        let (status, start, got) = compile(&with_cache, what);
        let _ = std::fs::remove_dir_all(o);
        std::fs::create_dir_all(o).unwrap();
        for (p, b) in &before {
            std::fs::write(p, b).unwrap();
        }
        let (rstatus, _, want) = compile(&scratch, &format!("{what}-ref"));
        assert_eq!(status, rstatus, "{what}: the status");
        for (n, (a, b)) in ["PDF", "log", ".aux"].iter().zip(got.iter().zip(&want)) {
            assert!(
                a == b,
                "{what}: the {n} differs from a from-scratch compile's"
            );
        }
        start
    };
    let (status, _, _) = compile(&with_cache, "first");
    assert_eq!(status, "ok");
    let mut saved: Vec<_> = std::fs::read_dir(&cache)
        .expect("the S0 cache")
        .map(|e| e.unwrap().path())
        .collect();
    saved.sort_by_key(|p| p.extension().map(|e| e.to_os_string()));
    let size = |p: &Path| std::fs::metadata(p).unwrap().len();
    // S₀, and the base it is a delta against (the state after the format
    // load, made from the format point)
    assert!(
        saved.len() == 2
            && saved[0].extension().is_some_and(|e| e == "xs0")
            && saved[1].extension().is_some_and(|e| e == "xs0base"),
        "one S0 and its base saved: {saved:?}"
    );
    assert!(
        size(&saved[0]) * 4 < size(&saved[1]),
        "S0 holds what differs from its base: {} and {} bytes",
        size(&saved[0]),
        size(&saved[1])
    );
    // edited in its body while closed: from S₀
    std::fs::write(
        proj.join("main.tex"),
        doc.replace("See section", "Added while closed. See section"),
    )
    .unwrap();
    assert_eq!(against_scratch("body"), "s0", "a body edit goes on from S0");
    // its font file changed while closed: S₀ refused
    put_font("lmroman12-regular.otf");
    assert_eq!(
        against_scratch("font"),
        "fresh",
        "a changed font file refuses S0"
    );
    // its base gone while closed: S₀ refused; that run makes the base and
    // S₀ again, and the next goes on from them
    std::fs::remove_file(&saved[1]).unwrap();
    assert_eq!(against_scratch("no base"), "fresh", "no base refuses S0");
    assert!(saved[1].is_file(), "the base is made again");
    assert_eq!(against_scratch("base again"), "s0", "the new base serves");
    // a base cut short while closed: S₀ refused; the run's save makes the
    // base again in its place (rather than saving S₀ whole), and collects
    // a base of no S₀ older than a day (not a recent one)
    let stale = cache.join("0000000000000000000000000000dead.xs0base");
    let recent = cache.join("0000000000000000000000000000beef.xs0base");
    for b in [&stale, &recent] {
        std::fs::write(b, b"an old base").unwrap();
    }
    std::fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 3600))
        .unwrap();
    let whole = size(&saved[1]);
    std::fs::File::options()
        .write(true)
        .open(&saved[1])
        .unwrap()
        .set_len(whole / 2)
        .unwrap();
    assert_eq!(
        against_scratch("cut base"),
        "fresh",
        "a cut base refuses S0"
    );
    assert_eq!(size(&saved[1]), whole, "the base is made again");
    assert!(
        size(&saved[0]) * 4 < whole,
        "S0 is saved against the new base, not whole: {} bytes",
        size(&saved[0])
    );
    assert!(!stale.exists(), "the stale base is collected");
    assert!(recent.exists(), "a recent base is kept");
    assert_eq!(
        against_scratch("base made again"),
        "s0",
        "the base made again serves"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// #2058: a persisted S₀ is not opened under another configuration than
/// its run's, with the same command line: an environment variable kpathsea
/// reads for a setting (`max_print_line`, which a run takes at its start
/// and S₀ holds). A host opened with it set runs from the start and writes
/// what a from-scratch compile with it writes; without `Key::check_config`
/// it went on from S₀ (the log wrapped at the old width). A control with
/// nothing changed goes on from S₀.
#[test]
fn a_persisted_s0_is_not_opened_under_another_environment() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("s0env");
    let doc = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\\section{One}\\label{one}\nSome words, ffi. See section~\\ref{one}.\n\\typeout{A line longer than seventy-nine characters, so that the log wraps it where max_print_line says.}\n\\end{document}\n";
    let (proj, out) = project(&dir, doc);
    let cache = dir.join("cache");
    let cache_s = cache.to_string_lossy().into_owned();
    // one compile by a new host with `envs`; the host ends (and its S₀ is
    // written); its start and outputs
    let compile = |envs: &[(&str, &str)], tag: &str| -> (String, String, Vec<Vec<u8>>) {
        let h = start_with(&dir, envs, &dir.join(format!("{tag}.err")));
        let mut c = Client::connect(&h.sock).unwrap();
        c.compile(&request(1, &proj, &out)).unwrap();
        let (_, done) = events(&mut c, 1);
        c.bye().unwrap();
        let mut h = h;
        let t = Instant::now();
        while h.child.try_wait().unwrap().is_none() {
            assert!(
                t.elapsed() < Duration::from_secs(120),
                "the host did not end"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let start = done
            .get("starts")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        let got = ["main.pdf", "main.log", "main.aux"]
            .iter()
            .map(|n| std::fs::read(Path::new(&out).join(n)).unwrap_or_default())
            .collect();
        (
            done.str_field("status").unwrap_or("").to_string(),
            start,
            got,
        )
    };
    let base = [
        ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
        ("FLASHTEX_S0_CACHE", cache_s.as_str()),
    ];
    let (status, _, _) = compile(&base, "first");
    assert_eq!(status, "ok");
    let (_, start, _) = compile(&base, "control");
    assert_eq!(start, "s0", "the control goes on from S0");
    let wide: Vec<(&str, &str)> = base
        .iter()
        .copied()
        .chain([("max_print_line", "200")])
        .collect();
    let (status, start, got) = compile(&wide, "wide");
    assert_eq!(status, "ok");
    assert_eq!(
        start, "fresh",
        "another max_print_line refuses the stored S0"
    );
    let (_, _, want) = compile(
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
            ("max_print_line", "200"),
        ],
        "wide-ref",
    );
    for (n, (a, b)) in ["PDF", "log", ".aux"].iter().zip(got.iter().zip(&want)) {
        assert!(a == b, "the {n} differs from a from-scratch compile's");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A persisted S₀ is saved when the engine is idle (`host::inproc`,
/// `Engine::save_pending`): a keystroke right after a cold compile runs
/// first. The file then written is the one a save made at once writes,
/// byte for byte (what it holds besides S₀'s words is taken when the save
/// is asked for; S₀'s words are a checkpoint's).
#[test]
fn an_s0_saved_after_a_keystroke_is_the_one_saved_at_once() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("s0later");
    let doc = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\\section{One}\\label{one}\nSome words, ffi. See section~\\ref{one}.\n\n\\end{document}\n";
    let (proj, out) = project(&dir, doc);
    // the S₀ file in `cache` after one host's compiles of `texts` (each in
    // the editor's buffer, one right after the other)
    let saved = |cache: &Path, texts: &[&str], tag: &str| -> Vec<u8> {
        let _ = std::fs::remove_dir_all(&out);
        let cache_s = cache.to_string_lossy().into_owned();
        let h = start_with(
            &dir,
            &[
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_S0_CACHE", cache_s.as_str()),
                // (no save before the second compile: it comes at once)
                ("FLASHTEX_UNICODE_SAVE_IDLE_MS", "3000"),
                // (no signature is racy: a stat signature's `racy` word says
                // whether it was taken within 2 s of its file's times, so
                // it depends on how long the runs took, not on what the
                // save holds; the `.aux`'s one in S₀'s key was 1 at once
                // and 0 after the keystroke on a loaded PC, #2528)
                ("FLASHTEX_RACY_MS", "0"),
            ],
            &dir.join(format!("{tag}.err")),
        );
        let mut c = Client::connect(&h.sock).unwrap();
        for (i, t) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), t.to_string())];
            c.compile(&r).unwrap();
            let (_, done) = events(&mut c, id);
            assert_eq!(done.str_field("status"), Some("ok"), "{tag}: compile {id}");
        }
        c.bye().unwrap();
        let mut h = h;
        let t = Instant::now();
        while h.child.try_wait().unwrap().is_none() {
            assert!(
                t.elapsed() < Duration::from_secs(120),
                "the host did not end"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(cache)
            .expect("the S0 cache")
            .map(|e| e.unwrap().path())
            .collect();
        // (the S₀ first, then its base)
        files.sort_by_key(|p| p.extension().is_some_and(|e| e == "xs0base"));
        assert!(
            files.len() == 2
                && files[0].extension().is_some_and(|e| e == "xs0")
                && files[1].extension().is_some_and(|e| e == "xs0base"),
            "{tag}: one S0 and its base saved: {files:?}"
        );
        // (each cache has a base of its own, and a base's identity is a
        // nonce of the file written: S₀ refers to it, so it is masked
        // here; the nonce follows the base's magic)
        let base = std::fs::read(&files[1]).unwrap();
        let magic = b"flashtex xetex S0 base v2";
        let at = base
            .windows(magic.len())
            .position(|w| w == magic)
            .expect("the base's magic")
            + magic.len();
        let nonce = &base[at..at + 16];
        let mut s0 = std::fs::read(&files[0]).unwrap();
        let refs: Vec<usize> = s0
            .windows(16)
            .enumerate()
            .filter(|(_, w)| *w == nonce)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(refs.len(), 1, "{tag}: S0 refers to its base once");
        s0[refs[0]..refs[0] + 16].fill(0);
        // (the seal, a hash of the whole file, goes with the nonce)
        s0.truncate(s0.len() - flashtex_engine::persist::SEAL);
        s0
    };
    // where two files differ: the header's length, the first differing
    // byte, and the differing 16 KiB blocks after the header
    let diff = |a: &[u8], b: &[u8]| -> String {
        let head = u64::from_le_bytes(a[..8].try_into().unwrap()) as usize + 8;
        let first = a.iter().zip(b).position(|(x, y)| x != y);
        let blocks: Vec<usize> = (0..a.len().min(b.len()).div_ceil(16384))
            .filter(|&k| {
                let r = k * 16384..((k + 1) * 16384).min(a.len()).min(b.len());
                a[r.clone()] != b[r]
            })
            .collect();
        // (the bytes around the first difference, as text)
        let around = |x: &[u8]| -> String {
            first.map_or(String::new(), |f| {
                String::from_utf8_lossy(&x[f.saturating_sub(48)..(f + 48).min(x.len())])
                    .escape_debug()
                    .to_string()
            })
        };
        format!(
            "{} and {} bytes, header {head} bytes, first difference at {first:?}, {} blocks differ: {:?}; around it: {:?} vs {:?}",
            a.len(),
            b.len(),
            blocks.len(),
            &blocks[..blocks.len().min(20)],
            around(a),
            around(b)
        )
    };
    let at_once = saved(&dir.join("cache-a"), &[doc], "at-once");
    // Two hosts that save at once write the same file but for the stat
    // signatures S₀'s key holds of the files it read (`StatSig`: the
    // `.aux` the first pass wrote has times of its own in each host).
    // Those bytes (times and inode numbers, within the header), each with
    // the 7 on either side (a signature's field is 8 bytes), are the only
    // ones a deferred save may differ in.
    let again = saved(&dir.join("cache-c"), &[doc], "at-once-again");
    assert_eq!(at_once.len(), again.len(), "two hosts' S0 files' sizes");
    let head = u64::from_le_bytes(at_once[..8].try_into().unwrap()) as usize + 8;
    let mut volatile = vec![false; at_once.len()];
    let mut differ = 0;
    for p in (0..at_once.len()).filter(|&p| at_once[p] != again[p]) {
        differ += 1;
        volatile[p.saturating_sub(7)..(p + 8).min(at_once.len())].fill(true);
        assert!(
            p < head,
            "two hosts' S0 files differ past the header: {}",
            diff(&at_once, &again)
        );
    }
    assert!(
        differ <= 256,
        "two hosts' S0 files differ in {differ} bytes: {}",
        diff(&at_once, &again)
    );
    let edited = doc.replace("Some words", "Some more words");
    let later = saved(&dir.join("cache-b"), &[doc, &edited], "later");
    // (the first byte that differs and is not volatile, with the three
    // files' bytes around it, in hex)
    let hex = |x: &[u8], p: usize| -> String {
        x[p.saturating_sub(56)..(p + 24).min(x.len())]
            .chunks(8)
            .map(|c| c.iter().map(|b| format!("{b:02x}")).collect::<String>())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let unmasked =
        (0..at_once.len().min(later.len())).find(|&p| !volatile[p] && at_once[p] != later[p]);
    assert!(
        at_once.len() == later.len() && unmasked.is_none(),
        "the S0 saved after a keystroke differs from the one saved at once: {}; \
         first byte not volatile: {unmasked:?}{}",
        diff(&at_once, &later),
        unmasked.map_or(String::new(), |p| format!(
            "\n at once: {}\n again:   {}\n later:   {}",
            hex(&at_once, p),
            hex(&again, p),
            hex(&later, p)
        ))
    );
    let log = std::fs::read_to_string(dir.join("later.err")).unwrap_or_default();
    assert!(log.contains("\"saved_s0\""), "the save was made: {log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lane mem-1: a fresh run's zero pages (tables `initialize` cleared that
/// the format leaves empty, about 80 MB of a xeCJK report) are given back
/// after the S₀ save the run asks for, not before it: the save reads every
/// chunk the run wrote, and on macOS reading a page given back maps a
/// fresh zeroed page into the process again, so the save brought them all
/// back until the host ended. The space's resident bytes after the save
/// (the next run's `[memstat]` line) are below those right after the fresh
/// run.
#[test]
fn a_fresh_runs_zero_pages_stay_given_back_after_the_s0_save() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("zeropages");
    let doc = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\\section{One}\\label{one}\nSome words, ffi. See section~\\ref{one}.\n\n\\end{document}\n";
    let (proj, out) = project(&dir, doc);
    let cache = dir.join("cache");
    let cache_s = cache.to_string_lossy().into_owned();
    let err = dir.join("h.err");
    let h = start_with(
        &dir,
        &[
            ("FLASHTEX_S0_CACHE", cache_s.as_str()),
            ("FLASHTEX_UNICODE_MEMSTAT", "1"),
        ],
        &err,
    );
    let log = || std::fs::read_to_string(&err).unwrap_or_default();
    // the space's resident bytes in each `[memstat]` line after a run
    let resident = |log: &str| -> Vec<u64> {
        log.lines()
            .filter(|l| l.starts_with("[memstat] pages="))
            .filter_map(|l| {
                l.split_whitespace()
                    .find_map(|w| w.strip_prefix("space_resident="))
                    .and_then(|v| v.parse().ok())
            })
            .collect()
    };
    let mut c = Client::connect(&h.sock).unwrap();
    c.compile(&request(1, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 1);
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    let t = Instant::now();
    while !(log().contains("\"saved_s0\"") && log().contains("zero pages given back")) {
        assert!(
            t.elapsed() < Duration::from_secs(120),
            "no save and give-back: {}",
            log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    c.compile(&request(2, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 2);
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    c.bye().unwrap();
    drop(h);
    let r = resident(&log());
    assert!(r.len() >= 2, "two [memstat] lines: {}", log());
    assert!(
        r[r.len() - 1] < r[0],
        "the space's resident bytes after the S0 save ({}) are not below those after the fresh run ({}): {}",
        r[r.len() - 1],
        r[0],
        log()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Page checkpoints (`crate::ckpt::PageCk`): an edit on a document's last
/// page restarts after the pages before it, which are sent again from the
/// checkpoint (`DONE.starts` `page`); an edit on its first page goes on
/// from S₀; the output files, display list and all, are byte for byte a
/// run of its own's.
#[test]
fn an_edit_late_in_a_long_document_restarts_near_it() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("pages");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=6 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..8 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}See~\\ref{{p2}}.\n\\end{{document}}\n"
    );
    let texts = [
        doc.clone(),
        doc.replace("See~", "Look at~"),
        doc.replacen("Words and more", "Wards and more", 1),
        doc.clone(),
    ];
    type Outs = Vec<(String, Vec<u8>, String, String, Vec<Vec<u8>>)>;
    let run = |envs: &[(&str, &str)]| -> Outs {
        let sub = dir.join("run");
        let _ = std::fs::remove_dir_all(&sub);
        let (proj, out) = project(&sub, &doc);
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, text) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (ev, done) = events(&mut c, id);
            let pages: Vec<Vec<u8>> = ev
                .iter()
                .filter_map(|e| match e {
                    Event::Page(p) => Some(p.encode()),
                    _ => None,
                })
                .collect();
            let starts = done
                .get("starts")
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            let o = Path::new(&out);
            outs.push((
                starts,
                std::fs::read(o.join("main.pdf")).unwrap_or_default(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
                std::fs::read_to_string(o.join("main.aux")).unwrap_or_default(),
                pages,
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run(&[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    let got = run(&[]);
    let starts: Vec<&str> = got.iter().map(|o| o.0.as_str()).collect();
    assert!(starts[1].starts_with("page"), "{starts:?}");
    assert!(starts[2].starts_with("s0"), "{starts:?}");
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert!(a.1 == b.1, "compile {}: the PDFs differ", i + 1);
        assert_eq!(a.2, b.2, "compile {}: the logs differ", i + 1);
        assert_eq!(a.3, b.3, "compile {}: the .aux differs", i + 1);
        assert!(a.4.len() > 4, "compile {}: {} pages", i + 1, a.4.len());
        assert!(a.4 == b.4, "compile {}: the pages differ", i + 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page restart that keeps the old run as a branch (`restore_branch`, the
/// convergence path) puts back the line break iterator saved with the
/// checkpoint (`Host::brk_iter`, XeTeX_ext.c's `brkIter` and
/// `brkLocaleStrNum`). The first compile opens it for `ja-JP` (string N)
/// late in the document; the edit makes the locale `zh-CN`, which the run
/// from the page before it makes as string N again. With the old run's
/// final iterator left in place, `linebreak_start` saw the same string
/// number and kept `ja-JP`'s rules, so the paragraph broke as Japanese
/// (small kana and `ー` start a line) where a run of its own breaks it as
/// Chinese (AUDIT-CKPT).
#[test]
fn a_page_restart_puts_back_the_line_break_iterator() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("brk");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=8 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        if i == 5 {
            // (narrow: the two locales break this text at different places)
            body.push_str(
                "\\XeTeXlinebreaklocale \"ja-JP\"\n{\\hsize=5.3em\\parindent=0pt \
                 ちょっとキャッシュをチェックしてください。ぎゅっとショッピング、\
                 ジャーナル、ちょっと。ぁぃぅぇぉっゃゅょーー\\par}\n\
                 \\XeTeXlinebreaklocale \"\"\n",
            );
        }
        for _ in 0..8 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\
         \\setmainfont{{HaranoAjiMincho-Regular.otf}}\n\\begin{{document}}\n{body}\
         See~\\ref{{p2}}.\n\\end{{document}}\n"
    );
    let texts = [doc.clone(), doc.replace("\"ja-JP\"", "\"zh-CN\"")];
    let run = |envs: &[(&str, &str)]| -> Vec<(String, Vec<u8>)> {
        let sub = dir.join("run");
        let _ = std::fs::remove_dir_all(&sub);
        let (proj, out) = project(&sub, &doc);
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, text) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (_, done) = events(&mut c, id);
            assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
            let starts = done
                .get("starts")
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            outs.push((
                starts,
                std::fs::read(Path::new(&out).join("main.pdf")).unwrap_or_default(),
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run(&[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    // (the two locales do break the paragraph differently)
    assert!(own[0].1 != own[1].1, "ja-JP and zh-CN give the same PDF");
    let got = run(&[]);
    assert!(got[1].0.starts_with("page"), "{:?}", got[1].0);
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert!(a.1 == b.1, "compile {}: the PDFs differ", i + 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// dvipdfmx's destination renaming across a page checkpoint (out::doc::Goto):
/// a document without hyperref (no `dvipdfmx:config C 0x0010`) whose links
/// and outline entries name destinations on many pages, some through named
/// objects (`/Dest @n`, `/A @n`, also from the last page), renamed `(0)`,
/// `(1)`, … in the order met. An edit on the last page restarts at a page
/// checkpoint, and the counter, the table of new names and the named
/// actions renamed in place come back with it: every PDF is byte for byte a
/// run of its own's.
#[test]
fn destination_renaming_survives_a_page_checkpoint() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("gotos");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let link = |d: &str, text: &str| {
        format!(
            "\\special{{pdf:bann <</Subtype/Link/A<</S/GoTo/D({d})>>>>}}{text}\\special{{pdf:eann}}"
        )
    };
    let mut body = String::from("\\special{pdf:obj @act <</S/GoTo/D(sec.1)>>}%\n");
    for i in 1..=6 {
        body.push_str(&format!(
            "\\section{{Part {i}}}\\special{{pdf:dest (sec.{i}) [@thispage /XYZ @xpos @ypos null]}}%\n\
             \\special{{pdf:outline 1 <</Title (Part {i}) /A <</S/GoTo/D (sec.{i})>>>>}}%\n\
             \\special{{pdf:obj @d{i} (sec.{i})}}%\n"
        ));
        for k in 0..8 {
            body.push_str(&para.repeat(3));
            if k == 3 {
                // links back, forward, by named objects
                body.push_str(&link(&format!("sec.{}", (i % 6) + 1), "forward"));
                body.push_str(&format!(
                    " \\special{{pdf:ann width 20pt height 8pt <</Subtype/Link/Dest @d{}>>}}",
                    (i + 4) % 6 + 1
                ));
                body.push_str(" \\special{pdf:ann width 20pt height 8pt <</Subtype/Link/A @act>>}");
            }
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}See~{}.\n\\end{{document}}\n",
        link("sec.3", "three")
    );
    let texts = [
        doc.clone(),
        doc.replace("See~", "Look at~"),
        doc.replace(
            "See~",
            &format!("Look at~{}, ", link("new.dest", "nowhere")),
        ),
        doc.clone(),
    ];
    let run = |envs: &[(&str, &str)]| -> Vec<(String, Vec<u8>)> {
        let sub = dir.join("run");
        let _ = std::fs::remove_dir_all(&sub);
        let (proj, out) = project(&sub, &doc);
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, text) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (_ev, done) = events(&mut c, id);
            let starts = done
                .get("starts")
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            outs.push((
                starts,
                std::fs::read(Path::new(&out).join("main.pdf")).unwrap_or_default(),
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run(&[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    let got = run(&[]);
    let starts: Vec<&str> = got.iter().map(|o| o.0.as_str()).collect();
    assert!(starts[1].starts_with("page"), "{starts:?}");
    assert!(starts[2].starts_with("page"), "{starts:?}");
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        // the destinations are renamed: 0 to 5, none under its old name
        use flashtex_pdf::reader::{Obj, PdfFile};
        let pdf = PdfFile::parse(&b.1).unwrap();
        let cat = pdf.catalog().unwrap();
        let names = pdf.resolve(cat.get("Names").unwrap()).as_dict().unwrap();
        let dests = pdf.resolve(names.get("Dests").unwrap()).as_dict().unwrap();
        let list = dests.get("Names").and_then(Obj::as_array).unwrap();
        let keys: Vec<&Obj> = list.iter().step_by(2).collect();
        assert_eq!(keys.len(), 6, "compile {}: {keys:?}", i + 1);
        assert!(
            keys.iter()
                .all(|k| matches!(k, Obj::String(s) if s.len() == 1)),
            "compile {}: {keys:?}",
            i + 1
        );
        assert!(a.1 == b.1, "compile {}: the PDFs differ", i + 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// An export (Export PDF…, Print…) between two keystrokes is a run of its
/// own, in a process of its own (spec §6.3) and in a copy of the output
/// directory, `<out>.export` (#2700, as the Classic host's): it leaves the
/// resident engine's S₀ and writes none of the session's files, so the
/// keystroke after it goes on from a page, not from S₀ or the format (run
/// by the resident engine, the export replaced S₀ and the page checkpoints
/// with its own, made without the display list's source map; in the output
/// directory, it wrote the `.aux` and log again, and the resident engine
/// refused its page checkpoints), and every compile, the export too, writes
/// what the same compiles in processes of their own write
/// (`FLASHTEX_UNICODE_INPROCESS=0`, the oracle).
#[test]
fn an_export_leaves_the_next_keystroke_incremental() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("export");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=6 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..8 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}See~\\ref{{p2}}.\n\\end{{document}}\n"
    );
    let first = doc.replace("See~", "Look at~");
    let second = doc.replace("See~", "Look here at~");
    // (text, export)
    let steps = [
        (&doc, false),
        (&first, false),
        (&first, true),
        (&second, false),
        (&first, false),
    ];
    type Out = (String, Option<String>, Vec<u8>, Vec<Vec<u8>>);
    let run = |tag: &str, envs: &[(&str, &str)]| -> Vec<Out> {
        let sub = dir.join(tag);
        let (proj, out) = project(&sub, &doc);
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, (text, export)) in steps.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.to_string())];
            r.export = *export;
            // the session's files, name and bytes (none before the first
            // compile)
            let session = || -> Vec<(String, Vec<u8>)> {
                let Ok(d) = std::fs::read_dir(&out) else {
                    return vec![];
                };
                let mut f: Vec<_> = d
                    .flatten()
                    .filter(|e| e.path().is_file())
                    .map(|e| {
                        let n = e.file_name().to_string_lossy().into_owned();
                        (n, std::fs::read(e.path()).unwrap())
                    })
                    .collect();
                f.sort();
                f
            };
            let before = session();
            c.compile(&r).unwrap();
            let (ev, done) = events(&mut c, id);
            let pdf = PathBuf::from(done.str_field("pdf").unwrap_or_default());
            if *export {
                let staged = PathBuf::from(format!("{out}.export"));
                assert_eq!(pdf, staged.join("main.pdf"), "{tag}: {done}");
                assert_eq!(
                    done.str_field("log"),
                    staged.join("main.log").to_str(),
                    "{tag}: {done}"
                );
                assert!(
                    before == session(),
                    "{tag}: the export wrote in the session's directory"
                );
            } else {
                assert_eq!(pdf, Path::new(&out).join("main.pdf"), "{tag}: {done}");
            }
            let starts = done
                .get("starts")
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            let pages = ev
                .iter()
                .filter_map(|e| match e {
                    Event::Page(p) => Some(p.encode()),
                    _ => None,
                })
                .collect();
            outs.push((
                starts,
                done.str_field("status").map(String::from),
                std::fs::read(&pdf).unwrap_or_default(),
                pages,
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run("own", &[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    let got = run("resident", &[]);
    // (the compile before the export went on from a page: the premise)
    assert!(got[1].0.starts_with("page"), "{:?}", got[1].0);
    // (from a page: the export wrote none of the session's files, which
    // the page checkpoints after its opening hold)
    assert!(
        got[3].0.starts_with("page"),
        "the keystroke after the export: {:?}",
        got[3].0
    );
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert_eq!(a.1.as_deref(), Some("ok"), "compile {}", i + 1);
        assert_eq!(a.1, b.1, "compile {}: the status ({})", i + 1, a.0);
        assert!(a.2 == b.2, "compile {}: the PDFs differ ({})", i + 1, a.0);
        assert!(a.3 == b.3, "compile {}: the pages differ ({})", i + 1, a.0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A main file with a space in its name, as a person names one: its
/// passes' files and PDF are `my paper.*` (they were `"my paper".*`, so the
/// host reported a PDF that was not there), in a compile and an export.
#[test]
fn a_main_file_with_a_space_in_its_name() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("space");
    let doc = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\
               \\tableofcontents\\section{One}\\label{o}See \\ref{o}.\n\\end{document}\n";
    let (proj, _) = project(&dir, doc);
    std::fs::rename(proj.join("main.tex"), proj.join("my paper.tex")).unwrap();
    let out = dir.join("the output");
    let h = start_with(&dir, &[], &dir.join("host.err"));
    let mut c = Client::connect(&h.sock).unwrap();
    for (id, export) in [(1, false), (2, false), (3, true)] {
        let mut r = request(id, &proj, &out.to_string_lossy());
        r.main = "my paper.tex".into();
        r.export = export;
        c.compile(&r).unwrap();
        let (_, done) = events(&mut c, id);
        assert_eq!(done.str_field("status"), Some("ok"), "{done}");
        if export {
            let pdf = PathBuf::from(done.str_field("pdf").unwrap_or_default());
            assert_eq!(pdf.file_name().unwrap(), "my paper.pdf", "{done}");
            assert!(pdf.is_file(), "{done}");
        }
    }
    assert!(out.join("my paper.toc").is_file());
}

/// An export of a document whose output directory is the project itself
/// runs in place, as the Classic host's (#2700: a copy of the output
/// directory would copy the project): DONE's `pdf` and `log` are the
/// project's, nothing is made beside it, and the export writes the `.aux`
/// and log the resident engine's page checkpoints hold, so the keystroke
/// after it cannot go on from a page; it goes on from S₀ (whose key holds
/// the `.aux`'s content, which the export wrote alike), not from the format.
/// Every compile writes what the same compiles in processes of their own
/// write (`FLASHTEX_UNICODE_INPROCESS=0`).
#[test]
fn an_export_in_the_project_directory_runs_in_place() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("export-in-place");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=4 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..8 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}See~\\ref{{p2}}.\n\\end{{document}}\n"
    );
    let first = doc.replace("See~", "Look at~");
    let second = doc.replace("See~", "Look here at~");
    // (text, export)
    let steps = [
        (&doc, false),
        (&first, false),
        (&first, true),
        (&second, false),
    ];
    type Out = (String, Option<String>, Vec<u8>, Vec<Vec<u8>>);
    let run = |tag: &str, envs: &[(&str, &str)]| -> Vec<Out> {
        let sub = dir.join(tag);
        let (proj, _) = project(&sub, &doc);
        let out = proj.to_string_lossy().into_owned();
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, (text, export)) in steps.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.to_string())];
            r.export = *export;
            c.compile(&r).unwrap();
            let (ev, done) = events(&mut c, id);
            let pdf = PathBuf::from(done.str_field("pdf").unwrap_or_default());
            assert_eq!(pdf, proj.join("main.pdf"), "{tag}: {done}");
            assert_eq!(
                done.str_field("log"),
                proj.join("main.log").to_str(),
                "{tag}: {done}"
            );
            let starts = done
                .get("starts")
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            let pages = ev
                .iter()
                .filter_map(|e| match e {
                    Event::Page(p) => Some(p.encode()),
                    _ => None,
                })
                .collect();
            outs.push((
                starts,
                done.str_field("status").map(String::from),
                std::fs::read(&pdf).unwrap_or_default(),
                pages,
            ));
        }
        c.bye().unwrap();
        drop(h);
        // (no copy of the project beside it)
        let mut names: Vec<_> = std::fs::read_dir(&sub)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains("export"))
            .collect();
        names.sort();
        assert!(names.is_empty(), "{tag}: {names:?}");
        outs
    };
    let own = run("own", &[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    let got = run("resident", &[]);
    // (the compile before the export went on from a page: the premise)
    assert!(got[1].0.starts_with("page"), "{:?}", got[1].0);
    assert!(
        got[3].0.starts_with("s0"),
        "the keystroke after the export: {:?}",
        got[3].0
    );
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert_eq!(a.1.as_deref(), Some("ok"), "compile {}", i + 1);
        assert_eq!(a.1, b.1, "compile {}: the status ({})", i + 1, a.0);
        assert!(a.2 == b.2, "compile {}: the PDFs differ ({})", i + 1, a.0);
        assert!(a.3 == b.3, "compile {}: the pages differ ({})", i + 1, a.0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A compile cancelled while it runs from S₀ or a page leaves the output
/// files as the last complete run left them (`resident::Resident::guard`):
/// the next compile still goes on from S₀ or a page (its `.aux` was cut
/// back by the cancelled run, and S₀'s key reads it), and writes what a run
/// of its own writes.
#[test]
fn a_cancelled_compile_leaves_the_next_one_incremental() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("cancelled");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=40 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..4 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}See~\\ref{{p2}}.\n\\end{{document}}\n"
    );
    let first_edit = doc.replacen("Words and more", "Wards and more", 1);
    let second_edit = doc.replacen("Words and more", "Wordz and more", 1);
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let h = start_with(
        &sub,
        &[("FLASHTEX_PIN_CLOCK", "1760000000.5")],
        &sub.join("host.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    let compile = |c: &mut Client, id: i64, text: &str, cancel_after: Option<u64>| -> Json {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        if let Some(ms) = cancel_after {
            std::thread::sleep(Duration::from_millis(ms));
            c.cancel(id).unwrap();
        }
        events(c, id).1
    };
    compile(&mut c, 1, &doc, None);
    compile(&mut c, 2, &doc, None);
    let cancelled = compile(&mut c, 3, &first_edit, Some(40));
    let done = compile(&mut c, 4, &second_edit, None);
    let start = done
        .get("starts")
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    assert!(
        start == "s0" || start == "page",
        "after {cancelled:?}: {done:?}"
    );
    let o = Path::new(&out);
    let got = (
        std::fs::read(o.join("main.pdf")).unwrap(),
        std::fs::read_to_string(o.join("main.aux")).unwrap(),
    );
    c.bye().unwrap();
    drop(h);
    // a run of its own on the same text
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
        ],
        &sub.join("host2.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &second_edit, None);
    let want = (
        std::fs::read(o.join("main.pdf")).unwrap(),
        std::fs::read_to_string(o.join("main.aux")).unwrap(),
    );
    c.bye().unwrap();
    drop(h);
    assert!(got.0 == want.0, "the PDFs differ");
    assert_eq!(got.1, want.1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Keys that come faster than their page is typeset: a newer compile does
/// not stop the one before it until the page typed on is out (here a page
/// that takes some 100 ms, and a key 30 ms after the last one).
#[test]
fn a_newer_key_does_not_stop_the_page_typed_on() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("typed-page");
    let para = "Words and more words that fill the page, again and again. ".repeat(9);
    let body: String = (1..=60).map(|i| format!("P{i} {para}\n\n")).collect();
    let slow = "\\count255=0 \\loop\\ifnum\\count255<300000 \\advance\\count255 by 1 \\repeat ";
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{}\\end{{document}}\n",
        body.replacen("P20 ", &format!("P20 {slow}"), 1)
    );
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let h = start_with(&sub, &[], &sub.join("host.err"));
    let mut c = Client::connect(&h.sock).unwrap();
    let send = |c: &mut Client, id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
    };
    let pages = |ev: &[Event]| -> Vec<Vec<u8>> {
        let page = |e: &Event| match e {
            Event::Page(p) => Some(p.encode()),
            _ => None,
        };
        ev.iter().filter_map(page).collect()
    };
    send(&mut c, 1, &doc);
    let before = pages(&events(&mut c, 1).0);
    send(&mut c, 2, &doc.replacen("P20 ", "P20 a", 1));
    std::thread::sleep(Duration::from_millis(30));
    send(&mut c, 3, &doc.replacen("P20 ", "P20 ab", 1));
    let (shown, done) = events(&mut c, 2);
    assert_eq!(done.str_field("status"), Some("cancelled"), "{done:?}");
    assert!(
        pages(&shown).iter().any(|p| !before.contains(p)),
        "the page typed on did not come: {done:?}"
    );
    let (_, done) = events(&mut c, 3);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page shipped before the page typed on, whose run has read the text
/// typed already, is not compared with the old run's: the comparison would
/// fail, and the page typed on would wait for it.
#[test]
fn no_convergence_test_before_the_page_typed_on() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("typed-first");
    // (paragraphs of one line: the one a page ends before is read by then)
    let doc = |typed: usize| {
        let p = |i| format!("P{i}{} Words.\n\n", if i <= typed { "a" } else { "b" });
        let body: String = (1..=500).map(p).collect();
        format!("\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}\\end{{document}}\n")
    };
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc(149));
    let pdf = Path::new(&out).join("main.pdf");
    let compile = |inproc: &str, texts: &[String], log: &Path| {
        let env = [
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", inproc),
            ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
        ];
        let h = start_with(&sub, &env, log);
        let mut c = Client::connect(&h.sock).unwrap();
        for (id, text) in texts.iter().enumerate() {
            let mut r = request(id as i64 + 1, &proj, &out);
            r.incremental = true;
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let done = events(&mut c, id as i64 + 1).1;
            assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
        }
        c.bye().unwrap();
        drop(h);
        std::fs::read(&pdf).unwrap()
    };
    // (more keys than a page has lines, each in the next paragraph)
    let texts: Vec<String> = [149, 149].into_iter().chain(150..=200).map(doc).collect();
    let log = dir.join("host.err");
    let got = compile("1", &texts, &log);
    let notes = std::fs::read_to_string(&log).unwrap();
    // (one comparison fails, after the page typed on: LaTeX still has its box)
    for run in notes.split("[conv] start ") {
        let failed: Vec<&str> = run.lines().filter(|l| l.contains(": Err(")).collect();
        assert!(failed.len() <= 1, "{failed:#?}");
    }
    assert!(notes.contains("[conv] jumped at page"), "{notes}");
    let want = compile("0", &texts[texts.len() - 1..], &dir.join("fresh.err"));
    assert!(got == want, "the PDFs differ");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An edit saved while a compile runs, and that compile cancelled: the next
/// compile sees the edit (`resident`'s `texts` are the files as they were
/// before a run read them, and a cancelled run puts back the last complete
/// run's). The edit is early in the document, before the page checkpoint
/// the cancelled run restarted from; the save comes while that run pauses
/// between looking for the edit and restoring its checkpoint
/// (`FLASHTEX_UNICODE_TEST_START_PAUSE_MS`), at several points of the pause.
#[test]
fn an_edit_saved_while_a_cancelled_compile_runs_is_seen() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("saved");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=40 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..4 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}See~\\ref{{p2}}.\n\\end{{document}}\n"
    );
    // the cancelled compile's edit, late; the one saved while it runs, early
    let late = doc.replace("See~\\ref{p2}.", "See~\\ref{p2} too.");
    let saved = late.replacen("Words and more", "Wordz and more, early,", 1);
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_TEST_START_PAUSE_MS", "60"),
        ],
        &sub.join("host.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    let compile = |c: &mut Client, id: i64, text: &str, save_then_cancel: Option<u64>| -> Json {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        if let Some(ms) = save_then_cancel {
            std::thread::sleep(Duration::from_millis(ms));
            std::fs::write(proj.join("main.tex"), &saved).unwrap();
            std::thread::sleep(Duration::from_millis(60));
            c.cancel(id).unwrap();
        }
        events(c, id).1
    };
    let o = Path::new(&out);
    let mut got = vec![];
    let mut id = 1;
    for ms in [20u64, 40] {
        compile(&mut c, id, &doc, None);
        compile(&mut c, id + 1, &doc, None);
        compile(&mut c, id + 2, &late, Some(ms));
        let done = compile(&mut c, id + 3, &saved, None);
        got.push((
            ms,
            done,
            std::fs::read(o.join("main.pdf")).unwrap(),
            std::fs::read_to_string(o.join("main.aux")).unwrap(),
        ));
        id += 4;
    }
    c.bye().unwrap();
    drop(h);
    // a run of its own on the saved text
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
        ],
        &sub.join("host2.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &saved, None);
    let want_pdf = std::fs::read(o.join("main.pdf")).unwrap();
    let want_aux = std::fs::read_to_string(o.join("main.aux")).unwrap();
    c.bye().unwrap();
    drop(h);
    for (ms, done, pdf, aux) in got {
        assert!(
            pdf == want_pdf,
            "saved after {ms} ms: the PDFs differ ({done:?})"
        );
        assert_eq!(aux, want_aux, "saved after {ms} ms");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The host's log of three compiles of a long document, the last an edit
/// early in it (the convergence tests below): `debug` sets
/// `FLASHTEX_UNICODE_CONV_DEBUG`.
fn convergence_session_log(tag: &str, debug: bool) -> String {
    let dir = scratch(tag);
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=30 {
        body.push_str(&format!("\\section{{Part {i}}}\n"));
        for _ in 0..4 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let edited = doc.replacen("Words and more", "Wards and more", 1);
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let err = sub.join("host.err");
    let mut env = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
    if debug {
        env.push(("FLASHTEX_UNICODE_CONV_DEBUG", "1"));
    }
    let h = start_with(&sub, &env, &err);
    let mut c = Client::connect(&h.sock).unwrap();
    for (id, text) in [(1, &doc), (2, &doc), (3, &edited)] {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        events(&mut c, id);
    }
    c.bye().unwrap();
    drop(h);
    let log = std::fs::read_to_string(&err).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    log
}

/// Convergence, measurement only (`crate::conv`, step 1): an edit early in
/// a long document; the restarted run finds a page after which its state
/// is the last complete run's, and every page after it is the old run's
/// (the measurement checks its claim against the run's own pages).
#[test]
fn the_convergence_measurement_finds_a_point_that_holds() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let log = convergence_session_log("conv", true);
    let runs: Vec<&str> = log
        .lines()
        .filter(|l| l.starts_with("[conv] run:"))
        .collect();
    assert!(!log.contains("UNSOUND"), "{log}");
    assert!(
        runs.iter().any(|l| l.contains("holds")),
        "no claim that holds: {runs:?}"
    );
}

/// Without `FLASHTEX_UNICODE_CONV_DEBUG` the host keeps no old pages to
/// check a claim against, so its log gives the measurement's summary and
/// no verdict: it used to call every claim "UNSOUND" (the old run's 0
/// pages) in the log of every converged keystroke.
#[test]
fn without_the_debug_switch_a_claim_gets_no_verdict() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let log = convergence_session_log("conv-nodebug", false);
    let runs: Vec<&str> = log
        .lines()
        .filter(|l| l.starts_with("[conv] run:"))
        .collect();
    assert!(
        runs.iter().any(|l| l.contains("claim Some")),
        "no claim: {log}"
    );
    assert!(!log.contains("UNSOUND"), "{log}");
}

/// The convergence jump (`crate::conv`): an edit early in a long document
/// with labels; the restarted run converges a few pages on and goes on from
/// the old run's newest page checkpoint. Its PDF, `.aux` and log are a run
/// of its own's, and the next edit (from a carried checkpoint) too.
#[test]
fn a_converged_run_writes_what_a_run_of_its_own_writes() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("jump");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=30 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..4 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
        body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 31 - i));
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let first = doc.replacen("Words and more", "Wards and more", 1);
    let second = first.replacen("Part 25}", "Part 25 again}", 1);
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let err = sub.join("host.err");
    let o = Path::new(&out);
    let outputs = || {
        (
            std::fs::read(o.join("main.pdf")).unwrap(),
            std::fs::read_to_string(o.join("main.aux")).unwrap(),
            std::fs::read_to_string(o.join("main.log")).unwrap(),
        )
    };
    let compile = |c: &mut Client, id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        events(c, id).1
    };
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
        ],
        &err,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &doc);
    compile(&mut c, 2, &doc);
    compile(&mut c, 3, &first);
    let got1 = outputs();
    let done = compile(&mut c, 4, &second);
    let got2 = outputs();
    c.bye().unwrap();
    drop(h);
    let log = std::fs::read_to_string(&err).unwrap();
    assert!(log.contains("[conv] jumped"), "no jump: {log}");
    assert!(!log.contains("UNSOUND"), "{log}");
    for (text, got) in [(&first, got1), (&second, got2)] {
        let h = start_with(
            &sub,
            &[
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_INPROCESS", "0"),
            ],
            &sub.join("host2.err"),
        );
        let mut c = Client::connect(&h.sock).unwrap();
        // (twice: the reference's .aux settles as the measured run's did)
        compile(&mut c, 1, text);
        compile(&mut c, 2, text);
        let want = outputs();
        c.bye().unwrap();
        drop(h);
        assert!(got.0 == want.0, "the PDFs differ ({done:?})");
        assert_eq!(got.1, want.1);
        assert_eq!(got.2, want.2);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The pages and their content hashes an incremental client holds after a
/// compile, as the host's frames make them (spec §6.3, §6.4): `STARTED`
/// `keep: false` drops them, each `PAGE` replaces its index, the last
/// `PAGES` (complete) drops those at or past its count.
struct HeldPages {
    pages: Vec<Option<[u8; 32]>>,
}

impl HeldPages {
    /// Apply one event of a compile that may be stopped: the index
    /// of the page it is.
    fn one(&mut self, e: &Event) -> Option<usize> {
        match e {
            Event::Started(j) if j.get("keep").and_then(Json::as_bool) != Some(true) => {
                self.pages.clear();
            }
            Event::Page(p) => {
                let i = p.index as usize;
                if self.pages.len() <= i {
                    self.pages.resize(i + 1, None);
                }
                self.pages[i] = Some(p.hash);
                return Some(i);
            }
            _ => {}
        }
        None
    }

    /// Apply one compile's events: (its `STARTED.keep`, `PAGE`s sent, the
    /// index of the first `PAGE`).
    fn apply(&mut self, ev: &[Event], done: &Json) -> (bool, usize, Option<u32>) {
        let mut keep = None;
        let mut sent = 0;
        let mut first = None;
        let mut complete = None;
        for e in ev {
            match e {
                Event::Started(j) => {
                    let k = j.get("keep").and_then(Json::as_bool).unwrap_or(false);
                    if !k {
                        self.pages.clear();
                    }
                    keep.get_or_insert(k);
                }
                Event::Page(p) => {
                    let i = p.index as usize;
                    if self.pages.len() <= i {
                        self.pages.resize(i + 1, None);
                    }
                    self.pages[i] = Some(p.hash);
                    sent += 1;
                    first.get_or_insert(p.index);
                }
                Event::Pages(j) if j.get("complete").and_then(Json::as_bool) == Some(true) => {
                    complete = j.int_field("count");
                }
                _ => {}
            }
        }
        let n = complete.expect("no complete PAGES before DONE") as usize;
        assert_eq!(Some(n as i64), done.int_field("pages"), "{done:?}");
        self.pages.truncate(n);
        (keep.expect("no STARTED"), sent, first)
    }
}

/// Protocol 3.1 for the Unicode host (docs/design/xetex/INCREMENTAL.md
/// §2): a client that asks `"incremental": true` keeps its pages across
/// compiles; the host sends only the pages whose frames changed (an
/// unchanged compile none, an edit the pages from it on that differ) and
/// says with `PAGES` which are current. After every compile the client's
/// pages are those of a compile from scratch of the same text by a client
/// that is not incremental (their content hashes: what each page draws,
/// with its fonts' and images' keys).
#[test]
fn an_incremental_client_is_sent_only_the_pages_that_changed() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-host-keep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=16 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..3 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
        body.push_str(&format!(
            "See~\\ref{{p{}}} on page~\\pageref{{p{}}}.\n\n",
            17 - i,
            17 - i
        ));
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let at = doc.find("\\section{Part 12}").unwrap();
    let at = at + doc[at..].find("Words and more").unwrap() + "Words and".len();
    let edited = format!("{} many{}", &doc[..at], &doc[at..]);
    // (the engine in the host's process, which compares its frames with
    // the client's itself, and in processes of their own, whose frames the
    // host compares as they arrive)
    for inproc in ["1", "0"] {
        let sub = dir.join(format!("run{inproc}"));
        let (proj, out) = project(&sub, &doc);
        let env = [
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", inproc),
        ];
        let h = start_with(&sub, &env, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut held = HeldPages { pages: vec![] };
        let mut results = vec![];
        for (id, text) in [(1, &doc), (2, &doc), (3, &edited), (4, &doc)] {
            let mut r = request(id, &proj, &out);
            r.incremental = true;
            r.buffers = vec![("main.tex".into(), text.to_string())];
            c.compile(&r).unwrap();
            let (ev, done) = events(&mut c, id);
            assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
            let (keep, sent, first) = held.apply(&ev, &done);
            results.push((keep, sent, first, held.pages.clone(), text.to_string()));
        }
        c.bye().unwrap();
        drop(h);
        let n = results[0].3.len();
        assert!(n >= 6, "{n} pages");
        assert!(!results[0].0, "the first compile keeps nothing");
        assert!(results[0].1 >= n, "the first compile sends every page");
        for (k, (keep, sent, first, _, _)) in results.iter().enumerate().skip(1) {
            assert!(keep, "{inproc}: compile {} keeps the client's pages", k + 1);
            if k == 1 {
                assert_eq!(*sent, 0, "{inproc}: an unchanged compile sends no page");
            } else {
                assert!(
                    *sent < n / 2 && first.is_some_and(|f| f as usize >= n / 2),
                    "{inproc}: compile {}: {sent} of {n} pages sent, the first {first:?}",
                    k + 1
                );
            }
        }
        // the client's pages after each compile: a compile from scratch's
        for (k, (_, _, _, pages, text)) in results.iter().enumerate() {
            let fresh = sub.join(format!("fresh{k}"));
            let (proj2, out2) = project(&fresh, text);
            let h = start_with(
                &fresh,
                &[
                    ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                    ("FLASHTEX_UNICODE_INPROCESS", "0"),
                ],
                &fresh.join("host.err"),
            );
            let mut c = Client::connect(&h.sock).unwrap();
            let mut want = HeldPages { pages: vec![] };
            // (twice: the reference's .aux settles as the measured run's did)
            for id in [1, 2] {
                let r = request(id, &proj2, &out2);
                c.compile(&r).unwrap();
                let (ev, done) = events(&mut c, id);
                want.pages.clear();
                for e in &ev {
                    if let Event::Page(p) = e {
                        let i = p.index as usize;
                        if want.pages.len() <= i {
                            want.pages.resize(i + 1, None);
                        }
                        want.pages[i] = Some(p.hash);
                    }
                }
                want.pages
                    .truncate(done.int_field("pages").unwrap() as usize);
            }
            c.bye().unwrap();
            drop(h);
            assert_eq!(
                pages,
                &want.pages,
                "{inproc}: compile {}: the client's pages",
                k + 1
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Keys typed far into a chapter, whose size LaTeX's `\include` reads before
/// it reads the chapter: each run goes on from beside the letter typed, not
/// from before the chapter, once it has seen that the size made no
/// difference by the chapter's first page. Where it does make one (the
/// chapter typesets its size on its first page, or keeps it for its last),
/// the run goes on from the chapter's start. Every compile's pages and files
/// are those of a compile from scratch.
#[test]
fn a_key_far_into_a_chapter_restarts_beside_it() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let main = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\
                \\tableofcontents\nOne.\n\\include{ch}\nLast.\n\\end{document}\n";
    for (name, head, tail, near) in [
        ("plain", "", "", true),
        ("printed", "Size \\filesize{ch.tex}.\n\n", "", false),
        (
            "kept",
            "\\edef\\size{\\filesize{ch.tex}}\n",
            "Size \\size.\n",
            false,
        ),
    ] {
        let mut body = format!("\\section{{A}}\n{head}");
        for i in 1..=100 {
            body.push_str(&format!("P{i} starts. {}\n\n", para.repeat(5)));
        }
        body.push_str(tail);
        let key = |t: &str| body.replacen("P80 starts.", t, 1);
        let texts = [
            body.clone(),
            body.clone(),
            key("P80 starts x."),
            key("P80 starts xy."),
            key("P80 starts xy.\n\nNew."),
            body.clone(),
        ];
        let dir = scratch(&format!("chapter-{name}"));
        let (proj, out) = project(&dir, main);
        let files = || ["pdf", "aux", "toc"].map(|e| std::fs::read(format!("{out}/main.{e}")).ok());
        let run = |inproc: &str, texts: &[&String], log: &Path| {
            let _ = std::fs::remove_dir_all(&out);
            let env = [
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_INPROCESS", inproc),
                ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
            ];
            let h = start_with(&dir, &env, log);
            let mut c = Client::connect(&h.sock).unwrap();
            let mut held = HeldPages { pages: vec![] };
            let mut got = vec![];
            for (id, text) in texts.iter().enumerate() {
                std::fs::write(proj.join("ch.tex"), text).unwrap();
                let mut r = request(id as i64 + 1, &proj, &out);
                r.incremental = true;
                c.compile(&r).unwrap();
                let (ev, done) = events(&mut c, id as i64 + 1);
                assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
                held.apply(&ev, &done);
                let notes = std::fs::read_to_string(log).unwrap_or_default();
                // (the furthest page one of its runs started from)
                let from = notes.lines().filter_map(|l| {
                    let (_, l) = l.strip_prefix("[conv] start ")?.split_once("page ")?;
                    l.split(',').next()?.parse::<usize>().ok()
                });
                got.push((held.pages.clone(), files(), from.max()));
            }
            c.bye().unwrap();
            drop(h);
            got
        };
        let got = run(
            "1",
            &texts.iter().collect::<Vec<_>>(),
            &dir.join("host.err"),
        );
        for (k, text) in texts.iter().enumerate().skip(1) {
            let want = run("0", &[text, text, text], &dir.join("fresh.err"));
            let (g, w) = (&got[k], want.last().unwrap());
            assert!(g.0 == w.0, "{name}: compile {}: the pages differ", k + 1);
            assert!(g.1 == w.1, "{name}: compile {}: the files differ", k + 1);
            let from = g.2.unwrap();
            if k > 1 && near {
                assert!(from >= 15, "{name}: compile {} from page {from}", k + 1);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Keys typed far after an edit whose compile was stopped before the rest of
/// the document was typeset: each run begins beside the letter typed, not at
/// that edit, which the compile takes up after it. Stopped again and again,
/// the runs still begin there. Every settled compile's pages and files are
/// those of a compile from scratch: with the earlier edit in the same file,
/// in another, in one read again at the end, and taken back. Where the
/// earlier edit adds a line, the typed page's source lines are the file's.
#[test]
fn a_key_far_after_an_unsettled_edit_does_not_begin_at_it() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    for (name, tail) in [
        ("once", ""),
        ("again", "\\input{ch}\n"),
        ("size", "Size \\filesize{main.tex}.\n"),
        ("line", ""),
    ] {
        let mut body = String::new();
        for i in 1..=100 {
            body.push_str(&format!(
                "Q{i} starts\\label{{q{i}}}. {}\n\n",
                para.repeat(5)
            ));
        }
        let main = format!(
            "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n\
             \\input{{ch}}\n{body}See~\\pageref{{q90}}.\n{tail}\\end{{document}}\n"
        );
        let ch = format!("Chapter one. {}\n\n", para.repeat(5)).repeat(6);
        let long = format!("Chapter one, {} longer. {}", para.repeat(12), &ch[12..]);
        let far = |t: &str, m: &str| m.replacen("Q80 starts", t, 1);
        let end = if name == "line" { "\n" } else { "" };
        let near = main.replacen(
            "Q5 starts",
            &format!("Q5 {}{end} starts", para.repeat(9)),
            1,
        );
        // (each step: the texts, and where it is stopped: once a page before
        // this one is sent)
        let first = Some(usize::MAX);
        let steps = [
            (main.clone(), ch.clone(), None),
            (main.clone(), ch.clone(), None),
            (near.clone(), ch.clone(), first),
            (far("Q80 starts x", &near), ch.clone(), first),
            (far("Q80 starts xy", &near), ch.clone(), first),
            (far("Q80 starts xyz", &near), ch.clone(), None),
            (far("Q80 starts xyz", &near), long.clone(), first),
            (far("Q80 starts xy", &near), long.clone(), first),
            (far("Q80 starts x", &near), long.clone(), None),
            (far("Q80 starts x", &near), ch.clone(), first),
            (far("Q80 starts", &near), ch.clone(), first),
            // (the edit left out taken back)
            (far("Q80 starts", &near), long.clone(), None),
            // (the same, once the rest is typeset without it)
            (main.clone(), long.clone(), first),
            (far("Q80 starts w", &main), long.clone(), Some(10)),
            (far("Q80 starts w", &near), long.clone(), None),
        ];
        let dir = scratch(&format!("far-after-{name}"));
        let (proj, out) = project(&dir, &main);
        let files = || ["pdf", "aux"].map(|e| std::fs::read(format!("{out}/main.{e}")).ok());
        let run = |inproc: &str, steps: &[(String, String, Option<usize>)], log: &Path| {
            let _ = std::fs::remove_dir_all(&out);
            let env = [
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_INPROCESS", inproc),
                ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
            ];
            let h = start_with(&dir, &env, log);
            let mut c = Client::connect(&h.sock).unwrap();
            let mut held = HeldPages { pages: vec![] };
            let mut got = vec![];
            for (k, (main, ch, stop)) in steps.iter().enumerate() {
                std::fs::write(proj.join("main.tex"), main).unwrap();
                std::fs::write(proj.join("ch.tex"), ch).unwrap();
                let before = std::fs::read_to_string(log).unwrap_or_default().len();
                let id = k as i64 + 1;
                let mut r = request(id, &proj, &out);
                r.incremental = true;
                c.compile(&r).unwrap();
                let mut lines = vec![];
                if let Some(before) = stop {
                    loop {
                        let e = c.next_event().unwrap().expect("the host closed");
                        if let Event::Sources(s) = &e {
                            lines.extend(s.spans.iter().map(|x| x.2));
                        }
                        if held.one(&e).is_some_and(|i| i < *before) {
                            break;
                        }
                    }
                    c.cancel(id).unwrap();
                }
                let (ev, done) = events(&mut c, id);
                if stop.is_some() {
                    ev.iter().for_each(|e| {
                        held.one(e);
                    });
                } else {
                    held.apply(&ev, &done);
                }
                let notes = std::fs::read_to_string(log).unwrap_or_default();
                let starts = notes[before..].lines().filter_map(|l| {
                    let (_, l) = l.strip_prefix("[conv] start ")?.split_once("page ")?;
                    l.split(',').next()?.parse::<usize>().ok()
                });
                got.push((
                    held.pages.clone(),
                    files(),
                    starts.collect::<Vec<_>>(),
                    lines,
                ));
            }
            c.bye().unwrap();
            drop(h);
            got
        };
        let got = run("1", &steps, &dir.join("host.err"));
        for k in [3, 4] {
            let line = steps[k].0.lines().position(|l| l.starts_with("Q80 "));
            let line = line.unwrap() as u32 + 1;
            assert!(got[k].3.contains(&line), "{name}: compile {}: lines", k + 1);
        }
        for (k, step) in steps
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, s)| s.2.is_none())
        {
            let same = [step.clone(), step.clone(), step.clone()];
            let want = run("0", &same, &dir.join("fresh.err"));
            let (g, w) = (&got[k], want.last().unwrap());
            assert!(g.0 == w.0, "{name}: compile {}: the pages differ", k + 1);
            assert!(g.1 == w.1, "{name}: compile {}: the files differ", k + 1);
        }
        for k in [3, 4, 5, 7, 8, 10, 13] {
            let from = got[k].2.first().copied();
            assert!(from >= Some(15), "{name}: compile {} from {from:?}", k + 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A step of [`typed`]: the project's files, and whether its compile is
/// stopped at the first page it sends.
type Step = (Vec<(&'static str, String)>, bool);

/// What [`typed`] has after a step: the client's pages, the output files
/// asked for, the page the compile's first run started from, and the page up
/// to which its last run took the pages of the one before.
struct Typed {
    pages: Vec<Option<[u8; 32]>>,
    files: Vec<Option<Vec<u8>>>,
    from: Option<usize>,
    joined: Option<usize>,
    /// The source lines each page's spans name, for the client.
    lines: Vec<Vec<(String, u32)>>,
}

/// The spans of an incremental client's pages, and the lines it was told.
#[derive(Default)]
struct HeldLines {
    spans: std::collections::HashMap<u32, (u32, u32)>,
    files: std::collections::HashMap<u32, String>,
    pages: Vec<Vec<u32>>,
}

impl HeldLines {
    fn one(&mut self, e: &Event) {
        match e {
            Event::Sources(s) => {
                for (id, path) in &s.files {
                    let name = Path::new(path).file_name().unwrap();
                    (self.files).insert(*id, name.to_string_lossy().into_owned());
                }
                (self.spans).extend(s.spans.iter().map(|&(id, f, line)| (id, (f, line))));
            }
            Event::Page(p) => {
                let i = p.index as usize;
                if self.pages.len() <= i {
                    self.pages.resize(i + 1, vec![]);
                }
                let spans = p.items.iter().filter_map(|x| match x {
                    flashtex_display_list::page::Item::Span(s) if *s != 0 => Some(*s),
                    _ => None,
                });
                self.pages[i] = spans.collect();
            }
            _ => {}
        }
    }

    fn lines(&self, pages: usize) -> Vec<Vec<(String, u32)>> {
        let place = |s: &u32| {
            let (f, line) = self.spans[s];
            (self.files[&f].clone(), line)
        };
        let page = |p: &Vec<u32>| {
            let mut v: Vec<_> = p.iter().map(place).collect();
            v.dedup();
            v
        };
        self.pages.iter().take(pages).map(page).collect()
    }
}

/// `steps` compiled in turn by one host for an incremental client.
fn typed(dir: &Path, inproc: &str, files: &[&str], steps: &[Step]) -> Vec<Typed> {
    let (proj, out) = project(dir, "");
    let _ = std::fs::remove_dir_all(&out);
    let env = [
        ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
        ("FLASHTEX_UNICODE_INPROCESS", inproc),
        ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
    ];
    let log = dir.join(format!("host{inproc}.err"));
    let h = start_with(dir, &env, &log);
    let mut c = Client::connect(&h.sock).unwrap();
    let mut held = HeldPages { pages: vec![] };
    let mut lines = HeldLines::default();
    let mut got = vec![];
    for (k, (texts, stop)) in steps.iter().enumerate() {
        for (name, text) in texts {
            std::fs::write(proj.join(name), text).unwrap();
        }
        let before = std::fs::read_to_string(&log).unwrap_or_default().len();
        let id = k as i64 + 1;
        let mut r = request(id, &proj, &out);
        r.incremental = true;
        c.compile(&r).unwrap();
        if *stop {
            loop {
                let e = c.next_event().unwrap().unwrap();
                lines.one(&e);
                if held.one(&e).is_some() {
                    break;
                }
            }
            c.cancel(id).unwrap();
            for e in events(&mut c, id).0 {
                lines.one(&e);
                held.one(&e);
            }
        } else {
            let (ev, done) = events(&mut c, id);
            ev.iter().for_each(|e| lines.one(e));
            assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
            held.apply(&ev, &done);
        }
        let notes = std::fs::read_to_string(&log).unwrap_or_default();
        let from = notes[before..].lines().find_map(|l| {
            let (_, l) = l.strip_prefix("[conv] start ")?.split_once("page ")?;
            l.split(',').next()?.parse::<usize>().ok()
        });
        let read = |f: &&str| {
            let bytes = std::fs::read(Path::new(&out).join(f)).ok()?;
            if !f.ends_with(".log") {
                return Some(bytes);
            }
            // (the box reports: the rest says how much memory was used)
            let text = String::from_utf8_lossy(&bytes);
            let boxes = text.lines().filter(|l| l.contains(" at lines "));
            Some(boxes.collect::<Vec<_>>().join("\n").into_bytes())
        };
        got.push(Typed {
            pages: held.pages.clone(),
            files: files.iter().map(read).collect(),
            lines: lines.lines(held.pages.len()),
            from,
            joined: notes[before..].lines().rev().find_map(|l| {
                let l = l.strip_prefix("[conv] jumped at page ")?;
                l.split_once("to page ")?.1.split(' ').next()?.parse().ok()
            }),
        });
    }
    c.bye().unwrap();
    drop(h);
    got
}

/// `got[k]`, of a compile not stopped, is what a compile from scratch makes.
fn as_from_scratch(dir: &Path, files: &[&str], steps: &[Step], got: &[Typed], k: usize) {
    let all = [(); 3].map(|()| (steps[k].0.clone(), false));
    let want = typed(&dir.join(format!("fresh{k}")), "0", files, &all);
    let (g, w) = (&got[k], want.last().unwrap());
    assert!(g.pages == w.pages, "compile {}: the pages differ", k + 1);
    for (n, (a, b)) in g.lines.iter().zip(&w.lines).enumerate() {
        assert_eq!(a, b, "compile {}: page {}'s source lines", k + 1, n + 1);
    }
    for (n, f) in files.iter().enumerate() {
        assert!(w.files[n].is_some(), "no {f}");
        assert!(g.files[n] == w.files[n], "compile {}: {f} differs", k + 1);
    }
}

/// A file written again and again and read back (beamer's `.vrb`): a key
/// starts beside the letter typed, with what the file held there put back,
/// not before the first of its instances, and the run goes on with the last
/// one's pages as soon as it matches it, past the file's next instances.
/// Every compile's pages and files
/// are those of a compile from scratch, after a stopped one too.
#[test]
fn a_key_restarts_between_two_instances_of_a_file() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let mut body = String::new();
    for i in 1..=24 {
        body.push_str(&format!(
            "\\immediate\\openout\\vrb=\\jobname.vrb\n\
             \\immediate\\write\\vrb{{Kept on {i} here.}}\\immediate\\closeout\\vrb\n\
             Slide {i}. \\input{{\\jobname.vrb}}\\newpage\n\
             Slide {i} again. \\input{{\\jobname.vrb}}\\newpage\n\
             Slide {i} at last. \\input{{\\jobname.vrb}}\\newpage\n"
        ));
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\newwrite\\vrb\n\
         \\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let edit = |t: &str, from: &str, to: &str| t.replacen(from, to, 1);
    let one = edit(&doc, "Slide 5.", "Slide 5 x.");
    let kept = edit(&one, "Kept on 5 here", "Kept on 5 there");
    let late = edit(&kept, "Slide 6 again.", "Slide 6 again x.");
    let last = edit(&late, "Slide 5 at last.", "Slide 5 at last x.");
    // (each text, and whether its compile is stopped at its first page)
    let steps: Vec<Step> = [
        (doc.clone(), false),
        (doc.clone(), false),
        (one.clone(), false),
        (edit(&one, "Slide 5 x.", "Slide 5 xy."), false),
        (kept, false),
        (late.clone(), false),
        (last.clone(), true),
        (edit(&last, "Slide 20 again.", "Slide 20 again x."), false),
        (late.clone(), true),
        (last, false),
        (doc.clone(), false),
    ]
    .map(|(t, stop)| (vec![("main.tex", t)], stop))
    .into();
    let dir = scratch("read-back");
    let files = ["main.pdf", "main.aux", "main.vrb"];
    let got = typed(&dir, "1", &files, &steps);
    for k in 2..steps.len() {
        let from = got[k].from;
        assert!(from >= Some(11), "compile {} from page {from:?}", k + 1);
        if !steps[k].1 {
            as_from_scratch(&dir, &files, &steps, &got, k);
            let to = got[k].joined;
            let last = got[k].pages.len();
            assert!(
                to >= Some(last - 3),
                "compile {} joined to {to:?} of {last}",
                k + 1
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Keys far into a chapter whose size LaTeX reads before its text: once a
/// comparison has shown that the size makes no difference, a key's run
/// begins beside the letter typed, and the comparison comes after it. In a
/// chapter that prints, or keeps for its last page, whether its size is over
/// a limit, the letter that crosses it is typed in a stopped compile: the
/// next settled pages are right, and from then on no run begins there
/// without a comparison first. Every settled compile's pages and files are
/// those of a compile from scratch.
#[test]
fn a_chapters_size_is_looked_at_again_after_the_typed_page() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let main = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\
                \\tableofcontents\nOne.\n\\include{ch}\nLast.\n\\end{document}\n";
    let big = "\\ifnum\\filesize{ch.tex}>LIMIT big\\else small\\fi";
    for (name, head, tail) in [
        ("plain", String::new(), ""),
        ("printed", format!("It is {big}.\n\n"), ""),
        (
            "kept",
            format!("\\edef\\size{{{big}}}\n"),
            "It is \\size.\n",
        ),
    ] {
        let mut body = format!("\\section{{A}}\n{head}");
        for i in 1..=100 {
            body.push_str(&format!("P{i} starts. {}\n\n", para.repeat(5)));
        }
        body.push_str(tail);
        // (three letters more than it has now are the most below it)
        let body = body.replace("LIMIT", &format!("{:05}", body.len() + 3));
        let key = |t: &str| body.replacen("P80 starts.", t, 1);
        let steps: Vec<Step> = [
            (body.clone(), false),
            (body.clone(), false),
            (key("P80 starts x."), false),
            (key("P80 starts xy."), false),
            (key("P80 starts xyz."), true),
            (key("P80 starts xyzz."), true),
            (key("P80 starts xyzzy."), false),
            (key("P80 starts xyzzyx."), false),
            (body.clone(), false),
        ]
        .map(|(t, stop)| (vec![("main.tex", main.to_string()), ("ch.tex", t)], stop))
        .into();
        let dir = scratch(&format!("chapter-size-{name}"));
        let files = ["main.pdf", "main.aux", "main.toc", "ch.aux"];
        let got = typed(&dir, "1", &files, &steps);
        for k in (2..steps.len()).filter(|&k| !steps[k].1) {
            as_from_scratch(&dir, &files, &steps, &got, k);
        }
        let beside: Vec<bool> = got.iter().map(|g| g.from >= Some(15)).collect();
        let crossed = name == "plain";
        let want = [true, true, true, true, crossed, crossed];
        assert_eq!(
            beside[3..],
            want,
            "{name}: which runs began beside the letter"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A document in `\include`d chapters, each of which opens an `.aux` of its
/// own: a key's run goes on with the last one's pages from the first page
/// that matches, past the later chapters' files, not to the end of its own
/// chapter only. The pages and every chapter's file are those of a compile
/// from scratch, after a stopped compile and a key in a later chapter too.
#[test]
fn a_run_joins_the_last_one_past_the_next_chapters() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    const NAMES: [&str; 6] = ["c1.tex", "c2.tex", "c3.tex", "c4.tex", "c5.tex", "c6.tex"];
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut main = String::from(
        "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\\tableofcontents\n",
    );
    let mut texts = vec![];
    for (n, name) in NAMES.into_iter().enumerate() {
        main.push_str(&format!("\\include{{c{}}}\n", n + 1));
        let mut t = format!("\\section{{Part {n}}}\\label{{s{n}}}\n");
        for i in 1..=16 {
            t.push_str(&format!("P{i} starts. {}\n\n", para.repeat(5)));
        }
        t.push_str(&format!("See~\\pageref{{s{}}}.\n", 5 - n));
        texts.push((name, t));
    }
    main.push_str("\\end{document}\n");
    texts.push(("main.tex", main));
    let with = |edits: &[(usize, &str, &str)]| {
        let mut t = texts.clone();
        for (n, from, to) in edits {
            t[*n].1 = t[*n].1.replacen(from, to, 1);
        }
        t
    };
    let steps: Vec<Step> = vec![
        (with(&[]), false),
        (with(&[]), false),
        (with(&[(1, "P7 starts", "P7 x starts")]), false),
        (with(&[(1, "P7 starts", "P7 xy starts")]), true),
        (with(&[(1, "P7 starts", "P7 xyz starts")]), false),
        // (what the chapter writes changes)
        (with(&[(1, "{Part 1}", "{Part one}")]), false),
        (
            with(&[
                (1, "{Part 1}", "{Part one}"),
                (4, "P3 starts", "P3 x starts"),
            ]),
            false,
        ),
        (
            with(&[
                (1, "P7 starts", "P7 x starts"),
                (4, "P3 starts", "P3 x starts"),
            ]),
            true,
        ),
        (
            with(&[
                (1, "P7 starts", "P7 starts,"),
                (4, "P3 starts", "P3 x starts"),
            ]),
            false,
        ),
    ];
    let dir = scratch("chapters");
    let files = [
        "main.pdf", "main.aux", "main.toc", "c1.aux", "c2.aux", "c3.aux", "c4.aux", "c5.aux",
        "c6.aux",
    ];
    let got = typed(&dir, "1", &files, &steps);
    for k in (1..steps.len()).filter(|&k| !steps[k].1) {
        as_from_scratch(&dir, &files, &steps, &got, k);
    }
    for k in [2, 4, 6, 8] {
        let to = got[k].joined;
        let last = got[k].pages.len();
        assert!(
            to >= Some(last - 3),
            "compile {} joined to {to:?} of {last}",
            k + 1
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A new line moves every later line of its file: the run goes on with the
/// last one's pages all the same, up to the first that prints a line's
/// number or a box report, and what those say, the pages' source lines and
/// every file are those of a compile from scratch. In an environment that
/// goes on over the edit and in one that begins after it, in a file read by
/// the main one, with lines taken away, two edits apart, and stopped.
#[test]
fn a_run_joins_the_last_one_after_a_new_line() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let list = |from: i32, to: i32| -> String {
        let items = (from..=to).map(|i| format!("\\item I{i} starts. {}\n", para.repeat(5)));
        format!(
            "\\begin{{itemize}}\n{}\\end{{itemize}}\\newpage\n",
            items.collect::<String>()
        )
    };
    let paras = |from: i32, to: i32| -> String {
        (from..=to)
            .map(|i| format!("P{i} starts. {}\n\n", para.repeat(5)))
            .collect()
    };
    let head = "\\documentclass{article}\n\\usepackage{fontspec}\n\\newwrite\\lin\n\
                \\begin{document}\n\\immediate\\openout\\lin=\\jobname.lin\n";
    let main = format!(
        "{head}{}{}\\newpage\n\\input{{ch}}\n{}{}\\section{{End}}\\label{{end}}\n\
         \\immediate\\write\\lin{{Line \\the\\inputlineno}}Line \\the\\inputlineno.\n\n\
         \\noindent\\rule{{500pt}}{{1pt}}\n\n{}\\end{{document}}\n",
        paras(1, 16),
        list(1, 30),
        list(31, 60),
        paras(17, 40),
        paras(41, 60),
    );
    let ch = format!("{}\\newpage\n{}\\newpage\n", paras(61, 80), list(61, 70));
    let edit = |t: &str, from: &str, to: &str| t.replacen(from, to, 1);
    let one = edit(&main, "P9 starts", "P9\nstarts");
    let split = edit(&one, "I12 starts.", "I12 starts.\n\n");
    let gone = edit(&split, "P20 starts.", "P20").replacen("\n\nP9\n", " P9 ", 1);
    // (each: the texts, stopped or not, and the page it joins the last run
    // up to at least)
    let steps = [
        (&main, ch.clone(), false, 0),
        (&main, ch.clone(), false, 0),
        (&one, ch.clone(), false, 25),
        (&split, ch.clone(), false, 25),
        (
            &split,
            edit(&ch, "P63 starts.", "P63\n\nstarts."),
            false,
            25,
        ),
        (&split, edit(&ch, "I62 starts.", "I62\nstarts.\n"), true, 0),
        (
            &split,
            edit(&ch, "I62 starts.", "I62 starts.\n\n"),
            false,
            25,
        ),
        (&gone, edit(&ch, "I62 starts.", "I62 starts.\n\n"), false, 0),
        (&gone, ch.clone(), false, 25),
        (&main, ch.clone(), false, 0),
        (&one, ch, true, 0),
        (&one, edit(&paras(61, 80), "P70", "P70\n"), false, 0),
    ];
    let texts: Vec<Step> = (steps.iter())
        .map(|(m, c, stop, _)| {
            let files = vec![("main.tex", m.to_string()), ("ch.tex", c.clone())];
            (files, *stop)
        })
        .collect();
    let dir = scratch("new-line");
    let files = ["main.pdf", "main.aux", "main.lin", "main.log"];
    let got = typed(&dir, "1", &files, &texts);
    for (k, step) in steps.iter().enumerate().skip(1).filter(|(_, s)| !s.2) {
        as_from_scratch(&dir, &files, &texts, &got, k);
        let (to, last) = (got[k].joined.unwrap_or(0), got[k].pages.len());
        assert!(to >= step.3, "compile {} joined to {to} of {last}", k + 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The line-break iterator across a convergence restart from S0 (the run
/// restarts at `s0`, and the convergence tests restore branches with
/// `Globals::restore_branch`): the old run left XeTeX_ext.c's iterator
/// open for the locale string `"zh"`; an edit to `"ja"` makes the same
/// string number in the restarted run, so `linebreak_start` keeps whatever
/// iterator the restore left open. The restarted run must break the
/// Japanese text as a run of its own does (ICU's `line_normal`, not
/// `line_cj`). #2238's test covers a restart from a page (ja-JP to zh-CN).
#[test]
fn a_restart_from_s0_reopens_the_line_break_iterator_it_had() {
    let ipaex = texlive()
        && flashtex_engine::system::find_file(
            "ipaexm.ttf",
            flashtex_engine::resolver::Format::TrueType,
        )
        .is_some();
    if !ipaex {
        eprintln!("skipped: no TeX Live or no ipaexm.ttf (TeX Live's ipaex)");
        return;
    }
    let dir = scratch("brk-s0");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let ja = "あぁいぃうぅえぇおぉかっきゃくゅけょこゎ「漢字」ー々ゝゞヽヾ…‥。、！？・ァアィイ";
    let mut body = String::new();
    for i in 1..=24 {
        body.push_str(&format!("\\section{{Part {i}}}\n"));
        if i == 4 {
            body.push_str("\\XeTeXlinebreaklocale \"zh\"\n");
        }
        for _ in 0..3 {
            body.push_str(&para.repeat(2));
            if i >= 4 {
                body.push_str(&ja.repeat(3));
            }
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\setmainfont{{ipaexm.ttf}}\n\
         \\XeTeXlinebreakskip=0pt plus 1pt\n\\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let edited = doc.replacen(
        "\\XeTeXlinebreaklocale \"zh\"",
        "\\XeTeXlinebreaklocale \"ja\"",
        1,
    );
    assert_ne!(doc, edited);
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let err = sub.join("host.err");
    let o = Path::new(&out);
    let compile = |c: &mut Client, id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        events(c, id).1
    };
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
        ],
        &err,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &doc);
    compile(&mut c, 2, &doc);
    let done = compile(&mut c, 3, &edited);
    let got = std::fs::read(o.join("main.pdf")).unwrap();
    c.bye().unwrap();
    drop(h);
    let log = std::fs::read_to_string(&err).unwrap();
    assert!(log.contains("[conv]"), "no restart from a page: {log}");
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
        ],
        &sub.join("host2.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &edited);
    compile(&mut c, 2, &edited);
    let want = std::fs::read(o.join("main.pdf")).unwrap();
    c.bye().unwrap();
    drop(h);
    assert!(got == want, "the PDFs differ ({done:?}): {log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The convergence jump with unicode-math (changes/checkpoint.ch, "Dead
/// native characters"): every script in an OpenType math font leaves a
/// native character node xetex.web never frees, at a place that moves with
/// an edit; the test reads those nodes as garbage, so a restarted run still
/// converges a few pages on, and its PDF, `.aux` and log are a run of its
/// own's. (Before, every test failed on `mem[..] differs outside what the
/// walk compared` and the rest of the document was typeset again.)
#[test]
fn a_unicode_math_document_converges_past_its_dead_script_glyphs() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("umath");
    let para = "Words and more words that fill the page, with $x_i^2+\\sum_{k=1}^n a_k$ \
                and $\\hat{y}_j$ in them, again and again, until the paragraph is long \
                enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=24 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..4 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
        body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 25 - i));
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{unicode-math}}\n\\begin{{document}}\n{body}\\end{{document}}\n"
    );
    // A word inserted in the middle of the document, as in a keystroke: the
    // later allocations of the paragraph move, and with them where its
    // scripts' dead glyph nodes lie.
    let at = doc.find("\\section{Part 12}").unwrap();
    let at = at + doc[at..].find("Words and more").unwrap() + "Words and".len();
    let edited = format!("{} many{}", &doc[..at], &doc[at..]);
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let err = sub.join("host.err");
    let o = Path::new(&out);
    let outputs = || {
        (
            std::fs::read(o.join("main.pdf")).unwrap(),
            std::fs::read_to_string(o.join("main.aux")).unwrap(),
            std::fs::read_to_string(o.join("main.log")).unwrap(),
        )
    };
    let compile = |c: &mut Client, id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        events(c, id).1
    };
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
        ],
        &err,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &doc);
    compile(&mut c, 2, &doc);
    let done = compile(&mut c, 3, &edited);
    let got = outputs();
    c.bye().unwrap();
    drop(h);
    let log = std::fs::read_to_string(&err).unwrap();
    assert!(log.contains("[conv] jumped"), "no jump: {log}");
    assert!(!log.contains("UNSOUND"), "{log}");
    assert!(
        !log.contains("differs outside what the walk compared"),
        "{log}"
    );
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
        ],
        &sub.join("host2.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    // (twice: the reference's .aux settles as the measured run's did)
    compile(&mut c, 1, &edited);
    compile(&mut c, 2, &edited);
    let want = outputs();
    c.bye().unwrap();
    drop(h);
    assert!(got.0 == want.0, "the PDFs differ ({done:?})");
    assert_eq!(got.1, want.1);
    assert_eq!(got.2, want.2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The convergence jump past a box report: an edit that makes an overfull
/// box sets `show_box`'s `depth_threshold` and `breadth_max`, and
/// `hpack`'s `font_in_short_display`, which the old run never set; glue
/// specifications made in the body leave `ship_out`'s `g` at another
/// address. xetex.web sets each of them before it reads it (`show_box`,
/// `show_eqtb`, `show_sa`, `short_display_n`; `hpack`, `line_break`, a
/// ligature's display; `round_glue` and `g:=glue_ptr(..)`), so between
/// commands they are dead: the run converges a few pages on, and its PDF,
/// `.aux` and log are a run of its own's. (Before, every test failed on
/// `words differ outside what the structural comparison reads` and the
/// rest of the document was typeset again.)
#[test]
fn a_new_box_report_does_not_stop_convergence() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("boxrep");
    let para = "Words and more words that fill the page,\\hskip 0pt plus 1pt again and \
                again,\\hskip 0pt plus 2pt until the paragraph is long enough to break \
                into several lines of text. ";
    let mut body = String::new();
    for i in 1..=24 {
        // (each part's line on the terminal and in the log puts both runs
        // at the start of a line again after the report)
        body.push_str(&format!(
            "\\typeout{{Part {i}}}\\section{{Part {i}}}\\label{{p{i}}}\n"
        ));
        for _ in 0..4 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
        body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 25 - i));
    }
    // (a lost character reported to the log alone, on the first page: both
    // runs' `history` is `warning_issued` before the edit)
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n\
         {{\\tracingonline=0 \\tracinglostchars=1 \\char\"2603}}\n{body}\\end{{document}}\n"
    );
    // An unbreakable box wider than the line, typed in the middle of the
    // document: an `Overfull \hbox` report, the first of the run.
    let at = doc.find("\\section{Part 10}").unwrap();
    let at = at + doc[at..].find("Words and more").unwrap() + "Words and".len();
    let edited = format!(
        "{} \\hbox to 1.2\\textwidth{{a box wider than the line\\hfil}}{}",
        &doc[..at],
        &doc[at..]
    );
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let err = sub.join("host.err");
    let o = Path::new(&out);
    let outputs = || {
        (
            std::fs::read(o.join("main.pdf")).unwrap(),
            std::fs::read_to_string(o.join("main.aux")).unwrap(),
            std::fs::read_to_string(o.join("main.log")).unwrap(),
        )
    };
    let compile = |c: &mut Client, id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        events(c, id).1
    };
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
        ],
        &err,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &doc);
    compile(&mut c, 2, &doc);
    let base = outputs();
    assert!(!base.2.contains("Overfull"), "{}", base.2);
    assert!(base.2.contains("Missing character"), "{}", base.2);
    let done = compile(&mut c, 3, &edited);
    let got = outputs();
    c.bye().unwrap();
    drop(h);
    assert!(got.2.contains("Overfull \\hbox"), "{}", got.2);
    let log = std::fs::read_to_string(&err).unwrap();
    assert!(log.contains("[conv] jumped"), "no jump: {log}");
    assert!(!log.contains("UNSOUND"), "{log}");
    let h = start_with(
        &sub,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
        ],
        &sub.join("host2.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    // (twice: the reference's .aux settles as the measured run's did)
    compile(&mut c, 1, &edited);
    compile(&mut c, 2, &edited);
    let want = outputs();
    c.bye().unwrap();
    drop(h);
    assert!(got.0 == want.0, "the PDFs differ ({done:?})");
    assert_eq!(got.1, want.1);
    // (the log but its `stack positions` line: the end-of-run statistics are
    // accounting, DESIGN.md §1.1 P-T1, and a jump keeps the old run's
    // maxima, `max_buf_stack` of a longer line typed before it among them)
    let pt1 = |log: &str| -> String {
        log.lines()
            .filter(|l| !l.contains(" stack positions out of "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(pt1(&got.2), pt1(&want.2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `history` (`crate::conv::Raise`): an `Overfull \hbox` typed in the
/// middle of a document is its first warning, and taking it out again
/// leaves none before the old run's later one (or none at all). Where the
/// new run's `history` differs from the old run's and nothing else does,
/// the run jumps to the old run's last pages with `history` at the new
/// run's level and the old run's later raises; nothing before the run's end
/// reads it. Every compile's PDF, `.aux` and log are a run of its own's,
/// and so is `history` at the end (the terminal's last line and the exit
/// status read it).
#[test]
fn a_first_warning_does_not_stop_convergence() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("history");
    let para = "Words and more words that fill the page,\\hskip 0pt plus 1pt again and \
                again,\\hskip 0pt plus 2pt until the paragraph is long enough to break \
                into several lines of text. ";
    let wide = " \\hbox to 1.2\\textwidth{a box wider than the line\\hfil}";
    for (case, later) in [("alone", false), ("later", true)] {
        let mut body = String::new();
        for i in 1..=24 {
            // (each part's line on the terminal and in the log puts both
            // runs at the start of a line again after the report)
            body.push_str(&format!(
                "\\typeout{{Part {i}}}\\section{{Part {i}}}\\label{{p{i}}}\n"
            ));
            // (on a page after the convergence point, which is page 11:
            // the jump that takes the warning out carries the old run's
            // raise of `history` through `changes/history.ch`'s counts)
            if later && i == 22 {
                body.push_str(&format!("Words{wide}\n\n"));
            }
            for _ in 0..4 {
                body.push_str(&para.repeat(3));
                body.push_str("\n\n");
            }
            body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 25 - i));
        }
        let doc = format!(
            "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}\\end{{document}}\n"
        );
        let at = doc.find("\\section{Part 10}").unwrap();
        let at = at + doc[at..].find("Words and more").unwrap() + "Words and".len();
        let edited = format!("{}{wide}{}", &doc[..at], &doc[at..]);
        let sub = dir.join(case);
        let (proj, out) = project(&sub, &doc);
        let err = sub.join("host.err");
        let o = Path::new(&out);
        let outputs = || {
            (
                std::fs::read(o.join("main.pdf")).unwrap(),
                std::fs::read_to_string(o.join("main.aux")).unwrap(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
            )
        };
        let compile = |c: &mut Client, id: i64, text: &str| {
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.to_string())];
            c.compile(&r).unwrap();
            events(c, id).1
        };
        // (the end-of-run statistics are accounting, DESIGN.md §1.1 P-T1)
        let pt1 = |log: &str| -> String {
            log.lines()
                .filter(|l| !l.contains(" stack positions out of "))
                .collect::<Vec<_>>()
                .join("\n")
        };
        // each text's outputs as a run of its own makes them
        let reference = |text: &str, name: &str| {
            let h = start_with(
                &sub,
                &[
                    ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                    ("FLASHTEX_UNICODE_INPROCESS", "0"),
                ],
                &sub.join(name),
            );
            let mut c = Client::connect(&h.sock).unwrap();
            // (twice: the reference's .aux settles as the measured run's did)
            compile(&mut c, 1, text);
            compile(&mut c, 2, text);
            let want = outputs();
            c.bye().unwrap();
            want
        };
        let h = start_with(
            &sub,
            &[
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
            ],
            &err,
        );
        let mut c = Client::connect(&h.sock).unwrap();
        compile(&mut c, 1, &doc);
        compile(&mut c, 2, &doc);
        let base = outputs();
        assert_eq!(base.2.contains("Overfull"), later, "{case}: {}", base.2);
        let added = compile(&mut c, 3, &edited);
        let got_added = outputs();
        let removed = compile(&mut c, 4, &doc);
        let got_removed = outputs();
        c.bye().unwrap();
        drop(h);
        let log = std::fs::read_to_string(&err).unwrap();
        assert!(!log.contains("UNSOUND"), "{case}: {log}");
        // the new run's level from its restart on, each time
        // (the second compile of the text unchanged went on from its last
        // page: the edits' runs are the last two)
        let runs: Vec<&str> = log.split("[conv] start page").skip(2).collect();
        assert_eq!(runs.len(), 2, "{case}: {log}");
        for (k, (run, level)) in runs.iter().zip([1, 0]).enumerate() {
            // (the test that holds is the one that set `history` aside: a
            // failed test prints the same line)
            let note = format!("[conv]   history: {level} from here on");
            let lines: Vec<&str> = run.lines().collect();
            assert!(
                lines
                    .windows(2)
                    .any(|w| w[0].contains(": Ok(") && w[1] == note),
                "{case} {k}: no claim with history {level}: {run}"
            );
            assert!(run.contains("[conv] jumped"), "{case} {k}: no jump: {run}");
            // (a run that ends with the old run's warning at its end)
            let end = if later { 1 } else { level };
            assert!(
                run.contains(&format!("[conv] end: history {end}")),
                "{case} {k}: {run}"
            );
        }
        for (got, text, done, name) in [
            (got_added, &edited, added, "added"),
            (got_removed, &doc, removed, "removed"),
        ] {
            let want = reference(text, &format!("{name}.err"));
            assert!(got.0 == want.0, "{case} {name}: the PDFs differ ({done:?})");
            assert_eq!(got.1, want.1, "{case} {name}");
            assert_eq!(pt1(&got.2), pt1(&want.2), "{case} {name}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The register log (`crate::regtrack`): an edit changes the values a
/// `\count` and a `\dimen` register keep at the outer level, as xeCJK's
/// punctuation does its last kern and bound. Later parts set both only
/// inside groups, which save and restore the outer values. Where the old
/// run never reads them again the run jumps to its last pages with the new
/// values put in; where it reads them on its last page (`\the`), the jump
/// goes on before that page. Every compile's PDF, `.aux` and log are a run
/// of its own's.
#[test]
fn registers_the_old_run_does_not_read_do_not_stop_convergence() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("regs");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    for (case, read_at_end) in [("unread", false), ("read", true)] {
        let mut body = String::new();
        for i in 1..=24 {
            body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
            if i == 10 {
                body.push_str("\\keptdim=3pt \\keptcount=7 ");
            }
            if i > 10 {
                body.push_str("{\\keptdim=1pt \\keptcount=2 }");
            }
            for _ in 0..4 {
                body.push_str(&para.repeat(3));
                body.push_str("\n\n");
            }
            body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 25 - i));
        }
        if read_at_end {
            body.push_str("Kept: \\the\\keptdim, \\the\\keptcount.\n");
        }
        let doc = format!(
            "\\documentclass{{article}}\n\\dimendef\\keptdim=200 \\countdef\\keptcount=200\n\
             \\begin{{document}}\n{body}\\end{{document}}\n"
        );
        let edited = doc.replace(
            "\\keptdim=3pt \\keptcount=7 ",
            "\\keptdim=4pt \\keptcount=8 ",
        );
        let sub = dir.join(case);
        let (proj, out) = project(&sub, &doc);
        let err = sub.join("host.err");
        let o = Path::new(&out);
        let outputs = || {
            (
                std::fs::read(o.join("main.pdf")).unwrap(),
                std::fs::read_to_string(o.join("main.aux")).unwrap(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
            )
        };
        let compile = |c: &mut Client, id: i64, text: &str| {
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.to_string())];
            c.compile(&r).unwrap();
            events(c, id).1
        };
        let h = start_with(
            &sub,
            &[
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
            ],
            &err,
        );
        let mut c = Client::connect(&h.sock).unwrap();
        compile(&mut c, 1, &doc);
        compile(&mut c, 2, &doc);
        let done = compile(&mut c, 3, &edited);
        let got = outputs();
        c.bye().unwrap();
        drop(h);
        let log = std::fs::read_to_string(&err).unwrap();
        assert!(!log.contains("UNSOUND"), "{case}: {log}");
        assert!(
            log.contains("2 registers the old run does not read: kept to page"),
            "{case}: {log}"
        );
        assert!(log.contains("[conv] jumped"), "{case}: no jump: {log}");
        if read_at_end {
            assert!(log.contains("(Read)"), "{case}: {log}");
        }
        let h = start_with(
            &sub,
            &[
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_INPROCESS", "0"),
            ],
            &sub.join("host2.err"),
        );
        let mut c = Client::connect(&h.sock).unwrap();
        // (twice: the reference's .aux settles as the measured run's did)
        compile(&mut c, 1, &edited);
        compile(&mut c, 2, &edited);
        let want = outputs();
        c.bye().unwrap();
        drop(h);
        assert!(got.0 == want.0, "{case}: the PDFs differ ({done:?})");
        assert_eq!(got.1, want.1, "{case}");
        // (the log but its `stack positions` line: end-of-run statistics
        // are accounting, DESIGN.md §1.1 P-T1)
        let pt1 = |log: &str| -> String {
            log.lines()
                .filter(|l| !l.contains(" stack positions out of "))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(pt1(&got.2), pt1(&want.2), "{case}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The register log's skip registers (`crate::regtrack::Fix`): an edit
/// changes the glue a `\skip` register keeps at the outer level, as a CJK
/// character typed at a paragraph's start changes xeCJK's
/// `\l__xeCJK_last_skip`: a static specification becomes one of the run's
/// own, one of its own another, and back. Later parts set it only inside
/// groups. Where the old run never reads it again the run jumps to its last
/// pages, whose checkpoints keep the old run's value with the new one as
/// their fix; where it reads it on its last page (`\the`), the jump goes on
/// before that page with the new value put in, and an edit after the
/// convergence point restarts from a fixed checkpoint, which must put the
/// value in again. Every compile's PDF, `.aux` and log are a run of its
/// own's. (Before, the skip register stopped every test: the rest of the
/// document was typeset again.)
#[test]
fn a_skip_register_the_old_run_does_not_read_does_not_stop_convergence() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("skipreg");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    for (case, read_at_end) in [("unread", false), ("read", true)] {
        let mut body = String::new();
        for i in 1..=24 {
            body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
            if i == 10 {
                body.push_str("\\keptskip=\\keptzero ");
            }
            if i > 10 {
                body.push_str("{\\keptskip=1pt }");
            }
            if i == 20 {
                body.push_str("Late. ");
            }
            for _ in 0..4 {
                body.push_str(&para.repeat(3));
                body.push_str("\n\n");
            }
            body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 25 - i));
        }
        if read_at_end {
            body.push_str("Kept: \\the\\keptskip.\n");
        }
        let doc = format!(
            "\\documentclass{{article}}\n\\skipdef\\keptskip=200 \\skipdef\\keptzero=201\n\
             \\begin{{document}}\n{body}\\end{{document}}\n"
        );
        // a static specification (the untouched `\skip201`'s `zero_glue`)
        // becomes the run's own, then another, then static again; and a
        // word typed after the convergence point
        let own = doc.replace("\\keptskip=\\keptzero ", "\\keptskip=3pt plus 1fil ");
        let own_late = own.replace("Late. ", "Later. ");
        let other = own.replace("\\keptskip=3pt plus 1fil ", "\\keptskip=5pt minus 2pt ");
        let sub = dir.join(case);
        let (proj, out) = project(&sub, &doc);
        let err = sub.join("host.err");
        let o = Path::new(&out);
        let outputs = || {
            (
                std::fs::read(o.join("main.pdf")).unwrap(),
                std::fs::read_to_string(o.join("main.aux")).unwrap(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
            )
        };
        let compile = |c: &mut Client, id: i64, text: &str| {
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.to_string())];
            c.compile(&r).unwrap();
            events(c, id).1
        };
        // (the log but its `stack positions` line: end-of-run statistics
        // are accounting, DESIGN.md §1.1 P-T1)
        let pt1 = |log: &str| -> String {
            log.lines()
                .filter(|l| !l.contains(" stack positions out of "))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let h = start_with(
            &sub,
            &[
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
            ],
            &err,
        );
        let mut c = Client::connect(&h.sock).unwrap();
        compile(&mut c, 1, &doc);
        compile(&mut c, 2, &doc);
        let mut got = vec![];
        for (k, text) in [&own, &own_late, &other, &doc].into_iter().enumerate() {
            let done = compile(&mut c, 3 + k as i64, text);
            got.push((text.clone(), outputs(), done));
        }
        c.bye().unwrap();
        drop(h);
        let log = std::fs::read_to_string(&err).unwrap();
        assert!(!log.contains("UNSOUND"), "{case}: {log}");
        // (the second compile of the text unchanged went on from its last
        // page: the edits' runs are the last four)
        let runs: Vec<&str> = log.split("[conv] start page").skip(2).collect();
        assert_eq!(runs.len(), 4, "{case}: {log}");
        for (k, run) in runs.iter().enumerate() {
            if k == 1 {
                // (the late word: nothing but the text after it differs)
                continue;
            }
            assert!(
                run.contains("1 pointer values the old run does not read: kept to page"),
                "{case} {k}: {run}"
            );
            assert!(run.contains("[conv] jumped"), "{case} {k}: no jump: {run}");
        }
        // (the late word's run restarts from a checkpoint the jump took over)
        assert!(
            runs[1].contains("with 1 pointer value fixes"),
            "{case}: {}",
            runs[1]
        );
        if read_at_end {
            assert!(log.contains("(Read)"), "{case}: {log}");
        }
        for (n, (text, got, done)) in got.into_iter().enumerate() {
            let h = start_with(
                &sub,
                &[
                    ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                    ("FLASHTEX_UNICODE_INPROCESS", "0"),
                ],
                &sub.join(format!("ref{n}.err")),
            );
            let mut c = Client::connect(&h.sock).unwrap();
            // (twice: the reference's .aux settles as the measured run's did)
            compile(&mut c, 1, &text);
            compile(&mut c, 2, &text);
            let want = outputs();
            c.bye().unwrap();
            drop(h);
            assert!(got.0 == want.0, "{case} {n}: the PDFs differ ({done:?})");
            assert_eq!(got.1, want.1, "{case} {n}");
            assert_eq!(pt1(&got.2), pt1(&want.2), "{case} {n}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The register log's macros and sparse registers (lane xe-incr-2): an edit
/// changes a value the document keeps at the outer level, as a CJK
/// character typed at a paragraph's start changes xeCJK's and expl3's
/// scratch macros and xeCJK's last penalty (`\l__xeCJK_last_penalty_int`,
/// a register above 255):
/// * `saved`: a macro, then defined again in a group that spans many pages,
///   so that their checkpoints hold the edited value on the save stack;
/// * `let`: a macro `\let` to one of two others, and set to the first again
///   in later groups, which e-TeX does not save where it has that value (the
///   old run) and saves where it has the other (the new run);
/// * `sparse`: `\count300`, set again only inside later groups.
///
/// Where the old run never reads the value again the run jumps to its last
/// pages (and, with `\the` or the macro on the last page, stops before
/// it); an edit after the convergence point restarts from a checkpoint the
/// jump took over. Every compile's PDF, `.aux` and log are a run of its
/// own's. (Before, each stopped every test: the rest of the document was
/// typeset again.)
#[test]
fn macros_and_sparse_registers_the_old_run_does_not_read_do_not_stop_convergence() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("keptvals");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    // (name, preamble, at part 10, after part 10, at part 22, at the end
    // when read, the edits' texts at part 10, what the jump reports)
    type Case<'a> = (
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        [&'a str; 2],
        &'a str,
    );
    let cases: [Case; 4] = [
        (
            "saved",
            "\\def\\keptmac{A}",
            "\\def\\keptmac{A}\\begingroup\\def\\keptmac{inner}",
            "",
            "\\endgroup ",
            "",
            ["\\def\\keptmac{B}", "\\def\\keptmac{CC}"],
            "pointer values the old run does not read: kept to page",
        ),
        (
            "saved-read",
            "\\def\\keptmac{A}",
            "\\def\\keptmac{A}\\begingroup\\def\\keptmac{inner}",
            "",
            "\\endgroup ",
            "Kept: \\keptmac.\n",
            ["\\def\\keptmac{B}", "\\def\\keptmac{CC}"],
            "pointer values the old run does not read: kept to page",
        ),
        (
            "let",
            "\\def\\keptA{A}\\def\\keptB{B}\\def\\keptC{C}",
            "\\let\\keptmac\\keptA ",
            "{\\let\\keptmac\\keptA}",
            "",
            "",
            ["\\let\\keptmac\\keptB ", "\\let\\keptmac\\keptC "],
            "pointer values the old run does not read: kept to page",
        ),
        (
            "sparse",
            "\\countdef\\keptcount=300",
            "\\keptcount=5 ",
            "{\\keptcount=1 }",
            "",
            "",
            ["\\keptcount=7 ", "\\keptcount=9 "],
            "registers the old run does not read: kept to page",
        ),
    ];
    for (case, pre, at10, after10, at22, end, edits, note) in cases {
        let mut body = String::new();
        for i in 1..=24 {
            body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
            if i == 10 {
                body.push_str(at10);
            }
            if i > 10 {
                body.push_str(after10);
            }
            if i == 22 {
                body.push_str(at22);
            }
            if i == 20 {
                body.push_str("Late. ");
            }
            for _ in 0..4 {
                body.push_str(&para.repeat(3));
                body.push_str("\n\n");
            }
            body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 25 - i));
        }
        body.push_str(end);
        let doc = format!(
            "\\documentclass{{article}}\n{pre}\n\\begin{{document}}\n{body}\\end{{document}}\n"
        );
        let first = at10.replacen(at10.split("\\begingroup").next().unwrap(), edits[0], 1);
        let second = at10.replacen(at10.split("\\begingroup").next().unwrap(), edits[1], 1);
        let own = doc.replacen(at10, &first, 1);
        let own_late = own.replace("Late. ", "Later. ");
        let other = own.replacen(&first, &second, 1);
        let sub = dir.join(case);
        let (proj, out) = project(&sub, &doc);
        let err = sub.join("host.err");
        let o = Path::new(&out);
        let outputs = || {
            (
                std::fs::read(o.join("main.pdf")).unwrap(),
                std::fs::read_to_string(o.join("main.aux")).unwrap(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
            )
        };
        let compile = |c: &mut Client, id: i64, text: &str| {
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.to_string())];
            c.compile(&r).unwrap();
            events(c, id).1
        };
        // (the log but its `stack positions` line: end-of-run statistics
        // are accounting, DESIGN.md §1.1 P-T1)
        let pt1 = |log: &str| -> String {
            log.lines()
                .filter(|l| !l.contains(" stack positions out of "))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let h = start_with(
            &sub,
            &[
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
            ],
            &err,
        );
        let mut c = Client::connect(&h.sock).unwrap();
        compile(&mut c, 1, &doc);
        compile(&mut c, 2, &doc);
        let mut got = vec![];
        for (k, text) in [&own, &own_late, &other, &doc].into_iter().enumerate() {
            let done = compile(&mut c, 3 + k as i64, text);
            got.push((text.clone(), outputs(), done));
        }
        c.bye().unwrap();
        drop(h);
        let log = std::fs::read_to_string(&err).unwrap();
        assert!(!log.contains("UNSOUND"), "{case}: {log}");
        let runs: Vec<&str> = log.split("[conv] start page").skip(2).collect();
        assert_eq!(runs.len(), 4, "{case}: {log}");
        for (k, run) in runs.iter().enumerate() {
            if k == 1 {
                // (the late word: nothing but the text after it differs)
                continue;
            }
            assert!(run.contains(note), "{case} {k}: {run}");
            assert!(run.contains("[conv] jumped"), "{case} {k}: no jump: {run}");
        }
        if !end.is_empty() {
            assert!(log.contains("(Read)"), "{case}: {log}");
        }
        for (n, (text, got, done)) in got.into_iter().enumerate() {
            let h = start_with(
                &sub,
                &[
                    ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                    ("FLASHTEX_UNICODE_INPROCESS", "0"),
                ],
                &sub.join(format!("ref{n}.err")),
            );
            let mut c = Client::connect(&h.sock).unwrap();
            // (twice: the reference's .aux settles as the measured run's did)
            compile(&mut c, 1, &text);
            compile(&mut c, 2, &text);
            let want = outputs();
            c.bye().unwrap();
            drop(h);
            assert!(got.0 == want.0, "{case} {n}: the PDFs differ ({done:?})");
            assert_eq!(got.1, want.1, "{case} {n}");
            assert_eq!(pt1(&got.2), pt1(&want.2), "{case} {n}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// READ-TRACK (`crate::dormant`, docs/design/engine-v2/READ-TRACK.md): a
/// command with an optional argument, alone on its line, peeks at the next
/// line and then typesets pages. Keystrokes at the start of that line after
/// the first change only its unread rest: the run jumps to the old run's
/// last page before it reads the line (here the `\end{document}` line's, and
/// one read before more pages), and every compile's PDF, `.aux` and log are
/// a run of its own's.
#[test]
fn a_dormant_line_is_kept_until_it_is_read() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let para = |i: usize, w: &str| {
        format!(
            "Paragraph {i} with the word {w}, and enough text to fill a few lines of the \
             page so that the document ships several pages.\n\n"
        )
    };
    let tail: String = (0..160).map(|i| para(i, "tail")).collect();
    let more: String = (0..60).map(|i| para(i, "more")).collect();
    let body: String = (0..40).map(|i| para(i, "body")).collect();
    // (`hyper`: the kept pages make links, destinations and outline entries,
    // which the document taken over at the jump must hold, READ-TRACK-3)
    let parts: String = (0..8)
        .map(|i| {
            format!(
                "\\section{{Part {i}}}\\label{{part{i}}}See part~\\ref{{part{}}}.\n\n{}",
                (i + 3) % 8,
                (0..20).map(|j| para(j, "part")).collect::<String>()
            )
        })
        .collect();
    for (name, line, pre, tail) in [
        ("end", "", "", tail.as_str()),
        ("read", "Zword \\more\n", "", tail.as_str()),
        ("hyper", "", "\\usepackage{hyperref}\n", parts.as_str()),
    ] {
        let dir = scratch(&format!("dormant-{name}"));
        let doc = format!(
            "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n{pre}\
             \\newcommand\\tail[1][]{{#1{tail}}}\n\\newcommand\\more{{{more}}}\n\
             \\begin{{document}}\n{body}\\tail\n{line}\\end{{document}}\n"
        );
        let at = doc.find("\\tail\n").unwrap() + "\\tail\n".len();
        let keys: Vec<String> = (1..=3)
            .map(|k| {
                let mut t = doc.clone();
                t.insert_str(at, &"x".repeat(k));
                t
            })
            .collect();
        let sub = dir.join("run");
        let (proj, out) = project(&sub, &doc);
        let err = sub.join("host.err");
        let o = Path::new(&out);
        let outputs = || {
            (
                std::fs::read(o.join("main.pdf")).unwrap(),
                std::fs::read_to_string(o.join("main.aux")).unwrap(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
            )
        };
        let compile = |c: &mut Client, id: i64, text: &str| {
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.to_string())];
            c.compile(&r).unwrap();
            events(c, id).1
        };
        let h = start_with(
            &sub,
            &[
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
            ],
            &err,
        );
        let mut c = Client::connect(&h.sock).unwrap();
        compile(&mut c, 1, &doc);
        compile(&mut c, 2, &doc);
        let mut got = vec![];
        for (k, text) in keys.iter().enumerate() {
            compile(&mut c, 3 + k as i64, text);
            got.push(outputs());
        }
        c.bye().unwrap();
        drop(h);
        let log = std::fs::read_to_string(&err).unwrap();
        assert!(
            log.contains("a dormant line"),
            "{name}: no dormant line: {log}"
        );
        assert!(log.contains("[conv] jumped"), "{name}: no jump: {log}");
        assert!(
            log.contains("pages taken over"),
            "{name}: the old documents were not taken over: {log}"
        );
        assert!(!log.contains("UNSOUND"), "{name}: {log}");
        for (text, got) in keys.iter().zip(got) {
            let h = start_with(
                &sub,
                &[
                    ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                    ("FLASHTEX_UNICODE_INPROCESS", "0"),
                ],
                &sub.join("host2.err"),
            );
            let mut c = Client::connect(&h.sock).unwrap();
            compile(&mut c, 1, text);
            compile(&mut c, 2, text);
            let want = outputs();
            c.bye().unwrap();
            drop(h);
            assert!(got.0 == want.0, "{name}: the PDFs differ");
            assert_eq!(got.1, want.1, "{name}");
            assert_eq!(got.2, want.2, "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The bundle's fonts by name (#1783) in both kinds of run: in the host's
/// own process (`crate::resident`'s kept catalog, the app's default) and in
/// a process of its own. Opt-in: `FLASHTEX_TEST_FONT_BUNDLE=<digest>@<url>`
/// names a bundle with the font-name index (texbundle-tl2026-4 or later, or
/// one `texbundle.py pack --font-index-tool` made); the resolver is forced
/// to it, so TeX Live's fonts are not what is found.
#[test]
fn bundle_fonts_are_found_by_name_resident_or_not() {
    let Some((digest, url)) = std::env::var("FLASHTEX_TEST_FONT_BUNDLE")
        .ok()
        .and_then(|v| {
            v.split_once('@')
                .map(|(d, u)| (d.to_string(), u.to_string()))
        })
    else {
        eprintln!("skipped: FLASHTEX_TEST_FONT_BUNDLE is not set");
        return;
    };
    let doc = "\\documentclass{article}\n\\usepackage{fontspec}\n\
               \\setmainfont{TeX Gyre Pagella}\n\\begin{document}\nHello, \\textbf{bold}.\n\\end{document}\n";
    // short: the bundle's paths stay well under XDV's 255 bytes
    let cache = PathBuf::from(format!("/tmp/ftxbfi-{}", std::process::id()));
    for inproc in ["1", "0"] {
        let dir = scratch(&format!("bfi-{inproc}"));
        let (proj, out) = project(&dir, doc);
        let allow = format!("{digest}@{url}");
        let envs = [
            ("FLASHTEX_UNICODE_INPROCESS", inproc),
            ("FLASHTEX_RESOLVER", "bundle"),
            ("FLASHTEX_BUNDLE_URL", url.as_str()),
            ("FLASHTEX_BUNDLE_DIGEST", digest.as_str()),
            ("FLASHTEX_BUNDLE_ALLOW_FETCH", allow.as_str()),
            ("FLASHTEX_BUNDLE_CACHE_DIR", cache.to_str().unwrap()),
        ];
        let h = start_with(&dir, &envs, &dir.join("err.txt"));
        let mut c = Client::connect(&h.sock).unwrap();
        // twice: the second run of a resident engine reuses its kept catalog
        for id in [1, 2] {
            c.compile(&request(id, &proj, &out)).unwrap();
            let (ev, done) = events(&mut c, id);
            assert_eq!(
                done.str_field("status"),
                Some("ok"),
                "inproc={inproc} run {id}: {done:?}"
            );
            let fonts: Vec<_> = ev
                .iter()
                .filter_map(|e| match e {
                    Event::Font(f) => Some(f.info.str_field("ps_name").unwrap_or("").to_string()),
                    _ => None,
                })
                .collect();
            if id == 1 {
                for want in ["TeXGyrePagella-Regular", "TeXGyrePagella-Bold"] {
                    assert!(
                        fonts.iter().any(|p| p == want),
                        "inproc={inproc}: {fonts:?}"
                    );
                }
            }
        }
        c.bye().unwrap();
        drop(h);
        let _ = std::fs::remove_dir_all(&dir);
    }
    let _ = std::fs::remove_dir_all(&cache);
}

/// `--list-fonts` and `--list-math-fonts` (app-parity row A9): the
/// families the host's lookup catalog finds by name, one a line, sorted;
/// `FLASHTEX_FONT_DIRS` counts, as it does for a compile. The names are
/// ones TeX Live's `xetex` found in `apps/mac/Fonts` (the oracle run cited
/// by `fontmgr::catalog`'s `the_families_are_the_names_xelatex_finds`).
/// Needs no TeX.
#[test]
fn the_font_lists_name_the_families_a_lookup_finds() {
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts");
    // the catalog's name cache, never the user's
    let cache = scratch("font-list");
    let list = |flag: &str| -> Vec<String> {
        let out = Command::new(env!("CARGO_BIN_EXE_flashtex-host-unicode"))
            .arg(flag)
            .env("FLASHTEX_FONT_DIRS", &fonts)
            .env("FLASHTEX_CACHE_DIR", &cache)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{flag}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(String::from)
            .collect()
    };
    let all = list("--list-fonts");
    for f in [
        "Latin Modern Math",
        "Latin Modern Roman",
        "Latin Modern Sans",
        "TeX Gyre Termes",
    ] {
        assert!(all.iter().any(|x| x == f), "{f} in {all:?}");
    }
    let mut sorted = all.clone();
    sorted.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
    sorted.dedup();
    assert_eq!(all, sorted, "sorted, once each");
    let math = list("--list-math-fonts");
    for f in ["Latin Modern Math", "NewComputerModernMath"] {
        assert!(math.iter().any(|x| x == f), "{f} in {math:?}");
    }
    assert!(!math.iter().any(|x| x == "Latin Modern Roman"), "{math:?}");
    assert!(
        math.iter().all(|m| all.contains(m)),
        "every math family is listed"
    );
    let _ = std::fs::remove_dir_all(&cache);
}

/// FS-WATCH in the Unicode host (`flashtex_runtime::fswatch`, as in the
/// pdfTeX host): a file outside the document that the preamble read is
/// vouched for by the kernel's events at the next compile's check of S₀
/// (no `stat`), and a change to it is still seen: the compile after it
/// runs the preamble again.
///
/// The host runs with no racy window (`FLASHTEX_RACY_MS=0`, as
/// `flashtex_runtime::fswatch`'s own test): a signature is racy, and never
/// kept, within 2 s of the file's modification time *or its change time*
/// (`StatSig`), and the change time of a file just written cannot be put
/// back. With the window, the second compile's check kept the signature
/// only where the first two compiles took over 2 s: a cold format build,
/// or a slow runner. A warm M5 Pro takes 0.6 s, and the test failed there
/// every time (main's `rust flashtex-xetex (macos-15)`, run 42912571683).
/// Without the window the change is seen by the watcher's event alone.
#[test]
fn files_outside_the_document_are_watched_and_their_changes_seen() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("fswatch");
    // the file outside the document
    let ext = dir.join("ext").join("ext.tex");
    std::fs::create_dir_all(ext.parent().unwrap()).unwrap();
    let write_ext =
        |word: &str| std::fs::write(&ext, format!("\\def\\extword{{{word}}}\n")).unwrap();
    write_ext("Alpha");
    let ext = std::fs::canonicalize(&ext).unwrap();
    let doc = |body: &str| {
        format!(
            "\\documentclass{{article}}\n\\input{{{}}}\n\\typeout{{EXT:\\extword}}\n\
             \\begin{{document}}\n{body} \\extword.\n\\end{{document}}\n",
            ext.display()
        )
    };
    let (proj, out) = project(&dir, &doc("One"));
    let err = dir.join("host.err");
    let h = start_with(
        &dir,
        &[("FLASHTEX_FSWATCH_DEBUG", "1"), ("FLASHTEX_RACY_MS", "0")],
        &err,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    let log = || std::fs::read_to_string(Path::new(&out).join("main.log")).unwrap();
    let compile = |c: &mut Client, id: i64, text: String| {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text)];
        c.compile(&r).unwrap();
        let (_, done) = events(c, id);
        assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    };
    compile(&mut c, 1, doc("One"));
    assert!(log().contains("EXT:Alpha"), "{}", log());
    // an edit in the body: S₀ holds, and its check keeps the file's
    // signature from the watcher's first `stat` of it
    compile(&mut c, 2, doc("Two"));
    assert!(log().contains("EXT:Alpha"), "{}", log());
    // the file changes (to another length: its signature differs on any
    // file system's time stamps): the next compile's check sees its event,
    // `stat`s it again, and the preamble runs again
    write_ext("Beta");
    compile(&mut c, 3, doc("Two"));
    assert!(log().contains("EXT:Beta"), "{}", log());
    c.bye().unwrap();
    drop(h);
    let said = std::fs::read_to_string(&err).unwrap();
    let ext = ext.to_string_lossy();
    assert!(
        said.lines().any(|l| l.starts_with("[fswatch] stat ")
            && l.contains(&*ext)
            && l.ends_with(": kept")),
        "the host's checks did not watch {ext}:\n{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// FS-WATCH and LOOKUP-SKIP for what the document's body reads (lane
/// XE-WATCH): a file outside the document that a page `\input`s, and a
/// lookup there that finds nothing, are checked at each keystroke's
/// restart search (`resident::Engine::changes`) as the watches vouch for
/// them and from the lookup's proof, as in the pdfTeX host, and not by a
/// `stat` and a kpathsea search each; a change to either is still seen.
/// The keystrokes are on the last page, so the run starts from a page
/// checkpoint after both: a change missed there leaves the old text.
#[test]
fn files_and_lookups_outside_the_document_in_the_body_are_watched() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("fswatch-body");
    let ext_dir = dir.join("ext");
    std::fs::create_dir_all(&ext_dir).unwrap();
    let ext_dir = std::fs::canonicalize(&ext_dir).unwrap();
    let (ext, late) = (ext_dir.join("ext.tex"), ext_dir.join("late.tex"));
    let write_ext =
        |word: &str| std::fs::write(&ext, format!("\\def\\extword{{{word}}}\n")).unwrap();
    write_ext("Alpha");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let filler = |n: usize| {
        let mut b = String::new();
        for i in 0..n {
            b.push_str(&format!("\\section{{Part {i}}}\n"));
            for _ in 0..6 {
                b.push_str(&para.repeat(3));
                b.push_str("\n\n");
            }
        }
        b
    };
    let doc = |end: &str| {
        format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n{}\
             \\input{{{}}}\\typeout{{EXT:\\extword}}\\extword.\n\
             \\IfFileExists{{{}}}{{\\input{{{}}}}}{{\\typeout{{NO LATE}}}}\n\n{}{end}\n\\end{{document}}\n",
            filler(2),
            ext.display(),
            late.display(),
            late.display(),
            filler(4)
        )
    };
    let (proj, out) = project(&dir, &doc("End 0."));
    let err = dir.join("host.err");
    let h = start_with(
        &dir,
        &[("FLASHTEX_FSWATCH_DEBUG", "1"), ("FLASHTEX_RACY_MS", "0")],
        &err,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    let log = || std::fs::read_to_string(Path::new(&out).join("main.log")).unwrap();
    let compile = |c: &mut Client, id: i64| -> String {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), doc(&format!("End {id}.")))];
        c.compile(&r).unwrap();
        let (_, done) = events(c, id);
        assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
        done.get("starts")
            .and_then(Json::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default()
    };
    compile(&mut c, 1);
    assert!(
        log().contains("EXT:Alpha") && log().contains("NO LATE"),
        "{}",
        log()
    );
    // keystrokes on the last page: from a page checkpoint after the input
    let s2 = compile(&mut c, 2);
    let s3 = compile(&mut c, 3);
    assert!(
        log().contains("EXT:Alpha") && log().contains("NO LATE"),
        "{}",
        log()
    );
    assert_eq!((s2.as_str(), s3.as_str()), ("page", "page"));
    // the file changes (to another length): seen, and read again
    write_ext("Beta");
    compile(&mut c, 4);
    assert!(log().contains("EXT:Beta"), "{}", log());
    compile(&mut c, 5);
    assert!(log().contains("EXT:Beta"), "{}", log());
    // the file the lookup did not find appears: found, and read
    std::fs::write(&late, "\\typeout{LATE:here}\n").unwrap();
    compile(&mut c, 6);
    assert!(
        log().contains("LATE:here") && !log().contains("NO LATE"),
        "{}",
        log()
    );
    c.bye().unwrap();
    drop(h);
    let said = std::fs::read_to_string(&err).unwrap();
    // the restart search took both from the watches: a signature of the
    // input, and the lookup's proof (kpathsea's readable test of the name)
    for (what, p) in [("stat", &ext), ("readable", &late)] {
        let p = p.to_string_lossy();
        assert!(
            said.lines()
                .any(|l| l.starts_with(&format!("[fswatch] {what}")) && l.contains(&*p)),
            "the host's checks did not watch {p} ({what}):\n{said}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `font` (an sfnt file) with `from` replaced by `to` (as long) in its
/// `name` table's Mac Roman and UTF-16BE strings: a family no machine has
/// installed.
fn renamed_font(font: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut d = font.to_vec();
    let u16_at = |d: &[u8], i: usize| u16::from_be_bytes([d[i], d[i + 1]]) as usize;
    let u32_at =
        |d: &[u8], i: usize| u32::from_be_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
    let (off, len) = (0..u16_at(&d, 4))
        .map(|k| 12 + 16 * k)
        .find(|&r| &d[r..r + 4] == b"name")
        .map(|r| (u32_at(&d, r + 8), u32_at(&d, r + 12)))
        .expect("a name table");
    let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
    let mut n = 0;
    for (a, b) in [
        (from.as_bytes().to_vec(), to.as_bytes().to_vec()),
        (utf16(from), utf16(to)),
    ] {
        let mut i = off;
        while i + a.len() <= off + len {
            if d[i..i + a.len()] == a[..] {
                d[i..i + a.len()].copy_from_slice(&b);
                n += 1;
                i += a.len();
            } else {
                i += 1;
            }
        }
    }
    assert!(n > 0, "{from} is not in the name table");
    d
}

/// A font installed between compiles is found by a lookup by name in the
/// document's body, as by compiles in processes of their own (the oracle,
/// `FLASHTEX_UNICODE_INPROCESS=0`). The lookup comes after S₀, whose key
/// watches the font directories only for a lookup made before it, and the
/// edit is on the last page: a page checkpoint after the lookup's page
/// stood for the edit, with the lookup's old answer (the font not found)
/// and the catalog its run had made, which a run from it used again.
#[test]
fn a_font_installed_after_a_lookup_in_the_body_is_found() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("installed");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::from("{\\fontspec{TeX Gyre Prob3x}A lookup by name.}\n\n");
    for i in 1..=6 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for _ in 0..8 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}See~\\ref{{p2}}.\n\\end{{document}}\n"
    );
    let edited = doc.replace("See~", "Look at~");
    let font = renamed_font(
        &std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../apps/mac/Fonts/texgyrecursor-regular.otf"),
        )
        .unwrap(),
        "Cursor",
        "Prob3x",
    );
    type Out = (String, Option<String>, Vec<Vec<u8>>, Vec<String>);
    let run = |tag: &str, envs: &[(&str, &str)]| -> Vec<Out> {
        let sub = dir.join(tag);
        let fonts = sub.join("fonts");
        std::fs::create_dir_all(&fonts).unwrap();
        let (proj, out) = project(&sub, &doc);
        let cache = sub.join("cache");
        let mut e = vec![
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_FONT_DIRS", fonts.to_str().unwrap()),
            ("FLASHTEX_CACHE_DIR", cache.to_str().unwrap()),
        ];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, text) in [&doc, &doc, &edited, &edited].into_iter().enumerate() {
            if i == 2 {
                std::fs::write(fonts.join("prob3x.otf"), &font).unwrap();
            }
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (ev, done) = events(&mut c, id);
            let starts = done
                .get("starts")
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            let pages = ev
                .iter()
                .filter_map(|e| match e {
                    Event::Page(p) => Some(p.encode()),
                    _ => None,
                })
                .collect();
            let fonts = ev
                .iter()
                .filter_map(|e| match e {
                    Event::Font(f) => Some(f.info.str_field("ps_name").unwrap_or("").to_string()),
                    _ => None,
                })
                .collect();
            outs.push((
                starts,
                done.str_field("status").map(String::from),
                pages,
                fonts,
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run("own", &[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    let got = run("resident", &[]);
    // the oracle: not found before, found once installed
    let found = |o: &Out| o.3.iter().any(|f| f == "TeXGyreProb3x-Regular");
    assert!(
        !found(&own[1]) && found(&own[2]),
        "{:?} / {:?}",
        own[1].3,
        own[2].3
    );
    // (the second compile went on from a page: the test's premise; the
    // third, after the install, from S₀; the fourth from a page again)
    assert!(got[1].0.starts_with("page"), "{:?}", got[1].0);
    assert!(got[2].0.starts_with("s0"), "{:?}", got[2].0);
    assert!(got[3].0.starts_with("page"), "{:?}", got[3].0);
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert_eq!(a.1, b.1, "compile {}: the status ({})", i + 1, a.0);
        assert_eq!(a.3, b.3, "compile {}: the fonts ({})", i + 1, a.0);
        assert!(a.2 == b.2, "compile {}: the pages differ ({})", i + 1, a.0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `\include{chapters/one}` with the output directory elsewhere (#1654):
/// xelatex with `-output-directory` stops at `\openout` of
/// `chapters/one.aux`, and the host makes `chapters/` there, in a compile
/// in the host process and in a run of its own alike; the second pass
/// reads it back.
#[test]
fn an_include_in_a_subdirectory_writes_its_aux_under_the_output_directory() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("subdir");
    let main = "\\documentclass{article}\n\\begin{document}\nSee \\ref{one}.\n\
                \\include{chapters/one}\n\\end{document}\n";
    let mut auxes = vec![];
    for inproc in ["1", "0"] {
        let sub = dir.join(format!("inproc{inproc}"));
        let (proj, out) = project(&sub, main);
        std::fs::create_dir_all(proj.join("chapters")).unwrap();
        std::fs::write(
            proj.join("chapters/one.tex"),
            "\\section{One}\\label{one}\nText.\n",
        )
        .unwrap();
        let h = start_with(
            &sub,
            &[("FLASHTEX_UNICODE_INPROCESS", inproc)],
            &sub.join("host.err"),
        );
        let mut c = Client::connect(&h.sock).unwrap();
        for id in 1..=2 {
            c.compile(&request(id, &proj, &out)).unwrap();
            let (_, done) = events(&mut c, id);
            assert_eq!(
                done.str_field("status"),
                Some("ok"),
                "inproc {inproc}, compile {id}: {done}"
            );
        }
        let aux = std::fs::read_to_string(Path::new(&out).join("chapters/one.aux"))
            .unwrap_or_else(|e| panic!("inproc {inproc}: chapters/one.aux: {e}"));
        assert!(aux.contains("\\newlabel{one}"), "inproc {inproc}: {aux}");
        assert!(!proj.join("chapters/one.aux").exists());
        auxes.push(aux);
        c.bye().unwrap();
    }
    assert_eq!(auxes[0], auxes[1], "in process and a run of its own");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `diag-v1` from the engine's own record (`crate::diag`, the pdfTeX
/// engine's side channel ported): an error's `DIAG` is exact, with the
/// column of TeX's split, the macro chain TeX's context leaves out under
/// LaTeX (`\errorcontextlines=-1`) and the macro's definition site; an
/// overfull box's is placed at its first character; and an incremental
/// compile (from a page checkpoint, from S₀) sends exactly the `DIAG`s a
/// compile from scratch of the same text sends.
#[test]
fn diags_come_from_the_engine_and_hold_across_edits() {
    use flashtex_display_list::diag::{Diag, CAPABILITY};
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-host-diag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=6 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for k in 0..8 {
            body.push_str(&para.repeat(3));
            if i == 3 && k == 2 {
                body.push_str("\n\\wrap{café x}\n");
            }
            if i == 5 && k == 1 {
                body.push_str("\n\\hbox to 1em{overfull naïve box}\n");
            }
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\
         \\newcommand{{\\inner}}[1]{{\\undefinedmacro #1}}\n\
         \\newcommand{{\\wrap}}[1]{{\\inner{{#1}}.}}\n\
         \\begin{{document}}\n{body}See~\\ref{{p2}} and~\\ref{{nowhere}}.\n\\end{{document}}\n"
    );
    let texts = [
        doc.clone(),
        doc.replace("See~", "Look at~"),
        doc.replacen("Words and more", "Wards and more", 1),
        doc.clone(),
    ];
    // (paths in the project's directory, which differs between the hosts,
    // made relative to it)
    fn rel(p: &mut Option<String>, root: &str) {
        if let Some(s) = p {
            *s = s.replace(root, "<proj>");
        }
    }
    let compile = |c: &mut Client, id: i64, proj: &Path, out: &str, text: &str| {
        let root = proj.to_str().unwrap().to_string();
        let mut r = request(id, proj, out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        let (ev, done) = events(c, id);
        let diags: Vec<Diag> = ev
            .iter()
            .filter_map(|e| match e {
                Event::Diag(d) => {
                    let mut d = d.clone();
                    d.id = 0;
                    rel(&mut d.file, &root);
                    if let Some(e) = d.end.as_mut() {
                        rel(&mut e.file, &root);
                    }
                    for f in d.trace.iter_mut() {
                        if let Some(l) = f.loc.as_mut() {
                            rel(&mut l.file, &root);
                        }
                        if let Some(l) = f.def.as_mut() {
                            rel(&mut l.file, &root);
                        }
                    }
                    Some(d)
                }
                _ => None,
            })
            .collect();
        let starts = done
            .get("starts")
            .and_then(Json::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        (starts, diags)
    };
    // one host, a compile per text: incremental after the first
    let sub = dir.join("run");
    let (proj, out) = project(&sub, &doc);
    let envs = [("FLASHTEX_PIN_CLOCK", "1760000000.5")];
    let h = start_with(&sub, &envs, &sub.join("host.err"));
    let mut c = Client::connect_accepting(&h.sock, &[CAPABILITY]).unwrap();
    let got: Vec<(String, Vec<Diag>)> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| compile(&mut c, i as i64 + 1, &proj, &out, t))
        .collect();
    c.bye().unwrap();
    drop(h);
    let starts: Vec<&str> = got.iter().map(|g| g.0.as_str()).collect();
    assert!(starts[1].starts_with("page"), "{starts:?}");
    assert!(starts[2].starts_with("s0"), "{starts:?}");

    // what the first compile says
    let d = &got[0].1;
    let err = d
        .iter()
        .find(|x| x.code == "tex/undefined-control-sequence")
        .unwrap_or_else(|| panic!("no undefined control sequence: {d:#?}"));
    assert!(err.exact, "{err:#?}");
    let line = doc.lines().position(|l| l.starts_with("\\wrap{")).unwrap() as i64 + 1;
    assert_eq!(err.line, Some(line), "{err:#?}");
    // TeX has read the whole call `\wrap{café x}` (a column in UTF-8 bytes)
    assert_eq!(err.col, Some("\\wrap{café x}".len() as i64), "{err:#?}");
    assert_eq!(
        err.range,
        Some((0, "\\wrap{café x}".len() as i64)),
        "{err:#?}"
    );
    let names: Vec<&str> = err.trace.iter().filter_map(|f| f.name.as_deref()).collect();
    assert!(
        names.contains(&"\\inner") && names.contains(&"\\wrap"),
        "{err:#?}"
    );
    let inner = err
        .trace
        .iter()
        .find(|f| f.name.as_deref() == Some("\\inner"))
        .unwrap();
    let def_line = doc.lines().position(|l| l.contains("{\\inner}")).unwrap() as i64 + 1;
    assert_eq!(
        inner.def.as_ref().and_then(|l| l.line),
        Some(def_line),
        "{inner:#?}"
    );
    assert!(!err.help.is_empty(), "{err:#?}");
    let bx = d
        .iter()
        .find(|x| x.code == "tex/overfull-hbox")
        .unwrap_or_else(|| panic!("no overfull box: {d:#?}"));
    let bline = doc
        .lines()
        .position(|l| l.starts_with("\\hbox to 1em"))
        .unwrap() as i64
        + 1;
    assert_eq!(bx.line, Some(bline), "{bx:#?}");
    assert!(bx.col.is_some() && bx.end.is_some(), "{bx:#?}");
    assert!(
        d.iter()
            .any(|x| x.message.contains("Reference `nowhere' on page")),
        "{d:#?}"
    );

    // each text from scratch, in a host of its own
    for (i, text) in texts.iter().enumerate() {
        let sub = dir.join(format!("fresh{i}"));
        let (proj, out) = project(&sub, text);
        let h = start_with(&sub, &envs, &sub.join("host.err"));
        let mut c = Client::connect_accepting(&h.sock, &[CAPABILITY]).unwrap();
        let (_, want) = compile(&mut c, 1, &proj, &out, text);
        c.bye().unwrap();
        drop(h);
        assert_eq!(
            got[i].1.len(),
            want.len(),
            "compile {} ({}): {:#?}\nvs {:#?}",
            i + 1,
            got[i].0,
            got[i].1,
            want
        );
        for (a, b) in got[i].1.iter().zip(&want) {
            assert_eq!(a, b, "compile {} ({})", i + 1, got[i].0);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// P-T1 with the diagnostics side channel recording (`changes/diagnostics.ch`,
/// `crate::diag`): its hooks run only in a resident engine's run (the
/// terminal is captured), which the lockstep gate against TeX Live's xetex
/// never makes. So compiles in the host's process, for a client that
/// accepts `diag-v1`, of a document that reaches every hook (errors with
/// help and `\errhelp`, `\show`, overfull and underfull `\hbox`es and an
/// overfull `\vbox`, `\def`s, LaTeX's and a package's warnings written to
/// the terminal, `\write`s to the log and the terminal, undefined references), over a body
/// edit (from S₀) and a late edit (from a page), write the log and the PDF
/// byte for byte as the same compiles in processes of their own (the
/// `flashtex-xetex` program run as xelatex, `FLASHTEX_UNICODE_INPROCESS=0`,
/// whose terminal is not captured: no hook records there).
#[test]
fn the_diagnostics_hooks_change_neither_the_log_nor_the_pdf() {
    use flashtex_display_list::diag::CAPABILITY;
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-host-dgpt1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=5 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        for k in 0..6 {
            body.push_str(&para.repeat(3));
            match (i, k) {
                (1, 1) => body.push_str("\n\\wrap{café}\n"),
                (2, 2) => body.push_str("\n\\hbox to 1em{overfull naïve box}\n"),
                (2, 3) => body.push_str("\n\\hbox to 30em{under}\n"),
                (3, 1) => body.push_str("\n\\setbox0\\vbox to 1pt{\\hrule height 5pt}\n"),
                (3, 4) => body.push_str("\n\\show\\wrap\n"),
                (4, 0) => body.push_str("\n\\PackageWarning{mine}{Something odd}\n"),
                (4, 2) => body.push_str("\n\\errhelp{Help of my own.}\\errmessage{My own error}\n"),
                (4, 5) => body.push_str(
                    "\n\\immediate\\write-1{to the log only}\\typeout{to the terminal}\n",
                ),
                (5, 3) => body.push_str("\n\\textbf{bold} \\ref{nowhere}\n"),
                _ => {}
            }
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\
         \\newcommand{{\\inner}}[1]{{\\undefinedmacro #1}}\n\
         \\newcommand{{\\wrap}}[1]{{\\inner{{#1}}.}}\n\
         \\def\\other#1{{(#1)}}\n\
         \\begin{{document}}\n{body}See~\\ref{{p2}}.\n\\end{{document}}\n"
    );
    let texts = [
        doc.clone(),
        doc.replacen("Words and more", "Wards and more", 1),
        doc.replace("See~", "Look at~"),
    ];
    type Outs = Vec<(String, Vec<u8>, String, usize, String)>;
    let run = |inproc: &str| -> Outs {
        // the same paths every time: the log names them
        let sub = dir.join("run");
        let _ = std::fs::remove_dir_all(&sub);
        let (proj, out) = project(&sub, &doc);
        let envs = [
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", inproc),
        ];
        let h = start_with(&sub, &envs, &sub.join("host.err"));
        let mut c = Client::connect_accepting(&h.sock, &[CAPABILITY]).unwrap();
        let mut outs = vec![];
        for (i, text) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (ev, done) = events(&mut c, id);
            let exact = ev
                .iter()
                .filter(|e| matches!(e, Event::Diag(d) if d.exact))
                .count();
            let o = Path::new(&out);
            outs.push((
                done.str_field("status").unwrap_or("").to_string(),
                std::fs::read(o.join("main.pdf")).unwrap_or_default(),
                std::fs::read_to_string(o.join("main.log")).unwrap(),
                exact,
                done.get("starts")
                    .and_then(Json::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or_default(),
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run("0");
    let got = run("1");
    let starts: Vec<&str> = got.iter().map(|o| o.4.as_str()).collect();
    // (both edits go on from kept state: S₀, or a page checkpoint where
    // one is taken; `diags_come_from_the_engine_and_hold_across_edits`
    // has both)
    assert!(
        starts[1..]
            .iter()
            .all(|s| s.starts_with("s0") || s.starts_with("page")),
        "{starts:?}"
    );
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        // the hooks recorded (exact DIAGs) in the host's process only
        assert!(a.3 >= 6, "compile {}: {} exact DIAGs", i + 1, a.3);
        assert_eq!(b.3, 0, "compile {}: a process of its own records", i + 1);
        assert_eq!(a.0, b.0, "compile {}: the status", i + 1);
        assert!(!a.1.is_empty(), "compile {}: no PDF", i + 1);
        assert!(a.1 == b.1, "compile {}: the PDFs differ", i + 1);
        assert_eq!(a.2, b.2, "compile {}: the logs differ", i + 1);
    }
    // every hook's report is in the log
    for want in [
        "Undefined control sequence",
        "Overfull \\hbox",
        "Underfull \\hbox",
        "Overfull \\vbox",
        "> \\wrap=",
        "Package mine Warning: Something odd",
        "My own error",
        "Reference `nowhere' on page",
    ] {
        assert!(got[0].2.contains(want), "the log has no {want:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Pictures replaced in place between compiles (#2444): the resident
/// host's every compile sends what a compile in a process of its own sends
/// (`FLASHTEX_UNICODE_INPROCESS=0`, the oracle, a second host on the same
/// files), its `IMAGE` keys included, and the oracle's key changes with
/// each picture. The steps are #2260's `images_replaced_in_place`: after
/// two replacements of `img.png`, `fig.pdf` (page 3) is replaced by
/// another PDF of the same box, which leaves the XDV as it was, and a
/// converged run's document was taken over with the old picture's key.
/// Then `fig.pdf` is rewritten with other bytes of the same size (its
/// trailer's `/ID` changed) and its modification time put back (`cp -p`),
/// so only its status-change time says it changed (the #2296 ruling).
#[test]
fn a_picture_replaced_in_place_is_sent_again() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-host-picture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let filler = |tag: &str, n: usize| {
        let mut s = String::new();
        for k in 0..n {
            s.push_str(&format!("{tag} {k}. "));
            s.push_str(&para.repeat(3));
            s.push_str("\n\n");
        }
        s
    };
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\usepackage{{graphicx}}\n\\begin{{document}}\n\\section{{One}}\n{}\\section{{Two}}\n\\includegraphics[width=.4\\linewidth]{{img.png}}\n{}\\section{{Three}}\n\\includegraphics[width=.3\\linewidth]{{fig.pdf}}\n{}\\section{{Four}}\n\\includegraphics[height=3cm]{{img.png}}\n{}\\end{{document}}\n",
        filler("A", 8),
        filler("B", 6),
        filler("C", 6),
        filler("D", 3)
    );
    let pic = |n: &str| {
        std::fs::read(
            flashtex_engine::system::find_file(n, flashtex_engine::resolver::Format::Pict)
                .expect("mwe's example images (TeX Live)"),
        )
        .unwrap()
    };
    let (pdf_a, pdf_b) = (pic("example-image-a.pdf"), pic("example-image-b.pdf"));
    // (b with the first hex digit of its `/ID` changed: the same size)
    let mut pdf_b2 = pdf_b.clone();
    let id = pdf_b2
        .windows(5)
        .position(|w| w == b"/ID [")
        .and_then(|i| {
            pdf_b2[i..]
                .iter()
                .position(|&c| c == b'<')
                .map(|k| i + k + 1)
        })
        .expect("example-image-b.pdf's /ID");
    pdf_b2[id] = if pdf_b2[id] == b'0' { b'1' } else { b'0' };
    // (file, bytes, whether its modification time is put back)
    let steps: Vec<Vec<(&str, Vec<u8>, bool)>> = vec![
        vec![
            ("main.tex", doc.clone().into_bytes(), false),
            ("img.png", pic("example-image-a.png"), false),
            ("fig.pdf", pdf_a, false),
        ],
        vec![("img.png", pic("example-image-b.png"), false)],
        vec![("img.png", pic("example-image-16x9.png"), false)],
        vec![("fig.pdf", pdf_b, false)],
        vec![("fig.pdf", pdf_b2, true)],
    ];
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    // the two hosts, each with its own socket, caches and output directory
    let host = |tag: &str, envs: &[(&str, &str)]| -> (Host, Client, String) {
        let sub = dir.join(tag);
        std::fs::create_dir_all(&sub).unwrap();
        let cache = sub.join("cache").to_string_lossy().into_owned();
        let s0 = sub.join("s0").to_string_lossy().into_owned();
        let mut e = vec![
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_CACHE_DIR", cache.as_str()),
            ("FLASHTEX_S0_CACHE", s0.as_str()),
        ];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let c = Client::connect(&h.sock).unwrap();
        (h, c, sub.join("out").to_string_lossy().into_owned())
    };
    let mut resident = host("resident", &[]);
    let mut own = host(
        "own",
        &[
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
            ("FLASHTEX_UNICODE_SPARES", "0"),
        ],
    );
    // (each compile's start, IMAGE messages and pages)
    type Out = (String, Vec<String>, Vec<Vec<u8>>);
    let compile = |c: &mut Client, out: &str, id: i64| -> Out {
        c.compile(&request(id, &proj, out)).unwrap();
        let (ev, done) = events(c, id);
        assert_eq!(
            done.str_field("status"),
            Some("ok"),
            "compile {id}: {done:?}"
        );
        let starts = done
            .get("starts")
            .and_then(Json::as_array)
            .and_then(|s| s.first())
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        let images = ev
            .iter()
            .filter_map(|e| match e {
                Event::Image(j) => Some(format!("{j:?}")),
                _ => None,
            })
            .collect();
        let pages = ev
            .iter()
            .filter_map(|e| match e {
                Event::Page(p) => Some(p.encode()),
                _ => None,
            })
            .collect();
        (starts, images, pages)
    };
    let (mut got, mut want) = (vec![], vec![]);
    for (i, ops) in steps.iter().enumerate() {
        for (name, bytes, keep_time) in ops {
            let f = proj.join(name);
            let t = match keep_time {
                true => std::fs::metadata(&f).unwrap().modified().unwrap(),
                false => {
                    std::time::SystemTime::UNIX_EPOCH
                        + Duration::from_secs(1_700_000_000 + 60 * i as u64)
                }
            };
            if *keep_time {
                // (past the file system's timestamp granularity: Linux
                // takes the status-change time from a coarse clock)
                std::thread::sleep(Duration::from_millis(50));
            }
            std::fs::write(&f, bytes).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&f)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        let id = i as i64 + 1;
        got.push(compile(&mut resident.1, &resident.2, id));
        want.push(compile(&mut own.1, &own.2, id));
    }
    for (_, mut c, _) in [resident, own] {
        c.bye().unwrap();
    }
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        if i > 0 {
            assert_ne!(
                want[i - 1].1,
                w.1,
                "compile {}: the oracle sends the new picture's key",
                i + 1
            );
        }
        assert_eq!(g.1, w.1, "compile {} ({}): the IMAGE messages", i + 1, g.0);
        assert!(g.2 == w.2, "compile {} ({}): the pages differ", i + 1, g.0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The (status, fonts, pages, start) of a compile.
type FontOut = (Option<String>, Vec<String>, Vec<Vec<u8>>, String);

/// A font step: the main file's text, and font files written in
/// `FLASHTEX_FONT_DIRS` before the compile (name, bytes, `true`: the file's
/// old modification time put back, as `cp -p`).
type FontStep<'a> = (String, Vec<(&'a str, &'a [u8], bool)>);

/// Runs `steps` in `dir/tag` resident (`reopen`: the document closed and
/// reopened from its persisted S0 before every compile after the first) or
/// as the oracle (`resident` false: `FLASHTEX_UNICODE_INPROCESS=0`, a host
/// and a name cache of its own each compile).
fn font_steps(
    dir: &Path,
    tag: &str,
    resident: bool,
    reopen: bool,
    steps: &[FontStep],
) -> Vec<FontOut> {
    let sub = dir.join(tag);
    let fonts = sub.join("fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    let (proj, out) = project(&sub, &steps[0].0);
    let s0 = sub.join("s0").to_string_lossy().into_owned();
    let fonts_s = fonts.to_string_lossy().into_owned();
    let mut host: Option<(Host, Client)> = None;
    let mut outs = vec![];
    for (i, (text, writes)) in steps.iter().enumerate() {
        for (name, bytes, keep_time) in writes {
            let font = fonts.join(name);
            let t = if *keep_time {
                // (past the file system's timestamp granularity: Linux
                // takes the status-change time from a coarse clock)
                std::thread::sleep(Duration::from_millis(50));
                std::fs::metadata(&font).unwrap().modified().unwrap()
            } else {
                std::time::SystemTime::UNIX_EPOCH
                    + Duration::from_secs(1_700_000_000 + 60 * i as u64)
            };
            std::fs::write(&font, bytes).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&font)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        // a new host: the oracle's every compile, the resident's at a
        // reopen (after the old one ended, its S0 written)
        if !resident || reopen {
            if let Some((mut h, mut c)) = host.take() {
                c.bye().unwrap();
                let t = Instant::now();
                while h.child.try_wait().unwrap().is_none() {
                    assert!(
                        t.elapsed() < Duration::from_secs(120),
                        "the host did not end"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        if host.is_none() {
            let cache = sub.join(format!("cache{}", if resident { 0 } else { i }));
            let cache = cache.to_string_lossy().into_owned();
            let mut e = vec![
                ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
                ("FLASHTEX_FONT_DIRS", fonts_s.as_str()),
                ("FLASHTEX_CACHE_DIR", cache.as_str()),
            ];
            if resident {
                e.push(("FLASHTEX_S0_CACHE", s0.as_str()));
            } else {
                e.push(("FLASHTEX_UNICODE_INPROCESS", "0"));
                e.push(("FLASHTEX_UNICODE_SPARES", "0"));
            }
            let h = start_with(&sub, &e, &sub.join(format!("host{i}.err")));
            // (the socket file exists from `bind`, a moment before `listen`)
            let t = Instant::now();
            let c = loop {
                match Client::connect(&h.sock) {
                    Ok(c) => break c,
                    Err(e) if t.elapsed() < Duration::from_secs(10) => {
                        let _ = e;
                        std::thread::sleep(Duration::from_millis(20))
                    }
                    Err(e) => panic!("connect: {e}"),
                }
            };
            host = Some((h, c));
        }
        let (_, c) = host.as_mut().unwrap();
        let id = i as i64 + 1;
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.clone())];
        c.compile(&r).unwrap();
        let (ev, done) = events(c, id);
        let starts = done
            .get("starts")
            .and_then(Json::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        let pages = ev
            .iter()
            .filter_map(|e| match e {
                Event::Page(p) => Some(p.encode()),
                _ => None,
            })
            .collect();
        let fonts = ev
            .iter()
            .filter_map(|e| match e {
                Event::Font(f) => Some(f.info.str_field("ps_name").unwrap_or("").to_string()),
                _ => None,
            })
            .collect();
        outs.push((
            done.str_field("status").map(String::from),
            fonts,
            pages,
            starts,
        ));
    }
    if let Some((_, mut c)) = host.take() {
        c.bye().unwrap();
    }
    outs
}

/// Runs `steps` as the oracle and resident, checks the oracle's statuses
/// (`ok`: whether each compile is `ok`), and compares every compile.
fn font_case(name: &str, reopen: bool, steps: &[FontStep], ok: &[bool]) {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!(
        "flashtex-host-{name}-{}-{}",
        if reopen { "reopen" } else { "open" },
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let own = font_steps(&dir, "own", false, reopen, steps);
    let got = font_steps(&dir, "resident", true, reopen, steps);
    let said: Vec<bool> = own.iter().map(|o| o.0.as_deref() == Some("ok")).collect();
    assert_eq!(
        said,
        ok,
        "the oracle's statuses: {:?}",
        own.iter().map(|o| &o.0).collect::<Vec<_>>()
    );
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert_eq!(a.0, b.0, "compile {}: the status ({})", i + 1, a.3);
        assert_eq!(a.1, b.1, "compile {}: the fonts ({})", i + 1, a.3);
        assert!(a.2 == b.2, "compile {}: the pages differ ({})", i + 1, a.3);
    }
    eprintln!(
        "started from: {:?}",
        got.iter().map(|o| &o.3).collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A document whose main font is `family`, with a body long enough for
/// several pages; `tail` ends it.
fn font_doc(family: &str, tail: &str) -> String {
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=3 {
        body.push_str(&format!("\\section{{Part {i}}}\n"));
        for _ in 0..6 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\setmainfont{{TeX Gyre {family}}}\n\\begin{{document}}\n{body}{tail}\n\\end{{document}}\n"
    )
}

/// TeX Gyre Cursor (the app's bundled copy) renamed `TeX Gyre <family>`.
fn cursor_as(family: &str) -> Vec<u8> {
    let cursor = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/mac/Fonts/texgyrecursor-regular.otf"),
    )
    .unwrap();
    renamed_font(&cursor, "Cursor", family)
}

/// A font file rewritten in place with a font of another family (#2296):
/// the directory's listing and identity are unchanged, so the resident
/// host's catalog and S0's key, both kept while the font directories are,
/// answered as before the change, where a compile in a process of its own
/// reads the file's names again. The file is then written back with the
/// size and modification time it had (`cp -p`), so only its status-change
/// time says it changed.
fn a_font_file_rewritten_in_place(reopen: bool) {
    let (x, y) = (cursor_as("Prob3x"), cursor_as("Prob3y"));
    let steps: Vec<FontStep> = vec![
        (
            font_doc("Prob3x", "See this."),
            vec![("prob3x.otf", x.as_slice(), false)],
        ),
        (
            font_doc("Prob3x", "See this."),
            vec![("prob3x.otf", y.as_slice(), false)],
        ),
        (font_doc("Prob3x", "See that."), vec![]),
        (
            font_doc("Prob3x", "See that."),
            vec![("prob3x.otf", x.as_slice(), true)],
        ),
        (font_doc("Prob3x", "See this."), vec![]),
    ];
    font_case("inplace", reopen, &steps, &[true, false, false, true, true]);
}

#[test]
fn a_font_file_rewritten_in_place_with_another_family_is_seen() {
    a_font_file_rewritten_in_place(false);
}

#[test]
fn a_font_file_rewritten_in_place_while_closed_is_seen() {
    a_font_file_rewritten_in_place(true);
}

/// A font file no lookup has used yet, rewritten in place with a font of
/// another family, then asked for by its old family (#2504): the kept
/// catalog, made before the change, still lists the old family in that
/// file, where a fresh run reads the file's names again and finds nothing.
/// Then the file is written back with its old modification time
/// (`cp -p`): found again.
fn an_unused_font_file_rewritten_in_place(reopen: bool) {
    let (x, q, z) = (
        cursor_as("Prob3x"),
        cursor_as("Prob3q"),
        cursor_as("Prob3z"),
    );
    let steps: Vec<FontStep> = vec![
        (
            font_doc("Prob3x", "See this."),
            vec![
                ("prob3x.otf", x.as_slice(), false),
                ("prob3q.otf", q.as_slice(), false),
            ],
        ),
        (
            font_doc("Prob3q", "See this."),
            vec![("prob3q.otf", z.as_slice(), false)],
        ),
        (font_doc("Prob3q", "See that."), vec![]),
        (
            font_doc("Prob3q", "See that."),
            vec![("prob3q.otf", q.as_slice(), true)],
        ),
        (font_doc("Prob3q", "See this."), vec![]),
    ];
    font_case("unused", reopen, &steps, &[true, false, false, true, true]);
}

#[test]
fn an_unused_font_file_rewritten_in_place_is_not_found_by_its_old_family() {
    an_unused_font_file_rewritten_in_place(false);
}

#[test]
fn an_unused_font_file_rewritten_in_place_while_closed_is_not_found_by_its_old_family() {
    an_unused_font_file_rewritten_in_place(true);
}

/// A `\label` added in an `\include`d part changes that part's `.aux`
/// alone (`main.aux` only names it): the compile makes another pass, as
/// latexmk does, so that a `\ref` to the label resolves at once -- as in a
/// compile of the same files from scratch (lane edit-fuzz: cjk-thesis, the
/// Unicode host's pass rule looked at `main.aux`, `main.toc`, ... only).
#[test]
fn a_label_added_in_an_included_part_resolves_in_the_same_compile() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-host-incl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (proj, out) = project(
        &dir,
        "\\documentclass{article}\n\\begin{document}\n\\include{a}\n\\include{b}\n\\end{document}\n",
    );
    std::fs::write(proj.join("a.tex"), "See section~\\ref{x}.\n").unwrap();
    std::fs::write(proj.join("b.tex"), "\\section{Bee}\n").unwrap();
    let h = start(&dir);
    let alarm = deadline(h.child.id(), 600);
    let mut c = Client::connect(&h.sock).unwrap();
    c.compile(&request(1, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 1);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    let undefined = || {
        std::fs::read_to_string(Path::new(&out).join("main.log"))
            .unwrap()
            .contains("Reference `x' on page")
    };
    assert!(undefined(), "x has no label yet");
    std::fs::write(proj.join("b.tex"), "\\section{Bee}\\label{x}\n").unwrap();
    c.compile(&request(2, &proj, &out)).unwrap();
    let (_, done) = events(&mut c, 2);
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    assert!(
        !undefined(),
        "the label b.aux now has did not resolve the \\ref ({} passes)",
        done.int_field("passes").unwrap_or(0)
    );
    drop(alarm);
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// #2705: a document reopened from its persisted S₀ stopped following
/// edits after the first paragraph. Each compile said `ok` and typeset a
/// page, but the PDF kept the old text; an edit in the first paragraph
/// (which S₀'s key covers: a run from the start) brought everything back.
/// Here a host with the cache compiles; a second host goes on from S₀,
/// then compiles an edit to the second paragraph, whose PDF must be a
/// from-scratch compile's of the edited text, not the one before.
#[test]
fn a_reopened_document_follows_edits_after_its_first_paragraph() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("reopen-edits");
    let doc = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\nHello world from a fontspec document. ZZZ\n\nSecond paragraph here.\n\\end{document}\n";
    let edited = doc.replace("Second paragraph here.", "Second paragraph here. RR");
    let (proj, out) = project(&dir, doc);
    let cache = dir.join("cache");
    let cache_s = cache.to_string_lossy().into_owned();
    let with_cache = [
        ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
        ("FLASHTEX_S0_CACHE", cache_s.as_str()),
    ];
    let pdf = || std::fs::read(Path::new(&out).join("main.pdf")).unwrap_or_default();
    // one host's compiles of `texts` in the editor's buffer; (DONE `starts`
    // of each, the PDF after each)
    let session = |envs: &[(&str, &str)], texts: &[&str], tag: &str| -> Vec<(String, Vec<u8>)> {
        let h = start_with(&dir, envs, &dir.join(format!("{tag}.err")));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut got = vec![];
        for (i, t) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), t.to_string())];
            c.compile(&r).unwrap();
            let (_, done) = events(&mut c, id);
            assert_eq!(done.str_field("status"), Some("ok"), "{tag}: compile {id}");
            let start = done
                .get("starts")
                .and_then(Json::as_array)
                .and_then(|a| a.first())
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            got.push((start, pdf()));
        }
        c.bye().unwrap();
        let mut h = h;
        let t = Instant::now();
        while h.child.try_wait().unwrap().is_none() {
            assert!(
                t.elapsed() < Duration::from_secs(120),
                "{tag}: the host did not end"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        got
    };
    session(&with_cache, &[doc], "first");
    let reopened = session(&with_cache, &[doc, &edited], "reopened");
    assert_eq!(reopened[0].0, "s0", "the reopen goes on from S0");
    let _ = std::fs::remove_dir_all(&out);
    let scratch_env = [
        ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
        ("FLASHTEX_UNICODE_INPROCESS", "0"),
    ];
    let want = session(&scratch_env, &[&edited], "scratch");
    // the control: the same two compiles in one host, without a persisted S₀
    let _ = std::fs::remove_dir_all(&out);
    let fresh_cache = dir.join("cache2").to_string_lossy().into_owned();
    let control = session(
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_S0_CACHE", fresh_cache.as_str()),
        ],
        &[doc, &edited],
        "control",
    );
    assert!(
        control[1].1 != control[0].1 && control[1].1 == want[0].1,
        "control: one host follows the edit"
    );
    assert!(
        reopened[1].1 != reopened[0].1,
        "the edit changed the PDF (it kept the text before the edit)"
    );
    assert!(
        reopened[1].1 == want[0].1,
        "the edited PDF is a from-scratch compile's"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The register log's read filter (`regtrack::Log::read`) and a group's end
/// (`regtrack::Loc::NewSlot`): an edit changes the value `\count200` keeps
/// at the outer level. On a later page a group sets it to the old run's
/// value, which e-TeX does not save in the old run (it has that value) and
/// saves in the new run; the group reads it, and the text after the group
/// prints it: the new run's value is back there, the old run's is not. The
/// read after the group is the location's second read in a row in the log
/// (the group's end is logged under no location), so it must not be
/// filtered out: the compile after the edit must print the new value, as a
/// run of its own does.
#[test]
fn a_read_after_a_group_that_gives_the_new_run_s_value_back_stops_convergence() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("groupend-read");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=24 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        if i == 10 {
            body.push_str("\\keptcount=5 ");
        }
        if i == 22 {
            body.push_str("{\\keptcount=5 \\count201=\\keptcount}Kept: \\the\\keptcount. ");
        }
        for _ in 0..4 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
        body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 25 - i));
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\countdef\\keptcount=200\n\
         \\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let edited = doc.replacen("\\keptcount=5 ", "\\keptcount=7 ", 1);
    let (proj, out) = project(&dir, &doc);
    let err = dir.join("host.err");
    let o = Path::new(&out);
    let outputs = || {
        (
            std::fs::read(o.join("main.pdf")).unwrap(),
            std::fs::read_to_string(o.join("main.aux")).unwrap(),
        )
    };
    let compile = |c: &mut Client, id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        events(c, id).1
    };
    let h = start_with(
        &dir,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
        ],
        &err,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &doc);
    compile(&mut c, 2, &doc);
    let done = compile(&mut c, 3, &edited);
    let got = outputs();
    c.bye().unwrap();
    drop(h);
    let log = std::fs::read_to_string(&err).unwrap();
    assert!(!log.contains("UNSOUND"), "{log}");
    let h = start_with(
        &dir,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
        ],
        &dir.join("ref.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    compile(&mut c, 1, &edited);
    compile(&mut c, 2, &edited);
    let want = outputs();
    c.bye().unwrap();
    drop(h);
    let conv: Vec<&str> = log.lines().filter(|l| l.starts_with("[conv]")).collect();
    assert!(
        got.0 == want.0,
        "the PDFs differ ({done:?}); the conv log:\n{}",
        conv.join("\n")
    );
    assert_eq!(got.1, want.1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A sparse register's save is a node in `mem` (e-TeX's `sa_save`), not a
/// save stack entry (lane fuzz-xe, found by the XeTeX edit fuzz): an edit
/// changes the value `\count300` keeps at the outer level, and later groups,
/// each alone on its line, set it to the old run's value. e-TeX does not
/// save that definition in the old run (the register has the value) and
/// saves it in the new run, whose save node is made on the group's line: the
/// display list names that line's span there, and the spans after it are
/// numbered one higher than in the old run. Nothing reads the register
/// again, so the value comes back at each group's end. Every compile's PDF,
/// log, pages and their source lines must be a run of its own's.
#[test]
fn a_sparse_register_saved_in_the_new_run_only_stops_convergence() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("sparse-newslot");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::new();
    for i in 1..=24 {
        body.push_str(&format!("\\section{{Part {i}}}\\label{{p{i}}}\n"));
        if i == 10 {
            body.push_str("\\keptcount=0 ");
        }
        if i > 12 {
            body.push_str("\\begingroup \\keptcount=0 \\endgroup\n");
        }
        for _ in 0..4 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
        body.push_str(&format!("See~\\ref{{p{}}}.\n\n", 25 - i));
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\countdef\\keptcount=300\n\
         \\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let edited = doc.replacen("\\keptcount=0 ", "\\keptcount=7 ", 1);
    let (proj, out) = project(&dir, &doc);
    let err = dir.join("host.err");
    let o = Path::new(&out);
    let outputs = || {
        (
            std::fs::read(o.join("main.pdf")).unwrap(),
            std::fs::read_to_string(o.join("main.log")).unwrap(),
        )
    };
    // (the pages, in the order the host sent them, each span as the file and
    // line it names: two sessions may number them otherwise)
    let compile = |c: &mut Client, lines: &mut HeldLines, id: i64, text: &str| {
        let mut r = request(id, &proj, &out);
        r.buffers = vec![("main.tex".into(), text.to_string())];
        c.compile(&r).unwrap();
        events(c, id)
            .0
            .into_iter()
            .filter_map(|e| match e {
                Event::Page(mut p) => {
                    let place = |s: &mut u32| {
                        if *s != 0 {
                            let (file, line) = lines.spans[s];
                            *s = file << 24 | line;
                        }
                    };
                    for x in &mut p.items {
                        if let flashtex_display_list::page::Item::Span(s) = x {
                            place(s);
                        }
                    }
                    p.links.iter_mut().for_each(|l| place(&mut l.span));
                    Some(p.encode())
                }
                e => {
                    lines.one(&e);
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    let h = start_with(
        &dir,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_CONV_DEBUG", "1"),
        ],
        &err,
    );
    let mut c = Client::connect(&h.sock).unwrap();
    let mut lines = HeldLines::default();
    compile(&mut c, &mut lines, 1, &doc);
    compile(&mut c, &mut lines, 2, &doc);
    let got_dl = compile(&mut c, &mut lines, 3, &edited);
    let got = outputs();
    c.bye().unwrap();
    drop(h);
    let log = std::fs::read_to_string(&err).unwrap();
    assert!(!log.contains("UNSOUND"), "{log}");
    let h = start_with(
        &dir,
        &[
            ("FLASHTEX_PIN_CLOCK", "1760000000.5"),
            ("FLASHTEX_UNICODE_INPROCESS", "0"),
        ],
        &dir.join("ref.err"),
    );
    let mut c = Client::connect(&h.sock).unwrap();
    let mut lines = HeldLines::default();
    compile(&mut c, &mut lines, 1, &edited);
    let want_dl = compile(&mut c, &mut lines, 2, &edited);
    let want = outputs();
    c.bye().unwrap();
    drop(h);
    let conv: Vec<&str> = log.lines().filter(|l| l.starts_with("[conv]")).collect();
    assert!(
        got.0 == want.0,
        "the PDFs differ; the conv log:\n{}",
        conv.join("\n")
    );
    assert_eq!(got.1, want.1);
    assert_eq!(got_dl.len(), want_dl.len());
    if let Some(k) = (0..got_dl.len()).find(|&k| got_dl[k] != want_dl[k]) {
        panic!(
            "page message {k} differs:\n  got  {}\n  want {}\nthe conv log:\n{}",
            String::from_utf8_lossy(&got_dl[k][..got_dl[k].len().min(300)]),
            String::from_utf8_lossy(&want_dl[k][..want_dl[k].len().min(300)]),
            conv.join("\n")
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A font metric file kpathsea cannot make: each lookup runs `mktextfm`,
/// which appends `mktextfm NAME` to the output directory's `missfont.log`,
/// as TeX Live's XeTeX does in every run. A compile in the host process
/// writes the same file as a run of its own: the line is on disk when the
/// compile is done (kpathsea's stream, which a run of its own flushes at
/// exit, used to keep it in a buffer), and an edit does not go on from an
/// S₀ taken after the script ran (the lines of the preamble's lookups
/// would be missing). The `sweeps-unicode` failure on main (l004's Arial).
#[test]
fn a_font_mktextfm_cannot_make_is_noted_as_a_run_of_its_own_notes_it() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    if Command::new("mktextfm").arg("--version").output().is_err() {
        eprintln!("skipped: no mktextfm");
        return;
    }
    // (its own directory: `a_missing_font_mktextfm_cannot_make_is_no_barrier`
    // has `scratch("missfont")`, which this test's path used to equal)
    let dir = scratch("missfont-own-run");
    let doc = "\\documentclass{article}\n\\suppressfontnotfounderror=1\n\
               \\font\\nofont=nosuchfontzz\n\\begin{document}\nSome text.\n\\end{document}\n";
    let texts = [
        doc.to_string(),
        doc.replace("Some text", "Other text"),
        doc.to_string(),
    ];
    let run = |envs: &[(&str, &str)]| -> Vec<(String, String)> {
        let sub = dir.join("run");
        let _ = std::fs::remove_dir_all(&sub);
        let (proj, out) = project(&sub, doc);
        std::fs::create_dir_all(sub.join("var")).unwrap();
        let var = sub.join("var").to_string_lossy().into_owned();
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5"), ("TEXMFVAR", &var)];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, text) in texts.iter().enumerate() {
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (_, done) = events(&mut c, id);
            assert_eq!(done.str_field("status"), Some("ok"), "compile {id}");
            outs.push((
                std::fs::read_to_string(Path::new(&out).join("missfont.log")).unwrap_or_default(),
                std::fs::read_to_string(Path::new(&out).join("main.log")).unwrap(),
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run(&[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    assert!(
        own[0].0.starts_with("mktextfm nosuchfontzz\n"),
        "a run of its own: {:?}",
        own[0].0
    );
    let got = run(&[]);
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert_eq!(a.0, b.0, "compile {}: missfont.log", i + 1);
        assert_eq!(a.1, b.1, "compile {}: the log", i + 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A settled export's events up to its `DONE`: its `DIAG`s, its `TOOL`s'
/// events, whether it sent a page, and its `PROGRESS` as (pass, page).
type Settled = (
    Json,
    Vec<flashtex_display_list::diag::Diag>,
    Vec<String>,
    bool,
    Vec<(i64, i64)>,
);

fn settled_export(c: &mut Client, mut r: CompileRequest) -> Settled {
    (r.export, r.settle) = (true, true);
    r.external_tools = Some("auto".into());
    c.compile(&r).unwrap();
    let (ev, done) = events(c, r.id);
    let (mut diags, mut tools, mut page, mut beats) = (vec![], vec![], false, vec![]);
    for e in ev {
        match e {
            Event::Diag(d) => diags.push(d),
            Event::Tool(t) => tools.push(t.str_field("event").unwrap_or("").to_string()),
            Event::Page(_) => page = true,
            Event::Other(flashtex_display_list::kind::PROGRESS, b) => {
                let p = Json::parse(std::str::from_utf8(&b).unwrap()).unwrap();
                beats.push((p.int_field("pass").unwrap(), p.int_field("page").unwrap()));
            }
            _ => {}
        }
    }
    (done, diags, tools, page, beats)
}

/// `settle` (spec §6.3): one compile runs the passes and bibtex, tells the
/// last pass's diagnostics only, and leaves the PDF an export of the settled
/// document makes, but for its `/ID`; errors do not stop it; a cancel does.
#[test]
fn a_settled_export_is_the_whole_build() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("settled-export");
    let doc = "\\documentclass{article}\n\\usepackage{fontspec}\n\\begin{document}\n\
               See~\\ref{b} and~\\cite{k}.\\newpage\\section{B}\\label{b}\n\
               \\bibliographystyle{plain}\\bibliography{refs}\n\\end{document}\n";
    let bib = "@book{k, author={A. Author}, title={A Title}, publisher={P}, year={2020}}\n";
    let (proj, out) = project(&dir, doc);
    std::fs::write(proj.join("refs.bib"), bib).unwrap();
    let h = start_with(&dir, &[], &dir.join("host.err"));
    let mut c = Client::connect_accepting(
        &h.sock,
        &[
            flashtex_display_list::diag::CAPABILITY,
            flashtex_display_list::PROGRESS_CAPABILITY,
        ],
    )
    .unwrap();
    let caps = c.hello.get("capabilities").and_then(Json::as_array);
    assert!(caps
        .unwrap()
        .iter()
        .any(|x| x.as_str() == Some("settled-export")));

    let (done, diags, tools, page, beats) = settled_export(&mut c, request(1, &proj, &out));
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    assert_eq!(done.str_field("mode"), Some("settled-export"), "{done}");
    // the .aux pass, bibtex, and the passes that read its .bbl
    let passes = done.int_field("passes").unwrap();
    assert!((3..=4).contains(&passes), "{done} {tools:?}");
    assert_eq!(tools.iter().filter(|t| *t == "run").count(), 1, "{tools:?}");
    assert!(!tools.iter().any(|t| t == "settled"), "{tools:?}");
    assert!(!page);
    // (the first pass's undefined reference is not the document's)
    assert!(diags.is_empty(), "{diags:?}");
    let of: Vec<i64> = beats.iter().filter(|b| b.1 == 0).map(|b| b.0).collect();
    assert_eq!(of, (1..=passes).collect::<Vec<_>>(), "{beats:?}");
    assert!(beats.iter().any(|b| b.1 > 0), "{beats:?}");
    let pdf = Path::new(&out).join("main.pdf");
    assert_eq!(done.str_field("pdf"), pdf.to_str(), "{done}");
    let settled = std::fs::read(&pdf).unwrap();

    // Again: nothing to do, one pass.
    let (done, ..) = settled_export(&mut c, request(2, &proj, &out));
    assert_eq!(done.int_field("passes"), Some(1), "{done}");
    // The same document by a plain export.
    let mut r = request(3, &proj, &out);
    r.export = true;
    c.compile(&r).unwrap();
    let (_, done) = events(&mut c, 3);
    let plain = std::fs::read(done.str_field("pdf").unwrap()).unwrap();
    let no_id = |pdf: &[u8]| {
        let at = pdf.windows(5).rposition(|w| w == b"/ID [").expect("an /ID");
        let end = at + pdf[at..].iter().position(|&b| b == b']').unwrap();
        [&pdf[..at], &pdf[end..]].concat()
    };
    assert!(no_id(&plain) == no_id(&settled), "the PDFs differ");

    // An error: said once, from the last pass, where it is.
    let bad = doc.replace("See~", "\\nosuchcommand See~");
    std::fs::write(proj.join("main.tex"), bad).unwrap();
    let (done, diags, ..) = settled_export(&mut c, request(4, &proj, &out));
    assert_eq!(done.str_field("status"), Some("error"), "{done}");
    assert_eq!(done.int_field("diagnostics"), Some(1), "{done}");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].id, 4);
    assert!(diags[0].message.contains("Undefined"), "{diags:?}");

    // A run that does not end by itself, cancelled.
    let endless = "\\documentclass{article}\\begin{document}\
                   \\loop x\\newpage\\iftrue\\repeat\\end{document}";
    std::fs::write(proj.join("main.tex"), endless).unwrap();
    let mut r = request(5, &proj, &out);
    (r.export, r.settle) = (true, true);
    let _bound = deadline(h.child.id(), 300);
    c.compile(&r).unwrap();
    loop {
        match c.next_event().unwrap().expect("the host closed") {
            Event::Other(flashtex_display_list::kind::PROGRESS, b)
                if !String::from_utf8_lossy(&b).contains("\"page\":0") =>
            {
                c.cancel(5).unwrap();
                break;
            }
            Event::Done(j) => panic!("ended by itself: {j}"),
            _ => {}
        }
    }
    let (_, done) = events(&mut c, 5);
    assert_eq!(done.str_field("status"), Some("cancelled"), "{done}");
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A font that is really missing, in Unicode mode: kpathsea runs mktextfm
/// for it in every compile, as TeX Live does, and it makes nothing while
/// the trees it searches are as they were. The failed lookup is an input,
/// not an external effect, so an edit on the last page goes on from a page
/// (it ran from the format each time, mktextfm included, while the lookup
/// was a barrier); the font put in the project afterwards is found by the
/// next compile, as by compiles in processes of their own (the oracle,
/// `FLASHTEX_UNICODE_INPROCESS=0`).
#[test]
fn a_missing_font_mktextfm_cannot_make_is_no_barrier() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let dir = scratch("missfont");
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines of text. ";
    let mut body = String::from("{\\missing A}\n\n");
    for i in 1..=4 {
        body.push_str(&format!("\\section{{Part {i}}}\n"));
        for _ in 0..8 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\font\\missing=Prob3xFoo\n\\begin{{document}}\n{body}The end.\n\\end{{document}}\n"
    );
    let edited = doc.replace("The end.", "The very end.");
    let bin = flashtex_engine::resolver::find_texlive_bin().unwrap();
    let tfm = Command::new(bin.join("kpsewhich"))
        .arg("cmr10.tfm")
        .output()
        .unwrap();
    let tfm = String::from_utf8_lossy(&tfm.stdout).trim().to_string();
    // (starts, status, pages, kpathsea's missfont.log)
    type Out = (String, Option<String>, Vec<Vec<u8>>, String);
    let run = |tag: &str, envs: &[(&str, &str)]| -> Vec<Out> {
        let sub = dir.join(tag);
        std::fs::create_dir_all(&sub).unwrap();
        let (proj, out) = project(&sub, &doc);
        let mut e = vec![("FLASHTEX_PIN_CLOCK", "1760000000.5")];
        e.extend_from_slice(envs);
        let h = start_with(&sub, &e, &sub.join("host.err"));
        let mut c = Client::connect(&h.sock).unwrap();
        let mut outs = vec![];
        for (i, text) in [&doc, &edited, &edited, &doc].into_iter().enumerate() {
            if i == 2 {
                std::fs::copy(&tfm, proj.join("Prob3xFoo.tfm")).unwrap();
            }
            let id = i as i64 + 1;
            let mut r = request(id, &proj, &out);
            r.buffers = vec![("main.tex".into(), text.clone())];
            c.compile(&r).unwrap();
            let (ev, done) = events(&mut c, id);
            let starts = done
                .get("starts")
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            let pages = ev
                .iter()
                .filter_map(|e| match e {
                    Event::Page(p) => Some(p.encode()),
                    _ => None,
                })
                .collect();
            let missfont = [Path::new(&out), proj.as_path()]
                .iter()
                .map(|d| std::fs::read_to_string(d.join("missfont.log")).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("|");
            outs.push((
                starts,
                done.str_field("status").map(String::from),
                pages,
                missfont,
            ));
        }
        c.bye().unwrap();
        drop(h);
        outs
    };
    let own = run("own", &[("FLASHTEX_UNICODE_INPROCESS", "0")]);
    let got = run("resident", &[]);
    // the oracle: the font found once installed (its glyph on page 1)
    assert!(
        own[1].2[0] != own[2].2[0],
        "the installed font changed nothing"
    );
    // the edit went on from a page, the failed lookup no barrier
    assert!(got[1].0.starts_with("page"), "{:?}", got[1].0);
    for (i, (a, b)) in got.iter().zip(&own).enumerate() {
        assert_eq!(a.1, b.1, "compile {}: the status ({})", i + 1, a.0);
        assert!(a.2 == b.2, "compile {}: the pages differ ({})", i + 1, a.0);
        // kpathsea notes each run of the script: a run from S0 or a page
        // notes those made before it too, as a run from scratch would
        assert_eq!(a.3, b.3, "compile {}: missfont.log ({})", i + 1, a.0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
