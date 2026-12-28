//! One `COMPILE` of the Unicode host: the job, its runs of the engine (on
//! the host's engine thread, `inproc`; or a child process of this program
//! invoked as `xelatex`, as the pdfTeX host's export runs), the `.aux`
//! passes, the external tools, and the diagnostics read from the log.
//!
//! A run in this process starts from the newest kept state that still
//! stands: a page's, the document's start or where the format is loaded
//! (`crate::resident`). A child's run is a full, cold run (started ahead as
//! a spare, `spare.rs`, when one stands for it). Either way the engine's
//! display list streams through a socket to the client as pages are
//! shipped. A run whose `.aux` (or table of contents, list of figures, ...)
//! changed is followed by another, as latexmk does, each pass's pages
//! replacing the previous pass's (spec §6.4).

use super::proc::Children;
use super::spare::{self, Inputs, Key, Spares, Started};
use flashtex_display_list::diag::Diag;
use flashtex_display_list::json::{obj, s as js, Json};
use flashtex_display_list::page::{
    flags, item_ops, op, without_image_state, without_patterns, without_shading_patterns,
    without_shadings, without_soft_masks, Item, Page, StreamKind,
};
use flashtex_display_list::resource::Font;
use flashtex_display_list::{frame, kind};
use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where replies go.
pub type Out = Arc<Mutex<Box<dyn Write + Send>>>;

pub fn send(out: &Out, k: u8, body: &[u8]) -> bool {
    let mut w = out.lock().unwrap();
    frame::write_frame(&mut *w, k, body).is_ok() && w.flush().is_ok()
}

pub fn send_json(out: &Out, k: u8, j: &Json) -> bool {
    send(out, k, j.to_string().as_bytes())
}

/// The most passes one compile makes (latexmk's `$max_repeat` is 5).
pub const MAX_PASSES: usize = 5;
/// The most tool rounds (spec §6.4).
pub const MAX_ROUNDS: usize = 5;

/// A compile request (spec §6.3).
#[derive(Clone, Debug)]
pub struct Job {
    pub id: i64,
    pub root: PathBuf,
    pub main: String,
    pub format: String,
    pub shell_escape: String,
    pub halt_on_error: bool,
    pub output_dir: PathBuf,
    pub jobname: String,
    pub have_fonts: HashSet<[u8; 32]>,
    pub font_formats: HashSet<String>,
    pub export: bool,
    /// An export's `-recorder`: JOBNAME.fls beside the log.
    pub recorder: bool,
    /// An export that is the whole build (`settle`, spec §6.3): in the
    /// output directory itself, with the tools, and one `DONE`.
    pub settle: bool,
    pub external_tools: Option<String>,
    pub buffers: Vec<(String, String)>,
    pub edits: Vec<(String, u64, u64, String)>,
    /// 3.1 `incremental`: the client keeps this connection's pages and
    /// resource ids across compiles of the document ([`Held`]).
    pub incremental: bool,
    /// 3.1 `viewport`: the page (0-based) the client shows.
    pub viewport: Option<u32>,
    /// TeX code run before the main file on the first line (`[fonts]`,
    /// `fonts.rs`); empty: the main file's name alone.
    pub preamble: String,
    /// The document's persisted S₀ (`--s0-cache`, `crate::s0file`).
    pub s0_file: Option<PathBuf>,
}

fn parse_key(h: &str) -> Option<[u8; 32]> {
    if h.len() != 64 {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(k)
}

/// A path relative to the root, `/`-separated, without `..` (spec §1).
fn safe_rel(p: &str) -> Option<&str> {
    let ok = !p.is_empty() && !p.starts_with('/') && !p.split('/').any(|c| c == "..");
    ok.then_some(p)
}

impl Job {
    /// The job of a `COMPILE`; `scratch` is the connection's default
    /// output directory.
    pub fn parse(j: &Json, scratch: &Path) -> Result<Job, String> {
        let id = j.int_field("id").ok_or("COMPILE without an id")?;
        let root = PathBuf::from(j.str_field("root").ok_or("COMPILE without a root")?);
        if !root.is_absolute() {
            return Err("root must be absolute".into());
        }
        let main = j.str_field("main").ok_or("COMPILE without a main file")?;
        safe_rel(main).ok_or("main must be relative to the root, without `..`")?;
        // The Unicode engine's counterpart of the pdfTeX formats a client
        // may name by default.
        let format = match j.str_field("format").unwrap_or("xelatex") {
            "pdflatex" | "latex" => "xelatex",
            "pdftex" | "etex" | "tex" => "xetex",
            f => f,
        }
        .to_string();
        let jobname = match j.str_field("jobname") {
            Some(n) => n.to_string(),
            None => Path::new(main)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "texput".into()),
        };
        let strs = |k: &str| -> Vec<String> {
            j.get(k)
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut buffers = vec![];
        for b in j.get("buffers").and_then(Json::as_array).unwrap_or(&[]) {
            let (Some(p), Some(t)) = (b.str_field("path"), b.str_field("text")) else {
                continue;
            };
            safe_rel(p).ok_or_else(|| format!("bad buffer path {p}"))?;
            buffers.push((p.to_string(), t.to_string()));
        }
        let mut edits = vec![];
        for e in j.get("edits").and_then(Json::as_array).unwrap_or(&[]) {
            let p = e.str_field("path").ok_or("an edit without a path")?;
            safe_rel(p).ok_or_else(|| format!("bad edit path {p}"))?;
            edits.push((
                p.to_string(),
                e.int_field("offset").unwrap_or(0).max(0) as u64,
                e.int_field("delete").unwrap_or(0).max(0) as u64,
                e.str_field("insert").unwrap_or("").to_string(),
            ));
        }
        Ok(Job {
            id,
            root,
            main: main.to_string(),
            format,
            shell_escape: j.str_field("shell_escape").unwrap_or("default").to_string(),
            halt_on_error: j
                .get("halt_on_error")
                .and_then(Json::as_bool)
                .unwrap_or(false),
            output_dir: j
                .str_field("output_dir")
                .map(PathBuf::from)
                .unwrap_or_else(|| scratch.to_path_buf()),
            jobname,
            have_fonts: strs("have_fonts")
                .iter()
                .filter_map(|h| parse_key(h))
                .collect(),
            font_formats: strs("font_formats").into_iter().collect(),
            export: j.get("export").and_then(Json::as_bool).unwrap_or(false),
            recorder: j.get("recorder").and_then(Json::as_bool).unwrap_or(false),
            settle: ["export", "settle"]
                .iter()
                .all(|k| j.get(k).and_then(Json::as_bool) == Some(true)),
            external_tools: j.str_field("external_tools").map(String::from),
            buffers,
            edits,
            incremental: j
                .get("incremental")
                .and_then(Json::as_bool)
                .unwrap_or(false),
            viewport: j
                .int_field("viewport")
                .filter(|&v| (0..=u32::MAX as i64).contains(&v))
                .map(|v| v as u32),
            preamble: String::new(),
            s0_file: None,
        })
    }

    /// The name of this job's persisted S₀ in the S₀ cache: what its runs'
    /// state at the document's start stands for (the command line, the
    /// directories), hashed.
    pub fn s0_name(&self) -> String {
        let key = format!(
            "{:?}\0{}\0{}\0{}",
            self.argv(),
            self.root.display(),
            self.output_dir.display(),
            self.format
        );
        let h = flashtex_engine::persist::hash128(key.as_bytes());
        format!("{:016x}{:016x}.xs0", h[0], h[1])
    }

    /// Write the editor's buffers and apply the edits (spec §6.3), as
    /// saving would, before compiling.
    pub fn apply_files(&self) -> Result<(), String> {
        for (p, t) in &self.buffers {
            let f = self.root.join(p);
            if std::fs::read(&f).ok().as_deref() != Some(t.as_bytes()) {
                std::fs::write(&f, t).map_err(|e| format!("{}: {e}", f.display()))?;
            }
        }
        for (p, off, del, ins) in &self.edits {
            let f = self.root.join(p);
            let mut d = std::fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?;
            let (a, b) = (*off as usize, (*off + *del) as usize);
            if a > d.len() || b > d.len() {
                return Err(format!("{p}: edit outside the file"));
            }
            d.splice(a..b, ins.bytes());
            std::fs::write(&f, d).map_err(|e| format!("{}: {e}", f.display()))?;
        }
        Ok(())
    }

    /// The engine's command line, as xelatex would be run.
    pub fn argv(&self) -> Vec<String> {
        let mut a = vec![
            "xelatex".to_string(),
            format!("-fmt={}", self.format),
            "-interaction=nonstopmode".into(),
            "-file-line-error".into(),
        ];
        if self.export && self.recorder {
            a.push("-recorder".into());
        }
        if self.halt_on_error {
            a.push("-halt-on-error".into());
        }
        if self.output_dir != self.root {
            a.push(format!("-output-directory={}", self.output_dir.display()));
        }
        a.push(format!("-jobname={}", self.jobname));
        match self.shell_escape.as_str() {
            "on" => a.push("-shell-escape".into()),
            "off" => a.push("-no-shell-escape".into()),
            "restricted" => a.push("-shell-restricted".into()),
            _ => {}
        }
        if self.preamble.is_empty() {
            a.push(self.main.clone());
        } else {
            a.push(format!("{}\\input{{{}}}", self.preamble, self.main));
        }
        a
    }
}

/// What the client said it draws (`HELLO.accept`).
#[derive(Clone, Debug, Default)]
pub struct Accept {
    pub color_spaces: bool,
    /// `shading` (spec §4.8): SHADING items; without it each is UNSUPPORTED.
    pub shading: bool,
    /// `soft-mask` (spec §4.10): SOFT_MASK items, likewise.
    pub soft_mask: bool,
    /// `pattern` (spec §4.11): FILL_PATTERN items, likewise.
    pub pattern: bool,
    /// `shading-pattern` (spec §4.11): FILL_PATTERN of a mesh shading.
    pub shading_pattern: bool,
    /// `alpha` (spec §11.3): FILL_ALPHA and STROKE_ALPHA alone, for a
    /// reader that takes no other part of `color-spaces` (the app).
    pub alpha: bool,
    pub line_state: bool,
    /// `diag-v1` (spec §6.7): `DIAG`s in place of `DIAGNOSTIC`s.
    pub diag: bool,
    /// `form-state` (spec §4.3): FORMs flagged INHERITS start from where
    /// they are drawn; without it a stream flagged FORM_STATE is INCOMPLETE.
    pub form_state: bool,
    /// `image-state` (spec §5.2): included PDF pages start from the state
    /// they are drawn in.
    pub image_state: bool,
    /// `progress-v1` (spec §6.8), which this host sends for a settled
    /// export.
    pub progress: bool,
}

/// What an incremental client (spec §6.3, 3.1 `incremental`) holds from
/// this connection's compiles of its document: each page's and form's frame
/// as it was last sent (a digest of its bytes), and the fonts whose
/// programs it was sent. With `keep` (`STARTED`), a page or form whose
/// frame is the one the client holds is not sent again, and a font program
/// it was sent goes without its program (spec §5.1, as `have_fonts`); the
/// fonts, images and source spans themselves are sent as the engine sends
/// them, so every id a page uses is bound as it was when the page was sent
/// (spec §5: a later `FONT` rebinds an id, never a page the client holds).
/// The engine's frames are the same bytes for the same page (they are made
/// once a page and sent again from its cache, `out::frame`), so a page
/// before the restart point or after convergence is not sent again. A run in
/// this process compares them itself, before it writes them
/// (`out::FrameDigests`, shared); a child's run, here, as they arrive.
#[derive(Debug, Default)]
pub struct Held {
    /// The document the client's pages are of: `None` before the first
    /// incremental compile (and after a non-incremental one).
    doc: Option<String>,
    /// The page and form frames the client holds (digests).
    frames: crate::out::HeldFrames,
    /// Font keys whose program the client was sent on this connection.
    programs: HashSet<[u8; 32]>,
    /// This compile's: whether the client keeps what it holds.
    keep: bool,
    /// This compile's: `PAGES` sent after its first page sent
    /// (`first_sent`) and at the viewport (`at_viewport`).
    first_sent: bool,
    at_viewport: bool,
}

impl Held {
    /// A compile starts: whether the client keeps its pages and resource
    /// ids (`STARTED.keep`). A client that is not incremental, another
    /// document or an export drops them.
    pub fn begin(&mut self, job: &Job) -> bool {
        let doc = Self::doc_of(job);
        let keep = self.keeps(job);
        if !keep {
            *self = Held::default();
            if job.incremental && !job.export {
                self.doc = Some(doc);
            }
        }
        self.keep = keep;
        self.first_sent = false;
        self.at_viewport = false;
        keep
    }

    fn doc_of(job: &Job) -> String {
        format!(
            "{}\0{}\0{}\0{}\0{}",
            job.root.display(),
            job.main,
            job.output_dir.display(),
            job.jobname,
            job.format
        )
    }

    /// Whether the client keeps what it holds for `job` (without starting
    /// it: a compile that ends before it runs leaves the client's pages).
    pub fn keeps(&self, job: &Job) -> bool {
        job.incremental && !job.export && self.doc.as_deref() == Some(Self::doc_of(job).as_str())
    }

    fn tracking(&self) -> bool {
        self.doc.is_some()
    }

    /// `PAGES` (spec §6.4): pages `..=upto` are current; the client's
    /// later pages, if any, are stale until this compile sends or keeps
    /// them. `complete`: the compile's `count` pages are all current.
    fn pages_frame(&mut self, id: i64, upto: usize, complete: Option<usize>, out: &Out) {
        let range = |a: usize, b: usize| Json::Arr(vec![Json::Int(a as i64), Json::Int(b as i64)]);
        let mut f = self.frames.lock().unwrap();
        let (count, current, stale) = match complete {
            Some(n) => {
                f.pages.truncate(n);
                let cur = if n > 0 { vec![range(0, n - 1)] } else { vec![] };
                (n, cur, vec![])
            }
            None => {
                let n = f.pages.len().max(upto + 1);
                let stale = if n > upto + 1 {
                    vec![range(upto + 1, n - 1)]
                } else {
                    vec![]
                };
                (n, vec![range(0, upto)], stale)
            }
        };
        drop(f);
        send_json(
            out,
            kind::PAGES,
            &obj([
                ("id", Json::Int(id)),
                ("count", Json::Int(count as i64)),
                ("complete", Json::Bool(complete.is_some())),
                ("current", Json::Arr(current)),
                ("stale", Json::Arr(stale)),
            ]),
        );
    }

    /// The compile ended with `n` pages (not cancelled): all current.
    pub fn finish(&mut self, id: i64, n: usize, out: &Out) {
        if self.tracking() {
            self.pages_frame(id, 0, Some(n), out);
        }
    }
}

/// One run of the engine: what it sent and how it ended.
#[derive(Debug, Default)]
pub struct RunResult {
    pub exit_code: Option<i32>,
    pub pages: u32,
    pub first_page_ms: Option<f64>,
    pub cancelled: bool,
    /// What the engine wrote to its standard error (the output's reports).
    pub stderr: String,
    /// An in-process run that broke off (`inproc`): why.
    pub failure: Option<String>,
    /// The engine thread died (`inproc::FATAL_EXIT`): the host exits after
    /// the compile's `DONE`.
    pub fatal: bool,
    /// An in-process run: another pass is due
    /// (`resident::Report::older_inputs`).
    pub older_inputs: bool,
    /// Another pass is due, whatever this one wrote and however it ended
    /// (`resident::Report::old_sizes`).
    pub old_sizes: bool,
    /// An in-process run: where it started.
    pub start: Option<crate::resident::Start>,
    /// An in-process run: the diagnostics side channel's notes, the
    /// terminal they are in and the places of the spans they name
    /// (`crate::diag`).
    pub notes: Option<Notes>,
    /// A settled export's run: its report.
    pub report: Option<crate::passreport::Report>,
}

/// What an in-process run's `DIAG`s are made from (`crate::diag`).
#[derive(Debug, Default)]
pub struct Notes {
    pub notes: Vec<std::sync::Arc<flashtex_engine::diag::Note>>,
    pub terminal: Vec<u8>,
    pub places: flashtex_engine::host::diag::SpanPlaces,
}

/// A running engine the connection can stop (`CANCEL`, a newer `COMPILE`).
#[derive(Default)]
pub struct Running {
    /// The compile running now: the one a `CANCEL` names.
    pub job: Option<i64>,
    pub cancelled: bool,
    /// The process group of the child running now (an engine run or a
    /// tool), which a cancel kills (`proc.rs`).
    pub group: Option<u32>,
    /// The in-process run going now (`inproc`): a cancel sets its flag.
    pub stop: Option<std::sync::Arc<std::sync::atomic::AtomicU8>>,
    /// The sequence number of the newest `COMPILE` received: an older one
    /// not started yet is superseded.
    pub newest: u64,
    /// Compiles cancelled before they started (a `CANCEL` that came while
    /// they waited behind another): each ends as cancelled when its turn
    /// comes.
    pub cancelled_early: HashSet<i64>,
    /// The compiles received and not started yet: a `CANCEL` naming one of
    /// them is kept (`cancelled_early`); one naming a finished or unknown
    /// compile is dropped, so neither set outgrows the queue.
    pub queued: HashSet<i64>,
}

/// The files whose change asks for another pass (latexmk's rerun rule,
/// for the auxiliary files LaTeX writes and reads back).
const PASS_FILES: &[&str] = &[
    "aux", "toc", "lof", "lot", "out", "nav", "snm", "vrb", "loa", "thm",
];

/// The output directory's files of those kinds, by path: the job's own
/// and the others it writes and reads back -- an `\include`d part's
/// `.aux` (`ch1.aux`, `chapters/ch1.aux`), which `JOB.aux` only names: a
/// `\label` added in a part changes that file alone, and its `\ref`s
/// resolve only in another pass. (Four directories deep at most, none
/// hidden: the output directory may be the project's.)
fn pass_state(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut v = vec![];
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if depth < 4 && !e.file_name().to_string_lossy().starts_with('.') {
                        stack.push((p, depth + 1));
                    }
                }
                Ok(t) if t.is_file() => {
                    let kind = p.extension().and_then(|x| x.to_str());
                    if kind.is_some_and(|x| PASS_FILES.contains(&x)) {
                        if let Ok(b) = std::fs::read(&p) {
                            v.push((p, b));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    v.sort();
    v
}

/// A run of `job`'s command, not started: its command (as xelatex would be
/// run), and the display-list socket it is to connect to, bound (none for
/// an export). Each run's socket is named by `n`, the connection's count of
/// runs (`sock_dir` is the connection's): a spare's is made before its
/// compile's id is known.
fn engine_command(
    exe: &Path,
    format_dir: &Path,
    job: &Job,
    sock_dir: &Path,
    children: &Children,
    n: u64,
) -> Result<(Command, Option<UnixListener>, PathBuf), String> {
    let sock = sock_dir.join(format!("dl-{}-{n}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let listener = (!job.export)
        .then(|| UnixListener::bind(&sock))
        .transpose()
        .map_err(|e| format!("{}: {e}", sock.display()))?;
    let argv = job.argv();
    let mut cmd = Command::new(exe);
    use std::os::unix::process::CommandExt;
    cmd.arg0(&argv[0])
        .args(&argv[1..])
        .current_dir(&job.root)
        .env("TEXFORMATS", format!("{}:", format_dir.display()))
        .env_remove("FLASHTEX_DISPLAY_LIST")
        .env(spare::HINTS_ENV, "1")
        // a preview's PDF has its streams stored (an export's compressed)
        .env(
            "FLASHTEX_UNICODE_PREVIEW",
            if job.export { "0" } else { "1" },
        )
        // the resolver's memo of lookups is for a resident engine: a run
        // of its own makes each lookup about once, and the memo's
        // bookkeeping costs more than it saves (kpathsea answers alike)
        .env("FLASHTEX_LOOKUP_MEMO", "off")
        // `\include{chapters/one}`: its `.aux` in the output directory's
        // `chapters/`, made when needed (`system::make_output_subdir`, #1654)
        .env(flashtex_engine::system::OUTPUT_SUBDIRS_ENV, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if job.settle {
        cmd.env(crate::passreport::ENV, report_file(sock_dir));
    }
    if listener.is_some() {
        cmd.env(
            "FLASHTEX_DISPLAY_LIST",
            format!("socket:{}", sock.display()),
        );
        cmd.env("FLASHTEX_DISPLAY_LIST_FONT_FORMATS", font_formats(job));
    }
    children.prepare(&mut cmd);
    Ok((cmd, listener, sock))
}

/// Where a settled export's run writes its report (`crate::passreport`): one
/// runs at a time in a connection.
fn report_file(sock_dir: &Path) -> PathBuf {
    sock_dir.join("pass-report")
}

/// The client's font formats, which decide which programs travel (spec
/// §5.1).
fn font_formats(job: &Job) -> String {
    let mut f: Vec<&str> = job.font_formats.iter().map(String::as_str).collect();
    f.sort_unstable();
    f.join(",")
}

/// What a heartbeat of a run is given to.
type Beat = Box<dyn Fn(&Json) + Send>;

/// `PROGRESS` (spec §6.8) for the settled export `job`'s run `pass`.
fn progress(job: &Job, pass: usize, page: i64, file: Option<&str>, out: &Out) {
    let mut f = vec![
        ("id".to_string(), Json::Int(job.id)),
        ("pass".to_string(), Json::Int(pass as i64)),
        ("page".to_string(), Json::Int(page)),
    ];
    if let Some(n) = file {
        f.push(("file".into(), js(n)));
    }
    send_json(out, kind::PROGRESS, &Json::Obj(f));
}

/// Start `cmd`, reading its standard error as it comes so that the pipe
/// never fills; `beat` is given each heartbeat in it (`crate::passreport`).
fn spawn(
    mut cmd: Command,
    listener: Option<UnixListener>,
    sock: PathBuf,
    beat: Option<Beat>,
) -> Result<Started, String> {
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{}: {e}", Path::new(cmd.get_program()).display()))?;
    // the output's own reports (`flashtex_xetex::out`)
    let err_pipe = child.stderr.take();
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let Some(p) = err_pipe else { return s };
        use std::io::BufRead;
        for l in BufReader::new(p).split(b'\n').map_while(Result::ok) {
            let l = String::from_utf8_lossy(&l);
            let hb = l.strip_prefix(crate::passreport::HEARTBEAT);
            match (&beat, hb.and_then(|j| Json::parse(j).ok())) {
                (Some(b), Some(j)) => b(&j),
                _ => {
                    s.push_str(&l);
                    s.push('\n');
                }
            }
        }
        s
    });
    Ok(Started {
        child,
        listener,
        sock,
        err,
    })
}

/// The command `engine_command` makes for `job`, as a spare's key: every
/// input to it but the run's socket and descriptors (`spare::Key`).
fn spare_key(
    job: &Job,
    format_dir: &Path,
    env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
) -> Key {
    Key {
        argv: job.argv(),
        root: job.root.clone(),
        format_dir: format_dir.to_path_buf(),
        font_formats: font_formats(job),
        external_tools: job.external_tools.clone(),
        env,
    }
}

/// What a spare for `job`'s runs is started as, and what it reads before
/// its wait (`spare.rs`); `None` when no spare can stand for its runs.
fn spare_for(job: &Job, format_dir: &Path) -> Option<(Key, Inputs)> {
    if job.export || job.main.contains('"') {
        return None;
    }
    let key = spare_key(job, format_dir, spare::host_env());
    // the engine resolves the main file only when it is the first argument
    let main = job.preamble.is_empty().then_some(job.main.as_str());
    let fmt = format_dir.join(format!("{}.fmt", job.format));
    Some((key, Inputs::read(&fmt, &job.root, main)?))
}

/// Run the engine once for `job`, streaming its pages to `out` (unless an
/// export). `t0` is when the compile arrived. A spare (`spare.rs`) that
/// stands for the run is taken instead of starting one, and a new spare
/// is started for the next run of the same command.
#[allow(clippy::too_many_arguments)]
pub fn run_once(
    exe: &Path,
    format_dir: &Path,
    job: &Job,
    accept: &Accept,
    out: &Out,
    running: &Arc<Mutex<Running>>,
    t0: Instant,
    sock_dir: &Path,
    children: &Children,
    spares: &mut Spares,
    inproc: Option<&super::inproc::Shared>,
    held: &mut Held,
    pass: usize,
) -> Result<RunResult, String> {
    std::fs::create_dir_all(&job.output_dir)
        .map_err(|e| format!("{}: {e}", job.output_dir.display()))?;
    // An export is a run of its own, in a process of its own (spec §6.3),
    // as the pdfTeX host's: run by the resident engine, it replaced the
    // engine's S₀ and page checkpoints with its own (made without the
    // display list's source map, so the next keystroke's run could not go
    // on from them either, and ran from the format).
    if let Some(sh) = inproc.filter(|_| !job.export) {
        return run_in_process(
            sh,
            format_dir,
            job,
            accept,
            out,
            running,
            t0,
            spares.retention(),
            held,
            pass,
        );
    }
    // an export is a run of its own: it neither takes nor ends the spare
    let spare = (spares.enabled() && !job.export)
        .then(|| spare_for(job, format_dir))
        .flatten();
    let taken = match &spare {
        Some((key, inputs)) => spares.take(key, Some(inputs)),
        None if job.export => None,
        None => {
            spares.clear();
            None
        }
    };
    let fresh = match taken {
        Some(_) => None,
        None => Some(engine_command(
            exe,
            format_dir,
            job,
            sock_dir,
            children,
            spares.next_run(),
        )?),
    };
    let beat = (job.settle && accept.progress).then(|| {
        progress(job, pass, 0, None, out);
        let (job, out) = (job.clone(), out.clone());
        Box::new(move |j: &Json| {
            let page = j.int_field("page").unwrap_or(0);
            progress(&job, pass, page, j.str_field("file"), &out);
        }) as Beat
    });
    // Started (or let go) under the lock a cancel takes: a cancel either
    // comes first (and nothing starts) or finds the child's group to kill.
    let run = {
        let mut r = running.lock().unwrap();
        if r.cancelled {
            if let Some((run, _)) = taken {
                run.end();
            }
            return Ok(RunResult {
                cancelled: true,
                ..RunResult::default()
            });
        }
        let mut run = None;
        if let Some((s, g)) = taken {
            if spare::go(g) {
                run = Some(s);
            } else {
                s.end();
            }
        }
        let run = match run {
            Some(s) => s,
            None => {
                let (cmd, l, sock) = match fresh {
                    Some(f) => f,
                    None => {
                        engine_command(exe, format_dir, job, sock_dir, children, spares.next_run())?
                    }
                };
                spawn(cmd, l, sock, beat)?
            }
        };
        r.group = Some(run.child.id());
        run
    };
    // the next run's spare, which gets ready while this one runs
    if let Some((key, inputs)) = spare {
        if let Ok((mut cmd, l, sock)) =
            engine_command(exe, format_dir, job, sock_dir, children, spares.next_run())
        {
            if let Ok((go, read_end)) = spare::arm(&mut cmd, spares.fonts()) {
                let s = spawn(cmd, l, sock, None);
                drop(read_end);
                if let Ok(s) = s {
                    spares.put(key, inputs, (job.root.clone(), job.main.clone()), s, go);
                }
            }
        }
    }
    let Started {
        mut child,
        listener,
        sock,
        err,
    } = run;
    let mut res = RunResult::default();
    if let Some(l) = listener {
        l.set_nonblocking(true).ok();
        // the child connects once its first page is shipped
        let stream = loop {
            match l.accept() {
                Ok((s, _)) => break Some(s),
                Err(_) => {
                    if child.try_wait().ok().flatten().is_some() {
                        break None;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        };
        if let Some(s) = stream {
            s.set_nonblocking(false).ok();
            forward(s, job, accept, out, &mut res, t0, held, false);
        }
    }
    let _ = std::fs::remove_file(&sock);
    let status = child.wait();
    {
        // reaped: its group is no longer one to kill
        let mut r = running.lock().unwrap();
        r.group = None;
        res.cancelled = r.cancelled;
    }
    res.exit_code = status.map_err(|e| e.to_string())?.code();
    res.stderr = err.join().unwrap_or_default();
    if job.settle {
        let f = report_file(sock_dir);
        res.report = crate::passreport::read(&f);
        // (not the next run's, should that one crash)
        let _ = std::fs::remove_file(f);
    }
    if !job.export {
        spares.hints(&res.stderr);
    }
    Ok(res)
}

/// Run the engine once for `job` in this process (`inproc`), streaming its
/// pages to `out` as a child's run would (an export is always a child's,
/// [`run_once`]). `retention`: how much of its checkpoints the engine keeps
/// (the connection's mode).
#[allow(clippy::too_many_arguments)]
fn run_in_process(
    sh: &super::inproc::Shared,
    format_dir: &Path,
    job: &Job,
    accept: &Accept,
    out: &Out,
    running: &Arc<Mutex<Running>>,
    t0: Instant,
    retention: crate::ckpt::Retention,
    held: &mut Held,
    pass: usize,
) -> Result<RunResult, String> {
    let stop = super::inproc::cancel_flag();
    {
        // a cancel either comes first (and nothing starts) or finds the
        // run's flag to set
        let mut r = running.lock().unwrap();
        if r.cancelled {
            return Ok(RunResult {
                cancelled: true,
                ..RunResult::default()
            });
        }
        r.stop = Some(stop.clone());
    }
    let mut res = RunResult::default();
    // (twice where the first run only finds that the engine may go on from
    // nearer the edit: `resident::Report::run_again`)
    let ran = loop {
        let pair = if job.export {
            None
        } else {
            Some(
                std::os::unix::net::UnixStream::pair()
                    .map_err(|e| format!("the display list's socket: {e}"))?,
            )
        };
        let (w, r) = match pair {
            Some((w, r)) => (Some(w), Some(r)),
            None => (None, None),
        };
        let spec = crate::resident::Spec {
            argv: job.argv(),
            root: job.root.clone(),
            format_dir: Some(format_dir.to_path_buf()),
            dl: w.map(|w| Box::new(std::io::BufWriter::new(w)) as Box<dyn Write + Send>),
            // a child's `FLASHTEX_DISPLAY_LIST_FONT_FORMATS` (`font_formats`)
            font_formats: Some(job.font_formats.clone()),
            cancel: stop.clone(),
            first_pass: pass == 1,
            retention,
            preview: !job.export,
            // (an export is a run of its own: no persisted S₀)
            s0_file: (!job.export).then(|| job.s0_file.clone()).flatten(),
            held: (held.tracking() && !job.export).then(|| {
                let mut f = held.frames.lock().unwrap();
                f.seen = 0;
                // (the programs `forward` takes off the fonts it is sent)
                f.programs = held.programs.union(&job.have_fonts).copied().collect();
                drop(f);
                held.frames.clone()
            }),
        };
        let ran = sh.run(spec, || {
            if let Some(r) = r {
                forward(r, job, accept, out, &mut res, t0, held, true);
            }
        });
        if !ran.as_ref().is_ok_and(|(rep, ())| rep.run_again) {
            break ran;
        }
    };
    {
        let mut r = running.lock().unwrap();
        r.stop = None;
        res.cancelled = r.cancelled;
    }
    // (an engine thread that has ended -- it died at an earlier run or a
    // save -- is as fatal as one that dies now)
    let (rep, ()) = ran.unwrap_or_else(|e| {
        (
            crate::resident::Report {
                failure: Some(e),
                fatal: true,
                ..Default::default()
            },
            (),
        )
    });
    if held.tracking() && !job.export {
        // (the pages it held were not sent: the run's count is the engine's)
        res.pages = held.frames.lock().unwrap().seen;
    }
    res.cancelled |= rep.cancelled;
    res.exit_code = rep.exit_code;
    res.stderr = rep.reports.join("\n");
    res.failure = rep.failure;
    res.fatal = rep.fatal;
    res.older_inputs = rep.older_inputs;
    res.old_sizes = rep.old_sizes;
    if res.fatal {
        // (not a cancel: the run is lost, whatever stopped it)
        res.cancelled = false;
    }
    res.start = Some(rep.start);
    if res.failure.is_none() {
        res.notes = Some(Notes {
            notes: rep.notes,
            terminal: rep.terminal,
            places: rep.note_spans,
        });
    }
    if std::env::var_os("FLASHTEX_UNICODE_DEBUG").is_some() {
        eprintln!(
            "flashtex-host-unicode: run from {} (checked in {:.2} ms){}",
            rep.start.name(),
            rep.check_ms,
            rep.s0_note.map(|n| format!(": {n}")).unwrap_or_default()
        );
    }
    Ok(res)
}

/// Forward a run's frames to the client: fonts the client holds or
/// does not take go without their program (spec §5.1); 3.3 items the client
/// did not accept are left out of the page, which is then incomplete
/// (spec §11.7).
#[allow(clippy::too_many_arguments)]
fn forward(
    s: std::os::unix::net::UnixStream,
    job: &Job,
    accept: &Accept,
    out: &Out,
    res: &mut RunResult,
    t0: Instant,
    held: &mut Held,
    in_process: bool,
) {
    let mut r = BufReader::new(s);
    let mut font_keys: HashMap<u16, [u8; 32]> = HashMap::new();
    let mut image_keys: HashMap<u32, [u8; 32]> = HashMap::new();
    let tracking = held.tracking();
    // (a run in this process compared its frames with the client's itself)
    let compare = tracking && !in_process;
    while let Ok(Some((k, body))) = frame::read_frame(&mut r) {
        // (whether the client holds the frame as the engine made it, which
        // is what a run in this process compares: its digest, then its
        // bytes)
        let mut held_already = false;
        if compare && matches!(k, kind::PAGE | kind::FORM) {
            if let Some(i) = body
                .get(..4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
            {
                let d = crate::out::digest(&body);
                let mut f = held.frames.lock().unwrap();
                held_already = if k == kind::PAGE {
                    f.page(i, d, &body)
                } else {
                    f.form(i as u32, d, &body)
                };
            }
        }
        let body = match k {
            kind::FONT => match Font::decode(&body) {
                Ok(mut f) => {
                    font_keys.insert(f.id, f.key);
                    if job.have_fonts.contains(&f.key)
                        || (tracking && held.programs.contains(&f.key))
                    {
                        f.program.clear();
                    } else if tracking && !f.program.is_empty() {
                        held.programs.insert(f.key);
                    }
                    f.encode()
                }
                Err(_) => body,
            },
            kind::IMAGE => {
                if let Ok(j) = Json::parse(&String::from_utf8_lossy(&body)) {
                    if let (Some(id), Some(key)) =
                        (j.int_field("id"), j.str_field("key").and_then(parse_key))
                    {
                        image_keys.insert(id as u32, key);
                    }
                }
                body
            }
            kind::PAGE | kind::FORM => {
                let sk = if k == kind::PAGE {
                    StreamKind::Page
                } else {
                    StreamKind::Form
                };
                let body = adapt(&body, sk, accept, &font_keys, &image_keys).unwrap_or(body);
                match (!accept.form_state)
                    .then(|| flashtex_display_list::page::without_form_state(&body))
                    .flatten()
                {
                    Some(b) => b,
                    None => body,
                }
            }
            _ => body,
        };
        // (the frame's first field: the page's index, the form's id)
        let index = body
            .get(..4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
        if k == kind::PAGE {
            res.pages += 1;
        }
        if !held_already {
            if k == kind::PAGE && res.first_page_ms.is_none() {
                res.first_page_ms = Some(t0.elapsed().as_secs_f64() * 1e3);
            }
            if !send(out, k, &body) {
                break;
            }
        }
        if tracking && k == kind::PAGE {
            let i = index.unwrap_or(0);
            // `PAGES` after the first page sent, and at the viewport
            if !held_already && !held.first_sent {
                held.first_sent = true;
                held.pages_frame(job.id, i, None, out);
            } else if job.viewport == Some(i as u32) && !held.at_viewport {
                held.at_viewport = true;
                held.pages_frame(job.id, i, None, out);
            }
        }
    }
}

/// `body` without the 3.3 items the client did not accept, or `None` when
/// it has none.
fn adapt(
    body: &[u8],
    sk: StreamKind,
    accept: &Accept,
    fonts: &HashMap<u16, [u8; 32]>,
    images: &HashMap<u32, [u8; 32]>,
) -> Option<Vec<u8>> {
    let mut kept = None;
    if !accept.shading {
        kept = without_shadings(sk, body);
    }
    if !accept.soft_mask {
        kept = without_soft_masks(sk, kept.as_deref().unwrap_or(body)).or(kept);
    }
    if !accept.pattern {
        kept = without_patterns(sk, kept.as_deref().unwrap_or(body)).or(kept);
    } else if !accept.shading_pattern {
        kept = without_shading_patterns(sk, kept.as_deref().unwrap_or(body)).or(kept);
    }
    if !accept.image_state {
        kept = without_image_state(sk, kept.as_deref().unwrap_or(body)).or(kept);
    }
    adapt_items(kept.as_deref().unwrap_or(body), sk, accept, fonts, images).or(kept)
}

/// [`adapt`] for the items of `color-spaces`, `alpha` and `line-state`.
fn adapt_items(
    body: &[u8],
    sk: StreamKind,
    accept: &Accept,
    fonts: &HashMap<u16, [u8; 32]>,
    images: &HashMap<u32, [u8; 32]>,
) -> Option<Vec<u8>> {
    // (most pages use none of those items: their opcodes are read without
    // decoding the page, READ-TRACK-3)
    let mut refused = 0u64;
    let alpha = accept.color_spaces || accept.alpha;
    if !alpha {
        refused |= 1 << op::FILL_ALPHA | 1 << op::STROKE_ALPHA;
    }
    if !accept.color_spaces {
        refused |= 1 << op::FILL_COLOR_CS | 1 << op::STROKE_COLOR_CS;
    }
    if !accept.line_state {
        refused |= 1 << op::LINE_STATE;
    }
    if refused == 0 || item_ops(body).is_ok_and(|ops| ops & refused == 0) {
        return None;
    }
    let mut p = Page::decode(sk, body).ok()?;
    let refuse = |i: &Item| match i {
        Item::FillAlpha(_) | Item::StrokeAlpha(_) => !alpha,
        Item::FillColorCs { .. } | Item::StrokeColorCs { .. } => !accept.color_spaces,
        Item::LineState(_) => !accept.line_state,
        _ => false,
    };
    if !p.items.iter().any(refuse) {
        return None;
    }
    let n = p.items.len();
    let mut items = Vec::with_capacity(n);
    for it in std::mem::take(&mut p.items) {
        if refuse(&it) {
            let what = match it {
                Item::LineState(_) => "stroked glyphs (accept line-state)",
                Item::FillAlpha(_) | Item::StrokeAlpha(_) => "constant alpha (accept alpha)",
                _ => "colour spaces (accept color-spaces)",
            };
            let k = p.unsupported.len() as u32;
            p.unsupported.push(what.to_string());
            items.push(Item::Unsupported(k));
        } else {
            items.push(it);
        }
    }
    p.items = items;
    p.flags |= flags::INCOMPLETE;
    let fk = |id: u16| fonts.get(&id).copied().unwrap_or([0; 32]);
    let ik = |id: u32| images.get(&id).copied().unwrap_or([0; 32]);
    p.hash = p.content_hash(&fk, &ik);
    Some(p.encode())
}

/// One diagnostic from the log.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub severity: &'static str,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<u32>,
}

/// TeX's errors (`file:line: message` with `-file-line-error`, `! message`)
/// and LaTeX's and packages' warnings, from the log.
pub fn log_diagnostics(log: &str) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = Vec::new();
    let lines: Vec<&str> = log.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if let Some(m) = l.strip_prefix("! ") {
            out.push(Diagnostic {
                severity: "error",
                message: m.trim().to_string(),
                file: None,
                line: None,
            });
        } else if let Some((file, line, msg)) = file_line_error(l) {
            out.push(Diagnostic {
                severity: "error",
                message: msg,
                file: Some(file),
                line: Some(line),
            });
        } else if let Some(pos) = l.find(" Warning: ") {
            let head = &l[..pos];
            let package = head
                .strip_prefix("Package ")
                .or_else(|| head.strip_prefix("Class "))
                .map(|n| format!("({n})"));
            if head.starts_with("LaTeX") || package.is_some() {
                // A package's warning goes on in lines that start with its
                // name in parentheses; LaTeX's wraps until it ends with `.`.
                let mut msg = l[pos + 10..].trim().to_string();
                let mut j = i + 1;
                while j < lines.len() && j < i + 8 {
                    let c = lines[j];
                    let cont = match &package {
                        Some(n) => c.strip_prefix(n.as_str()).map(str::trim),
                        None if !msg.ends_with('.') && !c.trim().is_empty() => Some(c.trim()),
                        None => None,
                    };
                    match cont {
                        Some(t) => {
                            msg.push(' ');
                            msg.push_str(t);
                            j += 1;
                        }
                        None => break,
                    }
                }
                let line = msg
                    .rsplit_once("on input line ")
                    .and_then(|(_, n)| n.trim_end_matches('.').parse::<u32>().ok());
                out.push(Diagnostic {
                    severity: "warning",
                    message: msg,
                    file: None,
                    line,
                });
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out.dedup();
    out
}

/// `./main.tex:12: Undefined control sequence.`
fn file_line_error(l: &str) -> Option<(String, u32, String)> {
    let mut parts = l.splitn(3, ':');
    let file = parts.next()?;
    let line = parts.next()?;
    let msg = parts.next()?;
    let line: u32 = line.parse().ok()?;
    if file.is_empty() || file.contains(' ') && !file.contains('/') || !file.contains('.') {
        return None;
    }
    let msg = msg.strip_prefix(' ')?;
    Some((
        file.trim_start_matches("./").to_string(),
        line,
        msg.trim().to_string(),
    ))
}

/// How a compile ended (the caller sends its `STARTED` and `DONE`).
pub struct Outcome {
    pub status: &'static str,
    pub exit_code: Option<i32>,
    pub pages: u32,
    pub passes: usize,
    pub first_page_ms: Option<f64>,
    pub diagnostics: usize,
    /// Where each pass's run started (`crate::resident::Start`; a run in a
    /// process of its own: none).
    pub starts: Vec<&'static str>,
    /// The engine thread died (`RunResult::fatal`): the host exits after
    /// this compile's `DONE`.
    pub fatal: bool,
    /// A settled export's run ([`Outcome::say`]).
    last: Option<RunResult>,
    /// It wrote an auxiliary file it had read with other content: a settled
    /// export's next run reads it.
    pub unsettled: bool,
    /// Its next pass waits for a tool that is due ([`compile`]).
    pub deferred: bool,
}

impl Outcome {
    /// A compile that ended as `status` without a run.
    pub fn none(status: &'static str) -> Outcome {
        Outcome {
            status,
            exit_code: None,
            pages: 0,
            passes: 0,
            first_page_ms: None,
            diagnostics: 0,
            starts: vec![],
            fatal: false,
            last: None,
            unsettled: false,
            deferred: false,
        }
    }
}

/// The output's reports in a run's standard error (`crate::out`).
fn output_reports(job: &Job, last: &RunResult, out: &Out) {
    for l in last.stderr.lines() {
        let (sev, m) = match l.strip_prefix("! FlashTeX output: ") {
            Some(m) => ("error", m),
            None => match l.strip_prefix("FlashTeX output: ") {
                Some(m) => ("warning", m),
                None => continue,
            },
        };
        send_json(
            out,
            kind::DIAGNOSTIC,
            &obj([
                ("id", Json::Int(job.id)),
                ("severity", js(sev)),
                ("message", js(m)),
            ]),
        );
    }
}

/// The diagnostics of a compile's last run; how many.
fn diagnostics(job: &Job, accept: &Accept, last: &RunResult, out: &Out) -> usize {
    let log = std::fs::read_to_string(job.output_dir.join(format!("{}.log", job.jobname)))
        .unwrap_or_default();
    let diags = log_diagnostics(&log);
    let mut count = diags.len();
    if !last.cancelled && accept.diag {
        // diag-v1: structured, from the engine's notes (an in-process run,
        // `crate::diag`), else from the same log (`super::diag`)
        let structured = match (&last.notes, &last.report) {
            (_, Some(bodies)) => bodies
                .iter()
                .filter_map(|b| Diag::decode(b).ok())
                .map(|d| Diag { id: job.id, ..d })
                .collect(),
            (Some(n), _) => {
                flashtex_engine::host::diag::build_with(
                    &job.root,
                    job.id,
                    &n.notes,
                    &n.terminal,
                    Some(&n.places),
                )
                .0
            }
            _ => super::diag::from_log(&log, &job.root, job.id),
        };
        count = structured.len();
        for d in &structured {
            if !send(out, kind::DIAG, &d.encode()) {
                break;
            }
        }
    } else if !last.cancelled {
        for d in &diags {
            let mut j = vec![
                ("id".to_string(), Json::Int(job.id)),
                ("severity".to_string(), js(d.severity)),
                ("message".to_string(), js(d.message.clone())),
            ];
            if let Some(f) = &d.file {
                j.push(("file".into(), js(f.clone())));
            }
            if let Some(l) = d.line {
                j.push(("line".into(), Json::Int(l as i64)));
            }
            send_json(out, kind::DIAGNOSTIC, &Json::Obj(j));
        }
    }
    count
}

impl Outcome {
    /// What a settled export's last run said, which [`compile`] kept back:
    /// the runs before it had not settled.
    pub fn say(&mut self, job: &Job, accept: &Accept, out: &Out) {
        if let Some(last) = self.last.take() {
            output_reports(job, &last, out);
            self.diagnostics = diagnostics(job, accept, &last, out);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compile(
    exe: &Path,
    format_dir: &Path,
    job: &Job,
    accept: &Accept,
    out: &Out,
    running: &Arc<Mutex<Running>>,
    t0: Instant,
    sock_dir: &Path,
    children: &Children,
    spares: &mut Spares,
    inproc: Option<&super::inproc::Shared>,
    held: &mut Held,
    // the passes made before these (a settled export's)
    before: usize,
    // whether an external tool would run now
    tools_due: &dyn Fn() -> bool,
) -> Outcome {
    let mut passes = 0;
    let mut last;
    let mut unsettled = false;
    let mut deferred = false;
    let mut first_page_ms = None;
    let mut starts = vec![];
    loop {
        let state = pass_state(&job.output_dir);
        passes += 1;
        last = match run_once(
            exe,
            format_dir,
            job,
            accept,
            out,
            running,
            t0,
            sock_dir,
            children,
            spares,
            inproc,
            held,
            before + passes,
        ) {
            Ok(r) => r,
            Err(e) => {
                send_json(
                    out,
                    kind::DIAGNOSTIC,
                    &obj([
                        ("id", Json::Int(job.id)),
                        ("severity", js("error")),
                        ("message", js(e)),
                    ]),
                );
                return Outcome {
                    passes,
                    first_page_ms,
                    diagnostics: 1,
                    starts,
                    ..Outcome::none("failed")
                };
            }
        };
        first_page_ms = first_page_ms.or(last.first_page_ms);
        if let Some(s) = last.start {
            starts.push(s.name());
        }
        if let Some(f) = &last.failure {
            send_json(
                out,
                kind::DIAGNOSTIC,
                &obj([
                    ("id", Json::Int(job.id)),
                    ("severity", js("error")),
                    ("message", js(format!("the engine stopped: {f}"))),
                ]),
            );
        }
        if last.fatal {
            send_json(
                out,
                kind::DIAGNOSTIC,
                &obj([
                    ("id", Json::Int(job.id)),
                    ("severity", js("error")),
                    (
                        "message",
                        js("the Unicode engine's host stops; a new one starts"),
                    ),
                ]),
            );
            return Outcome {
                passes,
                first_page_ms,
                diagnostics: 2,
                starts,
                fatal: true,
                ..Outcome::none("failed")
            };
        }
        if !job.settle {
            output_reports(job, &last, out);
        }
        if last.cancelled {
            break;
        }
        let after = pass_state(&job.output_dir);
        // a run that stopped at an error (halt-on-error) is not repeated
        let halted = last.exit_code != Some(0) && job.halt_on_error;
        unsettled = (after != state || last.older_inputs) && !halted || last.old_sizes;
        // (a settled export's tools run between its passes: one here)
        if !unsettled || passes >= MAX_PASSES || job.settle {
            break;
        }
        // A tool that is due runs before the next pass, as latexmk's do:
        // that pass then reads the tool's output with the new `.aux`, not
        // in passes of its own after the `.aux` has settled.
        deferred = tools_due();
        if deferred {
            break;
        }
    }
    if !last.cancelled && !job.export && last.exit_code.is_some() {
        // (the last pass sent every page of the document that the client
        // did not hold already)
        held.finish(job.id, last.pages as usize, out);
    }
    // (a settled export's are its last run's: `say`)
    let count = if job.settle {
        0
    } else {
        diagnostics(job, accept, &last, out)
    };
    let status = if last.cancelled {
        "cancelled"
    } else {
        match last.exit_code {
            Some(0) => "ok",
            Some(_) => "error",
            None => "failed",
        }
    };
    Outcome {
        status,
        exit_code: last.exit_code,
        pages: last.pages,
        passes,
        first_page_ms,
        diagnostics: count,
        starts,
        fatal: false,
        last: job.settle.then_some(last),
        unsettled,
        deferred,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app accepts `alpha` and not `color-spaces` (spec §11.3): pgf's
    /// opacity reaches it as FILL_ALPHA/STROKE_ALPHA items, not as an
    /// INCOMPLETE page drawn from the PDF instead.
    #[test]
    fn alpha_is_sent_to_a_client_that_accepts_alpha() {
        let mut p = Page::new(StreamKind::Page, 0);
        p.items = vec![Item::FillAlpha(0.5), Item::StrokeAlpha(0.25)];
        let body = p.encode();
        let none = HashMap::new();
        let adapted = |a: Accept| adapt(&body, StreamKind::Page, &a, &none, &HashMap::new());
        let alpha = Accept {
            alpha: true,
            ..Accept::default()
        };
        assert!(adapted(alpha).is_none(), "alpha items kept as they are");
        let cs = Accept {
            color_spaces: true,
            ..Accept::default()
        };
        assert!(adapted(cs).is_none());
        let refused = Page::decode(StreamKind::Page, &adapted(Accept::default()).unwrap()).unwrap();
        assert_eq!(
            refused.items,
            vec![Item::Unsupported(0), Item::Unsupported(1)]
        );
        assert_eq!(refused.unsupported[0], "constant alpha (accept alpha)");
        assert_ne!(refused.flags & flags::INCOMPLETE, 0);
    }

    #[test]
    fn log_diagnostics_are_errors_and_warnings() {
        let log = "\
(./main.tex
./main.tex:12: Undefined control sequence.
l.12 \\foo
! Emergency stop.
LaTeX Warning: Reference `x' on page 1 undefined on input line 7.
Package hyperref Warning: Token not allowed in a PDF string (Unicode):
(hyperref)                removing `math shift' on input line 9.
Overfull \\hbox (1.0pt too wide) in paragraph at lines 3--4
";
        let d = log_diagnostics(log);
        assert_eq!(d[0].file.as_deref(), Some("main.tex"));
        assert_eq!(d[0].line, Some(12));
        assert_eq!(d[0].message, "Undefined control sequence.");
        assert_eq!(d[1].message, "Emergency stop.");
        assert_eq!(d[2].severity, "warning");
        assert_eq!(d[2].line, Some(7));
        assert!(d[3].message.contains("removing `math shift'"), "{:?}", d[3]);
        assert_eq!(d[3].line, Some(9));
        assert_eq!(d.len(), 4);
    }

    /// A spare stands only for a run started exactly as it was: another
    /// shell-escape (trust) setting, halt-on-error, output directory,
    /// `[fonts]` line, font formats or external-tools setting, or another
    /// environment of the host (read confinement and its roots, Live
    /// Share's included; `openout_any`; the TeX trees), is another key.
    #[test]
    fn a_spare_key_is_the_whole_command() {
        let job = |extra: &str| {
            let j = Json::parse(&format!(
                r#"{{"id": 1, "root": "/p", "main": "main.tex"{extra}}}"#
            ))
            .unwrap();
            Job::parse(&j, Path::new("/tmp/x")).unwrap()
        };
        let env = |kv: &[(&str, &str)]| -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
            kv.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
        };
        let base_env = env(&[
            ("FLASHTEX_CONFINE_READS", "1"),
            ("FLASHTEX_CONFINE_ROOTS", "/p"),
        ]);
        let fmt = Path::new("/f");
        let base = spare_key(&job(""), fmt, base_env.clone());
        assert_eq!(base, spare_key(&job(""), fmt, base_env.clone()));
        for other in [
            r#", "shell_escape": "on""#,
            r#", "shell_escape": "off""#,
            r#", "shell_escape": "restricted""#,
            r#", "halt_on_error": true"#,
            r#", "output_dir": "/elsewhere""#,
            r#", "jobname": "other""#,
            r#", "format": "xetex""#,
            r#", "font_formats": ["opentype"]"#,
            r#", "external_tools": "auto""#,
            r#", "external_tools": "off""#,
        ] {
            assert_ne!(
                base,
                spare_key(&job(other), fmt, base_env.clone()),
                "{other}"
            );
        }
        let mut fonts = job("");
        fonts.preamble = "\\AddToHook{x}{}".into();
        assert_ne!(base, spare_key(&fonts, fmt, base_env.clone()));
        assert_ne!(base, spare_key(&job(""), Path::new("/g"), base_env.clone()));
        for e in [
            env(&[("FLASHTEX_CONFINE_ROOTS", "/p")]),
            env(&[
                ("FLASHTEX_CONFINE_READS", "1"),
                ("FLASHTEX_CONFINE_ROOTS", "/p:/share"),
            ]),
            env(&[
                ("FLASHTEX_CONFINE_READS", "1"),
                ("FLASHTEX_CONFINE_ROOTS", "/p"),
                ("openout_any", "a"),
            ]),
        ] {
            assert_ne!(base, spare_key(&job(""), fmt, e.clone()), "{e:?}");
        }
    }

    #[test]
    fn jobs_parse_and_name_xelatex_for_pdflatex() {
        let j = Json::parse(
            r#"{"id": 3, "root": "/p", "main": "main.tex", "format": "pdflatex",
               "have_fonts": ["00"], "export": true, "buffers": [{"path": "a.tex", "text": "x"}]}"#,
        )
        .unwrap();
        let job = Job::parse(&j, Path::new("/tmp/x")).unwrap();
        assert_eq!(job.format, "xelatex");
        assert_eq!(job.jobname, "main");
        assert!(job.export);
        assert_eq!(job.output_dir, PathBuf::from("/tmp/x"));
        assert_eq!(
            job.argv(),
            [
                "xelatex",
                "-fmt=xelatex",
                "-interaction=nonstopmode",
                "-file-line-error",
                "-output-directory=/tmp/x",
                "-jobname=main",
                "main.tex"
            ]
        );
        // `recorder` is an export's alone
        for (export, asked, flag) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
        ] {
            let mut job = job.clone();
            (job.export, job.recorder) = (export, asked);
            assert_eq!(job.argv().contains(&"-recorder".to_string()), flag);
        }
        let bad = Json::parse(r#"{"id": 1, "root": "/p", "main": "../x.tex"}"#).unwrap();
        assert!(Job::parse(&bad, Path::new("/t")).is_err());
    }

    #[test]
    fn an_incremental_client_keeps_its_pages_for_the_same_document_only() {
        let job = |s: &str| Job::parse(&Json::parse(s).unwrap(), Path::new("/tmp/x")).unwrap();
        let inc = job(
            r#"{"id": 1, "root": "/p", "main": "main.tex", "incremental": true, "viewport": 4}"#,
        );
        assert!(inc.incremental);
        assert_eq!(inc.viewport, Some(4));
        let mut h = Held::default();
        assert!(!h.begin(&inc), "nothing is held before the first compile");
        {
            let mut f = h.frames.lock().unwrap();
            f.page(0, 7, b"seven");
            f.page(1, 8, b"eight");
        }
        assert!(h.begin(&inc), "the same document keeps");
        assert!(h.frames.lock().unwrap().page(1, 8, b"eight"), "kept");
        let other = job(r#"{"id": 2, "root": "/p", "main": "other.tex", "incremental": true}"#);
        assert!(!h.keeps(&other));
        assert!(!h.begin(&other), "another document drops the pages");
        assert!(h.frames.lock().unwrap().pages.is_empty());
        let plain = job(r#"{"id": 3, "root": "/p", "main": "other.tex"}"#);
        assert!(!h.begin(&plain));
        assert!(
            !h.tracking(),
            "a client that is not incremental is not tracked"
        );
        let export = job(
            r#"{"id": 4, "root": "/p", "main": "other.tex", "incremental": true, "export": true}"#,
        );
        assert!(!h.begin(&export));
        assert!(!h.tracking());
        let digest = crate::out::digest;
        assert_ne!(digest(b"abcdefgh1"), digest(b"abcdefgh2"));
        assert_ne!(digest(b""), 0);
    }

    /// Two different frames with the same 64-bit digest (REVIEW-B on
    /// #2109): the digest's step `h = rotl29((h ^ w) * K)` is a bijection of
    /// the word `w`, so after a first word that differs, a second word can
    /// bring both states together, and every later word keeps them so. A
    /// client that holds one is still sent the other: the held frame is
    /// compared byte for byte after the digest.
    #[test]
    fn frames_with_the_same_digest_are_not_taken_for_each_other() {
        use crate::out::{digest, FrameDigests};
        const K: u64 = 0x9E37_79B9_7F4A_7C15;
        let len = 64usize;
        let h0 = (len as u64).wrapping_mul(K) ^ 0x5851_F42D_4C95_7F2D;
        let step = |h: u64, w: u64| (h ^ w).wrapping_mul(K).rotate_left(29);
        // a page-like frame: index 7, then words; its twin differs in words
        // 1 and 2 only
        let mut a = vec![0u8; len];
        a[..4].copy_from_slice(&7u32.to_le_bytes());
        for (i, b) in a.iter_mut().enumerate().skip(8) {
            *b = (i * 37) as u8;
        }
        let w = |f: &[u8], k: usize| u64::from_le_bytes(f[8 * k..8 * k + 8].try_into().unwrap());
        let mut b = a.clone();
        let w1 = w(&a, 1) ^ 0xFF;
        b[8..16].copy_from_slice(&w1.to_le_bytes());
        // the states after word 1, and the word 2 that makes them equal
        let s0 = step(h0, w(&a, 0));
        let (sa, sb) = (step(s0, w(&a, 1)), step(s0, w1));
        let w2 = w(&a, 2) ^ sa ^ sb;
        b[16..24].copy_from_slice(&w2.to_le_bytes());
        assert_ne!(a, b);
        assert_eq!(digest(&a), digest(&b), "the frames collide on the digest");
        let mut f = FrameDigests::default();
        assert!(!f.page(7, digest(&a), &a), "first sent");
        assert!(f.page(7, digest(&a), &a), "then held");
        assert!(!f.page(7, digest(&b), &b), "its twin is sent");
        assert!(f.page(7, digest(&b), &b), "and then held");
        assert!(!f.form(3, digest(&a), &a));
        assert!(!f.form(3, digest(&b), &b), "a form's twin is sent");
    }
}
