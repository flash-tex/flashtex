//! A settled export (`"export": true` with `"settle": true`): the document
//! built from nothing to its PDF, for a client that wants the PDF alone
//! (`flashtex build`).
//!
//! Without `settle` such a client asks twice: a resident compile, whose
//! passes and tools settle the `.aux` files, then an export, one more run.
//! The resident engine keeps restart points and draws every page, which a
//! single build never uses, and its passes cost about twice a plain run's
//! on a long document. Here every pass is the plain run: pdflatex's command
//! line, writing the PDF, in the output directory itself. The last pass's
//! PDF is the export's, since a run is a function of what it reads and that
//! pass read the settled files.
//!
//! The rules are the resident compile's (DESIGN.md §5.5, `incr`'s
//! `more_passes`; `super::external` for the tools): another pass while
//! something the run read has changed since, [`MAX_PASSES`] at most and none
//! once the files repeat a state already read; the tools when a compile's
//! passes are over, or as soon as one of them has work; then the passes
//! again, until no tool changes anything. Where the passes end unsettled,
//! one more run follows, as the export did. Each pass says what it read and
//! what the tools need in a file (`super::passreport`).

use super::export_stage;
use super::external::{self, Policy};
use super::passreport::{self, object, Dirty, Report, State};
use super::server::{self, Config, Conn, Job, Running};
use crate::incr::MAX_PASSES;
use flashtex_display_list::diag::Diag;
use flashtex_display_list::json::{obj, s as js, Json};
use flashtex_display_list::kind;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// COMPILE's `settle` is honoured with `export`.
pub(crate) const CAPABILITY: &str = "settled-export";

/// Whether `req` asks for a settled export.
pub(crate) fn asked(req: &Json) -> bool {
    let yes = |k: &str| req.get(k).and_then(Json::as_bool) == Some(true);
    yes("export") && yes("settle")
}

/// This user's own directory for the passes' reports, removed at the end.
struct ReportDir(PathBuf);

impl ReportDir {
    /// Beside the job's output directory, where an export's copy goes too: a
    /// client that makes a directory for both and removes it (`flashtex
    /// build`) removes this one as well, however the host ended.
    fn new(job: &Job) -> std::io::Result<ReportDir> {
        let beside = export_stage::staging_dir(&job.root, &job.out_dir);
        let beside = beside.map(|d| d.with_extension("passes"));
        let own = beside.and_then(|d| ReportDir::at(&d).ok());
        own.map_or_else(
            || ReportDir::at(&std::env::temp_dir().join("flashtex-passes")),
            Ok,
        )
    }

    /// `<path>-<process>-<n>`, new.
    fn at(path: &Path) -> std::io::Result<ReportDir> {
        static N: AtomicU64 = AtomicU64::new(0);
        loop {
            let n = N.fetch_add(1, Ordering::Relaxed);
            let mut d = path.as_os_str().to_owned();
            d.push(format!("-{}-{n}", std::process::id()));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            match b.create(&d) {
                Ok(()) => return Ok(ReportDir(d.into())),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for ReportDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Build {
    job: Job,
    argv: Vec<String>,
    engine: PathBuf,
    conn: Arc<Conn>,
    id: i64,
    /// The pass that runs, for [`Running::cancel`].
    child: Arc<Mutex<Option<Child>>>,
    cancelled: Arc<Mutex<bool>>,
    policy: Policy,
    tools: Arc<external::Config>,
    memory: Arc<Mutex<external::Memory>>,
    dir: ReportDir,
}

/// How a pass ended.
struct Ran {
    /// `None`: killed.
    code: Option<i32>,
    /// `None`: it ended without one (killed, or it crashed).
    report: Option<Report>,
    stderr: String,
}

/// What a connection's settled exports remember of each job's tool runs, so
/// that the next build of the same document (`flashtex watch`) runs a tool
/// only when its sources changed.
pub(crate) type Memories = HashMap<Job, Arc<Mutex<external::Memory>>>;

/// Start a settled export: `STARTED` now, the rest from a thread.
pub(crate) fn start(
    cfg: &Config,
    conn: &Arc<Conn>,
    req: &Json,
    memories: &mut Memories,
) -> Result<Running, String> {
    let id = req.int_field("id").ok_or("COMPILE needs an integer id")?;
    let job = Job::parse(req, conn.id)?;
    let policy = req
        .str_field("external_tools")
        .and_then(Policy::parse)
        .unwrap_or(cfg.tools.default);
    let mut argv = job.argv();
    if req.get("recorder").and_then(Json::as_bool) == Some(true) {
        argv.insert(1, "-recorder".into());
    }
    let dir =
        ReportDir::new(&job).map_err(|e| format!("cannot make a temporary directory: {e}"))?;
    server::send_json(
        &conn.out,
        kind::STARTED,
        &obj([
            ("id", Json::Int(id)),
            (
                "argv",
                Json::Arr(argv.iter().map(|a| js(a.as_str())).collect()),
            ),
            ("output_dir", js(job.out_dir.display().to_string())),
            ("mode", js("settled-export")),
        ]),
    );
    let memory = memories.entry(job.clone()).or_default().clone();
    let (child, cancelled) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(false)));
    let b = Build {
        job,
        argv,
        engine: cfg.engine.clone(),
        conn: conn.clone(),
        id,
        child: child.clone(),
        cancelled: cancelled.clone(),
        policy,
        tools: cfg.tools.clone(),
        memory,
        dir,
    };
    let thread = std::thread::Builder::new()
        .name("settled-export".into())
        .spawn(move || b.run())
        .map_err(|e| format!("cannot start a thread: {e}"))?;
    Ok(Running {
        id,
        child,
        cancelled,
        thread,
    })
}

impl Build {
    fn run(self) {
        let t0 = Instant::now();
        let mut passes = 0;
        let r = self.settle(&mut passes);
        // (before `DONE`: a client may stop the host as soon as it has it)
        let _ = std::fs::remove_dir_all(&self.dir.0);
        self.done(r, passes, t0);
    }

    /// The passes and the tools; the last pass.
    fn settle(&self, passes: &mut usize) -> Result<Ran, String> {
        let mut rounds = 0;
        'compile: loop {
            // The files each pass of this compile read, for a state that
            // repeats (`more_passes`' `seen`).
            let mut seen: Vec<State> = vec![];
            let mut n = 0;
            loop {
                let ran = self.pass(passes)?;
                n += 1;
                let Some(rep) = ran.report.as_ref() else {
                    return Ok(ran);
                };
                // (as latexmk stops at a run with errors, #2815)
                if rep.fatal || self.cancelled() {
                    return Ok(ran);
                }
                let tools = self.tools_for(rep);
                let deferred = rep.dirty != Dirty::Nothing
                    && self.policy == Policy::Auto
                    && rounds < external::MAX_ROUNDS
                    && tools.due();
                let mut unsettled = false;
                if rep.dirty != Dirty::Nothing && !deferred {
                    seen.push(rep.read.clone());
                    let repeats = rep.dirty == Dirty::Content && seen.contains(&rep.now);
                    if n < MAX_PASSES && !repeats {
                        continue;
                    }
                    unsettled = true;
                }
                let changed = tools.run().outcomes.iter().any(|o| o.changed);
                if self.cancelled() {
                    return Ok(ran);
                }
                if changed || deferred {
                    if rounds < external::MAX_ROUNDS {
                        rounds += 1;
                        continue 'compile;
                    }
                    unsettled = true;
                }
                return if unsettled {
                    self.pass(passes)
                } else {
                    Ok(ran)
                };
            }
        }
    }

    fn tools_for(&self, rep: &Report) -> external::Job {
        external::Job {
            snap: rep.tools.clone(),
            policy: self.policy,
            cfg: self.tools.clone(),
            memory: self.memory.clone(),
            conn: self.conn.clone(),
            id: self.id,
        }
    }

    fn cancelled(&self) -> bool {
        *self
            .cancelled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `PROGRESS` (spec §6.8) for pass `n`.
    fn progress(&self, n: usize, page: i64, file: Option<&str>) {
        if !self.conn.progress {
            return;
        }
        let mut kv = vec![
            ("id", Json::Int(self.id)),
            ("pass", Json::Int(n as i64)),
            ("page", Json::Int(page)),
        ];
        if let Some(f) = file {
            kv.push(("file", js(f)));
        }
        server::send_json(&self.conn.out, kind::PROGRESS, &object(kv));
    }

    /// One run of the engine, to its end.
    fn pass(&self, passes: &mut usize) -> Result<Ran, String> {
        *passes += 1;
        let n = *passes;
        self.progress(n, 0, None);
        let report = self.dir.0.join("report");
        let mut cmd = crate::os::engine_command(&self.engine);
        cmd.args(&self.argv)
            .current_dir(&self.job.root)
            // (as the resident engine: `system::make_output_subdir`, #1654)
            .env(crate::system::OUTPUT_SUBDIRS_ENV, "1")
            .env(passreport::ENV, &report)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (stdout, stderr) = {
            // (one lock with the test: a cancel either finds this child or
            // is seen here)
            let mut slot = self.child.lock().unwrap_or_else(PoisonError::into_inner);
            if self.cancelled() {
                return Ok(Ran {
                    code: None,
                    report: None,
                    stderr: String::new(),
                });
            }
            let mut c = cmd
                .spawn()
                .map_err(|e| format!("cannot start the engine: {e}"))?;
            let pipes = (c.stdout.take(), c.stderr.take());
            *slot = Some(c);
            pipes
        };
        let ran = std::thread::scope(|s| {
            let err = s.spawn(move || {
                let mut b = vec![];
                if let Some(mut e) = stderr {
                    let _ = e.read_to_end(&mut b);
                }
                String::from_utf8_lossy(&b).into_owned()
            });
            if let Some(o) = stdout {
                for l in BufReader::new(o).split(b'\n').map_while(Result::ok) {
                    let l = String::from_utf8_lossy(&l);
                    let j = l.strip_prefix(passreport::HEARTBEAT);
                    if let Some(j) = j.and_then(|j| Json::parse(j).ok()) {
                        self.progress(n, j.int_field("page").unwrap_or(0), j.str_field("file"));
                    }
                }
            }
            let code = self.wait();
            Ran {
                code,
                report: Report::read_from(&report),
                stderr: err.join().unwrap_or_default(),
            }
        });
        // (one pass's is not the next one's, should that one crash)
        let _ = std::fs::remove_file(&report);
        Ok(ran)
    }

    /// The running pass's exit code (its stdout has ended).
    fn wait(&self) -> Option<i32> {
        loop {
            {
                let mut slot = self.child.lock().unwrap_or_else(PoisonError::into_inner);
                match slot.as_mut().map(Child::try_wait) {
                    Some(Ok(None)) => {}
                    Some(Ok(Some(st))) => {
                        *slot = None;
                        return st.code();
                    }
                    _ => return None,
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The diagnostics of the last pass, and `DONE`.
    fn done(&self, r: Result<Ran, String>, passes: usize, t0: Instant) {
        let (code, rep, mut stderr) = match r {
            Ok(r) => (r.code, r.report, r.stderr),
            Err(e) => (None, None, e),
        };
        let out = &self.conn.out;
        let status = match code {
            _ if self.cancelled() => "cancelled",
            // (no report: the engine crashed, whatever its code)
            Some(0) if rep.is_some() => "ok",
            Some(_) if rep.is_some() => "error",
            _ => "failed",
        };
        let mut ndiag = 0;
        let mut pages = 0;
        if let Some(rep) = rep.filter(|_| status != "cancelled") {
            pages = rep.pages;
            if self.conn.diag {
                for b in &rep.diags {
                    if let Ok(mut d) = Diag::decode(b) {
                        d.id = self.id;
                        server::send(out, kind::DIAG, &d.encode());
                        ndiag += 1;
                    }
                }
            } else {
                ndiag = server::diagnostics(&rep.terminal[..], out, self.id, &self.job.root);
            }
        }
        let made = |ext: &str| {
            let p = self.job.out_dir.join(format!("{}.{ext}", self.job.jobname));
            if p.is_file() {
                js(p.display().to_string())
            } else {
                Json::Null
            }
        };
        let mut kv = vec![
            ("id", Json::Int(self.id)),
            ("status", js(status)),
            (
                "exit_code",
                code.map_or(Json::Null, |c| Json::Int(i64::from(c))),
            ),
            ("pages", Json::Int(pages)),
            ("passes", Json::Int(passes as i64)),
            ("diagnostics", Json::Int(ndiag as i64)),
            (
                "elapsed_ms",
                Json::Num((t0.elapsed().as_secs_f64() * 1e6).round() / 1e3),
            ),
            ("pdf", made("pdf")),
            ("log", made("log")),
        ];
        stderr.truncate(
            stderr
                .char_indices()
                .nth(4000)
                .map_or(stderr.len(), |x| x.0),
        );
        if !stderr.trim().is_empty() {
            kv.push(("stderr", js(stderr)));
        }
        server::send_json(out, kind::DONE, &object(kv));
    }
}
