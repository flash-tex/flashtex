//! The unified engine host end to end, through the MIT client
//! (`flashtex_display_list::client`): `flashtex-host --socket` keeps one
//! resident, incremental engine (DESIGN.md §5.1–§5.4) and streams
//! `display-list-v3` pages (§6.1).
//!
//! For each document: open it (compile until the `.aux` is stable), holding
//! every page as an incremental client does (`"incremental": true`); then,
//! for each edit, send it in a `COMPILE` (`edits`, with the edited page as
//! the `viewport`) and receive the edited page first, the later pages
//! re-typeset or kept, `PAGES` saying which are current, and `DONE`. After
//! every edit, **every page the client holds must equal the page a
//! from-scratch compile of the same inputs gives** (a second host, which has
//! never seen the document, on a copy of the directory as the compile found
//! it): the same content hash, items, links and destinations, with each
//! source span resolved to its file (relative to the project) and line.
//!
//! The edits: a word replaced (no reflow; the run converges), a comment
//! line inserted (the output is the same but every later line moves: pages
//! kept from before the edit must follow their lines, `SOURCES`), and a
//! paragraph inserted (the rest of the document reflows and gains a page).
//! Documents: a generated 12-page article, and the hyperref-toc parity
//! fixture (links, destinations, a table of contents).
//!
//! Skips where there is no TeX Live (e.g. CI).
#![cfg(feature = "kpathsea")]

mod common;
// (what a client holds of a compile, and the random edit sequences: shared
// with the Unicode host's tests)
mod edit_fuzz;

use edit_fuzz::{compile, copy_dir, describe_difference, resolve, Outcome, View};

#[path = "host_incremental/damaged_stores.rs"]
mod damaged_stores;
#[path = "host_incremental/srcmap_audit.rs"]
mod srcmap_audit;
use flashtex_display_list::client::{Client, CompileRequest, Edit, Event};
use flashtex_display_list::json::Json;
use flashtex_display_list::page::{Item, Page};
use flashtex_engine::resolver::find_texlive_bin;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Host(Child, PathBuf);

impl Drop for Host {
    fn drop(&mut self) {
        // (cargo-llvm-cov: `SIGTERM` first, on which a coverage build
        // writes its profile, `host::crash`; a kill would lose it)
        #[cfg(coverage)]
        {
            let _ = Command::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(20) {
                if matches!(self.0.try_wait(), Ok(Some(_))) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_file(&self.1);
    }
}

fn pool() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool")
}

/// pdflatex.fmt made by this engine, once per test binary.
fn fmt_dir() -> PathBuf {
    static MADE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _once = MADE.lock().unwrap_or_else(|p| p.into_inner());
    // a directory of this process's own (common::fresh_dir), made once
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let fmt = DIR
        .get_or_init(|| common::fresh_dir("flashtex-host-fmt"))
        .clone();
    if fmt.join("pdflatex.fmt").is_file() {
        return fmt;
    }
    std::fs::create_dir_all(&fmt).unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
        .args([
            "-ini",
            "-jobname=pdflatex",
            "-progname=pdflatex",
            "-etex",
            "-translate-file=cp227.tcx",
            "pdflatex.ini",
        ])
        .current_dir(&fmt)
        .env("FLASHTEX_POOL", pool())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "building pdflatex.fmt failed");
    fmt
}

fn start_host(name: &str) -> Host {
    start_host_env(name, &[])
}

fn start_host_env(name: &str, env: &[(&str, &str)]) -> Host {
    start_host_lines(name, env, None)
}

/// [`start_host_env`], the host's later stdout lines sent to `lines` (its
/// `flashtex-host: {...}` notes: `saved_s1`, `no_s1`).
fn start_host_lines(
    name: &str,
    env: &[(&str, &str)],
    lines: Option<std::sync::mpsc::Sender<String>>,
) -> Host {
    start_host_args(name, &[], env, lines)
}

/// [`start_host_lines`] with more arguments.
fn start_host_args(
    name: &str,
    args: &[&str],
    env: &[(&str, &str)],
    lines: Option<std::sync::mpsc::Sender<String>>,
) -> Host {
    // Short: a Unix socket path must fit in sockaddr_un (104 bytes on macOS).
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sock = PathBuf::from(format!("/tmp/fth-{}-{n}-{name}.sock", std::process::id()));
    let mut child = Command::new(env!("CARGO_BIN_EXE_flashtex-host"))
        .args(["--socket", sock.to_str().unwrap()])
        .args(args)
        .env("FLASHTEX_POOL", pool())
        .env("FLASHTEX_FORMATS", fmt_dir())
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env_remove("FLASHTEX_S0_CACHE")
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        if out.read_line(&mut line).unwrap() == 0 {
            panic!("the host exited before listening");
        }
        if line.contains("listening") {
            break;
        }
    }
    // Keep draining the host's stdout (it may print more).
    std::thread::spawn(move || {
        for l in out.lines().map_while(Result::ok) {
            if let Some(tx) = &lines {
                let _ = tx.send(l);
            }
        }
    });
    Host(child, sock)
}

fn req(id: i64, root: &Path, out: &Path, main: &str) -> CompileRequest {
    let mut r = CompileRequest::new(id, root.to_str().unwrap(), main);
    r.output_dir = Some(out.to_str().unwrap().into());
    r.incremental = true;
    r
}

/// A copy of the project and output directories as they are now.
fn snapshot(base: &Path, proj: &Path, out: &Path, tag: &str) -> (PathBuf, PathBuf) {
    let (p2, o2) = (
        base.join(format!("proj{tag}")),
        base.join(format!("out{tag}")),
    );
    copy_dir(proj, &p2);
    copy_dir(out, &o2);
    (p2, o2)
}

/// Compile the copy `p2` (output `o2`) from scratch in the host at `sock`
/// (which has never seen it) and compare every page with `view`'s.
#[allow(clippy::too_many_arguments)]
fn compare_with_scratch(
    sock: &Path,
    view: &View,
    proj: &Path,
    out: &Path,
    p2: &Path,
    o2: &Path,
    main: &str,
    what: &str,
) {
    compare_with_scratch_job(sock, view, proj, out, p2, o2, main, None, what)
}

/// `compare_with_scratch` for a job with `includeonly` (a chapter focus).
#[allow(clippy::too_many_arguments)]
fn compare_with_scratch_job(
    sock: &Path,
    view: &View,
    proj: &Path,
    out: &Path,
    p2: &Path,
    o2: &Path,
    main: &str,
    includeonly: Option<Vec<String>>,
    what: &str,
) {
    let mut s = Client::connect(sock).unwrap();
    let mut sv = View::default();
    let mut rs = CompileRequest::new(1, p2.to_str().unwrap(), main);
    rs.output_dir = Some(o2.to_str().unwrap().into());
    rs.includeonly = includeonly;
    let so = compile(&mut s, &mut sv, &rs);
    assert_eq!(
        so.done.str_field("mode"),
        Some("cold"),
        "{what}: {}",
        so.done
    );
    assert_eq!(sv.count, view.count, "{what}: page count");
    assert_eq!(view.pages.len(), view.count, "{what}: pages missing");
    for i in 0..view.count as u32 {
        let a = resolve(view, i, proj, out);
        let b = resolve(&sv, i, p2, o2);
        if a != b {
            panic!(
                "{what}: page {i} differs from the scratch compile: {}",
                describe_difference(&a, &b)
            );
        }
    }
    let _ = s.bye();
}

/// The page whose glyphs come from line `line` of `main`, if only one.
fn page_of_line(view: &View, line: u32, main: &str) -> Option<u32> {
    let main = format!("/{main}");
    let pages: Vec<u32> = view
        .pages
        .iter()
        .filter(|(_, p)| {
            p.items.iter().any(|it| {
                matches!(it, Item::Span(s) if *s != 0
                    && view.spans.get(s).is_some_and(|&(f, l)| l == line
                        && view.files[&f].ends_with(&main)))
            })
        })
        .map(|(i, _)| *i)
        .collect();
    (pages.len() == 1).then(|| pages[0])
}

enum EditKind {
    /// Replace the word at the middle of the line by another as long.
    Word,
    /// Insert a comment line before the line.
    Comment,
    /// Insert a new paragraph before the line.
    Paragraph,
}

/// The first plain lower-case word (3 letters or more) after the middle
/// of `line`: its byte offset and the word.
fn middle_word(line: &str) -> Option<(usize, &str)> {
    let mut at = line.len() / 2;
    while !line.is_char_boundary(at) {
        at += 1;
    }
    loop {
        at += line[at..].find(' ')? + 1;
        let w = line[at..].split(' ').next().unwrap();
        if w.len() >= 3 && w.bytes().all(|c| c.is_ascii_lowercase()) {
            return Some((at, w));
        }
    }
}

/// Open `src` (a directory with `main`) in a resident host, make each edit
/// on a prose line of the page `at` pages into the document, and compare
/// every page held after each compile (and each compile that settles the
/// `.aux` after it) with a from-scratch compile. `strict`: also require a
/// clean document of 3 pages or more, every edit to find its line, and the
/// edited page first. Returns the number of compiles compared.
fn check_document(
    name: &str,
    src: &Path,
    main: &str,
    edits: &[(EditKind, f64)],
    strict: bool,
) -> usize {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return 0;
    }
    let base = common::fresh_dir(&format!("flashtex-host-incr-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    copy_dir(src, &proj);
    std::fs::create_dir_all(&out).unwrap();
    let host = start_host("a");
    let scratch = start_host("b");
    let mut c = Client::connect(&host.1).unwrap();
    assert_eq!(
        c.hello
            .get("version")
            .and_then(Json::as_array)
            .map(|v| v.to_vec()),
        Some(vec![Json::Int(3), Json::Int(2)])
    );
    let mut view = View::default();
    let mut id = 0;
    let mut compared = 0;
    // Open: compile until the .aux is stable.
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if strict {
            assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        }
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    if strict {
        assert!(view.count >= 3, "{name}: only {} pages", view.count);
    }
    assert_eq!(view.pages.len(), view.count, "{name}: pages missing");
    for (k, (kind, at)) in edits.iter().enumerate() {
        // A line whose glyphs are on one page, `at` into the document.
        let text = String::from_utf8_lossy(&std::fs::read(proj.join(main)).unwrap()).into_owned();
        let lines: Vec<&str> = text.split('\n').collect();
        let want = ((view.count as f64 * at) as u32).min((view.count as u32).max(1) - 1);
        let found = (1..=lines.len() as u32)
            .filter(|&l| {
                let t = lines[l as usize - 1];
                t.split(' ').count() > 6 && !t.trim_start().starts_with('%')
            })
            .filter(|&l| {
                !matches!(kind, EditKind::Word) || middle_word(lines[l as usize - 1]).is_some()
            })
            .filter_map(|l| page_of_line(&view, l, main).map(|p| (l, p)))
            .min_by_key(|&(_, p)| p.abs_diff(want));
        let Some((line, page)) = found else {
            assert!(!strict, "{name}: no prose line on one page");
            eprintln!("{name} edit {k}: no prose line on one page; skipped");
            continue;
        };
        let offset: usize = lines[..line as usize - 1].iter().map(|l| l.len() + 1).sum();
        let this = lines[line as usize - 1];
        let edit = match kind {
            EditKind::Word => {
                let (at, w) = middle_word(this).unwrap();
                Edit {
                    path: main.into(),
                    offset: (offset + at) as u64,
                    delete: w.len() as u64,
                    insert: "q".repeat(w.len()),
                }
            }
            EditKind::Comment => Edit {
                path: main.into(),
                offset: offset as u64,
                delete: 0,
                insert: "% a comment the output does not show\n".into(),
            },
            EditKind::Paragraph => Edit {
                path: main.into(),
                offset: offset as u64,
                delete: 0,
                insert: format!("{this}\n\n{this}\n\n"),
            },
        };
        // The directory as the compile will find it, for the scratch run.
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("{k}"));
        let mut t = std::fs::read(p2.join(main)).unwrap();
        let (a, d) = (edit.offset as usize, edit.delete as usize);
        t.splice(a..a + d, edit.insert.bytes());
        std::fs::write(p2.join(main), t).unwrap();

        id += 1;
        let mut r = req(id, &proj, &out, main);
        r.edits = vec![edit];
        r.viewport = Some(page);
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.started.get("keep").and_then(Json::as_bool), Some(true));
        // In page order: each pass goes forward; a later `.aux` pass
        // (DESIGN.md §5.5) sends the pages it typesets again from where it
        // restarts, which may be before the pages already sent (spec §6.4).
        let mut runs = vec![vec![]];
        for &i in &o.order {
            if runs.last().unwrap().last().is_some_and(|&l: &u32| i <= l) {
                runs.push(vec![]);
            }
            runs.last_mut().unwrap().push(i);
        }
        assert!(
            runs.len() <= 5,
            "{name} edit {k}: pages out of order: {:?}",
            o.order
        );
        // PAGES: all current at the end.
        let last = o.pages_msgs.last().expect("no PAGES");
        assert_eq!(last.get("complete").and_then(Json::as_bool), Some(true));
        assert_eq!(last.int_field("count"), Some(view.count as i64));
        let first = o.order.first().copied();
        if strict {
            assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
            assert_eq!(
                o.done.str_field("mode"),
                Some("incremental"),
                "{name} edit {k}: {}",
                o.done
            );
            // The edited page first: the run restarts at most one page before.
            let first = first.expect("no page re-sent");
            assert!(
                first == page || first + 1 == page,
                "{name} edit {k}: first page {first}, edited page {page}: {}",
                o.done
            );
            assert!(o.order.contains(&page), "the edited page was not re-sent");
            assert!(o.pages_msgs.len() >= 2, "no PAGES before the end");
        }
        eprintln!(
            "{name} edit {k}: first page {:?} (edited {page}) of {} after {:.1} ms; {}",
            first,
            view.count,
            o.first_page.map_or(0.0, |d| d.as_secs_f64() * 1e3),
            o.done
        );
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("{name} edit {k}"),
        );
        compared += 1;
        // Settle: the edit may have changed the .aux (page numbers); compile
        // until nothing changes, each compile compared with scratch too.
        for n in 0..4 {
            let (p2, o2) = snapshot(&base, &proj, &out, &format!("{k}s{n}"));
            id += 1;
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
            if strict {
                assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
            }
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
            eprintln!("{name} edit {k}, settling {n}: {}", o.done);
            compare_with_scratch(
                &scratch.1,
                &view,
                &proj,
                &out,
                &p2,
                &o2,
                main,
                &format!("{name} edit {k} settling {n}"),
            );
            compared += 1;
        }
    }
    let _ = c.bye();
    drop(host);
    drop(scratch);
    let _ = std::fs::remove_dir_all(&base);
    compared
}

/// A multi-pass fixture's `PASSES` file (`fixtures/multipass/<name>/`):
/// line 1 the fixed-point count, line 2 the command sequence as run in the
/// fixture's directory, `;`-separated (`pdflatex … main; bibtex main;
/// makeindex -s dots.ist main; …`). Each step's argv, without the leading
/// `VAR=value` assignments (the tests pin the same environment).
fn read_passes(d: &Path) -> Option<Vec<Vec<String>>> {
    let t = std::fs::read_to_string(d.join("PASSES")).ok()?;
    let line = t.lines().nth(1)?;
    let steps: Vec<Vec<String>> = line
        .split(';')
        .map(|s| {
            s.split_whitespace()
                .skip_while(|w| w.contains('=') && !w.starts_with('-'))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .collect();
    let known = |p: &str| matches!(p, "pdflatex" | "bibtex" | "makeindex");
    assert!(
        steps.iter().all(|s| known(&s[0])),
        "{}: a PASSES step this test cannot run: {steps:?}",
        d.display()
    );
    Some(steps)
}

/// Run a `PASSES` tool step (`bibtex`, `makeindex`) in `dir` with TeX
/// Live's program, as the fixture's sequence runs it.
fn run_tool(argv: &[String], dir: &Path) {
    let bin = find_texlive_bin().expect("TeX Live");
    let st = Command::new(bin.join(&argv[0]))
        .args(&argv[1..])
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    // bibtex exits 1 on warnings (a key the .bib lacks) and still writes
    // its .bbl; 2 or more is a fatal error, as is any makeindex failure
    let code = st.code().unwrap_or(-1);
    let last = argv.last().unwrap();
    let (ok, out) = if argv[0] == "bibtex" {
        (code == 0 || code == 1, format!("{last}.bbl"))
    } else {
        let stem = last.strip_suffix(".idx").unwrap_or(last);
        (code == 0, format!("{stem}.ind"))
    };
    assert!(
        ok && dir.join(&out).is_file(),
        "{argv:?} in {}: exit {code}, {out} {}",
        dir.display(),
        if dir.join(&out).is_file() {
            "written"
        } else {
            "missing"
        }
    );
}

/// A `pdflatex` step from scratch: this engine (`flashtex-initex` as
/// `pdftex`, the format this test built) with the step's arguments, in
/// `dir`; it must succeed and write the `.aux`.
fn run_engine(argv: &[String], dir: &Path) {
    let fmt = fmt_dir();
    let pdftex = fmt.join("pdftex");
    common::link_engine(Path::new(env!("CARGO_BIN_EXE_flashtex-initex")), &pdftex);
    let st = Command::new(&pdftex)
        .arg("-fmt=pdflatex")
        .args(&argv[1..])
        .current_dir(dir)
        .env("FLASHTEX_POOL", pool())
        .env("FLASHTEX_FORMATS", &fmt)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env_remove("FLASHTEX_S0_CACHE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    let job = argv.last().unwrap();
    let job = job.strip_suffix(".tex").unwrap_or(job);
    assert!(
        st.success() && dir.join(format!("{job}.aux")).is_file(),
        "{argv:?} in {}: {st}",
        dir.display()
    );
}

/// Every file of the directory with its contents, but the PDF and the
/// log (the pages are compared instead) and the tools' logs: the sources
/// (edited alike on both sides) and whatever the passes and the tools
/// write and read back (`.aux`, `.bbl`, `.ind`, `.toc`, a fixture's own
/// `.glsdef`, …).
fn pass_files(d: &Path) -> BTreeMap<String, Vec<u8>> {
    const SKIP: &[&str] = &["pdf", "log", "blg", "ilg"];
    std::fs::read_dir(d)
        .unwrap()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            !n.rsplit_once('.')
                .is_some_and(|(_, ext)| SKIP.contains(&ext))
        })
        .map(|n| {
            let b = std::fs::read(d.join(&n)).unwrap();
            (n, b)
        })
        .collect()
}

/// Soundness of multi-pass documents (lane P4-MULTIPASS; the fixtures of
/// #1306): open `src` in a resident host, following its `PASSES` (each
/// `pdflatex` a `COMPILE`, which runs the engine's own `.aux` passes; each
/// tool run in the directory as the sequence runs it), then compile until
/// nothing changes. Then for each single-character edit: the edited
/// `COMPILE`, the rest of the sequence again, and compiles until nothing
/// changes; and from scratch, on a clean copy of the edited sources, the
/// whole sequence with this engine, runs until the files repeat, and a
/// fresh host's compile of the result. Every page the client holds and
/// every file the passes write (`pass_files`) must be the from-scratch
/// result's. Returns the number of edits compared.
fn check_multipass(name: &str, src: &Path, steps: &[Vec<String>], ats: &[f64]) -> usize {
    let main = "main.tex";
    let base = common::fresh_dir(&format!("fth-mp-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    let proj = base.join("proj");
    copy_dir(src, &proj);
    let host = start_host("m");
    let scratch = start_host("n");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let mut compile_here = |c: &mut Client, view: &mut View, edits: Vec<Edit>, vp: Option<u32>| {
        id += 1;
        let mut r = req(id, &proj, &proj, main);
        r.edits = edits;
        r.viewport = vp;
        let o = compile(c, view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{name}: {}", o.done);
        o
    };
    // (compile until nothing changes: the engine's own passes settle the
    // `.aux` inside one compile, so this is one or two compiles)
    macro_rules! settle {
        () => {
            let mut settled = false;
            for _ in 0..5 {
                let o = compile_here(&mut c, &mut view, vec![], None);
                if o.done.str_field("mode") == Some("unchanged") {
                    settled = true;
                    break;
                }
            }
            assert!(settled, "{name}: the compiles did not settle");
        };
    }
    for s in steps {
        if s[0] == "pdflatex" {
            compile_here(&mut c, &mut view, vec![], None);
        } else {
            run_tool(s, &proj);
        }
    }
    settle!();
    assert!(view.count > 0, "{name}: no pages");
    let mut compared = 0;
    for (k, &at) in ats.iter().enumerate() {
        let text = String::from_utf8_lossy(&std::fs::read(proj.join(main)).unwrap()).into_owned();
        let (line, page) = edit_site(&view, &text, main, at, true)
            .unwrap_or_else(|| panic!("{name} edit {k}: no prose line on one page"));
        let lines: Vec<&str> = text.split('\n').collect();
        let offset: usize = lines[..line as usize - 1].iter().map(|l| l.len() + 1).sum();
        let (wat, w) = middle_word(lines[line as usize - 1]).unwrap();
        let ch = if w.starts_with('q') { "x" } else { "q" };
        let edit = Edit {
            path: main.into(),
            offset: (offset + wat) as u64,
            delete: 1,
            insert: ch.into(),
        };
        // from scratch: the fixture's sources, edited as the host's are
        let p2 = base.join(format!("scratch{k}"));
        copy_dir(src, &p2);
        std::fs::write(p2.join(main), std::fs::read(proj.join(main)).unwrap()).unwrap();
        let mut t = std::fs::read(p2.join(main)).unwrap();
        let a = edit.offset as usize;
        t.splice(a..a + 1, edit.insert.bytes());
        std::fs::write(p2.join(main), t).unwrap();
        // incremental: the edited compile, the rest of the sequence, settle
        let o = compile_here(&mut c, &mut view, vec![edit], Some(page));
        eprintln!("{name} edit {k} (line {line}, page {page}): {}", o.done);
        for s in &steps[1..] {
            if s[0] == "pdflatex" {
                compile_here(&mut c, &mut view, vec![], None);
            } else {
                run_tool(s, &proj);
            }
        }
        settle!();
        let pdflatex = steps.iter().find(|s| s[0] == "pdflatex").unwrap();
        for s in steps {
            if s[0] == "pdflatex" {
                run_engine(s, &p2);
            } else {
                run_tool(s, &p2);
            }
        }
        // to a fixed point: a run that changes nothing (an oscillating
        // document fails here)
        let mut last = pass_files(&p2);
        let mut fixed = false;
        for _ in 0..5 {
            run_engine(pdflatex, &p2);
            let now = pass_files(&p2);
            if now == last {
                fixed = true;
                break;
            }
            last = now;
        }
        assert!(
            fixed,
            "{name} edit {k}: the from-scratch runs reach no fixed point"
        );
        // (taken before the scratch host compiles `p2`)
        let fs = pass_files(&p2);
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &proj,
            &p2,
            &p2,
            main,
            &format!("{name} edit {k}"),
        );
        // the scratch host's pages are of that fixed point: its compile
        // left the files as they were
        assert!(
            pass_files(&p2) == fs,
            "{name} edit {k}: the scratch host's compile changed the fixed point's files"
        );
        let fi = pass_files(&proj);
        let differ: Vec<&String> = fi
            .keys()
            .chain(fs.keys())
            .filter(|n| fi.get(*n) != fs.get(*n))
            .collect();
        assert!(
            differ.is_empty(),
            "{name} edit {k}: files differ from the from-scratch sequence: {differ:?}"
        );
        compared += 1;
    }
    let _ = c.bye();
    drop(host);
    drop(scratch);
    let _ = std::fs::remove_dir_all(&base);
    compared
}

/// A line of `text` (of `main`) whose glyphs are all on one page, nearest
/// to `at` of the way into the document: with `word`, one that has a
/// middle word to edit. (line, page)
fn edit_site(view: &View, text: &str, main: &str, at: f64, word: bool) -> Option<(u32, u32)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let want = ((view.count as f64 * at) as u32).min((view.count as u32).max(1) - 1);
    (1..=lines.len() as u32)
        .filter(|&l| {
            let t = lines[l as usize - 1];
            t.split(' ').count() > 6 && !t.trim_start().starts_with('%')
        })
        .filter(|&l| !word || middle_word(lines[l as usize - 1]).is_some())
        .filter_map(|l| page_of_line(view, l, main).map(|p| (l, p)))
        .min_by_key(|&(_, p)| p.abs_diff(want))
}

/// A host whose dates come from its clock, as the app's do: no
/// `SOURCE_DATE_EPOCH` or `FORCE_SOURCE_DATE`, the clock injected
/// (`FLASHTEX_PIN_CLOCK`, seconds) and the time zone UTC.
fn start_host_at_clock(name: &str, env: &[(&str, &str)], clock: i64) -> Host {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sock = PathBuf::from(format!("/tmp/fthc-{}-{n}-{name}.sock", std::process::id()));
    let mut child = Command::new(env!("CARGO_BIN_EXE_flashtex-host"))
        .args(["--socket", sock.to_str().unwrap()])
        .env("FLASHTEX_POOL", pool())
        .env("FLASHTEX_FORMATS", fmt_dir())
        .env_remove("SOURCE_DATE_EPOCH")
        .env_remove("FORCE_SOURCE_DATE")
        .env_remove("FLASHTEX_S0_CACHE")
        .env("FLASHTEX_PIN_CLOCK", format!("{clock}.0"))
        .env("TZ", "UTC")
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        if out.read_line(&mut line).unwrap() == 0 {
            panic!("the host exited before listening");
        }
        if line.contains("listening") {
            break;
        }
    }
    std::thread::spawn(move || for _ in out.lines() {});
    Host(child, sock)
}

/// DESIGN.md §13 (2026-11-01): a stored S₀ holds its day's `\today` (every
/// LaTeX run reads the date before S₀, expl3's constants at `\everyjob`), so
/// a reopen uses it only on the same calendar day. A document with `\today`
/// in its body, its S₀ stored at noon: reopened an hour later it opens S₀
/// and equals a scratch compile then; reopened the next day it compiles
/// from the format and shows the new date, as a scratch compile that day.
#[test]
fn a_persisted_s0_is_used_only_on_its_own_day() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s0-day");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    for d in [&proj, &out] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(
        proj.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\nToday is \\today.\n\\end{document}\n",
    )
    .unwrap();
    let env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    // 2020-09-13 12:26:40 UTC
    let t0 = 1_600_000_000;
    {
        let host = start_host_at_clock("da", &env, t0);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        for id in 1..=4 {
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        while !stored(&cache, "s0") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = c.bye();
    }
    assert!(stored(&cache, "s0"), "no S0 was stored");
    for (case, at, opened) in [
        ("an hour later", t0 + 3600, true),
        ("the next day", t0 + 86_400, false),
    ] {
        let host = start_host_at_clock("db", &env, at);
        let scratch = start_host_at_clock("ds", &[], at);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
        assert_eq!(
            o.done.str_field("mode") == Some("open"),
            opened,
            "{case}: {}",
            o.done
        );
        if !opened {
            let e = o.done.str_field("s0_error").unwrap_or_default();
            assert!(
                e.contains("another day"),
                "{case}: refused for another reason: {e:?}"
            );
        }
        for id in 2..=4 {
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("x{at}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", case);
        let _ = c.bye();
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// A deterministic article of about `pages` pages: one paragraph per line.
fn article(pages: usize) -> String {
    const WORDS: &[&str] = &[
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
        "ex",
        "ea",
        "commodo",
        "consequat",
    ];
    let mut x: u64 = 12345;
    let mut next = move || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as usize
    };
    let mut s = String::from(
        "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\n\\section{Start}\n\n",
    );
    for k in 0..pages * 5 {
        if k % 9 == 8 {
            s.push_str(&format!("\\section{{Part {}}}\n\n", k / 9 + 1));
        }
        let n = 90 + next() % 30;
        let mut w: Vec<String> = (0..n)
            .map(|_| WORDS[next() % WORDS.len()].to_string())
            .collect();
        w[0] = format!("{}{}", w[0][..1].to_uppercase(), &w[0][1..]);
        let mid = n / 2;
        w[mid] = format!("{} with $x_{{{}}}^2+\\frac{{a}}{{b}}$", w[mid], k % 17);
        s.push_str(&w.join(" "));
        s.push_str(".\n\n");
        if k % 6 == 5 {
            s.push_str(&format!(
                "\\begin{{equation}}\n  y_{{{k}}} = \\sum_{{i=1}}^n c_i\n\\end{{equation}}\n\n"
            ));
        }
    }
    s.push_str("\\end{document}\n");
    s
}

/// The `progress-v1` heartbeat (incr::Session::set_progress) is told at
/// every page and segment checkpoint of every run. It must change nothing
/// the engine typesets: a client that accepted it, through a cold compile
/// and an edit's incremental compile, holds exactly the pages a scratch
/// compile (a client without it) gets; and only a client that accepted it
/// receives `PROGRESS`.
#[test]
fn the_progress_heartbeat_changes_no_page() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("progress");
    let base = common::fresh_dir("flashtex-host-progress");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let text = article(12);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let mut c =
        Client::connect_accepting(&host.1, &[flashtex_display_list::PROGRESS_CAPABILITY]).unwrap();
    let mut view = View::default();
    let first = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert!(
        first.progress > 0,
        "PROGRESS while typesetting: {}",
        first.done
    );
    // It names the file TeX reads (the innermost `\input`). (Integration
    // of #1551/#1684: a pass's first heartbeat now comes at its first
    // checkpoint in the preamble -- a `Point::PreambleLine` after a
    // package, or the `.aux` anchor -- so on this short document, done in
    // under 250 ms a pass, it may name the class or the `.aux`, not main.tex.)
    assert!(
        !first.progress_files.is_empty()
            && first
                .progress_files
                .iter()
                .all(|f| Path::new(f).is_file() || proj.join(f).is_file()),
        "PROGRESS names the file: {:?}",
        first.progress_files
    );
    // An edit near the middle: an incremental compile, with the heartbeat.
    let at = text.len() / 2;
    let at = (at..text.len())
        .find(|&i| text.as_bytes()[i] == b' ')
        .unwrap();
    let mut r2 = req(2, &proj, &out, "main.tex");
    r2.edits.push(Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete: 0,
        insert: " inserted".into(),
    });
    let edited = compile(&mut c, &mut view, &r2);
    assert_eq!(
        edited.done.str_field("mode"),
        Some("incremental"),
        "the edit compiles incrementally: {}",
        edited.done
    );
    assert!(
        edited.progress > 0,
        "PROGRESS in the incremental compile: {}",
        edited.done
    );
    let mut now = text.clone();
    now.insert_str(at, " inserted");
    std::fs::write(proj.join("main.tex"), &now).unwrap();
    let (p2, o2) = snapshot(&base, &proj, &out, "scratch");
    compare_with_scratch(
        &host.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "with the progress heartbeat",
    );
    // A client that did not accept progress-v1 gets none.
    let mut plain = Client::connect(&host.1).unwrap();
    let mut pv = View::default();
    let o = compile(&mut plain, &mut pv, &req(3, &p2, &o2, "main.tex"));
    assert_eq!(o.progress, 0, "no PROGRESS without progress-v1");
    let _ = c.bye();
    let _ = plain.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// `span-shift-v1` (spec §5.3.1): a comment line inserted near the top of a
/// 40-page article moves every later span. A client that accepts it gets
/// one `SPAN_SHIFT` and holds the very spans a client sent every moved span
/// in `SOURCES` holds (another host, the same edits), and its pages resolve
/// as a from-scratch compile's.
#[test]
fn a_span_shift_client_holds_the_spans_a_full_resend_gives() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let text = article(40);
    let at = text
        .find("\\begin{document}")
        .map(|i| i + "\\begin{document}\n".len())
        .unwrap();
    let mut views = vec![];
    for (tag, accept) in [
        ("full", &[][..]),
        (
            "shifted",
            &[flashtex_display_list::SPAN_SHIFT_CAPABILITY][..],
        ),
    ] {
        let host = start_host(&format!("span-shift-{tag}"));
        let base = common::fresh_dir(&format!("flashtex-host-span-shift-{tag}"));
        let (proj, out) = (base.join("proj"), base.join("out"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(proj.join("main.tex"), &text).unwrap();
        let mut c = Client::connect_accepting(&host.1, accept).unwrap();
        let mut view = View::default();
        compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
        let held = view.spans.len();
        let mut r2 = req(2, &proj, &out, "main.tex");
        r2.edits.push(Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: "% a comment line near the top\n".into(),
        });
        let o = compile(&mut c, &mut view, &r2);
        assert_eq!(
            o.done.str_field("mode"),
            Some("incremental"),
            "{tag}: {}",
            o.done
        );
        if accept.is_empty() {
            assert_eq!(o.span_shifts, 0, "no SPAN_SHIFT without span-shift-v1");
            assert!(
                o.declared * 2 > held,
                "{tag}: every later span re-declared ({} of {held})",
                o.declared
            );
        } else {
            assert_eq!(o.span_shifts, 1, "{tag}: one shift");
            assert!(
                o.declared * 20 < held,
                "{tag}: {} of {held} spans re-declared",
                o.declared
            );
        }
        let mut now = text.clone();
        now.insert_str(at, "% a comment line near the top\n");
        std::fs::write(proj.join("main.tex"), &now).unwrap();
        let (p2, o2) = snapshot(&base, &proj, &out, "scratch");
        compare_with_scratch(&host.1, &view, &proj, &out, &p2, &o2, "main.tex", tag);
        let rel: BTreeMap<u32, (String, u32)> = view
            .spans
            .iter()
            .map(|(&s, &(f, l))| {
                let p = view.files.get(&f).cloned().unwrap_or_default();
                // (by name: each host has its own project directory)
                let p = Path::new(&p)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or(p);
                (s, (p, l))
            })
            .collect();
        views.push(rel);
        let _ = c.bye();
        let _ = std::fs::remove_dir_all(&base);
    }
    assert_eq!(
        views[0], views[1],
        "the shifted client's spans are the full re-send's"
    );
}

/// Performance modes over the socket (`profile-v1`, spec §6.9): the client
/// names one in its `HELLO`, the host's `HELLO` says which knobs apply, a
/// `PROFILE` switches it live (answered once applied), and the pages after
/// each switch equal a from-scratch host's.
#[test]
fn a_performance_mode_switched_live_changes_no_page() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host_env("profile", &[("FLASHTEX_MEMSTAT", "1")]);
    // (scratch compiles in their own host: the mode's host keeps its document)
    let scratch = start_host("profile-scratch");
    let base = common::fresh_dir("flashtex-host-profile");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let mut text = article(12);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    // (High Performance keeps the page cache unpacked: the baseline the
    // packed cache is measured against below; Balanced packs too)
    let mut c = Client::connect_with(&host.1, &[], Some("high-performance")).unwrap();
    let caps = c
        .hello
        .get("capabilities")
        .and_then(Json::as_array)
        .unwrap();
    assert!(
        caps.iter()
            .any(|x| x.as_str() == Some(flashtex_display_list::PROFILE_CAPABILITY)),
        "{}",
        c.hello
    );
    let hp = c.hello.get("profile").expect("HELLO.profile");
    assert_eq!(
        hp.str_field("mode"),
        Some("high-performance"),
        "{}",
        c.hello
    );
    let mut view = View::default();
    let first = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    let cache = |done: &Json| {
        done.get("mem")
            .and_then(|m| m.int_field("page_cache"))
            .expect("DONE.mem.page_cache (FLASHTEX_MEMSTAT=1)")
    };
    let unpacked = cache(&first.done);
    let mut id = 1;
    for (mode, frac) in [
        ("balanced", 0.8),
        ("low-memory", 0.3),
        ("high-performance", 0.6),
        ("low-memory", 0.5),
    ] {
        c.set_profile(mode).unwrap();
        let applied = loop {
            match c.next_event().unwrap().expect("host closed") {
                Event::Profile(j) => break j,
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        };
        let p = applied.get("profile").expect("PROFILE.profile");
        assert_eq!(p.str_field("mode"), Some(mode), "{applied}");
        let at = (text.len() as f64 * frac) as usize;
        let at = (at..text.len())
            .find(|&i| text.as_bytes()[i] == b' ')
            .unwrap();
        id += 1;
        let mut r = req(id, &proj, &out, "main.tex");
        r.edits.push(Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: " moded".into(),
        });
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("mode"), Some("incremental"), "{}", o.done);
        text.insert_str(at, " moded");
        std::fs::write(proj.join("main.tex"), &text).unwrap();
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("{mode}-{id}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            "main.tex",
            &format!("after switching to {mode}"),
        );
    }
    // Low Memory packs the page cache off the engine thread; a client that
    // lacks the pages (a second, 3.0-style connection) gets them unpacked,
    // equal to a scratch host's.
    std::thread::sleep(Duration::from_millis(1500));
    let mut other = Client::connect(&host.1).unwrap();
    let mut ov = View::default();
    let mut r = req(99, &proj, &out, "main.tex");
    r.incremental = false;
    let o = compile(&mut other, &mut ov, &r);
    let packed = cache(&o.done);
    assert!(
        packed * 10 < unpacked * 7,
        "Low Memory packs the page cache: {packed} of {unpacked} bytes"
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "packed");
    compare_with_scratch(
        &scratch.1,
        &ov,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "pages delivered from the packed cache",
    );
    let _ = other.bye();
    // An unknown mode is refused, and the mode in effect stays.
    c.set_profile("turbo").unwrap();
    loop {
        match c.next_event().unwrap().expect("host closed") {
            Event::Error(_) => break,
            Event::Profile(j) => panic!("an unknown mode was applied: {j}"),
            _ => {}
        }
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn edits_stream_the_edited_page_and_equal_scratch_compiles_article() {
    let src = common::fresh_dir("flashtex-host-incr-src");
    let _ = std::fs::remove_dir_all(&src);
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("main.tex"), article(12)).unwrap();
    check_document(
        "article",
        &src,
        "main.tex",
        &[
            (EditKind::Word, 0.5),
            (EditKind::Comment, 0.3),
            (EditKind::Paragraph, 0.6),
            (EditKind::Word, 0.9),
        ],
        true,
    );
    let _ = std::fs::remove_dir_all(&src);
}

#[test]
fn edits_stream_the_edited_page_and_equal_scratch_compiles_hyperref_toc() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/real-world/hyperref-toc");
    check_document(
        "hyperref-toc",
        &src,
        "main.tex",
        &[(EditKind::Word, 0.5), (EditKind::Comment, 0.5)],
        true,
    );
}

/// `"export": true`: a one-shot run of the engine as a child process (the
/// host itself, invoked as `pdftex`), streaming the same frames, with the
/// compressed PDF in `DONE`.
#[test]
fn export_runs_the_engine_as_a_child() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-export");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/real-world/hyperref-toc"),
        &proj,
    );
    std::fs::create_dir_all(&out).unwrap();
    let host = start_host("x");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = CompileRequest::new(1, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out.to_str().unwrap().into());
    r.export = true;
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.started.str_field("mode"), Some("export"), "{}", o.started);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    assert!(view.count >= 3);
    assert_eq!(o.order, (0..view.count as u32).collect::<Vec<_>>());
    // (in `<out>.export`, #2700)
    let pdf = std::fs::read(base.join("out.export/main.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    // Compressed, as pdflatex writes it (the preview's PDF stores streams).
    assert!(pdf.windows(12).any(|w| w == b"/FlateDecode"));
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// `\include{chapters/one}` with the output directory elsewhere (#1654):
/// pdfTeX with `-output-directory` stops at `\openout` of
/// `chapters/one.aux` (the directory is not there; TeX Live 2026, measured),
/// and the host makes it, so that the run is pdflatex's in the project
/// directory: the same `.aux` files, resident and exported.
#[test]
fn an_include_in_a_subdirectory_writes_its_aux_under_the_output_directory() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-subdir-include");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, here) = (base.join("proj"), base.join("out"), base.join("here"));
    for d in [&proj, &here] {
        std::fs::create_dir_all(d.join("chapters/deeper")).unwrap();
        std::fs::write(
            d.join("main.tex"),
            "\\documentclass{article}\n\\begin{document}\nSee \\ref{one} and \\ref{two}.\n\
             \\include{chapters/one}\n\\include{chapters/deeper/two}\n\\end{document}\n",
        )
        .unwrap();
        std::fs::write(
            d.join("chapters/one.tex"),
            "\\section{One}\\label{one}\nText.\n",
        )
        .unwrap();
        std::fs::write(
            d.join("chapters/deeper/two.tex"),
            "\\section{Two}\\label{two}\nMore.\n",
        )
        .unwrap();
    }
    std::fs::create_dir_all(&out).unwrap();
    // pdflatex's run, twice, in the project directory (no output directory)
    let argv: Vec<String> = ["pdflatex", "-interaction=nonstopmode", "main.tex"]
        .map(String::from)
        .to_vec();
    run_engine(&argv, &here);
    run_engine(&argv, &here);
    let host = start_host("i");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    for id in 1..=4 {
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        assert_eq!(
            o.done.str_field("status"),
            Some("ok"),
            "compile {id}: {}",
            o.done
        );
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    for aux in ["main.aux", "chapters/one.aux", "chapters/deeper/two.aux"] {
        let want = std::fs::read(here.join(aux)).unwrap();
        let got = std::fs::read(out.join(aux)).unwrap_or_else(|e| panic!("{aux}: {e}"));
        assert_eq!(
            String::from_utf8_lossy(&got),
            String::from_utf8_lossy(&want),
            "{aux}"
        );
        assert!(!proj.join(aux).exists(), "{aux} written in the project");
    }
    // an export (the engine as a child) into a fresh output directory
    let out2 = base.join("out2");
    std::fs::create_dir_all(&out2).unwrap();
    let mut r = CompileRequest::new(9, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out2.to_str().unwrap().into());
    r.export = true;
    let o = compile(&mut c, &mut View::default(), &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "export: {}", o.done);
    assert!(base.join("out2.export/chapters/deeper/two.aux").is_file());
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// `\input{\jobname-temp}` of the `\jobname-temp.tex` the run wrote, with
/// the output directory elsewhere (TeX Live's curve2e manual shows its
/// examples this way). pdfTeX with `-output-directory` doesn't find it; the
/// host's run is pdflatex's in the project directory, which does. The
/// second compile follows an edit of what is written.
#[test]
fn a_file_the_run_wrote_is_input_without_its_extension() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-input-written");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, here) = (base.join("proj"), base.join("out"), base.join("here"));
    for d in [&proj, &out, &here] {
        std::fs::create_dir_all(d).unwrap();
    }
    let argv: Vec<String> = ["pdflatex", "-interaction=nonstopmode", "main.tex"]
        .map(String::from)
        .to_vec();
    let host = start_host("iw");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for title in ["First", "Second"] {
        let doc = format!(
            "\\documentclass{{article}}\n\\newwrite\\w\n\\begin{{document}}\nText.\n\
             \\immediate\\openout\\w=\\jobname-temp.tex\n\
             \\immediate\\write\\w{{\\string\\section{{{title}}}}}\n\
             \\immediate\\closeout\\w\n\\input{{\\jobname-temp}}\n\
             \\label{{size\\pdffilesize{{\\jobname-temp}}}}More.\n\\end{{document}}\n"
        );
        for d in [&proj, &here] {
            std::fs::write(d.join("main.tex"), &doc).unwrap();
        }
        run_engine(&argv, &here);
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        assert_eq!(
            o.done.str_field("status"),
            Some("ok"),
            "{title}: {}",
            o.done
        );
        let want = std::fs::read_to_string(here.join("main.aux")).unwrap();
        assert!(want.contains(title), "{want}");
        let got = std::fs::read_to_string(out.join("main.aux")).unwrap();
        assert_eq!(got, want, "{title}");
    }
    // The author's own file of that name, once the document writes none: not
    // the one still in the output directory.
    for d in [&proj, &here] {
        let doc = "\\documentclass{article}\n\\begin{document}\nText.\n\
                   \\input{\\jobname-temp}\n\\end{document}\n";
        std::fs::write(d.join("main.tex"), doc).unwrap();
        std::fs::write(d.join("main-temp.tex"), "\\section{Mine}\n").unwrap();
    }
    run_engine(&argv, &here);
    compile(&mut c, &mut view, &req(id + 1, &proj, &out, "main.tex"));
    let want = std::fs::read_to_string(here.join("main.aux")).unwrap();
    assert!(want.contains("Mine") && out.join("main-temp.tex").is_file());
    let got = std::fs::read_to_string(out.join("main.aux")).unwrap();
    assert_eq!(got, want);
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Every parity fixture through the socket host (run with `--ignored`; it
/// takes minutes): a word replaced at the middle of the document, a comment
/// line inserted early and a word replaced late; after every compile every
/// page the client holds must equal a from-scratch compile's.
/// `FLASHTEX_HOST_SWEEP_ONLY=name` runs one fixture.
#[test]
#[ignore]
fn every_fixture_edits_equal_scratch_compiles() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let only = std::env::var("FLASHTEX_HOST_SWEEP_ONLY").ok();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let (mut docs, mut compared) = (0, 0);
    for tier in ["real-world", "divergence-probes"] {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join(tier))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs {
            let name = d.file_name().unwrap().to_string_lossy().into_owned();
            if only.as_deref().is_some_and(|o| o != name) {
                continue;
            }
            let texs: Vec<String> = std::fs::read_dir(&d)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".tex"))
                .collect();
            let main = if texs.iter().any(|t| t == "main.tex") {
                "main.tex".to_string()
            } else if texs.len() == 1 {
                texs[0].clone()
            } else {
                continue;
            };
            let n = check_document(
                &name,
                &d,
                &main,
                &[
                    (EditKind::Word, 0.5),
                    (EditKind::Comment, 0.2),
                    (EditKind::Word, 0.9),
                ],
                false,
            );
            docs += 1;
            compared += n;
            eprintln!("SWEEP {name}: {n} compiles compared");
        }
    }
    // The multi-pass fixtures (#1306), each with the `PASSES` sequence it
    // reaches its fixed point with, tools included (`check_multipass`).
    let mp = root.join("multipass");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&mp)
        .unwrap_or_else(|e| panic!("{}: {e}", mp.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    assert!(!dirs.is_empty(), "{}: no fixtures", mp.display());
    dirs.sort();
    for d in dirs {
        let name = d.file_name().unwrap().to_string_lossy().into_owned();
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        let steps =
            read_passes(&d).unwrap_or_else(|| panic!("multipass/{name}: no readable PASSES file"));
        let ats = [0.3, 0.8];
        let n = check_multipass(&name, &d, &steps, &ats);
        assert_eq!(n, ats.len(), "multipass/{name}: edits compared");
        docs += 1;
        compared += n;
        eprintln!("SWEEP multipass/{name}: {n} edits compared");
    }
    eprintln!("SWEEP: {docs} documents, {compared} compiles compared, 0 differences");
}

/// Lane P4-MULTIPASS regression (CI run 36767622154): an edit whose pages
/// come out exactly as the client holds them (a comment's text changed on
/// its own line: same output, no line moves) still sends the pages the
/// compile typeset, starting at the edited one. Only a *later* pass of the
/// same compile may skip a page it already delivered unchanged.
#[test]
fn an_edit_that_changes_no_page_still_sends_the_pages_it_typesets() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-same");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let doc = article(6);
    let mid = doc.len() / 2;
    let cut = mid + doc[mid..].find("\n\n").unwrap() + 2;
    let text = format!("{}% note A\n\n{}", &doc[..cut], &doc[cut..]);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let host = start_host("s");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let at = text.find("% note A").unwrap() + "% note ".len();
    id += 1;
    let mut r = req(id, &proj, &out, "main.tex");
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete: 1,
        insert: "B".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("mode"), Some("incremental"), "{}", o.done);
    assert!(
        !o.order.is_empty(),
        "no page sent for the pages the compile typeset: {}",
        o.done
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// TeX gives up on a page after the one in view: the pages after it were the
/// last good run's, and the next compile, without the text TeX gave up on,
/// has them. (A run that stopped at the page in view first had them thrown
/// away: the document settled with pages the host could not send.)
#[test]
fn the_pages_after_a_fatal_error_come_back_when_it_is_mended() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-mended");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let text = article(12);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let host = start_host("me");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    for id in 1..=3 {
        compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
    }
    let pages = view.count;
    let par = |from: usize| from + text[from..].find("\n\n").unwrap() + 2;
    let (near, far) = (par(text.len() / 6), par(text.len() / 2));
    let edit = |offset: usize, delete: usize, insert: &str| Edit {
        path: "main.tex".into(),
        offset: offset as u64,
        delete: delete as u64,
        insert: insert.into(),
    };
    let bad = "\\input{nofile}";
    let mut r = req(4, &proj, &out, "main.tex");
    r.viewport = Some(pages as u32 / 6);
    r.edits = vec![edit(far, 0, bad), edit(near, 0, "Some words typed here. ")];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("status"), Some("error"), "{}", o.done);
    assert!(view.count < pages, "TeX did not give up: {}", o.done);
    let mut r = req(5, &proj, &out, "main.tex");
    r.edits = vec![edit(far + "Some words typed here. ".len(), bad.len(), "")];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "mes");
    let scratch = start_host("mes");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "mended",
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Preemption (lane P4-L5-RESTART): a COMPILE sent while the previous one is
/// still re-typesetting (typing) stops it at its next checkpoint: its DONE is
/// `cancelled`, the newer compile's pages come, and after it every page the
/// client holds equals a from-scratch compile of the directory then.
#[test]
fn a_newer_compile_preempts_the_running_one() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-preempt");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    std::fs::write(proj.join(main), article(60)).unwrap();
    let host = start_host("p");
    let scratch = start_host("q");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    // The first long prose line: a paragraph inserted there reflows the rest.
    let text = String::from_utf8_lossy(&std::fs::read(proj.join(main)).unwrap()).into_owned();
    let lines: Vec<&str> = text.split('\n').collect();
    let line = lines
        .iter()
        .position(|t| {
            t.split(' ').count() > 6 && !t.trim_start().starts_with('%') && !t.starts_with('\\')
        })
        .expect("a prose line");
    let offset: usize = lines[..line].iter().map(|l| l.len() + 1).sum();
    let this = lines[line];
    let mut cancelled = 0;
    for round in 0..3 {
        let first = Edit {
            path: main.into(),
            offset: offset as u64,
            delete: 0,
            insert: format!("{this}\n\n{this}\n\n"),
        };
        let second = Edit {
            path: main.into(),
            offset: (offset + 3 + round) as u64,
            delete: 0,
            insert: "q".into(),
        };
        let (id1, id2) = (id + 1, id + 2);
        id += 2;
        let mut r1 = req(id1, &proj, &out, main);
        r1.edits = vec![first];
        let mut r2 = req(id2, &proj, &out, main);
        r2.edits = vec![second];
        // the second right behind the first, as typing sends them
        c.compile(&r1).unwrap();
        c.compile(&r2).unwrap();
        let mut dones = vec![];
        while dones.len() < 2 {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Started(j) => {
                    if j.get("keep").and_then(Json::as_bool) != Some(true) {
                        view = View::default();
                    }
                }
                Event::Font(f) => {
                    view.fonts.insert(f.id, f.key);
                }
                Event::Sources(s) => {
                    for (i, p) in s.files {
                        view.files.insert(i, p);
                    }
                    for (i, f, l) in s.spans {
                        view.spans.insert(i, (f, l));
                    }
                }
                Event::Page(p) => {
                    view.page_fonts.insert(p.index, view.fonts.clone());
                    view.pages.insert(p.index, p);
                }
                Event::Done(d) => dones.push(d),
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
        assert_eq!(dones[0].int_field("id"), Some(id1));
        assert_eq!(dones[1].int_field("id"), Some(id2));
        assert_eq!(dones[1].str_field("status"), Some("ok"), "{}", dones[1]);
        if dones[0].str_field("status") == Some("cancelled") {
            cancelled += 1;
        }
        let count = dones[1].int_field("pages").unwrap_or(0) as usize;
        view.count = count;
        view.pages.retain(|&i, _| (i as usize) < count);
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("p{round}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("preempted round {round}"),
        );
    }
    assert!(cancelled > 0, "no compile was preempted");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A book of `chapters` `\include`d files of ten prose pages or so.
fn write_book(proj: &Path, chapters: usize) {
    let words = [
        "alpha", "beta", "gamma", "delta", "kernel", "glue", "penalty", "boxes", "rules", "marks",
    ];
    let mut main = String::from("\\documentclass{book}\n\\begin{document}\n");
    for c in 1..=chapters {
        let mut t = format!("\\chapter{{Chapter {c}}}\n");
        for p in 0..60 {
            let l: Vec<&str> = (0..70)
                .map(|w| words[(c * 7 + p * 3 + w) % words.len()])
                .collect();
            t += &format!("{} end of paragraph {p}.\n\n", l.join(" "));
        }
        std::fs::write(proj.join(format!("ch{c}.tex")), t).unwrap();
        main += &format!("\\include{{ch{c}}}\n");
    }
    std::fs::write(proj.join("main.tex"), main + "\\end{document}\n").unwrap();
}

/// `write_book`'s chapters in its main file.
fn put_in_one_file(proj: &Path, chapters: usize) {
    let mut t = std::fs::read_to_string(proj.join("main.tex")).unwrap();
    for c in 1..=chapters {
        let ch = proj.join(format!("ch{c}.tex"));
        let text = std::fs::read_to_string(&ch).unwrap();
        t = t.replace(&format!("\\include{{ch{c}}}\n"), &text);
        std::fs::remove_file(ch).unwrap();
    }
    std::fs::write(proj.join("main.tex"), t).unwrap();
}

/// Types without a pause: each of `edits` goes out as soon as the host has
/// started the compile of the one before, so that newer work waits for every
/// run but the last. Returns, for each compile that shipped page `page`, its
/// place in `edits`, up to the last one's `DONE`.
fn type_without_pause(
    c: &mut Client,
    view: &mut View,
    first: CompileRequest,
    edits: Vec<Edit>,
    page: u32,
) -> Vec<usize> {
    let id0 = first.id;
    let request = |k: usize| {
        let mut r = first.clone();
        r.id = id0 + k as i64;
        r.viewport = Some(page);
        r.edits = vec![edits[k].clone()];
        r
    };
    c.compile(&request(0)).unwrap();
    let (mut sent, mut started) = (1, 0);
    let mut painted = vec![];
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => {
                assert_eq!(j.get("keep").and_then(Json::as_bool), Some(true), "{j}");
                started = (j.int_field("id").unwrap() - id0) as usize;
                if sent < edits.len() {
                    c.compile(&request(sent)).unwrap();
                    sent += 1;
                }
            }
            Event::Font(f) => {
                view.fonts.insert(f.id, f.key);
            }
            Event::Sources(s) => {
                view.files.extend(s.files);
                view.spans
                    .extend(s.spans.into_iter().map(|(i, f, l)| (i, (f, l))));
            }
            Event::Page(p) => {
                if p.index == page && painted.last() != Some(&started) {
                    painted.push(started);
                }
                view.page_fonts.insert(p.index, view.fonts.clone());
                view.pages.insert(p.index, p);
            }
            Event::Done(d) if d.int_field("id") == Some(id0 + edits.len() as i64 - 1) => {
                assert_eq!(d.str_field("status"), Some("ok"), "{d}");
                view.count = d.int_field("pages").unwrap_or(0) as usize;
                let count = view.count;
                view.pages.retain(|&i, _| (i as usize) < count);
                return painted;
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
}

/// Typing without a pause far from the newest restart point (the owner's
/// *Infinite Descent*, page 445: 39 of 40 keys' compiles stopped, nothing
/// painted for 5.3 s): a compile that newer keys wait for still goes on to
/// the page typed on, and one stopped far on its way to a later edit is gone
/// on from. The last key's pages equal a from-scratch compile's.
#[test]
fn typing_without_a_pause_paints_the_page_typed_on() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    // Without the revalidation every edit restarts where LaTeX took the
    // chapter's length: at the chapter's start, whatever the checkpoints.
    type_in_a_book("off");
    type_in_a_book("on");
}

fn type_in_a_book(revalidate: &str) {
    let base = common::fresh_dir(&format!("flashtex-host-starve-{revalidate}"));
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 4);
    let host = start_host_env(
        &format!("st{revalidate}"),
        &[("FLASHTEX_REVALIDATE", revalidate)],
    );
    let scratch = start_host(&format!("sc{revalidate}"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let line = |file: &str, p: usize| {
        let t = std::fs::read_to_string(proj.join(file)).unwrap();
        let at = t.find(&format!("end of paragraph {p}.")).unwrap();
        (at as u64, t[..at].matches('\n').count() as u32 + 1)
    };
    let letters = |file: &str, at: u64, n: usize| -> Vec<Edit> {
        (0..n)
            .map(|k| Edit {
                path: file.into(),
                offset: at + k as u64,
                delete: 0,
                insert: "x".into(),
            })
            .collect()
    };
    let check = |view: &View, tag: &str, what: &str| {
        let (p2, o2) = snapshot(&base, &proj, &out, tag);
        compare_with_scratch(&scratch.1, view, &proj, &out, &p2, &o2, "main.tex", what);
    };
    const KEYS: usize = 10;

    // (the chapter's last paragraph that no page break divides, and its page)
    let late = |view: &View, file: &str| {
        (0..60)
            .rev()
            .find_map(|p| {
                let (at, l) = line(file, p);
                Some((at, page_of_line(view, l, file)?))
            })
            .expect("a paragraph on one page")
    };

    // Near the end of a chapter: the restart is some ten pages before.
    let (at, page) = late(&view, "ch3.tex");
    let start = pages_of(&view, "ch3.tex")[0].0 as u32;
    assert!(page >= start + 6, "ch3.tex: pages {start} to {page}");
    let first = req(id + 1, &proj, &out, "main.tex");
    let painted = type_without_pause(&mut c, &mut view, first, letters("ch3.tex", at, KEYS), page);
    id += KEYS as i64;
    assert!(
        painted.iter().filter(|&&k| k < KEYS - 1).count() >= 3,
        "the page typed on came from the compiles {painted:?} of {KEYS} only"
    );
    check(&view, "a", "typed without a pause");

    // A paragraph more in chapter 1 (every later page changes, and the run
    // goes on to the document's end), then typing in chapter 4 before it is
    // there: that run is gone on from, not begun again at every key.
    let (at1, _) = line("ch1.tex", 1);
    let (at4, page) = late(&view, "ch4.tex");
    let mut edits = vec![Edit {
        path: "ch1.tex".into(),
        offset: at1,
        delete: 0,
        insert: "more words and glue here. ".repeat(80) + "\n\n",
    }];
    edits.extend(letters("ch4.tex", at4, KEYS));
    let first = req(id + 1, &proj, &out, "main.tex");
    let painted = type_without_pause(&mut c, &mut view, first, edits, page);
    assert!(
        painted.iter().any(|&k| k < KEYS),
        "the page typed on came from the compiles {painted:?} of {} only",
        KEYS + 1
    );
    check(&view, "b", "typed after an edit further up");
    id += KEYS as i64 + 1;

    // Letters typed and taken back in three chapters by turns: each key's run
    // is stopped by one that restarts elsewhere, and the client holds pages of
    // runs that never ended.
    let mut edits = vec![];
    for (k, file) in ["ch4.tex", "ch2.tex", "ch3.tex", "ch2.tex", "ch4.tex"]
        .into_iter()
        .enumerate()
    {
        let (at, _) = line(file, 30 + 5 * k);
        for (delete, insert) in [(0, "y"), (1, "")] {
            edits.push(Edit {
                path: file.into(),
                offset: at,
                delete,
                insert: insert.into(),
            });
        }
    }
    edits.extend(letters("ch3.tex", line("ch3.tex", 20).0, 1));
    let page = pages_of(&view, "ch3.tex")[0].0 as u32;
    let first = req(id + 1, &proj, &out, "main.tex");
    type_without_pause(&mut c, &mut view, first, edits, page);
    check(&view, "c", "typed in three chapters by turns");
    id += 11;

    // Typed in chapters 2 and 4 by turns: each run in chapter 4 comes to its
    // page, whatever the one in chapter 2 before it left.
    let ((at2, _), (at4, page)) = (late(&view, "ch2.tex"), late(&view, "ch4.tex"));
    let edits: Vec<Edit> = letters("ch2.tex", at2, KEYS)
        .into_iter()
        .zip(letters("ch4.tex", at4, KEYS))
        .flat_map(|(a, b)| [a, b])
        .collect();
    let first = req(id + 1, &proj, &out, "main.tex");
    let painted = type_without_pause(&mut c, &mut view, first, edits, page);
    let own = |k: &&usize| **k % 2 == 1 && **k < 2 * KEYS - 1;
    assert!(
        painted.iter().filter(own).count() >= 3,
        "the page typed on came from the compiles {painted:?} of {} only",
        2 * KEYS
    );
    check(&view, "d", "typed in two chapters by turns");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Text typed on over a page's end, no compile ending: each key stops the
/// one before it, three out of four a page after the edit and the fourth
/// once it has converged, inside `\end{document}`. That one is kept, and the
/// pages the others had sent then held every later run's jump back to the
/// first of these: each went the whole way from the chapter's start (the
/// owner's *Infinite Descent*, page 445: 30 pages, 1.2 to 2.4 s a key).
#[test]
fn typing_on_to_the_next_page_keeps_the_near_restart() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-near-restart");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 4);
    // (an end that takes a while and runs again after every convergence: it
    // reads the date of a file the run writes)
    let main = std::fs::read_to_string(proj.join("main.tex")).unwrap();
    let end = "\\newcount\\waste\n\
               \\AddToHook{enddocument/end}{\\edef\\when{\\pdffilemoddate{main.aux}}%\n\
               \\loop\\advance\\waste1 \\ifnum\\waste<1000000 \\repeat}\n\\begin{document}";
    std::fs::write(
        proj.join("main.tex"),
        main.replace("\\begin{document}", end),
    )
    .unwrap();
    let (host, scratch) = (start_host("nr"), start_host("nrs"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    let file = "ch3.tex";
    let text = std::fs::read_to_string(proj.join(file)).unwrap();
    let place = |p: usize| {
        let at = text.find(&format!("end of paragraph {p}.")).unwrap();
        let line = text[..at].matches('\n').count() as u32 + 1;
        (at, page_of_line(&view, line, file))
    };
    // (late in its chapter, the last paragraph on its page)
    let (at, page) = (0..58)
        .rev()
        .find_map(|p| match (place(p), place(p + 1).1) {
            ((at, Some(page)), next) if next != Some(page) => Some((at, page)),
            _ => None,
        })
        .expect("a paragraph at a page's end");
    let start = pages_of(&view, file)[0].0 as u32;
    assert!(page >= start + 6, "{file}: pages {start} to {page}");
    const KEYS: i64 = 80;
    // (paragraphs, as a restart stands before the paragraph typed in)
    let word = |k: i64| match k % 8 {
        7 => "marks.\n\n",
        _ => "kernel glue penalty boxes rules marks alpha beta gamma delta ",
    };
    let key = |k: i64| {
        let mut r = req(2 + k, &proj, &out, "main.tex");
        r.viewport = Some(page);
        r.edits = vec![Edit {
            path: file.into(),
            offset: at as u64 + (0..k).map(|k| word(k).len() as u64).sum::<u64>(),
            delete: 0,
            insert: word(k).into(),
        }];
        r
    };
    c.compile(&key(0)).unwrap();
    let (mut cur, mut sent, mut pages, mut far) = (0, 1, 0, vec![]);
    let done = loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => {
                cur = j.int_field("id").unwrap() - 2;
                pages = 0;
            }
            Event::Font(f) => {
                view.fonts.insert(f.id, f.key);
            }
            Event::Sources(s) => {
                view.files.extend(s.files);
                view.spans
                    .extend(s.spans.into_iter().map(|(i, f, l)| (i, (f, l))));
            }
            Event::Page(p) => {
                pages += 1;
                view.page_fonts.insert(p.index, view.fonts.clone());
                view.pages.insert(p.index, p);
                if sent == cur + 1 && sent < KEYS && pages > 1 {
                    if cur % 4 == 3 {
                        std::thread::sleep(std::time::Duration::from_millis(60));
                    }
                    c.compile(&key(sent)).unwrap();
                    sent += 1;
                }
            }
            Event::Done(d) => {
                let k = d.int_field("id").unwrap() - 2;
                // (the first key's way is what the cold run left it)
                if k > 0 && d.int_field("rerun_pages").unwrap_or(0) > 0 {
                    let from = d.int_field("restart_page").unwrap();
                    if from + 3 < page as i64 {
                        far.push((k, from));
                    }
                }
                if k == KEYS - 1 {
                    break d;
                }
                if sent == k + 1 {
                    c.compile(&key(sent)).unwrap();
                    sent += 1;
                }
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    };
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    assert!(
        far.is_empty(),
        "restarted far from page {page} (key, page): {far:?}"
    );
    view.count = done.int_field("pages").unwrap() as usize;
    let count = view.count;
    view.pages.retain(|&i, _| (i as usize) < count);
    let (p2, o2) = snapshot(&base, &proj, &out, "on");
    let what = "words typed on over a page's end";
    compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", what);
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Typing that moves every later line of a chapter: no run converges soon
/// after the page typed on. Restarted at the chapter's start, one tries to;
/// the runs after it, and those restarted beside the edit, stop at that page
/// for the next key.
#[test]
fn a_run_that_cannot_converge_stops_at_the_page_typed_on() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    // (off: every edit restarts where LaTeX took the chapter's length)
    type_paragraphs("off", 0);
    // (the page the client asks for: the one typed on, or one near it, as
    // where the app's preview shows the end of the page before or is
    // scrolled on)
    for ahead in [0, -1, 1, 3] {
        type_paragraphs("on", ahead);
    }
}

fn type_paragraphs(revalidate: &str, ahead: i32) {
    let base = common::fresh_dir(&format!("flashtex-host-vain-{revalidate}{ahead}"));
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 3);
    let host = start_host_env(
        &format!("va{revalidate}{ahead}"),
        &[("FLASHTEX_REVALIDATE", revalidate)],
    );
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    for id in 1..=3 {
        compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
    }
    let chapter = pages_of(&view, "ch2.tex");
    let (start, end) = (chapter[0].0 as u32, chapter.last().unwrap().0 as u32);
    let page = start + 4;
    assert!(page + 4 <= end, "ch2.tex: pages {start} to {end}");
    let text = std::fs::read_to_string(proj.join("ch2.tex")).unwrap();
    let at = (0..60)
        .find_map(|p| {
            let at = text.find(&format!("end of paragraph {p}."))?;
            let line = text[..at].matches('\n').count() as u32 + 1;
            (page_of_line(&view, line, "ch2.tex")? == page).then_some(at as u64)
        })
        .expect("a paragraph on the page");
    let request = |k: i64| {
        let mut r = req(10 + k, &proj, &out, "main.tex");
        r.viewport = Some((page as i32 + ahead) as u32);
        r.edits = vec![Edit {
            path: "ch2.tex".into(),
            offset: at,
            delete: 0,
            insert: "more words and glue here. ".repeat(6),
        }];
        r
    };
    const KEYS: i64 = 8;
    // (each key goes out once the compile of the one before has started: how
    // often each compile sent the page typed on, and how many pages after it
    // it typeset)
    let mut runs = vec![(0, 0); KEYS as usize];
    let (mut next, mut cur) = (1, 0);
    c.compile(&request(0)).unwrap();
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => {
                cur = (j.int_field("id").unwrap() - 10) as usize;
                if next < KEYS {
                    c.compile(&request(next)).unwrap();
                    next += 1;
                }
            }
            Event::Page(p) if p.index == page => runs[cur].0 += 1,
            Event::Done(d) if d.int_field("id") == Some(10 + KEYS - 1) => break,
            Event::Done(d) => {
                let field = |k| d.int_field(k).unwrap_or(0);
                let last = field("restart_page") + field("typeset_pages");
                runs[cur].1 = last - (page as i64 + 1);
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    let stopped = &runs[2..KEYS as usize - 1];
    assert!(
        stopped.iter().all(|&(on, after)| on == 1 && after <= 1),
        "revalidation {revalidate}, asked for page {ahead:+}: (times the page typed on was sent, pages typeset after it): {runs:?}"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A page of a second or more follows the one typed on (a thesis with
/// `mhchem` formulas): a run that came a long way goes on after its page only
/// as long as that way took, and the next key stops it inside the slow page.
#[test]
fn a_slow_page_after_the_one_typed_on_holds_no_key() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-slow-after");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 3);
    // (each run restarts at the chapter's start, as above)
    let host = start_host_env("sa", &[("FLASHTEX_REVALIDATE", "off")]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    let start = pages_of(&view, "ch2.tex")[0].0 as u32;
    let page = start + 4;
    let mut text = std::fs::read_to_string(proj.join("ch2.tex")).unwrap();
    let on = |p: u32| {
        (0..60)
            .find_map(|n| {
                let at = text.find(&format!("end of paragraph {n}."))?;
                let line = text[..at].matches('\n').count() as u32 + 1;
                (page_of_line(&view, line, "ch2.tex")? == p).then_some(at)
            })
            .expect("a paragraph on the page")
    };
    let (at, after) = (on(page), on(page + 1));
    let slow = after + text[after..].find("\n\n").unwrap() + 2;
    text.insert_str(
        slow,
        "\\count255=0 \\loop\\setbox0\\hbox{x}\\advance\\count255 by 1 \\ifnum\\count255<500000 \\repeat\n",
    );
    std::fs::write(proj.join("ch2.tex"), &text).unwrap();
    for id in 2..=3 {
        compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
    }
    let key = |id: i64| {
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(page);
        r.edits = vec![Edit {
            path: "ch2.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: "more words and glue here. ".repeat(6),
        }];
        r
    };
    // (the second key: once the first one's page is out)
    c.compile(&key(10)).unwrap();
    let (mut next, mut after) = (true, None);
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Page(p) if p.index == page && std::mem::take(&mut next) => {
                c.compile(&key(11)).unwrap()
            }
            Event::Done(d) if d.int_field("id") == Some(10) => {
                let field = |k| d.int_field(k).unwrap_or(0);
                let last = field("restart_page") + field("typeset_pages");
                after = Some(last - (page as i64 + 1));
            }
            Event::Done(d) if d.int_field("id") == Some(11) => {
                assert_eq!(d.str_field("status"), Some("ok"), "{d}");
                break;
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    let after = after.expect("the first key's DONE");
    assert!(
        after <= 1,
        "the first key's run typeset {after} pages after the one typed on"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A macro that calls itself without end never comes to a checkpoint, where
/// newer work stops a run (`\newcommand{}` in a beamer preamble, typed on
/// the way to `\newcommand{\name}`): the host answered no key any more. The
/// next key ends the run (`Globals::flashtex_end_long_run`), and the one
/// that takes the macro out again finds the document as it was. So it does
/// after a box left open that takes the rest of the document into memory
/// (`\begin{theorem}`, typed): the engine made the whole document again
/// without replays (`capacity::take_rerun`), and the last good run was gone.
#[test]
fn a_key_ends_a_run_that_cannot_be_the_result() {
    let fill = "\\edef\\big{\\big\\big}".repeat(19);
    let endless = [
        "\\def\\on{\\on}\\on ",
        "\\loop\\iftrue\\repeat ",
        "\\def\\on{\\message{on}\\on}\\on ",
        "\\def\\on{\\immediate\\write-1{on}\\on}\\on ",
    ];
    // (calls replayed first, or the overflow is pdfTeX's own: as in
    // `a_run_that_replayed_and_runs_out_of_main_memory_is_compiled_again`)
    let measure = "\\def\\kloop{\\ifnum\\count200<20000 \\advance\\count200 1 \\kern0.1pt \\expandafter\\kloop\\fi}\
        \\def\\measure{\\begingroup\\setbox0\\hbox{\\count200=0 \\kloop}\\global\\dimen1=\\wd0 \\endgroup}\
        \\measure\\measure\\measure";
    let swallows = format!("{measure}\\setbox0\\vbox\\bgroup\\def\\big{{0123456789}}{fill} ");
    for typed in endless.into_iter().chain([&*swallows]) {
        a_key_after(typed);
    }
}

/// Only newer work ends such a run: a page that takes far longer than a run
/// may go without a checkpoint is typeset to its end when nobody types.
#[test]
fn a_slow_page_is_finished_when_no_key_waits() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-slow-page");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 3);
    let host = start_host("sl");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    let text = std::fs::read_to_string(proj.join("ch2.tex")).unwrap();
    let at = text.find("end of paragraph 9.").unwrap() as u64;
    let key = |id: i64, offset: u64, insert: &str| {
        let mut r = req(id, &proj, &out, "main.tex");
        r.edits = vec![Edit {
            path: "ch2.tex".into(),
            offset,
            delete: 0,
            insert: insert.into(),
        }];
        r
    };
    let slow = "\\count255=0 \\loop\\setbox0\\hbox{x}\\advance\\count255 by 1 \\ifnum\\count255<9000000 \\repeat ";
    // a key while it runs: the run is left, and the key's own, with nobody
    // typing, is not
    c.compile(&key(2, at, slow)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    c.compile(&key(3, at + slow.len() as u64, "x")).unwrap();
    let _ = edit_fuzz::receive(&mut c, &mut view, None);
    let done = edit_fuzz::receive(&mut c, &mut view, None).done;
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    eprintln!("slow page: {done}");
    let (p2, o2) = snapshot(&base, &proj, &out, "sls");
    let scratch = start_host("sls");
    let what = "the slow page";
    compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", what);
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

fn a_key_after(typed: &str) {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-endless");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 3);
    let host = start_host_env("el", &[("FLASHTEX_BOXMEMO_NAMES", "measure")]);
    let (tell, told) = std::sync::mpsc::channel();
    let (sock, p, o, typed) = (host.1.clone(), proj.clone(), out.clone(), typed.to_string());
    // (without the fix no answer comes: the host ends with this function)
    std::thread::spawn(move || {
        let mut c = Client::connect(&sock).unwrap();
        let mut view = View::default();
        for id in 1..=2 {
            compile(&mut c, &mut view, &req(id, &p, &o, "main.tex"));
        }
        let left = |view: &View| {
            let read = |f: &str| std::fs::read(o.join(f)).unwrap();
            let mut log = read("main.log");
            // (its first line has the time)
            log.drain(..log.iter().position(|&b| b == b'\n').unwrap());
            (view.count, read("main.aux"), read("main.pdf"), log)
        };
        let before = left(&view);
        let at = std::fs::read_to_string(p.join("ch2.tex")).unwrap();
        let at = at.find("end of paragraph 9.").unwrap() as u64;
        let key = |id: i64, delete: usize, insert: &str| {
            let mut r = req(id, &p, &o, "main.tex");
            r.edits = vec![Edit {
                path: "ch2.tex".into(),
                offset: at,
                delete: delete as u64,
                insert: insert.into(),
            }];
            r
        };
        c.compile(&key(3, 0, &typed)).unwrap();
        loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Started(d) if d.int_field("id") == Some(3) => break,
                _ => {}
            }
        }
        c.compile(&key(4, typed.len(), "")).unwrap();
        let first = edit_fuzz::receive(&mut c, &mut view, None);
        assert_eq!(first.done.str_field("status"), Some("cancelled"));
        let second = edit_fuzz::receive(&mut c, &mut view, None);
        assert_eq!(second.done.str_field("status"), Some("ok"));
        // (the last good run came back whole: nothing is typeset)
        assert_eq!(second.done.str_field("mode"), Some("unchanged"));
        assert!(left(&view) == before, "not as it was: {}", second.done);
        let (p2, o2) = snapshot(p.parent().unwrap(), &p, &o, "els");
        let scratch = start_host("els");
        compare_with_scratch(&scratch.1, &view, &p, &o, &p2, &o2, "main.tex", &typed);
        let _ = c.bye();
        tell.send(()).unwrap();
    });
    told.recv_timeout(std::time::Duration::from_secs(120))
        .expect("the host answered the next key");
    let _ = std::fs::remove_dir_all(&base);
}

/// A run that came a long way and rejoined the old pages just after the page
/// typed on is not stopped by the next key, so it does not wait for one: the
/// key then waited too, to 250 ms after the key before.
#[test]
fn a_run_no_key_may_stop_does_not_wait_for_the_next_key() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-wait-for-nothing");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 3);
    // (each run restarts at the chapter's start, a long way)
    let host = start_host_env("wn", &[("FLASHTEX_REVALIDATE", "off")]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    for id in 1..=2 {
        compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
    }
    let page = pages_of(&view, "ch2.tex")[0].0 as u32 + 4;
    let text = std::fs::read_to_string(proj.join("ch2.tex")).unwrap();
    let mut at = (0..60)
        .find_map(|n| {
            let at = text.find(&format!("end of paragraph {n}."))?;
            let line = text[..at].matches('\n').count() as u32 + 1;
            (page_of_line(&view, line, "ch2.tex")? == page).then_some(at as u64)
        })
        .expect("a paragraph on the page");
    let ms = Duration::from_millis;
    let mut waited = vec![];
    let mut id = 2;
    // (three tries: a slow machine may be late by itself)
    for _ in 0..3 {
        let mut sent = Instant::now();
        for pause in [40, 40, 100, 0] {
            id += 1;
            let mut r = req(id, &proj, &out, "main.tex");
            r.viewport = Some(page);
            r.edits = vec![Edit {
                path: "ch2.tex".into(),
                offset: at,
                delete: 0,
                insert: "i".into(),
            }];
            at += 1;
            sent = Instant::now();
            c.compile(&r).unwrap();
            std::thread::sleep(ms(pause));
        }
        loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Started(j) if j.int_field("id") == Some(id) => waited.push(sent.elapsed()),
                Event::Done(d) if d.int_field("id") == Some(id) => {
                    assert_eq!(d.str_field("status"), Some("ok"), "{d}");
                    break;
                }
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
    }
    assert!(
        waited.iter().any(|w| *w < ms(75)),
        "the last key's compile started after {waited:?}"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A key at the end of the document, typed while a later pass sends the
/// pages before it (a label shown in every page's head changed), is typeset
/// at its page: that pass is given up, not gone on with to the edit.
#[test]
fn a_key_during_a_later_pass_starts_at_its_page() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-key-later-pass");
    let _ = std::fs::remove_dir_all(&base);
    // (the output beside the source, both by their real paths: with it
    // outside the project such a pass cannot be given up, "a stream has read
    // a change")
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("proj/out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let mut text = String::from(
        "\\documentclass{article}\n\\pagestyle{myheadings}\n\\markright{\\ref{last}}\n\\begin{document}\n",
    );
    for p in 0..240 {
        text += &format!("Paragraph {p}: {}\n\n", "some words of prose. ".repeat(45));
    }
    text +=
        "\\makeatletter\\def\\@currentlabel{first}\\makeatother\\label{last}\n\\end{document}\n";
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let label = text.find("{first}").unwrap() as u64 + 1;
    let host = start_host("kl");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 1;
    compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
    let end = view.count as u32 - 1;
    assert!(end > 50, "{end} pages");
    let key = |id: i64| {
        let mut r = req(id, &proj, &out, "main.tex");
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: label,
            delete: 0,
            insert: "x".into(),
        }];
        r
    };
    // (the second key can come when the later pass is over already)
    let mut came = 0;
    for _ in 0..12 {
        c.compile(&key(id + 1)).unwrap();
        let (mut cur, mut sent, mut stopped) = (0, false, false);
        loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Started(j) => cur = j.int_field("id").unwrap(),
                Event::Page(p) if cur == id + 1 && p.index == 20 && !sent => {
                    c.compile(&key(id + 2)).unwrap();
                    sent = true;
                }
                Event::Done(d) if d.int_field("id") == Some(id + 1) => {
                    stopped = d.str_field("status") == Some("cancelled");
                }
                Event::Done(d) if d.int_field("id") == Some(id + 2) => {
                    assert_eq!(d.str_field("status"), Some("ok"), "{d}");
                    // (its page, then every page with the new head)
                    let n = d.int_field("rerun_pages").unwrap();
                    assert!(
                        !stopped || n <= view.count as i64 + 3,
                        "{n} pages typeset for a key on the last of {}: {d}",
                        view.count
                    );
                    break;
                }
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
        id += 2;
        came += usize::from(stopped);
        if came == 3 {
            break;
        }
    }
    assert!(came > 0, "no key came during the later pass");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A paragraph typed in the first chapter, then letters in the seventh before
/// the pages after the paragraph are there, and back: each key's compile
/// starts beside the letter typed, not at the paragraph (the owner's
/// *Infinite Descent*, from page 272 to page 443: 170 pages and 8.3 s before
/// the first letter showed). The paragraph's page keeps its new text
/// meanwhile, no page that lacks the paragraph counts as current, and a
/// compile that ends has taken everything up.
#[test]
fn a_jump_to_another_chapter_starts_beside_the_letter_typed() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    // (the output beside the project, as the Mac app has it, and in it)
    for out in ["out", "proj/out"] {
        jump_between_chapters(out, false);
    }
}

/// The same in a paper of one file: the paragraph, some lines longer, is
/// before the letters in the file they are typed in.
#[test]
fn a_jump_within_a_file_starts_beside_the_letter_typed() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    jump_between_chapters("out", true);
}

/// What a host sent since it was last asked: `(compile, page)` for each PAGE,
/// and each compile's DONE.
#[derive(Default)]
struct Sent {
    cur: i64,
    pages: Vec<(i64, u32)>,
    done: BTreeMap<i64, Json>,
    marks: Option<Json>,
}

fn jump_between_chapters(out: &str, one_file: bool) {
    // As many pages at most from a compile's restart to the page typed on.
    const NEAR: i64 = 10;
    let base = common::fresh_dir("flashtex-host-jump");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join(out));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 8);
    if one_file {
        put_in_one_file(&proj, 8);
    }
    let (host, scratch) = (start_host("ju"), start_host("js"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let path = |chapter: usize| match one_file {
        true => "main.tex".to_string(),
        false => format!("ch{chapter}.tex"),
    };
    let place = |view: &View, chapter: usize, p: usize| {
        let file = &path(chapter);
        let t = std::fs::read_to_string(proj.join(file)).unwrap();
        let from = t.find(&format!("\\chapter{{Chapter {chapter}}}")).unwrap();
        (p..p + 9)
            .find_map(|p| {
                let at = from + t[from..].find(&format!("end of paragraph {p}."))?;
                let line = t[..at].matches('\n').count() as u32 + 1;
                Some((at as u64, page_of_line(view, line, file)?))
            })
            .expect("a paragraph on one page")
    };
    let key = |id: i64, chapter: usize, at: u64, insert: &str, page: u32| {
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(page);
        r.edits = vec![Edit {
            path: path(chapter),
            offset: at,
            delete: 0,
            insert: insert.into(),
        }];
        r
    };
    let mut sent = Sent::default();
    // Takes what comes until compile `id` has sent `page`, or (`None`) ended.
    // `first`: from that page on nothing is current, and `old`, that page's
    // text before the paragraph, is not sent.
    let wait = |c: &mut Client,
                view: &mut View,
                sent: &mut Sent,
                (id, page): (i64, Option<u32>),
                first: Option<(u32, &Page)>| loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => sent.cur = j.int_field("id").unwrap(),
            Event::Font(f) => {
                view.fonts.insert(f.id, f.key);
            }
            Event::Sources(s) => {
                view.files.extend(s.files);
                view.spans
                    .extend(s.spans.into_iter().map(|(i, f, l)| (i, (f, l))));
            }
            Event::Page(p) => {
                let i = p.index;
                if let Some((a, old)) = first {
                    assert!(
                        i != a || p.items != old.items,
                        "compile {} sent page {a} without the paragraph typed on it",
                        sent.cur
                    );
                }
                sent.pages.push((sent.cur, i));
                view.page_fonts.insert(i, view.fonts.clone());
                view.pages.insert(i, p);
                if (sent.cur, Some(i)) == (id, page) {
                    return;
                }
            }
            Event::Pages(j) => {
                if let Some((a, _)) = first {
                    let current = j.get("current").and_then(Json::as_array).unwrap();
                    let last = current
                        .last()
                        .and_then(|r| r.as_array()?.last()?.as_i64())
                        .unwrap_or(-1);
                    assert!(
                        last <= a as i64
                            && j.get("complete").and_then(Json::as_bool) == Some(false),
                        "pages after page {a} lack the paragraph: {j}"
                    );
                }
                sent.marks = Some(j);
            }
            Event::Done(d) => {
                let of = d.int_field("id").unwrap();
                sent.done.insert(of, d);
                if of == id {
                    return;
                }
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    };
    // The compile ended with every page current, and the files and pages are
    // a from-scratch compile's.
    let settled = |view: &mut View, sent: &Sent, id: i64, what: &str| {
        let d = &sent.done[&id];
        assert_eq!(d.str_field("status"), Some("ok"), "{what}: {d}");
        let marks = sent.marks.as_ref().expect("PAGES");
        assert_eq!(marks.int_field("id"), Some(id), "{what}: {marks}");
        assert_eq!(
            marks.get("complete").and_then(Json::as_bool),
            Some(true),
            "{what}: {marks}, {d}"
        );
        view.count = d.int_field("pages").unwrap() as usize;
        let count = view.count;
        view.pages.retain(|&i, _| (i as usize) < count);
        // (`id`: a directory the from-scratch host has not seen)
        let (p2, o2) = snapshot(&base, &proj, &out, &id.to_string());
        compare_with_scratch(&scratch.1, view, &proj, &out, &p2, &o2, "main.tex", what);
        let chapters = if one_file { 0 } else { 8 };
        for n in (1..=chapters).map(|c| format!("ch{c}.aux")) {
            let read = |d: &Path| std::fs::read(d.join(&n)).unwrap();
            assert!(read(&out) == read(&o2), "{what}: {n} differs");
        }
        let read = |d: &Path| std::fs::read(d.join("main.aux")).unwrap();
        assert!(read(&out) == read(&o2), "{what}: main.aux differs");
    };
    // No compile but the last of `ids` ended, and each started near `page`.
    let near = |sent: &Sent, ids: std::ops::Range<i64>, page: u32, what: &str| {
        for i in ids {
            let d = &sent.done[&i];
            let from = d.int_field("restart_page").unwrap();
            let n = d.int_field("typeset_pages").unwrap();
            assert!(
                (page as i64 - from).abs() <= NEAR && n <= 2 * NEAR,
                "{what}: compile {i} began at page {from} and typeset {n} for page {page}: {d}"
            );
        }
    };

    let more = "more words and glue here. ".repeat(80) + "\n\n";
    // (as far as what is typed before them moves the letters far on)
    let along = |n: usize| if one_file { n as u64 } else { 0 };
    for (round, what) in ["back again", "and a compile without an edit"]
        .into_iter()
        .enumerate()
    {
        // The paragraph, then letters far on, each once the last one shows.
        let (at1, a) = place(&view, 1, 4 + round);
        let (at7, p) = place(&view, 7, 30);
        let at7 = at7 + along(more.len());
        let old = view.pages[&a].clone();
        let first = Some((a, &old));
        id += 1;
        c.compile(&key(id, 1, at1, &more, a)).unwrap();
        wait(&mut c, &mut view, &mut sent, (id, Some(a)), None);
        let from = id + 1;
        for k in 0..6 {
            id += 1;
            c.compile(&key(id, 7, at7 + k, "x", p)).unwrap();
            wait(&mut c, &mut view, &mut sent, (id, Some(p)), first);
        }
        id += 1;
        if round == 0 {
            // A letter after the paragraph, while the pass that takes it up
            // runs: its page first, and the text typed far on stays.
            let at = at1 + more.len() as u64;
            c.compile(&key(id, 1, at, "x", a + 1)).unwrap();
        } else {
            c.compile(&req(id, &proj, &out, "main.tex")).unwrap();
        }
        wait(&mut c, &mut view, &mut sent, (id, None), None);
        near(&sent, from..id, p, what);
        settled(&mut view, &sent, id, what);
    }

    // A letter on the page after the paragraph's, and the first one far on,
    // when the paragraph's run, from the chapter's start (page numbers moved
    // in the last round), has typeset past both pages: that run lacks a
    // letter behind it. Kept for the pages before it, it was all there was of
    // the document, and the next compile typeset every page up to the letter
    // far on.
    let (at1, a) = place(&view, 1, 28);
    let (at2, _) = place(&view, 1, 32);
    let (at7, p) = place(&view, 7, 30);
    id += 1;
    c.compile(&key(id, 1, at1, &more, a)).unwrap();
    wait(&mut c, &mut view, &mut sent, (id, Some(a + 3)), None);
    id += 3;
    let at2 = at2 + more.len() as u64;
    let at7 = at7 + along(more.len() + 1);
    c.compile(&key(id - 2, 1, at2, "x", a + 1)).unwrap();
    c.compile(&key(id - 1, 7, at7, "x", p)).unwrap();
    wait(&mut c, &mut view, &mut sent, (id - 1, Some(p)), None);
    c.compile(&key(id, 7, at7 + 1, "x", p)).unwrap();
    wait(&mut c, &mut view, &mut sent, (id, None), None);
    let what = "after a letter the paragraph's run lacks";
    near(&sent, id - 1..id, p, what);
    settled(&mut view, &sent, id, what);

    // The other way: a paragraph far on, then letters in the first chapter.
    let (at7, p) = place(&view, 7, 20);
    let (at1, a) = place(&view, 1, 30);
    id += 1;
    c.compile(&key(id, 7, at7, &more, p)).unwrap();
    wait(&mut c, &mut view, &mut sent, (id, Some(p)), None);
    let from = id + 1;
    for k in 0..4 {
        id += 1;
        c.compile(&key(id, 1, at1 + k, "x", a)).unwrap();
        wait(&mut c, &mut view, &mut sent, (id, Some(a)), None);
    }
    wait(&mut c, &mut view, &mut sent, (id, None), None);
    near(&sent, from..id, a, "typed further up");
    settled(&mut view, &sent, id, "typed further up");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A paragraph put in early in a one-file paper and a letter far on: the
/// first pass is for the letter alone, and reads the file's later lines as
/// two further along. Another program has changed a file the run has open, so
/// that pass cannot go on from a page and runs from the start, on the file as
/// it is: every page names the lines a from-scratch compile does (those after
/// the paragraph were two too far along).
#[test]
fn a_jump_within_a_file_that_runs_from_the_start_names_the_right_lines() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-jump-cold");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 8);
    put_in_one_file(&proj, 8);
    let text = std::fs::read_to_string(proj.join("main.tex")).unwrap();
    let text = text.replace(
        "\\begin{document}\n",
        "\\begin{document}\n\\newwrite\\notes\n\\immediate\\openout\\notes=notes.txt\n\
         \\immediate\\write\\notes{begun}\n",
    );
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let (host, scratch) = (start_host("jcold"), start_host("jcolds"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let place = |chapter: usize, p: usize| {
        let from = text
            .find(&format!("\\chapter{{Chapter {chapter}}}"))
            .unwrap();
        let of = |p| {
            from + text[from..]
                .find(&format!("end of paragraph {p}."))
                .unwrap()
        };
        (p..p + 9)
            .find_map(|p| {
                let line = text[..of(p)].matches('\n').count() as u32 + 1;
                Some((of(p) as u64, page_of_line(&view, line, "main.tex")?))
            })
            .expect("a paragraph on one page")
    };
    let ((at1, _), (at7, page)) = (place(1, 5), place(7, 30));
    let more = "more words and glue here. ".repeat(80) + "\n\n";
    let insert = |offset: u64, insert: &str| Edit {
        path: "main.tex".into(),
        offset,
        delete: 0,
        insert: insert.into(),
    };
    // (the last edit is the one typed)
    let mut r = req(id + 1, &proj, &out, "main.tex");
    r.viewport = Some(page);
    r.edits = vec![insert(at1, &more), insert(at7 + more.len() as u64, "x")];
    let notes = out.join("notes.txt");
    let mut theirs = std::fs::read(&notes).unwrap();
    theirs.extend_from_slice(b"another program's line\n");
    std::fs::write(&notes, theirs).unwrap();
    let o = compile(&mut c, &mut view, &r);
    let why = o.done.str_field("cold_reason").unwrap_or_default();
    assert!(
        why.contains("cannot restore") && why.contains("notes.txt"),
        "not from the start, or for another reason: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "jcold");
    let what = "a jump within a file, from the start";
    compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", what);
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// `text`, one file with the words `What place N says` for each N of `keys`
/// (`page`: on which page, from N and its line): each key is typed there as soon as the last one's page
/// shows. Each compile starts within `NEAR` pages of its own key's page and
/// typesets few pages, and the last one's end is a from-scratch compile's.
fn typed_as_the_last_one_shows(
    name: &str,
    text: &str,
    keys: &[(usize, &str)],
    page: impl Fn(&View, usize, u32) -> u32,
) {
    const NEAR: i64 = 10;
    let base = common::fresh_dir(&format!("flashtex-host-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(proj.join("main.tex"), text).unwrap();
    let (host, scratch) = (start_host(name), start_host(&format!("{name}s")));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let place = |n: usize| {
        let at = text.find(&format!("What place {n} says")).unwrap() + "What".len();
        let line = text[..at].matches('\n').count() as u32 + 1;
        (at as u64, page(&view, n, line))
    };
    let places: Vec<(u64, u32)> = keys.iter().map(|&(n, _)| place(n)).collect();
    let first = id + 1;
    let key = |k: usize| {
        let mut r = req(first + k as i64, &proj, &out, "main.tex");
        // (further on by what the keys before it put in before it)
        let before = keys[..k].iter().zip(&places);
        let along: usize = before
            .filter(|(_, (at, _))| *at < places[k].0)
            .map(|((_, t), _)| t.len())
            .sum();
        r.viewport = Some(places[k].1);
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: places[k].0 + along as u64,
            delete: 0,
            insert: keys[k].1.into(),
        }];
        r
    };
    c.compile(&key(0)).unwrap();
    let (mut sent, mut started) = (0, 0);
    let last = loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => started = (j.int_field("id").unwrap() - first) as usize,
            Event::Font(f) => {
                view.fonts.insert(f.id, f.key);
            }
            Event::Sources(s) => {
                view.files.extend(s.files);
                view.spans
                    .extend(s.spans.into_iter().map(|(i, f, l)| (i, (f, l))));
            }
            Event::Page(p) => {
                let index = p.index;
                view.page_fonts.insert(index, view.fonts.clone());
                view.pages.insert(index, p);
                if started == sent && index == places[sent].1 && sent + 1 < keys.len() {
                    sent += 1;
                    c.compile(&key(sent)).unwrap();
                }
            }
            Event::Done(d) => {
                let k = (d.int_field("id").unwrap() - first) as usize;
                if k + 1 == keys.len() {
                    break d;
                }
                let from = d.int_field("restart_page").unwrap();
                let n = d.int_field("typeset_pages").unwrap();
                let page = places[k].1 as i64;
                assert!(
                    (page - from).abs() <= NEAR && n <= 2 * NEAR,
                    "key {k}: began at page {from} and typeset {n} for page {page}: {d}"
                );
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    };
    assert_eq!(last.str_field("status"), Some("ok"), "{last}");
    view.count = last.int_field("pages").unwrap() as usize;
    let count = view.count;
    view.pages.retain(|&i, _| (i as usize) < count);
    let (p2, o2) = snapshot(&base, &proj, &out, "typed");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "typed",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A deck of slides in one file, with a label typed on a slide in its middle
/// (the slides after it never converge: the `.aux` is another one): a letter
/// near the start, one near the end and one between, each as soon as the last
/// one shows. Each compile starts near its own slide (a 118-slide deck
/// typeset the 80 slides up to the letter near the end, and that letter and
/// the next waited 1.4 s), and the last one's end is a from-scratch
/// compile's.
#[test]
fn jumps_in_a_deck_start_beside_the_letter_typed() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let mut deck = String::from("\\documentclass{beamer}\n\\begin{document}\n");
    for n in 1..=55 {
        deck += &format!(
            "\\begin{{frame}}{{Frame {n}}}\nSome words of frame {n} on both of its slides, \
             enough of them for a line or two.\n\\pause\n\nWhat place {n} says at its end \
             comes on the second slide alone.\n\\end{{frame}}\n"
        );
    }
    deck += "\\end{document}\n";
    let keys = [(38, "\\label{typed}"), (2, "x"), (50, "y"), (18, "w")];
    // (a frame's second slide: beamer reads the frame whole, and both slides
    // are of its last line)
    typed_as_the_last_one_shows("deck", &deck, &keys, |view, frame, _| {
        assert_eq!(view.count, 110, "two slides a frame");
        2 * frame as u32 - 1
    });
}

/// A paper in one file: a label and a few letters typed in one paragraph,
/// each stopping the run of the one before it on the pages after it, then a
/// letter far on, one far back and one far on again. The runs stopped beside
/// the paragraph go back to their checkpoint before it and leave the pages
/// after them as they were (`Session::go_back`): kept, they were all there
/// was of the document, and the first letter far on typeset every page from
/// the paragraph to its own (a 41-page paper, 1.1 s).
#[test]
fn a_jump_after_typing_in_a_paper_starts_beside_the_letter_typed() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let mut paper = String::from("\\documentclass{article}\n\\begin{document}\n");
    for n in 1..=70 {
        paper += &format!("\\section{{Section {n}}}\\label{{s{n}}}\n");
        for k in 0..6 {
            let words = "some words of a paragraph with $a_1+b^2$ in it, ".repeat(8);
            paper += &format!("Paragraph {k} of section \\ref{{s{n}}}: {words}\n\n");
        }
        paper += &format!("What place {n} says is short.\n\\newpage\n");
    }
    paper += "\\end{document}\n";
    let keys = [
        (20, "\\label{typed}"),
        (20, "x"),
        (20, "y"),
        (20, "z"),
        (20, "w"),
        (60, "x"),
        (8, "y"),
        (45, "z"),
    ];
    typed_as_the_last_one_shows("paper", &paper, &keys, |view, _, line| {
        page_of_line(view, line, "main.tex").expect("a line on one page")
    });
}

/// A paper that looks at its own file's size near its start, as LaTeX's
/// `\\include` does at a chapter's (*Infinite Descent*'s sections): a new
/// paragraph, then a letter far on while the paragraph's pages are still
/// made. The size holds every restart point back to its read, the letter's
/// too, which hid that the letter is far from the paragraph: its page came
/// after every page between the two (1.0 s in the book).
#[test]
fn a_jump_in_a_file_whose_size_was_read_starts_beside_the_letter_typed() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let mut paper = String::from("\\documentclass{article}\n\\begin{document}\n");
    for n in 1..=70 {
        paper += &format!("\\section{{Section {n}}}\n");
        for k in 0..6 {
            let words = "some words of a paragraph with $a_1+b^2$ in it, ".repeat(8);
            paper += &format!("Paragraph {k} of section {n}: {words}\n\n");
        }
        if n == 3 {
            paper += "\\ifnum\\pdffilesize{main.tex}>0 \\fi\n";
        }
        paper += &format!("What place {n} says is short.\n\\newpage\n");
    }
    paper += "\\end{document}\n";
    let keys = [
        (20, "x"),
        (20, "\n\nHere is"),
        (20, "y"),
        (60, "x"),
        (60, "y"),
        (45, "z"),
    ];
    typed_as_the_last_one_shows("size", &paper, &keys, |view, _, line| {
        page_of_line(view, line, "main.tex").expect("a line on one page")
    });
}

/// While a paragraph typed in the first chapter waits for the pass after the
/// one for letters typed in the seventh, an export has both, and a host that
/// ends then leaves nothing that a reopen would take for the document.
#[test]
fn an_export_and_a_reopen_have_an_edit_that_still_waits() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-jump-out");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    write_book(&proj, 8);
    let env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    let mut host = start_host_env("jo", &env);
    let scratch = start_host("jos");
    let mut c = Client::connect(&host.1).unwrap();
    let mut id = 0;
    let settle = |c: &mut Client, id: &mut i64| {
        let mut view = View::default();
        for _ in 0..4 {
            *id += 1;
            let o = compile(c, &mut view, &req(*id, &proj, &out, "main.tex"));
            assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        view
    };
    let mut view = settle(&mut c, &mut id);
    // (as the Mac app exports: a compile without an edit, and at its DONE one
    // run on a copy of the output directory)
    let export = |c: &mut Client, id: &mut i64| {
        let mut pdf = None;
        for export in [false, true] {
            *id += 1;
            let mut r = req(*id, &proj, &out, "main.tex");
            r.export = export;
            c.compile(&r).unwrap();
            pdf = loop {
                match c.next_event().unwrap().expect("host closed the connection") {
                    Event::Done(d) if d.int_field("id") == Some(*id) => {
                        assert_eq!(d.str_field("status"), Some("ok"), "{d}");
                        break d.str_field("pdf").map(PathBuf::from);
                    }
                    Event::Error(e) => panic!("host error: {e}"),
                    _ => {}
                }
            };
        }
        std::fs::read(pdf.expect("the export's PDF")).unwrap()
    };
    for round in 0..7 {
        // The paragraph, and once its page shows a letter far on.
        for (file, p, insert) in [
            (
                "ch1.tex",
                4,
                "more words and glue here. ".repeat(80) + "\n\n",
            ),
            ("ch7.tex", 30, "x".to_string()),
        ] {
            let t = std::fs::read_to_string(proj.join(file)).unwrap();
            let (at, page) = (p + round..p + 12)
                .find_map(|p| {
                    let at = t.find(&format!("end of paragraph {p}."))?;
                    let line = t[..at].matches('\n').count() as u32 + 1;
                    Some((at as u64, page_of_line(&view, line, file)?))
                })
                .expect("a paragraph on one page");
            id += 1;
            let mut r = req(id, &proj, &out, "main.tex");
            r.viewport = Some(page);
            r.edits = vec![Edit {
                path: file.into(),
                offset: at,
                delete: 0,
                insert,
            }];
            c.compile(&r).unwrap();
            let mut cur = 0;
            loop {
                match c.next_event().unwrap().expect("host closed the connection") {
                    Event::Started(j) => cur = j.int_field("id").unwrap(),
                    Event::Page(p) if (cur, p.index) == (id, page) => break,
                    Event::Done(d) => assert_ne!(d.int_field("id"), Some(id), "{d}"),
                    Event::Error(e) => panic!("host error: {e}"),
                    _ => {}
                }
            }
        }
        // (while the first pass runs, as it ends, and in the pass after it)
        if let Some(ms) = [0, 10, 40, 120, 300].get(round) {
            std::thread::sleep(Duration::from_millis(*ms));
            let waiting = export(&mut c, &mut id);
            // (a new client: this one's view missed what came above)
            c = Client::connect(&host.1).unwrap();
            view = settle(&mut c, &mut id);
            let settled = export(&mut c, &mut id);
            if waiting != settled {
                std::fs::write(base.join("waiting.pdf"), &waiting).unwrap();
                std::fs::write(base.join("settled.pdf"), &settled).unwrap();
                panic!(
                    "round {round}: the export of a document with an edit waiting differs from \
                     the settled one's: {}",
                    base.display()
                );
            }
        } else {
            // (ended at once, and once the pass after the first has begun)
            std::thread::sleep(Duration::from_millis(150 * (round as u64 - 5)));
            drop(c);
            drop(host);
            host = start_host_env("jo", &env);
            c = Client::connect(&host.1).unwrap();
            view = settle(&mut c, &mut id);
        }
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("j{round}"));
        let what = format!("round {round}");
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", &what);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Issue #2808: an undo while the edit's long run is still shipping pages.
/// The edit (a word replaced on every page) runs, ships several pages, and
/// is stopped by the undo, which puts the text back as the complete run
/// had it. The stopped run is abandoned for that complete run; the undo's
/// run converged with it a page or two after its restart and kept its later
/// pages, but the client (and the host's page cache) held the stopped run's
/// versions of them: the preview kept the undone text, status "ok". Every
/// page the client holds must equal a from-scratch compile afterwards.
#[test]
fn an_undo_during_a_long_run_leaves_none_of_its_pages() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-undo-stopped");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = article(300);
    std::fs::write(proj.join(main), &text).unwrap();
    let host = start_host("u");
    let scratch = start_host("v");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    // `:%s/lorem/LOREMQ/g`: from the first occurrence to the end, as one edit
    let from = text.find("lorem").expect("lorem");
    let end = text.rfind("\\end{document}").unwrap();
    let old = &text[from..end];
    let new = old.replace("lorem", "LOREMQ");
    assert!(
        new.matches("LOREMQ").count() > 40,
        "the word is on every page"
    );
    let (id1, id2) = (id + 1, id + 2);
    let mut r1 = req(id1, &proj, &out, main);
    r1.edits = vec![Edit {
        path: main.into(),
        offset: from as u64,
        delete: old.len() as u64,
        insert: new.clone(),
    }];
    let mut r2 = req(id2, &proj, &out, main);
    r2.edits = vec![Edit {
        path: main.into(),
        offset: from as u64,
        delete: new.len() as u64,
        insert: old.to_string(),
    }];
    c.compile(&r1).unwrap();
    // the undo once the edit's run has shipped some pages
    let mut shipped = 0;
    let mut undo_sent = false;
    let mut dones = vec![];
    while dones.len() < 2 {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => {
                if j.get("keep").and_then(Json::as_bool) != Some(true) {
                    view = View::default();
                }
            }
            Event::Font(f) => {
                view.fonts.insert(f.id, f.key);
            }
            Event::Sources(s) => {
                for (i, p) in s.files {
                    view.files.insert(i, p);
                }
                for (i, f, l) in s.spans {
                    view.spans.insert(i, (f, l));
                }
            }
            Event::Page(p) => {
                view.page_fonts.insert(p.index, view.fonts.clone());
                view.pages.insert(p.index, p);
                if !undo_sent {
                    shipped += 1;
                    if shipped == 8 {
                        c.compile(&r2).unwrap();
                        undo_sent = true;
                    }
                }
            }
            Event::Done(d) => {
                if !undo_sent {
                    // (the edit's run ended before the undo: send it now)
                    c.compile(&r2).unwrap();
                    undo_sent = true;
                }
                dones.push(d)
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    assert_eq!(dones[0].int_field("id"), Some(id1));
    assert_eq!(dones[1].int_field("id"), Some(id2));
    assert_eq!(dones[1].str_field("status"), Some("ok"), "{}", dones[1]);
    assert_eq!(
        dones[0].str_field("status"),
        Some("cancelled"),
        "the edit's run was to be stopped by the undo: {}",
        dones[0]
    );
    let count = dones[1].int_field("pages").unwrap_or(0) as usize;
    view.count = count;
    view.pages.retain(|&i, _| (i as usize) < count);
    let (p2, o2) = snapshot(&base, &proj, &out, "undo");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        main,
        "after the undo",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Typing during a document's first compile (lane recover, 2026-12-12): the
/// app opened Infinite Descent x2 and typed on page 887 while its cold
/// compile ran, and the book settled at 31 to 1,130 pages, "recovered",
/// with undefined references. Each keystroke's edit is ahead of the cold
/// run, so the compile continues the stopped run (`Session::finish`); the
/// run kept the news of the compile that stopped it (`Obs::newer_seen`,
/// asked after a held stop) and stopped again at its first checkpoint with
/// nothing newer waiting, and that compile's `DONE` was the paused run's
/// pages so far, `error` (exit code -2), as the last result. Here the keys
/// come in a burst, each once the compile before it has started: none may
/// end `error`, and the last one's pages equal a from-scratch compile.
#[test]
fn typing_during_the_first_compile_settles_as_a_scratch_compile() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-coldtype");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, late) = ("main.tex", "late.tex");
    // The article's last paragraphs in a file of their own, `\input` at the
    // end: a key there is ahead of the cold run (the book's chapter files).
    let text = article(200);
    let body = text.strip_suffix("\\end{document}\n").unwrap();
    let cut = body[..body.len() * 9 / 10].rfind("\n\n").unwrap() + 2;
    std::fs::write(
        proj.join(main),
        format!("{}\\input{{late}}\n\\end{{document}}\n", &body[..cut]),
    )
    .unwrap();
    std::fs::write(proj.join(late), &body[cut..]).unwrap();
    let host = start_host("ct");
    let scratch = start_host("cu");
    // The last prose line: ahead of the cold run while the keys come.
    let text = std::fs::read_to_string(proj.join(late)).unwrap();
    let lines: Vec<&str> = text.split('\n').collect();
    let line = (0..lines.len())
        .rev()
        .find(|&i| {
            let t = lines[i];
            t.split(' ').count() > 6 && !t.trim_start().starts_with('%') && !t.starts_with('\\')
        })
        .expect("a prose line");
    let (w, _) = middle_word(lines[line]).expect("a word");
    let offset = (lines[..line].iter().map(|l| l.len() + 1).sum::<usize>() + w) as u64;
    // An even number of keys: a letter typed, then deleted.
    const KEYS: i64 = 40;
    let key = |k: i64| {
        let mut r = req(k + 2, &proj, &out, main);
        r.edits = vec![Edit {
            path: late.into(),
            offset,
            delete: if k % 2 == 0 { 0 } else { 1 },
            insert: if k % 2 == 0 {
                "q".into()
            } else {
                String::new()
            },
        }];
        r
    };
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    c.compile(&req(1, &proj, &out, main)).unwrap();
    let last = KEYS + 1;
    // The first key once the cold run has a few pages; each later one as
    // soon as the compile before it has started (it stops at its first
    // checkpoint: a held one, `REQ_PREEMPT`, once retention's pace falls
    // there), and the last one runs to the end.
    let (mut sent, mut cold_pages, mut dones) = (0i64, 0usize, vec![]);
    let mut last_done = None;
    while last_done.is_none() {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => {
                let id = j.int_field("id").unwrap_or(0);
                if sent > 0 && sent < KEYS && id == sent + 1 {
                    c.compile(&key(sent)).unwrap();
                    sent += 1;
                }
                if j.get("keep").and_then(Json::as_bool) != Some(true) {
                    view = View::default();
                }
            }
            Event::Font(f) => {
                view.fonts.insert(f.id, f.key);
            }
            Event::Sources(s) => {
                for (i, p) in s.files {
                    view.files.insert(i, p);
                }
                for (i, f, l) in s.spans {
                    view.spans.insert(i, (f, l));
                }
            }
            Event::Page(p) => {
                view.page_fonts.insert(p.index, view.fonts.clone());
                view.pages.insert(p.index, p);
                cold_pages += 1;
                if sent == 0 && cold_pages == 5 {
                    c.compile(&key(0)).unwrap();
                    sent = 1;
                }
            }
            Event::Done(d) => {
                if d.int_field("id") == Some(last) {
                    last_done = Some(d.clone());
                }
                dones.push(d);
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    let cancelled = dones
        .iter()
        .filter(|d| d.str_field("status") == Some("cancelled"))
        .count();
    for d in &dones {
        assert_ne!(
            d.str_field("status"),
            Some("error"),
            "a compile with nothing newer waiting ended stopped: {d}"
        );
    }
    let done = last_done.unwrap();
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    assert!(cancelled > 0, "no compile was preempted: {dones:?}");
    let count = done.int_field("pages").unwrap_or(0) as usize;
    view.count = count;
    view.pages.retain(|&i, _| (i as usize) < count);
    let (p2, o2) = snapshot(&base, &proj, &out, "c");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        main,
        "typed during the first compile",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A new document with an `\include`d chapter, then a label in the root file
/// and one in the chapter. The pass after the first label restarts where
/// `\document` starts, since the `.aux` has another length. It left the wait
/// for the `.aux`'s open on, so the anchor moved to the open that
/// `\end{document}` makes in a later pass, at a checkpoint the next pass gave
/// up: "checkpoint N has no host record", and the compile failed (lane
/// WRONG-PAGES).
#[test]
fn a_label_in_a_new_document_and_one_in_its_chapter_compile() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-new-labels");
    let (proj, p2) = (base.join("proj"), base.join("scratch"));
    // the texts typed: in the edits alone, as the app sends them
    let mut texts = BTreeMap::from([
        (
            "main.tex",
            "\\documentclass{article}\n\\begin{document}\n\\include{ch}\n\nWords.\n\\end{document}\n".to_string(),
        ),
        ("ch.tex", "Some words.\n".to_string()),
    ]);
    let write = |dir: &Path, texts: &BTreeMap<&str, String>| {
        std::fs::create_dir_all(dir).unwrap();
        for (f, t) in texts {
            std::fs::write(dir.join(f), t).unwrap();
        }
    };
    write(&proj, &texts);
    let host = start_host("new-labels");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &proj, "main.tex"));
    let at = texts["main.tex"].find("Words").unwrap();
    for (id, path, at, insert) in [
        (2, "main.tex", at, "A\\label{one}.\n\n"),
        (3, "ch.tex", 0, "\\label{two}"),
        (4, "ch.tex", 0, "More. "),
    ] {
        texts.get_mut(path).unwrap().insert_str(at, insert);
        let mut r = req(id, &proj, &proj, "main.tex");
        r.edits = vec![Edit {
            path: path.into(),
            offset: at as u64,
            delete: 0,
            insert: insert.into(),
        }];
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    }
    let _ = c.bye();
    write(&p2, &texts);
    let scratch = start_host("new-labels-scratch");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &proj,
        &p2,
        &p2,
        "main.tex",
        "new labels",
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// LIVE-30MS, TYPING-50MS: typing faster than the edited page arrives must
/// not starve the preview. No incremental compile is stopped by newer work
/// before its changed page: each sends it even when superseded (then stops,
/// `cancelled`); and what the client holds at the end still equals a
/// from-scratch compile.
#[test]
fn a_superseded_compile_still_sends_its_edited_page() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-antistarve");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    std::fs::write(proj.join(main), article(40)).unwrap();
    let host = start_host("s");
    let scratch = start_host("t");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    // A prose line about two thirds in.
    let text = String::from_utf8_lossy(&std::fs::read(proj.join(main)).unwrap()).into_owned();
    let lines: Vec<&str> = text.split('\n').collect();
    let prose: Vec<usize> = (0..lines.len())
        .filter(|&i| {
            let t = lines[i];
            t.split(' ').count() > 6 && !t.trim_start().starts_with('%') && !t.starts_with('\\')
        })
        .collect();
    let line = prose[prose.len() * 2 / 3];
    let (w, _) = middle_word(lines[line]).expect("a word");
    let offset: usize = lines[..line].iter().map(|l| l.len() + 1).sum::<usize>() + w;
    let mut sent_superseded = 0;
    for round in 0..5u64 {
        // three keystrokes, each sent as soon as the one before has started
        let ids: Vec<i64> = (1..=3).map(|n| id + n).collect();
        id += 3;
        let reqs: Vec<CompileRequest> = ids
            .iter()
            .enumerate()
            .map(|(n, &i)| {
                let mut r = req(i, &proj, &out, main);
                r.edits = vec![Edit {
                    path: main.into(),
                    offset: offset as u64 + (n as u64 + round) % 2,
                    delete: 0,
                    insert: ["xy", "z", "w"][n].into(),
                }];
                r
            })
            .collect();
        c.compile(&reqs[0]).unwrap();
        let (mut current, mut dones) = (0, vec![]);
        let mut pages: HashMap<i64, usize> = HashMap::new();
        while dones.len() < 3 {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Started(j) => {
                    current = j.int_field("id").unwrap_or(0);
                    if let Some(n) = ids.iter().position(|&i| i == current) {
                        if n + 1 < reqs.len() {
                            c.compile(&reqs[n + 1]).unwrap();
                        }
                    }
                    if j.get("keep").and_then(Json::as_bool) != Some(true) {
                        view = View::default();
                    }
                }
                Event::Font(f) => {
                    view.fonts.insert(f.id, f.key);
                }
                Event::Sources(s) => {
                    for (i, p) in s.files {
                        view.files.insert(i, p);
                    }
                    for (i, f, l) in s.spans {
                        view.spans.insert(i, (f, l));
                    }
                }
                Event::Page(p) => {
                    *pages.entry(current).or_default() += 1;
                    view.page_fonts.insert(p.index, view.fonts.clone());
                    view.pages.insert(p.index, p);
                }
                Event::Done(d) => dones.push(d),
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
        assert_eq!(dones[2].int_field("id"), Some(ids[2]));
        assert_eq!(dones[2].str_field("status"), Some("ok"), "{}", dones[2]);
        // a compile superseded while it ran (the next keystroke was sent
        // as soon as it started) still sent its changed page
        let cancelled = |d: &Json| d.str_field("status") == Some("cancelled");
        let ran =
            |d: &Json| d.get("stages").is_some() && d.str_field("mode") == Some("incremental");
        for (n, d) in dones[..2].iter().enumerate() {
            if cancelled(d) && ran(d) {
                assert!(
                    pages.get(&ids[n]).copied().unwrap_or(0) >= 1,
                    "round {round}: superseded compile {n} sent no page: {d}"
                );
                sent_superseded += 1;
            }
        }
        let dones = [dones[0].clone(), dones[2].clone()];
        let count = dones[1].int_field("pages").unwrap_or(0) as usize;
        view.count = count;
        view.pages.retain(|&i, _| (i as usize) < count);
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("s{round}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("superseded round {round}"),
        );
    }
    // The next keystroke is sent as soon as a compile has started: without
    // the protection it would stop at its first checkpoint, long before its
    // page, in practice every time; once at least, or the test proved
    // nothing.
    eprintln!(
        "{sent_superseded} of 10 compiles were superseded while they ran and sent their page"
    );
    assert!(
        sent_superseded >= 1,
        "no compile was superseded while it ran: the protection was not exercised"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// READ-REVALIDATE's comparison after the run (REVALIDATE.md §10) as a
/// client sees it: the edited page itself prints whether the chapter is
/// over a size, so the page sent on trust by the keystroke that crosses it
/// shows the old text. The right page must follow before that compile's
/// `DONE`, and what the client then holds must be a scratch compile's.
#[test]
fn a_page_sent_on_trust_is_sent_again_before_done() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-trust");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let chapter = |c: usize| -> String {
        format!("\\chapter{{Chapter {c}}}\n")
            + &(0..40)
                .map(|i| {
                    format!(
                        "Chapter {c} paragraph {i} is \\late, and has enough text to fill a \
                         few lines of the page so that the chapter ships several pages; math \
                         $a^{i}+b$ and more words to make it long enough.\n\n"
                    )
                })
                .collect::<String>()
    };
    let ch3 = chapter(3);
    let doc = format!(
        "\\documentclass[openany]{{book}}\n\\begin{{document}}\n\\def\\late{{small}}\n\
         \\input{{ch1}}\n\\input{{ch2}}\n\
         \\clearpage\n\
         \\ifnum\\pdffilesize{{ch3.tex}}>{} \\gdef\\late{{large}}\\fi\\penalty0\n\
         \\csname @@input\\endcsname ch3.tex\n\\input{{ch4}}\n\\end{{document}}\n",
        ch3.len() + 4
    );
    for (name, text) in [
        ("ch1.tex", chapter(1)),
        ("ch2.tex", chapter(2)),
        ("ch3.tex", ch3.clone()),
        ("ch4.tex", chapter(4)),
        ("main.tex", doc),
    ] {
        std::fs::write(proj.join(name), text).unwrap();
    }
    let host = start_host("trust");
    let scratch = start_host("trusts");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    // (a paragraph late in the chapter, on one page)
    let (at, page) = (20..40)
        .find_map(|i| {
            let at = ch3.find(&format!("paragraph {i} is"))? + format!("paragraph {i}").len();
            let line = 1 + ch3[..at].matches('\n').count() as u32;
            Some((at, page_of_line(&view, line, "ch3.tex")?))
        })
        .expect("a paragraph on one page");
    // (5 letters are over the bound: keys 4 and 9 cross it, up and down)
    let (mut held, mut corrected) = (0, 0);
    for k in 0..12usize {
        id += 1;
        let mut r = req(id, &proj, &out, "main.tex");
        let typed = !(7..12).contains(&k);
        r.edits = vec![Edit {
            path: "ch3.tex".into(),
            offset: at as u64,
            delete: u64::from(!typed),
            insert: if typed { "x".into() } else { String::new() },
        }];
        r.viewport = Some(page);
        let o = compile(&mut c, &mut view, &r);
        let flag = |f: &str| o.done.get(f).and_then(Json::as_bool) == Some(true);
        let sent = o.order.iter().filter(|&&p| p == page).count();
        eprintln!(
            "key {k}: after {}, held {}, the edited page {sent} times",
            flag("revalidated_after"),
            flag("revalidated")
        );
        assert!(
            sent >= 1,
            "key {k}: the edited page was not sent: {}",
            o.done
        );
        if flag("revalidated_after") {
            if flag("revalidated") {
                held += 1;
            } else {
                assert!(sent >= 2, "key {k}: not sent again: {}", o.done);
                corrected += 1;
            }
        }
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("t{k}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            "main.tex",
            &format!("key {k}"),
        );
    }
    assert!(held > 0, "no keystroke compared after its run");
    assert!(corrected > 0, "no page sent on trust was corrected");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// What a connection was sent of forms, and which forms its pages draw.
#[derive(Default)]
struct Forms {
    /// Form id -> its content hash, as last sent.
    sent: HashMap<u32, [u8; 32]>,
    /// Page index -> the forms its items draw (the last version sent).
    drawn: BTreeMap<u32, Vec<u32>>,
    /// Font ids sent, and the forms that arrived drawing a glyph of a font
    /// not sent before them (spec §5: every resource first).
    fonts: HashMap<u16, [u8; 32]>,
    unfonted: Vec<(u32, u16)>,
}

impl Forms {
    fn note(&mut self, ev: &Event) {
        let ids = |p: &Page| -> Vec<u32> {
            p.items
                .iter()
                .filter_map(|it| match it {
                    Item::Form { id, .. } => Some(*id),
                    _ => None,
                })
                .collect()
        };
        match ev {
            // (ids are valid until a STARTED says "keep": false, spec §5)
            Event::Started(j) if j.get("keep").and_then(Json::as_bool) != Some(true) => {
                *self = Forms::default()
            }
            Event::Font(f) => {
                self.fonts.insert(f.id, f.key);
            }
            Event::Form(f) => {
                self.sent.insert(f.index, f.hash);
                for it in &f.items {
                    if let Item::Glyph { font, .. } = it {
                        if !self.fonts.contains_key(font) {
                            self.unfonted.push((f.index, *font));
                        }
                    }
                }
            }
            Event::Page(p) => {
                self.drawn.insert(p.index, ids(p));
            }
            _ => {}
        }
    }

    /// Every form the pages below `count` draw was sent, and is the one a
    /// from-scratch compile sends under that id (`scratch`).
    fn check(&self, count: usize, scratch: &Forms, what: &str) {
        let mut drawn = 0;
        for (&page, ids) in self.drawn.range(..count as u32) {
            for id in ids {
                drawn += 1;
                let got = self.sent.get(id).unwrap_or_else(|| {
                    panic!("{what}: page {page} draws form {id}, which the host never sent")
                });
                assert_eq!(
                    Some(got),
                    scratch.sent.get(id),
                    "{what}: page {page}'s form {id} is not the scratch compile's"
                );
            }
        }
        assert!(drawn > 0, "{what}: no page draws a form");
        assert!(
            self.unfonted.is_empty(),
            "{what}: (form, font) drawn before the font was sent: {:?}",
            self.unfonted
        );
    }
}

/// One compile's events, noted in `forms`, up to its DONE.
fn compile_forms(c: &mut Client, forms: &mut Forms, req: &CompileRequest) -> Json {
    c.compile(req).unwrap();
    loop {
        let ev = c.next_event().unwrap().expect("host closed the connection");
        forms.note(&ev);
        match ev {
            Event::Done(d) => break d,
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
}

/// Spec §5: a `FORM` a page uses comes before that page or after it, but
/// before the next `PAGE` or `DONE`. A form the engine writes while no output
/// is wanted (its compile superseded) is cached, not sent; a page shipped
/// later that draws it must still get it. Here a run from the format is
/// superseded in its preamble, which writes a form at once
/// (`\immediate\pdfxform`, as pgf's shadings and fadings do); it stops past
/// S₀, and the next compile (nothing new) goes on with it and ships the
/// last page live: it draws the form, which no compile sent.
#[test]
fn a_page_shipped_after_a_superseded_preamble_gets_its_forms() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let mut doc = String::from(
        "\\documentclass{article}\n\
         % a while in the preamble before the form, so that the second\n\
         % COMPILE (sent at the first one's STARTED) supersedes the run first\n\
         \\newcount\\spin \\loop\\advance\\spin by 1 \\ifnum\\spin<400000 \\repeat\n\
         \\setbox0=\\hbox{\\vrule width 40pt height 12pt depth 3pt}\n\
         \\immediate\\pdfxform0\n\
         \\edef\\logo{\\noexpand\\pdfrefxform\\the\\pdflastxform\\relax}\n\
         \\begin{document}\n",
    );
    // (only the last page draws the form: a page the next compile delivers
    // from the cache, which the stopped run shipped, comes with its forms)
    for i in 0..3 {
        doc.push_str(&format!(
            "Page {i}: {}\\par\n{}\n\\newpage\n",
            if i == 2 { "\\logo" } else { "" },
            "Some words of the page, enough for a line or two. ".repeat(8)
        ));
    }
    doc.push_str("\\end{document}\n");
    let scratch = start_host("fs");
    let mut exercised = 0;
    for attempt in 0..3 {
        let base = common::fresh_dir(&format!("flashtex-host-forms-{attempt}"));
        let (proj, out) = (base.join("proj"), base.join("out"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(proj.join("main.tex"), &doc).unwrap();
        let host = start_host(&format!("f{attempt}"));
        let mut c = Client::connect(&host.1).unwrap();
        let mut forms = Forms::default();
        let (r1, r2) = (
            req(1, &proj, &out, "main.tex"),
            req(2, &proj, &out, "main.tex"),
        );
        c.compile(&r1).unwrap();
        let mut dones = vec![];
        while dones.len() < 2 {
            let ev = c.next_event().unwrap().expect("host closed the connection");
            forms.note(&ev);
            match ev {
                // the second as soon as the first has started (typing)
                Event::Started(j) if j.int_field("id") == Some(1) => c.compile(&r2).unwrap(),
                Event::Done(d) => dones.push(d),
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
        assert_eq!(dones[1].str_field("status"), Some("ok"), "{}", dones[1]);
        // The first ran (it has `stages`) and stopped before the last page:
        // the second shipped that page itself.
        if dones[0].str_field("status") == Some("cancelled")
            && dones[0].get("stages").is_some()
            && dones[0].int_field("typeset_pages").is_some_and(|n| n < 3)
        {
            exercised += 1;
        }
        let count = dones[1].int_field("pages").unwrap_or(0) as usize;
        assert_eq!(count, 3, "{}", dones[1]);
        let (p2, o2) = snapshot(&base, &proj, &out, "x");
        let mut s = Client::connect(&scratch.1).unwrap();
        let mut sf = Forms::default();
        let mut rs = CompileRequest::new(1, p2.to_str().unwrap(), "main.tex");
        rs.output_dir = Some(o2.to_str().unwrap().into());
        let sd = compile_forms(&mut s, &mut sf, &rs);
        assert_eq!(sd.str_field("mode"), Some("cold"), "{sd}");
        sf.check(count, &sf, "the scratch compile");
        forms.check(
            count,
            &sf,
            &format!("attempt {attempt} ({} then {})", dones[0], dones[1]),
        );
        let _ = s.bye();
        let _ = c.bye();
        let _ = std::fs::remove_dir_all(&base);
        if exercised > 0 {
            break;
        }
    }
    assert!(
        exercised > 0,
        "no attempt superseded the first compile before its last page: the case was not exercised"
    );
}

/// A persisted S₀ carries the forms its preamble wrote. pdfTeX writes an
/// `\immediate\pdfxform` at once (pgf's shadings and fadings: a beamer
/// theme, `\usetikzlibrary{fadings}`), so a host that opens the document
/// from a stored S₀, whose run starts after the preamble, never writes them;
/// its pages draw them all the same. It must send each before DONE (spec
/// §5), with the fonts its glyphs use, equal to a from-scratch compile's.
#[test]
fn a_reopen_from_a_persisted_s0_sends_the_preambles_forms() {
    reopened_preamble_forms(0);
}

/// The same after edits that each change the `.aux`, and so take the `.aux`
/// point again: the S₀ stored after them still has the forms. The host kept
/// the forms of its last eight such points only, and stored an S₀ older
/// than those without any: four letters typed in a section's title of a
/// beamer talk, and after a reopen its slides had lost their background.
#[test]
fn a_reopen_after_edits_of_the_aux_sends_the_preambles_forms() {
    reopened_preamble_forms(10);
}

/// A document whose preamble writes two forms is opened, its section's title
/// edited `edits` times, and opened by a second host from the stored S₀.
fn reopened_preamble_forms(edits: usize) {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir(&format!("flashtex-host-s0forms{edits}"));
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    // A rule, and a word in a font the body does not use, with its source
    // span (the preamble's line, named afresh by the new process).
    let mut doc = String::from(
        "\\documentclass{article}\n\
         \\setbox0=\\hbox{\\vrule width 40pt height 12pt depth 3pt}\n\
         \\immediate\\pdfxform0\n\
         \\edef\\rulemark{\\noexpand\\pdfrefxform\\the\\pdflastxform\\relax}\n\
         \\setbox0=\\hbox{\\normalfont\\bfseries Logo}\n\
         \\immediate\\pdfxform0\n\
         \\edef\\logo{\\noexpand\\pdfrefxform\\the\\pdflastxform\\relax}\n\
         \\begin{document}\n\\tableofcontents\n\\section{Title}\n",
    );
    for i in 0..3 {
        doc.push_str(&format!(
            "Page {i}: \\rulemark\\ \\logo\\par\n{}\n\\newpage\n",
            "Some words of the page, enough for a line or two. ".repeat(8)
        ));
    }
    doc.push_str("\\end{document}\n");
    std::fs::write(proj.join("main.tex"), &doc).unwrap();
    let cache_env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    let stored = || {
        std::fs::read_dir(&cache).is_ok_and(|d| {
            d.flatten()
                .any(|e| e.path().extension().is_some_and(|x| x == "s0"))
        })
    };
    let mut cold = Forms::default();
    {
        let host = start_host_env("s0fa", &cache_env);
        let mut c = Client::connect(&host.1).unwrap();
        for id in 1..=4 {
            let d = compile_forms(&mut c, &mut cold, &req(id, &proj, &out, "main.tex"));
            assert_eq!(d.str_field("status"), Some("ok"), "{d}");
            if d.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        for n in 1..=edits {
            if n == edits {
                // (the S₀ to open is the one stored after the last edit: the
                // idle host has stored the one before by now)
                std::thread::sleep(Duration::from_secs(2));
                let _ = std::fs::remove_dir_all(&cache);
                std::fs::create_dir_all(&cache).unwrap();
            }
            let title = format!("Title{}", "x".repeat(n));
            std::fs::write(proj.join("main.tex"), doc.replace("Title", &title)).unwrap();
            let r = req(10 + n as i64, &proj, &out, "main.tex");
            let d = compile_forms(&mut c, &mut cold, &r);
            assert_eq!(d.str_field("status"), Some("ok"), "{d}");
        }
        // (the writer thread writes S₀ after DONE; a host that ends does
        // not wait for it)
        let deadline = Instant::now() + Duration::from_secs(120);
        while !stored() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = c.bye();
    }
    assert!(stored(), "no S0 was stored");
    cold.check(3, &cold, "the first host");
    assert_eq!(cold.sent.len(), 2, "the preamble's two forms");
    let host = start_host_env("s0fb", &cache_env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut forms = Forms::default();
    let d = compile_forms(&mut c, &mut forms, &req(1, &proj, &out, "main.tex"));
    assert_eq!(d.str_field("status"), Some("ok"), "{d}");
    assert_eq!(
        d.str_field("mode"),
        Some("open"),
        "opened from the stored S0: {d}"
    );
    assert_eq!(d.int_field("pages"), Some(3), "{d}");
    forms.check(3, &cold, "opened from the stored S0");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A form a persisted S₀'s preamble wrote draws as it does in a
/// from-scratch compile in a process that opens S₀. tikz's `\\tikzfading`
/// writes its form at once, and a page that uses the fading draws it inside
/// a soft mask's group, which asks what the forms it draws read. The
/// process that opens S₀ never builds the preamble's form, and drew the
/// mask as unsupported (`gs /SMask`) where a from-scratch compile draws it
/// (edit fuzz, lane fuzz-3: a beamer theme's shadows after a reopen).
#[test]
fn a_reopen_from_a_persisted_s0_draws_the_preambles_fadings() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let src = common::fresh_dir("flashtex-s0-fading");
    let body = "Some words of the page, enough for a line or two. ".repeat(8);
    let mut t = String::from(
        "\\documentclass{article}\n\\usepackage{tikz}\n\\usetikzlibrary{fadings}\n\
         \\tikzfading[name=fade right, left color=transparent!0, right color=transparent!100]\n\
         \\begin{document}\n",
    );
    for i in 0..3 {
        t += &format!(
            "Page {i}: \\tikz\\fill[red,path fading=fade right] (0,0) rectangle (2,1);\n\n{body}\n\\newpage\n"
        );
    }
    t += "\\end{document}\n";
    std::fs::write(src.join("main.tex"), &t).unwrap();
    // (the reopen is compared before the first step: a letter typed)
    let typed = t.rfind("Some words").unwrap() + 5;
    let steps = format!(
        "{{\"file\":\"main.tex\",\"at\":{typed},\"delete\":0,\"insert\":\"x\",\"wire\":true}}\n"
    );
    let r = edit_fuzz::replay(
        &PdftexReopenFuzz {
            ladder: Some("2"),
            viewport: 0,
        },
        &src,
        "main.tex",
        &steps,
    );
    let _ = std::fs::remove_dir_all(&src);
    if let Err(e) = r {
        panic!("{e}");
    }
}

/// The nodes a persisted S₀'s preamble made keep their source spans in a
/// process that opens S₀, as in a from-scratch compile: a box the preamble
/// saved, which every page ships. The display list's side table, which
/// holds the spans, was left out of S₀'s file, so its glyphs came without
/// a span (edit fuzz, lane fuzz-3: what an error in an `\input` preamble
/// file typeset before `\begin{document}`, after a reopen).
#[test]
fn a_reopen_from_a_persisted_s0_keeps_the_preambles_spans() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let src = common::fresh_dir("flashtex-s0-side");
    let body = "Some words of the page, enough for a line or two. ".repeat(8);
    let mut t = String::from(
        "\\documentclass{article}\n\\newsavebox\\keptbox\n\\sbox\\keptbox{Saved in the preamble}\n\
         \\begin{document}\n",
    );
    for i in 0..3 {
        t += &format!("Page {i}: \\usebox\\keptbox\n\n{body}\n\\newpage\n");
    }
    t += "\\end{document}\n";
    std::fs::write(src.join("main.tex"), &t).unwrap();
    // (the reopen is compared before the first step: a letter typed)
    let typed = t.rfind("Some words").unwrap() + 5;
    let steps = format!(
        "{{\"file\":\"main.tex\",\"at\":{typed},\"delete\":0,\"insert\":\"x\",\"wire\":true}}\n"
    );
    let r = edit_fuzz::replay(
        &PdftexReopenFuzz {
            ladder: Some("2"),
            viewport: 0,
        },
        &src,
        "main.tex",
        &steps,
    );
    let _ = std::fs::remove_dir_all(&src);
    if let Err(e) = r {
        panic!("{e}");
    }
}

/// Racy signatures (git's racy-clean rule; review of #1549): a source
/// changed to the same length within the modification-time tick in which
/// the run took its signature keeps the same signature. Simulated here on
/// any file system with a one-day tick (`FLASHTEX_RACY_MS`): the edit puts
/// the file's modification time back, as a coarse clock would leave it;
/// the host must still see the change (main said `unchanged`). The tick
/// must outlast the test: every signature the host takes meanwhile (a
/// content check keeps a fresh one) has to fall within it, as on a real
/// coarse clock, where the edit's own time is the tick it happens in. A
/// tick shorter than a slow (debug, loaded) run let a signature taken after
/// it hide the edit: a test artefact, not a racy case.
#[test]
fn a_same_size_edit_within_the_mtime_tick_is_seen() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-racy");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = article(3);
    std::fs::write(proj.join(main), &text).unwrap();
    let tick = std::time::SystemTime::now();
    let set_mtime = |t: std::time::SystemTime| {
        std::fs::File::options()
            .write(true)
            .open(proj.join(main))
            .unwrap()
            .set_modified(t)
            .unwrap()
    };
    set_mtime(tick);
    let host = start_host_env("r", &[("FLASHTEX_RACY_MS", "86400000")]);
    let scratch = start_host("rs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    // the same length: one letter of a prose word replaced, in the body
    let at = text
        .rfind(" lorem ")
        .or_else(|| text.rfind(" the "))
        .expect("a word")
        + 1;
    let mut b = text.into_bytes();
    b[at] = if b[at] == b'q' { b'z' } else { b'q' };
    std::fs::write(proj.join(main), &b).unwrap();
    set_mtime(tick);
    id += 1;
    let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
    assert_ne!(
        o.done.str_field("mode"),
        Some("unchanged"),
        "the edit was not seen: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "r");
    compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, "racy edit");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Another program rewrites the file after a compile that wrote it (review
/// of #1606): in place, the same length, the host's modification time put
/// back (a write within the file system's tick). The next compile, with no
/// edit, sees it (`system::KNOWN` holds the host's copy only within the
/// compile that wrote it): a letter replaced, and a space replaced by a LF.
#[test]
fn an_outside_rewrite_after_the_hosts_own_write_is_seen() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    for (variant, from, to) in [("letter", None, None), ("newline", Some(b' '), Some(b'\n'))] {
        let base = common::fresh_dir(&format!("flashtex-host-outside-{variant}"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let (proj, out) = (base.join("proj"), base.join("out"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let main = "main.tex";
        let text = article(3);
        std::fs::write(proj.join(main), &text).unwrap();
        let host = start_host("o");
        let scratch = start_host("os");
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut id = 0;
        for _ in 0..4 {
            id += 1;
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        // the host writes the file: one letter of a prose word replaced
        let at = text
            .find(" lorem ")
            .or_else(|| text.find(" the "))
            .expect("a word")
            + 1;
        id += 1;
        let mut r = req(id, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: at as u64,
            delete: 1,
            insert: if text.as_bytes()[at] == b'q' {
                "z"
            } else {
                "q"
            }
            .into(),
        }];
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        // another program, within the tick: another byte, in place
        let mtime = std::fs::metadata(proj.join(main))
            .unwrap()
            .modified()
            .unwrap();
        let mut b = std::fs::read(proj.join(main)).unwrap();
        let w = text
            .rfind(" lorem ")
            .or_else(|| text.rfind(" the "))
            .expect("a word");
        assert!(w > at + 8);
        match (from, to) {
            (Some(f), Some(t)) => {
                assert_eq!(b[w], f);
                b[w] = t;
            }
            _ => b[w + 1] = if b[w + 1] == b'q' { b'z' } else { b'q' },
        }
        {
            use std::io::{Seek, Write};
            let mut f = std::fs::File::options()
                .write(true)
                .open(proj.join(main))
                .unwrap();
            f.seek(std::io::SeekFrom::Start(0)).unwrap();
            f.write_all(&b).unwrap();
            f.set_modified(mtime).unwrap();
        }
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        assert_ne!(
            o.done.str_field("mode"),
            Some("unchanged"),
            "{variant}: the outside rewrite was not seen: {}",
            o.done
        );
        let (p2, o2) = snapshot(&base, &proj, &out, "o");
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, variant);
        let _ = c.bye();
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// FS-WATCH (lane T7-LAST12): the host's checks take the signatures of
/// files outside the document as the kernel's file events vouch for them
/// (`fswatch`). A package outside the document that changes during the
/// session must still be seen at the next compile: its content rewritten in
/// place to the same length with its time put back (in the preamble: S₀'s
/// key; in the body: the journal), and its directory replaced by another
/// holding another version (an event on a directory on the way, not on the
/// file).
#[test]
fn a_package_outside_the_document_that_changes_is_seen() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-fswatch");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out, ext) = (base.join("proj"), base.join("out"), base.join("ext"));
    for d in [&proj, &out, &ext.join("tree")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let main = "main.tex";
    let pre = ext.join("tree/pre.tex");
    let body = ext.join("tree/body.tex");
    std::fs::write(&pre, "\\def\\pre{AAAA}\n").unwrap();
    std::fs::write(&body, "Body: BBBB.\n").unwrap();
    let doc = format!(
        "\\documentclass{{article}}\n\\input{{{}}}\n\\begin{{document}}\nPreamble: \\pre.\n\n\\input{{{}}}\n\\end{{document}}\n",
        pre.display(),
        body.display()
    );
    std::fs::write(proj.join(main), doc).unwrap();
    let host = start_host("w");
    let scratch = start_host("ws");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let settle = |c: &mut Client, view: &mut View, id: &mut i64| {
        for _ in 0..4 {
            *id += 1;
            let o = compile(c, view, &req(*id, &proj, &out, main));
            if o.done.str_field("mode") == Some("unchanged") {
                return;
            }
        }
    };
    settle(&mut c, &mut view, &mut id);
    // (the watcher serves the files outside the document: its counts)
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        let served = o
            .done
            .get("stages")
            .and_then(|s| s.get("fswatch"))
            .and_then(|a| a.as_array())
            .and_then(|a| a.first())
            .and_then(|n| n.as_i64());
        assert!(served.is_some_and(|n| n > 0), "nothing served: {}", o.done);
    }
    // in place, the same length, the time put back
    let rewrite = |f: &Path, from: &str, to: &str| {
        let mtime = std::fs::metadata(f).unwrap().modified().unwrap();
        let t = std::fs::read_to_string(f).unwrap().replace(from, to);
        use std::io::Write;
        let mut h = std::fs::File::options().write(true).open(f).unwrap();
        h.write_all(t.as_bytes()).unwrap();
        h.set_modified(mtime).unwrap();
    };
    let steps: [(&str, &dyn Fn()); 3] = [
        ("the body's file rewritten", &|| {
            rewrite(&body, "BBBB", "CCCC")
        }),
        ("the preamble's file rewritten", &|| {
            rewrite(&pre, "AAAA", "DDDD")
        }),
        ("the directory replaced", &|| {
            std::fs::rename(ext.join("tree"), ext.join("old")).unwrap();
            std::fs::create_dir_all(ext.join("tree")).unwrap();
            std::fs::write(&pre, "\\def\\pre{EEEE}\n").unwrap();
            std::fs::write(&body, "Body: FFFF.\n").unwrap();
        }),
    ];
    for (k, (what, change)) in steps.iter().enumerate() {
        change();
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        assert_ne!(
            o.done.str_field("mode"),
            Some("unchanged"),
            "{what}: not seen: {}",
            o.done
        );
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("w{k}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, what);
        settle(&mut c, &mut view, &mut id);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// The display list keeps a mapped font's key across restores and compiles
/// (`displaylist::compile_scope`), each compile vouching for the font file
/// it was made from. A font program outside the document (named by a map
/// line) that changes -- rewritten in place to the same length with its
/// time put back, then replaced by a new file -- gives the edited page the
/// key a scratch compile gives it.
#[test]
fn a_font_program_that_changes_gives_its_pages_their_new_key() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let Some(cmr10) = Command::new("kpsewhich")
        .arg("cmr10.pfb")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| !p.is_empty())
    else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-host-fontfile");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out, ext) = (base.join("proj"), base.join("out"), base.join("ext"));
    for d in [&proj, &out, &ext] {
        std::fs::create_dir_all(d).unwrap();
    }
    let main = "main.tex";
    let pfb = ext.join("fontx.pfb");
    std::fs::copy(&cmr10, &pfb).unwrap();
    let doc = |word: &str| {
        format!(
            "\\pdfmapline{{=cmr10 CMR10 <{}}}\n\\documentclass{{article}}\n\\begin{{document}}\nHello {word}.\n\\end{{document}}\n",
            pfb.display()
        )
    };
    std::fs::write(proj.join(main), doc("AAAA")).unwrap();
    let host = start_host("ff");
    let scratch = start_host("ffs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let settle = |c: &mut Client, view: &mut View, id: &mut i64| {
        for _ in 0..4 {
            *id += 1;
            let o = compile(c, view, &req(*id, &proj, &out, main));
            if o.done.str_field("mode") == Some("unchanged") {
                return;
            }
        }
    };
    settle(&mut c, &mut view, &mut id);
    // (a same-length change of the program's clear-text comments)
    let changed = |from: &str, to: &str| {
        let mut b = std::fs::read(&cmr10).unwrap();
        let at = b
            .windows(from.len())
            .position(|w| w == from.as_bytes())
            .unwrap();
        b[at..at + to.len()].copy_from_slice(to.as_bytes());
        b
    };
    let steps: [(&str, &str, &dyn Fn()); 2] = [
        ("the font file rewritten in place", "BBBB", &|| {
            let mtime = std::fs::metadata(&pfb).unwrap().modified().unwrap();
            use std::io::Write;
            let mut h = std::fs::File::options().write(true).open(&pfb).unwrap();
            h.write_all(&changed("%%Title: CMR10", "%%Title: CMRX0"))
                .unwrap();
            h.set_modified(mtime).unwrap();
        }),
        ("the font file replaced", "CCCC", &|| {
            std::fs::rename(&pfb, ext.join("old.pfb")).unwrap();
            std::fs::write(&pfb, changed("%%Title: CMR10", "%%Title: CMRY0")).unwrap();
        }),
    ];
    for (k, (what, word, change)) in steps.iter().enumerate() {
        let before = view.page_fonts.get(&0).cloned();
        change();
        std::fs::write(proj.join(main), doc(word)).unwrap();
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        assert_ne!(o.done.str_field("mode"), Some("unchanged"), "{what}");
        assert_ne!(
            view.page_fonts.get(&0),
            before.as_ref(),
            "{what}: the page kept its font keys"
        );
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("f{k}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, what);
        settle(&mut c, &mut view, &mut id);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane INCR-AUDIT-3: a font program found anew (a `cmr10.pfb` put beside
/// the document, which kpathsea finds before TeX Live's) changes the key of
/// every page drawn in that font, also the pages before where the next
/// compile restarts, which it does not ship again: those kept the old
/// program's key, where a scratch compile gives them the new one.
#[test]
fn a_font_program_found_anew_gives_every_page_its_new_key() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let Some(cmr12) = Command::new("kpsewhich")
        .arg("cmr12.pfb")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| !p.is_empty())
    else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-host-fontanew");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    for d in [&proj, &out] {
        std::fs::create_dir_all(d).unwrap();
    }
    let main = "main.tex";
    std::fs::write(proj.join(main), article(6)).unwrap();
    let host = start_host("fa");
    let scratch = start_host("fas");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    assert!(view.count > 2, "too few pages: {}", view.count);
    std::fs::copy(&cmr12, proj.join("cmr10.pfb")).unwrap();
    id += 1;
    compile(&mut c, &mut view, &req(id, &proj, &out, main));
    let (p2, o2) = snapshot(&base, &proj, &out, "f0");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        main,
        "after the font program was found anew",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Review of #3136 (lane pr-review-3): a font file whose signature moves
/// while its program stays (the same bytes written again, or a file written
/// within the racy window of the compile that read it) is still checked at
/// later compiles: a change of its program after that gives every page the
/// new key. The check dropped the key's memo when only the signature had
/// moved, and with it every later look at the file, so the pages before
/// where the next compile restarts kept the old program's key.
#[test]
fn a_font_file_rewritten_unchanged_then_changed_gives_every_page_its_new_key() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let kpse = |name: &str| {
        Command::new("kpsewhich")
            .arg(name)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|p| !p.is_empty())
    };
    let (Some(cmr10), Some(cmr12)) = (kpse("cmr10.pfb"), kpse("cmr12.pfb")) else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-host-fontsame");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    for d in [&proj, &out] {
        std::fs::create_dir_all(d).unwrap();
    }
    let main = "main.tex";
    std::fs::write(proj.join(main), article(6)).unwrap();
    // the body font's own program, found beside the document
    let pfb = proj.join("cmr10.pfb");
    std::fs::copy(&cmr10, &pfb).unwrap();
    let host = start_host("fsm");
    let scratch = start_host("fsms");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    assert!(view.count > 2, "too few pages: {}", view.count);
    // the same program written again: only its signature moves
    std::fs::write(&pfb, std::fs::read(&cmr10).unwrap()).unwrap();
    id += 1;
    compile(&mut c, &mut view, &req(id, &proj, &out, main));
    // then another program
    std::fs::write(&pfb, std::fs::read(&cmr12).unwrap()).unwrap();
    id += 1;
    compile(&mut c, &mut view, &req(id, &proj, &out, main));
    let (p2, o2) = snapshot(&base, &proj, &out, "f0");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        main,
        "after the font file was rewritten unchanged, then changed",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane INCR-AUDIT-3: what a page's font key is made from beside the
/// font program, an encoding file its map line names and the PK file of a
/// Type 3 font, changed in a session: a scratch compile gives every page
/// drawn in that font its new key, so the pages before where the compile
/// restarts, which it does not ship again, must not keep the old one.
/// `main` is the document (its first line maps or unmaps `cmr10`); `change`
/// changes the file in `proj`.
fn font_side_file_change(
    tag: &str,
    main: &str,
    proj_files: &[(&str, &Path)],
    change: &dyn Fn(&Path),
) {
    let base = common::fresh_dir(&format!("flashtex-host-{tag}"));
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    for d in [&proj, &out] {
        std::fs::create_dir_all(d).unwrap();
    }
    for (name, from) in proj_files {
        std::fs::copy(from, proj.join(name)).unwrap();
    }
    std::fs::write(proj.join("main.tex"), main).unwrap();
    let host = start_host(tag);
    let scratch = start_host(&format!("{tag}s"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    assert!(view.count > 2, "too few pages: {}", view.count);
    change(&proj);
    id += 1;
    compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
    let (p2, o2) = snapshot(&base, &proj, &out, "f0");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        &format!("{tag}: after the change"),
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// The path kpathsea finds for `name`, if any.
fn kpse_path(name: &str) -> Option<PathBuf> {
    Command::new("kpsewhich")
        .arg(name)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

/// [`font_side_file_change`]: the encoding file a map line names.
#[test]
fn an_encoding_file_that_changes_gives_every_page_its_new_key() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let (Some(e8r), Some(ansi)) = (kpse_path("8r.enc"), kpse_path("texnansi.enc")) else {
        common::no_texlive();
        return;
    };
    let main = format!(
        "\\pdfmapline{{=cmr10 CMR10 <fontx.enc <cmr10.pfb}}\n{}",
        article(6)
    );
    font_side_file_change("encx", &main, &[("fontx.enc", &e8r)], &|proj| {
        std::fs::copy(&ansi, proj.join("fontx.enc")).unwrap();
    });
    // TeX Live's own file, unchanged, and one of its name that appears in
    // the project, which is searched first
    let main = main.replace("fontx.enc", "8r.enc");
    font_side_file_change("encnew", &main, &[], &|proj| {
        std::fs::copy(&ansi, proj.join("8r.enc")).unwrap();
    });
}

/// [`font_side_file_change`]: the PK file a Type 3 font is drawn from (the
/// document's own `cmr10.600pk`, made by METAFONT here, then cmr12's).
#[test]
fn a_pk_font_that_changes_gives_every_page_its_new_key() {
    let Some(bin) = find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    let pk = common::fresh_dir("flashtex-host-pkmake");
    let _ = std::fs::remove_dir_all(&pk);
    std::fs::create_dir_all(&pk).unwrap();
    // (in an environment of their own: this process's kpathsea variables,
    // `resolver::env_set_by_resolver`, are not METAFONT's)
    let run = |exe: &str, args: &[String]| {
        Command::new(bin.join(exe))
            .args(args)
            .current_dir(&pk)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", std::env::var_os("HOME").unwrap_or_default())
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())
            .and_then(|o| {
                if o.status.success() {
                    Ok(())
                } else {
                    Err(String::from_utf8_lossy(&o.stdout).into_owned())
                }
            })
    };
    for f in ["cmr10", "cmr12"] {
        let made = run(
            "mf-nowin",
            &[
                // (named by itself, mf-nowin looks for an mf-nowin.base)
                "-base=mf".to_string(),
                format!("\\mode:=ljfour; mag:=1; nonstopmode; input {f}"),
            ],
        )
        .and_then(|()| run("gftopk", &[format!("{f}.600gf"), format!("{f}.600pk")]));
        if let Err(e) = made {
            let tail: String = e
                .chars()
                .rev()
                .take(400)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            common::not_installed(&format!("METAFONT making {f}.600pk: {tail}"));
            return;
        }
    }
    let main = format!("\\pdfmapline{{-cmr10}}\n{}", article(6));
    let (p10, p12) = (pk.join("cmr10.600pk"), pk.join("cmr12.600pk"));
    font_side_file_change("pkx", &main, &[("cmr10.600pk", &p10)], &|proj| {
        std::fs::copy(&p12, proj.join("cmr10.600pk")).unwrap();
    });
    let _ = std::fs::remove_dir_all(&pk);
}

/// Lane FIND-PHASE: the document's own files, read relative to its
/// directory (`\input{chap/sec/body}`), are watched like TeX Live's
/// (`fswatch`), so that a keystroke does not `stat` and open each of them
/// again. A file under one of the document's directories that changes
/// between two compiles -- rewritten in place to the same length with its
/// time put back, another file renamed over it, its directory replaced, a
/// file looked for and missing made -- is still seen by the next compile,
/// with entries made in the document's directory meanwhile; with the
/// output directory apart, inside the document's directory, and with the
/// watcher off (`FLASHTEX_FSWATCH=off`: where there is none). No signature
/// is racy (`FLASHTEX_RACY_MS=0`), so a change is seen only if a check
/// looks at the file again: a stale signature served would miss it.
#[test]
fn a_file_under_the_documents_directory_that_changes_is_seen() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let scratch = start_host("dds");
    for (variant, off, out_in_proj) in [
        ("watched", false, false),
        ("output in the document's directory", false, true),
        ("watcher off", true, false),
    ] {
        let base = common::fresh_dir("flashtex-host-docdir");
        let _ = std::fs::remove_dir_all(&base);
        let proj = base.join("proj");
        let out = if out_in_proj {
            proj.clone()
        } else {
            base.join("out")
        };
        for d in [&proj, &out, &proj.join("chap/sec"), &proj.join("sty")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let main = "main.tex";
        let (pre, body) = (proj.join("sty/pre.tex"), proj.join("chap/sec/body.tex"));
        let maybe = proj.join("chap/sec/maybe.tex");
        std::fs::write(&pre, "\\def\\pre{AAAA}\n").unwrap();
        std::fs::write(&body, "Body: BBBB.\n").unwrap();
        std::fs::write(
            proj.join(main),
            "\\documentclass{article}\n\\input{sty/pre}\n\\begin{document}\nPreamble: \\pre.\n\n\
             \\input{chap/sec/body}\n\n\\IfFileExists{chap/sec/maybe.tex}{\\input{chap/sec/maybe}}{No maybe.}\n\
             \\end{document}\n",
        )
        .unwrap();
        let mut env = vec![("FLASHTEX_RACY_MS", "0")];
        if off {
            env.push(("FLASHTEX_FSWATCH", "off"));
        }
        let host = start_host_env("dd", &env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut id = 0;
        let settle = |c: &mut Client, view: &mut View, id: &mut i64| {
            for _ in 0..4 {
                *id += 1;
                let o = compile(c, view, &req(*id, &proj, &out, main));
                if o.done.str_field("mode") == Some("unchanged") {
                    return;
                }
            }
        };
        settle(&mut c, &mut view, &mut id);
        // (the document's files are served by the watches: an unchanged
        // compile `stat`s fewer paths in its checks than it is served)
        let counts = |o: &Outcome| -> Option<(i64, i64)> {
            let a = o.done.get("stages")?.get("fswatch")?.as_array()?;
            Some((a.first()?.as_i64()?, a.get(1)?.as_i64()?))
        };
        if !off && cfg!(any(target_os = "linux", target_os = "macos")) {
            id += 1;
            let a = counts(&compile(&mut c, &mut view, &req(id, &proj, &out, main)));
            id += 1;
            let b = counts(&compile(&mut c, &mut view, &req(id, &proj, &out, main)));
            let (Some(a), Some(b)) = (a, b) else {
                panic!("{variant}: no fswatch counts");
            };
            let (served, statted) = (b.0 - a.0, b.1 - a.1);
            assert!(
                served > 0 && statted < served,
                "{variant}: an unchanged compile served {served} and made {statted} stats"
            );
        }
        let rewrite = |f: &Path, from: &str, to: &str| {
            let mtime = std::fs::metadata(f).unwrap().modified().unwrap();
            let t = std::fs::read_to_string(f).unwrap().replace(from, to);
            use std::io::Write;
            let mut h = std::fs::File::options().write(true).open(f).unwrap();
            h.write_all(t.as_bytes()).unwrap();
            h.set_modified(mtime).unwrap();
        };
        let steps: [(&str, &dyn Fn()); 5] = [
            ("the body's file rewritten in place", &|| {
                rewrite(&body, "BBBB", "CCCC")
            }),
            ("the preamble's file rewritten in place", &|| {
                rewrite(&pre, "AAAA", "DDDD")
            }),
            ("another file renamed over the body's", &|| {
                std::fs::write(proj.join("chap/sec/new.tex"), "Body: renamed over.\n").unwrap();
                std::fs::rename(proj.join("chap/sec/new.tex"), &body).unwrap();
            }),
            ("the body's directory replaced", &|| {
                std::fs::rename(proj.join("chap"), proj.join("chap-old")).unwrap();
                std::fs::create_dir_all(proj.join("chap/sec")).unwrap();
                std::fs::write(&body, "Body: EEEE.\n").unwrap();
            }),
            ("a file looked for made", &|| {
                std::fs::write(&maybe, "Maybe: FFFF.\n").unwrap();
            }),
        ];
        for (k, (what, change)) in steps.iter().enumerate() {
            // (entries made and removed in the document's directory, as
            // editors and the external tools make them)
            let junk = proj.join(format!("junk{k}.tmp"));
            std::fs::write(&junk, "j").unwrap();
            std::fs::remove_file(&junk).unwrap();
            change();
            id += 1;
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
            assert_ne!(
                o.done.str_field("mode"),
                Some("unchanged"),
                "{variant}: {what}: not seen: {}",
                o.done
            );
            let tag = format!("d{k}");
            let (p2, o2) = if out_in_proj {
                // (the scratch compile's output apart: its pages are the
                // same, the copied `.aux` read in either place)
                let (p2, o2) = (
                    base.join(format!("proj{tag}")),
                    base.join(format!("out{tag}")),
                );
                copy_dir(&proj, &p2);
                std::fs::create_dir_all(&o2).unwrap();
                (p2, o2)
            } else {
                snapshot(&base, &proj, &out, &tag)
            };
            compare_with_scratch(
                &scratch.1,
                &view,
                &proj,
                &out,
                &p2,
                &o2,
                main,
                &format!("{variant}: {what}"),
            );
            settle(&mut c, &mut view, &mut id);
        }
        let _ = c.bye();
        drop(host);
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// The project's folder is removed and made again while the host runs (a
/// `git checkout` under `flashtex watch`): the next compile reads the new
/// folder, with the same text or another, and its pages are a scratch
/// compile's. While there is no folder the compile is refused, and the one
/// after it is made again works. The host stayed in the removed folder, and
/// every later compile gave no page (`main.tex` not found).
#[test]
fn a_project_folder_made_again_is_compiled() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-recreated");
    let (proj, out) = (base.join("proj"), base.join("out"));
    let main = "main.tex";
    let make = |text: &str| {
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join(main), text).unwrap();
    };
    let text = article(4);
    let other = text.replace("\\section{Start}", "\\section{Another start}");
    assert_ne!(text, other);
    make(&text);
    std::fs::create_dir_all(&out).unwrap();
    let (host, scratch) = (start_host("rec"), start_host("recs"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert!(view.count >= 3, "{} pages", view.count);
    for (id, what, text, refused) in [
        (2, "the same text", &text, false),
        (4, "another text", &other, false),
        (6, "after a compile without the folder", &text, true),
    ] {
        std::fs::remove_dir_all(&proj).unwrap();
        if refused {
            c.compile(&req(id, &proj, &out, main)).unwrap();
            loop {
                match c.next_event().unwrap().expect("host closed the connection") {
                    Event::Error(_) => break,
                    Event::Done(d) => panic!("{what}: compiled: {d}"),
                    _ => {}
                }
            }
        }
        make(text);
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("r{id}"));
        let o = compile(&mut c, &mut view, &req(id + 1, &proj, &out, main));
        assert_eq!(o.done.str_field("status"), Some("ok"), "{what}: {}", o.done);
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, what);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A file whose name is not UTF-8 (`caf\xE9.tex`, which pdfTeX opens by
/// its bytes on Linux, #2524) is read, and watched like any other: a
/// compile with nothing changed is `unchanged`, and one after the file is
/// rewritten in place (same length, its time put back) or another file is
/// renamed over it sees it and equals a scratch compile. Linux only (macOS
/// refuses such names). No signature is racy (`FLASHTEX_RACY_MS=0`).
#[cfg(target_os = "linux")]
#[test]
fn a_file_whose_name_is_not_utf8_is_read_and_watched() {
    use std::os::unix::ffi::OsStrExt;
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let scratch = start_host("nu8s");
    let base = common::fresh_dir("flashtex-host-nonutf8");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let cafe = proj.join(std::ffi::OsStr::from_bytes(b"caf\xe9.tex"));
    std::fs::write(&cafe, "Body: BBBB.\n").unwrap();
    std::fs::write(
        proj.join(main),
        "\\documentclass{article}\n\\begin{document}\nMain.\n\n\
         {\\catcode`\\^^e9=11 \\csname @@input\\endcsname caf^^e9.tex }\n\
         \\end{document}\n",
    )
    .unwrap();
    let host = start_host_env("nu8", &[("FLASHTEX_RACY_MS", "0")]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let settle = |c: &mut Client, view: &mut View, id: &mut i64| -> Outcome {
        let mut last = None;
        for _ in 0..4 {
            *id += 1;
            let o = compile(c, view, &req(*id, &proj, &out, main));
            if o.done.str_field("mode") == Some("unchanged") {
                return o;
            }
            last = Some(o);
        }
        last.unwrap()
    };
    let o = settle(&mut c, &mut view, &mut id);
    assert_eq!(o.done.str_field("mode"), Some("unchanged"), "{}", o.done);
    let text = |view: &View| -> usize { view.pages.get(&0).map_or(0, |p| p.items.len()) };
    let first = text(&view);
    let rewrite = |from: &str, to: &str| {
        let mtime = std::fs::metadata(&cafe).unwrap().modified().unwrap();
        let t = std::fs::read_to_string(&cafe).unwrap().replace(from, to);
        use std::io::Write;
        let mut h = std::fs::File::options().write(true).open(&cafe).unwrap();
        h.write_all(t.as_bytes()).unwrap();
        h.set_modified(mtime).unwrap();
    };
    let steps: [(&str, &dyn Fn()); 2] = [
        ("rewritten in place", &|| rewrite("BBBB", "CCCC")),
        ("another file renamed over it", &|| {
            std::fs::write(proj.join("new.tex"), "Body: renamed over, and longer.\n").unwrap();
            std::fs::rename(proj.join("new.tex"), &cafe).unwrap();
        }),
    ];
    for (k, (what, change)) in steps.iter().enumerate() {
        change();
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        assert_ne!(
            o.done.str_field("mode"),
            Some("unchanged"),
            "{what}: not seen: {}",
            o.done
        );
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("n{k}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, what);
        let o = settle(&mut c, &mut view, &mut id);
        assert_eq!(
            o.done.str_field("mode"),
            Some("unchanged"),
            "{what}: {}",
            o.done
        );
    }
    assert_ne!(text(&view), first, "the page never changed");
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// BOX-MEMO revision 3 (BOX-MEMO.md §12.3): a call that enters control
/// sequences (`\csname` of names never made before) is recorded in an edit's
/// window and replayed at the next keystroke, which restored to before the
/// names were made: the replay enters them again, where the normal path
/// put them. Every page equals a scratch compile's, and the replay ran
/// (`stages.boxmemo`: hits and control sequences entered).
#[test]
fn a_replayed_call_enters_its_new_control_sequences_again() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-newcs");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = "\\documentclass{article}\n\
        \\def\\mk#1{\\expandafter\\gdef\\csname mk@#1\\endcsname{#1!}%\n\
        \\expandafter\\global\\expandafter\\let\\csname mk@x@#1\\endcsname\\relax}\n\
        \\begin{document}\n\
        Words before the calls. \\mk{alpha}\\mk{beta}\\mk{gamma}Then\n\
        \\csname mk@alpha\\endcsname{} and \\csname mk@gamma\\endcsname.\n\
        \\end{document}\n";
    std::fs::write(proj.join(main), text).unwrap();
    // (on whatever the suite's `FLASHTEX_BOXMEMO` says: the test is of replays)
    let env = [("FLASHTEX_BOXMEMO", "on"), ("FLASHTEX_BOXMEMO_NAMES", "mk")];
    let host = start_host_env("nc", &env);
    let scratch = start_host_env("ncs", &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let at = text.find("before").unwrap() as u64;
    let counts = |o: &Outcome| -> Vec<i64> {
        o.done
            .get("stages")
            .and_then(|s| s.get("boxmemo"))
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|n| n.as_i64()).collect())
            .unwrap_or_default()
    };
    let mut last = vec![];
    for k in 0..4 {
        id += 1;
        let mut r = req(id, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: at,
            delete: if k % 2 == 0 { 0 } else { 1 },
            insert: if k % 2 == 0 {
                "x".into()
            } else {
                String::new()
            },
        }];
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("nc{k}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("edit {k}"),
        );
        last = counts(&o);
    }
    // offers, hits, recordings, control sequences entered
    assert!(
        last.len() == 4 && last[1] > 0 && last[3] > 0,
        "no replay entered a control sequence: {last:?}"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// (lane REVIEW-BOXMEMO) One host compiles `docs` in turn, each `(main
/// file, text)` in a project of its own, with BOX-MEMO on and offering
/// `\pgf@parsefunc` (which it records anywhere, cold runs included). The
/// host's engine thread keeps one BOX-MEMO store for every document it
/// serves, and documents from the same format start from the same fonts'
/// version, so the calls one document recorded are offered in the next.
/// Every document's pages must equal a scratch compile's (a host with
/// BOX-MEMO off). Returns the hits of each document's compiles.
fn boxmemo_documents_in_one_host(tag: &str, docs: &[(&str, String)]) -> Vec<i64> {
    let base = common::fresh_dir(&format!("flashtex-host-bmdocs-{tag}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO", "on"),
        ("FLASHTEX_BOXMEMO_NAMES", "pgf@parsefunc"),
    ];
    let host = start_host_env(&format!("bm{tag}"), &env);
    let scratch = start_host_env(&format!("bms{tag}"), &[("FLASHTEX_BOXMEMO", "off")]);
    let mut c = Client::connect(&host.1).unwrap();
    let hits = |o: &Outcome| -> i64 {
        o.done
            .get("stages")
            .and_then(|s| s.get("boxmemo"))
            .and_then(|a| a.as_array())
            .and_then(|a| a.get(1).and_then(|n| n.as_i64()))
            .unwrap_or(0)
    };
    let (mut id, mut before, mut out_hits) = (0, 0, vec![]);
    for (k, (main, text)) in docs.iter().enumerate() {
        let (proj, out) = (base.join(format!("proj{k}")), base.join(format!("out{k}")));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(proj.join(main), text).unwrap();
        let mut view = View::default();
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("s{k}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("{tag}: document {k} ({main})"),
        );
        let now = hits(&o);
        out_hits.push(now - before);
        before = now;
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
    out_hits
}

/// The document of `boxmemo_documents_in_one_host`'s tests: two fonts loaded
/// in the order `fonts` gives, the second selected, and a call that
/// measures text in the current font and keeps the job name.
fn boxmemo_font_doc(fonts: &str) -> String {
    format!(
        "\\documentclass{{article}}\n\
         {fonts}\n\
         \\makeatletter\n\
         \\def\\pgf@parsefunc{{\\begingroup\\setbox0\\hbox{{MMMM}}\\global\\dimen1=\\wd0 \\xdef\\jn{{\\jobname}}\\endgroup}}\n\
         \\makeatother\n\
         \\begin{{document}}\n\
         \\fb\\makeatletter\\pgf@parsefunc\\makeatother[\\the\\dimen1] [\\jn]\n\
         \\end{{document}}\n"
    )
}

#[test]
fn a_replay_in_another_document_names_its_fonts_by_what_they_are() {
    // (lane REVIEW-BOXMEMO) The fonts' version named the changes to their
    // parameters, not which font a number holds. Document 0 loads cmbx12
    // then cmr12 and measures in cmr12; document 1 loads cmr12 then cmbx12
    // and measures in cmbx12, whose number there is cmr12's in document 0:
    // the same `cur_font` and the same version, and the call replayed
    // cmr12's width. (The same happens in one document after a restore that
    // loads fonts in another order.) Document 2 is document 0 again: it hits
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let a = boxmemo_font_doc("\\font\\fa=cmbx12 \\font\\fb=cmr12 ");
    let b = boxmemo_font_doc("\\font\\fa=cmr12 \\font\\fb=cmbx12 ");
    let hits = boxmemo_documents_in_one_host(
        "fonts",
        &[("doc.tex", a.clone()), ("doc.tex", b), ("doc.tex", a)],
    );
    assert!(hits[2] > 0, "the same document did not replay: {hits:?}");
}

#[test]
fn a_replay_in_another_document_keys_the_job_name() {
    // (lane REVIEW-BOXMEMO) `\jobname` is a run's constant, so a recording
    // could expand it unkeyed; but the host serves several documents on
    // one thread, which share the store. Document 1 is document 0 under
    // another name: the call replayed document 0's job name. Document 2 is
    // document 0 again: it hits
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let a = boxmemo_font_doc("\\font\\fa=cmr12 \\font\\fb=cmbx12 ");
    let hits = boxmemo_documents_in_one_host(
        "jobname",
        &[
            ("one.tex", a.clone()),
            ("two.tex", a.clone()),
            ("one.tex", a),
        ],
    );
    assert!(hits[2] > 0, "the same document did not replay: {hits:?}");
}

#[test]
fn a_replay_keys_the_names_it_prints() {
    // (lane REVIEW-BOXMEMO) A token is a location in the hash, and the key
    // compares tokens by location. A name entered after the restore point
    // takes the location its hash and the order of entry give it (tex.web
    // §259-260, web2c's `hash_extra`), so after the restore another new name
    // can take the same location: `\qqXa` and `\qqaO` hash alike (1629 for
    // hash_prime 8501). The edit renames the call's argument; its token,
    // the location, is the same, and so is its meaning (undefined), and the
    // call replayed `\string` of the old name
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-bmnames");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = "\\documentclass{article}\n\
        \\makeatletter\n\
        \\def\\pgf@parsefunc#1{\\begingroup\\xdef\\jn{\\string#1}\\endgroup}\n\
        \\makeatother\n\
        \\begin{document}\n\
        Page one.\\newpage\n\
        Page two \\makeatletter\\pgf@parsefunc{\\qqXa}\\makeatother[\\jn].\n\
        \\end{document}\n";
    std::fs::write(proj.join(main), text).unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO", "on"),
        ("FLASHTEX_BOXMEMO_NAMES", "pgf@parsefunc"),
    ];
    let host = start_host_env("bmn", &env);
    let scratch = start_host_env("bmns", &[("FLASHTEX_BOXMEMO", "off")]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let at = text.find("qqXa").unwrap() as u64;
    let mut hits = vec![];
    for (k, name) in ["qqaO", "qqXa", "qqaO"].iter().enumerate() {
        id += 1;
        let mut r = req(id, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: at,
            delete: 4,
            insert: (*name).into(),
        }];
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("n{k}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("rename {k} to \\{name}"),
        );
        let now = o
            .done
            .get("stages")
            .and_then(|s| s.get("boxmemo"))
            .and_then(|a| a.as_array())
            .and_then(|a| a.get(1).and_then(|n| n.as_i64()))
            .unwrap_or(0);
        hits.push(now);
    }
    // each name's recording is replayed when the name comes back
    assert!(
        hits[2] > hits[1],
        "no replay after the second rename: {hits:?}"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// An absolute name the run looked for (review of #1549, (a)): its own
/// directory decides the answer, not the working directory, both before
/// S₀ (S₀'s key) and after it (the journal). A file appearing there is
/// seen (main: `unchanged`, the working directory being as it was).
#[test]
fn a_file_appearing_at_an_absolute_name_is_seen() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-absname");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out, ext) = (base.join("proj"), base.join("out"), base.join("ext"));
    for d in [&proj, &out, &ext] {
        std::fs::create_dir_all(d).unwrap();
    }
    let main = "main.tex";
    let pre = ext.join("pre.tex");
    let body = ext.join("body.tex");
    let doc = format!(
        "\\documentclass{{article}}\n\\IfFileExists{{{}}}{{\\def\\pre{{yes}}}}{{\\def\\pre{{no}}}}\n\\begin{{document}}\nPreamble: \\pre.\n\n\\IfFileExists{{{}}}{{Body: yes.}}{{Body: no.}}\n\\end{{document}}\n",
        pre.display(),
        body.display()
    );
    std::fs::write(proj.join(main), doc).unwrap();
    let host = start_host("a");
    let scratch = start_host("as");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    // the body's file appears (the journal's lookup), then the preamble's
    // (S₀'s key)
    for (k, f) in [&body, &pre].into_iter().enumerate() {
        std::fs::write(f, "% exists\n").unwrap();
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        assert_ne!(
            o.done.str_field("mode"),
            Some("unchanged"),
            "{}: not seen: {}",
            f.display(),
            o.done
        );
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("a{k}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("{} appeared", f.display()),
        );
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// The directories of a LOOKUP-SKIP test (`lookup_steps`).
struct LookDirs {
    proj: PathBuf,
    out: PathBuf,
    /// Absolute names: `pre.tex` (the preamble's), `body.tex`.
    ext: PathBuf,
    /// `TEXMFHOME`'s `tex/latex/flashprobe`, and a deeper directory of the
    /// same `//` subtree.
    sub: PathBuf,
    deep: PathBuf,
}

impl LookDirs {
    /// Put `d`'s modification time back, well in the past and a different
    /// one each time: a changed signature that is not racy.
    fn set_back(&self, d: &Path) {
        static TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let k = TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let t = std::time::SystemTime::now() - Duration::from_secs(5000 - k);
        std::fs::File::open(d).unwrap().set_modified(t).unwrap();
    }
}

/// One step of `lookup_steps`: what it is, what it changes on disk, and an
/// edit of the document (from, to), if any.
type LookStep<'a> = (&'a str, &'a dyn Fn(&LookDirs), Option<(&'a str, &'a str)>);

/// LOOKUP-SKIP (`crate::lookupproof`): a document whose preamble and body
/// test for files in the places a lookup searches (`TEXMFHOME`'s `//`
/// subtree with no `ls-R`, absolute names, the project, the output
/// directory), compiled until it settles, then each step: its change on
/// disk, an entry more in the output and project directories (what a
/// compile's own writes do to them, so their signatures change at every
/// compile and the lookups are checked rather than skipped wholesale), a
/// compile, and every page compared with a scratch compile.
fn lookup_steps(tag: &str, steps: &[LookStep]) {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir(&format!("flashtex-host-look-{tag}"));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let d = LookDirs {
        proj: base.join("proj"),
        out: base.join("out"),
        ext: base.join("ext"),
        sub: home.join("tex/latex/flashprobe"),
        deep: home.join("tex/latex/deep/er"),
    };
    for x in [&d.proj, &d.out, &d.ext, &d.sub, &d.deep] {
        std::fs::create_dir_all(x).unwrap();
    }
    std::fs::write(d.sub.join("flashshadow.sty"), "Shadow: home.\n").unwrap();
    std::fs::write(d.sub.join("flashother.sty"), "% other\n").unwrap();
    for x in [
        &home,
        &home.join("tex"),
        &home.join("tex/latex"),
        &home.join("tex/latex/deep"),
        &d.sub,
        &d.deep,
    ] {
        d.set_back(x);
    }
    let filler: String = article(3)
        .split("\\section{Start}")
        .nth(1)
        .unwrap()
        .replace("\\end{document}\n", "");
    let doc = format!(
        "\\documentclass{{article}}\n\
         \\IfFileExists{{flashpre.sty}}{{\\def\\pre{{yes}}}}{{\\def\\pre{{no}}}}\n\
         \\IfFileExists{{{}}}{{\\def\\abspre{{yes}}}}{{\\def\\abspre{{no}}}}\n\
         \\begin{{document}}\nPreamble: \\pre, \\abspre.\n\n{filler}\n\
         \\IfFileExists{{flashprobe.sty}}{{Probe: yes.}}{{Probe: no.}}\n\n\
         \\IfFileExists{{flashdeep.sty}}{{Deep: yes.}}{{Deep: no.}}\n\n\
         \\InputIfFileExists{{flashshadow.sty}}{{}}{{Shadow: none.}}\n\n\
         \\IfFileExists{{{}}}{{Absolute: yes.}}{{Absolute: no.}}\n\n\
         \\InputIfFileExists{{flashout.tex}}{{}}{{Out: none.}}\n\n\
         \\IfFileExists{{flashcase.sty}}{{Case: yes.}}{{Case: no.}}\n\n\
         Closing words.\n\\end{{document}}\n",
        d.ext.join("pre.tex").display(),
        d.ext.join("body.tex").display()
    );
    let main = "main.tex";
    std::fs::write(d.proj.join(main), &doc).unwrap();
    let home_s = home.to_string_lossy().into_owned();
    let env = [("TEXMFHOME", home_s.as_str())];
    let host = start_host_env(tag, &env);
    let scratch = start_host_env(&format!("{tag}s"), &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &d.proj, &d.out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let unrelated: LookStep = ("unrelated entries", &|_| {}, None);
    for (k, (what, change, edit)) in std::iter::once(&unrelated).chain(steps).enumerate() {
        change(&d);
        std::fs::write(d.out.join(format!("junk{k}.log")), "x").unwrap();
        std::fs::write(d.proj.join(format!("junk{k}.txt")), "x").unwrap();
        id += 1;
        let mut r = req(id, &d.proj, &d.out, main);
        if let Some((from, to)) = edit {
            let text = std::fs::read_to_string(d.proj.join(main)).unwrap();
            let at = text.find(from).unwrap();
            r.edits = vec![Edit {
                path: main.into(),
                offset: at as u64,
                delete: from.len() as u64,
                insert: (*to).into(),
            }];
        }
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{what}: {}", o.done);
        let (p2, o2) = snapshot(&base, &d.proj, &d.out, &format!("{tag}{k}"));
        compare_with_scratch(&scratch.1, &view, &d.proj, &d.out, &p2, &o2, main, what);
        let _ = std::fs::remove_dir_all(&p2);
        let _ = std::fs::remove_dir_all(&o2);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// LOOKUP-SKIP, #1549's review case (a): a file appearing at an absolute
/// name, in the body (the journal's lookups) and the preamble (S₀'s key),
/// and going again. Its own directory decides the answer, not the working
/// or the output directory.
#[test]
fn lookup_skip_a_absolute_names() {
    lookup_steps(
        "la",
        &[
            (
                "(a) a file appeared at an absolute name",
                &|d| std::fs::write(d.ext.join("body.tex"), "% body\n").unwrap(),
                None,
            ),
            (
                "(a) one in the preamble",
                &|d| std::fs::write(d.ext.join("pre.tex"), "% pre\n").unwrap(),
                None,
            ),
            (
                "(a) both went",
                &|d| {
                    std::fs::remove_file(d.ext.join("body.tex")).unwrap();
                    std::fs::remove_file(d.ext.join("pre.tex")).unwrap();
                },
                None,
            ),
        ],
    );
}

/// LOOKUP-SKIP, #1549's review case (b): a file appearing in a `TEXMFHOME`
/// tree without `ls-R`, in the body and the preamble, an edit after the
/// lookups (the run restarts after them and keeps their answers), and the
/// files going again.
#[test]
fn lookup_skip_b_texmfhome() {
    lookup_steps(
        "lb",
        &[
            (
                "(b) a file appeared in TEXMFHOME",
                &|d| {
                    std::fs::write(d.sub.join("flashprobe.sty"), "% probe\n").unwrap();
                    d.set_back(&d.sub);
                },
                None,
            ),
            (
                "(b) an edit after the lookups",
                &|_| {},
                Some(("Closing words.", "Closing words, edited.")),
            ),
            (
                "(b) one in the preamble",
                &|d| {
                    std::fs::write(d.sub.join("flashpre.sty"), "% pre\n").unwrap();
                    d.set_back(&d.sub);
                },
                None,
            ),
            (
                "(b) both went",
                &|d| {
                    std::fs::remove_file(d.sub.join("flashprobe.sty")).unwrap();
                    std::fs::remove_file(d.sub.join("flashpre.sty")).unwrap();
                    d.set_back(&d.sub);
                },
                None,
            ),
        ],
    );
}

/// LOOKUP-SKIP, #1549's review case (c): a `//` subtree. A file appearing
/// in a deeper directory of it, and a file in the project (searched first)
/// shadowing the subtree's, and both going again.
#[test]
fn lookup_skip_c_subtrees() {
    lookup_steps(
        "lc",
        &[
            (
                "(c) a file appeared deep in the subtree",
                &|d| {
                    std::fs::write(d.deep.join("flashdeep.sty"), "% deep\n").unwrap();
                    d.set_back(&d.deep);
                },
                None,
            ),
            (
                "(c) the project shadows the subtree's file",
                &|d| std::fs::write(d.proj.join("flashshadow.sty"), "Shadow: project.\n").unwrap(),
                None,
            ),
            (
                "(c) both went",
                &|d| {
                    std::fs::remove_file(d.deep.join("flashdeep.sty")).unwrap();
                    d.set_back(&d.deep);
                    std::fs::remove_file(d.proj.join("flashshadow.sty")).unwrap();
                },
                None,
            ),
        ],
    );
}

/// LOOKUP-SKIP: the output directory, which `lookup_again` (texmfmp.c's
/// `open_input`) tries before kpathsea, and a name kpathsea finds only by
/// folding case; each appearing and going again.
#[test]
fn lookup_skip_output_directory_and_case() {
    lookup_steps(
        "lo",
        &[
            (
                "a file appeared in the output directory",
                &|d| std::fs::write(d.out.join("flashout.tex"), "Out: here.\n").unwrap(),
                None,
            ),
            (
                "a name differing in case appeared",
                &|d| std::fs::write(d.proj.join("FlashCase.STY"), "% case\n").unwrap(),
                None,
            ),
            (
                "both went",
                &|d| {
                    std::fs::remove_file(d.out.join("flashout.tex")).unwrap();
                    std::fs::remove_file(d.proj.join("FlashCase.STY")).unwrap();
                },
                None,
            ),
        ],
    );
}

/// LOOKUP-SKIP, #1549's review case (d): a directory's signature taken
/// within its modification-time tick (racy) proves nothing. A rename in the
/// project to a name a lookup tries keeps the directory's length and
/// identity, and the time is put back as a coarse clock would leave it
/// (`FLASHTEX_RACY_MS`, a one-day tick, as in
/// `a_same_size_edit_within_the_mtime_tick_is_seen`): only the racy rule
/// makes the check list the directory again. In the body (the journal) and
/// the preamble (S₀'s key).
#[test]
fn lookup_skip_d_a_rename_within_the_mtime_tick() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-look-ld");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(proj.join("flashrac0.sty"), "% body\n").unwrap();
    std::fs::write(proj.join("flashrap0.sty"), "% preamble\n").unwrap();
    let filler: String = article(2)
        .split("\\section{Start}")
        .nth(1)
        .unwrap()
        .replace("\\end{document}\n", "");
    let doc = format!(
        "\\documentclass{{article}}\n\
         \\IfFileExists{{flashrapy.sty}}{{\\def\\pre{{yes}}}}{{\\def\\pre{{no}}}}\n\
         \\begin{{document}}\nPreamble: \\pre.\n\n{filler}\n\
         \\IfFileExists{{flashracy.sty}}{{Body: yes.}}{{Body: no.}}\n\n\
         \\end{{document}}\n"
    );
    let main = "main.tex";
    std::fs::write(proj.join(main), &doc).unwrap();
    let host = start_host_env("ld", &[("FLASHTEX_RACY_MS", "86400000")]);
    let scratch = start_host("lds");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    for (k, (from, to)) in [
        ("flashrac0.sty", "flashracy.sty"),
        ("flashrap0.sty", "flashrapy.sty"),
    ]
    .into_iter()
    .enumerate()
    {
        let before = std::fs::metadata(&proj).unwrap();
        std::fs::rename(proj.join(from), proj.join(to)).unwrap();
        std::fs::File::open(&proj)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        let after = std::fs::metadata(&proj).unwrap();
        assert_eq!(
            (before.len(), before.modified().unwrap()),
            (after.len(), after.modified().unwrap()),
            "the rename must keep the directory's length and time"
        );
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        assert_ne!(
            o.done.str_field("mode"),
            Some("unchanged"),
            "{to}: not seen: {}",
            o.done
        );
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("ld{k}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, to);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// #1295: pdfTeX frees an image's name once it has written the XObject; a
/// page that draws the image again after a restore (or in a later pass)
/// must still get an `IMAGE` naming the file.
#[test]
fn an_image_drawn_again_after_a_restore_names_its_file() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-image");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/images/png-rgb8.png"),
        proj.join("logo.png"),
    )
    .unwrap();
    // One XObject (a saved box), drawn on every page.
    let mut doc = String::from(
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\newsavebox\\logo\n\
         \\begin{document}\n\\sbox\\logo{\\includegraphics[width=1cm]{logo}}\n",
    );
    for i in 1..=6 {
        doc.push_str(&format!("\\usebox\\logo\n\nPage {i} text.\n\n\\newpage\n"));
    }
    doc.push_str("\\end{document}\n");
    let main = "main.tex";
    std::fs::write(proj.join(main), &doc).unwrap();
    let host = start_host("img");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    // A word on page 4: the run restarts after page 3; the XObject was
    // written on page 1.
    let at = doc.find("Page 4 text").unwrap() + 5;
    let mut r = req(2, &proj, &out, main);
    r.edits = vec![Edit {
        path: main.into(),
        offset: at as u64,
        delete: 1,
        insert: "IV".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    assert_ne!(o.done.str_field("mode"), Some("cold"), "{:?}", o.done);
    assert!(!view.images.is_empty(), "no IMAGE message");
    for m in &view.images {
        let file = m
            .str_field("file")
            .unwrap_or_else(|| panic!("IMAGE without a file: {m:?}"));
        assert!(file.ends_with("logo.png"), "{m:?}");
        assert_eq!(m.str_field("type"), Some("png"), "{m:?}");
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// #2708 (review x-review-4): pdftex.def keeps one XObject per file and
/// options, and pdfTeX deletes its `attr` once it writes the XObject (at
/// the end of the first page that draws it). A page that draws the image
/// again after a restore must still say `interpolate`, as a scratch
/// compile's does.
#[test]
fn an_interpolated_image_drawn_again_after_a_restore_still_interpolates() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-image-interp");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/images/png-rgb8.png"),
        proj.join("logo.png"),
    )
    .unwrap();
    // The same file and options on every page: pdftex.def's one XObject.
    let mut doc =
        String::from("\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n");
    for i in 1..=6 {
        doc.push_str(&format!(
            "\\includegraphics[width=1cm,interpolate=true]{{logo}}\n\nPage {i} text.\n\n\\newpage\n"
        ));
    }
    doc.push_str("\\end{document}\n");
    let main = "main.tex";
    std::fs::write(proj.join(main), &doc).unwrap();
    let host = start_host("imginterp");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    assert!(!view.images.is_empty(), "no IMAGE message");
    for m in &view.images {
        assert_eq!(
            m.get("interpolate").and_then(Json::as_bool),
            Some(true),
            "scratch: {m:?}"
        );
    }
    // A word on page 4: the run restarts after page 3; the XObject (and
    // its attr) was written and deleted on page 1.
    let at = doc.find("Page 4 text").unwrap() + 5;
    let mut r = req(2, &proj, &out, main);
    r.edits = vec![Edit {
        path: main.into(),
        offset: at as u64,
        delete: 1,
        insert: "IV".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    assert_ne!(o.done.str_field("mode"), Some("cold"), "{:?}", o.done);
    for m in &view.images {
        assert_eq!(
            m.get("interpolate").and_then(Json::as_bool),
            Some(true),
            "after the restore: {m:?}"
        );
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Protocol §5.2: a PDF image's `width`, `height`, `orig_x` and `orig_y` are
/// the included page's box in bp, as the PDF gives it, not pdfTeX's scaled
/// points (`bp2int`), which the host sent before (found by INFDESC-APP on
/// the textbook's title-page logo, #1407). `pdf-hand.pdf`'s CropBox, the
/// box `\includegraphics` takes by default, is `[5 5.5 195 95.25]`.
#[test]
fn a_pdf_image_box_is_sent_in_bp() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-pdfimg");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/images/pdf-hand.pdf"),
        proj.join("hand.pdf"),
    )
    .unwrap();
    let main = "main.tex";
    std::fs::write(
        proj.join(main),
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\
         \\includegraphics{hand}\n\\end{document}\n",
    )
    .unwrap();
    let host = start_host("pdfimg");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    let m = view
        .images
        .iter()
        .find(|m| m.str_field("type") == Some("pdf"))
        .unwrap_or_else(|| panic!("no PDF IMAGE message: {:?}", view.images));
    let num = |k: &str| match m.get(k) {
        Some(Json::Num(f)) => *f,
        Some(Json::Int(i)) => *i as f64,
        other => panic!("{k}: {other:?} in {m:?}"),
    };
    for (k, want) in [
        ("orig_x", 5.0),
        ("orig_y", 5.5),
        ("width", 190.0),
        ("height", 89.75),
    ] {
        assert_eq!(num(k), want, "{k} in {m:?}");
    }
    assert_eq!(m.str_field("page_box"), Some("crop"), "{m:?}");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// pgf's `transparency group` is a form whose `\pdfxform attr` gives it
/// `/Group << /S /Transparency ... >>`: PDF composites it, then paints it
/// with the opacity where it is drawn, so its FORM says it is a group
/// (spec §4.9's GROUP flag; the client paints it so) and the page that
/// draws it under the opacity is complete; a form without the attr is no
/// group (review of #2636).
#[test]
fn a_pgf_transparency_group_is_a_group_form() {
    use flashtex_display_list::page::flags;
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-tgroup");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    std::fs::write(
        proj.join(main),
        "\\documentclass{article}\n\\usepackage{tikz}\n\\begin{document}\n\
         \\begin{tikzpicture}\\begin{scope}[transparency group, opacity=0.5]\n\
         \\fill[red] (0,0) rectangle (2,2); \\fill[blue] (1,1) rectangle (3,3);\n\
         \\end{scope}\\end{tikzpicture}\n\
         \\setbox0\\hbox{x}\\immediate\\pdfxform0 \\pdfrefxform\\pdflastxform\n\
         \\end{document}\n",
    )
    .unwrap();
    let host = start_host("tgroup");
    let mut c =
        Client::connect_accepting(&host.1, &[flashtex_display_list::accept::ALPHA]).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let p = &view.pages[&0];
    assert!(p.unsupported.is_empty(), "{:?}", p.unsupported);
    let groups: Vec<bool> = view
        .forms
        .values()
        .map(|f| f.flags & flags::GROUP != 0)
        .collect();
    assert!(
        groups.contains(&true) && groups.contains(&false),
        "{groups:?}"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// An ExtGState in an object (`\pdfobj`) written at the end of the
/// document, after the pages whose `gs` names it, as pgf writes its own:
/// an edit that resumes the compile past page 1 keeps page 1 (it is not
/// shipped again), and when the object is written with other bytes page 1
/// must follow them, as a scratch compile of the edited document draws it
/// (review of #2634: every restore dropped the streams waiting for the
/// object, and a stream that had read it was never built again).
#[test]
fn a_kept_page_follows_its_ext_gstate_object_written_again() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-gsobj");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let doc = |alpha: &str| {
        format!(
            "\\documentclass{{article}}\n\
             \\pdfobj reserveobjnum \\edef\\gsobj{{\\the\\pdflastobj}}\n\
             \\edef\\x{{\\noexpand\\pdfpageresources{{/ExtGState \\gsobj\\space 0 R}}}}\\x\n\
             \\AtEndDocument{{\\immediate\\pdfobj useobjnum \\gsobj{{<< /a << /ca \\myalpha >> >>}}}}\n\
             \\begin{{document}}\n\
             \\pdfliteral{{/a gs 1 0 0 rg 0 0 50 50 re f}}Page one.\n\
             \\newpage\n\
             Page two.\n\
             \\newpage\n\
             \\gdef\\myalpha{{{alpha}}}Page three.\n\
             \\end{{document}}\n"
        )
    };
    let fill_alpha = |p: &Page| -> Vec<f64> {
        p.items
            .iter()
            .filter_map(|i| match i {
                Item::FillAlpha(a) => Some(*a),
                _ => None,
            })
            .collect()
    };
    std::fs::write(proj.join(main), doc("0.2")).unwrap();
    let host = start_host("gsobj");
    let mut c =
        Client::connect_accepting(&host.1, &[flashtex_display_list::accept::ALPHA]).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    assert_eq!(
        fill_alpha(&view.pages[&0]),
        vec![0.2],
        "{:?}",
        view.pages[&0].unsupported
    );
    std::fs::write(proj.join(main), doc("0.9")).unwrap();
    let o = compile(&mut c, &mut view, &req(2, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    assert_eq!(o.done.str_field("mode"), Some("incremental"), "{}", o.done);
    // (page 2 kept too: the run resumed past page 1; page 1 arrives again
    // only as the object is written)
    assert!(
        !o.order.contains(&1),
        "page 2 was shipped again: {:?}",
        o.order
    );
    let p = &view.pages[&0];
    assert!(p.unsupported.is_empty(), "{:?}", p.unsupported);
    assert_eq!(
        fill_alpha(p),
        vec![0.9],
        "page 1 kept the object's old bytes"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A `\pdfpagesattr` set at the end of the document, which pdfTeX writes
/// into the root `/Pages` node then: every page without a `/Rotate` of its
/// own shows its `/Rotate`, the pages shipped before it was set too, and
/// after an edit that changes it a kept page (not shipped again) is sent
/// again turned (#2473; spec §4.7 ROTATE).
#[test]
fn a_kept_page_turns_with_the_pdfpagesattr_set_at_the_end() {
    use flashtex_display_list::page::flags;
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-pagesattr");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let doc = |rotate: u32| {
        format!(
            "\\documentclass{{article}}\n\
             \\AtEndDocument{{\\clearpage\\edef\\x{{\\global\\pdfpagesattr{{/Rotate \\myrot}}}}\\x}}\n\
             \\begin{{document}}\n\
             Page one.\n\
             \\newpage\n\
             Page two.\n\
             \\newpage\n\
             \\gdef\\myrot{{{rotate}}}Page three.\n\
             \\end{{document}}\n"
        )
    };
    let turns = |view: &View| -> Vec<u32> {
        (0..3)
            .map(|i| flags::quarter_turns(view.pages[&i].flags) as u32)
            .collect()
    };
    std::fs::write(proj.join(main), doc(90)).unwrap();
    let host = start_host("pagesattr");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    assert_eq!(turns(&view), vec![1, 1, 1]);
    std::fs::write(proj.join(main), doc(180)).unwrap();
    let o = compile(&mut c, &mut view, &req(2, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    assert_eq!(o.done.str_field("mode"), Some("incremental"), "{}", o.done);
    assert_eq!(turns(&view), vec![2, 2, 2], "{:?}", o.order);
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// An edit that converges before the last page, in a document whose
/// `\pdfpagesattr` is set at its end: the page made again is shipped without
/// that `/Rotate` and must show it like the kept pages (#2473).
#[test]
fn a_page_made_again_turns_with_the_pdfpagesattr_set_at_the_end() {
    use flashtex_display_list::page::flags;
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-pagesattr2");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let text = article(8).replacen(
        "\\begin{document}",
        "\\AtEndDocument{\\clearpage\\global\\pdfpagesattr{/Rotate 90}}\n\\begin{document}",
        1,
    );
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let host = start_host("pa2");
    let scratch = start_host("pa2s");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let at = text.find("\\frac{a}{b}$ ").unwrap() + "\\frac{a}{b}$ ".len();
    for (k, (delete, insert, what)) in [(0, "x", "a letter"), (1, "", "its revert")]
        .into_iter()
        .enumerate()
    {
        id += 1;
        let mut r = req(id, &proj, &out, "main.tex");
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete,
            insert: insert.into(),
        }];
        let o = compile(&mut c, &mut view, &r);
        let pages = o.done.int_field("pages").unwrap_or(0);
        assert!(
            o.done.int_field("converged_at").is_some_and(|p| p < pages),
            "{what}: no convergence before the last page: {}",
            o.done
        );
        assert!(!o.order.is_empty(), "{what}: no page was sent");
        for (i, p) in &view.pages {
            assert_eq!(flags::quarter_turns(p.flags), 1, "{what}: page {i}");
        }
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("pa{k}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", what);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Protocol §5.2's `group`: graphicx gives every included PDF a
/// transparency group through `\pdfximage attr{/Group ...}`, which the
/// preview paints as a layer; a bare `\pdfximage` has none. pdfTeX frees
/// the attr once the XObject is written (with the first page that draws
/// it), so a page typeset later, here after an edit resumes the compile
/// past that page, must still send the group (a key without it would also
/// be a new key for the same image).
#[test]
fn a_pdf_image_is_a_transparency_group_when_its_attr_gives_one() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-pdfgroup");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/images/pdf-hand.pdf"),
        proj.join("hand.pdf"),
    )
    .unwrap();
    let main = "main.tex";
    let doc = |text: &str| {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{graphicx}}\n\\begin{{document}}\n\
             \\includegraphics{{hand}}\n\\newpage\n\
             \\pdfximage{{hand.pdf}}\\pdfrefximage\\pdflastximage\n\\newpage\n\
             \\includegraphics{{hand}} {text}\n\\end{{document}}\n"
        )
    };
    std::fs::write(proj.join(main), doc("One.")).unwrap();
    let host = start_host("pdfgroup");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    std::fs::write(proj.join(main), doc("Two.")).unwrap();
    let o = compile(&mut c, &mut view, &req(2, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    // graphicx's image is `/Im1`, the bare one `/Im2`
    let groups = |id: i64| -> Vec<Option<bool>> {
        view.images
            .iter()
            .filter(|m| matches!(m.get("id"), Some(Json::Int(i)) if *i == id))
            .map(|m| match m.get("group") {
                Some(Json::Bool(b)) => Some(*b),
                _ => None,
            })
            .collect()
    };
    let (g1, g2) = (groups(1), groups(2));
    assert!(
        !g1.is_empty() && g1.iter().all(|g| *g == Some(true)),
        "/Im1: {g1:?} in {:?}",
        view.images
    );
    assert!(
        !g2.is_empty() && g2.iter().all(|g| g.is_none()),
        "/Im2: {g2:?} in {:?}",
        view.images
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// An image rewritten in place with other bytes of the same size and its
/// old modification time put back (`cp -p`, an archive unpacked over it):
/// its path, size, mtime and inode are the same, and only the status-change
/// time says it changed. The next compile's `IMAGE` key is a new one (the
/// preview keys its image cache by it, protocol §5.2), and it is the key a
/// fresh host sends for the file (#2445's review, the #2296 ruling).
#[test]
fn an_image_rewritten_with_its_size_and_mtime_gets_a_new_key() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-imgkey");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let hand =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/images/pdf-hand.pdf"))
            .unwrap();
    // (the same file with a byte of its binary comment line changed: the
    // same size and page, other bytes)
    let mut hand2 = hand.clone();
    assert_eq!(&hand2[9..11], b"%\xe2");
    hand2[10] = 0xe3;
    let fig = proj.join("hand.pdf");
    let t = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let write = |bytes: &[u8]| {
        std::fs::write(&fig, bytes).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&fig)
            .unwrap()
            .set_modified(t)
            .unwrap();
    };
    write(&hand);
    let main = "main.tex";
    std::fs::write(
        proj.join(main),
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\
         \\includegraphics{hand}\n\nText.\n\\end{document}\n",
    )
    .unwrap();
    let key = |images: &[Json]| -> Option<String> {
        images
            .iter()
            .rev()
            .find(|m| m.str_field("file").is_some_and(|f| f.ends_with("hand.pdf")))
            .and_then(|m| m.str_field("key").map(str::to_string))
    };
    let host = start_host("imgkey");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    let k1 = key(&view.images).expect("an IMAGE for hand.pdf");
    let before = std::fs::metadata(&fig).unwrap();
    // (past the file system's timestamp granularity: Linux takes the
    // status-change time from a coarse clock)
    std::thread::sleep(Duration::from_millis(50));
    write(&hand2);
    let after = std::fs::metadata(&fig).unwrap();
    {
        use std::os::unix::fs::MetadataExt;
        // the case: nothing but the status-change time differs
        assert_eq!(
            (
                before.len(),
                before.mtime(),
                before.mtime_nsec(),
                before.ino()
            ),
            (after.len(), after.mtime(), after.mtime_nsec(), after.ino())
        );
        assert_ne!(
            (before.ctime(), before.ctime_nsec()),
            (after.ctime(), after.ctime_nsec())
        );
    }
    let n = view.images.len();
    let o = compile(&mut c, &mut view, &req(2, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    let k2 = key(&view.images[n..]).expect("an IMAGE for the rewritten hand.pdf");
    assert_ne!(k1, k2, "the rewritten image's key");
    let _ = c.bye();
    // a fresh host on the same file sends the same key
    let host2 = start_host("imgkey2");
    let mut c2 = Client::connect(&host2.1).unwrap();
    let mut view2 = View::default();
    let o = compile(&mut c2, &mut view2, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{:?}", o.done);
    assert_eq!(key(&view2.images), Some(k2), "a fresh host's key");
    let _ = c2.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// #1294: an `export` of the same job in the same directory must leave the
/// next compile's PDF and log as the same compiles give without the export.
/// #2700: the export runs in `<out>.export`, a copy of the output
/// directory, and leaves the files the resident engine's checkpoints hold
/// alone, so the next compile is still incremental (it was a cold one from
/// page 1: 23 s for one character in a 1152-page book).
#[test]
fn an_export_in_the_same_directory_leaves_the_next_compile_exact() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-exp2");
    let (proj, out) = (base.join("proj"), base.join("out"));
    let main = "main.tex";
    // Numbered items on every page, nothing in the `.aux` but the page
    // count: one more item on page 3 renumbers every later one (no
    // convergence, no second pass), and the restart has the PDF open and
    // shorter than the exported one.
    let mut doc = String::from(
        "\\documentclass{article}\n\\newcounter{x}\n\
         \\newcommand\\X{\\stepcounter{x}[\\arabic{x}] }\n\\begin{document}\n",
    );
    for p in 0..10 {
        for i in 0..6 {
            doc.push_str(&format!(
                "\\X Item {p}.{i}: {}\n\n",
                "some words to fill the line and the page ".repeat(6)
            ));
        }
        doc.push_str("\\newpage\n");
    }
    doc.push_str("\\end{document}\n");
    let first = "Item 2.0: ";
    let at = doc.find(first).unwrap();
    let insert = "\\X ".to_string();
    let run = |export: bool| -> (Vec<u8>, Vec<u8>, Json) {
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(proj.join(main), &doc).unwrap();
        let host = start_host("exp2");
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut id = 0;
        for _ in 0..4 {
            id += 1;
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        if export {
            id += 1;
            let mut r = CompileRequest::new(id, proj.to_str().unwrap(), main);
            r.output_dir = Some(out.to_str().unwrap().into());
            r.export = true;
            let before: Vec<Vec<u8>> = ["main.pdf", "main.log", "main.aux"]
                .iter()
                .map(|f| std::fs::read(out.join(f)).unwrap())
                .collect();
            let o = compile(&mut c, &mut view, &r);
            assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
            let staged = base.join("out.export/main.pdf");
            assert_eq!(
                o.done.str_field("pdf"),
                Some(staged.to_str().unwrap()),
                "{}",
                o.done
            );
            let pdf = std::fs::read(&staged).unwrap();
            assert!(pdf.windows(12).any(|w| w == b"/FlateDecode"));
            for (f, b) in ["main.pdf", "main.log", "main.aux"].iter().zip(&before) {
                assert!(
                    &std::fs::read(out.join(f)).unwrap() == b,
                    "the export wrote {f} in the output directory"
                );
            }
        }
        id += 1;
        let mut r = req(id, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: at as u64,
            delete: 0,
            insert: insert.clone(),
        }];
        let o = compile(&mut c, &mut view, &r);
        let _ = c.bye();
        (
            std::fs::read(out.join("main.pdf")).unwrap(),
            std::fs::read(out.join("main.log")).unwrap(),
            o.done,
        )
    };
    let (pdf1, log1, done1) = run(false);
    let (pdf2, log2, done2) = run(true);
    assert_eq!(done1.str_field("status"), Some("ok"), "{done1}");
    assert_eq!(done2.str_field("status"), Some("ok"), "{done2}");
    assert_ne!(done1.str_field("mode"), Some("cold"), "{done1}");
    assert_eq!(
        done2.str_field("mode"),
        done1.str_field("mode"),
        "the compile after an export restarts as it would without one\n{done1}\n{done2}"
    );
    assert_eq!(
        done2.get("restart_page"),
        done1.get("restart_page"),
        "{done1}\n{done2}"
    );
    assert!(
        pdf1 == pdf2,
        "the preview PDF after an export differs\n{done1}\n{done2}"
    );
    assert!(
        log1 == log2,
        "the log after an export differs\n{done1}\n{done2}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane P4-TYPING-200WPM: a keystroke that undoes the one before (a letter
/// typed and deleted, typed again) finds nothing new against the run the
/// keystrokes stopped: that run goes on as its compile. The pages it had
/// shipped, the edited one among them, are the compile's at once: `PAGES`
/// says they are current before the run ships its next page. Pages that run
/// shipped while the newer compile was queued (which a superseded compile
/// does not send) may come first, as the catch-up of what the client lacks;
/// no page typeset after it goes on may. The client ends equal to a
/// from-scratch compile.
#[test]
fn a_keystroke_that_changes_nothing_has_its_page_at_once() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-continued");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    std::fs::write(proj.join(main), article(60)).unwrap();
    let host = start_host("u");
    let scratch = start_host("v");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    // The first long prose line: a paragraph inserted there reflows the
    // rest, so the run after it goes on long after its edited page.
    let text = String::from_utf8_lossy(&std::fs::read(proj.join(main)).unwrap()).into_owned();
    let lines: Vec<&str> = text.split('\n').collect();
    let line = lines
        .iter()
        .position(|t| {
            t.split(' ').count() > 6 && !t.trim_start().starts_with('%') && !t.starts_with('\\')
        })
        .expect("a prose line");
    let offset: usize = lines[..line].iter().map(|l| l.len() + 1).sum();
    let this = lines[line];
    let para = format!("{this}\n\n{this}\n\n");
    let insert = |at: usize| Edit {
        path: main.into(),
        offset: at as u64,
        delete: 0,
        insert: para.clone(),
    };
    let delete = Edit {
        path: main.into(),
        offset: offset as u64,
        delete: para.len() as u64,
        insert: String::new(),
    };
    // A round shows the continuation only when r1 was still running when
    // r2 came, and r2 when r3 came (both cancelled, by their DONEs): the
    // client sends r2 and r3 as soon as r1's edited page arrives, but under
    // load r1 may finish first. The rounds go on, at least 3, until one has
    // shown it (at most 12): the outcome is read from the protocol's DONEs,
    // not from the timing of one round.
    let mut seen_current_first = 0;
    for round in 0..12 {
        if round >= 3 && seen_current_first > 0 {
            break;
        }
        let (id1, id2, id3) = (id + 1, id + 2, id + 3);
        id += 3;
        let mut r1 = req(id1, &proj, &out, main);
        r1.edits = vec![insert(offset)];
        c.compile(&r1).unwrap();
        // r1's edited page: the first page frame of r1
        let mut edited = None;
        let mut dones = vec![];
        while edited.is_none() && dones.is_empty() {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Font(f) => {
                    view.fonts.insert(f.id, f.key);
                }
                Event::Sources(s) => {
                    for (i, p) in s.files {
                        view.files.insert(i, p);
                    }
                    for (i, f, l) in s.spans {
                        view.spans.insert(i, (f, l));
                    }
                }
                Event::Page(p) => {
                    edited = Some(p.index);
                    view.page_fonts.insert(p.index, view.fonts.clone());
                    view.pages.insert(p.index, p);
                }
                Event::Done(d) => dones.push(d),
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
        let edited = edited.expect("r1's edited page");
        // the delete and the insert again, right behind, as typing sends them
        let mut r2 = req(id2, &proj, &out, main);
        r2.edits = vec![delete.clone()];
        let mut r3 = req(id3, &proj, &out, main);
        r3.edits = vec![insert(offset)];
        c.compile(&r2).unwrap();
        c.compile(&r3).unwrap();
        // r3's frames up to its first `PAGES`: the pages sent before it,
        // and the ranges it says are current
        let mut started = 0;
        let mut r3_pages_before: Vec<u32> = vec![];
        let mut r3_current: Option<Vec<(i64, i64)>> = None;
        while dones.len() < 3 {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Started(j) => started = j.int_field("id").unwrap_or(0),
                Event::Font(f) => {
                    view.fonts.insert(f.id, f.key);
                }
                Event::Sources(s) => {
                    for (i, p) in s.files {
                        view.files.insert(i, p);
                    }
                    for (i, f, l) in s.spans {
                        view.spans.insert(i, (f, l));
                    }
                }
                Event::Page(p) => {
                    if started == id3 && r3_current.is_none() {
                        r3_pages_before.push(p.index);
                    }
                    view.page_fonts.insert(p.index, view.fonts.clone());
                    view.pages.insert(p.index, p);
                }
                Event::Pages(j) => {
                    if j.int_field("id") == Some(id3) && r3_current.is_none() {
                        let ranges = j.get("current").and_then(Json::as_array).map(|rs| {
                            rs.iter()
                                .filter_map(|r| {
                                    let a = r.as_array()?;
                                    Some((a.first()?.as_i64()?, a.get(1)?.as_i64()?))
                                })
                                .collect()
                        });
                        r3_current = Some(ranges.unwrap_or_default());
                    }
                }
                Event::Done(d) => dones.push(d),
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
        assert_eq!(dones[2].int_field("id"), Some(id3));
        assert_eq!(dones[2].str_field("status"), Some("ok"), "{}", dones[2]);
        // (when r1 had finished before r2 came, r3 is an ordinary compile)
        if dones[0].str_field("status") == Some("cancelled")
            && dones[1].str_field("status") == Some("cancelled")
        {
            // Before r3's first `PAGES`, the host may send pages the stopped
            // run shipped while a newer compile was queued (a superseded
            // compile sends no pages: `Target::quiet`), which the client
            // lacks (`Live::catch_up`): pages that run typeset, from the
            // edited page on, `typeset_pages` of them.
            let typeset = |d: &Json| d.int_field("typeset_pages").unwrap_or(0).max(0);
            let shipped = typeset(&dones[0]).max(typeset(&dones[1])) as u32;
            let current = r3_current.clone().unwrap_or_default();
            let covers = |i: u32| {
                current
                    .iter()
                    .any(|&(lo, hi)| lo <= i as i64 && i as i64 <= hi)
            };
            let caught_up = r3_current.is_some()
                && covers(edited)
                && r3_pages_before
                    .iter()
                    .all(|&i| i >= edited && i < edited + shipped && covers(i));
            if dones[2].str_field("mode") == Some("continued") {
                // The run r1 started goes on: no page it typesets after going
                // on comes before the `PAGES` that says the edited page is
                // current.
                assert!(
                    caught_up,
                    "round {round}: r3 sent pages {r3_pages_before:?} before its first \
                     `PAGES` {:?}; r1 had shipped {shipped} from page {edited}",
                    r3_current
                );
                seen_current_first += 1;
            } else {
                // An ordinary compile (the stopped run settled or abandoned):
                // its first page frame is the edited page, unless it caught up
                // first as above.
                assert!(
                    caught_up || r3_pages_before.first() == Some(&edited),
                    "round {round}: r3 ({}) sent pages {r3_pages_before:?} before its first \
                     `PAGES` {:?}",
                    dones[2].str_field("mode").unwrap_or("?"),
                    r3_current
                );
            }
        }
        let count = dones[2].int_field("pages").unwrap_or(0) as usize;
        view.count = count;
        view.pages.retain(|&i, _| (i as usize) < count);
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("c{round}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("continued round {round}"),
        );
        // back to the base text for the next round
        let mut r4 = req(id + 1, &proj, &out, main);
        id += 1;
        r4.edits = vec![delete.clone()];
        compile(&mut c, &mut view, &r4);
    }
    assert!(
        seen_current_first > 0,
        "no keystroke found its page current at once (in 12 rounds)"
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// The display list's side table at a convergence (BEAMER-LATENCY, #1319):
/// one source line long enough to fill three pages, and an edit at its
/// start that changes no glyph (a second space after its first word) but
/// moves the column of every later character of the line. The pages it
/// re-typesets equal the old ones, and the convergence test compares the
/// state, where the rest of the paragraph still waits to be shipped. Those
/// nodes' source positions (in `dl_side`) were dead for the test: the run
/// converged and kept the old run's next pages, whose glyphs named the old
/// columns. A live node's position is compared now, so the run goes on
/// until the line is shipped, and every page equals a from-scratch compile.
#[test]
fn a_kept_page_never_names_a_moved_column() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-cols");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let doc = article(8);
    let cut = doc.find("\n\n").unwrap() + 2;
    // one line, about three pages of words
    let words: Vec<String> = (0..1800).map(|i| format!("word{}", i % 97)).collect();
    let long = format!("Begin {}.\n\n", words.join(" "));
    let text = format!("{}{}{}", &doc[..cut], long, &doc[cut..]);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let host = start_host("c");
    let scratch = start_host("cs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let at = text.find("Begin ").unwrap() + "Begin ".len();
    for (k, (delete, insert)) in [(0, " "), (1, "")].into_iter().enumerate() {
        id += 1;
        let mut r = req(id, &proj, &out, "main.tex");
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete,
            insert: insert.into(),
        }];
        let o = compile(&mut c, &mut view, &r);
        let what = if k == 0 {
            "a second space"
        } else {
            "its revert"
        };
        assert_eq!(
            o.done.str_field("mode"),
            Some("incremental"),
            "{what}: {}",
            o.done
        );
        let (p2, o2) = snapshot(&base, &proj, &out, &k.to_string());
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", what);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A chapter of the focus test's book: a `\chapter` with a label, a
/// reference to the next chapter (its number and page come from the
/// `.aux`), and text for a few pages.
fn focus_chapter(n: usize, of: usize) -> String {
    let words = [
        "alpha", "beta", "gamma", "delta", "kernel", "glue", "penalty", "boxes", "rules", "marks",
    ];
    let mut s = format!(
        "\\chapter{{Chapter {n}}}\\label{{ch:{n}}}\nSee Chapter~\\ref{{ch:{m}}} on page~\\pageref{{ch:{m}}}.\n\n",
        m = n % of + 1
    );
    for p in 0..18 {
        let line: Vec<&str> = (0..80)
            .map(|w| words[(n * 7 + p * 3 + w) % words.len()])
            .collect();
        s.push_str(&line.join(" "));
        s.push_str(".\n\n");
    }
    s
}

/// A drawn page: `\count0` and every glyph as (font key, code, x, y).
type Drawn = (i32, Vec<([u8; 32], u16, i32, i32)>);

/// The pages whose spans come from `file`, in page order, as a reader sees them.
fn pages_of(view: &View, file: &str) -> Vec<Drawn> {
    let suffix = format!("/{file}");
    view.pages
        .iter()
        .filter(|(_, p)| {
            p.items.iter().any(|it| {
                matches!(it, Item::Span(s) if *s != 0
                    && view.spans.get(s).is_some_and(|&(f, _)| view.files[&f].ends_with(&suffix)))
            })
        })
        .map(|(i, p)| {
            let fonts = &view.page_fonts[i];
            let glyphs = p
                .items
                .iter()
                .filter_map(|it| match it {
                    Item::Glyph {
                        font, code, x, y, ..
                    } => Some((fonts[font], *code, *x, *y)),
                    _ => None,
                })
                .collect();
            (p.counts[0], glyphs)
        })
        .collect()
}

/// Chapter focus (lane FOCUS-CHAPTER): a COMPILE with `includeonly` is
/// pdflatex's run of `\AtBeginDocument{\includeonly{chapters/ch2}}\input
/// main.tex`, in an output folder started from the whole document's (the
/// app's `out-focus`): only that chapter is typeset, and its pages are the
/// whole document's own (page numbers, references and positions from the
/// other chapters' `.aux`). An edit in the focused chapter is incremental
/// (S₀ does not depend on the chapter: `\includeonly`'s lookup is after
/// it) and equals a from-scratch compile of the focused job, and dropping
/// the focus gives the whole document again, equal to a from-scratch
/// compile.
#[test]
fn a_focused_compile_is_includeonly_and_keeps_the_documents_pages() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-focus");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, outf) = (base.join("proj"), base.join("out"), base.join("out-focus"));
    std::fs::create_dir_all(proj.join("chapters")).unwrap();
    // The project's folders in the output folder, as the app's copy makes
    // them (and latexmk): pdfTeX cannot create `chapters/` for `ch1.aux`.
    std::fs::create_dir_all(out.join("chapters")).unwrap();
    let of = 3;
    let mut main = String::from("\\documentclass{report}\n\\begin{document}\n\\tableofcontents\n");
    for n in 1..=of {
        std::fs::write(
            proj.join(format!("chapters/ch{n}.tex")),
            focus_chapter(n, of),
        )
        .unwrap();
        main.push_str(&format!("\\include{{chapters/ch{n}}}\n"));
    }
    main.push_str("\\end{document}\n");
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    let host = start_host("f");
    let scratch = start_host("fs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();

    // The whole document, settled.
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let full_count = view.count;
    let full_ch2 = pages_of(&view, "chapters/ch2.tex");
    assert!(
        full_ch2.len() >= 2,
        "chapter 2 spans {} pages",
        full_ch2.len()
    );
    assert!(!pages_of(&view, "chapters/ch1.tex").is_empty());

    // Focused on chapter 2, from a copy of the whole document's output.
    copy_dir(&out, &outf);
    let focus = Some(vec!["chapters/ch2".to_string()]);
    let mut r = req(2, &proj, &outf, "main.tex");
    r.includeonly = focus.clone();
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    assert_eq!(
        o.started.get("keep").and_then(Json::as_bool),
        Some(false),
        "another job"
    );
    let argv = o.started.get("argv").and_then(Json::as_array).unwrap();
    assert_eq!(
        argv.last().and_then(Json::as_str),
        Some("\\AtBeginDocument{\\includeonly{chapters/ch2}}\\input main.tex"),
        "{}",
        o.started
    );
    assert!(
        view.count < full_count,
        "{} pages focused, {full_count} whole",
        view.count
    );
    assert!(
        pages_of(&view, "chapters/ch1.tex").is_empty(),
        "chapter 1 typeset"
    );
    assert!(
        pages_of(&view, "chapters/ch3.tex").is_empty(),
        "chapter 3 typeset"
    );
    assert!(
        pages_of(&view, "chapters/ch2.tex") == full_ch2,
        "the focused chapter's pages are not the whole document's"
    );

    // An edit in the focused chapter equals a from-scratch focused compile.
    let ch2 = std::fs::read_to_string(proj.join("chapters/ch2.tex")).unwrap();
    let at = ch2.find("kernel").unwrap();
    let mut r = req(3, &proj, &outf, "main.tex");
    r.includeonly = focus.clone();
    r.edits = vec![Edit {
        path: "chapters/ch2.tex".into(),
        offset: at as u64,
        delete: "kernel".len() as u64,
        insert: "colonel".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    assert_eq!(
        o.done.str_field("mode"),
        Some("incremental"),
        "an edit in the focused chapter keeps S0: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &outf, "e");
    compare_with_scratch_job(
        &scratch.1,
        &view,
        &proj,
        &outf,
        &p2,
        &o2,
        "main.tex",
        focus,
        "an edit in the focused chapter",
    );

    // The whole document again, with the edit.
    let o = compile(&mut c, &mut view, &req(4, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    assert_eq!(
        o.started.get("keep").and_then(Json::as_bool),
        Some(false),
        "another job"
    );
    assert_eq!(view.count, full_count);
    let (p3, o3) = snapshot(&base, &proj, &out, "w");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p3,
        &o3,
        "main.tex",
        "the whole document after a focus",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A file tested with `\openin`/`\closein` on page 1 and `\input` pages
/// later (`incr::Session::restart_point`): the checkpoints between the test
/// and the `\input` are not restart points for an edit in the file, those in
/// it before the edit are. Each edit restarts after the gap, not at S₀, and
/// every page equals a from-scratch compile.
#[test]
fn an_edit_after_an_early_openin_test_restarts_near_it() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-openin");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let words = [
        "alpha", "beta", "gamma", "delta", "kernel", "glue", "penalty", "boxes", "rules", "marks",
    ];
    let paras = |seed: usize, n: usize| -> String {
        (0..n)
            .map(|p| {
                let l: Vec<&str> = (0..70)
                    .map(|w| words[(seed * 7 + p * 3 + w) % words.len()])
                    .collect();
                l.join(" ") + "."
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    std::fs::write(
        proj.join("main.tex"),
        format!(
            "\\documentclass{{article}}\n\\newread\\probe\n\\begin{{document}}\n\
             \\openin\\probe=ch2.tex \\ifeof\\probe No chapter.\\else Chapter found.\\fi \\closein\\probe\n\
             {}\n\\input ch2.tex\n{}\n\\end{{document}}\n",
            paras(1, 30),
            paras(3, 6)
        ),
    )
    .unwrap();
    let ch2 = format!("\\section{{Two}}\n{}\n", paras(2, 30));
    std::fs::write(proj.join("ch2.tex"), &ch2).unwrap();
    let host = start_host("o");
    let scratch = start_host("os");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    // the pages before ch2.tex's first one: the gap after the \openin test
    let before = pages_of(&view, "ch2.tex").first().map(|p| p.0).unwrap();
    assert!(before > 3, "ch2.tex starts on page {before}");
    let mut id = 1;
    // Each edit and its revert, at positions across the chapter (where the
    // search lands depends on how many checkpoints the gap and the chapter
    // hold; near the chapter's start it landed in the gap without the
    // second search).
    for (k, at) in [
        ch2.len() / 12,
        ch2.len() / 6,
        ch2.len() / 2,
        ch2.len() * 5 / 6,
    ]
    .into_iter()
    .enumerate()
    {
        let at = at + ch2[at..].find(" kernel ").unwrap() + 1;
        for (step, (delete, insert)) in [("kernel", "colonel"), ("colonel", "kernel")]
            .into_iter()
            .enumerate()
        {
            id += 1;
            let mut r = req(id, &proj, &out, "main.tex");
            r.edits = vec![Edit {
                path: "ch2.tex".into(),
                offset: at as u64,
                delete: delete.len() as u64,
                insert: insert.into(),
            }];
            let o = compile(&mut c, &mut view, &r);
            assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
            let restart = o.done.int_field("restart_page").unwrap_or(0);
            assert!(
                restart >= before as i64 - 1,
                "edit {k}.{step}: restarted on page {restart}, ch2.tex starts on {before}: {}",
                o.done
            );
            let (p2, o2) = snapshot(&base, &proj, &out, &format!("o{k}{step}"));
            compare_with_scratch(
                &scratch.1,
                &view,
                &proj,
                &out,
                &p2,
                &o2,
                "main.tex",
                "an edit after an early \\openin test",
            );
        }
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A package installed with no host running, which the preamble's
/// `\IfFileExists` did not find before, is found by a full run; a host
/// opened from the stored S₀ (whose key's lookups are made again only
/// where something they depend on changed) must find it too. Into
/// `TEXMFHOME` (searched on disk) and into `TEXMFLOCAL` (an `!!` tree, found
/// through its `ls-R`, which the installer updates).
#[test]
fn a_persisted_s0_finds_a_package_installed_since() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let ls_r = |files: &[&str]| {
        format!(
            "% ls-R -- filename database for kpathsea; do not change this line.\n\
             ./:\ntex\n\n./tex:\nlatex\n\n./tex/latex:\n{}",
            files.iter().map(|f| format!("{f}\n")).collect::<String>()
        )
    };
    for (case, var, db) in [("home", "TEXMFHOME", false), ("local", "TEXMFLOCAL", true)] {
        let base = common::fresh_dir(&format!("flashtex-host-s0-lookup-{case}"));
        let _ = std::fs::remove_dir_all(&base);
        let (proj, out, cache, tree) = (
            base.join("proj"),
            base.join("out"),
            base.join("s0"),
            base.join("texmf"),
        );
        for d in [&proj, &out, &tree.join("tex/latex")] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(tree.join("tex/latex/flashtexother.sty"), "\\endinput\n").unwrap();
        if db {
            std::fs::write(tree.join("ls-R"), ls_r(&["flashtexother.sty"])).unwrap();
        }
        std::fs::write(
            proj.join("main.tex"),
            "\\documentclass{article}\n\
             \\IfFileExists{flashtexprobe.sty}{\\def\\probe{found}}{\\def\\probe{missing}}\n\
             \\begin{document}\nThe probe package is \\probe.\n\\end{document}\n",
        )
        .unwrap();
        let env = [
            ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
            (var, tree.to_str().unwrap()),
        ];
        {
            let host = start_host_env(&format!("a{case}"), &env);
            let mut c = Client::connect(&host.1).unwrap();
            let mut view = View::default();
            for id in 1..=4 {
                let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
                if o.done.str_field("mode") == Some("unchanged") {
                    break;
                }
            }
            let deadline = Instant::now() + Duration::from_secs(120);
            while !stored(&cache, "s0") && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = c.bye();
        }
        assert!(stored(&cache, "s0"), "{case}: no S0 was stored");
        // installed with no host running
        std::fs::write(
            tree.join("tex/latex/flashtexprobe.sty"),
            "\\ProvidesPackage{flashtexprobe}\n",
        )
        .unwrap();
        if db {
            std::fs::write(
                tree.join("ls-R"),
                ls_r(&["flashtexother.sty", "flashtexprobe.sty"]),
            )
            .unwrap();
        }
        let host = start_host_env(&format!("b{case}"), &env);
        let scratch = start_host_env(&format!("s{case}"), &env[1..]);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        for id in 1..=4 {
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        let (p2, o2) = snapshot(&base, &proj, &out, "x");
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            "main.tex",
            &format!("{case}: a package installed since S0 was stored"),
        );
        let _ = c.bye();
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// Review of #1739: a host opened from a persisted S₀ (`--s0-cache`) has
/// no checkpoint before S₀, so the whole reads between `\document`'s start
/// and the anchor (`host::whole_after_arm`, left out of S₀'s key) are
/// checked when it opens (`Key::check_arm`). A `begindocument/before` hook
/// keeps (A) the `.aux`'s size, a `\label` added; (B) the main file's size,
/// a letter typed; (D) a file's date, the file touched; (F) a file's MD5, the
/// file edited -- each with no host running. A new host from the cache
/// equals a scratch compile; for B, D and F it does not open the stored S₀.
#[test]
fn a_persisted_s0_checks_the_reads_at_the_document_start() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let body: String = (0..14)
        .map(|i| {
            format!(
                "Paragraph {i} with enough words to fill a few lines of the page, so that \
                 the document ships more than one page; math $a^{i}+b$.\n\n"
            )
        })
        .collect();
    let doc = |hook: &str, extra: &str| {
        format!(
            "\\documentclass{{article}}\n\\AddToHook{{begindocument/before}}{{{hook}}}\n\
             \\begin{{document}}\n\\section{{One}}\\label{{one}}\n{body}{extra}\
             Kept: \\x. See~\\ref{{one}}.\n\\end{{document}}\n"
        )
    };
    let t0 = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let t1 = std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_500);
    let touch = |p: &Path, t: std::time::SystemTime| {
        std::fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(t)
            .unwrap()
    };
    // (case, the hook, the body's edit, a side file and its new text, the
    // stored S₀ refused)
    type Case<'a> = (&'a str, &'a str, &'a str, Option<(&'a str, &'a str)>, bool);
    let cases: [Case; 4] = [
        (
            "A",
            "\\xdef\\x{\\pdffilesize{\\jobname.aux}}",
            "\\section{Two}\\label{two}\n",
            None,
            false,
        ),
        (
            "B",
            "\\xdef\\x{\\pdffilesize{\\jobname.tex}}",
            "A letter: x.\n",
            None,
            true,
        ),
        (
            "D",
            "\\xdef\\x{\\pdffilemoddate{stamp.tex}}",
            "",
            Some(("stamp.tex", "% a file whose date is read\n")),
            true,
        ),
        (
            "F",
            "\\xdef\\x{\\pdfmdfivesum file {stamp.tex}}",
            "",
            Some(("stamp.tex", "% a file whose digest is read, edited\n")),
            true,
        ),
    ];
    for (case, hook, extra, side, refused) in cases {
        let base = common::fresh_dir(&format!("flashtex-host-arm-{case}"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(proj.join("main.tex"), doc(hook, "")).unwrap();
        std::fs::write(proj.join("stamp.tex"), "% a file whose date is read\n").unwrap();
        touch(&proj.join("stamp.tex"), t0);
        let cache_env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
        // a whole stored S0 (not the writer's `.tmp`)
        let stored = || {
            std::fs::read_dir(&cache).is_ok_and(|d| {
                d.flatten()
                    .any(|e| e.path().extension().is_some_and(|x| x == "s0"))
            })
        };
        {
            let host = start_host_env(&format!("a{case}"), &cache_env);
            let mut c = Client::connect(&host.1).unwrap();
            let mut view = View::default();
            for id in 1..=4 {
                let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
                if o.done.str_field("mode") == Some("unchanged") {
                    break;
                }
            }
            // The writer thread (`host::s0write`) writes S0 after DONE, and
            // a host that ends does not wait for it; so wait here (a
            // generous bound, for a loaded runner) before the host is killed.
            let deadline = Instant::now() + Duration::from_secs(120);
            while !stored() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = c.bye();
        }
        assert!(stored(), "{case}: no S0 was stored");
        // the edit, with no host running
        std::fs::write(proj.join("main.tex"), doc(hook, extra)).unwrap();
        if let Some((name, text)) = side {
            std::fs::write(proj.join(name), text).unwrap();
            touch(&proj.join(name), t1);
        }
        let host = start_host_env(&format!("b{case}"), &cache_env);
        let scratch = start_host(&format!("s{case}"));
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
        if refused {
            assert_ne!(o.done.str_field("mode"), Some("open"), "{case}: {}", o.done);
        }
        for id in 2..=4 {
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        let (p2, o2) = snapshot(&base, &proj, &out, "x");
        touch(&p2.join("stamp.tex"), if side.is_some() { t1 } else { t0 });
        let what = format!("{case}: opened from the stored S0");
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", &what);
        let _ = c.bye();
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// A second pdflatex.fmt, another format than [`fmt_dir`]'s: made from an
/// ini file that lets `\flashtexformatmark` be `\relax` and then reads pdflatex.ini
/// (a format rebuilt after a TeX Live update, as the app's format cache
/// stores it: under another name, `flashtex_runtime::formats`).
fn fmt_dir_marked() -> PathBuf {
    let fmt = common::fresh_dir("flashtex-host-fmt-marked");
    let _ = std::fs::remove_dir_all(&fmt);
    std::fs::create_dir_all(&fmt).unwrap();
    std::fs::write(
        fmt.join("flashtexmarked.ini"),
        // (INITEX has no braces yet: `\let`)
        "\\let\\flashtexformatmark\\relax \\input pdflatex.ini\n",
    )
    .unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
        .args([
            "-ini",
            "-jobname=pdflatex",
            "-progname=pdflatex",
            "-etex",
            "-translate-file=cp227.tcx",
            "flashtexmarked.ini",
        ])
        .current_dir(&fmt)
        .env("FLASHTEX_POOL", pool())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "building the marked pdflatex.fmt failed");
    fmt
}

/// The format is not among what a persisted S₀ is checked for: a host
/// started with another pdflatex.fmt (TeX Live updated, the format cache
/// rebuilt it under a new name and kept the old file) opened the stored
/// S₀ of the old format and showed what the old format typesets. A host
/// with the new format refuses the stored S₀ and equals a scratch compile
/// with the new format.
#[test]
fn a_persisted_s0_is_refused_under_another_format() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s0-format");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        proj.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\
         Made with format \\ifdefined\\flashtexformatmark B\\else A\\fi.\n\\end{document}\n",
    )
    .unwrap();
    let cache_env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    {
        let host = start_host_env("fa", &cache_env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        for id in 1..=4 {
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        // (the writer thread writes S0 after DONE; a host that ends does
        // not wait for it)
        let deadline = Instant::now() + Duration::from_secs(120);
        while !stored(&cache, "s0") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = c.bye();
    }
    assert!(stored(&cache, "s0"), "no S0 was stored");
    let marked = fmt_dir_marked();
    let fmt_env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_FORMATS", marked.to_str().unwrap()),
    ];
    let host = start_host_env("fb", &fmt_env);
    let scratch = start_host_env("fs", &fmt_env[1..]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_ne!(
        o.done.str_field("mode"),
        Some("open"),
        "the stored S0 of another format was opened: {}",
        o.done
    );
    for id in 2..=4 {
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let (p2, o2) = snapshot(&base, &proj, &out, "x");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "opened under another format",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_dir_all(&marked);
}

/// T7-CONV (T7's plain-10 letter@start, #1850): a letter typed on the line
/// of the document's first inline math, after the math. amsmath's
/// `\every@math@size` sets `\strutbox@` globally there, so the box lives
/// in every later state with that line's source position, and an edited
/// line has a new span in every run: compared as span ids, the old run's
/// entry never equalled the new run's and no compile converged. Compared
/// as places (file, line, column) they are equal, the run converges after
/// the edited page, and every page still equals a from-scratch compile;
/// a letter typed before the math (which moves the box's column) and its
/// revert, too.
#[test]
fn an_edited_line_converges_with_a_box_set_on_it() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-strutbox");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let text = article(8);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let host = start_host("sb");
    let scratch = start_host("sbs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let math = text.find("\\frac{a}{b}$ ").unwrap() + "\\frac{a}{b}$ ".len();
    let (after, before) = (math, text.find(" with $x_").unwrap());
    for (k, (at, delete, insert, what, converges)) in [
        (after, 0, "x", "a letter after the math", true),
        (after, 1, "", "its revert", true),
        (before, 0, "x", "a letter before the math", false),
        (before, 1, "", "its revert", false),
    ]
    .into_iter()
    .enumerate()
    {
        id += 1;
        let mut r = req(id, &proj, &out, "main.tex");
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete,
            insert: insert.into(),
        }];
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(
            o.done.str_field("mode"),
            Some("incremental"),
            "{what}: {}",
            o.done
        );
        if converges {
            let pages = o.done.int_field("pages").unwrap_or(0);
            let at = o.done.int_field("converged_at");
            assert!(
                at.is_some_and(|p| p < pages),
                "{what}: no convergence before the last page: {}",
                o.done
            );
        }
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("sb{k}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", what);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane reopen-fix: a reopen from S₀ with no `viewport` (the app sends none
/// while its view is at the first page) runs the passes its run is owed, as
/// any compile does. A host stopped in a run's end leaves a `.toc` cut short
/// beside the `.aux` S₀ was taken with; the reopen typeset the book with it
/// once and ended there: the pages, the PDF and the log of a run that asks
/// to be run again. And a reopen owed none still runs one.
#[test]
fn a_reopen_at_the_first_page_runs_the_passes_a_cut_toc_needs() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s0toc");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    // (S₀ alone: what a book never scrolled has stored)
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "off"),
    ];
    {
        let host = start_host_env("s0toca", &env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        for id in 1..=6 {
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
            assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        let deadline = Instant::now() + Duration::from_secs(600);
        while !stored(&cache, "s0") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = c.bye();
    }
    assert!(stored(&cache, "s0"), "no S0 was stored");
    let scratch = start_host("s0tocs");
    for tag in ["whole", "cut"] {
        if tag == "cut" {
            std::fs::write(out.join("main.toc"), "").unwrap();
        }
        let host = start_host_env("s0tocb", &env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
        let ran: Vec<&str> = o
            .done
            .get("pass_modes")
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .filter_map(Json::as_str)
            .collect();
        let (p2, o2) = snapshot(&base, &proj, &out, tag);
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", tag);
        eprintln!("{tag}: {}", o.done);
        if tag == "whole" {
            // (one run, every page once)
            assert!(ran.len() <= 1, "{}", o.done);
            assert_eq!(
                o.done.int_field("typeset_pages"),
                o.done.int_field("pages"),
                "{}",
                o.done
            );
        } else {
            // (how many more, and from where, is the passes' own business)
            assert!(ran.len() > 1 && ran[0] == "open", "{}", o.done);
        }
        let _ = c.bye();
    }
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane reopen-fix: a reopen from the ladder and its kept pages, with no
/// `viewport`, is owed no pass and runs none: it typesets the pages after
/// the last rung only (as a document of 200 pages or more, no fills).
#[test]
fn a_reopen_at_the_first_page_from_kept_pages_runs_one_pass() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1one");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(
        &proj,
        &out,
        &cache,
        "s1onea",
        &[("FLASHTEX_S1_LADDER", "3")],
    );
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
        ("FLASHTEX_S1_LADDER_FILLS_BELOW", "0"),
    ];
    let scratch = start_host("s1ones");
    let host = start_host_env("s1oneb", &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    eprintln!("kept pages: {}", o.done);
    let n = o.done.int_field("s1_kept_pages").expect("kept pages shown");
    assert_eq!(o.done.int_field("passes"), Some(1), "{}", o.done);
    assert_eq!(
        o.done.int_field("typeset_pages"),
        o.done.int_field("pages").map(|p| p - n),
        "{}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "one");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane reopen-fix: a document closed (its host killed) while its first
/// compile ran, in the first pass or a later one, or while an edit's did,
/// reopens at the first page as a scratch compile has it, whatever files the
/// stopped run left.
#[test]
fn a_reopen_after_closing_in_a_compile_equals_a_scratch_compile() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let scratch = start_host("clss");
    // (the pages received before the close)
    for (name, edited, pages) in [("first", false, 8), ("later", false, 30), ("edit", true, 1)] {
        let base = common::fresh_dir(&format!("flashtex-host-closed-{name}"));
        let _ = std::fs::remove_dir_all(&base);
        let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let (main, side) = s1_doc();
        std::fs::write(proj.join("main.tex"), &main).unwrap();
        std::fs::write(proj.join("side.tex"), &side).unwrap();
        let env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
        let host = start_host_env("clsa", &env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        if edited {
            for id in 1..=6 {
                let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
                if o.done.str_field("mode") == Some("unchanged") {
                    break;
                }
            }
            let deadline = Instant::now() + Duration::from_secs(600);
            while !stored(&cache, "s0") && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(stored(&cache, "s0"), "no S0 was stored");
            let mark = "\\section{Part 8}";
            r = req(9, &proj, &out, "main.tex");
            r.edits = vec![Edit {
                path: "main.tex".into(),
                offset: (main.find(mark).unwrap() + mark.len() + 2) as u64,
                delete: 0,
                insert: "Enough new words to move the pages after them along. ".repeat(80),
            }];
        }
        c.compile(&r).unwrap();
        let done = edit_fuzz::receive_until(&mut c, &mut view, None, Some(pages));
        assert!(done.is_none(), "{name}: the compile was done");
        drop(host);
        let text = std::fs::read_to_string(proj.join("main.tex")).unwrap();
        assert_eq!(text.contains("Enough new words"), edited, "{name}");
        let host = start_host_env("clsb", &env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
        eprintln!("closed, {name}: {}", o.done);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        let (p2, o2) = snapshot(&base, &proj, &out, "c");
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", name);
        let (pdf, log) = (
            std::fs::read(out.join("main.pdf")).unwrap(),
            std::fs::read(out.join("main.log")).unwrap(),
        );
        let _ = c.bye();
        drop(host);
        let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
        assert!(
            pdf == pdf0,
            "{name}: the PDF differs from a scratch compile's"
        );
        assert!(
            log == log0,
            "{name}: the log differs from a scratch compile's"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}

// ---------------------------------------------------------------------------
// S₁: a persisted body checkpoint at the last viewed page (lane COLD-OPEN,
// `host::s1`)

/// The viewport of the S₁ tests (0-based): S₁ is taken a page or two before.
const S1_VIEW: u32 = 12;

/// An idle save that takes long enough to be interrupted (milliseconds per
/// 100 looks for a waiting key). A save looks very often (#3312): at 100, one
/// of these tests took 18 minutes on GitHub.
const SAVE_SLOW: (&str, &str) = ("FLASHTEX_SAVE_SLOW", "6");

/// A document for the S₁ tests: a table of contents, a forward reference,
/// and a file read (and closed) on the first page.
fn s1_doc() -> (String, String) {
    let main = article(18)
        .replacen(
            "\\begin{document}\n",
            "\\begin{document}\n\\tableofcontents\nSee page~\\pageref{last}.\n\\input{side}\n",
            1,
        )
        .replacen(
            "\\end{document}\n",
            "\\section{Last}\\label{last}\nThe end.\n\\end{document}\n",
            1,
        );
    let side = "\\section{Side}\nA side file, read and closed on the first page; see \
                Section~\\ref{last}.\n\n"
        .to_string();
    (main, side)
}

/// The cache holds a whole stored file with extension `ext` (not a
/// writer's `.tmp`).
fn stored(cache: &Path, ext: &str) -> bool {
    std::fs::read_dir(cache).is_ok_and(|d| {
        d.flatten()
            .any(|e| e.path().extension().is_some_and(|x| x == ext))
    })
}

/// Compile until a compile finds nothing changed, at the viewport; the
/// first compile's outcome.
fn s1_compile_until_unchanged(
    c: &mut Client,
    view: &mut View,
    proj: &Path,
    out: &Path,
    id: &mut i64,
) -> Outcome {
    let mut first = None;
    for _ in 0..6 {
        *id += 1;
        let mut r = req(*id, proj, out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(c, view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        let unchanged = o.done.str_field("mode") == Some("unchanged");
        if first.is_none() {
            first = Some(o);
        }
        if unchanged {
            break;
        }
    }
    first.unwrap()
}

/// Store S₀ and S₁: a host with the cache opens the document at the
/// viewport, compiles until nothing changes, and is left idle until both
/// are written. No ladder (`auto` stores one for a document of 5 pages or
/// more, lane REOPEN-3): the tests of S₁ itself.
fn s1_store(proj: &Path, out: &Path, cache: &Path, name: &str) {
    s1_store_env(proj, out, cache, name, &[("FLASHTEX_S1_LADDER", "off")]);
}

/// [`s1_store`] with more of the host's environment.
fn s1_store_env(proj: &Path, out: &Path, cache: &Path, name: &str, env: &[(&str, &str)]) {
    if let Err(why) = s1_try_store(proj, out, cache, name, env) {
        panic!("no S1 was stored: {why}");
    }
}

/// [`s1_store_env`], or why the host stored no S₁ (`no_s1`, DONE's
/// `s1_save`).
fn s1_try_store(
    proj: &Path,
    out: &Path,
    cache: &Path,
    name: &str,
    env: &[(&str, &str)],
) -> Result<(), String> {
    let mut cache_env = vec![("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    cache_env.extend_from_slice(env);
    let (tx, notes) = std::sync::mpsc::channel();
    let host = start_host_lines(name, &cache_env, Some(tx));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    s1_compile_until_unchanged(&mut c, &mut view, proj, out, &mut id);
    // S₀ after the first (cold) compile, S₁ once the host is idle (2 s): the
    // host says when S₁ is written (`saved_s1`) or why it is not (`no_s1`),
    // so the wait is on that, not on a time (a loaded runner took over the
    // 120 s once allowed here)
    let deadline = Instant::now() + Duration::from_secs(900);
    let mut said = None;
    while said.is_none() && Instant::now() < deadline {
        match notes.recv_timeout(Duration::from_millis(200)) {
            Ok(l) if l.contains("\"saved_s1\"") => said = Some(Ok(l)),
            Ok(l) if l.contains("\"no_s1\"") => said = Some(Err(l)),
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Some(Err(l)) = said {
        let _ = c.bye();
        return Err(l);
    }
    while !stored(cache, "s0") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    if !stored(cache, "s1") {
        // (why: the next DONE says how the last save went, `s1_save`)
        id += 1;
        let mut r = req(id, proj, out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(&mut c, &mut view, &r);
        let _ = c.bye();
        return Err(o
            .done
            .get("s1_save")
            .map(|s| s.to_string())
            .unwrap_or_else(|| "no save was tried".into()));
    }
    let _ = c.bye();
    Ok(())
}

/// The PDF and log a from-scratch compile gives in the same directories
/// (so that the PDF's /ID, made from its name, is the same): a host without
/// a cache, the output directory emptied first.
fn s1_scratch_pdf_log(proj: &Path, out: &Path) -> (Vec<u8>, Vec<u8>) {
    let _ = std::fs::remove_dir_all(out);
    std::fs::create_dir_all(out).unwrap();
    let host = start_host("s1p");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    for id in 1..=6 {
        let o = compile(&mut c, &mut view, &req(id, proj, out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let _ = c.bye();
    (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    )
}

/// Compile with `external_tools` and read until the host says the tools are
/// settled: the last DONE. A compile's own DONE comes before bibtex has run
/// (the host runs it on another thread and compiles again after it), and so
/// may the DONEs of compiles sent while it runs, `unchanged` ones too: what
/// is on disk then has no bibliography.
fn compile_settled(c: &mut Client, view: &mut View, req: &CompileRequest) -> Json {
    let mut done = compile(c, view, req).done;
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Tool(t)
                if t.int_field("id") == Some(req.id) && t.str_field("event") == Some("settled") =>
            {
                return done;
            }
            e @ Event::Started(_) => done = edit_fuzz::receive(c, view, Some(e)).done,
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
}

/// Where two PDFs part: their lengths, the first byte that differs and the
/// object it is in. Both are written beside `out` first.
fn assert_same_pdf(out: &Path, a: &[u8], b: &[u8], what: &str) {
    if a == b {
        return;
    }
    let base = out.parent().unwrap();
    std::fs::write(base.join("differs-a.pdf"), a).unwrap();
    std::fs::write(base.join("differs-b.pdf"), b).unwrap();
    let at = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let obj = |d: &[u8]| {
        let head = String::from_utf8_lossy(&d[..at.min(d.len())]).into_owned();
        head.rfind(" 0 obj").map(|e| {
            let s = head[..e].rfind('\n').map_or(0, |n| n + 1);
            head[s..e].to_string()
        })
    };
    panic!(
        "{what}: the PDFs ({} and {} bytes, kept in {}) differ from byte {at}, in objects {:?} and {:?}",
        a.len(),
        b.len(),
        base.display(),
        obj(a),
        obj(b)
    );
}

/// A TeX Live `bin` directory whose bibtex waits `secs` before it runs, in a
/// tree of links to the real one: the environment that makes a host use it.
#[cfg(unix)]
fn slow_bibtex(base: &Path, secs: u32) -> Vec<(&'static str, String)> {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let real = find_texlive_bin().unwrap().canonicalize().unwrap();
    let root = real.parent().unwrap().parent().unwrap();
    let tree = base.join("texlive");
    let bin = tree.join("bin").join(real.file_name().unwrap());
    std::fs::create_dir_all(&bin).unwrap();
    for e in std::fs::read_dir(root).unwrap().flatten() {
        if e.file_name() != "bin" {
            symlink(e.path(), tree.join(e.file_name())).unwrap();
        }
    }
    for e in std::fs::read_dir(&real).unwrap().flatten() {
        if e.file_name() != "bibtex" {
            symlink(e.path(), bin.join(e.file_name())).unwrap();
        }
    }
    let sh = format!(
        "#!/bin/sh\nsleep {secs}\nexec '{}' \"$@\"\n",
        real.join("bibtex").display()
    );
    std::fs::write(bin.join("bibtex"), sh).unwrap();
    std::fs::set_permissions(bin.join("bibtex"), std::fs::Permissions::from_mode(0o755)).unwrap();
    vec![
        ("FLASHTEX_TEXLIVE_BIN", bin.to_str().unwrap().to_string()),
        ("FLASHTEX_BIBTEX", "external".to_string()),
    ]
}

/// `compare_with_scratch`, for the pages from `from` on only (a reopen
/// from S₁ with the fill off has not typeset the ones before).
#[allow(clippy::too_many_arguments)]
fn s1_compare_from(
    sock: &Path,
    view: &View,
    proj: &Path,
    out: &Path,
    p2: &Path,
    o2: &Path,
    from: u32,
    what: &str,
) {
    let mut s = Client::connect(sock).unwrap();
    let mut sv = View::default();
    let mut rs = CompileRequest::new(1, p2.to_str().unwrap(), "main.tex");
    rs.output_dir = Some(o2.to_str().unwrap().into());
    let so = compile(&mut s, &mut sv, &rs);
    assert_eq!(
        so.done.str_field("mode"),
        Some("cold"),
        "{what}: {}",
        so.done
    );
    assert_eq!(sv.count, view.count, "{what}: page count");
    for i in from..view.count as u32 {
        let a = resolve(view, i, proj, out);
        let b = resolve(&sv, i, p2, o2);
        if a != b {
            panic!(
                "{what}: page {i} differs from the scratch compile: {}",
                describe_difference(&a, &b)
            );
        }
    }
    let _ = s.bye();
}

/// The magic of a stored S₀ or S₁ file (after the header's length: its own
/// length, then its bytes, `Vec<u8>`'s encoding), and where its bytes start.
fn stored_magic(d: &[u8]) -> (usize, Vec<u8>) {
    let n = u64::from_le_bytes(d[8..16].try_into().unwrap()) as usize;
    (16, d[16..16 + n].to_vec())
}

/// The seal at the end of a stored file changed here (`persist::Sealed`).
fn seal_again(d: &mut [u8]) {
    let end = d.len() - flashtex_engine::persist::SEAL;
    let [a, b] = flashtex_engine::persist::hash128(&d[..end]);
    d[end..end + 8].copy_from_slice(&a.to_le_bytes());
    d[end + 8..].copy_from_slice(&b.to_le_bytes());
}

/// The magic of the version before `m` (`flashtex S0 v14` → `v13`), as
/// long as `m` (`v10` → `v09`), so that the rest of the file's layout holds.
fn earlier_magic(m: &[u8]) -> Vec<u8> {
    let s = std::str::from_utf8(m).unwrap();
    let at = s.rfind(" v").unwrap() + 2;
    let v: u32 = s[at..].parse().unwrap();
    let e = format!("{}{:02$}", &s[..at], v - 1, s.len() - at);
    assert_eq!(
        e.len(),
        s.len(),
        "{s}: the earlier magic {e} is not as long"
    );
    e.into_bytes()
}

/// A stored S₀ of the engine version before this one (its magic,
/// `host::MAGIC`, the earlier version's: S₀ v14 added the warning count to
/// the record, `ExtRecord::warnings`, which an earlier file does not hold)
/// is refused; the compile equals a scratch compile, and the host stores
/// S₀ again in the current version.
#[test]
fn a_persisted_s0_of_the_earlier_version_is_refused_and_stored_again() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s0-version");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        proj.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\nA page.\\newpage\nAnother.\n\\end{document}\n",
    )
    .unwrap();
    let cache_env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    let s0_file = || {
        std::fs::read_dir(&cache).ok().and_then(|d| {
            d.flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|x| x == "s0"))
        })
    };
    // the stored S₀'s magic once it is `want` (or what it is after 120 s)
    let wait_magic = |want: &[u8]| {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let m = s0_file()
                .and_then(|p| std::fs::read(p).ok())
                .filter(|d| d.len() > 16)
                .map(|d| stored_magic(&d).1);
            if m.as_deref() == Some(want) || Instant::now() > deadline {
                return m;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    {
        let host = start_host_env("va", &cache_env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        for id in 1..=4 {
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        // (the writer thread writes S0 after DONE; a host that ends does
        // not wait for it)
        let deadline = Instant::now() + Duration::from_secs(120);
        while !stored(&cache, "s0") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = c.bye();
    }
    let p = s0_file().expect("no S0 was stored");
    let mut d = std::fs::read(&p).unwrap();
    let (at, m) = stored_magic(&d);
    assert!(
        m.starts_with(b"flashtex S0 v"),
        "{:?}",
        String::from_utf8_lossy(&m)
    );
    let old = earlier_magic(&m);
    d[at..at + old.len()].copy_from_slice(&old);
    std::fs::write(&p, &d).unwrap();
    drop(d);
    let host = start_host_env("vb", &cache_env);
    let scratch = start_host("vs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_ne!(
        o.done.str_field("mode"),
        Some("open"),
        "the earlier version's S0 was opened: {}",
        o.done
    );
    assert!(
        o.done
            .str_field("s0_error")
            .is_some_and(|e| e.contains("not an S0 file")),
        "refused for another reason: {}",
        o.done
    );
    for id in 2..=4 {
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    assert_eq!(
        wait_magic(&m).as_deref(),
        Some(&m[..]),
        "S0 was not stored again in the current version"
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "x");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "after the earlier version's S0",
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// What a case does to the stored state before the reopen.
#[derive(Clone, Copy, Debug)]
enum S1Change {
    Nothing,
    /// A file read and closed before S₁.
    Side,
    /// The main file before S₁'s position in it, and after.
    MainEarly,
    MainLate,
    /// The `.aux` and the `.toc` the run read before S₁.
    Aux,
    Toc,
    /// The PDF on disk: a byte of its first page changed, or cut there.
    PdfByte,
    PdfShort,
    /// S₁ saved by another engine build (its key's build).
    Build,
    /// The stored S₁ file cut short, or its magic changed (lane TEST-GAPS:
    /// `host::s1::File::read`'s refusals).
    S1Short,
    S1Magic,
    /// The stored S₁ file written by the engine version before this one
    /// (its magic, `host::s1::MAGIC`, the earlier version's: S₁ v5 added
    /// the warning count to the records, `ExtRecord::warnings`).
    S1Older,
}

/// Lane COLD-OPEN: a reopen from a persisted S₁ (`host::s1`). A host with
/// an S₀ cache opens the document at a viewport, compiles it until nothing
/// changes and, idle, stores S₀ and S₁ (the page checkpoint before the
/// viewport). Then, with no host running, each case changes something (or
/// nothing) and a new host reopens the document at the viewport: from S₁
/// where S₁ is still what a full run reaches (nothing changed, or the main
/// file after S₁'s position), else from S₀ (`s1_error` says why). Every page
/// the client holds equals a from-scratch compile's, and so do the PDF and
/// the log, byte for byte; an unchanged reopen ships the viewport page
/// first, and its fill of the pages before S₁ converges with S₁'s run.
#[test]
fn a_reopen_from_a_stored_s1_equals_a_scratch_compile() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store(&proj, &out, &cache, "s1a");
    let cache_env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    // the stored state, put back before each case (the same directories:
    // the cache's names and the PDF's /ID depend on them)
    let bak = base.join("bak");
    for d in ["proj", "out", "s0"] {
        copy_dir(&base.join(d), &bak.join(d));
    }
    let scratch = start_host("s1s");
    let early = main.find("Start}\n\n").unwrap() + "Start}\n\n".len();
    let late = main.find("\\section{Last}").unwrap();
    let cases: [(S1Change, bool, Option<&str>); 12] = [
        (S1Change::Nothing, true, None),
        (S1Change::MainLate, true, None),
        (S1Change::Side, false, Some("side.tex changed")),
        (S1Change::MainEarly, false, Some("main.tex changed")),
        (S1Change::Aux, false, Some("main.aux changed")),
        (S1Change::Toc, false, Some("main.toc changed")),
        (
            S1Change::PdfByte,
            false,
            Some("is not the one S1 was taken with"),
        ),
        (
            S1Change::PdfShort,
            false,
            Some("is not the one S1 was taken with"),
        ),
        (S1Change::Build, false, Some("another engine build")),
        (S1Change::S1Short, false, Some("S1 file damaged")),
        (S1Change::S1Magic, false, Some("not an S1 file")),
        (S1Change::S1Older, false, Some("not an S1 file")),
    ];
    for (k, (change, from_s1, why)) in cases.into_iter().enumerate() {
        let what = format!("{change:?}");
        for d in ["proj", "out", "s0"] {
            let _ = std::fs::remove_dir_all(base.join(d));
            copy_dir(&bak.join(d), &base.join(d));
        }
        let s1_file = std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "s1"))
            .unwrap();
        let s1_magic = stored_magic(&std::fs::read(&s1_file).unwrap()).1;
        let edit = |at: usize, text: &str| {
            let mut m = main.clone();
            m.insert_str(at, text);
            std::fs::write(proj.join("main.tex"), m).unwrap();
        };
        let append = |p: &Path, text: &str| {
            let mut d = std::fs::read(p).unwrap();
            d.extend_from_slice(text.as_bytes());
            std::fs::write(p, d).unwrap();
        };
        match change {
            S1Change::Nothing => {}
            S1Change::Side => std::fs::write(
                proj.join("side.tex"),
                side.replace("A side file", "A side file, edited"),
            )
            .unwrap(),
            S1Change::MainEarly => edit(early, "An early sentence, typed with no host. "),
            S1Change::MainLate => edit(late, "A late paragraph, typed with no host.\n\n"),
            // (the same length: S₀'s check of the `.aux`'s size at the
            // document's start holds, S₁'s of its content does not)
            S1Change::Aux => {
                let p = out.join("main.aux");
                let mut d = std::fs::read(&p).unwrap();
                let tag = b"\\newlabel{last}{{";
                let i = d.windows(tag.len()).position(|w| w == tag).unwrap() + tag.len();
                d[i] = if d[i] == b'9' { b'1' } else { b'9' };
                std::fs::write(&p, d).unwrap();
            }
            S1Change::Toc => append(
                &out.join("main.toc"),
                "\\contentsline {section}{\\numberline {99}Fake}{1}%\n",
            ),
            S1Change::PdfByte => {
                let p = out.join("main.pdf");
                let mut d = std::fs::read(&p).unwrap();
                let i = 1500;
                d[i] = if d[i] == b' ' { b'\n' } else { b' ' };
                std::fs::write(&p, d).unwrap();
            }
            S1Change::PdfShort => {
                let p = out.join("main.pdf");
                let d = std::fs::read(&p).unwrap();
                std::fs::write(&p, &d[..2000]).unwrap();
            }
            S1Change::Build => {
                // the key's build, after the header length, the magic, the
                // font map's hash and the S₀ tag (`host::s1::Head`)
                let mut d = std::fs::read(&s1_file).unwrap();
                let at = 8 + 8 + s1_magic.len() + 16 + 16;
                d[at] ^= 1;
                // (another build's file, not a damaged one)
                seal_again(&mut d);
                std::fs::write(&s1_file, d).unwrap();
            }
            S1Change::S1Short => {
                // (the header whole, the chunks after it not)
                let d = std::fs::read(&s1_file).unwrap();
                let hlen = u64::from_le_bytes(d[..8].try_into().unwrap()) as usize;
                std::fs::write(&s1_file, &d[..8 + hlen]).unwrap();
            }
            S1Change::S1Magic => {
                // (a letter of the magic, after the header length and the
                // magic's own length)
                let mut d = std::fs::read(&s1_file).unwrap();
                d[8 + 8] ^= 0x20;
                std::fs::write(&s1_file, d).unwrap();
            }
            S1Change::S1Older => {
                let mut d = std::fs::read(&s1_file).unwrap();
                let (at, m) = stored_magic(&d);
                assert!(m.starts_with(b"flashtex S1 v"), "{what}: {m:?}");
                let old = earlier_magic(&m);
                d[at..at + old.len()].copy_from_slice(&old);
                std::fs::write(&s1_file, d).unwrap();
            }
        }
        let host = start_host_env(&format!("s1b{k}"), &cache_env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut id = 0;
        let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
        let s1_pages = o.done.int_field("s1_pages");
        assert_eq!(o.done.str_field("mode"), Some("open"), "{what}: {}", o.done);
        if from_s1 {
            let n = s1_pages.unwrap_or_else(|| panic!("{what}: S1 not used: {}", o.done));
            assert!(
                (4..=S1_VIEW as i64).contains(&n),
                "{what}: S1 at {n}: {}",
                o.done
            );
            // S₁'s pages first, up to the viewport page, the rest after
            let at = o.order.iter().position(|&p| p == S1_VIEW);
            assert!(
                o.order.first() == Some(&(n as u32)) && at == Some((S1_VIEW as i64 - n) as usize),
                "{what}: order {:?}",
                o.order
            );
            if matches!(change, S1Change::Nothing) {
                assert!(
                    o.done.int_field("s1_fill_converged").is_some(),
                    "{what}: the fill did not converge: {}",
                    o.done
                );
            }
        } else {
            assert_eq!(s1_pages, None, "{what}: S1 used: {}", o.done);
            let e = o.done.str_field("s1_error").unwrap_or_default();
            assert!(
                why.is_some_and(|w| e.contains(w)),
                "{what}: refused for another reason: {e:?}"
            );
        }
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("s1x{k}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", &what);
        if matches!(change, S1Change::S1Older) {
            // the host, idle, stores S₁ again in the current version
            let deadline = Instant::now() + Duration::from_secs(120);
            let current = || {
                std::fs::read(&s1_file)
                    .ok()
                    .filter(|d| d.len() > 16)
                    .is_some_and(|d| stored_magic(&d).1 == s1_magic)
            };
            while !current() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(
                current(),
                "{what}: S1 was not stored again in the current version"
            );
        }
        let (pdf, log) = (
            std::fs::read(out.join("main.pdf")).unwrap(),
            std::fs::read(out.join("main.log")).unwrap(),
        );
        let _ = c.bye();
        drop(host);
        let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
        assert!(
            pdf == pdf0,
            "{what}: the PDF differs from a scratch compile's"
        );
        assert!(
            log == log0,
            "{what}: the log differs from a scratch compile's"
        );
        let _ = std::fs::remove_dir_all(&p2);
        let _ = std::fs::remove_dir_all(&o2);
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane fuzz-4: a form the run wrote on a page before S₁ and a page after
/// it draws again. A reopen from S₁ never builds that form, so it did not
/// know what the form reads of the state it is drawn in, took it to read
/// everything, and gave the page an unsupported item where the line width
/// differs from a new page's (beamer-multi's page 12 in the edit fuzz). S₁
/// now keeps the forms written before it, as S₀ keeps its preamble's.
#[test]
fn a_reopen_from_s1_knows_the_forms_written_before_it() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1form");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    // a form that fills only, written after the first page, drawn again on
    // the last in a wider line
    let main = main
        .replacen(
            "\\begin{document}\n",
            "\\begin{document}\n\\setbox0\\hbox{\\pdfliteral{0 0 10 10 re f}}\\wd0=10bp \\ht0=10bp \
             \\pdfxform0 \\edef\\fm{\\the\\pdflastxform}\\noindent\\pdfrefxform\\fm\\par\n",
            1,
        )
        .replacen(
            "The end.\n",
            "The end. \\pdfliteral{3 w}\\pdfrefxform\\fm\\pdfliteral{1 w}\n",
            1,
        );
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store(&proj, &out, &cache, "s1fa");
    let scratch = start_host("s1fs");
    let host = start_host_env("s1fb", &[("FLASHTEX_S0_CACHE", cache.to_str().unwrap())]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    assert_eq!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    assert!(
        o.done.int_field("s1_pages").is_some(),
        "S1 not used: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "s1fx");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "reopen",
    );
    let _ = c.bye();
    drop(host);
    // An edit after S₁, and a host that opens S₁ stores S₁ again: it has
    // not built the form either, and its S₁ holds it as the open kept it,
    // for the next reopen
    let main = main.replacen("The end. ", "The end, again. ", 1);
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    s1_store(&proj, &out, &cache, "s1fc");
    let host = start_host_env("s1fd", &[("FLASHTEX_S0_CACHE", cache.to_str().unwrap())]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    assert_eq!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    assert!(
        o.done.int_field("s1_pages").is_some(),
        "S1 not used again: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "s1fy");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "second reopen",
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane speed-3: a reopen, nothing changed since the host stored S₀, makes
/// none of S₀'s lookups again. S₀'s file keeps the signatures its run took
/// while it wrote the output directory the lookups depend on, so every
/// reopen made them all again (beamer: 26 ms of a 151 ms first page); the
/// host, idle, checks S₀'s key again until its signatures are settled and
/// stores them beside S₀ (`host::settled`), and the reopen's check of S₀'s
/// key passes by signature. A preamble changed since is still seen.
#[test]
fn a_reopen_makes_none_of_s0s_lookups_again() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s0l");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store(&proj, &out, &cache, "s0l");
    // (the signatures, stored once a check finds them settled)
    let deadline = Instant::now() + Duration::from_secs(120);
    while !stored(&cache, "sigs") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(stored(&cache, "sigs"), "no signatures were stored");
    let trace = base.join("trace");
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_FILE_TRACE", trace.to_str().unwrap()),
    ];
    let reopen = |name: &str| {
        let host = start_host_env(name, &env);
        // (the host's warm-up made its own lookups: only the reopen's count)
        let _ = std::fs::remove_file(&trace);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(&mut c, &mut view, &r);
        let _ = c.bye();
        drop(host);
        o
    };
    let o = reopen("s0lb");
    assert_eq!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    assert!(o.done.int_field("s1_pages").is_some(), "{}", o.done);
    // (the check of S₀'s key: between its two marks)
    let t = std::fs::read_to_string(&trace).unwrap_or_default();
    let key: Vec<&str> = t
        .lines()
        .skip_while(|l| *l != "S0 key: check")
        .take_while(|l| *l != "S0 key: checked")
        .collect();
    assert!(!key.is_empty(), "no check of S0's key in the trace:\n{t}");
    let made: Vec<&&str> = key
        .iter()
        .filter(|l| l.starts_with("lookups checked:") && !l.ends_with(" 0 made again"))
        .collect();
    assert!(
        made.is_empty(),
        "S0's lookups made again at the reopen: {made:?}\n{t}"
    );
    // the preamble, which S₀ read, changed with no host running (a line
    // end made a space: the same length, the same output): the reopen
    // checks it by content and does not open S₀
    let pre = main.find("\\begin{document}").unwrap();
    let k = main[..pre].find("}\n\\").unwrap() + 1;
    let mut b = main.clone().into_bytes();
    b[k] = b' ';
    std::fs::write(proj.join("main.tex"), &b).unwrap();
    let o = reopen("s0lc");
    assert_ne!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    let _ = side;
    let _ = std::fs::remove_dir_all(&base);
}

/// daniel-parent's review of #2031: S₁ held only the chunks this process
/// wrote that differ from the S₀ file it extends, so a chunk this process
/// never touched (all zero here) that another save of S₀ under the same key
/// holds nonzero was left out, and a reopen kept that save's bytes. The
/// other save is made from the first: the same header (its key, and what
/// it says of its content), with every absent chunk of its pages in the
/// string pool filled. Those bytes are past the pool's last string, where
/// a run writes before it reads, so the other save is still a state a run
/// can go on from: a reopen fills the pages before S₁ by a run from S₀
/// (`s1_fill`), and with every absent chunk filled (the hash table's
/// included) that run, and an open of the other save alone, panicked.
/// A host opens the first save, and
/// the other replaces the file before its S₁ is written: that S₁ must hold
/// every chunk filled (as this process has it, zero), and a reopen loads
/// the other save with it and equals a scratch compile.
#[test]
fn a_stored_s1_holds_the_chunks_another_save_of_its_s0_has_that_this_run_never_wrote() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1-untouched");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let pin = ("FLASHTEX_PIN_CLOCK", "1600000000.0");
    s1_store_env(&proj, &out, &cache, "u1", &[pin]);
    let of = |ext: &str| {
        std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == ext))
    };
    // (the host below writes an S₁ of its own)
    std::fs::remove_file(of("s1").unwrap()).unwrap();
    let s0 = of("s0").unwrap();
    // (the string pool's bytes: the arena's layout is the same in every
    // process of this build)
    let pool = {
        let g = flashtex_engine::generated::globals::Globals::new();
        let r = g
            .arena
            .regions
            .iter()
            .find(|r| r.name == "str_pool")
            .unwrap();
        r.off..r.off + r.bytes
    };
    let (other, filled) = with_absent_chunks_filled(&std::fs::read(&s0).unwrap(), |c| {
        let c = c as usize * 1024;
        c >= pool.start && c + 1024 <= pool.end
    });
    let cache_env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap()), pin];
    let (tx, notes) = std::sync::mpsc::channel();
    let a = start_host_lines("u2", &cache_env, Some(tx));
    let mut c = Client::connect(&a.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    assert_eq!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    // the other save over the file the host opened (a new file: its
    // mapping stays the first save's), then the host idle until its S₁
    let tmp = cache.join("other.part");
    std::fs::write(&tmp, &other).unwrap();
    std::fs::rename(&tmp, &s0).unwrap();
    let deadline = Instant::now() + Duration::from_secs(900);
    let mut said = None;
    while said.is_none() && Instant::now() < deadline {
        match notes.recv_timeout(Duration::from_millis(200)) {
            Ok(l) if l.contains("\"saved_s1\"") || l.contains("\"no_s1\"") => said = Some(l),
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    assert!(
        said.as_deref().is_some_and(|l| l.contains("\"saved_s1\"")),
        "no S1 was stored: {said:?}"
    );
    let _ = c.bye();
    drop(a);
    let held = stored_chunks_dense(&std::fs::read(of("s1").unwrap()).unwrap());
    let left_out: Vec<u32> = filled
        .iter()
        .filter(|c| held.binary_search(c).is_err())
        .copied()
        .collect();
    assert!(
        left_out.is_empty(),
        "S1 left out {} of the {} chunks the other save holds and this run never wrote",
        left_out.len(),
        filled.len()
    );
    let host = start_host_env("u3", &cache_env);
    let scratch = start_host("u4");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    assert_eq!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    assert!(
        o.done.int_field("s1_pages").is_some(),
        "S1 not used: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "x");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "S1 over another save of S0 with chunks this run never wrote",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// The 16 KB pages of a stored S₀ or S₁ file, and the 1 KB chunks it holds
/// (`host::S0Image`'s layout: the header's length, the header, whose last
/// fields are the chunks, the pages and the hash of the chunks'
/// content, `host::data_hash`, then the pages from the next 16 KB): the
/// chunks, the pages, and where the chunks' list starts and the pages'
/// list starts in the header.
fn stored_layout(f: &[u8]) -> (Vec<u32>, Vec<u32>, usize, usize) {
    const PAGE: usize = 16384;
    const CHUNK: usize = 1024;
    let u64_at = |b: &[u8], i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    let u32s = |b: &[u8], i: usize, n: usize| -> Vec<u32> {
        (0..n)
            .map(|k| u32::from_le_bytes(b[i + 4 * k..i + 4 * k + 4].try_into().unwrap()))
            .collect()
    };
    let hlen = u64_at(f, 0) as usize;
    let head = &f[8..8 + hlen];
    let np = (f.len() - (8 + hlen).next_multiple_of(PAGE)) / PAGE;
    // (after the pages: the content hash, two u64)
    let pages_at = hlen - 16 - 8 - 4 * np;
    assert_eq!(
        u64_at(head, pages_at),
        np as u64,
        "not a stored S0/S1 layout"
    );
    // (the chunks' count: a pair of later chunk numbers, read as one
    // length, is at least 2^32)
    let n = (0..=np * (PAGE / CHUNK))
        .find(|&n| pages_at >= 8 + 4 * n && u64_at(head, pages_at - 8 - 4 * n) == n as u64)
        .expect("the stored chunks");
    let chunks_at = pages_at - 8 - 4 * n;
    (
        u32s(head, chunks_at + 8, n),
        u32s(head, pages_at + 8, np),
        chunks_at,
        pages_at,
    )
}

/// The 1 KB chunks a stored S₁ holds (`host::S0Image`'s dense layout: the
/// header's length, the header, whose last fields are the chunks, an empty
/// list of pages and the hash of the chunks' content, then the chunks back
/// to back from the next 16 KB).
fn stored_chunks_dense(f: &[u8]) -> Vec<u32> {
    const PAGE: usize = 16384;
    const CHUNK: usize = 1024;
    let u64_at = |b: &[u8], i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    let hlen = u64_at(f, 0) as usize;
    let head = &f[8..8 + hlen];
    let n = (f.len() - (8 + hlen).next_multiple_of(PAGE)) / CHUNK;
    let pages_at = hlen - 16 - 8;
    assert_eq!(u64_at(head, pages_at), 0, "not a dense S1 layout");
    let chunks_at = pages_at - 8 - 4 * n;
    assert_eq!(u64_at(head, chunks_at), n as u64, "not a dense S1 layout");
    (0..n)
        .map(|k| {
            let i = chunks_at + 8 + 4 * k;
            u32::from_le_bytes(head[i..i + 4].try_into().unwrap())
        })
        .collect()
}

/// A stored S₀ file with every chunk of its pages that it leaves out (all
/// zero) and `fill` takes put in, filled with bytes; and those chunks. The
/// rest of its header is the file's, the content hash included.
fn with_absent_chunks_filled(f: &[u8], fill: impl Fn(u32) -> bool) -> (Vec<u8>, Vec<u32>) {
    const PAGE: usize = 16384;
    const CHUNK: usize = 1024;
    let per = (PAGE / CHUNK) as u32;
    let (present, pages, chunks_at, pages_at) = stored_layout(f);
    let hlen = u64::from_le_bytes(f[..8].try_into().unwrap()) as usize;
    let head = &f[8..8 + hlen];
    let more: Vec<u32> = pages
        .iter()
        .flat_map(|&pg| pg * per..(pg + 1) * per)
        .filter(|c| present.binary_search(c).is_err() && fill(*c))
        .collect();
    assert!(
        !more.is_empty(),
        "no chunk of S0's pages to fill is left out"
    );
    let mut all: Vec<u32> = present.iter().chain(&more).copied().collect();
    all.sort_unstable();
    let mut h = head[..chunks_at].to_vec();
    h.extend_from_slice(&(all.len() as u64).to_le_bytes());
    for c in &all {
        h.extend_from_slice(&c.to_le_bytes());
    }
    h.extend_from_slice(&head[pages_at..]);
    let mut data = f[(8 + hlen).next_multiple_of(PAGE)..].to_vec();
    for &c in &more {
        let k = pages.binary_search(&(c / per)).unwrap();
        let at = k * PAGE + (c % per) as usize * CHUNK;
        for (i, b) in data[at..at + CHUNK].iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(37) | 1;
        }
    }
    let mut o = (h.len() as u64).to_le_bytes().to_vec();
    o.extend_from_slice(&h);
    o.resize((8 + h.len()).next_multiple_of(PAGE), 0);
    o.extend_from_slice(&data);
    seal_again(&mut o);
    (o, more)
}

/// Lane mem-1: an S₁ save reads none of the word space this process never
/// wrote. It compared every such chunk with the S₀ file by reading it, and
/// on macOS a read of a page never written maps a fresh zeroed page into
/// the process: the first idle save of a 51-page paper took the host from
/// 233 to 684 MB. `obj_tab`, about 177 MB reserved and a few pages used
/// here, is the measure: after the save, a compile's `mem` (FLASHTEX_MEMSTAT)
/// lists only the regions with 1 MB or more resident.
#[test]
fn an_s1_save_reads_none_of_the_space_never_written() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1-noread");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let cache_env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_MEMSTAT", "1"),
    ];
    let (tx, notes) = std::sync::mpsc::channel();
    let host = start_host_lines("nr", &cache_env, Some(tx));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    let deadline = Instant::now() + Duration::from_secs(900);
    let mut said = None;
    while said.is_none() && Instant::now() < deadline {
        match notes.recv_timeout(Duration::from_millis(200)) {
            Ok(l) if l.contains("\"saved_s1\"") || l.contains("\"no_s1\"") => said = Some(l),
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    assert!(
        said.as_deref().is_some_and(|l| l.contains("\"saved_s1\"")),
        "no S1 was stored: {said:?}"
    );
    id += 1;
    let mut r = req(id, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    let _ = c.bye();
    let mem = o.done.get("mem").expect("DONE has no mem");
    let obj_tab = mem.int_field("res_obj_tab").unwrap_or(0);
    assert!(
        obj_tab < 16 << 20,
        "after the S1 save {} MB of obj_tab are resident: {mem}",
        obj_tab >> 20
    );
}

/// Lane COLD-OPEN: BOX-MEMO records only in an edit's window, in a session
/// reopened from S₁ too. Its open from S₀ left the window unset, which
/// records every registered call, and its fill ran as an edit's first pass,
/// whose window stays open until a changed page (none, in a fill). The
/// replays of those recordings made the fill's state another than S₁'s
/// writer's (cells allocated where it had them free), so on *Infinite
/// Descent ×2* the fill of an S₁ stored by a cold session never converged
/// and ran to the end, and its recording made it half as slow again. With a
/// registered macro called before S₁ and after it, the reopen records
/// nothing, its fill converges, and the pages, the PDF and the log equal a
/// scratch compile's.
#[test]
fn a_reopen_from_s1_records_no_calls_and_its_fill_converges() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1m");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    let main = main
        .replacen(
            "\\begin{document}\n",
            "\\def\\mk#1{\\expandafter\\gdef\\csname mk@#1\\endcsname{#1!}}\n\
             \\begin{document}\n\\mk{alpha}\n",
            1,
        )
        .replacen("The end.\n", "\\mk{omega}The end.\n", 1);
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let memo = [("FLASHTEX_BOXMEMO", "on"), ("FLASHTEX_BOXMEMO_NAMES", "mk")];
    s1_store_env(&proj, &out, &cache, "s1ma", &memo);
    let mut env = vec![("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    env.extend_from_slice(&memo);
    let host = start_host_env("s1mb", &env);
    let scratch = start_host("s1ms");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    assert!(
        o.done.int_field("s1_pages").is_some(),
        "S1 not used: {}",
        o.done
    );
    assert!(
        o.done.int_field("s1_fill_converged").is_some(),
        "the fill did not converge: {}",
        o.done
    );
    // (offers, hits, recordings committed, control sequences entered)
    let recorded = o
        .done
        .get("stages")
        .and_then(|s| s.get("boxmemo"))
        .and_then(|a| a.as_array())
        .and_then(|a| a.get(2).and_then(|n| n.as_i64()));
    assert_eq!(recorded, Some(0), "the reopen recorded calls: {}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "m1");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane COLD-OPEN with lane BEAMER's kept instances: a file written before
/// S₁, read after it and written again later holds on disk, when S₁ is
/// stored, the later instance (beamer's `.vrb` is rewritten so at each
/// fragile frame). The reopen must put back the one S₁ stands for, which
/// the run kept at its next `\openout` (`system::instances_at`), or not use
/// S₁. Either way, the pages, the PDF and the log equal a scratch compile's.
#[test]
fn a_reopen_from_s1_puts_back_a_file_rewritten_after_it() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1w");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    let main = main
        .replacen(
            "\\begin{document}\n",
            "\\newwrite\\tw\n\
             \\def\\stamp#1{\\immediate\\openout\\tw=\\jobname.stp \
             \\immediate\\write\\tw{Stamp #1.}\\immediate\\closeout\\tw}\n\
             \\begin{document}\n\\stamp{early}\n",
            1,
        )
        .replacen(
            "\\section{Last}",
            "\\InputIfFileExists{\\jobname.stp}{}{No stamp.}\\stamp{late}\n\\section{Last}",
            1,
        );
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    // The writer's own checkpoints between the two opens are restorable only
    // with the instance at them kept (#1907), which a pass whose history
    // came through a reattach and a jump can lack (timing: where the pass
    // restarted). Then no S₁ is stored, for that reason, and the reopen runs
    // from S₀; its pages must equal scratch all the same.
    let stored_s1 = match s1_try_store(
        &proj,
        &out,
        &cache,
        "s1wa",
        &[("FLASHTEX_S1_LADDER", "off")],
    ) {
        Ok(()) => true,
        Err(why) => {
            assert!(
                why.contains("instance there not kept"),
                "no S1 was stored, for another reason: {why}"
            );
            false
        }
    };
    assert_eq!(
        std::fs::read_to_string(out.join("main.stp"))
            .unwrap()
            .trim(),
        "Stamp late.",
        "the stored state's file is the later instance"
    );
    let cache_env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    let host = start_host_env("s1wb", &cache_env);
    let scratch = start_host("s1ws");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    if o.done.int_field("s1_pages").is_some() {
        assert!(
            o.done.int_field("s1_fill_converged").is_some(),
            "the fill did not converge: {}",
            o.done
        );
    } else if stored_s1 {
        let e = o.done.str_field("s1_error").unwrap_or_default();
        assert!(
            e.contains("opened for output again") || e.contains("rewritten after it"),
            "S1 refused for another reason: {}",
            o.done
        );
    }
    let (p2, o2) = snapshot(&base, &proj, &out, "w1");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN-3: a preamble that opens the PDF (an immediate `\pdfobj`,
/// as beamer's and TikZ's do) leaves it among S₀'s output files, whose
/// bytes the open of S₀ wrote back, cutting the PDF to S₀'s length before
/// S₁ verified its prefix: every reopen refused S₁ ("main.pdf is not the
/// one S1 was taken with"). The open now leaves a PDF that starts with S₀'s
/// bytes as it is when S₁ is to be checked; the reopen goes on from S₁ and
/// the pages, the PDF and the log equal a scratch compile's.
#[test]
fn a_reopen_from_s1_holds_when_the_preamble_opens_the_pdf() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1pdf");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    let main = main.replacen(
        "\\begin{document}\n",
        "\\immediate\\pdfobj{<< /FlashTeX (preamble) >>}\n\\begin{document}\n",
        1,
    );
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(
        &proj,
        &out,
        &cache,
        "s1fa",
        &[("FLASHTEX_S1_LADDER", "off")],
    );
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "off"),
    ];
    let host = start_host_env("s1fb", &env);
    let scratch = start_host("s1fs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    assert_eq!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    assert!(
        o.done.int_field("s1_pages").is_some(),
        "S1 not used: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "f1");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN-3: a document opened for the first time with a
/// bibliography runs bibtex, and the compile after it takes S₀ again, at
/// the `.aux` point (the `.aux` is there now). That S₀ was not persisted,
/// and S₁, taken over the session's S₀, was refused at every save ("the
/// stored S0 is another"): no reopen of such a paper went on from S₁. S₀
/// taken again is now persisted once the host is idle, before S₁; the
/// reopen goes on from S₁, and its pages, PDF and log equal a scratch
/// compile's.
#[test]
fn a_reopen_after_a_first_open_that_ran_bibtex_goes_on_from_s1() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    bibtex_then_reopen("s1bib", |_| vec![]);
}

/// The same with a bibtex slower than the compiles sent while it runs (lane
/// reopen-fix): whichever comes first, what is compared is the document
/// after bibtex. On a loaded machine the test above read the scratch
/// compile's PDF before it.
#[cfg(unix)]
#[test]
fn a_reopen_after_a_slow_bibtex_equals_a_scratch_compile() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    bibtex_then_reopen("s1bibslow", |base| slow_bibtex(base, 3));
}

fn bibtex_then_reopen(name: &str, tools_env: impl FnOnce(&Path) -> Vec<(&'static str, String)>) {
    let base = common::fresh_dir(&format!("flashtex-host-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    let main = main
        .replacen(
            "\\begin{document}\n",
            "\\begin{document}\nAs \\cite{knuth} shows.\n",
            1,
        )
        .replacen(
            "\\end{document}\n",
            "\\bibliographystyle{plain}\n\\bibliography{refs}\n\\end{document}\n",
            1,
        );
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    std::fs::write(
        proj.join("refs.bib"),
        "@book{knuth, author={Donald E. Knuth}, title={The {\\TeX}book}, \
         publisher={Addison-Wesley}, year={1984}}\n",
    )
    .unwrap();
    let tools_req = |id: i64| {
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        r.external_tools = Some("auto".into());
        r
    };
    let tools_env = tools_env(&base);
    let tools_env: Vec<(&str, &str)> = tools_env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let mut env = tools_env.clone();
    env.extend([
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "off"),
    ]);
    // The first open, with no `.aux`: bibtex runs, and the compile after
    // it; then the host is idle until S₁ is saved or refused.
    let (tx, notes) = std::sync::mpsc::channel();
    let host = start_host_lines("s1ba", &env, Some(tx));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    // (until bibtex's follow-up is done and a compile finds nothing
    // changed; the notes before it are of S₁ saved before that)
    for id in 1..=6 {
        let done = compile_settled(&mut c, &mut view, &tools_req(id));
        assert_eq!(done.str_field("status"), Some("ok"), "{done}");
        if done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    while notes.try_recv().is_ok() {}
    let deadline = Instant::now() + Duration::from_secs(900);
    let mut said = None;
    while said.is_none() && Instant::now() < deadline {
        match notes.recv_timeout(Duration::from_millis(200)) {
            Ok(l) if l.contains("\"saved_s1\"") => said = Some(Ok(l)),
            Ok(l) if l.contains("\"no_s1\"") => said = Some(Err(l)),
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = c.bye();
    drop(host);
    match said {
        Some(Ok(_)) => {}
        Some(Err(l)) => panic!("S1 was refused: {l}"),
        None => panic!("the host said nothing of S1"),
    }
    assert!(
        std::fs::read_to_string(out.join("main.bbl")).is_ok_and(|b| b.contains("knuth")),
        "bibtex did not run"
    );
    // The reopen goes on from S₁.
    let host = start_host_env("s1bb", &env);
    let scratch = start_host("s1bs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let done = compile_settled(&mut c, &mut view, &tools_req(1));
    assert_eq!(done.str_field("mode"), Some("open"), "{done}");
    assert!(done.int_field("s1_pages").is_some(), "S1 not used: {done}");
    let (p2, o2) = snapshot(&base, &proj, &out, "b1");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    // from scratch, with the tools, in the same directories
    std::fs::remove_dir_all(&out).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let host = start_host_env("s1bp", &tools_env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    for id in 1..=6 {
        let mut r = tools_req(id);
        r.viewport = None;
        let done = compile_settled(&mut c, &mut view, &r);
        if done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let _ = c.bye();
    let (pdf0, log0) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    assert_same_pdf(&out, &pdf, &pdf0, "the reopen and a scratch compile");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane reopen-fix: an edit that changes the `.aux`'s length gives S₀'s key
/// that length, S₀ itself kept. The stored S₀ had the old one still, and
/// every S₁ and rung saved after the edit was refused ("the stored S0 is
/// another"); a reopen refused the stored S₀ too, and compiled the whole
/// document. Type, save, close, reopen: it goes on from S₁, and its pages,
/// PDF and log equal a scratch compile's.
#[test]
fn a_reopen_after_an_edit_that_changed_the_aux_goes_on_from_s1() {
    aux_edit_then_reopen("s1aux", false);
}

/// The same with the edit made after a reopen, whose S₀ and S₁ are the
/// stored ones: the pass over the changed `.aux` went on from the stored S₀,
/// whose key kept the old length, and the next reopen compiled the whole
/// document (Infinite Descent, a section typed: 30 s, 3.5 s without it).
#[test]
fn a_second_reopen_after_an_edit_that_changed_the_aux_goes_on_from_s1() {
    aux_edit_then_reopen("s1aux2", true);
}

fn aux_edit_then_reopen(name: &str, reopen_first: bool) {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir(&format!("flashtex-host-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let mut env = vec![("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    if reopen_first {
        // (a long document's: no fills once the kept pages are shown)
        env.push(("FLASHTEX_S1_LADDER_FILLS_BELOW", "0"));
    }
    let (tx, notes) = std::sync::mpsc::channel();
    let start = |k: &str| start_host_lines(&format!("{name}{k}"), &env, Some(tx.clone()));
    let mut host = start("a");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for what in ["the open", "the edit"] {
        if what == "the edit" {
            if reopen_first {
                let _ = c.bye();
                drop(host);
                host = start("r");
                c = Client::connect(&host.1).unwrap();
                view = View::default();
                let mut r = req(1, &proj, &out, "main.tex");
                r.viewport = Some(S1_VIEW);
                let done = compile(&mut c, &mut view, &r).done;
                assert!(done.int_field("s1_pages").is_some(), "S1 not used: {done}");
                id = 1;
            }
            // (a title: no label's meaning changes, which would keep the
            // earlier pages' states out of S₁)
            let edited = main.replacen("\\section{Last}", "\\section{Last of all}", 1);
            assert_ne!(edited, main);
            std::fs::write(proj.join("main.tex"), edited).unwrap();
        }
        s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
        let said = loop {
            let l = notes
                .recv_timeout(Duration::from_secs(900))
                .expect("the host said nothing of S1");
            if l.contains("\"saved_s1\"") || l.contains("\"no_s1\"") {
                break l;
            }
        };
        assert!(said.contains("\"saved_s1\""), "{what}: {said}");
    }
    let _ = c.bye();
    drop(host);
    let host = start_host_env(&format!("{name}b"), &env);
    let scratch = start_host(&format!("{name}s"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let done = compile(&mut c, &mut view, &r).done;
    assert_eq!(done.str_field("mode"), Some("open"), "{done}");
    assert!(done.int_field("s1_pages").is_some(), "S1 not used: {done}");
    let (p2, o2) = snapshot(&base, &proj, &out, "a");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    let _ = c.bye();
    drop(host);
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert_same_pdf(&out, &pdf, &pdf0, "the reopen and a scratch compile");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Plain words typed far down an `\input` chapter leave the stored rungs of
/// its pages before them as they were, but those are keyed by the whole
/// chapter (LaTeX's `\input` takes its length first), so the next reopen
/// refused the first of them and every one after (Infinite Descent: 353 of
/// 592 pages typeset). The idle save now writes them again. A change made to
/// the chapter while no host runs is still refused.
#[test]
fn a_reopen_after_words_typed_in_a_chapter_loads_every_rung() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1-chapter");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    for d in [&proj, &out, &cache] {
        std::fs::create_dir_all(d).unwrap();
    }
    let whole = article(18);
    let (pre, body) = whole.split_once("\\begin{document}\n").unwrap();
    let body = body.replacen("\\end{document}\n", "", 1);
    // (some pages, then the chapter)
    let (first, body) = body.split_at(body.find("\\section{Part 2}").unwrap());
    let main = format!("{pre}\\begin{{document}}\n{first}\\input{{chap}}\n\\end{{document}}\n");
    std::fs::write(proj.join("main.tex"), main).unwrap();
    std::fs::write(proj.join("chap.tex"), body).unwrap();
    // (the edit's part, and the words put at its start)
    let typed = |text: &str, part: &str, words: &str| {
        let key = format!("\\section{{{part}}}\n\n");
        assert!(text.contains(&key), "no {part}");
        text.replacen(&key, &format!("{key}{words}"), 1)
    };
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
        ("FLASHTEX_S1_LADDER_FILLS_BELOW", "0"),
    ];
    let top = || {
        let pages = std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.rsplit_once("s1r")
                    .and_then(|(_, p)| p.parse::<i64>().ok())
            });
        pages.max().expect("no rung stored")
    };
    // (the first edit runs from the chapter's opening, to compare; the next
    // in the same place starts beside it, `incr::Session::trusts`)
    let once = typed(body, "Part 8", "Some more words here. ");
    let edited = typed(body, "Part 8", "Some more words here, and more. ");
    let (tx, notes) = std::sync::mpsc::channel();
    let host = start_host_lines("s1cha", &env, Some(tx));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for (what, text) in [("the open", body), ("words", &once), ("more", &edited)] {
        std::fs::write(proj.join("chap.tex"), text).unwrap();
        let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
        if what == "more" {
            // (the run kept the chapter's rungs, or nothing is shown)
            let at = o.done.int_field("restart_page");
            assert!(at.is_some_and(|p| p >= 9), "{}", o.done);
        }
        let said = loop {
            let l = notes
                .recv_timeout(Duration::from_secs(900))
                .expect("the host said nothing of S1");
            if l.contains("\"saved_s1\"") || l.contains("\"no_s1\"") {
                break l;
            }
        };
        assert!(said.contains("\"saved_s1\""), "{what}: {said}");
    }
    let _ = c.bye();
    drop(host);
    let scratch = start_host("s1chs");
    let last = top();
    for (k, text) in [
        ("the reopen", None),
        (
            "words before the rungs",
            Some(typed(&edited, "Part 2", "Other words. ")),
        ),
        (
            "words after some rungs",
            Some(typed(&edited, "Part 9", "Other words. ")),
        ),
    ] {
        // (each from the files the edit's host left)
        let (kept, p, o) = (base.join("kept"), proj.join("chap.tex"), &out);
        if text.is_none() {
            copy_dir(&cache, &kept.join("s0"));
            copy_dir(o, &kept.join("out"));
        } else {
            for (from, to) in [("s0", &cache), ("out", &out)] {
                std::fs::remove_dir_all(to).unwrap();
                copy_dir(&kept.join(from), to);
            }
        }
        if let Some(text) = &text {
            std::fs::write(&p, text).unwrap();
        }
        let host = start_host_env("s1chr", &env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let done = compile(&mut c, &mut view, &r).done;
        let from = done.int_field("s1_pages");
        match text {
            None => assert_eq!(from, Some(last), "{k}: {done}"),
            Some(_) => assert!(from.is_none_or(|n| n < last), "{k}: {done}"),
        }
        let (p2, o2) = snapshot(&base, &proj, &out, "r");
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", k);
        let _ = c.bye();
        drop(host);
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN-3: an image read on the first page and written only on the
/// last (a figure read early that floats to the end) is open at every page
/// checkpoint between, which no new process can go on from. The save took
/// one all the same, and the reopen refused it (`s1_error`: "is read and
/// not written"), the bytes written for nothing. The save now skips such
/// checkpoints: none is left before the viewport, so it stores no S₁ and
/// says why (`no_s1`); the reopen runs from S₀ with no S₁ refused, and its
/// pages, PDF and log equal a scratch compile's.
#[test]
fn an_s1_save_skips_a_checkpoint_with_an_image_read_and_not_written() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1img");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/images/png-rgb8.png"),
        proj.join("logo.png"),
    )
    .unwrap();
    let (main, side) = s1_doc();
    let main = main
        .replacen(
            "\\begin{document}\n",
            "\\begin{document}\n\\pdfximage{logo.png}\\edef\\logo{\\the\\pdflastximage}\n",
            1,
        )
        .replacen("The end.\n", "The end.\n\n\\pdfrefximage\\logo\n", 1);
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let why = s1_try_store(
        &proj,
        &out,
        &cache,
        "s1ia",
        &[("FLASHTEX_S1_LADDER", "off")],
    )
    .expect_err("an S1 was stored with an image open");
    assert!(why.contains("is read and not written"), "{why}");
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "off"),
    ];
    let host = start_host_env("s1ib", &env);
    let scratch = start_host("s1is");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    assert_eq!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    assert!(o.done.get("s1_error").is_none(), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "i1");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN-3: a keystroke while a short document's fill runs after a
/// reopen from its ladder. The fill stops for it; abandoned, the run it was
/// replacing is the stored rungs', whose only checkpoint before the edit
/// may be S₀, and the edit restarted there, the fill's pages lost. Now the
/// fill is kept (`paused_how` `settled`) when it typeset pages before a
/// change that comes before the first rung, and the edit restarts at its
/// newest checkpoint. Rounds with the edit sent later and later after the
/// reopen's first page (which fill it stops, if any, depends on the time:
/// one from a rung before the edit is kept; one whose rung is after it
/// abandoned, the edit restarting at that rung): the pages the client
/// holds, the PDF and the log equal a scratch compile's in each, and in one
/// round at least the fill was kept.
#[test]
fn a_keystroke_during_a_short_documents_fill_keeps_the_fills_pages() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1kf");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(
        &proj,
        &out,
        &cache,
        "s1kfa",
        &[("FLASHTEX_S1_LADDER", "auto")],
    );
    let bak = base.join("bak");
    for d in ["proj", "out", "s0"] {
        copy_dir(&base.join(d), &bak.join(d));
    }
    // (a paragraph about two thirds of the way in, page 15 or so: the
    // first fill runs from the rung at S₁'s page, two before the viewport,
    // and the next rung is near the end, so the run it replaced has only
    // that rung before the edit)
    let third = main.len() * 65 / 100;
    let at = main[third..].find("\n\n").unwrap() + third + 2;
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "auto"),
    ];
    let scratch = start_host("s1kfs");
    let mut kept = 0;
    for (round, delay) in [20u64, 80, 200, 400].into_iter().enumerate() {
        for d in ["proj", "out", "s0"] {
            let _ = std::fs::remove_dir_all(base.join(d));
            copy_dir(&bak.join(d), &base.join(d));
        }
        let host = start_host_env(&format!("s1kf{round}"), &env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r1 = req(1, &proj, &out, "main.tex");
        r1.viewport = Some(S1_VIEW);
        let mut r2 = req(2, &proj, &out, "main.tex");
        r2.viewport = Some(S1_VIEW);
        r2.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: "Tiny words, typed. ".into(),
        }];
        c.compile(&r1).unwrap();
        let mut sent = false;
        let mut dones = vec![];
        while dones.len() < 2 {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Started(j) => {
                    if j.get("keep").and_then(Json::as_bool) != Some(true) {
                        view = View::default();
                    }
                }
                Event::Font(f) => {
                    view.fonts.insert(f.id, f.key);
                }
                Event::Sources(s) => {
                    for (i, p) in s.files {
                        view.files.insert(i, p);
                    }
                    for (i, f, l) in s.spans {
                        view.spans.insert(i, (f, l));
                    }
                }
                Event::Page(p) => {
                    view.page_fonts.insert(p.index, view.fonts.clone());
                    view.pages.insert(p.index, p);
                    if !sent {
                        // (the reopen's first page: the kept ones, then the
                        // fill; the keystroke comes `delay` ms later)
                        std::thread::sleep(Duration::from_millis(delay));
                        c.compile(&r2).unwrap();
                        sent = true;
                    }
                }
                Event::Done(d) => dones.push(d),
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
        assert_eq!(dones[1].int_field("id"), Some(2), "{}", dones[1]);
        assert_eq!(dones[1].str_field("status"), Some("ok"), "{}", dones[1]);
        assert!(dones[0].int_field("s1_pages").is_some(), "{}", dones[0]);
        let how = dones[1]
            .get("stages")
            .and_then(|s| s.str_field("paused_how"))
            .map(str::to_string);
        eprintln!("round {round}, keystroke {delay} ms after the first page: {how:?}");
        if how.as_deref() == Some("settled") {
            kept += 1;
        }
        // (the passes after the edit's, in the background, then)
        let mut id = 2;
        loop {
            id += 1;
            let mut r = req(id, &proj, &out, "main.tex");
            r.viewport = Some(S1_VIEW);
            let o = compile(&mut c, &mut view, &r);
            assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
            if o.done.str_field("mode") == Some("unchanged") || id > 8 {
                break;
            }
        }
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("k{round}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            "main.tex",
            &format!("a keystroke {delay} ms into the fill"),
        );
        let (pdf, log) = (
            std::fs::read(out.join("main.pdf")).unwrap(),
            std::fs::read(out.join("main.log")).unwrap(),
        );
        let _ = c.bye();
        drop(host);
        let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
        assert!(
            pdf == pdf0,
            "round {round}: the PDF differs from a scratch compile's"
        );
        assert!(
            log == log0,
            "round {round}: the log differs from a scratch compile's"
        );
    }
    assert!(kept > 0, "no round kept the fill");
    let _ = std::fs::remove_dir_all(&base);
}

/// Review of #1899 (lane REVIEW): S₁ holds the chunks that differ from the
/// S₀ file it was written over, and named that S₀ only by its key; an S₀
/// file written again with the same key and other bytes (a preamble edit
/// and its revert retake S₀, PREAMBLE-FAST) took the old S₁ over another
/// base. S₁ now names the S₀ file's content too (the hash in its header,
/// `host::data_hash`): with the stored S₀ file's hash another (as a
/// same-key rewrite gives), the reopen refuses S₁ (`s1_error`) and runs
/// from S₀, and the PDF and the log equal a scratch compile's.
#[test]
fn a_reopen_refuses_s1_over_another_s0_file() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1other");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store(&proj, &out, &cache, "s1oa");
    // (the S₀ file's content hash is the last 16 bytes of its header)
    let s0 = std::fs::read_dir(&cache)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "s0"))
        .unwrap();
    let mut b = std::fs::read(&s0).unwrap();
    let hlen = u64::from_le_bytes(b[..8].try_into().unwrap()) as usize;
    b[8 + hlen - 16] ^= 1;
    seal_again(&mut b);
    std::fs::write(&s0, &b).unwrap();
    let cache_env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    let host = start_host_env("s1ob", &cache_env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let o = s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    assert_eq!(
        o.done.int_field("s1_pages"),
        None,
        "S1 was used: {}",
        o.done
    );
    assert!(
        o.done
            .str_field("s1_error")
            .is_some_and(|e| e.contains("another S0 file")),
        "S1 refused for another reason: {}",
        o.done
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane COLD-OPEN: while a session reopened from S₁ has not filled the
/// pages before it (`FLASHTEX_S1_FILL=off` here: never), its history before
/// S₁ is not the process's. An edit after S₁ runs incrementally from a
/// checkpoint at or after it; one in a file read before S₁ runs from S₀
/// with nothing kept. Each equals a from-scratch compile (the pages from S₁
/// on, then all of them, the PDF and the log).
#[test]
fn edits_after_a_reopen_from_s1_equal_scratch_compiles() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1e");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store(&proj, &out, &cache, "s1ea");
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_FILL", "off"),
    ];
    let host = start_host_env("s1eb", &env);
    let scratch = start_host("s1es");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 1;
    let mut r = req(id, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    let n = o
        .done
        .int_field("s1_pages")
        .unwrap_or_else(|| panic!("S1 not used: {}", o.done)) as u32;
    // an edit after S₁: from a checkpoint at or after it
    let late = main.find("\\section{Last}").unwrap();
    id += 1;
    let mut r = req(id, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: late as u64,
        delete: 0,
        insert: "A late paragraph, typed after the reopen.\n\n".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("mode"), Some("incremental"), "{}", o.done);
    let rp = o.done.int_field("restart_page").unwrap_or(-1);
    assert!(rp >= n as i64, "restart before S1 ({n}): {}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "e1");
    s1_compare_from(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        n,
        "an edit after S1",
    );
    // a file read before S₁: from S₀, every page again
    std::fs::write(
        proj.join("side.tex"),
        side.replace("A side file", "A side file, edited after the reopen"),
    )
    .unwrap();
    for _ in 0..5 {
        id += 1;
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(&mut c, &mut view, &r);
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
        assert_eq!(o.done.int_field("restart_page"), Some(0), "{}", o.done);
    }
    let (p2, o2) = snapshot(&base, &proj, &out, "e2");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "an edit before S1",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN: an S₁ ladder (`FLASHTEX_S1_LADDER`, `host::s1`). A host
/// stores rungs every 3 pages; a new host reopens from all of them, and an
/// edit in the middle of the document, with no fill run yet, restarts at
/// the rung before it and converges with the rung after it, as in the
/// session that typeset the document (a single S₁ has no history before it
/// to converge with: such an edit ran from S₀ to the end). The PDF and the
/// log then equal a scratch compile's; and with the fills, every page the
/// client holds does.
#[test]
fn an_edit_after_a_reopen_from_an_s1_ladder_converges_at_the_next_rung() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1l");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(&proj, &out, &cache, "s1la", &[("FLASHTEX_S1_LADDER", "3")]);
    let mut rungs: Vec<(String, u64)> = std::fs::read_dir(&cache)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".s1r"))
        .map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (n, e.metadata().unwrap().len())
        })
        .collect();
    rungs.sort();
    assert!(rungs.len() >= 3, "{rungs:?} rungs stored");
    // each rung after the first stored over the one before: smaller than
    // the first, stored over S0
    assert!(
        rungs[1..].iter().all(|r| r.1 < rungs[0].1),
        "rungs not stored as differences: {rungs:?}"
    );
    eprintln!("ladder rungs (name, bytes): {rungs:?}");
    let bak = base.join("bak");
    for d in ["proj", "out", "s0"] {
        copy_dir(&base.join(d), &bak.join(d));
    }
    let at = main.find("\\section{Part 3}").unwrap() + "\\section{Part 3}\n\n".len();
    let edit = |id: i64| {
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: "Tiny ".into(),
        }];
        r
    };
    // No fill: the edit converges with the old run's rungs.
    {
        let env = [
            ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
            ("FLASHTEX_S1_FILL", "off"),
            ("FLASHTEX_S1_LADDER", "3"),
        ];
        let host = start_host_env("s1lb", &env);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(&mut c, &mut view, &r);
        assert!(o.done.get("s1_error").is_none(), "{}", o.done);
        let n = o
            .done
            .int_field("s1_pages")
            .unwrap_or_else(|| panic!("S1 not used: {}", o.done));
        let o = compile(&mut c, &mut view, &edit(2));
        assert_eq!(o.done.str_field("mode"), Some("incremental"), "{}", o.done);
        let rp = o.done.int_field("restart_page").unwrap_or(-1);
        let conv = o.done.int_field("converged_at");
        assert!(
            rp > 0 && rp < n,
            "restart at page {rp}, last rung {n}: {}",
            o.done
        );
        assert!(
            conv.is_some_and(|k| k <= n),
            "no convergence with a rung: {}",
            o.done
        );
        let (pdf, log) = (
            std::fs::read(out.join("main.pdf")).unwrap(),
            std::fs::read(out.join("main.log")).unwrap(),
        );
        let _ = c.bye();
        drop(host);
        let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
        assert!(
            pdf == pdf0,
            "no fill: the PDF differs from a scratch compile's"
        );
        assert!(
            log == log0,
            "no fill: the log differs from a scratch compile's"
        );
    }
    // With the fills: every page the client holds equals scratch's.
    for d in ["proj", "out", "s0"] {
        let _ = std::fs::remove_dir_all(base.join(d));
        copy_dir(&bak.join(d), &base.join(d));
    }
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
    ];
    let host = start_host_env("s1lc", &env);
    let scratch = start_host("s1ls");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    assert!(o.done.int_field("s1_pages").is_some(), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "f0");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    let o = compile(&mut c, &mut view, &edit(2));
    assert!(o.done.int_field("converged_at").is_some(), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "f1");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "the edit",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// The next line a host says with `what` in it.
fn said(notes: &std::sync::mpsc::Receiver<String>, what: &str) -> String {
    said_all(notes, &[what]).remove(0)
}

/// The next line with each of `what`, in whichever order they come: the
/// host says some from the engine's thread and some from the writer's.
fn said_all(notes: &std::sync::mpsc::Receiver<String>, what: &[&str]) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(900);
    let mut lines: Vec<Option<String>> = vec![None; what.len()];
    while Instant::now() < deadline {
        match notes.recv_timeout(Duration::from_millis(200)) {
            Ok(l) => {
                for (w, line) in what.iter().zip(&mut lines) {
                    if line.is_none() && l.contains(w) {
                        *line = Some(l.clone());
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(e) => panic!("the host ended before it said {what:?}, only {lines:?}: {e}"),
        }
        if lines.iter().all(Option::is_some) {
            return lines.into_iter().flatten().collect();
        }
    }
    panic!("the host never said {what:?}, only {lines:?}");
}

/// A letter typed in `text`'s third part, at the S₁ tests' viewport.
fn s1_letter(id: i64, proj: &Path, out: &Path, text: &str, insert: &str) -> CompileRequest {
    let mut r = req(id, proj, out, "main.tex");
    r.viewport = Some(S1_VIEW);
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: (text.find("\\section{Part 3}").unwrap() + "\\section{Part 3}\n\n".len()) as u64,
        delete: 0,
        insert: insert.into(),
    }];
    r
}

/// A key typed while the host saves what a reopen starts from gets its
/// pages without waiting for the save (lane inf-speed, 2026-12-26: 3-9 s on
/// *Infinite Descent*, at each pause of a few seconds). The save here looks
/// for a request thousands of times and every 100th look takes 100 ms, so
/// that the key comes long before its end.
#[test]
fn a_key_during_the_idle_save_does_not_wait_for_it() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1key");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let (tx, notes) = std::sync::mpsc::channel();
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
        SAVE_SLOW,
    ];
    let host = start_host_lines("s1key", &env, Some(tx));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    // (the save begins once the host has been idle, and writes rungs first)
    let rung = |d: &Path| {
        std::fs::read_dir(d).is_ok_and(|d| {
            d.flatten()
                .any(|e| e.file_name().to_string_lossy().contains(".s1r"))
        })
    };
    let deadline = Instant::now() + Duration::from_secs(600);
    while !rung(&cache) {
        assert!(Instant::now() < deadline, "no rung was stored");
        std::thread::sleep(Duration::from_millis(20));
    }
    let o = compile(
        &mut c,
        &mut view,
        &s1_letter(id + 1, &proj, &out, &main, "Tiny "),
    );
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let cut = said(&notes, "\"idle_save\"");
    assert!(cut.contains("gave way"), "the save was over first: {cut}");
    let (p2, o2) = snapshot(&base, &proj, &out, "k");
    let scratch = start_host("s1keys");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "the key",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// An idle save cut off at any of its looks for a request leaves files a
/// reopen takes as they are or refuses: over a whole save of the text
/// before an edit, the save after the edit is cut off and the host killed,
/// or left to finish the save at its next idle moment; every page of the
/// reopen, of an edit after it, and the PDF and log equal a scratch
/// compile's.
#[test]
fn an_idle_save_cut_off_anywhere_leaves_a_sound_reopen() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1cut");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    let scratch = start_host("s1cuts");
    // one case; returns how many looks the save after the edit took
    let case = |cut: usize, finish: bool| -> usize {
        let what = format!(
            "cut at look {cut}, {}",
            if finish { "finished" } else { "killed" }
        );
        for d in ["proj", "out", "s0"] {
            let _ = std::fs::remove_dir_all(base.join(d));
        }
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let (main, side) = s1_doc();
        std::fs::write(proj.join("main.tex"), &main).unwrap();
        std::fs::write(proj.join("side.tex"), &side).unwrap();
        s1_store_env(
            &proj,
            &out,
            &cache,
            "s1cuta",
            &[("FLASHTEX_S1_LADDER", "3")],
        );
        let (tx, notes) = std::sync::mpsc::channel();
        let at = format!("1:{cut}");
        let env = [
            ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
            ("FLASHTEX_S1_LADDER", "3"),
            ("FLASHTEX_SAVE_CUT", at.as_str()),
        ];
        {
            let host = start_host_lines("s1cutb", &env, Some(tx));
            let mut c = Client::connect(&host.1).unwrap();
            let mut view = View::default();
            let mut r = req(1, &proj, &out, "main.tex");
            r.viewport = Some(S1_VIEW);
            compile(&mut c, &mut view, &r);
            let o = compile(
                &mut c,
                &mut view,
                &s1_letter(2, &proj, &out, &main, "Tiny "),
            );
            assert_eq!(o.done.str_field("status"), Some("ok"), "{what}: {}", o.done);
            let mut l = said(&notes, "\"idle_save\"");
            let looks = l.split("\"looks\":").nth(1).unwrap();
            let looks: usize = looks[..looks.find([',', '}']).unwrap()].parse().unwrap();
            if !l.contains("gave way") {
                return looks;
            }
            if finish {
                l = said_all(&notes, &["\"idle_save\"", "\"saved_s1\""]).remove(0);
                assert!(l.contains("done"), "{what}: {l}");
            }
            // (the host is killed, not told to end)
            drop(host);
        }
        let host = start_host_env(
            "s1cutc",
            &[
                ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
                ("FLASHTEX_S1_LADDER", "3"),
            ],
        );
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{what}: {}", o.done);
        eprintln!(
            "{what}: reopened with s1_pages {:?}, kept {:?}, s1_error {:?}",
            o.done.int_field("s1_pages"),
            o.done.int_field("s1_kept_pages"),
            o.done.get("s1_error").map(|e| e.to_string())
        );
        if finish {
            assert!(o.done.int_field("s1_pages").is_some(), "{what}: {}", o.done);
        }
        let check = |view: &View, step: &str| {
            let (p2, o2) = snapshot(&base, &proj, &out, step);
            let w = format!("{what}, {step}");
            compare_with_scratch(&scratch.1, view, &proj, &out, &p2, &o2, "main.tex", &w);
        };
        check(&view, "reopen");
        let text = std::fs::read_to_string(proj.join("main.tex")).unwrap();
        compile(
            &mut c,
            &mut view,
            &s1_letter(2, &proj, &out, &text, "Very "),
        );
        check(&view, "edit");
        let read = |n: &str| std::fs::read(out.join(n)).unwrap();
        let (pdf, log) = (read("main.pdf"), read("main.log"));
        let _ = c.bye();
        drop(host);
        let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
        assert!(
            pdf == pdf0,
            "{what}: the PDF differs from a scratch compile's"
        );
        assert!(
            log == log0,
            "{what}: the log differs from a scratch compile's"
        );
        usize::MAX
    };
    // (each look near the start, where files are removed; then fewer)
    let (mut cut, mut cases) = (1, 0);
    loop {
        let r = case(cut, cases % 2 == 1);
        if r != usize::MAX {
            eprintln!("{cases} cuts; the whole save looks {r} times");
            break;
        }
        cases += 1;
        cut = if cut < 6 { cut + 1 } else { cut * 3 };
    }
    assert!(cases >= 8, "only {cases} cuts");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane reopen-fix: a host ended while its idle save writes the rungs (the
/// app quit a few seconds after the last key) has kept that text's pages:
/// they are written first. The reopen goes on from the last rung there is
/// and shows the pages before it as they are; it typeset them all again
/// (Infinite Descent: 38 s), the pages on disk being the save's before. The
/// same when it ended just after the pages, with the rungs of the text before
/// beside them. The pages, PDF and log equal a scratch compile's.
#[test]
fn a_reopen_after_a_quit_during_the_idle_save_runs_no_fill() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1quit");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    // (a font the last page alone uses, not loaded yet at the last rung)
    let main = main.replacen("The end.", "The end, \\textsf{in another font}.", 1);
    assert!(main.contains("another font"));
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    // (a long document's: no fills once the kept pages are shown)
    let ladder = [
        ("FLASHTEX_S1_LADDER", "3"),
        ("FLASHTEX_S1_LADDER_FILLS_BELOW", "0"),
    ];
    s1_store_env(&proj, &out, &cache, "s1quita", &ladder);
    let env = |cut: &'static str| {
        let mut e = vec![
            ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
            ("FLASHTEX_SAVE_CUT", cut),
        ];
        e.extend(ladder);
        e
    };
    // (the files with extension `ext...`, by when they were written)
    let stamps = |ext: &str| -> Vec<(PathBuf, std::time::SystemTime)> {
        let mut v: Vec<_> = std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .map(|e| (e.path(), e.metadata().unwrap().modified().unwrap()))
            .filter(|(p, _)| {
                p.extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| x.starts_with(ext) && !x.ends_with("tmp"))
            })
            .collect();
        v.sort();
        v
    };
    // Open, type a letter, and end the host at look `cut` of the save (the
    // last page's rung is not written then): how many looks there were, and
    // the rungs it wrote. The kept pages are the new text's.
    let quit = |cut: &'static str, insert: &str| -> (usize, usize) {
        let (pages, rungs) = (stamps("s1p"), stamps("s1r"));
        let (tx, notes) = std::sync::mpsc::channel();
        let host = start_host_lines("s1quitb", &env(cut), Some(tx));
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        compile(&mut c, &mut view, &r);
        let text = std::fs::read_to_string(proj.join("main.tex")).unwrap();
        let o = compile(&mut c, &mut view, &s1_letter(2, &proj, &out, &text, insert));
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        let l = said(&notes, "\"idle_save\"");
        assert_eq!(l.contains("gave way"), cut != "0:0", "{l}");
        // (the writer's queue; the next idle moment, which would finish the
        // save, is 2 s after)
        std::thread::sleep(Duration::from_millis(if cut == "0:0" { 5000 } else { 700 }));
        let looks = l.split("\"looks\":").nth(1).unwrap();
        assert_ne!(stamps("s1p"), pages, "cut {cut}: no pages kept");
        let new = stamps("s1r").iter().filter(|r| !rungs.contains(r)).count();
        let looks = looks[..looks.find([',', '}']).unwrap()].parse().unwrap();
        (looks, new)
    };
    let (looks, _) = quit("0:0", "Tiny ");
    let half: &'static str = Box::leak(format!("1:{}", looks / 2).into_boxed_str());
    let scratch = start_host("s1quits");
    // (halfway: rungs of the new text up to a page; just after the pages:
    // none, beside those of the text before that hold)
    for (cut, insert) in [(half, "Very "), ("1:50", "Most ")] {
        let (_, new) = quit(cut, insert);
        assert_eq!(new > 0, cut == half, "{new} rungs written at {cut}");
        let host = start_host_env("s1quitc", &env("0:0"));
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let done = compile(&mut c, &mut view, &r).done;
        eprintln!("cut at {cut} of {looks} looks: {done}");
        let n = done.int_field("s1_pages").expect("rungs loaded");
        assert!(n < done.int_field("pages").unwrap(), "{done}");
        assert_eq!(done.int_field("s1_kept_pages"), Some(n), "{done}");
        assert_eq!(done.int_field("passes"), Some(1), "{done}");
        let (p2, o2) = snapshot(&base, &proj, &out, insert.trim());
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            "main.tex",
            "the reopen",
        );
        let _ = c.bye();
        drop(host);
        let read = |n: &str| std::fs::read(out.join(n)).unwrap();
        let (pdf, log) = (read("main.pdf"), read("main.log"));
        let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
        assert_same_pdf(&out, &pdf, &pdf0, "the reopen and a scratch compile");
        assert!(log == log0, "the log differs from a scratch compile's");
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane reopen-fix: the app quits soon after an edit that changes the
/// `.aux`, before the idle save (`host::leave`). The host, its connection
/// closed, makes that save and ends; the reopen goes on from it, where it
/// typeset the whole document. Quit while the run after the edit is still
/// going, the host stops it and puts back the `.aux` the run was rewriting:
/// half an `.aux` made the reopen start from nothing. Opened again while it
/// saves, the host ends at once. It writes no file of the author's, and
/// saves nothing for a document only looked at. Each reopen's pages, PDF
/// and log equal a scratch compile's.
#[test]
fn a_host_whose_app_quits_leaves_what_the_reopen_needs() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-leave");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (mut main, side) = s1_doc();
    // (each part from the seventh takes a while: the run can be caught)
    for k in 7..=10 {
        let at = format!("\\section{{Part {k}}}\n\n");
        assert!(main.contains(&at), "no part {k}");
        let slow =
            "\\count255=0 \\loop\\ifnum\\count255<2000000 \\advance\\count255 by 1 \\repeat\n";
        main = main.replacen(&at, &format!("{at}{slow}"), 1);
    }
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
        ("FLASHTEX_S1_LADDER_FILLS_BELOW", "0"),
    ];
    let ends = base.join("ends.log");
    let env = [
        env[0],
        env[1],
        env[2],
        ("FLASHTEX_HOST_CRASH_LOG", ends.to_str().unwrap()),
    ];
    let slow_save = [env[0], env[1], env[2], SAVE_SLOW];
    let files = |d: &Path| {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| {
                let written = e.metadata().unwrap().modified().unwrap();
                (e.path(), std::fs::read(e.path()).unwrap(), written)
            })
            .collect();
        v.sort();
        v
    };
    let ladder = || {
        std::fs::read_dir(&cache).is_ok_and(|d| {
            d.flatten()
                .any(|e| e.path().extension().is_some_and(|x| x == "s1p"))
        })
    };
    let open = |name: &str, env: &[(&str, &str)]| {
        let host = start_host_args(name, &["--once"], env, None);
        let c = Client::connect(&host.1).unwrap();
        (host, c, View::default())
    };
    let ended = |host: &mut Host, within: f64| {
        let t = Instant::now();
        while host.0.try_wait().unwrap().is_none() {
            assert!(t.elapsed().as_secs_f64() < within, "the host did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // a longer title: the `.toc` and `.aux` change
    let title = |id: i64, word: &str| {
        let text = std::fs::read_to_string(proj.join("main.tex")).unwrap();
        let mut r = s1_letter(id, &proj, &out, &text, word);
        r.edits[0].offset = (text.find("Part 5}").unwrap()) as u64;
        r
    };
    let scratch = start_host("lvs");
    let reopened = |what: &str, done: &Json, view: &View| {
        eprintln!("{what}: {done}");
        assert_eq!(done.str_field("status"), Some("ok"), "{what}: {done}");
        // (the save cut off, or the `.aux` another one, there may be no
        // position to go on from)
        let went_on = done.int_field("s1_pages").is_some();
        let may_not = ["again", "second-pass", "cold"].contains(&what);
        assert!(went_on || may_not, "{what}: {done}");
        let read = |n: &str| std::fs::read(out.join(n)).unwrap();
        let (pdf, log) = (read("main.pdf"), read("main.log"));
        let (p2, o2) = snapshot(&base, &proj, &out, what);
        compare_with_scratch(&scratch.1, view, &proj, &out, &p2, &o2, "main.tex", what);
        let before = base.join(format!("kept-{what}"));
        copy_dir(&out, &before);
        let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
        assert_same_pdf(&out, &pdf, &pdf0, what);
        assert!(
            log == log0,
            "{what}: the log differs from a scratch compile's"
        );
        std::fs::remove_dir_all(&out).unwrap();
        copy_dir(&before, &out);
    };
    // only looked at
    let (mut host, mut c, mut view) = open("lva", &env);
    let mut id = 0;
    s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    c.bye().unwrap();
    ended(&mut host, 2.0);
    assert!(!ladder(), "saved without an edit");
    // quit once the edit's run is done
    let (mut host, mut c, mut view) = open("lvb", &env);
    s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    let o = compile(&mut c, &mut view, &title(id + 1, "Longer "));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let author = (files(&proj), files(&out));
    c.bye().unwrap();
    ended(&mut host, 12.5);
    assert!(ladder(), "not saved");
    assert!(author == (files(&proj), files(&out)), "a file was written");
    let (mut host, mut c, mut view) = open("lvc", &env);
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let done = compile(&mut c, &mut view, &r).done;
    c.bye().unwrap();
    ended(&mut host, 2.0);
    reopened("saved", &done, &view);
    assert_eq!(done.int_field("passes"), Some(1), "{done}");
    // quit in the edit's first pass, in its second, whose first has left a
    // whole new `.aux`, and in a run from the format, which has no complete
    // run in memory to go back to
    let aux = || std::fs::read(out.join("main.aux")).unwrap_or_default();
    let none = base.join("s0-none");
    let cold = [
        ("FLASHTEX_S0_CACHE", none.to_str().unwrap()),
        env[1],
        env[2],
        env[3],
    ];
    for (what, section) in [
        ("first-pass", "New"),
        ("second-pass", "Newer"),
        ("cold", ""),
    ] {
        let env = if what == "cold" { &cold } else { &env };
        let (mut host, mut c, mut view) = open("lvf", env);
        if what == "cold" {
            c.compile(&r).unwrap();
        } else {
            s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
        }
        let mut whole = aux();
        if what != "cold" {
            // (a section more: every later one gets another number)
            let text = format!("{section}}}\n\nText.\n\n\\section{{");
            c.compile(&title(id + 1, &text)).unwrap();
        }
        if what == "first-pass" {
            std::thread::sleep(Duration::from_millis(150));
        } else {
            // (until the run has begun to write a whole `.aux` again)
            let (t, mut new) = (Instant::now(), false);
            let has =
                |a: &[u8], s: &str| s.is_empty() || a.windows(s.len()).any(|w| w == s.as_bytes());
            loop {
                let now = aux();
                if has(&now, section) && has(&now, "@abspage@last") {
                    (whole, new) = (now, true);
                } else if new {
                    break;
                }
                assert!(t.elapsed().as_secs() < 60, "{what}: no such run");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        c.bye().unwrap();
        ended(&mut host, 2.5);
        let said = std::fs::read_to_string(&ends).unwrap();
        let said = said.lines().last().unwrap_or_default();
        assert!(said.contains("files put back"), "{what}: {said}");
        assert!(whole == aux(), "{what}: the stopped run's .aux was left");
        let (mut host, mut c, mut view) = open("lvd", env);
        let done = compile(&mut c, &mut view, &r).done;
        c.bye().unwrap();
        ended(&mut host, 2.0);
        reopened(what, &done, &view);
    }
    // opened again while the host saves
    let (mut host, mut c, mut view) = open("lvg", &slow_save);
    s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    compile(&mut c, &mut view, &title(id + 1, "Still "));
    c.bye().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(host.0.try_wait().unwrap().is_none(), "it saves no more");
    let (_next, mut c, mut view) = open("lve", &env);
    let done = compile(&mut c, &mut view, &r).done;
    assert!(host.0.try_wait().unwrap().is_some(), "two hosts at once");
    reopened("again", &done, &view);
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN-2: an idle save keeps the host's pages before the ladder's
/// last rung (`host::pages`). A reopen whose rungs hold sends them at once
/// and runs no fills (a long document's: FLASHTEX_S1_LADDER_FILLS_BELOW=0
/// makes this one long); every page the client holds then equals a
/// scratch compile's, and so does the client's view after an edit, and
/// after a second reopen from what the save after that edit kept. Lane
/// REOPEN-3: as the short document it is, a third reopen runs the fills
/// in the background and sends no kept page again.
#[test]
fn a_reopen_sends_the_kept_pages_and_runs_no_fills() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1kp");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(&proj, &out, &cache, "s1kpa", &[("FLASHTEX_S1_LADDER", "3")]);
    let kept = |ext: &str| {
        std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(ext))
    };
    assert!(kept(".s1p") && kept(".s1q"), "no pages kept");
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
        ("FLASHTEX_S1_LADDER_FILLS_BELOW", "0"),
    ];
    let scratch = start_host("s1kps");
    let edit_at = |main: &str, id: i64, mark: &str, text: &str| {
        let at = main.find(mark).unwrap() + mark.len() + 2;
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: text.into(),
        }];
        r
    };
    let reopen = |name: &str, tag: &str| {
        let (tx, notes) = std::sync::mpsc::channel();
        let host = start_host_lines(name, &env, Some(tx));
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(&mut c, &mut view, &r);
        assert!(o.done.get("s1_error").is_none(), "{}", o.done);
        let n = o.done.int_field("s1_pages").expect("a ladder loaded");
        assert_eq!(o.done.int_field("s1_kept_pages"), Some(n), "{}", o.done);
        // (the open's run alone: no fill)
        assert_eq!(o.done.int_field("passes"), Some(1), "{}", o.done);
        let (p2, o2) = snapshot(&base, &proj, &out, tag);
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            "main.tex",
            "the reopen from kept pages",
        );
        (host, c, view, notes)
    };
    let (host, mut c, mut view, notes) = reopen("s1kpb", "k0");
    let main1 = std::fs::read_to_string(proj.join("main.tex")).unwrap();
    let o = compile(
        &mut c,
        &mut view,
        &edit_at(&main1, 2, "\\section{Part 3}", "Tiny "),
    );
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "k1");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "the edit",
    );
    // the save after the edit: the pages that changed and the manifest
    let saved = said_all(&notes, &["\"saved_pages\"", "_s1\":"]).remove(0);
    std::thread::sleep(Duration::from_secs(2));
    eprintln!("kept after the edit: {saved}");
    let _ = c.bye();
    drop(host);
    // a second reopen, from what that save kept
    let (host, mut c, mut view, notes) = reopen("s1kpc", "k2");
    let main2 = std::fs::read_to_string(proj.join("main.tex")).unwrap();
    let o = compile(
        &mut c,
        &mut view,
        &edit_at(&main2, 2, "\\section{Part 5}", "Small "),
    );
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "k3");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the edit after the second reopen",
    );
    // (and the save after it, for the third)
    said_all(&notes, &["\"saved_pages\"", "_s1\":"]);
    std::thread::sleep(Duration::from_secs(2));
    let _ = c.bye();
    drop(host);
    // a third reopen, the short document's fills on: the kept pages are
    // current at once, and the fills that follow send none of them again
    let mut short_env = env.to_vec();
    short_env.pop();
    let host = start_host_lines("s1kpd", &short_env, None);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    let n = o.done.int_field("s1_kept_pages").expect("kept pages shown");
    assert!(
        o.done.int_field("passes").unwrap_or(0) > 1,
        "no fill ran: {}",
        o.done
    );
    // (a page the fills typeset as it was kept keeps its version: not sent
    // again; one whose span list differs, the same places, is)
    let mut seen = std::collections::HashSet::new();
    let again = o
        .order
        .iter()
        .filter(|&&p| (p as i64) < n && !seen.insert(p))
        .count();
    assert!(
        (again as i64) < n / 2,
        "the fills sent {again} of the {n} kept pages again: {:?}",
        o.order
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "k4");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen with the fills",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// gui-6: the app sends no `viewport` while its view is at the first page,
/// so a book opened and closed there used to save no ladder and no kept
/// pages (the idle save waited for a viewport), and its reopen typeset every
/// page again. Now the ladder and the kept pages are saved without one: the
/// reopen at the first page loads them and runs no fills.
#[test]
fn a_document_never_scrolled_still_saves_its_ladder_for_the_reopen() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1top");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
        // (as a long document: a short one's fills run after the open, each
        // counted as a pass, `host::s1::LADDER_FILLS_BELOW`)
        ("FLASHTEX_S1_LADDER_FILLS_BELOW", "0"),
    ];
    // open at the first page (no viewport) until nothing changes, then idle
    {
        let (tx, notes) = std::sync::mpsc::channel();
        let host = start_host_lines("s1topa", &env, Some(tx));
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        for id in 1..=6 {
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
            assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        // (the pages, then the rungs, then why there is no S₁ at page 1)
        said_all(
            &notes,
            &["\"saved_pages\"", "\"saved_ladder\"", "\"no_s1\""],
        );
        std::thread::sleep(Duration::from_secs(2));
        let _ = c.bye();
        drop(host);
    }
    let scratch = start_host("s1tops");
    let (tx, _notes) = std::sync::mpsc::channel();
    let host = start_host_lines("s1topb", &env, Some(tx));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    let n = o.done.int_field("s1_pages").expect("a ladder loaded");
    assert_eq!(o.done.int_field("s1_kept_pages"), Some(n), "{}", o.done);
    assert_eq!(o.done.int_field("passes"), Some(1), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "t0");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen at the first page",
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane INCR-AUDIT-3: a kept page names its fonts by keys the display-list
/// writer made from the font files when the page shipped, and no stored
/// checkpoint's key covers those files (pdfTeX reads a Type 1 font's file
/// only as the PDF ends). A reopen after another program for a font is
/// found (here a `cmr10.pfb` put beside the document, which kpathsea finds
/// before TeX Live's) showed the kept pages with the old program's key as
/// current, where a scratch compile draws them with the new one.
#[test]
fn a_reopen_does_not_keep_pages_whose_font_file_changed() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let Some(cmr12) = Command::new("kpsewhich")
        .arg("cmr12.pfb")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| !p.is_empty())
    else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-host-s1kfont");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(&proj, &out, &cache, "s1kfa", &[("FLASHTEX_S1_LADDER", "3")]);
    // another program for the body font, found first
    std::fs::copy(&cmr12, proj.join("cmr10.pfb")).unwrap();
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
    ];
    let host = start_host_env("s1kfb", &env);
    let scratch = start_host("s1kfs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    assert!(o.done.get("s1_error").is_none(), "{}", o.done);
    assert!(
        o.done.int_field("s1_pages").is_some(),
        "no ladder loaded: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "f0");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen after the font file changed",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN-2 (review of #3064): kept pages a reopen did not confirm
/// (a save that wrote its rungs and then not its pages: here the earlier
/// pages put back) stay stale until the fills ship the pages again. An
/// idle save before the fills have run (the tools' deferral; here
/// FLASHTEX_S1_FILL=off) kept them under the loaded rungs' frames, and the
/// next reopen confirmed them: it showed the pages from before the edit
/// as current.
#[test]
fn stale_kept_pages_are_not_kept_again_before_the_fills() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1kpstale");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(
        &proj,
        &out,
        &cache,
        "s1kpta",
        &[("FLASHTEX_S1_LADDER", "3")],
    );
    // the kept pages of the first run, set aside
    let kept_files = || -> Vec<PathBuf> {
        std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "s1p" || x == "s1q"))
            .collect()
    };
    let first: Vec<(PathBuf, Vec<u8>)> = kept_files()
        .into_iter()
        .map(|p| {
            let b = std::fs::read(&p).unwrap();
            (p, b)
        })
        .collect();
    assert_eq!(first.len(), 2, "no pages kept");
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
    ];
    // (whether the idle save kept pages: its S₁ line, then a few seconds
    // for the pages' writer, whose line may come after it)
    let wait = |notes: &std::sync::mpsc::Receiver<String>, what: &str| -> bool {
        let mut deadline = Instant::now() + Duration::from_secs(600);
        let mut tail = false;
        while Instant::now() < deadline {
            match notes.recv_timeout(Duration::from_millis(200)) {
                Ok(l) if l.contains(what) => return true,
                Ok(l) if !tail && (l.contains("\"saved_s1\"") || l.contains("\"no_s1\"")) => {
                    tail = true;
                    deadline = Instant::now() + Duration::from_secs(5);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
                _ => {}
            }
        }
        false
    };
    let open = |name: &str, env: &[(&str, &str)]| {
        let (tx, notes) = std::sync::mpsc::channel();
        let host = start_host_lines(name, env, Some(tx));
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(&mut c, &mut view, &r);
        assert!(o.done.get("s1_error").is_none(), "{}", o.done);
        (host, c, view, notes, o)
    };
    // an edit on page 2 after a reopen; its save keeps the new pages
    let (host, mut c, mut view, notes, _) = open("s1kptb", &env);
    let at = main.find("\\section{Part 2}").unwrap() + "\\section{Part 2}".len() + 2;
    let mut r = req(2, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete: 0,
        insert: "Tiny words, enough of them to move a line or two along. ".repeat(6),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    // (the pages, then the rungs, then S₁ or why there is none, which may be
    // said while the rungs are being written)
    said_all(&notes, &["\"saved_pages\"", "_s1\":"]);
    std::thread::sleep(Duration::from_secs(2));
    let _ = c.bye();
    drop(host);
    // the pages before the edit put back, as a save whose pages could not be
    // written leaves them
    for (p, b) in &first {
        std::fs::write(p, b).unwrap();
    }
    // a reopen that does not confirm them, idle before its fills
    let mut no_fill = env.to_vec();
    no_fill.push(("FLASHTEX_S1_FILL", "off"));
    let (host, mut c, _view, notes, o) = open("s1kptc", &no_fill);
    assert!(o.done.get("s1_kept_pages").is_none(), "{}", o.done);
    let saved_again = wait(&notes, "\"saved_pages\"");
    let _ = c.bye();
    drop(host);
    assert!(!saved_again, "the stale pages were kept again");
    // and the next reopen shows what a scratch compile does
    let scratch = start_host("s1kpts");
    let (host, mut c, view, _notes, o) = open("s1kptd", &env);
    let (p2, o2) = snapshot(&base, &proj, &out, "kd");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        &format!("the reopen after it ({})", o.done),
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN: a reopen loads a ladder's rungs as the old run's
/// checkpoints, with nothing run between them, so each rung must bring the
/// old run's line journals of its interval (`host::s1::Input::lines`). An
/// edit that only moves the lines below it (a blank line added) converges
/// by `crate::lineshift`, which keeps the old run's later pages only up to
/// where the old run read or printed a moved line. Without the rungs'
/// journals the intervals between rungs read nothing, and the log kept the
/// old run's line of a later warning (`detected at line`).
#[test]
fn a_line_moved_after_a_reopen_from_an_s1_ladder_is_the_new_runs() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1l-lines");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    // (a warning that prints its line, late in the document)
    let main = main.replacen(
        "\\section{Part 8}\n\n",
        "\\section{Part 8}\n\n\\noindent\\hbox to 1cm{An overfull box, far too wide.}\n\n",
        1,
    );
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(&proj, &out, &cache, "s1lm", &[("FLASHTEX_S1_LADDER", "3")]);
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_FILL", "off"),
        ("FLASHTEX_S1_LADDER", "3"),
    ];
    let host = start_host_env("s1ln", &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    assert!(o.done.get("s1_error").is_none(), "{}", o.done);
    let n = o
        .done
        .int_field("s1_pages")
        .unwrap_or_else(|| panic!("S1 not used: {}", o.done));
    let at = main.find("\\section{Part 3}").unwrap() + "\\section{Part 3}\n\n".len();
    let mut r = req(2, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete: 0,
        insert: "\n".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let rp = o.done.int_field("restart_page").unwrap_or(-1);
    assert!(
        rp > 0 && rp < n,
        "restart at page {rp}, last rung {n}: {}",
        o.done
    );
    // (the shift converges with a rung, and the run goes on live before the
    // warning's page)
    assert!(
        o.done.int_field("converged_at").is_some(),
        "no convergence: {}",
        o.done
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    let warn = |l: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(l)
            .lines()
            .filter(|x| x.contains("detected at line"))
            .map(String::from)
            .collect()
    };
    assert_eq!(warn(&log), warn(&log0), "{}", o.done);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN (review of #2890): with a ladder stored beside S₁, a reopen
/// where no rung holds goes on from S₁, not from S₀. Here no rung can be
/// read at all.
#[test]
fn a_reopen_whose_rungs_all_fail_goes_on_from_s1() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1l-fallback");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store_env(&proj, &out, &cache, "s1lf", &[("FLASHTEX_S1_LADDER", "3")]);
    let mut rungs = 0;
    for e in std::fs::read_dir(&cache).unwrap().flatten() {
        if e.file_name().to_string_lossy().contains(".s1r") {
            std::fs::write(e.path(), b"not a rung").unwrap();
            rungs += 1;
        }
    }
    assert!(rungs >= 3, "{rungs} rungs stored");
    assert!(stored(&cache, "s1"), "no S1 stored");
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
    ];
    let host = start_host_env("s1lg", &env);
    let scratch = start_host("s1lgs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    assert!(o.done.get("s1_error").is_none(), "{}", o.done);
    assert!(
        o.done.int_field("s1_pages").is_some(),
        "S1 not used: {}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "g0");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen from S1",
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane INCR-AUDIT-3 (review of #3121): the save that writes rungs over
/// the last one it keeps reads that one's header back from the files, and
/// the rungs over it store the chunks that differ from this run's state
/// there. A rung file on disk that is not the one this process holds
/// (another host's save of the same document, a write that failed) must
/// not be stacked over: the ladder is written whole again. Here the rungs
/// an edit on page 1 rewrote are put back as they were before it, and the
/// save after a late edit keeps none of them.
#[test]
fn an_idle_save_does_not_stack_rungs_over_a_rung_file_it_did_not_store() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1-foreign-rung");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    for d in [&proj, &out, &cache] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let rungs = || -> Vec<(PathBuf, Vec<u8>)> {
        let mut v: Vec<_> = std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.contains(".s1r") && !n.ends_with(".tmp")
            })
            .map(|e| (e.path(), std::fs::read(e.path()).unwrap()))
            .collect();
        v.sort();
        v
    };
    let edit_in = |id: i64, text: &str, part: &str, ins: &str| {
        let key = format!("\\section{{{part}}}\n\n");
        let at = text.find(&key).unwrap() + key.len();
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: ins.into(),
        }];
        r
    };
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
    ];
    let wait_saved = |notes: &std::sync::mpsc::Receiver<String>| -> String {
        let deadline = Instant::now() + Duration::from_secs(600);
        let mut ladder = None;
        while Instant::now() < deadline {
            match notes.recv_timeout(Duration::from_millis(200)) {
                Ok(l) if l.contains("\"saved_ladder\"") => ladder = Some(l),
                Ok(l) if l.contains("\"saved_s1\"") || l.contains("\"no_s1\"") => {
                    if let Some(x) = ladder.take() {
                        return x;
                    }
                }
                _ => {}
            }
        }
        panic!("no ladder saved");
    };
    let (tx, notes) = std::sync::mpsc::channel();
    let host = start_host_lines("s1fr", &env, Some(tx));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    let first = wait_saved(&notes);
    let before = rungs();
    assert!(before.len() >= 3, "{first}: {before:?}");
    // an edit on page 1: every rung is written again
    id += 1;
    let o = compile(&mut c, &mut view, &edit_in(id, &main, "Start", "Early "));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let second = wait_saved(&notes);
    let main1 = std::fs::read_to_string(proj.join("main.tex")).unwrap();
    // the rung files as another host left them: those of before the edit
    let mut foreign = vec![];
    for (p, b) in &before {
        if std::fs::read(p).is_ok_and(|now| now != *b) {
            std::fs::write(p, b).unwrap();
            foreign.push((p.clone(), b.clone()));
        }
    }
    assert!(
        !foreign.is_empty(),
        "the edit wrote no rung again: {second}"
    );
    // a late edit: the save keeps the rungs before it, and writes over the
    // last of them
    id += 1;
    let o = compile(&mut c, &mut view, &edit_in(id, &main1, "Part 6", "Late "));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let third = wait_saved(&notes);
    let _ = c.bye();
    drop(host);
    let stale: Vec<_> = foreign
        .iter()
        .filter(|(p, b)| std::fs::read(p).is_ok_and(|now| now == *b))
        .map(|(p, _)| p.display().to_string())
        .collect();
    assert!(
        stale.is_empty(),
        "rungs stacked over files this host did not store: {stale:?} ({third})"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane REOPEN: after an edit, the host's next idle save keeps the ladder's
/// rungs before the edited page (their checkpoints are still the run's) and
/// writes only those after, over the last that stays; a reopen from that
/// ladder, and an edit after it, equal scratch compiles. Between the saves
/// the host holds no rung's header (lane mem-1): the second save reads the
/// header of the rung it writes over from the files.
#[test]
fn an_idle_save_after_an_edit_rewrites_only_the_rungs_after_it() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1-ladder-keep");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    for d in [&proj, &out, &cache] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let rungs = || -> Vec<(String, std::time::SystemTime)> {
        let mut v: Vec<_> = std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".s1r"))
            .map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                (n, e.metadata().unwrap().modified().unwrap())
            })
            .collect();
        v.sort();
        v
    };
    let page_of = |n: &str| n.rsplit("s1r").next().unwrap().parse::<usize>().unwrap();
    let edit_in = |id: i64, text: &str, part: &str, ins: &str| {
        let key = format!("\\section{{{part}}}\n\n");
        let at = text.find(&key).unwrap() + key.len();
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: ins.into(),
        }];
        r
    };
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_LADDER", "3"),
        ("FLASHTEX_MEMSTAT", "1"),
    ];
    // (the ladder's line, then S₁'s)
    let wait_saved_both = |notes: &std::sync::mpsc::Receiver<String>| -> (String, String) {
        let deadline = Instant::now() + Duration::from_secs(600);
        let mut ladder = None;
        while Instant::now() < deadline {
            match notes.recv_timeout(Duration::from_millis(200)) {
                Ok(l) if l.contains("\"saved_ladder\"") => ladder = Some(l),
                Ok(l) if l.contains("\"saved_s1\"") || l.contains("\"no_s1\"") => {
                    if let Some(x) = ladder.take() {
                        return (x, l);
                    }
                }
                _ => {}
            }
        }
        panic!("no ladder saved");
    };
    let wait_saved = |notes: &std::sync::mpsc::Receiver<String>| wait_saved_both(notes).0;
    let (tx, notes) = std::sync::mpsc::channel();
    let host = start_host_lines("s1lk", &env, Some(tx));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
    let first = wait_saved(&notes);
    let before = rungs();
    assert!(before.len() >= 4, "{first}: {before:?}");
    // an edit late in the document: the rungs before it stay
    id += 1;
    let o = compile(&mut c, &mut view, &edit_in(id, &main, "Part 6", "Late "));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    // (lane mem-1: between saves the host holds no rung's header; the save
    // below reads the one it writes over from the files)
    assert_eq!(
        o.done.get("mem").and_then(|m| m.int_field("ladder_heads")),
        Some(0),
        "{}",
        o.done
    );
    // (a run with no restart page would pass the check below trivially)
    let rp = o
        .done
        .int_field("restart_page")
        .unwrap_or_else(|| panic!("no restart page: {}", o.done)) as usize;
    let second = wait_saved(&notes);
    let after = rungs();
    let _ = c.bye();
    drop(host);
    let kept: Vec<_> = before
        .iter()
        .filter(|(n, t)| after.iter().any(|(m, u)| m == n && u == t))
        .collect();
    assert!(!kept.is_empty(), "nothing kept: {second}, restart {rp}");
    assert!(
        kept.iter().all(|(n, _)| page_of(n) <= rp.max(1)),
        "a rung after the restart page {rp} kept: {kept:?}"
    );
    assert!(kept.len() < after.len(), "nothing written again: {second}");
    eprintln!(
        "ladder save at the open: {first}; after the edit (restart page {rp}): {second}; kept {} of {}",
        kept.len(),
        after.len()
    );
    // a reopen from the mixed ladder, then an edit: as scratch
    let main2 = std::fs::read_to_string(proj.join("main.tex")).unwrap();
    let (tx, notes) = std::sync::mpsc::channel();
    let host = start_host_lines("s1lk2", &env, Some(tx));
    let scratch = start_host("s1lks");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    assert!(o.done.get("s1_error").is_none(), "{}", o.done);
    assert!(o.done.int_field("s1_pages").is_some(), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "k0");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the reopen",
    );
    // Lane REOPEN-2: the idle save after the reopen keeps the rungs it
    // loaded (no edit reached them; its fills typeset them again as they
    // were) and S₁, and writes none
    let (third, third_s1) = wait_saved_both(&notes);
    assert!(third.contains("\"written\":0"), "{third}");
    assert!(third_s1.contains("\"kept\":true"), "{third_s1}");
    assert_eq!(rungs(), after, "{third}");
    let o = compile(&mut c, &mut view, &edit_in(2, &main2, "Part 3", "Tiny "));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "k1");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "the edit",
    );
    // (a run with no restart page would pass the check below trivially)
    let rp = o
        .done
        .int_field("restart_page")
        .unwrap_or_else(|| panic!("no restart page: {}", o.done)) as usize;
    let fourth = wait_saved(&notes);
    let _ = c.bye();
    drop(host);
    let last = rungs();
    assert!(
        last.iter()
            .filter(|(n, t)| after.iter().any(|(m, u)| m == n && u == t))
            .all(|(n, _)| page_of(n) <= rp.max(1)),
        "a rung after the restart page {rp} kept: {fourth}"
    );
    // and a reopen from what it kept and wrote, then an edit: as scratch
    let main3 = std::fs::read_to_string(proj.join("main.tex")).unwrap();
    let host = start_host_env("s1lk3", &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &r);
    assert!(o.done.get("s1_error").is_none(), "{}", o.done);
    // (from its last rung: every rung held, those another process stored
    // and those this one stored over them)
    let top = last.iter().map(|(n, _)| page_of(n)).max().unwrap();
    assert_eq!(o.done.int_field("s1_pages"), Some(top as i64), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "k2");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the third open",
    );
    let o = compile(&mut c, &mut view, &edit_in(2, &main3, "Part 5", "Small "));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "k3");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the edit after the third open",
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// The S₀/S₁ cache (`--s0-cache`) is pruned: a host prunes it in the
/// background once it has opened its first document, least recently used
/// first, to the performance mode's cap (`FLASHTEX_S0_CACHE_CAP` here).
/// Another project's pair goes together; the open project's files, and
/// anything not named as the cache names its files, stay.
#[test]
fn the_s0_cache_is_pruned_least_recently_used_first() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s0-prune");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    for d in [&proj, &out, &cache] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(proj.join("main.tex"), article(1)).unwrap();
    let day = Duration::from_secs(86_400);
    let now = std::time::SystemTime::now();
    let fake = |name: &str, kb: usize, age: Duration| {
        let p = cache.join(name);
        std::fs::write(&p, vec![7u8; kb << 10]).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(now - age)
            .unwrap();
        p
    };
    let h = |c: char| c.to_string().repeat(32);
    // (oldest first: one S₀ alone, a pair, a newer S₀; 1.8 MB in all, over
    // the 1 MB cap until the first two go)
    let old1 = fake(&format!("{}.s0", h('a')), 600, 4 * day);
    let old2 = [
        fake(&format!("{}.s0", h('b')), 300, 3 * day),
        fake(&format!("{}.s1", h('b')), 300, 3 * day),
    ];
    let newer = fake(&format!("{}.s0", h('c')), 600, day);
    let kept = [
        fake("notes.s0", 600, 9 * day),
        fake(&format!("{}.txt", h('d')), 600, 9 * day),
        fake(&format!("{}.s0.123.456.0.tmp", h('e')), 600, 9 * day),
    ];
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S0_CACHE_CAP", "1000000"),
    ];
    let host = start_host_env("pr", &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let deadline = Instant::now() + Duration::from_secs(120);
    let gone = || !old1.exists() && old2.iter().all(|p| !p.exists());
    while !gone() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(gone(), "the least recently used files were not pruned");
    for p in &kept {
        assert!(
            p.exists(),
            "{} is not the cache's, and was removed",
            p.display()
        );
    }
    // the current project's S₀, saved after the compile
    let own_s0 = || {
        std::fs::read_dir(&cache)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "s0") && *p != newer && !kept.contains(p))
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    while own_s0().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let own = own_s0().expect("the current project's S0 was not saved");
    let _ = c.bye();
    drop(host);
    // A second host for the project prunes again: the newer S₀ goes, and
    // the project's own (the cache's largest file, over the cap alone)
    // stays while the project is open.
    let host = start_host_env("pr2", &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let deadline = Instant::now() + Duration::from_secs(120);
    while newer.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!newer.exists(), "the newer S0 was not pruned");
    assert!(own.exists(), "the open project's S0 was pruned");
    for p in &kept {
        assert!(
            p.exists(),
            "{} is not the cache's, and was removed",
            p.display()
        );
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

// ---------------------------------------------------------------------------
// Lane TEST-GAPS: host/server.rs's error and cancellation paths that the CI
// coverage run (coverage-engine.yml, 2026-11-01) found untaken.
// ---------------------------------------------------------------------------

/// A raw connection to the host: frames written and read by hand.
fn raw_connect(sock: &Path) -> std::os::unix::net::UnixStream {
    std::os::unix::net::UnixStream::connect(sock).unwrap()
}

fn raw_hello(major: i64) -> Vec<u8> {
    format!(
        "{{\"protocol\":\"{}\",\"version\":[{major},{}]}}",
        flashtex_display_list::PROTOCOL,
        flashtex_display_list::LATEST_MINOR
    )
    .into_bytes()
}

/// The next frame, decoded as JSON (`Null`: a binary one, PAGE or FONT).
fn raw_read(s: &mut std::os::unix::net::UnixStream) -> (u8, Json) {
    let (k, body) = flashtex_display_list::frame::read_frame(s)
        .unwrap()
        .expect("the host closed the connection");
    let j = std::str::from_utf8(&body)
        .ok()
        .and_then(|t| Json::parse(t).ok())
        .unwrap_or(Json::Null);
    (k, j)
}

/// `server::connection`'s refusals: a first frame that is not HELLO
/// ("expected HELLO"), a HELLO of another major version ("this host
/// speaks ..."), each an ERROR before the host closes the connection; and
/// a COMPILE whose body is not JSON ("COMPILE is not JSON"), after which
/// the connection goes on to a compile that runs.
#[test]
fn a_connection_refuses_a_bad_hello_and_a_compile_that_is_not_json() {
    use flashtex_display_list::frame::write_frame;
    use flashtex_display_list::kind;
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("proto");
    // (a) COMPILE first
    let mut s = raw_connect(&host.1);
    write_frame(&mut s, kind::COMPILE, b"{}").unwrap();
    let (k, j) = raw_read(&mut s);
    assert_eq!(k, kind::ERROR, "{j}");
    assert_eq!(j.str_field("message"), Some("expected HELLO"), "{j}");
    // (b) another major version
    let mut s = raw_connect(&host.1);
    write_frame(&mut s, kind::C_HELLO, &raw_hello(99)).unwrap();
    let (k, j) = raw_read(&mut s);
    assert_eq!(k, kind::ERROR, "{j}");
    assert_eq!(j.str_field("code"), Some("version"), "{j}");
    assert!(
        j.str_field("message")
            .is_some_and(|m| m.starts_with("this host speaks")),
        "{j}"
    );
    // (c) a COMPILE that is not JSON, then one that is
    let mut s = raw_connect(&host.1);
    write_frame(
        &mut s,
        kind::C_HELLO,
        &raw_hello(flashtex_display_list::VERSION_MAJOR as i64),
    )
    .unwrap();
    assert_eq!(raw_read(&mut s).0, kind::HELLO);
    write_frame(&mut s, kind::COMPILE, b"{not json").unwrap();
    let (k, j) = raw_read(&mut s);
    assert_eq!(k, kind::ERROR, "{j}");
    assert_eq!(j.str_field("message"), Some("COMPILE is not JSON"), "{j}");
    let base = common::fresh_dir("flashtex-host-proto");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(proj.join("main.tex"), article(1)).unwrap();
    let r = req(1, &proj, &out, "main.tex");
    write_frame(&mut s, kind::COMPILE, r.to_json().to_string().as_bytes()).unwrap();
    let done = loop {
        let (k, j) = raw_read(&mut s);
        if k == kind::DONE {
            break j;
        }
        assert_ne!(k, kind::ERROR, "{j}");
    };
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// An export (`server::start_export`) of a document with an error: DONE's
/// status is "error", and the DIAGNOSTIC names the error the oracle's log
/// has (TeX Live's pdflatex on the same file: its message and `l.N`).
#[test]
fn an_export_with_an_error_reports_it_as_pdflatex_does() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-xerr");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, oracle) = (base.join("proj"), base.join("out"), base.join("oracle"));
    for d in [&proj, &out, &oracle] {
        std::fs::create_dir_all(d).unwrap();
    }
    let doc = article(2).replacen(
        "\\begin{document}\n",
        "\\begin{document}\nA sentence, then \\undefinedmacro here.\n",
        1,
    );
    std::fs::write(proj.join("main.tex"), &doc).unwrap();
    std::fs::write(oracle.join("main.tex"), &doc).unwrap();
    // the oracle: its first error's message and line
    let bin = find_texlive_bin().unwrap();
    let _ = Command::new(bin.join("pdflatex"))
        .args(["-interaction=nonstopmode", "main.tex"])
        .current_dir(&oracle)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    let log = std::fs::read_to_string(oracle.join("main.log")).unwrap();
    let mut lines = log.lines().skip_while(|l| !l.starts_with("! "));
    let message = lines.next().expect("the oracle reports an error")[2..].to_string();
    let line: i64 = lines
        .find_map(|l| l.strip_prefix("l.")?.split(' ').next()?.parse().ok())
        .expect("the oracle's l.N");
    let host = start_host("xerr");
    let mut c = Client::connect(&host.1).unwrap();
    let mut r = CompileRequest::new(1, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out.to_str().unwrap().into());
    r.export = true;
    c.compile(&r).unwrap();
    let mut diags = vec![];
    let done = loop {
        match c
            .next_event()
            .unwrap()
            .expect("the host closed the connection")
        {
            Event::Diagnostic(d) => diags.push(d),
            Event::Done(d) => break d,
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    };
    assert_eq!(done.str_field("status"), Some("error"), "{done}");
    assert!(
        diags
            .iter()
            .any(|d| d.str_field("severity") == Some("error")
                && d.str_field("message")
                    .is_some_and(|m| m.contains(message.trim_end_matches('.')))
                && d.int_field("line") == Some(line)),
        "no diagnostic for the oracle's {message:?} at l.{line}: {diags:?}"
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// A CANCEL of a running export (`server::connection`, `ExportRun::cancel`)
/// ends it: DONE's status is "cancelled", and the connection goes on to a
/// compile that runs.
#[test]
fn a_cancelled_export_says_so_and_the_connection_goes_on() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-xcancel");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(proj.join("main.tex"), article(400)).unwrap();
    let host = start_host("xcancel");
    let mut c = Client::connect(&host.1).unwrap();
    let mut r = CompileRequest::new(1, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out.to_str().unwrap().into());
    r.export = true;
    c.compile(&r).unwrap();
    let done = loop {
        match c
            .next_event()
            .unwrap()
            .expect("the host closed the connection")
        {
            Event::Started(_) => c.cancel(1).unwrap(),
            Event::Done(d) => break d,
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    };
    // (CANCEL follows STARTED's COMPILE in order, so it cannot precede the
    // export; but a reader stalled for the whole export sees it finish
    // first: not a failure of cancelling, review of #2019)
    if done.str_field("status") == Some("ok") {
        eprintln!("skipped: the export finished before the CANCEL was read ({done})");
    } else {
        assert_eq!(done.str_field("status"), Some("cancelled"), "{done}");
    }
    let mut view = View::default();
    std::fs::write(proj.join("main.tex"), article(1)).unwrap();
    let o = compile(&mut c, &mut view, &req(2, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Every page of `view` draws at least one form.
fn every_page_draws_a_form(view: &View, proj: &Path, out: &Path, what: &str) {
    for i in 0..view.count as u32 {
        assert!(
            !resolve(view, i, proj, out).forms.is_empty(),
            "{what}: page {i} draws no form"
        );
    }
}

/// Lane TEST-GAPS: forms (`\pdfxform`) through the resident host
/// (`host::resident::emit`'s and `deliver`'s form paths, never taken under
/// the CI coverage run; and the tests' views ignored FORM, so a stale form
/// went unnoticed). A form made on the first page, drawn on every page,
/// and its content edited: after each compile every page and every form it
/// draws equals a scratch compile's. Then a second connection to the same
/// document gets the kept pages from the cache, with their forms.
#[test]
fn an_edited_form_drawn_on_every_page_equals_a_scratch_compile() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let doc = |logo: &str| -> String {
        let mut s = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\
             \\setbox0\\hbox{{\\bfseries Logo {logo}}}\\immediate\\pdfxform0\n\
             \\edef\\logo{{\\the\\pdflastxform}}\n"
        );
        for i in 0..60 {
            s.push_str(&format!(
                "Paragraph {i} with the logo \\pdfrefxform\\logo{{}} and enough text to \
                 fill a few lines of the page so that the document ships several pages.\n\n"
            ));
        }
        s.push_str("\\end{document}\n");
        s
    };
    let base = common::fresh_dir("flashtex-host-forms");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(proj.join("main.tex"), doc("alpha")).unwrap();
    let host = start_host("forms");
    let scratch = start_host("formss");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for (k, logo) in ["alpha", "alpha", "omega", "omega", "alpha"]
        .iter()
        .enumerate()
    {
        std::fs::write(proj.join("main.tex"), doc(logo)).unwrap();
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        assert!(view.count >= 3, "{} pages", view.count);
        assert!(!view.forms.is_empty(), "compile {k}: no FORM sent");
        // (each page draws the logo: if emission dropped every form draw,
        // the scratch side would lose them too, review of #2019)
        every_page_draws_a_form(&view, &proj, &out, &format!("compile {k}"));
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("f{k}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            "main.tex",
            &format!("compile {k}, logo {logo}"),
        );
    }
    // a second client of the same document: the pages from the cache,
    // with the forms they draw
    let mut c2 = Client::connect(&host.1).unwrap();
    let mut v2 = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.incremental = true;
    let o = compile(&mut c2, &mut v2, &r);
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    every_page_draws_a_form(&v2, &proj, &out, "a second connection");
    let (p2, o2) = snapshot(&base, &proj, &out, "fsecond");
    compare_with_scratch(
        &scratch.1,
        &v2,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "a second connection",
    );
    let _ = c.bye();
    let _ = c2.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// The page typed on comes first, before the cached pages below it that the
/// client lacks (`host::resident::emit`; spec §6.4). Two clients share a
/// document: the first one's edit changes the first page, and the second
/// then types on the last. Its compile used to send it the first page before
/// the one it typed on. A keystroke that stops a pass which ships a page
/// just then met the same (the stopped pass does not send it), so
/// `a_key_during_the_tools_follow_up_abandons_it_and_gets_its_page_first`
/// (tests/host_tools.rs) failed now and then.
#[test]
fn the_edited_page_comes_before_earlier_pages_the_client_lacks() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-edited-first");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let text = article(12);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let host = start_host("edited-first");
    let scratch = start_host("edited-firsts");
    let (mut a, mut b) = (
        Client::connect(&host.1).unwrap(),
        Client::connect(&host.1).unwrap(),
    );
    let (mut va, mut vb) = (View::default(), View::default());
    let mut id = 0;
    let mut r = |edits: Vec<Edit>| {
        id += 1;
        let mut r = req(id, &proj, &out, "main.tex");
        r.incremental = true;
        r.edits = edits;
        r
    };
    for _ in 0..3 {
        let o = compile(&mut a, &mut va, &r(vec![]));
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    }
    compile(&mut b, &mut vb, &r(vec![]));
    let type_at = |at: usize| Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete: 0,
        insert: "q".into(),
    };
    // (inside the first word of the first and of the last paragraph)
    let first = text.find("Start}\n\n").unwrap() + "Start}\n\n".len() + 1;
    let last = text.rfind(".\n\n").unwrap();
    let last = text[..last].rfind("\n\n").unwrap() + 3;
    compile(&mut a, &mut va, &r(vec![type_at(first)]));
    let o = compile(&mut b, &mut vb, &r(vec![type_at(last + 1)]));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let (sent, count) = (&o.order, vb.count as u32);
    assert!(count >= 8, "{count} pages");
    assert!(
        sent.first().is_some_and(|&f| f + 4 >= count),
        "of {count} pages, not the edited page first: {sent:?}"
    );
    assert!(
        sent.contains(&0),
        "the page the other client changed was not sent: {sent:?}"
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "second");
    compare_with_scratch(
        &scratch.1,
        &vb,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "the second client",
    );
    let _ = a.bye();
    let _ = b.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Typing in the paragraph that starts a page, with the page above it at the
/// top of the window: TeX breaks the page once it has read that paragraph, so
/// the page above is shipped again, unchanged, and then the page typed on.
/// The run used to stop at the first (the page asked for), and `finish`
/// compared every file again before the second.
#[test]
fn the_edited_page_follows_the_unchanged_page_asked_for_without_a_stop() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-page-above");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    // Ten paragraphs of one line a page: line 51 starts page index 5.
    let mut text = String::from(
        "\\documentclass{article}\n\\textheight=120pt \\topskip=10pt \\parskip=0pt\n\\begin{document}\n",
    );
    for i in 1..=120 {
        text += &format!("Line {i} of the document.\n\n");
    }
    text += "\\end{document}\n";
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let host = start_host("page-above");
    let scratch = start_host("page-aboves");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(4);
    compile(&mut c, &mut view, &r);
    assert_eq!(view.count, 12);
    for id in 2..5 {
        let at = text.find("Line 51").unwrap() + "Line 51".len();
        text.insert(at, 'q');
        r.id = id;
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: "q".into(),
        }];
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("mode"), Some("incremental"), "{}", o.done);
        assert_eq!(o.order[..2], [4, 5], "{}", o.done);
        assert_eq!(
            o.done.get("viewport_ms"),
            Some(&Json::Null),
            "stopped at the unchanged page: {}",
            o.done
        );
    }
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let (p2, o2) = snapshot(&base, &proj, &out, "typed");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "typed",
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// LaTeX's maths fonts for a size (`\mv@normal`, `\mv@bold`) are remembered
/// (BOX-MEMO.md §22): a key on a page of `\text`s takes them from the last
/// one, and each page has the fonts a scratch compile gives it where the
/// maths version, the size or the font's declaration changed between calls.
/// Whole environments are not remembered here (§23): a display put back whole
/// asks for no fonts.
#[test]
fn remembered_maths_fonts_are_the_ones_in_force() {
    maths_fonts_equal_scratch("maths-fonts", &[("FLASHTEX_BOXMEMO_SPANS", "")], true);
}

/// The same pages with the displays themselves put back, as they are for a user.
#[test]
fn displays_put_back_have_the_maths_fonts_in_force() {
    maths_fonts_equal_scratch("maths-displays", &[], false);
}

/// Two keys on each page of a document whose pages differ in their maths
/// fonts: each page equals a scratch compile's. With `counted`, the second key
/// takes the fonts from the first.
fn maths_fonts_equal_scratch(tag: &str, env: &[(&str, &str)], counted: bool) {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir(&format!("flashtex-host-{tag}"));
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let rows = "\\begin{align*} x &= y && \\text{since $a=b^{2}$} \\\\ z &= w && \\text{and $c^{x}$}\\end{align*}\n";
    let small = "{\\fontsize{14}{17}\\selectfont Large $u$ and $\\text{$v$}$ here.\\par}\n";
    let text = format!(
        "\\documentclass{{article}}\n\\usepackage{{amsmath}}\n\\begin{{document}}\n\
         Page one.\n{rows}{small}{rows}\\newpage\n\
         \\boldmath Page two.\n{rows}{small}{rows}\\unboldmath\\newpage\n\
         \\makeatletter\\expandafter\\let\\csname OML/cmm/m/it/7\\endcsname\\@undefined\\makeatother\n\
         \\DeclareFontShape{{OML}}{{cmm}}{{m}}{{it}}{{<->cmmi5}}{{}}\n\
         Page three.\n{rows}{small}{rows}\\end{{document}}\n"
    );
    let mut text = text;
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let host = start_host_env(tag, env);
    let scratch = start_host(&format!("{tag}s"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    compile(&mut c, &mut view, &r);
    // (two keys a page: the first records what the second replays)
    for (page, name) in ["one", "two", "three", "one"].iter().enumerate() {
        let mut before = 0;
        for key in 0..2 {
            let at = text.find(&format!("Page {name}")).unwrap() + "Page ".len() + name.len();
            text.insert(at, 'q');
            r.id += 1;
            r.edits = vec![Edit {
                path: "main.tex".into(),
                offset: at as u64,
                delete: 0,
                insert: "q".into(),
            }];
            let o = compile(&mut c, &mut view, &r);
            assert_eq!(o.done.str_field("mode"), Some("incremental"), "{}", o.done);
            // (four changes of size a `\text`, each row typeset twice)
            assert!(
                !counted || key == 0 || boxmemo_hits(&o.done) - before >= 32,
                "page {name}: the maths fonts were made again: {}",
                o.done
            );
            before = boxmemo_hits(&o.done);
        }
        std::fs::write(proj.join("main.tex"), &text).unwrap();
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("k{page}"));
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", name);
    }
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// A `COMPILE` the host may refuse: the ERROR it sent, or the DONE of the
/// compile it ran (its pages not kept).
fn compile_or_error(c: &mut Client, r: &CompileRequest) -> Result<Json, Json> {
    c.compile(r).unwrap();
    loop {
        match c
            .next_event()
            .unwrap()
            .expect("the host closed the connection")
        {
            Event::Error(e) => return Err(e),
            Event::Done(d) => return Ok(d),
            _ => {}
        }
    }
}

/// Lane TEST-GAPS: a preamble edit after a reopen from S₁ (`incr::
/// Session::compile_pass`): S₀'s key fails, and with no checkpoint before
/// S₀ and no history before S₁ the compile runs from the format (`mode`
/// cold, `cold_reason` naming the file). Its pages, the PDF and the log
/// equal a scratch compile's.
#[test]
fn a_preamble_edit_after_a_reopen_from_s1_runs_cold() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1p");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store(&proj, &out, &cache, "s1pa");
    let env = [
        ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
        ("FLASHTEX_S1_FILL", "off"),
    ];
    let host = start_host_env("s1pb", &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    let o = compile(&mut c, &mut view, &r);
    assert!(
        o.done.int_field("s1_pages").is_some(),
        "S1 not used: {}",
        o.done
    );
    let at = main.find("\\begin{document}").unwrap();
    let mut r = req(2, &proj, &out, "main.tex");
    r.viewport = Some(S1_VIEW);
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete: 0,
        insert: "\\newcommand\\gapsx{x}\n".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("mode"), Some("cold"), "{}", o.done);
    let why = o.done.str_field("cold_reason").unwrap_or_default();
    assert!(
        why.contains("main.tex"),
        "cold for another reason: {}",
        o.done
    );
    for id in 3..8 {
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        if compile(&mut c, &mut view, &r).done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let (p2, o2) = snapshot(&base, &proj, &out, "s1px");
    let scratch = start_host("s1ps");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "a preamble edit after S1",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane TEST-GAPS: `host::server::Job::parse`'s refusals: a root that is
/// not an absolute directory, a main file outside it or missing, a format
/// given as a path. Each is an ERROR naming it, the connection goes on,
/// and a valid compile after them runs.
#[test]
fn a_compile_of_a_bad_root_main_or_format_is_refused() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-job");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(proj.join("main.tex"), article(1)).unwrap();
    std::fs::write(base.join("outside.tex"), article(1)).unwrap();
    let host = start_host("job");
    let mut c = Client::connect(&host.1).unwrap();
    let rel = |id: i64, root: &str, main: &str| {
        let mut r = CompileRequest::new(id, root, main);
        r.output_dir = Some(out.to_str().unwrap().into());
        r
    };
    let proj_s = proj.to_str().unwrap();
    let mut fmt = rel(5, proj_s, "main.tex");
    fmt.format = "../pdflatex".into();
    let cases = [
        (
            "a relative root",
            rel(1, "proj", "main.tex"),
            "root proj is not an absolute directory".to_string(),
        ),
        (
            "a root that is a file",
            rel(2, proj.join("main.tex").to_str().unwrap(), "main.tex"),
            format!(
                "root {} is not an absolute directory",
                proj.join("main.tex").display()
            ),
        ),
        (
            "a main file outside the root",
            rel(3, proj_s, "../outside.tex"),
            "main must be a path inside root".to_string(),
        ),
        (
            "a missing main file",
            rel(4, proj_s, "missing.tex"),
            "missing.tex does not exist in root".to_string(),
        ),
        (
            "a format path",
            fmt,
            "format is a name, not a path".to_string(),
        ),
    ];
    for (what, r, why) in cases {
        let e = compile_or_error(&mut c, &r)
            .map(|d| d.to_string())
            .expect_err(what)
            .to_string();
        assert!(e.contains(&why), "{what}: {e}");
    }
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(6, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane TEST-GAPS: `host::resident::apply_changes`'s refusals. A buffer
/// whose path leaves the project (`..`, absolute) and an edit past the
/// file's end are refused with an ERROR that names them, and nothing is
/// written; the next compile, with a valid edit, equals a scratch compile.
#[test]
fn buffers_and_edits_outside_the_project_or_the_file_are_refused() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-apply");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = article(3);
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    let host = start_host("apply");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let outside = base.join("escape.tex");
    let abs = outside.to_str().unwrap().to_string();
    // (what, the buffers, the edits, the refusal)
    type Case = (&'static str, Vec<(String, String)>, Vec<Edit>, String);
    let cases: [Case; 3] = [
        (
            "a buffer in the parent directory",
            vec![("../escape.tex".into(), "x".into())],
            vec![],
            "../escape.tex: a path inside root".into(),
        ),
        (
            "a buffer at an absolute path",
            vec![(abs.clone(), "x".into())],
            vec![],
            format!("{abs}: a path inside root"),
        ),
        (
            "an edit past the file's end",
            vec![],
            vec![Edit {
                path: "main.tex".into(),
                offset: main.len() as u64,
                delete: 1,
                insert: "x".into(),
            }],
            "main.tex: edit outside the file".into(),
        ),
    ];
    for (k, (what, buffers, edits, why)) in cases.into_iter().enumerate() {
        let mut r = req(2 + k as i64, &proj, &out, "main.tex");
        r.buffers = buffers;
        r.edits = edits;
        let e = compile_or_error(&mut c, &r)
            .map(|d| d.to_string())
            .expect_err(what)
            .to_string();
        assert!(e.contains(&why), "{what}: {e}");
        assert!(
            !outside.exists(),
            "{what}: a file outside the project was written"
        );
        assert_eq!(
            std::fs::read_to_string(proj.join("main.tex")).unwrap(),
            main,
            "{what}: main.tex changed"
        );
    }
    // a valid edit still applies, and equals a scratch compile
    let at = main.find("\\end{document}").unwrap() as u64;
    let mut r = req(9, &proj, &out, "main.tex");
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: at,
        delete: 0,
        insert: "An appended sentence.\n".into(),
    }];
    let d = compile(&mut c, &mut view, &r).done;
    assert_eq!(d.str_field("status"), Some("ok"), "{d}");
    assert!(
        std::fs::read_to_string(proj.join("main.tex"))
            .unwrap()
            .contains("An appended sentence."),
        "the edit was not applied"
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "applyx");
    let scratch = start_host("applys");
    compare_with_scratch(
        &scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", "the edit",
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// Lane TEST-GAPS: S₁'s save refusals (`incr::Session::prepare_s1`), which
/// the next DONE reports (`s1_save`). A host with an S₀ cache compiles the
/// document at `viewport` until nothing changes; `between` runs right after
/// (before the host is idle); once S₀ is stored and the host has been idle,
/// a compile's DONE says why no S₁ was stored, and none is. That compile's
/// pages equal a scratch compile's.
fn s1_refused(tag: &str, viewport: u32, between: &dyn Fn(&Path), why: &str) {
    let base = common::fresh_dir(&format!("flashtex-host-s1r-{tag}"));
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    let host = start_host_env(
        &format!("s1r{tag}"),
        &[("FLASHTEX_S0_CACHE", cache.to_str().unwrap())],
    );
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let at = |id: i64| {
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(viewport);
        r
    };
    for _ in 0..6 {
        id += 1;
        let o = compile(&mut c, &mut view, &at(id));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    between(&proj);
    let deadline = Instant::now() + Duration::from_secs(120);
    while !stored(&cache, "s0") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut said = None;
    while said.is_none() && Instant::now() < deadline {
        // (idle: the host tries S₁ 2 s after it stops keeping warm, 2 s
        // after the last request)
        std::thread::sleep(Duration::from_secs(7));
        id += 1;
        let o = compile(&mut c, &mut view, &at(id));
        said = o.done.get("s1_save").map(|s| s.to_string());
    }
    let said = said.unwrap_or_else(|| panic!("{tag}: no S1 save was tried"));
    assert!(said.contains(why), "{tag}: the save went otherwise: {said}");
    assert!(!stored(&cache, "s1"), "{tag}: an S1 was stored");
    let (p2, o2) = snapshot(&base, &proj, &out, &format!("s1r{tag}"));
    let scratch = start_host(&format!("s1rs{tag}"));
    compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", tag);
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_s1_save_near_the_document_start_is_refused() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    // (S₁ at least `S1_MIN_PAGES` = 4 pages in, `S1_MARGIN` = 2 before the
    // viewport)
    s1_refused("near", 5, &|_| {}, "the viewport is near the start");
}

#[test]
fn an_s1_save_after_an_input_changed_is_refused() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    // (side.tex changed after the last compile, before the host was idle:
    // the last run is not what the files now give)
    let edit = |proj: &Path| {
        let p = proj.join("side.tex");
        let t = std::fs::read_to_string(&p).unwrap();
        std::fs::write(&p, t.replace("A side file", "A side file, edited")).unwrap();
    };
    s1_refused("dirty", S1_VIEW, &edit, "the last run's inputs changed");
}

/// A stored S₁ is refused for a reopen at a viewport before it ("the
/// viewport is before S1", `host::s1::File::check`): the reopen runs from
/// S₀, and its pages, PDF and log equal a scratch compile's.
#[test]
fn a_reopen_at_a_viewport_before_s1_runs_from_s0() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1v");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(proj.join("main.tex"), &main).unwrap();
    std::fs::write(proj.join("side.tex"), &side).unwrap();
    s1_store(&proj, &out, &cache, "s1va");
    let host = start_host_env("s1vb", &[("FLASHTEX_S0_CACHE", cache.to_str().unwrap())]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    // (S₁ is at least 4 pages in, `S1_MIN_PAGES`)
    let mut r = req(1, &proj, &out, "main.tex");
    r.viewport = Some(2);
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("mode"), Some("open"), "{}", o.done);
    assert_eq!(o.done.int_field("s1_pages"), None, "S1 used: {}", o.done);
    let e = o.done.str_field("s1_error").unwrap_or_default();
    assert!(
        e.contains("the viewport is before S1"),
        "refused for another reason: {e:?}"
    );
    for id in 2..6 {
        let mut r = req(id, &proj, &out, "main.tex");
        r.viewport = Some(2);
        if compile(&mut c, &mut view, &r).done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let (p2, o2) = snapshot(&base, &proj, &out, "s1vx");
    let scratch = start_host("s1vs");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        "main.tex",
        "viewport 2",
    );
    let (pdf, log) = (
        std::fs::read(out.join("main.pdf")).unwrap(),
        std::fs::read(out.join("main.log")).unwrap(),
    );
    let _ = c.bye();
    drop(host);
    let (pdf0, log0) = s1_scratch_pdf_log(&proj, &out);
    assert!(pdf == pdf0, "the PDF differs from a scratch compile's");
    assert!(log == log0, "the log differs from a scratch compile's");
    let _ = std::fs::remove_dir_all(&base);
}

/// A run that ends in a pdfTeX fatal error (`pdftex_fail`: a CJK font at a
/// size with no glyph file, mktexpk failing) closes none of its files. A
/// run restored from a checkpoint writes its open outputs over the old
/// run's bytes and cuts them at their close, so its log kept the old run's
/// end after its own last line, unlike a scratch compile's (lane edit-fuzz:
/// unicode-accents, seed 100, shrunk to 4 steps; the last two compiles fail
/// so).
#[test]
fn a_fatal_pdftex_error_after_a_restore_leaves_no_old_end_in_the_log() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let steps = r#"
{"file":"main.tex","at":1319,"delete":0,"insert":"jz","wire":true}
{"file":"main.tex","at":1195,"delete":240,"insert":"","wire":false}
{"file":"main.tex","at":926,"delete":0,"insert":"\\InputIfFileExists{fzopt}{}{\\textit{(no option file)}}\n","wire":false}
{"file":"main.tex","at":1318,"delete":2,"insert":"","wire":true}
"#;
    let src = manifest.join("../../fixtures/real-world/unicode-accents");
    if let Err(e) = edit_fuzz::replay(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
}

/// A compile after one that stopped on a fatal error reads the files the
/// runs write as the last complete compile left them, not as the stopped run
/// cut them short (`incr::Paused::dead`): here the `.toc`, which
/// `\tableofcontents` opened and the stopped run never wrote. (Before, it
/// read the empty one, and a user's edit, which took the provisional pass
/// (#2897), kept the full contents page all the same; edit fuzz, lane
/// fuzz-3: cref-include, seed 3003.)
#[test]
fn an_edit_after_a_fatal_compile_reads_the_toc_it_found() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let src = common::fresh_dir("flashtex-toc-fatal");
    let body =
        "Some words of the section, enough of them to fill a few lines of text on the page. "
            .repeat(6);
    let mut t =
        String::from("\\documentclass{article}\n\\begin{document}\n\\tableofcontents\n\\newpage\n");
    for n in ["One", "Two", "Three"] {
        t += &format!("\\section{{{n}}}\n{body}\n\\newpage\n");
    }
    t += "\\end{document}\n";
    std::fs::write(src.join("main.tex"), &t).unwrap();
    // the `\end{document}` deleted (no legal `\end` found: fatal), then a
    // letter typed on page 4
    let end = t.find("\\end{document}").unwrap();
    let typed = t.rfind("Some words").unwrap() + 5;
    let steps = format!(
        "{{\"file\":\"main.tex\",\"at\":{end},\"delete\":14,\"insert\":\"\",\"wire\":true}}\n\
         {{\"file\":\"main.tex\",\"at\":{typed},\"delete\":0,\"insert\":\"x\",\"wire\":true}}\n"
    );
    let r = edit_fuzz::replay(&PdftexFuzz, &src, "main.tex", &steps);
    let _ = std::fs::remove_dir_all(&src);
    if let Err(e) = r {
        panic!("{e}");
    }
}

/// A provisional first pass that turns out to be the last one is marked so.
/// A label set at the end of the document and shown in every page's head is
/// changed; the first pass writes it to the `.aux`, and while the second one
/// is still on page 0 the change is undone. The undo's pass reads the `.aux`
/// as the last complete run did (it is provisional) and writes that one
/// back: no pass is due after it, and its pages are current. They stayed
/// stale, with `complete: false`, until the next compile. Undone once the
/// second pass has sent pages with the other label, one more pass sends
/// those again, and only then are they complete.
#[test]
fn a_provisional_pass_with_none_due_after_it_ends_complete() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-prov-none-due");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    // (the output inside the project, by the path the engine sees: beside
    // it, the undo goes on from the stopped pass)
    let base = std::fs::canonicalize(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("proj/out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let mut text = String::from(
        "\\documentclass{article}\n\\pagestyle{myheadings}\n\\markright{\\ref{last}}\n\\begin{document}\n",
    );
    // (page 0 takes a second or two: the time for the undo)
    for p in 0..40 {
        text += &format!("\\count255=0 \\loop\\ifnum\\count255<200000 \\advance\\count255 1 \\repeat Line {p}.\n\n");
    }
    for p in 0..60 {
        text += &format!("Paragraph {p}: {}\n\n", "some words of prose. ".repeat(45));
    }
    text +=
        "\\makeatletter\\def\\@currentlabel{first}\\makeatother\\label{last}\n\\end{document}\n";
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let label = text.find("{first}").unwrap() as u64 + 1;
    let (host, scratch) = (start_host("pn"), start_host("pns"));
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let right: HashMap<u32, [u8; 32]> = view.pages.iter().map(|(i, p)| (*i, p.hash)).collect();
    let end = right.len() as u32 - 1;
    assert!(end > 10, "{end} pages");
    let key = |id: i64, delete: u64, insert: &str| {
        let mut r = req(id, &proj, &out, "main.tex");
        r.edits = vec![Edit {
            path: "main.tex".into(),
            offset: label,
            delete,
            insert: insert.into(),
        }];
        r
    };
    // The page of the second pass after which the undo comes (`None`: before
    // any).
    for after in [None, Some(5)] {
        let (mut came, mut seen) = (false, vec![]);
        for _ in 0..8 {
            let (change, undo) = (id + 1, id + 2);
            id = undo;
            c.compile(&key(change, 0, "x")).unwrap();
            let mut sent = false;
            // (the pages the stopped second pass sent)
            let mut second = 0;
            let mut again = false;
            // (it was stopped in its second pass: the first wrote the `.aux`)
            let mut in_second = false;
            let mut cur = 0;
            let mut status = Json::Null;
            let done = loop {
                match c.next_event().unwrap().expect("host closed the connection") {
                    Event::Started(j) => cur = j.int_field("id").unwrap(),
                    Event::Font(f) => {
                        view.fonts.insert(f.id, f.key);
                    }
                    Event::Sources(s) => {
                        view.files.extend(s.files);
                        view.spans
                            .extend(s.spans.into_iter().map(|(i, f, l)| (i, (f, l))));
                    }
                    Event::Page(p) => {
                        let i = p.index;
                        view.page_fonts.insert(i, view.fonts.clone());
                        view.pages.insert(i, p);
                        if cur == change {
                            again |= i == 0;
                            second += u32::from(again);
                        }
                        let now = match after {
                            // the first pass's last page, and time for the second
                            // to start
                            None if cur == change && i == end && !again => {
                                std::thread::sleep(std::time::Duration::from_millis(300));
                                true
                            }
                            Some(n) => cur == change && again && i == n,
                            None => false,
                        };
                        if now && !sent {
                            sent = true;
                            c.compile(&key(undo, 1, "")).unwrap();
                        }
                    }
                    Event::Pages(j) => status = j,
                    Event::Done(d) if d.int_field("id") == Some(undo) => break d,
                    Event::Done(d) => {
                        in_second = d.str_field("status") == Some("cancelled")
                            && d.int_field("passes") == Some(2);
                        // (the undo's moment did not come)
                        if !sent {
                            sent = true;
                            c.compile(&key(undo, 1, "")).unwrap();
                        }
                    }
                    Event::Error(e) => panic!("host error: {e}"),
                    _ => {}
                }
            };
            view.count = done.int_field("pages").unwrap_or(0) as usize;
            let is = |j: &Json, k: &str| j.get(k).and_then(Json::as_bool) == Some(true);
            let what = format!("undone after {second} pages of the second pass: {status}, {done}");
            let wrong = right.iter().find(|(i, h)| view.pages[i].hash != **h);
            assert!(
                wrong.is_none() || !is(&status, "complete"),
                "page {wrong:?} is a stopped run's: {what}"
            );
            assert!(
                is(&status, "complete") && wrong.is_none(),
                "stale with no pass due: {what}"
            );
            // the case: the undo's pass was the only one
            let only = done.int_field("passes") == Some(1);
            if second == 0 && only {
                assert!(!is(&done, "provisional"), "{what}");
            }
            // (a save settles what was left)
            for _ in 0..3 {
                id += 1;
                let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
                if o.done.str_field("mode") == Some("unchanged") {
                    break;
                }
            }
            seen.push((in_second, second, only));
            if in_second && (second == 0) == after.is_none() && only == after.is_none() {
                came = true;
                break;
            }
        }
        assert!(came, "{after:?}: no undo came in time: {seen:?}");
        if after.is_none() {
            let (p2, o2) = snapshot(&base, &proj, &out, "none-due");
            compare_with_scratch(
                &scratch.1,
                &view,
                &proj,
                &out,
                &p2,
                &o2,
                "main.tex",
                "an undo, no pass due",
            );
        }
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A compile with nothing changed reports the status the kept run ended
/// with: a document with an error is still in error, as a run from scratch
/// says (`status`, `exit_code`). It said `ok` (edit fuzz, lane fuzz-3: the
/// third compile of a document whose `\\write18` files settle).
#[test]
fn an_unchanged_compile_of_a_document_with_an_error_says_error() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-unchanged-status");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(
        proj.join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\nSome text \\undefinedmacro here.\n\\end{document}\n",
    )
    .unwrap();
    let host = start_host("us");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut modes = vec![];
    for id in 1..=3 {
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        modes.push(o.done.str_field("mode").unwrap_or("?").to_string());
        assert_eq!(
            o.done.str_field("status"),
            Some("error"),
            "compile {id}: {}",
            o.done
        );
        assert_eq!(
            o.done.int_field("exit_code"),
            Some(1),
            "compile {id}: {}",
            o.done
        );
    }
    assert_eq!(
        modes.last().map(String::as_str),
        Some("unchanged"),
        "{modes:?}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// A compile stopped by the next one (typing), which is then continued
/// because the next one's change (a file saved on disk) comes after
/// everything the stopped run had read, must still equal a scratch
/// compile. The edit fuzz (`FLASHTEX_FUZZ_INTERLEAVE`, lane edit-fuzz) found
/// a book with `\includeonly` and inputs in subdirectories where #2633's
/// deferred mid-run thinning made step 18's continued compile skip chapter
/// one and keep the old `beta.tex`: page 2 drew a glyph from another font
/// number, and the log differed. Main passes it.
#[test]
fn a_continued_run_after_a_stop_equals_a_scratch_compile() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let steps = r#"
{"file":"chapters/two.tex","at":10,"delete":0,"insert":"hpw","wire":true}
{"revert":0}
{"revert":1}
{"write":[["fzfile1.tex","\\section{Added 1}\\label{fzadd1}\nA paragraph of an added file, with a reference to Section~\\ref{fzadd1} and some words to wrap.\n"]],"splices":[["chapters/two.tex",17,0,"\\input{fzfile1}\n"]]}
{"file":"chapters/two.tex","at":10,"delete":2,"insert":"","wire":true}
{"file":"chapters/two.tex","at":11,"delete":1,"insert":"","wire":false}
{"file":"main.tex","at":235,"delete":1,"insert":"","wire":true}
{"file":"main.tex","at":279,"delete":0,"insert":"e","wire":true}
{"file":"fzfile1.tex","at":32,"delete":0,"insert":"\\InputIfFileExists{fzopt}{}{\\textit{(no option file)}}\n","wire":true}
{"write":[["fzfile2.tex","\\section{Added 2}\\label{fzadd2}\nA paragraph of an added file, with a reference to Section~\\ref{fzadd1} and some words to wrap.\n"]],"splices":[["fzfile1.tex",87,0,"\\input{fzfile2}\n"]]}
{"file":"fzfile1.tex","at":87,"delete":0,"insert":"\\section{Fuzz 3}\\label{fz3}\n","wire":true}
{"file":"main.tex","at":340,"delete":1,"insert":"","wire":true}
{"file":"main.tex","at":302,"delete":1,"insert":"","wire":true}
{"write":[["fzfile1.tex",null]],"splices":[["chapters/two.tex",14,16,""]]}
{"file":"main.tex","at":318,"delete":0,"insert":"t","wire":false}
{"file":"main.tex","at":187,"delete":1,"insert":" ","wire":false}
{"file":"main.tex","at":83,"delete":0,"insert":"\\AtBeginDocument{\\small}\n","wire":true}
{"file":"chapters/sec/beta.tex","at":16,"delete":0,"insert":"x","wire":false}
"#;
    let src = manifest.join("tests/fuzz-fixtures/input-tree");
    if let Err(e) = edit_fuzz::replay_interleaved(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
}

/// A file saved while a compile runs, after that compile read it: S₀'s key
/// is taken after the run, and must key what the run read, not the disk
/// then. The edit fuzz (lane edit-fuzz, `atc4`) found article-twocolumn,
/// where a preamble line typed (step 3) and a line saved right after it
/// (step 4) while the first compile was still running left the next pass
/// restarting at S₀ with the old `\begin{document}` line in its lookahead
/// under a key of the new text: it read `ip}{4pt plus 1pt}` (the rest of
/// `\setlength{\parskip}...` from the old line's end), "Too many }'s",
/// and 3 pages against a scratch compile's 2.
#[test]
fn a_file_saved_while_a_compile_runs_is_keyed_as_the_run_read_it() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let steps = r#"
{"write":[["fzfile1.tex","\\section{Added 1}\\label{fzadd1}\nA paragraph of an added file, with a reference to Section~\\ref{fzadd1} and some words to wrap.\n"]],"splices":[["main.tex",1076,0,"\\input{fzfile1}\n"]]}
{"file":"fzfile1.tex","at":32,"delete":0,"insert":"See~\\ref{fz1} on page~\\pageref{fz1}.\n","wire":false}
{"file":"main.tex","at":453,"delete":0,"insert":"\\newcommand\\fuzzd{x}\n","wire":true}
{"file":"main.tex","at":474,"delete":0,"insert":"\\setlength{\\parskip}{4pt plus 1pt}\n","wire":false}
"#;
    let src = manifest.join("../../fixtures/real-world/article-twocolumn");
    if let Err(e) = edit_fuzz::replay_interleaved(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
}

/// A file saved just as a compile starts, after the host moved the spans
/// to the file as it saw it (`move_spans`) and before the engine compared
/// the files: the run reads the newer text, and the spans must follow it
/// (`displaylist::catch_up`), or the next compile's `move_spans` moves the
/// run's own spans a second time. The edit fuzz (lane edit-fuzz, `it73`)
/// found it on input-tree: step 19 typed in `chapters/one.tex`, step 20
/// saved a line inserted above it as step 19's compile began; page 2's span
/// of the new line said line 4 against a scratch compile's 3.
#[test]
fn spans_follow_a_file_saved_as_a_compile_starts() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let steps = r#"
{"file":"chapters/sec/beta.tex","at":0,"delete":29,"insert":"","wire":false}
{"write":[["fzfile1.tex","\\section{Added 1}\\label{fzadd1}\nA paragraph of an added file, with a reference to Section~\\ref{fzadd1} and some words to wrap.\n"]],"splices":[["chapters/sec/beta.tex",0,0,"\\input{fzfile1}\n"]]}
{"file":"chapters/sec/beta.tex","at":72,"delete":0,"insert":"ufs","wire":false}
{"revert":2}
{"file":"chapters/sec/beta.tex","at":38,"delete":1,"insert":"","wire":false}
{"file":"chapters/sec/beta.tex","at":0,"delete":0,"insert":"\\label{fz2}","wire":true}
{"revert":5}
{"file":"chapters/sec/beta.tex","at":31,"delete":0,"insert":"gi","wire":false}
{"file":"fzfile1.tex","at":40,"delete":0,"insert":"fqm","wire":true}
{"revert":0}
{"file":"chapters/two.tex","at":13,"delete":0,"insert":"\n","wire":true}
{"file":"main.tex","at":130,"delete":0,"insert":"\\label{fz3}","wire":true}
{"file":"main.tex","at":372,"delete":0,"insert":"te","wire":false}
{"file":"main.tex","at":175,"delete":1,"insert":" ","wire":true}
{"file":"chapters/three.tex","at":75,"delete":0,"insert":"\n","wire":true}
{"revert":14}
{"file":"chapters/three.tex","at":41,"delete":0,"insert":" sed adipiscing lorem amet","wire":false}
{"file":"chapters/three.tex","at":15,"delete":1,"insert":" ","wire":true}
{"file":"chapters/one.tex","at":90,"delete":0,"insert":"nue","wire":true}
{"file":"chapters/one.tex","at":41,"delete":0,"insert":"\\InputIfFileExists{fzopt}{}{\\textit{(no option file)}}\n","wire":false}
"#;
    let src = manifest.join("tests/fuzz-fixtures/input-tree");
    if let Err(e) = edit_fuzz::replay_interleaved(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
}

/// The same, the file saved being the one before the edit: the run finds
/// nothing changed, and the spans the host moved for the edit go back. The
/// edit fuzz found it on beamer-overlays (lane wrong-pages): the frames cut
/// and put back named lines further down by as many as were cut.
#[test]
fn spans_go_back_with_a_file_put_back_as_a_compile_starts() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let steps = r#"
{"file":"main.tex","at":1346,"delete":426,"insert":"","wire":true}
{"file":"main.tex","at":1346,"delete":0,"insert":"\n\n  This closing paragraph is on both slides.\n\\end{frame}\n\n% 2 slides: \\uncover keeps the space on slide 1; \\alert colours on slide 2.\n\\begin{frame}\n  \\frametitle{Uncover and alert}\n  The engine is \\alert<2>{incremental}: it keeps the layout of every\n  unchanged paragraph.\n\n  \\uncover<2->{This paragraph is invisible on the first slide but its space\n  is reserved, so the sentence below does not move between the two slides.}","wire":false}
"#;
    let src = manifest.join("../../fixtures/real-world/beamer-overlays");
    if let Err(e) = edit_fuzz::replay_interleaved(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
}

/// [`spans_into_the_engines_own_outputs_do_not_move`] for a file a tool
/// the run executes writes: a `\write18` makeindex, whose `.ind` beside
/// the sources the host kept as a user's text. The edit fuzz (lane
/// fuzz-2) found the index page's span at line 26 of `main.ind` against a
/// scratch compile's 22, in a document of imakeidx's. The fixture does by
/// hand what imakeidx does at `\printindex`, because CI's TeX Live has no
/// imakeidx; makeindex is the engine's own, in-process.
#[test]
fn spans_into_a_tools_output_do_not_move() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let steps = r#"
{"file":"part.tex","at":491,"delete":1243,"insert":"","wire":true}
{"revert":0}
{"file":"part.tex","at":368,"delete":0,"insert":"m","wire":false}
"#;
    let src = manifest.join("tests/fuzz-fixtures/makeindex-write18-tikz");
    if let Err(e) = edit_fuzz::replay_interleaved_in_place(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
    // and with an output directory of its own, where the `.ind` then is
    // (#2796)
    if let Err(e) = edit_fuzz::replay_interleaved(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
}

/// The output directory the project's own (the `.aux` and `.toc` beside
/// the sources, pdflatex's default): the engine's outputs are no user
/// texts, whose spans move with their lines (`move_spans`). The edit fuzz
/// (lane fuzz-2) found input-tree's contents page pointing at line 8 of a
/// 6-line `main.toc` against a scratch compile's line 2: the host kept the
/// `.toc` as a user's text, and its rewrite by the compiles themselves,
/// stopped ones among them, moved the spans the run had made from it.
#[test]
fn spans_into_the_engines_own_outputs_do_not_move() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let steps = r#"
{"file":"chapters/three.tex","at":0,"delete":0,"insert":"\\input{chapters/sec/alpha}\n","wire":true}
{"file":"chapters/three.tex","at":43,"delete":0,"insert":"\\input{chapters/sec/alpha}\n\\chapter{Three}\n","wire":true}
{"file":"chapters/sec/beta.tex","at":75,"delete":0,"insert":"}","wire":true}
{"file":"chapters/sec/beta.tex","at":50,"delete":0,"insert":"qr","wire":false}
{"file":"chapters/sec/beta.tex","at":82,"delete":0,"insert":"xy","wire":true}
"#;
    let src = manifest.join("tests/fuzz-fixtures/input-tree");
    if let Err(e) = edit_fuzz::replay_interleaved_in_place(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
}

/// A run stopped by the next compile goes on when that compile's change is
/// in a file the stopped run has not read yet (`incr::Session::compile`,
/// "nothing new"). `finish` then adds the file to what changed, so that the
/// convergence keeps none of the old run's pages that read it. But at a
/// checkpoint where the old run already had the file open, the input
/// stream test found no edit for it and passed equal offsets. The old run's
/// rest of the file was its old text. The edit fuzz (lane fuzz-2) found a
/// beamer document whose frames are `\input` at the end: a frame cut
/// short while a preamble edit's compile ran, and the continued compile
/// kept the old run's frame pages (20 pages, a scratch compile 18, with no
/// error from the cut frame).
#[test]
fn a_continued_run_keeps_no_old_page_of_a_file_changed_while_it_was_stopped() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let steps = r#"
{"file":"main.tex","at":216,"delete":1,"insert":"2","wire":false}
{"file":"main.tex","at":1055,"delete":1,"insert":"3","wire":true}
{"revert":1}
{"file":"main.tex","at":739,"delete":0,"insert":"}","wire":false}
{"file":"main.tex","at":60,"delete":0,"insert":"x","wire":false}
{"file":"main.tex","at":91,"delete":0,"insert":" adipiscing sed elit do elit do ipsum","wire":true}
{"file":"frames.tex","at":596,"delete":95,"insert":"","wire":true}
"#;
    let src = manifest.join("tests/fuzz-fixtures/beamer-tikz");
    if let Err(e) = edit_fuzz::replay_interleaved(&PdftexFuzz, &src, "main.tex", steps) {
        panic!("{e}");
    }
}

/// The pdfTeX host under the edit fuzz (`edit_fuzz`): a scratch compile is
/// a fresh host's, of a copy of the directory.
struct PdftexFuzz;

impl edit_fuzz::FuzzHost for PdftexFuzz {
    fn start(&self, tag: &str, _scratch: bool) -> (Box<dyn std::any::Any>, PathBuf) {
        let h = start_host(tag);
        let sock = h.1.clone();
        (Box::new(h), sock)
    }
    fn request(&self, id: i64, proj: &Path, out: &Path, main: &str) -> CompileRequest {
        let mut r = req(id, proj, out, main);
        fuzz_shell(&mut r);
        r
    }
    fn scratch(&self, proj: &Path, out: &Path, main: &str, tools: bool) -> CompileRequest {
        let mut r = CompileRequest::new(1, proj.to_str().unwrap(), main);
        r.output_dir = Some(out.to_str().unwrap().into());
        if tools {
            r.incremental = true;
            r.external_tools = Some("auto".into());
        }
        fuzz_shell(&mut r);
        r
    }
}

/// FLASHTEX_FUZZ_SHELL: the fuzz's compiles, both sides, with this
/// `shell_escape` (`on`: `\write18` runs any command).
fn fuzz_shell(r: &mut CompileRequest) {
    if let Ok(v) = std::env::var("FLASHTEX_FUZZ_SHELL") {
        r.shell_escape = v;
    }
}

/// Lane REOPEN: the pdfTeX host under the edit fuzz with a reopen: its
/// hosts store S₀, S₁ and an S₁ ladder (`FLASHTEX_S1_LADDER`: `ladder`, or
/// the host's default), every compile at page `viewport`, and the fuzz
/// reopens the document in a new host before its edits
/// (`edit_fuzz::FuzzHost::start_cached`).
struct PdftexReopenFuzz {
    ladder: Option<&'static str>,
    viewport: u32,
}

impl edit_fuzz::FuzzHost for PdftexReopenFuzz {
    fn start(&self, tag: &str, scratch: bool) -> (Box<dyn std::any::Any>, PathBuf) {
        PdftexFuzz.start(tag, scratch)
    }
    fn request(&self, id: i64, proj: &Path, out: &Path, main: &str) -> CompileRequest {
        let mut r = PdftexFuzz.request(id, proj, out, main);
        // (S₁ and the ladder are stored for a document with a viewport,
        // S₁ only a page or two before one past `incr::S1_MIN_PAGES`)
        r.viewport = Some(self.viewport);
        r
    }
    fn scratch(&self, proj: &Path, out: &Path, main: &str, tools: bool) -> CompileRequest {
        PdftexFuzz.scratch(proj, out, main, tools)
    }
    fn start_cached(&self, tag: &str, cache: &Path) -> Option<(Box<dyn std::any::Any>, PathBuf)> {
        // (FLASHTEX_FUZZ_LADDER: another spacing, `auto` or `off`)
        let ladder = std::env::var("FLASHTEX_FUZZ_LADDER").ok();
        let mut env = vec![("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
        env.extend(
            ladder
                .as_deref()
                .or(self.ladder)
                .map(|l| ("FLASHTEX_S1_LADDER", l)),
        );
        let h = start_host_env(tag, &env);
        let sock = h.1.clone();
        Some((Box::new(h), sock))
    }
    fn wants_s1(&self) -> bool {
        true
    }
}

/// Lane REOPEN: random edit sequences after a reopen from an S₁ ladder
/// against scratch compiles (`edit_fuzz`), on a 22-page article that reads
/// a side file (`s1_doc`, written as the fixture `s1-ladder`) and on two
/// real-world fixtures.
#[test]
fn random_edits_after_a_reopen_from_an_s1_ladder_equal_scratch_compiles() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let root = common::fresh_dir("flashtex-fuzz-s1l-docs");
    let doc = root.join("s1-ladder");
    std::fs::create_dir_all(&doc).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(doc.join("main.tex"), &main).unwrap();
    std::fs::write(doc.join("side.tex"), &side).unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    edit_fuzz::run(
        &PdftexReopenFuzz {
            ladder: Some("2"),
            viewport: 0,
        },
        &[root.clone(), manifest.join("../../fixtures/real-world")],
        &["s1-ladder", "hyperref-toc", "lecture-notes"],
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Lane REOPEN-3: [`random_edits_after_a_reopen_from_an_s1_ladder_equal_scratch_compiles`]
/// as the app reopens a short document: the host's own ladder setting
/// (`auto`), every compile at page 8, so that S₁ is stored (the other's
/// viewport 0 stores none) and, with it, the ladder `auto` stores for a
/// short document and its kept pages. On the 22-page article and on
/// fixtures whose preambles open the PDF (beamer, TikZ), which every reopen
/// refused S₁ for.
#[test]
fn random_edits_after_a_reopen_of_a_short_document_equal_scratch_compiles() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let root = common::fresh_dir("flashtex-fuzz-s1s-docs");
    let doc = root.join("s1-ladder");
    std::fs::create_dir_all(&doc).unwrap();
    let (main, side) = s1_doc();
    std::fs::write(doc.join("main.tex"), &main).unwrap();
    std::fs::write(doc.join("side.tex"), &side).unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    edit_fuzz::run(
        &PdftexReopenFuzz {
            ladder: None,
            viewport: 8,
        },
        &[root.clone(), manifest.join("tests/fuzz-fixtures")],
        &["s1-ladder", "beamer-tikz"],
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Lane TEST-GAPS: random edit sequences against scratch compiles
/// (`edit_fuzz`), on the parity fixtures and the fuzz's own
/// (tests/fuzz-fixtures: a `.bib` with natbib, makeindex with `\include`
/// and `\includeonly`, which run the external tools).
#[test]
fn random_edit_sequences_equal_scratch_compiles() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    edit_fuzz::run(
        &PdftexFuzz,
        &[
            manifest.join("../../fixtures/real-world"),
            manifest.join("tests/fuzz-fixtures"),
        ],
        &[
            "input-bibliography",
            "hyperref-toc",
            "beamer-overlays",
            "natbib-bib",
            "index-include",
        ],
    );
}

/// A replayed call's color stack must exist where it is replayed (BOX-MEMO).
/// `\pdfcolorstack <n>` checks `n` against the stacks `\pdfcolorstackinit`
/// made, which no key held: a draw call recorded while stack 1 existed was
/// replayed by the compile after an edit that took the stack away, which
/// pdfTeX answers with "Unknown color stack number 1" and stack 0; the
/// replay rebuilt the whatsit for stack 1, which the shipout then used.
#[test]
fn a_replayed_call_needs_its_color_stack() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-colstack");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let init = "\\pdfcolorstackinit page direct{0 g}";
    let text = format!(
        "\\documentclass{{article}}\n\
         \\edef\\stk{{{init}}}\n\
         \\def\\mk{{\\pdfcolorstack 1 push{{1 0 0 rg}}\\vrule width 2pt height 2pt\\pdfcolorstack 1 pop}}\n\
         \\begin{{document}}\n\
         Words before the calls. \\mbox{{\\mk}} and \\mbox{{\\mk}} then.\n\
         \\end{{document}}\n"
    );
    std::fs::write(proj.join(main), &text).unwrap();
    let env = [("FLASHTEX_BOXMEMO", "on"), ("FLASHTEX_BOXMEMO_NAMES", "mk")];
    let host = start_host_env("cs", &env);
    let scratch = start_host_env("css", &env);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..4 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let hits = |o: &Outcome| -> i64 {
        o.done
            .get("stages")
            .and_then(|s| s.get("boxmemo"))
            .and_then(|a| a.as_array())
            .and_then(|a| a.get(1).and_then(|n| n.as_i64()))
            .unwrap_or(0)
    };
    // edits on the calls' page: recorded in the first edit's window, then
    // replayed
    let at = text.find("before").unwrap() as u64;
    let mut replayed = 0;
    for k in 0..4 {
        id += 1;
        let mut r = req(id, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: at,
            delete: if k % 2 == 0 { 0 } else { 1 },
            insert: if k % 2 == 0 {
                "x".into()
            } else {
                String::new()
            },
        }];
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        replayed += hits(&o);
    }
    assert!(replayed > 0, "the calls were never replayed");
    // the stack goes: `\stk` keeps its meaning (`1`), so only the stack
    // count tells the states apart
    id += 1;
    let mut r = req(id, &proj, &out, main);
    r.edits = vec![Edit {
        path: main.into(),
        offset: text.find(init).unwrap() as u64,
        delete: init.len() as u64,
        insert: "1".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert!(o.done.str_field("status").is_some(), "{}", o.done);
    let (p2, o2) = snapshot(&base, &proj, &out, "cs");
    compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, "stack gone");
    let log = std::fs::read_to_string(out.join("main.log")).unwrap_or_default();
    assert!(
        log.contains("Unknown color stack number 1"),
        "the normal path's error is missing: {log}"
    );
    let _ = c.bye();
}

/// A run that ends without its PDF (a full disk: pdfTeX's `fwrite()
/// failed`, then "no output PDF file produced") keeps the pages the client
/// shows, and says why (#2218). Before, its `DONE` was `status: error,
/// pages: 0, diagnostics: 0`: the app removed every page
/// (`setCount(0, complete: true)`) and the Problems pane named no cause.
/// Now `pages` is the last count, as for a compile that `failed`, and the
/// `!pdfTeX error` line is an error `DIAGNOSTIC`, as diag-v1 reads it. A
/// second such compile in a row keeps the count too; once the disk has
/// room again the next compile is `ok` with the same pages. The full disk
/// is the host's file-size limit (`prlimit`, RLIMIT_FSIZE) lowered after
/// the first compile, with SIGXFSZ ignored, so a write past it fails
/// (EFBIG). (Never `/dev/full` as the PDF: a restart reads the PDF back,
/// and `/dev/full` reads as endless zeros.)
#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_keeps_the_pages_shown_and_says_why() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-fullkeep");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let text = article(4);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    // the host inherits the ignored SIGXFSZ (a write past the limit then
    // fails instead of ending the process)
    // SAFETY: signal(2) with SIG_IGN has no memory-safety preconditions.
    unsafe { libc::signal(libc::SIGXFSZ, libc::SIG_IGN) };
    let h = start_host("fullkeep");
    let fsize = |bytes: u64| {
        let l = libc::rlimit64 {
            rlim_cur: bytes,
            rlim_max: libc::RLIM64_INFINITY,
        };
        // SAFETY: prlimit64(2) on the host (our child) with a valid limit.
        let r = unsafe {
            libc::prlimit64(
                h.0.id() as libc::pid_t,
                libc::RLIMIT_FSIZE,
                &l,
                std::ptr::null_mut(),
            )
        };
        assert_eq!(r, 0, "prlimit: {}", std::io::Error::last_os_error());
    };
    let mut c = Client::connect(&h.1).unwrap();
    c.reader()
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(300)))
        .unwrap();
    let mut view = View::default();
    let first = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    let d = &first.done;
    assert_eq!(d.str_field("status"), Some("ok"), "{d:?}");
    let pages = d.int_field("pages");
    assert!(pages >= Some(2), "{d:?}");
    // the disk is full: no file grows past 4 KB (the PDF is ~20 KB)
    // (each edit is saved first: the host could not write a buffer now)
    fsize(4096);
    for (id, word) in [(2, "Begin"), (3, "Open")] {
        std::fs::write(proj.join("main.tex"), text.replacen("Start", word, 1)).unwrap();
        let full = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        let d = &full.done;
        eprintln!("{id}: DONE {d:?}");
        assert_eq!(d.str_field("status"), Some("error"), "{id}: {d:?}");
        assert_eq!(d.get("pdf"), Some(&Json::Null), "{id}: {d:?}");
        assert_eq!(
            d.int_field("pages"),
            pages,
            "{id}: the pages shown stay: {d:?}"
        );
        assert!(
            full.diagnostics
                .iter()
                .any(|j| j.str_field("severity") == Some("error")
                    && j.str_field("message")
                        .is_some_and(|m| m.contains("pdfTeX error"))),
            "{id}: no error names the cause: {:?} {d:?}",
            full.diagnostics
        );
        assert!(d.int_field("diagnostics") >= Some(1), "{id}: {d:?}");
    }
    // the disk has room again
    fsize(libc::RLIM64_INFINITY);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let again = compile(&mut c, &mut view, &req(4, &proj, &out, "main.tex"));
    let d = &again.done;
    assert_eq!(d.str_field("status"), Some("ok"), "{d:?}");
    assert_eq!(d.int_field("pages"), pages, "{d:?}");
    assert!(std::fs::read(out.join("main.pdf"))
        .unwrap()
        .starts_with(b"%PDF-"));
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&base);
}

/// A `COMPILE`'s buffers and edits are written only inside the project
/// (`host::resident::apply_changes`, walked from the root's descriptor, a
/// link only where its target stays below the root: `server::open_confined`):
/// through a linked directory, a linked file or a dangling link that leads
/// out of the root, the request is refused and nothing outside is written
/// or created. A link that stays inside the root is written through.
#[cfg(unix)]
#[test]
fn buffers_through_a_symlink_out_of_the_project_are_refused() {
    use std::os::unix::fs::symlink;
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    fn refusal(c: &mut Client, r: &CompileRequest) -> Option<String> {
        c.compile(r).unwrap();
        loop {
            match c
                .next_event()
                .unwrap()
                .expect("the host closed the connection")
            {
                Event::Error(e) => return Some(e.to_string()),
                Event::Done(_) => return None,
                _ => {}
            }
        }
    }
    let base = common::fresh_dir("flashtex-host-symlink");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out, away) = (base.join("proj"), base.join("out"), base.join("away"));
    for d in [&proj, &out, &away] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(proj.join("main.tex"), article(1)).unwrap();
    std::fs::write(away.join("kept.tex"), "outside\n").unwrap();
    symlink(&away, proj.join("linked")).unwrap();
    symlink(away.join("kept.tex"), proj.join("kept.tex")).unwrap();
    symlink(away.join("new.tex"), proj.join("dangling.tex")).unwrap();
    std::fs::write(proj.join("real.tex"), "inside\n").unwrap();
    symlink(proj.join("real.tex"), proj.join("alias.tex")).unwrap();
    let host = start_host("symlink");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let edit = |p: &str| Edit {
        path: p.into(),
        offset: 0,
        delete: 0,
        insert: "x".into(),
    };
    let cases: [(&str, Option<&str>, Option<Edit>); 5] = [
        (
            "a buffer in a linked directory",
            Some("linked/evil.tex"),
            None,
        ),
        ("a buffer over a linked file", Some("kept.tex"), None),
        ("a buffer at a dangling link", Some("dangling.tex"), None),
        (
            "an edit of a linked directory's file",
            None,
            Some(edit("linked/kept.tex")),
        ),
        ("an edit of a linked file", None, Some(edit("kept.tex"))),
    ];
    for (k, (what, buffer, e)) in cases.into_iter().enumerate() {
        let mut r = req(2 + k as i64, &proj, &out, "main.tex");
        if let Some(p) = buffer {
            r.buffers = vec![(p.into(), "written\n".into())];
        }
        r.edits = e.into_iter().collect();
        let why = refusal(&mut c, &r).unwrap_or_else(|| panic!("{what}: written"));
        assert!(why.contains("\"request\""), "{what}: {why}");
        assert!(
            !away.join("evil.tex").exists(),
            "{what}: away/evil.tex made"
        );
        assert!(!away.join("new.tex").exists(), "{what}: away/new.tex made");
        assert_eq!(
            std::fs::read_to_string(away.join("kept.tex")).unwrap(),
            "outside\n",
            "{what}: away/kept.tex changed"
        );
    }
    // a link inside the project is written through
    let mut r = req(9, &proj, &out, "main.tex");
    r.buffers = vec![("alias.tex".into(), "inside, edited\n".into())];
    assert_eq!(refusal(&mut c, &r), None, "a link inside the root");
    assert_eq!(
        std::fs::read_to_string(proj.join("real.tex")).unwrap(),
        "inside, edited\n"
    );
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// A PDF the disk cannot take (#1612: the disk filled, `!pdfTeX error:
/// pdftex: fwrite() failed`, then the next COMPILE seemed to hang) ends
/// that compile with a `DONE`, and the host serves the next COMPILE on
/// the same connection, which compiles the document again. The full disk
/// is the host's file-size limit (`prlimit`, RLIMIT_FSIZE) lowered after
/// the first compile, with SIGXFSZ ignored: a write past it fails (EFBIG),
/// as `ulimit -f` did in #1612's reproduction. (Not `/dev/full` as the
/// PDF: a restart reads the PDF it wrote back, and `/dev/full` reads as
/// endless zeros, so the host filled its memory instead.) Every wait is
/// bounded, so a hang fails the test instead of stalling it.
#[cfg(target_os = "linux")]
#[test]
fn a_pdf_write_failure_leaves_the_host_serving() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let t0 = Instant::now();
    let base = common::fresh_dir("flashtex-host-diskfull");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let text = article(4);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    // the host inherits the ignored SIGXFSZ (a write past the limit then
    // fails instead of ending the process); the test binary's own
    // disposition is put back once the host is spawned
    // SAFETY: signal(2) with SIG_IGN has no memory-safety preconditions.
    let old = unsafe { libc::signal(libc::SIGXFSZ, libc::SIG_IGN) };
    let h = start_host("diskfull");
    // SAFETY: as above, with the disposition signal(2) returned.
    unsafe { libc::signal(libc::SIGXFSZ, old) };
    let fsize = |bytes: u64| {
        let l = libc::rlimit64 {
            rlim_cur: bytes,
            rlim_max: libc::RLIM64_INFINITY,
        };
        // SAFETY: prlimit64(2) on the host (our child) with a valid limit.
        let r = unsafe {
            libc::prlimit64(
                h.0.id() as libc::pid_t,
                libc::RLIMIT_FSIZE,
                &l,
                std::ptr::null_mut(),
            )
        };
        assert_eq!(r, 0, "prlimit: {}", std::io::Error::last_os_error());
    };
    let mut c = Client::connect(&h.1).unwrap();
    c.reader()
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(300)))
        .unwrap();
    let mut view = View::default();
    eprintln!("{:?}: compile 1", t0.elapsed());
    let first = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_eq!(
        first.done.str_field("status"),
        Some("ok"),
        "{:?}",
        first.done
    );
    let pages = first.done.int_field("pages");
    assert!(pages >= Some(2), "{:?}", first.done);
    // the disk is full for the PDF only: no file grows past half the PDF's
    // size, and every other file the compile writes (the log with the
    // error, the .aux, the edited main file) fits well below that, so the
    // PDF's write is the one that fails
    let size = |n: &str| std::fs::metadata(out.join(n)).map_or(0, |m| m.len());
    let limit = size("main.pdf") / 2;
    let biggest = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name() != "main.pdf")
        .map(|e| e.metadata().unwrap().len())
        .chain([text.len() as u64])
        .max()
        .unwrap();
    assert!(
        biggest + 4096 < limit,
        "the PDF ({} bytes) is not the one file past the limit: another is {biggest} bytes",
        size("main.pdf")
    );
    // (the edit is saved first: it then fits whatever the limit)
    std::fs::write(proj.join("main.tex"), text.replacen("Start", "Begin", 1)).unwrap();
    fsize(limit);
    let r = req(2, &proj, &out, "main.tex");
    eprintln!("{:?}: compile 2 (the disk is full)", t0.elapsed());
    let full = compile(&mut c, &mut view, &r);
    eprintln!("{:?}: DONE {:?}", t0.elapsed(), full.done);
    assert_ne!(full.done.str_field("status"), Some("ok"), "{:?}", full.done);
    // the failure is the PDF's write: the log, which fits, ends with
    // pdfTeX's error for it (`pdftex_fail("fwrite() failed")`, utils.c;
    // `pdftex/output.rs`). (The Classic host sends no diagnostic for it,
    // #2218, so the log is where it shows.)
    let log = std::fs::read_to_string(out.join("main.log")).unwrap();
    assert!(
        log.lines()
            .any(|l| l.starts_with("!pdfTeX error:") && l.ends_with("fwrite() failed")),
        "the PDF's write is not what failed:\n{log}"
    );
    // the disk has room again: the next COMPILE is served
    fsize(libc::RLIM64_INFINITY);
    let pdf = out.join("main.pdf");
    let mut r = req(3, &proj, &out, "main.tex");
    r.buffers = vec![("main.tex".into(), text.clone())];
    eprintln!("{:?}: compile 3 (room again)", t0.elapsed());
    let again = compile(&mut c, &mut view, &r);
    assert_eq!(
        again.done.str_field("status"),
        Some("ok"),
        "{:?}",
        again.done
    );
    assert_eq!(again.done.int_field("pages"), pages, "{:?}", again.done);
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&base);
}

/// An output the disk refuses is not an input that stays as it was (#1612):
/// once it takes the file again, the same COMPILE, with nothing changed,
/// compiles the document instead of answering the refusal again. Here the
/// refusal is a directory where the PDF goes (`I can't write on file
/// main.pdf`, a fatal error in nonstop mode), as a full disk or a
/// directory made read-only refuses it. Before, once a refused run had
/// read the `.aux` it left (the second refusal in a row), the next compile
/// was `unchanged` and gave the same error until the document was edited.
#[test]
fn a_refused_pdf_compiles_again_once_the_disk_takes_it() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-refused");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(proj.join("main.tex"), article(2)).unwrap();
    let h = start_host("refused");
    let mut c = Client::connect(&h.1).unwrap();
    c.reader()
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(300)))
        .unwrap();
    let mut view = View::default();
    let first = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
    assert_eq!(first.done.str_field("status"), Some("ok"), "{}", first.done);
    let pages = first.done.int_field("pages");
    let pdf = out.join("main.pdf");
    std::fs::remove_file(&pdf).unwrap();
    std::fs::create_dir(&pdf).unwrap();
    // refused twice: the second run reads the `.aux` the first one cut
    // short, and leaves it so
    for id in [2, 3] {
        let refused = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        let d = &refused.done;
        assert_eq!(d.str_field("status"), Some("error"), "{id}: {d}");
        assert!(
            refused.diagnostics.iter().any(|j| j
                .str_field("message")
                .is_some_and(|m| m.contains("I can't write on file `main.pdf'"))),
            "{id}: {:?}",
            refused.diagnostics
        );
    }
    // the disk takes the PDF again
    std::fs::remove_dir(&pdf).unwrap();
    let again = compile(&mut c, &mut view, &req(4, &proj, &out, "main.tex"));
    let d = &again.done;
    assert_eq!(d.str_field("status"), Some("ok"), "{d}");
    assert_ne!(d.str_field("mode"), Some("unchanged"), "{d}");
    assert_eq!(d.int_field("pages"), pages, "{d}");
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&base);
}

/// A run that `pdftex_fail` ends (a full disk's `fwrite() failed`, #1612)
/// is cut short as a fatal error cuts it short: the compile runs no pass
/// after it, so its error is the one the client gets, as pdflatex gives it.
/// Before, the `.aux` it had begun was taken for a change, and the next
/// pass, from the document's start, said something else (on a full disk:
/// `I can't write on file main.pdf'`). And what the run left follows from
/// no input: the same COMPILE again runs again (it fails the same way while
/// the disk is full), instead of answering the old run's error unchanged.
/// The full disk is the host's file-size limit (RLIMIT_FSIZE, set before it
/// starts, SIGXFSZ ignored): a PDF write past it fails (EFBIG).
#[cfg(unix)]
#[test]
fn a_pdf_write_failure_ends_the_compile_with_pdftex_error() {
    use std::os::unix::process::CommandExt;
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-fwrite");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let text = article(4);
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    // the files' sizes, from a host with no limit
    let pdf_size = {
        let h = start_host("fwrite-size");
        let mut c = Client::connect(&h.1).unwrap();
        let mut view = View::default();
        let o = compile(&mut c, &mut view, &req(1, &proj, &out, "main.tex"));
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        c.bye().unwrap();
        std::fs::metadata(out.join("main.pdf")).unwrap().len()
    };
    let limit = pdf_size / 2;
    for e in std::fs::read_dir(&out).unwrap().flatten() {
        let n = e.metadata().unwrap().len();
        assert!(
            e.file_name() == "main.pdf" || n + 4096 < limit,
            "{:?} ({n} bytes) does not fit below the limit ({limit})",
            e.file_name()
        );
        std::fs::remove_file(e.path()).unwrap();
    }
    let sock = PathBuf::from(format!("/tmp/fth-{}-fwrite.sock", std::process::id()));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_flashtex-host"));
    cmd.args(["--socket", sock.to_str().unwrap()])
        .env("FLASHTEX_POOL", pool())
        .env("FLASHTEX_FORMATS", fmt_dir())
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env_remove("FLASHTEX_S0_CACHE")
        .stdout(Stdio::piped());
    let l = libc::rlimit {
        rlim_cur: limit as libc::rlim_t,
        rlim_max: libc::RLIM_INFINITY,
    };
    // SAFETY: between fork and exec only signal(2) and setrlimit(2), both
    // async-signal-safe, on values made before the fork.
    unsafe {
        cmd.pre_exec(move || {
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            if libc::setrlimit(libc::RLIMIT_FSIZE, &l) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        assert!(lines.read_line(&mut line).unwrap() > 0, "the host exited");
        if line.contains("listening") {
            break;
        }
    }
    std::thread::spawn(move || for _ in lines.lines() {});
    let h = Host(child, sock);
    let mut c = Client::connect(&h.1).unwrap();
    c.reader()
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(300)))
        .unwrap();
    let mut view = View::default();
    for id in 1..=2 {
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, "main.tex"));
        let d = &o.done;
        assert_eq!(d.str_field("status"), Some("error"), "{id}: {d}");
        assert_eq!(d.get("pdf"), Some(&Json::Null), "{id}: {d}");
        assert_eq!(
            d.int_field("passes"),
            Some(1),
            "{id}: no pass after it: {d}"
        );
        assert_ne!(d.str_field("mode"), Some("unchanged"), "{id}: {d}");
        assert!(
            o.diagnostics.iter().any(|j| j
                .str_field("message")
                .is_some_and(|m| m.contains("pdfTeX error") && m.ends_with("fwrite() failed"))),
            "{id}: the error is not pdfTeX's: {:?}",
            o.diagnostics
        );
        let log = std::fs::read_to_string(out.join("main.log")).unwrap();
        assert!(
            log.lines()
                .any(|l| l.starts_with("!pdfTeX error:") && l.ends_with("fwrite() failed")),
            "{id}: {log}"
        );
    }
    c.bye().unwrap();
    drop(h);
    let _ = std::fs::remove_dir_all(&base);
}

/// (lane AUDIT-HYPH) Hyphenation exceptions added mid-document are state a
/// checkpoint restores (`hyph_word`, `hyph_list`, `hyph_count` and their
/// strings), and the version BOX-MEMO keys on (K5). `\hyphenation` on page
/// 2 changes how a word breaks in the narrow paragraphs of pages 2 and 3,
/// and in the box `\measure` measures on every page. Each edit (an
/// exception changed, one removed, one added on page 1, a word on page 3
/// and on page 1, the exception back) restores a checkpoint from before or
/// after it; every page must equal a scratch compile's.
#[test]
fn hyphenation_exceptions_added_mid_document_restore_with_their_checkpoint() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let para = "availability representation characteristically availability \
                representation availability characteristically representation \
                availability representation.";
    let page = |tag: &str| {
        format!(
            "\\measure{{availability representation}}\\typeout{{[\\the\\dimen1]}}\n\
             {tag} {para} {para}\n\n{para} {para}\n\\newpage\n"
        )
    };
    let text = format!(
        "\\documentclass{{article}}\n\\setlength\\textwidth{{2.5cm}}\n\
         \\newcommand\\measure[1]{{\\begingroup\\setbox0\\vbox{{\\hsize=2cm \\hbadness10000 \
         \\hfuzz\\maxdimen #1}}\\global\\dimen1=\\ht0 \\endgroup}}\n\
         \\begin{{document}}\n%P1\n{}\\hyphenation{{availabil-ity}}%X\n{}{}\\end{{document}}\n",
        page("One"),
        page("Two"),
        page("Three")
    );
    let base = common::fresh_dir("flashtex-host-hyphexc");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    std::fs::write(proj.join(main), &text).unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO", "on"),
        ("FLASHTEX_BOXMEMO_NAMES", "measure"),
    ];
    let host = start_host_env("hx", &env);
    let scratch = start_host_env("hxs", &[("FLASHTEX_BOXMEMO", "off")]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let mut cur = text.clone();
    // (what, find, replace)
    let edits: [(&str, &str, &str); 6] = [
        (
            "an exception changed",
            "availabil-ity}",
            "avail-a-bil-i-ty}",
        ),
        (
            "an exception removed",
            "\\hyphenation{avail-a-bil-i-ty}%X",
            "%X",
        ),
        (
            "an exception added on page 1",
            "%P1",
            "\\hyphenation{rep-resen-tation}",
        ),
        ("a word on page 3", "Three", "Third"),
        ("a word on page 1", "One", "First"),
        (
            "the exception back on page 2",
            "%X",
            "\\hyphenation{availabil-ity}%X",
        ),
    ];
    for (n, (what, find, repl)) in edits.iter().enumerate() {
        let at = cur.find(find).unwrap_or_else(|| panic!("{what}: {find}"));
        let mut r = req(2 + n as i64, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: at as u64,
            delete: find.len() as u64,
            insert: (*repl).into(),
        }];
        cur.replace_range(at..at + find.len(), repl);
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{what}: {}", o.done);
        // a restore, not a cold compile (restart pages 1, 1, 0, 2, 0, 1 on
        // 2026-11-09)
        assert_eq!(
            o.done.str_field("mode"),
            Some("incremental"),
            "{what}: {}",
            o.done
        );
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("hx{n}"));
        compare_with_scratch(
            &scratch.1,
            &view,
            &proj,
            &out,
            &p2,
            &o2,
            main,
            &format!("after {what}: {}", o.done),
        );
    }
    let _ = c.bye();
    drop(host);
    let _ = std::fs::remove_dir_all(&base);
}

/// (lane AUDIT-WRITES) A `\fontdimen` *read* past the parameters of the
/// last font loaded adds them, as an assignment would (tex.web §578-§580),
/// but the fonts' version (K5) moved only at assignments. Here
/// `\ifdim\fontdimen30\fa...` grows `\fa` before `\pgf@parsefunc{25}` is
/// recorded, which reads parameter 25 (it exists there). The edit deletes
/// that read; its restore takes `\fa` and the version back, the call's key
/// holds, and the replay left `\fa` with 7 parameters where the normal path
/// adds 25. Once another font is loaded, `\fontdimen25\fa=5pt` is an error
/// and the page shows `[0.0pt]` where a scratch compile shows `[5.0pt]`.
#[test]
fn a_font_grown_by_a_parameter_read_has_another_version() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let grow = "\\ifdim\\fontdimen30\\fa>\\maxdimen\\fi";
    let text = format!(
        "\\documentclass{{article}}\n\\begin{{document}}\n\
         \\font\\fa=cmr12 at 13.37pt \\makeatletter\n\
         \\def\\pgf@parsefunc#1{{\\begingroup\\global\\dimen1=\\fontdimen#1\\fa\\endgroup}}\n\
         \\pgf@parsefunc{{1}}{grow}\\pgf@parsefunc{{25}}\n\
         \\font\\fz=cmbx12 at 7.77pt \\fontdimen25\\fa=5pt \\makeatother\n\
         [\\the\\fontdimen25\\fa] [\\the\\dimen1]\n\
         \\end{{document}}\n"
    );
    let base = common::fresh_dir("flashtex-host-fontgrow");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    std::fs::write(proj.join(main), &text).unwrap();
    // `\pgf@parsefunc` is recorded anywhere, the cold compile included
    let env = [
        ("FLASHTEX_BOXMEMO", "on"),
        ("FLASHTEX_BOXMEMO_NAMES", "pgf@parsefunc"),
    ];
    let host = start_host_env("fg", &env);
    let scratch = start_host_env("fgs", &[("FLASHTEX_BOXMEMO", "off")]);
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    // offers, hits, recordings, control sequences entered
    let hits = |o: &Outcome| -> i64 {
        o.done
            .get("stages")
            .and_then(|s| s.get("boxmemo"))
            .and_then(|a| a.as_array())
            .and_then(|a| a.get(1).and_then(|n| n.as_i64()))
            .unwrap_or(0)
    };
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
    let before = hits(&o);
    let mut r = req(2, &proj, &out, main);
    r.edits = vec![Edit {
        path: main.into(),
        offset: text.find(grow).unwrap() as u64,
        delete: grow.len() as u64,
        insert: String::new(),
    }];
    let o = compile(&mut c, &mut view, &r);
    let (p2, o2) = snapshot(&base, &proj, &out, "fg");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        main,
        &format!("after the edit: {}", o.done),
    );
    // `\pgf@parsefunc{1}`, recorded before the read, still replays
    assert!(hits(&o) > before, "no replay after the edit: {}", o.done);
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A font that is really missing: kpathsea runs mktextfm for it in every
/// compile, as TeX Live does, and it makes nothing while the trees it
/// searches are as they were. The failed lookup is an input, not an
/// external effect: an edit on page 4 restarts from a checkpoint (it ran
/// from the format each time, mktextfm included, while the lookup was a
/// barrier). The font put in the project afterwards is found by the next
/// compile. Each compile equals a scratch compile.
#[test]
fn a_missing_font_mktextfm_cannot_make_is_no_barrier() {
    let Some(bin) = find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-host-missing-font");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let mut doc = String::from(
        "\\documentclass{article}\n\\font\\missing=Prob3xFoo\n\\begin{document}\n{\\missing A}\n",
    );
    for i in 1..=6 {
        doc.push_str(&format!("Page {i} text.\n\n\\newpage\n"));
    }
    doc.push_str("\\end{document}\n");
    let main = "main.tex";
    std::fs::write(proj.join(main), &doc).unwrap();
    let host = start_host("missfont");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("mode"), Some("cold"), "{:?}", o.done);
    let log = std::fs::read_to_string(out.join("main.log")).unwrap();
    assert!(
        log.contains("not loadable: Metric (TFM) file not found"),
        "{log}"
    );
    let mut text = doc.clone();
    // the number of page 4's text, `old`, replaced by `new`
    let edit =
        |id: i64, c: &mut Client, view: &mut View, text: &mut String, old: &str, new: &str| {
            let at = text.find(&format!("Page {old} text")).unwrap() + 5;
            text.replace_range(at..at + old.len(), new);
            let mut r = req(id, &proj, &out, main);
            r.edits = vec![Edit {
                path: main.into(),
                offset: at as u64,
                delete: old.len() as u64,
                insert: new.into(),
            }];
            compile(c, view, &r)
        };
    let o = edit(2, &mut c, &mut view, &mut text, "4", "IV");
    // (one pass from page 3, as without the font; with the lookup a
    // barrier: the first pass from the preamble, then four from the
    // format, 30 pages, 20 s in a debug build)
    let modes = o.done.get("pass_modes").and_then(Json::as_array);
    assert_eq!(
        modes.map(|m| m.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>()),
        Some(vec!["incremental"]),
        "{}",
        o.done
    );
    assert_eq!(
        o.done.get("restart_preamble").and_then(Json::as_bool),
        Some(false),
        "{}",
        o.done
    );
    let (p2, o2) = snapshot(&base, &proj, &out, "2");
    compare_with_scratch(
        &host.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        main,
        "after the edit",
    );
    // The font appears: the next compile finds it.
    let tfm = Command::new(bin.join("kpsewhich"))
        .arg("cmr10.tfm")
        .output()
        .unwrap();
    let tfm = String::from_utf8_lossy(&tfm.stdout).trim().to_string();
    std::fs::copy(&tfm, proj.join("Prob3xFoo.tfm")).unwrap();
    edit(3, &mut c, &mut view, &mut text, "IV", "four");
    // (found: a TFM with no glyphs, for which mktexpk then fails, as
    // pdfTeX's "Font Prob3xFoo at 600 not found")
    let log = std::fs::read_to_string(out.join("main.log")).unwrap();
    assert!(!log.contains("not loadable"), "{log}");
    assert!(log.contains("Font Prob3xFoo at 600 not found"), "{log}");
    let (p3, o3) = snapshot(&base, &proj, &out, "3");
    compare_with_scratch(
        &host.1,
        &view,
        &proj,
        &out,
        &p3,
        &o3,
        main,
        "after the install",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A pass that runs from the format is a run of its own: missfont.log
/// gets its notes, not those of the run before it as well. A compile
/// after a preamble edit runs cold in a session that already noted the
/// missing font; each pass notes it once, as each pdflatex run does.
#[test]
fn a_cold_pass_notes_only_its_own_missing_fonts() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-missfont-cold");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let doc = "\\documentclass{article}\n\\font\\missing=Prob3xFoo\n\
               \\begin{document}\n{\\missing A}Text.\n\\end{document}\n";
    let main = "main.tex";
    std::fs::write(proj.join(main), doc).unwrap();
    let host = start_host("missfont-cold");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let notes = || {
        std::fs::read_to_string(out.join("missfont.log"))
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("Prob3xFoo"))
            .count() as i64
    };
    let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
    assert_eq!(o.done.str_field("mode"), Some("cold"), "{}", o.done);
    let mut passes = o.done.int_field("passes").unwrap();
    assert_eq!(notes(), passes, "after the first compile: {}", o.done);
    // the class: no checkpoint before the edit, the compile runs cold
    let at = doc.find("article").unwrap();
    let mut r = req(2, &proj, &out, main);
    r.edits = vec![Edit {
        path: main.into(),
        offset: at as u64,
        delete: "article".len() as u64,
        insert: "report".into(),
    }];
    let o = compile(&mut c, &mut view, &r);
    assert_eq!(o.done.str_field("mode"), Some("cold"), "{}", o.done);
    passes += o.done.int_field("passes").unwrap();
    assert_eq!(notes(), passes, "after the preamble edit: {}", o.done);
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// `ATTEND` over the socket: the first key at a place the client named
/// restarts on its own page, also when a compile without edits came right
/// after it (it moves nobody; the place was dropped with it) and when the
/// client named another place just before (the newer one stops it). Every
/// page the client holds equals a scratch compile's.
#[test]
fn the_first_key_at_an_attended_place_restarts_on_its_page() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-attend");
    let _ = std::fs::remove_dir_all(&base);
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    std::fs::write(proj.join(main), article(60)).unwrap();
    let far = [
        ("FLASHTEX_DENSE", "1"),
        ("FLASHTEX_FAR", "2"),
        ("FLASHTEX_SEGMENT_S", "0"),
    ];
    let host = start_host_env("a", &far);
    let scratch = start_host("b");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    for _ in 0..5 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    let text = std::fs::read_to_string(proj.join(main)).unwrap();
    // a word of a prose line about `at` of the way down
    let place = |at: f64| -> u64 {
        let from = (text.len() as f64 * at) as usize;
        let mut offset = 0;
        for l in text.split_inclusive('\n') {
            let prose = l.split(' ').count() > 6 && !l.starts_with('%') && !l.starts_with('\\');
            if offset >= from && prose {
                return (offset + 3) as u64;
            }
            offset += l.len();
        }
        panic!("no prose line after {at}");
    };
    let key = |c: &mut Client, view: &mut View, id: i64, offset: u64, insert: &str| {
        let mut r = req(id, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset,
            delete: u64::from(insert.is_empty()),
            insert: insert.into(),
        }];
        compile(c, view, &r).done
    };
    for (round, at) in [0.35, 0.55, 0.75].into_iter().enumerate() {
        // away from it, and the text as it was again
        for insert in ["q", ""] {
            id += 1;
            key(&mut c, &mut view, id, place(0.02), insert);
        }
        if round == 2 {
            c.attend(0, Some((main, place(0.9)))).unwrap();
        }
        c.attend(0, Some((main, place(at)))).unwrap();
        if round == 1 {
            id += 1;
            compile(&mut c, &mut view, &req(id, &proj, &out, main));
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
        id += 1;
        let done = key(&mut c, &mut view, id, place(at), "q");
        assert_eq!(
            done.get("restart_mid_page").and_then(Json::as_bool),
            Some(true),
            "round {round}: {done}"
        );
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("a{round}"));
        let what = format!("attended round {round}");
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
        id += 1;
        key(&mut c, &mut view, id, place(at), "");
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A key typed while the host prepares its place, early, midway and late:
/// it stops the preparation (too little was done) or waits for its end, and
/// then starts on its page. Every page the client holds equals a scratch
/// compile's, also when the key goes elsewhere.
#[test]
fn a_key_during_the_preparation_of_its_place() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-attendkey");
    let main = "main.tex";
    // (paragraphs that take a few milliseconds each)
    let para = |i: usize| {
        format!(
            "\\slow Paragraph {i} of a text that goes on for a while, so that its pages take the \
             engine long enough for a key to come before they are typeset again, {i} times.\n\n"
        )
    };
    let text: String =
        "\\documentclass{article}\n\\newcount\\n\n\\def\\slow{\\n=0 \\loop\\ifnum\\n<20000 \
                        \\advance\\n by 1 \\repeat}\n\\begin{document}\n"
            .chars()
            .chain((0..400).map(para).collect::<String>().chars())
            .chain("\\end{document}\n".chars())
            .collect();
    let at = |i: usize| (text.find(&format!("Paragraph {i} ")).unwrap() + 3) as u64;
    let scratch = start_host("attk-s");
    for (name, waits) in [("waits", "1"), ("stops", "0")] {
        let (proj, out) = (base.join(name), base.join(format!("{name}-out")));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(proj.join(main), &text).unwrap();
        let far = [
            ("FLASHTEX_DENSE", "1"),
            ("FLASHTEX_FAR", "4"),
            ("FLASHTEX_SEGMENT_S", "0"),
            ("FLASHTEX_ATTEND_WAITS", waits),
        ];
        let host = start_host_env(&format!("attk-{name}"), &far);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut id = 0;
        while id < 5 {
            id += 1;
            let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
            if o.done.str_field("mode") == Some("unchanged") {
                break;
            }
        }
        let mut on_its_page = 0;
        // (each later in the text than the last: the edits before it are
        // the letters typed so far)
        for (round, (told, typed, wait)) in [
            (90, 90, 0),
            (150, 150, 25),
            (210, 210, 60),
            (270, 270, 120),
            (330, 20, 30),
        ]
        .into_iter()
        .enumerate()
        {
            c.attend(0, Some((main, at(told) + round as u64))).unwrap();
            std::thread::sleep(Duration::from_millis(wait));
            id += 1;
            let mut r = req(id, &proj, &out, main);
            r.edits = vec![Edit {
                path: main.into(),
                offset: at(typed) + if typed == told { round as u64 } else { 0 },
                delete: 0,
                insert: "q".into(),
            }];
            let done = compile(&mut c, &mut view, &r).done;
            let mid = done.get("restart_mid_page").and_then(Json::as_bool) == Some(true);
            on_its_page += usize::from(mid && told == typed);
            let (p2, o2) = snapshot(&base, &proj, &out, &format!("{name}{round}"));
            let what = format!("{name}, round {round}");
            compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
        }
        if name == "waits" {
            // (one of the four that are late enough begins a page: its
            // checkpoint is the page's)
            assert!(on_its_page >= 2, "keys that waited: {on_its_page}");
        }
        let _ = c.bye();
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// A picture recorded while its page is prepared is there for the first key:
/// no checkpoint is taken inside its recording, which would end it
/// (`checkpoint.rs`, `REQ_SEGMENT`), also where one is due at every line.
#[test]
fn a_picture_on_a_prepared_page_is_replayed_by_the_first_key() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-attendpic");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    // (it reads its line's number, then begins a paragraph on the page)
    let mut text = String::from(
        "\\documentclass{article}\n\
         \\newenvironment{pic}{\\setbox0\\hbox\\bgroup\\count1=\\inputlineno}%\n\
         {\\egroup\\leavevmode\\box0 \\kern1pt }\n\\begin{document}\n",
    );
    for i in 0..60 {
        text += &format!(
            "Page {i} begins here.\n\n\\begin{{pic}}\n\\vrule height {i}pt width 2pt\n\\end{{pic}}\n\n\
             After it.\\newpage\n"
        );
    }
    text += "\\end{document}\n";
    std::fs::write(proj.join(main), &text).unwrap();
    let env = [
        ("FLASHTEX_DENSE", "1"),
        ("FLASHTEX_FAR", "2"),
        ("FLASHTEX_SEGMENT_S", "0"),
        ("FLASHTEX_BOXMEMO_NAMES", "none"),
        ("FLASHTEX_BOXMEMO_SPANS", "pic"),
    ];
    let host = start_host_env("attp", &env);
    let scratch = start_host("attps");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    let mut id = 0;
    let mut hits = 0;
    while id < 5 {
        id += 1;
        let o = compile(&mut c, &mut view, &req(id, &proj, &out, main));
        if o.done.str_field("mode") == Some("unchanged") {
            break;
        }
        hits = boxmemo_hits(&o.done);
    }
    let place = (text.find("Page 30 ").unwrap() + 4) as u64;
    c.attend(0, Some((main, place))).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let mut r = req(id + 1, &proj, &out, main);
    r.edits = vec![Edit {
        path: main.into(),
        offset: place,
        delete: 0,
        insert: "q".into(),
    }];
    let done = compile(&mut c, &mut view, &r).done;
    assert!(boxmemo_hits(&done) > hits, "drawn again: {done}");
    let (p2, o2) = snapshot(&base, &proj, &out, "key");
    compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, "key");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A box a picture leaves in a register keeps the source lines of its
/// letters: a replay made them all at the picture's first line, and a click
/// on them in the page went there.
#[test]
fn a_box_a_picture_leaves_in_a_register_keeps_its_lines() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-boxlines");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = "\\documentclass{article}\n\\newbox\\mybox\n\
                \\newenvironment{pic}{\\setbox0\\hbox\\bgroup}{\\egroup\\leavevmode\\box0 }\n\
                \\begin{document}\nTyped here.\n\n\\begin{pic}\nfirst line\n\
                \\global\\setbox\\mybox=\\hbox{word}\nlast line\n\\end{pic}\n\n\
                Then \\copy\\mybox\\ is used.\n\\end{document}\n";
    std::fs::write(proj.join(main), text).unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO_NAMES", "none"),
        ("FLASHTEX_BOXMEMO_SPANS", "pic"),
    ];
    let host = start_host_env("boxl", &env);
    let scratch = start_host("boxls");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, main));
    let mut hits = 0;
    for key in 0..3 {
        let mut r = req(key + 2, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: text.find("yped").unwrap() as u64,
            delete: 0,
            insert: "q".into(),
        }];
        hits = boxmemo_hits(&compile(&mut c, &mut view, &r).done);
        let what = format!("key {key}");
        let (p2, o2) = snapshot(&base, &proj, &out, &what);
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
    }
    assert!(hits > 0, "the picture was drawn again at every key");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A picture that reads a data file and says so in the log, as pgfplots'
/// tables do, is put back while the file holds the same bytes, and drawn
/// from the new ones once it does not (BOX-MEMO.md §34).
#[test]
fn a_picture_that_reads_data_is_put_back_while_the_data_stays() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-datapic");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = "\\documentclass{article}\n\\newread\\data\n\
                \\newenvironment{pic}{\\setbox0\\hbox\\bgroup}{\\egroup\\leavevmode\\box0 }\n\
                \\begin{document}\nTyped here.\n\n\\begin{pic}\n\
                \\immediate\\write-1{Reading {data.csv}}\n\
                \\openin\\data=data.csv\\relax\\read\\data to\\row\\closein\\data\n\
                \\vrule width\\row\n\\end{pic}\n\n\\end{document}\n";
    std::fs::write(proj.join(main), text).unwrap();
    std::fs::write(proj.join("data.csv"), "10pt\n").unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO_NAMES", "none"),
        ("FLASHTEX_BOXMEMO_SPANS", "pic"),
    ];
    let host = start_host_env("datapic", &env);
    let scratch = start_host("datapics");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, main));
    let mut hits = 0;
    for key in 0..5 {
        let mut r = req(key + 2, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: text.find("yped").unwrap() as u64,
            delete: 0,
            insert: "q".into(),
        }];
        if key == 3 {
            hits = boxmemo_hits(&compile(&mut c, &mut view, &r).done);
            std::fs::write(proj.join("data.csv"), "25pt\n").unwrap();
            continue;
        }
        compile(&mut c, &mut view, &r);
        let what = format!("key {key}");
        let (p2, o2) = snapshot(&base, &proj, &out, &what);
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
        let log = std::fs::read_to_string(out.join("main.log")).unwrap();
        assert_eq!(log.matches("\nReading {data.csv}\n").count(), 1, "{what}");
    }
    assert!(hits > 0, "the picture was drawn again at every key");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A picture in a macro's argument that has a character no font holds, as a
/// `;` too many in tikz, says so in the log at every compile and is put
/// back (BOX-MEMO.md §32).
#[test]
fn a_macros_picture_put_back_reports_its_missing_character_again() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-missingchar");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = "\\documentclass{article}\n\\newcommand\\wrap[1]{#1}\n\
                \\newenvironment{pic}{\\setbox0\\hbox\\bgroup}{\\egroup\\leavevmode\\box0 }\n\
                \\begin{document}\nTyped here.\n\n\\wrap{%\n\\begin{pic}\n\
                \\tracinglostchars1 \\nullfont ;\\vrule width9pt\n\\end{pic}\n}\n\\end{document}\n";
    std::fs::write(proj.join(main), text).unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO_NAMES", "none"),
        ("FLASHTEX_BOXMEMO_SPANS", "pic"),
    ];
    let host = start_host_env("missingchar", &env);
    let scratch = start_host("missingchars");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, main));
    let mut hits = 0;
    for key in 0..4 {
        let mut r = req(key + 2, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: text.find("yped").unwrap() as u64,
            delete: 0,
            insert: "q".into(),
        }];
        hits = boxmemo_hits(&compile(&mut c, &mut view, &r).done).max(hits);
        let what = format!("key {key}");
        let (p2, o2) = snapshot(&base, &proj, &out, &what);
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
        let log = std::fs::read_to_string(out.join("main.log")).unwrap();
        assert_eq!(log.matches("in font nullfont!").count(), 1, "{what}: {log}");
    }
    assert!(hits > 0, "the picture was drawn again at every key");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A figure around a picture that prints to a stream with no file open is
/// not put back once a file is open there, also where the picture was put
/// back while the figure was recorded (BOX-MEMO.md §34).
#[test]
fn a_figure_whose_picture_prints_is_drawn_again_once_the_stream_is_a_file() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-picprints");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let refused = "\\immediate\\openout5=y.dat \\immediate\\closeout5 ";
    let mut text = format!(
        "\\documentclass{{article}}\n\
         \\newenvironment{{pic}}{{\\setbox0\\hbox\\bgroup}}{{\\egroup\\leavevmode\\box0 }}\n\
         \\newenvironment{{fig}}{{\\setbox2\\hbox\\bgroup}}{{\\egroup\\leavevmode\\box2 }}\n\
         \\begin{{document}}\nTyped here.\n\n\\begin{{fig}}\n{refused}x\n\
         \\begin{{pic}}\n\\immediate\\write3{{Printed.}}\n\\vrule width 9pt\n\\end{{pic}}\n\
         \\end{{fig}}\n\n\\immediate\\closeout3 \\InputIfFileExists{{x.dat}}{{}}{{}}\n\
         \\end{{document}}\n"
    );
    std::fs::write(proj.join(main), &text).unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO_NAMES", "none"),
        ("FLASHTEX_BOXMEMO_SPANS", "pic,fig"),
    ];
    let host = start_host_env("picprints", &env);
    let scratch = start_host("picprintss");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, main));
    let mut hits = 0;
    for key in 0..12 {
        let (at, delete, insert) = match key {
            5 => (text.find(refused).unwrap(), refused.len(), ""),
            11 => (
                text.find("here.").unwrap(),
                0,
                "\\immediate\\openout3=x.dat ",
            ),
            _ => (text.find("yped").unwrap(), 0, "q"),
        };
        text.replace_range(at..at + delete, insert);
        let mut r = req(key + 2, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: at as u64,
            delete: delete as u64,
            insert: insert.into(),
        }];
        hits = boxmemo_hits(&compile(&mut c, &mut view, &r).done).max(hits);
    }
    let (p2, o2) = snapshot(&base, &proj, &out, "the file open");
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &out,
        &p2,
        &o2,
        main,
        "the file open",
    );
    assert!(hits > 0, "nothing was put back");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A picture a macro draws has the place of the call: the file, where two
/// files draw the same one at the same line, and the column, where text is
/// typed before the call (BOX-MEMO.md §33).
#[test]
fn a_macros_picture_put_back_has_the_place_of_its_call() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let env = [
        ("FLASHTEX_BOXMEMO_NAMES", "none"),
        ("FLASHTEX_BOXMEMO_SPANS", "pic"),
    ];
    let host = start_host_env("macropic", &env);
    let scratch = start_host("macropics");
    let main = "main.tex";
    for (case, tail, at) in [
        (
            "two files",
            "\\input{a}\n\n\\input{b}\n\n\\input{a}\n",
            "yped",
        ),
        ("one line", "Before \\shape\\ and after.\n", "efore"),
    ] {
        let base = common::fresh_dir("flashtex-host-macropic");
        let (proj, out) = (base.join("proj"), base.join("out"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let text = [
            "\\documentclass{article}\n",
            "\\newenvironment{pic}{\\setbox0\\hbox\\bgroup}{\\egroup\\leavevmode\\box0 }\n",
            "\\newcommand\\shape{\\begin{pic}drawn\\end{pic}}\n",
            "\\newenvironment{wrap}{}{\\shape}\n",
            "\\begin{document}\nTyped here.\n\n",
            tail,
            "\\end{document}\n",
        ]
        .concat();
        std::fs::write(proj.join(main), &text).unwrap();
        for (f, word) in [("a.tex", "one"), ("b.tex", "two")] {
            let wrap = format!("\\begin{{wrap}}\nThis is {word}\n\\end{{wrap}}\n");
            std::fs::write(proj.join(f), wrap).unwrap();
        }
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        compile(&mut c, &mut view, &req(1, &proj, &out, main));
        let mut hits = 0;
        for key in 0..3 {
            let mut r = req(key + 2, &proj, &out, main);
            r.edits = vec![Edit {
                path: main.into(),
                offset: text.find(at).unwrap() as u64,
                delete: 0,
                insert: "q".into(),
            }];
            hits = boxmemo_hits(&compile(&mut c, &mut view, &r).done);
            let what = format!("{case}, key {key}");
            let (p2, o2) = snapshot(&base, &proj, &out, &what);
            compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
        }
        assert!(hits > 0, "{case}: the picture was drawn again at every key");
        let _ = c.bye();
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// A table whose boxes TeX reports in the log (`Underfull \\hbox`), with
/// character protrusion's kerns in its cells, is put back with its
/// reports: the log and the warnings are a run from scratch's (§31, §32).
#[test]
fn a_table_put_back_prints_its_box_reports_again() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-reports");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = "\\documentclass{article}\n\\usepackage[expansion=false]{microtype}\n\
                \\begin{document}\nTyped here.\n\nEarly $x^2$ \\hbox to 200pt{words}\n\n\
                \\begin{tabular}{ll}\n\\parbox{40pt}{\\raggedright A cell, with words, on lines.} &\n\
                \\hbox to 100pt{thin} \\\\\n\
                \\parbox{30pt}{incomprehensibilities, and more. \\\\[2pt] x} & b\n\\end{tabular}\n\n\
                After.\n\\end{document}\n";
    std::fs::write(proj.join(main), text).unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO_NAMES", "none"),
        ("FLASHTEX_BOXMEMO_SPANS", "tabular"),
    ];
    let host = start_host_env("reports", &env);
    let scratch = start_host("reportss");
    let mut c = Client::connect_accepting(&host.1, &["diag-v1"]).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, main));
    // (the log from its first report to the page)
    let log = |dir: &Path| {
        let t = String::from_utf8_lossy(&std::fs::read(dir.join("main.log")).unwrap()).into_owned();
        let at = t.find("Overfull").or(t.find("Underfull")).unwrap();
        t[at..t.find("\n[1").unwrap()].to_string()
    };
    let mut hits = 0;
    for key in 0..3 {
        let mut r = req(key + 2, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: text.find("yped").unwrap() as u64,
            delete: 0,
            insert: "q".into(),
        }];
        let typed = compile(&mut c, &mut view, &r);
        hits = boxmemo_hits(&typed.done);
        let what = format!("key {key}");
        let (p2, o2) = snapshot(&base, &proj, &out, &what);
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
        assert_eq!(log(&out), log(&o2), "{what}: the log");
        // (the warnings the app lists, from a host that never saw the text)
        let mut fresh = Client::connect_accepting(&scratch.1, &["diag-v1"]).unwrap();
        let (p3, o3) = snapshot(&base, &p2, &o2, "again");
        let want = compile(&mut fresh, &mut View::default(), &req(1, &p3, &o3, main));
        // (a span's number is the host's own, and the folder differs)
        let said = |o: &Outcome, dir: &Path| {
            let dir = dir.file_name().unwrap().to_str().unwrap();
            let mut v = o.diags.clone();
            for d in &mut v {
                (d.id, d.span) = (0, None);
                d.end.iter_mut().for_each(|e| e.span = None);
            }
            format!("{v:#?}").replace(&format!("/{dir}/main.tex"), "/main.tex")
        };
        assert_eq!(said(&typed, &proj), said(&want, &p3), "{what}: warnings");
        assert!(typed.diags.len() >= 2, "{:?}", typed.diags);
        let _ = std::fs::remove_dir_all(&p3);
        let _ = std::fs::remove_dir_all(&o3);
        assert!(log(&out).matches("in paragraph at lines").count() >= 2);
    }
    assert!(hits > 0, "the table was set again at every key");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A picture a macro draws and that writes to the log is put back only at
/// the same place of the log's line (§32): after a `\message` its text begins
/// a line of its own, at a line's start it does not.
#[test]
fn a_macros_picture_put_back_writes_to_the_log_as_drawn() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-macrolog");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let text = "\\documentclass{article}\n\
                \\newenvironment{pic}{\\setbox0\\hbox\\bgroup}{\\egroup\\leavevmode\\box0 }\n\
                \\newcommand\\shape{\\begin{pic}\\immediate\\write-1{drawn}x\\end{pic}}\n\
                \\begin{document}\nTyped here.\n\nBefore \\shape\\ and after.\n\\end{document}\n";
    std::fs::write(proj.join(main), text).unwrap();
    let env = [
        ("FLASHTEX_BOXMEMO_NAMES", "none"),
        ("FLASHTEX_BOXMEMO_SPANS", "pic"),
    ];
    let host = start_host_env("macrolog", &env);
    let scratch = start_host("macrologs");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, main));
    // (the log from the text's start to the page)
    let log = |dir: &Path| {
        let t = String::from_utf8_lossy(&std::fs::read(dir.join("main.log")).unwrap()).into_owned();
        let at = t.rfind("\ndrawn").unwrap();
        t[t[..at].rfind('\n').unwrap()..t.rfind("[1").unwrap()].to_string()
    };
    let mut hits = 0;
    for (key, insert) in ["q", "q", "\\message{m}", "q"].into_iter().enumerate() {
        let mut r = req(key as i64 + 2, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: text.find("yped").unwrap() as u64,
            delete: 0,
            insert: insert.into(),
        }];
        hits = boxmemo_hits(&compile(&mut c, &mut view, &r).done);
        let what = format!("key {key}");
        let (p2, o2) = snapshot(&base, &proj, &out, &what);
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
        assert_eq!(log(&out), log(&o2), "{what}: the log");
    }
    assert!(hits > 0, "the picture was drawn again at every key");
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// A document that reads a file it has open for output (#1550: no checkpoint
/// is taken while that file has output not written out) shows every page. The
/// pages shipped without a checkpoint were left out of the count, and the
/// client was told of none, or of those after the file was closed only.
#[test]
fn a_document_that_reads_a_file_it_writes_shows_every_page() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    for closed in [false, true] {
        let base = common::fresh_dir("flashtex-host-readopen");
        let (proj, out) = (base.join("proj"), base.join("out"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let main = "main.tex";
        let mut text = String::from(
            "\\documentclass{article}\n\\newwrite\\nw\n\\begin{document}\n\\immediate\\openout\\nw=notes.txt\n",
        );
        for i in 1..=9 {
            text.push_str(&format!("Page {i}.\\immediate\\write\\nw{{line {i}}}\n"));
            if i == 3 {
                text.push_str("[\\input{notes.txt}]\n");
            }
            if i == 6 && closed {
                text.push_str("\\immediate\\closeout\\nw\n");
            }
            text.push_str("\\newpage\n");
        }
        text.push_str("\\end{document}\n");
        std::fs::write(proj.join(main), &text).unwrap();
        let host = start_host("readopen");
        let scratch = start_host("readopens");
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let o = compile(&mut c, &mut view, &req(1, &proj, &out, main));
        assert_eq!(
            o.done.int_field("pages"),
            Some(9),
            "closed {closed}: {}",
            o.done
        );
        for (key, at) in ["Page 5", "Page 5", "Page 8", "Page 2"]
            .into_iter()
            .enumerate()
        {
            let mut r = req(key as i64 + 2, &proj, &out, main);
            r.edits = vec![Edit {
                path: main.into(),
                offset: text.find(at).unwrap() as u64,
                delete: 0,
                insert: "q".into(),
            }];
            text.insert(text.find(at).unwrap(), 'q');
            let what = format!("closed {closed}, key {key}");
            let o = compile(&mut c, &mut view, &r);
            assert_eq!(o.done.int_field("pages"), Some(9), "{what}: {}", o.done);
            let (p2, o2) = snapshot(&base, &proj, &out, &what);
            compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
        }
        let _ = c.bye();
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// The size, the MD5 sum and the bytes of a file the run is writing, after a
/// restart below its opening: of what this run has written so far, as for
/// an `\input` of it, not of what the last run had left in it.
#[test]
fn the_size_and_sum_of_a_file_being_written_are_this_runs() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-sizeopen");
    let (proj, out) = (base.join("proj"), base.join("out"));
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let main = "main.tex";
    let mut text = String::from(
        "\\documentclass{article}\n\\newwrite\\nw\n\\begin{document}\n\\immediate\\openout\\nw=notes.txt\nStart.\n\\newpage\n",
    );
    for i in 1..=8 {
        text.push_str(&format!(
            "Page {i}. [\\pdffilesize{{notes.txt}}] [\\pdfmdfivesum file{{notes.txt}}] \
             [\\pdffiledump length 30{{notes.txt}}]\n\\immediate\\write\\nw{{line {i}}}\\newpage\n"
        ));
    }
    text.push_str("\\end{document}\n");
    std::fs::write(proj.join(main), &text).unwrap();
    let host = start_host("sizeopen");
    let scratch = start_host("sizeopens");
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    compile(&mut c, &mut view, &req(1, &proj, &out, main));
    for (key, at) in ["Page 5", "Page 7", "Start"].into_iter().enumerate() {
        let mut r = req(key as i64 + 2, &proj, &out, main);
        r.edits = vec![Edit {
            path: main.into(),
            offset: text.find(at).unwrap() as u64,
            delete: 0,
            insert: "q".into(),
        }];
        text.insert(text.find(at).unwrap(), 'q');
        compile(&mut c, &mut view, &r);
        let what = format!("key {key}");
        let (p2, o2) = snapshot(&base, &proj, &out, &what);
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, main, &what);
    }
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}

/// How many calls BOX-MEMO has replayed (`DONE.stages.boxmemo`).
fn boxmemo_hits(done: &Json) -> i64 {
    done.get("stages")
        .and_then(|s| s.get("boxmemo"))
        .and_then(|b| b.as_array()?.get(1)?.as_i64())
        .unwrap()
}

/// `ATTEND` during the idle save: the save gives way, the place is prepared,
/// and the save is finished at the next idle moment. The first key at the
/// place then starts on its page, and a reopen from the files, stored around
/// a preparation that took new checkpoints early or late in the document,
/// equals a scratch compile.
#[test]
fn an_attend_during_the_idle_save_is_prepared_and_the_save_goes_on() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let base = common::fresh_dir("flashtex-host-s1attend");
    let (proj, out, cache) = (base.join("proj"), base.join("out"), base.join("s0"));
    let scratch = start_host("s1atts");
    for (part, key) in [(3, false), (9, false), (3, true), (9, true)] {
        let what = format!("part {part}, key {key}");
        for d in ["proj", "out", "s0"] {
            let _ = std::fs::remove_dir_all(base.join(d));
        }
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let (main, side) = s1_doc();
        std::fs::write(proj.join("main.tex"), &main).unwrap();
        std::fs::write(proj.join("side.tex"), &side).unwrap();
        let place = {
            let h = format!("\\section{{Part {part}}}\n\n");
            (main.find(&h).unwrap() + h.len()) as u64
        };
        let slow = [
            ("FLASHTEX_S0_CACHE", cache.to_str().unwrap()),
            ("FLASHTEX_S1_LADDER", "3"),
            SAVE_SLOW,
            ("FLASHTEX_DENSE", "1"),
            ("FLASHTEX_FAR", "2"),
            ("FLASHTEX_SEGMENT_S", "0"),
        ];
        let (tx, notes) = std::sync::mpsc::channel();
        let host = start_host_lines("s1atta", &slow, Some(tx));
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut id = 0;
        s1_compile_until_unchanged(&mut c, &mut view, &proj, &out, &mut id);
        let deadline = Instant::now() + Duration::from_secs(600);
        while !std::fs::read_dir(&cache).is_ok_and(|d| {
            d.flatten()
                .any(|e| e.file_name().to_string_lossy().contains(".s1r"))
        }) {
            assert!(Instant::now() < deadline, "{what}: no rung was stored");
            std::thread::sleep(Duration::from_millis(20));
        }
        c.attend(0, Some(("main.tex", place))).unwrap();
        let l = said(&notes, "\"idle_save\"");
        assert!(
            l.contains("gave way"),
            "{what}: the save was over first: {l}"
        );
        let l = said_all(&notes, &["\"idle_save\"", "\"saved_s1\""]).remove(0);
        assert!(l.contains("done"), "{what}: {l}");
        if key {
            let mut r = req(id + 1, &proj, &out, "main.tex");
            r.edits = vec![Edit {
                path: "main.tex".into(),
                offset: place + 3,
                delete: 0,
                insert: "q".into(),
            }];
            let done = compile(&mut c, &mut view, &r).done;
            assert_eq!(
                done.get("restart_mid_page").and_then(Json::as_bool),
                Some(true),
                "{what}: the place was not prepared: {done}"
            );
        }
        drop(host); // (killed, not told to end)
        let host = start_host_env("s1attb", &slow[..2]);
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut r = req(1, &proj, &out, "main.tex");
        r.viewport = Some(S1_VIEW);
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{what}: {}", o.done);
        if !key {
            assert!(o.done.int_field("s1_pages").is_some(), "{what}: {}", o.done);
        }
        // (a folder of its own for each case: a running host does not find
        // the files of a folder removed and made again)
        let (p2, o2) = snapshot(&base, &proj, &out, &format!("r{part}{key}"));
        let w = format!("{what}, reopened");
        compare_with_scratch(&scratch.1, &view, &proj, &out, &p2, &o2, "main.tex", &w);
        let _ = c.bye();
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// (#2566) A report whose passes never settle, near main memory's end: its
/// list of readings (a `\@starttoc` file, as a table of contents is) prints
/// the full table when the last run's Summary was on page 1, which pushes
/// the Summary to page 2, and one row when it was on page 2, which brings
/// it back. The full table takes about 200,000 words more, and the word
/// lists put the end of the run without it above an eighth of main
/// memory's room and with it below.
fn alternating_report(dir: &Path) {
    let para = |i: usize| {
        format!(
            "Measurement {i} was repeated on three days with the same instrument, and the \
             spread between the days was smaller than the reading error, so the values are \
             pooled here and the pooled mean is quoted with its standard error throughout.\n\n"
        )
    };
    let paras = |r: std::ops::Range<usize>| r.map(para).collect::<String>();
    let mut table = String::new();
    for r in 0..60 {
        let cells: Vec<String> = (0..40)
            .map(|c| (r * 41 + c * 7) % 1000)
            .map(|v| format!("{}.{}", v / 10, v % 10))
            .collect();
        table.push_str(&format!("{}\\\\\n", cells.join("&")));
    }
    let mut s = format!(
        "\\documentclass{{article}}\n\\usepackage{{graphicx}}\n\\input{{terms}}\n\\makeatletter\n\
         \\newcommand\\l@reading[2]{{\\ifnum#2>1 \\shortreading\\else\\fullreading\\fi}}\n\
         \\newcommand\\listofreadings{{\\@starttoc{{lor}}}}\n\\makeatother\n\
         \\newcommand\\shortreading{{\\begin{{center}}\\resizebox{{2cm}}{{!}}{{\
         \\begin{{tabular}}{{*{{2}}{{r}}}}1.0&2.0\\\\\\end{{tabular}}}}\\end{{center}}\n\
         The readings are in the archive.\\par}}\n\
         \\newcommand\\fullreading{{\\begin{{center}}\\resizebox{{4cm}}{{!}}{{\
         \\begin{{tabular}}{{*{{40}}{{r}}}}\n{table}\\end{{tabular}}}}\\end{{center}}\n\
         The full table of readings is printed above.\\par\n{}}}\n\
         \\begin{{document}}\n\
         \\begin{{titlepage}}\\centering\\Large Pooled readings of one instrument\\end{{titlepage}}\n\
         \\section{{Readings}}\n\
         The quick brown fox jumps over the lazy dog, and the instrument reads 0.1, 2.3, 4.5, 6.7 \
         and 8.9 on its scale.\n\n{}\\listofreadings\n\n\
         \\section{{Summary}}\\addcontentsline{{lor}}{{reading}}{{Summary}}\n\
         The summary follows the readings.\n\n{}\\clearpage\n\\section{{Discussion}}\n",
        paras(100..102),
        paras(0..10),
        paras(20..28),
    );
    for k in 0..6 {
        let mut part = String::new();
        for i in 30 + 195 * k..225 + 195 * k {
            if i % 25 == 0 {
                part.push_str(&format!("\\section{{Run {}}}\n", i / 25));
            }
            part.push_str(&para(i));
        }
        std::fs::write(dir.join(format!("part{k}.tex")), part).unwrap();
        s.push_str(&format!("\\input{{part{k}}}\n"));
    }
    s.push_str("\\end{document}\n");
    std::fs::write(dir.join("main.tex"), s).unwrap();
    let mut terms = format!("\\def\\wordlist{{{}}}\n", "t".repeat(10_000));
    for i in 0..383 {
        terms.push_str(&format!(
            "\\expandafter\\edef\\csname list{i}\\endcsname{{\\wordlist}}\n"
        ));
    }
    std::fs::write(dir.join("terms.tex"), terms).unwrap();
}

/// (#2566) [`alternating_report`] in the app's host, opened after pdfTeX
/// ran it: the second pass converges with a debt near main memory's end, so
/// the compile is made again from the format, and so does that compile's.
/// The host stops there (it once asked for another compile each time and
/// never answered): `DONE` comes, after no more passes than any compile
/// has; the `.aux` and the list are those TeX Live's own pdfTeX leaves
/// after as many runs, and the pages a scratch compile's; and the host is
/// then idle. The same after a letter typed in a late chapter.
#[test]
fn passes_that_alternate_near_main_memorys_end_stop_in_the_host() {
    let Some(tl) = find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-host-alternate");
    let proj = base.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    alternating_report(&proj);
    let pdflatex = |dir: &Path, runs: usize| {
        for _ in 0..runs {
            let st = Command::new(tl.join("pdflatex"))
                .args(["-interaction=nonstopmode", "main.tex"])
                .current_dir(dir)
                .env("SOURCE_DATE_EPOCH", "0")
                .env("FORCE_SOURCE_DATE", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .status()
                .unwrap();
            assert!(st.success(), "pdflatex in {}: {st}", dir.display());
        }
    };
    // (the list says page 2 now: the next run prints one row)
    pdflatex(&proj, 2);
    let host = start_host("alternate");
    let pid = host.0.id().to_string();
    let cpu_s = || -> f64 {
        let o = Command::new("ps")
            .args(["-o", "time=", "-p", &pid])
            .output()
            .unwrap();
        let t = String::from_utf8(o.stdout).unwrap();
        t.trim()
            .split([':', '-'])
            .fold(0.0, |a, x| a * 60.0 + x.parse::<f64>().unwrap())
    };
    // (a host that never answers fails the test: `next_event` finds the
    // connection closed)
    let (answered, wait) = std::sync::mpsc::channel::<()>();
    let killer = pid.clone();
    std::thread::spawn(move || {
        if wait.recv_timeout(Duration::from_secs(600)).is_err() {
            let _ = Command::new("kill").args(["-KILL", &killer]).status();
        }
    });
    let mut c = Client::connect(&host.1).unwrap();
    let mut view = View::default();
    for id in 1..=2 {
        let mut r = req(id, &proj, &proj, "main.tex");
        if id == 2 {
            let part = std::fs::read_to_string(proj.join("part4.tex")).unwrap();
            r.edits = vec![Edit {
                path: "part4.tex".into(),
                offset: part.find("instrument").unwrap() as u64,
                delete: 1,
                insert: "j".into(),
            }];
        }
        let theirs = base.join(format!("pdftex{id}"));
        copy_dir(&proj, &theirs);
        if let Some(e) = r.edits.first() {
            let f = theirs.join(&e.path);
            let mut t = std::fs::read(&f).unwrap();
            let at = e.offset as usize;
            t.splice(at..at + 1, e.insert.bytes());
            std::fs::write(f, t).unwrap();
        }
        let o = compile(&mut c, &mut view, &r);
        assert_eq!(o.done.str_field("status"), Some("ok"), "{}", o.done);
        // (two a compile: the second leaves the files the first read)
        assert_eq!(o.done.int_field("passes"), Some(2), "{}", o.done);
        if id == 1 {
            assert_eq!(o.done.str_field("mode"), Some("cold"), "{}", o.done);
        }
        // as many runs of TeX Live's: two, and two made again. After the
        // letter three: the first pass reads what the last run read again
        // (DESIGN.md §5.4, a provisional page), which is not one of
        // pdfTeX's runs, and its files count as read, so one run fewer
        // comes before the ones made again.
        pdflatex(&theirs, if id == 1 { 4 } else { 3 });
        for f in ["main.aux", "main.lor"] {
            assert!(
                std::fs::read(proj.join(f)).unwrap() == std::fs::read(theirs.join(f)).unwrap(),
                "compile {id}: {f} differs from pdfTeX's: {}",
                o.done
            );
        }
        // what it saves when idle first (S₀ and S₁, after 2 s)
        std::thread::sleep(Duration::from_secs(8));
        let t = cpu_s();
        std::thread::sleep(Duration::from_secs(5));
        let used = cpu_s() - t;
        assert!(
            used <= 1.0,
            "compile {id}: {used} s of CPU in 5 s of idleness"
        );
    }
    let _ = answered.send(());
    let scratch = start_host("alternate-scratch");
    let p2 = base.join("scratch");
    copy_dir(&proj, &p2);
    // (the client's edit is in the buffer it sent, not on disk)
    std::fs::copy(base.join("pdftex2/part4.tex"), p2.join("part4.tex")).unwrap();
    compare_with_scratch(
        &scratch.1,
        &view,
        &proj,
        &proj,
        &p2,
        &p2,
        "main.tex",
        "the alternating report",
    );
    let _ = c.bye();
    let _ = std::fs::remove_dir_all(&base);
}
