//! Incremental compiles (DESIGN.md §5.2-§5.4, `flashtex-host iserve`)
//! against from-scratch runs, on the installed TeX Live's LaTeX. Skips where
//! there is no TeX Live (e.g. CI).
//!
//! Every compile of a session is compared, byte for byte (PDF, log, aux),
//! with `flashtex-initex` run once on a copy of the directory as the compile
//! found it, in preview mode like the host. The documents are the cases the
//! restart and convergence tests got wrong once:
//!
//! * `edits_equal_scratch_runs`: a file `\input` twice (a restart point in
//!   its second read must not skip an edit the first read saw), labels that
//!   move when a sentence is inserted (the next compile reads a changed
//!   `.aux`: it restarts at the `.aux` point), edits and reverts.
//! * `a_file_written_then_read_is_a_barrier`: a file written from a macro
//!   the edit changes and `\input` pages later; the run must not converge
//!   before that read (DESIGN.md §5.3's barriers).
#![cfg(feature = "kpathsea")]

mod common;

use flashtex_engine::resolver::find_texlive_bin;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Env {
    dir: PathBuf,
    fmt: PathBuf,
    pool: PathBuf,
}

/// A pdflatex format made by this engine, once per test binary.
fn env() -> Option<Env> {
    static MADE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    find_texlive_bin()?;
    let _once = MADE.lock().unwrap_or_else(|p| p.into_inner());
    let initex = Path::new(env!("CARGO_BIN_EXE_flashtex-initex"));
    let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool");
    // one directory of this process's own (common::fresh_dir), made once
    static BASE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let base = BASE
        .get_or_init(|| common::fresh_dir("flashtex-incr"))
        .clone();
    let fmt = base.join("fmt");
    std::fs::create_dir_all(&fmt).unwrap();
    let pdftex = fmt.join("pdftex");
    common::link_engine(initex, &pdftex);
    if !fmt.join("pdflatex.fmt").exists() {
        let st = Command::new(&pdftex)
            .args([
                "-ini",
                "-jobname=pdflatex",
                "-progname=pdflatex",
                "-translate-file=cp227.tcx",
                "*pdflatex.ini",
            ])
            .current_dir(&fmt)
            .env("FLASHTEX_POOL", &pool)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(st.success() && fmt.join("pdflatex.fmt").exists());
    }
    Some(Env {
        dir: base,
        fmt,
        pool,
    })
}

const ARGS: &[&str] = &["-fmt=pdflatex", "-interaction=nonstopmode", "doc.tex"];

/// Checkpoints at shipouts, read points and the `.aux` points only: no
/// segment or timed ones, which are spaced in engine time. A test that
/// asserts which restart a compile took (`revalidated`, `restart_pages`)
/// runs its host with these, or what it sees depends on the machine's
/// load: on a loaded runner a timed checkpoint inside a page gave a
/// revalidation window of its own (merge-queue run 49146920931).
const UNTIMED: &[(&str, &str)] = &[("FLASHTEX_SEGMENT_S", "off"), ("FLASHTEX_TIMED_S", "0")];

/// `UNTIMED`, with AUX-SHIFT on (it is off by default,
/// docs/design/engine-v2/AUX-SHIFT.md).
const AUX_SHIFT: &[(&str, &str)] = &[
    ("FLASHTEX_SEGMENT_S", "off"),
    ("FLASHTEX_TIMED_S", "0"),
    ("FLASHTEX_AUX_SHIFT", "1"),
];

fn engine_env(c: &mut Command, e: &Env) {
    c.env("FLASHTEX_POOL", &e.pool)
        .env("FLASHTEX_FORMATS", &e.fmt)
        .env("SOURCE_DATE_EPOCH", "1700000000")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_PIN_CLOCK", "1700000000.123456")
        .env_remove("FLASHTEX_NO_AUX_POINT")
        .env_remove("FLASHTEX_NO_RELABEL");
}

struct Host {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Host {
    fn start(e: &Env, dir: &Path) -> Host {
        Host::start_env(e, dir, &[])
    }

    fn start_env(e: &Env, dir: &Path, env: &[(&str, &str)]) -> Host {
        Host::start_args(e, dir, &[], env)
    }

    /// With `iserve`'s own options (`--budget`).
    fn start_args(e: &Env, dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Host {
        Host::start_full(e, dir, args, env, Stdio::null())
    }

    /// With its stderr to `err`.
    fn start_full(e: &Env, dir: &Path, args: &[&str], env: &[(&str, &str)], err: Stdio) -> Host {
        Host::start_engine(e, dir, args, &[], env, err)
    }

    /// With engine options (`-recorder`) before [`ARGS`] too.
    fn start_engine(
        e: &Env,
        dir: &Path,
        args: &[&str],
        engine: &[&str],
        env: &[(&str, &str)],
        err: Stdio,
    ) -> Host {
        let mut c = Command::new(env!("CARGO_BIN_EXE_flashtex-host"));
        c.arg("iserve")
            .args(args)
            .arg("--")
            .args(engine)
            .args(ARGS)
            .current_dir(dir);
        engine_env(&mut c, e);
        c.envs(env.iter().copied());
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(err)
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Host {
            child,
            stdin,
            stdout,
        }
    }

    fn cmd(&mut self, c: &str) -> String {
        let line = self.answer(c);
        assert!(!line.contains("\"error\""), "{c}: {line}");
        line
    }

    /// The host's answer to `c`, an error too. What a document's `\write18`
    /// prints is on the same output and is no answer: bibtex's "I couldn't
    /// open file name" was taken for one, and on a loaded machine the PDF
    /// was compared while the compile still wrote it.
    fn answer(&mut self, c: &str) -> String {
        writeln!(self.stdin, "{c}").unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        while !line.starts_with('{') {
            line.clear();
            let n = self.stdout.read_line(&mut line).unwrap();
            assert!(n > 0, "{c}: the host is gone");
        }
        line
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "quit");
        let _ = self.child.wait();
    }
}

fn copy_dir(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap() {
        let f = f.unwrap();
        let t = f.file_type().unwrap();
        if t.is_file() {
            // (with its time, which `\pdffilemoddate` typesets: the second may
            // turn between the file's write and its copy)
            let time = f.metadata().unwrap().modified().unwrap();
            let copy = to.join(f.file_name());
            std::fs::copy(f.path(), &copy).unwrap();
            let copy = std::fs::OpenOptions::new().write(true).open(&copy);
            copy.unwrap().set_modified(time).unwrap();
        } else if t.is_symlink() {
            // (a link as it is: `a_file_under_two_names_shifts_once`)
            let target = std::fs::read_link(f.path()).unwrap();
            std::os::unix::fs::symlink(target, to.join(f.file_name())).unwrap();
        } else if t.is_dir() {
            copy_dir(&f.path(), &to.join(f.file_name()));
        }
    }
}

/// A log without DESIGN.md §1.1's capacity and output-size accounting (the
/// end-of-run memory block, the PDF statistics block, the byte count of
/// "Output written"), as `tools/parity`'s `split_accounting` removes it.
fn strict_log(log: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(log);
    let mut out = vec![];
    let mut in_block = false;
    for ln in text.split('\n') {
        if ln == "Here is how much of TeX's memory you used:" || ln == "PDF statistics:" {
            in_block = true;
            continue;
        }
        if in_block && ln.starts_with(' ') {
            continue;
        }
        in_block = false;
        if ln.starts_with("Output written on ") {
            if let Some(i) = ln.rfind(", ") {
                out.push(format!("{}, <BYTES> bytes).", &ln[..i]));
                continue;
            }
        }
        out.push(ln.to_string());
    }
    out.join("\n").into_bytes()
}

/// The log of a run that stopped on a fatal error, after which pdfTeX
/// writes no PDF (pdftex.web §1513).
fn fatal_log(log: &Path) -> bool {
    const LINE: &[u8] = b" ==> Fatal error occurred, no output PDF file produced!";
    std::fs::read(log).is_ok_and(|b| b.windows(LINE.len()).any(|w| w == LINE))
}

/// The directory's files but the PDF and the log, with their contents: what
/// the next from-scratch run may read.
fn dir_state(d: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(d)
        .unwrap()
        .filter_map(|f| f.ok())
        .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.ends_with(".pdf") && !n.ends_with(".log"))
        .map(|n| {
            let b = std::fs::read(d.join(&n)).unwrap();
            (n, b)
        })
        .collect();
    v.sort();
    v
}

/// Compile in the host after writing `files`, and compare with scratch runs
/// on the directory as the compile found it: repeated, like the host's
/// passes (DESIGN.md §5.5), while a run changes a file other than the PDF
/// and the log, up to five runs, stopping when the files repeat a state an
/// earlier run started from. Returns the host's report.
fn compile_and_check(
    e: &Env,
    h: &mut Host,
    dir: &Path,
    files: &[(&str, &str)],
    what: &str,
) -> String {
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let reference = dir.with_extension("ref");
    copy_dir(dir, &reference);
    let report = h.cmd("compile");
    check_against(e, dir, &reference, &report, what);
    report
}

/// Pages a compile typeset, those it went on live to the end with too.
fn typeset_pages(report: &str) -> usize {
    ["rerun_pages", "tail_pages"]
        .iter()
        .map(|k| field(report, k).parse::<usize>().unwrap())
        .sum()
}

/// The app's layout: the project in `root`/src, the output directory beside
/// it, `root`/out, named by its absolute path.
fn out_flag(root: &Path) -> String {
    format!("-output-directory={}", root.join("out").display())
}

/// Compile in the app's layout (`out_flag`) and compare the outputs with
/// scratch runs on a copy.
fn beside_and_check(e: &Env, h: &mut Host, root: &Path, what: &str) -> String {
    // (a directory whose name is as long: the log breaks its lines at 79)
    let name = root.file_name().unwrap().to_str().unwrap();
    let other: String = format!("ref-{name}").chars().take(name.len()).collect();
    assert_ne!(name, other);
    let scratch = root.with_file_name(&other);
    copy_dir(root, &scratch);
    let r = h.cmd("compile");
    let mut seen = vec![];
    for _ in 0..5 {
        seen.push(dir_state(&scratch.join("out")));
        let mut c = Command::new(e.fmt.join("pdftex"));
        c.arg(out_flag(&scratch))
            .args(ARGS)
            .current_dir(scratch.join("src"));
        engine_env(&mut c, e);
        c.env("FLASHTEX_PREVIEW", "1");
        c.stdin(Stdio::null()).stdout(Stdio::null());
        c.status().unwrap();
        if seen.contains(&dir_state(&scratch.join("out"))) {
            break;
        }
    }
    for ext in ["pdf", "aux", "log"] {
        let read = |dir: &Path| {
            let b = std::fs::read(dir.join(format!("out/doc.{ext}"))).unwrap();
            if ext == "log" {
                // (the directory's name may be broken over two lines)
                let t = String::from_utf8(strict_log(&b)).unwrap().replace('\n', "");
                t.replace(&other, name).into_bytes()
            } else {
                b
            }
        };
        assert!(
            read(root) == read(&scratch),
            "{what}: doc.{ext} differs from a scratch run\n{r}"
        );
    }
    r
}

/// Run the reference chain in `reference` (a copy of the directory the
/// compile should be equal to a from-scratch run on) and compare `dir`'s
/// outputs with it.
fn check_against(e: &Env, dir: &Path, reference: &Path, report: &str, what: &str) {
    check_against_env(e, dir, reference, report, what, &[])
}

/// `check_against`, the scratch runs with `env` too.
fn check_against_env(
    e: &Env,
    dir: &Path,
    reference: &Path,
    report: &str,
    what: &str,
    env: &[(&str, &str)],
) {
    check_against_mode(e, dir, reference, report, what, env, true)
}

/// `check_against_env`, the scratch runs in preview mode or not (a host
/// started with `--no-preview`).
fn check_against_mode(
    e: &Env,
    dir: &Path,
    reference: &Path,
    report: &str,
    what: &str,
    env: &[(&str, &str)],
    preview: bool,
) {
    let mut seen = vec![];
    for _ in 0..5 {
        seen.push(dir_state(reference));
        let mut c = Command::new(e.fmt.join("pdftex"));
        c.args(ARGS).current_dir(reference);
        engine_env(&mut c, e);
        c.envs(env.iter().copied());
        if preview {
            c.env("FLASHTEX_PREVIEW", "1");
        }
        c.stdin(Stdio::null()).stdout(Stdio::null());
        c.status().unwrap();
        // (a run that stopped on a fatal error ends the chain, as it ends
        // the host's compile: `incr::Session::more_passes`)
        if seen.contains(&dir_state(reference)) || fatal_log(&reference.join("doc.log")) {
            break;
        }
    }
    for ext in ["pdf", "log", "aux"] {
        // (a run that fails produces no PDF: then neither may have one)
        let (x, y) = (
            std::fs::read(dir.join(format!("doc.{ext}"))).ok(),
            std::fs::read(reference.join(format!("doc.{ext}"))).ok(),
        );
        if ext == "log" && x != y {
            if let (Some(a), Some(b)) = (&x, &y) {
                if strict_log(a) == strict_log(b) {
                    // DESIGN.md §1.1 (ruling N2): the end-of-run capacity
                    // accounting is reported, not compared
                    eprintln!("{what}: the log differs in its accounting only");
                    continue;
                }
            }
        }
        assert!(
            x == y,
            "{what}: doc.{ext} differs from a scratch run ({:?} vs {:?} bytes)\n{report}",
            x.as_ref().map(|v| v.len()),
            y.as_ref().map(|v| v.len())
        );
    }
}

/// TOUNICODE-CACHE: the `/ToUnicode` CMaps a resident host keeps across
/// runs (`pdftex::tounicode`'s cache) are the ones a scratch run writes:
/// after an edit of the body (the same glyph-to-Unicode table, so the kept
/// CMaps) and after one of a `\pdfglyphtounicode` in the preamble (another
/// table, so the CMaps are made again), then back.
#[test]
fn the_kept_tounicode_cmaps_follow_the_glyph_table() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("tounicode");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, uni: &str| -> String {
        format!(
            "\\pdfgentounicode=1\n\\input glyphtounicode\n\\pdfglyphtounicode{{a}}{{{uni}}}\n\
             \\documentclass{{article}}\n\\begin{{document}}\n{}\\textbf{{bold}} \\textit{{it}}\n\\end{{document}}\n",
            paras(0, 8, word)
        )
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..2 {
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("alpha", "0061"))],
            "settle",
        );
    }
    let pdf = |dir: &Path| std::fs::read(dir.join("doc.pdf")).unwrap();
    let before = pdf(&dir);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("alpxha", "0061"))],
        "body",
    );
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("alpxha", "0062"))],
        "table",
    );
    let other = pdf(&dir);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("alpha", "0061"))],
        "back",
    );
    assert_eq!(pdf(&dir), before, "back: the PDF is not the first one");
    // (the table's change reached the CMap: `a` maps to U+0062 there)
    let has = |p: &[u8], s: &[u8]| p.windows(s.len()).any(|w| w == s);
    assert!(has(&other, b"<61> <0062>") && !has(&before, b"<61> <0062>"));
}

#[test]
fn a_failed_run_then_a_revert() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("failed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // an object written in the preamble opens the PDF before the .aux
    // point (beamer does that); a run that fails removes the PDF
    let body: String = (0..30).map(|i| para(i, "alpha")).collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{hyperref}}\n\
         \\immediate\\pdfobj{{null}}\n\\begin{{document}}\n\
         \\section{{One}}\\label{{one}}\n{body}See page~\\pageref{{one}}.\n\\end{{document}}\n"
    );
    let broken = doc.replace("\\end{document}", "\\end{documen}");
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
    }
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &broken)],
        "a run that fails",
    );
    // (the failed run's PDF is gone, as pdfTeX leaves it: `check_against`)
    assert!(!dir.join("doc.pdf").exists());
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "the revert");
    // Lane ERROR-RECOVERY: the failed run's PDF was set aside, not lost
    // (`system::remove_output`), so the revert restarts from a checkpoint
    // instead of from the format.
    assert!(
        !field(&r, "mode").contains("cold"),
        "the revert compiled from scratch: {r}"
    );
    compile_and_check(&e, &mut h, &dir, &[], "settle again");
}

/// #2815: an `\input` file missing for a moment (a `git checkout`) and back
/// with the same bytes. The compile while it is missing stops on the fatal
/// error after one pass, as the from-scratch chain does: a second would read
/// the `.aux` and `.toc` the stopped run cut short, typeset every page again
/// and stop at the same place. Compiled again with nothing changed it is
/// that one run again on what the stopped run left; when the file is back,
/// the compile reads what it left too, as a run from scratch would.
#[test]
fn an_input_file_missing_for_a_moment_stops_after_one_run() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("missing-input");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let part = |n: &str, k: usize| -> String {
        let body: String = (0..k).map(|i| para(i, n)).collect();
        format!("\\section{{Part {n}}}\\label{{sec:{n}}}\nSee section~\\ref{{sec:c}} on page~\\pageref{{sec:c}}.\n{body}")
    };
    let doc = "\\documentclass{article}\n\\begin{document}\n\\tableofcontents\n\
               \\input{a}\n\\input{b}\n\\input{c}\n\\end{document}\n";
    let files = [
        ("doc.tex", doc.to_string()),
        ("a.tex", part("a", 40)),
        ("b.tex", part("b", 40)),
        ("c.tex", part("c", 8)),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &files, "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    std::fs::rename(dir.join("c.tex"), dir.join("c.away")).unwrap();
    let r = compile_and_check(&e, &mut h, &dir, &[], "the file gone");
    assert_eq!(field(&r, "status"), "1", "{r}");
    assert_eq!(field(&r, "fatal"), "true", "{r}");
    assert_eq!(field(&r, "passes"), "1", "the file gone: {r}");
    let r = compile_and_check(&e, &mut h, &dir, &[], "the file still gone");
    assert_eq!(field(&r, "fatal"), "true", "{r}");
    assert_eq!(field(&r, "passes"), "1", "the file still gone: {r}");
    std::fs::rename(dir.join("c.away"), dir.join("c.tex")).unwrap();
    let r = compile_and_check(&e, &mut h, &dir, &[], "the file back");
    assert_eq!(field(&r, "status"), "0", "{r}");
    let r = compile_and_check(&e, &mut h, &dir, &[], "settled again");
    assert!(r.contains("\"mode\":\"unchanged\""), "{r}");
}

/// #2815 again: after a compile that stopped on a fatal error, an edit
/// before the first page restarts from a checkpoint taken before the PDF was
/// opened. The stopped run set its PDF aside (`system::remove_output`), and
/// the restore keeps the old run's bytes of each file opened after the
/// checkpoint (`restore`'s tails), the PDF among them. Only the files open at
/// the checkpoint came back (`changed_outside`), so the compile went cold:
/// "main.pdf is gone" (edit fuzz, lane fuzz-2: on a tikz document every
/// compile was cold while an `\input` file was missing).
#[test]
fn an_edit_before_the_pdf_opens_after_a_fatal_compile_is_incremental() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("fatal-before-pdf");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = (0..60).map(|i| para(i, "a")).collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\begin{{document}}\n{body}\\input{{b}}\n\\end{{document}}\n"
    );
    let b = (0..4).map(|i| para(i, "b")).collect::<String>();
    let files = [("doc.tex", doc.as_str()), ("b.tex", b.as_str())];
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &files, "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    std::fs::rename(dir.join("b.tex"), dir.join("b.away")).unwrap();
    let r = compile_and_check(&e, &mut h, &dir, &[], "the file gone");
    assert_eq!(field(&r, "fatal"), "true", "{r}");
    let edited = doc.replacen("Paragraph 0 ", "Paragraph zero ", 1);
    assert_ne!(edited, doc);
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &edited)],
        "an edit on page 1",
    );
    assert_eq!(field(&r, "fatal"), "true", "{r}");
    assert_ne!(field(&r, "mode"), "\"cold\"", "an edit on page 1: {r}");
    std::fs::rename(dir.join("b.away"), dir.join("b.tex")).unwrap();
    compile_and_check(&e, &mut h, &dir, &[], "the file back");
}

/// #2815 after a stopped compile: the complete run before it stopped on a
/// fatal error (an `\input` file missing), which left the `.toc` it had
/// opened empty. The next compile is stopped before it reaches its edit and
/// abandoned (`abandon_paused`); the one after it took the files the fatal
/// run wrote as fixed inputs, "as that run read them", for a pass after it
/// to correct. No pass follows a fatal run, so its restart kept the full
/// `.toc` the fatal run had read, where a scratch run reads the empty one
/// (edit fuzz, lane fuzz-2: a book's contents page, interleaved edits).
#[test]
fn a_compile_after_an_abandoned_one_finds_what_a_fatal_run_cut_short() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("fatal-abandoned-toc");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sec = |n: usize, w: &str| -> String {
        let body: String = (0..6).map(|i| para(i, w)).collect();
        // (a typewriter title in bold: the font substitution's warning is
        // in the log where the `.toc` is read, or at the first section)
        format!("\\section{{Part {n} \\texttt{{t}}}}\n{body}")
    };
    let body: String = (0..8).map(|n| sec(n, "word")).collect();
    let base = format!(
        "\\documentclass{{article}}\n\\begin{{document}}\n\\tableofcontents\n\\newpage\n{body}\\end{{document}}\n"
    );
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let fatal = base.replace("\\end{document}", "\\input{gone}\n\\end{document}");
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &fatal)], "fatal");
    assert_eq!(field(&r, "fatal"), "true", "{r}");
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    // (late in the document, stopped after a page: then an edit before
    // where it started, which it has not reached)
    let first = fatal.replacen("Part 6 ", "Part six ", 1);
    assert_ne!(first, fatal);
    std::fs::write(dir.join("doc.tex"), &first).unwrap();
    let r = h.cmd("compile-interrupt 1 1");
    assert!(r.contains("\"preempted\":true"), "not stopped: {r}");
    let second = first.replacen(
        "Paragraph 2 with the word word",
        "Paragraph 2 with the word other",
        1,
    );
    assert_ne!(second, first);
    std::fs::write(dir.join("doc.tex"), &second).unwrap();
    std::fs::write(reference.join("doc.tex"), &second).unwrap();
    let r2 = h.cmd("compile");
    assert_eq!(field(&r2, "fatal"), "true", "{r2}");
    check_against(&e, &dir, &reference, &r2, "after the abandoned compile");
}

/// #2141: the intrinsics verifier in the host, where the page checkpoints
/// come before its checks, whose checkpoints are nested ones
/// (`Arena::checkpoint_nested`). Every check finds no difference, the
/// outputs equal scratch runs, and a replay broken on purpose
/// (`FLASHTEX_INTRINSICS_FAULT`) is found in the host as on the command line.
#[test]
fn intrinsics_verify_in_the_host() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let hook = "\\def\\IntrHook{\\begingroup\\let\\x\\relax\\endgroup\\global\\count9=5 \
                \\gdef\\last{\\relax}\\let\\z\\relax}";
    let doc = format!(
        "\\documentclass{{article}}\n{hook}\n\\begin{{document}}\n\\input{{body}}\n\\end{{document}}\n"
    );
    let body = |w: &str| -> String {
        (0..40)
            .map(|i| format!("\\IntrHook {}", para(i, if i == 30 { w } else { "alpha" })))
            .collect()
    };
    let mut seen = vec![];
    for fault in ["", "drop-last"] {
        let dir = e.dir.join(format!("intr-verify{fault}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let err_path = e.dir.join(format!("intr-verify{fault}.err"));
        let err = std::fs::File::create(&err_path).unwrap();
        // every parameterless macro is a candidate: a format run's
        // registered names are those the format was made with
        let env = [
            ("FLASHTEX_INTRINSICS", "verify-all"),
            ("FLASHTEX_INTRINSICS_DEBUG", "1"),
            ("FLASHTEX_INTRINSICS_FAULT", fault),
        ];
        let mut h = Host::start_full(&e, &dir, &[], &env, Stdio::from(err));
        let files = |w: &str| [("doc.tex", doc.clone()), ("body.tex", body(w))];
        for (k, w) in ["alpha", "alpha", "alphb", "alpha"].iter().enumerate() {
            let fs = files(w);
            let fs: Vec<(&str, &str)> = fs.iter().map(|(n, t)| (*n, t.as_str())).collect();
            if fault.is_empty() {
                let r = compile_and_check(&e, &mut h, &dir, &fs, &format!("compile {k}"));
                if k == 2 {
                    // a restart (from S0, with no convergence tests: no
                    // pending branch while its checks run)
                    assert!(r.contains("\"mode\":\"incremental\""), "{r}");
                }
            } else {
                for (name, text) in &fs {
                    std::fs::write(dir.join(name), text).unwrap();
                }
                h.cmd("compile");
            }
        }
        drop(h);
        let err = std::fs::read_to_string(&err_path).unwrap();
        // one `verify: N differences ...` line per check (and other
        // `verify: ` lines of FLASHTEX_INTRINSICS_DEBUG's)
        let counts: Vec<u64> = err
            .lines()
            .filter_map(|l| {
                l.strip_prefix("verify: ")?
                    .split_once(" differences ")?
                    .0
                    .parse()
                    .ok()
            })
            .collect();
        let checks = counts.len();
        let differing = counts.iter().filter(|&&n| n > 0).count();
        // every check drops its checkpoint, in the restarted run too
        // (REVIEW-A on #2161: with a pending branch `drop_checkpoint` still
        // keeps it; no run here has one)
        let kept: Vec<&str> = err
            .lines()
            .filter(|l| l.ends_with("kept after its check"))
            .collect();
        assert!(
            kept.is_empty(),
            "{fault}: {} kept: {:?}",
            kept.len(),
            &kept[..kept.len().min(3)]
        );
        assert_eq!(
            differing,
            err.lines()
                .filter(|l| l.starts_with("intrinsics verify: "))
                .count(),
            "{fault}: each difference reported"
        );
        seen.push((checks, differing));
    }
    let (checks, differing) = seen[0];
    assert!(checks >= 39, "{seen:?}: the host's checks");
    assert_eq!(differing, 0, "{seen:?}");
    assert!(seen[1].1 > 0, "{seen:?}: the broken replay was not found");
}

/// Edit fuzz (lane fuzz-2): a preamble line saved just as a compile
/// began, after the compile had checked S₀'s key and before it looked for
/// changes (`FLASHTEX_TEST_SAVE_AFTER_KEY` lands the save there). The
/// check passed on the old text and `changes` took the new one in, so the
/// compile restarted at or after S₀ and read the main file at the old
/// offsets, and the next compile's key check found the change too late.
/// A file open at S₀ that changed where S₀ had read it now runs the pass
/// cold.
#[test]
fn a_preamble_saved_after_the_key_check_is_not_read_at_the_old_offsets() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("save-after-key");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = (0..40).map(|i| para(i, "word")).collect();
    let base =
        format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\\end{{document}}\n");
    let doc = dir.join("doc.tex");
    let hook = doc.to_str().unwrap().to_string();
    let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_TEST_SAVE_AFTER_KEY", &hook)]);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    // (the body edit saved first, the compile's own change; the preamble
    // line with it lands after the key check)
    let saved = base
        .replacen(
            "\\begin{document}",
            "\\setlength{\\parindent}{3em}\n\\begin{document}",
            1,
        )
        .replacen("Paragraph 30 ", "Paragraph thirty ", 1);
    let typed = base.replacen("Paragraph 30 ", "Paragraph thirty ", 1);
    std::fs::write(&doc, &typed).unwrap();
    std::fs::write(dir.join("doc.tex.next"), &saved).unwrap();
    std::fs::write(reference.join("doc.tex"), &saved).unwrap();
    let r = h.cmd("compile");
    assert!(
        !dir.join("doc.tex.next").exists(),
        "the hook did not run: {r}"
    );
    // (a later pass of the same compile, whose key check finds the
    // preamble edit, ran cold and hid it in the output here; stopped
    // after a page and continued, a beamer document kept it, as the fuzz
    // found)
    assert!(
        field(&r, "mode") == "\"cold\"" || field(&r, "restart_preamble") == "true",
        "the preamble edit was taken in at or after S0: {r}"
    );
    check_against(
        &e,
        &dir,
        &reference,
        &r,
        "a preamble saved after the key check",
    );
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "back");
}

/// #2821: a recoverable error in the middle of a document (an undefined
/// control sequence, a half-typed command) is an output like any other. The
/// run with it converges with the run without it, and so does the run that
/// takes it out again, although `history` differs in every later state
/// (`error_message_issued` against `warning_issued`): the jump puts the
/// right value into the old run's later states, which a later error the old
/// run issued raises again. The exit status tells: the last steps restart
/// between the two errors.
#[test]
fn a_recoverable_error_mid_document_converges() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("error-mid");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // an overfull box first (`history` is `warning_issued` from there), and
    // a line on the terminal per paragraph, which brings the terminal's and
    // the log's columns back together after an error's lines
    let doc = |errs: &[(usize, &str)]| -> String {
        let body: String = (0..120)
            .map(|i| {
                let bad = errs.iter().find(|x| x.0 == i).map_or("", |x| x.1);
                format!("\\typeout{{paragraph {i}}}{bad}{}", para(i, "alpha"))
            })
            .collect();
        format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\\hbox to 1pt{{an overfull box}}\n\
             {body}\\end{{document}}\n"
        )
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(&[]))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let step = |h: &mut Host, errs: &[(usize, &str)], what: &str, status: &str| {
        let r = compile_and_check(&e, h, &dir, &[("doc.tex", &doc(errs))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert_ne!(
            field(&r, "converged_at"),
            "null",
            "{what}: no convergence: {r}"
        );
        assert_eq!(field(&r, "status"), status, "{what}: {r}");
    };
    let foo = (30, "\\foo ");
    let bar = (90, "\\nosuchmacro ");
    step(&mut h, &[foo], "an error in the middle", "1");
    step(&mut h, &[], "the error taken out", "0");
    step(&mut h, &[bar], "a later error", "1");
    step(&mut h, &[foo, bar], "an error before it", "1");
    step(&mut h, &[bar], "that one taken out", "1");
    // (restarts between the two: `history` there is `warning_issued`)
    step(&mut h, &[], "the later one taken out", "0");
}

/// A long proof made in one box, as a shaded one is: `build_page` does not
/// run in it, so the segment checkpoints it takes lie before the box. The
/// first key late in it leaves a checkpoint before the edited line
/// (`Layer::before_edited`), where the next one restarts; both compiles
/// equal scratch runs.
#[test]
fn a_key_late_in_a_box_restarts_before_its_line() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("late-in-box");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let text = |r: std::ops::Range<usize>, late: usize, word: &str| -> String {
            r.map(|i| para(i, if i == late { word } else { "alpha" }))
                .collect()
        };
        // (split over the pages after it, as `framed` does)
        format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n{}\\setbox0=\\vbox{{\n{}}}\n\
             \\unvbox0\n{}\\end{{document}}\n",
            text(0..20, 999, ""),
            text(20..320, 310, word),
            text(320..340, 999, ""),
        )
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let first = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alphab"))], "a key");
    let next = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("alphabe"))],
        "the next",
    );
    let gap = |r: &str| field(r, "restart_gap").parse::<usize>().unwrap();
    let line = para(310, "alpha").len();
    assert!(gap(&first) > 20 * line, "{first}");
    assert!(gap(&next) <= 3 * line, "{next}");
}

/// The help lines an error leaves behind (tex.web §79: `help_line[k]` is
/// read only for `k < help_ptr`, and `error` counts `help_ptr` down to 0)
/// are no state once the error is over. The string pools differ after the
/// edit (the undefined control sequence's name is a new string), so the
/// strings rule compares the string globals by text, `help_line` among
/// them, and it compared all six: the help of the run with the error
/// against nothing in the run without, at every later test (the survey of
/// 2026-12-23: a half-typed command in a beamer deck ran to its end). Both
/// directions converge on the next page; every compile equals scratch
/// runs.
#[test]
fn the_help_an_error_leaves_behind_does_not_hold_convergence_back() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |err: bool| {
        // (an overfull box first: `history` is `warning_issued` in both
        // runs, so the run without the error converges too)
        let mut s = String::from(
            "\\documentclass{article}\n\\pagestyle{empty}\n\\begin{document}\n\
             \\hbox to 1pt{an overfull box}\n",
        );
        for p in 1..=12 {
            // (a line on the terminal per page, which brings the
            // terminal's and the log's columns back together after the
            // error's lines)
            s.push_str(&format!("\\typeout{{page {p}}}"));
            s.push_str(&para(p, "lorem"));
            // (in a definition: the undefined name gets a hash entry and a
            // string, as in a beamer frame's body; one met in running text
            // does not, `no_new_control_sequence`)
            if p == 3 && err {
                s.push_str("{\\def\\temp{\\nosuchmacro}\\temp}");
            }
            s.push_str("Page end.\n\n\\newpage\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    let dir = e.dir.join("help-left-behind");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start_env(&e, &dir, UNTIMED);
    for _ in 0..2 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(false))], "settle");
    }
    for (err, what) in [
        (true, "an undefined control sequence"),
        (false, "taken out"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(err))], what);
        let at: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        assert!(at <= 5, "{what}: converged late: {r}");
    }
}

/// An error typed into a document that had no warning before it, and
/// taken out again: the run without the error is `spotless` where the old
/// run's `history` is `error_message_issued`, and converges as soon as the
/// rest agrees. The old run's warning after the convergence point (an
/// overfull box on page 9, `begin_diagnostic`) is counted
/// (`ExtRecord::warnings`), so that the jump makes the new run's `history`
/// `warning_issued` from there on.
#[test]
fn an_error_taken_out_of_a_spotless_document_converges() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |err: bool| {
        let mut s =
            String::from("\\documentclass{article}\n\\pagestyle{empty}\n\\begin{document}\n");
        for p in 1..=12 {
            // (a line on the terminal per page: `the_help_an_error_...`)
            s.push_str(&format!("\\typeout{{page {p}}}"));
            s.push_str(&para(p, "lorem"));
            if p == 3 && err {
                s.push_str("{\\def\\temp{\\nosuchmacro}\\temp}");
            }
            if p == 9 {
                s.push_str("\\hbox to 1pt{an overfull box}\n");
            }
            s.push_str("Page end.\n\n\\newpage\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    let dir = e.dir.join("spotless-error");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start_env(&e, &dir, UNTIMED);
    for _ in 0..2 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(false))], "settle");
    }
    for (err, what) in [
        (true, "an undefined control sequence"),
        (false, "taken out"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(err))], what);
        let at: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        assert!(at <= 5, "{what}: converged late: {r}");
    }
}

fn para(i: usize, word: &str) -> String {
    format!(
        "Paragraph {i} with the word {word}, and enough text to fill a few lines \
         of the page so that the document ships several pages; math $a^{i}+b$.\n\n"
    )
}

#[test]
fn edits_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("edits");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = r"\documentclass{article}
\usepackage{hyperref}
\begin{document}
\section{One}\label{one}
See page~\pageref{two}.
\input{body}
\section{Two}\label{two}
Back to page~\pageref{one}.
\input{body}
\end{document}
";
    let body: String = (0..40).map(|i| para(i, "alpha")).collect();
    let mut h = Host::start(&e, &dir);
    // settle: the .aux appears, then the labels are stable
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", doc), ("body.tex", &body)],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // an edit late in body.tex: the second read has page checkpoints
    // before it, which the first read's pages already passed
    let e1 = body.replacen(
        "Paragraph 33 with the word alpha",
        "Paragraph 33 with the word alphb",
        1,
    );
    assert_ne!(e1, body);
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("body.tex", &e1)],
        "edit in a file read twice",
    );
    assert!(r.contains("\"mode\":\"incremental\""), "{r}");
    // a sentence that moves the second section to another page
    let extra = "More words to move the label. ".repeat(40);
    let e2 = e1.replacen("Paragraph 3 ", &format!("{extra}Paragraph 3 "), 1);
    compile_and_check(&e, &mut h, &dir, &[("body.tex", &e2)], "reflow");
    // the next compile reads the .aux the reflow rewrote
    let r = compile_and_check(&e, &mut h, &dir, &[], "after the .aux changed");
    assert!(
        !r.contains("\"mode\":\"cold\""),
        "a changed .aux re-ran from the format: {r}"
    );
    compile_and_check(&e, &mut h, &dir, &[("body.tex", &body)], "revert");
    compile_and_check(&e, &mut h, &dir, &[], "settle again");
}

#[test]
fn a_file_written_then_read_is_a_barrier() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("barrier");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\newwrite\\tmp\n\\begin{document}\n");
        for i in 0..12 {
            s.push_str(&para(i, "lorem"));
        }
        s.push_str(&format!(
            "\\def\\x{{{word}}}\\immediate\\openout\\tmp=\\jobname.tmp \
             \\immediate\\write\\tmp{{Written \\x.}}\\immediate\\closeout\\tmp \\def\\x{{}}\n\n"
        ));
        for i in 12..60 {
            s.push_str(&para(i, "ipsum"));
        }
        s.push_str("\\input{\\jobname.tmp}\n\n");
        for i in 60..70 {
            s.push_str(&para(i, "dolor"));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("alphaword"))],
            "settle",
        );
    }
    for w in ["alphawore", "alphaword", "betaword"] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(w))], w);
        assert!(r.contains("\"mode\":\"incremental\""), "{r}");
    }
}

/// A field of a host report (the text after `"name":` up to `,` or `]`).
/// The report's `diffs` (why each tested checkpoint did not converge) of
/// the pages before `page`, as `(page, reason)`.
fn diffs_before(report: &str, page: usize) -> Vec<(usize, String)> {
    let key = "\"diffs\":[";
    let Some(at) = report.find(key).map(|i| i + key.len()) else {
        return Vec::new();
    };
    // (a reason may hold `]`: `mem[...]`; the list ends at `"]`, or is `[]`)
    let end = if report[at..].starts_with(']') {
        0
    } else {
        report[at..].find("\"]").map_or(0, |i| i + 1)
    };
    let list = &report[at..at + end];
    list.split('"')
        .skip(1)
        .step_by(2)
        .filter_map(|d| {
            let (p, why) = d.strip_prefix("page ")?.split_once(": ")?;
            let p: usize = p.parse().ok()?;
            (p < page).then(|| (p, why.to_string()))
        })
        .collect()
}

fn field<'a>(report: &'a str, name: &str) -> &'a str {
    let key = format!("\"{name}\":");
    let at = report.find(&key).map_or(report.len(), |i| i + key.len());
    let rest = &report[at..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    &rest[..end]
}

/// A document with sections, labels, forward and backward references
/// (`\ref`, `\pageref`), footnotes, a table of contents and a
/// bibliography: the edits of `structural_edits_equal_scratch_runs` change
/// the `.aux` and `.toc` in every way a pass can see.
fn refs_doc(extra: &str, sections: usize) -> String {
    refs_doc_at(extra, sections, 2)
}

/// `refs_doc` with `extra` in section `at`.
fn refs_doc_at(extra: &str, sections: usize, at: usize) -> String {
    let mut s = String::from(
        "\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n\
         \\tableofcontents\n",
    );
    for k in 0..sections {
        s.push_str(&format!("\\section{{Part {k}}}\\label{{sec:{k}}}\n"));
        if k == at {
            s.push_str(extra);
        }
        for i in 0..6 {
            s.push_str(&para(k * 6 + i, "gamma"));
        }
        s.push_str(&format!(
            "See section~\\ref{{sec:{}}} on page~\\pageref{{sec:{}}} and \\cite{{key{}}}.\\footnote{{Note {k}.}}\n\n",
            (k + 3) % sections,
            (k + sections - 1) % sections,
            k % 3
        ));
    }
    s.push_str("\\begin{thebibliography}{9}\n");
    for b in 0..3 {
        s.push_str(&format!("\\bibitem{{key{b}}} Author {b}. Title {b}.\n"));
    }
    s.push_str("\\end{thebibliography}\n\\end{document}\n");
    s
}

/// DESIGN.md §5.5: edits that move labels, add and remove sections,
/// labels, citations and footnotes change the `.aux` and the `.toc`; each
/// compile, with its further passes, equals from-scratch runs repeated by
/// the same rule, and a pass whose `.aux` changed restarts at the first
/// read of a changed entry rather than at the `.aux` point.
///
/// The host keeps checkpoints at shipouts and the `.aux` points only (no
/// segment or timed ones, which are spaced in engine time): which ones a
/// pass keeps, and so whether one restarts past the `.aux` point, must not
/// depend on the machine's load.
#[test]
fn structural_edits_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("structural");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = refs_doc("", 8);
    let mut h = Host::start_env(&e, &dir, UNTIMED);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let edits: Vec<(&str, String)> = vec![
        (
            "a sentence that moves labels",
            refs_doc(&"Words that move the labels. ".repeat(30), 8),
        ),
        (
            "a new section",
            refs_doc("\\section{Inserted}\\label{sec:new}\n", 8),
        ),
        (
            "a new label and a reference to it",
            refs_doc("\\label{lab:x}See \\pageref{lab:x}.\n", 8),
        ),
        ("a new citation", refs_doc("As \\cite{key2} says.\n", 8)),
        (
            "a new footnote",
            refs_doc("Text.\\footnote{Inserted.}\n", 8),
        ),
        ("a section fewer", refs_doc("", 7)),
    ];
    let mut l5_restarts = 0;
    let mut notes = vec![];
    for (what, doc) in &edits {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", doc)], what);
        if r.contains("restart at page") {
            l5_restarts += 1;
        }
        notes.push(r.split("\"l5\":").nth(1).unwrap_or("").to_string());
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &base)],
            &format!("{what}, reverted"),
        );
        if r.contains("restart at page") {
            l5_restarts += 1;
        }
        notes.push(r.split("\"l5\":").nth(1).unwrap_or("").to_string());
    }
    eprintln!("L5 notes: {notes:#?}");
    assert!(
        l5_restarts > 0,
        "no pass restarted at the first read of a changed .aux entry: {notes:#?}"
    );
}

/// DESIGN.md §5.2: retention keeps checkpoints dense near the cursor, the
/// page the user edits. An edit that changes the `.aux` runs a second
/// pass, which restarts before the edit (at the `.aux` point, or the first
/// read of a changed entry); the cursor stays at the first pass's restart
/// (#1573's review: it moved to the second pass's, page 0, and the next
/// keystroke there restarted at its page's start).
#[test]
fn an_aux_pass_leaves_the_retention_cursor_at_the_edit() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("cursor");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = refs_doc_at("", 30, 24);
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let doc = refs_doc_at(&"Words that move the labels. ".repeat(60), 30, 24);
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "a sentence late");
    let passes: usize = field(&r, "passes").parse().unwrap();
    let restart: usize = field(&r, "restart_pages").parse().unwrap();
    assert!(passes >= 2, "the edit should change the .aux: {r}");
    assert!(restart > 0, "{r}");
    assert_eq!(field(&r, "cursor"), restart.to_string(), "{r}");
}

/// DESIGN.md §5.3's barriers: a document that reads `\pdfelapsedtime`
/// after the last page's text never keeps the old run's last page (it read
/// the clock): the run converges with the old one before it and goes on
/// live from the last page checkpoint before the read (P6-HYPEROPT), or does
/// not converge; the same document without the read converges.
#[test]
fn elapsed_time_is_a_barrier() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("elapsed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, read: bool| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for i in 0..150 {
            s.push_str(&para(i, if i == 5 { word } else { "lorem" }));
        }
        if read {
            // read, and print nothing: the output stays reproducible
            s.push_str("\\ifnum\\pdfelapsedtime<0 never\\fi\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    for read in [false, true] {
        let mut h = Host::start(&e, &dir);
        for _ in 0..3 {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc("lorem", read))],
                "settle",
            );
        }
        // (the same letters: the fonts' used characters stay the same)
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("lorme", read))],
            "an edit on page 1",
        );
        let conv = field(&r, "converged_at");
        if read {
            // the last page (which reads the clock) re-typeset live
            let pages: usize = field(&r, "pages").parse().unwrap();
            let kept = field(&r, "rerun_from");
            assert!(
                conv == "null" || kept.parse::<usize>().is_ok_and(|k| k < pages),
                "kept a page that read the clock: {r}"
            );
        } else {
            assert_ne!(conv, "null", "the control document did not converge: {r}");
        }
    }
}

/// A `\write18` in the body is not the preamble's: imakeidx runs makeindex
/// at `\printindex` through restricted `\write18` on every pass (a 592-page
/// textbook, docs/evidence/infdesc-2026-10-03), and that must leave S₀
/// usable, so an edit compiles incrementally and the passes stop once the
/// files they read repeat. S₀'s key held every barrier of the whole run, so
/// every compile of such a document was cold and ran `MAX_PASSES` passes.
/// A `\write18` in the preamble still makes S₀ unusable.
///
/// The command is `kpsewhich`, which every TeX Live has and texmf.cnf's
/// `shell_escape_commands` allows in the default restricted mode (makeindex
/// and imakeidx are not in every scheme: the CI image lacks them). It looks
/// up a file that does not exist, so it prints nothing on the stdout the
/// host's protocol shares with the command.
#[test]
fn a_write18_in_the_body_keeps_s0() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    const RUN: &str = "\\immediate\\write18{kpsewhich no-such-file.xyz}\n";
    let doc = |word: &str, in_preamble: bool| -> String {
        let mut s = String::from("\\documentclass{article}\n");
        if in_preamble {
            s.push_str(RUN);
        }
        s.push_str("\\begin{document}\n");
        for i in 0..60 {
            s.push_str(&para(i, if i == 5 { word } else { "lorem" }));
        }
        // at the end, as imakeidx's makeindex at \printindex
        s.push_str(RUN);
        s.push_str("\\end{document}\n");
        s
    };
    for in_preamble in [false, true] {
        let dir = e.dir.join(format!("write18-{in_preamble}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start(&e, &dir);
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("lorem", in_preamble))],
            "cold",
        );
        assert_eq!(field(&r, "status"), "0", "{r}");
        let log = std::fs::read_to_string(dir.join("doc.log")).unwrap_or_default();
        let ran = log
            .lines()
            .filter(|l| l.starts_with("runsystem(kpsewhich") && l.contains("executed"))
            .count();
        assert_eq!(
            ran,
            if in_preamble { 2 } else { 1 },
            "the \\write18 did not run (restricted mode, kpsewhich): {r}\n{log}"
        );
        if !in_preamble {
            // the passes stop when nothing they read changed, as pdflatex's
            // reruns would (not at MAX_PASSES)
            assert_ne!(field(&r, "passes"), "5", "{r}");
        }
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("lorme", in_preamble))],
            "an edit on page 1",
        );
        if in_preamble {
            // from the format, or (PREAMBLE-FAST) from a checkpoint before
            // the command, which then runs again as in a scratch run
            assert!(
                r.contains("the preamble ran an external command (write18)")
                    || field(&r, "restart_preamble") == "true",
                "{r}"
            );
        } else {
            assert!(r.contains("\"mode\":\"incremental\""), "{r}");
        }
    }
}

/// A `\write18` to makeindex (the engine's own, in-process) in the body
/// is a barrier only when its run would differ: the old run's pages after
/// it are kept when the `.idx` the run writes, the style file and every
/// other input of the tool's run are as the old run's tool read them, and
/// the files it wrote are on disk as it left them (`ToolMemo`,
/// `Obs::later_effects_kept`). *Infinite Descent*'s indexes re-typeset
/// their pages live on every keystroke before. An edit to an index entry,
/// and a style file changed on disk, still run the tool again, and the old
/// run's later pages do not converge on the `.ind` it rewrote (`theindex`
/// ships a page with the file open: `Obs::rewritten_since_read`): each
/// compile equals a scratch run's.
#[test]
fn a_makeindex_run_whose_inputs_repeat_is_no_barrier() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("makeindex-memo");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // the index in the middle, 40 paragraphs of pages after it
    let doc = |word: &str, entry: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\usepackage{makeidx}\n\\makeindex\n\\begin{document}\n",
        );
        for i in 0..40 {
            s.push_str(&para(i, if i == 5 { word } else { "lorem" }));
            s.push_str(&format!(
                "Indexed\\index{{{}}}.\n\n",
                if i == 6 {
                    entry.to_string()
                } else {
                    format!("term{}", i % 7)
                }
            ));
        }
        s.push_str(
            "\\makeatletter\\immediate\\closeout\\@indexfile\\makeatother\n\
             \\immediate\\write18{makeindex -q -s doc.ist doc.idx}\n\\printindex\n\\onecolumn\n",
        );
        for i in 40..80 {
            s.push_str(&para(i, "lorem"));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let ist = |h: &str| format!("headings_flag 1\nheading_prefix \"{h}\"\n");
    std::fs::write(dir.join("doc.ist"), ist("")).unwrap();
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("lorem", "alpha"))],
            "settle",
        );
    }
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap_or_default();
    assert!(
        log.lines()
            .any(|l| l.starts_with("runsystem(makeindex") && l.contains("executed")),
        "the \\write18 did not run (restricted mode, makeindex): {log}"
    );
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("lorme", "alpha"))],
        "an edit on page 1",
    );
    assert_ne!(field(&r, "converged_at"), "null", "{r}");
    assert_eq!(
        field(&r, "rerun_from"),
        "null",
        "the makeindex run was a barrier: {r}"
    );
    // an entry the edit changes: the tool runs again (and the compile
    // equals a scratch run: the old run's later pages read the old `.ind`)
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("lorem", "beta"))],
        "an index entry edited",
    );
    let ind = || std::fs::read_to_string(dir.join("doc.ind")).unwrap_or_default();
    assert!(ind().contains("beta"), "{}", ind());
    // the style file the tool reads, changed on disk: likewise
    std::fs::write(dir.join("doc.ist"), ist("Letter ")).unwrap();
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("lorme", "beta"))],
        "the style file changed",
    );
    assert!(ind().contains("Letter "), "{}", ind());
}

/// A `\write18` in the body reads what no journal lists (lane incr-audit):
/// page 2 runs bibtex (the engine's own, restricted mode) on an `.aux` of
/// the project's, page 4 inputs the `.bbl` it writes, and the `.bib` it
/// reads is edited, and nothing the engine reads. A run from scratch runs
/// bibtex again; a restore to a checkpoint after the command kept the old
/// `.bbl`, and with no other change the compile was "unchanged". It goes on
/// from a checkpoint before the command (`system::stale_command_before`),
/// and an edit before the command is still incremental.
#[test]
fn a_write18_of_an_earlier_compile_runs_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("write18-again");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, late: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for i in 0..60 {
            if i == 10 {
                s.push_str("\\immediate\\write18{bibtex -terse refs-job}\n");
            }
            if i == 20 {
                s.push_str("\\makeatletter\\input{refs-job.bbl}\\makeatother\n");
            }
            s.push_str(&para(
                i,
                match i {
                    2 => word,
                    50 => late,
                    _ => "lorem",
                },
            ));
        }
        s + "\\end{document}\n"
    };
    let bib = |title: &str| {
        format!("@book{{k, author={{A. Author}}, title={{{title}}}, publisher={{P}}, year=2000}}\n")
    };
    std::fs::write(
        dir.join("refs-job.aux"),
        "\\citation{k}\n\\bibstyle{plain}\n\\bibdata{refs}\n",
    )
    .unwrap();
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[
                ("doc.tex", &doc("lorem", "lorem")),
                ("refs.bib", &bib("First")),
            ],
            "settle",
        );
        assert_eq!(field(&r, "status"), "0", "{r}");
    }
    let bbl = || std::fs::read_to_string(dir.join("refs-job.bbl")).unwrap_or_default();
    assert!(bbl().contains("First"), "bibtex did not run: {}", bbl());
    // the .bib alone, then with an edit after the command
    for (title, late) in [("Second", "lorem"), ("Third", "lorme")] {
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("lorem", late)), ("refs.bib", &bib(title))],
            &format!("the .bib edited ({title})"),
        );
        assert!(bbl().contains(title), "{title}: {}", bbl());
    }
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("lorme", "lorme"))],
        "an edit before the command",
    );
    assert!(r.contains("\"mode\":\"incremental\""), "{r}");
}

/// A `\write18` command reads a file that the run writes only on a later
/// page (lane incr-audit-2; the fuzz lane's shell-files): what it read is
/// what the run before left there. An edit between the two changes what the
/// later page writes; a run from scratch on what that compile left runs the
/// command again on it (latexmk's next run), but the compile ended after one
/// pass, and the command's result was the old file's. Two commands: the
/// engine's makeindex (memoised: the `.idx` it read is compared, though the
/// run writes it) and bibtex (its reads unknown: the `.aux` the run opened
/// after it held other bytes at the end than before that open). Each
/// compile now runs another pass from before the command
/// (`system::command_input_moved`), and equals a scratch chain.
#[test]
fn a_command_reading_a_file_a_later_page_writes_runs_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let bib = "@book{a, author={A. Author}, title={Alpha}, publisher={P}, year=2000}\n\
               @book{b, author={B. Author}, title={Beta}, publisher={P}, year=2001}\n";
    // the command on page 2, the file it reads written around paragraph 30
    let doc = |cmd: &str, input: &str, write: &str, key: &str, late: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\newwrite\\w\n\\begin{document}\n");
        for i in 0..50 {
            match i {
                3 => s.push_str(&format!("\\immediate\\write18{{{cmd}}}\\IfFileExists{{{input}}}{{\\makeatletter\\input{{{input}}}\\makeatother}}{{}}\n")),
                30 => s.push_str(&format!("\\immediate\\openout\\w={write}{key}\\immediate\\closeout\\w\n")),
                _ => {}
            }
            s.push_str(&para(i, if i == 45 { late } else { "lorem" }));
        }
        s + "\\end{document}\n"
    };
    // (`entry`: the file's lines, as `\write`s; one command a line, as
    // bibtex reads only the first of each)
    let w = |t: String| format!("\\immediate\\write\\w{{{t}}}");
    type Entry<'a> = &'a dyn Fn(&str) -> String;
    let cases: [(&str, &str, &str, Entry); 2] = [
        ("makeindex -q other.idx", "other.ind", "other.idx", &|k| {
            w(format!("\\string\\indexentry{{{k}}}{{\\thepage}}"))
        }),
        (
            "bibtex -terse refs-job",
            "refs-job.bbl",
            "refs-job.aux",
            &|k| {
                w(format!("\\string\\citation{{{k}}}"))
                    + &w("\\string\\bibstyle{plain}".into())
                    + &w("\\string\\bibdata{refs}".into())
            },
        ),
    ];
    for (cmd, input, write, entry) in cases {
        let dir = e
            .dir
            .join(format!("command-input-{}", &write[write.len() - 3..]));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("refs.bib"), bib).unwrap();
        let mut h = Host::start(&e, &dir);
        for _ in 0..3 {
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc(cmd, input, write, &entry("a"), "lorem"))],
                &format!("{cmd}: settle"),
            );
            // (not a line the command printed: `Host::answer`)
            assert!(r.contains("\"mode\":"), "{cmd}: {r}");
        }
        let log = std::fs::read_to_string(dir.join("doc.log")).unwrap_or_default();
        assert!(
            log.contains("executed"),
            "{cmd}: the \\write18 did not run: {log}"
        );
        for (key, late) in [("b", "lorem"), ("b", "lorme"), ("a", "lorme")] {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc(cmd, input, write, &entry(key), late))],
                &format!("{cmd}: {key}, {late}"),
            );
        }
    }
}

/// `\pdfuniformdeviate`, `\pdfnormaldeviate`, `\pdfrandomseed` and
/// `\pdfcreationdate` come from the pinned clock and the state the
/// checkpoints hold: incremental compiles equal from-scratch runs.
#[test]
fn random_numbers_and_dates_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("random");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\begin{document}\nCreated \\pdfcreationdate, seed \\the\\pdfrandomseed.\n\n",
        );
        for i in 0..40 {
            s.push_str(&para(i, if i == 12 { word } else { "lorem" }));
            s.push_str("Drawn \\pdfuniformdeviate 1000\\ and \\pdfnormaldeviate.\n\n");
            if i == 25 {
                s.push_str("\\pdfsetrandomseed 4242 Reseeded \\pdfuniformdeviate 77.\n\n");
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
    }
    for w in ["alphb", "alpha", "a longer word here"] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(w))], w);
        assert!(r.contains("\"mode\":\"incremental\""), "{r}");
    }
}

/// DESIGN.md §5.5: passes stop on a repeated state. A label whose page
/// decides how much text precedes it (long text when it was on page 1 last
/// time, which pushes it to page 2, and the other way round) never settles:
/// the host stops when the `.aux` repeats one a pass already read, as the
/// from-scratch runs repeated by the same rule do, and both end equal.
#[test]
fn oscillating_labels_stop_on_a_repeated_state() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("oscillation");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\makeatletter\n\
             \\def\\secondof#1#2#3\\relax{#2}\n\
             \\newcommand\\pageof[1]{\\expandafter\\ifx\\csname r@#1\\endcsname\\relax 0\\else\
             \\expandafter\\expandafter\\expandafter\\secondof\\csname r@#1\\endcsname\\relax\\fi}\n\
             \\makeatother\n\\begin{document}\n",
        );
        for i in 0..16 {
            s.push_str(&para(i, if i == 2 { word } else { "lorem" }));
        }
        s.push_str("\\ifnum\\pageof{x}>1 Short.\\else ");
        for i in 0..30 {
            s.push_str(&format!(
                "Filler sentence {i} that takes up room on the page. "
            ));
        }
        s.push_str("\\fi\n\n\\label{x}The label.\n\n");
        for i in 16..21 {
            s.push_str(&para(i, "lorem"));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    let mut stopped = false;
    for w in ["alpha", "alpha", "alphb", "alpha"] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(w))], w);
        stopped |= r.contains("\"oscillation\":true");
    }
    assert!(stopped, "no compile stopped on a repeated state");
}

/// Lane P4-MULTIPASS, soundness cases 2030 and 2031: two `.aux` changes
/// L5's proof (`readset::aux_delta`, then `same_words` with the old
/// meanings put back) used to reject, re-reading the `.aux` from the `.aux`
/// point instead (the whole document again; seen on biblatex documents):
///
/// * 2030: an entry `\let` to a macro whose body other control sequences
///   share (an etoolbox toggle is `\@firstoftwo`/`\@secondoftwo`): putting
///   the old meaning back built a copy of the body, so the shared list's
///   reference count was one less than the old run's.
/// * 2031: a re-read `.aux` that nests groups deeper than the old one: the
///   high-water mark `max_save_stack` differs, a statistic only the log's
///   capacity block prints (DESIGN.md §1.1).
///
/// Each edit (on the last page, which alone reads the entry) must restart
/// the `.aux` pass at the entry's first read, and every compile equals
/// from-scratch runs.
#[test]
fn l5_shared_bodies_and_deeper_aux_reads_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("l5-2030-2031");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |which: &str, depth: usize| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n\\makeatletter\n");
        for i in 0..40 {
            s.push_str(&para(i, "delta"));
        }
        s.push_str(
            "Toggle: \\@ifundefined{flagA}{unset}{\\flagA{first}{second}}; \
             depth \\@ifundefined{depthmark}{unset}{\\depthmark}.\n\n",
        );
        s.push_str(&format!(
            "\\immediate\\write\\@auxout{{\\string\\global\\string\\let\\string\\flagA\\string\\{which}}}\n"
        ));
        let open = "{".repeat(depth);
        let close = "}".repeat(depth);
        s.push_str(&format!(
            "\\immediate\\write\\@auxout{{\\unexpanded{{{open}\\gdef\\depthmark{{{depth}}}{close}}}}}\n"
        ));
        s.push_str("\\makeatother\n\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("@firstoftwo", 5))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let cases = [
        (
            "2030: a toggle let to another shared body",
            "@secondoftwo",
            5,
        ),
        ("2030: the toggle back", "@firstoftwo", 5),
        ("2031: an .aux read nesting deeper", "@firstoftwo", 6),
        ("2031: and less deep again", "@firstoftwo", 5),
    ];
    for (what, which, depth) in cases {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(which, depth))], what);
        let l5 = r.split("\"l5\":").nth(1).unwrap_or("");
        assert!(
            l5.contains("restart at page") && !l5.contains("re-read from the .aux point"),
            "{what}: the .aux pass did not restart at the entry's first read: {l5}"
        );
    }
}

/// changes/readset.ch: `\ifcsname` with an empty or a one-character name
/// (`\csname\endcsname` is `null_cs`, `\Q` is `single_base+"Q"`) calls no
/// `id_lookup`, and the meaning it tests is read by no `get_next` either; it
/// is a read all the same. The first page tests both; an edit on the last
/// page makes the `.aux` define them (and then not), so the `.aux` pass
/// must restart before the first page, and every compile equals
/// from-scratch runs.
#[test]
fn l5_ifcsname_of_a_short_name_is_a_read() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("l5-ifcsname-short");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |q: bool, empty: bool| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        s.push_str(
            "Short names: \\ifcsname Q\\endcsname Q defined\\else Q undefined\\fi, \
             \\ifcsname\\endcsname empty defined\\else empty undefined\\fi.\n\n",
        );
        for i in 0..40 {
            s.push_str(&para(i, "epsilon"));
        }
        s.push_str("\\makeatletter\n");
        if q {
            s.push_str("\\immediate\\write\\@auxout{\\string\\gdef\\string\\Q{q}}\n");
        }
        if empty {
            s.push_str(
                "\\immediate\\write\\@auxout{\\string\\expandafter\\string\\gdef\
                 \\string\\csname\\string\\endcsname{e}}\n",
            );
        }
        s.push_str("\\makeatother\n\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc(false, false))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let cases = [
        ("the .aux defines \\Q", true, false),
        ("and no longer", false, false),
        ("the .aux defines \\csname\\endcsname", false, true),
        ("both", true, true),
        ("neither", false, false),
    ];
    for (what, q, empty) in cases {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(q, empty))], what);
    }
}

/// changes/readset.ch (#2436): in a formula, a character of math code
/// `"8000` stands for its active character, whose meaning tex.web §1152
/// reads with `eq_type` and `equiv` directly, from `set_math_char` (the `Q`
/// of `aQb`) and from `scan_math` (the superscript `R` of `c^R`): no
/// `get_next` delivers it, and it is a read all the same. Here the `.aux`
/// defines the active `Q` and `R`, a formula on the first page is the only
/// reader of each before `\end{document}` reads the `.aux` again, and an
/// edit on the last page changes the definition the `.aux` holds: the `.aux`
/// pass must restart before the formula (it restarted after both pages were
/// shipped, in `\end{document}`, and kept the formula's page), and every
/// compile equals scratch runs.
#[test]
fn l5_an_active_math_character_is_a_read() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("l5-math-active");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |q: &str, r: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\mathcode`\\Q=\"8000 \\mathcode`\\R=\"8000\n\
             {\\catcode`\\Q=13 \\gdef Q{x}\\catcode`\\R=13 \\gdef R{y}}\n\\begin{document}\n",
        );
        for i in 0..40 {
            s.push_str(&para(i, "omicron"));
            if i == 9 {
                s.push_str("A formula $aQb$ and more text.\n\n");
            }
            if i == 14 {
                s.push_str("Another formula $c^R$ and more text.\n\n");
            }
        }
        // (`\begingroup`, `\catcode`, `\gdef` and `\endgroup` are written
        // as they are: the `.aux` line makes `Q` and `R` active for its
        // `\gdef`s)
        s.push_str(&format!(
            "\\makeatletter\n\\immediate\\write\\@auxout{{\\begingroup\
             \\catcode`\\string\\Q=13 \\catcode`\\string\\R=13 \
             \\gdef Q{{{q}}}\\gdef R{{{r}}}\\endgroup}}\n\\makeatother\n"
        ));
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("x", "y"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let cases = [
        ("set_math_char's character gets more letters", "xyzw", "y"),
        ("scan_math's character gets more letters", "xyzw", "yyy"),
        ("both get their first meanings again", "x", "y"),
    ];
    for (what, q, r) in cases {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(q, r))], what);
        // (the pass that finds the changed `.aux` patches the entry in and
        // restarts where it was first read: without this the test would
        // pass on a host that re-reads everything from the `.aux` point)
        let l5 = r.split("\"l5\":").nth(1).unwrap_or("");
        let l5 = l5.split("\"]").next().unwrap_or("");
        assert!(
            l5.contains("restart at page") && !l5.contains("re-read from the .aux point"),
            "{what}: the .aux pass did not restart at the entry's first read: {l5}"
        );
        eprintln!("{what}: l5 {l5}");
    }
}

/// `long_state` is dead at a checkpoint (`incr::dead_word`): an `.aux` whose
/// last macro with parameters is `\long` in one pass and not in the other
/// leaves `long_state` different after the read (`call` against
/// `long_call`), and nothing else. The L5 patch is taken (it was refused:
/// "long_state: 0x72 -> 0x73" on the arXiv paper), the `.aux` pass restarts
/// at the entry's first read, and each compile equals scratch runs. A
/// paragraph that is `\par`-delimited in the long variant would read
/// `long_state` in the scan of the next call, after that call's own set.
#[test]
fn l5_a_long_macro_last_in_the_aux_equals_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("l5-long-state");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |which: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\makeatletter\n\
             \\def\\shortgobble#1{}\\long\\def\\longgobble#1{}\n\
             \\def\\shownote#1{[#1]}\\long\\def\\longnote#1{[#1]}\n\
             \\makeatother\n\\begin{document}\n",
        );
        for i in 0..40 {
            s.push_str(&para(i, "lambda"));
            if i % 10 == 9 {
                s.push_str("\\shownote{a} \\longnote{b\n\nc}\n\n");
            }
        }
        s.push_str(&format!(
            "\\makeatletter\n\\immediate\\write\\@auxout{{\\string\\{which}{{x}}}}\n\\makeatother\n"
        ));
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("shortgobble"))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for (what, which) in [
        ("the .aux's last call \\long", "longgobble"),
        ("and not \\long again", "shortgobble"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(which))], what);
        let l5 = r.split("\"l5\":").nth(1).unwrap_or("");
        assert!(
            !l5.contains("long_state"),
            "{what}: the L5 patch was refused on long_state: {l5}"
        );
    }
}

/// Convergence test (b) counts only reads before the old run's last page
/// checkpoint: from there `\end{document}` re-runs live and re-reads the
/// `.aux` the pages wrote. An edit on the first page changes an `.aux`
/// entry that only the first page shows; the `.aux` pass re-typesets that
/// page and converges on the next, where before every test failed with
/// "the old run reads the changed .aux later" and the pass ran to the end.
/// Each compile equals scratch runs, so does a toggle whose entry the last
/// page shows (read after the convergence point, before the end: no
/// convergence there).
#[test]
fn an_aux_pass_converges_before_end_document_rereads_the_aux() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("aux-pass-converges");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |first: &str, last: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\begin{document}\n\\makeatletter\n\
             First: \\@ifundefined{flagA}{unset}{\\flagA}.\n\n\
             \\makeatother\n",
        );
        s.push_str(&format!(
            "\\makeatletter\\immediate\\write\\@auxout{{\\string\\gdef\\string\\flagA{{{first}}}}}\\makeatother\n\n"
        ));
        for i in 0..150 {
            s.push_str(&para(i, "mu"));
        }
        s.push_str(&format!(
            "\\makeatletter\\immediate\\write\\@auxout{{\\string\\gdef\\string\\flagB{{{last}}}}}\n\
             Last: \\@ifundefined{{flagB}}{{unset}}{{\\flagB}}.\n\\makeatother\n\\end{{document}}\n"
        ));
        s
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("one", "x"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for (what, first) in [("the first page's entry", "two"), ("and back", "one")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(first, "x"))], what);
        assert!(
            r.contains("\"passes\":2"),
            "{what}: the .aux changed, a second pass: {r}"
        );
        assert!(
            !r.contains("the old run reads the changed ./doc.aux later"),
            "{what}: the .aux pass's tests failed on \\end{{document}}'s re-read: {r}"
        );
        assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
    }
    // an entry the last page shows: read after any convergence point
    for (what, last) in [("the last page's entry", "y"), ("and back", "x")] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("one", last))], what);
    }
}

/// Lane P4-MULTIPASS, soundness case 2032: case 2030's shared body when the
/// only other control sequences sharing it live in tex.ch's `hash_extra`
/// region above `eqtb_size` (#1285). A 22,000-name preamble flood fills the
/// 15,000-slot hash, so `\xC` and `\xD`, defined after it, are allocated up
/// there. The `.aux` entry `\let\flagA\xC` toggles to `\xD` and back: putting
/// the old meaning back must find `\xC` as the list's other holder
/// (`readset::View::shared_list`) and add a reference, not build a copy whose
/// reference count differs, so each edit restarts the `.aux` pass at the
/// entry's first read. The Muse lead's alias shapes (`\let\xB\@firstoftwo`,
/// `\let\xA\xB`) run after the flood too and must equal scratch runs.
#[test]
fn l5_shared_bodies_in_the_hash_extra_region_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("l5-2032");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |which: &str, alias: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\makeatletter\n\
             \\count@=0\n\
             \\loop\\expandafter\\def\\csname flood\\the\\count@\\endcsname{}%\n\
             \\advance\\count@ 1 \\ifnum\\count@<22000 \\repeat\n\
             \\def\\xC#1#2{#1}\\def\\xD#1#2{#2}\n\
             \\makeatother\n\\begin{document}\n\\makeatletter\n",
        );
        for i in 0..40 {
            s.push_str(&para(i, "kappa"));
        }
        s.push_str(
            "Toggle: \\@ifundefined{flagA}{unset}{\\flagA{first}{second}}; \
             alias \\@ifundefined{xA}{unset}{\\xA{one}{two}}.\n\n",
        );
        s.push_str(&format!(
            "\\immediate\\write\\@auxout{{\\string\\global\\string\\let\\string\\flagA\\string\\{which}}}\n"
        ));
        s.push_str(&format!(
            "\\immediate\\write\\@auxout{{\\string\\global\\string\\let\\string\\xB\\string\\{alias}}}\n\
             \\immediate\\write\\@auxout{{\\string\\global\\string\\let\\string\\xA\\string\\xB}}\n"
        ));
        s.push_str("\\makeatother\n\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("xC", "@firstoftwo"))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for (what, which) in [
        ("2032: a toggle let to a body shared in hash_extra", "xD"),
        ("2032: the toggle back", "xC"),
    ] {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc(which, "@firstoftwo"))],
            what,
        );
        let l5 = r.split("\"l5\":").nth(1).unwrap_or("");
        assert!(
            l5.contains("restart at page") && !l5.contains("re-read from the .aux point"),
            "{what}: the .aux pass did not restart at the entry's first read: {l5}"
        );
    }
    // the alias chain's target changes: compared with scratch runs only
    for (what, alias) in [
        ("2032: the alias chain to another body", "@secondoftwo"),
        ("2032: the alias chain back", "@firstoftwo"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("xC", alias))], what);
        let l5 = r.split("\"l5\":").nth(1).unwrap_or("");
        eprintln!(
            "{what}: {}",
            if l5.contains("re-read from the .aux point") {
                "fell back to the .aux point"
            } else if l5.contains("restart at page") {
                "restarted at the entry's first read"
            } else {
                "neither (see the report)"
            }
        );
    }
}

/// Preemption: a compile interrupted by a newer edit (in its first pass, or
/// in the `.aux` pass that follows a label move) is not finished; the next
/// compile, of the newer edit, equals from-scratch runs on the directory as
/// the last finished compile left it with the newer sources (DESIGN.md
/// §5.5: the previous run's `.aux` is fixed input), whether it keeps the
/// interrupted run's pages (the edit is behind it) or goes back to the run
/// that was being replaced (the edit is ahead of it).
#[test]
fn interleaved_edits_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("interleaved");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = refs_doc("", 8);
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let moved = refs_doc(&"Words that move the labels. ".repeat(30), 8);
    let late = base.replacen("Paragraph 40 with", "Paragraph 40 now with", 1);
    let early = base.replacen("Paragraph 3 with", "Paragraph 3 now with", 1);
    // (first edit, interrupt as "PASS PAGES", second edit)
    let cases: Vec<(&str, &str, &str, &str)> = vec![
        (
            "a label move, then its revert, in pass 1",
            &moved,
            "1 1",
            &base,
        ),
        (
            "a label move, then its revert, in the .aux pass",
            &moved,
            "2 1",
            &base,
        ),
        ("an early edit, then a later one", &early, "1 1", &late),
        ("a label move, then an early edit", &moved, "1 2", &early),
        ("a late edit, then an early one", &late, "1 1", &early),
    ];
    let mut interrupted = 0;
    for (what, first, at, second) in cases {
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        std::fs::write(dir.join("doc.tex"), first).unwrap();
        let r = h.cmd(&format!("compile-interrupt {at}"));
        if r.contains("\"preempted\":true") {
            interrupted += 1;
            std::fs::write(dir.join("doc.tex"), second).unwrap();
            std::fs::write(reference.join("doc.tex"), second).unwrap();
            let r2 = h.cmd("compile");
            check_against(&e, &dir, &reference, &r2, what);
        } else {
            std::fs::write(reference.join("doc.tex"), first).unwrap();
            check_against(&e, &dir, &reference, &r, what);
        }
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &base)],
            &format!("{what}: back"),
        );
    }
    assert!(
        interrupted >= 3,
        "only {interrupted} compiles were interrupted"
    );
}

/// Settle `dir` on `base`, write `first`, compile it interrupted at `at`
/// ("PASS PAGES"), which must preempt it, then write `second` and compile:
/// the result must equal from-scratch runs on the directory as the last
/// complete compile left it, with `second`.
fn interrupt_then(e: &Env, name: &str, base: &str, first: &str, at: &str, second: &str) {
    interrupt_then_env(e, name, base, first, at, second, &[])
}

/// A timed checkpoint between nearly every two input lines
/// (`FLASHTEX_TIMED_S`): what a slow machine (a debug build) takes inside
/// a short page, where a fast one takes none. A stopped run with
/// checkpoints after its restart and before the next edit is settled, one
/// without is abandoned (`Session::paused_vs_changes`): the two must give
/// the same compile.
const TIMED: &[(&str, &str)] = &[("FLASHTEX_TIMED_S", "0.000001")];

/// `interrupt_then`, the host started with `env`.
fn interrupt_then_env(
    e: &Env,
    name: &str,
    base: &str,
    first: &str,
    at: &str,
    second: &str,
    env: &[(&str, &str)],
) {
    interrupt_then_written(e, name, base, first, at, second, env, &[])
}

/// `interrupt_then_env`, with `written` (name, content) written by another
/// program between the stopped compile and the next, in the directory and
/// in the reference alike: after the next compile each must be as a
/// scratch run on the reference leaves it.
#[allow(clippy::too_many_arguments)]
fn interrupt_then_written(
    e: &Env,
    name: &str,
    base: &str,
    first: &str,
    at: &str,
    second: &str,
    env: &[(&str, &str)],
    written: &[(&str, &str)],
) {
    let dir = e.dir.join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start_env(e, &dir, env);
    for _ in 0..3 {
        let r = compile_and_check(e, &mut h, &dir, &[("doc.tex", base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    std::fs::write(dir.join("doc.tex"), first).unwrap();
    let r = h.cmd(&format!("compile-interrupt {at}"));
    assert!(r.contains("\"preempted\":true"), "not interrupted: {r}");
    for (f, c) in written {
        std::fs::write(dir.join(f), c).unwrap();
        std::fs::write(reference.join(f), c).unwrap();
    }
    std::fs::write(dir.join("doc.tex"), second).unwrap();
    std::fs::write(reference.join("doc.tex"), second).unwrap();
    let r2 = h.cmd("compile");
    check_against(e, &dir, &reference, &r2, name);
    for (f, _) in written {
        assert!(
            std::fs::read(dir.join(f)).ok() == std::fs::read(reference.join(f)).ok(),
            "{name}: {f} differs from a scratch run's\n{r2}"
        );
    }
}

/// A page typed on again while its run typesets the pages after it: that run
/// goes back to its own checkpoint before the change and goes on from there,
/// and converges with the complete run it was replacing (`Session::go_back`).
/// It was kept instead, and the complete run given up: every page after the
/// kept one's last was typeset again, here and at the next jump. Then the
/// same where the run is stopped a second time after it went back, where the
/// change is before the page it started from, where its lines move, where it
/// wrote a file after the change, and where other changes are typed at both
/// ends. Each compile's files are a from-scratch run's.
#[test]
fn a_stopped_run_goes_back_and_keeps_the_run_behind_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    const PAGES: usize = 40;
    // (the word typed on page 10 shows on every page up to 15, so that no
    // run converges before page 16)
    let doc = |typed: &[(usize, &str)]| {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n\\gdef\\mk{}\n");
        for n in 1..=PAGES {
            let of = |p: usize| typed.iter().filter(move |t| t.0 == p).map(|t| t.1);
            let typed: String = of(n).collect();
            let reset = if n == 16 { "\\gdef\\mk{}\n" } else { "" };
            s += &format!(
                "{reset}\\section{{Page {n}}}\\label{{p{n}}}\n\
                 The first paragraph of page {n}, with a few words\\mk.\n\n\
                 What page {n} says{typed} is on a line of its own.\n\n\
                 The last paragraph refers to page \\pageref{{p{n}}}.\n\\newpage\n"
            );
        }
        s + "\\end{document}\n"
    };
    let word = |w: &str| format!("\\gdef\\mk{{ {w}}}");
    let file = "\\immediate\\openout15=doc.x\\immediate\\write15{w}\\immediate\\closeout15 ";
    // (what is typed first, then the changes on top of it, each but the last
    // stopped when its run has shipped so many pages; whether the last one's
    // run is to keep the pages after page 16)
    let (w1, w2, w3) = (word("one"), word("two"), word("three"));
    let cases: [(&str, &str, &[(usize, &str, usize)], bool); 6] = [
        ("once", &w1, &[(12, "x", 0)], true),
        (
            "twice",
            &w2,
            &[(12, "x", 5), (13, "y", 5), (12, "z", 0)],
            true,
        ),
        (
            "before the restart",
            &w3,
            &[(12, "x", 5), (8, "y", 0)],
            false,
        ),
        ("lines", &w1, &[(12, "\n\nA new line.\n\nAnd one", 0)], true),
        ("a file", &w2, &[(13, file, 5), (12, "x", 0)], false),
        (
            "far apart",
            &w3,
            &[(12, "x", 5), (30, "y", 4), (9, "z", 0)],
            false,
        ),
    ];
    for (i, (what, first, then, keeps)) in cases.into_iter().enumerate() {
        for timed in [false, true] {
            let what = format!("{what}, timed {timed}");
            let dir = e.dir.join(format!("goes-back-{i}-{timed}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut env = vec![("FLASHTEX_PROVISIONAL", "1")];
            env.extend(TIMED.iter().filter(|_| timed));
            let mut h = Host::start_env(&e, &dir, &env);
            for _ in 0..3 {
                let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(&[]))], &what);
                if r.contains("\"mode\":\"unchanged\"") {
                    break;
                }
            }
            let reference = dir.with_extension("ref");
            copy_dir(&dir, &reference);
            let mut typed = vec![(10, first)];
            std::fs::write(dir.join("doc.tex"), doc(&typed)).unwrap();
            let r = h.cmd("compile-interrupt 1 5");
            assert!(r.contains("\"preempted\":true"), "{what}: not stopped: {r}");
            for &(page, text, pages) in then {
                typed.push((page, text));
                std::fs::write(dir.join("doc.tex"), doc(&typed)).unwrap();
                if pages > 0 {
                    let r = h.cmd(&format!("compile-interrupt 1 {pages}"));
                    assert!(r.contains("\"preempted\":true"), "{what}: not stopped: {r}");
                }
            }
            std::fs::write(reference.join("doc.tex"), doc(&typed)).unwrap();
            let r = h.cmd("compile");
            check_against(&e, &dir, &reference, &r, &what);
            if keeps {
                let n = typeset_pages(&r);
                assert!(n <= 10, "{what}: {n} pages typeset again: {r}");
                let back = field(&r, "restart_pages").parse::<usize>().unwrap();
                assert!((10..=13).contains(&back), "{what}: from page {back}: {r}");
            }
            // (and it is the document: the next key converges beside its page)
            typed.push((20, "end"));
            std::fs::write(dir.join("doc.tex"), doc(&typed)).unwrap();
            copy_dir(&dir, &reference);
            let r = h.cmd("compile");
            check_against(&e, &dir, &reference, &r, &format!("{what}, the next key"));
            let n = typeset_pages(&r);
            assert!(n <= 8, "{what}: the next key typeset {n} pages: {r}");
        }
    }
}

/// A beamer deck of 8 frames; frame 2 defines `\later`, which every later
/// frame uses, from `words[2]`, and frame i says `words[i]`. A frame at
/// `\AtEndDocument` ships after beamer opened its `.nav`, `.toc` and `.snm`
/// there (`beamerbasemisc.sty`): a stop point after those opens.
fn nav_deck(words: &[(usize, &str)]) -> String {
    let w = |i: usize| {
        words
            .iter()
            .rev()
            .find(|(k, _)| *k == i)
            .map_or("plain", |(_, w)| *w)
    };
    let mut s = String::from(
        "\\documentclass{beamer}\n\\def\\later{x}\n\
         \\AtEndDocument{\\begin{frame}{End}The end.\\end{frame}}\n\
         \\begin{document}\n\\begin{frame}{Outline}\\tableofcontents\\end{frame}\n",
    );
    for i in 1..=8 {
        if i % 3 == 1 {
            s += &format!("\\section{{Part {i}}}\n");
        }
        let text = if i == 2 {
            format!("\\gdef\\later{{{}}}", w(2))
        } else {
            format!("\\later\\ {}", w(i))
        };
        s += &format!(
            "\\begin{{frame}}{{Frame {i}}}\nSome {text} words on frame {i}, \
             enough to fill a line or two of the slide.\n\\end{{frame}}\n"
        );
    }
    s + "\\end{document}\n"
}

/// The first `[incr] fixed inputs [...]` list in `log` from byte `from`.
fn fixed_inputs_since(log: &Path, from: usize) -> String {
    let said = std::fs::read_to_string(log).unwrap();
    said[from..]
        .lines()
        .find_map(|l| l.strip_prefix("[incr] fixed inputs "))
        .and_then(|l| l.split(']').next())
        .unwrap_or("none")
        .to_string()
}

/// Lane recover (beamer typing@50ms, speed's beamer-metropolis rounds): a
/// stopped run left beamer's `.nav` and `.toc` half rewritten (it stopped
/// after `\AtEndDocument` reopened them), so the next pass takes them as
/// the run read them (`fixed_inputs`). That pass restarts after the reads
/// and stops before the reopening; settled, its journal -- cut back at its
/// restart point (`truncate_journal`), before the outputs were opened --
/// listed no output of them, so `own_outputs` dropped them from the fixed
/// inputs: the next compile compared the `.nav` on disk with the read, took
/// a difference for an edit and restarted before the read, at the
/// document's start (here the `.nav` is put back in between). Under
/// load each later key did the same, took more than 50 ms, and was
/// cancelled before it painted: the preview froze for the rest of the
/// burst. A settled run keeps the fixed inputs it took (`Obs::fixed_carry`),
/// and the compile still equals from-scratch runs.
#[test]
fn a_settled_run_keeps_the_fixed_inputs_it_took() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("fixed-carry");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.with_extension("stderr");
    let err = std::fs::File::create(&log).unwrap();
    let mut h = Host::start_full(
        &e,
        &dir,
        &[],
        &[("FLASHTEX_INCR_DEBUG", "1")],
        Stdio::from(err),
    );
    let base = nav_deck(&[]);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    let len = |p: &Path| std::fs::metadata(p).unwrap().len() as usize;
    // 1. Frame 2 changes every later frame: the run goes to the end, and
    // stops after the frame `\AtEndDocument` ships, the `.nav` reopened.
    std::fs::write(dir.join("doc.tex"), nav_deck(&[(2, "one")])).unwrap();
    let r = h.cmd("compile-interrupt 1 8");
    assert!(r.contains("\"preempted\":true"), "1: not interrupted: {r}");
    // 2. An edit in frame 5, which that run read: it is settled, and the
    // next pass, from frame 5, takes the `.nav` as fixed input; it stops
    // two pages on.
    std::fs::write(dir.join("doc.tex"), nav_deck(&[(2, "one"), (5, "two")])).unwrap();
    let at = len(&log);
    let r = h.cmd("compile-interrupt 1 2");
    assert!(r.contains("\"preempted\":true"), "2: not interrupted: {r}");
    let fixed = fixed_inputs_since(&log, at);
    assert!(
        fixed.contains("doc.nav"),
        "2: the .nav is not fixed: {fixed}"
    );
    // 3. An edit in frame 6, which that pass read: it is settled too, and
    // the `.nav` is still the stopped run's.
    let last = nav_deck(&[(2, "one"), (5, "two"), (6, "three")]);
    std::fs::write(dir.join("doc.tex"), &last).unwrap();
    std::fs::write(reference.join("doc.tex"), &last).unwrap();
    let at = len(&log);
    let r = h.cmd("compile");
    let fixed = fixed_inputs_since(&log, at);
    assert!(
        fixed.contains("doc.nav") && fixed.contains("doc.toc"),
        "3: the settled pass dropped the .nav or .toc it took as fixed: {fixed}"
    );
    check_against(&e, &dir, &reference, &r, "after two settled stops");
    compile_and_check(&e, &mut h, &dir, &[], "settle again");
}

/// P4-SOUNDNESS-D (sweep D, refs-30 `9:revert-after-interrupt`): a removed
/// label, interrupted in the `.aux` pass, then reverted. The interrupted
/// pass is abandoned; the revert's pass reads the `.aux` as the complete
/// run read it (a fixed input) and converges with that run, whose later
/// `.aux` bytes the convergence jump appends. Those bytes were taken from
/// the disk after the fixed input had been written there, so the `.aux`
/// got the read content's bytes at the old run's offsets: a broken `.aux`
/// and a false convergence. The fixed input is now written after the
/// restore has kept the old run's output.
#[test]
fn a_reverted_label_removal_interrupted_in_the_aux_pass() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let base = refs_doc("", 8);
    let unlabel = base.replacen("\\label{sec:2}", "", 1);
    interrupt_then(&e, "unlabel-revert", &base, &unlabel, "2 1", &base);
}

/// P4-SOUNDNESS-D (sweep D, min-float-table `11:second-after-interrupt`):
/// a new label, interrupted in the `.aux` pass after the first page, which
/// opened (truncated) the PDF; the next edit breaks `\end{document}`, so its
/// run ends on a fatal error before it ships a page and never opens the PDF.
/// The interrupted run's pages are kept (`settle_paused`), and its partial
/// PDF stayed on disk where a scratch run leaves the last complete run's.
/// The settled run's truncated files are now put back as that run left
/// them when a restart is before their truncation.
///
/// The first page reads the label (`\ref`), so the `.aux` pass re-typesets
/// it and ships it again, truncating the PDF. Without that read, L5 takes
/// the `.aux` patch (since `long_state` is dead, `incr::dead_word`) and
/// restarts the pass at `\end{document}`'s re-read, after the only page:
/// the pass ships nothing and has no page to be interrupted after.
#[test]
fn a_fatal_edit_after_an_interrupted_aux_pass_keeps_the_pdf() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let base =
        "\\documentclass{article}\n\\begin{document}\n\nBody text before, see~\\ref{lab:new}.\n\n\
                Body text after the float, up by the height of the table.\n\\end{document}\n";
    let label = base.replacen("the height", "the height\\label{lab:new}", 1);
    let fatal = label.replacen("\\end{document}", "\\jend{document}", 1);
    interrupt_then(&e, "fatal-after-interrupt", base, &label, "2 1", &fatal);
    // With timed checkpoints in the `.aux` pass (a debug build had them on
    // every machine: the test failed there, and passed in release), the
    // stopped pass has a checkpoint after its restart and before the edit,
    // and was settled: the next compile restarted from that checkpoint,
    // with `\r@lab:new` read from the `.aux` the first pass had written,
    // and the log lacked the undefined reference a scratch run on the
    // directory as the last complete compile left it reports. A pass
    // that would end a compile on files a stopped compile's later pass
    // read is followed by one that reads them as the last complete
    // compile left them (`Session::base_redo`).
    interrupt_then_env(
        &e,
        "fatal-after-interrupt-timed",
        base,
        &label,
        "2 1",
        &fatal,
        TIMED,
    );
}

/// A document whose labels and contents take three passes to settle: a
/// `\pageref` at the start to a label pushed down by the contents.
fn three_pass_doc(sections: usize, fatal: bool) -> String {
    let mut s = String::from(
        "\\documentclass{article}\n\\begin{document}\nSee page~\\pageref{x}.\n\\tableofcontents\n",
    );
    for i in 0..sections {
        s += &format!("\\section{{Section {i}}}\nText of section {i}, with a few words in it.\n\n");
    }
    s += "Here\\label{x} is the label.\n\n";
    for i in 0..40 {
        s += &format!("\\section{{Later {i}}}\nMore text in later section {i}.\n\n");
    }
    s + if fatal {
        "\\jend{document}\n"
    } else {
        "\\end{document}\n"
    }
}

/// The same hole in a third pass, whatever the checkpoints: forty new
/// sections, a compile stopped in its third pass (which reads the `.toc`
/// and `.aux` its second pass wrote), then an edit that ends in a fatal
/// error. Abandoned, the third pass gave back the second, whose
/// restart read the `.aux` and `.toc` the first pass had written as fixed
/// inputs: the next compile typeset three pages of contents where a
/// scratch run on the directory as the last complete compile left it
/// typesets one. The fatal pass is followed by one that reads the files
/// the passes rewrite as the stopped compile's first pass read them, from
/// before their reads (`Session::base_redo`).
#[test]
fn a_fatal_edit_after_an_interrupted_third_pass() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let (base, first, fatal) = (
        three_pass_doc(5, false),
        three_pass_doc(45, false),
        three_pass_doc(45, true),
    );
    for (name, env) in [("third-pass", UNTIMED), ("third-pass-timed", TIMED)] {
        interrupt_then_env(&e, name, &base, &first, "3 1", &fatal, env);
    }
}

/// A `.toc` the stopped compile made: `\tableofcontents` added, the
/// compile stopped in its second pass (which read the `.toc` the first
/// made), then an edit before `\tableofcontents` that ends in a fatal
/// error. The run brought back is the first pass, which found no `.toc`,
/// and its restart, before that lookup, found the unfinished compile's
/// `.toc`: the next compile typeset the contents a scratch run on the
/// directory as the last complete compile left it does not have. That
/// `.toc` is removed for such a restart (`Session::created_before`).
#[test]
fn a_toc_an_interrupted_compile_made_is_not_read_before_its_lookup() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |toc: bool, intro: &str, end: &str| {
        let mut s = format!("\\documentclass{{article}}\n\\begin{{document}}\n{intro}\n\n");
        if toc {
            s += "\\tableofcontents\n";
        }
        for i in 0..60 {
            s += &format!(
                "\\section{{Section {i}}}\nText of section {i}, with a few words in it.\n\n"
            );
        }
        s + end + "{document}\n"
    };
    let base = doc(false, "Intro.", "\\end");
    let first = doc(true, "Intro.", "\\end");
    let fatal = doc(true, "Intro now.", "\\jend");
    for (name, env) in [("toc-made", UNTIMED), ("toc-made-timed", TIMED)] {
        interrupt_then_env(&e, name, &base, &first, "2 1", &fatal, env);
    }
}

/// A `.toc` another program writes while a compile is stopped: the stopped
/// compile (an edit before `\tableofcontents`) had opened the `.toc` for
/// output again, then the user (or a script) writes one by hand, and the
/// next compile ends in a fatal error. A scratch run on the directory reads
/// that `.toc` as it is (its `\typeout` is in the log). Abandoning the
/// stopped compile put the last complete run's `.toc` back over it: the
/// hand-written file was lost and the next compile read the old one. The
/// engine never writes over an output file that is not what it last wrote
/// there (`system::written_by_other`).
#[test]
fn a_toc_written_by_hand_after_a_stopped_compile_is_read_as_it_is() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |intro: &str, end: &str| {
        let mut s = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n{intro}\n\n\\tableofcontents\n"
        );
        for i in 0..60 {
            s += &format!(
                "\\section{{Section {i}}}\nText of section {i}, with a few words in it.\n\n"
            );
        }
        s + end + "{document}\n"
    };
    let base = doc("Intro.", "\\end");
    let first = doc("Intro first.", "\\end");
    let fatal = doc("Intro now.", "\\jend");
    let toc = "\\typeout{A TOC WRITTEN BY HAND}\n\\contentsline {section}{\\numberline {1}By hand}{7}{}%\n";
    // Stopped on the contents' first page, before the stopped compile's
    // `\openout` of the `.toc` (its tail is the last complete run's whole
    // `.toc`, put back over the hand-written one), and on the page after
    // the contents, after it (the stopped compile had emptied it).
    for (name, at, env) in [
        ("toc-by-hand", "1 1", UNTIMED),
        ("toc-by-hand-timed", "1 1", TIMED),
        ("toc-by-hand-opened", "1 3", UNTIMED),
        ("toc-by-hand-opened-timed", "1 3", TIMED),
    ] {
        interrupt_then_written(
            &e,
            name,
            &base,
            &first,
            at,
            &fatal,
            env,
            &[("doc.toc", toc)],
        );
    }
}

/// A file the engine writes and one of the document's own commands then
/// writes again (`t.ind`: an `\openout`, then `\write18{makeindex -o t.ind}`)
/// is the run's, not another program's: a compile stopped in its second
/// pass, which read the `t.ind` its first pass made, then a fatal edit
/// before the read. The next compile reads the `t.ind` the last complete
/// compile left, as a scratch run on that directory does (its entry's
/// `\typeout` is in the log; `system::note_changed_by_command`).
#[test]
fn a_file_the_documents_command_wrote_is_not_another_programs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |intro: &str, word: &str, end: &str| {
        let mut s = format!(
            "\\documentclass{{article}}\n\\newwrite\\ix\n\\begin{{document}}\n{intro}\n\n\
             \\IfFileExists{{t.ind}}{{\\input{{t.ind}}}}{{}}\n"
        );
        for i in 0..60 {
            s += &format!(
                "\\section*{{Section {i}}}\nText of section {i}, with a few words in it.\n\n"
            );
        }
        s += &format!(
            "\\immediate\\openout\\ix=t.ind \\immediate\\write\\ix{{Not yet.}}\\immediate\\closeout\\ix\n\
             \\immediate\\openout\\ix=t.idx \\immediate\\write\\ix{{\\string\\indexentry{{{word}\\string\\typeout{{INDEX {word}}}}}{{1}}}}\\immediate\\closeout\\ix\n\
             \\immediate\\write18{{makeindex -q -o t.ind t.idx}}\n"
        );
        s + end + "{document}\n"
    };
    let base = doc("Intro.", "apple", "\\end");
    let first = doc("Intro.", "blackberries and more", "\\end");
    let fatal = doc("Intro now.", "blackberries and more", "\\jend");
    for (name, env) in [("command-wrote", UNTIMED), ("command-wrote-timed", TIMED)] {
        interrupt_then_env(&e, name, &base, &first, "2 1", &fatal, env);
    }
}

/// The same between two complete compiles: the `.toc` written by hand after
/// a compile that converged, then an edit before `\tableofcontents` that
/// ends in a fatal error. With provisional passes (DESIGN.md §5.4: the first
/// pass takes the last run's own outputs as that run read them) the `.toc`
/// was a fixed input, put back as the last run read it for the restart
/// before its read; one another program wrote is an input as it is.
#[test]
fn a_toc_written_by_hand_between_compiles_is_read_as_it_is() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |intro: &str, end: &str| {
        let mut s = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n{intro}\n\n\\tableofcontents\n"
        );
        for i in 0..60 {
            s += &format!(
                "\\section{{Section {i}}}\nText of section {i}, with a few words in it.\n\n"
            );
        }
        s + end + "{document}\n"
    };
    let (base, fatal) = (doc("Intro.", "\\end"), doc("Intro now.", "\\jend"));
    let toc = "\\typeout{A TOC WRITTEN BY HAND}\n\\contentsline {section}{\\numberline {1}By hand}{7}{}%\n";
    for (name, env) in [
        ("toc-by-hand-between", &[][..]),
        (
            "toc-by-hand-between-provisional",
            &[("FLASHTEX_PROVISIONAL", "1")][..],
        ),
    ] {
        let dir = e.dir.join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, env);
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        for d in [&dir, &reference] {
            std::fs::write(d.join("doc.toc"), toc).unwrap();
            std::fs::write(d.join("doc.tex"), &fatal).unwrap();
        }
        let r = h.cmd("compile");
        check_against(&e, &dir, &reference, &r, name);
        assert!(
            std::fs::read(dir.join("doc.toc")).ok()
                == std::fs::read(reference.join("doc.toc")).ok(),
            "{name}: doc.toc differs from a scratch run's\n{r}"
        );
    }
}

/// Output files another program removed or changed between two compiles
/// (lane incr-audit): `notes.txt`, which page 2 writes and closes and no
/// run reads, and the PDF and the log. A run from scratch writes each
/// again. An edit on a later page restored a checkpoint after the
/// `\closeout`, so no part of the run wrote `notes.txt` again; with no
/// edit the compile was "unchanged" and left all three as the other
/// program had.
#[test]
fn an_output_removed_or_changed_between_compiles_is_written_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\newwrite\\nw\n\\begin{document}\n");
        for i in 0..40 {
            if i == 8 {
                s.push_str(
                    "\\immediate\\openout\\nw=notes.txt \\immediate\\write\\nw{notes of page \
                     \\thepage}\\immediate\\closeout\\nw\n",
                );
            }
            s.push_str(&para(i, if i == 30 { word } else { "lorem" }));
        }
        s + "\\end{document}\n"
    };
    let dir = e.dir.join("output-removed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let steps: [(&str, Option<&str>, &str); 5] = [
        ("notes.txt", None, "beta"),
        ("notes.txt", Some("changed by hand\n"), "alpha"),
        ("notes.txt", None, "alpha"),
        ("doc.pdf", None, "alpha"),
        ("doc.log", None, "alpha"),
    ];
    for (file, now, word) in steps {
        let what = format!("{file} {now:?}, then {word}");
        match now {
            Some(t) => std::fs::write(dir.join(file), t).unwrap(),
            None => std::fs::remove_file(dir.join(file)).unwrap(),
        }
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], &what);
        let reference = dir.with_extension("ref");
        assert!(
            std::fs::read(dir.join("notes.txt")).ok()
                == std::fs::read(reference.join("notes.txt")).ok(),
            "{what}: notes.txt differs from a scratch run's\n{r}"
        );
    }
}

/// genvol.py's vol-closed, shorter: three blocks, each writes a file with
/// `\immediate\write`, closes it, ships a page or two and `\input`s it.
fn vol_closed_doc() -> String {
    let mut s = String::from("\\documentclass{article}\n\\newwrite\\tmp\n\\begin{document}\n\n");
    for k in 0..3 {
        s.push_str(&format!(
            "\\immediate\\openout\\tmp=\\jobname-tmp.tex\n\
             \\immediate\\write\\tmp{{Instance {k} says {}.}}\n\\immediate\\closeout\\tmp\n\n",
            "x".repeat(k + 1)
        ));
        for i in 0..25 {
            s.push_str(&para(k * 25 + i, "delta"));
        }
        s.push_str("\\input{\\jobname-tmp.tex}\n\n");
    }
    s.push_str("\\end{document}\n");
    s
}

/// Issue #1550 (soundness sweep D, vol-closed `3:second-after-interrupt`):
/// an edit breaks a `\closeout` (`\closeouet`), so the file is still open
/// for output when it is `\input` pages later. pdfTeX's `\write` line is
/// still in the stream's buffer then, and the `\input` reads an empty file;
/// a checkpoint between them had flushed the buffer, and the run read the
/// line. Such a read now redoes the run from the format, with that file
/// never flushed by a checkpoint (`system::no_flush`). Also on the
/// document's first compile, and back.
#[test]
fn a_file_read_while_open_for_output_is_read_as_from_scratch() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let base = vol_closed_doc();
    let lost =
        base.replacen("\\closeout", "\\closeouet", 2)
            .replacen("\\closeouet", "\\closeout", 1);
    assert_ne!(base, lost);
    let dir = e.dir.join("read-while-open");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
    }
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &lost)], "closeout lost");
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &lost)],
        "closeout lost, again",
    );
    let edited = lost.replacen("Paragraph 40 with", "Paragraph 40 now with", 1);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &edited)],
        "an edit after it",
    );
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "back");
    drop(h);
    // the first compile, from the format
    let dir = e.dir.join("read-while-open-first");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &lost)], "first compile");
}

/// Issue #1557: pdfTeX's stdio writes a `\write` stream out a buffer
/// (`st_blksize`, 4096 bytes on APFS and ext4) at a time, so a file of
/// about 6 KB `\input` while still open for output reads its first 4096
/// bytes (41 lines and a part), not nothing. With the `\closeout` lost,
/// the incremental runs read what a run from scratch reads, flushed by the
/// stream or not, with checkpoints between the writes and the read.
#[test]
fn a_file_read_while_open_for_output_past_the_stdio_buffer() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // each block writes 60 lines of 100 bytes after its first line
    let lines: String = (0..60)
        .map(|i| {
            format!(
                "\\immediate\\write\\tmp{{Line {i:02} of the block, {}.}}\n",
                "y".repeat(76)
            )
        })
        .collect();
    let base = vol_closed_doc().replace(
        "\\immediate\\closeout\\tmp",
        &format!("{lines}\\immediate\\closeout\\tmp"),
    );
    let lost =
        base.replacen("\\closeout", "\\closeouet", 2)
            .replacen("\\closeouet", "\\closeout", 1);
    assert_ne!(base, lost);
    let dir = e.dir.join("read-while-open-big");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    for _ in 0..2 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
    }
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &lost)], "closeout lost");
    let edited = lost.replacen("Paragraph 40 with", "Paragraph 40 now with", 1);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &edited)],
        "an edit after it",
    );
    let edited = edited.replacen("Line 59 of", "Line 59 now of", 1);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &edited)],
        "an edit to the writes",
    );
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "back");
}

/// Issue #1550 as sweep D found it: the broken `\closeout` arrives while
/// the compile of an earlier edit is stopped.
#[test]
fn a_file_read_while_open_for_output_after_an_interrupt() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let base = vol_closed_doc();
    let first = base.replacen(
        "\\immediate\\closeout\\tmp\n\n",
        "\\immediate\\closeout\\tmp\n\n\\section{Inserted}\n\n",
        2,
    );
    let first = first.replacen(
        "\\immediate\\closeout\\tmp\n\n\\section{Inserted}\n\n",
        "\\immediate\\closeout\\tmp\n\n",
        1,
    );
    let second =
        first
            .replacen("\\closeout", "\\closeouet", 2)
            .replacen("\\closeouet", "\\closeout", 1);
    assert!(first != base && second != first);
    interrupt_then(
        &e,
        "read-while-open-interrupt",
        &base,
        &first,
        "1 2",
        &second,
    );
}

/// P4-COLD-PREEMPT (Commander ruling, DESIGN.md §5.1/§5.3): a run from the
/// format -- a document's first compile, or one after a preamble edit --
/// stops for newer work once it has taken S₀, and keeps S₀ and the
/// checkpoints it took: the next compile restarts from them, not from the
/// format, and equals scratch runs on the directory as the last complete
/// compile left it (the stopped run's `.aux`, `.toc` and PDF are its own
/// partial output, not an input). A newer preamble edit starts from the
/// format again, as cleanly.
#[test]
fn a_cold_run_stopped_past_s0_is_kept() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let base = refs_doc("", 8);
    // (hyperref opens the PDF at `\begin{document}`, before S₀; without it
    // the first page does, after S₀)
    let plain = base.replacen("\\usepackage{hyperref}\n", "", 1);
    let mark = |s: &str| {
        s.replacen(
            "\\begin{document}",
            "% a preamble edit\n\\begin{document}",
            1,
        )
    };
    type Edit = fn(&str) -> String;
    // (the document, the edit behind the stopped run, the mode its compile
    // starts in)
    let cases: [(&str, &str, Edit, &str); 7] = [
        (
            "an edit before the stop",
            &base,
            |s| s.replacen("Paragraph 3 with", "Paragraph 3 now with", 1),
            "incremental",
        ),
        (
            "an edit after the stop",
            &base,
            |s| s.replacen("Paragraph 40 with", "Paragraph 40 now with", 1),
            "incremental",
        ),
        (
            "a new label",
            &base,
            |s| s.replacen("Paragraph 4 with", "Paragraph 4\\label{lab:new} with", 1),
            "incremental",
        ),
        (
            "a fatal edit",
            &base,
            |s| s.replacen("\\end{document}", "\\jend{document}", 1),
            "incremental",
        ),
        // a fatal error before the first page: the PDF stays as the last
        // complete run left it, not as the stopped run did
        (
            "a fatal edit before the first page",
            &plain,
            |s| {
                s.replacen(
                    "Paragraph 1 with",
                    "\\input{no-such-file}Paragraph 1 with",
                    1,
                )
            },
            "incremental",
        ),
        (
            "a fatal edit before the first page, with hyperref",
            &base,
            |s| {
                s.replacen(
                    "Paragraph 1 with",
                    "\\input{no-such-file}Paragraph 1 with",
                    1,
                )
            },
            "incremental",
        ),
        (
            "the preamble edit reverted",
            &base,
            |s| s.replacen("% a preamble edit\n", "", 1),
            "cold",
        ),
    ];
    // With preamble restarts off, the preamble edit runs from the format;
    // with them on (PREAMBLE-FAST), from a checkpoint before S₀ where one
    // precedes it (with hyperref: a preamble without packages has none), a
    // run that takes S₀ again and is stopped past it the same way.
    let mut restarted = 0;
    for restarts in [false, true] {
        let env: &[(&str, &str)] = if restarts {
            &[]
        } else {
            &[("FLASHTEX_PREAMBLE_LINE_S", "off")]
        };
        for (i, (what, base, edit, mode)) in cases.iter().enumerate() {
            let marked = mark(base);
            let second = edit(&marked);
            let dir = e.dir.join(format!("cold-stop-{i}-{restarts}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut h = Host::start_env(&e, &dir, env);
            for _ in 0..3 {
                let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", base)], "settle");
                if r.contains("\"mode\":\"unchanged\"") {
                    break;
                }
            }
            let reference = dir.with_extension("ref");
            copy_dir(&dir, &reference);
            std::fs::write(dir.join("doc.tex"), &marked).unwrap();
            let r = h.cmd("compile-interrupt 1 2");
            assert!(r.contains("\"preempted\":true"), "{what}: not stopped: {r}");
            let pre = field(&r, "restart_preamble") == "true";
            let first = if pre { "incremental" } else { "cold" };
            assert_eq!(field(&r, "mode"), format!("\"{first}\""), "{what}: {r}");
            assert!(restarts || !pre, "{what}: {r}");
            restarted += pre as usize;
            std::fs::write(dir.join("doc.tex"), &second).unwrap();
            std::fs::write(reference.join("doc.tex"), &second).unwrap();
            let r2 = h.cmd("compile");
            let mode = if pre { "incremental" } else { mode };
            assert_eq!(field(&r2, "mode"), format!("\"{mode}\""), "{what}: {r2}");
            check_against(&e, &dir, &reference, &r2, what);
            // and back
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", base)], what);
        }
    }
    // (the cases with hyperref, at least)
    assert!(restarted >= 4, "{restarted} preamble restarts");
    // Opening a document compiled before (a new session's first compile is
    // from the format), and one never compiled (lane COLD-OPEN): with no
    // `.aux` its `.aux` point is where `\document` begins, before the lookup
    // that found none, so the `.aux` the stopped run wrote is not in S₀'s
    // key; the next compile keeps what the stopped run typeset and restarts
    // before the edit, taking the `.aux` as that run looked for it (not
    // there: `fixed_created`), and its next pass sees the `.aux`.
    for (i, compiled) in [true, false].into_iter().enumerate() {
        let dir = e.dir.join(format!("cold-stop-open-{i}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if compiled {
            let mut h = Host::start(&e, &dir);
            for _ in 0..3 {
                let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
                if r.contains("\"mode\":\"unchanged\"") {
                    break;
                }
            }
        } else {
            std::fs::write(dir.join("doc.tex"), &base).unwrap();
        }
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let mut h = Host::start(&e, &dir);
        let r = h.cmd("compile-interrupt 1 2");
        assert!(r.contains("\"preempted\":true"), "not stopped: {r}");
        let edited = base.replacen("Paragraph 3 with", "Paragraph 3 now with", 1);
        std::fs::write(dir.join("doc.tex"), &edited).unwrap();
        std::fs::write(reference.join("doc.tex"), &edited).unwrap();
        let r2 = h.cmd("compile");
        // (COLD-OPEN: a stopped first compile restarts at its anchor, so
        // incrementally; or -- PREAMBLE-FAST -- from a checkpoint before
        // S₀, before the `.aux` lookup whose answer changed, which the run
        // makes again without the partial `.aux`)
        assert!(
            field(&r2, "mode") == "\"incremental\""
                || (!compiled && field(&r2, "restart_preamble") == "true"),
            "{r2}"
        );
        check_against(&e, &dir, &reference, &r2, "opened and stopped");
    }
}

/// Issue #2186: a first compile (no `.aux`) stopped past S₀, and the next
/// compile only once the working directory's signature is no longer racy
/// (`StatSig::racy`: more than `RACY_NS` after the stopped run made its
/// files; a slow machine, a debug build, or the user reading a page before
/// typing). That compile's first pass takes the stopped run's lookup of the
/// `.aux` as it was made (not there: `fixed_created`), and it creates no
/// file, so the directory's signature is the same when the pass ends: the
/// check before the next pass must make that lookup again all the same.
/// It took the unchanged directory as proof that no lookup's answer had
/// changed, the compile ended after one pass, and the PDF kept the first
/// pass's undefined references (`a_cold_run_stopped_past_s0_is_kept`'s
/// "opened and stopped" case on a slow machine, 123587 vs 132171 bytes).
#[test]
fn a_stopped_first_compiles_aux_is_looked_for_again_past_the_racy_window() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let base = refs_doc("", 8);
    let dir = e.dir.join("cold-stop-open-settled");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doc.tex"), &base).unwrap();
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    let mut h = Host::start(&e, &dir);
    let r = h.cmd("compile-interrupt 1 2");
    assert!(r.contains("\"preempted\":true"), "not stopped: {r}");
    assert!(
        dir.join("doc.aux").exists(),
        "the stopped run wrote no .aux"
    );
    // past the racy window: the directory's signature now proves that
    // nothing was added to it or removed since
    let window = u64::try_from(flashtex_engine::system::RACY_NS).unwrap();
    std::thread::sleep(std::time::Duration::from_nanos(window + 200_000_000));
    let edited = base.replacen("Paragraph 3 with", "Paragraph 3 now with", 1);
    std::fs::write(dir.join("doc.tex"), &edited).unwrap();
    std::fs::write(reference.join("doc.tex"), &edited).unwrap();
    let r2 = h.cmd("compile");
    assert!(
        field(&r2, "passes").parse::<usize>().unwrap_or(0) > 1,
        "the .aux the stopped run wrote was not read by a next pass: {r2}"
    );
    check_against(&e, &dir, &reference, &r2, "opened, stopped and settled");
}

/// Lane COLD-OPEN: a first compile (no `.aux`) takes its `.aux` point where
/// `\document` begins, before it looks for the `.aux`, so the passes the new
/// `.aux` asks for restart there, not from the format; the output is a
/// scratch run's.
#[test]
fn a_first_compiles_later_passes_start_at_the_aux_point() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let base = refs_doc("", 8);
    let dir = e.dir.join("first-passes");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doc.tex"), &base).unwrap();
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    let mut h = Host::start(&e, &dir);
    let r = h.cmd("compile");
    assert_eq!(field(&r, "mode"), "\"cold\"", "{r}");
    assert!(
        r.contains("\"pass_modes\":[\"cold\", \"incremental\""),
        "the second pass is from the format: {r}"
    );
    check_against(&e, &dir, &reference, &r, "a first compile");
}

/// The passes after the one that rewrote the `.aux` start from S₀ too, with
/// the output directory outside the document's, as the app has it. S₀ is
/// taken after `\document` read the `.aux`'s first line (`\relax`), and
/// the journal keeps no text of a file outside the working directory, so
/// every change of the `.aux` counted as a change at its first byte, which
/// S₀ had consumed: the third pass of every first open ran from the
/// format, preamble and all. The output is a scratch run's.
#[test]
fn a_first_compiles_third_pass_starts_at_s0_with_the_output_elsewhere() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let base = refs_doc("", 8);
    let root = e.dir.join("first-third-pass");
    let _ = std::fs::remove_dir_all(&root);
    let (dir, out) = (root.join("src"), root.join("out"));
    for d in [&dir, &out] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(dir.join("doc.tex"), &base).unwrap();
    let flag = format!("-output-directory={}", out.display());
    let mut h = Host::start_engine(&e, &dir, &[], &[&flag], &[], Stdio::null());
    let r = h.cmd("compile");
    drop(h);
    assert!(
        field(&r, "passes").parse::<usize>().unwrap_or(0) >= 3,
        "fewer than three passes: {r}"
    );
    assert!(
        r.contains("\"pass_modes\":[\"cold\", \"incremental\", \"incremental\""),
        "a later pass is from the format: {r}"
    );
    let read = |ext: &str| std::fs::read(out.join(format!("doc.{ext}"))).unwrap();
    let kept: Vec<_> = ["pdf", "aux", "log"].map(|x| (x, read(x))).into();
    // the scratch chain in the same directories (the log names them, the
    // PDF's `/ID` hashes the output file's name), in preview mode as the
    // host's runs are
    std::fs::remove_dir_all(&out).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let mut seen = vec![];
    for _ in 0..5 {
        seen.push(dir_state(&out));
        let mut c = Command::new(e.fmt.join("pdftex"));
        c.arg(&flag).args(ARGS).current_dir(&dir);
        engine_env(&mut c, &e);
        c.env("FLASHTEX_PREVIEW", "1");
        c.stdin(Stdio::null()).stdout(Stdio::null());
        c.status().unwrap();
        if seen.contains(&dir_state(&out)) {
            break;
        }
    }
    for (ext, x) in kept {
        let y = read(ext);
        let (x, y) = if ext == "log" {
            (strict_log(&x), strict_log(&y))
        } else {
            (x, y)
        };
        assert!(x == y, "doc.{ext} differs from a scratch run\n{r}");
    }
}

/// A package that expands `\document` in the preamble and takes its body
/// apart (auxhook, which zref, lastpage and others load, does
/// `\expandafter\x\auxhook@document`) does not end the armed level for S₀:
/// S₀ and the `.aux` point are where `\begin{document}` runs. Before, S₀ was
/// taken in the preamble, no `.aux` point was taken at all, and an edit that
/// changes the `.aux` had no L5 ("no .aux point"; *Infinite Descent*, every
/// compile). The output is a scratch run's.
#[test]
fn a_preamble_expansion_of_document_is_not_begin_document() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // auxhook's move, without the package: `\document` expanded once, its
    // body swallowed by a delimited argument
    let grab = "\\documentclass{article}\n\\long\\def\\grabdoc#1\\grabend{}\n\
                \\expandafter\\grabdoc\\document\\grabend\n";
    let doc = |extra: &str| refs_doc(extra, 8).replacen("\\documentclass{article}\n", grab, 1);
    let dir = e.dir.join("preamble-document");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(""))], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    // a new section moves every later label: the `.aux` changes
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("\\section{Inserted}\\label{sec:new}\n"))],
        "a section inserted",
    );
    let l5 = r.split("\"l5\":").nth(1).unwrap_or("");
    assert!(
        !l5.contains("no .aux point"),
        "S₀ or the .aux point was taken at the preamble's expansion of \\document: {l5}"
    );
}

/// A preamble that wraps `\document` and calls the saved original last
/// (`\let\my@olddocument\document \def\document{...\my@olddocument}`): the
/// armed level (the wrapper's) ends before the original body runs, so S₀
/// is taken where that body has made `\@nodocument` `\relax`
/// (`REQ_S0_WAIT`), not never. Before, no S₀ was taken: after a preamble
/// edit every compile ran from the format and stopped after one pass, so a
/// new `\ref` showed "??" (strict review of #1727). Every compile equals
/// scratch runs, the body edits are incremental, and the `.aux` change has
/// its `.aux` point.
#[test]
fn a_wrapped_document_calling_the_original_last_takes_s0() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let wrap = "\\documentclass{article}\n\\makeatletter\n\
                \\let\\my@olddocument\\document\n\
                \\def\\document{\\typeout{x}\\my@olddocument}\n\\makeatother\n\
                \\title{One}\n";
    let doc = |title: &str, extra: &str| {
        refs_doc(extra, 8)
            .replacen("\\documentclass{article}\n", wrap, 1)
            .replacen("\\title{One}", &format!("\\title{{{title}}}"), 1)
            .replacen("\\tableofcontents", "\\maketitle\\tableofcontents", 1)
    };
    let dir = e.dir.join("wrapped-document");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("One", ""))], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("Two", ""))],
        "a title edit",
    );
    assert_ne!(field(&r, "mode"), "\"unchanged\"", "{r}");
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[(
            "doc.tex",
            &doc(
                "Two",
                "\\section{Inserted}\\label{sec:new} See \\ref{sec:new}.\n",
            ),
        )],
        "a section and its reference inserted",
    );
    assert_eq!(
        field(&r, "mode"),
        "\"incremental\"",
        "no S₀ after the title edit: {r}"
    );
    let l5 = r.split("\"l5\":").nth(1).unwrap_or("");
    assert!(!l5.contains("no .aux point"), "{l5}");
}

/// Without S₀ (a run that takes none: `\document` wrapped as above and
/// called directly, not by `\begin{document}`, after a preamble edit, so
/// that no `.aux` point stands in for it either), the passes still go on
/// while the run changed a file it read (`Session::dirty`): the compile
/// runs from the format, and a new `\ref` is resolved by the next pass, as
/// in scratch runs. Before, `dirty` said clean without S₀ and the compile
/// stopped after one pass ("??").
#[test]
fn passes_go_on_without_s0() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |title: &str, extra: &str| {
        refs_doc(extra, 8)
            .replacen(
                "\\documentclass{article}\n",
                &format!(
                    "\\documentclass{{article}}\n\\makeatletter\n\
                     \\let\\my@olddocument\\document\n\
                     \\def\\document{{\\typeout{{x}}\\my@olddocument}}\n\\makeatother\n\
                     \\title{{{title}}}\n"
                ),
                1,
            )
            .replacen("\\tableofcontents", "\\maketitle\\tableofcontents", 1)
            .replacen("\\begin{document}", "\\document", 1)
            .replacen("\\end{document}", "\\enddocument", 1)
    };
    let dir = e.dir.join("passes-without-s0");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("One", ""))], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("Two", ""))],
        "a title edit",
    );
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[(
            "doc.tex",
            &doc(
                "Two",
                "\\section{Inserted}\\label{sec:new} See \\ref{sec:new}.\n",
            ),
        )],
        "a section and its reference inserted",
    );
    assert_ne!(field(&r, "passes"), "1", "one pass for a changed .aux: {r}");
}

/// P4-COLD-PREEMPT: newer work that arrives before a run from the format
/// has taken S₀ stops it at its first page or segment checkpoint after S₀,
/// not before (the preamble has checkpoints: each `\par` of a package runs
/// `build_page`). Stopped earlier, the next compile would start from the
/// format again -- while the user types, at every keystroke, and a long
/// preamble would never be passed; stopped there, the next compile restarts
/// from S₀.
#[test]
fn a_cold_run_stops_no_earlier_than_s0() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let mut doc = String::from("\\documentclass{article}\n\\usepackage{hyperref}\n");
    for k in 0..40 {
        doc.push_str(&format!(
            "\\newcommand\\macro{}{{word {k}}}\n\n",
            roman(k + 1)
        ));
    }
    doc.push_str("\\begin{document}\n");
    for i in 0..40 {
        doc.push_str(&para(i, "delta"));
    }
    doc.push_str("\\end{document}\n");
    let dir = e.dir.join("cold-before-s0");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    {
        let mut h = Host::start(&e, &dir);
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
    }
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    // a new session: its first compile is from the format
    let mut h = Host::start(&e, &dir);
    // newer work at the first point the run could stop
    let r = h.cmd("compile-interrupt 1 0");
    assert!(r.contains("\"preempted\":true"), "not stopped: {r}");
    let edited = doc.replacen("Paragraph 30 with", "Paragraph 30 now with", 1);
    std::fs::write(dir.join("doc.tex"), &edited).unwrap();
    std::fs::write(reference.join("doc.tex"), &edited).unwrap();
    let r2 = h.cmd("compile");
    assert_eq!(field(&r2, "mode"), "\"incremental\"", "{r2}");
    check_against(&e, &dir, &reference, &r2, "stopped at S₀");
}

/// COLD-OPEN (#1891): segment checkpoints far from the cursor are held, and
/// newer work that arrives in the middle of such a page still stops the run
/// at the next segment point, not at the page's end. The preemption is
/// one-shot (asked once, as the host's news is consumed): taken by the held
/// segment's own question, it must stop the run there. Then the compile
/// goes on to a from-scratch run's output.
#[test]
fn newer_work_far_from_the_cursor_stops_at_a_held_segment() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let mut doc = String::from("\\documentclass{article}\n\\begin{document}\n");
    for i in 0..700 {
        doc.push_str(&para(i, "delta"));
    }
    doc.push_str("\\end{document}\n");
    let dir = e.dir.join("held-far-stop");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doc.tex"), &doc).unwrap();
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    // (a segment point at every `build_page` that read a line)
    let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_SEGMENT_S", "0.000001")]);
    // page 25 is far from the cursor (0) of a run from scratch; the first
    // question there is page 25's own checkpoint, the second a held segment
    // point of page 26
    let r = h.cmd("compile-interrupt 1 25 2");
    assert!(r.contains("\"preempted\":true"), "not stopped: {r}");
    assert_eq!(field(&r, "pages"), "25", "stopped at a later page: {r}");
    let r2 = h.cmd("compile");
    check_against(&e, &dir, &reference, &r2, "after a stop at a held segment");
}

/// `k` in lower-case roman numerals (control sequence names of letters).
fn roman(mut k: usize) -> String {
    let mut s = String::new();
    for (v, r) in [(10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while k >= v {
            s.push_str(r);
            k -= v;
        }
    }
    s
}

/// Issue #1294: `\tableofcontents` twice opens the `.toc` on two streams,
/// and the second writes it. An edit of a file `\input` right after a
/// `\write` to the `.toc` restarts at the checkpoint between the two
/// (restart points at every input line, `FLASHTEX_TIMED_S`), where the
/// line is still in the second stream's buffer. The restore cut the file
/// to the first stream's length (0) and extended it to the second's:
/// zeros. The `.toc` (and the PDF, log and `.aux`) must equal a scratch
/// run's.
#[test]
fn a_restart_after_a_toc_write_keeps_the_toc() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("twotocs");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut doc = String::from(
        "\\documentclass{article}\n\\begin{document}\n\\tableofcontents\n\\tableofcontents\n",
    );
    for (k, name) in ["One", "Two", "Three"].iter().enumerate() {
        doc.push_str(&format!("\\section{{{name}}}\n"));
        for i in 0..6 {
            doc.push_str(&para(10 * k + i, "alpha"));
        }
    }
    doc.push_str(
        "\\makeatletter\n\
         \\relax\\immediate\\write\\tf@toc{\\string\\contentsline{section}{Written}{9}{}}\\makeatother\n\
         \\input{tail}\n\
         \\end{document}\n",
    );
    let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_TIMED_S", "0.0000001")]);
    let check_toc = |what: &str| {
        let reference = dir.with_extension("ref");
        let (a, b) = (
            std::fs::read(dir.join("doc.toc")).unwrap(),
            std::fs::read(reference.join("doc.toc")).unwrap(),
        );
        assert!(!a.contains(&0), "{what}: doc.toc holds NUL bytes");
        assert_eq!(a, b, "{what}: doc.toc differs from a scratch run");
    };
    let tail = |w: &str| format!("The tail says {w}.\n");
    for _ in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc), ("tail.tex", &tail("alpha"))],
            "settle",
        );
        check_toc("settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for w in ["beta", "gamma", "alpha"] {
        let what = format!("tail {w}");
        let r = compile_and_check(&e, &mut h, &dir, &[("tail.tex", &tail(w))], &what);
        check_toc(&what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
    }
}

/// P4-FINISH: a change that only lengthens the longest input line (a
/// comment at the end of a one-line paragraph) changes `max_buf_stack`,
/// which only the end-of-run statistics print: the run converges and equals
/// scratch runs (but for that accounting). hyperref puts `\pdfdest`s (xyz:
/// their dimensions left unset) into the pages the convergence test
/// compares.
#[test]
fn a_longer_longest_line_converges() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("longest");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |pad: usize| -> String {
        let mut s =
            String::from("\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n");
        for k in 0..6 {
            s.push_str(&format!("\\section{{Part {k}}}\\label{{sec:{k}}}\n"));
            for i in 0..8 {
                let mut p = para(k * 8 + i, "delta");
                if k == 1 && i == 2 {
                    // the longest line of the file
                    p = format!("{}%{}\n\n", p.trim_end(), "c".repeat(300 + pad));
                }
                s.push_str(&p);
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(0))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (pad, what) in [(1, "one more byte"), (0, "the revert"), (40, "forty more")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(pad))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
    }
}

/// An edit whose text also goes into a box register the next page uses:
/// at the edited page's checkpoint the box differs from the old run's, so
/// the convergence test there would fail after a diff of the whole state.
/// The print of the page builder's lists and of `eqtb`'s boxes
/// (`iso::page_lists_print`) differs there, and the run goes on to the next
/// page without that test (on Infinite Descent x2's late page, the rest of
/// the edited paragraph waits in a box: every keystroke's first test).
/// The old run's pages need prints: the second edit's compile tests once
/// (at the page after the box is used), where it tested three times
/// before, as the first edit's still does.
#[test]
fn an_edit_carried_in_a_box_register_skips_the_test_sure_to_fail() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("carrybox");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\newbox\\carry\n\\begin{document}\n");
        for k in 0..6 {
            s.push_str(&para(k, "lead"));
            if k == 2 {
                s.push_str(&format!(
                    "Seen {word}.\\setbox\\carry=\\vbox{{\\hsize=3in Kept {word} for the next page.}}\n\n"
                ));
            }
            if k == 3 {
                s.push_str("\\noindent\\box\\carry\n\n");
            }
            s.push_str("\\newpage\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    // (no checkpoints spaced in engine time: which pages are tested
    // depends on where the restart is)
    let mut h = Host::start_env(&e, &dir, UNTIMED);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // (the first edit's old pages come from a run without tests, which
    // took no prints)
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("aplha"))],
        "first edit",
    );
    assert!(r.contains("\"mode\":\"incremental\""), "first edit: {r}");
    assert_eq!(field(&r, "tests"), "3", "first edit: {r}");
    // (the same letters: no character newly used in the font)
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("lapha"))],
        "second edit",
    );
    assert!(r.contains("\"mode\":\"incremental\""), "second edit: {r}");
    assert_eq!(field(&r, "converged_at"), "5", "second edit: {r}");
    assert_eq!(field(&r, "tests"), "1", "second edit: {r}");
}

/// A convergence test's structural comparison leaves out the macro bodies
/// of the `eqtb` entries neither run wrote (`iso::toks_first`), and makes
/// the full walk where that walk does not hold. A letter typed: the run
/// converges, the walk without the bodies holding. Then an edit that swaps
/// which of two equal lists `\SetR` and `\SetS` share (`\SrcX`'s and
/// `\SrcY`'s, defined in the preamble, entries no run writes again): no
/// word of either list differs, only the pairing of each with itself
/// through `\SrcX` and `\SrcY`, so neither walk may hold (a walk that held
/// would keep the old run's sharing, which the full walk calls a
/// difference). `FLASHTEX_TOKS_WALK=check` aborts the host if the walk
/// without the bodies holds where the full one does not; every compile
/// equals runs from scratch.
#[test]
fn a_convergence_test_leaves_out_the_unchanged_macro_bodies() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("toks-walk");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, swap: bool| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\def\\SrcX{abc}\\def\\SrcY{abc}\n\\begin{document}\n",
        );
        for k in 0..6 {
            s.push_str(&para(k, if k == 1 { word } else { "lead" }));
            if k == 2 {
                s.push_str(if swap {
                    "\\global\\let\\SetR\\SrcY\\global\\let\\SetS\\SrcX\n\n"
                } else {
                    "\\global\\let\\SetR\\SrcX\\global\\let\\SetS\\SrcY\n\n"
                });
            }
            s.push_str("\\newpage\n");
        }
        s.push_str("\\SetR\\SetS\n\\end{document}\n");
        s
    };
    let err = dir.with_extension("err");
    let mut h = Host::start_full(
        &e,
        &dir,
        &[],
        &[
            ("FLASHTEX_SEGMENT_S", "off"),
            ("FLASHTEX_TIMED_S", "0"),
            ("FLASHTEX_TOKS_WALK", "check"),
            ("FLASHTEX_INCR_DEBUG", "1"),
        ],
        Stdio::from(std::fs::File::create(&err).unwrap()),
    );
    let log_from = |at: usize| std::fs::read_to_string(&err).unwrap()[at..].to_string();
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("alpha", false))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for word in ["alpxha", "alpha"] {
        let at = log_from(0).len();
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word, false))], word);
        assert!(r.contains("\"mode\":\"incremental\""), "{word}: {r}");
        assert_ne!(field(&r, "converged_at"), "null", "{word}: {r}");
        let log = log_from(at);
        assert!(
            log.contains("[incr] the walk without the macro bodies holds"),
            "{word}: {log}"
        );
    }
    let at = log_from(0).len();
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("alpha", true))],
        "swap",
    );
    assert!(r.contains("\"mode\":\"incremental\""), "swap: {r}");
    assert_eq!(field(&r, "converged_at"), "null", "swap: {r}");
    let log = log_from(at);
    assert!(
        log.contains("[incr] the walk without the macro bodies: ")
            && !log.contains("[incr] the walk without the macro bodies holds"),
        "swap: {log}"
    );
}

/// A macro defined more than once on a page: the last text can go into the
/// cells an earlier definition freed, and the macro's `eqtb` entry then
/// holds the word it held before the page, whatever the text (#3211). The
/// walk that leaves out the bodies of such entries (`iso::toks_first`) must
/// not hold when the edit changes that text: a later page typesets it. Then
/// a label an edit moves to the next page, moved back and again, whose
/// `.aux` entry later pages typeset. `FLASHTEX_TOKS_WALK=check` aborts the
/// host if the walk without the bodies holds where the full one does not.
#[test]
fn a_macro_text_in_the_cells_of_an_earlier_one_is_compared() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |at_9: &str, moved: bool| -> String {
        let mut s =
            String::from("\\documentclass{article}\n\\gdef\\mine{abc}\n\\begin{document}\n");
        for p in 1..=20 {
            if p == 9 {
                s.push_str(at_9);
            }
            if p == 12 + usize::from(moved) {
                s.push_str("\\label{m}");
            }
            s.push_str(&para(p, "lorem"));
            if p == 3 || p == 16 {
                s.push_str("Mine: \\mine, on page \\pageref{m}.\n\n");
            }
            s.push_str("\\newpage\n");
        }
        s + "\\end{document}\n"
    };
    let earlier = "\\gdef\\mine{xyz}";
    let texts =
        |n: usize, last: &str| format!("{}\\gdef\\mine{{{last}}}%\n", earlier.repeat(n - 1));
    let mut cases: Vec<(String, [String; 2])> = (1..=4)
        .map(|n| {
            let docs = ["uvw", "uvx"].map(|last| doc(&texts(n, last), false));
            (format!("{n} definitions"), docs)
        })
        .collect();
    cases.push(("a label".into(), [doc("", false), doc("", true)]));
    for walk in ["on", "check"] {
        for (what, [one, two]) in &cases {
            let what = format!("{what}, walk {walk}");
            let dir = e.dir.join("macro-text");
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let env = [("FLASHTEX_TIMED_S", "0"), ("FLASHTEX_TOKS_WALK", walk)];
            let mut h = Host::start_env(&e, &dir, &env);
            for text in [one, one, two, one, two] {
                compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], &what);
            }
        }
    }
}

/// `crate::marks`: an edit that takes out the only use so far of a
/// character in a font converges, as one that adds it does. The old run's
/// states after it hold the character from its next use on only, so the
/// fonts embed what a scratch run's do, after the edit, its undo and later
/// edits before and after it that go on from those states. The output
/// directory is beside the document's, by its whole path, as the app's.
#[test]
fn a_character_no_longer_used_converges() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    const PAGES: usize = 24;
    let doc = |at: &[(usize, &str)]| -> String {
        let mut s = String::from("\\documentclass{article}\n\\pdftrailerid{}\n\\begin{document}\n");
        for p in 1..=PAGES {
            s.push_str(&para(p, "lorem"));
            for (_, text) in at.iter().filter(|x| x.0 == p) {
                s.push_str(text);
                s.push_str("\n\n");
            }
            s.push_str("\\newpage\n");
        }
        s + "\\end{document}\n"
    };
    let raw = "x\\pdfliteral{BT /F\\pdffontname\\font\\space 10 Tf (Q) Tj ET}";
    let label = "\\label{m}";
    // (what page 6 has and then has not, or has instead; what is on a later
    // page all along; whether the compile must converge)
    type Case<'a> = (&'a str, [&'a str; 2], &'a [(usize, &'a str)], bool);
    let cases: &[Case] = &[
        ("its only use", ["Q", ""], &[], true),
        ("used again", ["Q", ""], &[(15, "Q")], true),
        ("used again at once", ["Q", ""], &[(7, "Q")], true),
        ("used again at the end", ["Q", ""], &[(PAGES, "Q")], true),
        ("another instead", ["Q", "R"], &[(15, "Q")], true),
        (
            "another, both used again",
            ["Q", "R"],
            &[(12, "R"), (15, "Q")],
            true,
        ),
        (
            "two fonts",
            // (the bold font is loaded on page 2 and on page 6 in both)
            ["Q\\textbf{Q}", "Q\\textbf{S}"],
            &[(2, "\\textbf{S}"), (15, "\\textbf{QR}")],
            true,
        ),
        (
            "included",
            ["Q", ""],
            &[(15, "x\\pdfincludechars\\font{Q}")],
            true,
        ),
        ("asked after", ["Q", ""], &[(15, raw)], false),
        (
            "a page number",
            ["\\newpage\\null", ""],
            &[
                (3, "\\textbf{\\pageref{m}}"),
                (9, label),
                (20, "\\textbf{9}"),
            ],
            false,
        ),
    ];
    let root = e.dir.join("lost-chars");
    let (dir, out) = (root.join("src"), root.join("out"));
    for (what, page_6, later, converges) in cases {
        let _ = std::fs::remove_dir_all(&root);
        for d in [&dir, &out] {
            std::fs::create_dir_all(d).unwrap();
        }
        let mut h = Host::start_engine(&e, &dir, &[], &[&out_flag(&root)], UNTIMED, Stdio::null());
        let with = |k: usize, more: &[(usize, &'static str)]| {
            let mut at = vec![(6, page_6[k])];
            at.extend_from_slice(later);
            at.extend(more.iter().copied());
            doc(&at)
        };
        let steps = [
            ("settle", with(0, &[]), false),
            ("settle again", with(0, &[]), false),
            ("out", with(1, &[]), true),
            ("in", with(0, &[]), true),
            ("out again", with(1, &[]), true),
            ("out, an edit after", with(1, &[(10, "ab")]), true),
            (
                "out, an edit before",
                with(1, &[(3, "ab"), (10, "ab")]),
                true,
            ),
            ("in, both undone", with(0, &[]), true),
            ("out, the last page", with(1, &[(PAGES, "ab")]), false),
            ("in at last", with(0, &[]), false),
        ];
        for (step, text, edit) in steps {
            let what = format!("{what}: {step}");
            std::fs::write(dir.join("doc.tex"), text).unwrap();
            let r = beside_and_check(&e, &mut h, &root, &what);
            if edit && *converges {
                let n: usize = field(&r, "rerun_pages").parse().unwrap();
                assert!(
                    field(&r, "converged_at") != "null" && n < PAGES / 2 + 3,
                    "{what}: {n} pages typeset\n{r}"
                );
            }
        }
    }
}

/// BEAMER-V3: a form (`\pdfxform`) is shipped after the page that first
/// refers to it, which flushes its box and deletes (and nulls) its
/// attribute and resource token lists; `pdf_mem` keeps the box pointer,
/// dangling where the run allocated the box, and nothing reads it again.
/// An edit before the form is made allocates the box elsewhere. The
/// convergence test compared the pointer, so a beamer deck (a pgf shading is such a form, drawn on every
/// slide) never converged after an edit before its first shading: every
/// keystroke re-typeset the deck to its end. The run converges now, and
/// every compile equals scratch runs.
#[test]
fn a_written_form_converges() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("xform");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        s.push_str(&para(0, word));
        s.push_str(
            "\\setbox0\\hbox{\\vrule width 1cm height 4mm}%\n\
             \\pdfxform attr{/FlashTeXTest 1} resources{/ProcSet [/PDF]} 0\n\
             \\xdef\\form{\\the\\pdflastxform}\\noindent\\pdfrefxform\\form\\par\n\n",
        );
        for k in 1..80 {
            s.push_str(&para(k, "omega"));
            if k % 4 == 0 {
                s.push_str("\\noindent\\pdfrefxform\\form\\par\n\n");
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("omega"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, what) in [
        ("ome ga", "a space before the form"),
        ("omega", "the revert"),
        ("omegb", "a letter replaced"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
    }
}

/// BEAMER-V3: a form made after an edit and not yet shipped keeps its box
/// (and token lists) where the run allocated them, and `pdf_mem` points at
/// them. The structural comparison follows those pointers (`Iso::object`),
/// but the test never handed it the `pdf_mem` words: they differed
/// "outside what the structural comparison reads", so a beamer deck with
/// such a form ahead (an overlay frame made one) re-typeset to its end. The
/// run converges now, and every compile equals scratch runs.
#[test]
fn an_unwritten_form_converges() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("xform-late");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        s.push_str(&para(0, word));
        // made on the first page, shipped after the last
        s.push_str(
            "\\setbox0\\hbox{\\vrule width 2cm height 1mm}%\n\
             \\pdfxform attr{/FlashTeXTest 2} resources{/ProcSet [/PDF]} 0\n\
             \\xdef\\late{\\the\\pdflastxform}\n\n",
        );
        for k in 1..80 {
            s.push_str(&para(k, "omega"));
        }
        s.push_str("\\noindent\\pdfrefxform\\late\\par\n\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("omega"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, what) in [
        ("ome ga", "a space before the form"),
        ("omega", "the revert"),
        ("omegb", "a letter replaced"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
    }
}

/// #2835: an edit that makes the run look up a control sequence it never
/// defines, inside a group (TikZ's `\pgfutil@ifundefined{tikz@polar@dir@70}`
/// for a node at a new angle), leaves a name in the hash and a string in the
/// pool that the old run lacks, and gives every later string (hyperref's
/// destination names) another number. The name is undefined in both runs
/// and nothing names it, so the run converges (`Iso::strings`); where a
/// macro holds the name, it does not. Every compile equals scratch runs.
#[test]
fn an_undefined_name_converges() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("dead-name");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, keep: bool| -> String {
        let mut s =
            String::from("\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n");
        s.push_str(&para(0, "eta"));
        // looked up in a group: undefined again at its end
        s.push_str(&format!(
            "{{\\expandafter\\ifx\\csname probe@{word}\\endcsname\\relax\\fi}}%\n"
        ));
        if keep {
            // a macro holds the name: the runs' states differ
            s.push_str(&format!(
                "\\xdef\\kept{{\\expandafter\\noexpand\\csname kept@{word}\\endcsname}}%\n"
            ));
        }
        for k in 0..6 {
            s.push_str(&format!("\\section{{Part {k}}}\\label{{sec:{k}}}\n"));
            for i in 0..6 {
                s.push_str(&para(k * 6 + i, "eta"));
            }
        }
        if keep {
            s.push_str("\\expandafter\\ifx\\kept\\relax relax\\else other\\fi\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    for keep in [false, true] {
        let mut h = Host::start(&e, &dir);
        for k in 0..4 {
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc("alpha", keep))],
                "settle",
            );
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        for (word, what) in [
            ("beta", "a new name"),
            (
                "alpha",
                "the revert: the old run has the name the new one lacks",
            ),
            ("gamma", "another new name"),
        ] {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word, keep))], what);
            assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
            if !keep {
                assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
            }
        }
    }
}

/// #2835 in a file opened after the edit. An edit that changes how many
/// names the run looks up and never defines changes the string count, so
/// the file's name has another string number in each run. A token-list
/// level above the file's that is not a macro's (a backed-up token,
/// `\everypar`) keeps that number in `name`: pdftex.web's
/// `begin_token_list` sets `name` only for a macro, and TeX reads it only
/// for one (§314). The runs still converge inside the file. The file is
/// read with the primitive `\@@input` and the sections' fonts are loaded
/// before the edit: LaTeX's `\input` and a newly loaded font define a
/// name after the dead ones, which takes another hash position (#2851's
/// limit). (Review lane x-review-6.)
#[test]
fn an_undefined_name_converges_in_a_later_file() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("dead-name-later-file");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        // (the fonts the sections use, loaded before the edit)
        s.push_str("\\section{Intro}\n");
        s.push_str(&para(0, "eta"));
        // (one lookup per word: the runs' string counts differ)
        for w in word.split(' ') {
            s.push_str(&format!(
                "{{\\expandafter\\ifx\\csname probe@{w}\\endcsname\\relax\\fi}}%\n"
            ));
        }
        s.push_str("\\makeatletter\\@@input part.tex \\makeatother\n\\end{document}\n");
        s
    };
    let mut part = String::new();
    for k in 0..6 {
        part.push_str(&format!("\\section{{Part {k}}}\n"));
        for i in 0..6 {
            part.push_str(&para(k * 6 + i, "eta"));
        }
    }
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("alpha")), ("part.tex", &part)],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for word in ["beta gamma delta", "alpha", "epsilon zeta"] {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc(word)), ("part.tex", &part)],
            word,
        );
        eprintln!("{word}: converged_at {}", field(&r, "converged_at"));
        assert!(r.contains("\"mode\":\"incremental\""), "{word}: {r}");
        assert_ne!(field(&r, "converged_at"), "null", "{word}: {r}");
    }
}

/// #2835: a font's identifier keeps the name of the control sequence that
/// loaded it (pdftex.web §1257's `font_id_text`). A one-character name's
/// is the character's number, below 256, while a longer name spelled
/// `^^A` has a string with the same text: `\string` gives one character in
/// the first case and three in the second (§59), so the two are different
/// strings even though their text is the same. The name that loaded the
/// font is undefined after its group; the edit switches between the two.
/// Every compile equals scratch runs.
#[test]
fn a_one_character_name_is_not_its_spelling() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("one-char-name");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |one: bool| -> String {
        // (`\\fontkept` a name before the edit: a name made after it would
        // take another position in the hash)
        let mut s =
            String::from("\\documentclass{article}\n\\let\\fontkept\\relax\n\\begin{document}\n");
        s.push_str(&para(0, "eta"));
        let name = if one {
            // the character 1
            "\\lccode`X=1 \\lowercase{\\def\\n{X}}"
        } else {
            // three characters, `^^A`
            "\\edef\\n{\\string^\\string^A}"
        };
        s.push_str(&format!(
            "{{{name}\\expandafter\\font\\csname\\n\\endcsname=cmr10 scaled 1100 \\expandafter\\global\\expandafter\\let\\expandafter\\fontkept\\csname\\n\\endcsname}}%\n"
        ));
        for k in 0..60 {
            s.push_str(&para(k, "eta"));
        }
        s.push_str(
            "{\\fontkept\\edef\\y{\\expandafter\\string\\the\\font}[\\y]}\n\\end{document}\n",
        );
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(true))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (one, what) in [(false, "the spelling"), (true, "the character")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(one))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
    }
}

/// P4-FINISH: with a `\pdfsetmatrix` in effect, `\pdfdest` reads the
/// dimensions it left unset (pdftex.web's `set_rect_dimens`): the
/// convergence test compares them while the old run has such a read ahead.
/// Every compile equals scratch runs.
#[test]
fn destinations_under_a_matrix_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("matrix");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s =
            String::from("\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n");
        for k in 0..5 {
            s.push_str(&format!("\\section{{Part {k}}}\\label{{sec:{k}}}\n"));
            for i in 0..8 {
                let w = if k == 0 && i == 1 { word } else { "eta" };
                s.push_str(&para(k * 8 + i, w));
                if k >= 2 && i % 3 == 0 {
                    s.push_str(&format!(
                        "\\noindent\\pdfsave\\pdfsetmatrix{{1 0 0 1}}\\pdfdest name{{m{k}.{i}}} xyz\\pdfrestore\\pdfdest name{{n{k}.{i}}} fith\\par\n\n"
                    ));
                }
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("eta"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, what) in [
        ("etb", "a letter"),
        ("eta", "the revert"),
        ("etaa", "a letter more"),
    ] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
    }
}

/// Lane T7-LAST12 (`iso.rs`, `506b33c4a`): a page insertion record's
/// `broken_ptr` and `broken_ins` are compared only for an overflowed class
/// (`split_up`), the only kind pdfTeX reads them in (tex.web §986, §1021);
/// an `inserting` record holds there what `get_node` left. Footnotes on
/// every page put `inserting` records in the states the convergence test
/// compares between pages: a letter before them converges, and every
/// compile equals a scratch run. A footnote long enough to be split puts a
/// `split_up` record there: a sentence before it moves the split, the run
/// does not converge on the split's page, and every compile still equals a
/// scratch run. (The comparison of the two kinds of record, stale fields
/// that differ included, is `iso::tests`; what `get_node` leaves cannot be
/// chosen from a document.)
#[test]
fn page_insertion_records_compare_their_split_fields_only_when_split_up() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("pageins");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let long = format!(
        "\\label{{ls}}{}\\label{{le}}",
        "A footnote long enough to be broken across the foot of two pages. ".repeat(150)
    );
    let doc = |word: &str, extra: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\interfootnotelinepenalty=0\n\\begin{document}\n",
        );
        for i in 0..90 {
            let w = if i == 1 { word } else { "eta" };
            if i == 20 {
                s.push_str(extra);
                s.push_str(&format!("Before the long one.\\footnote{{{long}}}\n\n"));
            }
            s.push_str(&para(i, w).replace(
                "math",
                &format!("note\\footnote{{The note of paragraph {i}.}} and math"),
            ));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("eta", ""))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // `inserting` records between pages: a letter on page 1 converges
    for (word, what) in [("xeta", "a letter"), ("eta", "the revert")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word, ""))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
    }
    // a `split_up` record: a sentence before the long footnote moves its
    // split, and no page from the restart to the split's last converges
    let sentence = "A sentence added before the long footnote, long enough to take \
                    a line or two of the page away from the footnote's part on it. \
                    Another line of it, to be sure.\n\n";
    // (the pages the long footnote begins and ends on, from the `.aux`)
    let page_of = |label: &str| -> usize {
        let aux = std::fs::read_to_string(dir.join("doc.aux")).unwrap();
        let key = format!("\\newlabel{{{label}}}{{{{");
        let at = aux.find(&key).expect(label) + key.len();
        let rest = &aux[at..];
        let rest = &rest[rest.find("}{").unwrap() + 2..];
        rest[..rest.find('}').unwrap()].parse().unwrap()
    };
    for (extra, what) in [(sentence, "a sentence"), ("", "its revert")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("eta", extra))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let (from, to) = (page_of("ls"), page_of("le"));
        assert!(
            from < to,
            "{what}: the long footnote is not split ({from}, {to})"
        );
        let restart: usize = field(&r, "restart_pages").parse().unwrap();
        assert!(
            restart <= from,
            "{what}: restarted after the split ({restart}): {r}"
        );
        if let Ok(c) = field(&r, "converged_at").parse::<usize>() {
            assert!(
                c > to,
                "{what}: converged at page {c}, within the split {from}-{to}: {r}"
            );
        }
    }
}

/// P4-CONVERGENCE (T7, `docs/evidence/t7-latency-2026-10-02/`): hyperref's
/// `\pdfstringdefPreHook` (filled by siunitx) is a guarded intrinsic
/// (DESIGN.md §5.6 item 4). A letter added before the first page ships
/// makes the run allocate its token lists elsewhere, and the recordings
/// made after it hold pointers to them: watched meanings, pinned lists,
/// `\def` templates (`intr_data`). The convergence test compared those
/// words exactly, so such a run never converged and re-typeset every page
/// (full-100: 99 of 101 per keystroke). The structural comparison now
/// follows them (`Iso::intrinsics`): the run converges within a few pages,
/// and every compile still equals scratch runs.
#[test]
fn intrinsics_recorded_after_an_edit_converge() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("intrinsics");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\usepackage{siunitx}\n\\usepackage{hyperref}\n\
             \\begin{document}\n",
        );
        for k in 0..8 {
            s.push_str(&format!("\\section{{Part {k}}}\\label{{sec:{k}}}\n"));
            for i in 0..8 {
                let w = if k == 0 && i == 0 { word } else { "eta" };
                s.push_str(&para(k * 8 + i, w).repeat(3));
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("eta"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, what) in [("xeta", "a letter"), ("eta", "the revert")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
    }
}

/// #2309 (the Commander's ruling, second half): a replay takes less of main
/// memory than the call it stands for, so a run that replayed calls stops
/// with `main memory size` later than pdfTeX does. After an edit before
/// them, the four `\measure` calls are in the edit's window: the first is
/// recorded and the others replayed, the fourth where its normal path grows
/// variable-size memory by its 40,000 words of kerns. The macros that follow
/// then ran out of memory about twelve later than in a scratch run, and the
/// log said so. The host now throws such a run away and compiles from the
/// format with replays off; the compile after that one has them again.
#[test]
fn a_run_that_replayed_and_runs_out_of_main_memory_is_compiled_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("memory");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, fill: &str| -> String {
        format!(
            "\\documentclass{{article}}\n\\newcount\\kc \\newcount\\fc\n\
             \\def\\kloop{{\\ifnum\\kc<20000 \\advance\\kc 1 \\kern0.1pt \\expandafter\\kloop\\fi}}\n\
             \\def\\measure{{\\begingroup\\setbox0\\hbox{{\\kc=0 \\kloop}}\\global\\dimen1=\\wd0 \\endgroup}}\n\
             \\def\\T{{{}}}\n\
             \\def\\fill{{\\ifnum\\fc<{fill} \\advance\\fc 1 \\message{{\\the\\fc}}\
             \\expandafter\\edef\\csname m\\the\\fc\\endcsname{{\\T}}\\expandafter\\fill\\fi}}\n\
             \\begin{{document}}\nA {word} paragraph.\\par\n\
             \\measure\\measure\\measure\n\\kc=0 \\setbox1\\hbox{{\\kloop}}\n\\measure\n\
             \\fill\nThe end.\n\\end{{document}}\n",
            "t".repeat(10_000)
        )
    };
    let env = [("FLASHTEX_BOXMEMO_NAMES", "measure")];
    let mut h = Host::start_env(&e, &dir, &env);
    let full = "TeX capacity exceeded, sorry [main memory size=5000000]";
    // from the format: nothing is recorded outside an edit's window, so
    // this is the normal path's overflow
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("first", "10000"))],
        "cold",
    );
    assert!(!r.contains("without replays"), "{r}");
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    assert!(log.contains(full), "{log}");
    // an edit before the calls: recorded, replayed, and compiled again
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("second", "10000"))],
        "the edit",
    );
    assert!(r.contains("again without replays"), "{r}");
    // the second piece (the replaying run overflowed), not the third
    assert!(r.contains(common::MEMORY_RAN_OUT), "{r}");
    assert!(!r.contains(common::MEMORY_NEARLY), "{r}");
    // the next one runs without replays (the last run ended in that
    // overflow), and is right too
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("third", "10000"))],
        "again",
    );
    assert!(!r.contains("without replays"), "{r}");
    // a document that fits: compiled without replays, which then come back
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("fourth", "20"))],
        "it fits",
    );
    assert!(!r.contains("without replays"), "{r}");
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    assert!(!log.contains(full), "{log}");
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("fifth", "20"))],
        "with replays",
    );
}

/// #2309 (the Commander's ruling, third piece): the document of the test
/// above with its macros stopped a few after the step where a scratch run
/// runs out of memory. With the calls replayed after an edit, the run had
/// room for them and ended without that error, so nothing overflowed and the
/// second piece did not fire; the log said what pdfTeX's does not. A run that
/// replayed and ended within an eighth of main memory's end is now compiled
/// again from the format without replays, and replays come back with the
/// first compile that ends below that. (The page before the macros makes
/// the second compile open the PDF too, which its fatal error then removes,
/// as pdfTeX's does: a file the first compile wrote and the second never
/// opens stays as the first left it, BOX-MEMO.md §21.)
#[test]
fn a_run_that_replayed_and_ends_near_main_memorys_end_is_compiled_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("memory-near");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, fill: &str| -> String {
        format!(
            "\\documentclass{{article}}\n\\newcount\\kc \\newcount\\fc\n\
             \\def\\kloop{{\\ifnum\\kc<20000 \\advance\\kc 1 \\kern0.1pt \\expandafter\\kloop\\fi}}\n\
             \\def\\measure{{\\begingroup\\setbox0\\hbox{{\\kc=0 \\kloop}}\\global\\dimen1=\\wd0 \\endgroup}}\n\
             \\def\\T{{{}}}\n\
             \\def\\fill{{\\ifnum\\fc<\\lim\\relax \\advance\\fc 1 \\message{{\\the\\fc}}\
             \\expandafter\\edef\\csname m\\the\\fc\\endcsname{{\\T}}\\expandafter\\fill\\fi}}\n\
             \\begin{{document}}\nA {word} paragraph.\\par\n\\def\\lim{{{fill}}}\n\
             \\measure\\measure\\measure\n\\kc=0 \\setbox1\\hbox{{\\kloop}}\n\\measure\n\\newpage\n\
             \\fill\nThe end.\n\\end{{document}}\n",
            "t".repeat(10_000)
        )
    };
    let env = [("FLASHTEX_BOXMEMO_NAMES", "measure")];
    let mut h = Host::start_env(&e, &dir, &env);
    let full = "TeX capacity exceeded, sorry [main memory size=5000000]";
    // from the format, the normal path: the step it runs out at
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("first", "10000"))],
        "cold",
    );
    assert!(!r.contains("without replays"), "{r}");
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    let at = log.find(full).expect("the scratch run runs out");
    let last: usize = log[..at]
        .split_whitespace()
        .rev()
        .find_map(|w| w.parse().ok())
        .expect("the last step's number");
    // a document that fits, for a complete run to go on from
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("second", "20"))],
        "it fits",
    );
    assert!(!r.contains("without replays"), "{r}");
    // an edit before the calls, and five steps more than fit: recorded,
    // replayed, ended near the end of main memory, and compiled again
    let fill = (last + 5).to_string();
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("third", &fill))],
        "the edit",
    );
    assert!(r.contains("again without replays"), "{r}");
    // the third piece: the replaying run ended without overflowing (its
    // drift is more than five steps), so it is not the second piece again
    assert!(r.contains(common::MEMORY_NEARLY), "{r}");
    assert!(!r.contains(common::MEMORY_RAN_OUT), "{r}");
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    assert!(log.contains(full), "{log}");
    // far from the limit again: no second compile, and replays back
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("fourth", "20"))],
        "it fits again",
    );
    assert!(!r.contains("without replays"), "{r}");
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("fifth", "20"))],
        "with replays",
    );
}

/// #2309 (the Commander's ruling on #2502's item 4): the near-limit check
/// applies to a pass that converged too. The edit puts a box of 150,000
/// kerns, dropped again at its group's end, on the first page: its words
/// stay variable-size memory (66 of the macros' worth, about 660,000, in
/// pdfTeX 1.40.29), so the macros that follow (100 fewer than the ones a
/// scratch run runs out at) leave less than an eighth of main memory where
/// the previous compile left more. The state is the same
/// after the page (the convergence test does not compare `lo_mem_max` and
/// `hi_mem_min`), so both passes of the edit's compile (the `.aux` line
/// changes with the word) converge with the previous run and keep its
/// later pages, and the run that finishes each one from the previous run's
/// last checkpoint ends with that run's room. The replayed `\measure`
/// calls make it a pass that replayed: the check now counts what the new
/// run took more by the convergence point, and the compile is made again
/// from the format without replays.
#[test]
fn a_converged_pass_that_replayed_and_ends_near_main_memorys_end_is_compiled_again() {
    converged_pass_near_main_memorys_end(
        "memory-near-converged",
        &[("FLASHTEX_BOXMEMO_NAMES", "measure")],
    );
}

/// (#2566) [`a_converged_pass_that_replayed_and_ends_near_main_memorys_end_is_compiled_again`]
/// with BOX-MEMO and D9 off: no call is replayed, and the old run's later
/// pages that the converged passes keep still ran with the room the
/// previous document left them, more than the edited one leaves (pdfTeX,
/// running the edited document, could stop in them). The compile is made
/// again from the format all the same; before, only a run that replayed
/// was.
#[test]
fn a_converged_pass_that_ends_near_main_memorys_end_is_compiled_again() {
    converged_pass_near_main_memorys_end(
        "memory-near-converged-no-replay",
        &[("FLASHTEX_BOXMEMO", "off"), ("FLASHTEX_INTRINSICS", "off")],
    );
}

/// (#2566) The first pass, from the format, ends within an eighth of main
/// memory's end with no debt; the second reads the `.aux` line that puts a
/// box of about 660,000 words on page 1 (as in the test above), converges,
/// and keeps the seventh page, whose macros pdfTeX then has no room for: a
/// scratch run stops there, as TeX Live's does. A debt any pass has asks
/// for the compile from the format, not only the first pass that came near.
#[test]
fn a_later_pass_that_converges_past_main_memorys_end_is_compiled_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |fill: usize| {
        format!(
            "\\documentclass{{article}}\n\\newcount\\kc \\newcount\\fc\n\
             \\def\\kloop{{\\ifnum\\kc<150000\\relax \\advance\\kc 1 \\kern0.1pt \\expandafter\\kloop\\fi}}\n\
             \\def\\T{{{}}}\n\\def\\lim{{{fill}}}\n\
             \\def\\fill{{\\ifnum\\fc<\\lim\\relax \\advance\\fc 1 \\message{{\\the\\fc}}\
             \\expandafter\\edef\\csname m\\the\\fc\\endcsname{{\\T}}\\expandafter\\fill\\fi}}\n\
             \\gdef\\flag{{0}}\n\\begin{{document}}\nPage one.\\par\n\
             \\immediate\\write\\csname @auxout\\endcsname{{\\gdef\\string\\flag{{1}}}}\n\
             \\ifnum\\flag=1 \\begingroup\\kc=0 \\setbox9\\hbox{{\\kloop}}\\endgroup\\fi\n\
             \\gdef\\flag{{0}}\\kc=0 \\newpage\n{}\\fill\nThe macros.\\newpage\nThe last page.\n\
             \\end{{document}}\n",
            "t".repeat(10_000),
            "A page.\\newpage\n".repeat(5),
        )
    };
    let full = "TeX capacity exceeded, sorry [main memory size=5000000]";
    let dir = e.dir.join("memory-near-later-pass");
    let start = |fill: usize| {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("doc.tex"), doc(fill)).unwrap();
        // (an earlier run's, with the page count: else the second pass
        // finds an `.aux` that was not there, and does not converge)
        let aux = "\\relax \n\\gdef \\@abspage@last{8}\n";
        std::fs::write(dir.join("doc.aux"), aux).unwrap();
    };
    // the step a scratch run without the box runs out at
    start(10_000);
    let mut c = Command::new(e.fmt.join("pdftex"));
    c.args(ARGS).current_dir(&dir);
    engine_env(&mut c, &e);
    c.stdin(Stdio::null()).stdout(Stdio::null());
    c.status().unwrap();
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    let at = log.find(full).expect("the scratch run runs out");
    let last: usize = log[..at]
        .split_whitespace()
        .rev()
        .find_map(|w| w.parse().ok())
        .expect("the last step's number");
    // 50 macros fewer: about 500,000 words of room without the box
    let fill = last - 50;
    start(fill);
    let no_replays = [("FLASHTEX_BOXMEMO", "off"), ("FLASHTEX_INTRINSICS", "off")];
    let mut h = Host::start_env(&e, &dir, &no_replays);
    let r = compile_and_check(&e, &mut h, &dir, &[], "the later pass");
    assert!(r.contains("in a converged compile: again"), "{r}");
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    assert!(log.contains(full), "{log}");
}

/// The tests of a converged pass near main memory's end, with the host's
/// environment `host_env`.
fn converged_pass_near_main_memorys_end(tag: &str, host_env: &[(&str, &str)]) {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join(tag);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, extra: bool, fill: &str| -> String {
        format!(
            "\\documentclass{{article}}\n\\newcount\\kc \\newcount\\fc\n\
             \\def\\klim{{20000}}\n\
             \\def\\kloop{{\\ifnum\\kc<\\klim\\relax \\advance\\kc 1 \\kern0.1pt \\expandafter\\kloop\\fi}}\n\
             \\def\\measure{{\\begingroup\\setbox0\\hbox{{\\kc=0 \\kloop}}\\global\\dimen1=\\wd0 \\endgroup}}\n\
             \\def\\T{{{}}}\n\
             \\def\\fill{{\\ifnum\\fc<\\lim\\relax \\advance\\fc 1 \\message{{\\the\\fc}}\
             \\expandafter\\edef\\csname m\\the\\fc\\endcsname{{\\T}}\\expandafter\\fill\\fi}}\n\
             \\begin{{document}}\nA {word} paragraph.\\par\n\
             \\immediate\\write\\csname @auxout\\endcsname{{\\string\\@gobble{{{word}}}}}\n\
             {}\
             \\def\\lim{{{fill}}}\n\
             \\measure\\measure\\measure\n\\kc=0 \\setbox1\\hbox{{\\kloop}}\n\\measure\n\
             \\fill\n\\newpage\nPage two.\\newpage\nPage three.\\newpage\nPage four.\n\
             \\end{{document}}\n",
            "t".repeat(10_000),
            if extra {
                "\\begingroup\\def\\klim{150000}\\kc=0 \\setbox9\\hbox{\\kloop}\\endgroup\n"
            } else {
                ""
            },
        )
    };
    let mut h = Host::start_env(&e, &dir, host_env);
    let full = "TeX capacity exceeded, sorry [main memory size=5000000]";
    // from the format: the step a scratch run runs out at
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("first", false, "10000"))],
        "cold",
    );
    assert!(!r.contains("without replays"), "{r}");
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    let at = log.find(full).expect("the scratch run runs out");
    let last: usize = log[..at]
        .split_whitespace()
        .rev()
        .find_map(|w| w.parse().ok())
        .expect("the last step's number");
    // 100 macros fewer (about 1,000,000 words of room at the end): below
    // 7/8, a complete run for the edit to converge with
    let fill = (last - 100).to_string();
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("tale", false, &fill))],
        "it fits",
    );
    assert!(!r.contains("without replays"), "{r}");
    // the edit: the calls replayed, the box's words taken, the
    // passes converged, and the compile made again
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("late", true, &fill))],
        "the edit",
    );
    assert!(r.contains("again without replays"), "{r}");
    assert!(r.contains(common::MEMORY_NEARLY), "{r}");
    assert!(!r.contains(common::MEMORY_RAN_OUT), "{r}");
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    assert!(!log.contains(full), "{log}");
    // without the box: below 7/8 again, no second compile
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("teal", false, &fill))],
        "it fits again",
    );
    assert!(!r.contains("without replays"), "{r}");
}

/// P4-EDIT-LATENCY: every converged compile adds a PDF-position correction
/// to each later checkpoint it keeps, and a restore of one of them applies
/// them all in order, rebuilding `rs_seen` once after the last. Letter
/// edits that converge in the middle, then edits near the end that restore
/// a checkpoint carrying all their corrections: every compile equals
/// scratch runs.
#[test]
fn a_restore_after_several_convergences_equals_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("relocs");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |middle: &str, end: &str| -> String {
        let mut s =
            String::from("\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n");
        for k in 0..6 {
            s.push_str(&format!(
                "\\section{{Part {k}}}\\label{{sec:{k}}}\nSee page~\\pageref{{sec:{}}}.\n\n",
                (k + 3) % 6
            ));
            for i in 0..10 {
                let word = match (k, i) {
                    (2, 4) => middle,
                    (5, 7) => end,
                    _ => "gamma",
                };
                s.push_str(&para(k * 10 + i, word));
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("gamma", "gamma"))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let mut converged = 0;
    for (i, w) in ["gammx", "gamma", "gammy", "gamma"].iter().enumerate() {
        let what = format!("middle edit {i}");
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(w, "gamma"))], &what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        if field(&r, "converged_at") != "null" {
            converged += 1;
        }
    }
    assert!(
        converged >= 2,
        "only {converged} of 4 middle edits converged"
    );
    for (w, what) in [("gammz", "end edit"), ("gamma", "end revert")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("gamma", w))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
    }
    compile_and_check(&e, &mut h, &dir, &[], "settle again");
}

/// P4-RESTART-PAGECOUNT (sweep D, min3-enumerate-only
/// `0:revert-after-interrupt`, then `1:label`): an interrupted compile is
/// abandoned by an edit before S₀, whose compile runs from scratch with a
/// new engine, whose checkpoint ids start again. The abandoned run's
/// restart point (its pages to be shipped again) was kept across that
/// cold run, and the next compile took it as a checkpoint of the new
/// engine: one before S₀ there (the longer preamble's restart points,
/// `FLASHTEX_TIMED_S`). That run restarted in the preamble and dropped S₀;
/// the compile after it failed with "restart point without a page count".
#[test]
fn an_abandoned_run_then_a_cold_run_keeps_no_stale_restart() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("abandoned-cold");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |preamble: usize, w: &str| {
        let mut d = String::from("\\documentclass{article}\n");
        d.push_str(&"\\relax\n".repeat(preamble));
        d.push_str("\\begin{document}\n");
        for i in 0..3 {
            d.push_str(&para(i, w));
        }
        d.push_str("\\end{document}\n");
        d
    };
    let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_TIMED_S", "0.0000001")]);
    for _ in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(0, "alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    // a body edit, interrupted after its page: paused with that page shipped
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    std::fs::write(dir.join("doc.tex"), doc(0, "beta")).unwrap();
    let r = h.cmd("compile-interrupt 1 1");
    assert!(r.contains("\"preempted\":true"), "not interrupted: {r}");
    // a longer preamble: the paused run is abandoned, and a run from scratch
    // takes more restart points before S₀ than the old engine had
    std::fs::write(reference.join("doc.tex"), doc(400, "alpha")).unwrap();
    std::fs::write(dir.join("doc.tex"), doc(400, "alpha")).unwrap();
    let r = h.cmd("compile");
    assert!(r.contains("\"mode\":\"cold\""), "not from scratch: {r}");
    check_against(&e, &dir, &reference, &r, "the longer preamble");
    for w in ["gamma", "delta", "alpha"] {
        let what = format!("then {w}");
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(400, w))], &what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
    }
}

/// BEAMER-V3: `scan_action` returns from a `user` action before it sets
/// the action's named flag, identifier, new-window flag and structure
/// identifier, so those keep what the node's memory held before; every
/// reader tests for `user` first. Beamer's navigation symbols are such
/// links (`/S/Named`), and their actions are still live at the next page
/// boundary; after an edit that moved the allocation they held other
/// leftovers than the old run's. The convergence test compared them, so a
/// deck re-typeset to its end after any such edit. The run converges now,
/// and every compile equals scratch runs. (Unix only: elsewhere no image
/// is kept, `fmtimage::Ident::of`.)
#[test]
fn beamer_navigation_actions_converge() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("useraction");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // beamer's default theme: every slide has the navigation symbols, whose
    // links are `user` actions (`/S/Named`), and no shading
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{beamer}\n\\begin{document}\n");
        for k in 0..12 {
            let w = if k == 1 { word } else { "omega" };
            s.push_str(&format!(
                "\\begin{{frame}}{{Frame {k}}}\nFrame {k} with the word {w}, and a sentence \
                 that wraps onto a second line of the slide.\n\\end{{frame}}\n"
            ));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("omega"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, what) in [
        ("ome ga", "a space in frame 1"),
        ("omega", "the revert"),
        ("omegb", "a letter replaced"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
    }
}

/// BEAMER-V3 review (negative case for #1446): a form made before the edited
/// word's page and shipped pages later, whose attributes hold the edited
/// word. Its `obj_xform_attr` token list differs between the runs until the
/// form is shipped (`delete_toks` frees and nulls it then), so the run may
/// not converge before the page that ships it, and every compile must equal
/// scratch runs.
#[test]
fn an_unwritten_form_whose_attributes_change_does_not_converge_early() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("xform-attr");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // one paragraph per page; the form is made on page 1 and shipped with
    // page 8, the first page that refers to it
    const SHIPS_WITH: usize = 8;
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        s.push_str(&para(0, "omega"));
        s.push_str(&format!(
            "\\setbox0\\hbox{{\\vrule width 2cm height 1mm}}%\n\
             \\pdfxform attr{{/FlashTeXWord ({word})}} 0\n\
             \\xdef\\late{{\\the\\pdflastxform}}\n\\clearpage\n"
        ));
        for k in 2..=14 {
            s.push_str(&para(k, "omega"));
            if k == SHIPS_WITH {
                s.push_str("\\noindent\\pdfrefxform\\late\\par\n");
            }
            s.push_str("\\clearpage\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, what) in [
        ("alphb", "the form's attribute"),
        ("alpha", "the revert"),
        ("alphc", "the attribute again"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let at = field(&r, "converged_at");
        if at != "null" {
            let at: usize = at.parse().unwrap();
            assert!(
                at >= SHIPS_WITH,
                "{what}: converged after page {at}, before the form shipped: {r}"
            );
        }
        // For the right reason: what kept each checkpoint before the form
        // shipped from converging is the attribute's tokens (the walk of
        // the form's `attr` chain), not a word the walk left uncompared.
        let before = diffs_before(&r, SHIPS_WITH);
        assert!(
            !before.is_empty(),
            "{what}: no checkpoint before the form shipped was tested: {r}"
        );
        for (p, why) in &before {
            assert!(
                why.contains("token differs") && why.contains("Chain"),
                "{what}: page {p} did not converge for another reason than the attribute ({why}): {r}"
            );
        }
    }
}

/// BEAMER-V3 review (negative case for #1448): a `user` link whose URI
/// holds the edited word, broken across a page: the action stays live on
/// `pdf_link_stack` past the page boundary, and the next page writes an
/// annotation with the same action again. The edit is a macro on page 1
/// that the link expands on page 2 and that is gone afterwards, so at the
/// checkpoint after page 2 the action's tokens are the only difference.
/// Comparing a `user` action's tokens must keep the run from converging
/// there (`converged_at` 2 would ship page 3's annotation with the old
/// URI); it converges once the link has ended, and every compile equals
/// scratch runs.
#[test]
fn a_user_link_whose_uri_changes_does_not_converge_early() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("useraction-uri");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        // without object streams, and with more resources than the PDF
        // writer's 16 KiB buffer after each page's annotations (pdftex.web
        // writes the resources dictionary last), so that no buffer still
        // holds the URI at a page's end
        let mut s = String::from("\\documentclass{article}\n\\pdfobjcompresslevel=0\n");
        s.push_str(&format!(
            "\\pdfpageresources{{/FlashTeXPad ({})}}\n\\begin{{document}}\n",
            "x".repeat(20_000)
        ));
        s.push_str(&format!("\\gdef\\uri{{https://example.invalid/{word}}}\n"));
        s.push_str(&para(0, "omega"));
        s.push_str("\\clearpage\n");
        for k in 1..4 {
            s.push_str(&para(k, "omega"));
        }
        s.push_str(
            "\\noindent\\pdfstartlink user{/Subtype/Link/A<</S/URI/URI(\\uri)>>}%\n\
             \\global\\let\\uri\\relax\n",
        );
        // about 75 lines: from page 2 into page 3
        for i in 0..75 {
            s.push_str(&format!(
                "Line {i} of the linked paragraph, long enough to fill a line. "
            ));
        }
        s.push_str("\\pdfendlink\\par\n\n");
        for k in 4..120 {
            s.push_str(&para(k, "omega"));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let mut converged = 0;
    for (word, what) in [
        ("alphb", "the URI"),
        ("alpha", "the revert"),
        ("alphc", "the URI again"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let at = field(&r, "converged_at");
        if at != "null" {
            let at: usize = at.parse().unwrap();
            assert!(
                at >= 3,
                "{what}: converged after page {at}, inside the link: {r}"
            );
            converged += 1;
        }
        // For the right reason: page 2's checkpoint differs in the action's
        // tokens (the walk of the `user` action), not in a word the walk
        // left uncompared.
        let before = diffs_before(&r, 3);
        assert!(
            before.iter().any(|(p, _)| *p == 2),
            "{what}: page 2's checkpoint was not tested: {r}"
        );
        for (p, why) in &before {
            assert!(
                why.contains("token differs") && why.contains("Tok"),
                "{what}: page {p} did not converge for another reason than the URI ({why}): {r}"
            );
        }
    }
    // the case reached the test past the link (else it proves nothing)
    assert!(converged >= 2, "only {converged} of 3 edits converged");
}

/// A letter typed before a link moves the link's `/Rect`, and the link's
/// annotation waits in the object stream being filled (pdfTeX's
/// `\pdfobjcompresslevel` 2) until 100 objects are in it. No state before
/// that stream is written equals the old run's, and the run used to test
/// at 1, 2, 4, 8, ... pages on, and after the stream was written it failed
/// still on the written stream's entries (`pdf_os_objoff`) until the next
/// stream held as many: 33 pages typeset for a letter on *Infinite
/// Descent* x2's page 60. Now it tests once, waits for the stream to be
/// written, and converges at the first page after; every compile equals
/// scratch runs.
#[test]
fn a_moved_link_converges_once_its_object_stream_is_written() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("objstm-link");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\usepackage{hyperref}\n\\pdfobjcompresslevel=2\n\
             \\begin{document}\n",
        );
        for k in 0..90 {
            let w = if k == 20 { word } else { "alpha" };
            s.push_str(&format!(
                "Paragraph {k} with the word {w} \\href{{https://example.invalid/{k}}}{{a link}} \
                 and enough text to fill a few lines of the page so that the document ships \
                 several pages; math $a^{k}+b$.\n\n"
            ));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, what) in [("alphaa", "a letter"), ("alpha", "deleted again")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let at: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        let before = diffs_before(&r, at);
        assert_eq!(
            before.len(),
            1,
            "{what}: one test before the stream is written: {r}"
        );
        assert!(
            before[0]
                .1
                .starts_with("the object stream being filled differs"),
            "{what}: {r}"
        );
    }
}

/// After a convergence `\end{document}` re-runs from the old run's last
/// page checkpoint: it reads back the `.aux` the pages wrote. When that
/// `.aux` is the one the old run's end read (a letter typed into a
/// paragraph), the end goes on from the old run's checkpoint inside it
/// instead (`end_kept`, with a timed checkpoint at almost every command,
/// taken in the end however far it is from the cursor: `Obs::in_end`);
/// when it is not (a section title, which the `.aux` holds for the table of
/// contents), the end re-runs. Every compile equals scratch runs (a kept
/// end over a changed `.aux` would miss LaTeX's "Label(s) may have
/// changed" in the log, and the `.toc` the end writes).
#[test]
fn the_end_goes_on_from_the_old_run_when_the_aux_is_the_same() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("end-kept");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, title: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n\\tableofcontents\n",
        );
        for k in 0..150 {
            if k % 10 == 0 {
                let t = if k == 30 { title } else { "Part" };
                s.push_str(&format!("\\section{{{t} {k}}}\\label{{sec:{k}}}\n"));
            }
            let w = if k == 5 { word } else { "alpha" };
            s.push_str(&format!(
                "Paragraph {k} with the word {w}\\label{{p:{k}}}, see page~\\pageref{{p:{}}} and \
                 section~\\ref{{sec:{}}}, with enough text to fill a few lines of the page.\n\n",
                (k * 7) % 150,
                (k / 10) * 10
            ));
        }
        s.push_str("\\end{document}\n");
        s
    };
    // (every command a timed checkpoint; retention keeps those within one
    // page of the cursor, and the end is pages away from the edit)
    let mut h = Host::start_env(
        &e,
        &dir,
        &[("FLASHTEX_TIMED_S", "0.0000001"), ("FLASHTEX_DENSE", "1")],
    );
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("alpha", "Part"))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, title, kept, what) in [
        // (the end re-runs after the cold run, and takes its checkpoints)
        ("alphxa", "Part", None, "a letter"),
        ("alpha", "Part", Some(true), "the letter deleted"),
        // (the `.aux` differs: the end re-runs; a later pass may keep it)
        ("alpha", "Prat", None, "a section title"),
        ("alpha", "Part", None, "the title back"),
        // (its second pass ran the end without a jump, taking no checkpoint
        // there: the next end re-runs once)
        ("alphxa", "Part", None, "a letter again"),
        ("alpha", "Part", Some(true), "the letter deleted again"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word, title))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        if let Some(k) = kept {
            assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
            assert_eq!(field(&r, "end_kept"), k.to_string(), "{what}: {r}");
        }
    }
}

/// LaTeX's tagging writes the structure of the whole document as raw objects
/// at the very end, with no line read in between, and reads the date of a
/// style sheet it attaches. The kept end (`end_kept`) goes on from after
/// those objects (`Globals::note_raw_object`), and a date read is no
/// obstacle while the file's time is what the old run read. Once the time
/// moves, or the text has another page, the end re-runs. Every compile
/// equals scratch runs, the PDF byte for byte.
#[test]
fn the_kept_end_goes_on_after_the_objects_written_at_the_end() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("end-objects");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    const OBJECTS: usize = 300;
    let doc = |word: &str, extra: usize| -> String {
        let mut s = format!(
            "\\documentclass{{article}}\n\\newcount\\objs\\newcount\\root\n\
             \\pdfobj reserveobjnum\\root=\\pdflastobj\n\
             \\pdfcatalog{{/Things \\the\\root\\space 0 R}}\n\
             \\def\\one{{\\advance\\objs 1 \\immediate\\pdfobj{{<</N \\the\\objs\\space\
             /Of (\\pdffilemoddate{{style.css}})/Page \\the\\value{{page}}>>}}\\ifnum\\objs<{OBJECTS} \
             \\expandafter\\one\\fi}}\n\
             \\AddToHook{{enddocument/end}}{{\\one\\immediate\\pdfobj useobjnum\\root\
             {{<</Last \\the\\pdflastobj\\space 0 R>>}}}}\n\\begin{{document}}\n"
        );
        for k in 0..60 + extra {
            let w = if k == 5 { word } else { "alpha" };
            s.push_str(&para(k, w));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let css = dir.join("style.css");
    std::fs::write(&css, "p { color: black }\n").unwrap();
    let date = |t: u64| {
        let f = std::fs::File::options().write(true).open(&css).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(t))
            .unwrap();
    };
    date(1_600_000_000);
    // (every command a timed checkpoint, as above, and none where a page is
    // built: one may stand after the objects here, where a paper has none)
    let err = dir.with_extension("err");
    let mut h = Host::start_full(
        &e,
        &dir,
        &[],
        &[
            ("FLASHTEX_TIMED_S", "0.0000001"),
            ("FLASHTEX_DENSE", "1"),
            ("FLASHTEX_SEGMENT_S", "off"),
            ("FLASHTEX_INCR_DEBUG", "1"),
        ],
        Stdio::from(std::fs::File::create(&err).unwrap()),
    );
    // How many checkpoints of the old run's end the last compile that
    // converged went on after; 0 where the end re-ran.
    let skipped = || -> usize {
        let log = std::fs::read_to_string(&err).unwrap();
        let l = log.lines().rfind(|l| l.starts_with("[incr] the end "));
        let l = l.unwrap_or_else(|| panic!("no end: {log}"));
        let ids = l
            .strip_prefix("[incr] the end goes on from the old run's ")
            .and_then(|r| r.split_once(", not "));
        ids.map_or(0, |(new, old)| {
            new.parse::<usize>().unwrap() - old.parse::<usize>().unwrap()
        })
    };
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha", 0))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, extra, time, objects, what) in [
        // (what the end took in the cold run depends on its length)
        ("alphxa", 0, 0, None, "a letter"),
        ("alpha", 0, 0, Some(true), "the letter deleted"),
        ("alphxa", 0, 0, Some(true), "the letter again"),
        ("alpha", 0, 1_600_000_100, Some(false), "the sheet touched"),
        ("alphxa", 0, 0, Some(true), "a letter after it"),
        ("alphxa", 40, 0, None, "more pages at the end"),
        ("alpha", 40, 0, None, "a letter before them"),
        ("alphxa", 40, 0, Some(true), "the letter back"),
    ] {
        if time != 0 {
            date(time);
        }
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word, extra))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        if let Some(objects) = objects {
            assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
            assert_eq!(field(&r, "end_kept"), objects.to_string(), "{what}: {r}");
            let n = skipped();
            assert_eq!(n >= OBJECTS, objects, "{what}: {n} skipped: {r}");
        }
    }
}

/// Lane fuzz-4 (tagged-paper's xref, 3 in ~50k fuzz compiles): pdfTeX takes
/// an object stream's number from `sys_obj_ptr` and leaves `obj_ptr` behind
/// it until the next object is made. When every member of the stream had
/// its number before the stream began (LaTeX's tagging writes the structure
/// elements it numbered while typesetting), the stream is written with its
/// row past `obj_ptr`. The kept end (`end_kept`) went on from a checkpoint
/// taken there, and the position corrections, which walked the rows up to
/// `obj_ptr`, left that stream's offset where the old run wrote it: the
/// xref entry stood the edit's delta too early. The end here writes 100
/// objects numbered in the preamble into a stream of their own (first
/// filling the stream in progress with fresh objects, found by the number a
/// stream start skips), then a stream object, whose timed checkpoint is
/// taken with the row past `obj_ptr`. Every compile equals scratch runs.
#[test]
fn an_object_stream_numbered_past_obj_ptr_moves_with_the_kept_end() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("end-objstm-past-ptr");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\pdfcompresslevel=0 \\pdfobjcompresslevel=2\n\
             \\newcount\\n \\newcount\\prev \\newcount\\gap\n\
             \\def\\res{\\advance\\n 1 \\pdfobj reserveobjnum\
             \\expandafter\\xdef\\csname R\\the\\n\\endcsname{\\the\\pdflastobj}\
             \\ifnum\\n<101 \\expandafter\\res\\fi}\n\\res\n\
             \\def\\fresh{\\pdfobj reserveobjnum\\gap=\\pdflastobj\
             \\advance\\gap-\\prev \\prev=\\pdflastobj\
             \\immediate\\pdfobj useobjnum\\prev{<</F \\the\\prev>>}}\n\
             \\def\\sync{\\fresh\\ifnum\\gap=2 \\n=1 \\expandafter\\fillup\\else\\expandafter\\sync\\fi}\n\
             \\def\\fillup{\\advance\\n 1 \\fresh\\ifnum\\n<99 \\expandafter\\fillup\\fi}\n\
             \\def\\mine{\\advance\\n 1 \\immediate\\pdfobj useobjnum\\csname R\\the\\n\\endcsname\
             {<</R \\the\\n>>}\\ifnum\\n<100 \\expandafter\\mine\\fi}\n\
             \\AddToHook{enddocument/end}{\\pdfobj reserveobjnum\\prev=\\pdflastobj\
             \\immediate\\pdfobj useobjnum\\prev{<<>>}\\sync\\n=0 \\mine\
             \\immediate\\pdfobj useobjnum\\csname R101\\endcsname stream{x}\\relax\\relax}\n\
             \\begin{document}\n",
        );
        for k in 0..40 {
            s.push_str(&para(k, if k == 5 { word } else { "alpha" }));
        }
        s.push_str("\\end{document}\n");
        s
    };
    // (every command a timed checkpoint, the raw objects of the end too)
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_TIMED_S", "0.0000001"),
            ("FLASHTEX_DENSE", "1"),
            ("FLASHTEX_SEGMENT_S", "off"),
        ],
    );
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (word, kept, what) in [
        // (the end re-runs after the cold run, and takes its checkpoints)
        ("alphxa", None, "a letter"),
        ("alpha", Some(true), "the letter deleted"),
        ("alphxa", Some(true), "the letter again"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        if let Some(k) = kept {
            assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
            assert_eq!(field(&r, "end_kept"), k.to_string(), "{what}: {r}");
        }
    }
}

/// Review of #2859: after a run stopped at the requested page and kept by
/// the next compile (`settle_paused`), the run that converges with it goes
/// on to the rest of the document, not to `\end{document}` alone. It took a
/// checkpoint at every timed point of every remaining page there (`in_end`,
/// meant for the end) and merged them away at once: the cost lane
/// COLD-OPEN removed. Now only a run after a finished one takes them.
#[test]
fn the_rest_after_a_kept_paused_run_takes_no_end_checkpoints() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("end-after-paused");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |first: bool, word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        if first {
            s.push_str("An extra first paragraph that moves every later line down.\n\n");
        }
        for k in 0..120 {
            let w = if k == 2 { word } else { "alpha" };
            s.push_str(&format!(
                "Paragraph {k} with the word {w}, and enough text after it to fill a few \
                 lines of the page, so that the document runs to several pages.\n\n"
            ));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start_env(
        &e,
        &dir,
        &[("FLASHTEX_TIMED_S", "0.0000001"), ("FLASHTEX_DENSE", "1")],
    );
    for k in 0..3 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc(false, "alpha"))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 2 {
            break;
        }
    }
    // a paragraph before the rest, stopped at page 2: paused
    std::fs::write(dir.join("doc.tex"), doc(true, "alpha")).unwrap();
    let first = h.cmd("compile 2");
    assert!(first.contains("\"paused\":true"), "the paragraph: {first}");
    // a letter, converging with the kept paused run
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc(true, "alphx"))],
        "a letter",
    );
    assert_ne!(field(&r, "converged_at"), "null", "a letter: {r}");
    // (94 with the rule, 246 without it on four remaining pages)
    let taken: usize = r
        .split("\"ck_stats\":{\"checkpoints\":")
        .nth(1)
        .and_then(|s| s.split([',', '}']).next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no checkpoint count: {r}"));
    assert!(
        taken < 170,
        "{taken} checkpoints taken after the kept paused run: {r}"
    );
}

/// BEAMER-V3 review: a document whose first (cold) compile stops with an
/// error (`\pdfstartlink` in vertical mode) leaves the same log, aux and
/// (no) PDF as a scratch run.
#[test]
fn an_erroring_cold_compile_equals_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("cold-error");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // pages shipped before the error, with hyperref (its .aux and .out)
    let doc = |preamble: &str, link: &str| -> String {
        let mut s = format!(
            "\\documentclass{{article}}\n\\usepackage{{hyperref}}\n{preamble}\\begin{{document}}\n"
        );
        for k in 0..40 {
            s.push_str(&para(k, "omega"));
            if k == 20 {
                s.push_str(link);
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let bad = "\\pdfstartlink user{/S/URI/URI(x)}\\pdfendlink\n";
    let mut h = Host::start(&e, &dir);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("", bad))],
        "the first compile",
    );
    compile_and_check(&e, &mut h, &dir, &[], "again");
    for k in 0..3 {
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("", ""))],
            &format!("fixed {k}"),
        );
    }
    // a preamble edit and the error together: a cold compile that fails
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("\\relax\n", bad))],
        "cold and failing",
    );
    // (from the format, or -- PREAMBLE-FAST -- from a checkpoint before S₀
    // inside hyperref, before the edited line was read)
    assert!(
        r.contains("\"mode\":\"cold\"") || field(&r, "restart_preamble") == "true",
        "not a compile from before S₀: {r}"
    );
    let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
    assert!(
        log.contains("\\pdfstartlink cannot be used in vertical mode"),
        "{log}"
    );
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("\\relax\n", ""))],
        "fixed again",
    );
}

/// P6-HYPEROPT: `link(temp_head)` is left pointing at whatever list it
/// last held (a paragraph's line, inline math's translated hlist), and
/// nothing reads it before writing it again, so the convergence test does
/// not follow it (`crate::iso`, `roots`). It used to: after a one-letter
/// edit the old and new runs had different nodes there, page after page
/// (the edit moved where later nodes were allocated), so a keystroke in
/// the middle of this document (tools/incr-bench's plain-N kind: amsmath,
/// inline math in every paragraph, a display every sixth) re-typeset many
/// pages instead of converging on the page after the edited one. Every
/// compile equals scratch runs.
#[test]
fn a_stale_temp_head_does_not_block_convergence() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("temp-head");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    const WORDS: [&str; 30] = [
        "lorem",
        "ipsum",
        "dolor",
        "sit",
        "amet",
        "consectetur",
        "adipiscing",
        "elit",
        "sed",
        "do",
        "eiusmod",
        "tempor",
        "incididunt",
        "ut",
        "labore",
        "et",
        "dolore",
        "magna",
        "aliqua",
        "enim",
        "ad",
        "minim",
        "veniam",
        "quis",
        "nostrud",
        "exercitation",
        "ullamco",
        "laboris",
        "nisi",
        "aliquip",
    ];
    let doc = |edit: &str| -> String {
        let mut s = String::from(
            "\\documentclass[11pt]{article}\n\\usepackage[margin=1in]{geometry}\n\
             \\usepackage{amsmath}\n\\begin{document}\n",
        );
        for k in 0..150usize {
            let w: Vec<&str> = (0..90)
                .map(|j| WORDS[(k * 7 + j * j * 3 + j) % 30])
                .collect();
            let (a, b) = w.split_at(45);
            let first = if k == 60 { edit } else { "" };
            s.push_str(&format!(
                "Text{first} {} with $x_{{{}}}^2+\\frac{{a}}{{b}}=\\sum_{{i=1}}^n c_i$ {}.\n\n",
                a.join(" "),
                k % 17,
                b.join(" ")
            ));
            if k % 6 == 5 {
                s.push_str(&format!(
                    "\\begin{{equation}}\\int_0^\\infty e^{{-x^2}}\\,dx=\
                     \\frac{{\\sqrt\\pi}}{{2}}+{k}\\end{{equation}}\n\n"
                ));
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(""))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // (letters the text uses elsewhere: a glyph used nowhere else changes
    // `pdf_char_used`, which a removal never converges past)
    for (edit, what) in [("x", "a letter"), ("", "the revert"), ("xa", "two letters")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(edit))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let restart: usize = field(&r, "restart_pages").parse().unwrap();
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        assert!(
            conv <= restart + 4,
            "{what}: converged after page {conv}, restarted after {restart}: {r}"
        );
    }
}

/// Lane COLD-OPEN: `info(end_span)` is left pointing at the preamble of
/// the last alignment with a spanned entry (`fin_align`), freed since, and
/// nothing reads it before writing it again, so the convergence test does
/// not compare it (`crate::iso`). It did: after an edit before such tables
/// the runs had their preambles at different places, and the test failed
/// until a later table happened to put one where the old run had. Every
/// page here has a `\multicolumn`; a few-word edit converges within a few
/// pages. Every compile equals scratch runs.
#[test]
fn a_stale_end_span_does_not_block_convergence() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("end-span");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |edit: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for i in 0..80 {
            s.push_str(&para(i, if i == 10 { edit } else { "lorem" }));
            if i % 3 == 0 {
                s.push_str(&format!(
                    "\\begin{{tabular}}{{lcr}}\na & b{i} & c\\\\\n\
                     \\multicolumn{{2}}{{c}}{{a wide spanned entry {i}}} & d\\\\\n\
                     e & \\multicolumn{{2}}{{l}}{{another span}}\\\\\n\\end{{tabular}}\n\n"
                ));
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("lorem"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (edit, what) in [
        ("lorem ipsum dolor", "three words"),
        ("lorem", "the revert"),
        ("lorem lorem", "a word"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(edit))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let restart: usize = field(&r, "restart_pages").parse().unwrap();
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        assert!(
            conv <= restart + 4,
            "{what}: converged after page {conv}, restarted after {restart}: {r}"
        );
    }
}

/// #1502: a lookup the old run makes after the convergence point and whose
/// answer is different now (`\IfFileExists` of a file that appeared with
/// the edit) must not be skipped. The restart point is the edit (before
/// the lookup), and the convergence test did not look at the old run's
/// later lookups: the run converged on the page after the edit and kept
/// the old run's "MISSING FILE" page (found by the review of #1495-#1498).
/// Every compile equals scratch runs.
#[test]
fn a_later_lookup_whose_answer_changed_blocks_convergence() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("later-lookup");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |w: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for i in 0..120 {
            s.push_str(&para(i, if i == 10 { w } else { "lorem" }));
            if i == 80 {
                s.push_str(
                    "\\IfFileExists{extra-probe.tex}{\\input{extra-probe.tex}}{MISSING FILE}\n\n",
                );
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("lorem"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // (the same letters: the fonts' used characters stay the same)
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[
            ("doc.tex", &doc("lorme")),
            ("extra-probe.tex", "THE EXTRA FILE IS HERE.\n"),
        ],
        "an edit and a new file a later page looks for",
    );
    std::fs::remove_file(dir.join("extra-probe.tex")).unwrap();
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("lorem"))],
        "the revert and the file gone",
    );
}

/// #1502 (low, probed: not a bug, kept as a guard). After a convergence
/// the journal is the new run's reads up to the convergence point, then the
/// old run's after it, and the re-run of `\end{document}` cuts it at its
/// restart point's counts (`truncate_journal(&jn, rec_last.reads)`). Those
/// counts are in the spliced numbering: `redo_to_remapped` shifts every
/// kept record by the journal's length now minus the old run's at the
/// convergence point. Here the edit adds five whole-file reads (each in a
/// group, so it leaves no state) before the convergence point, the new run
/// has 14 journal entries more there, and the run converges; `tail.tex`,
/// read once pages later, stays in the journal, so an edit of it alone is
/// seen. Every compile equals scratch runs.
#[test]
fn a_spliced_journal_keeps_the_files_read_before_the_end() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("spliced-journal");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |extra: bool| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for i in 0..200 {
            let p = para(i, "lorem");
            if i == 10 && extra {
                // on the paragraph's own line: no input line moves
                s.push_str(p.trim_end());
                s.push_str(
                    &" \\begingroup\\toks0=\\expandafter{\\pdfmdfivesum file{doc.tex}}\\endgroup"
                        .repeat(5),
                );
                s.push_str("\n\n");
            } else {
                s.push_str(&p);
            }
            if i == 150 {
                // the primitive: one open of the file (LaTeX's `\input`
                // tests for it first, a second journal entry)
                s.push_str("\\csname @@input\\endcsname tail.tex\n\n");
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[
                ("doc.tex", &doc(false)),
                ("tail.tex", "The tail, first version.\n"),
            ],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc(true))],
        "more files read before the convergence point",
    );
    assert_ne!(field(&r, "converged_at"), "null", "{r}");
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("tail.tex", "The tail, second version.\n")],
        "an edit of the last page's file alone",
    );
}

/// #1502 (review of #1507): the same lookup made twice, early and pages
/// later. The journal kept a lookup only at its first occurrence, so the
/// convergence test saw no changed lookup after the early one and kept the
/// old run's later page, which had looked the file up when it was missing.
/// For every kind of lookup a page can make -- `\pdffilesize`,
/// `\pdffilemoddate`, `\pdfmdfivesum file`, `\IfFileExists` with `\input`,
/// `\openin` -- the file appears with an edit before both lookups, goes
/// again with the revert, and appears once more with no edit: every compile
/// equals scratch runs.
#[test]
fn a_repeated_lookup_whose_answer_changed_blocks_convergence() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    const F: &str = "extra-probe.tex";
    let kinds: [(&str, &str, &str); 5] = [
        (
            "size",
            "\\begingroup\\edef\\x{\\pdffilesize{extra-probe.tex}}\\endgroup",
            "[size \\pdffilesize{extra-probe.tex}]",
        ),
        (
            "mtime",
            "\\begingroup\\edef\\x{\\pdffilemoddate{extra-probe.tex}}\\endgroup",
            "[date \\pdffilemoddate{extra-probe.tex}]",
        ),
        (
            "md5",
            "\\begingroup\\edef\\x{\\pdfmdfivesum file{extra-probe.tex}}\\endgroup",
            "[md5 \\pdfmdfivesum file{extra-probe.tex}]",
        ),
        (
            "iffileexists",
            "\\IfFileExists{extra-probe.tex}{}{}",
            "\\IfFileExists{extra-probe.tex}{\\input{extra-probe.tex}}{MISSING FILE}",
        ),
        (
            "openin",
            "\\openin15=extra-probe.tex \\ifeof15 \\else\\closein15 \\fi",
            "\\openin15=extra-probe.tex \\ifeof15 NO FILE\\else THERE\\closein15 \\fi",
        ),
    ];
    for (kind, early, late) in kinds {
        let dir = e.dir.join(format!("repeated-lookup-{kind}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = |w: &str| -> String {
            let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
            for i in 0..120 {
                s.push_str(&para(i, if i == 10 { w } else { "lorem" }));
                if i == 5 {
                    s.push_str(early);
                    s.push_str("\n\n");
                }
                if i == 80 {
                    s.push_str(late);
                    s.push_str("\n\n");
                }
            }
            s.push_str("\\end{document}\n");
            s
        };
        let mut h = Host::start(&e, &dir);
        for k in 0..4 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("lorem"))], "settle");
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        // (the same letters: the fonts' used characters stay the same)
        let what = format!("{kind}: an edit and the file appearing");
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("lorme")), (F, "THE EXTRA FILE IS HERE.\n")],
            &what,
        );
        std::fs::remove_file(dir.join(F)).unwrap();
        let what = format!("{kind}: the revert and the file gone");
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("lorem"))], &what);
        let what = format!("{kind}: the file appearing, no edit");
        compile_and_check(&e, &mut h, &dir, &[(F, "THE EXTRA FILE IS HERE.\n")], &what);
    }
}

/// #1514 (the re-review of #1507): the same as
/// `a_later_lookup_whose_answer_changed_blocks_convergence`, but the file
/// appears while the edit's compile is preempted. The next compile
/// continues the stopped run (nothing it has read changed), which had
/// checked the old run's lookups when the file was still missing: it
/// converged on the page after the edit and kept the old run's "MISSING
/// FILE" page, and the compile after it said `unchanged`. For a lookup
/// by `\IfFileExists` and by `\pdffilesize`, and then for the file going
/// again with the revert, every compile equals scratch runs.
#[test]
fn a_lookup_whose_answer_changed_during_a_preempted_run_blocks_convergence() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    const F: &str = "extra-probe.tex";
    let kinds: [(&str, &str); 2] = [
        (
            "iffileexists",
            "\\IfFileExists{extra-probe.tex}{\\input{extra-probe.tex}}{MISSING FILE}",
        ),
        ("size", "[size \\pdffilesize{extra-probe.tex}]"),
    ];
    for (kind, late) in kinds {
        let dir = e.dir.join(format!("preempted-lookup-{kind}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = |w: &str| -> String {
            let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
            for i in 0..200 {
                s.push_str(&para(i, if i == 10 { w } else { "lorem" }));
                if i == 160 {
                    s.push_str(late);
                    s.push_str("\n\n");
                }
            }
            s.push_str("\\end{document}\n");
            s
        };
        let mut h = Host::start(&e, &dir);
        for k in 0..4 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("lorem"))], "settle");
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        // A control: a file nothing looks up appears while the compile is
        // stopped. The continued run still converges (the `.aux` it is
        // rewriting itself is not taken as changed).
        std::fs::write(dir.join("doc.tex"), doc("lorme")).unwrap();
        let r = h.cmd("compile-interrupt 1 2");
        assert!(r.contains("\"preempted\":true"), "{kind}: not stopped: {r}");
        std::fs::write(dir.join("unrelated.txt"), "nobody reads this\n").unwrap();
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let r2 = h.cmd("compile");
        check_against(
            &e,
            &dir,
            &reference,
            &r2,
            &format!("{kind}: an unrelated file"),
        );
        assert_eq!(field(&r2, "mode"), "\"continued\"", "{kind}: {r2}");
        assert_ne!(field(&r2, "converged_at"), "null", "{kind}: {r2}");
        std::fs::remove_file(dir.join("unrelated.txt")).unwrap();
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("lorem"))],
            "the revert",
        );
        for (step, (word, file)) in [("lorme", true), ("lorem", false)].into_iter().enumerate() {
            // the edit's compile is preempted after two pages, then the
            // file appears (or goes)
            std::fs::write(dir.join("doc.tex"), doc(word)).unwrap();
            let r = h.cmd("compile-interrupt 1 2");
            assert!(
                r.contains("\"preempted\":true"),
                "{kind} {step}: not stopped: {r}"
            );
            if file {
                std::fs::write(dir.join(F), "THE EXTRA FILE IS HERE.\n").unwrap();
            } else {
                std::fs::remove_file(dir.join(F)).unwrap();
            }
            let reference = dir.with_extension("ref");
            copy_dir(&dir, &reference);
            let r2 = h.cmd("compile");
            eprintln!("{kind} {step}: {}", &r2[..r2.len().min(300)]);
            let what = format!("{kind} {step}: the file changed during a preempted compile");
            check_against(&e, &dir, &reference, &r2, &what);
            // and the next compile, with nothing changed, keeps it
            copy_dir(&dir, &reference);
            let r3 = h.cmd("compile");
            let what = format!("{kind} {step}: the compile after it");
            check_against(&e, &dir, &reference, &r3, &what);
        }
    }
}

/// P6-HYPEROPT: DESIGN.md §5.3's barriers "block reuse past the point where
/// they are read". A document that writes a file through its body and reads
/// it back near its end, after a `\write18` (imakeidx's `\index` entries,
/// makeindex at `\printindex`, then its `.ind`: the 592-page *Infinite
/// Descent*, docs/evidence/infdesc-2026-10-03), never converged after an
/// edit, because the old run read both later: every keystroke re-typeset
/// the book from the edit to its end. Now the run converges, keeps the old
/// run's pages up to the last page checkpoint before the first of them,
/// and runs on live from there, which re-does both. Every compile equals
/// scratch runs.
#[test]
fn a_late_barrier_keeps_the_pages_before_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("late-barrier");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\newwrite\\idx\n\\begin{document}\n\
             \\immediate\\openout\\idx=\\jobname.idx\n",
        );
        for i in 0..150 {
            s.push_str(&para(i, if i == 10 { word } else { "lorem" }));
            if i % 10 == 0 {
                s.push_str(&format!("\\immediate\\write\\idx{{Entry {i}.}}\n"));
            }
        }
        s.push_str(
            "\\immediate\\closeout\\idx\n\
             \\immediate\\write18{kpsewhich no-such-file.xyz}\n\
             \\clearpage\\input{\\jobname.idx}\n\\end{document}\n",
        );
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("lorem"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // (the same letters: the fonts' used characters stay the same)
    for (word, what) in [("lorme", "an edit on page 2"), ("lorem", "the revert")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence before the barrier: {r}"));
        let kept: usize = field(&r, "rerun_from")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no live run from before the barrier: {r}"));
        let pages: usize = field(&r, "pages").parse().unwrap();
        // the pages up to the barrier are the old run's; the last ones (the
        // `\write18` and the read of the written file) were re-typeset
        assert!(conv < kept && kept < pages, "{what}: {r}");
    }
}

/// AUDIT-CKPT: the old run's external effects come back with the old run.
/// A pass whose `.aux` changed re-reads the `.aux` alone from the `.aux`
/// point and goes back to the old run (`Session::aux_patch`: a restore,
/// then `reattach_pending`). The restore cut the external effects list to
/// the `.aux` point's count, and the reattach did not put the old run's
/// later ones back, so the pass, which converged before the `\write18`,
/// and the next compile took the old run to have made fewer external
/// effects than it had (`old_effects_end`). That compile's edit, before
/// the command, converged before it too, and kept the old run's pages past
/// it: a barrier (DESIGN.md §5.3) not seen. The command (makeindex) makes
/// `t.ind` from the `t.idx` the edited paragraph writes, and a later page
/// reads it, so a page kept past the command shows the old word.
#[test]
fn a_barrier_after_an_aux_patch_still_blocks_reuse() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("fx-after-aux");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, val: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\newwrite\\tw\n\
             \\renewenvironment{theindex}{\\def\\item{Item: }}{}\n\\begin{document}\n",
        );
        for i in 0..200 {
            s.push_str(&para(i, if i == 60 { word } else { "lorem" }));
            match i {
                // a value from the `.aux`, used once and then forgotten: the
                // `.aux` pass after it changes converges pages before the
                // command
                5 => s.push_str("Aux: [\\csname auxval\\endcsname]\\gdef\\auxval{}\n\n"),
                // the edited word goes to `t.idx`, which a restricted
                // `\write18` (makeindex) makes `t.ind` of, read pages later
                60 => s.push_str(&format!(
                    "\\immediate\\openout\\tw=t.idx \
                     \\immediate\\write\\tw{{\\string\\indexentry{{{word}\\string\\typeout{{INDEX {word}}}}}{{1}}}}\
                     \\immediate\\closeout\\tw\n\n"
                )),
                150 => s.push_str("\\immediate\\write18{makeindex -q -o t.ind t.idx}\n\n"),
                152 => s.push_str("Index: \\input{t.ind}\n\n"),
                195 => s.push_str(&format!(
                    "\\makeatletter\\immediate\\write\\@auxout{{\\gdef\\string\\auxval{{{val}}}}}\
                     \\makeatother\n\n"
                )),
                _ => {}
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("lorem", "1"))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // the value written to the `.aux` near the end changes: the next pass
    // re-reads the `.aux` alone (the patch) and converges after its use
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("lorem", "2"))],
        "an .aux value",
    );
    // an edit before the command converges before it: the command is a
    // barrier still, so it runs again on the new `t.idx`
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("lorme", "2"))],
        "an edit before the command",
    );
}

/// A file written through the body and read back at the end, opened at
/// `\begin{document}` (*Infinite Descent*'s hints and solutions: `\hint`s
/// written to `\jobname.hnt` in every chapter, `\input` in the appendix).
/// `word` is in paragraph 30, `hint` in the hint written at paragraph 60,
/// `tail` in paragraph 145, after the read.
fn hints_doc(word: &str, hint: &str, tail: &str) -> String {
    let mut s = String::from(
        "\\documentclass{article}\n\\newwrite\\hnt\n\
         \\AtBeginDocument{\\immediate\\openout\\hnt=\\jobname.hnt}\n\\begin{document}\n",
    );
    for i in 0..140 {
        s.push_str(&para(i, if i == 30 { word } else { "lorem" }));
        if i % 20 == 0 {
            let h = if i == 60 { hint } else { "lorem" };
            s.push_str(&format!("\\immediate\\write\\hnt{{Hint {i}: {h}.}}\n"));
        }
    }
    s.push_str("\\immediate\\closeout\\hnt\n\\clearpage\\input{\\jobname.hnt}\n\n");
    for i in 140..150 {
        s.push_str(&para(i, if i == 145 { tail } else { "lorem" }));
    }
    s.push_str("\\end{document}\n");
    s
}

/// A compile with page `stop` requested first (the viewport: the app's
/// request), continued (`finish`) when it stopped there, checked against
/// scratch runs: the report of each.
fn paused_then_finished(
    e: &Env,
    h: &mut Host,
    dir: &Path,
    text: &str,
    stop: usize,
    what: &str,
) -> (String, String) {
    std::fs::write(dir.join("doc.tex"), text).unwrap();
    let reference = dir.with_extension("ref");
    copy_dir(dir, &reference);
    let first = h.cmd(&format!("compile {stop}"));
    // (a run that converged before the page, or restarted after it, did
    // not stop)
    let r = if first.contains("\"paused\":true") {
        h.cmd("finish")
    } else {
        first.clone()
    };
    check_against(e, dir, &reference, &r, what);
    (first, r)
}

/// A run stopped at the requested page and continued compared the old
/// run's journal with the files again (#1514), and took a file it writes
/// itself and reads back later, opened before the restart (the hints of
/// *Infinite Descent*), for a changed input: on disk it held the stopped
/// run's part so far. The old run "read the changed file later", so no
/// test after the edited page could pass, and every keystroke re-typeset
/// the book to its end. Now such a file is the stopped run's own output,
/// and the old run's read of it is no change. Where the file holds the
/// same bytes in both runs at the convergence point, the old run's read of
/// it is kept too (`written_same`): the run converges and keeps the old
/// run's pages to the end (i). Where it does not (an edit inside a hint,
/// ii), the read is a barrier (a file one of the runs writes): the run
/// keeps the old run's pages before the read and runs on live from there.
/// Every compile equals scratch runs, when the edit leaves the hints alone
/// (i), changes what is written to them (ii), lies after the read (iii),
/// and when a second keystroke comes before the first compile is continued
/// (iv).
#[test]
fn a_file_written_and_read_back_converges_after_a_stopped_run() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("hints");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = hints_doc("lorem", "lorem", "lorem");
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // (i) an edit that leaves the written file alone: converges, and keeps
    // the old run's pages to the end, the read of the file too, which holds
    // the same bytes in both runs (the same letters: the fonts' used
    // characters stay the same)
    for (word, what) in [
        ("lorme", "(i) an edit on page 2"),
        ("lorem", "(i) its revert"),
    ] {
        let doc = hints_doc(word, "lorem", "lorem");
        let (first, r) = paused_then_finished(&e, &mut h, &dir, &doc, 2, what);
        assert!(
            first.contains("\"paused\":true"),
            "{what}: not stopped: {first}"
        );
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence before the read: {r}"));
        assert!(
            conv <= 3 && field(&r, "rerun_from") == "null",
            "{what}: re-typeset from the read of the unchanged hints: {r}"
        );
    }
    // (ii) an edit of what is written: converges, keeps the old run's pages
    // up to the read, and typesets the pages from there again from the new
    // hints
    for (hint, what) in [
        ("lorme", "(ii) an edit of a hint"),
        ("lorem", "(ii) its revert"),
    ] {
        let doc = hints_doc("lorem", hint, "lorem");
        let (_, r) = paused_then_finished(&e, &mut h, &dir, &doc, 5, what);
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence before the read: {r}"));
        let kept: usize = field(&r, "rerun_from")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no live run from before the read: {r}"));
        let pages: usize = field(&r, "pages").parse().unwrap();
        assert!(conv < kept && kept < pages, "{what}: {r}");
    }
    // (iii) an edit after the read
    for (tail, what) in [
        ("lorme", "(iii) an edit after the read"),
        ("lorem", "(iii) its revert"),
    ] {
        let doc = hints_doc("lorem", "lorem", tail);
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
    }
    // (iv) a second keystroke before the first compile is continued: the
    // stopped run is settled or abandoned, and the second compile, stopped
    // too, is continued
    std::fs::write(dir.join("doc.tex"), hints_doc("lorme", "lorem", "lorem")).unwrap();
    let first = h.cmd("compile 2");
    assert!(
        first.contains("\"paused\":true"),
        "(iv) not stopped: {first}"
    );
    for (doc, what) in [
        (
            hints_doc("loerm", "lorem", "lorem"),
            "(iv) a second keystroke",
        ),
        (base.clone(), "(iv) the revert"),
    ] {
        let (first, _) = paused_then_finished(&e, &mut h, &dir, &doc, 2, what);
        assert!(
            first.contains("\"paused\":true"),
            "{what}: not stopped: {first}"
        );
    }
}

/// A paper that writes its plots' data in its middle, `filecontents` with
/// `overwrite`, and reads it back. LaTeX looks for the file before writing
/// it, and the old run found there what the run before had written: counted
/// a read of a file the runs write, it ended the old pages kept by every
/// edit before it, and all pages from there on were typeset again
/// (arXiv 2402.16428: its last 13 pages, plots, 4.5 s before a key typed
/// after them showed). Changed data is still read as changed.
#[test]
fn a_file_the_body_writes_again_the_same_ends_no_kept_pages() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("filecontents-again");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str, data: &str| {
        format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n{}{}             \\begin{{filecontents}}[overwrite]{{\\jobname-data.tex}}\nData {data}.\n             \\end{{filecontents}}\n\\input{{\\jobname-data.tex}}\n\n{}\\end{{document}}\n",
            paras(0, 20, word),
            paras(20, 200, "alpha"),
            paras(200, 260, "alpha"),
        )
    };
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc("alpha", "one"));
    for (word, data, same) in [
        ("alhpa", "one", true),
        ("alpha", "one", true),
        // (the file holds other data than the old run found)
        ("alpha", "two", false),
        ("alhpa", "two", false),
        ("alpha", "two", true),
        ("alhpa", "one", false),
    ] {
        let what = format!("{word}, data {data}");
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word, data))], &what);
        if same {
            let conv = field(&r, "converged_at").parse::<usize>();
            assert!(conv.is_ok_and(|n| n <= 3), "{what}: {r}");
            assert_eq!(field(&r, "rerun_from"), "null", "{what}: {r}");
        }
    }
}

/// *Infinite Descent* ×2's hints (`hints_doc`, the book twice): the first
/// copy writes `\jobname.hnt` through its body, closes it and reads it at
/// its end; the second copy writes to the closed stream (the log) and reads
/// the same file again at its end. `hint` is in the hint written at
/// paragraph 40 (the first copy), `word` in paragraph 75 (the second).
fn hints_x2_doc(hint: &str, word: &str) -> String {
    let mut s = String::from(
        "\\documentclass{article}\n\\newwrite\\hnt\n\
         \\AtBeginDocument{\\immediate\\openout\\hnt=\\jobname.hnt}\n\\begin{document}\n",
    );
    let read = "\\immediate\\closeout\\hnt\n\\clearpage\\input{\\jobname.hnt}\n\\clearpage\n\n";
    for i in 0..150 {
        if i == 60 || i == 140 {
            s.push_str(read);
        }
        s.push_str(&para(i, if i == 75 { word } else { "lorem" }));
        if i % 20 == 0 {
            let h = if i == 40 { hint } else { "lorem" };
            s.push_str(&format!("\\immediate\\write\\hnt{{Hint {i}: {h}.}}\n"));
        }
    }
    s.push_str("\\end{document}\n");
    s
}

/// BARRIER-DENSITY: the old run's later read of a file both runs wrote and
/// closed, open in neither at the convergence point, was a barrier (test
/// (b'): "a file the runs write"), though the file held the same bytes in
/// both: on *Infinite Descent* ×2 every keystroke in the second copy kept
/// the old run's pages only up to the second copy's read of the hints, and
/// re-typeset the ~48 pages from there. Now the read is compared by the
/// hash of what the old run found there (`FileRead::seen`) with the file
/// now: (i) an edit in the second copy converges and keeps the old run's
/// pages to the end. (ii) An edit of a hint the first copy writes changes
/// the file: the run converges after the first copy's read and keeps the
/// old run's pages only up to the second copy's, which it typesets again.
/// Every compile equals scratch runs.
#[test]
fn a_file_read_again_after_its_close_converges() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("hints-x2");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = hints_x2_doc("lorem", "lorem");
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // (i) the same letters: the fonts' used characters stay the same
    for (word, what) in [
        ("lorme", "(i) an edit in the second copy"),
        ("lorem", "(i) its revert"),
    ] {
        let doc = hints_x2_doc("lorem", word);
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        let pages: usize = field(&r, "pages").parse().unwrap();
        let rerun: usize = field(&r, "rerun_pages").parse().unwrap();
        assert!(
            conv + 2 < pages && field(&r, "rerun_from") == "null" && rerun * 4 < pages,
            "{what}: re-typeset from the read of the unchanged hints again: {r}"
        );
    }
    // (ii) the hints change: what the second copy reads differs
    for (hint, what) in [
        ("lorme", "(ii) an edit of a hint"),
        ("lorem", "(ii) its revert"),
    ] {
        let doc = hints_x2_doc(hint, "lorem");
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], what);
        // (it converges after the first copy's read, which it typeset
        // again, and before the second's)
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        let kept: usize = field(&r, "rerun_from").parse().unwrap_or_else(|_| {
            panic!("{what}: kept the old run's read of the changed hints: {r}")
        });
        let pages: usize = field(&r, "pages").parse().unwrap();
        assert!(conv < kept && kept < pages, "{what}: {r}");
    }
}

/// PREAMBLE-FAST: an edit in the preamble after its packages restarts at a
/// checkpoint between the preamble's lines (`Point::PreambleLine`) instead
/// of from the format, takes S₀ again, and equals a scratch run: a letter in
/// `\title`, a new command used in the title, a `\setlength`, a package
/// added. An edit to the line after `\documentclass` runs from the format.
#[test]
fn preamble_edits_restart_before_s0() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("preamble");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = (0..30).map(|i| para(i, "omega")).collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{amsmath}}\n\\usepackage{{hyperref}}\n\n\
         \\title{{a title about latency}}\n\\author{{Jane Doe}}\n\n\
         \\begin{{document}}\n\\maketitle\n\\section{{One}}\\label{{one}}\n{body}\
         See page~\\pageref{{one}}.\n\\end{{document}}\n"
    );
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let edits = [
        (
            doc.replacen("a title about", "a titled about", 1),
            "a letter in the title",
        ),
        (
            doc.replacen(
                "\\title{",
                "\\newcommand\\probe{probe}\n\\title{\\probe{} ",
                1,
            ),
            "a new command used in the title",
        ),
        (
            doc.replacen("\\author", "\\setlength{\\parindent}{7pt}\n\\author", 1),
            "a setlength",
        ),
        (
            doc.replacen("\n\n\\title", "\n\\usepackage{bm}\n\n\\title", 1),
            "a package added",
        ),
    ];
    for (text, what) in &edits {
        assert_ne!(text, &doc, "{what}");
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what);
        assert_eq!(field(&r, "mode"), "\"incremental\"", "{what}: {r}");
        assert_eq!(field(&r, "restart_preamble"), "true", "{what}: {r}");
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "the revert");
        assert_eq!(field(&r, "mode"), "\"incremental\"", "{what}, revert: {r}");
        compile_and_check(&e, &mut h, &dir, &[], "settle again");
    }
    // the line after `\documentclass` is read with the class (its look for
    // an optional argument): a restart after the class is loaded, in the
    // middle of that line, which is read again (PREAMBLE-MIDLINE, #1594)
    let early = doc.replacen("\\usepackage{amsmath}", "\\usepackage{amssymb}", 1);
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &early)], "the first line");
    assert_eq!(field(&r, "restart_midline"), "true", "{r}");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "the revert");
    // ... but not where the class's look ahead read it (`\usepackage` and
    // what `get_next` looked at past it): no checkpoint before that, a run
    // from the format
    let early = doc.replacen("\\usepackage{amsmath}", "\\usepackage[fleqn]{amsmath}", 1);
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &early)], "the first token");
    assert_eq!(field(&r, "mode"), "\"cold\"", "{r}");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "the revert");
}

/// PREAMBLE-MIDLINE (#1594): `\usepackage` looks for an optional date on
/// the next line before it loads the package, so `\title` on the line after
/// hyperref is read before hyperref is. A keystroke in the title restarts
/// after hyperref, in the middle of the title's line, and reads the rest of
/// the line again: letters, consecutive keystrokes (each from the
/// checkpoint the one before took), a newline (the later lines move), an
/// edit where the look ahead read the line (a restart before hyperref), the
/// next line, then the body. Every compile equals scratch runs.
#[test]
fn a_title_keystroke_restarts_mid_line_after_hyperref() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("midline-title");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = (0..30).map(|i| para(i, "omega")).collect();
    let doc = format!(
        r"\documentclass{{article}}
\usepackage{{amsmath}}
\usepackage{{amssymb}}
\usepackage{{graphicx}}
\usepackage{{hyperref}}
\title{{a title about latency}}
\author{{Jane Doe}}

\begin{{document}}
\maketitle
\section{{One}}\label{{one}}
{body}See page~\pageref{{one}}.
\end{{document}}
"
    );
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let t = |a: &str| doc.replacen("a title about latency", a, 1);
    // (the text, what, a mid-line restart)
    let edits = [
        (t("a titlex about latency"), "a letter", true),
        (t("a titlexy about latency"), "the next letter", true),
        (t("a titlexyz about latency"), "and the next", true),
        (doc.clone(), "the revert", true),
        (t("a title\nabout latency"), "a newline in the title", true),
        (doc.clone(), "the revert", true),
        (
            t("A title about latency"),
            "where the look ahead read",
            false,
        ),
        (doc.clone(), "the revert", false),
        (
            doc.replacen("Jane Doe", "Jane Dot", 1),
            "the next line",
            false,
        ),
        (doc.clone(), "the revert", false),
    ];
    for (text, what, mid) in &edits {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what);
        assert_eq!(field(&r, "mode"), "\"incremental\"", "{what}: {r}");
        assert_eq!(field(&r, "restart_preamble"), "true", "{what}: {r}");
        assert_eq!(field(&r, "restart_midline"), mid.to_string(), "{what}: {r}");
    }
    compile_and_check(&e, &mut h, &dir, &[], "settle again");
    let body_edit = doc.replacen("Paragraph 3 with", "Paragraph 3 wiht", 1);
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &body_edit)], "the body");
    assert_eq!(field(&r, "restart_preamble"), "false", "{r}");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "the revert");
}

/// PREAMBLE-PATCH: an article whose `\title` the edits type in: its own
/// line, `\author` and `\date` after it, hyperref, a title page and labels
/// (`one` on page 1, `two` later), so that a `\clearpage` before section two
/// changes the `.aux` (L5). `pre` goes after `\date`, `hook` into
/// `\AtBeginDocument`, `body0` at the body's start.
fn patch_doc(title: &str, pre: &str, hook: &str, body0: &str, clear: bool) -> String {
    let body: String = (0..24).map(|i| para(i, "sigma")).collect();
    format!(
        r"\documentclass{{article}}
\usepackage{{amsmath}}
\usepackage{{hyperref}}
\title{{{title}}}
\author{{Jane Doe}}
\date{{1 October 2026}}
{pre}
\AtBeginDocument{{{hook}}}
\begin{{document}}
\maketitle
{body0}
\section{{One}}\label{{one}}
{body}{}\section{{Two}}\label{{two}}
See pages~\pageref{{one}} and~\pageref{{two}}, Section~\ref{{two}}.
\end{{document}}
",
        if clear { "\\clearpage\n" } else { "" }
    )
}

/// PREAMBLE-PATCH (`incr::PrePatch`): keystrokes in `\title` go on from the
/// old run's checkpoint before `\maketitle` reads the title, with its new
/// meaning put in; every compile equals scratch runs, and so do the compiles
/// after it that restore one of the patched checkpoints:
/// * an edit on the title page (a body restart at a patched checkpoint);
/// * a `\clearpage` that moves a label: the `.aux` pass re-reads the `.aux`
///   from the anchor, which holds the old title (L5's `aux_patch` puts the
///   new one in first), and the reads the preamble restart logged before
///   the `.aux` close are forgotten there (else the pass would miss the
///   body's read of a label);
/// * an edit of the next line, `\author`;
/// * S₀ is not persisted while it holds a patched meaning (were it, a new
///   process would open it with the old title).
#[test]
fn preamble_patch_title_keystrokes_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("prepatch-title");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |t: &str| patch_doc(t, "", "", "", false);
    let base = doc("a title about latency");
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &base);
    // (the text, what, whether the compile went on from the old run)
    let keys = [
        (doc("a titlex about latency"), "a letter", "null"),
        (doc("a titlexy about latency"), "the next letter", "true"),
        (doc("a titlexyz about latency"), "and the next", "true"),
        (base.clone(), "the revert", "true"),
    ];
    for (text, what, patched) in &keys {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what);
        assert_eq!(field(&r, "restart_preamble"), "true", "{what}: {r}");
        assert_eq!(field(&r, "preamble_patched"), *patched, "{what}: {r}");
    }
    let t = doc("a title about latencyz");
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &t)], "a letter again");
    assert_eq!(field(&r, "preamble_patched"), "true", "{r}");
    // S₀ holds the old title: not persisted
    let s0 = dir.with_extension("s0");
    let _ = std::fs::remove_file(&s0);
    let saved = h.answer(&format!("save {}", s0.display()));
    if saved.contains("\"saved\"") {
        let dir2 = e.dir.join("prepatch-title-open");
        let _ = std::fs::remove_dir_all(&dir2);
        copy_dir(&dir, &dir2);
        let mut h2 = Host::start(&e, &dir2);
        let reference = dir2.with_extension("ref");
        copy_dir(&dir2, &reference);
        let r = h2.cmd(&format!("open {}", s0.display()));
        check_against(
            &e,
            &dir2,
            &reference,
            &r,
            "a persisted S0 after a patched compile",
        );
    }
    let edits = [
        (
            patch_doc("a title about latencyz", "", "", "A first line.", false),
            "the title page",
        ),
        (t.clone(), "its revert"),
        (doc("a title about latencyzz"), "a letter (patched)"),
        (
            patch_doc("a title about latencyzz", "", "", "", true),
            "a label moved: the .aux pass",
        ),
        (doc("a title about latencyzz"), "its revert"),
        (doc("a title about latencyzzy"), "a letter (patched)"),
        (
            doc("a title about latencyzzy").replacen("Jane Doe", "Jane Dot", 1),
            "the next line",
        ),
        (base.clone(), "the revert"),
    ];
    for (text, what) in &edits {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what);
    }
}

/// PREAMBLE-PATCH: title keystrokes after an edit of the line before the
/// title, which defines `\@title` literally (that edit's run read `\@title`
/// before the keystrokes' restart point): they go on from the old run
/// (`true`), and every compile equals scratch runs.
#[test]
fn preamble_patch_after_an_edit_of_the_line_before() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |lit: &str, t: &str| {
        patch_doc(t, "", "", "", false).replacen(
            &format!("\\title{{{t}}}"),
            &format!("\\makeatletter\\gdef\\@title{{{lit}}}\\makeatother\n\\title{{{t}}}"),
            1,
        )
    };
    let dir = e.dir.join("prepatch-before");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc("L", "t"));
    let keys = [
        (doc("LM", "t"), "the line before", None),
        (doc("LM", "t1"), "a title letter", None),
        (doc("LM", "t12"), "the next", Some("true")),
        (doc("LM", "t123"), "and the next", Some("true")),
    ];
    for (text, what, patched) in &keys {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what);
        if let Some(p) = patched {
            assert_eq!(field(&r, "preamble_patched"), *p, "{what}: {r}");
        }
    }
}

/// PREAMBLE-PATCH: what holds a title keystroke back from the old run, a
/// case each; every compile equals scratch runs. `true`: it went on from
/// the old run (from the second keystroke on); `false`: it compared and
/// did not, and the next keystroke on the line does not compare (`null`,
/// `incr::PRE_PATCH_RETRY`).
/// * the title read in `\AtBeginDocument` (written to the log): the restart
///   is before the hook, which reads the new title (`true`);
/// * the title read in the preamble after the comparison point: not before
///   the anchor (`false`);
/// * a register set on the title's line, edited with it: not a meaning
///   (`false`);
/// * a title of 30,000 characters: more words differ than the comparison
///   takes (`incr::PRE_PATCH_MAX_WORDS`; `false`);
/// * a token register set on the title's line, its list where the old
///   run's was: cells of `mem` that no changed meaning holds (`false`);
/// * a persisted S₀ after a preamble restart, which read from its restart:
///   a new process from it reads from the `.aux` close on, as before
///   (the `.aux` pass after a moved label).
#[test]
fn preamble_patch_stops_where_the_old_run_differs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let hook = r"\typeout{TITLE: \csname @title\endcsname}";
    let pre = r"\makeatletter\edef\savedtitle{\@title}\makeatother";
    // (before the title, the same value: what the scanner left behind is
    // the same in both runs)
    let reg = |n: &str| match n.len() {
        2 => "\\parindent=5pt\\relax".to_string(),
        _ => "\\mathsurround=5pt\\relax".to_string(),
    };
    type Case<'a> = (
        &'a str,
        Box<dyn Fn(&str) -> String>,
        Vec<(&'a str, &'a str)>,
    );
    let cases: Vec<Case> = vec![
        (
            "hook",
            Box::new(|t: &str| patch_doc(t, "", hook, "", false)),
            vec![("t1", "null"), ("t12", "true"), ("t1", "true")],
        ),
        (
            "preamble",
            Box::new(|t: &str| patch_doc(t, pre, "", "Saved: \\savedtitle.", false)),
            vec![("t1", "null"), ("t12", "false"), ("t1", "null")],
        ),
        (
            "register",
            Box::new(move |t: &str| {
                patch_doc(t, "", "", "", false).replacen(
                    &format!("\\title{{{t}}}"),
                    &format!("{}\\title{{{t}}}", reg(t)),
                    1,
                )
            }),
            vec![("t1", "null"), ("t12", "false"), ("t1", "null")],
        ),
        (
            "a title too long to compare",
            Box::new(|t: &str| {
                let words: String = (0..6000).map(|i| format!("w{} ", i % 97)).collect();
                patch_doc(&format!("{t} {words}"), "", "", "", false)
            }),
            vec![("t1", "null"), ("t12", "false"), ("t1", "null")],
        ),
        (
            "toks",
            Box::new(|t: &str| {
                patch_doc(t, "", "", "Kept: \\the\\ttok.", false).replacen(
                    &format!("\\title{{{t}}}"),
                    &format!("\\newtoks\\ttok\\ttok={{{t}}}\\title{{{t}}}"),
                    1,
                )
            }),
            vec![("t1", "null"), ("t12", "false"), ("t1", "null")],
        ),
    ];
    for (name, doc, keys) in cases {
        let dir = e.dir.join(format!("prepatch-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start(&e, &dir);
        settle(&e, &mut h, &dir, &doc("t"));
        for (t, patched) in keys {
            let what = format!("{name}: {t}");
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(t))], &what);
            assert_eq!(field(&r, "preamble_patched"), patched, "{what}: {r}");
        }
    }
    // S₀ after a preamble restart (no patch: the first keystroke), persisted
    // and opened by a new process; then a label moves (the `.aux` pass). The
    // preamble looks at the label's entry after the comparison point: the
    // restart read it there, but the new process's run must log the body's
    // reads of it.
    let persist = |t: &str, clear: bool| {
        patch_doc(
            t,
            r"\expandafter\ifx\csname r@two\endcsname\relax\fi",
            "",
            "",
            clear,
        )
    };
    let dir = e.dir.join("prepatch-persist");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s0 = dir.with_extension("s0");
    let _ = std::fs::remove_file(&s0);
    {
        let mut h = Host::start(&e, &dir);
        settle(&e, &mut h, &dir, &persist("t", false));
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &persist("t1", false))],
            "a title letter",
        );
        assert_eq!(field(&r, "restart_preamble"), "true", "{r}");
        let r = h.cmd(&format!("save {}", s0.display()));
        assert!(r.contains("\"saved\""), "{r}");
    }
    let mut h = Host::start(&e, &dir);
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    let r = h.cmd(&format!("open {}", s0.display()));
    assert!(r.contains("\"mode\":\"open\""), "not opened from S0: {r}");
    check_against(&e, &dir, &reference, &r, "the open");
    for (doc, what) in [
        (persist("t1", true), "a label moved: the .aux pass"),
        (persist("t1", false), "its revert"),
    ] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], what);
    }
}

/// PREAMBLE-MIDLINE (#1594): what a mid-line restart point depends on, a
/// case each (packages of the test's own, a checkpoint after each). Every
/// compile equals scratch runs; `true`: the restart is in the middle of the
/// line.
/// * what `get_next` looked at past the token it read: a letter appended to
///   the control word (`\mytitle` becomes `\mytitles`);
/// * `\endlinechar` as it was when the line was read: the package sets it to
///   -1, and the title's line still ends in a space;
/// * trailing blanks, which `input_ln` drops (under `\obeyspaces` they would
///   be active spaces);
/// * CR LF and CR line ends, and a CR that becomes a CR LF (the look ahead
///   read the byte after the CR);
/// * `\show` (its context prints the rest of the line): no mid-line restart
///   after it, one before it;
/// * a `^^` sequence in the control word's name, which rewrites the buffer;
/// * `\pausing` in `\nonstopmode`, which shows nothing.
#[test]
fn mid_line_restarts_keep_what_the_line_was_read_with() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let pkg =
        "\\ProvidesPackage{mlpkg}\n\\def\\mytitle#1{\\title{#1}}\\def\\mytitles#1{\\title{#1 s}}\n";
    let eol = "\\ProvidesPackage{mleol}\n\\endlinechar=-1\\relax\n";
    let sp = "\\ProvidesPackage{mlsp}\n\\obeyspaces\n";
    let doc = |pre: &str, title: &str| {
        let body: String = (0..6).map(|i| para(i, "kappa")).collect();
        format!(
            "\\documentclass{{article}}\n\\def\\x{{1}}\n{pre}{title}\n\\author{{Jane Doe}}\n\
             \\begin{{document}}\n\\maketitle\n{body}\\end{{document}}\n"
        )
    };
    let p = "\\usepackage{mlpkg}\n";
    let pe = "\\usepackage{mleol}\n";
    let ps = "\\usepackage{mlsp}\n";
    let crlf = |s: String| s.replace('\n', "\r\n");
    let cr = |s: String| s.replace('\n', "\r");
    let eolt = |a: &str| {
        doc(
            pe,
            &format!("\\title{{{a} beta\ngamma}}\\endlinechar=13\\relax"),
        )
    };
    let spt = |a: &str| {
        doc(
            ps,
            &format!("\\title{{{a}   \ngamma}}\\catcode`\\ =10\\relax"),
        )
    };
    let show = |n: &str| {
        doc(
            &format!(
                "\\usepackage{{mlpkg}}\n\\show\\x\\usepackage{{mlsp}}\\relax% note {n}\n\
                 \\catcode`\\ =10\\relax\n"
            ),
            "\\title{T}",
        )
    };
    let pause = "\\pausing=1\\relax\n\\usepackage{mlpkg}\n";
    // (the package's line and the title's are read with no end of line)
    let noeol = "\\endlinechar=-1\\relax\n\\usepackage{mlpkg}\n";
    // (case, the document, its edits: text, a mid-line restart)
    type Case<'a> = (&'a str, String, Vec<(String, bool)>);
    let cases: Vec<Case> = vec![
        (
            "a letter after the control word",
            doc(p, "\\mytitle{Hello world}"),
            vec![
                (doc(p, "\\mytitles{Hello world}"), false),
                (doc(p, "\\mytitle{Hello world}"), false),
                (doc(p, "\\mytitle{Hello worle}"), true),
            ],
        ),
        ("endlinechar", eolt("Alpha"), vec![(eolt("Alphx"), true)]),
        (
            "trailing blanks",
            spt("Alpha beta"),
            vec![(spt("Alphx beta"), true), (spt("Alphx beta   x"), true)],
        ),
        (
            "CR LF",
            crlf(doc(p, "\\mytitle{Hello world}")),
            vec![
                (crlf(doc(p, "\\mytitle{Hello worle}")), true),
                (crlf(doc(p, "\\mytitle{Hello\nworld}")), true),
            ],
        ),
        (
            "CR",
            cr(doc(p, "\\mytitle{Hello world}")),
            vec![
                (cr(doc(p, "\\mytitle{Hello worle}")), true),
                // (the line's CR becomes a CR LF: the look ahead read the
                // byte after the CR, and the line is the same)
                (
                    cr(doc(p, "\\mytitle{Hello world}")).replacen(
                        "\\mytitle{Hello world}\r",
                        "\\mytitle{Hello world}\r\n",
                        1,
                    ),
                    true,
                ),
            ],
        ),
        ("show", show("abc"), vec![(show("abd"), true)]),
        (
            "a ^^ in the name",
            doc(p, "\\mytitle^^73{Hello world}"),
            vec![(doc(p, "\\mytitle^^73{Hello worle}"), false)],
        ),
        (
            "pausing",
            doc(pause, "\\mytitle{Hello world}\\pausing=0\\relax"),
            vec![(doc(pause, "\\mytitle{Hello worle}\\pausing=0\\relax"), true)],
        ),
        (
            "endlinechar inactive when the line was read",
            doc(noeol, "\\mytitle{Hello world}\\endlinechar=13\\relax"),
            vec![
                (
                    doc(noeol, "\\mytitle{Hello worle}\\endlinechar=13\\relax"),
                    true,
                ),
                (
                    doc(noeol, "\\mytitle{Hello worle} \\endlinechar=13\\relax"),
                    true,
                ),
            ],
        ),
    ];
    for (i, (case, text, edits)) in cases.iter().enumerate() {
        let dir = e.dir.join(format!("midline-{i}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let files = [
            ("mlpkg.sty", pkg),
            ("mleol.sty", eol),
            ("mlsp.sty", sp),
            ("doc.tex", text.as_str()),
        ];
        // (a checkpoint after every package, however quick)
        let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_PREAMBLE_LINE_S", "0.000001")]);
        for k in 0..4 {
            let r = compile_and_check(&e, &mut h, &dir, &files, &format!("{case}: settle"));
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        for (j, (new, mid)) in edits.iter().enumerate() {
            let what = format!("{case}: edit {j}");
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", new)], &what);
            assert_eq!(field(&r, "mode"), "\"incremental\"", "{what}: {r}");
            assert_eq!(field(&r, "restart_midline"), mid.to_string(), "{what}: {r}");
        }
        let what = format!("{case}: revert");
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], &what);
    }
}

/// Review of #1551 (PREAMBLE-FAST): a file `\input` twice, then text
/// appended to it. The first read closed at the file's end, which the
/// appended text moves: a checkpoint inside the second read had consumed
/// the unchanged prefix of the file there, but the first read had read the
/// end, so no restart point after the first read is sound
/// (`consumed_nothing_changed`). In the preamble (a restart before S₀) and
/// in the body (from S₀ on), with a timed checkpoint at almost every line.
#[test]
fn a_file_read_to_its_end_then_appended_restarts_before_the_first_read() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let part: String = (0..40)
        .map(|k| format!("\\stepcounter{{probe}}% line {k}\n"))
        .collect();
    let more = format!("{part}\\stepcounter{{probe}}\\stepcounter{{probe}}\n");
    for (i, (preamble, body)) in [
        ("\\input{part}\n\\input{part}\n", ""),
        ("", "\\input{part}\n\\input{part}\n"),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = e.dir.join(format!("eof-append-{i}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paras: String = (0..8).map(|k| para(k, "sigma")).collect();
        let doc = format!(
            "\\documentclass{{article}}\n\\newcounter{{probe}}\n{preamble}\\begin{{document}}\n\
             {paras}{body}Counted \\arabic{{probe}}.\n\\end{{document}}\n"
        );
        let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_TIMED_S", "0.000001")]);
        for k in 0..4 {
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc), ("part.tex", &part)],
                "settle",
            );
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let what = if i == 0 {
            "in the preamble"
        } else {
            "in the body"
        };
        compile_and_check(&e, &mut h, &dir, &[("part.tex", &more)], what);
        compile_and_check(&e, &mut h, &dir, &[("part.tex", &part)], "the revert");
    }
}

/// Review of #1551: a reader open at the end of a file whose last line has
/// no final newline has read the end (`read_tex_line` stops there, and text
/// appended extends that line), and one just after a `\r` has peeked at the
/// next byte; no restart point there is sound for text appended at the end.
/// With a final `\n` (the control) one is. The appended file is `\input` in
/// the body and in the preamble, with a timed checkpoint at almost every
/// line; every compile equals scratch runs.
#[test]
fn text_appended_to_a_last_line_without_a_newline_extends_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // (where it is input, the old part, what is appended)
    let cases: [(&str, &str, &str, &str); 5] = [
        ("body", "no final newline", "Tail text", "s more"),
        (
            "preamble",
            "no final newline",
            "\\global\\probecount=1",
            "7",
        ),
        ("body", "a final CR", "Tail text\r", "\nmore text"),
        (
            "preamble",
            "a final CR",
            "\\global\\probecount=1\r",
            "\n\\global\\probecount=5",
        ),
        (
            "body",
            "a final newline (control)",
            "Tail text\n",
            "more text\n",
        ),
    ];
    for (i, (place, what, part, more)) in cases.into_iter().enumerate() {
        let dir = e.dir.join(format!("eol-append-{i}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let paras: String = (0..8).map(|k| para(k, "tau")).collect();
        let (pre, body) = if place == "body" {
            ("", "\\input{part}\n")
        } else {
            ("\\input{part}\n", "")
        };
        let doc = format!(
            "\\documentclass{{article}}\n\\newcount\\probecount\n{pre}\\begin{{document}}\n\
             {paras}{body}\nCounted \\the\\probecount.\n\\end{{document}}\n"
        );
        let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_TIMED_S", "0.000001")]);
        for k in 0..4 {
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc), ("part.tex", part)],
                "settle",
            );
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let appended = format!("{part}{more}");
        let what = format!("{place}, {what}");
        compile_and_check(&e, &mut h, &dir, &[("part.tex", &appended)], &what);
        compile_and_check(&e, &mut h, &dir, &[("part.tex", part)], "the revert");
    }
}

/// #1551 with retention (MEM-FOOTPRINT, #1573): the preamble's line
/// checkpoints have no pages before them, so the distance rules of `thin`
/// would drop them once the cursor is more than `DENSE` pages away -- and
/// the next preamble edit would run from the format again. They are kept:
/// after an edit far into the document, under a budget that thins, a
/// preamble edit still restarts before S₀, and equals scratch runs.
#[test]
fn a_preamble_edit_after_an_edit_far_away_restarts_before_s0() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("preamble-far");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = (0..900).map(|i| para(i, "omega")).collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{amsmath}}\n\\usepackage{{hyperref}}\n\n\
         \\title{{a title about latency}}\n\\author{{Jane Doe}}\n\n\
         \\begin{{document}}\n\\maketitle\n{body}\\end{{document}}\n"
    );
    // (a 4 MB undo-log budget: every compile thins, as gates.sh's sound-budget)
    let mut h = Host::start_args(&e, &dir, &["--budget", "4194304"], &[]);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let far = doc.replacen("Paragraph 850 with", "Paragraph 850 now with", 1);
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &far)], "an edit far away");
    let pages: usize = field(&r, "pages").parse().unwrap();
    assert!(pages > 30, "{r}");
    let title = far.replacen("a title about", "a titled about", 1);
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &title)], "then the title");
    assert_eq!(field(&r, "restart_preamble"), "true", "{r}");
}

/// Review of #1551 (#1578): a file the run writes and later `\input`s,
/// changed by another program between compiles. A run from the start writes
/// it again before reading it; no restart point after the write may read
/// the other program's version (`consumed_nothing_changed`). Written in the
/// preamble and read in the preamble (a restart before S₀) or in the body
/// (S₀ itself, `written_before_s0_changed_outside`), and written and read in
/// the body, pages apart (the body's restart points between the write and
/// the read), with a timed checkpoint at almost every line; every compile
/// equals scratch runs.
#[test]
fn a_file_the_run_writes_changed_by_another_program_is_written_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let write = "\\newwrite\\w\n\\immediate\\openout\\w=gen.tex\n\
                 \\immediate\\write\\w{\\string\\def\\string\\gen{from the document}}\n\
                 \\immediate\\closeout\\w\n";
    let paras: String = (0..8).map(|k| para(k, "rho")).collect();
    let later: String = (8..40).map(|k| para(k, "rho")).collect();
    for (i, place) in ["preamble", "body", "body-written"].into_iter().enumerate() {
        let doc = match place {
            "preamble" => format!(
                "\\documentclass{{article}}\n{write}\\usepackage{{amsmath}}\n\\usepackage{{amssymb}}\n\
                 \\input{{gen.tex}}\n\\title{{T}}\n\\begin{{document}}\n{paras}\\gen\n\\end{{document}}\n"
            ),
            "body" => format!(
                "\\documentclass{{article}}\n{write}\\begin{{document}}\n{paras}\
                 \\input{{gen.tex}}\\gen\n\\end{{document}}\n"
            ),
            // (written on the first page, read pages later)
            _ => format!(
                "\\documentclass{{article}}\n\\begin{{document}}\n{paras}{write}{later}\
                 \\input{{gen.tex}}\\gen\n\\end{{document}}\n"
            ),
        };
        let dir = e.dir.join(format!("outside-write-{i}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_TIMED_S", "0.000001")]);
        for k in 0..4 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let what = format!("{place}: gen.tex changed by another program");
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("gen.tex", "\\def\\gen{from outside}\n")],
            &what,
        );
        // and an edit after that, in the same session
        let edited = doc.replacen("Paragraph 3 with", "Paragraph 3 now with", 1);
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &edited)], "then an edit");
        if place == "body-written" {
            // changed again, with an edit between the write and the read
            let between = edited.replacen("Paragraph 20 with", "Paragraph 20 now with", 1);
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[
                    ("gen.tex", "\\def\\gen{from outside again}\n"),
                    ("doc.tex", &between),
                ],
                "body-written: gen.tex changed again, and an edit after the write",
            );
        }
    }
}

/// Review of #1551 (MED): a lookup in the preamble whose answer depends on
/// a directory the journal does not track -- a `TEXMFHOME` subtree, a
/// dangling link's target (#1562) -- is made again by a restart before S₀
/// (`preamble_restart` runs every lookup before S₀ again), as the run from
/// the format a preamble edit used to be made it. Every compile equals
/// scratch runs with the same `TEXMFHOME`.
#[test]
fn a_preamble_edit_looks_the_preamble_s_files_up_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("preamble-lookups");
    let home = e.dir.join("preamble-lookups-home");
    let ext = e.dir.join("preamble-lookups-ext");
    for d in [&dir, &home, &ext] {
        let _ = std::fs::remove_dir_all(d);
    }
    let sub = home.join("tex/latex/rv");
    for d in [&dir, &sub, &ext] {
        std::fs::create_dir_all(d).unwrap();
    }
    let target = ext.join("zzlinked.tex");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, dir.join("zzlink.tex")).unwrap();
    let home_s = home.to_string_lossy().into_owned();
    let env: [(&str, &str); 1] = [("TEXMFHOME", &home_s)];
    let doc = |title: &str| {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{amsmath}}\n\n\
             \\IfFileExists{{zzrvprobe.sty}}{{\\def\\p{{found}}}}{{\\def\\p{{missing}}}}\n\
             \\IfFileExists{{zzlink.tex}}{{\\def\\q{{linked}}}}{{\\def\\q{{dangling}}}}\n\n\
             \\title{{{title} \\p\\ \\q}}\n\\begin{{document}}\n\\maketitle\nText.\n\\end{{document}}\n"
        )
    };
    let mut h = Host::start_env(&e, &dir, &env);
    let check = |h: &mut Host, text: &str, what: &str| -> String {
        std::fs::write(dir.join("doc.tex"), text).unwrap();
        let reference = dir.with_extension("ref");
        let _ = std::fs::remove_dir_all(&reference);
        // (`copy_dir` copies a link as it is on main now, so the
        // reference's `zzlink.tex` dangles or not as the document's does)
        copy_dir(&dir, &reference);
        let r = h.cmd("compile");
        check_against_env(&e, &dir, &reference, &r, what, &env);
        r
    };
    for _ in 0..3 {
        check(&mut h, &doc("a title"), "settle");
    }
    std::fs::write(sub.join("zzrvprobe.sty"), "% probe\n").unwrap();
    let r = check(
        &mut h,
        &doc("a titled"),
        "a file in TEXMFHOME, then a title edit",
    );
    assert_eq!(field(&r, "restart_preamble"), "true", "{r}");
    std::fs::write(&target, "% target\n").unwrap();
    check(
        &mut h,
        &doc("a title"),
        "a link's target, then a title edit",
    );
}

/// DESIGN.md §5.3 rule (c), the line half (`crate::lineshift`): a document
/// of `n` paragraphs with `extra` text before some of them, and `pre` in
/// the preamble.
fn lines_doc(pre: &str, n: usize, extra: &[(usize, &str)]) -> String {
    let mut s = format!("\\documentclass{{article}}\n{pre}\\begin{{document}}\n");
    for i in 0..n {
        for (k, t) in extra {
            if *k == i {
                s.push_str(t);
                s.push_str("\n\n");
            }
        }
        s.push_str(&para(i, "lorem"));
    }
    s.push_str("\\end{document}\n");
    s
}

/// The edits of the line kinds at paragraph 5 (`tools/incr-bench/edits.py`'s
/// `newline`, `split`, `join`), each followed by its revert.
fn line_edits(doc: &str) -> Vec<(String, &'static str)> {
    let at = "Paragraph 5 with the word";
    assert!(doc.contains(at));
    let nl = doc.replacen(at, "Paragraph 5 with\nthe word", 1);
    let split = doc.replacen(at, "Paragraph 5 with\n\nthe word", 1);
    // two paragraphs joined: the break before paragraph 6 becomes a space
    let join = doc.replacen(".\n\nParagraph 6 ", ". Paragraph 6 ", 1);
    assert!(nl != *doc && split != *doc && join != *doc);
    vec![
        (nl, "a newline"),
        (doc.to_string(), "its revert"),
        (split, "a paragraph split"),
        (doc.to_string(), "its revert"),
        (join, "a paragraph join"),
        (doc.to_string(), "its revert"),
    ]
}

/// The 1-based line of the first occurrence of `what` in `doc`.
fn line_of(doc: &str, what: &str) -> usize {
    doc[..doc.find(what).unwrap()].matches('\n').count() + 1
}

fn settle(e: &Env, h: &mut Host, dir: &Path, doc: &str) {
    for k in 0..4 {
        let r = compile_and_check(e, h, dir, &[("doc.tex", doc)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
}

#[test]
fn line_edits_converge_and_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // Plain prose, and LaTeX environments (`\begin` reads `\inputlineno`
    // into `\@currenvline`, a marked list): a newline before them converges
    // at the first page tested after the edited one.
    let envs: Vec<(usize, String)> = (10..120)
        .step_by(7)
        .map(|i| (i, format!("\\begin{{equation}}a_{i}=b\\end{{equation}}")))
        .collect();
    let envs: Vec<(usize, &str)> = envs.iter().map(|(i, s)| (*i, s.as_str())).collect();
    for (name, doc) in [
        ("lines-plain", lines_doc("", 120, &[])),
        ("lines-envs", lines_doc("", 120, &envs)),
    ] {
        let dir = e.dir.join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start(&e, &dir);
        settle(&e, &mut h, &dir, &doc);
        for (k, (text, what)) in line_edits(&doc).into_iter().enumerate() {
            let what = format!("{name}: {what}");
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], &what);
            assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
            if k < 2 {
                assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
                assert_eq!(field(&r, "rerun_from"), "null", "{what}: {r}");
            }
        }
    }
}

/// Each case reads or prints a line number pages after a line edit (about
/// page 9 of 12; the edit is on page 1): the old run's pages from there on
/// would show the old number. The newline converges, and the run goes on
/// live from before that page. Every compile equals a scratch run; each
/// case fails without its rule (`crate::lineshift`).
#[test]
fn moved_line_numbers_are_barriers() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    const N: usize = 240;
    const AT: usize = 180;
    // `\ifx` on and expansion of `\@currenvline` (a marked list): the
    // environment's line compared with the line it had before the edit
    let probe = "\\begin{center}\\expandafter\\ifx\\csname @currenvline\\endcsname\\expected \
                 SAME\\else DIFFERENT\\fi\\end{center}";
    let base = lines_doc("\\def\\expected{ on input line LINE}\n", N, &[(AT, probe)]);
    let l = line_of(&base, "\\begin{center}");
    let ifx = base.replace("LINE", &l.to_string());
    let typeset = lines_doc(
        "",
        N,
        &[(
            AT,
            "\\begin{center}\\csname @currenvline\\endcsname\\end{center}",
        )],
    );
    let cases: Vec<(&str, String)> = vec![
        // `\inputlineno` into a message (the log)
        (
            "lines-message",
            lines_doc("", N, &[(AT, "\\message{[line \\the\\inputlineno]}")]),
        ),
        // ... into a register in a group, typeset
        (
            "lines-count",
            lines_doc(
                "",
                N,
                &[(
                    AT,
                    "\\begingroup\\count255=\\inputlineno Line \\the\\count255.\\endgroup",
                )],
            ),
        ),
        // a box report's line (the log)
        (
            "lines-underfull",
            lines_doc("", N, &[(AT, "\\noindent\\hbox to 10cm{a b}")]),
        ),
        // the context of a `\show` (`l.<n>`, the log)
        ("lines-show", lines_doc("", N, &[(AT, "\\show\\par")])),
        // `\showgroups` in an open group (the log)
        (
            "lines-groups",
            lines_doc("", N, &[(AT, "\\begingroup\\showgroups\\endgroup")]),
        ),
        // `\showlists` (the modes' lines, the log)
        ("lines-lists", lines_doc("", N, &[(AT, "\\showlists")])),
        ("lines-ifx", ifx),
        ("lines-typeset", typeset),
    ];
    // (every case runs, and the failures are named together)
    let mut bad = vec![];
    for (name, doc) in &cases {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let dir = e.dir.join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut h = Host::start(&e, &dir);
            settle(&e, &mut h, &dir, doc);
            for (k, (text, what)) in line_edits(doc).into_iter().enumerate() {
                let what = format!("{name}: {what}");
                let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], &what);
                if k == 0 {
                    // the old run's pages are kept up to the barrier
                    assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
                    assert_ne!(field(&r, "rerun_from"), "null", "{what}: {r}");
                }
            }
        }));
        if r.is_err() {
            bad.push(*name);
        }
    }
    assert!(bad.is_empty(), "failed: {bad:?}");
}

/// After a line edit converges, later edits restart from the old run's
/// checkpoints. Those inside an environment open across pages keep a marked
/// `\@currenvline`: they are dropped, so that an edit ending the environment
/// with the wrong `\end` shows its true line. The others are corrected as
/// they are restored (`Reloc`): a `\message` of `\inputlineno` after the
/// restart point shows the new number.
#[test]
fn restores_after_a_line_edit_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let items: String = (0..40)
        .map(|i| format!("\\item {}", para(1000 + i, "ipsum")))
        .collect();
    let list = format!("\\begin{{itemize}}\n{items}\\end{{itemize}}");
    let doc = lines_doc(
        "",
        150,
        &[(60, &list), (140, "\\message{[line \\the\\inputlineno]}")],
    );
    let dir = e.dir.join("lines-restore");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc);
    let nl = doc.replacen("Paragraph 5 with the word", "Paragraph 5 with\nthe word", 1);
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &nl)], "a newline");
    assert_ne!(field(&r, "converged_at"), "null", "a newline: {r}");
    // the list's end made wrong: a restart inside the list; LaTeX's error
    // shows the list's line
    let wrong = nl.replacen("\\end{itemize}", "\\end{enumerate}", 1);
    assert_ne!(wrong, nl);
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &wrong)], "the wrong end");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &nl)], "its revert");
    // a letter after the list and before the message: a restart from a
    // checkpoint the convergence kept
    let letter = nl.replacen(
        "Paragraph 130 with the word lorem",
        "Paragraph 130 with the word lorme",
        1,
    );
    assert_ne!(letter, nl);
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &letter)], "a letter later");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "all reverted");
}

/// The independent review of #1570 (probe 1): `\the\inputlineno` confined
/// into an `\edef` body, and the definition runs away (an `\outer` macro
/// read from another file). TeX's `runaway` prints the unfinished body, the
/// moved line's digits included, through `show_token_list(link(def_ref))`
/// before the definition is done and its list marked; the error's context
/// is the other file's line. The print is a read of the moved line.
#[test]
fn a_runaway_definition_prints_a_moved_line() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    const N: usize = 240;
    const AT: usize = 180;
    let doc = lines_doc(
        "\\outer\\def\\foo{}\n",
        N,
        &[
            (
                AT,
                "\\edef\\x{\\the\\inputlineno\\csname @@input\\endcsname rvsub ",
            ),
            (AT + 3, "\\let\\x\\relax"),
        ],
    );
    let dir = e.dir.join("lines-runaway");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rvsub.tex"), "\\foo\n").unwrap();
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc);
    for (text, what) in line_edits(&doc).into_iter().take(2) {
        let what = format!("lines-runaway: {what}");
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], &what);
    }
}

/// The review's probe 2: a group begun in an `\input` file that is closed
/// again while the group stays open, after a newline in that file. The old
/// run's later checkpoints hold the group's line in the old numbering;
/// correcting them must know the group is the edited file's although no
/// level reads it any more. e-TeX's end of job prints the line ("entered
/// at line N").
#[test]
fn a_group_line_of_a_closed_inclusion_moves() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("lines-closed-group");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut chap: String = (0..60).map(|i| para(1000 + i, "ipsum")).collect();
    chap.push_str("\\begingroup\n");
    let doc = lines_doc("", 120, &[(20, "\\input{chapx}")]);
    std::fs::write(dir.join("chapx.tex"), &chap).unwrap();
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc);
    let nl = chap.replacen(
        "Paragraph 1005 with the word",
        "Paragraph 1005 with\nthe word",
        1,
    );
    assert_ne!(nl, chap);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("chapx.tex", &nl)],
        "lines-closed-group: a newline in chapx.tex",
    );
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("chapx.tex", &chap)],
        "lines-closed-group: its revert",
    );
}

/// The review's probe 3: a file `sub/doc.tex`, read by its absolute name,
/// is not the edited `doc.tex`. After a newline in `doc.tex` converges, a
/// read of `\inputlineno` is added in `sub/doc.tex`: the restart from a
/// checkpoint the convergence kept must not move that file's line.
#[test]
fn an_absolute_namesake_is_not_the_edited_file() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("lines-namesake");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let abs = dir.canonicalize().unwrap().join("sub").join("doc.tex");
    let sub: String = (0..80).map(|i| para(1000 + i, "ipsum")).collect();
    std::fs::write(&abs, &sub).unwrap();
    let inc = format!("\\input{{{}}}", abs.display());
    let doc = lines_doc("", 150, &[(60, &inc)]);
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc);
    let nl = doc.replacen("Paragraph 5 with the word", "Paragraph 5 with\nthe word", 1);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &nl)],
        "lines-namesake: a newline",
    );
    // a line read in the middle of sub/doc.tex, no line moved
    let sub2 = sub.replacen(
        "Paragraph 1050 with",
        "\\message{[sub line \\the\\inputlineno]}Paragraph 1050 with",
        1,
    );
    assert_ne!(sub2, sub);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("sub/doc.tex", &sub2)],
        "lines-namesake: a read in sub/doc.tex",
    );
}

/// `\immediate` writes of `\jobname-tmp.tex` (`Instance K says S.`), closed
/// at once: a temporary file written and read back (genvol.py's
/// vol-closed).
fn write_tmp(k: usize, s: &str) -> String {
    format!(
        "\\immediate\\openout\\tmp=\\jobname-tmp.tex\n\
         \\immediate\\write\\tmp{{Instance {k} says {s}.}}\n\\immediate\\closeout\\tmp\n\n"
    )
}

fn paras(from: usize, to: usize, word: &str) -> String {
    (from..to).map(|i| para(i, word)).collect()
}

/// #1348 (1): an edit adds a write of a temporary file that the document
/// wrote and closed before the edit's restart point and reads later, and
/// its compile is preempted after that write. The next compile abandons
/// it and gets the complete run back (`reattach_pending`), but no tail of
/// that run held the file (the run never opened it after the restart
/// point), so the disk kept the abandoned run's instance, and the record
/// of that open was dropped: a later restart between the document's own
/// write and its `\input` read the abandoned instance.
#[test]
fn an_abandoned_run_that_rewrote_a_closed_file_leaves_it_as_the_old_run() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("abandoned-rewrite");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |slot: &str, word: &str| {
        format!(
            "\\documentclass{{article}}\n\\newwrite\\tmp\n\\begin{{document}}\n{}{}\\clearpage\n\
             {}\\clearpage\n{slot}{}\\clearpage\n{}\\clearpage\n\\input{{\\jobname-tmp.tex}}\n\n{}\
             \\end{{document}}\n",
            paras(0, 3, "alpha"),
            write_tmp(0, "x"),
            paras(3, 6, "alpha"),
            paras(6, 9, "alpha"),
            paras(9, 12, word),
            paras(12, 15, "alpha"),
        )
    };
    let base = doc("", "alpha");
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // The new write, on the page after the restart point: preempted once
    // that page is out.
    std::fs::write(dir.join("doc.tex"), doc(&write_tmp(1, "yy"), "alpha")).unwrap();
    let r = h.cmd("compile-interrupt 1 1");
    assert!(r.contains("\"preempted\":true"), "not interrupted: {r}");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "the revert");
    // A restart after the document's write and before its read.
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("", "gamma"))],
        "an edit between the write and the read",
    );
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "its revert");
}

/// #2148 (sweep `sound-vol`, vol-closed `0:revert-after-interrupt`): a
/// temporary file written, closed and read back, then written again. An
/// edit after the read restarts at the page before it, between the first
/// write and the read, and takes checkpoints up to the edit (segment ones,
/// which the complete run did not take that far from the cursor): two in
/// the read, at its paragraphs' ends. It is preempted after the second
/// write. Its revert restarts at the newest of those, so the paused run is
/// settled (`settle_paused`), recording the file it truncated with what the
/// last complete run left there (`Baseline`: the second instance). The
/// restore put the first instance back (`system::instances_at`), and then
/// the baseline was written over it: the rest of the read found the second
/// instance's bytes. A file the run wrote and closed before the restart
/// point holds its own instance there, not what the last complete run left.
#[test]
fn a_settled_run_s_rewrite_does_not_replace_the_instance_a_restore_puts_back() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("settled-rewrite-instance");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // one line each, the second longer than the first
    let write = |text: &str| {
        format!(
            "\\immediate\\openout\\tmp=\\jobname-tmp.tex\n\\immediate\\write\\tmp{{{text}}}\n\
             \\immediate\\closeout\\tmp\n\n"
        )
    };
    let doc = |word: &str| {
        let mut s = String::from("\\documentclass{article}\n\\newwrite\\tmp\n\\begin{document}\n");
        for p in 0..4 {
            s += &paras(2 * p, 2 * p + 2, "alpha");
            if p == 3 {
                s += &write("Instance 0 says x.\\par Its second paragraph.\\par");
            }
            s += "\\clearpage\n";
        }
        s += "\\input{\\jobname-tmp.tex}\n";
        s += &paras(8, 9, word);
        s += &write(
            "Instance 1 says yy, at more length than the first instance, so that a read \
             from the first one's end finds more of it.\\par",
        );
        s += "\\clearpage\n\\input{\\jobname-tmp.tex}\n";
        s += &paras(9, 11, "alpha");
        s += "\\clearpage\n";
        s += &paras(11, 13, "alpha");
        s += "\\end{document}\n";
        s
    };
    let base = doc("alpha");
    // a segment checkpoint at every paragraph's end where one is taken:
    // none this far from the cursor in a run from scratch
    let pin = [
        ("FLASHTEX_SEGMENT_S", "0.000001"),
        ("FLASHTEX_TIMED_S", "0"),
        ("FLASHTEX_DENSE", "1"),
    ];
    let mut h = Host::start_env(&e, &dir, &pin);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    std::fs::write(dir.join("doc.tex"), doc("gamma")).unwrap();
    let r = h.cmd("compile-interrupt 1 1");
    assert!(r.contains("\"preempted\":true"), "not interrupted: {r}");
    assert_eq!(field(&r, "restart_pages"), "4", "the edit's restart: {r}");
    std::fs::write(dir.join("doc.tex"), &base).unwrap();
    std::fs::write(reference.join("doc.tex"), &base).unwrap();
    let r = h.cmd("compile");
    // (at a checkpoint of the paused run, which only a settled one keeps)
    assert_eq!(
        field(&r, "restart_mid_page"),
        "true",
        "the revert's restart: {r}"
    );
    check_against(&e, &dir, &reference, &r, "the revert");
}

/// #1348 (2): a temporary file the preamble writes and the body reads, then
/// writes again and reads, in a host that opened the document from a
/// stored S₀ (a host restart). The opens before S₀ were not stored, so
/// the new process did not know the preamble had written the file: a
/// restart at S₀ or a checkpoint before the body's write (`rewritten_since`)
/// read the body's instance.
#[test]
fn a_file_the_preamble_wrote_is_rewritten_after_a_host_restart() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("preamble-rewrite");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\\newwrite\\tmp\n{}\\begin{{document}}\n{}\\clearpage\n\
             {}\\clearpage\n\\input{{\\jobname-tmp.tex}}\n\n{}\\clearpage\n{}{}\
             \\input{{\\jobname-tmp.tex}}\n\n\\end{{document}}\n",
            write_tmp(0, "x"),
            paras(0, 3, "alpha"),
            paras(3, 6, word),
            paras(6, 9, "alpha"),
            write_tmp(1, "yy"),
            paras(9, 12, "alpha"),
        )
    };
    let base = doc("alpha");
    let s0 = dir.with_extension("s0");
    let _ = std::fs::remove_file(&s0);
    {
        let mut h = Host::start(&e, &dir);
        for k in 0..4 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let r = h.cmd(&format!("save {}", s0.display()));
        assert!(r.contains("\"saved\""), "{r}");
    }
    // A new process, from the stored S₀.
    let mut h = Host::start(&e, &dir);
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    let r = h.cmd(&format!("open {}", s0.display()));
    assert!(r.contains("\"mode\":\"open\""), "not opened from S0: {r}");
    check_against(&e, &dir, &reference, &r, "the open");
    for (word, what) in [
        ("gamma", "an edit before the first read"),
        ("alpha", "its revert"),
    ] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
    }
}

/// Lane BEAMER (1): a temporary file written and read back again and again
/// (beamer's `.vrb`, one instance per fragile frame). A checkpoint between
/// two instances is restorable only with the first instance put back on
/// disk: here the edit also adds an `\input` of the file before its second
/// write, which reads the first instance from scratch. Without the
/// put-back that read finds the second instance (the old run's last); with
/// the checkpoints refused, every edit after the first instance restarted
/// before it.
#[test]
fn a_restart_between_two_instances_of_a_rewritten_file_puts_the_first_back() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("instance-put-back");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |slot: &str, word: &str| {
        format!(
            "\\documentclass{{article}}\n\\newwrite\\tmp\n\\begin{{document}}\n{}{}\
             \\input{{\\jobname-tmp.tex}}\n\n\\clearpage\n{}\\clearpage\n{}{slot}\\clearpage\n\
             {}{}\\input{{\\jobname-tmp.tex}}\n\n\\clearpage\n{}\\end{{document}}\n",
            paras(0, 3, "alpha"),
            write_tmp(0, "x"),
            paras(3, 6, "alpha"),
            paras(6, 9, word),
            paras(9, 12, "alpha"),
            write_tmp(1, "yy"),
            paras(12, 15, "alpha"),
        )
    };
    let base = doc("", "alpha");
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("", "gamma"))],
        "an edit between the instances",
    );
    let restart: usize = field(&r, "restart_pages").parse().unwrap();
    assert!(restart >= 2, "restarted before the first instance: {r}");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "its revert");
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("\\input{\\jobname-tmp.tex}\n\n", "gamma"))],
        "a read of the first instance added between them",
    );
    let restart: usize = field(&r, "restart_pages").parse().unwrap();
    assert!(restart >= 2, "restarted before the first instance: {r}");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "its revert");
}

/// Lane BEAMER (3, #2006): a convergence jump after the new run opened the
/// rewritten file again. The new run's instance from that open is kept only
/// when the file is opened next, and that next open is the old run's, after
/// the convergence point: the jump appends it to the opens already done, so
/// no open was left to keep the instance, and every checkpoint between the
/// new run's open and the old run's next one was unrestorable (the second
/// edit restarted before the first instance's page). The jump now keeps it
/// from the file as the new run left it.
#[test]
fn an_instance_the_new_run_opened_before_a_jump_is_kept() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("instance-jump");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = "\\input{\\jobname-tmp.tex}\n\n";
    let doc = |w1: &str, w2: &str| {
        format!(
            "\\documentclass{{article}}\n\\newwrite\\tmp\n\\begin{{document}}\n\
             {}{}{input}\\clearpage\n{}\\clearpage\n{}{}{input}\\clearpage\n{}\\clearpage\n\
             {}\\clearpage\n{}{}{input}\\clearpage\n{}\\end{{document}}\n",
            paras(0, 3, "alpha"),
            write_tmp(0, "x"),
            paras(3, 6, w1),
            paras(6, 9, "alpha"),
            write_tmp(1, "yy"),
            paras(9, 12, "alpha"),
            paras(12, 15, w2),
            paras(15, 18, "alpha"),
            write_tmp(2, "zzz"),
            paras(18, 21, "alpha"),
        )
    };
    let base = doc("alpha", "alpha");
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // page 2: the new run writes the second instance (page 3) and converges
    // before the third (page 6)
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("gamma", "alpha"))],
        "an edit before the second instance",
    );
    assert_ne!(field(&r, "converged_at"), "null", "did not converge: {r}");
    let c: usize = field(&r, "converged_at").parse().unwrap();
    assert!(c < 6, "converged after the third instance: {r}");
    // page 5, between the jump's second and third instances
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("gamma", "delta"))],
        "an edit between the second and third instances",
    );
    let restart: usize = field(&r, "restart_pages").parse().unwrap();
    assert!(restart >= 4, "restarted before the second instance: {r}");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "the revert");
}

/// Lane BEAMER (2): beamer fragile frames, each writing `\jobname.vrb` and
/// reading it back. An edit restarts at its own frame, not before the first
/// fragile one, and one before later fragile frames converges: the old
/// run's later reads of the `.vrb` follow its own writes after the
/// convergence point (`reopened_after`). An edit inside a fragile frame's
/// body changes what is written there; every result equals a run from
/// scratch.
#[test]
fn beamer_fragile_frames_restart_near_and_converge() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("beamer-fragile-converge");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let frame = |i: usize, word: &str| {
        format!(
            "\\begin{{frame}}[fragile]{{Frame {i}}}\n  Text of frame {i}, the word {word}.\n\n  \
             \\begin{{verbatim}}  code {i}\\end{{verbatim}}\n\\end{{frame}}\n"
        )
    };
    let doc = |w: &[&str]| {
        let mut s = String::from("\\documentclass{beamer}\n\\begin{document}\n");
        for (i, word) in w.iter().enumerate() {
            s += &frame(i, word);
        }
        s + "\\end{document}\n"
    };
    let base = ["alpha"; 8];
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(&base))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (at, word, what) in [
        (6, "gamma", "an edit in a late fragile frame"),
        (6, "alpha", "its revert"),
        (1, "delta", "an edit in an early fragile frame"),
        (1, "alpha", "its revert"),
    ] {
        let mut w = base;
        w[at] = word;
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(&w))], what);
        let restart: usize = field(&r, "restart_pages").parse().unwrap();
        assert!(
            restart + 1 >= at,
            "{what}: restarted at page {restart}: {r}"
        );
        if at == 1 {
            assert_ne!(field(&r, "converged_at"), "null", "{what}: {r}");
        }
    }
}

/// #1591: one file under two names (here `alias/chapx.tex`, through a link
/// `alias` to the project's own directory), each opening
/// leaving a group open to the end. The edit is one shift: counted once per
/// name, it moved the groups' lines twice, every later test failed, and the
/// convergence came at the document's end.
#[test]
fn a_file_under_two_names_shifts_once() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("lines-alias");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(".", dir.join("alias")).unwrap();
    let mut chap: String = (0..12).map(|i| para(1000 + i, "ipsum")).collect();
    chap.push_str("\\begingroup\n");
    let doc = lines_doc(
        "",
        150,
        &[(10, "\\input{chapx}"), (30, "\\input{alias/chapx}")],
    );
    std::fs::write(dir.join("chapx.tex"), &chap).unwrap();
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc);
    let nl = chap.replacen(
        "Paragraph 1005 with the word",
        "Paragraph 1005 with\nthe word",
        1,
    );
    assert_ne!(nl, chap);
    for (text, what) in [(&nl, "a newline in chapx.tex"), (&chap, "its revert")] {
        let what = format!("lines-alias: {what}");
        let r = compile_and_check(&e, &mut h, &dir, &[("chapx.tex", text)], &what);
        let pages: usize = field(&r, "pages").parse().unwrap();
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        assert!(conv + 3 < pages, "{what}: converged late: {r}");
    }
}

/// The #1595 review's probe: `alias` is a link to the project directory
/// while names are resolved, then becomes a real directory with its own
/// `chapx.tex`. One compile then edits both files with the same line delta:
/// a late newline in the file read first, an early one in the file read
/// second, which reads `\inputlineno` below the first file's edit. The two
/// files' shifts are both kept: a resolution remembered from before the
/// swap took them for one file, dropped the second's shift, and the read
/// was no barrier.
#[test]
fn an_alias_replaced_by_a_directory_is_another_file() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    for (first, second) in [("chapx", "alias/chapx"), ("alias/chapx", "chapx")] {
        let tag = if first == "chapx" { "a" } else { "b" };
        let dir = e.dir.join(format!("lines-alias-swap-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(dir.with_extension("ref"));
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(".", dir.join("alias")).unwrap();
        let mut chap = String::new();
        chap.push_str(&para(1000, "ipsum"));
        chap.push_str(&para(1001, "ipsum"));
        chap.push_str("\\input{other}\n");
        chap.push_str("\\message{[chap line \\the\\inputlineno]}\n");
        for i in 1002..1020 {
            chap.push_str(&para(i, "ipsum"));
        }
        let other: String = (2000..2040).map(|i| para(i, "dolor")).collect();
        std::fs::write(dir.join("chapx.tex"), &chap).unwrap();
        std::fs::write(dir.join("other.tex"), &other).unwrap();
        let doc = lines_doc(
            "",
            40,
            &[
                (10, &format!("\\input{{{first}}}")),
                (30, &format!("\\input{{{second}}}")),
            ],
        );
        let mut h = Host::start(&e, &dir);
        settle(&e, &mut h, &dir, &doc);
        // names resolved: a newline through both names, and its revert
        let nl = chap.replacen(
            "Paragraph 1015 with the word",
            "Paragraph 1015 with\nthe word",
            1,
        );
        for (text, what) in [(&nl, "a newline"), (&chap, "its revert")] {
            let what = format!("lines-alias-swap-{tag}: {what}");
            compile_and_check(&e, &mut h, &dir, &[("chapx.tex", text)], &what);
        }
        // the link becomes a directory with its own copy
        std::fs::remove_file(dir.join("alias")).unwrap();
        std::fs::create_dir_all(dir.join("alias")).unwrap();
        std::fs::write(dir.join("alias").join("chapx.tex"), &chap).unwrap();
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[],
            &format!("lines-alias-swap-{tag}: swap"),
        );
        // a late newline in the file read first, an early one in the second
        let late = chap.replacen(
            "Paragraph 1015 with the word",
            "Paragraph 1015 with\nthe word",
            1,
        );
        let early = chap.replacen(
            "Paragraph 1001 with the word",
            "Paragraph 1001 with\nthe word",
            1,
        );
        let file = |n: &str| format!("{n}.tex");
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[(&file(first), &late), (&file(second), &early)],
            &format!("lines-alias-swap-{tag}: two files, one delta"),
        );
    }
}

/// The second #1595 review's probe: two different files, byte for byte the
/// same, edited the same way in one compile. Their edits are one shift
/// (`Pending::same_edit`), which must keep both names: with the second
/// file's name dropped, its openings' lines were never shifted and the run
/// did not converge.
#[test]
fn twin_files_edited_alike_both_shift() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("lines-twins");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut chap: String = (0..12).map(|i| para(1000 + i, "ipsum")).collect();
    chap.push_str("\\begingroup\n");
    let doc = lines_doc("", 150, &[(10, "\\input{chapx}"), (30, "\\input{chapy}")]);
    std::fs::write(dir.join("chapx.tex"), &chap).unwrap();
    std::fs::write(dir.join("chapy.tex"), &chap).unwrap();
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc);
    let nl = chap.replacen(
        "Paragraph 1005 with the word",
        "Paragraph 1005 with\nthe word",
        1,
    );
    assert_ne!(nl, chap);
    for (text, what) in [(&nl, "a newline in both"), (&chap, "its revert")] {
        let what = format!("lines-twins: {what}");
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("chapx.tex", text), ("chapy.tex", text)],
            &what,
        );
        let pages: usize = field(&r, "pages").parse().unwrap();
        let conv: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        assert!(conv + 3 < pages, "{what}: converged late: {r}");
    }
}

/// #1896 (lane LOG-PARITY): a chain of READ-REVALIDATE windows whose
/// second holds the end of one reading of the edited file and the whole read
/// (`\pdffilesize`) of the next, then restarts in that next reading, before
/// its edit. The file ends inside a group (`\begingroup`), so the state the
/// first reading leaves holds the group's line, below a newline typed in the
/// file: the restart point owed that line's shift, and the log printed the
/// old line at `\end` (`### semi simple group (level 1) entered at line
/// 121`, a scratch run 122). Read once under one name, then under two (a
/// link). Each line edit is followed by an edit late in the document, which
/// restarts from the corrected checkpoints, and both are reverted.
/// `FLASHTEX_TIMED_S` keeps the checkpoints to pages and read points, which
/// makes the windows the same in every run.
#[test]
fn a_revalidated_restart_in_a_second_reading_moves_the_first_readings_lines() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let mut at_read = 0;
    for (tag, second) in [("same", "chapx"), ("alias", "alias/chapx")] {
        let dir = e.dir.join(format!("lines-reread-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(dir.with_extension("ref"));
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(".", dir.join("alias")).unwrap();
        let mut chap: String = (0..60).map(|i| para(1000 + i, "ipsum")).collect();
        chap.push_str("\\begingroup\n");
        let doc = lines_doc(
            "",
            150,
            &[
                (60, "\\input{chapx}"),
                (61, &format!("\\input{{{second}}}")),
            ],
        );
        let late = doc.replacen("Paragraph 140 with", "Paragraph 140 now with", 1);
        assert_ne!(late, doc);
        std::fs::write(dir.join("chapx.tex"), &chap).unwrap();
        let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_TIMED_S", "1000")]);
        settle(&e, &mut h, &dir, &doc);
        for at in [1045, 1055, 1058] {
            let from = format!("Paragraph {at} with the word");
            let nl = chap.replacen(&from, &format!("Paragraph {at} with\nthe word"), 1);
            assert_ne!(nl, chap);
            for (file, text, what) in [
                ("chapx.tex", &nl, "a newline"),
                ("doc.tex", &late, "a late edit"),
                ("doc.tex", &doc, "its revert"),
                ("chapx.tex", &chap, "the newline's revert"),
            ] {
                let what = format!("lines-reread-{tag}: {what} (paragraph {at})");
                let r = compile_and_check(&e, &mut h, &dir, &[(file, text)], &what);
                if field(&r, "revalidated_at_read") == "true" {
                    at_read += 1;
                }
            }
        }
    }
    assert!(at_read > 0, "no compile revalidated at a read point");
}

/// Lane P4-MEMORY-BUDGET (`Obs::thin_pending`): a run that does not
/// converge -- extra text early on moves every later page break and label
/// -- thins the old run's future behind it (here once it is a page past its
/// restart page: `FLASHTEX_BRANCH_WINDOW=1`, and a restart point at most
/// input lines, `FLASHTEX_TIMED_S`, so that the thinning runs often). Each
/// compile equals from-scratch runs: the edit, its revert interrupted
/// mid-document and replaced by another edit (the thinned old run comes back
/// by reattach, then the new run converges with it), and the revert.
#[test]
fn a_rerun_thins_the_old_run_behind_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("thin-behind");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = refs_doc("", 40);
    let moved = refs_doc(&"Words that move every later page. ".repeat(40), 40);
    let late = base.replacen("Paragraph 200 with", "Paragraph 200 now with", 1);
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BRANCH_WINDOW", "1"),
            ("FLASHTEX_TIMED_S", "0.0000001"),
        ],
    );
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let thinned = |h: &mut Host| -> i64 {
        let m = h.cmd("mem");
        field(&m, "branch_thinned").parse().unwrap_or(0)
    };
    let t0 = thinned(&mut h);
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &moved)], "the move");
    assert!(r.contains("\"mode\":\"incremental\""), "the move: {r}");
    let t1 = thinned(&mut h);
    assert!(t1 > t0, "the move thinned nothing of the old run: {r}");
    // the revert, interrupted mid-document in its first pass, then a late
    // edit: the move's run comes back whole but for what was thinned
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    std::fs::write(dir.join("doc.tex"), &base).unwrap();
    let r = h.cmd("compile-interrupt 1 12");
    assert!(r.contains("\"preempted\":true"), "not interrupted: {r}");
    assert!(thinned(&mut h) > t1, "the revert thinned nothing: {r}");
    std::fs::write(dir.join("doc.tex"), &late).unwrap();
    std::fs::write(reference.join("doc.tex"), &late).unwrap();
    let r = h.cmd("compile");
    check_against(
        &e,
        &dir,
        &reference,
        &r,
        "a late edit after the interrupted revert",
    );
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "the revert");
    compile_and_check(&e, &mut h, &dir, &[], "settle again");
}

/// Issue #1562: with the working directory unchanged, a file appearing in a
/// `TEXMFHOME` subtree, a dangling link's target appearing, and the file
/// found becoming unreadable all change what a lookup finds; each
/// compile equals a scratch run.
#[test]
fn lookups_follow_the_directories_kpathsea_searched() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("lookup-dirs");
    let home = e.dir.join("lookup-dirs-home");
    let ext = e.dir.join("lookup-dirs-ext");
    for d in [&dir, &home, &ext] {
        let _ = std::fs::remove_dir_all(d);
    }
    let sub = home.join("tex/latex/flashprobe");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&ext).unwrap();
    std::fs::write(sub.join("flashother.sty"), "% other\n").unwrap();
    let home_s = home.to_string_lossy().into_owned();
    let env: [(&str, &str); 1] = [("TEXMFHOME", &home_s)];
    // directory times well in the past, a different one each time
    let mut tick = 0u64;
    let mut set_back = |d: &Path| {
        tick += 1;
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(600 - tick);
        std::fs::File::open(d).unwrap().set_modified(t).unwrap();
    };
    set_back(&sub);
    let body: String = (0..12).map(|i| para(i, "kappa")).collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\begin{{document}}\n{body}\
         \\IfFileExists{{flashprobe.sty}}{{\\typeout{{PROBE yes}}Probe: yes.}}{{\\typeout{{PROBE no}}Probe: no.}}\n\n\
         \\IfFileExists{{flashlink.sty}}{{\\typeout{{LINK yes}}Link: yes.}}{{\\typeout{{LINK no}}Link: no.}}\n\n\
         \\IfFileExists{{flashlocked.sty}}{{\\typeout{{LOCKED yes}}Locked: yes.}}{{\\typeout{{LOCKED no}}Locked: no.}}\n\n\
         \\newpage Closing words.\n\
         \\end{{document}}\n"
    );
    let mut h = Host::start_env(&e, &dir, &env);
    let check = |h: &mut Host, files: &[(&str, &str)], what: &str| -> String {
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let reference = dir.with_extension("ref");
        let _ = std::fs::remove_dir_all(&reference);
        copy_dir(&dir, &reference);
        let report = h.cmd("compile");
        check_against_env(&e, &dir, &reference, &report, what, &env);
        report
    };
    for _ in 0..3 {
        check(&mut h, &[("doc.tex", &doc)], "settle");
    }
    let says = |line: &str| -> bool {
        std::fs::read_to_string(dir.join("doc.log"))
            .unwrap_or_default()
            .lines()
            .any(|l| l == line)
    };
    assert!(says("PROBE no") && says("LINK no") && says("LOCKED no"));
    // a file appears in the subtree, then goes
    std::fs::write(sub.join("flashprobe.sty"), "% probe\n").unwrap();
    set_back(&sub);
    check(&mut h, &[], "the file appeared");
    check(&mut h, &[], "again");
    assert!(says("PROBE yes"));
    std::fs::remove_file(sub.join("flashprobe.sty")).unwrap();
    set_back(&sub);
    check(&mut h, &[], "the file went");
    assert!(says("PROBE no"));
    // a dangling link, whose target appears outside the subtree
    let target = ext.join("flashlink.sty");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, sub.join("flashlink.sty")).unwrap();
    set_back(&sub);
    // (an edit after the lookups: the run restarts after them, keeping
    // their answers, made again; what they depend on now includes the link)
    let closing = doc.replace("Closing words.", "Closing words, edited.");
    check(
        &mut h,
        &[("doc.tex", &closing)],
        "a dangling link, an edit after it",
    );
    check(&mut h, &[], "again");
    check(&mut h, &[], "again");
    assert!(says("LINK no"));
    std::fs::write(&target, "% target\n").unwrap();
    check(&mut h, &[], "the link's target appeared");
    assert!(says("LINK yes"));
    // the file found becomes unreadable
    std::fs::write(sub.join("flashlocked.sty"), "% locked\n").unwrap();
    set_back(&sub);
    check(&mut h, &[], "a readable file");
    check(&mut h, &[], "again");
    assert!(says("LOCKED yes"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let f = sub.join("flashlocked.sty");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o000)).unwrap();
        check(&mut h, &[], "the file became unreadable");
        assert!(says("LOCKED no"));
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        check(&mut h, &[], "readable again");
        assert!(says("LOCKED yes"));
    }
}

/// Performance modes (lane PERF-MODES, `crate::profile`): switching the mode
/// between compiles, live, changes only which checkpoints are kept (the
/// budget, the dense window), never the output. A tiny pinned budget keeps
/// retention thinning at every compile, so the dense window of each mode
/// (4, 16, 512 pages) decides what survives; the edits land near and far
/// from the last cursor.
#[test]
fn edits_across_performance_mode_switches_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("modes");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = r"\documentclass{article}
\usepackage{hyperref}
\begin{document}
\section{One}\label{one}
See page~\pageref{two}.
\input{body}
\section{Two}\label{two}
Back to page~\pageref{one}.
\input{body}
\end{document}
";
    let body: String = (0..60).map(|i| para(i, "alpha")).collect();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[("FLASHTEX_BUDGET", "65536"), ("FLASHTEX_TIMED_S", "0.0002")],
    );
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", doc), ("body.tex", &body)],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let modes = ["low-memory", "high-performance", "balanced", "low-memory"];
    let mut text = body.clone();
    for (k, (m, at)) in modes.iter().zip([55, 3, 30, 58]).enumerate() {
        let p = h.cmd(&format!("profile {m}"));
        assert!(p.contains(&format!("\"mode\":\"{m}\"")), "{p}");
        assert!(p.contains("\"budget\":65536"), "the pinned budget: {p}");
        let from = format!("Paragraph {at} with the word alpha");
        let to = format!(
            "Paragraph {at} with the word alph{}",
            (b'b' + k as u8) as char
        );
        text = text.replacen(&from, &to, 1);
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("body.tex", &text)],
            &format!("{m}: edit"),
        );
    }
    h.cmd("profile high-performance");
    compile_and_check(&e, &mut h, &dir, &[("body.tex", &body)], "revert");
    compile_and_check(&e, &mut h, &dir, &[], "settle again");
}

/// Copy `tests/images/NAME` into `dir` as `to`.
fn test_image(dir: &Path, name: &str, to: &str) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/images")
        .join(name);
    std::fs::copy(from, dir.join(to)).unwrap();
}

/// Settle `doc` in a host, store its S₀ in `s0`, and open that in a new
/// host (a host restart): the open must restore S₀ (mode `open`) and equal
/// scratch runs. Returns the new host.
fn reopen_from_stored_s0(e: &Env, dir: &Path, doc: &str, s0: &Path, what: &str) -> Host {
    let _ = std::fs::remove_file(s0);
    {
        let mut h = Host::start(e, dir);
        for k in 0..4 {
            let r = compile_and_check(e, &mut h, dir, &[("doc.tex", doc)], "settle");
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let r = h.cmd(&format!("save {}", s0.display()));
        assert!(r.contains("\"saved\""), "{what}: {r}");
    }
    let mut h = Host::start(e, dir);
    let reference = dir.with_extension("ref");
    copy_dir(dir, &reference);
    let r = h.cmd(&format!("open {}", s0.display()));
    assert!(
        r.contains("\"mode\":\"open\""),
        "{what}: not opened from S0: {r}"
    );
    check_against(e, dir, &reference, &r, what);
    h
}

/// (lane F-FONTKEY) BOX-MEMO's font version in a stored S₀ is a number of
/// the process that wrote it, and the process that opens it counts its own
/// versions from 1: the version after the first font changes of the body
/// was then the stored one's again, and a call recorded before those changes
/// replayed after them. Here a registered `\measure` reads
/// `\hyphenchar\font` at the start of the body and after each of 24 changes
/// of it, with every other key equal (`\count1` is reset before each call
/// and each follows a `]`). A host settles the document and stores S₀;
/// another opens it and types before the calls: every number typeset must
/// be the `\hyphenchar` of its place. Run with BOX-MEMO off, on and verify.
#[test]
fn a_stored_s0s_font_version_is_not_one_of_the_opening_process() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let calls: String = (1..=24)
        .map(|k| {
            format!(
                "\\global\\count1=0 \\hyphenchar\\font={} \\measure{{Hello}}[\\the\\count1]\n",
                100 + k
            )
        })
        .collect();
    let after = paras(0, 30, "beta");
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\hbox{{#1}}\\global\\count1=\\hyphenchar\\font \\endgroup}}\n\
             \\begin{{document}}\nSome {word} text.\n\n\
             []\\global\\count1=0 \\measure{{Hello}}[\\the\\count1]\n{calls}\\hyphenchar\\font=45 \\par\n\n\
             {after}\\end{{document}}\n"
        )
    };
    for mode in ["off", "on", "verify"] {
        let dir = e.dir.join(format!("s0-font-version-{mode}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let env = [
            ("FLASHTEX_BOXMEMO", mode),
            ("FLASHTEX_BOXMEMO_NAMES", "measure"),
            ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
        ];
        let s0 = dir.with_extension("s0");
        let _ = std::fs::remove_file(&s0);
        let first = doc("plain");
        {
            let mut h = Host::start_env(&e, &dir, &env);
            for k in 0..4 {
                let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
                if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                    break;
                }
            }
            let r = h.cmd(&format!("save {}", s0.display()));
            assert!(r.contains("\"saved\""), "{mode}: {r}");
        }
        // a new process opens the stored S₀
        let mut h = Host::start_env(&e, &dir, &env);
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let r = h.cmd(&format!("open {}", s0.display()));
        assert!(
            r.contains("\"mode\":\"open\""),
            "{mode}: not opened from S0: {r}"
        );
        check_against(&e, &dir, &reference, &r, &format!("{mode}: the open"));
        // edits before the calls: their windows record them, then replay
        for word in ["plainx", "plain", "plainx", "plain"] {
            let text = doc(word);
            let what = format!("{mode} {word}");
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], &what);
        }
    }
}

/// Lane COLD-OPEN: a stored S₀ whose preamble read images (`\pdfximage` of
/// two pages of one PDF, a PNG with alpha, a JPEG and a JBIG2 page) reopens
/// in a new host, equal to scratch runs, and the body's edits then run from
/// it; with an image file changed after the save, the open is refused with
/// a reason and the compile runs in full.
#[test]
fn a_stored_s0_with_images_reopens() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("s0-images");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    test_image(&dir, "pdf-hand.pdf", "img-a.pdf");
    test_image(&dir, "png-rgba8.png", "img-b.png");
    test_image(&dir, "jpg-rgb.jpg", "img-c.jpg");
    test_image(&dir, "jbig2-sequential.jb2", "img-d.jb2");
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\pdfximage page 2{{img-a.pdf}}\\edef\\imgA{{\\the\\pdflastximage}}\n\
             \\pdfximage width 2cm{{img-b.png}}\\edef\\imgB{{\\the\\pdflastximage}}\n\
             \\pdfximage width 2cm{{img-c.jpg}}\\edef\\imgC{{\\the\\pdflastximage}}\n\
             \\pdfximage width 2cm page 1{{img-d.jb2}}\\edef\\imgD{{\\the\\pdflastximage}}\n\
             \\pdfximage page 1{{img-a.pdf}}\\edef\\imgE{{\\the\\pdflastximage}}\n\
             \\begin{{document}}\n\
             {}\
             \\noindent\\pdfrefximage\\imgA\\par\\pdfrefximage\\imgB\\par\\clearpage\n\
             {}\
             \\noindent\\pdfrefximage\\imgC\\ \\pdfrefximage\\imgD\\par\\pdfrefximage\\imgE\n\
             \\end{{document}}\n",
            paras(0, 3, word),
            paras(3, 6, "alpha"),
        )
    };
    let base = doc("alpha");
    let s0 = dir.with_extension("s0");
    let mut h = reopen_from_stored_s0(&e, &dir, &base, &s0, "s0-images: the open");
    for (word, what) in [
        ("gamma", "s0-images: an edit after the open"),
        ("alpha", "s0-images: its revert"),
    ] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
    }
    drop(h);
    // An image changed after the save: a new host does not open S₀.
    test_image(&dir, "png-rgb8.png", "img-b.png");
    let mut h = Host::start(&e, &dir);
    let line = h.answer(&format!("open {}", s0.display()));
    assert!(
        line.contains("\"error\"") && line.contains("img-b.png"),
        "S0 opened with a changed image: {line}"
    );
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &base)],
        "s0-images: after the refused open",
    );
    assert!(r.contains("\"mode\":\"cold\""), "{r}");
}

/// Lane REVIEW-PDF: `-recorder` lists a file found in the current
/// directory as pdfTeX does (`INPUT defs.tex` for `\input`, not
/// `./defs.tex`: `system::record_file_as`; `INPUT ./defs.tex` for the
/// `\pdffilesize` of LaTeX's `\IfFileExists`), while the incremental
/// journal keeps the path found. Without `-recorder` the steps restart as
/// they say: a body edit keeps S₀, an edit of a file the preamble read
/// fails S₀'s key, and a stored S₀ reopens. With it (#2291, Commander
/// ruling) every compile runs from the format with a `.fls` of its own,
/// and an `open` of the stored S₀ is refused (the caller compiles, cold)
/// before anything is recorded: no stray `pdflatex<pid>.fls` is left.
/// Every compile equals scratch runs.
#[test]
fn the_recorder_leaves_the_journal_keys_alone() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\\input{{defs}}\n\\begin{{document}}\n{}\
             \\input{{body}}\n{}\\end{{document}}\n",
            paras(0, 8, word),
            paras(8, 16, "alpha"),
        )
    };
    let defs = |w: &str| format!("\\newcommand\\defword{{{w}}}\n");
    let body = |w: &str| format!("{}\\defword\n\n", paras(20, 24, w));
    let steps: Vec<(&str, Vec<(&str, String)>)> = vec![
        (
            "cold",
            vec![
                ("defs.tex", defs("one")),
                ("body.tex", body("beta")),
                ("doc.tex", doc("alpha")),
            ],
        ),
        ("a body edit", vec![("doc.tex", doc("gamma"))]),
        (
            "an edit of the preamble's file",
            vec![("defs.tex", defs("two"))],
        ),
        (
            "an edit of the body's file",
            vec![("body.tex", body("delta"))],
        ),
        ("a revert", vec![("doc.tex", doc("alpha"))]),
    ];
    const FIELDS: &[&str] = &[
        "mode",
        "restart_preamble",
        "restart_pages",
        "rerun_from",
        "converged_at",
        "revalidated",
    ];
    for recorder in [false, true] {
        let dir = e.dir.join(format!("recorder-{recorder}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let engine: &[&str] = if recorder { &["-recorder"] } else { &[] };
        let s0 = dir.with_extension("s0");
        let _ = std::fs::remove_file(&s0);
        let mut got = vec![];
        {
            let mut h = Host::start_engine(&e, &dir, &[], engine, UNTIMED, Stdio::null());
            for (what, files) in &steps {
                let files: Vec<(&str, &str)> =
                    files.iter().map(|(n, t)| (*n, t.as_str())).collect();
                let r = compile_and_check(&e, &mut h, &dir, &files, what);
                got.push(format!(
                    "{what}: {}",
                    FIELDS
                        .iter()
                        .map(|f| format!("{f}={}", field(&r, f)))
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
            }
            let r = h.cmd(&format!("save {}", s0.display()));
            assert!(r.contains("\"saved\""), "recorder {recorder}: {r}");
        }
        if recorder {
            // #2291: every pass from the format, a body edit included
            for g in &got {
                assert!(g.contains("mode=\"cold\""), "-recorder: not cold: {got:?}");
            }
            let fls = std::fs::read_to_string(dir.join("doc.fls")).unwrap_or_default();
            assert!(
                // (`\input`'s `open_input` spelling, and LaTeX's
                // `\IfFileExists`, whose `\pdffilesize` lists the lookup's)
                fls.lines().any(|l| l == "INPUT defs.tex")
                    && fls.lines().any(|l| l == "INPUT ./defs.tex"),
                "doc.fls does not list the files as pdfTeX does:\n{fls}"
            );
        } else {
            // (the steps test what they say: S₀ kept, then its key failing)
            assert!(
                got[1].contains("mode=\"incremental\" restart_preamble=false"),
                "{got:?}"
            );
            assert!(got[2].contains("restart_preamble=true"), "{got:?}");
        }
        let fls_files = |d: &Path| -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(d)
                .unwrap()
                .flatten()
                .map(|x| x.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".fls"))
                .collect();
            v.sort();
            v
        };
        let mut h = Host::start_engine(&e, &dir, &[], engine, UNTIMED, Stdio::null());
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let before = fls_files(&dir);
        // (not `cmd`: an error is an answer here)
        let r = h.answer(&format!("open {}", s0.display()));
        if recorder {
            assert!(
                r.contains("\"error\"") && r.contains("-recorder"),
                "-recorder: S0 opened: {r}"
            );
            assert_eq!(fls_files(&dir), before, "the refused open left a .fls");
            let r = compile_and_check(&e, &mut h, &dir, &[], "after the refused open");
            assert!(r.contains("\"mode\":\"cold\""), "{r}");
            assert_eq!(fls_files(&dir), ["doc.fls"], "a stray .fls");
        } else {
            assert!(
                r.contains("\"mode\":\"open\""),
                "recorder {recorder}: not opened from S0: {r}"
            );
            check_against(&e, &dir, &reference, &r, "the open");
        }
    }
}

/// Lane COLD-OPEN: a beamer document (its preamble declares the navigation
/// symbols' PDF images, `\pgfdeclareimage`) reopens from a stored S₀.
#[test]
fn a_stored_beamer_s0_reopens() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("s0-beamer");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{beamer}\n\\begin{document}\n");
        for k in 0..4 {
            let w = if k == 1 { word } else { "omega" };
            s.push_str(&format!(
                "\\begin{{frame}}{{Frame {k}}}\nFrame {k} with the word {w}.\n\\end{{frame}}\n"
            ));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let s0 = dir.with_extension("s0");
    let mut h = reopen_from_stored_s0(&e, &dir, &doc("omega"), &s0, "s0-beamer: the open");
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("omegb"))],
        "s0-beamer: an edit after the open",
    );
}

/// Reviewer (#1685): open S₀ in a new host and expect a refusal naming
/// `needle`.
fn rv_refused(e: &Env, dir: &Path, s0: &Path, needle: &str, what: &str) -> Host {
    let mut h = Host::start(e, dir);
    let line = h.answer(&format!("open {}", s0.display()));
    assert!(
        line.contains("\"error\"") && line.contains(needle),
        "{what}: S0 opened: {line}"
    );
    h
}

/// Reviewer (#1685): two pages of one JBIG2 file (one file table), two PNGs
/// with alpha, a grouped PDF page placed twice, `\pdflastximagecolordepth`
/// and `\pdflastximagepages` used in the body; a moved image refuses the
/// open, and the restored file opens again.
#[test]
fn rv1685_jbig2_pages_and_moved_file() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("rv1685-a");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    test_image(&dir, "pdf-hand.pdf", "img-a.pdf");
    test_image(&dir, "png-rgba8.png", "img-b.png");
    test_image(&dir, "png-ga8.png", "img-f.png");
    test_image(&dir, "jbig2-sequential.jb2", "img-d.jb2");
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\pdfximage page 2{{img-a.pdf}}\\edef\\imgA{{\\the\\pdflastximage}}\n\
             \\pdfximage width 2cm{{img-b.png}}\\edef\\imgB{{\\the\\pdflastximage}}\n\
             \\pdfximage width 2cm page 1{{img-d.jb2}}\\edef\\imgD{{\\the\\pdflastximage}}\n\
             \\pdfximage width 2cm page 2{{img-d.jb2}}\\edef\\imgG{{\\the\\pdflastximage}}\n\
             \\pdfximage width 2cm{{img-f.png}}\\edef\\imgF{{\\the\\pdflastximage}}\n\
             \\edef\\depth{{\\the\\pdflastximagecolordepth/\\the\\pdflastximagepages}}\n\
             \\begin{{document}}\n\
             {}\
             \\noindent\\pdfrefximage\\imgD\\ \\pdfrefximage\\imgB\\par\\depth\\clearpage\n\
             {}\
             \\noindent\\pdfrefximage\\imgG\\ \\pdfrefximage\\imgF\\ \\pdfrefximage\\imgA\\par\n\
             \\pdfrefximage\\imgA\n\
             \\end{{document}}\n",
            paras(0, 3, word),
            paras(3, 6, "alpha"),
        )
    };
    let base = doc("alpha");
    let s0 = dir.with_extension("s0");
    let mut h = reopen_from_stored_s0(&e, &dir, &base, &s0, "rv1685-a: the open");
    for (word, what) in [
        ("gamma", "rv1685-a: an edit after the open"),
        ("alpha", "rv1685-a: its revert"),
    ] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
    }
    drop(h);
    std::fs::rename(dir.join("img-d.jb2"), dir.join("moved.jb2")).unwrap();
    drop(rv_refused(
        &e,
        &dir,
        &s0,
        "img-d.jb2",
        "rv1685-a: moved image",
    ));
    std::fs::rename(dir.join("moved.jb2"), dir.join("img-d.jb2")).unwrap();
    let mut h = Host::start(&e, &dir);
    let r = h.cmd(&format!("open {}", s0.display()));
    assert!(r.contains("\"mode\":\"open\""), "rv1685-a: restored: {r}");
}

/// Reviewer (#1685): images written before S₀ (`\immediate\pdfximage`, and a
/// grouped PDF page placed in an `\immediate\pdfxform`) refuse the open; the
/// full run then equals scratch.
#[test]
fn rv1685_written_before_s0_refuses() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("rv1685-b");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    test_image(&dir, "pdf-hand.pdf", "img-a.pdf");
    test_image(&dir, "png-rgba8.png", "img-b.png");
    let doc = format!(
        "\\documentclass{{article}}\n\
         \\pdfximage page 2{{img-a.pdf}}\\edef\\imgA{{\\the\\pdflastximage}}\n\
         \\setbox0\\hbox{{\\pdfrefximage\\imgA}}\\immediate\\pdfxform0\\edef\\fm{{\\the\\pdflastxform}}\n\
         \\immediate\\pdfximage width 2cm{{img-b.png}}\\edef\\imgB{{\\the\\pdflastximage}}\n\
         \\begin{{document}}\n\
         {}\
         \\noindent\\pdfrefxform\\fm\\ \\pdfrefximage\\imgB\\par\n\
         \\end{{document}}\n",
        paras(0, 3, "alpha"),
    );
    let s0 = dir.with_extension("s0");
    let _ = std::fs::remove_file(&s0);
    {
        let mut h = Host::start(&e, &dir);
        for k in 0..4 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let r = h.cmd(&format!("save {}", s0.display()));
        assert!(r.contains("\"saved\""), "rv1685-b: {r}");
    }
    let mut h = rv_refused(&e, &dir, &s0, "written", "rv1685-b: written before S0");
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "rv1685-b: cold");
    assert!(r.contains("\"mode\":\"cold\""), "rv1685-b: {r}");
}

/// `\pdffilesize` and `\pdffilemoddate` of a user file are reads of it
/// (`system::note_size_read`, `system::note_stamp`), not only lookups: the
/// size of the main file, taken in the preamble and printed in the body,
/// changes with a letter in the title (a restart before S₀) and with one in
/// the body (a restart from S₀ on, which kept the old size: 132 for 133);
/// the modification time of a file read in the preamble and in the body
/// changes with the file touched, its content the same, alone or with an
/// edit. A preamble checkpoint after every line. Every compile equals
/// scratch runs, whose copy of the file has the same time.
#[test]
fn file_size_and_mod_date_are_reads_of_the_file() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("filesize");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sty = "\\ProvidesPackage{p}\n\\xdef\\fs{\\pdffilesize{\\jobname.tex}}\n\
               \\xdef\\md{\\pdffilemoddate{stamp.tex}}\n";
    let body: String = (0..12).map(|i| para(i, "theta")).collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{p}}\n\\title{{A title}}\n\
         \\begin{{document}}\n\\maketitle\n{body}Size \\fs, date \\md, now \
         \\pdffilemoddate{{stamp.tex}}.\n\\end{{document}}\n"
    );
    let stamp = dir.join("stamp.tex");
    let at = |t: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(t);
    let touch = |p: &Path, t: u64| {
        std::fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(at(t))
            .unwrap()
    };
    std::fs::write(&stamp, "% a file whose date is read\n").unwrap();
    touch(&stamp, 1_600_000_000);
    let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_PREAMBLE_LINE_S", "0.000001")]);
    // (the scratch runs' copy of `stamp.tex` gets its time too)
    let mut step = |text: Option<&str>, t: Option<u64>, what: &str| {
        if let Some(text) = text {
            std::fs::write(dir.join("doc.tex"), text).unwrap();
        }
        if let Some(t) = t {
            touch(&stamp, t);
        }
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let t = std::fs::metadata(&stamp).unwrap().modified().unwrap();
        std::fs::File::options()
            .write(true)
            .open(reference.join("stamp.tex"))
            .unwrap()
            .set_modified(t)
            .unwrap();
        let r = h.cmd("compile");
        check_against(&e, &dir, &reference, &r, what);
        r
    };
    std::fs::write(dir.join("p.sty"), sty).unwrap();
    for k in 0..4 {
        let r = step(Some(&doc), None, "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let title = doc.replacen("A title", "A titlex", 1);
    let body2 = doc.replacen("Paragraph 3 with", "Paragraph 3 withx", 1);
    step(Some(&title), None, "a letter in the title");
    step(Some(&doc), None, "the revert");
    step(Some(&body2), None, "a letter in the body");
    step(Some(&doc), None, "the revert");
    step(None, Some(1_600_000_100), "the date file touched");
    step(
        Some(&body2),
        Some(1_600_000_200),
        "touched, and a letter in the body",
    );
    step(Some(&doc), None, "the revert");
}

/// Lane COLD-FIXED (`src/fmtimage.rs`): a run from the format after the
/// first in a process installs the first load's image instead of reading
/// the format again, when the state before the load is the same. Edits of
/// the class options run from the format; with `FLASHTEX_FMT_IMAGE=verify`
/// each such load is made anyway and compared with the image word for word,
/// and every compile equals scratch runs. (Unix only: elsewhere no image
/// is kept, `fmtimage::Ident::of`.)
#[test]
fn a_format_loaded_again_is_its_first_load() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // No image is kept of a format younger than the racy window (2 s).
    let made = std::fs::metadata(e.fmt.join("pdflatex.fmt"))
        .and_then(|m| m.modified())
        .unwrap();
    while made.elapsed().unwrap_or_default() < std::time::Duration::from_millis(2100) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let dir = e.dir.join("fmt-image");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |opt: &str| {
        let body: String = (0..12).map(|i| para(i, "omega")).collect();
        format!(
            "\\documentclass[{opt}]{{article}}\n\\usepackage{{amsmath}}\n\n\
             \\begin{{document}}\n\\section{{One}}\\label{{one}}\n{body}\
             See page~\\pageref{{one}}.\n\\end{{document}}\n"
        )
    };
    let log = dir.with_extension("stderr");
    // (with the image verified; with it used; and Low Memory, which keeps none)
    for (verify, lean) in [(true, false), (false, false), (true, true)] {
        let err = std::fs::File::create(&log).unwrap();
        let env: &[(&str, &str)] = if verify {
            &[("FLASHTEX_FMT_IMAGE", "verify")]
        } else {
            &[]
        };
        let args: &[&str] = if lean {
            &["--profile", "low-memory"]
        } else {
            &[]
        };
        let mut h = Host::start_full(&e, &dir, args, env, Stdio::from(err));
        for (k, opt) in ["11pt", "12pt", "11pt", "10pt"].iter().enumerate() {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(opt))], opt);
            if k > 0 {
                assert_eq!(field(&r, "mode"), "\"cold\"", "{opt}: {r}");
            }
        }
        drop(h);
        let said = std::fs::read_to_string(&log).unwrap();
        assert!(!said.contains("MISMATCH"), "{said}");
        if verify && lean {
            assert!(
                !said.contains("fmtimage: verified"),
                "Low Memory kept an image: {said}"
            );
        } else if verify && cfg!(unix) {
            assert!(
                said.contains("fmtimage: verified"),
                "no load was the image's: {said}"
            );
        }
    }
}

/// READ-REVALIDATE (`crate::revalidate`): `\include` takes each chapter's
/// `\pdffilesize` (expl3's `\file_full_name:n`), a read of the chapter
/// (#1724), so every checkpoint after it had consumed the chapter and an
/// edit deep in it restarted at the chapter's start. The restart there now
/// runs to the next page and compares itself with the old run; equal, it
/// restarts near the edit instead. Where the size is only looked up by
/// `\include` or compared with `\ifnum`, the comparison holds
/// (`revalidated: true`); where it is typeset on a page, kept in a macro a
/// later page prints, or the chapter's date is kept, it does not (`false`),
/// and the run goes on from the chapter's start. Every compile equals
/// scratch runs.
#[test]
fn a_size_read_that_left_nothing_does_not_hold_the_restart_back() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let para = |c: usize, i: usize| {
        format!(
            "Chapter {c} paragraph {i} with the word theta, and enough text to fill a few \
             lines of the page so that the chapter ships several pages; math $a^{i}+b$ and \
             more words to make it long enough.\n\n"
        )
    };
    // (the chapter's text after its title: `head`)
    let chapter_with = |c: usize, head: &str| -> String {
        format!("\\chapter{{Chapter {c}}}\n{head}")
            + &(0..40).map(|i| para(c, i)).collect::<String>()
    };
    // (case, what goes before `\include{ch3}`, after the last chapter, at
    // the start of the third, whether the comparison holds: `None`, either.
    // A read at the chapter's start is a second window: the first, from
    // before `\include`, can hold at the read point after `\include`'s
    // read when a checkpoint lies between the two reads -- the segment
    // checkpoints' timing decides -- and the second, from there, fails at
    // the chapter's own read; lane LATE-EDIT)
    let cases = [
        ("only \\include's lookup", "", "", "", Some(true)),
        (
            "compared",
            "\\ifnum\\pdffilesize{ch3.tex}>0 \\relax\\fi\n",
            "",
            "",
            Some(true),
        ),
        (
            "typeset on a page of its own",
            "The third chapter has \\pdffilesize{ch3.tex} bytes.\\clearpage\n",
            "",
            "",
            Some(false),
        ),
        (
            // (the state at the next page is the same: only the page shipped
            // differs, which the comparison of the output finds)
            "typeset on the chapter's first page",
            "",
            "",
            "This chapter has \\pdffilesize{ch3.tex} bytes.\n\n",
            None,
        ),
        (
            // (the state is the same: only the log and the terminal differ)
            "written to the log",
            "",
            "",
            "\\typeout{The size of chapter 3: \\pdffilesize{ch3.tex}}\n",
            None,
        ),
        (
            // (review of #1736: a file written and closed in the window, read
            // back at the end -- the state at the next page is the same)
            "written to a file read back",
            "",
            "Size file: \\input{sz.txt}\n",
            "\\newwrite\\szf\\immediate\\openout\\szf=sz.txt \
             \\immediate\\write\\szf{\\pdffilesize{ch3.tex}}\\immediate\\closeout\\szf\n",
            None,
        ),
        (
            "written to a file, its digest typeset",
            "",
            "Digest \\pdfmdfivesum file {sz.txt}.\n",
            "\\newwrite\\szf\\immediate\\openout\\szf=sz.txt \
             \\immediate\\write\\szf{\\pdffilesize{ch3.tex}}\\immediate\\closeout\\szf\n",
            None,
        ),
        (
            "kept",
            "\\edef\\chsz{\\pdffilesize{ch3.tex}}\n",
            "Stored size \\chsz.\n",
            "",
            Some(false),
        ),
        (
            "a date kept",
            "\\edef\\chmd{\\pdffilemoddate{ch3.tex}}\n",
            "Stored date \\chmd.\n",
            "",
            Some(false),
        ),
    ];
    for (i, (case, before, after, head, held)) in cases.iter().enumerate() {
        let chapter = |c: usize| chapter_with(c, if c == 3 { head } else { "" });
        let dir = e.dir.join(format!("revalidate-{i}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = format!(
            "\\documentclass[openany]{{book}}\n\\begin{{document}}\n\\tableofcontents\n\\include{{ch1}}\n\
             \\include{{ch2}}\n{before}\\include{{ch3}}\n\\include{{ch4}}\n{after}\\end{{document}}\n"
        );
        let mut files: Vec<(String, String)> = (1..=4)
            .map(|c| (format!("ch{c}.tex"), chapter(c)))
            .collect();
        files.push(("doc.tex".into(), doc));
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let mut h = Host::start(&e, &dir);
        // (each write of `ch3.tex` gets a time of its own, seconds apart,
        // and the scratch runs' copy the same: `\pdffilemoddate` reads it)
        let mut tick = 1_600_000_000u64;
        let mut step = |files: &[(&str, &str)], what: &str| {
            for (name, text) in files {
                std::fs::write(dir.join(name), text).unwrap();
            }
            tick += 100;
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(tick);
            let reference = dir.with_extension("ref");
            let set = |d: &Path| {
                std::fs::File::options()
                    .write(true)
                    .open(d.join("ch3.tex"))
                    .unwrap()
                    .set_modified(t)
                    .unwrap()
            };
            set(&dir);
            copy_dir(&dir, &reference);
            set(&reference);
            let r = h.cmd("compile");
            check_against(&e, &dir, &reference, &r, what);
            r
        };
        for k in 0..4 {
            let r = step(&refs, &format!("{case}: settle"));
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let mut ch3 = chapter(3);
        for k in 0..3 {
            ch3 = ch3.replacen("paragraph 30 with", "paragraph 30 withx", 1);
            let what = format!("{case}: edit {k}");
            let r = step(&[("ch3.tex", &ch3)], &what);
            assert_eq!(field(&r, "mode"), "\"incremental\"", "{what}: {r}");
            // (where it does not hold: tried and failed, or no window)
            eprintln!("{what}: revalidated {}", field(&r, "revalidated"));
            match held {
                Some(true) => {
                    assert_eq!(field(&r, "revalidated"), "true", "{what}: {r}");
                    // (compared at the read point after `\include`'s read,
                    // not at the end of the chapter's first page; a file
                    // read whole twice has one, after the first read, which
                    // the window to it does not cover: "compared")
                    if i == 0 {
                        assert_eq!(field(&r, "revalidated_at_read"), "true", "{what}: {r}");
                    }
                }
                Some(false) => assert_ne!(field(&r, "revalidated"), "true", "{what}: {r}"),
                None => {}
            }
        }
        step(&[("ch3.tex", &chapter(3))], &format!("{case}: revert"));
    }
}

/// READ-REVALIDATE's comparison made after the run (REVALIDATE.md §10): once
/// it held for a window, the next keystroke there restarts near the edit at
/// once and compares when its run is complete. Here the chapter's size
/// leaves nothing behind while it is below a bound, and a macro the last
/// page prints once it is over it: the keystroke that crosses the bound,
/// and the one that crosses it back, go on from the old state on trust,
/// and the comparison after the run must find it and make the pages from
/// the window on again. Every compile equals scratch runs.
#[test]
fn a_comparison_after_the_run_finds_a_size_that_shows_after_all() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let chapter = |c: usize| -> String {
        format!("\\chapter{{Chapter {c}}}\n")
            + &(0..40)
                .map(|i| {
                    format!(
                        "Chapter {c} paragraph {i} with the word theta, and enough text to fill \
                         a few lines of the page so that the chapter ships several pages; math \
                         $a^{i}+b$ and more words to make it long enough.\n\n"
                    )
                })
                .collect::<String>()
    };
    let typed = |n: usize| {
        chapter(3).replacen(
            "paragraph 30 with",
            &format!("paragraph 30 with{}", "x".repeat(n)),
            1,
        )
    };
    let dir = e.dir.join("revalidate-after");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // (one whole read of `ch3.tex`: the size's; the chapter is read by the
    // primitive, without a lookup of LaTeX's. The page ends before the
    // size's read, as `\include` ends it, and the penalty builds the page
    // right after it: a read point with no page since the restart point)
    let doc = format!(
        "\\documentclass[openany]{{book}}\n\\begin{{document}}\n\\def\\late{{small}}\n\
         \\input{{ch1}}\n\\input{{ch2}}\n\
         \\clearpage\n\
         \\ifnum\\pdffilesize{{ch3.tex}}>{} \\gdef\\late{{large}}\\fi\\penalty0\n\
         \\csname @@input\\endcsname ch3.tex\n\
         \\input{{ch4}}\nThe third chapter is \\late.\n\\end{{document}}\n",
        chapter(3).len() + 4
    );
    let mut files: Vec<(String, String)> = (1..=4)
        .map(|c| (format!("ch{c}.tex"), chapter(c)))
        .collect();
    files.push(("doc.tex".into(), doc));
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    // (segment checkpoints on, for the read points, but none by the time)
    let mut h = Host::start_env(
        &e,
        &dir,
        &[("FLASHTEX_SEGMENT_S", "1000"), ("FLASHTEX_TIMED_S", "0")],
    );
    let mut step = |files: &[(&str, &str)], what: &str| {
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let r = h.cmd("compile");
        check_against(&e, &dir, &reference, &r, what);
        r
    };
    for k in 0..4 {
        let r = step(&refs, "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // (letters typed: 5 is over the bound, and back under it at 4)
    let (mut trusted, mut failed) = (0, 0);
    for (k, n) in [1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 3, 2].into_iter().enumerate() {
        let what = format!("key {k}, {n} letters");
        let r = step(&[("ch3.tex", &typed(n))], &what);
        let after = field(&r, "revalidated_after") == "true";
        let held = field(&r, "revalidated") == "true";
        eprintln!("{what}: after {after}, held {held}");
        trusted += usize::from(after && held);
        failed += usize::from(after && !held);
        if k == 4 || k == 9 {
            assert!(!held, "{what} crossed the bound: {r}");
        }
    }
    assert!(trusted > 0, "no keystroke compared after its run");
    assert!(failed > 0, "no comparison after a run failed");
}

/// A key that comes when the comparison left for after the run is due, or
/// while it is made, is not kept waiting for it (22 ms of typesetting on
/// *Infinite Descent*'s chapters): the compile stops there, and the
/// comparison stays owed. The size shows after all once five letters are
/// typed, which no stopped compile finds; the first compile that nothing
/// stops does, and equals a scratch run.
#[test]
fn a_key_does_not_wait_for_the_comparison_after_the_run() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let chapter = |c: usize, typed: usize| -> String {
        format!("\\chapter{{Chapter {c}}}\n")
            + &(0..40)
                .map(|i| {
                    format!(
                        "Chapter {c} paragraph {i} with{} the word theta, and enough text to \
                         fill a few lines of the page so that the chapter ships several pages; \
                         math $a^{i}+b$ and more words to make it long enough.\n\n",
                        "x".repeat(if c == 3 && i == 30 { typed } else { 0 })
                    )
                })
                .collect::<String>()
    };
    let dir = e.dir.join("revalidate-stopped");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // (as in `a_comparison_after_the_run_finds_a_size_that_shows_after_all`,
    // with text between the restart point and the size's read, and a label
    // and a contents page, which later passes read)
    let doc = format!(
        "\\documentclass[openany]{{book}}\n\\begin{{document}}\n\\def\\late{{small}}\n\
         \\tableofcontents\n\\input{{ch1}}\n\\input{{ch2}}\n\
         \\clearpage\nA line before the third chapter.\n\n\
         \\ifnum\\pdffilesize{{ch3.tex}}>{} \\gdef\\late{{large}}\\fi\\penalty0\n\
         \\csname @@input\\endcsname ch3.tex\n\
         \\input{{ch4}}\nThe third chapter is \\late.\n\\end{{document}}\n",
        chapter(3, 0).len() + 4
    );
    std::fs::write(dir.join("doc.tex"), doc).unwrap();
    for c in 1..=4 {
        std::fs::write(dir.join(format!("ch{c}.tex")), chapter(c, 0)).unwrap();
    }
    let mut h = Host::start_env(
        &e,
        &dir,
        // (a run asks inside a page where it notes a node for the display list)
        &[
            ("FLASHTEX_SEGMENT_S", "1000"),
            ("FLASHTEX_TIMED_S", "0"),
            ("FLASHTEX_DISPLAY_LIST", "/dev/null"),
        ],
    );
    let reference = dir.with_extension("ref");
    for _ in 0..4 {
        copy_dir(&dir, &reference);
        let r = h.cmd("compile");
        check_against(&e, &dir, &reference, &r, "settle");
    }
    for nth in [1, 2] {
        // (typed up past the bound, then back under it)
        for (from, to) in [(0, 6), (6, 1)] {
            let what = format!("asked {nth} times, {from} to {to} letters");
            // the files a scratch run starts from: the last complete compile's
            copy_dir(&dir, &reference);
            let (mut n, mut stopped) = (from, 0);
            while n != to {
                n = if to > n { n + 1 } else { n - 1 };
                std::fs::write(dir.join("ch3.tex"), chapter(3, n)).unwrap();
                let r = h.cmd(&format!("compile-interrupt-owed {nth}"));
                stopped += usize::from(field(&r, "preempted") == "true");
                eprintln!("{what}: {n}: {}", field(&r, "preempted"));
            }
            assert!(stopped >= 3, "{what}: {stopped} compiles stopped");
            std::fs::copy(dir.join("ch3.tex"), reference.join("ch3.tex")).unwrap();
            let r = h.cmd("compile");
            check_against(&e, &dir, &reference, &r, &what);
        }
    }
}

/// While the user types, a run that has typeset its page and converged goes
/// on to the jump and the document's end, which no key can stop, only if it
/// will be over by the next key; else it waits for that key, which then
/// finds it stopped. The compile after the last key equals a scratch run.
#[test]
fn a_run_that_would_not_be_over_by_the_next_key_waits_for_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("next-key");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = |typed: usize| -> String {
        let mut t = String::from("\\documentclass{article}\n\\begin{document}\n");
        for i in 0..80 {
            t += &format!(
                "Paragraph {i} with{} a few words, and enough of them to fill some lines of \
                 the page, so that the document ships several pages and the run after a key \
                 converges long before its end.\n\n",
                "x".repeat(if i == 20 { typed } else { 0 })
            );
        }
        t + "\\end{document}\n"
    };
    std::fs::write(dir.join("doc.tex"), text(0)).unwrap();
    let mut h = Host::start(&e, &dir);
    let reference = dir.with_extension("ref");
    for _ in 0..3 {
        copy_dir(&dir, &reference);
        let r = h.cmd("compile");
        check_against(&e, &dir, &reference, &r, "settle");
    }
    copy_dir(&dir, &reference);
    for (typed, due, stops) in [(1, 60_000, "false"), (2, 0, "true"), (3, 0, "true")] {
        std::fs::write(dir.join("doc.tex"), text(typed)).unwrap();
        let r = h.cmd(&format!("compile-key-due {due}"));
        assert_eq!(
            field(&r, "preempted"),
            stops,
            "the next key in {due} ms: {r}"
        );
    }
    std::fs::write(dir.join("doc.tex"), text(4)).unwrap();
    std::fs::copy(dir.join("doc.tex"), reference.join("doc.tex")).unwrap();
    let r = h.cmd("compile");
    check_against(&e, &dir, &reference, &r, "the last key");
}

/// READ-REVALIDATE's comparison after the run and AUX-SHIFT: a page added
/// after the window keeps its checkpoints, and the second pass puts the new
/// page count into their states. The comparison refuses such a state, so
/// the next key in the window must not go on before it: it would typeset
/// the pages from the window on twice. Every compile equals scratch runs.
#[test]
fn a_key_in_a_held_window_after_a_catch_up_compares_first() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let chapter = |c: usize, typed: usize, added: bool| -> String {
        let mut s = format!("\\chapter{{Chapter {c}}}\n");
        for i in 0..40 {
            s.push_str(&format!(
                "Chapter {c} paragraph {i} with{} the word theta, and enough text to fill a few \
                 lines of the page so that the chapter ships several pages; math $a^{i}+b$ and \
                 more words to make it long enough.\n\n",
                "x".repeat(if i == 30 { typed } else { 0 })
            ));
            if added && i == 20 {
                s.push_str("\\newpage\\null\\newpage\n");
            }
        }
        s
    };
    let dir = e.dir.join("revalidate-catch-up");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // (`ch3.tex` as in `a_comparison_after_the_run_finds_a_size_that_shows_after_all`)
    let doc = "\\documentclass[openany]{book}\n\\begin{document}\n\\input{ch1}\n\\input{ch2}\n\
               \\clearpage\n\
               \\ifnum\\pdffilesize{ch3.tex}>1000000 \\gdef\\late{large}\\fi\\penalty0\n\
               \\csname @@input\\endcsname ch3.tex\n\\input{ch4}\n\\end{document}\n";
    std::fs::write(dir.join("doc.tex"), doc).unwrap();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_SEGMENT_S", "1000"),
            ("FLASHTEX_TIMED_S", "0"),
            ("FLASHTEX_AUX_SHIFT", "1"),
        ],
    );
    let mut step = |typed: usize, added: bool, what: &str| {
        for c in 1..=4 {
            let t = chapter(c, if c == 3 { typed } else { 0 }, c == 4 && added);
            let f = dir.join(format!("ch{c}.tex"));
            if std::fs::read_to_string(&f).is_ok_and(|old| old == t) {
                continue;
            }
            std::fs::write(f, t).unwrap();
        }
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let r = h.cmd("compile");
        check_against(&e, &dir, &reference, &r, what);
        r
    };
    for _ in 0..3 {
        step(0, false, "settle");
    }
    let after = |r: &str| field(r, "revalidated_after") == "true";
    step(1, false, "a key");
    let r = step(2, false, "a second key");
    assert!(after(&r), "the window is not held: {r}");
    for (typed, added) in [(3, true), (4, false)] {
        let what = format!("a page added: {added}");
        let r = step(typed - 1, added, &what);
        assert_eq!(field(&r, "passes"), "2", "{what}: {r}");
        let what = format!("the first key after it ({what})");
        let r = step(typed, added, &what);
        assert!(!after(&r), "{what}: went on before its comparison: {r}");
    }
}

/// Lane LATE-EDIT (Infinite Descent x2, the late page): a destination
/// `\pdfdest` makes (hyperref's anchors) has three words it sets only at
/// the shipout, holding whatever the memory held. Two runs that allocated
/// differently before it leave different words there: on the book a
/// BOX-MEMO replay (it frees no scratch nodes) made the revalidation's
/// comparison at the chapter's next page fail at the keystroke after the
/// first, and the run went on from the chapter's start (4 pages instead of
/// 1). Here boxes made and dropped in a group when the chapter's size is
/// odd do the same at every keystroke. The words are read only with a
/// `\pdfsetmatrix` in effect, which the old run between the comparison and
/// the restart point never had: they are not compared there (a later read
/// of them redoes the compile: lane REVIEW,
/// `a_kept_destination_shipped_under_a_matrix_after_a_revalidation`). Every
/// keystroke revalidates, and every compile equals scratch runs.
#[test]
fn a_revalidation_leaves_out_what_a_destination_never_set() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // (case, what paragraphs 3-12 of chapter 3, on the comparison's page
    // and the next ones, have, whether the comparison holds: with a matrix
    // in effect at a destination after it the words are compared. With no
    // matrix the comparison holds even where the runs' memory differs,
    // marking what it keeps (`pdftex::garbage`): every keystroke
    // revalidates. With one, the old run's later reads of the words refuse
    // the comparison only when the memory differs: on macOS it did;
    // in the Linux debug build it did not (nightly 41318867031, "workspace,
    // debug profile"). Not asserted: what the memory happened to hold is no
    // property of the engine's, and every compile equals scratch runs
    // either way)
    let cases = [
        ("no matrix", "", Some(true)),
        (
            "a matrix after the comparison",
            "\\pdfsave\\pdfsetmatrix{1 0 0 1}\\pdfdest name{m\\the\\inputlineno} xyz\\pdfrestore ",
            None,
        ),
    ];
    for (n, (case, matrix, held)) in cases.iter().enumerate() {
        let para =
            |c: usize, i: usize| {
                format!(
                "\\hypertarget{{t{c}-{i}}}{{Chapter {c}}} paragraph {i} with the word theta, and \
                 enough text to fill a few lines of the page so that the chapter ships several \
                 pages; math $a^{i}+b$ and more {}words to make it long enough.\n\n",
                if (3..=12).contains(&i) && c == 3 { matrix } else { "" }
            )
            };
        // (a scratch box made and dropped when the size is odd: the
        // destination made next, kept in a box register past the next page
        // and shipped at the chapter's end, takes its node's place, holding
        // its dimensions)
        let chapter = |c: usize| -> String {
            format!(
                "\\chapter{{Chapter {c}}}\n\\begingroup\\ifodd\\pdffilesize{{ch{c}.tex}} \
                 \\setbox0\\hbox{{abc}}\\fi\\endgroup\
                 \\global\\setbox3\\hbox{{\\pdfdest name{{keep{c}}} xyz\\relax}}\n"
            ) + &(0..40).map(|i| para(c, i)).collect::<String>()
                + "\\box3\n"
        };
        let dir = e.dir.join(format!("revalidate-dest-{n}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = "\\documentclass[openany]{book}\n\\usepackage{hyperref}\n\
                   \\begin{document}\n\\tableofcontents\n\\include{ch1}\n\\include{ch2}\n\
                   \\include{ch3}\n\\include{ch4}\n\\end{document}\n";
        let mut files: Vec<(String, String)> = (1..=4)
            .map(|c| (format!("ch{c}.tex"), chapter(c)))
            .collect();
        files.push(("doc.tex".into(), doc.into()));
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let mut h = Host::start_env(&e, &dir, UNTIMED);
        let mut step = |files: &[(&str, &str)], what: &str| {
            for (name, text) in files {
                std::fs::write(dir.join(name), text).unwrap();
            }
            let reference = dir.with_extension("ref");
            copy_dir(&dir, &reference);
            let r = h.cmd("compile");
            check_against(&e, &dir, &reference, &r, what);
            r
        };
        for k in 0..4 {
            let r = step(&refs, &format!("{case}: settle"));
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        // (a letter typed and deleted, as the app's typing does)
        let (plain, typed) = (
            chapter(3),
            chapter(3).replacen("paragraph 30 with", "paragraph 30 withx", 1),
        );
        for k in 0..4 {
            let what = format!("{case}: edit {k}");
            let r = step(
                &[("ch3.tex", if k % 2 == 0 { &typed } else { &plain })],
                &what,
            );
            assert_eq!(field(&r, "mode"), "\"incremental\"", "{what}: {r}");
            if *held == Some(true) {
                assert_eq!(field(&r, "revalidated"), "true", "{what}: {r}");
            }
        }
    }
}

/// Review of #1908 (lane REVIEW): a destination whose unset words differ
/// between the runs at READ-REVALIDATE's comparison, kept in a box register
/// past the restart point `P2` and shipped there with a `\pdfsetmatrix` in
/// effect. The old run had no matrix in effect between `P1` and `P2`, but
/// the run from `P2` is live and reads the words (`set_rect_dimens` under
/// `matrixused`): with the old run's words, its PDF was not a scratch
/// run's (`/XYZ 160.667` for `-3920.03`), (a) with the matrix in the old
/// run after `P2` and (b) with no matrix anywhere until the edit put it in.
/// Now (a) does not revalidate (the old run reads such words after the
/// comparison: `carry_garbage`) and runs on from `P0`, and in (b) the
/// comparison marks the old run's states it goes on from
/// (`pdftex::garbage`), and the read of the destination's words in them
/// redoes the compile from the format (`Session::garbage_redo`). The
/// compiles between them, with no matrix, revalidate, and every compile
/// equals scratch runs.
#[test]
fn a_kept_destination_shipped_under_a_matrix_after_a_revalidation() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let para = |c: usize, i: usize| {
        format!(
            "\\hypertarget{{t{c}-{i}}}{{Chapter {c}}} paragraph {i} with the word theta, and \
             enough text to fill a few lines of the page so that the chapter ships several \
             pages; math $a^{i}+b$ and more words to make it long enough.\n\n"
        )
    };
    // (the scratch box made and dropped when the size is odd leaves its
    // dimensions in the destination's unset words; the destination ships
    // at the chapter's end, after the edit, under a half turn)
    let chapter = |c: usize| -> String {
        format!(
            "\\chapter{{Chapter {c}}}\n\\begingroup\\ifodd\\pdffilesize{{ch{c}.tex}} \
             \\setbox0\\hbox{{abc}}\\fi\\endgroup\
             \\global\\setbox3\\hbox{{\\pdfdest name{{keep{c}}} xyz\\relax}}\n"
        ) + &(0..40).map(|i| para(c, i)).collect::<String>()
            + if c == 3 {
                "\\noindent\\pdfsave\\pdfsetmatrix{-1 0 0 -1}\\box3\\pdfrestore\\par\n"
            } else {
                "\\box3\n"
            }
    };
    let dir = e.dir.join("revalidate-dest-matrix-late");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = "\\documentclass[openany]{book}\n\\usepackage{hyperref}\n\
               \\begin{document}\n\\tableofcontents\n\\include{ch1}\n\\include{ch2}\n\
               \\include{ch3}\n\\include{ch4}\n\\end{document}\n";
    let mut files: Vec<(String, String)> = (1..=4)
        .map(|c| (format!("ch{c}.tex"), chapter(c)))
        .collect();
    files.push(("doc.tex".into(), doc.into()));
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let mut h = Host::start_env(&e, &dir, UNTIMED);
    let mut step = |files: &[(&str, &str)], what: &str| {
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let r = h.cmd("compile");
        eprintln!(
            "{what}: revalidated {}, cold {}",
            field(&r, "revalidated"),
            field(&r, "cold_reason")
        );
        check_against(&e, &dir, &reference, &r, what);
        r
    };
    let redone = |r: &str| field(r, "cold_reason").contains("unset words");
    for k in 0..4 {
        let r = step(&refs, "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let (plain, typed) = (
        chapter(3),
        chapter(3).replacen("paragraph 30 with", "paragraph 30 withx", 1),
    );
    // (a)
    for k in 0..4 {
        let what = format!("edit {k}");
        let r = step(
            &[("ch3.tex", if k % 2 == 0 { &typed } else { &plain })],
            &what,
        );
        assert!(!redone(&r), "{what}: redone: {r}");
        assert_ne!(field(&r, "revalidated"), "true", "{what}: {r}");
    }
    // (the next keystroke puts the matrix in, after the restart point the
    // previous compile took: the run from there ships the destination it
    // kept from the old run)
    let unturned = |s: &str| {
        s.replace(
            "\\pdfsave\\pdfsetmatrix{-1 0 0 -1}\\box3\\pdfrestore",
            "\\box3",
        )
    };
    for k in 0..4 {
        let t = if k % 2 == 0 {
            unturned(&typed)
        } else {
            unturned(&plain)
        };
        let what = format!("unturned edit {k}");
        let r = step(&[("ch3.tex", &t)], &what);
        assert!(!redone(&r), "{what}: redone: {r}");
        assert_eq!(field(&r, "revalidated"), "true", "{what}: {r}");
    }
    // (b) (every compile since the last turned one kept its destination:
    // one typed now differs from it)
    let r = step(&[("ch3.tex", &typed)], "the matrix put in, a letter typed");
    assert!(redone(&r), "(b): not redone: {r}");
}

/// Review of #1908 (lane REVIEW), the convergence test's own rule: it
/// leaves a destination's unset words out when the old run's future has no
/// `\pdfsetmatrix` in effect, and the jump keeps the old run's checkpoints,
/// with the old run's words in a destination kept in a box register. A
/// later compile that puts a matrix around that box's shipout restarts at
/// one of them and ships the old words, where a scratch run ships its own
/// (before the detector: the PDF differed by its `/XYZ`). The jump marks
/// the old run's states (`pdftex::garbage`), and the later compile's read
/// of the words redoes it from the format. Every compile equals scratch
/// runs.
#[test]
fn a_destination_kept_past_a_convergence_shipped_later_under_a_matrix() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("converge-dest-matrix-later");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |scratch: bool, turned: bool| {
        let mut s =
            String::from("\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n");
        for i in 0..60 {
            if i == 8 {
                if scratch {
                    s.push_str("\\begingroup\\setbox0\\hbox{abc}\\endgroup");
                }
                s.push_str("\\global\\setbox3\\hbox{\\pdfdest name{keep} xyz\\relax}\n");
            }
            s.push_str(&para(i, "alpha"));
        }
        s.push_str(if turned {
            "\\noindent\\pdfsave\\pdfsetmatrix{-1 0 0 -1}\\box3\\pdfrestore\\par\n"
        } else {
            "\\box3\n"
        });
        s + "\\end{document}\n"
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc(true, false))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc(false, false))],
        "the scratch box taken out",
    );
    assert_ne!(field(&r, "converged_at"), "null", "{r}");
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc(false, true))],
        "the matrix put in",
    );
    assert!(
        field(&r, "cold_reason").contains("unset words"),
        "not redone: {r}"
    );
}

/// Lane REVIEW: a BOX-MEMO replay neither makes nor frees its call's
/// scratch nodes, so a destination made after it, where the normal path's
/// scratch box was, has other unset words, and a `\pdfsetmatrix` in effect
/// at its shipout reads them (in INITEX with `FLASHTEX_BOXMEMO=on` the
/// PDF was 2,767 bytes against 2,779 with it off). In the host the replay
/// marks the memory (`pdftex::garbage`), and the read redoes the compile
/// from the format with BOX-MEMO off: the PDF equals scratch's.
#[test]
fn a_destination_shipped_under_a_matrix_after_a_box_memo_replay() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("boxmemo-dest-matrix");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| {
        let mut s = String::from(
            "\\documentclass{article}\n\\usepackage{hyperref}\n\\newcount\\k\n\
             \\def\\measure#1{\\begingroup\\setbox0\\hbox{\\vrule width#1 height 3pt depth 2pt}\
             \\global\\dimen1=\\wd0 \\endgroup}\n\\begin{document}\n",
        );
        for i in 0..30 {
            s.push_str(&para(i, if i == 10 { word } else { "alpha" }));
            if i >= 10 {
                s.push_str(
                    "\\measure{2pt}\\global\\advance\\k by 1 \\noindent\\pdfsave\\pdfsetmatrix{-1 0 0 -1}\
                     \\hbox{\\pdfdest name{d\\the\\k} xyz\\relax}\\pdfrestore\\par\n",
                );
            }
        }
        s + "\\end{document}\n"
    };
    let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_BOXMEMO_NAMES", "measure")]);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("gamma"))], "an edit");
    assert!(
        field(&r, "cold_reason").contains("unset words"),
        "not redone: {r}"
    );
    // (BOX-MEMO is off for the session from there: no redo)
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("alpha"))],
        "its revert",
    );
    assert!(!field(&r, "cold_reason").contains("unset words"), "{r}");
}

/// `\setbox n=\copy n` keeps its list in an edit's pages
/// (changes/boxself.ch): the freed copy pdfTeX makes there is not made, so a
/// destination made after it has other unset words. A document whose
/// `\pdfsetmatrix` never holds a destination is not redone; one that gets
/// its first with an edit is, once; one opened with them never keeps a
/// list, and is not redone. Every compile equals scratch runs.
#[test]
fn a_destination_shipped_under_a_matrix_after_a_box_kept_by_its_copy() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |word: &str, dests: bool| {
        let mut s = String::from(
            "\\documentclass{article}\n\\usepackage{hyperref}\n\\newcount\\k\n\\begin{document}\n",
        );
        for i in 0..30 {
            s.push_str(&para(i, if i == 10 { word } else { "alpha" }));
            if i >= 10 {
                s.push_str(
                    "\\setbox1\\vbox{\\hbox{\\vrule width 7pt height 3pt}\\kern1pt\\hbox{abc}}%\n\
                     \\setbox1=\\copy1 \\ht1=5pt {\\setbox1=\\copy1 \\setbox1=\\copy1 \\dp1=1pt \\copy1 }\\setbox1=\\copy1 \\wd1=9pt \\box1\n\
                     \\global\\advance\\k by 1 \\noindent\\pdfsave\\pdfsetmatrix{-1 0 0 -1}\\hbox to0pt{",
                );
                if dests {
                    s.push_str("\\pdfdest name{d\\the\\k} ");
                }
                s.push_str("xyz\\hss}\\pdfrestore\\par\n");
            }
        }
        s + "\\end{document}\n"
    };
    for opened_with in [false, true] {
        let dir = e.dir.join(format!("boxself-dest-matrix-{opened_with}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // (no macro named: only the kept lists change the memory)
        let mut h = Host::start_env(
            &e,
            &dir,
            &[
                ("FLASHTEX_BOXMEMO_NAMES", "none"),
                ("FLASHTEX_BOXMEMO_SPANS", ""),
            ],
        );
        for k in 0..4 {
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc("alpha", opened_with))],
                "settle",
            );
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        for (word, dests, redone) in [
            ("gamma", opened_with, false),
            ("alpha", opened_with, false),
            ("gamma", true, !opened_with),
            ("alpha", true, false),
        ] {
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc(word, dests))],
                "an edit",
            );
            assert_eq!(
                field(&r, "cold_reason").contains("unset words"),
                redone,
                "{opened_with} {word} {dests}: {r}"
            );
        }
    }
}

/// Review of #1724: a whole read between `\document`'s start and S₀'s
/// anchor is left out of S₀'s key (`host::whole_after_arm`: `\document`'s
/// `\IfFileExists{\jobname.aux}` takes the `.aux`'s size). One that keeps
/// what it read, in a `begindocument/before` hook, must still be read again
/// when its file changes: (A) the `.aux`'s size, with a `\label` added (the
/// next pass reads a longer `.aux`); (B) the main file's size, with a
/// letter typed in the body. And where only `\document`'s own lookup reads
/// the `.aux`, an added `\label` still restarts after the anchor. Every
/// compile equals scratch runs.
#[test]
fn a_size_read_at_the_document_start_is_read_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let body: String = (0..12).map(|i| para(i, "zeta")).collect();
    let doc = |hook: &str, extra: &str| {
        format!(
            "\\documentclass{{article}}\n{hook}\\begin{{document}}\n\\section{{One}}\\label{{one}}\n\
             {body}{extra}Kept: \\csname x\\endcsname. See~\\ref{{one}}.\n\\end{{document}}\n"
        )
    };
    let aux = "\\AddToHook{begindocument/before}{\\xdef\\x{\\pdffilesize{\\jobname.aux}}}\n";
    let tex = "\\AddToHook{begindocument/before}{\\xdef\\x{\\pdffilesize{\\jobname.tex}}}\n";
    // (#1727: `\\document` wrapped, the original called last; the wrapper's
    // `\\xdef` reads before the document's-start request is served, so the
    // read is S0's key's, and D restarts from the preamble's last checkpoint)
    let wrap_aux = "\\let\\myolddoc\\document\\def\\document{\\xdef\\x{\\pdffilesize{\\jobname.aux}}\\myolddoc}\n";
    let wrap_tex = "\\let\\myolddoc\\document\\def\\document{\\xdef\\x{\\pdffilesize{\\jobname.tex}}\\myolddoc}\n";
    // (case, the hook, the edit)
    let cases = [
        ("A: the .aux's size", aux, "\\section{Two}\\label{two}\n"),
        ("B: the main file's size", tex, "A letter: x.\n"),
        ("no hook", "", "\\section{Two}\\label{two}\n"),
        (
            "C: a wrapped \\document reads the .aux's size",
            wrap_aux,
            "\\section{Two}\\label{two}\n",
        ),
        (
            "D: a wrapped \\document reads the main file's size",
            wrap_tex,
            "A letter: x.\n",
        ),
    ];
    for (i, (case, hook, extra)) in cases.iter().enumerate() {
        let dir = e.dir.join(format!("arm-read-{i}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start(&e, &dir);
        let first = doc(hook, "");
        for k in 0..4 {
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &first)],
                &format!("{case}: settle"),
            );
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let edited = doc(hook, extra);
        let what = format!("{case}: the edit");
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &edited)], &what);
        if i == 1 {
            // (B: the main file's length changed, the hook's size with it:
            // the comparison at the anchor fails, the run goes on from the
            // document's start)
            assert_eq!(field(&r, "arm_revalidated"), "false", "{what}: {r}");
        }
        compile_and_check(&e, &mut h, &dir, &[], &format!("{case}: settle again"));
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &first)],
            &format!("{case}: the revert"),
        );
    }
}

/// #2834: `\document`'s checkpoint before its `.aux` lookup (`Layer::arm_ck`,
/// where `arm_window` restarts when the `.aux`'s size changed) is the first
/// compile's `.aux` point when that compile found no `.aux`. A later pass
/// takes the `.aux` point again, elsewhere, and retention, which pinned the
/// `.aux` point and not the arm checkpoint, then dropped it once the cursor
/// was far from page 0: every later pass after an `.aux` that changed size
/// ran from the format ("its checkpoint is not kept"; on Infinite Descent x2
/// a `\newpage` cost a second pass of all 1,152 pages). Every compile
/// equals scratch runs.
#[test]
fn the_document_start_checkpoint_outlives_retention() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("arm-kept");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |extra: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for k in 0..60 {
            if k % 10 == 0 {
                s.push_str(&format!("\\section{{Part {k}}}\\label{{sec:{k}}}\n"));
            }
            s.push_str(&para(k, "alpha"));
            if k == 45 {
                s.push_str(extra);
            }
        }
        s.push_str("See section~\\ref{sec:10} on page~\\pageref{sec:10}.\n\\end{document}\n");
        s
    };
    // (retention keeps the page checkpoints within one page of the cursor)
    let mut h = Host::start_env(&e, &dir, &[("FLASHTEX_DENSE", "1")]);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(""))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let modes = |r: &str| -> String {
        let at = r.find("\"pass_modes\":[").map_or(r.len(), |i| i + 14);
        r[at..].split(']').next().unwrap_or("").to_string()
    };
    for (extra, what) in [
        // (a letter far from page 0: the cursor moves there)
        ("A letter: x.\n", "a letter late in the body"),
        // (a label: the next pass reads a longer `.aux`)
        ("\\section{Late}\\label{late}\n", "a label late in the body"),
        ("", "the label taken out"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(extra))], what);
        assert!(
            !modes(&r).contains("cold"),
            "{what}: a pass ran from the format: {r}"
        );
    }
}

/// #2834: a pass whose `.aux` changed but gives every entry the meaning it
/// had (a label defined twice, whose first definition the edit changed: the
/// second one wins) patches no entry into the kept checkpoints (L5,
/// `Session::defpatch`). They stay the old run's states, so the next edit
/// converges with them. Before, the empty patch counted as one, and every
/// test of the next compile was refused ("holds meanings a later .aux
/// changed"): on *Infinite Descent* x2, every edit after a `\newpage`
/// re-typeset the rest of the book. Every compile equals scratch runs.
#[test]
fn an_aux_that_changes_no_meaning_patches_nothing() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("aux-no-meaning");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |extra: bool, word: &str| {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        s.push_str(&para(1, "lorem"));
        if extra {
            s.push_str("\\begin{equation}b\\end{equation}\n");
        }
        s.push_str(
            "\\begin{equation}a\\label{x}\\end{equation}\n\\newpage\n\
             \\setcounter{equation}{10}\n\\begin{equation}c\\label{x}\\end{equation}\n\
             See (\\ref{x}).\n\n",
        );
        for p in 2..=30 {
            s.push_str(&para(p, if p == 25 { word } else { "lorem" }));
            if p % 3 == 0 {
                s.push_str("\\newpage\n");
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start_env(&e, &dir, UNTIMED);
    for _ in 0..2 {
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc(false, "lorem"))],
            "settle",
        );
    }
    // (the first label's number changes: the `.aux` changes, no meaning)
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc(true, "lorem"))],
        "an equation more",
    );
    assert!(field(&r, "passes") != "1", "the .aux did not change: {r}");
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc(true, "ipsum"))],
        "a word on a late page",
    );
    assert_ne!(field(&r, "converged_at"), "null", "no convergence: {r}");
}

/// Lane MEMORY-SAFETY (docs/evidence/mem-soak-2026-10-04/): a long session
/// of edits that converge keeps the session's bookkeeping the size of its
/// checkpoints. Every converged compile used to add a position correction,
/// with a copy of the objects the new run wrote, to every later checkpoint,
/// and keep those of checkpoints dropped since: 1,200 edits on plain-120
/// left 300,000 of them. Now each checkpoint holds one composed correction
/// (`reloc` counts checkpoints, `reloc_bytes` their size), and the hook's
/// list of the checkpoints it took (`taken`) forgets dropped ones. The
/// output is still that of a from-scratch run, after edits that move the
/// end's PDF objects back and forth many times.
#[test]
fn a_long_session_keeps_its_bookkeeping_bounded() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("soak");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |a: &str, b: &str| -> String {
        let mut s =
            String::from("\\documentclass{article}\n\\usepackage{hyperref}\n\\begin{document}\n");
        for k in 0..200 {
            let word = match k {
                40 => a,
                130 => b,
                _ => "gamma",
            };
            s.push_str(&para(k, word));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc("gamma", "gamma"))],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let num = |m: &str, k: &str| -> i64 {
        field(m, k)
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("{k} in {m}"))
    };
    let words = ["gammx", "gamma", "gammxy", "gamma", "gam", "gamma"];
    let (mut converged, mut at_20, mut max_ck) = (0, 0, 0);
    for i in 0..60 {
        let w = words[i % words.len()];
        let files = if (i / 6) % 2 == 0 {
            doc(w, "gamma")
        } else {
            doc("gamma", w)
        };
        let what = format!("edit {i}");
        let r = if i % 15 == 14 {
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &files)], &what)
        } else {
            std::fs::write(dir.join("doc.tex"), &files).unwrap();
            h.cmd("compile")
        };
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        if field(&r, "converged_at") != "null" {
            converged += 1;
        }
        let m = h.cmd("mem");
        let ck = num(&m, "checkpoints");
        max_ck = max_ck.max(ck);
        assert!(
            num(&m, "reloc") <= ck,
            "{what}: corrections of dropped checkpoints: {m}"
        );
        // `taken` is pruned once it holds twice the retained and pending
        // checkpoints (+ 64): a run's pending branch (the old run's
        // checkpoints after its restart point) and its new ones are each
        // at most what was retained, so it stays under four times that
        assert!(
            num(&m, "taken") <= 4 * max_ck + 65,
            "{what}: `taken` grows: {m}"
        );
        if i == 20 {
            at_20 = num(&m, "reloc_bytes");
        }
        if i > 20 {
            // composed corrections are bounded by the places edited and
            // the objects written, not by the number of edits
            assert!(
                num(&m, "reloc_bytes") <= 2 * at_20 + 64 * 1024,
                "{what}: corrections grow: {m}"
            );
        }
    }
    assert!(converged >= 40, "only {converged} of 60 edits converged");
}

/// READ-TRACK (`crate::dormant`, docs/design/engine-v2/READ-TRACK.md): a
/// command with an optional argument, alone on its line, peeks at the next
/// line before it typesets its pages. Keystrokes at the start of that line
/// after the first leave the peeked token as it was and change only the
/// line's unread rest: the old run's pages are kept up to its last page
/// before it reads the line, prints one or opens an input level, and the run
/// goes on live from there. Every compile equals a scratch run.
#[test]
fn a_dormant_line_is_kept_until_it_is_read() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // `\tail`'s pages, with `mid` in the middle of them
    let tail = |mid: &str| -> String {
        let a: String = (0..80).map(|i| para(i, "tail")).collect();
        let b: String = (80..160).map(|i| para(i, "tail")).collect();
        format!("{a}{mid}{b}")
    };
    let doc = |pre: &str, mid: &str, end: &str, line: &str| -> String {
        let body: String = (0..40).map(|i| para(i, "body")).collect();
        let more: String = (0..60).map(|i| para(i, "more")).collect();
        format!(
            "\\documentclass{{article}}\n{pre}\
             \\newcommand\\tail[1][]{{#1{}{end}}}\n\\newcommand\\more{{{more}}}\n\
             \\begin{{document}}\n{body}\\tail\n{line}\\end{{document}}\n",
            tail(mid)
        )
    };
    let chunk: String = (0..6).map(|i| para(i, "chunk")).collect();
    let words: String = (0..400).map(|i| format!("\\w{{w{i}}}")).collect();
    let cases: Vec<(&str, String)> = vec![
        // the line is `\end{document}`'s: kept to the last page
        ("end", doc("", "", "", "")),
        // read, then more pages from the same line: kept up to the read
        ("read", doc("", "", "", "Zword \\more\n")),
        // read, then more pages from the same line than the jump would keep:
        // not worth it (`dormant::worth`), the run converges or re-runs as
        // without the rule
        ("mid", doc("", "", "", "Zword \\more\\more\\more\n")),
        // read at a page's start (`\clearpage`), opening a file at once: an
        // edit of that file restarts at the kept page, whose state must hold
        // the line as the last keystroke left it
        ("late", doc("", "", "\\clearpage", "Z\\input{chunk}\n")),
        // `\show` prints the line in the middle of the pages
        ("show", doc("", "\\showthe\\count0\n\n", "", "")),
        // `\input` reads `first` in the middle of the pages
        ("input", doc("", "\\input{chunk}\n", "", "")),
        // `\csname` writes above `first`, which every keystroke moves
        (
            "csname",
            doc(
                "\\def\\w#1{\\csname @firstofone\\endcsname{#1} }\n",
                &words,
                "",
                "",
            ),
        ),
    ];
    for (name, text) in &cases {
        let dir = e.dir.join(format!("dormant-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("chunk.tex"), &chunk).unwrap();
        let mut h = Host::start(&e, &dir);
        settle(&e, &mut h, &dir, text);
        let at = text.find("\\tail\n").unwrap() + "\\tail\n".len();
        let mut cur = text.clone();
        let mut dormant = 0;
        for k in 0..3 {
            cur.insert(at + k, 'x');
            let what = format!("dormant {name}: keystroke {}", k + 1);
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &cur)], &what);
            assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
            if k == 0 {
                // the peeked token changed: not a dormant line
                assert_eq!(field(&r, "dormant"), "false", "{what}: {r}");
            }
            if field(&r, "dormant") == "true" {
                dormant += 1;
                assert_ne!(field(&r, "rerun_from"), "null", "{what}: {r}");
            }
        }
        if *name == "mid" {
            assert_eq!(
                dormant, 0,
                "dormant mid: a jump that keeps fewer pages than it re-runs"
            );
        }
        if matches!(*name, "end" | "csname" | "read" | "late") {
            assert!(dormant >= 1, "dormant {name}: no jump");
        }
        if *name == "late" {
            let piece = chunk.replace("chunk", "piece");
            let r = compile_and_check(&e, &mut h, &dir, &[("chunk.tex", &piece)], "dormant piece");
            assert!(r.contains("\"mode\":\"incremental\""), "piece: {r}");
        }
    }
}

/// Pages 1 to 5, one with `word`; a command that peeks at the next line,
/// `line`, typesets pages 6 to 19 and only then reads it; and pages 20 to 27.
/// No `.aux`: another number of pages in it runs the whole document again,
/// and nothing the first pass got wrong would show.
fn dormant_doc(word: &str, line: &str) -> String {
    let pages = |n: std::ops::Range<usize>, word: &str| -> String {
        n.map(|i| format!("{}\\newpage\n", para(i, word))).collect()
    };
    format!(
        "\\documentclass{{article}}\n\\nofiles\n\\newcommand\\tail[1][]{{#1{}}}\n\
         \\begin{{document}}\n{}{}{}\\tail\n{line}\n\n{}\\end{{document}}\n",
        pages(10..24, "tail"),
        pages(1..2, "body"),
        pages(2..3, word),
        pages(3..6, "body"),
        pages(30..38, "more")
    )
}

/// A run of `dormant_doc` in `dir`, with another `word` and other letters in
/// `line` than the run before it, stopped after its comparison passed over
/// the line not read yet and before the jump to the old run: the host, the
/// run's report, `word` and `line`. The directory as it found it is beside
/// `dir` (`.ref`); `log` is the host's stderr.
fn stopped_past_a_dormant_line(
    e: &Env,
    dir: &Path,
    log: &Path,
    env: &[(&str, &str)],
) -> (Host, String, String, String) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let err = std::fs::File::create(log).unwrap();
    let mut all = vec![("FLASHTEX_INCR_DEBUG", "1")];
    all.extend(UNTIMED.iter().chain(env));
    let mut h = Host::start_full(e, dir, &[], &all, Stdio::from(err));
    for _ in 0..3 {
        let text = dormant_doc("body", "Zword");
        let r = compile_and_check(e, &mut h, dir, &[("doc.tex", &text)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    // (stopped the NTH time the run asks, sooner by one after a stop past the
    // jump and later after one before the comparison passed: a run asks a few
    // times more or less than the one before it)
    let (mut near, mut nth) = (false, 1);
    for i in 0..60 {
        // (the letter the command peeked at stays)
        let c = (b'a' + i % 26) as char;
        let (word, line) = (format!("bo{c}y"), format!("Z{c}word"));
        std::fs::write(dir.join("doc.tex"), dormant_doc(&word, &line)).unwrap();
        copy_dir(dir, &dir.with_extension("ref"));
        let at = std::fs::metadata(log).unwrap().len() as usize;
        let r = h.cmd(&format!("compile-interrupt 1 1 {nth}"));
        let passed = said_since(log, at)
            .lines()
            .any(|l| l.contains("a dormant line (") && l.contains(", kept to checkpoint"));
        // (not one stopped after the jump, on its way to the end)
        if passed && field(&r, "converged_at") == "null" {
            assert_eq!(field(&r, "preempted"), "true", "{r}");
            return (h, r, word, line);
        }
        near |= passed;
        nth = match (passed, near) {
            (true, _) => nth - 1,
            (false, true) => nth + 1,
            (false, false) => 2 * nth,
        };
        h.cmd("compile");
    }
    panic!("no stop after the comparison passed");
}

/// What a host said on its stderr, `log`, from byte `at` on.
fn said_since(log: &Path, at: usize) -> String {
    String::from_utf8_lossy(&std::fs::read(log).unwrap()[at..]).into_owned()
}

/// READ-TRACK: a run stopped between a comparison that passed over a line it
/// has not read and the jump that was for goes on, one page at a time, until
/// it has read the line. The comparison that then passes is another one: with
/// the line as it was before the read, and its place in the file, still put
/// into every later state, the end of the document read the file on from that
/// line again. The files are a from-scratch run's.
#[test]
fn a_run_stopped_past_a_dormant_line_forgets_it_once_read() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("dormant-stopped");
    let log = dir.with_extension("stderr");
    let (mut h, r, ..) = stopped_past_a_dormant_line(&e, &dir, &log, &[]);
    // (each stop adds the run's pages so far to the report's)
    let number = |r: &str, name: &str| field(r, name).parse::<usize>().unwrap();
    let (from, mut counted) = (number(&r, "restart_pages"), number(&r, "rerun_pages"));
    let mut page = 0;
    for _ in 0..60 {
        if page >= 20 {
            break;
        }
        let r = h.cmd("compile-interrupt 1 1");
        assert!(r.contains("\"preempted\":true"), "not stopped: {r}");
        let all = number(&r, "rerun_pages");
        page = from + all - std::mem::replace(&mut counted, all);
    }
    assert!((20..26).contains(&page), "stopped after page {page}");
    let r = h.cmd("compile");
    let reference = dir.with_extension("ref");
    check_against(&e, &dir, &reference, &r, "the line read, then gone on");
    assert_eq!(field(&r, "dormant"), "false", "{r}");
    assert_ne!(field(&r, "converged_at"), "null", "{r}");
}

/// The same where another letter in that line sends the stopped run back to
/// before it (`Session::go_back`): the comparison that then passes, after the
/// line, is no longer the one the stopped jump was for.
#[test]
fn a_run_that_goes_back_before_a_dormant_line_forgets_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("dormant-goes-back");
    let log = dir.with_extension("stderr");
    let env = [("FLASHTEX_PROVISIONAL", "1")];
    let (mut h, _, word, line) = stopped_past_a_dormant_line(&e, &dir, &log, &env);
    let last = dormant_doc(&word, &line.replacen('Z', "Zx", 1));
    let reference = dir.with_extension("ref");
    std::fs::write(dir.join("doc.tex"), &last).unwrap();
    std::fs::write(reference.join("doc.tex"), &last).unwrap();
    let at = std::fs::metadata(&log).unwrap().len() as usize;
    let r = h.cmd("compile");
    check_against(&e, &dir, &reference, &r, "the line typed on again");
    let went_back = said_since(&log, at)
        .lines()
        .any(|l| l.contains("the stopped run goes back to") && l.contains("Ok(())"));
    assert!(went_back, "it did not go back: {r}");
    assert_eq!(field(&r, "dormant"), "false", "{r}");
    assert_ne!(field(&r, "converged_at"), "null", "{r}");
}

/// INFDESC-883: pdfTeX leaks memory, and the convergence test must not
/// fail on it. A link broken across lines leaves about 64 words of `mem`
/// allocated that nothing points at again (pdflatex's `\tracingstats=2`:
/// the words in use after each page grow by that much per such link). An
/// edit makes the restarted run allocate at other addresses than the old
/// run, so a later page's leak lands in another cell than the old run's
/// there; before the dead-cell rule (`crate::iso::garbage`) every test
/// after the next such link failed ("mem[...] differs outside what the
/// walk compared") and the compile typeset the document to its end (on
/// *Infinite Descent* ×2, 254 pages: the owner's 32-second keystroke).
/// Both ways are checked against scratch runs; with the rule the edit
/// converges a few pages after the edited one.
#[test]
fn a_link_broken_across_lines_does_not_stop_convergence() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let para = |i: usize, word: &str| {
        format!(
            "Paragraph {i} says {word} and links to \\href{{https://example.com/{i}}}{{a \
             link whose text is long enough to break across two lines of this \
             paragraph, as a cross-reference in a book often does}} before going \
             on with a few more words of ordinary text.\n\n"
        )
    };
    let doc = |word: &str| {
        let body: String = (0..200)
            .map(|i| para(i, if i == 3 { word } else { "nothing" }))
            .collect();
        format!(
            "\\documentclass{{article}}\n\\usepackage{{hyperref}}\n\
             \\begin{{document}}\n{body}\\end{{document}}\n"
        )
    };
    let mut runs = vec![];
    for (name, env) in [
        ("leak-rule", vec![]),
        ("leak-norule", vec![("FLASHTEX_NO_DEAD_CELLS", "1")]),
    ] {
        let dir = e.dir.join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, &env);
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        let mut reports = vec![];
        for (k, word) in ["alphb", "alphc", "alpha"].into_iter().enumerate() {
            let what = format!("{name} edit {k}");
            reports.push(compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc(word))],
                &what,
            ));
        }
        runs.push(reports);
    }
    let pages: usize = field(&runs[0][0], "pages").parse().unwrap();
    assert!(pages >= 12, "the document is {pages} pages");
    for r in &runs[0] {
        let rerun: usize = field(r, "rerun_pages").parse().unwrap();
        assert!(
            field(r, "converged_at") != "null",
            "the edit did not converge: {r}"
        );
        assert!(
            rerun * 2 < pages,
            "the edit re-typeset {rerun} of {pages} pages: {r}"
        );
    }
    assert!(
        runs[0].iter().any(|r| field(r, "dead_cells") != "0"),
        "no convergence needed the dead-cell rule: the document no longer tests it"
    );
    // without the rule the edits typeset to the end (the test's premise:
    // the leak is what stopped them; the revert may converge, its run
    // allocating as the settled one did)
    assert!(
        runs[1][..2]
            .iter()
            .all(|r| field(r, "converged_at") == "null"),
        "{:#?}",
        runs[1]
    );
}

// ---------------------------------------------------------------------------
// Lane TEST-GAPS: the convergence test's refusals (`incr::Obs::test`) that no
// test reached (cargo-llvm-cov, 2026-11-01). Each compile equals scratch runs
// (`compile_and_check`), and the refusal is the one named.
// ---------------------------------------------------------------------------

/// Whether any convergence test of `report` refused with a reason holding
/// every one of `parts`.
fn refused_with(report: &str, parts: &[&str]) -> bool {
    diffs_before(report, usize::MAX)
        .iter()
        .any(|(_, why)| parts.iter().all(|p| why.contains(p)))
}

/// A session on a new directory `name` holding `files`, compiled until a
/// compile changes nothing.
fn settled(e: &Env, name: &str, files: &[(&str, &str)]) -> (PathBuf, Host) {
    settled_env(e, name, files, &[])
}

/// [`settled`], the host with `env` too.
fn settled_env(
    e: &Env,
    name: &str,
    files: &[(&str, &str)],
    env: &[(&str, &str)],
) -> (PathBuf, Host) {
    let dir = e.dir.join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start_env(e, &dir, env);
    let mut last = String::new();
    for k in 0..4 {
        last = compile_and_check(e, &mut h, &dir, if k == 0 { files } else { &[] }, "settle");
        if last.contains("\"mode\":\"unchanged\"") {
            return (dir, h);
        }
    }
    panic!("{name}: no compile of 4 came back unchanged: {last}")
}

/// An external command (`\write18`) the edit adds after the restart point:
/// the new run has made one more than the old run had at each later
/// checkpoint, so none converges ("an external effect since the restart");
/// the revert, one fewer, likewise.
#[test]
fn an_external_command_the_edit_adds_blocks_convergence() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |run: bool| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for i in 0..60 {
            s.push_str(&para(i, "lorem"));
            if i == 5 && run {
                s.push_str("\\immediate\\write18{kpsewhich no-such-file.xyz}\n");
            }
        }
        s.push_str("\\end{document}\n");
        s
    };
    let (dir, mut h) = settled(&e, "gaps-effect", &[("doc.tex", &doc(false))]);
    for (run, what) in [(true, "a \\write18 added"), (false, "its removal")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(run))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert!(
            refused_with(&r, &["an external effect since the restart"]),
            "{what}: no test refused for the external command: {r}"
        );
        assert_eq!(field(&r, "converged_at"), "null", "{what}: {r}");
    }
}

/// The edit makes the run `\input` another file with the same text up to
/// its last paragraph: at a page inside it the new run's input position is
/// the old run's, in another file ("reading ..., the old run ..."). A
/// convergence there would keep the old run's pages from the first file's
/// end.
#[test]
fn an_input_of_another_file_does_not_converge_inside_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let chap = |last: &str| -> String {
        let mut s = String::new();
        for i in 0..120 {
            s.push_str(&para(i, if i == 119 { last } else { "lorem" }));
        }
        s
    };
    let doc = |which: &str| -> String {
        // (the file named on a line of its own, so that the lines the
        // runs hold while they read it are the same)
        let mut s = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\\def\\chapname{{{which}}}\n"
        );
        for i in 0..8 {
            s.push_str(&para(i, "alpha"));
        }
        s.push_str("\\input{\\chapname}\n");
        for i in 0..20 {
            s.push_str(&para(i, "omega"));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let (ca, cb) = (chap("lorem"), chap("other"));
    let (dir, mut h) = settled(
        &e,
        "gaps-input",
        &[
            ("doc.tex", &doc("chapa")),
            ("chapa.tex", &ca),
            ("chapb.tex", &cb),
        ],
    );
    for (which, what) in [("chapb", "the other file"), ("chapa", "back")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(which))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let old = if which == "chapb" { "chapa" } else { "chapb" };
        assert!(
            refused_with(
                &r,
                &["reading ", &format!("{which}.tex, the old run "), old]
            ),
            "{what}: no test refused for the other file: {r}"
        );
    }
}

/// The edit makes the run write to another file (`\openout`) the same
/// lines: at a later page the new run's output stream is at the old run's
/// position in another file ("writing ..., the old run ...").
#[test]
fn a_write_to_another_file_does_not_converge_while_it_is_open() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |out: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\newwrite\\w\n\\begin{document}\n");
        for i in 0..60 {
            if i == 3 {
                s.push_str(&format!("\\immediate\\openout\\w={out}\n"));
            }
            s.push_str(&para(i, "lorem"));
            if i >= 3 {
                s.push_str(&format!("\\immediate\\write\\w{{line {i}}}\n"));
            }
        }
        s.push_str("\\immediate\\closeout\\w\n\\end{document}\n");
        s
    };
    let (dir, mut h) = settled(&e, "gaps-output", &[("doc.tex", &doc("outa.txt"))]);
    for (out, what) in [("outb.txt", "the other file"), ("outa.txt", "back")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(out))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert!(
            refused_with(&r, &["writing ", &format!("{out}, the old run ")]),
            "{what}: no test refused for the other file: {r}"
        );
        // the file as a scratch run leaves it: every line written
        let lines = std::fs::read_to_string(dir.join(out)).unwrap();
        assert_eq!(lines.lines().count(), 57, "{what}: {out}: {lines}");
    }
}

/// L5's refusal (`Session::aux_patch`): an `.aux` pass whose re-run of the
/// `.aux` read prints something other than the old read printed (an `.aux`
/// line's `\typeout` of what the edit changed) re-reads the `.aux` from the
/// `.aux` point instead of patching the meanings in. (What TeX prints goes
/// to the log too, which is compared first: "wrote other bytes to
/// doc.log".) Every compile equals scratch runs.
#[test]
fn l5_refuses_an_aux_read_that_prints_something_else() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |word: &str| -> String {
        let mut s = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\\makeatletter\n\
             \\def\\gaptw{{{word}}}\n\
             \\immediate\\write\\@auxout{{\\string\\typeout{{AUX: the word is \\gaptw}}}}\n\
             \\makeatother\n"
        );
        for i in 0..30 {
            s.push_str(&para(i, "kappa"));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let (dir, mut h) = settled(&e, "gaps-l5", &[("doc.tex", &doc("one"))]);
    for (word, what) in [("two", "the word changed"), ("one", "and back")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        let l5 = r.split("\"l5\":").nth(1).unwrap_or("");
        assert!(
            l5.contains("re-read from the .aux point: the .aux read wrote other bytes to doc.log"),
            "{what}: {l5}"
        );
    }
}

/// `Session::finish` with no run paused is refused ("no run is paused"),
/// and the session goes on: the next compile is unchanged.
#[test]
fn finish_with_no_run_paused_is_refused() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc: String = String::from("\\documentclass{article}\n\\begin{document}\n")
        + &(0..10).map(|i| para(i, "beta")).collect::<String>()
        + "\\end{document}\n";
    let (dir, mut h) = settled(&e, "gaps-finish", &[("doc.tex", &doc)]);
    let line = h.answer("finish");
    assert!(line.contains("no run is paused"), "{line}");
    let r = compile_and_check(&e, &mut h, &dir, &[], "after the refusal");
    assert!(r.contains("\"mode\":\"unchanged\""), "{r}");
}

/// `incr::consumed_nothing_changed`: a checkpoint at which a changed file
/// is open twice (an `\openin` stream left open on it while it is
/// `\input`) is no restart point ("open twice at once: unknown"): an edit
/// late in the file restarts before the `\input`, where the same edit with
/// no `\openin` restarts near it. (READ-REVALIDATE off: with it the run may
/// restart later, once the window from before the `\openin` to the next
/// page has left nothing behind -- the third case, which equals scratch
/// runs too.)
#[test]
fn a_changed_file_open_twice_is_no_restart_point() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let chap = |word: &str| -> String {
        (0..200)
            .map(|i| para(i, if i == 160 { word } else { "lorem" }))
            .collect()
    };
    let doc = |openin: bool| -> String {
        let mut s = String::from("\\documentclass{article}\n\\newread\\rd\n\\begin{document}\n");
        for i in 0..6 {
            s.push_str(&para(i, "alpha"));
        }
        if openin {
            s.push_str("\\openin\\rd=chap.tex \\read\\rd to\\firstline\n");
        }
        // (TeX's own `\input`: LaTeX's looks the file up and takes its
        // size first, a whole read before every checkpoint in it)
        s.push_str("\\makeatletter\\@@input chap \\makeatother\n");
        if openin {
            s.push_str("\\closein\\rd\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut restarts = vec![];
    let off = [("FLASHTEX_REVALIDATE", "off")];
    for (k, (openin, env)) in [(false, &off[..]), (true, &off[..]), (true, &[][..])]
        .into_iter()
        .enumerate()
    {
        let (dir, mut h) = settled_env(
            &e,
            &format!("gaps-twice-{k}"),
            &[("doc.tex", &doc(openin)), ("chap.tex", &chap("lorem"))],
            env,
        );
        let what = format!("openin {openin}: the edit");
        let r = compile_and_check(&e, &mut h, &dir, &[("chap.tex", &chap("lorme"))], &what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        let pages: usize = field(&r, "pages").parse().unwrap();
        assert!(pages >= 8, "{what}: {pages} pages");
        restarts.push(field(&r, "restart_pages").parse::<usize>().unwrap());
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("chap.tex", &chap("lorem"))],
            "the revert",
        );
    }
    // (the `\input` starts on the first page)
    assert!(
        restarts[0] >= 5,
        "no \\openin: restart after page {}",
        restarts[0]
    );
    assert!(
        restarts[1] <= 1,
        "\\openin: restart after page {}",
        restarts[1]
    );
}

/// A file the run writes through the body (open across pages), changed by
/// another program between compiles, with an edit before its later writes:
/// no checkpoint is restored over it ("cannot restore: ... was changed by
/// another program", `checkpoint::changed_outside`), the compile runs from
/// scratch, and the file ends as a scratch run leaves it. The control, the
/// same edit and revert with the file left alone, restores and converges,
/// so the file's change is what refuses. (`Obs::test`'s own check of an
/// output changed by another program, during the run, is not reached by a
/// change between compiles: the restore refuses it first. Review of #1978.)
#[test]
fn an_output_changed_by_another_program_is_not_restored_over() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |word: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\newwrite\\w\n\\begin{document}\n");
        for i in 0..80 {
            if i == 2 {
                s.push_str("\\immediate\\openout\\w=outw.txt\n");
            }
            s.push_str(&para(i, if i == 20 { word } else { "lorem" }));
            if i >= 2 {
                s.push_str(&format!("\\immediate\\write\\w{{line {i}}}\n"));
            }
        }
        s.push_str("\\immediate\\closeout\\w\n\\end{document}\n");
        s
    };
    let (dir, mut h) = settled(&e, "gaps-foreign", &[("doc.tex", &doc("lorem"))]);
    // (the control: the same edit and revert with the file left alone
    // restore and converge)
    for (word, what) in [
        ("lorme", "control: an edit"),
        ("lorem", "control: the revert"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(r.contains("\"mode\":\"incremental\""), "{what}: {r}");
        assert!(field(&r, "converged_at") != "null", "{what}: {r}");
        assert!(
            !refused_with(&r, &["was changed by another program"]),
            "{what}: {r}"
        );
    }
    for (word, what) in [
        ("lorme", "an edit, the file changed"),
        ("lorem", "the revert"),
    ] {
        let p = dir.join("outw.txt");
        let mut d = std::fs::read(&p).unwrap();
        d.extend_from_slice(b"another program's line\n");
        std::fs::write(&p, d).unwrap();
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], what);
        assert!(
            r.contains(
                "\"mode\":\"cold\",\"cold_reason\":\"cannot restore: outw.txt was changed by another program\""
            ),
            "{what}: {r}"
        );
        let mine = std::fs::read(&p).unwrap();
        let theirs = std::fs::read(dir.with_extension("ref").join("outw.txt")).unwrap();
        assert!(
            mine == theirs,
            "{what}: outw.txt differs from a scratch run's: {r}"
        );
    }
}

/// Lane REVIEW-INCR: a persisted S₀'s key (`host::make_key_from`, S₁'s
/// too) keyed a file open at S₀ by the bytes its stream had consumed only,
/// and left out every earlier read of that file closed again. A preamble
/// that reads its own source to the end (`\openin`, `\read` to the end,
/// `\closein`) and keeps the line count: after a line added to the body
/// with no host running, a new host opened S₀ (the stream's prefix the
/// same) and typeset the old count. Either the open is refused, or it
/// equals scratch runs.
#[test]
fn a_stored_s0_keys_a_closed_read_of_a_file_open_there() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("s0-closed-read");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |extra: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newread\\src \\newcount\\nlines\n\
             \\openin\\src=\\jobname.tex\n\
             \\def\\nextline{{\\ifeof\\src\\else\\read\\src to\\x\
             \\global\\advance\\nlines 1 \\expandafter\\nextline\\fi}}\n\
             \\nextline\\closein\\src\n\
             \\edef\\srclines{{\\the\\nlines}}\n\
             \\begin{{document}}\n\
             The source has \\srclines\\ lines.\n\n{}{extra}\\end{{document}}\n",
            paras(0, 6, "alpha")
        )
    };
    let s0 = dir.with_extension("s0");
    drop(reopen_from_stored_s0(
        &e,
        &dir,
        &doc(""),
        &s0,
        "s0-closed-read: the open",
    ));
    // a line added to the body, after S₀'s position, with no host running
    std::fs::write(dir.join("doc.tex"), doc("One more line.\n\n")).unwrap();
    open_changed_s0(&e, &dir, &s0, "doc.tex", "s0-closed-read: a line added");
}

/// A new host opens the stored S₀ `s0` after a change made with no host
/// running: refused (naming `needle`), then a compile; or opened. Either
/// way equal to scratch runs.
fn open_changed_s0(e: &Env, dir: &Path, s0: &Path, needle: &str, what: &str) {
    let mut h = Host::start(e, dir);
    let reference = dir.with_extension("ref");
    copy_dir(dir, &reference);
    let line = h.answer(&format!("open {}", s0.display()));
    if line.contains("\"error\"") {
        assert!(
            line.contains(needle),
            "{what}: S0 refused for another reason: {line}"
        );
        let what = format!("{what}: after the refused open");
        compile_and_check(e, &mut h, dir, &[], &what);
    } else {
        check_against(e, dir, &reference, &line, &format!("{what}: the open"));
    }
}

/// Lane REVIEW-INCR: the same key takes a stream open at S₀ by the bytes
/// it consumed, but a reader at the end of a file whose last byte is not a
/// newline, or just after a CR, has looked one byte further
/// (`incr::read_through`): text appended there extends its last line, or
/// adds one. `\begin{document}` on the last line of a file input with the
/// primitive (no `\pdffilesize` of it keys it whole), the line without a
/// final newline or ending in a CR: after text is appended with no host
/// running, the open is refused, or equals scratch runs.
#[test]
fn a_stored_s0_keys_the_byte_its_last_line_looked_at() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // (what is appended changes the last line: "Tail texts more" from
    // scratch, "Tail text s more" from an S₀ that read it as a line of its
    // own; one paragraph, or two)
    let cases: [(&str, &str, &str); 2] = [
        ("no final newline", "\\begin{document}Tail text", "s more"),
        ("a final CR", "\\begin{document}Tail text\r", "\nmore text"),
    ];
    for (i, (what, part, more)) in cases.into_iter().enumerate() {
        let dir = e.dir.join(format!("s0-eol-{i}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pre.tex"), part).unwrap();
        let doc = format!(
            "\\documentclass{{article}}\n\\input pre \n{}\\end{{document}}\n",
            paras(0, 6, "alpha")
        );
        let s0 = dir.with_extension("s0");
        let what = format!("s0-eol, {what}");
        drop(reopen_from_stored_s0(
            &e,
            &dir,
            &doc,
            &s0,
            &format!("{what}: the open"),
        ));
        std::fs::write(dir.join("pre.tex"), format!("{part}{more}")).unwrap();
        open_changed_s0(&e, &dir, &s0, "pre.tex", &format!("{what}: appended"));
    }
}

/// CRC-32 (PNG's chunk check), bit by bit.
fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// An 8-bit RGBA PNG, `w` by `h`, its pixels from `seed`, its IDAT stored
/// (deflate without compression): images of one size are files of one
/// length. With alpha, `write_png` decodes it (it never copies it), so its
/// streams are compressed ahead (`writepng::ahead`).
fn rgba_png(w: u32, h: u32, seed: u8) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, t: &[u8; 4], d: &[u8]) {
        out.extend((d.len() as u32).to_be_bytes());
        let mut td = t.to_vec();
        td.extend_from_slice(d);
        out.extend_from_slice(&td);
        out.extend(crc32(&td).to_be_bytes());
    }
    let mut raw = vec![];
    for y in 0..h {
        raw.push(0); // filter: none
        for x in 0..w {
            let v = (x * 7 + y * 13) as u8 ^ seed;
            raw.extend([v, v.wrapping_mul(3), seed, (x * 255 / w) as u8]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let parts: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, p) in parts.iter().enumerate() {
        z.push((i + 1 == parts.len()) as u8);
        let n = p.len() as u16;
        z.extend(n.to_le_bytes());
        z.extend((!n).to_le_bytes());
        z.extend_from_slice(p);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A host that compresses (`--no-preview`), with `writepng::ahead`'s
/// report of each image stream on its stderr, in `err`.
fn compressing_host(e: &Env, dir: &Path, err: &Path) -> Host {
    let f = std::fs::File::create(err).unwrap();
    Host::start_full(
        e,
        dir,
        &["--no-preview"],
        &[("FLASHTEX_PNG_AHEAD_DEBUG", "1")],
        Stdio::from(f),
    )
}

/// `compile_and_check` for a compressing host: the scratch runs compress
/// too, without streams compressed ahead.
fn compile_and_check_compressed(
    e: &Env,
    h: &mut Host,
    dir: &Path,
    files: &[(&str, &str)],
    what: &str,
) -> String {
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let reference = dir.with_extension("ref");
    copy_dir(dir, &reference);
    let report = h.cmd("compile");
    let env = [("FLASHTEX_PNG_AHEAD", "0")];
    check_against_mode(e, dir, &reference, &report, what, &env, false);
    report
}

/// Review of #2040 (Commander): a PNG's streams compressed ahead must never
/// reach a run whose file differs from the one they were made from. The
/// image is overwritten between two keystrokes with other pixels at the
/// same length, its modification time put back: drawn at once on the first
/// page, and from a box set at the start but drawn only on the last page
/// (a restore between `\pdfximage` and the writing). Every compile equals
/// scratch runs.
#[test]
fn an_image_overwritten_between_two_keystrokes_equals_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("png-overwritten");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let img = dir.join("img.png");
    std::fs::write(&img, rgba_png(160, 120, 1)).unwrap();
    let body: String = (0..30).map(|i| para(i, "kappa")).collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{graphicx}}\n\\newsavebox\\late\n\
         \\begin{{document}}\n\\sbox\\late{{\\includegraphics[width=2cm]{{img}}}}\n\
         \\includegraphics[width=3cm]{{img}}\n\n{body}\\usebox\\late\n\\end{{document}}\n"
    );
    let err = dir.with_extension("err");
    let mut h = compressing_host(&e, &dir, &err);
    for k in 0..4 {
        let r = compile_and_check_compressed(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    // a keystroke in the middle: a restore after the box was set
    let k1 = doc.replacen(
        "Paragraph 15 with the word kappa",
        "Paragraph 15 with the word kappb",
        1,
    );
    assert_ne!(k1, doc);
    let r = compile_and_check_compressed(&e, &mut h, &dir, &[("doc.tex", &k1)], "keystroke 1");
    assert!(!r.contains("\"mode\":\"cold\""), "{r}");
    // the image overwritten in place, the same length, its time put back
    let mtime = std::fs::metadata(&img).unwrap().modified().unwrap();
    let other = rgba_png(160, 120, 77);
    assert_eq!(other.len() as u64, std::fs::metadata(&img).unwrap().len());
    {
        use std::io::{Seek, Write};
        let mut f = std::fs::File::options().write(true).open(&img).unwrap();
        f.seek(std::io::SeekFrom::Start(0)).unwrap();
        f.write_all(&other).unwrap();
        f.set_modified(mtime).unwrap();
    }
    let k2 = k1.replacen(
        "Paragraph 16 with the word kappa",
        "Paragraph 16 with the word kappc",
        1,
    );
    assert_ne!(k2, k1);
    compile_and_check_compressed(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &k2)],
        "overwritten, keystroke 2",
    );
    // and a keystroke after that, the image unchanged since
    let k3 = k2.replacen(
        "Paragraph 17 with the word kappa",
        "Paragraph 17 with the word kappd",
        1,
    );
    compile_and_check_compressed(&e, &mut h, &dir, &[("doc.tex", &k3)], "keystroke 3");
    drop(h);
    let log = std::fs::read_to_string(&err).unwrap();
    assert!(
        log.contains("img.png ahead"),
        "no stream was compressed ahead: the test no longer tests it\n{log}"
    );
}

/// Review of #2040 (Commander): the settings are part of a result's key.
/// One file, `\pdfximage`d at three levels (one changed again before its
/// page is shipped, so it is written at another level than it was read
/// at); then an edit before the first `\pdfximage` changes the level it
/// is read and written at, and is reverted. Every compile equals scratch
/// runs.
#[test]
fn an_edit_before_pdfximage_that_changes_the_compress_level_equals_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("png-level");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("img.png"), rgba_png(160, 120, 5)).unwrap();
    let before: String = (0..8).map(|i| para(i, "sigma")).collect();
    let after: String = (8..16).map(|i| para(i, "sigma")).collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{graphicx}}\n\\begin{{document}}\n\
         {before}\\pdfcompresslevel=9\n\n\\includegraphics[width=3cm]{{img}}\n\\newpage\n\
         \\pdfcompresslevel=2\n\\includegraphics[width=3cm]{{img}}\n\\newpage\n\
         \\includegraphics[width=2cm]{{img}}\\pdfcompresslevel=6\n\\newpage\n\
         {after}\\end{{document}}\n"
    );
    let err = dir.with_extension("err");
    let mut h = compressing_host(&e, &dir, &err);
    for k in 0..4 {
        let r = compile_and_check_compressed(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let edited = doc.replacen("\\pdfcompresslevel=9", "\\pdfcompresslevel=1", 1);
    assert_ne!(edited, doc);
    let r = compile_and_check_compressed(&e, &mut h, &dir, &[("doc.tex", &edited)], "level 9 to 1");
    assert!(!r.contains("\"mode\":\"cold\""), "{r}");
    compile_and_check_compressed(&e, &mut h, &dir, &[("doc.tex", &doc)], "the revert");
    let late = doc.replacen(
        "Paragraph 12 with the word sigma",
        "Paragraph 12 with the word sigmb",
        1,
    );
    compile_and_check_compressed(&e, &mut h, &dir, &[("doc.tex", &late)], "a keystroke after");
    drop(h);
    let log = std::fs::read_to_string(&err).unwrap();
    assert!(
        log.contains("img.png ahead"),
        "no stream was compressed ahead: the test no longer tests it\n{log}"
    );
}

/// Lane REVIEW-INCR: `\pdfobj file` (pdftex.web's "Write out a PDF object":
/// `tex_b_openin`, then every byte to the end) reads the whole file, as
/// `\pdfmdfivesum file` does. A document that embeds its own source while
/// its stream is open at the page checkpoints before a late edit: a restart
/// at one of them kept the object written with the old source. Every
/// compile equals scratch runs.
#[test]
fn a_file_embedded_by_pdfobj_is_read_whole() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("pdfobj-file");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |word: &str| -> String {
        let mut s = String::from(
            "\\documentclass{article}\n\\begin{document}\n\
             \\immediate\\pdfobj stream file {\\jobname.tex}\n",
        );
        for i in 0..40 {
            s.push_str(&para(i, if i == 34 { word } else { "lorem" }));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("alpha"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("alphb"))],
        "a letter late in the embedded file",
    );
    assert!(r.contains("\"mode\":\"incremental\""), "{r}");
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc("alpha"))],
        "the revert",
    );
}

/// One edit whose changed bytes run from a comment on page 1 to a word on
/// page 8, of the same length: the pages between are equal, but the old
/// run read the old bytes after them. The run converges only after the
/// last changed byte (DESIGN.md §5.3, `Edit::old_end`), so the word is the
/// new one.
#[test]
fn an_edit_from_one_page_to_another_converges_after_its_end() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("conv-edit-end");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = lines_doc("", 120, &[(3, "% note A")]);
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc);
    let edited = doc.replacen("% note A", "% note B", 1).replacen(
        "Paragraph 100 with the word lorem",
        "Paragraph 100 with the word lorex",
        1,
    );
    assert_eq!(edited.len(), doc.len());
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &edited)],
        "an edit from page 1 to page 8",
    );
    assert!(r.contains("\"mode\":\"incremental\""), "{r}");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "the revert");
}

/// The first page checkpoint after a lookup whose answer changed, with
/// that lookup the last one before it, has consumed the lookup and is no
/// restart point: `extra-probe.tex` appears, and nothing else changes. The
/// run restarts before the `\openin` (one lookup; LaTeX's `\IfFileExists`
/// makes more), and its page says FOUND.
#[test]
fn a_checkpoint_just_after_a_changed_lookup_is_no_restart_point() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("rs-after-lookup");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut doc = String::from("\\documentclass{article}\n\\begin{document}\n");
    for i in 0..120 {
        doc.push_str(&para(i, "lorem"));
        if i == 40 {
            doc.push_str(
                "\\openin5=extra-probe.tex \\ifeof5 MISSING\\else FOUND\\closein5\\fi\n\n",
            );
        }
    }
    doc.push_str("\\end{document}\n");
    let mut h = Host::start(&e, &dir);
    settle(&e, &mut h, &dir, &doc);
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("extra-probe.tex", "The extra file.\n")],
        "a file a page looks for appears",
    );
    std::fs::remove_file(dir.join("extra-probe.tex")).unwrap();
    compile_and_check(&e, &mut h, &dir, &[], "and goes again");
}

/// A file `\input` twice, text appended to it: the first reading, closed
/// at the file's old end, read that end, so a checkpoint in the second
/// reading is no restart point (review of #1551). The run restarts before
/// the first reading, and both have the new text.
#[test]
fn an_earlier_reading_closed_at_the_old_end_saw_the_appended_text() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("rs-closed-at-end");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = "\\documentclass{article}\n\\begin{document}\n\\input{chap}\n\n\
               \\input{chap}\n\n\\end{document}\n";
    let chap: String = (0..60).map(|i| para(i, "lorem")).collect();
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", doc), ("chap.tex", &chap)],
            "settle",
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("chap.tex", &format!("{chap}Paragraph appended.\n"))],
        "text appended to a file read twice",
    );
}

/// `\IfFileExists` on page one asks a file's length: another text of that
/// length is no change there, and the run goes on at once from the page that
/// reads it. After a text of another length, or where page one read the
/// file, page one is run again first. Each compile equals scratch runs.
#[test]
fn a_file_asked_for_its_length_is_not_consumed() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let ask = "\\IfFileExists{chap.tex}{Found.}{Missing.}";
    for (first, new, near) in [
        (ask, "The CHAPTER.\n", true),
        (ask, "The chapter, longer.\n", false),
        ("\\input{chap}", "The CHAPTER.\n", false),
    ] {
        let dir = e.dir.join("rs-asked-length");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut doc = format!("\\documentclass{{article}}\n\\begin{{document}}\n{first}\n");
        for p in 2..6 {
            doc.push_str(&format!("\\newpage\nPage {p}.\n"));
        }
        doc.push_str("\\newpage\n\\input{chap}\n\\end{document}\n");
        let mut h = Host::start(&e, &dir);
        for k in 0..4 {
            let files = [("doc.tex", doc.as_str()), ("chap.tex", "The chapter.\n")];
            let r = compile_and_check(&e, &mut h, &dir, &files, "settle");
            if r.contains("\"mode\":\"unchanged\"") || k == 3 {
                break;
            }
        }
        let r = compile_and_check(&e, &mut h, &dir, &[("chap.tex", new)], first);
        let kept: usize = field(&r, "restart_pages").parse().unwrap();
        let at_once = kept >= 4 && field(&r, "revalidated") == "null";
        assert_eq!(at_once, near, "{first}, then {new:?}: {r}");
    }
}

/// An image, embedded on page one and asked for its length before and
/// after, changes and keeps its length: it is embedded again.
#[test]
fn an_image_that_keeps_its_length_is_embedded_again() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("rs-image-length");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ask = "\\IfFileExists{fig.pdf}{Found.}{Missing.}";
    let mut doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{graphicx}}\n\\begin{{document}}\n\
         {ask}\n\\includegraphics{{fig.pdf}}\n{ask}\n"
    );
    for p in 2..6 {
        doc.push_str(&format!("\\newpage\nPage {p}.\n"));
    }
    doc.push_str(&format!("{ask}\n\\end{{document}}\n"));
    let fig = |grey: &str| {
        let draw = format!("{grey} g 0 0 50 50 re f");
        let mut pdf = String::from("%PDF-1.4\n");
        let mut at = vec![];
        for (i, o) in [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 50 50]/Contents 4 0 R/Resources<<>>>>".into(),
            format!("<</Length {}>>\nstream\n{draw}\nendstream", draw.len()),
        ]
        .iter()
        .enumerate()
        {
            at.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str("xref\n0 5\n0000000000 65535 f \n");
        for a in at {
            pdf.push_str(&format!("{a:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n"
        ));
        pdf
    };
    let mut h = Host::start(&e, &dir);
    for grey in ["0.2", "0.2", "0.2", "0.8", "0.5"] {
        let files = [("doc.tex", doc.as_str()), ("fig.pdf", &fig(grey))];
        let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (*a, b.as_ref())).collect();
        compile_and_check(&e, &mut h, &dir, &files, grey);
    }
}

/// Lane REVIEW-INCR: a file the edit makes the run write, which the old run
/// looked for later and did not find. A failed lookup leaves no read of a
/// file in the journal, so the convergence test's barrier for a file the
/// runs write (DESIGN.md §5.3) never saw it, and the lookups were checked
/// only at the compile's start, before the new run wrote the file: a
/// convergence before the lookup kept the old run's "missing" answer. (The
/// file is named like a font loaded before it, `cmr12`: web2c's `end_name`
/// then reuses that string, and the write leaves the pool as it was; a new
/// name stays in the pool, and the states never meet again.) One pass, and
/// every compile equals scratch runs.
#[test]
fn a_file_the_edit_writes_that_the_old_run_did_not_find_later() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("written-not-found");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // (a font loaded just after the write in both versions: the last file
    // name packed, `name_of_file`, is the same again in both runs)
    let doc = |write: bool| -> String {
        let mut s = String::from("\\documentclass{article}\n\\newwrite\\w\n\\begin{document}\n");
        for i in 0..120 {
            if i == 4 {
                s.push_str("\\font\\probefont=cmr12 at 13pt\\relax\n");
                if write {
                    s.push_str(
                        "\\immediate\\openout\\w=cmr12.tex \\immediate\\write\\w{Data from the \
                         write.}\\immediate\\closeout\\w\n",
                    );
                }
                s.push_str("\\font\\probefontb=cmr10 at 15pt\\relax\n");
            }
            if i == 100 {
                s.push_str("\\IfFileExists{cmr12.tex}{\\input{cmr12.tex}}{Missing data.}\n\n");
            }
            s.push_str(&para(i, "lorem"));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(false))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    let r = compile_and_check(
        &e,
        &mut h,
        &dir,
        &[("doc.tex", &doc(true))],
        "a write added before a lookup that found nothing",
    );
    // (without the rule the first pass converged at page 2 with the old
    // run's "Missing data." on page 5, streamed it, and a second pass, its
    // lookups made again (`dirty`), put the page right)
    assert_eq!(field(&r, "passes"), "1", "{r}");
    compile_and_check(&e, &mut h, &dir, &[], "settle again");
}

/// (lane AUDIT-SPANS, #2219) A font number names a font only in its
/// timeline: an edit's restore takes the fonts loaded after the checkpoint
/// away, and the re-run may load another font at the same number. BOX-MEMO
/// keys a call's fonts by number (`cur_font` in K2) and their arrays by the
/// font version, which named only the changes made to loaded fonts
/// (`\hyphenchar` & co.), not which font was loaded: NFSS's
/// `\hyphenchar\font=45` on cmsl10 and on cmss10 at the same number reached
/// the same version. Here a registered `\measure` of a word in `\slshape`
/// (cmsl10, first used there) is recorded and replayed in edits' windows;
/// the family then becomes `\sffamily` (cmss10, loaded at cmsl10's number),
/// every other key equal, and the width typeset after it must be cmss10's,
/// not the slanted word's replayed. (The `\relax` before the call: BOX-MEMO
/// offers only a call that `big_switch`'s `get_x_token` expands, not one
/// after a letter, which the main loop's lookahead expands.)
#[test]
fn a_call_measuring_a_font_loaded_at_another_fonts_number() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("font-identity-measure");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let before: String = (0..12).map(|i| para(i, "alpha")).collect();
    let after: String = (12..30).map(|i| para(i, "beta")).collect();
    let doc = |shape: &str, word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\hbox{{#1}}\\global\\dimen1=\\wd0 \\endgroup}}\n\
             \\begin{{document}}\n{before}Some {word} text.\n\n\
             {{{shape} A\\relax\\measure{{Hello}}\\the\\dimen1\\par}}\n\n{after}\\end{{document}}\n"
        )
    };
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "on"),
            ("FLASHTEX_BOXMEMO_NAMES", "measure"),
        ],
    );
    let slanted = doc("\\slshape", "plain");
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &slanted)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    // edits before the call: their windows record it, then replay it
    for word in ["plainx", "plain", "plainx", "plain"] {
        let text = doc("\\slshape", word);
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], word);
    }
    // the family changed: cmss10 at cmsl10's number
    let sans = doc("\\sffamily", "plain");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &sans)], "sans");
}

/// (lane S-2272, AUDIT-VF's note 2 on #2272) A font's `\hyphenchar` and
/// `\skewchar` come from `\defaulthyphenchar` and `\defaultskewchar` when it
/// is loaded (`read_font_info`), so the same file at the same size loaded at
/// the same number under another default is another font, though its name,
/// sizes and metrics are equal. A registered `\measure` that reads both is
/// recorded and replayed in edits' windows while the font is loaded under
/// one default; the edit then changes the defaults at the load, and the
/// numbers typeset after the call must be the new font's. Run with BOX-MEMO
/// off, on and verify.
#[test]
fn a_call_reading_the_hyphenchar_a_font_took_from_the_default_at_its_load() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let before: String = (0..12).map(|i| para(i, "alpha")).collect();
    let after: String = (12..30).map(|i| para(i, "beta")).collect();
    let doc = |hc: &str, word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\hbox{{#1}}\\global\\count1=\\hyphenchar\\font \\global\\count2=\\skewchar\\font \\endgroup}}\n\
             \\begin{{document}}\n{before}Some {word} text.\n\n\
             {{\\defaulthyphenchar={hc} \\defaultskewchar={hc} \\global\\font\\x=cmr10 at 11.5pt}}\n\
             {{\\x A\\relax\\measure{{Hello}}[\\the\\count1/\\the\\count2]\\par}}\n\n{after}\\end{{document}}\n"
        )
    };
    for mode in ["off", "on", "verify"] {
        let dir = e.dir.join(format!("font-default-hyphenchar-{mode}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(
            &e,
            &dir,
            &[
                ("FLASHTEX_BOXMEMO", mode),
                ("FLASHTEX_BOXMEMO_NAMES", "measure"),
                ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
            ],
        );
        let first = doc("45", "plain");
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        // edits before the call: their windows record it, then replay it
        for word in ["plainx", "plain", "plainx", "plain"] {
            let text = doc("45", word);
            let what = format!("{mode} {word}");
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], &what);
        }
        // the defaults changed: cmr10 at 11.5pt at the same number, with
        // another \hyphenchar and \skewchar
        let other = doc("-1", "plain");
        let what = format!("{mode} default -1");
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &other)], &what);
    }
}

/// (x-review on #2272) pdfTeX's font expansion makes a font (`cmr10+10`,
/// `auto_expand_font`) the first time a line needs it, and finds it again
/// through its parent's `pdf_font_elink`, not through `eqtb`. The first font
/// made at a number leaves the fonts' version alone, so the states before
/// and after it share a version. Here an edit's paragraph makes `cmr10+10`
/// and a registered `\measure` of the same text, after it, is recorded
/// finding it; the next edit sets the paragraph without expansion, the
/// restore takes the font away, and the call, every key equal, must make it
/// again: the font loaded after the call (`cmr12`, its `/F` resource named
/// by its number) is the one after it, as in a scratch run.
#[test]
fn a_call_that_finds_an_expanded_font_an_edit_took_away() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |adjust: &str, word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\font\\fx=cmr10 \\pdffontexpand\\fx 30 30 10 autoexpand\n\
             \\efcode\\fx`a=1000 \\efcode\\fx`e=1000 \\efcode\\fx`n=1000 \\efcode\\fx`o=1000 \\efcode\\fx`s=1000 \\efcode\\fx`t=1000\n\
             \\newcommand\\txt{{one tone seen anon season onset toast eats nests stone notes tease sonnet assent ones}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\vbox{{\\hsize=70pt \\fx\\pdfadjustspacing=2 \\tolerance=1000 \\hbadness=10000 \\hfuzz=16383pt #1\\par}}\\global\\dimen1=\\ht0 \\endgroup}}\n\
             \\begin{{document}}\n\
             Some {word} text.\n\n\
             {{\\fx\\hsize=70pt \\pdfadjustspacing={adjust} \\tolerance=1000 \\hbadness=10000 \\hfuzz=16383pt \\txt\\par}}\n\
             \\relax\\measure{{\\txt}}\\the\\dimen1\n\n\
             {{\\font\\g=cmr12 \\g x\\par}}\n\
             \\end{{document}}\n"
        )
    };
    for mode in ["off", "on"] {
        let dir = e.dir.join(format!("expanded-font-taken-away-{mode}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(
            &e,
            &dir,
            &[
                ("FLASHTEX_BOXMEMO", mode),
                ("FLASHTEX_BOXMEMO_NAMES", "measure"),
            ],
        );
        let first = doc("0", "plain");
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        // the paragraph makes `cmr10+10` and the call finds it; then it
        // makes none, and the call must
        for (adjust, word) in [
            ("2", "plainx"),
            ("0", "plain"),
            ("2", "plainx"),
            ("0", "plain"),
        ] {
            let text = doc(adjust, word);
            let what = format!("{mode} adjust {adjust}");
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], &what);
        }
    }
}

/// A TFM file with two characters, `A` and `V`, both 0.5 wide, and one
/// kern of `kern` (a `fix_word`, in design-size units times 2^20) between
/// `A` and `V`; check sum 0x12345678, design size 10pt, seven parameters.
/// Two such files differ only in the kern's word.
fn kern_tfm(kern: i32) -> Vec<u8> {
    let (bc, ec) = (b'A' as u16, b'V' as u16);
    let (lh, nw, nh, nd, ni, nl, nk, ne, np) =
        (2u16, 2u16, 2u16, 1u16, 1u16, 1u16, 1u16, 0u16, 7u16);
    let lf = 6 + lh + (ec - bc + 1) + nw + nh + nd + ni + nl + nk + ne + np;
    let mut t: Vec<u8> = vec![];
    for v in [lf, lh, bc, ec, nw, nh, nd, ni, nl, nk, ne, np] {
        t.extend(v.to_be_bytes());
    }
    let word = |t: &mut Vec<u8>, v: i32| t.extend(v.to_be_bytes());
    word(&mut t, 0x1234_5678); // the check sum
    word(&mut t, 10 << 20); // the design size
    for c in bc..=ec {
        // width 1, height 1, depth 0, italic 0; `A` has a ligature/kern
        // program at instruction 0
        match c as u8 {
            b'A' => t.extend([1, 1 << 4, 1, 0]),
            b'V' => t.extend([1, 1 << 4, 0, 0]),
            _ => t.extend([0, 0, 0, 0]),
        }
    }
    for v in [0, 1 << 19] {
        word(&mut t, v); // widths
    }
    for v in [0, 7 << 17] {
        word(&mut t, v); // heights
    }
    word(&mut t, 0); // depths
    word(&mut t, 0); // italic corrections
    t.extend([128, b'V', 128, 0]); // stop; before `V`: kern 0
    word(&mut t, kern);
    for v in [0, 1 << 18, 1 << 17, 1 << 16, 7 << 16, 1 << 20, 1 << 16] {
        word(&mut t, v); // slant, space, stretch, shrink, x-height, quad, extra space
    }
    assert_eq!(t.len(), 4 * lf as usize);
    t
}

/// (lane F-FONTKEY, REVIEW-D's and AUDIT-VF's notes on #2272) What a font
/// is includes its ligature and kerning program and its kerns, and neither
/// its name nor its check sum pins them: a check sum is a word of the file,
/// and two files in two directories may share name, sizes, check sum and
/// every character's metrics. A `\pdfcopyfont` copy has the name of the
/// font copied and pdfTeX's fixed area, so a copy of `d1/fk` and a copy of
/// `d2/fk` made at the same number differed in nothing the font's hash
/// took, though `AV` is kerned by -1pt in one and by -3pt in the other. A
/// registered `\measure` of `AV` in the copy is recorded and replayed in
/// edits' windows; the copy then becomes one of the other font, every other
/// key equal, and the width typeset after it must be the new one. Run with
/// BOX-MEMO off, on and verify.
#[test]
fn a_call_kerning_in_a_copy_of_a_font_that_differs_only_in_its_kerns() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let before: String = (0..12).map(|i| para(i, "alpha")).collect();
    let after: String = (12..30).map(|i| para(i, "beta")).collect();
    let doc = |which: &str, word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\hbox{{#1}}\\global\\dimen1=\\wd0 \\endgroup}}\n\
             \\font\\fka=d1/fk at 10pt \\font\\fkb=d2/fk at 10pt\n\
             \\begin{{document}}\n{before}Some {word} text.\n\n\
             {{\\pdfcopyfont\\fkc=\\fk{which} \\fkc\\measure{{AV}}}}\\typeout{{AV=\\the\\dimen1}}\\the\\dimen1\\par\n\n\
             {after}\\end{{document}}\n"
        )
    };
    for mode in ["off", "on", "verify"] {
        let dir = e.dir.join(format!("font-copy-kerns-{mode}"));
        let _ = std::fs::remove_dir_all(&dir);
        for (d, kern) in [("d1", -(1 << 20) / 10), ("d2", -3 * (1 << 20) / 10)] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            std::fs::write(dir.join(d).join("fk.tfm"), kern_tfm(kern)).unwrap();
        }
        let mut h = Host::start_env(
            &e,
            &dir,
            &[
                ("FLASHTEX_BOXMEMO", mode),
                ("FLASHTEX_BOXMEMO_NAMES", "measure"),
                ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
            ],
        );
        let first = doc("a", "plain");
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        // both files were found, and the width is logged
        let width = |dir: &Path| -> String {
            let log =
                String::from_utf8_lossy(&std::fs::read(dir.join("doc.log")).unwrap()).into_owned();
            assert!(!log.contains("\n! "), "{mode}: {log}");
            let at = log.find("AV=").unwrap_or_else(|| panic!("{mode}: {log}"));
            log[at..].lines().next().unwrap().to_string()
        };
        let one = width(&dir);
        // edits before the call: their windows record it, then replay it
        for word in ["plainx", "plain", "plainx", "plain"] {
            let text = doc("a", word);
            let what = format!("{mode} {word}");
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], &what);
        }
        // the copy is now one of the other font, made at the same number
        let other = doc("b", "plain");
        let what = format!("{mode} a copy of the other font");
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &other)], &what);
        // (the two fonts do kern `AV` differently: the test tests something)
        assert_ne!(one, width(&dir), "{mode}");
    }
}

/// A page shipped before S₀ (text before `\documentclass`, a `\shipout`
/// in the preamble) is one of the document's pages. S₀ was recorded with
/// no page before it, so a compile that restarted at S₀ (an edit of the
/// body's first line, a pass after an `.aux` change) dropped that page
/// from the pages the host serves: the edit fuzz's guard (#2655, lane
/// fuzz-2) saw 8 pages against a scratch compile's 9 when a typed `e`
/// landed before `\documentclass{book}`. The PDF was right; the page list
/// (the report's `pages`, the display lists) was one short.
#[test]
fn a_page_shipped_in_the_preamble_stays_after_a_restart_at_s0() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("preamble-page");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pre = "\\documentclass{article}\n\\shipout\\hbox{A page of the preamble}\n";
    let doc = |first: &str| {
        format!("{pre}\\begin{{document}}\n{first}\n\n")
            + &(0..30).map(|i| para(i, "alpha")).collect::<String>()
            + "\\end{document}\n"
    };
    // (the pages the PDF says it has, and the pages the report serves)
    let pdf_pages = |dir: &Path| -> usize {
        let log = std::fs::read_to_string(dir.join("doc.log")).unwrap();
        let at = log.rfind(" pages, ").expect("no page count in doc.log");
        let n = log[..at].rsplit('(').next().unwrap();
        n.trim().parse().unwrap()
    };
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("First."))], "settle");
        assert_eq!(
            field(&r, "pages"),
            pdf_pages(&dir).to_string(),
            "settle: {r}"
        );
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    for (k, first) in ["Firsts.", "First.", "Firsts."].iter().enumerate() {
        let what = format!("edit {k}");
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(first))], &what);
        assert_eq!(field(&r, "mode"), "\"incremental\"", "{what}: {r}");
        assert_eq!(
            field(&r, "pages"),
            pdf_pages(&dir).to_string(),
            "{what}: {r}"
        );
    }
}

/// AUDIT-PAGES: where an edit's compile restarted and converged (shown with
/// `--nocapture`).
fn page_trace(what: &str, r: &str) {
    eprintln!(
        "{what}: mode {} restart_pages {} converged_at {} rerun_from {} pages {}",
        field(r, "mode"),
        field(r, "restart_pages"),
        field(r, "converged_at"),
        field(r, "rerun_from"),
        field(r, "pages")
    );
}

/// AUDIT-PAGES: the page builder's state at the restart points between pages
/// (DESIGN.md §5.2, after `build_page`) and at convergence (§5.3): held
/// floats, footnotes split across pages (with `\skip`, `\dimen` and `\count`
/// of the class changed mid-document), marks and e-TeX mark classes read by
/// the header, `\lastpenalty`, `\pagetotal` and the rest read in vertical
/// mode right after `build_page`, and `\afterpage`. The edits lengthen a
/// paragraph early, mid and late, reflow two pages that converge later, and
/// remove a float and a split footnote; each is reverted.
#[test]
fn page_builder_state_at_restart_points_equals_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("pages");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fig = |pos: &str, h: &str, k: usize| {
        format!(
            "\\begin{{figure}}[{pos}]\\centering\\rule{{4cm}}{{{h}}}\
             \\caption{{Figure {k}}}\\label{{fig{k}}}\\end{{figure}}\n"
        )
    };
    let long_fn = format!(
        "A long footnote {}and ends.",
        "that goes on and on with words ".repeat(30)
    );
    let readout =
        "\\par\\penalty 7 \\edef\\x{P\\the\\lastpenalty/K\\the\\lastkern/S\\the\\lastskip/\
                   N\\the\\lastnodetype/T\\the\\pagetotal/G\\the\\pagegoal/D\\the\\pagedepth/\
                   I\\the\\insertpenalties}\\noindent\\x\\par\\kern 3pt\\penalty 9 \
                   \\noindent\\the\\lastkern/\\the\\lastpenalty\\par\n";
    let mut at: std::collections::BTreeMap<usize, String> = Default::default();
    for (i, s) in [
        (3, fig("t", "3cm", 1)),
        (9, fig("b", "2cm", 2)),
        (15, fig("h", "2cm", 3)),
        (16, fig("p", "12cm", 4)),
        (22, fig("tbp", "0.5\\textheight", 5)),
        (23, fig("t", "6cm", 6)),
        (31, fig("!h", "3cm", 8)),
        (8, format!("Text\\footnote{{{long_fn}}} here.")),
        (19, format!("Again\\footnote{{{long_fn}}}.")),
        (
            25,
            "\\setlength{\\skip\\footins}{20pt plus 4pt}\\setlength{\\dimen\\footins}{4cm}".into(),
        ),
        (28, format!("x\\footnote{{{long_fn}}}\\footnote{{second}}")),
        (36, "\\count\\footins=800 z\\footnote{scaled}".into()),
        (
            12,
            "\\afterpage{\\noindent AFTERPAGE \\thepage\\par}".into(),
        ),
    ] {
        at.entry(i).or_default().push_str(&s);
    }
    for i in (0..48).step_by(7) {
        at.entry(i)
            .or_default()
            .push_str(&format!("\\section{{Sec {i}}}\\markright{{R{i}}}"));
    }
    for i in (0..48).step_by(2) {
        at.entry(i)
            .or_default()
            .push_str(&format!("\\marks1{{a{i}}}"));
    }
    for i in (1..48).step_by(4) {
        at.entry(i).or_default().push_str(readout);
    }
    let body: String = (0..48)
        .map(|i| {
            format!(
                "{}{}",
                at.get(&i).map_or("", |s| s.as_str()),
                para(i, "beta")
            )
        })
        .collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{afterpage}}\\usepackage{{fancyhdr}}\\pagestyle{{fancy}}\n\
         \\fancyhead[L]{{\\leftmark}}\\fancyhead[C]{{\\topmarks1/\\firstmarks1/\\botmarks1}}\
         \\fancyhead[R]{{\\rightmark}}\n\
         \\begin{{document}}\n{body}See p.~\\pageref{{fig5}}.\n\\end{{document}}\n"
    );
    let longer = |t: &str, i: usize| {
        t.replacen(
            &format!("Paragraph {i} with"),
            &format!(
                "Paragraph {i}, now edited and longer than before so that it takes a line or two more, with"
            ),
            1,
        )
    };
    let drop = |t: &str, i: usize| {
        let a = t.find(&format!("Paragraph {i} with")).unwrap();
        let b = a + t[a..].find("\n\n").unwrap() + 2;
        format!("{}{}", &t[..a], &t[b..])
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
    }
    let edits = [
        ("early", longer(&doc, 5)),
        ("mid", longer(&doc, 21)),
        ("a reflow that converges later", drop(&longer(&doc, 8), 13)),
        ("late", longer(&doc, 40)),
        ("two paragraphs", longer(&longer(&doc, 15), 16)),
        ("a float removed", doc.replacen(&fig("p", "12cm", 4), "", 1)),
        (
            "a float removed early",
            doc.replacen(&fig("t", "3cm", 1), "", 1),
        ),
        (
            "a split footnote removed",
            doc.replacen(&format!("Again\\footnote{{{long_fn}}}."), "Again.", 1),
        ),
    ];
    for (what, text) in &edits {
        assert_ne!(text, &doc, "{what}");
        page_trace(
            what,
            &compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what),
        );
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc)],
            &format!("{what}: revert"),
        );
    }
}

/// AUDIT-PAGES: the page builder's primitives across restart points and
/// convergence: a box `\vsplit` piece by piece over many pages (split marks,
/// `\splitdiscards`), `\pagediscards`, `\outputpenalty`, `\insertpenalties`
/// and `\deadcycles` read by the header inside the output routine,
/// `\holdinginserts` switched on and off, `\pagegoal` set and a forced break
/// by `\vadjust`, a longtable across pages, and hyperref's per-page links.
#[test]
fn page_builder_primitives_at_restart_points_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("pages2");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src: String = (0..80)
        .map(|k| format!("\\marks2{{s{k}}}\\mark{{sm{k}}}\\hbox{{source line {k}}}\\penalty0\\vskip 2pt plus 1pt\n"))
        .collect();
    let take = "\\par\\setbox\\piece=\\vsplit\\src to 1in \\noindent[SF\\splitfirstmark/SB\\splitbotmark/\
                \\splitfirstmarks2/\\splitbotmarks2/\\the\\ht\\piece/\\the\\ht\\src]\\par\
                \\setbox\\sdisc=\\vbox{\\splitdiscards}\\noindent[D\\the\\ht\\sdisc]\\par\\box\\piece\
                \\setbox\\pdisc=\\vbox{\\pagediscards}\\noindent[PD\\the\\ht\\pdisc/\\the\\dp\\pdisc]\\par\n";
    let mut at: std::collections::BTreeMap<usize, String> = Default::default();
    for i in (2..48).step_by(4) {
        at.entry(i).or_default().push_str(take);
    }
    for i in (0..48).step_by(3) {
        at.entry(i)
            .or_default()
            .push_str("\\vskip 7pt plus 2pt\\penalty 30\\kern 3pt\\vskip 2pt\n");
    }
    for (i, s) in [
        (
            5,
            format!(
                "See \\pageref{{s30}}\\footnote{{note {}}}.",
                "words ".repeat(80)
            ),
        ),
        (11, "\\pagegoal=300pt ".to_string()),
        (
            14,
            "\\noindent[\\the\\insertpenalties]\\vadjust{\\penalty-10000}".to_string(),
        ),
        (
            18,
            "\\begin{longtable}{ll}A&B\\\\\\endhead ".to_string()
                + &(0..60)
                    .map(|k| format!("r{k}&v{k}\\\\"))
                    .collect::<String>()
                + "\\end{longtable}\n",
        ),
        (
            24,
            "\\global\\holdinginserts=1 x\\footnote{held}".to_string(),
        ),
        (27, "\\global\\holdinginserts=0 ".to_string()),
        (
            30,
            "\\section{Thirty}\\label{s30}\\href{http://a.b}{link}".to_string(),
        ),
        (33, "\\penalty-10001 ".to_string()),
    ] {
        at.entry(i).or_default().push_str(&s);
    }
    let body: String = (0..48)
        .map(|i| {
            format!(
                "{}{}",
                at.get(&i).map_or("", |s| s.as_str()),
                para(i, "beta")
            )
        })
        .collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{longtable}}\\usepackage{{fancyhdr}}\\pagestyle{{fancy}}\n\
         \\fancyhead[L]{{OP\\the\\outputpenalty/IP\\the\\insertpenalties/DC\\the\\deadcycles}}\
         \\fancyhead[R]{{\\topmarks2/\\botmarks2}}\\usepackage{{hyperref}}\n\
         \\savingvdiscards=1 \\splitmaxdepth=1pt \\splittopskip=5pt\n\
         \\newbox\\src\\newbox\\piece\\newbox\\sdisc\\newbox\\pdisc\n\\setbox\\src=\\vbox{{{src}}}\n\\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let longer = |t: &str, i: usize| {
        t.replacen(
            &format!("Paragraph {i} with"),
            &format!(
                "Paragraph {i}, now edited and longer than before so that it takes a line or two more, with"
            ),
            1,
        )
    };
    let drop = |t: &str, i: usize| {
        let a = t.find(&format!("Paragraph {i} with")).unwrap();
        let b = a + t[a..].find("\n\n").unwrap() + 2;
        format!("{}{}", &t[..a], &t[b..])
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
    }
    let edits = [
        ("early", longer(&doc, 3)),
        ("mid", longer(&doc, 20)),
        ("a reflow that converges later", drop(&longer(&doc, 9), 13)),
        ("late", longer(&doc, 40)),
        ("in the held pages", longer(&doc, 25)),
        ("a split taken out", doc.replacen(take, "", 3)),
    ];
    for (what, text) in &edits {
        assert_ne!(text, &doc, "{what}");
        page_trace(
            what,
            &compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what),
        );
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc)],
            &format!("{what}: revert"),
        );
    }
}

/// AUDIT-PAGES: output routines of their own (installed after
/// `\begin{document}`, the run ended by the primitive `\end`) that carry
/// state into the next page: `\holdinginserts` double output, an output that
/// puts half the page back and changes `\vsize` (so `\deadcycles` and the
/// next page's goal depend on it), and one that emits an insertion and a
/// mark for the next page. Each with split insertions of a class whose
/// `\skip`, `\dimen` and `\count` change mid-document and `\floatingpenalty`.
#[test]
fn output_routines_carrying_state_across_restart_points_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let info = "\\def\\info{\\hbox{OP\\the\\outputpenalty\\ IP\\the\\insertpenalties\\ DC\\the\\deadcycles\\ \
                T:\\topmark/F:\\firstmark/B:\\botmark\\ M1:\\topmarks1/\\firstmarks1/\\botmarks1}}";
    let outputs = [
        (
            "hold",
            "\\global\\holdinginserts=1 \\output={\\ifnum\\holdinginserts>0 \\global\\holdinginserts=0 \
             \\unvbox255 \\penalty\\outputpenalty\\else\\global\\holdinginserts=1 \\shipout\\vbox{\\info\\box255\
             \\ifvoid\\notes\\else\\vskip\\skip\\notes\\box\\notes\\fi}\\fi}",
        ),
        (
            "putback",
            "\\maxdeadcycles=100 \\newcount\\oc \\output={\\global\\advance\\oc1 \\ifodd\\oc \
             \\setbox0=\\vsplit255 to 1in \\shipout\\vbox{\\info\\box0}\\unvbox255 \\penalty\\outputpenalty\
             \\global\\vsize=2.5in\\else\\global\\vsize=3in \\shipout\\vbox{\\info\\box255\
             \\ifvoid\\notes\\else\\box\\notes\\fi}\\fi}",
        ),
        (
            "emit",
            "\\newcount\\oc \\output={\\global\\advance\\oc1 \\shipout\\vbox{\\info\\box255\
             \\ifvoid\\notes\\else\\box\\notes\\fi}\\ifnum\\oc<9 \\insert\\notes{\\hbox{from output \\the\\oc}}\
             \\mark{out\\the\\oc}\\fi}",
        ),
    ];
    let note = format!(
        "\\insert\\notes{{\\hsize=4in\\noindent {}end}}",
        "note words go on ".repeat(25)
    );
    let mut at: std::collections::BTreeMap<usize, String> = Default::default();
    for i in (0..44).step_by(3) {
        at.entry(i)
            .or_default()
            .push_str(&format!("\\mark{{m{i}}}\\marks1{{n{i}}}"));
    }
    for (i, s) in [
        (4, note.clone()),
        (9, format!("\\floatingpenalty=50 {note}{note}")),
        (17, "\\insert\\notes{\\hbox{short}}".to_string()),
        (
            20,
            format!("\\skip\\notes=12pt \\dimen\\notes=0.5in \\count\\notes=1000 {note}"),
        ),
        (27, note.clone()),
        (
            33,
            format!("\\floatingpenalty=20000 {note}\\insert\\notes{{\\hbox{{x}}}}"),
        ),
        (38, "\\par\\penalty-10000 ".to_string()),
    ] {
        at.entry(i).or_default().push_str(&s);
    }
    let body: String = (0..44)
        .map(|i| {
            format!(
                "{}{}",
                at.get(&i).map_or("", |s| s.as_str()),
                para(i, "beta")
            )
        })
        .collect();
    let longer = |t: &str, i: usize| {
        t.replacen(
            &format!("Paragraph {i} with"),
            &format!(
                "Paragraph {i}, now edited and longer so that it takes a line or two more, with"
            ),
            1,
        )
    };
    let drop = |t: &str, i: usize| {
        let a = t.find(&format!("Paragraph {i} with")).unwrap();
        let b = a + t[a..].find("\n\n").unwrap() + 2;
        format!("{}{}", &t[..a], &t[b..])
    };
    for (name, output) in outputs {
        let dir = e.dir.join(format!("output-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\\makeatletter\n\
             \\hsize=4in \\vsize=3in \\maxdepth=2pt \\parfillskip=0pt plus 1fil \\tolerance=9999\n\
             \\newinsert\\notes \\skip\\notes=6pt plus 2pt \\dimen\\notes=1in \\count\\notes=500\n\
             {info}\n{output}\n{body}\\par\\vfill\\penalty-20000\\@@end\n"
        );
        let mut h = Host::start(&e, &dir);
        for _ in 0..2 {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc)],
                &format!("{name}: settle"),
            );
        }
        let edits = [
            ("early", longer(&doc, 2)),
            ("mid", longer(&doc, 19)),
            ("a reflow that converges later", drop(&longer(&doc, 8), 12)),
            ("late", longer(&doc, 35)),
            ("an insertion removed", doc.replacen(&note, "", 1)),
        ];
        for (what, text) in &edits {
            assert_ne!(text, &doc, "{what}");
            let what = format!("{name}: {what}");
            page_trace(
                &what,
                &compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], &what),
            );
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc)],
                &format!("{what}: revert"),
            );
        }
    }
}

/// AUDIT-PAGES: LaTeX's two-column float queues (`\@deferlist`, the column
/// state carried from the first column to the second and to the next page),
/// marginal notes, `\clearpage` flushing held floats, a longtable whose rows
/// are edited, and hyperref footnotes split across pages; a float removed
/// from a queue and one added.
#[test]
fn twocolumn_float_queues_at_restart_points_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("pages-twocol");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fig = |env: &str, pos: &str, h: &str, k: usize| {
        format!(
            "\\begin{{{env}}}[{pos}]\\centering\\rule{{2cm}}{{{h}}}\
             \\caption{{Figure {k}}}\\label{{fig{k}}}\\end{{{env}}}\n"
        )
    };
    let long_fn = format!(
        "A long footnote {}and ends.",
        "that goes on and on with words ".repeat(30)
    );
    let mut at: std::collections::BTreeMap<usize, String> = Default::default();
    for (i, s) in [
        (3, fig("figure", "t", "3cm", 1)),
        (5, fig("figure*", "t", "4cm", 2)),
        (9, fig("figure", "b", "2cm", 3)),
        (14, fig("figure", "p", "15cm", 4)),
        (15, fig("figure*", "tp", "6cm", 5)),
        (
            22,
            fig("figure", "t", "5cm", 6) + &fig("figure", "t", "5cm", 7),
        ),
        (26, "\\clearpage ".to_string()),
        (30, fig("figure*", "t", "3cm", 8)),
        (34, "\\marginpar{m34}".to_string()),
        (8, format!("Text\\footnote{{{long_fn}}} here.")),
        (19, format!("Again\\footnote{{{long_fn}}}.")),
        (
            40,
            "\\begin{longtable}{ll}A&B\\\\\\endhead ".to_string()
                + &(0..50)
                    .map(|k| format!("row{k}&v{k}\\\\"))
                    .collect::<String>()
                + "\\end{longtable}\n",
        ),
        (44, "See \\ref{fig5} on \\pageref{fig5}.".to_string()),
    ] {
        at.entry(i).or_default().push_str(&s);
    }
    let body: String = (0..70)
        .map(|i| {
            format!(
                "{}{}",
                at.get(&i).map_or("", |s| s.as_str()),
                para(i, "beta")
            )
        })
        .collect();
    let doc = format!(
        "\\documentclass[twocolumn]{{article}}\n\\usepackage{{longtable}}\\usepackage{{hyperref}}\n\
         \\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let longer = |t: &str, i: usize| {
        t.replacen(
            &format!("Paragraph {i} with"),
            &format!(
                "Paragraph {i}, now edited and longer than before so that it takes a line or two more, with"
            ),
            1,
        )
    };
    let drop = |t: &str, i: usize| {
        let a = t.find(&format!("Paragraph {i} with")).unwrap();
        let b = a + t[a..].find("\n\n").unwrap() + 2;
        format!("{}{}", &t[..a], &t[b..])
    };
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
    }
    let edits = [
        ("early", longer(&doc, 4)),
        ("mid", longer(&doc, 23)),
        ("a reflow that converges later", drop(&longer(&doc, 10), 17)),
        ("late", longer(&doc, 60)),
        (
            "a row edited",
            doc.replacen("row30&v30", "row30 edited and longer&v30", 1),
        ),
        (
            "a page float removed",
            doc.replacen(&fig("figure", "p", "15cm", 4), "", 1),
        ),
        (
            "a wide float removed",
            doc.replacen(&fig("figure*", "t", "4cm", 2), "", 1),
        ),
        (
            "a float added",
            doc.replacen(
                "Paragraph 12 with",
                &(fig("figure", "t", "4cm", 9) + "Paragraph 12 with"),
                1,
            ),
        ),
    ];
    for (what, text) in &edits {
        assert_ne!(text, &doc, "{what}");
        page_trace(
            what,
            &compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what),
        );
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc)],
            &format!("{what}: revert"),
        );
    }
}

/// AUDIT-PAGES: edits inside what the page builder holds across a restart
/// point: the text of a footnote split over two pages, a held float's
/// caption and height, a mark read as the next page's `\topmarks`, a
/// deferred `\afterpage` body, and the page count changed by one late page
/// (read by `\pageref` before it).
#[test]
fn edits_inside_held_page_material_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("pages-held");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let long_fn = format!(
        "A long footnote {}and ends.",
        "that goes on and on with words ".repeat(30)
    );
    let mut at: std::collections::BTreeMap<usize, String> = Default::default();
    for (i, s) in [
        (2, "See the last page, \\pageref{last}.".to_string()),
        (26, format!("Text\\footnote{{{long_fn}}} here.")),
        (
            30,
            "\\begin{figure}[t]\\centering\\rule{4cm}{5cm}\\caption{Held caption}\\end{figure}"
                .to_string(),
        ),
        (
            31,
            "\\begin{figure}[t]\\centering\\rule{4cm}{9cm}\\caption{Second held}\\end{figure}"
                .to_string(),
        ),
        (34, "\\afterpage{\\noindent DEFERRED TEXT\\par}".to_string()),
        (37, "\\marks1{the mark}".to_string()),
    ] {
        at.entry(i).or_default().push_str(&s);
    }
    let body: String = (0..90)
        .map(|i| {
            format!(
                "{}{}",
                at.get(&i).map_or("", |s| s.as_str()),
                para(i, "beta")
            )
        })
        .collect();
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{afterpage}}\\usepackage{{fancyhdr}}\\pagestyle{{fancy}}\n\
         \\fancyhead[C]{{\\topmarks1/\\firstmarks1/\\botmarks1}}\n\
         \\begin{{document}}\n{body}\\label{{last}}\\end{{document}}\n"
    );
    let mut h = Host::start(&e, &dir);
    for _ in 0..3 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc)], "settle");
    }
    let edits = [
        (
            "inside a split footnote",
            doc.replacen(
                "and ends.",
                "and ends, with a few more words that add a line to the split.",
                1,
            ),
        ),
        (
            "a held float's caption",
            doc.replacen("Held caption", "Held caption, longer", 1),
        ),
        ("a held float's height", doc.replacen("{5cm}", "{7cm}", 1)),
        (
            "a mark's text",
            doc.replacen("the mark", "a changed mark", 1),
        ),
        (
            "a deferred afterpage body",
            doc.replacen("DEFERRED TEXT", "DEFERRED TEXT, now longer", 1),
        ),
        (
            "one page more at the end",
            doc.replacen("\\label{last}", "\\clearpage\\null\\label{last}", 1),
        ),
    ];
    for (what, text) in &edits {
        assert_ne!(text, &doc, "{what}");
        page_trace(
            what,
            &compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], what),
        );
        compile_and_check(
            &e,
            &mut h,
            &dir,
            &[("doc.tex", &doc)],
            &format!("{what}: revert"),
        );
    }
}

/// AUDIT-PAGES: a compile preempted at a between-page stop point (a held
/// segment checkpoint materialised mid-page, DESIGN.md §5.2) with floats
/// held and a footnote split across the page, then a newer edit before or
/// after that point, or the revert.
#[test]
fn a_preemption_mid_page_with_held_floats_equals_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let long_fn = format!(
        "A long footnote {}and ends.",
        "that goes on and on with words ".repeat(30)
    );
    let mut at: std::collections::BTreeMap<usize, String> = Default::default();
    for (i, s) in [
        (
            7,
            "\\begin{figure}[t]\\centering\\rule{4cm}{6cm}\\caption{One}\\end{figure}".to_string(),
        ),
        (
            8,
            "\\begin{figure}[t]\\centering\\rule{4cm}{8cm}\\caption{Two}\\end{figure}".to_string(),
        ),
        (12, format!("Text\\footnote{{{long_fn}}} here.")),
        (14, "\\marks1{m14}".to_string()),
        (
            21,
            "\\begin{figure}[p]\\centering\\rule{4cm}{15cm}\\caption{Three}\\end{figure}"
                .to_string(),
        ),
    ] {
        at.entry(i).or_default().push_str(&s);
    }
    let body: String = (0..60)
        .map(|i| {
            format!(
                "{}{}",
                at.get(&i).map_or("", |s| s.as_str()),
                para(i, "beta")
            )
        })
        .collect();
    let base = format!(
        "\\documentclass{{article}}\n\\usepackage{{fancyhdr}}\\pagestyle{{fancy}}\
         \\fancyhead[C]{{\\topmarks1/\\botmarks1}}\n\\begin{{document}}\n{body}\\end{{document}}\n"
    );
    let longer = |t: &str, i: usize| {
        t.replacen(
            &format!("Paragraph {i} with"),
            &format!(
                "Paragraph {i}, now edited and longer so that it takes a line or two more, with"
            ),
            1,
        )
    };
    let early = longer(&base, 3);
    for (k, (at, second)) in [
        ("1 1 2", longer(&base, 30)),
        ("1 1 3", base.clone()),
        ("1 2 2", longer(&early, 20)),
        ("1 2 4", longer(&base, 10)),
        ("1 3 2", longer(&early, 45)),
    ]
    .iter()
    .enumerate()
    {
        interrupt_then(&e, &format!("preempt-{k}"), &base, &early, at, second);
    }
}

/// `.fls` text without its `PWD` line, with `from` (the reference
/// directory's path) read as `to`.
fn fls_text(path: &Path, from: &Path, to: &Path) -> String {
    let t = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    t.lines()
        .filter(|l| !l.starts_with("PWD "))
        .collect::<Vec<_>>()
        .join("\n")
        .replace(&*from.to_string_lossy(), &to.to_string_lossy())
}

/// #2291 (Commander ruling): with `-recorder`, each compile of a resident
/// host starts a new `.fls` and runs from the format, so the `.fls` is the
/// one a from-scratch run writes (the last of the scratch chain's runs),
/// before and after an edit.
#[test]
fn recorder_fls_equals_a_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("recorder");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let args: Vec<&str> = std::iter::once("-recorder")
        .chain(ARGS.iter().copied())
        .collect();
    let mut c = Command::new(env!("CARGO_BIN_EXE_flashtex-host"));
    c.arg("iserve").arg("--").args(&args).current_dir(&dir);
    engine_env(&mut c, &e);
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let mut h = Host {
        child,
        stdin,
        stdout,
    };
    let body: String = (0..20).map(|i| para(i, "alpha")).collect();
    let doc = "\\documentclass{article}\n\\begin{document}\n\\section{One}\\label{one}\n\
               See page~\\pageref{one}.\n\\input{body}\n\\end{document}\n";
    let edited = body.replacen(
        "Paragraph 12 with the word alpha",
        "Paragraph 12 with the word alphb",
        1,
    );
    assert_ne!(edited, body);
    for (what, b) in [("first", &body), ("edit", &edited)] {
        std::fs::write(dir.join("doc.tex"), doc).unwrap();
        std::fs::write(dir.join("body.tex"), b).unwrap();
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let report = h.cmd("compile");
        let mut seen = vec![];
        for _ in 0..5 {
            seen.push(dir_state(&reference));
            let mut c = Command::new(e.fmt.join("pdftex"));
            c.args(&args).current_dir(&reference);
            engine_env(&mut c, &e);
            c.env("FLASHTEX_PREVIEW", "1");
            c.stdin(Stdio::null()).stdout(Stdio::null());
            c.status().unwrap();
            if seen.contains(&dir_state(&reference)) {
                break;
            }
        }
        let x = fls_text(&dir.join("doc.fls"), &reference, &dir);
        let y = fls_text(&reference.join("doc.fls"), &reference, &dir);
        assert!(
            x == y,
            "{what}: doc.fls differs from a scratch run's\nhost:\n{x}\nscratch:\n{y}\n{report}"
        );
        for ext in ["pdf", "aux"] {
            assert!(
                std::fs::read(dir.join(format!("doc.{ext}"))).ok()
                    == std::fs::read(reference.join(format!("doc.{ext}"))).ok(),
                "{what}: doc.{ext} differs from a scratch run's\n{report}"
            );
        }
    }
}

/// (lane AUDIT-VF, #2338) pdfTeX makes an expanded font when a line first needs
/// that ratio (`auto_expand_font`, from `hpack`'s font substitution,
/// pdftex.web §705), so a call that breaks a paragraph under
/// `\pdfadjustspacing` makes fonts unless an earlier paragraph made them
/// first. Such fonts have no control sequence (K3 sees none), and making one
/// changes no font version, so a call recorded after paragraph X made them
/// could replay after an edit's restore took X's fonts away: the replay
/// skips the fonts the normal path makes, and every font made after the call
/// takes another number (`/F<n>` in the page streams). Here `\measure`
/// breaks X's text at X's width; it is recorded and replayed while X stays,
/// then X becomes one line, which needs no expanded font, and `\Large` is
/// loaded after the call.
#[test]
fn a_call_that_makes_expanded_fonts_after_their_maker_is_gone() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("expanded-font-measure");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = "The quick brown fox jumps over the lazy dog while seventeen wizards \
                quietly box jumping frogs, and lexicographic analysis of typesetting \
                with expansion and protrusion makes justified paragraphs differently \
                whenever stretch and shrink meet the tolerance and the badness.";
    let before: String = (0..14).map(|i| para(i, "alpha")).collect();
    let after: String = (14..34).map(|i| para(i, "beta")).collect();
    let doc = |word: &str, x: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\vbox{{#1\\par}}\\global\\dimen1=\\ht0 \\endgroup}}\n\
             \\begin{{document}}\n\\pdffontexpand\\font 50 50 5 autoexpand\n\
             {before}Some {word} text.\n\n\
             {{\\hsize=14em \\pdfadjustspacing=2 {x}\\par}}\n\n\
             A\\relax\\measure{{\\hsize=14em \\pdfadjustspacing=2 {text}}}\\the\\dimen1\\par\n\n\
             {{\\Large A heading loaded after the call}}\\par\n\n{after}\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("bmstats");
    let _ = std::fs::remove_file(&stats);
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "on"),
            ("FLASHTEX_BOXMEMO_NAMES", "measure"),
            ("FLASHTEX_BOXMEMO_STATS", stats.to_str().unwrap()),
        ],
    );
    let first = doc("plain", text);
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    // edits just before X: their windows make X's fonts again, then record
    // the call, then replay it
    for word in ["plainx", "plain", "plainx", "plain"] {
        let t = doc(word, text);
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &t)], word);
    }
    // X needs no expanded font now: the call makes them itself
    let short = doc("plain", "Short.");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &short)], "short");
    if let Ok(s) = std::fs::read_to_string(&stats) {
        eprintln!("boxmemo stats: {s}");
    }
}

/// (BOX-MEMO.md §36) A paragraph that no longer needs one of its stretched
/// fonts gives every font made after it another number in pdfTeX: the pages
/// after it must name them so in the PDF (`/F<n>`, compared by its bytes),
/// and a call that uses one, or sets a stretched line of its own, is still
/// put back.
#[test]
fn a_stretched_font_gone_renames_the_later_fonts_in_the_pdf_only() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("stretched-font-gone");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let after: String = (0..60).map(|i| para(i, "beta")).collect();
    // (\W: one line, set 1.0#1 times as wide as it is)
    let doc = |x: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\W[1]{{\\setbox1\\hbox{{Words to stretch}}\\pdfadjustspacing=2 \
             \\hsize=1.0#1\\wd1 \\parfillskip=0pt \\tolerance=10000 \\hbadness=10000 \
             \\noindent Words to stretch\\par}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\vbox{{#1\\par}}\\global\\dimen3=\\ht0 \\endgroup}}\n\
             \\begin{{document}}\n\\pdffontexpand\\font 50 50 1 autoexpand\n\
             Some text.\n\n{{\\W{x}}}\n\n{{\\W4}}\n\n\
             {{\\Large A large word\\relax\\measure{{Some large words}} \\the\\dimen3\\par}}\n\
             A\\relax\\measure{{\\W4}} \\the\\dimen3\\par\n\
             {{\\small Small text loaded later, $x^2$.\\par}}\n{after}{{\\Large The end}}\n\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("bmstats");
    let _ = std::fs::remove_file(&stats);
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "on"),
            ("FLASHTEX_BOXMEMO_NAMES", "measure"),
            ("FLASHTEX_BOXMEMO_STATS", stats.to_str().unwrap()),
        ],
    );
    // (4: the first line takes the second's font, one copy fewer)
    let mut names = std::collections::HashMap::new();
    for x in ["2", "2", "3", "4", "2", "4", "3", "4"] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(x))], x);
        // (the fonts' names in the pages' resources)
        let pdf = std::fs::read(dir.join("doc.pdf")).unwrap();
        let pdf = String::from_utf8_lossy(&pdf);
        let of: std::collections::BTreeSet<String> = (pdf.split("/F").skip(1))
            .map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect())
            .collect();
        names.insert(x, of);
    }
    assert_eq!(names["2"], names["3"]);
    assert_ne!(names["2"], names["4"], "pdfTeX's numbers did not move");
    drop(h);
    let s = std::fs::read_to_string(&stats).unwrap();
    let hits = s.split(" hits: ").nth(1).unwrap();
    let hits: usize = hits.split(',').next().unwrap().parse().unwrap();
    // (two calls in each of the six edits, all but the two that record
    // them; numbered as in pdfTeX, those of the first edit without the copy
    // are drawn again: 8)
    assert!(hits >= 10, "{hits}: {s}");
}

/// (BOX-MEMO.md §36) A picture whose line needs a stretched font that nothing
/// before it made is refused at every key; once an edit has a paragraph
/// before it make that font, the picture is recorded and put back.
#[test]
fn a_picture_refused_for_a_stretched_font_is_recorded_once_there_is_one() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("stretched-font-lacking");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |x: &str, word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\W[1]{{\\setbox1\\hbox{{Words to stretch}}\\pdfadjustspacing=2 \
             \\hsize=1.0#1\\wd1 \\parfillskip=0pt \\tolerance=10000 \\hbadness=10000 \
             \\noindent Words to stretch\\par}}\n\
             \\newenvironment{{pic}}{{\\setbox0\\vbox\\bgroup}}{{\\egroup\\leavevmode\\box0 }}\n\
             \\begin{{document}}\n\\pdffontexpand\\font 50 50 1 autoexpand\n\
             Some {word}.\n\n{{\\W{x}}}\n\n\
             \\begin{{pic}}\n\\W3\n\\end{{pic}}\n\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("bmstats");
    let _ = std::fs::remove_file(&stats);
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "on"),
            ("FLASHTEX_BOXMEMO_NAMES", "none"),
            ("FLASHTEX_BOXMEMO_SPANS", "pic"),
            ("FLASHTEX_BOXMEMO_STATS", stats.to_str().unwrap()),
        ],
    );
    let mut word = String::from("w");
    for x in ["2"; 9].iter().chain(&["3"; 4]) {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(x, &word))], &word);
        word.push('o');
    }
    drop(h);
    let s = std::fs::read_to_string(&stats).unwrap();
    let hits = s.split(" span_hits: ").nth(1).unwrap();
    let hits: usize = hits.split(',').next().unwrap().parse().unwrap();
    assert_eq!(hits, 3, "{s}");
}

/// (lane F-FONTKEY, the note on #2338) `get_expand_font` links an expanded
/// font into its base font's list, and when `load_expand_font` finds the
/// font already made for another base font of the same name and size (a
/// font and its `\pdfcopyfont` copy), `copy_expand_params` hands it over to
/// this one: its back link and code tables become this font's. No font is
/// made, so a call that does this was recorded, and a replay skipped the
/// handing over. Here paragraph X, set in `\fa` (cmss10, which nothing
/// else on the page uses), makes the ratios it needs; a registered
/// `\measure` then breaks the same text in the copy `\fb`, which takes X's
/// fonts over, so that pdfTeX writes X's lines with `\fb`'s PDF font (TeX
/// Live 2026 on this document: `/F42` with the call, `/F41` without it).
/// The call is offered again in edits' windows, and the page must be a
/// scratch run's each time. (`\fb`'s interword glue is made before the
/// call, in a box that is not shipped: a call that makes it is refused.)
/// Run with BOX-MEMO off, on and verify.
#[test]
fn a_call_that_takes_over_another_fonts_expanded_fonts() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let text = "The quick brown fox jumps over the lazy dog while seventeen wizards \
                quietly box jumping frogs, and lexicographic analysis of typesetting \
                with expansion and protrusion makes justified paragraphs differently \
                whenever stretch and shrink meet the tolerance and the badness.";
    let before: String = (0..14).map(|i| para(i, "alpha")).collect();
    let after: String = (14..34).map(|i| para(i, "beta")).collect();
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\vbox{{#1\\par}}\\global\\dimen1=\\ht0 \\endgroup}}\n\
             \\font\\fa=cmss10 at 10.5pt \\pdfcopyfont\\fb=\\fa\n\
             \\pdffontexpand\\fa 50 50 5 autoexpand \\pdffontexpand\\fb 50 50 5 autoexpand\n\
             \\begin{{document}}\n{before}Some {word} text.\n\n\
             \\setbox0\\hbox{{\\fb a b}}\n\
             {{\\hsize=20em \\pdfadjustspacing=2 \\fa {text}\\par}}\n\n\
             A\\relax\\measure{{\\hsize=20em \\pdfadjustspacing=2 \\fb {text}}}\\the\\dimen1\\par\n\n\
             {after}\\end{{document}}\n"
        )
    };
    for mode in ["off", "on", "verify"] {
        let dir = e.dir.join(format!("expanded-font-links-{mode}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(
            &e,
            &dir,
            &[
                ("FLASHTEX_BOXMEMO", mode),
                ("FLASHTEX_BOXMEMO_NAMES", "measure"),
                ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
            ],
        );
        let first = doc("plain");
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        // edits just before X: their windows make X's fonts again and offer
        // the call
        for word in ["plainx", "plain", "plainx", "plain"] {
            let t = doc(word);
            let what = format!("{mode} {word}");
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &t)], &what);
        }
    }
}

/// (lane F-FONTKEY) The other direction of
/// `a_call_that_takes_over_another_fonts_expanded_fonts`: a paragraph Y in
/// `\fb`, outside the call, takes X's expanded fonts over first, so the
/// call finds them in `\fb`'s list and is recorded with nothing to hand
/// over. Y is then deleted. Making the links changed neither a font
/// version nor `font_ptr`, so the call was replayed where it must now take
/// the fonts over itself, and X's lines were written with `\fa`'s PDF font
/// where pdfTeX writes them with `\fb`'s. Run with BOX-MEMO off, on and
/// verify.
#[test]
fn a_call_recorded_after_a_paragraph_that_took_the_expanded_fonts_over() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let text = "The quick brown fox jumps over the lazy dog while seventeen wizards \
                quietly box jumping frogs, and lexicographic analysis of typesetting \
                with expansion and protrusion makes justified paragraphs differently \
                whenever stretch and shrink meet the tolerance and the badness.";
    let before: String = (0..14).map(|i| para(i, "alpha")).collect();
    let after: String = (14..34).map(|i| para(i, "beta")).collect();
    let doc = |word: &str, y: bool| {
        // (Y is not shipped either: only X's lines use cmss10 on the page)
        let y = if y {
            format!("\\setbox0\\vbox{{\\hsize=20em \\pdfadjustspacing=2 \\fb {text}\\par}}\n")
        } else {
            String::new()
        };
        format!(
            "\\documentclass{{article}}\n\
             \\newcommand\\measure[1]{{\\begingroup\\setbox0\\vbox{{#1\\par}}\\global\\dimen1=\\ht0 \\endgroup}}\n\
             \\font\\fa=cmss10 at 10.5pt \\pdfcopyfont\\fb=\\fa\n\
             \\pdffontexpand\\fa 50 50 5 autoexpand \\pdffontexpand\\fb 50 50 5 autoexpand\n\
             \\begin{{document}}\n{before}Some {word} text.\n\n\
             \\setbox0\\hbox{{\\fb a b}}\n\
             {{\\hsize=20em \\pdfadjustspacing=2 \\fa {text}\\par}}\n\n\
             {y}A\\relax\\measure{{\\hsize=20em \\pdfadjustspacing=2 \\fb {text}}}\\the\\dimen1\\par\n\n\
             {after}\\end{{document}}\n"
        )
    };
    for mode in ["off", "on", "verify"] {
        let dir = e.dir.join(format!("expanded-font-links-outside-{mode}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(
            &e,
            &dir,
            &[
                ("FLASHTEX_BOXMEMO", mode),
                ("FLASHTEX_BOXMEMO_NAMES", "measure"),
                ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
            ],
        );
        let first = doc("plain", true);
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        // edits before X, with Y there: the call is recorded, then replayed
        for word in ["plainx", "plain", "plainx", "plain"] {
            let t = doc(word, true);
            let what = format!("{mode} {word}");
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &t)], &what);
        }
        // Y is gone: the call takes the fonts over itself
        let t = doc("plain", false);
        let what = format!("{mode} without Y");
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &t)], &what);
    }
}

/// OBJ-RENUMBER (docs/design/engine-v2/OBJ-RENUMBER.md): two destinations
/// moved from the end of page 2 to the top of page 3 swap their object
/// numbers with page 3's objects (pdfTeX numbers a destination when the page
/// with it ships). From page 4 on the numbering is the same again, but the
/// state keeps the old numbers in the object table and the `avl` map:
/// without the rule no page converges. Objects are written directly, not
/// into object streams, so that the first pages after the move hold no
/// pending stream with the old numbers; page 4's destination is the newest
/// one from there on, so that the list of destinations starts the same in
/// both runs.
///
/// What page 20 does then (`later`):
/// - `Link`: it links to the destination (`goto num`), which looks it up
///   again (the `avl` journal): the old run's page 20 holds the old number.
/// - `Annot`: it writes an annotation as object 15 (`useobjnum`): page 3's
///   content stream in the first numbering, the second destination in the
///   other, where pdfTeX refuses it (the object has a destination node) and
///   the run stops at page 20. It reads that row (the `obj_tab` journal).
///
/// Either must re-typeset page 20 live.
///
/// `Named`: the destinations are named, and page 3 has a named
/// destination of its own before them. Their names become strings in
/// another order in each run (#2851's strings rule), so a row named `p3` in
/// one run is named `d7` in the other under the same string number: the
/// rule puts such a row in under the old run's string for its new name.
///
/// `NamedRow`: the named destination `d7` moves alone, and the three
/// annotations before it move to page 4, so that `d7` in one numbering and
/// `p3` in the other have the same row and the same string number. The
/// objects are in object streams (page 5's annotations fill one), so that row
/// is put in for its place in a stream while its name's word is equal: the
/// name must go in all the same. Without that, moving back read `d7`'s name
/// there as `p3`'s, and the Names tree had `d7` twice and no `p3`
/// (sweeps.yml's sound-error on full-100: a footnote's link went to an
/// equation).
///
/// `Observe`: page 4 keeps page 3's object number in a macro
/// (`\pdfpageref`): the TeX side holds a number that differs between the
/// runs, so no page converges.
///
/// `NamedLink` and `NamedDup` (#2834, changes/objexist.ch): as `Named`,
/// and page 20 links to `d7` by name (`goto name`), or places `d9` again
/// (a duplicate, ignored with a warning). Each looks the renumbered
/// destination up but observes only that it exists (and, for the
/// duplicate, that it is placed), the same in both runs: the old run is
/// kept to its end.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Later {
    Nothing,
    Link,
    Annot,
    Named,
    NamedRow,
    Observe,
    NamedLink,
    NamedDup,
}

fn renumber_doc(on_page_3: bool, later: Later) -> String {
    let row = later == Later::NamedRow;
    let named = matches!(later, Later::Named | Later::NamedLink | Later::NamedDup);
    let dest = match later {
        _ if named => "\\pdfdest name{d7} xyz\\pdfdest name{d9} xyz\n",
        Later::NamedRow => "\\pdfdest name{d7} xyz\n",
        _ => "\\pdfdest num 7 xyz\\pdfdest num 9 xyz\n",
    };
    let annots = |n: usize| {
        "\\pdfannot width 1pt height 1pt depth 0pt {/Subtype /Text /Contents (x)}%\n".repeat(n)
    };
    let mut s = String::from(if row { "" } else { "\\pdfobjcompresslevel=0\n" });
    s.push_str("\\documentclass{article}\n\\begin{document}\n");
    for p in 1..=40 {
        if p == 1 && row {
            s.push_str("\\pdfdest name{p1} xyz\n");
        }
        if p == 4 && row && on_page_3 {
            s.push_str(&annots(3));
        }
        if p == 5 && row {
            s.push_str(&annots(121));
        }
        if p == 3 && (row || named) {
            s.push_str("\\pdfdest name{p3} xyz\n");
        }
        if p == 3 && on_page_3 {
            s.push_str(dest);
        }
        if p == if row { 5 } else { 4 } {
            s.push_str("\\pdfdest num 8 xyz\n");
            if later == Later::Observe {
                s.push_str("\\xdef\\pagethree{\\pdfpageref 3}\n");
            }
        }
        s.push_str(&para(p, "lorem"));
        if p == 20 {
            match later {
                Later::Nothing | Later::Named | Later::NamedRow | Later::Observe => {}
                Later::Link => s.push_str("A \\pdfstartlink goto num 7 link\\pdfendlink.\n\n"),
                Later::NamedLink => {
                    s.push_str("A \\pdfstartlink goto name{d7} link\\pdfendlink.\n\n")
                }
                Later::NamedDup => s.push_str("\\pdfdest name{d9} xyz\n"),
                Later::Annot => s.push_str(
                    "A \\pdfannot useobjnum 15 width 1pt height 1pt depth 0pt \
                     {/Subtype /Text /Contents (x)}note.\n\n",
                ),
            }
        }
        if p == 2 && !on_page_3 {
            if row {
                s.push_str(&annots(3));
            }
            s.push_str(dest);
        }
        s.push_str("\\newpage\n");
    }
    s.push_str("\\end{document}\n");
    s
}

#[test]
fn renumbered_objects_converge() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    for later in [
        Later::Nothing,
        Later::Link,
        Later::Annot,
        Later::Named,
        Later::NamedRow,
        Later::Observe,
        Later::NamedLink,
        Later::NamedDup,
    ] {
        let dir = e.dir.join(format!("renumber-{later:?}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, UNTIMED);
        for _ in 0..2 {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &renumber_doc(false, later))],
                "settle",
            );
        }
        for (on3, what) in [(true, "the destination moved down"), (false, "moved back")] {
            let what = format!("{what} ({later:?})");
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &renumber_doc(on3, later))],
                &what,
            );
            let conv = field(&r, "converged_at");
            if later == Later::Observe {
                assert_eq!(conv, "null", "{what}: converged with the macro: {r}");
                continue;
            }
            let at: usize = conv
                .parse()
                .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
            // (moving back in `NamedRow` converges before the pools'
            // boundary the first jump left, and puts the names in past it
            // in the other pool's numbering: OBJ-RENUMBER.md §10.5)
            assert!(at <= 8, "{what}: converged late: {r}");
            let kept = field(&r, "rerun_from");
            if matches!(
                later,
                Later::Nothing
                    | Later::Named
                    | Later::NamedRow
                    | Later::NamedLink
                    | Later::NamedDup
            ) {
                assert_eq!(kept, "null", "{what}: {r}");
            } else if on3 || later == Later::Link {
                // (moving back after the run that stopped at page 20 has no
                // old page 20 to keep: its end re-runs from page 19)
                let k: usize = kept
                    .parse()
                    .unwrap_or_else(|_| panic!("{what}: page 20 was kept: {r}"));
                assert!(k < 20, "{what}: page 20 was kept: {r}");
            }
            if on3 && later == Later::Annot {
                // The annotation's object is no longer 15's: the run stops
                // on pdfTeX's fatal error at page 20, after one pass
                // (#2815), with the `.aux` cut short there. Compiled again
                // as it is, the run reads that `.aux` and stops again; the
                // move back then reads the `.aux` the run before it read,
                // so its run can converge with that one (a run after only
                // the first fatal one reads another `.aux` than it read,
                // whose `\@abspage@last` differs on every page).
                assert_eq!(field(&r, "fatal"), "true", "{what}: {r}");
                let what = format!("{what}, compiled again");
                let r = compile_and_check(&e, &mut h, &dir, &[], &what);
                assert_eq!(field(&r, "fatal"), "true", "{what}: {r}");
            }
        }
    }
}

/// #2834, REG-SHIFT (docs/design/engine-v2/REG-SHIFT.md): an edit that
/// makes a document draw two more pictures shifts pgf's picture counter (a
/// sparse `\count`) by 2 for the rest of the run, and the digits of every
/// name made from it. Here each page draws two "pictures" the way pgf
/// numbers them: `\global\advance` of the counter, its value read into a
/// name by `\the` in an `\edef`, the name copied by `\xdef` and compared
/// with `\ifx`. The edit (and its revert) converges on the next test and
/// the jump puts the shift in. What comes later decides how much of the old
/// run is kept:
///
/// * `Nothing`: all of it.
/// * `Typeset` (the counter's value typeset on page 20), `Copy` (names
///   copied on page 2, before the shift, and 6 typeset there), `Ifx` (an `\ifx` against a literal name whose
///   answer the shift flips), `Local` (a local assignment): up to before
///   page 20.
/// * `Digits` (the counter starts at 70: its values cross 99 to 100 on
///   page 15 in one run, 14 in the other): up to before page 15.
///
/// Between the two, an edit on page 10 restarts from a state the jump
/// rewrote. Every compile equals scratch runs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RegLater {
    Nothing,
    Typeset,
    Copy,
    Ifx,
    Local,
    Digits,
}

fn regshift_doc(edit: bool, later: RegLater, ten: bool) -> String {
    let start = if later == RegLater::Digits { 70 } else { 10 };
    let mut s = format!(
        "\\documentclass{{article}}\n\\countdef\\serial=300 \\serial={start}\n\
         \\def\\pic{{\\global\\advance\\serial by 1 \\edef\\picid{{pid\\the\\serial}}%\n\
         \\xdef\\lastpic{{\\picid}}\\ifx\\lastpic\\picid\\else\\errmessage{{bad}}\\fi}}\n\
         \\begin{{document}}\n"
    );
    for p in 1..=24 {
        s.push_str(&para(p, if p == 10 && ten { "ipsum" } else { "lorem" }));
        s.push_str("\\pic\\pic\n");
        if p == 3 && edit {
            s.push_str("\\pic\\pic\n");
        }
        if p == 2 {
            // (a copy made before the shift: the same in both runs)
            s.push_str("\\xdef\\early{\\picid}\n");
        }
        if p == 6 {
            // (a copy that lives on: its digits in the states the jump keeps
            // are the new run's)
            s.push_str("\\xdef\\keep{\\picid}\n");
        }
        if p == 20 {
            s.push_str(match later {
                RegLater::Nothing | RegLater::Digits => "",
                RegLater::Typeset => "Serial \\the\\serial.\n\n",
                RegLater::Copy => "Pictures \\early, \\keep.\n\n",
                // (50 unedited, 52 edited)
                RegLater::Ifx => "\\def\\lit{pid52}\\ifx\\lit\\picid A\\else B\\fi.\n\n",
                RegLater::Local => "{\\serial=5 }Local.\n\n",
            });
        }
        s.push_str("\\newpage\n");
    }
    s.push_str("\\end{document}\n");
    s
}

#[test]
fn shifted_counters_converge() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // (`check`: the comparison walks the state a second time, as it does by
    // itself when the first walk, without the macro bodies, does not hold.
    // The shift is found in each walk, and must not count twice.)
    for (later, walk) in [
        (RegLater::Nothing, "on"),
        (RegLater::Nothing, "check"),
        (RegLater::Typeset, "on"),
        (RegLater::Copy, "on"),
        (RegLater::Ifx, "on"),
        (RegLater::Local, "on"),
        (RegLater::Digits, "on"),
    ] {
        let dir = e.dir.join(format!("regshift-{later:?}-{walk}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let env = [UNTIMED, &[("FLASHTEX_TOKS_WALK", walk)]].concat();
        let mut h = Host::start_env(&e, &dir, &env);
        for _ in 0..2 {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &regshift_doc(false, later, false))],
                "settle",
            );
        }
        for (edit, ten, what) in [
            (true, false, "two more pictures"),
            (true, true, "then page 10"),
            (false, true, "back"),
            (false, false, "page 10 back"),
        ] {
            let what = format!("{what} ({later:?}, {walk})");
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &regshift_doc(edit, later, ten))],
                &what,
            );
            if what.starts_with("then") || what.starts_with("page 10") {
                continue;
            }
            let at: usize = field(&r, "converged_at")
                .parse()
                .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
            assert!(at <= 5, "{what}: converged late: {r}");
            let kept = field(&r, "rerun_from");
            match later {
                RegLater::Nothing => assert_eq!(kept, "null", "{what}: {r}"),
                _ => {
                    let by = if later == RegLater::Digits { 14 } else { 20 };
                    let k: usize = kept
                        .parse()
                        .unwrap_or_else(|_| panic!("{what}: kept past page {by}: {r}"));
                    assert!(k < by, "{what}: kept past page {by}: {r}");
                }
            }
        }
    }
}

/// REG-SHIFT and BOX-MEMO: a call that is replayed runs none of the hooks
/// that journal which counters a page reads, so its replay journals what
/// the call did when it was recorded. `shifted_counters_converge`'s
/// document, with a registered call `\memo` on page 20 that the old run
/// replayed there (two edits on that page record it and replay it):
///
/// * `Other`: it draws with another sparse counter and leaves the pictures'
///   alone: no barrier, the whole old run is kept. (Before, any such call
///   was replayed as reading every counter: on *Infinite Descent* no run
///   after an edit that adds a picture ended before the document did.)
/// * `Reads`: it compares the pictures' counter: a barrier, page 20.
/// * `Names`: it advances the counter and leaves a name made from it;
///   `Copy`: it copies such a name. Page 22 typesets the name it left: the
///   barrier is there, and the names kept until then have the new digits.
/// * `Literal`: `Copy`, but the replayed call was recorded where the name
///   was the same characters typed by hand, which no counter shifts: what
///   its replay would journal is not known, so page 20 is a barrier.
///
/// Every compile equals scratch runs.
#[test]
fn a_replay_journals_the_counters_its_call_reads() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |case: &str, edit: bool, word: &str, literal: bool| -> String {
        let memo = match case {
            "Other" => {
                "\\begingroup\\setbox0\\hbox{\\other=4 \\advance\\other by 1 \\the\\other}\
                 \\global\\dimen1=\\wd0 \\global\\advance\\another by 1 \\endgroup"
            }
            "Reads" => {
                "\\begingroup\\setbox0\\hbox{\\ifnum\\serial>51 wide\\else i\\fi}\
                 \\global\\dimen1=\\wd0 \\endgroup"
            }
            "Names" => "\\global\\advance\\serial by 1 \\xdef\\held{pid\\the\\serial}",
            _ => "\\xdef\\held{\\picid}",
        };
        let mut s = format!(
            "\\documentclass{{article}}\n\\countdef\\serial=300 \\serial=10\n\
             \\countdef\\other=301 \\countdef\\another=302 \\def\\held{{}}\n\
             \\def\\pic{{\\global\\advance\\serial by 1 \\edef\\picid{{pid\\the\\serial}}%\n\
             \\xdef\\lastpic{{\\picid}}\\ifx\\lastpic\\picid\\else\\errmessage{{bad}}\\fi}}\n\
             \\def\\memo{{{memo}}}\n\\begin{{document}}\n"
        );
        for p in 1..=24 {
            s.push_str(&para(p, if p == 20 { word } else { "lorem" }));
            s.push_str("\\pic\\pic\n");
            if p == 3 && edit {
                s.push_str("\\pic\\pic\n");
            }
            if p == 20 {
                if literal {
                    s.push_str("\\def\\picid{pid50}\n");
                }
                s.push_str("A\\relax\\memo\\the\\dimen1.\n\n");
            }
            if p == 22 {
                s.push_str("Held \\held.\n\n");
            }
            s.push_str("\\newpage\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    for case in ["Other", "Reads", "Names", "Copy", "Literal"] {
        let dir = e.dir.join(format!("regshift-replay-{case}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let stats = dir.with_extension("bmstats");
        let _ = std::fs::remove_file(&stats);
        let stats_s = stats.to_string_lossy().into_owned();
        let mut h = Host::start_env(
            &e,
            &dir,
            &[
                UNTIMED[0],
                UNTIMED[1],
                ("FLASHTEX_BOXMEMO", "on"),
                ("FLASHTEX_BOXMEMO_NAMES", "memo"),
                ("FLASHTEX_BOXMEMO_STATS", &stats_s),
            ],
        );
        let first = case == "Literal";
        for (word, literal) in [
            ("lorem", first),
            ("ipsum", first),
            ("lorem", first),
            ("ipsum", first),
            ("lorem", false),
        ] {
            let d = doc(case, false, word, literal);
            let what = format!("settle {word} ({case})");
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &d)], &what);
        }
        let s = std::fs::read_to_string(&stats).unwrap_or_default();
        let hits = s.lines().find_map(|l| {
            let (k, v) = l.trim().trim_end_matches(',').split_once(':')?;
            (k.trim().trim_matches('"') == "hits").then(|| v.trim().parse::<u64>().ok())?
        });
        assert!(hits >= Some(1), "{case}: the call was not replayed:\n{s}");
        for (edit, what) in [(true, "two more pictures"), (false, "back")] {
            let what = format!("{what} ({case})");
            let d = doc(case, edit, "lorem", false);
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &d)], &what);
            let at: usize = field(&r, "converged_at")
                .parse()
                .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
            assert!(at <= 5, "{what}: converged late: {r}");
            let kept = field(&r, "rerun_from");
            if case == "Other" {
                assert_eq!(kept, "null", "{what}: {r}");
                continue;
            }
            let k: usize = kept
                .parse()
                .unwrap_or_else(|_| panic!("{what}: kept past what reads the counter: {r}"));
            // (`Literal`, back: the run before made page 20's call itself)
            match case {
                "Reads" => assert!(k < 20, "{what}: page 20 was kept: {r}"),
                "Literal" if edit => assert!(k < 20, "{what}: page 20 was kept: {r}"),
                _ => assert!((20..22).contains(&k), "{what}: {r}"),
            }
        }
    }
}

/// AUX-SHIFT (docs/design/engine-v2/AUX-SHIFT.md): 40 pages, and an edit
/// on page 36 that adds a page (reverted later). The page count changes, so
/// a second pass reads an `.aux` whose `\@abspage@last` (and
/// `\PreviousTotalPages`, copied from it at `\begin{document}`) differ from
/// the old run's: the kernel compares the count with the page number at
/// every shipout, with the same answer in both runs except on the last
/// pages. Between the two, an edit on page 10 restarts from a state the
/// jump rewrote. What else reads the count:
#[derive(Clone, Copy, Debug, PartialEq)]
enum AuxLater {
    /// nothing: the second pass keeps the old run's pages to its last
    Nothing,
    /// page 20 compares it, with the same answer in both runs (the two
    /// answers' words are the paragraphs', which use the same characters)
    Compare,
    /// ... with another answer: a barrier at page 20
    Flip,
    /// page 20 typesets it: a barrier
    Typeset,
    /// page 20 typesets `\PreviousTotalPages` (a copy): a barrier
    Copy,
    /// page 38 has a label, page 34 its `\pageref` (the label moves
    /// with the page added): a barrier at page 34
    Label,
}

fn auxshift_doc(edit: bool, later: AuxLater, ten: bool) -> String {
    let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
    for p in 1..=40 {
        s.push_str(&para(p, if p == 10 && ten { "ipsum" } else { "lorem" }));
        if p == 20 {
            s.push_str(match later {
                AuxLater::Nothing | AuxLater::Label => "",
                AuxLater::Compare => {
                    "\\makeatletter\\ifnum\\@abspage@last>30 text\\else page\\fi\\makeatother.\n\n"
                }
                AuxLater::Flip => {
                    "\\makeatletter\\ifnum\\@abspage@last>40 text\\else page\\fi\\makeatother.\n\n"
                }
                AuxLater::Typeset => "\\makeatletter Pages \\@abspage@last\\makeatother.\n\n",
                AuxLater::Copy => "Pages \\PreviousTotalPages.\n\n",
            });
        }
        if later == AuxLater::Label && p == 38 {
            s.push_str("Here\\label{late}.\n\n");
        }
        if later == AuxLater::Label && p == 34 {
            s.push_str("See page \\pageref{late}.\n\n");
        }
        if p == 36 && edit {
            s.push_str("\\newpage\\null\n");
        }
        s.push_str("\\newpage\n");
    }
    s.push_str("\\end{document}\n");
    s
}

/// The report's `reconverged`: (the page the run went on live from, where
/// it converged again) for each barrier.
fn reconverged(report: &str) -> Vec<(usize, usize)> {
    let key = "\"reconverged\":";
    let Some(at) = report.find(key) else {
        return vec![];
    };
    let rest = &report[at + key.len()..];
    let end = rest
        .find("]]")
        .map_or_else(|| rest.find(']').unwrap_or(0), |i| i + 1);
    let nums: Vec<usize> = rest[..end]
        .split(|c: char| !c.is_ascii_digit())
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    nums.as_chunks::<2>()
        .0
        .iter()
        .map(|c| (c[0], c[1]))
        .collect()
}

#[test]
fn changed_aux_entries_converge() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    for later in [
        AuxLater::Nothing,
        AuxLater::Compare,
        AuxLater::Flip,
        AuxLater::Typeset,
        AuxLater::Copy,
        AuxLater::Label,
    ] {
        let dir = e.dir.join(format!("auxshift-{later:?}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, AUX_SHIFT);
        for _ in 0..3 {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &auxshift_doc(false, later, false))],
                "settle",
            );
        }
        for (edit, ten, what) in [
            (true, false, "a page added"),
            (true, true, "then page 10"),
            (false, true, "back"),
            (false, false, "page 10 back"),
        ] {
            let what = format!("{what} ({later:?})");
            let r = compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &auxshift_doc(edit, later, ten))],
                &what,
            );
            if what.starts_with("then") || what.starts_with("page 10") {
                // an ordinary keystroke among the kept pages: their states
                // hold the count as an earlier `.aux` gave it, and converge
                assert_eq!(field(&r, "passes"), "1", "{what}: {r}");
                let pages: usize = field(&r, "rerun_pages").parse().unwrap();
                assert!(pages < 12, "{what}: {pages} pages typeset: {r}");
                continue;
            }
            assert_eq!(field(&r, "passes"), "2", "{what}: {r}");
            // (the first pass typesets from page 36, the second from page
            // 1 to its convergence and the pages its barriers leave)
            let pages: usize = field(&r, "rerun_pages").parse().unwrap();
            assert!(pages < 25, "{what}: {pages} pages typeset: {r}");
            let recon = reconverged(&r);
            let barrier = match later {
                AuxLater::Nothing | AuxLater::Compare => None,
                AuxLater::Label => Some(34),
                _ => Some(20),
            };
            match barrier {
                None => assert!(
                    recon.iter().all(|&(from, _)| from >= 36),
                    "{what}: a barrier before the last pages: {r}"
                ),
                Some(b) => assert!(
                    recon.iter().any(|&(from, _)| from < b && from + 4 >= b),
                    "{what}: no barrier at page {b}: {r}"
                ),
            }
        }
    }
}

/// AUX-SHIFT, RECONVERGE: the second pass converges again after a barrier
/// when the output directory is an absolute path outside the project, as the
/// app's is. (The `.aux`'s old content was kept for files in the project
/// only, so the change had no known place, and the pass typeset the rest of
/// the document: 560 pages of *Infinite Descent*.) The page is added between
/// the `\pageref` on page 34, the barrier, and its label.
#[test]
fn the_second_pass_converges_again_beside_the_project() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |edit: bool, key: bool| {
        auxshift_doc(edit, AuxLater::Label, key)
            .replace("\\begin{document}", "\\pdftrailerid{}\n\\begin{document}")
    };
    let root = e.dir.join("aux-beside");
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("src");
    for d in [&dir, &root.join("out")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let mut h = Host::start_engine(&e, &dir, &[], &[&out_flag(&root)], AUX_SHIFT, Stdio::null());
    for (edit, key, what) in [
        (false, false, "settle"),
        (false, false, "settle again"),
        (true, false, "a page added"),
        (true, true, "a key after it"),
        (false, true, "the page taken out"),
        (false, false, "a key after that"),
        (true, false, "added again"),
        (false, false, "taken out again"),
    ] {
        std::fs::write(dir.join("doc.tex"), doc(edit, key)).unwrap();
        let r = beside_and_check(&e, &mut h, &root, what);
        if what.starts_with("settle") {
            continue;
        }
        let n = typeset_pages(&r);
        assert!(n < 25, "{what}: {n} pages typeset: {r}");
        if !what.starts_with("a key") {
            assert!(
                reconverged(&r)
                    .iter()
                    .any(|&(from, _)| from < 34 && from > 29),
                "{what}: no test after the barrier on page 34: {r}"
            );
        }
    }
}

/// AUX-SHIFT: a document opened on an `.aux` a stopped compile cut short,
/// which lacks the page count: the second pass puts it in, and the next
/// change of the page count converges all the same (the name was in no
/// checkpoint's set, and every such change typeset the whole document).
#[test]
fn a_name_the_first_aux_lacked_is_tracked() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("aux-cut-short");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |edit: bool| auxshift_doc(edit, AuxLater::Label, false);
    let settle = |h: &mut Host| {
        for _ in 0..3 {
            compile_and_check(&e, h, &dir, &[("doc.tex", &doc(false))], "settle");
        }
    };
    settle(&mut Host::start_env(&e, &dir, AUX_SHIFT));
    let aux = std::fs::read_to_string(dir.join("doc.aux")).unwrap();
    let cut = aux.find("\\gdef \\@abspage@last").unwrap();
    std::fs::write(dir.join("doc.aux"), &aux[..cut]).unwrap();
    let mut h = Host::start_env(&e, &dir, AUX_SHIFT);
    settle(&mut h);
    // (the pages the open's own passes kept were read before the name was
    // tracked: the first change may typeset them once more)
    for (edit, what) in [
        (true, "a page added"),
        (false, "taken out"),
        (true, "added again"),
    ] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(edit))], what);
        let pages: usize = field(&r, "rerun_pages").parse().unwrap();
        assert!(
            what == "a page added" || pages < 25,
            "{what}: {pages} pages typeset: {r}"
        );
    }
}

/// AUX-SHIFT: the first key after a page is added on page 15, and the first
/// after it is taken out again, typeset a few pages wherever they are:
/// before the page, just after it and far after it. (The kept pages' states
/// hold the page count and the label's page as an earlier `.aux` gave them;
/// a convergence test that refused them typeset the rest of the document:
/// 472 pages of *Infinite Descent*.) Every compile equals scratch runs.
#[test]
fn the_first_key_after_a_catch_up_typesets_a_few_pages() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |added: bool, key: Option<usize>| {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for p in 1..=40 {
            s.push_str(&para(p, if key == Some(p) { "ipsum" } else { "lorem" }));
            match p {
                15 if added => s.push_str("\\newpage\\null\n"),
                25 => s.push_str("See page \\pageref{late}.\n\n"),
                30 => s.push_str("Here\\label{late}.\n\n"),
                _ => {}
            }
            s.push_str("\\newpage\n");
        }
        s + "\\end{document}\n"
    };
    for place in [5, 17, 36] {
        let dir = e.dir.join(format!("first-key-{place}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, AUX_SHIFT);
        for _ in 0..3 {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc(false, None))],
                "settle",
            );
        }
        for (added, key, what) in [
            (true, None, "a page added"),
            (true, Some(place), "the first key after it"),
            (false, Some(place), "the page taken out"),
            (false, None, "the first key after that"),
        ] {
            let what = format!("{what} (page {place})");
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(added, key))], &what);
            if what.contains("first key") {
                assert_eq!(field(&r, "passes"), "1", "{what}: {r}");
                let pages: usize = field(&r, "rerun_pages").parse().unwrap();
                assert!(pages < 10, "{what}: {pages} pages typeset: {r}");
            }
        }
    }
}

/// AUX-SHIFT: a key pressed while the second pass catches up stops it, and
/// the compile the key starts equals scratch runs: stopped at every point
/// of the pass, before it converges and puts the new meanings into the old
/// run's states, and after each of its barriers. The key is a letter on
/// page 10, or takes the added page out again.
#[test]
fn a_key_during_the_catch_up_equals_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let later = AuxLater::Label;
    let base = auxshift_doc(false, later, false);
    let added = auxshift_doc(true, later, false);
    for (what, next) in [
        ("key", auxshift_doc(true, later, true)),
        ("undo", base.clone()),
    ] {
        let dir = e.dir.join(format!("catch-up-{what}"));
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, AUX_SHIFT);
        for _ in 0..3 {
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
        }
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        // (how many stops came before the pass met a barrier, and after)
        let (mut before, mut after) = (0, 0);
        for nth in 1.. {
            let what = format!("{what}, stop {nth}");
            std::fs::write(dir.join("doc.tex"), &added).unwrap();
            let r = h.cmd(&format!("compile-interrupt 2 0 {nth}"));
            if field(&r, "preempted") != "true" {
                // (the pass is as short after all these stops as before
                // them: the new meanings now sit where the old ones did, and
                // the convergence test took their digits for a difference)
                let pages = typeset_pages(&r);
                assert!(pages < 25, "{what}: {pages} pages typeset: {r}");
                break;
            }
            match reconverged(&r).is_empty() {
                true => before += 1,
                false => after += 1,
            }
            std::fs::write(dir.join("doc.tex"), &next).unwrap();
            std::fs::write(reference.join("doc.tex"), &next).unwrap();
            let r = h.cmd("compile");
            check_against(&e, &dir, &reference, &r, &what);
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], &what);
            compile_and_check(&e, &mut h, &dir, &[], &what);
            let _ = std::fs::remove_dir_all(&reference);
            copy_dir(&dir, &reference);
        }
        assert!(
            before > 1 && after > 2,
            "{what}: {before} stops before a barrier, {after} after"
        );
    }
}

/// Every way a page can read a changed `.aux` entry, one on each of pages
/// 10, 14, 18, ...: `body` is the page's text, of `\count` (the page count,
/// which goes from `from` to `from` + 1: the digits grow when it is 99) and
/// `\late` (`\r@late`, whose page moves).
const AUX_READS: &[&str] = &[
    // the comparisons the journal keeps, with the answer the count changes
    "\\ifnum\\count>COUNT\\space more\\else less\\fi",
    "\\ifnum COUNT<\\count\\space more\\else less\\fi",
    "\\ifnum\\numexpr\\count\\relax=COUNT\\space same\\else other\\fi",
    "\\ifnum-\\count=-COUNT\\space same\\else other\\fi",
    "\\unless\\ifnum\\count=COUNT\\space other\\else same\\fi",
    // ... and the numbers that only look like one
    "\\ifnum\\numexpr\\count+0=COUNT\\space same\\else other\\fi",
    "\\ifnum\\count0=COUNT0\\space same\\else other\\fi",
    "\\ifnum0\\count=COUNT\\space same\\else other\\fi",
    "\\ifnum\\count=\\count\\space\\else\\fi\\ifnum\\number\\count=COUNT\\space same\\else other\\fi",
    "\\ifodd\\count\\space odd\\else even\\fi",
    "\\ifcase\\numexpr\\count-COUNT\\relax zero\\or one\\fi",
    "\\ifdim\\count pt>COUNT pt more\\else less\\fi",
    // copies, by every kind of definition
    "{\\let\\copy\\count\\copy}",
    "{\\edef\\copy{\\count}\\copy}",
    "{\\expandafter\\def\\expandafter\\copy\\expandafter{\\count}\\copy}",
    "{\\count255=\\count\\relax\\the\\count255}",
    "{\\toks0=\\expandafter{\\count}\\the\\toks0}",
    "\\romannumeral\\count\\relax",
    "\\expandafter\\meaning\\csname @abspage@last\\endcsname",
    "\\def\\want{COUNT}\\ifx\\count\\want same\\else other\\fi",
    "\\pdfstrcmp{\\count}{COUNT}",
    "\\setbox0\\hbox{\\count}\\unhbox0",
    "\\hbox to \\count pt{x\\hfil x}",
    // the label's page, through macros' arguments and expansion
    "\\pageref{late}",
    "\\ifcsname r@late\\endcsname\\expandafter\\expandafter\\expandafter\\@secondoftwo\
     \\csname r@late\\endcsname\\fi",
    "\\write-1{\\late}\\expandafter\\detokenize\\expandafter{\\late}",
    "\\expandafter\\ifx\\csname r@late\\endcsname\\relax none\\else\\late\\fi",
];

/// AUX-SHIFT: no read of a changed `.aux` entry goes unseen
/// ([`AUX_READS`]): a page is added after the pages that read, and taken out
/// again, with a keystroke between, and every compile equals scratch runs;
/// each page that reads is a barrier. The page count grows a digit.
#[test]
fn every_read_of_a_changed_aux_entry_is_seen() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // two documents, so that each has 98 pages (and not 99: a hundredth
    // page makes the `.aux` a byte longer, and after a first compile that
    // found no `.aux` a change of its size starts the pass from the format)
    for (part, reads) in AUX_READS.chunks(AUX_READS.len().div_ceil(2)).enumerate() {
        let doc = |edit: bool, key: bool| {
            let mut s =
                String::from("\\documentclass{article}\n\\begin{document}\n\\makeatletter\n");
            for p in 1..=98 {
                s.push_str(&para(p, if p == 5 && key { "ipsum" } else { "lorem" }));
                if let Some(r) = (p >= 10 && p % 4 == 2)
                    .then(|| reads.get((p - 10) / 4))
                    .flatten()
                {
                    // (`\count` stands for the kernel's name for the count:
                    // `\count255` is the register)
                    let r = r
                        .replace("\\count255", "\\COUNTER")
                        .replace("\\count", "\\@abspage@last")
                        .replace("\\COUNTER", "\\count255")
                        .replace("COUNT", "98")
                        .replace("\\late", "\\csname r@late\\endcsname");
                    s.push_str(&format!("Here: {r}.\n\n"));
                }
                if p == 90 && edit {
                    s.push_str("\\newpage\\null\n");
                }
                if p == 95 {
                    s.push_str("Late\\label{late}.\n\n");
                }
                if p < 98 {
                    s.push_str("\\newpage\n");
                }
            }
            s.push_str("\\end{document}\n");
            s
        };
        let dir = e.dir.join(format!("auxreads-{part}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, AUX_SHIFT);
        for _ in 0..3 {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc(false, false))],
                "settle",
            );
        }
        for (edit, key, what) in [
            (true, false, "a page added"),
            (true, true, "a keystroke"),
            (false, true, "the page taken out"),
            (false, false, "the keystroke back"),
        ] {
            let what = format!("{what} (part {part})");
            let text = doc(edit, key);
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], &what);
            if what.contains("keystroke") {
                continue;
            }
            let recon = reconverged(&r);
            for (k, read) in reads.iter().enumerate() {
                let b = 10 + 4 * k;
                assert!(
                    recon
                        .iter()
                        .any(|&(from, to)| from < b && (to >= b || to == 0)),
                    "{what}: page {b} was kept over {read}: {r}"
                );
            }
        }
    }
}

/// AUX-SHIFT with the packages that read the `.aux` their own way, in
/// `\include`d files with their own `.aux`: a page added in the second
/// chapter moves the labels the first one refers to (hyperref's anchors,
/// cleveref, varioref, nameref, lastpage, a `\ref` in a heading and in a
/// caption, the lists), the contents come at the end too, and the
/// bibliography's keys are read from the `.aux`. Every compile, with
/// keystrokes between, equals scratch runs.
#[test]
fn packages_that_read_the_aux_equal_scratch_runs() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let main = "\\documentclass[openany]{book}\n\\usepackage{lastpage}\n\\usepackage{varioref}\n\
                \\usepackage{hyperref}\n\\usepackage{cleveref}\n\\begin{document}\n\
                \\tableofcontents\n\\include{ch1}\n\\include{ch2}\n\\include{ch3}\n\
                \\begin{thebibliography}{9}\n\\bibitem{one} The first.\n\\bibitem[Two]{two} The \
                second.\n\\end{thebibliography}\n\\listoffigures\n\\end{document}\n";
    let pages = |from: usize, to: usize| -> String {
        (from..to)
            .map(|i| para(i, "lorem") + "\\newpage\n")
            .collect()
    };
    let ch1 = |key: bool| {
        format!(
            "\\chapter{{One}}\n{}{}\\newpage\n\\section{{See \\ref{{sec:late}} on \
             \\pageref{{sec:late}}}}\n{}\\begin{{figure}}[h]x\\caption{{As in \
             \\cref{{sec:late}}}}\\end{{figure}}\n\\newpage\n\\Cref{{sec:late}}, \
             \\cpageref{{sec:late}}.\n\\newpage\n{}\\vref{{sec:late}} and \
             \\vpageref{{fig:late}}.\n\\newpage\n{}\\autoref{{sec:late}}, \
             \\nameref{{sec:late}}, \\cite{{one,two}}.\n\\newpage\n{}Of \
             \\pageref{{LastPage}} pages.\n\\newpage\n{}",
            pages(1, 4),
            para(4, if key { "ipsum" } else { "lorem" }),
            pages(5, 8),
            pages(8, 11),
            pages(11, 14),
            pages(14, 17),
            pages(17, 20)
        )
    };
    let ch2 = |edit: bool, title: &str| {
        format!(
            "\\chapter{{Two}}\n{}{}{}\\section{{{title}}}\\label{{sec:late}}\n{}\
             \\begin{{figure}}[h]y\\caption{{Late}}\\label{{fig:late}}\\end{{figure}}\n{}",
            pages(20, 25),
            if edit {
                "\\newpage\\null\\newpage\n"
            } else {
                ""
            },
            pages(25, 27),
            para(27, "lorem"),
            pages(28, 31)
        )
    };
    let ch3 = format!("\\chapter{{Three}}\n{}", pages(31, 40));
    let dir = e.dir.join("auxshift-packages");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start_env(&e, &dir, AUX_SHIFT);
    for (edit, key, title, what) in [
        (false, false, "Late", "settle"),
        (false, false, "Late", "settle"),
        (true, false, "Late", "a page added"),
        (true, true, "Late", "a keystroke"),
        (true, true, "Later", "the title of the section"),
        (false, true, "Later", "the page taken out"),
        (false, false, "Later", "the keystroke back"),
        (true, false, "Late", "the page and the title"),
        (false, false, "Late", "both back"),
    ] {
        let (one, two) = (ch1(key), ch2(edit, title));
        let files = [
            ("doc.tex", main),
            ("ch1.tex", one.as_str()),
            ("ch2.tex", two.as_str()),
            ("ch3.tex", ch3.as_str()),
        ];
        compile_and_check(&e, &mut h, &dir, &files, what);
    }
}

/// `a_run_converges_again_after_a_barrier`'s document with an index: as
/// `renumber_doc(edit, Later::Link)`, with an index entry on every page
/// (page 3's changed by the edit) and makeindex run on page 30.
fn recon_index_doc(edit: bool) -> String {
    let dest = "\\pdfdest num 7 xyz\\pdfdest num 9 xyz\n";
    let mut s = String::from(
        "\\pdfobjcompresslevel=0\n\\documentclass{article}\n\\usepackage{makeidx}\n\\makeindex\n\
         \\begin{document}\n",
    );
    for p in 1..=40 {
        if p == 3 && edit {
            s.push_str(dest);
        }
        if p == 4 {
            s.push_str("\\pdfdest num 8 xyz\n");
        }
        s.push_str(&para(p, "lorem"));
        let entry = match p {
            3 if edit => "beta".to_string(),
            3 => "alpha".to_string(),
            _ => format!("term{}", p % 7),
        };
        // (the entries before the `.idx` closes on page 30)
        if p < 30 {
            s.push_str(&format!("Indexed\\index{{{entry}}}.\n\n"));
        }
        if p == 20 {
            s.push_str("A \\pdfstartlink goto num 7 link\\pdfendlink.\n\n");
        }
        if p == 2 && !edit {
            s.push_str(dest);
        }
        if p == 30 {
            s.push_str(
                "\\makeatletter\\immediate\\closeout\\@indexfile\\makeatother\n\
                 \\immediate\\write18{makeindex -q doc.idx}\n\\printindex\n\\onecolumn\n",
            );
        }
        s.push_str("\\newpage\n");
    }
    s.push_str("\\end{document}\n");
    s
}

/// RECONVERGE (#2834, `Session::reconverge_from`): after a convergence
/// whose old run meets a barrier later, the run goes on live from the old
/// run's last page before the barrier and tests convergence again with the
/// old run's later pages. Three documents, each edited on page 3 and then
/// moved back:
///
/// * `renumber_doc`'s `Link`: the edit renumbers two destinations, and
///   page 20 links to one of them by number (the barrier: its annotation
///   holds the number). Past page 20 the old run touches neither again.
/// * `regshift_doc`'s `Typeset`: the edit shifts a picture counter, and
///   page 20 typesets it. Past page 20 the counter is shifted again, and
///   the names made from it before the barrier (page 6's `\keep`) hold
///   other digits in the new run's state than in the old run's later ones.
/// * `regshift_doc`'s `Copy`: as `Typeset`, but page 20 typesets the names.
/// * `recon_index_doc`: as `Link`, and the edit changes page 3's index
///   entry, which a makeindex run reads on page 30 (a `\write18`, the
///   engine's own). The bytes the run before the barrier wrote to the
///   `.idx` lie before the restart point of the run after it, which
///   converges on page 21 or so: the makeindex run is a barrier still
///   (`Obs::recon_dirty`), or the old run's index would be kept.
///
/// Each run converges again past page 20 and before the end, and every
/// compile equals scratch runs. (`FLASHTEX_RECONVERGE=0` turns it off: the
/// run goes on live from the barrier to the end.)
#[test]
fn a_run_converges_again_after_a_barrier() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // (each pair: the page the run went on live from, and the page it
    // converged at again, 0 if it did not)
    let reconverged = |r: &str| -> Vec<(usize, usize)> {
        let key = "\"reconverged\":[";
        let Some(at) = r.find(key) else {
            return vec![];
        };
        let rest = &r[at + key.len()..];
        let body = &rest[..rest.find("]]").map_or(0, |i| i + 1)];
        body.split("],")
            .filter_map(|p| {
                let p = p.trim_matches(|c| c == '[' || c == ']');
                let (a, b) = p.split_once(',')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            })
            .collect()
    };
    for case in ["index", "link", "typeset", "copy"] {
        let (doc, last): (Box<dyn Fn(bool) -> String>, usize) = match case {
            "index" => (Box::new(recon_index_doc), 44),
            "link" => (Box::new(|edit| renumber_doc(edit, Later::Link)), 40),
            "typeset" => (
                Box::new(|edit| regshift_doc(edit, RegLater::Typeset, false)),
                24,
            ),
            _ => (
                Box::new(|edit| regshift_doc(edit, RegLater::Copy, false)),
                24,
            ),
        };
        let dir = e.dir.join(format!("reconverge-{case}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, UNTIMED);
        for _ in 0..2 {
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(false))], "settle");
        }
        for (edit, what) in [(true, "the edit"), (false, "moved back")] {
            let what = format!("{what} ({case})");
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(edit))], &what);
            let again = reconverged(&r);
            assert!(
                again
                    .iter()
                    .any(|&(from, at)| from < 20 && at > 20 && at < last),
                "{what}: no convergence past page 20: {r}"
            );
        }
    }
}

/// RECONVERGE: a follow-up pass converges again after a barrier when the
/// output directory is an absolute path outside the project, as the app's
/// is. The edit on page 30 changes the `.toc`, which decides whether page 2
/// or page 3 places two destinations: the second pass starts at page 1,
/// renumbers them, and page 20 links to one by its number (the barrier). The
/// `.toc`'s old content was kept for files in the project only, so its change
/// had no known place, and the pass typeset the document to its end.
#[test]
fn a_follow_up_pass_converges_again_beside_the_project() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |edit: bool| {
        let mut s = String::from(
            "\\pdfobjcompresslevel=0\n\\documentclass{article}\n\\pdftrailerid{}\n\
             \\begin{document}\n\\gdef\\where{2}\\tableofcontents\n",
        );
        for p in 1..=40 {
            if p == 2 || p == 3 {
                s.push_str(&format!(
                    "\\ifnum\\where={p} \\pdfdest num 7 xyz\\pdfdest num 9 xyz\\fi\n"
                ));
            }
            if p == 4 {
                s.push_str("\\gdef\\where{0}\\pdfdest num 8 xyz\n");
            }
            s.push_str(&para(p, "lorem"));
            if p == 20 {
                s.push_str("A \\pdfstartlink goto num 7 link\\pdfendlink.\n\n");
            }
            if p == 30 {
                let on = if edit { 3 } else { 2 };
                s.push_str(&format!(
                    "\\addtocontents{{toc}}{{\\protect\\gdef\\protect\\where{{{on}}}}}\n"
                ));
            }
            s.push_str("\\newpage\n");
        }
        s + "\\end{document}\n"
    };
    let root = e.dir.join("again-beside");
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("src");
    for d in [&dir, &root.join("out")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let mut h = Host::start_engine(&e, &dir, &[], &[&out_flag(&root)], UNTIMED, Stdio::null());
    for (edit, what) in [
        (false, "settle"),
        (false, "settle again"),
        (true, "the edit"),
        (false, "moved back"),
        (true, "the edit again"),
    ] {
        std::fs::write(dir.join("doc.tex"), doc(edit)).unwrap();
        let r = beside_and_check(&e, &mut h, &root, what);
        if what.starts_with("settle") {
            continue;
        }
        let n = typeset_pages(&r);
        assert!(
            r.contains("\"reconverged\":[[19,21]]") && n < 20,
            "{what}: {n} pages typeset: {r}"
        );
    }
}

/// RECONVERGE: a run after a barrier that newer work stops holds the edit's
/// pages from before the barrier. Whatever comes next (the edit undone,
/// changed again before or after the barrier, nothing more), and when that
/// run is stopped too, the compile that ends equals scratch runs: the
/// document as it was before the edit does not come back with the edit's
/// pages in it.
#[test]
fn a_run_stopped_after_a_barrier_is_not_taken_back() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // (page 20 reads the clock, or runs a command, which every run does
    // again; the edit adds a line to page 3)
    fn barrier(edit: bool, what: &str) -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for p in 1..=30 {
            s.push_str(&para(p, "lorem"));
            if p == 3 && edit {
                s.push_str("A line more.\n\n");
            }
            if p == 20 {
                s.push_str(what);
            }
            s.push_str("\\newpage\n");
        }
        s + "\\end{document}\n"
    }
    type Doc = fn(bool) -> String;
    // (page 5 reads what page 9 wrote the pass before, so the edit takes a
    // second pass, which rejoins the first one after page 5)
    fn second_pass(edit: bool) -> String {
        let made = if edit { "more here" } else { "here" };
        barrier(edit, "\\ifnum\\pdfelapsedtime<0 Never.\\fi\n\n")
            .replace(
                &para(5, "lorem"),
                &format!(
                    "{}\\InputIfFileExists{{made.tex}}{{}}{{}}\n\n",
                    para(5, "lorem")
                ),
            )
            .replace(
                &para(9, "lorem"),
                &format!(
                    "{}\\newwrite\\W\\immediate\\openout\\W=made.tex \
                     \\immediate\\write\\W{{Made {made}.}}\\immediate\\closeout\\W\n\n",
                    para(9, "lorem")
                ),
            )
    }
    // (how often each case below is tried, and the pass stopped)
    let docs: [(&str, usize, usize, Doc); 5] = [
        ("index", 2, 1, recon_index_doc),
        ("link", 1, 1, |edit| renumber_doc(edit, Later::Link)),
        ("clock", 1, 1, |edit| {
            barrier(edit, "\\ifnum\\pdfelapsedtime<0 Never.\\fi\n\n")
        }),
        ("command", 1, 1, |edit| {
            barrier(edit, "\\immediate\\write18{kpsewhich no-such-file.xyz}\n\n")
        }),
        ("second pass", 1, 2, second_pass),
    ];
    let mut wrong = vec![];
    for (name, rounds, pass, doc) in docs {
        let (base, first) = (doc(false), doc(true));
        let on = |t: &str, p: usize, word: &str| {
            let was = para(p, "lorem");
            assert!(t.contains(&was), "{name}: page {p}");
            t.replacen(&was, &para(p, word), 1)
        };
        // (the texts typed after the stop, each but the last stopped too)
        let nexts = [
            ("undone", vec![base.clone()]),
            ("changed again", vec![on(&first, 3, "ipsum dolor")]),
            ("undone, later", vec![base.clone()]),
            ("page 26 changed", vec![on(&first, 26, "ipsum dolor")]),
            ("nothing more", vec![first.clone()]),
            (
                "changed again, stopped, undone",
                vec![on(&first, 3, "ipsum dolor"), base.clone()],
            ),
            (
                "undone, stopped, done again",
                vec![base.clone(), first.clone()],
            ),
            (
                "changed twice, stopped twice",
                vec![
                    on(&first, 3, "ipsum dolor"),
                    on(&first, 3, "ipsum"),
                    on(&base, 5, "ipsum"),
                ],
            ),
        ];
        // (the stop points: those of the run before the barrier come first,
        // and those after it are gone through again when they run out)
        let (mut hits, mut nth, mut past) = (0, 0, None);
        while pass > 1 || hits < rounds * nexts.len() {
            nth += 1;
            let dir = e
                .dir
                .join(format!("recon-stop-{}-{nth}", name.replace(' ', "-")));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut h = Host::start_env(&e, &dir, UNTIMED);
            for _ in 0..2 {
                compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], "settle");
            }
            let reference = dir.with_extension("ref");
            copy_dir(&dir, &reference);
            std::fs::write(dir.join("doc.tex"), &first).unwrap();
            let r = h.cmd(&format!("compile-interrupt {pass} 1 {nth}"));
            if field(&r, "paused") != "true" {
                // (the report does not say where a later pass was stopped:
                // the edit is undone after each of its stops)
                if pass > 1 {
                    assert!(hits > 10, "{name}: {hits} stops");
                    break;
                }
                nth = past.expect("no stop after the barrier") - 1;
                continue;
            }
            // (stopped before it converged after the barrier)
            if pass == 1 && !r.contains(",0]") {
                continue;
            }
            past = past.or(Some(nth));
            let (what, texts) = &nexts[if pass == 1 { hits % nexts.len() } else { 0 }];
            hits += 1;
            let what = format!("{name}, stop {nth}, {what}");
            // (before the next run's first page, and after it)
            let at = ["1 0", "1 1 2"][usize::from(hits > nexts.len())];
            let (last, stopped) = texts.split_last().unwrap();
            for text in stopped {
                std::fs::write(dir.join("doc.tex"), text).unwrap();
                let r = h.cmd(&format!("compile-interrupt {at}"));
                assert_eq!(field(&r, "paused"), "true", "{what}: not stopped: {r}");
            }
            std::fs::write(dir.join("doc.tex"), last).unwrap();
            std::fs::write(reference.join("doc.tex"), last).unwrap();
            let r2 = h.cmd("compile");
            // (every case is tried, to tell which of them are wrong)
            let check = std::panic::AssertUnwindSafe(|| {
                check_against(&e, &dir, &reference, &r2, &what);
                compile_and_check(&e, &mut h, &dir, &[], &what);
                compile_and_check(&e, &mut h, &dir, &[("doc.tex", &base)], &what);
            });
            if std::panic::catch_unwind(check).is_err() {
                wrong.push(format!("{what}: {}", field(&r2, "mode")));
            }
        }
    }
    assert!(wrong.is_empty(), "wrong: {wrong:#?}");
}

/// RECONVERGE: a run after a barrier that newer work stops, and that goes
/// on later (`finish`), moves the definition sites no further than one
/// that does not stop: the first jump of the pass moved them already. The
/// edit on page 3 adds a line, `\bodydef` is defined on page 10 (kept from
/// the old run), the link on page 20 is the barrier; the run after it is
/// stopped and continued. A later compile from page 35 meets an error in
/// `\bodydef`, whose trace names its definition: its line in the file.
#[test]
fn a_stopped_run_after_a_barrier_moves_the_definitions_once() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |edit: bool, late: &str| {
        let dest = "\\pdfdest num 7 xyz\\pdfdest num 9 xyz\n";
        let mut s =
            String::from("\\pdfobjcompresslevel=0\n\\documentclass{article}\n\\begin{document}\n");
        for p in 1..=40 {
            if p == 3 && edit {
                s.push_str(dest);
                s.push_str("%\n");
            }
            if p == 4 {
                s.push_str("\\pdfdest num 8 xyz\n");
            }
            s.push_str(&para(p, if p == 35 { late } else { "lorem" }));
            if p == 10 {
                s.push_str("\\def\\bodydef{\\bodynothere y}\n");
            }
            if p == 20 {
                s.push_str("A \\pdfstartlink goto num 7 link\\pdfendlink.\n\n");
            }
            if p == 36 {
                s.push_str("A body \\bodydef{} use.\n\n");
            }
            if p == 2 && !edit {
                s.push_str(dest);
            }
            s.push_str("\\newpage\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    let def_line = |h: &mut Host| -> Option<i64> {
        // (not `cmd`: the diagnostics hold `"error"`)
        let d = h.answer("diagnostics");
        let at = d.find("bodydef")?;
        let rest = &d[at..];
        let def = rest.find("\"def\":")?;
        let rest = &rest[def..];
        let l = rest.find("\"line\":")? + "\"line\":".len();
        let rest = &rest[l..];
        rest[..rest.find([',', '}'])?].parse().ok()
    };
    let line_of = |d: &str| {
        d.lines()
            .position(|l| l.contains("\\def\\bodydef"))
            .unwrap() as i64
            + 1
    };
    // (stopped at the NTH stop point after its first page: the first ones
    // are the run's before the barrier, then the one after it)
    let mut hit = false;
    for nth in 1..=60 {
        let dir = e.dir.join(format!("recon-defs-{nth}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = Host::start_env(&e, &dir, UNTIMED);
        for _ in 0..2 {
            compile_and_check(
                &e,
                &mut h,
                &dir,
                &[("doc.tex", &doc(false, "lorem"))],
                "settle",
            );
        }
        std::fs::write(dir.join("doc.tex"), doc(true, "lorem")).unwrap();
        let r = h.cmd(&format!("compile-interrupt 1 1 {nth}"));
        if field(&r, "paused") != "true" {
            break;
        }
        // (the run after the barrier was stopped: it did not converge yet)
        if !r.contains("\"reconverged\":[[19,0]") {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        hit = true;
        let r = h.cmd("finish");
        assert_ne!(field(&r, "converged_at"), "null", "{r}");
        let late = doc(true, "ipsum");
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &late)], "late edit");
        assert_eq!(
            def_line(&mut h),
            Some(line_of(&late)),
            "the definition site"
        );
        break;
    }
    assert!(hit, "no stop inside the run after the barrier");
}

/// #2834: pdfTeX's `g` (pdftex.web §620, "current glue specification") is
/// the shipping's scratch: every page leaves the last glue spec it shipped
/// there. Each page's footer here ends in `\hskip\myskip`, so `g` holds the
/// register's spec, and the edit sets the register again to the same value
/// on page 3: a new spec at another address, equal to the old one. The
/// states then differ in `g` alone, on every later page. With `g` dead
/// (`incr::dead_word`) the edit and its revert converge on the next test;
/// without, neither converges. Every compile equals scratch runs.
#[test]
fn the_last_glue_spec_shipped_does_not_hold_convergence_back() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let doc = |edit: bool| {
        let mut s = String::from(
            "\\documentclass{article}\n\\newskip\\myskip \\myskip=3pt plus 1pt\n\
             \\pagestyle{empty}\n\\makeatletter\\def\\@oddfoot{\\hskip\\myskip}\\makeatother\n\
             \\begin{document}\n",
        );
        for p in 1..=12 {
            s.push_str(&para(p, "lorem"));
            if p == 3 {
                if edit {
                    s.push_str("\\myskip=3pt plus 1pt\\relax ");
                }
                s.push_str("Page three.\n\n");
            }
            s.push_str("\\newpage\n");
        }
        s.push_str("\\end{document}\n");
        s
    };
    let dir = e.dir.join("last-glue-spec");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = Host::start_env(&e, &dir, UNTIMED);
    for _ in 0..2 {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(false))], "settle");
    }
    for (edit, what) in [(true, "the register set again"), (false, "back")] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(edit))], what);
        let at: usize = field(&r, "converged_at")
            .parse()
            .unwrap_or_else(|_| panic!("{what}: no convergence: {r}"));
        assert!(at <= 5, "{what}: converged late: {r}");
    }
}

/// BOX-MEMO spans (BOX-MEMO.md §19.4) in the host, with a timed checkpoint
/// asked for at every input line (`FLASHTEX_TIMED_S` near 0; 20 ms by
/// default, which a tikz-cd diagram often takes). A timed checkpoint taken
/// inside a span takes the line-shift journal's entries, after which the
/// span cannot tell its own and is abandoned (`LineShift`); verified, a span
/// whose recording saw no checkpoint then disagreed with the guard that let
/// its replay through ("normal path not pure after the guard passed:
/// LineShift", every run on the PC at the letters typed after "that is
/// constant" in fixtures/real-world/tikzcd-shaded-notes). The host now holds
/// a timed checkpoint back until the span ends. Only the spans are offered
/// (`FLASHTEX_BOXMEMO_NAMES` empty), so the statistics' verified calls are the
/// spans': at least one, none abandoned for `LineShift`. In verification mode with
/// `FLASHTEX_BOXMEMO_VERIFY_FAIL` a difference ends the host (status 3), so
/// every compile must report, and equal scratch runs.
#[test]
fn spans_hold_timed_checkpoints_back() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/real-world/tikzcd-shaded-notes/main.tex");
    let Ok(src) = std::fs::read_to_string(&fixture) else {
        eprintln!("skipped: no {}", fixture.display());
        return;
    };
    let dir = e.dir.join("spans-timed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let at = src.find("that is constant").unwrap() + "that is constant".len();
    let typed = format!("{}x{}", &src[..at], &src[at..]);
    let stats = dir.with_extension("stats");
    let _ = std::fs::remove_file(&stats);
    let stats_s = stats.to_string_lossy().into_owned();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_TIMED_S", "0.0000001"),
            ("FLASHTEX_BOXMEMO", "verify"),
            ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
            ("FLASHTEX_BOXMEMO_SPANS", "tikzcd"),
            ("FLASHTEX_BOXMEMO_NAMES", ""),
            ("FLASHTEX_BOXMEMO_STATS", &stats_s),
        ],
    );
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &src)], "settle");
        assert!(r.contains("\"mode\""), "settle: {r}");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for k in 0..3 {
        for (what, text) in [("typed", &typed), ("reverted", &src)] {
            let what = format!("key {k} {what}");
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", text)], &what);
            assert!(
                r.contains("\"mode\""),
                "{what}: the host ended (a verification difference?): {r}"
            );
        }
    }
    drop(h);
    // (written where each compile's window closes, `boxmemo::record_window`)
    let s = std::fs::read_to_string(&stats).unwrap_or_default();
    let stat = |key: &str| -> u64 {
        s.lines()
            .find_map(|l| {
                let l = l.trim().trim_end_matches(',');
                let (k, v) = l.split_once(':')?;
                (k.trim().trim_matches('"') == key).then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0)
    };
    // (verification mode counts an admitted replay as `verified`)
    assert!(stat("verified") >= 1, "no span replayed:\n{s}");
    assert_eq!(stat("LineShift"), 0, "{s}");
    assert_eq!(stat("verify_differences"), 0, "{s}");
}

/// (lane AUDIT-SPANS, #2219; fixed on main by #2272, whose test is the
/// registered-macro case) A font number names a font only in its timeline: an
/// edit's restore takes the fonts loaded after the checkpoint away, and the
/// re-run may load another font at the same number. BOX-MEMO keys a call's
/// fonts by number (`cur_font` in K2, a `\font` identifier's meaning in K3)
/// and their arrays by the font version, which named only the changes made
/// to loaded fonts (`\hyphenchar` & co.), not which font was loaded: NFSS's
/// `\hyphenchar\font=45` on cmsl10 and on cmss10 at the same number reached
/// the same version, and the two have the same interword glue (the fonts of
/// a replay's nodes key theirs). Here a picture in `\slshape` (cmsl10, first
/// used there) is recorded and replayed in edits' windows; the family then
/// becomes `\sffamily` (cmss10, loaded at cmsl10's number), every other key
/// equal, and the sans picture must not be the slanted one replayed.
#[test]
fn a_font_loaded_at_another_fonts_number_is_another_font() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("font-identity");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let before: String = (0..12).map(|i| para(i, "alpha")).collect();
    let after: String = (12..30).map(|i| para(i, "beta")).collect();
    // (no space inside the picture: an interword glue keys its font's glue;
    // a picture before, so that LaTeX's hooks for `pic` exist before the
    // edits' restore points: a control sequence a call makes keys the hash;
    // an environment after the font switch, which leaves `\reserved@a` the
    // same: NFSS leaves the font's identifier there, which K3 would see)
    let doc = |shape: &str, word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newenvironment{{pic}}{{\\setbox0\\hbox\\bgroup}}{{\\egroup\\box0 }}\n\
             \\newenvironment{{nil}}{{}}{{}}\n\
             \\begin{{document}}\n\\begin{{pic}}x\\end{{pic}}\n{before}Some {word} text.\n\n\
             {{{shape} A\\begin{{nil}}\\end{{nil}}\n\\begin{{pic}}Hello\\end{{pic}} end.}}\n\n{after}\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("stats");
    let _ = std::fs::remove_file(&stats);
    let stats_s = stats.to_string_lossy().into_owned();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "on"),
            ("FLASHTEX_BOXMEMO_SPANS", "pic"),
            ("FLASHTEX_BOXMEMO_NAMES", ""),
            ("FLASHTEX_BOXMEMO_STATS", &stats_s),
        ],
    );
    let slanted = doc("\\slshape", "plain");
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &slanted)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    // edits before the picture: their windows record it, then replay it
    for word in ["plainx", "plain", "plainx", "plain"] {
        let text = doc("\\slshape", word);
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text)], word);
    }
    let s = std::fs::read_to_string(&stats).unwrap_or_default();
    let hits = s
        .lines()
        .find_map(|l| {
            let (k, v) = l.trim().trim_end_matches(',').split_once(':')?;
            (k.trim().trim_matches('"') == "hits").then(|| v.trim().parse::<u64>().ok())?
        })
        .unwrap_or(0);
    assert!(hits >= 1, "the slanted picture never replayed:\n{s}");
    // the family changed: cmss10 at cmsl10's number
    let sans = doc("\\sffamily", "plain");
    compile_and_check(&e, &mut h, &dir, &[("doc.tex", &sans)], "sans");
}

/// BOX-MEMO.md §19.17: a picture on a page after the edited one. The host
/// typesets the pages after the edited page again until the run converges,
/// and here it never does (the edit's `\gdef` holds to the end), so the
/// picture is typeset at every keystroke with the same state. The window
/// closed at the edited page, so it was never recorded (`span_outside`) and
/// never replayed; spans are now recorded in that tail too. Verified
/// (`FLASHTEX_BOXMEMO=verify`, `VERIFY_FAIL`: a difference ends the host),
/// every compile compared with scratch runs.
#[test]
fn spans_after_the_edited_page_are_recorded_and_replayed() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("spans-tail");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let before: String = (0..6).map(|i| para(i, "alpha")).collect();
    let after: String = (12..30).map(|i| para(i, "beta")).collect();
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newenvironment{{pic}}{{\\setbox0\\hbox\\bgroup}}{{\\egroup\\box0 }}\n\
             \\begin{{document}}\n\\begin{{pic}}x\\end{{pic}}\n{before}\\gdef\\word{{{word}}}Some {word} text.\n\
             \\newpage\nA \\begin{{pic}}Hello\\end{{pic}} end.\n\n{after}\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("stats");
    let _ = std::fs::remove_file(&stats);
    let stats_s = stats.to_string_lossy().into_owned();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "verify"),
            ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
            ("FLASHTEX_BOXMEMO_SPANS", "pic"),
            ("FLASHTEX_BOXMEMO_NAMES", ""),
            ("FLASHTEX_BOXMEMO_STATS", &stats_s),
        ],
    );
    let first = doc("plain");
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for word in ["plainx", "plain", "plainx", "plain"] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], word);
        assert!(
            r.contains("\"mode\""),
            "{word}: the host ended (a verification difference?): {r}"
        );
    }
    drop(h);
    let s = std::fs::read_to_string(&stats).unwrap_or_default();
    let stat = |key: &str| -> u64 {
        s.lines()
            .find_map(|l| {
                let (k, v) = l.trim().trim_end_matches(',').split_once(':')?;
                (k.trim().trim_matches('"') == key).then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0)
    };
    // (verification mode counts an admitted replay as `verified`; only the
    // spans are offered)
    assert!(
        stat("verified") >= 2,
        "the picture after the edited page never replayed:\n{s}"
    );
    assert_eq!(stat("verify_differences"), 0, "{s}");
}

/// #2870's case for a file that the stopped compile's own edit had changed
/// already: one compile edits `doc.tex` near its start and `part.tex`
/// (`\input` at the end) near its start, and is stopped before it opens
/// `part.tex`. While it is stopped, `part.tex` is edited again far below
/// the first edit. The next compile continues the stopped run (nothing it
/// has read changed). `finish` adds `part.tex` to what changed, but the
/// convergence test found the first edit for it and checked the offsets
/// against that edit alone, so a convergence inside `part.tex`, between
/// the two edits, kept the old run's pages after it, with the old text of
/// the second edit.
#[test]
fn a_continued_run_keeps_no_old_page_after_a_second_edit_of_an_edited_file() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("continued-second-edit");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let doc = |w: &str| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for i in 0..60 {
            s.push_str(&para(i, if i == 2 { w } else { "lorem" }));
        }
        s.push_str("\\input{part}\n\\end{document}\n");
        s
    };
    let part = |a: &str, b: &str| -> String {
        (100..300)
            .map(|i| {
                para(
                    i,
                    match i {
                        105 => a,
                        250 => b,
                        _ => "lorem",
                    },
                )
            })
            .collect()
    };
    std::fs::write(dir.join("part.tex"), part("lorem", "lorem")).unwrap();
    let mut h = Host::start(&e, &dir);
    for k in 0..4 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc("lorem"))], "settle");
        if r.contains("\"mode\":\"unchanged\"") || k == 3 {
            break;
        }
    }
    std::fs::write(dir.join("doc.tex"), doc("lorme")).unwrap();
    std::fs::write(dir.join("part.tex"), part("lorme", "lorem")).unwrap();
    let r = h.cmd("compile-interrupt 1 2");
    assert!(r.contains("\"preempted\":true"), "not stopped: {r}");
    std::fs::write(dir.join("part.tex"), part("lorme", "dolor")).unwrap();
    let reference = dir.with_extension("ref");
    copy_dir(&dir, &reference);
    let r2 = h.cmd("compile");
    check_against(
        &e,
        &dir,
        &reference,
        &r2,
        "the second edit made while stopped",
    );
}

/// A picture that leaves a box in a register it assigned globally
/// (pgfplots' `\global\setbox` of its axis' parts, BOX-MEMO.md §19.18) was
/// never replayed: `GlobalBox`, then `Doomed`. Its box is now kept by value
/// and assigned again, globally, at the end of the replay; the text after the
/// first picture copies it and reads its width, the text after the second
/// consumes it. Verified
/// (`FLASHTEX_BOXMEMO=verify`, `VERIFY_FAIL`: a difference ends the host),
/// every compile compared with scratch runs.
#[test]
fn a_box_a_picture_leaves_in_a_register_globally_is_replayed() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("spans-global-box");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let after: String = (12..20).map(|i| para(i, "beta")).collect();
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newbox\\gb\n\
             \\newenvironment{{pic}}{{\\setbox0\\hbox\\bgroup}}\
             {{\\global\\setbox\\gb\\hbox{{G\\vrule width 2pt}}\\egroup\\box0 }}\n\
             \\begin{{document}}\nSome {word} text.\n\n\
             A \\begin{{pic}}Hello\\end{{pic}} then \\copy\\gb\\ and \\the\\wd\\gb.\n\n\
             B \\begin{{pic}}Again\\end{{pic}} \\box\\gb.\n\n{after}\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("stats");
    let _ = std::fs::remove_file(&stats);
    let stats_s = stats.to_string_lossy().into_owned();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "verify"),
            ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
            ("FLASHTEX_BOXMEMO_SPANS", "pic"),
            ("FLASHTEX_BOXMEMO_NAMES", ""),
            ("FLASHTEX_BOXMEMO_STATS", &stats_s),
        ],
    );
    let first = doc("plain");
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for word in ["plainx", "plain", "plainx", "plain"] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], word);
        assert!(
            r.contains("\"mode\""),
            "{word}: the host ended (a verification difference?): {r}"
        );
    }
    drop(h);
    let s = std::fs::read_to_string(&stats).unwrap_or_default();
    let stat = |key: &str| -> u64 {
        s.lines()
            .find_map(|l| {
                let (k, v) = l.trim().trim_end_matches(',').split_once(':')?;
                (k.trim().trim_matches('"') == key).then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0)
    };
    // (verification mode counts an admitted replay as `verified`; only the
    // spans are offered)
    assert!(
        stat("span_verified") >= 4,
        "the pictures that leave a global box never replayed:\n{s}"
    );
    // (every compared replay ends by assigning the box kept by value)
    assert_eq!(stat("span_verified_boxes"), stat("span_verified"), "{s}");
    assert_eq!(stat("GlobalBox"), 0, "{s}");
    assert_eq!(stat("verify_differences"), 0, "{s}");
}

/// A picture that copies a box it did not make into a box it then drops
/// (pgfplots measures a label with amsmath's `\Mathstrutbox@` copied in it,
/// BOX-MEMO.md §19.6) was never replayed: the copy was in neither its output
/// nor its boxes (`Hole`). A freed copy is now left out: the replay has
/// nothing to make again. Verified
/// (`FLASHTEX_BOXMEMO=verify`, `VERIFY_FAIL`: a difference ends the host),
/// every compile compared with scratch runs.
#[test]
fn a_picture_that_drops_a_copy_of_a_foreign_box_is_replayed() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("spans-dropped-copy");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let after: String = (12..20).map(|i| para(i, "beta")).collect();
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newbox\\fb \\setbox\\fb\\hbox{{\\vrule height 8pt depth 3pt}}\n\
             \\newenvironment{{pic}}{{\\setbox0\\hbox\\bgroup}}\
             {{\\setbox2\\hbox{{\\copy\\fb x}}\\kern\\wd2\\egroup\\box0 }}\n\
             \\begin{{document}}\nSome {word} text.\n\n\
             A \\begin{{pic}}Hello\\end{{pic}} then.\n\n\
             B \\begin{{pic}}Again\\end{{pic}} \\copy\\fb.\n\n{after}\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("stats");
    let _ = std::fs::remove_file(&stats);
    let stats_s = stats.to_string_lossy().into_owned();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "verify"),
            ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
            ("FLASHTEX_BOXMEMO_SPANS", "pic"),
            ("FLASHTEX_BOXMEMO_NAMES", ""),
            ("FLASHTEX_BOXMEMO_STATS", &stats_s),
        ],
    );
    let first = doc("plain");
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for word in ["plainx", "plain", "plainx", "plain"] {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], word);
        assert!(
            r.contains("\"mode\""),
            "{word}: the host ended (a verification difference?): {r}"
        );
    }
    drop(h);
    let s = std::fs::read_to_string(&stats).unwrap_or_default();
    let stat = |key: &str| -> u64 {
        s.lines()
            .find_map(|l| {
                let (k, v) = l.trim().trim_end_matches(',').split_once(':')?;
                (k.trim().trim_matches('"') == key).then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0)
    };
    // (verification mode counts an admitted replay as `verified`; only the
    // spans are offered)
    assert!(
        stat("verified") >= 4,
        "the pictures that drop a copy never replayed:\n{s}"
    );
    assert_eq!(stat("Hole"), 0, "{s}");
    assert_eq!(stat("verify_differences"), 0, "{s}");
}

/// The address gap (BOX-MEMO.md §19.6): a picture frees its copy of a
/// foreign box through `free_node`, not `flush_node_list`. `pic` copies the
/// box into a register and `\unhbox`es it, which moves the list out and
/// frees the box node (tex.web §1110); the next box node of that size, its
/// `\hbox{y}`, takes the copy's address, so the output's box there was
/// taken for the copy and the replay put a copy of the foreign box in its
/// place (the PDF differed from a scratch run). `pim` puts the copy in a
/// formula, where `rebox` frees it (§715) for the wider limit; the copy was
/// then in no output (`Hole`). Each compile after the first replays all
/// four pictures, in `on` mode; every compile is compared with scratch
/// runs.
#[test]
fn a_picture_whose_copy_of_a_foreign_box_frees_its_node_is_replayed() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("spans-freed-copy");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let after: String = (12..20).map(|i| para(i, "beta")).collect();
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newbox\\fb \\setbox\\fb\\hbox{{x}}\n\
             \\newenvironment{{pic}}{{\\setbox0\\hbox\\bgroup}}\
             {{\\setbox1\\copy\\fb \\unhbox1 \\hbox{{y}}\\egroup\\box0 }}\n\
             \\newenvironment{{pim}}{{\\setbox0\\hbox\\bgroup}}\
             {{$\\mathop{{\\copy\\fb}}\\limits^{{abc}}$\\egroup\\box0 }}\n\
             \\begin{{document}}\nSome {word} text $a$.\n\n\
             A \\begin{{pic}}Hello\\end{{pic}} then \\begin{{pim}}Mm\\end{{pim}}.\n\n\
             B \\begin{{pic}}Again\\end{{pic}} \\begin{{pim}}Nn\\end{{pim}} \\copy\\fb.\n\n\
             {after}\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("stats");
    let _ = std::fs::remove_file(&stats);
    let stats_s = stats.to_string_lossy().into_owned();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "on"),
            ("FLASHTEX_BOXMEMO_SPANS", "pic,pim"),
            ("FLASHTEX_BOXMEMO_NAMES", ""),
            ("FLASHTEX_BOXMEMO_STATS", &stats_s),
        ],
    );
    let first = doc("plain");
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for word in ["plainx", "plain", "plainx", "plain"] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], word);
    }
    drop(h);
    let s = std::fs::read_to_string(&stats).unwrap_or_default();
    let stat = |key: &str| -> u64 {
        s.lines()
            .find_map(|l| {
                let (k, v) = l.trim().trim_end_matches(',').split_once(':')?;
                (k.trim().trim_matches('"') == key).then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0)
    };
    assert!(
        stat("hits") >= 8,
        "the pictures that free a copy were not replayed:\n{s}"
    );
}

/// A picture whose recording's log grows past the bound on what one
/// recording may hold (`MAX_LOG_BYTES`, BOX-MEMO.md §19.18) is given up
/// there, as it is made (`Log`), not kept whole to its end; a small picture
/// beside it is still replayed, and every compile is the scratch one.
#[test]
fn a_picture_whose_log_outgrows_the_bound_is_given_up_as_it_is_made() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("spans-log-bound");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let after: String = (12..20).map(|i| para(i, "beta")).collect();
    // (each `\edef` logs a list of a thousand tokens, some 4 kB: twenty
    // thousand of them, undone by the group, compress to nothing but pass
    // the bound on the way)
    let body = "x".repeat(1000);
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\newcount\\nn \\def\\tk{{{body}}}\n\
             \\newenvironment{{pic}}{{\\setbox0\\hbox\\bgroup}}{{\\egroup\\box0 }}\n\
             \\newenvironment{{plot}}{{\\setbox0\\hbox\\bgroup\\begingroup\\nn=0 \
             \\loop\\edef\\bb{{\\tk}}\\advance\\nn 1 \\ifnum\\nn<20000 \\repeat\
             \\endgroup}}{{\\egroup\\box0 }}\n\
             \\begin{{document}}\nSome {word} text.\n\n\
             A \\begin{{pic}}Hello\\end{{pic}} then \\begin{{plot}}Big\\end{{plot}}.\n\n\
             {after}\\end{{document}}\n"
        )
    };
    let stats = dir.with_extension("stats");
    let _ = std::fs::remove_file(&stats);
    let stats_s = stats.to_string_lossy().into_owned();
    let mut h = Host::start_env(
        &e,
        &dir,
        &[
            ("FLASHTEX_BOXMEMO", "on"),
            ("FLASHTEX_BOXMEMO_SPANS", "pic,plot"),
            ("FLASHTEX_BOXMEMO_NAMES", ""),
            ("FLASHTEX_BOXMEMO_STATS", &stats_s),
        ],
    );
    let first = doc("plain");
    for _ in 0..3 {
        let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
        if r.contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for word in ["plainx", "plain", "plainx"] {
        compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], word);
    }
    drop(h);
    let s = std::fs::read_to_string(&stats).unwrap_or_default();
    let stat = |key: &str| -> u64 {
        s.lines()
            .find_map(|l| {
                let (k, v) = l.trim().trim_end_matches(',').split_once(':')?;
                (k.trim().trim_matches('"') == key).then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0)
    };
    assert!(
        stat("Log") >= 1,
        "the picture whose log outgrew the bound was not given up:\n{s}"
    );
    assert!(
        stat("hits") >= 2,
        "the small picture was not replayed:\n{s}"
    );
}

/// In the host a replay verification compares is a use of its entry, as
/// the replay is without verification (on the command line the full
/// verifier's own replay made it one): with `\measure`'s variants full,
/// the one made next drops the least recently used, and both runs keep
/// the variant just used again (BOX-MEMO.md §19.18: verification had kept
/// other entries than the run it checks, and recorded and missed more).
#[test]
fn verification_in_the_host_keeps_the_variants_a_run_without_it_keeps() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // (`MAX_VARIANTS`, 1024, of them; the first used again; one more; the
    // first again)
    let mut calls = String::new();
    for w in 0..1024 {
        calls += &format!("\\measure{{{w}sp}}\n");
    }
    calls += "\\measure{0sp}\\measure{1024sp}\\measure{0sp}\n";
    let doc = |word: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\def\\measure#1{{\\begingroup\\setbox0\\hbox{{\\vrule width #1}}\\endgroup}}\n\
             \\begin{{document}}\n{word}.\n{calls}\\end{{document}}\n"
        )
    };
    let run = |mode: &str| -> String {
        let dir = e.dir.join(format!("variants-lru-{mode}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let stats = dir.with_extension("stats");
        let _ = std::fs::remove_file(&stats);
        let stats_s = stats.to_string_lossy().into_owned();
        let mut h = Host::start_env(
            &e,
            &dir,
            &[
                ("FLASHTEX_BOXMEMO", mode),
                ("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1"),
                ("FLASHTEX_BOXMEMO_SPANS", ""),
                ("FLASHTEX_BOXMEMO_NAMES", "measure"),
                ("FLASHTEX_BOXMEMO_STATS", &stats_s),
            ],
        );
        let first = doc("Text");
        for _ in 0..3 {
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &first)], "settle");
            if r.contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        for word in ["Textx", "Text", "Textx"] {
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(word))], word);
        }
        drop(h);
        std::fs::read_to_string(&stats).unwrap_or_default()
    };
    let stat = |s: &str, key: &str| -> u64 {
        s.lines()
            .find_map(|l| {
                let (k, v) = l.trim().trim_end_matches(',').split_once(':')?;
                (k.trim().trim_matches('"') == key).then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0)
    };
    let (on, verify) = (run("on"), run("verify"));
    assert!(stat(&on, "hits") >= 2, "{on}");
    assert_eq!(stat(&verify, "verify_differences"), 0, "{verify}");
    assert_eq!(
        stat(&verify, "verified"),
        stat(&on, "hits"),
        "verification kept other variants than the run without it:\n{verify}\n{on}"
    );
}

/// `link(hold_head)` keeps the last template of the last alignment, here
/// the running head's table, set after `fire_up` last wrote the head: token
/// cells, whose source positions are those of the nodes that lay there
/// before. Dead between commands, but the comparison followed it: an edit
/// moved where the nodes lay, and pages after the edited one failed the test
/// one after another (with a display list, which has the positions).
#[test]
fn a_running_heads_template_on_a_scratch_head_does_not_hold_convergence() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let dir = e.dir.join("hold-head");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let chapter = |c: usize, edit: &str| -> String {
        let mut t = format!("\\chapter{{Chapter {c}}}\n");
        for i in 0..90 {
            let x = if c == 3 && i == 75 { edit } else { "" };
            t += &format!(
                "Chapter {c} paragraph {i} with{x} the word theta, and enough text to fill a few \
                 lines of the page so that the chapter ships several pages; math $a^{{{i}}}+b$ \
                 and $\\frac{{x}}{{{}}}$ more words to make it long enough.\n\n",
                i + 1
            );
        }
        t
    };
    let mut doc = String::from(
        "\\documentclass[openany]{book}\n\\usepackage{amsmath,fancyhdr}\n\\pagestyle{fancy}\n\
         \\fancyhead[L]{\\begin{tabular}{l@{ and }r}\\thepage&\\leftmark\\end{tabular}}\n\
         \\begin{document}\n\\tableofcontents\n",
    );
    for c in 1..=6 {
        doc += &format!("\\include{{ch{c}}}\n");
        std::fs::write(dir.join(format!("ch{c}.tex")), chapter(c, "")).unwrap();
    }
    doc += "\\end{document}\n";
    std::fs::write(dir.join("doc.tex"), &doc).unwrap();
    let list = e.dir.join("hold-head.dl");
    let mut vars = UNTIMED.to_vec();
    vars.push(("FLASHTEX_DISPLAY_LIST", list.to_str().unwrap()));
    let mut h = Host::start_env(&e, &dir, &vars);
    for _ in 0..5 {
        if h.cmd("compile").contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    for (edit, what) in [("x", "a letter"), ("", "the revert")] {
        std::fs::write(dir.join("ch3.tex"), chapter(3, edit)).unwrap();
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let r = h.cmd("compile");
        check_against(&e, &dir, &reference, &r, what);
        let restart: usize = field(&r, "restart_pages").parse().unwrap();
        let conv: usize = field(&r, "converged_at").parse().unwrap_or(usize::MAX);
        assert!(
            conv <= restart + 2,
            "{what}: converged after page {conv}, restarted after {restart}: {r}"
        );
    }
}

/// A book of four `\include`d chapters of several pages each, the second
/// `extra` pages longer, and the third's text.
fn attend_book(extra: usize) -> (Vec<(String, String)>, String) {
    let chapter = |c: usize| -> String {
        let mut t = format!("\\chapter{{Chapter {c}}}\n");
        for i in 0..90 {
            t += &format!(
                "Chapter {c} paragraph {i} with the word theta, and enough text to fill a few \
                 lines of the page so that the chapter ships several pages; math $a^{{{i}}}+b$ \
                 and more words to make it long enough.\n\n"
            );
        }
        if c == 2 {
            t += &"\\newpage One more page.\n\n".repeat(extra);
        }
        t
    };
    let doc =
        "\\documentclass[openany]{book}\n\\begin{document}\n\\tableofcontents\n\\include{ch1}\n\
               \\include{ch2}\n\\include{ch3}\n\\include{ch4}\n\\end{document}\n";
    let mut files: Vec<(String, String)> = (1..=4)
        .map(|c| (format!("ch{c}.tex"), chapter(c)))
        .collect();
    files.push(("doc.tex".into(), doc.into()));
    (files, chapter(3))
}

/// The host on `attend_book(extra)` in its own directory, settled, with a
/// closure that writes the third chapter, compiles and checks against
/// scratch runs.
fn attend_host(
    e: &Env,
    name: &str,
    extra: usize,
    extra_env: &[(&str, &str)],
) -> (Host, std::path::PathBuf, String) {
    let dir = e.dir.join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (files, ch3) = attend_book(extra);
    for (n, t) in &files {
        std::fs::write(dir.join(n), t).unwrap();
    }
    // (one page checkpoint in two but at the cursor, and none by the clock:
    // at shipouts and reads)
    let mut vars = vec![
        ("FLASHTEX_DENSE", "1"),
        ("FLASHTEX_FAR", "2"),
        ("FLASHTEX_SEGMENT_S", "1000"),
        ("FLASHTEX_TIMED_S", "0"),
    ];
    vars.extend(extra_env);
    let err = std::fs::File::create(dir.with_extension("err")).unwrap();
    let mut h = Host::start_full(e, &dir, &[], &vars, err.into());
    for _ in 0..5 {
        if h.cmd("compile").contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    (h, dir, ch3)
}

/// The third chapter becomes `text`: compile, and compare with scratch.
fn attend_edit(e: &Env, h: &mut Host, dir: &Path, text: &str, what: &str) -> String {
    std::fs::write(dir.join("ch3.tex"), text).unwrap();
    let reference = dir.with_extension("ref");
    copy_dir(dir, &reference);
    let r = h.cmd("compile");
    check_against(e, dir, &reference, &r, what);
    r
}

/// The first key in a chapter far from the last edit, where retention keeps
/// one page checkpoint in two: the comparison at `\include`'s read of the
/// chapter's size holds (it used to stop at the shipout before the read when
/// the run started a page earlier: 16 pages typeset for the first key in
/// *Infinite Descent*'s section on random variables, lane INF-FIRST), and
/// its run starts at the page checkpoint just before the read, kept for
/// either parity of the chapter's first page: from the page before, every
/// key in the chapter typeset that page too.
#[test]
fn a_far_revalidation_starts_at_the_page_before_the_read() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    for extra in 0..2 {
        let (mut h, dir, ch3) = attend_host(
            &e,
            &format!("reval-far-{extra}"),
            extra,
            &[("FLASHTEX_INCR_DEBUG", "1")],
        );
        let text = ch3.replacen("paragraph 75 with", "paragraph 75 withx", 1);
        let r = attend_edit(&e, &mut h, &dir, &text, "the first key");
        assert_eq!(field(&r, "revalidated"), "true", "extra {extra}: {r}");
        assert_eq!(
            field(&r, "revalidated_at_read"),
            "true",
            "extra {extra}: {r}"
        );
        // "revalidation window: restart C (page N), compare at C (a read
        // point after page N), ...": the window the comparison held in
        let log = std::fs::read_to_string(dir.with_extension("err")).unwrap();
        let held = log.split("revalidation at the read point").next().unwrap();
        let window = held.rsplit("revalidation window: ").next().unwrap();
        let page = |after: &str| -> usize {
            let at = window.find(after).unwrap_or_else(|| panic!("{window}")) + after.len();
            let digits = window[at..].split(')').next().unwrap();
            digits.parse().unwrap()
        };
        assert_eq!(
            page("(page "),
            page("(a read point after page "),
            "extra {extra}: {window}"
        );
    }
}

/// A label typed, the pass that takes up its `.aux` stopped before it ships a
/// page, and then a compile that finds nothing changed (a key typed and taken
/// back): that compile runs the pass. It took the `.aux` as the last run had
/// read it, was told that nothing changed, and left `??` where the reference
/// belongs until the next edit (lane WRONG-PAGES).
#[test]
fn an_unchanged_compile_runs_the_pass_a_stopped_one_owes() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let env = [("FLASHTEX_PROVISIONAL", "1")];
    // (stopped after pages too, the third chapter's `.aux` half written at
    // the last: those pages are owed, and the compile is not "unchanged")
    for (at, mode) in [
        ("2 0", "\"unchanged\""),
        ("2 3", "\"incremental\""),
        ("2 18", "\"incremental\""),
    ] {
        let name = format!("owed-pass-{}", at.replace(' ', "-"));
        let (mut h, dir, ch3) = attend_host(&e, &name, 0, &env);
        let reference = dir.with_extension("ref");
        copy_dir(&dir, &reference);
        let p = "Chapter 3 paragraph 9 with";
        let text = ch3.replacen(p, &format!("\\label{{p9}}Page \\pageref{{p9}}. {p}"), 1);
        for d in [&dir, &reference] {
            std::fs::write(d.join("ch3.tex"), &text).unwrap();
        }
        let r = h.cmd(&format!("compile-interrupt {at}"));
        assert!(r.contains("\"preempted\":true"), "not interrupted: {r}");
        let r = h.cmd("compile");
        assert_eq!(field(&r, "mode"), mode, "{at}: {r}");
        check_against(&e, &dir, &reference, &r, at);
        let aux = |d: &Path| std::fs::read_to_string(d.join("ch3.aux")).unwrap();
        assert_eq!(aux(&dir), aux(&reference), "{at}: ch3.aux");
    }
}

/// A key in a chapter while the pass that takes up its changed `.aux` runs:
/// the compile puts back the `.aux` files as the last complete run read them,
/// for a restart before `\include`, and then the comparison holds and it
/// starts at the key instead, the chapter's `.aux` open for output. The old
/// `.aux` went over what that stream had written, and a chapter's `.aux`
/// ended as the two spliced (lane WRONG-PAGES).
#[test]
fn a_restart_moved_into_a_chapter_keeps_what_its_aux_holds() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    // (stopped before the pass ships a page: a restart never moves past one)
    let env = [("FLASHTEX_PROVISIONAL", "1")];
    let (mut h, dir, ch3) = attend_host(&e, "reval-aux", 0, &env);
    let label = |t: &str, i: usize| {
        let p = format!("Chapter 3 paragraph {i} with");
        t.replacen(&p, &format!("\\label{{p{i}}}{p}"), 1)
    };
    let settled = (3..90).step_by(4).fold(ch3, |t, i| label(&t, i));
    attend_edit(&e, &mut h, &dir, &settled, "the labels");
    let reference = dir.with_extension("ref");
    let aux = |d: &Path| std::fs::read_to_string(d.join("ch3.aux")).unwrap();
    let mut text = label(&settled, 9);
    std::fs::write(dir.join("ch3.tex"), &text).unwrap();
    let r = h.cmd("compile-interrupt 2 0");
    assert!(r.contains("\"preempted\":true"), "not interrupted: {r}");
    let mut left = vec![aux(&dir)];
    for key in 0..2 {
        text = text.replacen("paragraph 75 with", "paragraph 75 withx", 1);
        std::fs::write(dir.join("ch3.tex"), &text).unwrap();
        let r = h.cmd("compile-interrupt 2 0");
        assert_eq!(field(&r, "provisional"), "true", "key {key}: {r}");
        assert_eq!(field(&r, "revalidated"), "true", "key {key}: {r}");
        left.push(aux(&dir));
    }
    std::fs::write(reference.join("ch3.tex"), &text).unwrap();
    let r = h.cmd("compile");
    check_against(&e, &dir, &reference, &r, "the last key");
    left.push(aux(&dir));
    // (the label and the keys move no other label: every compile's first
    // pass writes the settled `.aux`)
    for (k, a) in left.iter().enumerate() {
        assert_eq!(*a, aux(&reference), "ch3.aux after compile {k}");
    }
}

/// `Session::attend`: the place is typeset again with nothing changed, its
/// output stays, and the first key there restarts on its own page, not up to
/// two before. Newer work may stop it anywhere, or come after it.
#[test]
fn attending_a_place_prepares_its_first_key_and_changes_nothing() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let restart = |r: &str| -> (usize, bool) {
        (
            field(r, "restart_pages").parse().unwrap(),
            field(r, "restart_mid_page") == "true",
        )
    };
    let at = |t: &str| t.find("paragraph 75 with").unwrap() + "paragraph 75 with".len();
    let mut stopped = 0;
    // (0: not stopped)
    for k in [0usize, 1, 2, 3, 5, 9, 17] {
        let (mut h, dir, ch3) = attend_host(
            &e,
            &format!("attend-{k}"),
            1,
            &[("FLASHTEX_SEGMENT_S", "0")],
        );
        let state = dir_state(&dir);
        let pages = h.cmd("pages");
        let frames = |p: &str| -> Vec<String> {
            p.split("[\"")
                .skip(1)
                .map(|x| x.split('"').next().unwrap().to_string())
                .collect()
        };
        let r = if k == 0 {
            h.cmd(&format!("attend ch3.tex {}", at(&ch3)))
        } else {
            h.cmd(&format!("attend-stop ch3.tex {} {k}", at(&ch3)))
        };
        if k == 0 {
            assert!(r.contains("Prepared"), "{r}");
        }
        stopped += usize::from(r.contains("Stopped"));
        assert!(
            dir_state(&dir) == state,
            "stop {k}: the output changed: {r}"
        );
        assert_eq!(frames(&h.cmd("pages")), frames(&pages), "stop {k}: {r}");
        if k == 0 {
            // (there already: nothing to do)
            let r = h.cmd(&format!("attend ch3.tex {}", at(&ch3)));
            assert!(r.contains("Already"), "{r}");
        }
        let text = ch3.replacen("paragraph 75 with", "paragraph 75 withx", 1);
        let r = attend_edit(&e, &mut h, &dir, &text, &format!("stop {k}: the first key"));
        if k == 0 {
            assert!(restart(&r).1, "the first key restarts mid-page: {r}");
            assert_eq!(field(&r, "revalidated"), "true", "{r}");
        }
        // and an edit elsewhere, whose restart is before the place
        let text = text.replacen("paragraph 3 with", "paragraph 3 with a few more words", 1);
        attend_edit(
            &e,
            &mut h,
            &dir,
            &text,
            &format!("stop {k}: an edit before it"),
        );
    }
    assert!(stopped > 2, "newer work stopped {stopped} of them");
}

/// A place on a chapter's first page: the checkpoint after the page before it
/// is the chapter's read point, which is kept everywhere and is no sign that
/// the page has its own (`attend` said "Already" there and left the first key
/// as slow as before, 1,306 M instructions in *Infinite Descent*'s section on
/// inequalities).
#[test]
fn attending_a_chapters_first_page_prepares_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    for extra in 0..2 {
        let (mut h, dir, ch3) = attend_host(
            &e,
            &format!("attend-first-{extra}"),
            extra,
            &[("FLASHTEX_SEGMENT_S", "0")],
        );
        let at = ch3.find("paragraph 4 with").unwrap() + "paragraph 4 with".len();
        let r = h.cmd(&format!("attend ch3.tex {at}"));
        assert!(r.contains("Prepared"), "extra {extra}: {r}");
        let text = ch3.replacen("paragraph 4 with", "paragraph 4 withx", 1);
        let r = attend_edit(
            &e,
            &mut h,
            &dir,
            &text,
            &format!("extra {extra}: first key"),
        );
        assert_eq!(field(&r, "restart_mid_page"), "true", "extra {extra}: {r}");
    }
}

/// A caret in a file shorter than a page, read whole between two restart
/// points: with nothing changed the comparison holds past it too, and
/// `attend` went on to the document's last checkpoint and gave up ("no page
/// checkpoint after"; the exercise files of *Infinite Descent*).
#[test]
fn attending_a_file_shorter_than_a_page_prepares_it() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let (mut h, dir, ch3) = attend_host(&e, "attend-short", 1, &[("FLASHTEX_SEGMENT_S", "0")]);
    let short = "An exercise with the word theta.\n\nAnother one, as short.\n";
    std::fs::write(dir.join("short.tex"), short).unwrap();
    let text = ch3.replacen(
        "Chapter 3 paragraph 40 with",
        "\\input{short}\n\nChapter 3 paragraph 40 with",
        1,
    );
    assert_ne!(text, ch3);
    std::fs::write(dir.join("ch3.tex"), &text).unwrap();
    // (far from the place, and settled)
    for _ in 0..5 {
        if h.cmd("compile").contains("\"mode\":\"unchanged\"") {
            break;
        }
    }
    let ch1 = std::fs::read_to_string(dir.join("ch1.tex")).unwrap();
    std::fs::write(
        dir.join("ch1.tex"),
        ch1.replacen("paragraph 3 with", "paragraph 3 withx", 1),
    )
    .unwrap();
    h.cmd("compile");
    let at = short.find("theta").unwrap() + "theta".len();
    let r = h.cmd(&format!("attend short.tex {at}"));
    assert!(!r.contains("No("), "{r}");
    std::fs::write(dir.join("short.tex"), short.replacen("theta", "thetax", 1)).unwrap();
    attend_edit(&e, &mut h, &dir, &text, "the first key in the short file");
}

/// `attend` leaves the document as it was wherever it is stopped, also with a
/// barrier behind the place: a clock read or a command on page 20, which every
/// run before it must do again, one that repeats page 9 with nothing changed
/// too. It joined the old run up to the barrier, went on live from there and
/// was stopped with the old run gone: 22 of 30 pages, and the next compile
/// said "unchanged". Stopped while `\end{document}` ran again, after the last
/// convergence, it left the PDF and the log cut short, barrier or not. Then a
/// key at the place, one past the barrier, and edits that converge again after
/// a barrier (RECONVERGE, #2834), each behind a notice of its place (also one
/// stopped on the way): all equal scratch runs.
#[test]
fn attending_before_a_barrier_changes_nothing() {
    let Some(e) = env() else {
        common::no_texlive();
        return;
    };
    let vars = [
        ("FLASHTEX_DENSE", "1"),
        ("FLASHTEX_FAR", "2"),
        ("FLASHTEX_SEGMENT_S", "0"),
        ("FLASHTEX_TIMED_S", "0"),
    ];
    let host = |name: &str, doc: &str| -> (Host, std::path::PathBuf) {
        let dir = e.dir.join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("doc.tex"), doc).unwrap();
        let err = std::fs::File::create(dir.with_extension("err")).unwrap();
        let mut h = Host::start_full(&e, &dir, &[], &vars, err.into());
        for _ in 0..5 {
            if h.cmd("compile").contains("\"mode\":\"unchanged\"") {
                break;
            }
        }
        (h, dir)
    };
    // (a notice, whole or stopped at its `k`th question: the output stays)
    let notice = |h: &mut Host, dir: &Path, at: usize, k: usize, what: &str| -> String {
        // (`dir_state` leaves the PDF out)
        let all = || (dir_state(dir), std::fs::read(dir.join("doc.pdf")).unwrap());
        // (each page's hash, without its checkpoint)
        let frames = |p: String| -> Vec<String> {
            let of = |x: &str| x.split('"').next().unwrap().to_string();
            p.split("[\"").skip(1).map(of).collect()
        };
        let (state, pages) = (all(), frames(h.cmd("pages")));
        let r = if k == 0 {
            h.cmd(&format!("attend doc.tex {at}"))
        } else {
            h.cmd(&format!("attend-stop doc.tex {at} {k}"))
        };
        assert!(
            all() == state,
            "{what}: the output changed for a notice: {r}"
        );
        assert_eq!(frames(h.cmd("pages")), pages, "{what}: {r}");
        assert!(!r.contains("No("), "{what}: {r}");
        r
    };
    let page = |p: usize| -> String { format!("Page {p} of the document") };
    let text = |late: &str, key: usize| -> String {
        let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
        for p in 1..=30 {
            let x = if p == key { "x" } else { "" };
            s += &format!("{}{x}, with a word or two more.\n\n", page(p));
            if p == 20 {
                s += late;
            }
            s += "\\newpage\n";
        }
        s + "\\end{document}\n"
    };
    for (kind, late) in [
        ("none", ""),
        ("time", "Time \\the\\pdfelapsedtime.\n\n"),
        ("clock", "\\ifnum\\pdfelapsedtime<0 Never.\\fi\n\n"),
        (
            "command",
            "\\immediate\\write18{kpsewhich no-such-file.xyz}\n\n",
        ),
    ] {
        let doc = text(late, 0);
        let (mut h, dir) = host(&format!("attend-barrier-{kind}"), &doc);
        let at = |p: usize| doc.find(&page(p)).unwrap() + page(p).len();
        // (stopped at each of its questions in turn, until it asks no more)
        let (mut stops, mut k) = (0, 1);
        loop {
            // the cursor away from the place, or there is nothing to do
            for key in [28, 0] {
                std::fs::write(dir.join("doc.tex"), text(late, key)).unwrap();
                h.cmd("compile");
            }
            let what = format!("{kind}, stop {k}");
            let r = notice(&mut h, &dir, at(9), k, &what);
            let out = || (dir_state(&dir), std::fs::read(dir.join("doc.pdf")).unwrap());
            let before = out();
            let after = h.cmd("compile");
            // (every compile runs the command again, from its page on)
            if kind != "command" {
                assert_eq!(field(&after, "mode"), "\"unchanged\"", "{what}: {after}");
            }
            assert_eq!(field(&after, "pages"), "30", "{what}: {after}");
            assert!(
                out() == before,
                "{what}: the next compile changed the output"
            );
            if r.contains("Prepared") {
                break;
            }
            assert!(r.contains("Stopped"), "{what}: {r}");
            stops += 1;
            // (past a barrier it always stops: at its own limit)
            if k > 60 {
                break;
            }
            k += 1;
        }
        assert_eq!(k > 60, !late.is_empty(), "{kind}: {stops} stops");
        assert!(stops > 5, "{kind}: {stops} stops");
        if kind == "time" {
            continue; // (another time in every run)
        }
        for p in [9, 25, 9] {
            notice(&mut h, &dir, at(p), 0, kind);
            let what = format!("{kind}: a key on page {p}");
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text(late, p))], &what);
        }
        // A notice, whole or stopped, then a key there whose compile is
        // stopped (past the barrier too, the old run gone), then the undo:
        // the key's letter stayed on its page.
        let (mut past, mut n) = (0, 1);
        loop {
            for key in [28, 0] {
                std::fs::write(dir.join("doc.tex"), text(late, key)).unwrap();
                h.cmd("compile");
            }
            let what = format!("{kind}: notice, key stopped at {n}, undo");
            notice(&mut h, &dir, at(9), [0, 3][n % 2], &what);
            std::fs::write(dir.join("doc.tex"), text(late, 9)).unwrap();
            let r = h.cmd(&format!("compile-interrupt 1 0 {n}"));
            compile_and_check(&e, &mut h, &dir, &[("doc.tex", &text(late, 0))], &what);
            if !r.contains("\"preempted\":true") {
                break;
            }
            past += usize::from(field(&r, "rerun_from") != "null");
            n += 1;
            assert!(n < 80, "{what}: {r}");
        }
        assert_eq!(
            past > 2,
            !late.is_empty(),
            "{kind}: {past} of {n} past the barrier"
        );
    }
    for index in [true, false] {
        let doc = |edit: bool| {
            if index {
                recon_index_doc(edit)
            } else {
                renumber_doc(edit, Later::Link)
            }
        };
        let (mut h, dir) = host(&format!("attend-reconverge-{index}"), &doc(false));
        for (k, edit) in [(0, true), (0, false), (3, true), (0, false)] {
            let old = doc(!edit);
            // (page 3 starts after the second `\newpage`)
            let at = old.match_indices("\\newpage\n").nth(1).unwrap().0 + 20;
            let what = format!("index {index}, stop {k}, edit {edit}");
            notice(&mut h, &dir, at, k, &what);
            let r = compile_and_check(&e, &mut h, &dir, &[("doc.tex", &doc(edit))], &what);
            assert!(
                r.contains("\"reconverged\":[["),
                "{what}: no second convergence: {r}"
            );
        }
    }
}
