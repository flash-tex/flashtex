//! `flashtex`: the command line on the new engine (DESIGN.md §10, row D5).
//!
//! ```text
//! flashtex build [<main.tex>|<dir>] [-o out.pdf] [--no-tools] [--host PATH] [--mode classic|unicode]
//! flashtex check [<main.tex>|<dir>] [--json] [--no-tools] [--host PATH]
//! flashtex watch [<main.tex>|<dir>] [-o out.pdf] [--interval MS] [--no-tools] [--host PATH]
//! flashtex preview [<main.tex>|<dir>] [--open] [--port N] [--editor CMD] [--no-tools] [--host PATH]
//! flashtex image [<main.tex>|<dir>|FILE.pdf] -o FILE.svg|.png [--pages LIST] [--crop] [--figure LABEL|--math CODE|--tex CODE]
//! flashtex lsp [--preview] [--port N] [--no-tools] [--host PATH]
//! flashtex pack [<main.tex>|<dir>] [-o source.zip|.tar.gz] [--strip-comments] [--add FILE]...
//! flashtex count [<main.tex>|<dir>] [--limit N] [--without LIST] [--json]
//! flashtex fmt [FILE|DIR]... [--check] [--indent N|tab]
//! flashtex new [TEMPLATE] FOLDER [--title TITLE] [--author NAME]
//! flashtex licenses [--third-party]
//! flashtex --version
//! ```
//!
//! It replaced the old engine's `flashtex` CLI (crates/flashtex-cli, deleted
//! with that engine in retirement stage S7) and was called `flashtex-v3`
//! until then (RQ6). It never links the engine: it starts `flashtex-host` as
//! a separate process and speaks display-list-v3 over its socket, as the
//! Mac app does (DESIGN.md §3).
//!
//! - `licenses` prints the licences and the GPL source offer (`licenses.rs`):
//!   this program is MIT; the engine hosts it runs are GPL-2.0-or-later, and
//!   their source is public in the repository, as the app's About panel says.
//!   `--third-party` prints the licences of the crates this program links.
//! - `--version` prints `flashtex <version> (<revision>)` (`build.rs`).
//!
//! - `build` compiles as latexmk would: a resident compile that runs
//!   bibtex, biber and makeindex when the document needs them (`--no-tools`:
//!   never), then an `export` compile, whose PDF is the one pdflatex writes
//!   (P-T2). The PDF goes to `-o`, else next to the main file. The `.aux`,
//!   `.log` and the rest go to a fresh private directory (mode 0700 on Unix)
//!   that is removed at the end, so the project gets only the PDF and two
//!   runs never share a directory.
//! - `check` compiles and prints TeX's diagnostics (`diag-v1`), as
//!   `file:line:col: severity: message`, or one JSON object a line with
//!   `--json`, and the external tools' failures. The exit status is 1 when
//!   there is an error.
//! - `watch` builds, then builds again when a source file of the project
//!   changes (checked every `--interval` ms, default 500, settled for 200 ms;
//!   the PDFs it writes are not sources), with one warm host for the whole
//!   session; Ctrl-C stops.
//!
//! Progress (`progress`): on a terminal, one status line on stderr while a
//! build runs (pass, pages, the file TeX reads, time) and a summary; not on
//! a terminal, nothing unless `--progress` (plain lines), so what scripts
//! read is unchanged. `--no-progress`, `-q`/`--quiet` turn it off.
//!
//! The mode (`--mode classic|unicode`, `$FLASHTEX_MODE`, the manifest's
//! `[project] mode`, a `% !TEX program = xelatex` line, Unicode for a preamble
//! that needs it, else Classic;
//! `mode.rs`) picks the host: `flashtex-host` with `pdflatex` for Classic,
//! `flashtex-host-unicode` with `xelatex` for Unicode (owner, Q10).
//! The host: `--host`, else `$FLASHTEX_HOST` (Unicode:
//! `$FLASHTEX_HOST_UNICODE`), else the mode's host program beside this
//! program, else on `PATH`. It needs a TeX Live (D12); the string pool
//! is found as the app finds it (`$FLASHTEX_POOL`, beside the host). It is
//! started with `--once`: if this program is killed before it connects, the
//! host notices its parent is gone, removes its socket and exits; once
//! connected, the connection's end ends it.

mod access;
mod bib;
mod count;
mod diff;
mod flow;
mod fmt;
mod image;
mod licenses;
mod lsp;
mod missing;
mod mode;
mod new;
mod pack;
mod preview;
mod progress;
mod proofread;
mod unicode_need;

use flashtex_display_list::client::{Client, CompileRequest, Event};
use flashtex_display_list::diag::Diag;
use flashtex_display_list::json::Json;
use progress::Progress;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().cloned() else {
        return usage(
            "a command: new, build, check, watch, preview, web, image, diff, pack, proofread, accessible, bib, count, missing or fmt",
        );
    };
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if matches!(cmd.as_str(), "-V" | "--version" | "version") {
        println!("{}", licenses::version_line());
        return ExitCode::SUCCESS;
    }
    if matches!(cmd.as_str(), "licenses" | "--licenses" | "--source-offer") {
        match args.get(1).map(String::as_str) {
            None => print!("{}", licenses::text()),
            Some("--third-party") => print!("{}", licenses::THIRD_PARTY),
            Some(other) => return usage(&format!("licenses: unknown argument {other:?}")),
        }
        return ExitCode::SUCCESS;
    }
    if cmd == "diff" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return diff::run(&args[1..]);
    }
    if cmd == "pack" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return pack::run(&args[1..]);
    }
    if cmd == "proofread" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return proofread::run(&args[1..]);
    }
    if cmd == "accessible" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return access::run(&args[1..]);
    }
    if cmd == "bib" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return bib::run(&args[1..]);
    }
    if cmd == "missing" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return missing::run(&args[1..]);
    }
    if cmd == "count" {
        return count::run(&args[1..]);
    }
    if cmd == "new" {
        return new::run(&args[1..]);
    }
    if cmd == "fmt" {
        return fmt::run(&args[1..]);
    }
    if cmd == "lsp" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return lsp::run(&args[1..]);
    }
    if cmd == "image" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return image::run(&args[1..]);
    }
    if cmd == "web" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return preview::web::run(&args[1..]);
    }
    if cmd == "preview" {
        leftovers::on_signal_clean_up();
        leftovers::sweep();
        return preview::run(&args[1..]);
    }
    let opts = match Opts::parse(&args[1..]) {
        Ok(o) => o,
        Err(e) => return usage(&e),
    };
    leftovers::on_signal_clean_up();
    leftovers::sweep();
    let p = Progress::new(progress::Mode::detect(opts.progress, opts.quiet));
    let result = match cmd.as_str() {
        "build" => Session::open(&opts, false, &p).and_then(|mut s| s.build(&opts, &p)),
        "check" => Session::open(&opts, false, &p).and_then(|mut s| s.check(&opts, &p)),
        "watch" => watch(&opts, &p),
        other => {
            return usage(&format!(
            "unknown command {other:?} (use build, check, watch, preview, web, lsp, diff, pack, proofread, accessible, bib, count, missing, fmt or licenses)"
        ))
        }
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            p.end();
            eprintln!("flashtex: {e}");
            ExitCode::from(1)
        }
    }
}

const USAGE: &str = "usage: flashtex build|check|watch [<main.tex>|<dir>] [-o out.pdf] [--json] [--no-tools] [--interval MS] [--host PATH] [--mode classic|unicode] [--progress|--no-progress] [-q|--quiet]\n       flashtex preview [<main.tex>|<dir>] [--open] [--port N] [--editor CMD] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]\n       flashtex web [<main.tex>|<dir>] [-o paper.html] [--title TITLE] [--notes] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]   (one web page, to put anywhere)\n       flashtex web [<main.tex>|<dir>] --reflow|-o paper.epub [--title TITLE] [--lang TAG] [...]   (text that fits the screen; an e-book)\n       flashtex image [<main.tex>|<dir>|FILE.pdf] -o FILE.svg|FILE.png [--pages 1,3-5] [--crop] [--dpi N] [--transparent] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]\n       flashtex image [<main.tex>|<dir>] --figure LABEL|--math FORMULA|--tex LATEX -o FILE.svg|FILE.png [...]   (one figure, or a formula with the document's macros)\n       flashtex lsp [--preview] [--port N] [--no-tools] [--host PATH] [--mode classic|unicode]   (a language server, for editors)\n       flashtex diff OLD NEW [-o diff.pdf] [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]\n       flashtex diff --git REV [<main.tex>|<dir>] [-o diff.pdf] [...]   (exit 0 same, 1 different, 2 trouble)\n       flashtex pack [<main.tex>|<dir>] [-o source.zip|.tar.gz] [--strip-comments] [--add FILE]... [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]\n       flashtex proofread [<main.tex>|<dir>] [--dpi N] [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]   (exit 0 nothing found, 1 something, 2 trouble)\n       flashtex accessible [<main.tex>|<dir>] [-o out.pdf] [--lang TAG] [--title TITLE] [--header-rows N] [--standard ua-1|ua-2] [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]   (a PDF for screen readers, and what is left to do; exit 0 nothing, 1 something, 2 trouble)\n       flashtex bib [<main.tex>|<dir>] [-o cited.bib] [--unused] [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]   (what is wrong with the works cited; -o: a database of just those)\n       flashtex bib FILE.bib... [--json] [-q]\n       flashtex count [<main.tex>|<dir>] [--limit N] [--without headings,captions,footnotes,abstract,appendix] [--json] [-q]   (words, by section; exit 1 over the limit)\n       flashtex missing [<main.tex>|<dir>] [--install] [--json] [--host PATH] [--mode classic|unicode] [-q]   (what it loads that this TeX Live lacks, and what installs it)\n       flashtex fmt [FILE|DIR]... [--check] [--indent N|tab] [-q]   (- : standard input to standard output)\n       flashtex new [article|conference|thesis|homework|notes|talk|poster|letter|cv|<template folder>] <folder> [--title TITLE] [--author NAME]   (a paper to start from; alone: the list)\n       flashtex licenses [--third-party]   (the licences and the GPL source offer)\n       flashtex --version";

fn usage(why: &str) -> ExitCode {
    eprintln!("flashtex: {why}\n{USAGE}");
    ExitCode::from(2)
}

/// The parsed options.
#[derive(Clone, Debug, Default)]
struct Opts {
    target: Option<PathBuf>,
    out: Option<PathBuf>,
    json: bool,
    tools: bool,
    interval_ms: u64,
    host: Option<PathBuf>,
    /// `--mode`.
    mode: Option<String>,
    /// `--progress` (Some(true)), `--no-progress` (Some(false)); none: on
    /// when stderr is a terminal (`progress::Mode`).
    progress: Option<bool>,
    /// `--quiet`: no progress and no line for a successful build.
    quiet: bool,
    /// The project itself, when it is not `target`'s (`--overlay`:
    /// a private copy of the folder). Not an option.
    project: Option<Project>,
}

impl Opts {
    fn parse(a: &[String]) -> Result<Opts, String> {
        let mut o = Opts {
            tools: true,
            interval_ms: 500,
            ..Opts::default()
        };
        let mut i = 0;
        while i < a.len() {
            let v = a.get(i + 1);
            match a[i].as_str() {
                "-o" | "--output" => o.out = Some(v.ok_or("-o needs a file")?.into()),
                "--host" => o.host = Some(v.ok_or("--host needs a path")?.into()),
                "--mode" => o.mode = Some(v.ok_or("--mode needs classic or unicode")?.clone()),
                "--interval" => {
                    o.interval_ms = v
                        .and_then(|s| s.parse().ok())
                        .ok_or("--interval needs milliseconds")?
                }
                "--json" => {
                    o.json = true;
                    i += 1;
                    continue;
                }
                "--no-tools" => {
                    o.tools = false;
                    i += 1;
                    continue;
                }
                "--progress" | "--no-progress" => {
                    o.progress = Some(a[i] == "--progress");
                    i += 1;
                    continue;
                }
                "-q" | "--quiet" => {
                    o.quiet = true;
                    i += 1;
                    continue;
                }
                s if s.starts_with('-') => return Err(format!("unknown option {s}")),
                s => {
                    if o.target.is_some() {
                        return Err(format!("one main file or directory, not also {s}"));
                    }
                    o.target = Some(s.into());
                    i += 1;
                    continue;
                }
            }
            i += 2;
        }
        Ok(o)
    }
}

/// A path without Windows' verbatim prefix (`\\?\C:\…` → `C:\…`), which
/// `canonicalize` adds and which neither TeX nor the host expects; a
/// verbatim UNC path (`\\?\UNC\…`) is kept. Other paths pass unchanged.
fn simplified(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p,
    }
}

/// The project: its root directory and the main file relative to it.
#[derive(Debug, Clone, PartialEq)]
struct Project {
    root: PathBuf,
    main: String,
}

impl Project {
    /// `main.tex` → its folder and name; a directory → its only `.tex`
    /// with `\documentclass`, or `main.tex`.
    fn resolve(target: Option<&Path>) -> Result<Project, String> {
        let t = target
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let t = simplified(std::fs::canonicalize(&t).map_err(|e| format!("{}: {e}", t.display()))?);
        if t.is_file() {
            let root = t.parent().ok_or("no parent directory")?.to_path_buf();
            let main = t
                .file_name()
                .ok_or("no file name")?
                .to_string_lossy()
                .into_owned();
            return Ok(Project { root, main });
        }
        let mut mains: Vec<String> = std::fs::read_dir(&t)
            .map_err(|e| format!("{}: {e}", t.display()))?
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tex"))
            .filter(|n| std::fs::read_to_string(t.join(n)).is_ok_and(|s| declares_class(&s)))
            .collect();
        mains.sort();
        let main = match mains.as_slice() {
            [one] => one.clone(),
            _ if t.join("main.tex").is_file() => "main.tex".into(),
            [] => {
                return Err(format!(
                    "{}: no .tex file with \\documentclass",
                    t.display()
                ))
            }
            many => {
                return Err(format!(
                    "{}: several main files ({}); name one",
                    t.display(),
                    many.join(", ")
                ))
            }
        };
        Ok(Project { root: t, main })
    }

    fn jobname(&self) -> String {
        self.main
            .strip_suffix(".tex")
            .unwrap_or(&self.main)
            .to_string()
    }

    /// The progress cache file for this main file (`progress::cache_file`).
    fn cache_file(&self) -> Option<PathBuf> {
        progress::cache_file(&self.root.join(&self.main))
    }

    /// The last build's page count, when progress is shown.
    fn expected_pages(&self, p: &Progress) -> Option<usize> {
        if !p.on() {
            return None;
        }
        self.cache_file().and_then(|f| progress::read_expected(&f))
    }

    /// Where `build` writes the PDF.
    fn target(&self, out: Option<&Path>) -> PathBuf {
        out.map(Path::to_path_buf)
            .unwrap_or_else(|| self.root.join(format!("{}.pdf", self.jobname())))
    }
}

/// A `\documentclass` outside a comment.
fn declares_class(s: &str) -> bool {
    s.lines().any(|l| {
        l.split('%')
            .next()
            .unwrap_or("")
            .contains("\\documentclass")
    })
}

/// A fresh private directory for one run's `.aux`, `.log` and the rest:
/// created new (never an existing one, so no other user's directory is
/// used), mode 0700 on Unix, removed when dropped.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<WorkDir, String> {
        let tmp = simplified(std::env::temp_dir());
        for n in 0..100u32 {
            let d = tmp.join(format!(
                "flashtex-build-{}-{}-{n}",
                std::process::id(),
                nanos()
            ));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            match b.create(&d) {
                Ok(()) => {
                    leftovers::add(leftovers::Item::Dir(d.clone()));
                    return Ok(WorkDir(d));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", d.display())),
            }
        }
        Err("could not create a private work directory".into())
    }

    /// The compiles' output directory. A subdirectory, so that what the
    /// host makes beside it (an export's copy, `out.export`) is in this
    /// private directory too, and removed with it.
    fn out(&self) -> PathBuf {
        self.0.join("out")
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        leftovers::remove(&leftovers::Item::Dir(self.0.clone()));
    }
}

/// The engine host, running for this command.
struct Host {
    child: Child,
    socket: PathBuf,
}

impl Host {
    fn exe_name(m: mode::Mode) -> String {
        format!("{}{}", m.host(), std::env::consts::EXE_SUFFIX)
    }

    fn locate(explicit: Option<&Path>, m: mode::Mode) -> Result<PathBuf, String> {
        if let Some(p) = explicit {
            return Ok(p.into());
        }
        if let Ok(p) = std::env::var(m.host_env()) {
            if !p.is_empty() {
                return Ok(p.into());
            }
        }
        if let Some(beside) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join(Self::exe_name(m))))
        {
            if beside.is_file() {
                return Ok(beside);
            }
        }
        for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
            let p = dir.join(Self::exe_name(m));
            if p.is_file() {
                return Ok(p);
            }
        }
        Err(format!(
            "{} not found (--host PATH, ${}, beside flashtex, or on PATH)",
            m.host(),
            m.host_env()
        ))
    }

    /// The engine's string pool, as the app finds it: beside the host (a
    /// bundle), beside this program, else a checkout's
    /// `crates/flashtex-engine/pdftex.pool` above the host (development).
    fn pool(exe: &Path) -> Option<PathBuf> {
        let mut c: Vec<PathBuf> = vec![exe.with_file_name("pdftex.pool")];
        if let Ok(me) = std::env::current_exe() {
            c.push(me.with_file_name("pdftex.pool"));
        }
        let abs = simplified(std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf()));
        c.extend(
            abs.ancestors()
                .map(|d| d.join("crates/flashtex-engine/pdftex.pool")),
        );
        c.into_iter().find(|p| p.is_file())
    }

    /// `warm`: the host warms its engine up first (a watch session keeps it).
    fn start(exe: &Path, warm: bool) -> Result<Host, String> {
        let socket = simplified(std::env::temp_dir()).join(format!(
            "ftx-v3-{}-{}.sock",
            std::process::id(),
            nanos()
        ));
        let mut cmd = Command::new(exe);
        // --once: the host serves this program only, and goes when it goes
        // (also when it is killed before it connects); --accept-timeout
        // bounds the wait for the connection.
        cmd.args([
            "--socket",
            &socket.to_string_lossy(),
            "--once",
            "--accept-timeout",
            "600",
        ]);
        if !warm {
            cmd.arg("--no-warm");
        }
        if std::env::var_os("FLASHTEX_POOL").is_none() {
            if let Some(pool) = Self::pool(exe) {
                cmd.env("FLASHTEX_POOL", pool);
            }
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        leftovers::unblock_signals_in_child(&mut cmd);
        let child = leftovers::start(&mut cmd).map_err(|e| format!("{}: {e}", exe.display()))?;
        leftovers::add(leftovers::Item::File(socket.clone()));
        Ok(Host { child, socket })
    }

    /// Connects once the host listens (it prepares the format first).
    /// `progress`: accept the `progress-v1` heartbeat (spec §6.8).
    fn connect(&mut self, progress: bool) -> Result<Client, String> {
        let t0 = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().map_err(|e| e.to_string())? {
                return Err(format!(
                    "the engine host exited before it listened ({status})"
                ));
            }
            if self.socket.exists() {
                let caps: &[&str] = if progress {
                    &[
                        flashtex_display_list::diag::CAPABILITY,
                        flashtex_display_list::PROGRESS_CAPABILITY,
                    ]
                } else {
                    &[flashtex_display_list::diag::CAPABILITY]
                };
                if let Ok(c) = Client::connect_accepting(&self.socket, caps) {
                    return Ok(c);
                }
            }
            if t0.elapsed() > Duration::from_secs(600) {
                return Err("the engine host did not listen within 10 minutes".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
        leftovers::remove(&leftovers::Item::Process(self.child.id()));
        leftovers::remove(&leftovers::Item::File(self.socket.clone()));
    }
}

/// What a run leaves in the temporary directory (its work directory, the
/// host's socket) and the host process: removed by `Drop` on a normal end,
/// and here when a signal ends the program, which skips `Drop` (Ctrl-C is
/// how `watch` normally stops). Unix: SIGINT, SIGTERM and SIGHUP are blocked
/// in every thread and taken by one thread with `sigwait`, which cleans up
/// and exits (128 + the signal), so the clean-up is ordinary code, not a
/// signal handler. Windows: a console control handler (Ctrl-C, Ctrl-Break,
/// closing the console) runs on its own thread and does the same. A run
/// killed outright (SIGKILL, a crash) is swept by the next run (`sweep`, Unix).
mod leftovers {
    use std::path::PathBuf;
    use std::sync::Mutex;

    #[derive(Clone, PartialEq, Debug)]
    pub enum Item {
        Dir(PathBuf),
        File(PathBuf),
        Process(u32),
    }

    /// None: the clean-up is done, and the program about to end.
    static ITEMS: List = List(Mutex::new(Some(Vec::new())));

    struct List(Mutex<Option<Vec<Item>>>);

    impl List {
        fn start(&self, cmd: &mut std::process::Command) -> std::io::Result<std::process::Child> {
            let mut list = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some(list) = &mut *list else {
                return Err(std::io::Error::other("the program is ending"));
            };
            let child = cmd.spawn()?;
            list.push(Item::Process(child.id()));
            Ok(child)
        }

        fn take(&self) -> Vec<Item> {
            let mut list = self.0.lock().unwrap_or_else(|e| e.into_inner());
            list.take().unwrap_or_default()
        }
    }

    /// Starts a program that `clean_up` ends. Started and listed under one
    /// lock, and not at all once `clean_up` has run: a host started by one
    /// thread while another ended this program was left behind, and as it
    /// never saw its parent (`--once`), waited its ten minutes out.
    pub fn start(cmd: &mut std::process::Command) -> std::io::Result<std::process::Child> {
        ITEMS.start(cmd)
    }

    pub fn add(i: Item) {
        if let Ok(mut v) = ITEMS.0.lock() {
            if let Some(v) = &mut *v {
                v.push(i);
            }
        }
    }

    pub fn remove(i: &Item) {
        if let Ok(mut v) = ITEMS.0.lock() {
            if let Some(v) = &mut *v {
                v.retain(|x| x != i);
            }
        }
    }

    /// Kills the host, then removes the files and directories. Nothing is
    /// started after it.
    pub fn clean_up() {
        let items = ITEMS.take();
        for i in &items {
            if let Item::Process(pid) = i {
                kill(*pid);
            }
        }
        for i in &items {
            match i {
                Item::Dir(d) => {
                    let _ = std::fs::remove_dir_all(d);
                }
                Item::File(f) => {
                    let _ = std::fs::remove_file(f);
                }
                Item::Process(_) => {}
            }
        }
    }

    #[cfg(unix)]
    fn kill(pid: u32) {
        // SAFETY: kill(2) with a pid this program started.
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGKILL);
        }
    }

    #[cfg(windows)]
    fn kill(pid: u32) {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    #[cfg(unix)]
    fn signals() -> libc::sigset_t {
        // SAFETY: a zeroed sigset_t initialised by sigemptyset.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            for s in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
                libc::sigaddset(&mut set, s);
            }
            set
        }
    }

    /// Called first in `main`, before any thread is started (the blocked
    /// set is inherited by the threads started after it).
    #[cfg(unix)]
    pub fn on_signal_clean_up() {
        let set = signals();
        // SAFETY: blocks the signals in this (the only) thread; the waiter
        // thread below inherits the mask and takes them with sigwait.
        unsafe {
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
        std::thread::spawn(move || {
            let mut sig: libc::c_int = 0;
            // SAFETY: sigwait on the blocked set.
            if unsafe { libc::sigwait(&set, &mut sig) } == 0 {
                clean_up();
                std::process::exit(128 + sig);
            }
        });
    }

    /// The host is started with the default signal mask, not this program's.
    #[cfg(unix)]
    pub fn unblock_signals_in_child(cmd: &mut std::process::Command) {
        use std::os::unix::process::CommandExt;
        // SAFETY: pthread_sigmask is async-signal-safe (between fork and exec).
        unsafe {
            cmd.pre_exec(|| {
                let set = signals();
                libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    pub fn on_signal_clean_up() {
        extern "system" fn handler(_ctrl: u32) -> i32 {
            clean_up();
            std::process::exit(130);
        }
        extern "system" {
            fn SetConsoleCtrlHandler(
                handler: Option<extern "system" fn(u32) -> i32>,
                add: i32,
            ) -> i32;
        }
        // SAFETY: registers a handler Windows runs on a thread of its own.
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }

    #[cfg(windows)]
    pub fn unblock_signals_in_child(_cmd: &mut std::process::Command) {}

    #[cfg(not(any(unix, windows)))]
    pub fn on_signal_clean_up() {}

    #[cfg(not(any(unix, windows)))]
    pub fn unblock_signals_in_child(_cmd: &mut std::process::Command) {}

    #[cfg(all(test, unix))]
    #[test]
    fn what_is_started_is_listed_and_nothing_starts_after_the_clean_up() {
        let list = List(Mutex::new(Some(Vec::new())));
        let mut child = list
            .start(std::process::Command::new("sleep").arg("60"))
            .unwrap();
        let had = list.take();
        assert_eq!(had, [Item::Process(child.id())]);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(list.start(&mut std::process::Command::new("true")).is_err());
    }

    /// The pid in a leftover's name: `flashtex-build-<pid>-…` (a work
    /// directory), `flashtex-v3-<pid>-…` (a work directory of this program
    /// before it was renamed `flashtex`, retirement plan S7, RQ6) or
    /// `ftx-v3-<pid>-….sock` (a host socket).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn owner(name: &str) -> Option<u32> {
        let rest = name
            .strip_prefix("flashtex-build-")
            .or_else(|| name.strip_prefix("flashtex-v3-"))
            .or_else(|| name.strip_prefix("ftx-v3-"))?;
        let (pid, more) = rest.split_once('-')?;
        if more.is_empty()
            || name.starts_with("flashtex-build-test-")
            || name.starts_with("flashtex-v3-test-")
        {
            return None;
        }
        pid.parse().ok()
    }

    /// Removes the leftovers of runs that ended without cleaning up (killed
    /// outright): those in the temporary directory whose pid is not running.
    /// Unix only (where a pid can be checked without another crate);
    /// Windows relies on the console handler.
    pub fn sweep() {
        #[cfg(unix)]
        {
            let tmp = std::env::temp_dir();
            let Ok(rd) = std::fs::read_dir(&tmp) else {
                return;
            };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let Some(pid) = owner(&name) else { continue };
                if pid == std::process::id() || alive(pid) {
                    continue;
                }
                // Only our own: a directory or socket another user made is not touched.
                let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                    continue;
                };
                use std::os::unix::fs::MetadataExt;
                // SAFETY: getuid has no preconditions.
                if meta.uid() != unsafe { libc::getuid() } {
                    continue;
                }
                if meta.is_dir() {
                    let _ = std::fs::remove_dir_all(e.path());
                } else {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }

    #[cfg(unix)]
    fn alive(pid: u32) -> bool {
        // SAFETY: kill(pid, 0) only checks.
        let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// The start of an error that means the host is gone (it crashed, or the
/// connection broke): `watch` starts another one.
const HOST_LOST: &str = "lost the host: ";

/// What one compile reported.
#[derive(Default)]
struct Outcome {
    status: String,
    pdf: Option<PathBuf>,
    /// `DONE.log`: an export's is in its own directory (`<out>.export`),
    /// not the session's.
    log: Option<PathBuf>,
    /// `DONE.pages`.
    pages: Option<usize>,
    diags: Vec<Diag>,
    /// Plain `DIAGNOSTIC`s (a host without `diag-v1`).
    plain: Vec<Json>,
    /// External tools that did not succeed: "bibtex: errors".
    tool_failures: Vec<String>,
    /// Tools the host did not run, and why: "bibtex not run: not found: refs".
    tool_notes: Vec<String>,
}

impl Outcome {
    /// How many errors TeX told of.
    fn errors(&self) -> usize {
        self.diags.iter().filter(|d| is_error(d)).count()
    }
}

/// The export's log (`DONE.log`) asks for another run.
fn rerun_warned(log: Option<&Path>) -> bool {
    log.and_then(|f| std::fs::read_to_string(f).ok())
        .is_some_and(|l| l.contains("Rerun to get") || l.contains("Rerun LaTeX"))
}

/// What `compile` keeps of what the host says of the pages.
enum Keep<'a> {
    Nothing,
    /// `diff`: the fonts' encodings, the images, and the export's pages and
    /// forms; and as `Pages`, when that is wanted too.
    Words(&'a mut diff::Capture, Option<&'a mut preview::doc::Kept>),
    /// `web`: the pages' links and where they go.
    Pages(&'a mut preview::doc::Kept),
}

/// Sends `req` and reads to its `DONE`; with external tools, on to the
/// cycle's `settled` (the follow-up compiles report under the same id).
/// `p` is told what the messages say (it shows them only when it is on).
fn compile(
    c: &mut Client,
    req: &CompileRequest,
    p: &Progress,
    mut keep: Keep,
) -> Result<Outcome, String> {
    c.compile(req).map_err(|e| format!("{HOST_LOST}{e}"))?;
    let mut out = Outcome::default();
    let tools = req.external_tools.as_deref() == Some("auto");
    // (a settled export runs the tools before its `DONE`)
    let (mut done, mut settled) = (false, !tools || req.settle);
    // What each tool said of each file, the last time it ran.
    let mut said = ToolRuns::default();
    while !(done && settled) {
        let Some(ev) = c.next_event().map_err(|e| format!("{HOST_LOST}{e}"))? else {
            return Err(format!("{HOST_LOST}the host closed the connection"));
        };
        if let Keep::Pages(kept) | Keep::Words(_, Some(kept)) = &mut keep {
            if let Some(u) = preview::doc::Update::of(&ev, 1) {
                kept.apply(u);
            }
        }
        match ev {
            Event::Started(j) if j.int_field("id") == Some(req.id) => {
                let follow_up = j.str_field("cause") == Some("tools");
                p.started(j.str_field("mode").unwrap_or("resident"), follow_up);
                // A follow-up compile with what the tools made: its rows replace the last ones.
                if follow_up {
                    out.diags.clear();
                    out.plain.clear();
                    done = false;
                }
            }
            Event::Diag(d) if d.id == req.id => out.diags.extend(said.diag(d)),
            Event::Diagnostic(j) if j.int_field("id") == Some(req.id) => out.plain.push(j),
            Event::Other(flashtex_display_list::kind::PROGRESS, body) if p.on() => {
                let j = std::str::from_utf8(&body)
                    .ok()
                    .and_then(|t| Json::parse(t).ok());
                if let Some(j) = j.filter(|j| j.int_field("id") == Some(req.id)) {
                    p.heartbeat(
                        j.int_field("pass").unwrap_or(1).max(1) as usize,
                        j.int_field("page").unwrap_or(0).max(0) as usize,
                        j.str_field("file"),
                    );
                }
            }
            Event::Font(f) => {
                if let Keep::Words(cap, _) = &mut keep {
                    cap.font(f);
                }
            }
            Event::Image(j) => {
                if let Keep::Words(cap, _) = &mut keep {
                    cap.image(j);
                }
            }
            Event::Page(page) if req.export => {
                if !req.settle {
                    p.export_page();
                }
                if let Keep::Words(cap, _) = &mut keep {
                    cap.page(page);
                }
            }
            Event::Form(form) if req.export => {
                if let Keep::Words(cap, _) = &mut keep {
                    cap.forms.insert(form.index, form);
                }
            }
            Event::Done(j) if j.int_field("id") == Some(req.id) => {
                done = true;
                p.done(j.int_field("pages").map(|n| n.max(0) as usize));
                out.status = j.str_field("status").unwrap_or("?").into();
                out.pdf = j.str_field("pdf").map(PathBuf::from);
                out.log = j.str_field("log").map(PathBuf::from);
                out.pages = j.int_field("pages").map(|n| n.max(0) as usize);
                let told = out.diags.iter().any(is_error)
                    || (out.plain.iter()).any(|j| j.str_field("severity") == Some("error"));
                if !told {
                    out.diags.extend(never_started(&c.hello, req, &j));
                }
            }
            Event::Tool(j) if j.int_field("id") == Some(req.id) => match j.str_field("event") {
                Some("run") => {
                    let run = said.run(&j);
                    p.tool(&run.tool, &run.file);
                }
                Some("skip") => out.tool_notes.push(format!(
                    "{} not run: {}",
                    j.str_field("tool").unwrap_or("tool"),
                    j.str_field("reason").unwrap_or("skipped")
                )),
                Some("done") => said.done(&j),
                Some("settled") => settled = true,
                _ => {}
            },
            Event::Error(j) if j.int_field("id").is_none_or(|i| i == req.id) => {
                return Err(format!(
                    "host error: {}",
                    j.str_field("message").unwrap_or("?")
                ));
            }
            _ => {}
        }
    }
    for run in said.0 {
        out.diags.extend(run.diags);
        out.tool_failures.extend(run.failure);
    }
    Ok(out)
}

/// The error of a compile that ended (`done`) with nothing typeset and no
/// error said: TeX did not start. The host's HELLO says when that is because
/// it has no TeX files, or no format to start from.
fn never_started(hello: &Json, req: &CompileRequest, done: &Json) -> Option<Diag> {
    let status = done.str_field("status");
    if !matches!(status, Some("error" | "failed")) || done.int_field("pages") != Some(0) {
        return None;
    }
    let texmf = hello.get("texmf");
    let without = |what| texmf.and_then(|t| t.get(what)) == Some(&Json::Null);
    let no_files = (without("texlive") && without("bundle"))
        .then(|| "there is no TeX Live on this computer, and no TeX bundle".to_string());
    let formats = texmf.and_then(|t| t.get("formats"));
    let formats = formats.and_then(Json::as_array).unwrap_or_default();
    let no_format = formats.iter().find_map(|f| {
        let error = f.str_field("error")?;
        let its = f.str_field("name") == Some(req.format.as_str());
        (its && f.str_field("status") == Some("failed")).then(|| error.trim().to_string())
    });
    let said = done.str_field("stderr").unwrap_or_default().lines();
    let last = said.map(str::trim).rfind(|l| !l.is_empty());
    let why = no_files
        .or(no_format)
        .or_else(|| last.map(String::from))
        .unwrap_or_else(|| "it ended without saying why".into());
    Some(Diag {
        id: req.id,
        severity: Some(flashtex_display_list::diag::Severity::Error),
        code: "engine/not-started".into(),
        origin: "engine".into(),
        message: format!("TeX did not start: {why}"),
        fatal: true,
        ..Diag::default()
    })
}

/// A bibliography or index program's run on one file.
struct ToolRun {
    tool: String,
    file: String,
    runs: bool,
    diags: Vec<Diag>,
    failure: Option<String>,
}

/// What each of those programs said of each file, the last time it ran: kept
/// apart from TeX's, which the compile that follows them replaces.
#[derive(Default)]
struct ToolRuns(Vec<ToolRun>);

impl ToolRuns {
    /// `TOOL` with the event `run`.
    fn run(&mut self, j: &Json) -> &ToolRun {
        let get = |k: &str, none: &str| j.str_field(k).unwrap_or(none).to_string();
        let run = ToolRun {
            tool: get("tool", "tool"),
            file: get("file", ""),
            runs: true,
            diags: Vec::new(),
            failure: None,
        };
        self.0
            .retain(|r| (&r.tool, &r.file) != (&run.tool, &run.file));
        self.0.push(run);
        &self.0[self.0.len() - 1]
    }

    /// Keeps `d` if the program that runs said it, else gives it back.
    fn diag(&mut self, d: Diag) -> Option<Diag> {
        match self.0.last_mut().filter(|r| r.runs && r.tool == d.origin) {
            Some(run) => run.diags.push(d),
            None => return Some(d),
        }
        None
    }

    /// `TOOL` with the event `done`.
    fn done(&mut self, j: &Json) {
        let Some(run) = self.0.last_mut() else { return };
        run.runs = false;
        let status = j.str_field("status").unwrap_or("?");
        if status != "ok" && status != "warnings" {
            let what = j.str_field("message").map(|m| format!(" ({m})"));
            let what = what.unwrap_or_default();
            run.failure = Some(format!("{}: {status}{what}", run.tool));
        }
    }
}

/// `file` relative to the project root when it is inside it (any of the
/// root's spellings: as given, canonical, macOS's /private/var for /var),
/// with either separator; else as given.
fn relative(file: &str, root: &Path) -> String {
    let f = file
        .strip_prefix("./")
        .or_else(|| file.strip_prefix(".\\"))
        .unwrap_or(file);
    let fp = Path::new(f);
    let real = simplified(std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()));
    let short = PathBuf::from(root.to_string_lossy().replacen("/private/var/", "/var/", 1));
    for r in [root.to_path_buf(), real, short] {
        if let Ok(rest) = fp.strip_prefix(&r) {
            return rest.to_string_lossy().into_owned();
        }
    }
    f.to_string()
}

/// One diagnostic as a line: `file:line:col: severity: message`, the
/// column (1-based) where the reported token starts (`range`), else TeX's split.
fn line_of(d: &Diag, root: &Path) -> String {
    let file = d.file.as_deref().map(|f| relative(f, root));
    let col = d.range.map(|r| r.0).or(d.col);
    let at = match (&file, d.line, col) {
        (Some(f), Some(l), Some(c)) => format!("{f}:{l}:{}: ", c + 1),
        (Some(f), Some(l), None) => format!("{f}:{l}: "),
        (Some(f), None, _) => format!("{f}: "),
        _ => String::new(),
    };
    let sev = d.severity.map(|s| s.as_str()).unwrap_or("error");
    format!("{at}{sev}: {}", d.message)
}

fn is_error(d: &Diag) -> bool {
    d.severity.map(|s| s.as_str() == "error").unwrap_or(true)
}

/// A host, its connection and a private work directory: one per command,
/// one for a whole `watch` session.
struct Session {
    project: Project,
    /// The mode, and so the host and the format.
    mode: mode::Resolved,
    // Before the connection and the work directory: fields are dropped in
    // this order, and a host that sees its connection close says so on
    // stderr, if it is not stopped by then.
    _host: Host,
    work: WorkDir,
    client: Client,
    next_id: i64,
    /// A preview's: a program whose input is as it was does not run again.
    said: ToolRuns,
}

impl Session {
    fn open(o: &Opts, warm: bool, p: &Progress) -> Result<Session, String> {
        Session::open_telling(o, warm, p, p.on())
    }

    /// `heartbeat`: the host says how far a compile is (`progress-v1`).
    fn open_telling(
        o: &Opts,
        warm: bool,
        p: &Progress,
        heartbeat: bool,
    ) -> Result<Session, String> {
        let project = match &o.project {
            Some(p) => p.clone(),
            None => Project::resolve(o.target.as_deref())?,
        };
        let mode = mode::resolve(
            o.mode.as_deref(),
            std::env::var("FLASHTEX_MODE").ok(),
            &project.root,
            &project.main,
        )?;
        // A mode other than the default is said, with what chose it; what
        // could not be followed always is.
        if mode.source != "default" && !o.quiet && !o.json {
            eprintln!("flashtex: {} mode ({})", mode.mode.name(), mode.source);
        }
        for w in &mode.warnings {
            eprintln!("flashtex: warning: {w}");
        }
        p.begin(&project.main, &project.root, project.expected_pages(p));
        let started = (|| {
            let work = WorkDir::new()?;
            let exe = Host::locate(o.host.as_deref(), mode.mode)?;
            let mut host = Host::start(&exe, warm)?;
            let client = host.connect(heartbeat)?;
            Ok::<_, String>((work, host, client))
        })();
        let (work, host, client) = started.inspect_err(|_| {
            p.end();
        })?;
        Ok(Session {
            project,
            mode,
            work,
            client,
            next_id: 1,
            _host: host,
            said: ToolRuns::default(),
        })
    }

    fn request(&mut self, tools: bool, export: bool) -> CompileRequest {
        let p = &self.project;
        let mut r = CompileRequest::new(self.next_id, &p.root.to_string_lossy(), &p.main);
        self.next_id += 1;
        r.output_dir = Some(self.work.out().to_string_lossy().into_owned());
        r.jobname = Some(p.jobname());
        r.format = self.mode.format.to_string();
        r.export = export;
        if !export {
            r.external_tools = Some(if tools { "auto" } else { "off" }.into());
        }
        r
    }

    /// The host takes COMPILE's `what` (one of HELLO's `capabilities`).
    fn host_takes(&self, what: &str) -> bool {
        let caps = self.client.hello.get("capabilities");
        caps.and_then(Json::as_array)
            .is_some_and(|c| c.iter().any(|c| c.as_str() == Some(what)))
    }

    /// The host makes a whole build without the resident engine (Classic
    /// mode's does): quicker for a document nobody edits meanwhile.
    fn settles(&self) -> bool {
        let off = std::env::var("FLASHTEX_SETTLED_EXPORT").is_ok_and(|v| v == "off");
        self.host_takes("settled-export") && !off
    }

    /// The document of `r` (a `request` without `export`), from nothing to
    /// its PDF: a settled export, or from a host that has none (Unicode
    /// mode's) a resident compile and then the export. The diagnostics and
    /// what the tools said are the finished document's either way.
    fn typeset(&mut self, mut r: CompileRequest, p: &Progress) -> Result<Outcome, String> {
        if self.settles() {
            (r.export, r.settle) = (true, true);
            return compile(&mut self.client, &r, p, Keep::Nothing);
        }
        let first = compile(&mut self.client, &r, p, Keep::Nothing)?;
        r.id = self.next_id;
        self.next_id += 1;
        (r.export, r.external_tools) = (true, None);
        let export = compile(&mut self.client, &r, p, Keep::Nothing)?;
        Ok(Outcome {
            status: export.status,
            pdf: export.pdf,
            log: export.log,
            pages: export.pages,
            ..first
        })
    }

    /// `build`: the document's passes and tools, and its PDF.
    /// The progress line goes whatever the result.
    fn build(&mut self, o: &Opts, p: &Progress) -> Result<ExitCode, String> {
        let r = self.build_with(o, p);
        p.end();
        r
    }

    /// The document, its PDF and what the host says of its pages (`web`);
    /// what went wrong is printed. One build where the host sends the pages
    /// of a settled export, else a resident compile and then the export.
    fn typeset_pages(
        &mut self,
        o: &Opts,
        p: &Progress,
    ) -> Result<(Outcome, preview::doc::Kept), String> {
        let whole = self.settles() && self.host_takes("settled-pages");
        let mut r = self.request(o.tools, false);
        (r.export, r.settle, r.pages) = (whole, whole, whole);
        let mut told = Default::default();
        let mut out = compile(&mut self.client, &r, p, Keep::Pages(&mut told))?;
        self.say_what_went_wrong(&out, p);
        if !whole {
            let r = self.request(false, true);
            let mut kept = preview::doc::Kept::default();
            let export = compile(&mut self.client, &r, p, Keep::Pages(&mut kept))?;
            (out.status, out.pdf) = (export.status, export.pdf);
            // (Unicode mode's export says nothing of them)
            if kept.len() > 0 {
                told = kept;
            }
        }
        Ok((out, told))
    }

    fn say_what_went_wrong(&self, out: &Outcome, p: &Progress) {
        for n in &out.tool_failures {
            p.eprintln(&format!("flashtex: {n}"));
        }
        for n in &out.tool_notes {
            p.eprintln(&format!("flashtex: warning: {n}"));
        }
        for d in out.diags.iter().filter(|d| is_error(d)) {
            p.eprintln(&line_of(d, &self.project.root));
        }
        for tip in self.tips(out) {
            p.eprintln(&format!("flashtex: {tip}"));
        }
    }

    /// What to do about what stopped it: the package that has a file that is
    /// not there, or the mode that a package needs.
    fn tips(&self, out: &Outcome) -> Vec<String> {
        let errors = || out.diags.iter().filter(|d| is_error(d));
        let mut tips: Vec<String> = errors()
            .filter_map(|d| missing::tip(&self.client.hello, d))
            .collect();
        tips.dedup();
        if !tips.is_empty() {
            tips.push("`flashtex missing` lists all that this paper needs".into());
        }
        let told = unicode_need::told(errors().map(|d| d.message.as_str()));
        if told && self.mode.mode == mode::Mode::Classic {
            tips.push(
                "this paper needs Unicode mode: --mode unicode, or mode = \"unicode\" \
                 under [project] in its flashtex.toml"
                    .into(),
            );
        }
        tips
    }

    fn build_with(&mut self, o: &Opts, p: &Progress) -> Result<ExitCode, String> {
        let t0 = Instant::now();
        // A watch session's later builds (`open` began the first).
        p.begin_if_idle(
            &self.project.main,
            &self.project.root,
            self.project.expected_pages(p),
        );
        let req = self.request(o.tools, false);
        let export = self.typeset(req, p)?;
        self.say_what_went_wrong(&export, p);
        let errors = export.errors();
        let warnings = export
            .diags
            .iter()
            .filter(|d| d.severity.is_some_and(|s| s.as_str() == "warning"))
            .count();
        let (passes, elapsed) = p.end();
        let target = self.project.target(o.out.as_deref());
        // `ok`, or `error`: TeX reported errors and wrote its PDF anyway, as
        // pdflatex in nonstop mode does. `failed` (no output) and
        // `cancelled` write nothing.
        let wrote = matches!(export.status.as_str(), "ok" | "error");
        match export.pdf.filter(|f| wrote && f.is_file()) {
            Some(pdf) => {
                std::fs::copy(&pdf, &target).map_err(|e| format!("{}: {e}", target.display()))?;
                if rerun_warned(export.log.as_deref()) {
                    eprintln!("flashtex: warning: LaTeX asks for another run (\"Rerun\" in the log); cross-references may be off");
                }
                if let (true, Some(n)) = (p.on(), export.pages.filter(|&n| n > 0)) {
                    if let Some(f) = self.project.cache_file() {
                        progress::write_expected(&f, n);
                    }
                }
                if p.mode() == progress::Mode::Live {
                    let shown = if target.parent() == Some(self.project.root.as_path()) {
                        target.file_name().map(|n| n.to_string_lossy().into_owned())
                    } else {
                        None
                    }
                    .unwrap_or_else(|| target.display().to_string());
                    p.finished(&progress::summary(
                        &shown,
                        export.pages,
                        passes,
                        elapsed,
                        warnings,
                        errors,
                        &format!("flashtex check {}", self.project.main),
                    ));
                } else if !o.quiet || p.on() {
                    eprintln!(
                        "flashtex: wrote {} ({} ms){}",
                        target.display(),
                        t0.elapsed().as_millis(),
                        if errors == 0 {
                            String::new()
                        } else {
                            format!(", {} error(s)", errors)
                        }
                    );
                }
                Ok(if errors == 0 && export.tool_failures.is_empty() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                })
            }
            None => {
                eprintln!(
                    "flashtex: no PDF ({}){}",
                    export.status,
                    if errors == 0 {
                        ""
                    } else {
                        "; see the errors above"
                    }
                );
                Ok(ExitCode::from(1))
            }
        }
    }

    /// `check`: one build, its diagnostics and tool failures printed.
    fn check(&mut self, o: &Opts, p: &Progress) -> Result<ExitCode, String> {
        let mut req = self.request(o.tools, false);
        // (without the resident engine where the boxes' places come too)
        req.settle = self.settles() && self.host_takes("settled-pages");
        (req.export, req.places) = (req.settle, req.settle);
        let out = compile(&mut self.client, &req, p, Keep::Nothing);
        p.end();
        let out = out?;
        let mut errors = 0;
        for d in out
            .diags
            .iter()
            .filter(|d| d.severity.map(|s| s.as_str() != "info").unwrap_or(true))
        {
            if is_error(d) {
                errors += 1;
            }
            if o.json {
                let mut d = d.clone();
                d.help.extend(missing::tip(&self.client.hello, &d));
                println!("{}", d.to_json());
            } else {
                println!("{}", line_of(d, &self.project.root));
            }
        }
        for j in &out.plain {
            if j.str_field("severity") == Some("error") {
                errors += 1;
            }
            println!(
                "{}",
                if o.json {
                    j.to_string()
                } else {
                    j.str_field("message").unwrap_or("?").to_string()
                }
            );
        }
        for t in &out.tool_failures {
            errors += 1;
            if o.json {
                println!(
                    "{{\"severity\":\"error\",\"code\":\"tool\",\"message\":{}}}",
                    Json::Str(t.clone())
                );
            } else {
                println!("error: {t}");
            }
        }
        for t in &out.tool_notes {
            if o.json {
                println!(
                    "{{\"severity\":\"warning\",\"code\":\"tool\",\"message\":{}}}",
                    Json::Str(t.clone())
                );
            } else {
                println!("warning: {t}");
            }
        }
        if !o.json && !o.quiet {
            eprintln!("flashtex: {} · {errors} error(s)", out.status);
            for tip in self.tips(&out) {
                eprintln!("flashtex: {tip}");
            }
        }
        Ok(if errors > 0 || out.status == "failed" {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        })
    }
}

/// `watch`: one warm host for the session; build, then build again when a
/// source changes.
fn watch(o: &Opts, p: &Progress) -> Result<ExitCode, String> {
    let first = Session::open(o, true, p)?;
    let root = first.project.root.clone();
    let ignore: Vec<PathBuf> = vec![
        first.project.target(o.out.as_deref()),
        o.out.clone().unwrap_or_default(),
    ];
    let mut slot = Some(first);
    watch_loop(
        || stamp(&root, &ignore),
        || {
            build_restarting(
                &mut slot,
                || Session::open(o, true, p),
                |s| s.build(o, p).map(|_| ()),
            )
        },
        Duration::from_millis(o.interval_ms.max(50)),
        Duration::from_millis(200),
        None,
    );
    Ok(ExitCode::SUCCESS)
}

/// One `watch` build: when the host is gone (`HOST_LOST`: it crashed, or
/// the connection broke), a new one is started and the build tried once
/// more; any other error is reported and the session kept.
fn build_restarting<S>(
    slot: &mut Option<S>,
    mut open: impl FnMut() -> Result<S, String>,
    mut build: impl FnMut(&mut S) -> Result<(), String>,
) {
    for attempt in 0..2 {
        if slot.is_none() {
            match open() {
                Ok(s) => *slot = Some(s),
                Err(e) => {
                    eprintln!("flashtex: {e}");
                    return;
                }
            }
        }
        let Some(s) = slot.as_mut() else { return };
        match build(s) {
            Ok(()) => return,
            Err(e) if e.starts_with(HOST_LOST) => {
                eprintln!("flashtex: {e}");
                *slot = None; // its host and work directory go
                if attempt == 0 {
                    eprintln!("flashtex: starting the host again");
                }
            }
            Err(e) => {
                eprintln!("flashtex: {e}");
                return;
            }
        }
    }
}

/// The watch loop: build, then poll every `interval`; a change of the
/// stamp, once it has stayed the same for `debounce` (an editor's save in
/// several writes), builds again. `polls`: stop after that many polls
/// (tests); `None`: for ever. Returns the number of builds.
fn watch_loop<S: PartialEq>(
    mut stamp: impl FnMut() -> S,
    mut build: impl FnMut(),
    interval: Duration,
    debounce: Duration,
    polls: Option<usize>,
) -> usize {
    let mut builds = 0;
    let mut n = 0;
    loop {
        // Before the build: a save made while it runs is a change, built
        // next (the PDFs the build writes are not in the stamp).
        let mut last = stamp();
        build();
        builds += 1;
        loop {
            if polls.is_some_and(|p| n >= p) {
                return builds;
            }
            n += 1;
            std::thread::sleep(interval);
            let now = stamp();
            if now == last {
                continue;
            }
            // Settle: until it stops changing for `debounce`.
            last = now;
            loop {
                std::thread::sleep(debounce);
                let again = stamp();
                if again == last {
                    break;
                }
                last = again;
            }
            break;
        }
    }
}

/// A hash of the project's source files (`.tex`, `.sty`, `.cls`, `.bib`,
/// `.bst` and images), each one's path and modification time, sorted:
/// an edit, a new file, a removed one and a rename all change it. Hidden
/// directories are skipped, and `ignore` (the PDFs `build` writes) left out.
fn stamp(root: &Path, ignore: &[PathBuf]) -> u64 {
    fn walk(d: &Path, depth: usize, ignore: &[PathBuf], acc: &mut Vec<(PathBuf, u128)>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            if ignore
                .iter()
                .any(|i| !i.as_os_str().is_empty() && same_file(i, &path))
            {
                continue;
            }
            if path.is_dir() {
                if depth < 8 {
                    walk(&path, depth + 1, ignore, acc);
                }
            } else if [
                ".tex", ".sty", ".cls", ".bib", ".bst", ".png", ".jpg", ".jpeg", ".pdf", ".eps",
            ]
            .iter()
            .any(|x| name.ends_with(x))
            {
                let m = e.metadata().and_then(|m| m.modified()).ok();
                let t = m
                    .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                acc.push((path, t));
            }
        }
    }
    let mut acc = Vec::new();
    walk(root, 0, ignore, &mut acc);
    acc.sort();
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    acc.hash(&mut h);
    h.finish()
}

/// The same path, however spelled (relative `-o`, symlinked temp dirs).
fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flashtex-build-test-{name}-{}-{}",
            std::process::id(),
            nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn options_parse_as_the_old_cli_spelled_them() {
        let o = Opts::parse(&args(
            "paper/main.tex -o out.pdf --json --no-tools --interval 250 --host /x/flashtex-host",
        ))
        .unwrap();
        assert_eq!(o.target, Some("paper/main.tex".into()));
        assert_eq!(o.out, Some("out.pdf".into()));
        assert!(o.json && !o.tools);
        assert_eq!(o.interval_ms, 250);
        assert_eq!(o.host, Some("/x/flashtex-host".into()));
        assert!(Opts::parse(&args("a.tex b.tex")).is_err());
        assert!(Opts::parse(&args("--bogus")).is_err());
        assert!(Opts::parse(&args("-o")).is_err());
        let d = Opts::parse(&[]).unwrap();
        assert!(d.tools && d.target.is_none() && d.interval_ms == 500);
    }

    #[test]
    fn a_directory_resolves_to_its_main_file() {
        let dir = scratch("resolve");
        std::fs::write(
            dir.join("chapter.tex"),
            "Text.\n% \\documentclass in a comment\n",
        )
        .unwrap();
        std::fs::write(dir.join("paper.tex"), "\\documentclass{article}\n").unwrap();
        let p = Project::resolve(Some(&dir)).unwrap();
        assert_eq!(p.main, "paper.tex");
        assert_eq!(p.jobname(), "paper");
        assert_eq!(p.target(None), p.root.join("paper.pdf"));
        let f = Project::resolve(Some(&dir.join("chapter.tex"))).unwrap();
        assert_eq!(f.main, "chapter.tex");
        std::fs::write(dir.join("other.tex"), "\\documentclass{book}\n").unwrap();
        assert!(Project::resolve(Some(&dir))
            .unwrap_err()
            .contains("several main files"));
        std::fs::write(dir.join("main.tex"), "\\documentclass{book}\n").unwrap();
        assert_eq!(Project::resolve(Some(&dir)).unwrap().main, "main.tex");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn work_dirs_are_fresh_private_and_removed() {
        let a = WorkDir::new().unwrap();
        let b = WorkDir::new().unwrap();
        assert_ne!(a.0, b.0, "two runs never share a directory");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&a.0).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        let path = a.0.clone();
        drop(a);
        assert!(!path.exists());
    }

    #[test]
    fn windows_verbatim_paths_are_simplified() {
        assert_eq!(
            simplified(PathBuf::from(r"\\?\C:\Users\me\paper")),
            PathBuf::from(r"C:\Users\me\paper")
        );
        assert_eq!(
            simplified(PathBuf::from(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\?\UNC\server\share")
        );
        assert_eq!(simplified(PathBuf::from("/tmp/x")), PathBuf::from("/tmp/x"));
    }

    #[test]
    fn diagnostics_name_the_file_relative_to_the_project() {
        let root = scratch("relative");
        let f = root.join("chap").join("one.tex");
        assert_eq!(
            relative(&f.to_string_lossy(), &root),
            Path::new("chap").join("one.tex").to_string_lossy()
        );
        assert_eq!(relative("./main.tex", &root), "main.tex");
        assert_eq!(relative(".\\main.tex", &root), "main.tex");
        assert_eq!(relative("/elsewhere/x.sty", &root), "/elsewhere/x.sty");
        let d = Diag {
            file: Some(root.join("main.tex").to_string_lossy().into_owned()),
            line: Some(3),
            col: Some(20),
            range: Some((6, 21)),
            message: "Undefined control sequence.".into(),
            ..Diag::default()
        };
        assert_eq!(
            line_of(&d, &root),
            "main.tex:3:7: error: Undefined control sequence."
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The PDF a build writes is not a source: watch on an untouched
    /// document builds exactly once (it rebuilt for ever before).
    #[test]
    fn watch_builds_an_untouched_document_once() {
        let root = scratch("watch-once");
        std::fs::write(root.join("main.tex"), "\\documentclass{article}\n").unwrap();
        let pdf = root.join("main.pdf");
        let builds = Cell::new(0);
        let n = watch_loop(
            || stamp(&root, std::slice::from_ref(&pdf)),
            || {
                builds.set(builds.get() + 1);
                std::thread::sleep(Duration::from_millis(5));
                std::fs::write(&pdf, format!("%PDF build {}", builds.get())).unwrap();
                // as build writes it
            },
            Duration::from_millis(20),
            Duration::from_millis(20),
            Some(15),
        );
        assert_eq!((n, builds.get()), (1, 1));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An edited source builds again, once per settled change. The save, in
    /// several writes, is made by the looks themselves, one write before
    /// each of six in a row: whatever the machine's speed, each look finds
    /// another change and none comes between two of them. (Made by a second
    /// thread, the writes were at times further apart than the debounce on a
    /// loaded CI runner, and built more than once.)
    #[test]
    fn watch_builds_again_once_after_an_edit() {
        let root = scratch("watch-edit");
        let main = root.join("main.tex");
        std::fs::write(&main, "\\documentclass{article}\n").unwrap();
        let pdf = root.join("main.pdf");
        let (mut looks, mut seen) = (0, Vec::new());
        let n = watch_loop(
            || {
                looks += 1;
                if (5..11).contains(&looks) {
                    std::fs::write(&main, format!("\\documentclass{{article}}\n% {looks}\n"))
                        .unwrap();
                }
                let now = stamp(&root, std::slice::from_ref(&pdf));
                if seen.last() != Some(&now) {
                    seen.push(now);
                }
                now
            },
            || std::fs::write(&pdf, "%PDF").unwrap(),
            Duration::from_millis(20),
            Duration::from_millis(20),
            Some(15),
        );
        assert_eq!(seen.len(), 7, "the file as it was and six writes");
        assert_eq!(n, 2, "the first build and one for the edit");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stamp_counts_sources_not_the_written_pdf_or_hidden_dirs() {
        let root = scratch("stamp");
        std::fs::write(root.join("main.tex"), "x").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("x.tex"), "x").unwrap();
        let out = root.join("main.pdf");
        let before = stamp(&root, std::slice::from_ref(&out));
        std::fs::write(&out, "%PDF").unwrap();
        assert_eq!(
            stamp(&root, std::slice::from_ref(&out)),
            before,
            "the output PDF is not a source"
        );
        std::fs::write(root.join("figure.pdf"), "%PDF").unwrap();
        let with_figure = stamp(&root, std::slice::from_ref(&out));
        assert_ne!(with_figure, before, "a PDF figure is");
        // A rename keeps the newest time and the count: the stamp still changes.
        std::fs::rename(root.join("figure.pdf"), root.join("figure2.pdf")).unwrap();
        assert_ne!(
            stamp(&root, std::slice::from_ref(&out)),
            with_figure,
            "a rename is a change"
        );
        let sources = stamp(&root, std::slice::from_ref(&out));
        std::fs::write(root.join("main.aux"), "x").unwrap();
        std::fs::write(root.join("notes.txt"), "x").unwrap();
        assert_eq!(
            stamp(&root, std::slice::from_ref(&out)),
            sources,
            "aux and text are not sources"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A save made while a build runs is built next: the stamp is taken
    /// before the build (it was taken after, so such a save counted as
    /// built). Builds 1 and 2 each see a save during them: 3 builds, then idle.
    #[test]
    fn watch_builds_a_save_made_during_a_build() {
        let root = scratch("watch-during");
        let main = root.join("main.tex");
        std::fs::write(&main, "\\documentclass{article}\n").unwrap();
        let pdf = root.join("main.pdf");
        let builds = Cell::new(0);
        let n = watch_loop(
            || stamp(&root, std::slice::from_ref(&pdf)),
            || {
                builds.set(builds.get() + 1);
                if builds.get() <= 2 {
                    std::thread::sleep(Duration::from_millis(5));
                    let mut t = std::fs::read_to_string(&main).unwrap();
                    t.push_str("% saved during a build\n");
                    std::fs::write(&main, t).unwrap();
                }
                std::fs::write(&pdf, "%PDF").unwrap();
            },
            Duration::from_millis(20),
            Duration::from_millis(30),
            Some(30),
        );
        assert_eq!(n, 3, "each save during a build is built once, then nothing");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A lost host is started again and the build tried once more; any
    /// other error keeps the session and is not retried.
    #[test]
    fn watch_starts_the_host_again_when_it_is_lost() {
        let opened = Cell::new(0);
        let tries = Cell::new(0);
        let mut slot = Some(0u32);
        build_restarting(
            &mut slot,
            || {
                opened.set(opened.get() + 1);
                Ok(opened.get())
            },
            |s| {
                tries.set(tries.get() + 1);
                if *s == 0 {
                    Err(format!("{HOST_LOST}the host closed the connection"))
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(
            (opened.get(), tries.get(), slot),
            (1, 2, Some(1)),
            "one new host, built on it"
        );
        tries.set(0);
        build_restarting(
            &mut slot,
            || Ok(99),
            |_| {
                tries.set(tries.get() + 1);
                Err("target.pdf: permission denied".into())
            },
        );
        assert_eq!(
            (tries.get(), slot),
            (1, Some(1)),
            "an ordinary error keeps the host"
        );
        // A host that cannot be started again: reported, tried at the next change.
        let mut slot: Option<u32> = Some(0);
        build_restarting(
            &mut slot,
            || Err("flashtex-host not found".into()),
            |_| Err(format!("{HOST_LOST}broken pipe")),
        );
        assert_eq!(slot, None);
    }

    #[test]
    fn leftovers_are_named_by_their_pid() {
        assert_eq!(
            leftovers::owner("flashtex-build-4242-1791035688712577000-0"),
            Some(4242)
        );
        assert_eq!(
            leftovers::owner("flashtex-v3-4242-1791035688712577000-0"),
            Some(4242),
            "a work directory from before the rename"
        );
        assert_eq!(
            leftovers::owner("ftx-v3-4242-1791035688712577000.sock"),
            Some(4242)
        );
        assert_eq!(
            leftovers::owner("flashtex-build-test-watch-1-2"),
            None,
            "the tests' scratch directories"
        );
        assert_eq!(leftovers::owner("flashtex-v3-test-watch-1-2"), None);
        assert_eq!(leftovers::owner("flashtex-build-"), None);
        assert_eq!(leftovers::owner("flashtex-host-lifetime-fmt"), None);
    }

    /// A compile that ends with nothing typeset and nothing said is an error
    /// that says why, as far as the host tells.
    #[test]
    fn a_tex_that_did_not_start_is_an_error() {
        let req = CompileRequest::new(7, "/p", "main.tex");
        let json = |t: &str| Json::parse(t).unwrap();
        let why = |hello: &str, done: &str| {
            never_started(&json(hello), &req, &json(done)).map(|d| {
                assert!(is_error(&d) && d.id == 7);
                d.message.replace("TeX did not start: ", "")
            })
        };
        let failed = r#""formats":[{"name":"pdflatex","status":"failed","error":"no line"}]"#;
        let here = format!(r#"{{"texmf":{{"texlive":"/t","bundle":null,{failed}}}}}"#);
        let none = format!(r#"{{"texmf":{{"texlive":null,"bundle":null,{failed}}}}}"#);
        let ended = r#"{"id":7,"status":"error","pages":0}"#;
        assert_eq!(why(&here, ended).unwrap(), "no line");
        assert!(why(&none, ended).unwrap().starts_with("there is no TeX"));
        let crashed = r#"{"id":7,"status":"failed","pages":0,"stderr":"a\nout of memory\n\n"}"#;
        assert_eq!(why("{}", crashed).unwrap(), "out of memory");
        assert_eq!(why("{}", ended).unwrap(), "it ended without saying why");
        for fine in [
            r#"{"status":"ok","pages":0}"#,
            r#"{"status":"cancelled","pages":0}"#,
            r#"{"status":"error","pages":3}"#,
        ] {
            assert_eq!(why(&here, fine), None, "{fine}");
        }
    }

    #[test]
    fn options_cover_every_flag_and_its_errors() {
        let o = Opts::parse(&args("--output o.pdf --mode unicode --progress --quiet")).unwrap();
        assert_eq!(o.out, Some("o.pdf".into()));
        assert_eq!(o.mode, Some("unicode".into()));
        assert_eq!(o.progress, Some(true));
        assert!(o.quiet);
        let o = Opts::parse(&args("--no-progress")).unwrap();
        assert_eq!(o.progress, Some(false));
        let o = Opts::parse(&args("--progress --no-progress -o a -o b")).unwrap();
        assert_eq!((o.progress, o.out), (Some(false), Some("b".into())));
        assert!(Opts::parse(&args("--mode")).is_err());
        assert!(Opts::parse(&args("--host")).is_err());
        assert!(Opts::parse(&args("--interval")).is_err());
        assert!(Opts::parse(&args("--interval abc")).is_err());
    }

    #[test]
    fn projects_resolve_or_fail_cleanly() {
        let dir = scratch("resolve-edges");
        assert!(Project::resolve(Some(&dir.join("nope.tex"))).is_err());
        let err = || Project::resolve(Some(&dir)).unwrap_err();
        assert!(err().contains("no .tex file"));
        std::fs::write(dir.join("chapter.tex"), "% \\documentclass in a comment\n").unwrap();
        assert!(err().contains("no .tex file"));
        std::fs::write(dir.join("main.tex"), "hello\n").unwrap();
        assert_eq!(Project::resolve(Some(&dir)).unwrap().main, "main.tex");
        let p = Project {
            root: dir.clone(),
            main: "notes.txt".into(),
        };
        assert_eq!(p.jobname(), "notes.txt");
        assert_eq!(p.target(Some(Path::new("x.pdf"))), PathBuf::from("x.pdf"));
        assert_eq!(p.expected_pages(&Progress::new(progress::Mode::Off)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn diagnostic_lines_cover_missing_places_and_severities() {
        use flashtex_display_list::diag::Severity;
        let root = scratch("diag-edges");
        let t = |file: Option<&str>, line: Option<i64>, col: Option<i64>, sev: Option<Severity>| {
            line_of(
                &Diag {
                    file: file.map(String::from),
                    line,
                    col,
                    severity: sev,
                    message: "m".into(),
                    ..Diag::default()
                },
                &root,
            )
        };
        assert_eq!(t(None, None, None, None), "error: m");
        let w = Some(Severity::Warning);
        assert_eq!(t(Some("a.tex"), None, None, w), "a.tex: warning: m");
        assert_eq!(t(Some("a.tex"), Some(3), None, None), "a.tex:3: error: m");
        let s = t(Some("a.tex"), Some(3), Some(20), None);
        assert_eq!(s, "a.tex:3:21: error: m");
        for (sev, want) in [
            (None, true),
            (Some(Severity::Error), true),
            (Some(Severity::Warning), false),
            (Some(Severity::Info), false),
        ] {
            assert_eq!(
                is_error(&Diag {
                    severity: sev,
                    ..Diag::default()
                }),
                want
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relative_finds_the_macos_var_spelling() {
        assert_eq!(
            relative("/var/folders/x/a.tex", Path::new("/private/var/folders/x")),
            "a.tex"
        );
    }

    #[test]
    fn restarting_gives_up_after_one_retry() {
        let tries = Cell::new(0);
        let mut slot = Some(0u32);
        build_restarting(
            &mut slot,
            || Ok(1),
            |_| {
                tries.set(tries.get() + 1);
                Err(format!("{HOST_LOST}gone"))
            },
        );
        assert_eq!((tries.get(), slot), (2, None));
    }
}
