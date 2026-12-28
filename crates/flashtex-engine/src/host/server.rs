//! `flashtex-host --socket PATH`: the engine host's socket server
//! (docs/protocol/display-list-v3.md §6; DESIGN.md §3, §5, §6.1).
//!
//! A client connects, says `HELLO`, and asks to `COMPILE` a project. The host
//! keeps **one resident engine** per document (`crate::incr::Session`, on its
//! own thread: `super::resident`): the first compile is a full run that takes
//! S₀ and a checkpoint after every page; a later compile finds what the
//! client's edits changed, restores the newest checkpoint before them, and
//! re-typesets from there until the state converges with the previous run
//! (DESIGN.md §5.1–§5.4). The display list of every page the engine ships
//! out streams to the client as it is shipped (`crate::displaylist`), so the
//! edited page arrives first; pages the compile did not re-typeset are
//! either kept by the client (`"incremental": true`, protocol 3.1) or sent
//! again from the host's cache (the default, as in 3.0), always in page
//! order. `PAGES` messages say which of the client's pages are current and
//! which are stale while the rest is re-typeset; diagnostics come from the
//! engine's terminal and, for a `diag-v1` client, from its notes
//! (`crate::diag`); `DONE` ends each compile.
//!
//! With `"external_tools": "auto"` (a trusted project; protocol 3.2) or
//! `--external-tools auto`, the host also runs bibtex, biber and makeindex
//! from the user's TeX Live when latexmk would, after the compile's `DONE`,
//! and compiles again with what they made (`super::external`).
//!
//! `"export": true` asks instead for a one-shot run of the engine as a child
//! process with pdflatex's command line (the exported PDF, compressed, which
//! the parity gates compare with pdflatex's): the path of lane P3, kept.
//!
//! GPL-2.0-or-later like the engine. The app never links this program; it
//! runs it and talks to its socket.
//!
//! ```text
//! flashtex-host --socket /tmp/flashtex.sock [--engine PATH] [--format NAME]...
//!     [--once [--accept-timeout SECONDS]] [--no-warm] [--s0-cache DIR]
//!     [--profile low-memory|balanced|high-performance] [--budget BYTES] [--timed SECONDS]
//!     [--keep-warm MS] [--keep-warm-pause US]
//!     [--external-tools off|auto] [--tool-timeout SECONDS]
//! ```
//!
//! `--once` serves one connection, then exits. Until that connection comes,
//! the host also exits (removing its socket) when the process that started
//! it is gone (Unix: its parent changed), or after `--accept-timeout`
//! seconds, so a client killed before it connected leaves no host behind.
//!
//! `--profile NAME` (or `FLASHTEX_PROFILE`): the performance mode the host
//! starts in, `balanced` by default (`crate::profile`: the checkpoints'
//! budget and spacing, keep-warm, prepare-ahead, idle trimming); a client
//! may choose another (`HELLO.profile`, `PROFILE`; capability `profile-v1`).
//! `--budget`, `--timed` and `--keep-warm` pin their knob in every mode.
//!
//! `--keep-warm MS` (or `FLASHTEX_HOST_KEEP_WARM_MS`; default 2000, the
//! owner's decision 10A, and High Performance's 10000; 0 turns it off): after each compile the engine
//! thread polls for the next request for MS milliseconds instead of
//! sleeping, so that the next keystroke's compile starts on a core already
//! at full speed (an idle Apple Silicon core runs a burst at a half to a
//! third of its speed). It costs a busy core only while the user types and
//! MS after the last keystroke, never while idle; `--keep-warm-pause US`
//! (default 100; 0 spins throughout) alternates sleeps and spins of US
//! microseconds, which kept the latency at about half the CPU.
//! Measured in docs/evidence/p4-finish-2026-09-30/.
//!
//! At start-up it reports which TeX Live (or bundle) the engine reads and
//! makes each `--format` ready (default `pdflatex`), building it into the
//! format cache if needed (see [`prepare`]); HELLO carries both. Then, unless
//! `--no-warm`, it warms the resident engine up (kpathsea, the font map, the
//! format: a one-page document) so that the first compile, or the reopening
//! of a document from its persisted S₀ (`--s0-cache`, DESIGN.md §1.2's
//! ≤ 100 ms reopen), pays none of that.
//!
//! `--engine PATH` is the engine program the export runs and the format
//! preparation start (default: this program, which runs as the engine when
//! invoked as `pdftex`).

use flashtex_display_list::frame::{read_frame, write_frame};
use flashtex_display_list::json::{obj, s as js, Json};
use flashtex_display_list::transport::Stream;
use flashtex_display_list::{kind, PROTOCOL, VERSION_MAJOR, VERSION_MINOR};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub(crate) type Out = Arc<Mutex<BufWriter<Stream>>>;

/// `--keep-warm-pause`'s default: 100 us sleeps between 100 us spins kept
/// the latency of a full spin (plain/full 10/120/1,000, 300 ms between
/// keystrokes) at about half its CPU: 30-33 against 60 CPU s per minute of
/// typing (docs/evidence/p4-finish-2026-09-30/, `warm_cost.py`).
const DEFAULT_KEEP_WARM_PAUSE_US: u64 = 100;

pub(crate) fn send(out: &Out, k: u8, body: &[u8]) -> bool {
    let mut w = out.lock().unwrap_or_else(|p| p.into_inner());
    write_frame(&mut *w, k, body).is_ok() && w.flush().is_ok()
}

pub(crate) fn send_json(out: &Out, k: u8, j: &Json) -> bool {
    send(out, k, j.to_string().as_bytes())
}

pub(crate) fn error(out: &Out, id: Option<i64>, code: &str, message: &str) {
    let mut kv = vec![
        ("code".to_string(), js(code)),
        ("message".to_string(), js(message)),
    ];
    if let Some(i) = id {
        kv.insert(0, ("id".into(), Json::Int(i)));
    }
    send_json(out, kind::ERROR, &Json::Obj(kv));
}

pub(crate) struct Config {
    /// The engine program for export runs and format preparation.
    pub engine: PathBuf,
    pub engine_version: String,
    /// What the engine reads (TeX Live or the bundle) and the formats made
    /// ready at start-up, for HELLO.
    pub texmf: Json,
    /// Where S₀ of each document persists (DESIGN.md §5.1), if anywhere.
    pub s0_cache: Option<PathBuf>,
    /// The resident engine's options; a performance mode's knobs (budget,
    /// checkpoint spacing) are applied over them (`crate::profile`).
    pub opts: crate::incr::Options,
    /// The performance mode the host starts in (`--profile`,
    /// `FLASHTEX_PROFILE`; Balanced by default): its knobs include the
    /// keep-warm window (`--keep-warm MS`: after a compile, the engine
    /// thread polls for the next request this long instead of sleeping,
    /// `resident::Engine::run`). A client's `HELLO` or `PROFILE` changes it.
    pub profile: crate::profile::Profile,
    /// Knobs the command line or the environment fixed: no profile changes
    /// them.
    pub pinned: crate::profile::Pinned,
    /// `--keep-warm-pause US`: while warm, alternate sleeps and spins of
    /// this length instead of spinning throughout (0: spin).
    pub keep_warm_pause: std::time::Duration,
    /// External tools: the programs found, the default policy, the timeout.
    pub tools: Arc<super::external::Config>,
}

/// One client connection, as the engine thread sees it.
pub(crate) struct Conn {
    pub id: u64,
    pub out: Out,
    /// COMPILE requests sent to the engine thread and not yet taken: when
    /// one is waiting, the running compile's later output is not sent (the
    /// newer compile sends what is current then), but for the page typed on
    /// (`incr::Session::awaiting`).
    pub queued: AtomicU64,
    /// `ATTEND`s read: a newer one stops what the one before prepares.
    pub attends: AtomicU64,
    /// A `--once` host's connection has closed: every compile is cancelled.
    pub gone: AtomicBool,
    /// Where the last COMPILE read edits, for the preparation it may wait
    /// for (`Session::attend_for`): none if it edits more than one place.
    pub typed: Mutex<Option<crate::incr::Place>>,
    /// The last `ATTEND`'s place.
    attended: Mutex<Option<crate::incr::Place>>,
    /// Compile ids the client cancelled.
    pub cancelled: Mutex<HashSet<i64>>,
    /// The client's protocol minor version (from its HELLO).
    pub minor: i64,
    /// The client accepted `diag-v1` (its HELLO's `accept`): it gets
    /// `DIAG` messages instead of `DIAGNOSTIC`s (spec §6.7).
    pub diag: bool,
    /// The client accepted `progress-v1`: it gets `PROGRESS` heartbeats (spec §6.8).
    pub progress: bool,
    /// The client accepted `form-state`: its FORMs flagged INHERITS start
    /// from where they are drawn (spec §4.3); without it, a stream that
    /// relies on that comes INCOMPLETE.
    pub form_state: bool,
    /// The client accepted `image-state`: an included PDF page starts from
    /// where it is drawn (spec §5.2); without it, a stream that relies on
    /// that comes INCOMPLETE.
    pub image_state: bool,
    /// The client accepted `span-shift-v1`: moved lines reach it as
    /// `SPAN_SHIFT`s, not as every moved span re-declared (spec §5.3.1).
    pub span_shift: bool,
    /// The client accepted `shading`: it gets SHADING items; without it, a
    /// stream with one comes INCOMPLETE (spec §4.8).
    pub shading: bool,
    /// The client accepted `alpha` (or `color-spaces`): it gets FILL_ALPHA
    /// and STROKE_ALPHA; without either, a stream with one comes
    /// INCOMPLETE (spec §11.3).
    pub alpha: bool,
    /// The client accepted `soft-mask`: it gets SOFT_MASK; without it, a
    /// stream with one comes INCOMPLETE (spec §4.10).
    pub soft_mask: bool,
    /// The client accepted `pattern`: it gets FILL_PATTERN; without it, a
    /// stream with one comes INCOMPLETE (spec §4.11).
    pub pattern: bool,
    /// The client accepted `line-state`: it gets LINE_STATE; without it, a
    /// stream with one comes INCOMPLETE (spec §11.4).
    pub line_state: bool,
    /// The client accepted `shading-pattern`: it gets FILL_PATTERN of a
    /// shading pattern; without it, a stream with one comes INCOMPLETE
    /// (spec §4.11).
    pub shading_pattern: bool,
}

impl Conn {
    /// The capability-gated items the client accepted, as
    /// `FLASHTEX_DISPLAY_LIST_ACCEPT` lists them for an export's engine.
    pub(crate) fn accepts(&self) -> String {
        use flashtex_display_list::accept::{
            ALPHA, FORM_STATE, IMAGE_STATE, LINE_STATE, PATTERN, SHADING, SHADING_PATTERN,
            SOFT_MASK,
        };
        [
            (self.shading, SHADING),
            (self.form_state, FORM_STATE),
            (self.image_state, IMAGE_STATE),
            (self.alpha, ALPHA),
            (self.soft_mask, SOFT_MASK),
            (self.pattern, PATTERN),
            (self.line_state, LINE_STATE),
            (self.shading_pattern, SHADING_PATTERN),
        ]
        .iter()
        .filter(|x| x.0)
        .map(|x| x.1)
        .collect::<Vec<_>>()
        .join(",")
    }

    pub fn is_cancelled(&self, id: i64) -> bool {
        self.gone.load(Ordering::SeqCst)
            || self
                .cancelled
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains(&id)
    }
}

/// What the connection threads ask of the engine thread.
pub(crate) enum Req {
    Compile {
        conn: Arc<Conn>,
        req: Json,
        t0: Instant,
    },
    Closed(u64),
    /// The connection of a `--once` host has closed (`super::leave`): `leave::
    /// SAVING` when a save begins, and what was done.
    Leave(mpsc::Sender<&'static str>),
    Warm(mpsc::Sender<Result<f64, String>>),
    /// A client chose a performance mode (`HELLO.profile` or `PROFILE`,
    /// capability `profile-v1`): applied between compiles; `reply`: send
    /// the client a `PROFILE` with the effective knobs once applied.
    Profile {
        conn: Arc<Conn>,
        profile: crate::profile::Profile,
        reply: bool,
    },
    /// Where the client's user is looking (`ATTEND`, capability
    /// `attend-v1`): prepared while nothing else waits.
    Attend {
        conn: Arc<Conn>,
        place: crate::incr::Place,
        /// Its number (`Conn::attends`).
        n: u64,
    },
    /// The external tools' worker is done (`super::external`).
    ToolsDone {
        gen: u64,
        conn: Arc<Conn>,
        req: Json,
        id: i64,
        report: super::external::Report,
    },
}

static CONNECTIONS: AtomicU64 = AtomicU64::new(0);

/// `flashtex-host --socket PATH ...`: `args` is the whole command line;
/// returns the exit status.
pub fn main(args: Vec<String>) -> i32 {
    let mut socket = None;
    let mut engine = None;
    let mut once = false;
    // `--once`: the process that started this host, so that the host goes
    // when it goes (taken before the format is prepared, which takes time).
    #[cfg(unix)]
    let parent = std::os::unix::process::parent_id();
    let mut accept_timeout: Option<f64> = None;
    let mut warm = true;
    let mut s0_cache = std::env::var_os("FLASHTEX_S0_CACHE").map(PathBuf::from);
    let mut opts = crate::incr::Options::default();
    let mut pinned = crate::profile::Pinned::from_env();
    let mut mode = crate::profile::Mode::from_env();
    let mut keep_warm_pause_us: u64 = std::env::var("FLASHTEX_HOST_KEEP_WARM_PAUSE_US")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_KEEP_WARM_PAUSE_US);
    let mut formats: Vec<String> = Vec::new();
    let mut tools_default = super::external::Policy::Off;
    let mut tool_timeout = 120.0f64;
    let mut i = 1;
    while i < args.len() {
        let v = args.get(i + 1).cloned();
        match args[i].as_str() {
            "--socket" => {
                socket = v;
                i += 1;
            }
            "--engine" => {
                engine = v;
                i += 1;
            }
            "--once" => once = true,
            "--accept-timeout" => {
                match v.as_deref().and_then(|v| v.parse::<f64>().ok()) {
                    Some(t) if t > 0.0 => accept_timeout = Some(t),
                    _ => {
                        eprintln!("flashtex-host: --accept-timeout SECONDS");
                        return 2;
                    }
                }
                i += 1;
            }
            "--no-warm" => warm = false,
            "--s0-cache" => {
                s0_cache = v.map(PathBuf::from);
                i += 1;
            }
            "--profile" => {
                match v.as_deref().and_then(crate::profile::Mode::parse) {
                    Some(m) => mode = m,
                    None => {
                        eprintln!("flashtex-host: --profile low-memory|balanced|high-performance");
                        return 2;
                    }
                }
                i += 1;
            }
            "--budget" => {
                match v.and_then(|v| v.parse().ok()) {
                    Some(b) => pinned.budget = Some(b),
                    None => {
                        eprintln!("flashtex-host: --budget BYTES");
                        return 2;
                    }
                }
                i += 1;
            }
            "--timed" => {
                match v.and_then(|v| v.parse().ok()) {
                    Some(t) => pinned.timed_s = Some(t),
                    None => {
                        eprintln!("flashtex-host: --timed SECONDS");
                        return 2;
                    }
                }
                i += 1;
            }
            "--keep-warm" => {
                match v.and_then(|v| v.parse().ok()) {
                    Some(t) => pinned.keep_warm_ms = Some(t),
                    None => {
                        eprintln!("flashtex-host: --keep-warm MS");
                        return 2;
                    }
                }
                i += 1;
            }
            "--keep-warm-pause" => {
                match v.and_then(|v| v.parse().ok()) {
                    Some(t) => keep_warm_pause_us = t,
                    None => {
                        eprintln!("flashtex-host: --keep-warm-pause MICROSECONDS");
                        return 2;
                    }
                }
                i += 1;
            }
            "--format" => {
                if let Some(f) = v {
                    formats.push(f);
                }
                i += 1;
            }
            "--external-tools" => {
                match v.as_deref().and_then(super::external::Policy::parse) {
                    Some(p) => tools_default = p,
                    None => {
                        eprintln!("flashtex-host: --external-tools off|auto");
                        return 2;
                    }
                }
                i += 1;
            }
            "--tool-timeout" => {
                match v.and_then(|v| v.parse::<f64>().ok()).filter(|t| *t > 0.0) {
                    Some(t) => tool_timeout = t,
                    None => {
                        eprintln!("flashtex-host: --tool-timeout SECONDS");
                        return 2;
                    }
                }
                i += 1;
            }
            "--help" | "-h" => {
                println!("usage: flashtex-host --socket PATH [--engine PATH] [--format NAME]... [--once [--accept-timeout SECONDS]] [--no-warm] [--s0-cache DIR] [--profile low-memory|balanced|high-performance] [--budget BYTES] [--timed SECONDS] [--keep-warm MS] [--keep-warm-pause US] [--external-tools off|auto] [--tool-timeout SECONDS]");
                println!("       flashtex-host serve|iserve|bench|open|selftest|layout ... (see src/host/tools.rs)");
                return 0;
            }
            a => {
                eprintln!("flashtex-host: unknown argument {a}");
                return 2;
            }
        }
        i += 1;
    }
    let Some(socket) = socket else {
        eprintln!("flashtex-host: --socket PATH is required");
        return 2;
    };
    let engine = engine
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from("flashtex-initex"));
    // This program's own version needs no process (a process start costs
    // tens of milliseconds before the first compile); another engine's is
    // asked for.
    let engine_version = if is_this_program(&engine) {
        crate::system::version_text()
            .lines()
            .next()
            .unwrap_or_default()
            .to_string()
    } else {
        crate::os::engine_command(&engine)
            .arg("-version")
            .output()
            .ok()
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .next()
                    .map(str::to_string)
            })
            .unwrap_or_default()
    };
    if formats.is_empty() {
        formats.push("pdflatex".into());
    }
    let mut texmf = prepare(&engine, &formats);
    let tools = Arc::new(super::external::Config {
        programs: super::external::Programs::discover(),
        default: tools_default,
        timeout: std::time::Duration::from_secs_f64(tool_timeout),
    });
    if let Json::Obj(kv) = &mut texmf {
        kv.push(("tools".into(), tools.programs.json()));
        kv.push(("external_tools".into(), js(tools.default.name())));
    }
    let profile = crate::profile::Profile::new(mode, &pinned);
    opts.apply_profile(&profile);
    // The S₀/S₁ cache, pruned to the mode's cap in the background once the
    // first document is open (`super::s0cache`).
    if let Some(d) = &s0_cache {
        super::s0cache::prune_in_background(d.clone(), super::s0cache::cap(mode));
    }
    let cfg = Arc::new(Config {
        engine,
        engine_version,
        texmf,
        s0_cache,
        opts,
        profile,
        pinned,
        keep_warm_pause: std::time::Duration::from_micros(keep_warm_pause_us),
        tools,
    });
    crate::sched::start();
    // The resident engine: one thread, which owns every engine's state
    // (thread-local) and runs the compiles one at a time. A deep stack, as
    // TeX's recursion may need.
    let (tx, rx) = mpsc::channel::<Req>();
    let cfg2 = cfg.clone();
    let tx2 = tx.clone();
    let engine_thread = std::thread::Builder::new()
        .name("engine".into())
        .stack_size(512 << 20)
        .spawn(move || {
            crate::sched::engine_thread();
            // (a panic there ends the host, not only the thread: the client
            // would wait for a DONE that never comes, where a host that
            // ends is started again at once)
            let run = || super::resident::Engine::new(cfg2, tx2).run(rx);
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err() {
                std::process::exit(101);
            }
        });
    if let Err(e) = engine_thread {
        eprintln!("flashtex-host: cannot start the engine thread: {e}");
        return 1;
    }
    // Warm the resident engine up before saying what was prepared (one JSON
    // line, with `warm_ms`), then listen.
    let mut said = match &cfg.texmf {
        Json::Obj(kv) => kv.clone(),
        _ => vec![],
    };
    if warm && formats.iter().any(|f| f == "pdflatex") {
        let (dtx, drx) = mpsc::channel();
        let _ = tx.send(Req::Warm(dtx));
        match drx.recv() {
            Ok(Ok(s)) => said.push(("warm_ms".into(), Json::Num((s * 1e4).round() / 10.0))),
            Ok(Err(e)) => said.push(("warm_error".into(), js(e))),
            Err(_) => {}
        }
    }
    say(&format!("flashtex-host: {}", Json::Obj(said)));
    let _ = std::fs::remove_file(&socket);
    // Owner-only from the start, or not at all (`os::bind_owner_only`
    // removes a socket it could not restrict): the host never listens on a
    // socket another account could connect to.
    let listener = match crate::os::bind_owner_only(Path::new(&socket)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("flashtex-host: {socket}: cannot listen there, owner-only: {e}");
            return 1;
        }
    };
    // Ready: a supervisor may wait for this line.
    say(&format!("flashtex-host: listening on {socket}"));
    // `--once` serves the process that started it: when that process is
    // gone before it connected (killed, crashed), or no connection comes
    // within `--accept-timeout`, the host removes its socket and exits
    // instead of waiting for ever. Once connected, the connection's end
    // ends the host as before.
    // One lock decides between the two: the watcher exits only while it
    // holds it and `connected` is false, and an accepted connection is
    // marked under it, so a connection accepted is never dropped by the
    // watcher's exit (it either sees `connected`, or exits before the
    // accept loop can mark it).
    let connected = Arc::new(std::sync::Mutex::new(false));
    if once {
        let (connected, socket) = (connected.clone(), socket.clone());
        let t0 = Instant::now();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let Ok(guard) = connected.lock() else { return };
            if *guard {
                return;
            }
            #[cfg(unix)]
            let orphaned = std::os::unix::process::parent_id() != parent;
            #[cfg(not(unix))]
            let orphaned = false;
            let late = accept_timeout.is_some_and(|t| t0.elapsed().as_secs_f64() > t);
            if orphaned || late {
                let _ = std::fs::remove_file(&socket);
                // Not `eprintln!`, which panics when the write fails: a
                // dead parent has often taken its end of the stderr pipe
                // with it, and the panic ended this thread before the
                // `exit`, so the orphan waited for ever (#1491's finding;
                // tests/host_lifetime.rs).
                let _ = writeln!(
                    std::io::stderr(),
                    "flashtex-host: {} before a connection (--once); exiting",
                    if orphaned {
                        "the parent process exited"
                    } else {
                        "--accept-timeout passed"
                    }
                );
                std::process::exit(0); // still holding the lock
            }
            drop(guard);
        });
    }
    let mut left = "";
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        if let Ok(mut c) = connected.lock() {
            *c = true;
        }
        let cfg = cfg.clone();
        let tx2 = tx.clone();
        let h = std::thread::spawn(move || {
            crate::sched::set(crate::sched::Work::Key);
            connection(conn, &cfg, tx2, once)
        });
        if once {
            let _ = h.join();
            let _ = std::fs::remove_file(&socket);
            left = super::leave::finish(&tx);
            break;
        }
    }
    let _ = std::fs::remove_file(&socket);
    if once {
        super::crash::exit(&format!("the connection (--once) closed; {left}"));
    } else {
        super::crash::exit("the listener stopped");
    }
    0
}

/// Start-up (DESIGN.md 4.4): which TeX Live (or bundle) the engine will
/// read, and each format made ready, so that the first compile does not pay
/// for building it (about 4 s; a validated cache hit is milliseconds). A
/// format that a compile takes from the format cache is found or built there
/// in this process (`ready_in_process`); any other is loaded by an engine
/// process, as a compile will load it (`system.rs` `find_format`). Both use
/// the entry the compile uses.
fn prepare(engine: &Path, formats: &[String]) -> Json {
    #[cfg(feature = "kpathsea")]
    let texlive = crate::resolver::discover_texlive()
        .map(|t| js(t.describe()))
        .unwrap_or(Json::Null);
    #[cfg(not(feature = "kpathsea"))]
    let texlive = Json::Null;
    // A bundle's fetches (opening it fetches its index and core, which can
    // take a while on a cold cache) are reported as they go, one line each
    // (`{"bundle_progress": ...}`), so the app can show them; the resident
    // engine's own on-demand fetches later are reported the same way.
    #[cfg(all(feature = "distribution", not(feature = "tex82")))]
    crate::bundle::set_progress(|p| {
        say(&format!(
            "flashtex-host: {}",
            obj([(
                "bundle_progress",
                obj([
                    ("what", js(p.what)),
                    ("name", js(p.name.as_str())),
                    ("done", Json::Int(p.done as i64)),
                    ("total", Json::Int(p.total as i64)),
                ]),
            )])
        ))
    });
    // The process's own resolver, started once: the first compile (run as
    // `pdflatex`) keeps it, so kpathsea's start-up is not paid twice.
    let resolver = crate::system::with_resolver_for("pdflatex", |r| r.describe());
    let bundle = bundle_json(&resolver);
    let dir = std::env::temp_dir().join(format!("flashtex-host-prepare-{}", std::process::id()));
    let mut ready = Vec::new();
    // `pdflatex` last, so that the resolver left running is the one its
    // compiles keep.
    let mut order: Vec<&String> = formats.iter().filter(|f| *f != "pdflatex").collect();
    order.extend(formats.iter().filter(|f| *f == "pdflatex"));
    for f in order {
        let t0 = Instant::now();
        if let Some(r) = ready_in_process(engine, f) {
            let mut kv = vec![
                ("name".to_string(), js(f.as_str())),
                (
                    "status".to_string(),
                    js(if r.is_ok() { "ready" } else { "failed" }),
                ),
                (
                    "ms".to_string(),
                    Json::Num((t0.elapsed().as_secs_f64() * 1e4).round() / 10.0),
                ),
            ];
            if let Err(why) = r {
                kv.push((
                    "error".into(),
                    js(why.chars().take(400).collect::<String>()),
                ));
            }
            ready.push((f, Json::Obj(kv)));
            continue;
        }
        let _ = std::fs::create_dir_all(&dir);
        // Load the format and stop at once (\@@end in LaTeX, \end in plain).
        let st = crate::os::engine_command(engine)
            .arg(format!("-fmt={f}"))
            .args(["-interaction=batchmode", "-jobname=flashtex-host-prepare"])
            .arg(format!("-output-directory={}", dir.display()))
            .arg("\\csname @@end\\endcsname\\end")
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();
        let (ok, why) = match st {
            Ok(o) if o.status.success() => (true, String::new()),
            Ok(o) => (
                false,
                String::from_utf8_lossy(&o.stderr)
                    .trim()
                    .chars()
                    .take(400)
                    .collect(),
            ),
            Err(e) => (false, e.to_string()),
        };
        let mut kv = vec![
            ("name".to_string(), js(f.as_str())),
            (
                "status".to_string(),
                js(if ok { "ready" } else { "failed" }),
            ),
            (
                "ms".to_string(),
                Json::Num((t0.elapsed().as_secs_f64() * 1e4).round() / 10.0),
            ),
        ];
        if !ok {
            kv.push(("error".into(), js(why)));
        }
        ready.push((f, Json::Obj(kv)));
    }
    let _ = std::fs::remove_dir_all(&dir);
    // In the order asked for.
    let ready: Vec<Json> = formats
        .iter()
        .filter_map(|f| ready.iter().find(|(g, _)| *g == f).map(|(_, j)| j.clone()))
        .collect();
    obj([
        ("texlive", texlive),
        ("resolver", js(resolver)),
        ("bundle", bundle),
        // Why typesetting cannot start (no TeX Live, bundle unusable), with
        // what to do; null when it can.
        (
            "setup",
            crate::resolver::setup_problem().map_or(Json::Null, |p| js(p.message())),
        ),
        ("formats", Json::Arr(ready)),
    ])
}

/// Whether `engine` is this program (the default `--engine`).
fn is_this_program(engine: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    std::env::current_exe()
        .ok()
        .and_then(|me| canon(&me))
        .is_some_and(|me| canon(engine).is_some_and(|e| e == me))
}

/// A format made ready in this process, exactly as a compile finds it
/// (system.rs `find_format`: the format cache, `formats::ensure_format`,
/// with the process's resolver), instead of in an engine process started
/// for it: that process's start, kpathsea start-up and format load were
/// about a quarter of a second before every host could listen. A build,
/// when the cache has no valid format, still runs INITEX in its own
/// process (`FormatCache::build`). `None` where a compile would not take
/// the cache path (another `--engine`, `FLASHTEX_FORMATS`, a format on the
/// search path, the cache turned off): there the engine process loads the
/// format as before.
#[cfg(feature = "distribution")]
fn ready_in_process(engine: &Path, f: &str) -> Option<Result<(), String>> {
    if !is_this_program(engine)
        || !crate::formats::cache_enabled()
        || std::env::var("FLASHTEX_FORMATS").is_ok_and(|d| !d.is_empty())
    {
        return None;
    }
    crate::system::with_resolver_for(f, |r| {
        let name = format!("{f}.fmt");
        if r.find(&name, crate::resolver::Format::Fmt).is_some() {
            return None;
        }
        Some(
            crate::formats::ensure_format(f, f, r)
                .map(|_| ())
                .map_err(|e| e.to_string()),
        )
    })
}

#[cfg(not(feature = "distribution"))]
fn ready_in_process(_engine: &Path, _f: &str) -> Option<Result<(), String>> {
    None
}

/// `HELLO.texmf.bundle`: the configured bundle (`bundle::BundleSpec::
/// configured`: the environment, else a `flashtex-bundle.lock`), whether
/// the engine reads it (`active`: no TeX Live, or `FLASHTEX_RESOLVER=
/// bundle`), and where its configuration came from; null when none is
/// configured. `error` when its configuration does not parse.
fn bundle_json(resolver: &str) -> Json {
    #[cfg(all(feature = "distribution", not(feature = "tex82")))]
    {
        return match crate::bundle::BundleSpec::configured() {
            None => Json::Null,
            Some(Err(e)) => obj([("error", js(e))]),
            Some(Ok((spec, origin))) => obj([
                ("digest", js(spec.digest.as_str())),
                ("url", js(spec.url.as_str())),
                ("origin", js(origin.describe())),
                ("offline", Json::Bool(spec.offline)),
                (
                    "active",
                    Json::Bool(resolver == format!("bundle {}", spec.digest)),
                ),
            ]),
        };
    }
    #[allow(unreachable_code)]
    {
        let _ = resolver;
        Json::Null
    }
}

/// A line on stdout for a supervisor, which may have stopped reading.
pub(crate) fn say(line: &str) {
    let mut o = std::io::stdout();
    let _ = writeln!(o, "{line}");
    let _ = o.flush();
}

/// One running export (a child engine process; `super::passes`: one after
/// the other).
pub(super) struct Running {
    pub id: i64,
    pub child: Arc<Mutex<Option<Child>>>,
    pub cancelled: Arc<Mutex<bool>>,
    pub thread: std::thread::JoinHandle<()>,
}

impl Running {
    fn cancel(self) {
        *self.cancelled.lock().unwrap() = true;
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
        let _ = self.thread.join();
    }
}

/// The capabilities this host announces in HELLO.
pub(crate) const CAPABILITIES: &[&str] = &[
    "compile",
    "cancel",
    "diagnostics",
    "font-programs",
    "font-formats",
    "have-fonts",
    "resident",
    "incremental",
    "buffers",
    "edits",
    "viewport",
    "pages-status",
    "export",
    "external-tools",
    // Every PAGE/FORM carries ORIGINS and RULE_GEOMETRY (spec §4.2, §4.4).
    "exact-geometry",
    // COMPILE `halt_on_error` is honoured (`Job::halt`): a client's strict mode.
    "halt-on-error",
    // COMPILE `includeonly` is honoured (`Job::includeonly`): a client's
    // chapter focus through LaTeX's own `\includeonly` (lane FOCUS-CHAPTER).
    "includeonly",
    // An export's `recorder` is honoured: `-recorder`, JOBNAME.fls beside
    // the log (`flashtex pack`).
    "recorder",
    // ATTEND is acted on: the caret's restart point is prepared while idle.
    flashtex_display_list::ATTEND_CAPABILITY,
    super::passes::CAPABILITY,
    super::passes::PAGES_CAPABILITY,
    flashtex_display_list::diag::CAPABILITY,
    flashtex_display_list::PROGRESS_CAPABILITY,
    // HELLO `profile` and the PROFILE message: performance modes (spec §6.9).
    flashtex_display_list::PROFILE_CAPABILITY,
    // SPAN_SHIFT for a client that accepts it (spec §5.3.1).
    flashtex_display_list::SPAN_SHIFT_CAPABILITY,
    // SHADING items for a client that accepts them (spec §4.8).
    flashtex_display_list::accept::SHADING,
    // FILL_ALPHA/STROKE_ALPHA (pgf's opacity, an ExtGState's `ca`/`CA`)
    // for a client that accepts them (spec §11.3).
    flashtex_display_list::accept::ALPHA,
    // SOFT_MASK (pgf's fadings, beamer's shadows) for a client that
    // accepts it (spec §4.10).
    flashtex_display_list::accept::SOFT_MASK,
    // FILL_PATTERN (pgf's patterns) for a client that accepts it (spec
    // §4.11).
    flashtex_display_list::accept::PATTERN,
    // LINE_STATE (stroked glyphs' pen) for a client that accepts it (spec
    // §11.4).
    flashtex_display_list::accept::LINE_STATE,
    // FILL_PATTERN of a shading pattern (pgfplots' `shader=interp`) for a
    // client that accepts it (spec §4.11).
    flashtex_display_list::accept::SHADING_PATTERN,
];

fn connection(stream: Stream, cfg: &Config, tx: mpsc::Sender<Req>, once: bool) {
    let id = CONNECTIONS.fetch_add(1, Ordering::Relaxed);
    flashtex_display_list::widen_socket_buffers(&stream);
    let Ok(wstream) = stream.try_clone() else {
        return;
    };
    let out: Out = Arc::new(Mutex::new(BufWriter::with_capacity(1 << 20, wstream)));
    let mut r = BufReader::new(stream);
    // HELLO
    let diag;
    let progress;
    let form_state;
    let image_state;
    let span_shift;
    let shading;
    let alpha;
    let soft_mask;
    let pattern;
    let line_state;
    let shading_pattern;
    let profile;
    let minor = match read_frame(&mut r) {
        Ok(Some((k, body))) if k == kind::C_HELLO => {
            let j = std::str::from_utf8(&body)
                .ok()
                .and_then(|t| Json::parse(t).ok())
                .unwrap_or(Json::Null);
            let version = j.get("version").and_then(Json::as_array);
            let major = version.and_then(|a| a.first()).and_then(Json::as_i64);
            if j.str_field("protocol") != Some(PROTOCOL) || major != Some(VERSION_MAJOR as i64) {
                error(
                    &out,
                    None,
                    "version",
                    &format!("this host speaks {PROTOCOL} {VERSION_MAJOR}.{VERSION_MINOR}"),
                );
                return;
            }
            diag = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::diag::CAPABILITY))
            });
            progress = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::PROGRESS_CAPABILITY))
            });
            form_state = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::accept::FORM_STATE))
            });
            image_state = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::accept::IMAGE_STATE))
            });
            span_shift = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::SPAN_SHIFT_CAPABILITY))
            });
            shading = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::accept::SHADING))
            });
            alpha = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                use flashtex_display_list::accept::{ALPHA, COLOR_SPACES};
                a.iter()
                    .any(|x| x.as_str() == Some(ALPHA) || x.as_str() == Some(COLOR_SPACES))
            });
            soft_mask = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::accept::SOFT_MASK))
            });
            pattern = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::accept::PATTERN))
            });
            line_state = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::accept::LINE_STATE))
            });
            shading_pattern = j.get("accept").and_then(Json::as_array).is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some(flashtex_display_list::accept::SHADING_PATTERN))
            });
            // A mode the host does not know is ignored, as unknown names are
            // (the host's own then stays, and its HELLO says which).
            profile = j
                .str_field("profile")
                .and_then(crate::profile::Mode::parse)
                .map(|m| crate::profile::Profile::new(m, &cfg.pinned));
            version
                .and_then(|a| a.get(1))
                .and_then(Json::as_i64)
                .unwrap_or(0)
        }
        _ => {
            error(&out, None, "protocol", "expected HELLO");
            return;
        }
    };
    let hello = obj([
        ("protocol", js(PROTOCOL)),
        (
            "version",
            Json::Arr(vec![
                Json::Int(VERSION_MAJOR as i64),
                Json::Int(VERSION_MINOR as i64),
            ]),
        ),
        (
            "server",
            js(concat!("flashtex-host ", env!("CARGO_PKG_VERSION"))),
        ),
        ("engine", js(cfg.engine_version.as_str())),
        ("texmf", cfg.texmf.clone()),
        (
            "capabilities",
            Json::Arr(CAPABILITIES.iter().map(|c| js(*c)).collect()),
        ),
        ("profile", profile.as_ref().unwrap_or(&cfg.profile).json()),
    ]);
    if !send_json(&out, kind::HELLO, &hello) {
        return;
    }
    let conn = Arc::new(Conn {
        id,
        out: out.clone(),
        queued: AtomicU64::new(0),
        attends: AtomicU64::new(0),
        gone: AtomicBool::new(false),
        typed: Mutex::new(None),
        attended: Mutex::new(None),
        cancelled: Mutex::new(HashSet::new()),
        minor,
        diag,
        progress,
        form_state,
        image_state,
        span_shift,
        shading,
        alpha,
        soft_mask,
        pattern,
        line_state,
        shading_pattern,
    });
    if let Some(p) = profile {
        let _ = tx.send(Req::Profile {
            conn: conn.clone(),
            profile: p,
            reply: false,
        });
    }
    let mut export: Option<Running> = None;
    let mut memories = super::passes::Memories::new();
    loop {
        let (k, body) = match read_frame(&mut r) {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => {
                error(&out, None, "protocol", &e.to_string());
                break;
            }
        };
        let t0 = Instant::now();
        let j = std::str::from_utf8(&body)
            .ok()
            .and_then(|t| Json::parse(t).ok());
        match k {
            kind::COMPILE => {
                let Some(req) = j else {
                    error(&out, None, "request", "COMPILE is not JSON");
                    continue;
                };
                if let Some(run) = export.take() {
                    run.cancel();
                }
                if super::passes::asked(&req) {
                    match super::passes::start(cfg, &conn, &req, &mut memories) {
                        Ok(run) => export = Some(run),
                        Err(e) => error(&out, req.int_field("id"), "request", &e),
                    }
                } else if req.get("export").and_then(Json::as_bool) == Some(true) {
                    match start_export(cfg, &out, &req, id, conn.diag, conn.accepts()) {
                        Ok(run) => export = Some(run),
                        Err(e) => error(&out, req.int_field("id"), "request", &e),
                    }
                } else {
                    // A compile already queued or running for this
                    // connection is superseded: `queued` tells it so.
                    crate::sched::key_waits();
                    let attended = conn.attended.lock().unwrap_or_else(|p| p.into_inner());
                    *conn.typed.lock().unwrap_or_else(|p| p.into_inner()) =
                        edited_place(&req).or_else(|| buffer_place(&req, attended.as_ref()));
                    drop(attended);
                    conn.queued.fetch_add(1, Ordering::SeqCst);
                    // (a running compile looks at once: `checkpoint::PREEMPT_HINT`)
                    crate::checkpoint::hint_preempt();
                    if tx
                        .send(Req::Compile {
                            conn: conn.clone(),
                            req,
                            t0,
                        })
                        .is_err()
                    {
                        error(&out, None, "request", "the engine thread has stopped");
                        break;
                    }
                }
            }
            kind::CANCEL => {
                let cid = j.as_ref().and_then(|j| j.int_field("id"));
                match export.take() {
                    Some(run) if cid.is_none() || cid == Some(run.id) => run.cancel(),
                    other => export = other,
                }
                if let Some(c) = cid {
                    conn.cancelled
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(c);
                    crate::checkpoint::hint_preempt();
                }
            }
            kind::C_PROFILE => {
                let m = j.as_ref().and_then(|j| j.str_field("profile"));
                match m.and_then(crate::profile::Mode::parse) {
                    Some(m) => {
                        let _ = tx.send(Req::Profile {
                            conn: conn.clone(),
                            profile: crate::profile::Profile::new(m, &cfg.pinned),
                            reply: true,
                        });
                    }
                    None => error(
                        &out,
                        None,
                        "request",
                        "PROFILE: profile is low-memory, balanced or high-performance",
                    ),
                }
            }
            kind::ATTEND => {
                // (a malformed one asks for nothing: it has no reply)
                if let Some(place) = j.as_ref().and_then(attended_place) {
                    *conn.attended.lock().unwrap_or_else(|p| p.into_inner()) = Some(place.clone());
                    let n = conn.attends.fetch_add(1, Ordering::SeqCst) + 1;
                    // (it stops the preparation for the place before it)
                    crate::checkpoint::hint_preempt();
                    let _ = tx.send(Req::Attend {
                        conn: conn.clone(),
                        place,
                        n,
                    });
                }
            }
            kind::BYE => break,
            _ => {} // unknown kinds from a later minor version are ignored
        }
    }
    if let Some(run) = export.take() {
        run.cancel();
    }
    if once {
        conn.gone.store(true, Ordering::SeqCst);
        crate::checkpoint::hint_preempt();
    }
    let _ = tx.send(Req::Closed(id));
}

/// An `ATTEND`'s place: the caret when it names one, else the page shown.
fn attended_place(j: &Json) -> Option<crate::incr::Place> {
    use crate::incr::Place;
    let caret = j.str_field("path").zip(j.int_field("offset"));
    match caret {
        Some((path, offset)) => Some(Place::Caret {
            path: path.to_string(),
            offset: u64::try_from(offset).ok()?,
        }),
        None => Some(Place::Page(usize::try_from(j.int_field("viewport")?).ok()?)),
    }
}

/// Where a `COMPILE` with one edit changes the text.
fn edited_place(req: &Json) -> Option<crate::incr::Place> {
    let some = |k| {
        req.get(k)
            .and_then(Json::as_array)
            .filter(|a| !a.is_empty())
    };
    match (some("buffers"), some("edits")) {
        (None, Some([e])) => attended_place(e),
        _ => None,
    }
}

/// Where a `COMPILE` with one whole buffer changes the text: at the caret,
/// when the last `ATTEND` put it in that file. The first key in a file the
/// client had not sent comes so, and names no place itself.
fn buffer_place(req: &Json, attended: Option<&crate::incr::Place>) -> Option<crate::incr::Place> {
    let some = |k| req.get(k).and_then(Json::as_array).unwrap_or(&[]);
    let ([b], [], Some(crate::incr::Place::Caret { path, .. })) =
        (some("buffers"), some("edits"), attended)
    else {
        return None;
    };
    crate::lineshift::same_path(path, b.str_field("path")?)
        .then(|| attended.cloned())
        .flatten()
}

/// A `COMPILE`'s job: what pdflatex's command line is made of (§6.3).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Job {
    pub root: PathBuf,
    pub main: String,
    pub format: String,
    pub shell: Option<&'static str>,
    pub out_dir: PathBuf,
    pub jobname: String,
    /// `-halt-on-error` (`"halt_on_error": true`): TeX stops at the first
    /// error, as `pdflatex -halt-on-error` does (the app's strict mode).
    pub halt: bool,
    /// `"includeonly": ["chapters/03", …]` (lane FOCUS-CHAPTER): LaTeX's own
    /// `\includeonly`, given on pdflatex's command line before the main file
    /// (`pdflatex '\AtBeginDocument{\includeonly{chapters/03}}\input
    /// main.tex'`, see `argv`). The names as the document's `\include`s
    /// write them, comma-joined; the other chapters' pages and references
    /// come from their `.aux` files. None: the whole document (the main
    /// file alone).
    pub includeonly: Option<String>,
}

impl Job {
    /// The job a `COMPILE` asks for (`conn`: the connection, for the
    /// default output directory), checked, with the output directory made.
    pub fn parse(req: &Json, conn: u64) -> Result<Job, String> {
        let root = PathBuf::from(req.str_field("root").ok_or("COMPILE needs root")?);
        if !root.is_absolute() || !root.is_dir() {
            return Err(format!(
                "root {} is not an absolute directory",
                root.display()
            ));
        }
        let main = req
            .str_field("main")
            .ok_or("COMPILE needs main")?
            .to_string();
        let mp = Path::new(&main);
        if !inside(mp) {
            return Err("main must be a path inside root".into());
        }
        if !root.join(mp).is_file() {
            return Err(format!("{main} does not exist in root"));
        }
        let format = req.str_field("format").unwrap_or("pdflatex").to_string();
        if format.contains('/') {
            return Err("format is a name, not a path".into());
        }
        let out_dir = match req.str_field("output_dir") {
            Some(d) => PathBuf::from(d),
            None => {
                std::env::temp_dir().join(format!("flashtex-host-{}-{conn}", std::process::id()))
            }
        };
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("output_dir: {e}"))?;
        let jobname = req
            .str_field("jobname")
            .map(str::to_string)
            .unwrap_or_else(|| {
                mp.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "texput".into())
            });
        if let Some(p) = req.str_field("external_tools") {
            if super::external::Policy::parse(p).is_none() {
                return Err(format!("external_tools {p}: off or auto"));
            }
        }
        let shell = match req.str_field("shell_escape").unwrap_or("default") {
            "default" => None,
            "off" => Some("-no-shell-escape"),
            "restricted" => Some("-shell-restricted"),
            "on" => Some("-shell-escape"),
            other => {
                return Err(format!(
                    "shell_escape {other}: default, off, restricted or on"
                ))
            }
        };
        let halt = match req.get("halt_on_error") {
            None | Some(Json::Null) => false,
            Some(Json::Bool(b)) => *b,
            Some(_) => return Err("halt_on_error is a boolean".into()),
        };
        let includeonly = match req.get("includeonly") {
            None | Some(Json::Null) => None,
            Some(Json::Arr(names)) => Some(includeonly_list(names, &main)?),
            Some(_) => return Err("includeonly is an array of \\include names".into()),
        };
        Ok(Job {
            root,
            main,
            format,
            shell,
            out_dir,
            jobname,
            halt,
            includeonly,
        })
    }

    /// The output directory is the project directory itself: pdflatex then
    /// runs without `-output-directory`, as latexmk and a user run it
    /// (with it, pdfTeX finds an included figure through the output
    /// directory and writes its absolute path as `/PTEX.FileName`, where a
    /// plain run writes `./fig.pdf`: P-T2 differs).
    fn out_is_root(&self) -> bool {
        super::export_stage::out_is_root(&self.root, &self.out_dir)
    }

    /// The output directory, absolute.
    fn absolute_out_dir(&self) -> PathBuf {
        super::export_stage::absolute_out_dir(&self.root, &self.out_dir)
    }

    /// Where an export runs: `<out>.export`, or None when the output
    /// directory is the project itself (`super::export_stage`).
    fn export_staging(&self) -> Option<PathBuf> {
        super::export_stage::staging_dir(&self.root, &self.out_dir)
    }

    /// pdflatex's command line for the job (without argv[0]).
    pub fn argv(&self) -> Vec<String> {
        let mut argv = vec![
            format!("-fmt={}", self.format),
            "-interaction=nonstopmode".to_string(),
            "-file-line-error".to_string(),
        ];
        if self.halt {
            argv.push("-halt-on-error".to_string());
        }
        if !self.out_is_root() {
            argv.push(format!("-output-directory={}", self.out_dir.display()));
        }
        argv.push(format!("-jobname={}", self.jobname));
        if let Some(f) = self.shell {
            argv.push(f.to_string());
        }
        argv.push(match &self.includeonly {
            None => self.main.clone(),
            // `\includeonly` runs in the `begindocument` hook: after
            // `\document` has read the `.aux` and before it disables the
            // preamble commands, and before any `\include`, so its effect
            // is the preamble's (the same pages, streams and `.aux` as
            // `\includeonly{…}\input main.tex` under pdflatex, measured).
            // In the preamble its name lookup (l3's `\file_full_name:n`,
            // `\pdffilesize`) would put the chapter's content in S₀'s key,
            // and every keystroke in the focused chapter would be a cold
            // run from the format; after the `.aux` point it is a read of
            // the body (of the whole chapter: its size, #1724). An edit in the
            // chapter restarts before that read, and goes on near the edit
            // once the read is seen to have left nothing behind
            // (`crate::revalidate`).
            // LaTeX's `\input` without a brace is the primitive (`\@@input`),
            // so the main file is read exactly as a bare first line reads it.
            Some(list) => format!(
                "\\AtBeginDocument{{\\includeonly{{{list}}}}}\\input {}",
                input_name(&self.main)
            ),
        });
        argv
    }
}

/// The `includeonly` names, checked and comma-joined. Each is an
/// `\include` argument as the document writes it: a relative path inside
/// the root with nothing TeX would read as markup on a first line (no
/// comma, brace, backslash, `%`, `#`, `"` or control character), so the
/// list means exactly the names given. `main` must be a name `\input` can
/// take (no `"`; one with a space is quoted).
fn includeonly_list(names: &[Json], main: &str) -> Result<String, String> {
    if names.is_empty() {
        return Err("includeonly names no \\include".into());
    }
    if main.contains('"') || main.chars().any(char::is_control) {
        return Err("includeonly needs a main file name without quotes".into());
    }
    let bad = |c: char| matches!(c, ',' | '{' | '}' | '\\' | '%' | '#' | '"') || c.is_control();
    let mut list = Vec::with_capacity(names.len());
    for n in names {
        let Some(name) = n.as_str() else {
            return Err("includeonly is an array of \\include names".into());
        };
        // Rooted on any platform, whatever `Path` says on this one: on
        // Windows `/abs` is not `is_absolute` (no drive), and `C:x` is
        // relative to drive C's current directory.
        let rooted = name.starts_with(['/', '\\'])
            || matches!(name.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic());
        if name.is_empty()
            || name.trim() != name
            || name.chars().any(bad)
            || rooted
            || !inside(Path::new(name))
        {
            return Err(format!(
                "includeonly: {name:?} is not an \\include name inside root"
            ));
        }
        list.push(name);
    }
    Ok(list.join(","))
}

/// The main file as `\input` names it on the first line: quoted when it
/// holds a space (web2c's quoted file names), else as given.
fn input_name(main: &str) -> String {
    if main.contains(' ') {
        format!("\"{main}\"")
    } else {
        main.to_string()
    }
}

/// A relative path that stays inside its base (no `..`, not absolute).
pub(crate) fn inside(p: &Path) -> bool {
    !p.is_absolute()
        && !p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        && p.components().next().is_some()
}

/// Directory-relative opens for [`open_confined`], on `libc`.
///
/// This mirrors the few helpers it needs from `flashtex-project-files`'s
/// `sys.rs` (`open_at`, `open_dir_at_nofollow`). The engine must not depend
/// on that crate: it pulls in the package resolver's network/TLS stack,
/// with Apache-2.0-only crates, across the DESIGN.md §3 licence boundary.
#[cfg(unix)]
pub(crate) mod rooted {
    use std::ffi::{CString, OsStr};
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    pub(crate) use libc::{O_CREAT, O_RDONLY, O_RDWR, O_WRONLY};

    /// The project root, pinned: its directory, and the names it was opened
    /// by (as given, and with its links resolved), against which a link
    /// whose target is absolute is placed.
    pub(crate) struct Root {
        pub(crate) dir: File,
        names: Vec<PathBuf>,
    }

    impl Root {
        /// `abs`, an absolute link target, as a path below the root, if it
        /// names one (`None`: it names a place outside, or the root itself
        /// by a name it was not opened by).
        pub(crate) fn below<'a>(&self, abs: &'a Path) -> Option<&'a Path> {
            self.names.iter().find_map(|n| abs.strip_prefix(n).ok())
        }
    }

    /// The project root, pinned. A symlink *at* the root is followed (a
    /// project opened as `~/thesis -> ~/Dropbox/thesis` is the user's own
    /// choice); everything below it is walked from this fd, no-follow
    /// (`open_confined`).
    pub(crate) fn open_root(root: &Path) -> io::Result<Root> {
        use std::os::unix::fs::OpenOptionsExt;
        let dir = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NONBLOCK)
            .open(root)?;
        let mut names = vec![root.to_path_buf()];
        // (a name only: the walk is from `dir` whatever the names say)
        if let Ok(c) = root.canonicalize() {
            if c != root {
                names.push(c);
            }
        }
        Ok(Root { dir, names })
    }

    /// `openat(dir, name, flags | O_CLOEXEC | O_NONBLOCK, mode)`. (The
    /// `O_NONBLOCK`, as in `sys.rs`: a FIFO at the name fails or returns at
    /// once instead of blocking the host; regular files are unaffected.)
    pub(crate) fn open_at(dir: &File, name: &OsStr, flags: i32, mode: u32) -> io::Result<File> {
        let c = CString::new(name.as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path component"))?;
        // SAFETY: `c` is NUL-terminated and outlives the call, `dir` is an
        // open descriptor, and the variadic mode is the promoted `c_uint`.
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                c.as_ptr(),
                flags | libc::O_CLOEXEC | libc::O_NONBLOCK,
                mode as libc::c_uint,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` is freshly opened and owned by nothing else.
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    /// Directory `name` inside `dir`, refusing a symlink. Linux says
    /// `ELOOP`; macOS says `ENOTDIR` for a link to a directory, which is
    /// classified with `fstatat(AT_SYMLINK_NOFOLLOW)` (never a second open)
    /// and reported as `ELOOP` too.
    pub(crate) fn open_dir_at_nofollow(dir: &File, name: &OsStr) -> io::Result<File> {
        match open_at(
            dir,
            name,
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
            0,
        ) {
            Err(e) if e.raw_os_error() == Some(libc::ENOTDIR) && is_symlink_at(dir, name) => {
                Err(io::Error::from_raw_os_error(libc::ELOOP))
            }
            other => other,
        }
    }

    pub(crate) fn is_symlink_at(dir: &File, name: &OsStr) -> bool {
        let Ok(c) = CString::new(name.as_bytes()) else {
            return false;
        };
        let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: a valid C string, an open directory descriptor, and a
        // `libc::stat` buffer of the target's own layout.
        let rc = unsafe {
            libc::fstatat(
                dir.as_raw_fd(),
                c.as_ptr(),
                st.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        // SAFETY: `fstatat` returned 0, so it filled the struct.
        rc == 0 && (unsafe { st.assume_init() }.st_mode & libc::S_IFMT) == libc::S_IFLNK
    }

    /// The target of link `name` in `dir` (`readlinkat`).
    pub(crate) fn read_link_at(dir: &File, name: &OsStr) -> io::Result<PathBuf> {
        let c = CString::new(name.as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path component"))?;
        let mut buf = vec![0u8; libc::PATH_MAX as usize];
        // SAFETY: a valid C string, an open directory descriptor, and a
        // buffer of `buf.len()` bytes, which readlinkat does not overrun.
        let n = unsafe {
            libc::readlinkat(
                dir.as_raw_fd(),
                c.as_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(n as usize);
        Ok(PathBuf::from(std::ffi::OsString::from_vec(buf)))
    }
}

/// The links [`open_confined`] follows for one path, at most: a longer
/// chain, or a loop, is refused (`ELOOP`).
#[cfg(unix)]
pub(crate) const MAX_LINKS: usize = 8;

/// Open a project file from a pinned root, walking `rel` one component at a
/// time from the root's descriptor and opening each no-follow. A link met
/// on the way (a directory's or the file's) is read (`readlinkat`) and its
/// target walked the same way in its place -- from the link's directory,
/// or from the root when it is absolute and names a place below the root
/// -- one hop at a time, at most [`MAX_LINKS`]. Fails closed: a target
/// outside the root (absolute elsewhere, or a `..` above the root), too
/// many links, or anything the walk cannot read is an error, and nothing
/// is opened outside the root, a link swapped in during the walk included.
/// (A `..` steps back along the directories walked, never `openat("..")`.)
///
/// Known limit: a directory the walk holds that another process renames
/// out of the root before the last `openat` still takes the open (the walk
/// is from its descriptor, wherever it now is). That needs write access to
/// the root and to the place outside; no link is involved.
#[cfg(unix)]
pub(crate) fn open_confined(
    root: &rooted::Root,
    rel: &Path,
    flags: i32,
) -> std::io::Result<std::fs::File> {
    use std::collections::VecDeque;
    use std::ffi::OsString;
    use std::io::{Error, ErrorKind};
    use std::path::Component;
    if !inside(rel) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "a path inside root is required",
        ));
    }
    let names = |p: &Path| -> VecDeque<OsString> {
        p.components()
            .filter_map(|c| match c {
                Component::Normal(n) => Some(n.to_os_string()),
                Component::ParentDir => Some(OsString::from("..")),
                _ => None,
            })
            .collect()
    };
    let outside = |to: &Path| {
        Error::new(
            ErrorKind::PermissionDenied,
            format!("a link leads outside root, to {}", to.display()),
        )
    };
    let mut todo = names(rel);
    // (the directories walked, the root first: a `..` steps back one)
    let mut dirs = vec![root.dir.try_clone()?];
    let mut links = 0;
    while let Some(name) = todo.pop_front() {
        if name == ".." {
            // (only from a link's target: `inside` refuses one in `rel`)
            if dirs.len() == 1 {
                return Err(outside(Path::new("..")));
            }
            dirs.pop();
            continue;
        }
        let dir = dirs.last().expect("the root at least");
        let r = if todo.is_empty() {
            rooted::open_at(dir, &name, flags | libc::O_NOFOLLOW, 0o666)
        } else {
            rooted::open_dir_at_nofollow(dir, &name)
        };
        match r {
            Ok(f) if todo.is_empty() => return Ok(f),
            Ok(d) => {
                dirs.push(d);
                continue;
            }
            Err(e)
                if e.raw_os_error() == Some(libc::ELOOP) && rooted::is_symlink_at(dir, &name) => {}
            Err(e) => return Err(e),
        }
        links += 1;
        if links > MAX_LINKS {
            return Err(Error::from_raw_os_error(libc::ELOOP));
        }
        let to = rooted::read_link_at(dir, &name)?;
        let mut next = if to.is_absolute() {
            let below = root.below(&to).ok_or_else(|| outside(&to))?;
            dirs.truncate(1);
            names(below)
        } else {
            names(&to)
        };
        next.append(&mut todo);
        todo = next;
    }
    // (the names ran out on a directory: a link to the root, or to `..`)
    Err(Error::new(ErrorKind::InvalidInput, "not a file"))
}

/// The font keys a `COMPILE` says the client holds.
pub(crate) fn have_fonts(req: &Json) -> Vec<String> {
    req.get("have_fonts")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The font formats beyond `type1` and `none` whose programs a `COMPILE`
/// says the client takes (`font_formats`, docs/protocol/display-list-v3.md
/// §5.1): `truetype`, `opentype`, `type3`.
pub(crate) fn font_formats(req: &Json) -> Vec<String> {
    req.get("font_formats")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Start an export: the engine as a child process, its frames relayed from
/// descriptor 3 (lane P3's host). `DONE.pdf` is then the compressed PDF,
/// as pdflatex writes it.
fn start_export(
    cfg: &Config,
    out: &Out,
    req: &Json,
    conn: u64,
    diag: bool,
    accepts: String,
) -> Result<Running, String> {
    let id = req.int_field("id").ok_or("COMPILE needs an integer id")?;
    let mut job = Job::parse(req, conn)?;
    if let Some(staging) = job.export_staging() {
        super::export_stage::stage(&job.absolute_out_dir(), &staging, &job.jobname).map_err(
            |e| {
                format!(
                    "cannot prepare the export directory {}: {e}",
                    staging.display()
                )
            },
        )?;
        job.out_dir = staging;
    }
    let have_fonts = have_fonts(req);
    let font_formats = font_formats(req);
    let mut argv = job.argv();
    if req.get("recorder").and_then(Json::as_bool) == Some(true) {
        argv.insert(1, "-recorder".into());
    }
    let (root, out_dir, jobname) = (job.root.clone(), job.out_dir.clone(), job.jobname.clone());

    let channel = crate::os::ExportChannel::open().map_err(|e| e.to_string())?;
    let mut cmd = crate::os::engine_command(&cfg.engine);
    cmd.args(&argv)
        .current_dir(&root)
        .env("FLASHTEX_DISPLAY_LIST_HAVE_FONTS", have_fonts.join(","))
        .env("FLASHTEX_DISPLAY_LIST_FONT_FORMATS", font_formats.join(","))
        .env("FLASHTEX_DISPLAY_LIST_ACCEPT", accepts)
        // (as the resident engine: `system::make_output_subdir`, #1654)
        .env(crate::system::OUTPUT_SUBDIRS_ENV, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::sched::fill_command(&mut cmd);
    channel.attach(&mut cmd);
    let t0 = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot start the engine: {e}"))?;
    let exited = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let pid = child.id();
    let ours = channel.reader(pid, exited.clone());
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    send_json(
        out,
        kind::STARTED,
        &obj([
            ("id", Json::Int(id)),
            ("pid", Json::Int(pid as i64)),
            (
                "argv",
                Json::Arr(argv.iter().map(|a| js(a.as_str())).collect()),
            ),
            ("output_dir", js(out_dir.display().to_string())),
            ("mode", js("export")),
        ]),
    );
    let child = Arc::new(Mutex::new(Some(child)));
    let cancelled = Arc::new(Mutex::new(false));
    let (out2, child2, cancelled2) = (out.clone(), child.clone(), cancelled.clone());
    let root2 = root.clone();
    let thread = std::thread::spawn(move || {
        crate::sched::set(crate::sched::Work::Fill);
        // Frames from the engine, forwarded as they come.
        let out_r = out2.clone();
        let relay = std::thread::spawn(move || {
            crate::sched::set(crate::sched::Work::Fill);
            let mut r = BufReader::with_capacity(1 << 20, ours);
            let mut pages = 0u64;
            let mut bytes = 0u64;
            let mut first_page: Option<f64> = None;
            while let Ok(Some((k, body))) = read_frame(&mut r) {
                bytes += body.len() as u64 + 5;
                if k == kind::PAGE {
                    pages += 1;
                    if first_page.is_none() {
                        first_page = Some(t0.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                if !send(&out_r, k, &body) {
                    break;
                }
            }
            (pages, bytes, first_page)
        });
        // The terminal: diagnostics.
        let out_d = out2.clone();
        let diag = std::thread::spawn(move || {
            crate::sched::set(crate::sched::Work::Fill);
            let mut n = 0u64;
            if let Some(so) = stdout {
                if diag {
                    // diag-v1 from the terminal alone (the export is
                    // another process: no side channel), `exact: false`.
                    use std::io::Read;
                    let mut term = vec![];
                    let _ = BufReader::new(so).read_to_end(&mut term);
                    for (k, (_, mut d)) in super::diag::scan_terminal(&term, &root2)
                        .into_iter()
                        .enumerate()
                    {
                        d.id = id;
                        d.seq = k as i64;
                        send(&out_d, kind::DIAG, &d.encode());
                        n += 1;
                    }
                } else {
                    n = diagnostics(BufReader::new(so), &out_d, id, &root2);
                }
            }
            n
        });
        let err_t = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut e) = stderr {
                use std::io::Read;
                let _ = e.read_to_string(&mut s);
            }
            s
        });
        let status = loop {
            let mut g = child2.lock().unwrap();
            match g.as_mut().map(|c| c.try_wait()) {
                Some(Ok(Some(st))) => {
                    *g = None;
                    break Some(st);
                }
                Some(Ok(None)) => {}
                _ => break None,
            }
            drop(g);
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        exited.store(true, Ordering::Release);
        let (pages, bytes, first_page) = relay.join().unwrap_or((0, 0, None));
        let ndiag = diag.join().unwrap_or(0);
        let stderr_text = err_t.join().unwrap_or_default();
        let code = status.and_then(|s| s.code());
        let was_cancelled = *cancelled2.lock().unwrap();
        let st = if was_cancelled {
            "cancelled"
        } else if code == Some(0) {
            "ok"
        } else if code.is_some() {
            "error"
        } else {
            "failed"
        };
        let pdf = out_dir.join(format!("{jobname}.pdf"));
        let log = out_dir.join(format!("{jobname}.log"));
        let mut kv = vec![
            ("id".to_string(), Json::Int(id)),
            ("status".to_string(), js(st)),
            (
                "exit_code".to_string(),
                code.map(|c| Json::Int(c as i64)).unwrap_or(Json::Null),
            ),
            ("pages".to_string(), Json::Int(pages as i64)),
            ("bytes".to_string(), Json::Int(bytes as i64)),
            ("diagnostics".to_string(), Json::Int(ndiag as i64)),
            (
                "elapsed_ms".to_string(),
                Json::Num((t0.elapsed().as_secs_f64() * 1e6).round() / 1e3),
            ),
            (
                "first_page_ms".to_string(),
                first_page
                    .map(|v| Json::Num((v * 1e3).round() / 1e3))
                    .unwrap_or(Json::Null),
            ),
            (
                "pdf".to_string(),
                super::export_stage::whole_pdf(pdf)
                    .map_or(Json::Null, |p| js(p.display().to_string())),
            ),
            (
                "log".to_string(),
                if log.is_file() {
                    js(log.display().to_string())
                } else {
                    Json::Null
                },
            ),
        ];
        if !stderr_text.trim().is_empty() {
            kv.push((
                "stderr".into(),
                js(stderr_text.chars().take(4000).collect::<String>()),
            ));
        }
        send_json(&out2, kind::DONE, &Json::Obj(kv));
    });
    Ok(Running {
        id,
        child,
        cancelled,
        thread,
    })
}

/// Read the engine's terminal output and send what a user must see:
/// errors (`file:line: message`, with `-file-line-error`, or `! message`)
/// and LaTeX/package warnings. Returns how many were sent.
pub(crate) fn diagnostics(r: impl BufRead, out: &Out, id: i64, root: &Path) -> u64 {
    let mut n = 0;
    let mut lines = r
        .split(b'\n')
        .map_while(Result::ok)
        .map(|l| String::from_utf8_lossy(&l).into_owned());
    let send_d = |sev: &str, file: Option<String>, line: Option<i64>, msg: String| {
        let mut kv = vec![
            ("id".to_string(), Json::Int(id)),
            ("severity".to_string(), js(sev)),
            ("message".to_string(), js(msg)),
        ];
        if let Some(f) = file {
            let p = Path::new(&f);
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                root.join(f.trim_start_matches("./"))
            };
            kv.push(("file".into(), js(abs.display().to_string())));
        }
        if let Some(l) = line {
            kv.push(("line".into(), Json::Int(l)));
        }
        send_json(out, kind::DIAGNOSTIC, &Json::Obj(kv));
    };
    while let Some(l) = lines.next() {
        // file:line: message
        if let Some((file, rest)) = file_line_error(&l) {
            let (line, msg) = rest;
            send_d("error", Some(file), Some(line), msg);
            n += 1;
            continue;
        }
        if let Some(msg) = l.strip_prefix("! ") {
            send_d("error", None, None, msg.to_string());
            n += 1;
            continue;
        }
        // pdfTeX's fatal error (`pdftex_fail`: no PDF is produced, e.g. a
        // full disk's `fwrite() failed`, #2218), as diag-v1 reads it
        // (`diag::scan_terminal`)
        if l.starts_with("!pdfTeX error") {
            send_d("error", None, None, l.trim_start_matches('!').to_string());
            n += 1;
            continue;
        }
        let warn = ["LaTeX Warning: ", "Package ", "Class "]
            .iter()
            .any(|p| l.starts_with(p))
            && l.contains("Warning:");
        if warn {
            // A warning's text can continue on following lines up to a blank.
            // TeX breaks terminal lines after max_print_line (texmf.cnf:
            // 79) bytes, wherever that falls: such a break is not a space.
            const MAX_PRINT_LINE: usize = 79;
            let mut msg = l.clone();
            let mut prev = l.len();
            if !msg.ends_with('.') {
                for more in lines.by_ref() {
                    if more.trim().is_empty() {
                        break;
                    }
                    if prev == MAX_PRINT_LINE {
                        msg.push_str(&more);
                    } else {
                        msg.push(' ');
                        msg.push_str(more.trim());
                    }
                    prev = more.len();
                    if more.ends_with('.') {
                        break;
                    }
                }
            }
            let line = input_line(&msg);
            send_d("warning", None, line, msg);
            n += 1;
        }
    }
    n
}

/// `./main.tex:12: Undefined control sequence.` -> (file, (12, message)).
fn file_line_error(l: &str) -> Option<(String, (i64, String))> {
    let mut parts = l.splitn(3, ':');
    let file = parts.next()?;
    let line = parts.next()?;
    let msg = parts.next()?;
    if file.is_empty() || file.contains(' ') || !(file.ends_with(".tex") || file.contains('.')) {
        return None;
    }
    let n: i64 = line.parse().ok()?;
    Some((file.to_string(), (n, msg.trim_start().to_string())))
}

/// "... on input line 12." -> 12.
fn input_line(msg: &str) -> Option<i64> {
    let p = msg.rfind("input line ")?;
    msg[p + 11..]
        .trim_end_matches('.')
        .trim()
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod job_tests {
    use super::*;

    /// A COMPILE on a scratch root, with `halt` as its `halt_on_error`. Built
    /// as values, not JSON text: a Windows path's `\` is no JSON escape.
    fn req(halt: Option<Json>) -> Json {
        let dir = std::env::temp_dir().join(format!("flashtex-job-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        let path = |p: &Path| js(p.to_string_lossy().into_owned());
        let mut kv = vec![
            ("id".to_string(), Json::Int(1)),
            ("root".to_string(), path(&dir)),
            ("main".to_string(), js("main.tex")),
            ("output_dir".to_string(), path(&dir.join("out"))),
        ];
        if let Some(h) = halt {
            kv.push(("halt_on_error".to_string(), h));
        }
        Json::Obj(kv)
    }

    /// The rooted walk refuses a link that leads out of the root at every
    /// component, also after a directory is swapped for a link to a
    /// pre-existing outside file.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn rooted_open_refuses_swapped_symlinks() {
        use super::rooted as sys;
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("flashtex-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, away) = (base.join("root"), base.join("away"));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(root.join("sub/a.tex"), "a").unwrap();
        std::fs::write(away.join("b.tex"), "b").unwrap();
        let pinned = sys::open_root(&root).unwrap();
        assert!(open_confined(&pinned, Path::new("sub/a.tex"), sys::O_RDONLY).is_ok());
        std::fs::remove_dir_all(root.join("sub")).unwrap();
        symlink(&away, root.join("sub")).unwrap();
        assert!(open_confined(
            &pinned,
            Path::new("sub/b.tex"),
            libc::O_WRONLY | sys::O_CREAT
        )
        .is_err());
        assert_eq!(std::fs::read(away.join("b.tex")).unwrap(), b"b");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A failed lookup must never turn into permission to edit.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn rooted_open_refuses_failed_lookup() {
        use super::rooted as sys;
        let root = std::env::temp_dir().join(format!("flashtex-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        let pinned = sys::open_root(&root).unwrap();
        assert!(open_confined(
            &pinned,
            Path::new("missing/file.tex"),
            libc::O_WRONLY | sys::O_CREAT
        )
        .is_err());
        assert!(!root.join("missing/file.tex").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Links whose targets stay below the root are followed, one hop at a
    /// time (relative, absolute by the root's name, to a file, to a
    /// directory, through `..`, dangling to a file to make); links out of
    /// it (relative, absolute, by `..` above the root), loops and chains of
    /// more than `MAX_LINKS` are refused, and nothing outside is written or
    /// made.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn rooted_open_follows_links_that_stay_below_the_root() {
        use super::rooted as sys;
        use std::io::{Read, Write};
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("flashtex-inlinks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, away) = (base.join("root"), base.join("away"));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(root.join("real.tex"), "inside").unwrap();
        std::fs::write(root.join("sub/a.tex"), "a").unwrap();
        std::fs::write(away.join("b.tex"), "outside").unwrap();
        let ln = |to: &Path, at: &str| symlink(to, root.join(at)).unwrap();
        ln(Path::new("real.tex"), "alias.tex");
        ln(&root.join("real.tex"), "abs.tex");
        ln(Path::new("sub"), "shared");
        ln(Path::new("../real.tex"), "sub/up.tex");
        ln(Path::new("../sub"), "sub/again");
        ln(Path::new("sub/new.tex"), "dangling.tex");
        ln(Path::new("../away"), "out");
        ln(&away.join("b.tex"), "outabs.tex");
        ln(Path::new("../../away/b.tex"), "sub/esc.tex");
        ln(Path::new(".."), "parent");
        ln(Path::new("loop2"), "loop1");
        ln(Path::new("loop1"), "loop2");
        ln(Path::new("me"), "me");
        // chains: `c0` .. `c7` (8 links) and `d0` .. `d8` (9) to real.tex
        for (p, n) in [("c", super::MAX_LINKS), ("d", super::MAX_LINKS + 1)] {
            for i in 0..n {
                let to = if i + 1 == n {
                    "real.tex".to_string()
                } else {
                    format!("{p}{}", i + 1)
                };
                ln(Path::new(&to), &format!("{p}{i}"));
            }
        }
        let pinned = sys::open_root(&root).unwrap();
        let read = |p: &str| -> Result<String, String> {
            let mut s = String::new();
            open_confined(&pinned, Path::new(p), sys::O_RDONLY)
                .and_then(|mut f| f.read_to_string(&mut s))
                .map(|_| s)
                .map_err(|e| e.to_string())
        };
        for p in [
            "alias.tex",
            "abs.tex",
            "sub/up.tex",
            "c0",
            "sub/again/again/up.tex",
        ] {
            assert_eq!(read(p).as_deref(), Ok("inside"), "{p}");
        }
        assert_eq!(read("shared/a.tex").as_deref(), Ok("a"));
        let mut f = open_confined(
            &pinned,
            Path::new("dangling.tex"),
            sys::O_RDWR | sys::O_CREAT,
        )
        .expect("a dangling link inside the root");
        f.write_all(b"made").unwrap();
        assert_eq!(std::fs::read(root.join("sub/new.tex")).unwrap(), b"made");
        for p in [
            "out/b.tex",
            "out/new.tex",
            "outabs.tex",
            "sub/esc.tex",
            "parent/away/b.tex",
            "loop1",
            "me",
            "d0",
        ] {
            assert!(
                open_confined(&pinned, Path::new(p), sys::O_RDWR | sys::O_CREAT).is_err(),
                "{p}: opened"
            );
        }
        assert_eq!(std::fs::read(away.join("b.tex")).unwrap(), b"outside");
        assert_eq!(std::fs::read_dir(&away).unwrap().count(), 1, "made outside");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Strict mode (lane ERROR-RECOVERY): `halt_on_error` is pdflatex's
    /// `-halt-on-error`, a different job; without it the command line is
    /// nonstopmode's, unchanged.
    #[test]
    fn halt_on_error_is_pdflatexs_flag() {
        let plain = Job::parse(&req(None), 1).unwrap();
        assert!(!plain.halt);
        assert!(!plain.argv().iter().any(|a| a == "-halt-on-error"));
        let off = Job::parse(&req(Some(Json::Bool(false))), 1).unwrap();
        assert_eq!(off, plain);
        let halt = Job::parse(&req(Some(Json::Bool(true))), 1).unwrap();
        assert!(halt.halt);
        assert_ne!(
            halt, plain,
            "another job: the resident document is replaced"
        );
        assert_eq!(
            &halt.argv()[..4],
            &[
                "-fmt=pdflatex",
                "-interaction=nonstopmode",
                "-file-line-error",
                "-halt-on-error"
            ]
        );
        assert!(Job::parse(&req(Some(js("yes"))), 1).is_err());
    }

    /// `req(None)` with `includeonly` set to `v`, and `main` replaced.
    fn focused(v: Json, main: Option<&str>) -> Json {
        let Json::Obj(mut kv) = req(None) else {
            unreachable!()
        };
        if let Some(m) = main {
            let dir =
                std::env::temp_dir().join(format!("flashtex-job-test-{}", std::process::id()));
            std::fs::write(dir.join(m), "x").unwrap();
            kv.retain(|(k, _)| k != "main");
            kv.push(("main".to_string(), js(m)));
        }
        kv.push(("includeonly".to_string(), v));
        Json::Obj(kv)
    }

    fn names(n: &[&str]) -> Json {
        Json::Arr(n.iter().map(|s| js(*s)).collect())
    }

    /// Chapter focus (lane FOCUS-CHAPTER): the first line is LaTeX's own
    /// `\includeonly{…}`, run at `\begin{document}`
    /// (`\AtBeginDocument{\includeonly{…}}\input main.tex`); LaTeX's `\input`
    /// without a brace is the primitive, so the main file is read as a bare
    /// first line reads it. Another job; without the field, unchanged.
    #[test]
    fn includeonly_is_latexs_own_first_line() {
        let plain = Job::parse(&req(None), 1).unwrap();
        assert_eq!(plain.includeonly, None);
        assert_eq!(plain.argv().last().unwrap(), "main.tex");
        let null = Job::parse(&focused(Json::Null, None), 1).unwrap();
        assert_eq!(null, plain);
        let one = Job::parse(&focused(names(&["chapters/03"]), None), 1).unwrap();
        assert_ne!(one, plain, "another job: the resident document is replaced");
        assert_eq!(
            one.argv().last().unwrap(),
            "\\AtBeginDocument{\\includeonly{chapters/03}}\\input main.tex"
        );
        // everything before the first line is the plain job's
        let (a, b) = (plain.argv(), one.argv());
        assert_eq!(a[..a.len() - 1], b[..b.len() - 1]);
        let two = Job::parse(&focused(names(&["ch1", "ch 2.tex"]), None), 1).unwrap();
        assert_eq!(
            two.argv().last().unwrap(),
            "\\AtBeginDocument{\\includeonly{ch1,ch 2.tex}}\\input main.tex"
        );
        let spaced = Job::parse(&focused(names(&["ch1"]), Some("my book.tex")), 1).unwrap();
        assert_eq!(
            spaced.argv().last().unwrap(),
            "\\AtBeginDocument{\\includeonly{ch1}}\\input \"my book.tex\""
        );
    }

    /// Only names that mean themselves on a first line, inside the root.
    #[test]
    fn includeonly_refuses_markup_and_escapes() {
        for bad in [
            names(&[]),
            names(&["a,b"]),
            names(&["a}\\input{x"]),
            names(&["a%"]),
            names(&["#1"]),
            names(&["\"q\""]),
            names(&["../outside"]),
            names(&["/abs"]),
            names(&["C:ch1"]),
            names(&["c:/abs"]),
            names(&[" lead"]),
            names(&[""]),
            names(&["line\nbreak"]),
            Json::Arr(vec![Json::Int(3)]),
            js("ch1"),
        ] {
            assert!(
                Job::parse(&focused(bad.clone(), None), 1).is_err(),
                "{bad:?} accepted"
            );
        }
        // A main file named with a quote: refused by the list itself (no file
        // needed), and through `Job::parse` where such a file can exist
        // (Windows refuses `"` in a file name: os error 123).
        assert!(includeonly_list(&[js("ch1")], "q\"uote.tex").is_err());
        assert!(includeonly_list(&[js("ch1")], "quote.tex").is_ok());
        if cfg!(not(windows)) {
            assert!(Job::parse(&focused(names(&["ch1"]), Some("q\"uote.tex")), 1).is_err());
        }
    }

    /// The host says it honours the field (an older one ignores it and
    /// compiles the whole document, so a client asks only when offered).
    #[test]
    fn includeonly_is_a_capability() {
        assert!(CAPABILITIES.contains(&"includeonly"));
    }
}
