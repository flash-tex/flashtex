//! `flashtex preview`: the document in a web browser, kept up to date.
//!
//! ```text
//! flashtex preview [<main.tex>|<dir>] [--open] [--port N] [--editor CMD]
//!                  [--no-tools] [--host PATH] [--mode classic|unicode] [-q]
//! ```
//!
//! One warm host typesets the document again each time a file of the
//! project is saved (an incremental, resident compile, as the Mac app's: most
//! edits take milliseconds), and the open pages that changed are replaced in
//! the browser. Nothing is written into the project.
//!
//! - The browser gets each page as an SVG made from the compile's own PDF
//!   (`svg.rs`), so it shows what the PDF shows, sharp at any size; over it
//!   lie the page's words, to find and copy, and its links.
//! - A double click on a page says which file and line it was typed in, and
//!   opens it in the editor (`--editor`, else VS Code when this runs in its
//!   terminal). After an edit the browser shows the place that was edited.
//! - TeX's errors and warnings are listed; the last pages that worked stay.
//! - "PDF" gives the file `flashtex build` writes (an `export` compile).
//!
//! It answers on 127.0.0.1 only, at an address with a random key in it
//! (`http.rs`). From another machine: `ssh -L 8000:localhost:8000 host` and
//! `--port 8000` there.

mod doc;
mod files;
mod http;
mod svg;

use crate::{
    compile, is_error, progress, relative, usage, Opts, Progress, Project, Session, HOST_LOST,
};
use doc::{Doc, Message, Update};
use flashtex_display_list::client::Event;
use flashtex_display_list::diag::Diag;
use flashtex_display_list::json::{obj, s, Json};
use flashtex_display_list::kind;
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PAGE: &str = include_str!("page.html");

/// How often the project's files are looked at, and how long they must have
/// stayed the same (an editor's save in several writes).
const LOOK: Duration = Duration::from_millis(30);
const SETTLE: Duration = Duration::from_millis(15);

pub fn run(args: &[String]) -> ExitCode {
    match options(args)
        .map_err(Err)
        .and_then(|o| start(o).map_err(Ok))
    {
        Ok(code) => code,
        Err(Err(wrong)) => usage(&wrong),
        Err(Ok(e)) => {
            eprintln!("flashtex: {e}");
            ExitCode::from(1)
        }
    }
}

#[derive(Default)]
struct Options {
    build: Opts,
    port: u16,
    open: bool,
    editor: Option<String>,
}

fn options(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--open" => o.open = true,
            "--port" => {
                let n = it.next().and_then(|n| n.parse().ok());
                o.port = n.ok_or("--port needs a number up to 65535")?;
            }
            "--editor" => o.editor = Some(it.next().ok_or("--editor needs a command")?.clone()),
            "-o" | "--output" | "--json" | "--interval" => {
                return Err(format!("preview takes no {a} (it writes no file)"));
            }
            _ => rest.push(a.clone()),
        }
    }
    o.build = Opts::parse(&rest)?;
    Ok(o)
}

/// What the browsers are shown, under one lock.
#[derive(Default)]
struct State {
    doc: Doc,
    /// Counts up each time what is below changes.
    version: u64,
    messages: Vec<Message>,
    /// The last compile made no pages: the ones shown are older.
    old: bool,
    took: Duration,
    /// Where the last edit shows: a page and a place on it.
    edited: Option<(usize, f64, f64)>,
    /// TeX is running: how far it is, when it says.
    busy: Option<String>,
}

enum Job {
    /// Files changed; where in each, when it is known.
    Changed(Vec<(PathBuf, u32, usize)>),
    /// The PDF `build` writes.
    Export(Sender<Result<Vec<u8>, String>>),
}

struct Shared {
    state: Mutex<State>,
    /// `state` changed.
    news: Condvar,
    /// Pages drawn lately, by what they look like.
    drawn: Mutex<Vec<(String, Arc<svg::Drawn>)>>,
    project: Project,
    key: String,
    editor: Option<Editor>,
    jobs: Mutex<Sender<Job>>,
    clients: AtomicUsize,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn busy(&self, how: Option<String>) {
        self.state().busy = how;
        self.news.notify_all();
    }
}

fn start(o: Options) -> Result<ExitCode, String> {
    let project = Project::resolve(o.build.target.as_deref())?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, o.port))
        .map_err(|e| format!("port {}: {e}", o.port))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let editor = Editor::choose(o.editor.as_deref())?;
    let (jobs, todo) = channel();
    let own = project.target(None);
    let seen = files::scan(&project.root, &own);
    let shared = Arc::new(Shared {
        state: Mutex::default(),
        news: Condvar::new(),
        drawn: Mutex::default(),
        key: http::secret(),
        editor,
        jobs: Mutex::new(jobs.clone()),
        clients: AtomicUsize::new(0),
        project,
    });
    let url = format!("http://localhost:{port}/{}/", shared.key);
    if !o.build.quiet {
        eprintln!(
            "flashtex: previewing {} at this address (Ctrl-C ends it):",
            shared.project.main
        );
    }
    println!("{url}");
    let _ = std::io::stdout().flush();
    let server = shared.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let shared = server.clone();
            std::thread::spawn(move || shared.answer(s));
        }
    });
    if o.open {
        open_browser(&url);
    }
    let root = shared.project.root.clone();
    std::thread::spawn(move || watch(&root, &own, seen, &jobs));
    typesetter(&o, &shared, &todo)
}

/// Sends a job each time files of the project have changed.
fn watch(root: &Path, own: &Path, mut seen: files::Seen, jobs: &Sender<Job>) {
    use std::collections::HashMap;
    let mut texts: HashMap<PathBuf, String> = seen
        .keys()
        .filter(|p| files::typed_in(p))
        .filter_map(|p| Some((p.clone(), files::text(p)?)))
        .collect();
    loop {
        // (a large project is looked at less often, not all the time)
        let t = Instant::now();
        let mut now = files::scan(root, own);
        let took = t.elapsed();
        if now == seen {
            std::thread::sleep(LOOK.max(took * 15));
            continue;
        }
        loop {
            std::thread::sleep(SETTLE);
            let again = files::scan(root, own);
            if again == now {
                break;
            }
            now = again;
        }
        let mut places = Vec::new();
        for p in files::changed(&seen, &now) {
            let Some(text) = files::text(&p).filter(|_| files::typed_in(&p)) else {
                continue;
            };
            if let Some((line, column)) = texts.get(&p).and_then(|was| files::edited(was, &text)) {
                places.push((p.clone(), line, column));
            }
            texts.insert(p, text);
        }
        seen = now;
        if jobs.send(Job::Changed(places)).is_err() {
            return;
        }
    }
}

/// Typesets the document, then does each job as it comes, with one warm
/// host for as long as it lives.
fn typesetter(o: &Options, shared: &Shared, todo: &Receiver<Job>) -> Result<ExitCode, String> {
    let quiet = Progress::new(progress::Mode::Off);
    let open = || Session::open_telling(&o.build, true, &quiet, true);
    shared.busy(Some(String::new()));
    let mut session = Some(open()?);
    let mut told = Vec::new();
    let mut next = Some(Job::Changed(Vec::new()));
    let mut compiles = 0;
    while let Some(job) = next.take().or_else(|| todo.recv().ok()) {
        let mut places = match job {
            Job::Changed(places) => places,
            Job::Export(to) => {
                let made = match session.as_mut() {
                    Some(s) => export(s, &quiet),
                    None => Err("the engine host is not running".into()),
                };
                if made.as_ref().is_err_and(|e| e.starts_with(HOST_LOST)) {
                    session = None;
                    next = Some(Job::Changed(Vec::new()));
                }
                let _ = to.send(made);
                continue;
            }
        };
        // What was saved while the last compile ran is one change.
        while let Ok(more) = todo.try_recv() {
            match more {
                Job::Changed(p) => places = p,
                later => {
                    next = Some(later);
                    break;
                }
            }
        }
        for attempt in 0..2 {
            compiles += 1;
            let done = match session.as_mut() {
                Some(s) => typeset(s, o.build.tools, shared, &places, compiles),
                None => match open() {
                    Ok(s) => {
                        session = Some(s);
                        continue;
                    }
                    Err(e) => Err(e),
                },
            };
            let Err(e) = done else { break };
            eprintln!("flashtex: {e}");
            if e.starts_with(HOST_LOST) {
                session = None;
                if attempt == 0 {
                    eprintln!("flashtex: starting the host again");
                    session = open().map_err(|e| eprintln!("flashtex: {e}")).ok();
                    continue;
                }
            }
            let mut st = shared.state();
            st.messages = vec![Message::plain(e)];
            st.old = true;
            st.version += 1;
        }
        shared.busy(None);
        if !o.build.quiet {
            let errors: Vec<String> = (shared.state().messages.iter())
                .filter(|m| m.error)
                .map(|m| m.line(&shared.project.root))
                .collect();
            if errors != told {
                for e in &errors {
                    eprintln!("{e}");
                }
                if errors.is_empty() {
                    eprintln!("flashtex: no errors");
                }
                told = errors;
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// One compile (and what its tools make follow), shown as soon as its
/// pages are there.
fn typeset(
    s: &mut Session,
    tools: bool,
    shared: &Shared,
    places: &[(PathBuf, u32, usize)],
    number: u64,
) -> Result<(), String> {
    let mut req = s.request(tools, false);
    req.incremental = true;
    let mut began = Instant::now();
    shared.busy(Some(String::new()));
    let lost = |e: String| format!("{HOST_LOST}{e}");
    s.client.compile(&req).map_err(|e| lost(e.to_string()))?;
    let (mut done, mut settled) = (false, !tools);
    let mut updates: Vec<Update> = Vec::new();
    let mut messages: Vec<Message> = Vec::new();
    while !(done && settled) {
        let e = s.client.next_event().map_err(|e| lost(e.to_string()))?;
        let e = e.ok_or_else(|| lost("the host closed the connection".into()))?;
        match &e {
            Event::Started(j) if j.str_field("cause") == Some("tools") => {
                done = false;
                began = Instant::now();
                messages.clear();
                shared.busy(Some(String::new()));
            }
            Event::Diag(d) if d.id == req.id => messages.extend(Message::of(d)),
            Event::Other(kind::PROGRESS, body) => {
                let j = std::str::from_utf8(body)
                    .ok()
                    .and_then(|t| Json::parse(t).ok());
                if let Some(n) = j.and_then(|j| j.int_field("page")).filter(|n| *n > 0) {
                    shared.busy(Some(format!("page {n}")));
                }
            }
            Event::Tool(j) if j.int_field("id") == Some(req.id) => {
                let name = j.str_field("tool").unwrap_or("a tool");
                match j.str_field("event") {
                    Some("settled") => settled = true,
                    Some("run") => shared.busy(Some(name.to_string())),
                    Some("skip") => {
                        let why = j.str_field("reason").unwrap_or("skipped");
                        let mut m = Message::plain(format!("{name} was not run: {why}"));
                        m.error = false;
                        messages.push(m);
                    }
                    Some("done") => {
                        let how = j.str_field("status").unwrap_or("?");
                        if how != "ok" && how != "warnings" {
                            let what = j.str_field("message").unwrap_or("see its log");
                            messages.push(Message::plain(format!("{name}: {how} ({what})")));
                        }
                    }
                    _ => {}
                }
            }
            Event::Error(j) if j.int_field("id").is_none_or(|i| i == req.id) => {
                return Err(j.str_field("message").unwrap_or("the host failed").into());
            }
            _ => {}
        }
        let finished = match &e {
            Event::Done(j) if j.int_field("id") == Some(req.id) => Some(j.clone()),
            _ => None,
        };
        updates.extend(Update::of(e, number));
        let Some(j) = finished else { continue };
        done = true;
        let made = matches!(j.str_field("status"), Some("ok" | "error"));
        let pdf = (j.str_field("pdf").filter(|_| made)).and_then(|p| std::fs::read(p).ok());
        let mut guard = shared.state();
        let st = &mut *guard;
        for u in updates.drain(..) {
            st.doc.kept.apply(u);
        }
        st.old = !pdf.is_some_and(|b| st.doc.show(b));
        st.took = began.elapsed();
        st.messages.clone_from(&messages);
        st.edited = (places.iter()).find_map(|(f, line, col)| st.doc.shown(f, *line, *col));
        st.version += 1;
        drop(guard);
        shared.news.notify_all();
    }
    // (what the tools said comes after the pages it was said of)
    let mut st = shared.state();
    if st.messages != messages {
        st.messages = messages;
        st.version += 1;
    }
    Ok(())
}

/// The PDF as `flashtex build` makes it.
fn export(s: &mut Session, p: &Progress) -> Result<Vec<u8>, String> {
    let req = s.request(false, true);
    let out = compile(&mut s.client, &req, p, None)?;
    let pdf = out
        .pdf
        .filter(|_| matches!(out.status.as_str(), "ok" | "error"));
    let pdf = pdf.ok_or("TeX made no PDF")?;
    std::fs::read(&pdf).map_err(|e| format!("{}: {e}", pdf.display()))
}

impl Message {
    fn of(d: &Diag) -> Option<Message> {
        if d.severity.is_some_and(|s| s.as_str() == "info") {
            return None;
        }
        let place = d.file.as_ref().zip(d.line).map(|(f, l)| {
            let column = d.range.map(|r| r.0).or(d.col);
            (
                PathBuf::from(f),
                l.max(1) as u32,
                column.map(|c| c.max(0) as usize),
            )
        });
        Some(Message {
            error: is_error(d),
            fit: ["overfull-", "underfull-", "loose-", "tight-"]
                .iter()
                .any(|w| {
                    d.code
                        .strip_prefix("tex/")
                        .is_some_and(|c| c.starts_with(w))
                }),
            text: d.message.clone(),
            detail: d.detail.clone().unwrap_or_default(),
            place,
        })
    }

    fn plain(text: String) -> Message {
        Message {
            error: true,
            fit: false,
            text,
            detail: String::new(),
            place: None,
        }
    }

    fn at(&self, root: &Path) -> Option<String> {
        let (f, l, _) = self.place.as_ref()?;
        Some(format!("{}:{l}", relative(&f.to_string_lossy(), root)))
    }

    fn line(&self, root: &Path) -> String {
        let how = if self.error { "error" } else { "warning" };
        match self.at(root) {
            Some(at) => format!("{at}: {how}: {}", self.text),
            None => format!("{how}: {}", self.text),
        }
    }
}

impl Shared {
    /// What a browser is told when something changed.
    fn told(&self, st: &State) -> Json {
        let pages = (st.doc.pages.iter())
            .map(|p| {
                Json::Arr(vec![
                    Json::Num(p.w),
                    Json::Num(p.h),
                    s(p.looks.as_str()),
                    Json::Int(p.sent as i64),
                ])
            })
            .collect();
        let root = &self.project.root;
        let messages = (st.messages.iter().take(500))
            .map(|m| {
                obj([
                    ("error", Json::Bool(m.error)),
                    ("fit", Json::Bool(m.fit)),
                    ("text", s(m.text.as_str())),
                    ("detail", s(m.detail.as_str())),
                    ("at", m.at(root).map_or(Json::Null, s)),
                ])
            })
            .collect();
        obj([
            ("version", Json::Int(st.version as i64)),
            ("pages", Json::Arr(pages)),
            ("messages", Json::Arr(messages)),
            ("old", Json::Bool(st.old)),
            ("ms", Json::Int(st.took.as_millis() as i64)),
            (
                "edited",
                st.edited.map_or(Json::Null, |(p, x, y)| {
                    Json::Arr(vec![Json::Int(p as i64), Json::Num(x), Json::Num(y)])
                }),
            ),
        ])
    }

    fn answer(&self, mut c: TcpStream) {
        let _ = c.set_nodelay(true);
        let Some(r) = http::Request::read(&mut c) else {
            return;
        };
        let mut no = |status: &str, why: &str| {
            http::reply(
                &mut c,
                status,
                "text/plain; charset=utf-8",
                "",
                why.as_bytes(),
            )
        };
        if !r.for_this_computer() {
            return no("403 Forbidden", "This preview is for this computer only.\n");
        }
        let mut parts = r.path[1..].split('/');
        if !http::same(parts.next().unwrap_or(""), &self.key) {
            let why = "Not here: use the whole address that flashtex preview printed.\n";
            return no("404 Not Found", why);
        }
        let parts: Vec<&str> = parts.collect();
        let page = |at: usize| parts.get(at).and_then(|p| p.parse::<usize>().ok());
        let json = "application/json";
        match (&*r.method, parts.as_slice()) {
            ("GET", [""]) => {
                let nonce = http::secret();
                let title = escaped(&self.project.main);
                let body = PAGE.replace("{NONCE}", &nonce).replace("{TITLE}", &title);
                let policy = format!(
                    "Content-Security-Policy: default-src 'none'; img-src 'self' data:; \
                     connect-src 'self'; style-src 'nonce-{nonce}'; script-src 'nonce-{nonce}'; \
                     base-uri 'none'; form-action 'none'\r\n"
                );
                let kind = "text/html; charset=utf-8";
                http::reply(&mut c, "200 OK", kind, &policy, body.as_bytes());
            }
            ("GET", ["news"]) => self.stream(c),
            ("GET", ["page", _, looks]) => match page(1).and_then(|n| self.draw(n, looks)) {
                Some(d) => {
                    let policy = "Content-Security-Policy: default-src 'none'; img-src data:; \
                                  style-src 'unsafe-inline'; sandbox\r\n";
                    let body = d.svg.as_bytes();
                    http::reply(&mut c, "200 OK", "image/svg+xml", policy, body);
                }
                None => no("410 Gone", "That page has changed.\n"),
            },
            ("GET", ["over", _, looks]) => {
                let over = page(1).and_then(|n| {
                    let d = self.draw(n, looks)?;
                    self.state().doc.over(n, &d.rows)
                });
                match over {
                    Some(j) => http::reply(&mut c, "200 OK", json, "", j.to_string().as_bytes()),
                    None => no("410 Gone", "That page has changed.\n"),
                }
            }
            ("GET", ["link", ..]) => {
                let to = (page(1).zip(page(2))).and_then(|(p, n)| self.state().doc.target(p, n));
                let to = to.map_or(Json::Null, |(p, y)| {
                    Json::Arr(vec![Json::Int(p as i64), Json::Num(y)])
                });
                http::reply(&mut c, "200 OK", json, "", to.to_string().as_bytes());
            }
            ("POST", ["source", ..]) => {
                let place = page(1)
                    .zip(r.number("x").zip(r.number("y")))
                    .and_then(|(p, (x, y))| self.state().doc.typed(p, x, y))
                    .map(|(f, l, c)| (f, l, c.map(usize::from)));
                self.source(c, place);
            }
            ("POST", ["message", ..]) => {
                let place = page(1).and_then(|n| {
                    let st = self.state();
                    st.messages.get(n).and_then(|m| m.place.clone())
                });
                self.source(c, place);
            }
            ("GET", ["pdf"]) => {
                let (to, made) = channel();
                let asked = self
                    .jobs
                    .lock()
                    .is_ok_and(|j| j.send(Job::Export(to)).is_ok());
                let made = if asked { made.recv().ok() } else { None };
                match made.unwrap_or_else(|| Err("the preview is ending".into())) {
                    Ok(pdf) => {
                        let name: String = (self.project.jobname().chars())
                            .map(|c| {
                                if c.is_ascii_alphanumeric() || "-_. ".contains(c) {
                                    c
                                } else {
                                    '_'
                                }
                            })
                            .collect();
                        let more =
                            format!("Content-Disposition: attachment; filename=\"{name}.pdf\"\r\n");
                        http::reply(&mut c, "200 OK", "application/pdf", &more, &pdf);
                    }
                    Err(e) => no("500 Internal Server Error", &format!("No PDF: {e}\n")),
                }
            }
            _ => no("404 Not Found", "Not here.\n"),
        }
    }

    /// Page `n` as it looks in the document shown now; `None` when that is
    /// no longer `looks`.
    fn draw(&self, n: usize, looks: &str) -> Option<Arc<svg::Drawn>> {
        let find = |drawn: &[(String, Arc<svg::Drawn>)]| {
            drawn
                .iter()
                .find(|(k, _)| k == looks)
                .map(|(_, d)| d.clone())
        };
        let lock = || self.drawn.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = find(&lock()) {
            return Some(d);
        }
        let pdf = {
            let st = self.state();
            if st.doc.pages.get(n)?.looks != looks {
                return None;
            }
            st.doc.pdf.clone()?
        };
        // (a PDF figure may be anything: one that cannot be drawn is not
        // the preview's end)
        let d = catch_unwind(AssertUnwindSafe(|| svg::draw(&pdf.pages()[n]))).ok()?;
        let d = Arc::new(d);
        let mut drawn = lock();
        if drawn.len() >= 48 {
            drawn.remove(0);
        }
        drawn.push((looks.to_string(), d.clone()));
        Some(d)
    }

    /// Tells a browser each change, until it goes (server-sent events).
    fn stream(&self, mut c: TcpStream) {
        if self.clients.fetch_add(1, Ordering::SeqCst) < 32 {
            let _ = c.set_write_timeout(Some(Duration::from_secs(30)));
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                        Cache-Control: no-store\r\nConnection: close\r\n\r\n";
            let _ = c
                .write_all(head.as_bytes())
                .and_then(|()| self.tell(&mut c));
        }
        self.clients.fetch_sub(1, Ordering::SeqCst);
    }

    fn tell(&self, c: &mut TcpStream) -> std::io::Result<()> {
        let mut knows: (Option<u64>, Option<Option<String>>) = (None, None);
        loop {
            let mut news = String::new();
            {
                let mut st = self.state();
                if knows.0 == Some(st.version) && knows.1.as_ref() == Some(&st.busy) {
                    let wait = Duration::from_secs(10);
                    st = match self.news.wait_timeout(st, wait) {
                        Ok((st, _)) => st,
                        Err(e) => e.into_inner().0,
                    };
                }
                if knows.1.as_ref() != Some(&st.busy) {
                    let how = st.busy.as_deref().map_or(Json::Null, s);
                    news.push_str(&format!("event: busy\ndata: {how}\n\n"));
                    knows.1 = Some(st.busy.clone());
                }
                if knows.0 != Some(st.version) {
                    news.push_str(&format!("event: shown\ndata: {}\n\n", self.told(&st)));
                    knows.0 = Some(st.version);
                }
            }
            if news.is_empty() {
                // (so that a browser that went is noticed)
                news.push_str(": still here\n\n");
            }
            c.write_all(news.as_bytes())?;
        }
    }

    /// Says where something was typed, and opens it in the editor.
    fn source(&self, mut c: TcpStream, place: Option<(PathBuf, u32, Option<usize>)>) {
        let said = place.map_or(Json::Null, |(file, line, column)| {
            let file = if file.is_absolute() {
                file
            } else {
                self.project.root.join(file)
            };
            let text = files::text(&file).unwrap_or_default();
            let text = text.lines().nth(line as usize - 1).unwrap_or_default();
            // (editors count letters, TeX bytes)
            let column =
                column.map(|n| 1 + text.char_indices().take_while(|(i, _)| *i < n).count());
            let opened = match &self.editor {
                Some(e) => match e.open(&file, line, column.unwrap_or(1)) {
                    Ok(()) => s(e.name.as_str()),
                    Err(why) => {
                        eprintln!("flashtex: {}: {why}", e.name);
                        Json::Null
                    }
                },
                None => Json::Null,
            };
            let text: String = text.trim().chars().take(160).collect();
            obj([
                (
                    "file",
                    s(relative(&file.to_string_lossy(), &self.project.root)),
                ),
                ("line", Json::Int(line as i64)),
                ("text", s(text)),
                ("opened", opened),
            ])
        });
        http::reply(
            &mut c,
            "200 OK",
            "application/json",
            "",
            said.to_string().as_bytes(),
        );
    }
}

fn escaped(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The command that shows a line of a file.
#[derive(Debug, PartialEq)]
struct Editor {
    name: String,
    /// The program and its arguments, `{file}`, `{line}` and `{column}` in them.
    words: Vec<String>,
}

impl Editor {
    /// `--editor`, else VS Code (or one made from it) when this runs in its
    /// terminal; `none` for no editor.
    fn choose(asked: Option<&str>) -> Result<Option<Editor>, String> {
        let Some(asked) = asked else {
            let inside = std::env::var("TERM_PROGRAM").is_ok_and(|t| t == "vscode");
            return Ok(["cursor", "windsurf", "code", "codium"]
                .into_iter()
                .filter(|_| inside)
                .find(|e| on_path(e))
                .and_then(Editor::of));
        };
        if asked == "none" {
            return Ok(None);
        }
        let e = Editor::of(asked).ok_or("--editor needs a command")?;
        Ok(Some(e))
    }

    fn of(command: &str) -> Option<Editor> {
        let mut words: Vec<String> = command.split_whitespace().map(String::from).collect();
        let name = Path::new(words.first()?)
            .file_stem()?
            .to_string_lossy()
            .into_owned();
        if !words.iter().any(|w| w.contains("{file}")) {
            let how: &[&str] = match name.as_str() {
                "code" | "code-insiders" | "codium" | "cursor" | "windsurf" => {
                    &["--goto", "{file}:{line}:{column}"]
                }
                "subl" | "zed" | "zeditor" => &["{file}:{line}:{column}"],
                "emacsclient" => &["-n", "+{line}:{column}", "{file}"],
                "gvim" | "mvim" => &["--remote-silent", "+{line}", "{file}"],
                "kate" => &["--line", "{line}", "--column", "{column}", "{file}"],
                "idea" | "pycharm" | "webstorm" | "clion" => &["--line", "{line}", "{file}"],
                "texstudio" => &["--line", "{line}:{column}", "{file}"],
                _ => &["+{line}", "{file}"],
            };
            words.extend(how.iter().map(|w| w.to_string()));
        }
        Some(Editor { name, words })
    }

    fn filled(&self, file: &Path, line: u32, column: usize) -> Vec<String> {
        // (`{file}` last: a file's name is never read as a template)
        (self.words.iter())
            .map(|w| {
                w.replace("{line}", &line.to_string())
                    .replace("{column}", &column.to_string())
                    .replace("{file}", &file.to_string_lossy())
            })
            .collect()
    }

    /// Starts it, without a shell.
    fn open(&self, file: &Path, line: u32, column: usize) -> std::io::Result<()> {
        let words = self.filled(file, line, column);
        let start = |program: &str| {
            Command::new(program)
                .args(&words[1..])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        };
        // (Windows' `code` is a batch file, which a bare name does not find)
        let started = start(&words[0]);
        let mut child = match started {
            Err(_) if cfg!(windows) => start(&format!("{}.cmd", words[0]))?,
            other => other?,
        };
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

fn on_path(program: &str) -> bool {
    let ends: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| {
            ends.iter()
                .any(|e| d.join(format!("{program}{e}")).is_file())
        })
    })
}

fn open_browser(url: &str) {
    let (program, before): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let started = Command::new(program)
        .args(before)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => {
            eprintln!("flashtex: could not open a browser ({program}: {e}); open the address above")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn options_are_its_own_and_the_builds() {
        let o = options(&words("--open --port 8000 paper --no-tools --editor code")).unwrap();
        assert!(o.open && o.port == 8000 && !o.build.tools);
        assert_eq!(o.build.target, Some("paper".into()));
        assert_eq!(o.editor.as_deref(), Some("code"));
        for bad in [
            "-o x.pdf",
            "--port",
            "--port 70000",
            "--editor",
            "--what",
            "--json",
        ] {
            assert!(options(&words(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_editor_is_given_the_place() {
        let f = Path::new("/p/a {line} b.tex");
        let open = |c: &str| Editor::of(c).unwrap().filled(f, 12, 3);
        assert_eq!(open("code"), ["code", "--goto", "/p/a {line} b.tex:12:3"]);
        assert_eq!(
            open("/usr/bin/subl"),
            ["/usr/bin/subl", "/p/a {line} b.tex:12:3"]
        );
        assert_eq!(open("vi"), ["vi", "+12", "/p/a {line} b.tex"]);
        assert_eq!(
            open("my-open -l {line} {file}"),
            ["my-open", "-l", "12", "/p/a {line} b.tex"]
        );
        assert!(Editor::of("  ").is_none());
        assert_eq!(Editor::choose(Some("none")), Ok(None));
    }

    #[test]
    fn a_name_is_text_in_the_page() {
        assert_eq!(escaped("<b>&\"x"), "&lt;b&gt;&amp;&quot;x");
        // (nothing from anywhere else: the page is all there is)
        assert!(!PAGE.contains("https://") && PAGE.matches("http://").count() == 1);
    }
}
