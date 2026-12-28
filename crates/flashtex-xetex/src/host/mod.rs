//! `flashtex-host-unicode`: the engine host of Unicode mode
//! (docs/design/xetex/PLAN.md §3.3, phase S3; modes PROPOSAL.md §5.1). It
//! speaks `display-list-v3` over a Unix socket (docs/protocol/
//! display-list-v3.md §6) as `flashtex-host` does for Classic, so the app
//! and the `flashtex` CLI start whichever host the document's mode names, and
//! a mode switch starts the other program (owner, Q10).
//!
//! **The engine is resident** (`inproc`, `crate::resident`): each run of a
//! `COMPILE` but an export's runs the engine on an engine thread of this
//! process, from the state kept where the format is loaded (the first run
//! loads it), so a compile does not wait for a process start, kpathsea's
//! start-up or the format's undump. An edit after the preamble runs from the
//! last page before it whose state is kept, or from S₀, the state at the
//! document's start (`crate::ckpt`; `DONE.mode` `incremental`, `DONE.starts`
//! each pass's start), and only until its state is the last run's again
//! (`crate::conv`). Its pages stream to the client as they are shipped. A
//! run that changed the `.aux` (or another file LaTeX reads back) is
//! followed by another, up to five passes, each pass's pages replacing the
//! previous (spec §6.4); then the external tools (`tools`) and their
//! follow-up compiles. `DONE.pdf` is FlashTeX's own PDF, written from the
//! display list (PLAN.md §3.2). An export runs as a child process of this
//! program invoked as `xelatex` (as the pdfTeX host's export runs).
//! `FLASHTEX_UNICODE_INPROCESS=0` runs every run so, the next one started
//! ahead with the format loaded (`spare`). Classic's `flashtex-host` is not
//! changed by this program.
//!
//! The formats are FlashTeX's own (`format`), built from the user's TeX
//! Live as fmtutil builds them and cached.
//!
//! ```text
//! flashtex-host-unicode --socket PATH [--format NAME]... [--once [--accept-timeout SECONDS]]
//!     [--external-tools off|auto] [--tool-timeout SECONDS]
//!     [--profile low-memory|balanced|high-performance] [--no-warm] [--s0-cache DIR]
//! ```
//!
//! `--s0-cache DIR` (or `FLASHTEX_S0_CACHE`): each document's S₀ is saved
//! in `DIR` after a compile that took a new one, and a host that has no
//! state for a document opens it from there (`crate::s0file`): a reopened
//! document runs only its body.
//!
//! Invoked as `xetex` or `xelatex` (`argv[0]`), it is the engine itself.

pub mod compile;
pub mod diag;
pub mod fonts;
pub mod format;
pub mod inproc;
pub mod proc;
pub mod spare;
pub mod tools;

use compile::{send_json, Accept, Held, Job, Out, Running};
use flashtex_display_list::frame::read_frame;
use flashtex_display_list::json::{obj, s as js, Json};
use flashtex_display_list::{kind, PROTOCOL, VERSION_MAJOR};
use flashtex_engine::profile::Mode;
use std::collections::HashMap;
use std::io::{BufReader, BufWriter};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The host's options.
#[derive(Clone, Debug)]
pub struct Opts {
    pub socket: PathBuf,
    pub formats: Vec<String>,
    pub once: bool,
    pub accept_timeout: Option<Duration>,
    pub external_tools: bool,
    pub tool_timeout: Duration,
    /// `--profile`, else `FLASHTEX_PROFILE`, else Balanced: each
    /// connection's mode until its `HELLO` or a `PROFILE` names another.
    pub profile: Mode,
    /// `--s0-cache DIR`, else `FLASHTEX_S0_CACHE`: where documents' S₀s are
    /// persisted (`crate::s0file`).
    pub s0_cache: Option<PathBuf>,
}

const USAGE: &str = "usage: flashtex-host-unicode --socket PATH [--format NAME]... [--once [--accept-timeout SECONDS]] [--external-tools off|auto] [--tool-timeout SECONDS] [--profile low-memory|balanced|high-performance] [--no-warm] [--s0-cache DIR]\n       flashtex-host-unicode --list-fonts | --list-math-fonts";

impl Opts {
    pub fn parse(args: &[String]) -> Result<Opts, String> {
        let mut o = Opts {
            socket: PathBuf::new(),
            formats: vec![],
            once: false,
            accept_timeout: None,
            external_tools: false,
            tool_timeout: Duration::from_secs(120),
            profile: Mode::from_env(),
            s0_cache: std::env::var_os("FLASHTEX_S0_CACHE")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        };
        let mut i = 0;
        while i < args.len() {
            let a = args[i].as_str();
            let mut val = || {
                i += 1;
                args.get(i)
                    .cloned()
                    .ok_or_else(|| format!("{a} needs a value"))
            };
            match a {
                "--socket" => o.socket = PathBuf::from(val()?),
                "--format" => o.formats.push(val()?),
                "--once" => o.once = true,
                "--accept-timeout" => {
                    let s: f64 = val()?.parse().map_err(|_| "--accept-timeout: seconds")?;
                    o.accept_timeout = Some(Duration::from_secs_f64(s));
                }
                "--external-tools" => o.external_tools = val()? == "auto",
                "--tool-timeout" => {
                    let s: f64 = val()?.parse().map_err(|_| "--tool-timeout: seconds")?;
                    o.tool_timeout = Duration::from_secs_f64(s);
                }
                "--profile" => {
                    o.profile = Mode::parse(&val()?)
                        .ok_or("--profile low-memory|balanced|high-performance")?;
                }
                // the pdfTeX host's warm-up has nothing to warm here
                "--no-warm" => {}
                "--s0-cache" => o.s0_cache = Some(PathBuf::from(val()?)),
                // the resident pdfTeX host's checkpoint interval (the app
                // passes it to either host)
                "--timed" => {
                    val()?;
                }
                _ => return Err(format!("unknown option {a}")),
            }
            i += 1;
        }
        if o.socket.as_os_str().is_empty() {
            return Err("--socket PATH is required".into());
        }
        if o.formats.is_empty() {
            o.formats.push("xelatex".into());
        }
        Ok(o)
    }
}

/// The program's entry point: the engine when invoked as `xetex` or
/// `xelatex`, else the host.
pub fn main(argv: Vec<String>) -> i32 {
    // `--once`: the process that started this host, so that the host goes
    // when it goes: taken before the formats are made ready, which can take
    // seconds, in which it may already have gone.
    let parent = std::os::unix::process::parent_id();
    let name = argv
        .first()
        .map(|a| flashtex_engine::system::program_name_from_argv0(a))
        .unwrap_or_default();
    if matches!(name.as_str(), "xetex" | "xelatex") {
        crate::driver::run(argv);
    }
    // The host's output directory is its own: `\include{chapters/one}`
    // makes `chapters/` there, in a compile in this process as in a run of
    // its own (`compile::engine_command`), #1654.
    flashtex_engine::system::set_output_subdirs(true);
    if argv.get(1).map(String::as_str) == Some("--bundle-font-index") {
        return bundle_font_index(&argv[2..]);
    }
    if argv.get(1).map(String::as_str) == Some(proc::RUN_TOOL) {
        return proc::run_tool(&argv[2..]);
    }
    if let Some(flag @ ("--list-fonts" | "--list-math-fonts")) = argv.get(1).map(String::as_str) {
        return list_fonts(flag == "--list-math-fonts");
    }
    let opts = match Opts::parse(&argv[1..]) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("flashtex-host-unicode: {e}\n{USAGE}");
            return 2;
        }
    };
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("flashtex-host-unicode: {e}");
            return 1;
        }
    };
    // Every child, the format's INITEX runs included, is on the lifeline
    // (proc.rs) from the start.
    let children = match proc::Children::new(&exe) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("flashtex-host-unicode: the children's lifeline: {e}");
            return 1;
        }
    };
    // The per-compile checks' files outside the document (S₀'s key: every
    // file the preamble read) vouched for by the kernel's events instead of
    // a `stat` each, as in the pdfTeX host (`fswatch`; `FLASHTEX_FSWATCH=off`
    // keeps it off): about 1 ms a keystroke on T7's `full-120`.
    flashtex_engine::fswatch::enable();
    let (texmf, formats) = prepare(&exe, &opts, &children);
    println!("flashtex-host-unicode: {texmf}");
    serve(&exe, &opts, parent, texmf, formats, children)
}

/// `--list-fonts` / `--list-math-fonts`: the families a `\setmainfont{…}`
/// (or `\setmathfont{…}`, with a `MATH` table) finds by name, one a line:
/// the catalog every engine of this host searches
/// (`FontCatalog::for_lookup`: `FLASHTEX_FONT_DIRS`, the system's fonts,
/// then a bundle's), so the Mac app's Fonts sheet and `\setmainfont{`
/// completion offer what Unicode mode then resolves (app-parity row A9).
fn list_fonts(math_only: bool) -> i32 {
    use std::io::Write;
    let catalog = crate::fontmgr::catalog::FontCatalog::for_lookup();
    let mut out = std::io::stdout().lock();
    for family in catalog.family_names(math_only) {
        if writeln!(out, "{family}").is_err() {
            return 1;
        }
    }
    i32::from(out.flush().is_err())
}

/// `--bundle-font-index ROOT LIST OUT`: the bundle's font-name index
/// (`fontmgr::catalog::write_bundle_font_index`) of the files LIST names
/// (absolute paths in the tree at ROOT, one a line), written to OUT.
/// `tools/bundle/texbundle.py pack` runs it.
fn bundle_font_index(args: &[String]) -> i32 {
    let [root, list, out] = args else {
        eprintln!("usage: flashtex-host-unicode --bundle-font-index ROOT LIST OUT");
        return 2;
    };
    let Ok(text) = std::fs::read_to_string(list) else {
        eprintln!("flashtex-host-unicode: cannot read {list}");
        return 1;
    };
    let files: Vec<PathBuf> = text
        .lines()
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    let index = crate::fontmgr::catalog::write_bundle_font_index(Path::new(root), &files);
    if let Some(d) = Path::new(out).parent() {
        let _ = std::fs::create_dir_all(d);
    }
    match std::fs::write(out, index) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("flashtex-host-unicode: {out}: {e}");
            1
        }
    }
}

/// The TeX Live the engine reads and each format made ready: `HELLO.texmf`
/// and the directory of each ready format.
fn prepare(exe: &Path, opts: &Opts, children: &proc::Children) -> (Json, HashMap<String, PathBuf>) {
    let texlive = flashtex_engine::resolver::discover_texlive().map(|t| t.describe());
    let resolver = flashtex_engine::system::with_resolver_for("xelatex", |r| r.describe());
    let mut ready = HashMap::new();
    let mut fj = vec![];
    for f in &opts.formats {
        let t = Instant::now();
        match format::ensure(exe, f, children) {
            Ok(dir) => {
                fj.push(obj([
                    ("name", js(f.clone())),
                    ("status", js("ready")),
                    (
                        "ms",
                        Json::Num((t.elapsed().as_secs_f64() * 1e4).round() / 10.0),
                    ),
                ]));
                ready.insert(f.clone(), dir);
            }
            Err(e) => fj.push(obj([
                ("name", js(f.clone())),
                ("status", js("failed")),
                ("error", js(e)),
            ])),
        }
    }
    let programs = flashtex_engine::host::external::Programs::discover();
    let texmf = obj([
        ("texlive", texlive.map_or(Json::Null, js)),
        ("resolver", js(resolver)),
        ("bundle", Json::Null),
        ("formats", Json::Arr(fj)),
        ("tools", programs.json()),
        (
            "external_tools",
            js(if opts.external_tools { "auto" } else { "off" }),
        ),
    ]);
    (texmf, ready)
}

fn serve(
    exe: &Path,
    opts: &Opts,
    parent: u32,
    texmf: Json,
    formats: HashMap<String, PathBuf>,
    children: proc::Children,
) -> i32 {
    let _ = std::fs::remove_file(&opts.socket);
    // Owner-only from the start, or not at all, and the file there only
    // once the socket listens (`os::bind_owner_only`, as `flashtex-host`).
    let listener = match flashtex_engine::os::bind_owner_only(&opts.socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "flashtex-host-unicode: {}: cannot listen there, owner-only: {e}",
                opts.socket.display()
            );
            return 1;
        }
    };
    println!(
        "flashtex-host-unicode: listening on {}",
        opts.socket.display()
    );
    let started = Instant::now();
    let host = Arc::new(Host {
        exe: exe.to_path_buf(),
        texmf,
        formats: Mutex::new(formats),
        programs: flashtex_engine::host::external::Programs::discover(),
        external_tools: opts.external_tools,
        tool_timeout: opts.tool_timeout,
        children,
        slots: Arc::new(spare::Slots::from_env()),
        profile: opts.profile,
        engine: inproc::enabled().then(inproc::Shared::default),
        s0_cache: opts.s0_cache.clone(),
    });
    let _ = listener.set_nonblocking(opts.once);
    let mut n = 0u64;
    loop {
        let conn = match listener.accept() {
            Ok((s, _)) => s,
            Err(_) if opts.once => {
                // until the client connects: gone with the process that
                // started us, or after --accept-timeout
                let orphaned = std::os::unix::process::parent_id() != parent;
                let late = opts.accept_timeout.is_some_and(|t| started.elapsed() > t);
                if orphaned || late {
                    let _ = std::fs::remove_file(&opts.socket);
                    return 1;
                }
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            Err(e) => {
                eprintln!("flashtex-host-unicode: accept: {e}");
                continue;
            }
        };
        let _ = conn.set_nonblocking(false);
        let h = host.clone();
        n += 1;
        if opts.once {
            connection(&h, conn, n);
            let _ = std::fs::remove_file(&opts.socket);
            // the S₀ being written goes to its file before the process ends
            if let Some(e) = h.engine.as_ref() {
                e.flush();
            }
            return 0;
        }
        std::thread::spawn(move || connection(&h, conn, n));
    }
}

/// What every connection shares.
struct Host {
    exe: PathBuf,
    texmf: Json,
    formats: Mutex<HashMap<String, PathBuf>>,
    programs: flashtex_engine::host::external::Programs,
    external_tools: bool,
    tool_timeout: Duration,
    /// Every child's process group and lifeline (`proc.rs`).
    children: proc::Children,
    /// The connections' spares, bounded together (`spare.rs`).
    slots: Arc<spare::Slots>,
    profile: Mode,
    /// The engine thread of compiles run in this process (`inproc`), or
    /// `None` when each run is a child process.
    engine: Option<inproc::Shared>,
    /// Where documents' S₀s are persisted (`--s0-cache`).
    s0_cache: Option<PathBuf>,
}

impl Host {
    /// The directory of format `f`, made ready now if it was not at start.
    fn format_dir(&self, f: &str) -> Result<PathBuf, String> {
        if let Some(d) = self.formats.lock().unwrap().get(f) {
            return Ok(d.clone());
        }
        let d = format::ensure(&self.exe, f, &self.children)?;
        self.formats
            .lock()
            .unwrap()
            .insert(f.to_string(), d.clone());
        Ok(d)
    }
}

enum Msg {
    /// The job, when it came, and its sequence number (`Running::newest`).
    Compile(Box<Job>, Instant, u64),
    /// `PROFILE`: the connection's mode from now on, applied between
    /// compiles, in order (protocol §6.9).
    Profile(Mode),
}

/// The minor version of a client's `HELLO` (spec §6.2, §3), or `None` when
/// the host must refuse it (`ERROR` `version`): it names another protocol,
/// or another major, or no version, as `flashtex-host` refuses them. The
/// major is the first element of `version`, the minor the second (0 when
/// absent, as `flashtex-host` reads it).
fn client_minor(hello: &Json) -> Option<i64> {
    let version = hello.get("version").and_then(Json::as_array)?;
    let major = version.first().and_then(Json::as_i64);
    if hello.str_field("protocol") != Some(PROTOCOL) || major != Some(VERSION_MAJOR as i64) {
        return None;
    }
    Some(version.get(1).and_then(Json::as_i64).unwrap_or(0).max(0))
}

fn connection(host: &Arc<Host>, conn: UnixStream, n: u64) {
    let Ok(wconn) = conn.try_clone() else { return };
    let out: Out = Arc::new(Mutex::new(Box::new(BufWriter::new(wconn))));
    let mut reader = BufReader::new(conn);
    // HELLO first
    let Ok(Some((k, body))) = read_frame(&mut reader) else {
        return;
    };
    let hello = Json::parse(&String::from_utf8_lossy(&body)).unwrap_or(Json::Null);
    if k != kind::C_HELLO {
        send_json(
            &out,
            kind::ERROR,
            &obj([("code", js("protocol")), ("message", js("HELLO first"))]),
        );
        return;
    }
    let Some(minor) = client_minor(&hello) else {
        send_json(
            &out,
            kind::ERROR,
            &obj([
                ("code", js("version")),
                ("message", js("display-list-v3 only")),
            ]),
        );
        return;
    };
    let accepted: Vec<String> = hello
        .get("accept")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let accept = Accept {
        color_spaces: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::COLOR_SPACES),
        shading: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::SHADING),
        soft_mask: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::SOFT_MASK),
        pattern: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::PATTERN),
        shading_pattern: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::SHADING_PATTERN),
        alpha: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::ALPHA),
        line_state: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::LINE_STATE),
        diag: accepted
            .iter()
            .any(|a| a == flashtex_display_list::diag::CAPABILITY),
        image_state: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::IMAGE_STATE),
        form_state: accepted
            .iter()
            .any(|a| a == flashtex_display_list::accept::FORM_STATE),
        progress: accepted
            .iter()
            .any(|a| a == flashtex_display_list::PROGRESS_CAPABILITY),
    };
    let caps = [
        "compile",
        "cancel",
        "diagnostics",
        "font-programs",
        "font-formats",
        "have-fonts",
        "export",
        "recorder",
        flashtex_engine::host::SETTLED_EXPORT,
        "external-tools",
        "halt-on-error",
        "incremental",
        "buffers",
        "edits",
        flashtex_display_list::PROFILE_CAPABILITY,
        flashtex_display_list::diag::CAPABILITY,
    ];
    // a mode the host does not know is ignored (protocol §6.9)
    let mode = hello
        .str_field("profile")
        .and_then(Mode::parse)
        .unwrap_or(host.profile);
    let mut spares = spare::Spares::new(host.slots.clone(), mode);
    if host.engine.is_some() {
        spares = spares.off();
    }
    send_json(
        &out,
        kind::HELLO,
        &obj([
            ("protocol", js(PROTOCOL)),
            (
                "version",
                Json::Arr(vec![
                    Json::Int(VERSION_MAJOR as i64),
                    Json::Int(minor.min(3)),
                ]),
            ),
            (
                "server",
                js(format!(
                    "flashtex-host-unicode {}",
                    env!("CARGO_PKG_VERSION")
                )),
            ),
            (
                "engine",
                js("XeTeX 3.141592653-2.6-0.999998 (FlashTeX Unicode engine)"),
            ),
            (
                "capabilities",
                Json::Arr(caps.iter().map(|c| js(*c)).collect()),
            ),
            ("texmf", host.texmf.clone()),
            ("profile", spares.profile_json(mode)),
        ]),
    );
    let scratch =
        std::env::temp_dir().join(format!("flashtex-unicode-{}-{}", std::process::id(), n));
    let running = Arc::new(Mutex::new(Running::default()));
    let (tx, rx) = mpsc::channel::<Msg>();
    let worker = {
        let (host, out, running, scratch) =
            (host.clone(), out.clone(), running.clone(), scratch.clone());
        std::thread::spawn(move || {
            compile_thread(&host, &out, &running, &scratch, &accept, rx, spares)
        })
    };
    let mut seq = 0u64;
    while let Ok(Some((k, body))) = read_frame(&mut reader) {
        let j = Json::parse(&String::from_utf8_lossy(&body)).unwrap_or(Json::Null);
        match k {
            kind::COMPILE => match Job::parse(&j, &scratch) {
                Ok(job) => {
                    // a newer compile supersedes the running one (spec
                    // §6.3) and any not started yet
                    seq += 1;
                    {
                        let mut r = running.lock().unwrap();
                        r.newest = seq;
                        r.queued.insert(job.id);
                        // (it may go on to the page typed on)
                        cancel_locked(&mut r, crate::resident::SUPERSEDED);
                    }
                    let _ = tx.send(Msg::Compile(Box::new(job), Instant::now(), seq));
                }
                Err(e) => {
                    let mut f = vec![
                        ("code".to_string(), js("bad-request")),
                        ("message".to_string(), js(e)),
                    ];
                    if let Some(id) = j.int_field("id") {
                        f.push(("id".into(), Json::Int(id)));
                    }
                    send_json(&out, kind::ERROR, &Json::Obj(f));
                }
            },
            kind::CANCEL => {
                // under the lock the compile thread starts a job with
                let mut r = running.lock().unwrap();
                if let Some(id) = j.int_field("id") {
                    if Some(id) == r.job {
                        cancel_locked(&mut r, crate::resident::STOPPED);
                    } else if r.queued.contains(&id) {
                        // not started yet: cancelled when its turn comes
                        r.cancelled_early.insert(id);
                    }
                }
            }
            kind::C_PROFILE => match j.str_field("profile").and_then(Mode::parse) {
                Some(m) => {
                    let _ = tx.send(Msg::Profile(m));
                }
                None => {
                    send_json(
                        &out,
                        kind::ERROR,
                        &obj([
                            ("code", js("request")),
                            (
                                "message",
                                js("PROFILE: profile is low-memory, balanced or high-performance"),
                            ),
                        ]),
                    );
                }
            },
            kind::BYE => break,
            _ => {}
        }
    }
    cancel_locked(&mut running.lock().unwrap(), crate::resident::STOPPED);
    drop(tx);
    let _ = worker.join();
    let _ = std::fs::remove_dir_all(&scratch);
    // (an export of a job with no `output_dir` ran in `<scratch>.export`)
    let mut staged = scratch.into_os_string();
    staged.push(".export");
    let _ = std::fs::remove_dir_all(PathBuf::from(staged));
}

/// Stop the running compile, if any: its engine or tool, with everything
/// it started (its compile's `DONE` says `cancelled`).
/// `how`: what the resident engine's run is told.
fn cancel_locked(r: &mut Running, how: u8) {
    r.cancelled = true;
    if let Some(g) = r.group {
        proc::kill_group(g);
    }
    if let Some(s) = r.stop.as_ref() {
        s.fetch_max(how, std::sync::atomic::Ordering::Relaxed);
    }
}

fn compile_thread(
    host: &Arc<Host>,
    out: &Out,
    running: &Arc<Mutex<Running>>,
    scratch: &Path,
    accept: &Accept,
    rx: mpsc::Receiver<Msg>,
    // the next run, started ahead (`spare.rs`), ended when the connection
    // ends, after its time to live, or in Low Memory
    mut spares: spare::Spares,
) {
    let mut memory = tools::Memory::default();
    // what an incremental client holds of this connection's compiles
    let mut held = Held::default();
    // the pages the client was last told each document has (`done`)
    let mut shown = Shown::new();
    loop {
        let (job, t0, seq) = match rx.recv_timeout(spares.ttl()) {
            Ok(Msg::Compile(job, t0, seq)) => (*job, t0, seq),
            Ok(Msg::Profile(m)) => {
                spares.set_mode(m);
                send_json(
                    out,
                    kind::PROFILE,
                    &obj([("profile", spares.profile_json(m))]),
                );
                continue;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                spares.expire();
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // A compile superseded before it started only applies its edits.
        // Decided under the lock a COMPILE or CANCEL takes, so neither is
        // lost between this test and the job's start.
        let superseded = {
            let mut r = running.lock().unwrap();
            r.queued.remove(&job.id);
            let early = r.cancelled_early.remove(&job.id);
            let s = seq < r.newest || early;
            if !s {
                r.job = Some(job.id);
                r.cancelled = false;
                r.group = None;
            }
            s
        };
        if superseded {
            // (what it could not change is missing from the next compiles'
            // text too, so the client is told)
            apply_files(out, &job);
            let o = compile::Outcome::none("cancelled");
            done(out, &job, &o, t0, None, held.keeps(&job), &mut shown);
            continue;
        }
        run_job(
            host,
            out,
            running,
            scratch,
            accept,
            &job,
            t0,
            &mut memory,
            &mut spares,
            &mut held,
            &mut shown,
        );
        running.lock().unwrap().job = None;
    }
}

/// Makes the changes to the files `job` carries; a failure is an `ERROR`.
fn apply_files(out: &Out, job: &Job) -> bool {
    let Err(e) = job.apply_files() else {
        return true;
    };
    send_json(
        out,
        kind::ERROR,
        &obj([
            ("id", Json::Int(job.id)),
            ("code", js("files")),
            ("message", js(e)),
        ]),
    );
    false
}

#[allow(clippy::too_many_arguments)]
fn run_job(
    host: &Host,
    out: &Out,
    running: &Arc<Mutex<Running>>,
    scratch: &Path,
    accept: &Accept,
    job: &Job,
    t0: Instant,
    memory: &mut tools::Memory,
    spares: &mut spare::Spares,
    held: &mut Held,
    shown: &mut Shown,
) {
    if !apply_files(out, job) {
        let o = compile::Outcome::none("failed");
        done(out, job, &o, t0, None, held.keeps(job), shown);
        return;
    }
    // (the document's first compile on this connection)
    if !shown.contains_key(&(job.root.clone(), job.output_dir.join(&job.jobname))) {
        flashtex_engine::host::damaged::remove_damaged(&job.root, &job.output_dir, &job.jobname);
    }
    // An export runs in `<out>.export`, a copy of the output directory, as
    // the Classic host's (#2700, `flashtex_engine::host::export_stage`): in
    // the output directory it wrote the session's `.aux` and log again, and
    // the resident engine refused its page checkpoints ("changed by another
    // program"), so the next keystroke ran from S₀. DONE's `pdf` and `log`
    // name the export's. An output directory that is the project itself
    // is not copied: that export runs in place, as before.
    let staged;
    let job = match export_staging(job) {
        Ok(None) => job,
        Ok(Some(dir)) => {
            staged = Job {
                output_dir: dir,
                ..job.clone()
            };
            &staged
        }
        Err(e) => {
            send_json(
                out,
                kind::ERROR,
                &obj([
                    ("id", Json::Int(job.id)),
                    ("code", js("request")),
                    ("message", js(e)),
                ]),
            );
            let o = compile::Outcome::none("failed");
            done(out, job, &o, t0, None, held.keeps(job), shown);
            return;
        }
    };
    let fmt_dir = match host.format_dir(&job.format) {
        Ok(d) => d,
        Err(e) => {
            send_json(
                out,
                kind::ERROR,
                &obj([
                    ("id", Json::Int(job.id)),
                    ("code", js("format")),
                    ("message", js(e)),
                ]),
            );
            let o = compile::Outcome::none("failed");
            done(out, job, &o, t0, None, held.keeps(job), shown);
            return;
        }
    };
    let _ = std::fs::create_dir_all(scratch);
    // (the document's own directories, which the client and the run write
    // at every compile, are `stat`ed at every check: `fswatch::exclude`)
    for d in [job.root.clone(), job.output_dir.clone()] {
        flashtex_engine::fswatch::exclude(&d.to_string_lossy());
        if let Ok(c) = std::fs::canonicalize(&d) {
            flashtex_engine::fswatch::exclude(&c.to_string_lossy());
        }
    }
    // `[fonts]` (PROPOSAL.md §4.5), read after the client's buffers are
    // written, so an unsaved manifest counts
    let fonts = fonts::setup(&job.root, &job.format);
    let mut notes = fonts.notes;
    let with_fonts;
    let job = if fonts.code.is_empty() {
        job
    } else if job.main.contains(['{', '}', '%', '\\', '#', '^', '~']) {
        notes.push((
            "warning",
            format!("[fonts] not applied: the main file's name {:?} cannot follow them on TeX's first line", job.main),
        ));
        job
    } else {
        with_fonts = Job {
            preamble: fonts.code,
            ..job.clone()
        };
        &with_fonts
    };
    // the document's persisted S₀ (in-process runs only)
    let with_s0;
    let job = match (&host.s0_cache, &host.engine) {
        (Some(dir), Some(_)) if !job.export => {
            with_s0 = Job {
                s0_file: Some(dir.join(job.s0_name())),
                ..job.clone()
            };
            &with_s0
        }
        _ => job,
    };
    let auto = job
        .external_tools
        .as_deref()
        .map_or(host.external_tools, |p| p == "auto");
    let mut cause = None;
    let mut rounds = 0;
    let mut ran_any = false;
    // a settled export's runs, and those since a tool changed something
    let (mut passes, mut since) = (0, 0);
    loop {
        let keep = held.begin(job);
        if !job.settle || passes == 0 {
            started(out, job, &host.exe, keep, cause);
        }
        for (sev, m) in notes.drain(..) {
            send_json(
                out,
                kind::DIAGNOSTIC,
                &obj([
                    ("id", Json::Int(job.id)),
                    ("severity", js(sev)),
                    ("message", js(m)),
                    ("file", js("flashtex.toml")),
                ]),
            );
        }
        let mut o = compile::compile(
            &host.exe,
            &fmt_dir,
            job,
            accept,
            out,
            running,
            t0,
            scratch,
            &host.children,
            spares,
            host.engine.as_ref(),
            held,
            passes,
            // (an export runs no tools)
            &|| {
                !job.export
                    && rounds < compile::MAX_ROUNDS
                    && tools::due(job, auto, &host.programs, memory)
            },
        );
        if job.settle {
            passes += o.passes;
            since += 1;
            let ran = matches!(o.status, "ok" | "error");
            // (the tools run after the first pass already, as latexmk's do,
            // and again when what they read changes)
            let changed = ran
                && rounds < compile::MAX_ROUNDS
                && tools::after_compile(
                    job,
                    auto,
                    &host.programs,
                    memory,
                    out,
                    host.tool_timeout,
                    &host.children,
                    running,
                )
                .1;
            if running.lock().unwrap().cancelled {
                o.status = "cancelled";
            } else if changed {
                rounds += 1;
                since = 0;
                continue;
            } else if o.unsettled && since < compile::MAX_PASSES {
                continue;
            } else {
                o.say(job, accept, out);
            }
            o.passes = passes;
            done(out, job, &o, t0, None, keep, shown);
            break;
        }
        done(out, job, &o, t0, cause, keep, shown);
        if o.fatal {
            // The engine thread died (`inproc::FATAL_EXIT`): its engine is
            // in no known state, and no later compile could run. The DONE
            // is out (each frame is flushed); the host ends, its children
            // with it (`proc.rs`), and the app starts a new one.
            eprintln!("flashtex-host-unicode: the engine thread died; exiting");
            std::process::exit(inproc::FATAL_EXIT);
        }
        if job.export || o.status == "cancelled" || o.status == "failed" {
            break;
        }
        // a new S₀ goes to its file, after the compile's DONE
        if let (Some(e), Some(p)) = (host.engine.as_ref(), job.s0_file.as_ref()) {
            e.save_s0(p.clone(), job.root.clone());
        }
        let (ran, changed) = tools::after_compile(
            job,
            auto,
            &host.programs,
            memory,
            out,
            host.tool_timeout,
            &host.children,
            running,
        );
        ran_any |= ran;
        let again = changed || o.deferred;
        if !again || rounds >= compile::MAX_ROUNDS || running.lock().unwrap().cancelled {
            if job.external_tools.is_some() {
                let mut f = vec![
                    ("id".to_string(), Json::Int(job.id)),
                    ("event".to_string(), js("settled")),
                    ("ran".to_string(), Json::Bool(ran_any)),
                    ("rounds".to_string(), Json::Int(rounds as i64)),
                    ("skipped".to_string(), Json::Int(memory.skipped() as i64)),
                ];
                if again && rounds >= compile::MAX_ROUNDS {
                    f.push(("limit".into(), Json::Bool(true)));
                }
                send_json(out, kind::TOOL, &Json::Obj(f));
            }
            break;
        }
        rounds += 1;
        cause = Some("tools");
    }
}

/// For an export, its output directory: `<out>.export` made a copy of the
/// output directory (`flashtex_engine::host::export_stage`); None for a
/// preview compile, an export whose output directory is the project, or a
/// settled one, which is all that runs there.
fn export_staging(job: &Job) -> Result<Option<PathBuf>, String> {
    use flashtex_engine::host::export_stage;
    if !job.export || job.settle {
        return Ok(None);
    }
    let Some(dir) = export_stage::staging_dir(&job.root, &job.output_dir) else {
        return Ok(None);
    };
    let out = export_stage::absolute_out_dir(&job.root, &job.output_dir);
    std::fs::create_dir_all(&out)
        .and_then(|()| export_stage::stage(&out, &dir, &job.jobname))
        .map_err(|e| format!("cannot prepare the export directory {}: {e}", dir.display()))?;
    Ok(Some(dir))
}

/// A compile's `STARTED`; `cause`: "tools" when what the tools made asks for
/// it, whereupon a client drops what the compile before it reported.
fn started(out: &Out, job: &Job, exe: &Path, keep: bool, cause: Option<&str>) {
    let mut argv = job.argv();
    argv[0] = exe.to_string_lossy().into_owned();
    let mut f = vec![
        ("id".to_string(), Json::Int(job.id)),
        ("pid".to_string(), Json::Int(std::process::id() as i64)),
        (
            "argv".to_string(),
            Json::Arr(argv.into_iter().map(js).collect()),
        ),
        (
            "output_dir".to_string(),
            js(job.output_dir.to_string_lossy().into_owned()),
        ),
        (
            "mode".to_string(),
            js(match (job.export, job.settle) {
                (_, true) => flashtex_engine::host::SETTLED_EXPORT,
                (true, _) => "export",
                _ => "resident",
            }),
        ),
        ("keep".to_string(), Json::Bool(keep)),
        (
            "incremental".to_string(),
            Json::Bool(job.incremental && !job.export),
        ),
    ];
    if let Some(c) = cause {
        f.push(("cause".into(), js(c)));
    }
    send_json(out, kind::STARTED, &Json::Obj(f));
}

/// The pages last reported for each document (root, PDF path) of a
/// connection (`done`).
type Shown = HashMap<(PathBuf, PathBuf), u32>;

/// The compile's `DONE`. Its `pages` is the document's page count as the
/// client should now show it, as the Classic host's (`resident.rs`): a
/// compile that ended (`ok`, `error`) sets it; one that `failed` (no run,
/// or the engine thread died, #2130) keeps the pages last reported, or
/// more if it sent more, so the preview keeps the last good pages instead
/// of none. `typeset_pages` is this compile's own count, whatever `pages`
/// keeps. `shown` holds the last reported count of each document of the
/// connection (its root and PDF: a client that compiles two documents on one
/// connection keeps each one's pages, never the other's).
#[allow(clippy::too_many_arguments)]
fn done(
    out: &Out,
    job: &Job,
    o: &compile::Outcome,
    t0: Instant,
    cause: Option<&str>,
    keep: bool,
    shown: &mut Shown,
) {
    let key = || (job.root.clone(), job.output_dir.join(&job.jobname));
    let pages = match o.status {
        _ if job.export => o.pages,
        "ok" | "error" => {
            shown.insert(key(), o.pages);
            o.pages
        }
        "failed" => o.pages.max(shown.get(&key()).copied().unwrap_or(0)),
        _ => o.pages,
    };
    let (status, exit_code, diagnostics, passes, first_page_ms) = (
        o.status,
        o.exit_code,
        o.diagnostics,
        o.passes,
        o.first_page_ms,
    );
    let pdf = job.output_dir.join(format!("{}.pdf", job.jobname));
    let log = job.output_dir.join(format!("{}.log", job.jobname));
    let ms = |v: f64| Json::Num((v * 10.0).round() / 10.0);
    let mut f = vec![
        ("id".to_string(), Json::Int(job.id)),
        ("status".to_string(), js(status)),
        (
            "exit_code".to_string(),
            exit_code.map_or(Json::Null, |c| Json::Int(c as i64)),
        ),
        ("pages".to_string(), Json::Int(pages as i64)),
        (
            "bytes".to_string(),
            Json::Int(std::fs::metadata(&pdf).map_or(0, |m| m.len() as i64)),
        ),
        ("diagnostics".to_string(), Json::Int(diagnostics as i64)),
        (
            "elapsed_ms".to_string(),
            ms(t0.elapsed().as_secs_f64() * 1e3),
        ),
        (
            "first_page_ms".to_string(),
            first_page_ms.map_or(Json::Null, ms),
        ),
        (
            "pdf".to_string(),
            if job.export {
                flashtex_engine::host::export_stage::whole_pdf(pdf)
            } else {
                Some(pdf)
            }
            .map_or(Json::Null, |p| js(p.to_string_lossy())),
        ),
        ("log".to_string(), js(log.to_string_lossy().into_owned())),
        (
            "mode".to_string(),
            // a compile whose first run went on from S₀ or a page re-ran
            // only the document's body, or part of it
            js(if job.settle {
                flashtex_engine::host::SETTLED_EXPORT
            } else if job.export {
                "export"
            } else if matches!(o.starts.first(), Some(&"s0" | &"page")) {
                "incremental"
            } else {
                "cold"
            }),
        ),
        (
            "starts".to_string(),
            Json::Arr(o.starts.iter().map(|s| js(*s)).collect()),
        ),
        ("passes".to_string(), Json::Int(passes as i64)),
        ("typeset_pages".to_string(), Json::Int(o.pages as i64)),
        ("keep".to_string(), Json::Bool(keep)),
    ];
    if let Some(c) = cause {
        f.push(("cause".into(), js(c)));
    }
    send_json(out, kind::DONE, &Json::Obj(f));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_parse() {
        let a: Vec<String> = [
            "--socket",
            "/tmp/s",
            "--once",
            "--accept-timeout",
            "2",
            "--external-tools",
            "auto",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let o = Opts::parse(&a).unwrap();
        assert_eq!(o.socket, PathBuf::from("/tmp/s"));
        assert!(o.once && o.external_tools);
        assert_eq!(o.formats, ["xelatex"]);
        assert!(Opts::parse(&[]).is_err());
    }

    /// A `HELLO` of another protocol or major is refused, as `flashtex-host`
    /// refuses it (lane AUDIT-DL): before, the Unicode host took any
    /// `protocol`, and a `version` without two numbers (`[4]`, `[4, "x"]`,
    /// none at all) as 3.2.
    #[test]
    fn a_hello_of_another_protocol_or_major_is_refused() {
        let minor = |s: &str| client_minor(&Json::parse(s).unwrap());
        assert_eq!(
            minor(r#"{"protocol": "display-list-v3", "version": [3, 3]}"#),
            Some(3)
        );
        assert_eq!(
            minor(r#"{"protocol": "display-list-v3", "version": [3, 1], "accept": []}"#),
            Some(1)
        );
        assert_eq!(
            minor(r#"{"protocol": "display-list-v3", "version": [3]}"#),
            Some(0)
        );
        for refused in [
            r#"{"protocol": "display-list-v2", "version": [3, 2]}"#,
            r#"{"version": [3, 2]}"#,
            r#"{"protocol": "display-list-v3", "version": [4, 0]}"#,
            r#"{"protocol": "display-list-v3", "version": [4]}"#,
            r#"{"protocol": "display-list-v3", "version": [4, "x"]}"#,
            r#"{"protocol": "display-list-v3", "version": ["3", 2]}"#,
            r#"{"protocol": "display-list-v3"}"#,
            r#"{"protocol": "display-list-v3", "version": 3}"#,
            "null",
        ] {
            assert_eq!(minor(refused), None, "{refused}");
        }
    }
}
