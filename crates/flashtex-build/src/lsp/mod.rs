//! `flashtex lsp`: the engine in any editor that speaks the Language Server
//! Protocol, over stdin and stdout.
//!
//! ```text
//! flashtex lsp [--preview] [--port N] [--no-tools] [--host PATH] [--mode classic|unicode]
//! ```
//!
//! - What is typed is typeset as it is typed, saved or not, by one warm host
//!   a document (`crate::preview`): TeX's own errors and warnings are the
//!   editor's diagnostics.
//! - The same pages are the live preview (`flashtex.preview`, or
//!   `--preview`), which follows the typing. A double click in it goes to the
//!   place in the editor, `flashtex.showInPreview` the other way.
//! - Labels, citation keys, commands, environments, packages and files are
//!   completed; labels and keys are found and renamed across the project
//!   (`index.rs`, `words.rs`). What a message is about can often be put
//!   right by itself (`fixes.rs`).
//! - What `flashtex proofread` finds in the text is told while it is written
//!   (`notes.rs`).
//! - What references and citations print is shown after them (`numbers.rs`).
//!
//! TeX reads a mirror of the project (`mirror.rs`): nothing is written into
//! the project but by `flashtex.build`, which writes the PDF, and
//! `flashtex.export` (`export.rs`).

mod export;
mod fixes;
mod folds;
pub(crate) mod index;
pub(crate) mod mirror;
mod notes;
pub(crate) mod numbers;
mod rpc;
mod text;
pub(crate) mod words;

use crate::bib::layout;
use crate::count::{grouped, scan, with_inside};
use crate::pack::strip::Rules;
use crate::preview::{self, files, Job, Live, Message, Options, Shared};
use crate::{declares_class, fmt, leftovers, usage, Opts, Project, WorkDir};
use export::{Exports, Kind as ExportKind};
use flashtex_display_list::json::{obj, s, Json};
use flashtex_project_index::{Category, Symbol};
use index::{Index, Kind, Part};
use mirror::Mirror;
use rpc::Out;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;
use text::Lines;
use words::Want;

/// How long nothing was typed before the messages are said: while a word is
/// half typed they are about the half.
const CALM: Duration = Duration::from_millis(250);
/// This many documents are kept warm.
const WARM: usize = 2;

pub fn run(args: &[String]) -> ExitCode {
    let mut o = Options::default();
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--preview" => o.open = true,
            // (what editors' clients add by themselves)
            "--stdio" => {}
            "--port" => match it.next().and_then(|n| n.parse().ok()) {
                Some(n) => o.port = n,
                None => return usage("--port needs a number up to 65535"),
            },
            "-o" | "--output" | "--json" | "--interval" => {
                return usage(&format!("lsp takes no {a}"));
            }
            _ => rest.push(a.clone()),
        }
    }
    o.build = match Opts::parse(&rest) {
        Ok(b) if b.target.is_none() => b,
        Ok(_) => return usage("lsp takes no file: the editor says which are open"),
        Err(e) => return usage(&e),
    };
    o.build.quiet = true;
    let out = Out::new(Box::new(std::io::stdout()));
    let mut server = Server::new(o, out);
    let mut input = std::io::stdin().lock();
    let mut asked_to_end = false;
    while let Some(m) = rpc::read(&mut input) {
        match m.str_field("method") {
            Some("exit") => break,
            Some("shutdown") => {
                asked_to_end = true;
                if let Some(id) = m.get("id") {
                    server.out.answer(id, Json::Null);
                }
            }
            _ => server.take(&m),
        }
    }
    server.end();
    leftovers::clean_up();
    ExitCode::from(!asked_to_end as u8)
}

/// A file open in the editor.
struct Open {
    text: String,
}

/// The names the editor gave the files it opened.
type Uris = Arc<Mutex<BTreeMap<PathBuf, String>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A document and its folder.
struct Work {
    /// The main file; `None` where there is none to be found: then nothing is
    /// typeset, but names are still completed.
    main: Option<PathBuf>,
    index: Index,
    typeset: Option<Typeset>,
}

struct Typeset {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    /// The preview's address, once there is one.
    url: Option<String>,
}

struct Server {
    options: Options,
    out: Out,
    open: BTreeMap<PathBuf, Open>,
    uris: Uris,
    /// The one used last is last.
    works: Vec<Work>,
    folders: Vec<PathBuf>,
    /// What the editor can do.
    snippets: bool,
    show: bool,
    nested: bool,
    /// It takes a fix whole, not only a command for one.
    fixes: bool,
    /// It shows a picture in what it shows of a place (`pictures`).
    pictures: bool,
    /// What `flashtex proofread` finds is told too (`notes.rs`).
    proofread: bool,
    /// What references print is shown after them (`numbers.rs`); and the
    /// editor can be told that it changed.
    numbers: bool,
    /// The editor has a command that installs packages.
    installs: bool,
    refresh: bool,
    exports: Exports,
}

/// An answer, or why there is none.
type Answer = Result<Json, String>;

impl Server {
    fn new(options: Options, out: Out) -> Server {
        Server {
            options,
            out,
            open: BTreeMap::new(),
            uris: Uris::default(),
            works: Vec::new(),
            folders: Vec::new(),
            snippets: false,
            show: false,
            nested: false,
            fixes: false,
            pictures: false,
            proofread: true,
            numbers: true,
            installs: false,
            refresh: false,
            exports: Exports::default(),
        }
    }

    fn take(&mut self, m: &Json) {
        let Some(method) = m.str_field("method") else {
            return; // (an answer to something asked: nothing hangs on it)
        };
        let none = Json::Null;
        let p = m.get("params").unwrap_or(&none);
        let Some(id) = m.get("id") else {
            if let ("$/cancelRequest", Some(id)) = (method, p.get("id")) {
                return self.exports.stop(id);
            }
            return self.told(method, p);
        };
        if (method, p.str_field("command")) == ("workspace/executeCommand", Some("flashtex.export"))
        {
            // (answered when it is made)
            if let Err(why) = self.export(id, p) {
                self.out.refuse(id, -32803, &why);
            }
            return;
        }
        let done = match method {
            "initialize" => Ok(self.initialize(p)),
            "textDocument/completion" => self.at(p, Server::complete),
            "completionItem/resolve" => Ok(p.clone()),
            "textDocument/hover" => self.at(p, Server::hover),
            "textDocument/definition" => self.at(p, Server::definition),
            "textDocument/references" => {
                let own = p
                    .get("context")
                    .and_then(|c| c.get("includeDeclaration")?.as_bool());
                self.at(p, |v, w, n, at| v.references(w, n, at, own != Some(false)))
            }
            "textDocument/documentHighlight" => self.at(p, Server::highlights),
            "textDocument/prepareRename" => self.at(p, Server::renameable),
            "textDocument/rename" => {
                let to = p.str_field("newName").unwrap_or("").to_string();
                self.at(p, |v, w, n, at| v.rename(w, n, at, &to))
            }
            "textDocument/codeAction" => {
                // (a list of messages, and no one place)
                let q = p.get("range").and_then(|r| r.get("start"));
                let p = obj([
                    (
                        "textDocument",
                        p.get("textDocument").cloned().unwrap_or(Json::Null),
                    ),
                    ("position", q.cloned().unwrap_or(Json::Null)),
                    ("context", p.get("context").cloned().unwrap_or(Json::Null)),
                ]);
                self.at(&p, |v, w, n, _| v.fixes(w, n, &p))
            }
            "textDocument/formatting" | "textDocument/rangeFormatting" => self.format(p),
            "textDocument/documentSymbol" => self.outline(p),
            "textDocument/foldingRange" => self.folds(p),
            "textDocument/documentLink" => self.links(p),
            "textDocument/inlayHint" => self.hints(p),
            "workspace/symbol" => Ok(self.find(p.str_field("query").unwrap_or(""))),
            "workspace/executeCommand" => self.command(p),
            _ => {
                return self
                    .out
                    .refuse(id, -32601, &format!("{method}: not done here"))
            }
        };
        match done {
            Ok(j) => self.out.answer(id, j),
            Err(why) => self.out.refuse(id, -32803, &why),
        }
    }

    fn initialize(&mut self, p: &Json) -> Json {
        let can = |path: &[&str]| {
            let c = path
                .iter()
                .try_fold(p.get("capabilities")?, |j, k| j.get(k))?;
            c.as_bool()
        };
        let document = "textDocument";
        self.snippets =
            can(&[document, "completion", "completionItem", "snippetSupport"]) == Some(true);
        self.show = can(&["window", "showDocument", "support"]) == Some(true);
        self.refresh = can(&["workspace", "inlayHint", "refreshSupport"]) == Some(true);
        self.nested = can(&[
            document,
            "documentSymbol",
            "hierarchicalDocumentSymbolSupport",
        ]) == Some(true);
        let literal = [
            "capabilities",
            document,
            "codeAction",
            "codeActionLiteralSupport",
        ];
        self.fixes = (literal.iter()).try_fold(p, |j, k| j.get(k)).is_some();
        let folders = p
            .get("workspaceFolders")
            .and_then(Json::as_array)
            .unwrap_or_default();
        let folders = folders.iter().filter_map(|f| f.str_field("uri"));
        self.folders = (folders.chain(p.str_field("rootUri")))
            .filter_map(|u| real(&text::path(u)?))
            .collect();
        if let Some(o) = p.get("initializationOptions") {
            let on = |k| o.get(k).and_then(Json::as_bool);
            self.options.open |= on("preview") == Some(true);
            self.options.build.tools &= on("tools") != Some(false);
            self.pictures = on("pictures") == Some(true);
            self.proofread = on("proofread") != Some(false);
            self.numbers = on("numbers") != Some(false);
            self.installs = on("installs") == Some(true);
            if let Some(m) = o.str_field("mode") {
                self.options.build.mode = Some(m.into());
            }
        }
        let yes = || Json::Bool(true);
        let list = |l: &[&str]| Json::Arr(l.iter().map(|t| s(*t)).collect());
        let can = obj([
            (
                "textDocumentSync",
                obj([("openClose", yes()), ("change", Json::Int(2))]),
            ),
            (
                "completionProvider",
                obj([("triggerCharacters", list(&["\\", "{", ",", "/"]))]),
            ),
            ("hoverProvider", yes()),
            ("definitionProvider", yes()),
            ("referencesProvider", yes()),
            ("documentHighlightProvider", yes()),
            (
                "codeActionProvider",
                obj([("codeActionKinds", list(&["quickfix"]))]),
            ),
            ("documentSymbolProvider", yes()),
            ("foldingRangeProvider", yes()),
            ("documentLinkProvider", obj([])),
            ("documentFormattingProvider", yes()),
            ("documentRangeFormattingProvider", yes()),
            ("inlayHintProvider", Json::Bool(self.numbers)),
            ("workspaceSymbolProvider", yes()),
            ("renameProvider", obj([("prepareProvider", yes())])),
            (
                "executeCommandProvider",
                obj([(
                    "commands",
                    list(&[
                        "flashtex.preview",
                        "flashtex.showInPreview",
                        "flashtex.build",
                        "flashtex.export",
                    ]),
                )]),
            ),
        ]);
        let me = obj([
            ("name", s("flashtex")),
            ("version", s(crate::licenses::version())),
        ]);
        obj([("capabilities", can), ("serverInfo", me)])
    }

    fn told(&mut self, method: &str, p: &Json) {
        let document = p.get("textDocument");
        let uri = document.and_then(|d| d.str_field("uri"));
        let Some((uri, path)) = uri.and_then(|u| Some((u, named(u)?))) else {
            return;
        };
        match method {
            "textDocument/didOpen" => {
                let t = document.and_then(|d| d.str_field("text")).unwrap_or("");
                lock(&self.uris).insert(path.clone(), uri.to_string());
                self.open.insert(
                    path.clone(),
                    Open {
                        text: t.to_string(),
                    },
                );
                self.work(&path);
                self.typed(&path, None);
            }
            "textDocument/didChange" => {
                let Some(open) = self.open.get_mut(&path) else {
                    return;
                };
                let was = open.text.clone();
                let mut end = None;
                let changes = p.get("contentChanges").and_then(Json::as_array);
                for c in changes.unwrap_or_default() {
                    end = text::change(&mut open.text, c);
                }
                let place = match end {
                    Some(e) => Some(byte_place(&open.text, e)),
                    None => files::edited(&was, &open.text),
                };
                self.typed(&path, place);
            }
            "textDocument/didClose" => {
                self.open.remove(&path);
                lock(&self.uris).remove(&path);
                for w in &mut self.works {
                    w.index.closed(&path);
                    if let Some(t) = &w.typeset {
                        t.typed(&path, None, None);
                    }
                }
                let open = &self.open;
                let idle = |w: &Work| {
                    let shown = w.typeset.as_ref().is_some_and(|t| t.url.is_some());
                    !shown && !open.keys().any(|p| w.index.has(p))
                };
                let (idle, rest) = std::mem::take(&mut self.works).into_iter().partition(idle);
                self.works = rest;
                Vec::into_iter(idle).for_each(Work::end);
            }
            _ => {}
        }
    }

    /// Has the documents that `path` is of typeset as it is now.
    fn typed(&self, path: &Path, place: Option<(u32, usize)>) {
        let Some(open) = self.open.get(path) else {
            return;
        };
        for w in &self.works {
            if let Some(t) = &w.typeset {
                if w.index.has(path) {
                    t.typed(path, Some(&open.text), place);
                }
            }
        }
    }

    /// The document `path` is of, begun when it is new; it is last then.
    fn work(&mut self, path: &Path) {
        let main = self.main_of(path);
        let is = |w: &Work| match &main {
            Some(m) => w.main.as_ref() == Some(m),
            None => w.index.has(path),
        };
        if let Some(i) = self.works.iter().position(is) {
            let w = self.works.remove(i);
            self.works.push(w);
            return;
        }
        // (one that had no main file until now)
        self.works
            .retain(|w| w.main.is_some() || !w.index.has(path));
        while self.works.len() >= WARM {
            self.works.remove(0).end();
        }
        let folder = main
            .as_deref()
            .unwrap_or(path)
            .parent()
            .unwrap_or(path)
            .to_path_buf();
        let own = main
            .as_ref()
            .map_or_else(PathBuf::new, |m| m.with_extension("pdf"));
        let mut index = Index::new(&folder, &own);
        index.follow(self.open.iter().map(|(p, o)| (&**p, &*o.text)));
        let typeset = main.as_ref().and_then(|m| {
            self.typeset(m, &index)
                .inspect_err(|e| self.out.say(1, &format!("FlashTeX: {e}")))
                .ok()
        });
        self.works.push(Work {
            main,
            index,
            typeset,
        });
        if self.options.open {
            let _ = self.preview(path, true);
        }
    }

    /// The main file of the document `path` is of.
    fn main_of(&self, path: &Path) -> Option<PathBuf> {
        let read = |p: &Path| match self.open.get(p) {
            Some(o) => Some(o.text.clone()),
            None => files::text(p),
        };
        let t = read(path)?;
        // `% !TEX root = ../main.tex`
        for line in t.lines().take(20) {
            let l = line.trim_start_matches(['%', ' ', '\t']);
            let l = l.strip_prefix("!TEX").or_else(|| l.strip_prefix("!TeX"));
            let root = l.and_then(|l| l.trim_start().strip_prefix("root"));
            if let Some(root) = root.and_then(|r| r.trim_start().strip_prefix('=')) {
                let main = real(&path.parent()?.join(root.trim()));
                if let Some(m) = main.filter(|m| m.is_file()) {
                    return Some(m);
                }
            }
        }
        let tex = |p: &Path| p.extension().is_some_and(|e| e == "tex" || e == "ltx");
        if tex(path) && declares_class(&t) {
            return Some(path.to_path_buf());
        }
        // One that is typeset already, else the nearest folder's.
        let of = |w: &&Work| w.typeset.is_some() && w.index.has(path);
        if let Some(w) = self.works.iter().rev().find(of) {
            return w.main.clone();
        }
        let stem = path.file_stem()?.to_string_lossy().into_owned();
        let within = self.folders.iter().find(|f| path.starts_with(f));
        for (up, folder) in path.ancestors().skip(1).enumerate() {
            if up > index::ABOVE {
                break;
            }
            // (above what the editor has open, only one that reads this)
            let above = within.is_some_and(|w| !folder.starts_with(w));
            let mut mains: Vec<(PathBuf, String)> = (std::fs::read_dir(folder).into_iter())
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| tex(p))
                .filter_map(|p| read(&p).map(|t| (p, t)))
                .filter(|(_, t)| declares_class(t))
                .collect();
            mains.sort();
            let reads = |(_, t): &&(PathBuf, String)| {
                t.match_indices(&stem)
                    .any(|(i, _)| t[..i].ends_with(['{', '/', ',', ' ']))
            };
            let named = |(p, _): &&(PathBuf, String)| p.file_stem().is_some_and(|s| s == "main");
            let main = match mains.as_slice() {
                [one] if !above => Some(one),
                many => (many.iter().find(reads)).or(many.iter().find(named).filter(|_| !above)),
            };
            if let Some((p, _)) = main {
                return Some(p.clone());
            }
        }
        None
    }

    fn typeset(&self, main: &Path, index: &Index) -> Result<Typeset, String> {
        let project = Project::resolve(Some(main))?;
        let own = project.target(None);
        let folder = WorkDir::new()?;
        let base = std::fs::canonicalize(&folder.0).map_err(|e| e.to_string())?;
        // (`{../../shared/macros}`: two folders up)
        let up = (index.sources())
            .flat_map(|(_, t)| t.match_indices("{../").map(|(i, _)| &t[i + 1..]))
            .map(|t| {
                (0..index::ABOVE)
                    .take_while(|n| t[n * 3..].starts_with("../"))
                    .count()
            })
            .max();
        let mut mirror = Mirror::new(main, up.unwrap_or(0), crate::simplified(base))
            .map_err(|e| format!("no mirror of the project: {e}"))?;
        for (p, o) in &self.open {
            if index.has(p) {
                mirror.put(p, &o.text).map_err(|e| e.to_string())?;
            }
        }
        let live = Live {
            mirror: Mutex::new(mirror),
            typed: Mutex::default(),
            changes: Default::default(),
        };
        let (shared, todo) = Shared::new(project, self.opener(), Some(live));
        let options = Options {
            build: self.options.build.clone(),
            ..Options::default()
        };
        let mut threads = Vec::new();
        let (sh, out) = (shared.clone(), self.out.clone());
        threads.push(std::thread::spawn(move || {
            let _folder = folder;
            if let Err(e) = preview::typesetter(&options, &sh, &todo) {
                out.say(1, &format!("FlashTeX: {e}"));
            }
        }));
        let (sh, seen) = (shared.clone(), files::scan(&index.root, &own));
        std::thread::spawn(move || preview::watch(&sh, &own, seen));
        let (sh, out, uris) = (shared.clone(), self.out.clone(), self.uris.clone());
        let main = main.to_path_buf();
        let (proofread, refresh) = (self.proofread, self.numbers && self.refresh);
        threads.push(std::thread::spawn(move || {
            report(&sh, &main, &out, &uris, proofread, refresh)
        }));
        Ok(Typeset {
            shared,
            threads,
            url: None,
        })
    }

    /// Shows a place in the editor, for a double click in the preview.
    fn opener(&self) -> preview::Opener {
        if !self.show {
            return preview::opener(preview::Editor::choose(None).ok().flatten());
        }
        let (out, uris) = (self.out.clone(), self.uris.clone());
        Box::new(move |file, line, letter| {
            let t = files::text(file).unwrap_or_default();
            let line = line as usize - 1;
            let start = text::line_start(&t, line);
            let before: String = text::line_at(&t, start).chars().take(letter - 1).collect();
            let at = text::position((line, before.encode_utf16().count()));
            let params = obj([
                ("uri", s(uri_of(&uris, file))),
                ("takeFocus", Json::Bool(true)),
                ("selection", obj([("start", at.clone()), ("end", at)])),
            ]);
            out.ask("window/showDocument", params);
            Some("the editor".into())
        })
    }

    /// Does `what` for a request about a place in a file.
    fn at(&mut self, p: &Json, what: impl Fn(&Server, &Work, &str, usize) -> Answer) -> Answer {
        let uri = p.get("textDocument").and_then(|d| d.str_field("uri"));
        let path = uri.and_then(named).ok_or("no file")?;
        let Some(open) = self.open.get(&path) else {
            return Ok(Json::Null);
        };
        let at = p.get("position").and_then(|q| text::at(&open.text, q));
        let at = at.ok_or("no position")?;
        self.follow(&path);
        let Some(w) = self.works.last() else {
            return Ok(Json::Null);
        };
        match w.index.name(&path) {
            Some(n) if w.index.text(&n).is_some() => what(self, w, &n, at),
            _ => Ok(Json::Null),
        }
    }

    /// Makes the document `path` is of the last, its index as things are.
    fn follow(&mut self, path: &Path) {
        self.work(path);
        let open = self.open.iter().map(|(p, o)| (&**p, &*o.text));
        if let Some(w) = self.works.last_mut() {
            w.index.follow(open);
        }
    }

    fn complete(&self, w: &Work, name: &str, at: usize) -> Answer {
        let t = w.index.text(name).ok_or("no text")?;
        let Some((want, from)) = words::want(&t[..at]) else {
            return Ok(Json::Null);
        };
        let typed = t[from..at].to_string();
        let mut list = Items::new(self.snippets, text::range(t, from, at));
        // (the brace an editor closed by itself is not closed twice)
        let closed = t[at..].starts_with('}');
        match want {
            Want::Label => {
                let mut parts: BTreeMap<String, Vec<Part>> = BTreeMap::new();
                for (n, d) in w.index.defined(Category::Label) {
                    let t = w.index.text(&d.source.file).unwrap_or("");
                    let parts = parts
                        .entry(d.source.file)
                        .or_insert_with(|| index::outline(t));
                    let mut what = about(t, d.source.start_byte, parts).0;
                    if let Some(n) = self.number(w, &n) {
                        what = format!("{what} ({n})");
                    }
                    list.add(&n, 18, &what);
                }
            }
            Want::Citation => {
                for n in w.index.defined(Category::Citation).into_keys() {
                    let e = w.index.entry(&n);
                    let line = e.as_ref().map(index::Entry::line).unwrap_or_default();
                    let words = format!("{n} {line}");
                    list.add(&n, 18, &line).set("filterText", s(words));
                }
            }
            Want::Command => self.commands(w, t, at, &typed, &mut list),
            Want::Environment | Want::End => {
                let open = words::unclosed(&t[..from.saturating_sub(5)]);
                let has = words::packages(w.index.sources().map(|(_, t)| t));
                let mut names: BTreeSet<String> = w.index.environments();
                names.extend(
                    (words::all().iter())
                        .filter(|w| w.kind == b'e' && has.contains(w.source))
                        .map(|w| w.name.to_string()),
                );
                names.extend(open.map(String::from));
                for n in names {
                    let item = list.add(&n, 9, "");
                    if want == Want::End {
                        if open == Some(&n) {
                            item.set("sortText", s("!"))
                                .set("preselect", Json::Bool(true));
                        }
                    } else if self.snippets && needs_end(t, at, &n) {
                        let to = at + closed as usize;
                        let body = ["itemize", "enumerate"].contains(&&*n);
                        let body = if body { "\\\\item $0" } else { "$0" };
                        // (an editor indents a snippet's lines as the first)
                        let new = format!("{n}}}\n\t{body}\n\\\\end{{{n}}}");
                        item.set("insertTextFormat", Json::Int(2)).set(
                            "textEdit",
                            obj([("range", text::range(t, from, to)), ("newText", s(new))]),
                        );
                    }
                }
            }
            Want::Package => {
                for w in words::all().iter().filter(|w| w.kind == b'p') {
                    list.add(w.name, 9, "");
                }
                for f in w.index.files() {
                    if let Some(n) = f.strip_suffix(".sty") {
                        list.add(n, 17, &f);
                    }
                }
            }
            Want::Source | Want::Picture | Want::Bibliography => {
                let ends: &[&str] = match want {
                    Want::Source => &[".tex", ".tikz", ".ltx", ".pgf"],
                    Want::Bibliography => &[".bib"],
                    _ => &[".pdf", ".png", ".jpg", ".jpeg", ".eps", ".svg"],
                };
                for f in w.index.files() {
                    if f != name
                        && Some(w.index.path(&f)) != w.main
                        && ends.iter().any(|e| f.to_ascii_lowercase().ends_with(e))
                    {
                        // (as people write them: `\include` takes no `.tex`)
                        let short = f.strip_suffix(".tex").unwrap_or(&f);
                        list.add(short, 17, "");
                    }
                }
            }
        }
        Ok(list.done())
    }

    fn commands(&self, w: &Work, t: &str, at: usize, typed: &str, list: &mut Items) {
        let has = words::packages(w.index.sources().map(|(_, t)| t));
        // (what follows is already there: `\sec|{…}`)
        let bare = !t[at..].starts_with(['{', '[']);
        let mut told = BTreeSet::new();
        for (n, d) in w.index.defined(Category::Command) {
            if n != typed && n.starts_with(typed) {
                let line = w
                    .index
                    .text(&d.source.file)
                    .map(|t| line_of(t, d.source.start_byte));
                list.add(&n, 3, line.unwrap_or("").trim())
                    .set("sortText", s(format!("0{n}")));
                told.insert(n);
            }
        }
        let snippets = self.snippets && bare;
        if snippets && "begin".starts_with(typed) {
            list.add("begin", 15, "an environment")
                .set("insertTextFormat", Json::Int(2))
                .new_text("begin{$1}\n\t$0\n\\\\end{$1}");
            told.insert("begin".into());
        }
        for word in words::all() {
            if list.len() >= 300 {
                list.more = true;
                break;
            }
            let wanted =
                word.kind == b'c' && word.name.starts_with(typed) && has.contains(word.source);
            // (the rare ones only once they are looked for)
            if !wanted || word.rare && typed.len() < 3 || !told.insert(word.name.to_string()) {
                continue;
            }
            let from = if word.source == "latex" {
                ""
            } else {
                word.source
            };
            let arguments = word.arguments.trim_start_matches("{...}");
            let what = [word.glyph, arguments, from].join(" ");
            let item = list.add(word.name, if word.math { 21 } else { 3 }, what.trim());
            item.set(
                "sortText",
                s(format!("{}{}", 1 + word.rare as u8, word.name)),
            );
            if let Some(a) = words::snippet(word.arguments).filter(|_| snippets) {
                item.set("insertTextFormat", Json::Int(2))
                    .new_text(&format!("{}{a}", word.name));
            }
        }
        list.more |= typed.len() < 3;
    }

    /// What is at a place, in words and as it is typeset.
    fn hover(&self, w: &Work, name: &str, at: usize) -> Answer {
        let t = w.index.text(name).ok_or("no text")?;
        let sym = w.index.symbol_at(name, at);
        let mut told = sym.as_ref().and_then(|s| self.about(w, s));
        let mut range = sym.map(|s| (s.source.start_byte, s.source.end_byte));
        let formula = self.pictures.then(|| self.formula(w, name, at)).flatten();
        let picture = formula.or_else(|| self.figure(w, name, at));
        match (&mut told, &picture) {
            (None, Some((_, place))) => range = *place,
            // (what a reference is to: its picture says what its source does)
            (Some(t), Some((_, None))) => t.truncate(t.find("\n\n").unwrap_or(t.len())),
            _ => {}
        }
        let all: Vec<String> = told.into_iter().chain(picture.map(|p| p.0)).collect();
        let (false, Some((from, to))) = (all.is_empty(), range) else {
            return Ok(Json::Null);
        };
        let told = obj([("kind", s("markdown")), ("value", s(all.join("\n\n")))]);
        Ok(obj([
            ("contents", told),
            ("range", text::range(t, from, to)),
        ]))
    }

    /// The formula at a place, or the one that a reference there is to, as
    /// a picture; and where it is, when it is at the place.
    fn formula(&self, w: &Work, name: &str, at: usize) -> Option<(String, Option<(usize, usize)>)> {
        let shared = &w.typeset.as_ref()?.shared;
        let of = |file: &str, at: usize| {
            let t = w.index.text(file)?;
            let (from, to) = words::formula(t, at)?;
            let svg =
                shared.picture(&w.index.path(file), byte_place(t, from), byte_place(t, to))?;
            let picture = format!(
                "![](data:image/svg+xml;base64,{})",
                preview::base64(svg.as_bytes())
            );
            // (VS Code cuts what is longer)
            (picture.len() < 90_000).then_some((picture, (from, to)))
        };
        if let Some((p, place)) = of(name, at) {
            return Some((p, Some(place)));
        }
        let sym = w.index.symbol_at(name, at)?;
        if sym.kind.category() != Category::Label {
            return None;
        }
        let label = w.index.defined(Category::Label).remove(&sym.name)?;
        let (p, _) = of(&label.source.file, label.source.start_byte)?;
        Some((p, None))
    }

    /// What a name means.
    fn about(&self, w: &Work, sym: &Symbol) -> Option<String> {
        let defined = w.index.defined(sym.kind.category());
        let source = |d: &Symbol| {
            w.index
                .text(&d.source.file)
                .map(|t| (t, d.source.start_byte))
        };
        let found = defined.get(&sym.name).and_then(|d| Some((source(d)?, d)));
        Some(match (sym.kind.category(), found) {
            (Category::Label, Some(((t, i), d))) => {
                let (what, code) = about(t, i, &index::outline(t));
                let number = self.number(w, &sym.name);
                format!(
                    "{what} ({}{}, line {})\n\n{}",
                    number.map_or(String::new(), |n| format!("{n}; ")),
                    w.index.shown(&d.source.file),
                    text::place(t, i).0 + 1,
                    fenced(code)
                )
            }
            (Category::Label, None) => format!("No `\\label{{{}}}`.", sym.name),
            (Category::Citation, _) => match w.index.entry(&sym.name) {
                Some(e) => {
                    let place = if e.place.is_empty() {
                        String::new()
                    } else {
                        format!("*{}*, ", marked(&e.place))
                    };
                    let what = format!("{place}{} ({})", e.year, e.kind);
                    [
                        format!("**{}**", marked(&e.title)),
                        marked(&e.who.replace(" and ", ", ")),
                        what,
                    ]
                    .join("\n\n")
                }
                None => format!("No entry `{}` in the bibliography.", sym.name),
            },
            (Category::Command, Some(((t, i), d))) => {
                format!(
                    "{}\n\n{}, line {}",
                    fenced(line_of(t, i)),
                    w.index.shown(&d.source.file),
                    text::place(t, i).0 + 1
                )
            }
            (Category::Command, None) => {
                let has = words::packages(w.index.sources().map(|(_, t)| t));
                let mut named = words::all()
                    .iter()
                    .filter(|w| w.kind == b'c' && w.name == sym.name);
                let word = named
                    .clone()
                    .find(|w| has.contains(w.source))
                    .or(named.next())?;
                let from = match word.source {
                    "latex" => "LaTeX".to_string(),
                    p if has.contains(p) => format!("the package {p}"),
                    p => format!("needs `\\usepackage{{{p}}}`"),
                };
                let code = format!("\\{}{}", word.name, word.arguments);
                let glyph = if word.glyph.is_empty() {
                    String::new()
                } else {
                    format!("{} — ", word.glyph)
                };
                format!("{}\n\n{glyph}{from}", fenced(&code))
            }
        })
    }

    fn location(&self, w: &Work, name: &str, from: usize, to: usize) -> Json {
        let t = w.index.text(name).unwrap_or("");
        obj([
            ("uri", s(uri_of(&self.uris, &w.index.path(name)))),
            ("range", text::range(t, from, to)),
        ])
    }

    fn definition(&self, w: &Work, name: &str, at: usize) -> Answer {
        if let Some(sym) = w.index.symbol_at(name, at) {
            let found: Vec<Json> = (w.index.places(&sym).iter())
                .filter(|d| d.kind.is_definition())
                .map(|d| self.location(w, &d.source.file, d.source.start_byte, d.source.end_byte))
                .collect();
            if !found.is_empty() {
                return Ok(Json::Arr(found));
            }
        }
        // A file's name goes to the file.
        let t = w.index.text(name).ok_or("no text")?;
        let file = file_at(t, at).and_then(|(what, from, to)| self.file(w, what, &t[from..to]));
        Ok(file.map_or(Json::Null, |p| {
            obj([
                ("uri", s(uri_of(&self.uris, &p))),
                ("range", text::range("", 0, 0)),
            ])
        }))
    }

    /// The file that LaTeX would read for the name `written`.
    fn file(&self, w: &Work, what: Want, written: &str) -> Option<PathBuf> {
        let ends: &[&str] = match what {
            Want::Source => &["", ".tex"],
            Want::Bibliography => &["", ".bib"],
            Want::Package => &[".sty"],
            Want::Picture => &["", ".pdf", ".png", ".jpg", ".jpeg", ".eps"],
            _ => return None,
        };
        let mut dirs = vec![w.index.root.clone()];
        if what == Want::Picture {
            let more = w
                .index
                .sources()
                .flat_map(|(_, t)| words::graphics_paths(t));
            dirs.extend(more.map(|d| w.index.root.join(d)));
        }
        (dirs.iter())
            .flat_map(|d| ends.iter().map(move |e| d.join(format!("{written}{e}"))))
            .find_map(|p| real(&p).filter(|p| p.is_file()))
    }

    /// The names of files, to go to them.
    fn links(&mut self, p: &Json) -> Answer {
        let uri = p.get("textDocument").and_then(|d| d.str_field("uri"));
        let path = uri.and_then(named).ok_or("no file")?;
        self.follow(&path);
        let (Some(open), Some(w)) = (self.open.get(&path), self.works.last()) else {
            return Ok(Json::Null);
        };
        let t = Lines::of(&open.text);
        let link = |(what, from, to): (Want, usize, usize)| {
            let file = self.file(w, what, &open.text[from..to])?;
            Some(obj([
                ("range", t.range(from, to)),
                ("target", s(uri_of(&self.uris, &file))),
            ]))
        };
        let all = words::files(&open.text).into_iter().filter_map(link);
        Ok(Json::Arr(all.collect()))
    }

    /// The numbers that references, citations and labels print.
    fn hints(&mut self, p: &Json) -> Answer {
        let uri = p.get("textDocument").and_then(|d| d.str_field("uri"));
        let path = uri.and_then(named).ok_or("no file")?;
        self.follow(&path);
        let Some(w) = self.works.last() else {
            return Ok(Json::Null);
        };
        let (Some(typeset), Some(name)) = (&w.typeset, w.index.name(&path)) else {
            return Ok(Json::Null);
        };
        let t = w.index.text(&name).unwrap_or("");
        let place = |k| text::at(t, p.get("range")?.get(k)?);
        let (from, to) = (place("start").unwrap_or(0), place("end").unwrap_or(t.len()));
        let lines = Lines::of(t);
        let hints = typeset.shared.state().numbers.hints(&w.index, &name);
        let hint = |(at, shown): (usize, String)| {
            let place = lines.range(at, at).get("start").cloned();
            obj([
                ("position", place.unwrap_or(Json::Null)),
                ("label", s(shown)),
                ("paddingLeft", Json::Bool(true)),
            ])
        };
        let near = hints.into_iter().filter(|h| from <= h.0 && h.0 <= to);
        Ok(Json::Arr(near.map(hint).collect()))
    }

    /// What a label prints: `3, page 5`.
    fn number(&self, w: &Work, label: &str) -> Option<String> {
        let state = w.typeset.as_ref()?.shared.state();
        Some(match state.numbers.label(label)? {
            ("", "") => return None,
            ("", page) => format!("page {page}"),
            (number, "") => number.to_string(),
            (number, page) => format!("{number}, page {page}"),
        })
    }

    fn folds(&mut self, p: &Json) -> Answer {
        let uri = p.get("textDocument").and_then(|d| d.str_field("uri"));
        let Some(open) = uri.and_then(named).and_then(|p| self.open.get(&p)) else {
            return Ok(Json::Null);
        };
        let fold = |f: folds::Fold| {
            let mut o = vec![
                ("startLine".to_string(), Json::Int(f.from as i64)),
                ("endLine".to_string(), Json::Int(f.to as i64)),
            ];
            if f.comment {
                o.push(("kind".into(), s("comment")));
            }
            Json::Obj(o)
        };
        Ok(Json::Arr(
            folds::folds(&open.text).into_iter().map(fold).collect(),
        ))
    }

    /// The picture file named at a place, or the first one of the figure
    /// that a reference there is to: its size, and how it looks.
    fn figure(&self, w: &Work, name: &str, at: usize) -> Option<(String, Option<(usize, usize)>)> {
        let told = |t: &str, (_, from, to): (Want, usize, usize)| {
            let file = self.file(w, Want::Picture, &t[from..to])?;
            let look = preview::look(&file)?;
            let picture = match look.picture {
                Some(p) if self.pictures => format!("\n\n![]({p})"),
                _ => String::new(),
            };
            Some(format!("{}{picture}", look.size))
        };
        let t = w.index.text(name)?;
        if let Some(f) = file_at(t, at).filter(|f| f.0 == Want::Picture) {
            return Some((told(t, f)?, Some((f.1, f.2))));
        }
        let sym = (w.index.symbol_at(name, at)).filter(|s| s.kind.category() == Category::Label)?;
        let label = w.index.defined(Category::Label).remove(&sym.name)?;
        let (t, at) = (w.index.text(&label.source.file)?, label.source.start_byte);
        let (from, to) = float(&index::outline(t), at)?;
        let f = (words::files(t).into_iter())
            .find(|f| f.0 == Want::Picture && from <= f.1 && f.2 <= to)?;
        Some((told(t, f)?, None))
    }

    fn references(&self, w: &Work, name: &str, at: usize, own: bool) -> Answer {
        let Some(sym) = w.index.symbol_at(name, at) else {
            return Ok(Json::Null);
        };
        let places = w.index.places(&sym);
        Ok(Json::Arr(
            (places.iter())
                .filter(|d| own || !d.kind.is_definition())
                .map(|d| self.location(w, &d.source.file, d.source.start_byte, d.source.end_byte))
                .collect(),
        ))
    }

    fn highlights(&self, w: &Work, name: &str, at: usize) -> Answer {
        let t = w.index.text(name).ok_or("no text")?;
        let Some(sym) = w.index.symbol_at(name, at) else {
            return Ok(Json::Null);
        };
        let places = w.index.places(&sym);
        let here = places.iter().filter(|d| d.source.file == name);
        Ok(Json::Arr(
            here.map(|d| {
                obj([(
                    "range",
                    text::range(t, d.source.start_byte, d.source.end_byte),
                )])
            })
            .collect(),
        ))
    }

    fn renameable(&self, w: &Work, name: &str, at: usize) -> Answer {
        let t = w.index.text(name).ok_or("no text")?;
        let sym = w.index.symbol_at(name, at);
        Ok(
            match sym.filter(|s| s.kind.category() != Category::Command) {
                Some(s) => text::range(t, s.source.start_byte, s.source.end_byte),
                None => Json::Null,
            },
        )
    }

    fn rename(&self, w: &Work, name: &str, at: usize, to: &str) -> Answer {
        let sym = w
            .index
            .symbol_at(name, at)
            .ok_or("nothing here to rename")?;
        let mut edits: BTreeMap<String, Vec<Json>> = BTreeMap::new();
        for (file, from, end) in w.index.renamed(&sym, to)? {
            let t = w.index.text(&file).unwrap_or("");
            let edit = obj([("range", text::range(t, from, end)), ("newText", s(to))]);
            edits
                .entry(uri_of(&self.uris, &w.index.path(&file)))
                .or_default()
                .push(edit);
        }
        let edits = edits.into_iter().map(|(f, e)| (f, Json::Arr(e))).collect();
        Ok(obj([("changes", Json::Obj(edits))]))
    }

    /// What can be done about the messages the editor names.
    fn fixes(&self, w: &Work, name: &str, p: &Json) -> Answer {
        let t = w.index.text(name).ok_or("no text")?;
        let messages = p
            .get("context")
            .and_then(|c| c.get("diagnostics")?.as_array());
        let main = w.main.as_deref().and_then(|m| w.index.name(m));
        let mut out: Vec<(fixes::Fix, Json)> = Vec::new();
        for m in messages.unwrap_or_default().iter().filter(|_| self.fixes) {
            let place = |k| text::at(t, m.get("range")?.get(k)?);
            let (Some(from), Some(to)) = (place("start"), place("end")) else {
                continue;
            };
            let code = m.str_field("code").unwrap_or("");
            for f in fixes::fixes(&w.index, main.as_deref(), name, code, (from, to)) {
                if !out.iter().any(|(g, _)| *g == f) {
                    out.push((f, m.clone()));
                }
            }
        }
        // (the editor runs `flashtex missing --install` where it can ask for a
        // password)
        let gone = messages.unwrap_or_default().iter().find(|m| {
            let said = m.str_field("message").unwrap_or("");
            self.installs && said.contains(crate::missing::TIP)
        });
        let install = gone.zip(w.main.as_deref()).map(|(m, main)| {
            let title = "Install the missing packages";
            let command = obj([
                ("title", s(title)),
                ("command", s("flashtex.installMissing")),
                ("arguments", Json::Arr(vec![s(uri_of(&self.uris, main))])),
            ]);
            obj([
                ("title", s(title)),
                ("kind", s("quickfix")),
                ("diagnostics", Json::Arr(vec![m.clone()])),
                ("isPreferred", Json::Bool(true)),
                ("command", command),
            ])
        });
        let one = out.len() == 1 && install.is_none();
        let fix = |(f, m): (fixes::Fix, Json)| {
            let mut edits: BTreeMap<String, Vec<Json>> = BTreeMap::new();
            for e in &f.edits {
                let t = w.index.text(&e.file).unwrap_or("");
                let range = text::range(t, e.from, e.to);
                edits
                    .entry(uri_of(&self.uris, &w.index.path(&e.file)))
                    .or_default()
                    .push(obj([("range", range), ("newText", s(e.new.as_str()))]));
            }
            let edits = edits.into_iter().map(|(f, e)| (f, Json::Arr(e))).collect();
            obj([
                ("title", s(f.title)),
                ("kind", s("quickfix")),
                ("diagnostics", Json::Arr(vec![m])),
                ("isPreferred", Json::Bool(one)),
                ("edit", obj([("changes", Json::Obj(edits))])),
            ])
        };
        Ok(Json::Arr(
            install
                .into_iter()
                .chain(out.into_iter().map(fix))
                .collect(),
        ))
    }

    /// The file laid out as `flashtex fmt` does, or the lines of `range`.
    fn format(&mut self, p: &Json) -> Answer {
        let uri = p.get("textDocument").and_then(|d| d.str_field("uri"));
        let path = uri.and_then(named).ok_or("no file")?;
        let bib = fmt::is_bib(&path);
        if !bib && !fmt::is_latex(&path) {
            return Ok(Json::Null);
        }
        self.follow(&path);
        let Some(open) = self.open.get(&path) else {
            return Ok(Json::Null);
        };
        let t = &*open.text;
        let step = p.get("options").map_or("  ".into(), |o| {
            match o.get("insertSpaces").and_then(Json::as_bool) {
                Some(false) => "\t".into(),
                _ => " ".repeat(o.int_field("tabSize").unwrap_or(2).clamp(0, 16) as usize),
            }
        });
        let mut edits = if bib {
            layout::edits(t.as_bytes(), &step)
        } else {
            let mut rules = fmt::learn_near(&path);
            for (_, t) in self.works.last().iter().flat_map(|w| w.index.sources()) {
                rules.learn(t.as_bytes());
            }
            let why = "This file changes what a space or a % means, so it is left as it is.";
            fmt::edits(t.as_bytes(), &rules, &step).ok_or(why)?
        };
        if let Some(r) = p.get("range") {
            let place = |k| text::at(t, r.get(k)?);
            let (Some(from), Some(to)) = (place("start"), place("end")) else {
                return Err("no such range".into());
            };
            let from = t[..from].rfind('\n').map_or(0, |n| n + 1);
            // (a line of which nothing is chosen is not one of them)
            let to = match to > from && t[..to].ends_with('\n') {
                true => to,
                false => t[to..].find('\n').map_or(t.len(), |n| to + n + 1),
            };
            let last = to == t.len();
            edits.retain(|e| from <= e.from && e.to <= to && (last || e.from < to));
        }
        let lines = Lines::of(t);
        let edit =
            |e: fmt::Edit| obj([("range", lines.range(e.from, e.to)), ("newText", s(e.text))]);
        Ok(Json::Arr(edits.into_iter().map(edit).collect()))
    }

    fn outline(&mut self, p: &Json) -> Answer {
        let uri = p.get("textDocument").and_then(|d| d.str_field("uri"));
        let Some(open) = uri.and_then(named).and_then(|p| self.open.get(&p)) else {
            return Ok(Json::Null);
        };
        fn kind(k: Kind) -> i64 {
            match k {
                Kind::Section(d) => [2, 2, 3, 5, 6, 8, 8][d.min(6)],
                Kind::Float => 19,
                Kind::Slide => 5,
                Kind::Label => 20,
            }
        }
        // Each section's words, those of its subsections with them.
        let words: BTreeMap<usize, usize> = {
            let found = scan::count("", open.text.as_bytes(), Rules::default(), None);
            let all = with_inside(&found.sections);
            (found.sections.iter().zip(all))
                .map(|(s, c)| (s.at, c.words()))
                .collect()
        };
        fn nested(t: &Lines, p: &Part, words: &BTreeMap<usize, usize>) -> Json {
            let said = matches!(p.kind, Kind::Section(_))
                .then(|| words.range(p.line.0..p.line.1).next())
                .flatten();
            let said = said.map_or(String::new(), |(_, n)| match n {
                1 => "1 word".into(),
                n => format!("{} words", grouped(*n)),
            });
            obj([
                ("name", s(shown(&p.name))),
                ("detail", s(said)),
                ("kind", Json::Int(kind(p.kind))),
                ("range", t.range(p.line.0, p.end.max(p.line.1))),
                ("selectionRange", t.range(p.line.0, p.line.1)),
                (
                    "children",
                    Json::Arr(p.inside.iter().map(|p| nested(t, p, words)).collect()),
                ),
            ])
        }
        fn flat(t: &Lines, uri: &str, p: &Part, out: &mut Vec<Json>) {
            let range = t.range(p.line.0, p.line.1);
            out.push(obj([
                ("name", s(shown(&p.name))),
                ("kind", Json::Int(kind(p.kind))),
                ("location", obj([("uri", s(uri)), ("range", range)])),
            ]));
            p.inside.iter().for_each(|p| flat(t, uri, p, out));
        }
        let (parts, t) = (index::outline(&open.text), Lines::of(&open.text));
        Ok(Json::Arr(if self.nested {
            parts.iter().map(|p| nested(&t, p, &words)).collect()
        } else {
            let mut out = Vec::new();
            parts
                .iter()
                .for_each(|p| flat(&t, uri.unwrap_or(""), p, &mut out));
            out
        }))
    }

    /// Sections and labels of the document, by a part of their names.
    fn find(&mut self, query: &str) -> Json {
        let open = self.open.iter().map(|(p, o)| (&**p, &*o.text));
        let Some(w) = self.works.last_mut() else {
            return Json::Null;
        };
        w.index.follow(open);
        let w = &self.works[self.works.len() - 1];
        let query = query.to_lowercase();
        let mut out = Vec::new();
        for (file, t) in w.index.sources() {
            let mut left: Vec<Part> = index::outline(t);
            while let Some(p) = left.pop() {
                if p.name.to_lowercase().contains(&query) && out.len() < 200 {
                    out.push(obj([
                        ("name", s(shown(&p.name))),
                        (
                            "kind",
                            Json::Int(if p.kind == Kind::Label { 20 } else { 3 }),
                        ),
                        ("location", self.location(w, file, p.line.0, p.line.1)),
                    ]));
                }
                left.extend(p.inside);
            }
        }
        Json::Arr(out)
    }

    /// The file a command is about: a URI, or an object that has one, as
    /// clients give them; or none: the document used last.
    fn meant(&self, first: Option<&Json>) -> Result<PathBuf, String> {
        let document = first.and_then(|f| f.get("textDocument")).or(first);
        let uri = document.and_then(|d| d.as_str().or(d.str_field("uri")));
        match uri {
            Some(u) => named(u).ok_or("no such file".into()),
            None => {
                let w = self.works.last().ok_or("no document is open")?;
                Ok(w.main
                    .clone()
                    .ok_or("no main file is found for this document")?)
            }
        }
    }

    /// `flashtex.export`: the document, and `{"to": "web"}` (or `pages`,
    /// `epub`; `accessible`, which takes `headerRows` too; `compare`, with
    /// `since`, a revision of Git's, or `with`, a file; and `pack`, with
    /// `stripComments`).
    fn export(&mut self, id: &Json, p: &Json) -> Result<(), String> {
        let given = (p.get("arguments").and_then(Json::as_array)).unwrap_or_default();
        let path = self.meant(given.first())?;
        let o = given.get(1);
        let to = o.and_then(|o| o.str_field("to")).unwrap_or("web");
        let kind = ExportKind::named(to).ok_or_else(|| format!("{to}: no such export"))?;
        self.follow(&path);
        let w = self.works.last().ok_or("no document")?;
        let main = w.main.clone();
        let main = main.ok_or("no main file is found for this document")?;
        let mut unsaved = Vec::new();
        for (path, open) in &self.open {
            if !w.index.has(path) || files::text(path).is_some_and(|t| t == open.text) {
                continue;
            }
            let name = w.index.name(path).unwrap_or_default();
            if name.starts_with('^') {
                let name = w.index.shown(&name);
                return Err(format!(
                    "save {name} first: it is not in the paper's folder"
                ));
            }
            unsaved.push((name, open.text.clone()));
        }
        let tell = o.and_then(|o| o.get("tell")).and_then(Json::as_bool);
        let since = match o.and_then(|o| o.str_field("with")) {
            Some(with) => export::Since::File(match with.contains("://") {
                true => text::path(with).ok_or_else(|| format!("{with}: not a file"))?,
                false => main.parent().unwrap_or(&main).join(with),
            }),
            None => {
                let since = o.and_then(|o| o.str_field("since"));
                export::Since::Revision(since.unwrap_or("HEAD").to_string())
            }
        };
        let strip = o.and_then(|o| o.get("stripComments"));
        let rows = o.and_then(|o| o.int_field("headerRows")).unwrap_or(0);
        let asked = export::Asked {
            id: id.clone(),
            kind,
            main: &main,
            unsaved,
            header_rows: rows.clamp(0, 9) as u8,
            since,
            strip_comments: strip.and_then(Json::as_bool) == Some(true),
            tell: tell != Some(false),
        };
        self.exports.begin(asked, &self.options.build, &self.out)
    }

    fn command(&mut self, p: &Json) -> Answer {
        let given = p
            .get("arguments")
            .and_then(Json::as_array)
            .unwrap_or_default();
        let first = given.first();
        let path = self.meant(first)?;
        let after = given.get(1);
        match p.str_field("command") {
            Some("flashtex.preview") => {
                let open = after.and_then(|a| a.get("open")).and_then(Json::as_bool);
                self.follow(&path);
                self.preview(&path, open != Some(false)).map(s)
            }
            Some("flashtex.showInPreview") => {
                let position = first
                    .and_then(|f| f.get("position"))
                    .or(after)
                    .ok_or("no position")?;
                // (a client with its own panel opens no browser)
                let open = after.and_then(|a| a.get("open")).and_then(Json::as_bool);
                self.follow(&path);
                self.preview(&path, open != Some(false))?;
                let t = self.open.get(&path).map(|o| o.text.as_str()).unwrap_or("");
                let (line, column) = byte_place(t, text::at(t, position).ok_or("no position")?);
                let work = self.works.last().and_then(|w| w.typeset.as_ref());
                let there = work.is_some_and(|w| w.shared.show(&path, line, column));
                if there {
                    Ok(Json::Bool(true))
                } else {
                    Err("nothing of this line is on a page".into())
                }
            }
            Some("flashtex.build") => {
                self.follow(&path);
                let w = self.works.last().ok_or("no document")?;
                let main = w
                    .main
                    .clone()
                    .ok_or("no main file is found for this document")?;
                let shared = w
                    .typeset
                    .as_ref()
                    .ok_or("the document is not typeset")?
                    .shared
                    .clone();
                let out = self.out.clone();
                let to = main.with_extension("pdf");
                std::thread::spawn(move || {
                    let made = shared.pdf();
                    let made = made.and_then(|b| std::fs::write(&to, b).map_err(|e| e.to_string()));
                    match made {
                        Ok(()) => out.say(3, &format!("FlashTeX wrote {}", to.display())),
                        Err(e) => out.say(1, &format!("FlashTeX: {}: {e}", to.display())),
                    }
                });
                Ok(Json::Null)
            }
            other => Err(format!("{}: no such command", other.unwrap_or("?"))),
        }
    }

    /// The preview of the document used last: its address. It is opened in
    /// the browser when it is new.
    fn preview(&mut self, path: &Path, open: bool) -> Result<String, String> {
        let port = self.options.port;
        let w = self.works.last_mut().ok_or("no document is open")?;
        let t = w
            .typeset
            .as_mut()
            .ok_or_else(|| format!("no main file is found for {}", path.display()))?;
        if let Some(u) = &t.url {
            if open && t.shared.watched() == 0 {
                preview::open_browser(u);
            }
            return Ok(u.clone());
        }
        // (a port that is taken, by another document's: any other)
        let url = t.shared.serve(port).or_else(|_| t.shared.serve(0))?;
        t.url = Some(url.clone());
        if open {
            preview::open_browser(&url);
        }
        Ok(url)
    }

    fn end(&mut self) {
        self.exports.stop_all();
        for w in self.works.drain(..) {
            w.end();
        }
    }
}

impl Typeset {
    fn typed(&self, path: &Path, text: Option<&str>, place: Option<(u32, usize)>) {
        let Some(live) = &self.shared.live else {
            return;
        };
        live.typed()
            .insert(path.to_path_buf(), text.map(String::from));
        live.changes.fetch_add(1, Ordering::SeqCst);
        let place = place.map(|(line, column)| (self.shared.here(path), line, column));
        self.shared.job(Job::Changed(place.into_iter().collect()));
    }
}

impl Work {
    fn end(self) {
        if let Some(t) = self.typeset {
            t.shared.end();
            // (a compile that runs is not waited for long)
            for _ in 0..100 {
                if t.threads.iter().all(JoinHandle::is_finished) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Gives the editor TeX's messages, each time they are of what it has, and
/// what there is to say of the text itself.
fn report(shared: &Shared, main: &Path, out: &Out, uris: &Uris, proofread: bool, refresh: bool) {
    let Some(live) = &shared.live else { return };
    let mut told = 0;
    let mut shown = numbers::Numbers::default();
    let mut said: BTreeSet<PathBuf> = BTreeSet::new();
    let say = |file: &Path, list: Vec<Json>| {
        let params = obj([
            ("uri", s(uri_of(uris, file))),
            ("diagnostics", Json::Arr(list)),
        ]);
        out.notify("textDocument/publishDiagnostics", params);
    };
    while !shared.ended() {
        let messages = {
            let st = shared.state();
            if st.version == told {
                let _ = shared.news.wait_timeout(st, Duration::from_secs(1));
                continue;
            }
            (st.version, st.after, st.messages.clone())
        };
        let (version, after, messages) = messages;
        std::thread::sleep(CALM);
        if live.changes.load(Ordering::SeqCst) != after || shared.state().version != version {
            // Something was typed since: what comes after that is told. (A
            // version that will not come again is not waited for.)
            if live.changes.load(Ordering::SeqCst) != after {
                told = version;
            }
            continue;
        }
        told = version;
        let mut by_file: BTreeMap<PathBuf, Vec<Json>> = BTreeMap::new();
        // (that TeX stopped is news only when nothing says why)
        let end = |m: &Message| {
            ["tex/emergency-stop", "tex/fatal-error-no-output"].contains(&m.code.as_str())
        };
        let why = messages.iter().any(|m| m.error && !end(m));
        // (the databases are checked here as they are typed, each thing where
        // it is: what bibtex says of them comes later and mostly has no place)
        let notes = match proofread {
            true => notes::notes(shared, main),
            false => Vec::new(),
        };
        let bib = |m: &Message| ["bibtex/", "biber/"].iter().any(|t| m.code.starts_with(t));
        let line = |j: &Json| j.get("range")?.get("start")?.int_field("line");
        for m in messages.iter().filter(|m| !(why && end(m))) {
            if proofread && bib(m) && !m.error {
                continue;
            }
            let (file, j) = diagnostic(shared, main, m);
            if bib(m) && (notes.iter()).any(|(f, n)| *f == file && line(n) == line(&j)) {
                continue;
            }
            let list = by_file.entry(file).or_default();
            // (a character a font lacks is said each time it is wanted)
            if !list.contains(&j) {
                list.push(j);
            }
        }
        for (file, j) in notes {
            by_file.entry(file).or_default().push(j);
        }
        if refresh {
            let now = shared.state().numbers.clone();
            if now != shown {
                shown = now;
                out.ask("workspace/inlayHint/refresh", Json::Null);
            }
        }
        for gone in said.iter().filter(|f| !by_file.contains_key(*f)) {
            say(gone, Vec::new());
        }
        said = by_file.keys().cloned().collect();
        for (file, list) in by_file {
            say(&file, list);
        }
    }
    for file in said {
        say(&file, Vec::new());
    }
}

/// A message as an editor shows it: in a file of the user's, on a range.
fn diagnostic(shared: &Shared, main: &Path, m: &Message) -> (PathBuf, Json) {
    let read = |f: &Path| files::text(&shared.here(f)).unwrap_or_default();
    let mut said = m.text.clone();
    let place = m
        .place
        .as_ref()
        .map(|(f, line, column)| (shared.there(f), *line, *column));
    let root = main.parent().unwrap_or(main);
    let (file, t, (from, to)) = match place {
        Some((f, line, column)) if f.starts_with(root) || shared.here(&f) != f => {
            let t = read(&f);
            // (TeX has read on when it says that a file is not there)
            let missing = (m.code == "latex/file-not-found")
                .then(|| said.split(['`', '\'']).nth(1))
                .flatten()
                .and_then(|f| loads(&t, f.rsplit_once('.').map_or(f, |(n, _)| n)));
            let range = missing.unwrap_or_else(|| on_line(&t, line as usize - 1, column, m.until));
            (f, t, range)
        }
        // Of a package's file: where the document asks for the package.
        Some((f, line, _)) => {
            let name = f
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            said = format!("{name}:{line}: {said}");
            let stem = f
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let t = read(main);
            let range = loads(&t, &stem).unwrap_or_else(|| on_line(&t, 0, None, None));
            (main.to_path_buf(), t, range)
        }
        None => lacking(shared, main, m).unwrap_or_else(|| {
            let t = read(main);
            let range = on_line(&t, 0, None, None);
            (main.to_path_buf(), t, range)
        }),
    };
    if !m.detail.trim().is_empty() {
        said = format!("{said}\n{}", m.detail.trim_end());
    }
    let level = match (m.error, m.fit) {
        (true, _) => 1,
        (_, true) => 3,
        _ => 2,
    };
    let mut j = vec![
        ("range".to_string(), text::range(&t, from, to)),
        ("severity".into(), Json::Int(level)),
        ("source".into(), s("flashtex")),
        ("message".into(), s(said)),
    ];
    if !m.code.is_empty() {
        j.push(("code".into(), s(m.code.as_str())));
    }
    (file, Json::Obj(j))
}

/// Where the character is that a font lacks: TeX does not say, so it is the
/// first one in the main file or an open one.
fn lacking(shared: &Shared, main: &Path, m: &Message) -> Option<(PathBuf, String, (usize, usize))> {
    if m.code != "tex/missing-character" {
        return None;
    }
    let c = m.text.split("There is no ").nth(1)?.chars().next()?;
    if c.is_ascii() {
        return None;
    }
    let live = shared.live.as_ref()?;
    let mirror = live.mirror();
    let main = (main.to_path_buf(), files::text(&mirror.here(main))?);
    let open = mirror.open().map(|(p, t)| (p, t.to_string()));
    let all: Vec<(PathBuf, String)> = std::iter::once(main).chain(open).collect();
    drop(mirror);
    all.into_iter()
        .find_map(|(p, t)| t.find(c).map(|i| (p, t, (i, i + c.len_utf8()))))
}

/// The bytes a message about a line is about: what it names, or else the
/// line.
fn on_line(t: &str, line: usize, column: Option<usize>, until: Option<usize>) -> (usize, usize) {
    let start = text::line_start(t, line);
    let l = text::line_at(t, start);
    let blank = l.len() - l.trim_start().len();
    let fits = |c: &usize| *c <= l.len() && l.is_char_boundary(*c);
    match (column.filter(fits), until.filter(fits)) {
        (Some(a), Some(b)) if a < b => (start + a, start + b),
        // (TeX stopped after it: the word before)
        (Some(a), _) if a > blank => {
            let word = l[..a].trim_end().rfind([' ', '\\', '{', '}']).unwrap_or(0);
            (start + word.max(blank), start + a)
        }
        _ => (start + blank, start + l.trim_end().len().max(blank)),
    }
}

/// Where a text loads a package or class.
fn loads(t: &str, package: &str) -> Option<(usize, usize)> {
    let mut start = 0;
    for l in t.split_inclusive('\n') {
        let line = &l[..words::comment(l).unwrap_or(l.len())];
        let what = ["\\usepackage", "\\documentclass", "\\RequirePackage"];
        if what.iter().any(|w| line.contains(w)) {
            let whole = |i: &usize| {
                line[..*i].ends_with(['{', ',', ' '])
                    && line[i + package.len()..].starts_with(['}', ',', ' '])
            };
            if let Some(i) = line.match_indices(package).map(|(i, _)| i).find(whole) {
                return Some((start + i, start + i + package.len()));
            }
        }
        start += l.len();
    }
    None
}

/// What a label at `at` is of, and that part of the source; `parts` are the
/// text's.
fn about<'a>(t: &'a str, at: usize, parts: &[Part]) -> (String, &'a str) {
    // (a label stands near its environment's start: a long document is not
    // read whole for each of its labels)
    let mut near = at.saturating_sub(8000);
    while !t.is_char_boundary(near) {
        near += 1;
    }
    let before = &t[near..at];
    if let Some(env) = words::unclosed(before).filter(|e| *e != "document") {
        if let Some(from) = before.rfind(&format!("\\begin{{{env}}}")) {
            let end = format!("\\end{{{env}}}");
            let to = t[at..].find(&end).map_or(t.len(), |i| at + i + end.len());
            let code = &t[near + from..to];
            let caption = index::outline(code).into_iter().next();
            let what = match caption.filter(|p| p.kind == Kind::Float) {
                Some(p) if p.name != env => format!("{env}: {}", p.name),
                _ => env.to_string(),
            };
            return (what, code);
        }
    }
    let (mut parts, mut name) = (parts, "");
    let on = |p: &&Part| matches!(p.kind, Kind::Section(_)) && p.line.0 <= at && at < p.end;
    while let Some(p) = parts.iter().find(on) {
        name = &p.name;
        parts = &p.inside;
    }
    (name.to_string(), line_of(t, at))
}

/// The name of a file at a place: what it is, and where it is written.
fn file_at(t: &str, at: usize) -> Option<(Want, usize, usize)> {
    let line = t[..at].rfind('\n').map_or(0, |n| n + 1);
    let named = |f: &(Want, usize, usize)| f.1 <= at && at <= f.2;
    // (a name and its command are seldom far apart: a part of the text do)
    let from = t[..line].rfind("\n\n").map_or(0, |n| n + 2);
    let found = words::files(&t[from..text::line_start(&t[line..], 2) + line]);
    (found.into_iter())
        .map(|(w, a, b)| (w, a + from, b + from))
        .find(named)
}

/// The float a place is in.
fn float(parts: &[Part], at: usize) -> Option<(usize, usize)> {
    parts.iter().find_map(|p| match p.kind {
        Kind::Float if p.line.0 <= at && at < p.end => Some((p.line.0, p.end)),
        _ => float(&p.inside, at),
    })
}

fn line_of(t: &str, at: usize) -> &str {
    text::line_at(t, t[..at].rfind('\n').map_or(0, |i| i + 1))
}

fn fenced(code: &str) -> String {
    let some: Vec<&str> = code.lines().take(15).collect();
    format!("```latex\n{}\n```", some.join("\n").replace("```", "` ` `"))
}

/// Text for Markdown.
fn marked(t: &str) -> String {
    let mut out = String::new();
    for c in t.chars() {
        if "\\`*_[]<>#".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A part's name: it may not be empty.
fn shown(name: &str) -> &str {
    if name.trim().is_empty() {
        "(untitled)"
    } else {
        name
    }
}

/// Whether a `\begin{name}` at `at` has no `\end` of its own yet.
fn needs_end(t: &str, at: usize, name: &str) -> bool {
    let count = |w: &str| t.matches(&format!("\\{w}{{{name}}}")).count();
    // (the one being typed is not one yet, unless its name is whole)
    let whole = t[..at].ends_with(&format!("\\begin{{{name}"));
    let begins = count("begin") - (whole && t[at..].starts_with('}')) as usize;
    count("end") <= begins
}

/// The line (from 1) and the byte column of an offset.
fn byte_place(t: &str, at: usize) -> (u32, usize) {
    let before = &t[..at];
    let line = before.bytes().filter(|b| *b == b'\n').count();
    (
        line as u32 + 1,
        at - before.rfind('\n').map_or(0, |i| i + 1),
    )
}

fn real(p: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(p).ok().map(crate::simplified)
}

/// The file a URI names, by the one name each has here.
fn named(uri: &str) -> Option<PathBuf> {
    let p = text::path(uri)?;
    // (a file that is not saved yet, in a folder that is there)
    real(&p).or_else(|| Some(real(p.parent()?)?.join(p.file_name()?)))
}

fn uri_of(uris: &Uris, file: &Path) -> String {
    lock(uris)
        .get(file)
        .cloned()
        .unwrap_or_else(|| text::uri(file))
}

/// A list of completions.
struct Items {
    snippets: bool,
    range: Json,
    items: Vec<Item>,
    /// There are more once more is typed.
    more: bool,
}

struct Item(Vec<(String, Json)>);

impl Item {
    fn set(&mut self, key: &str, v: Json) -> &mut Item {
        self.0.retain(|(k, _)| k != key);
        self.0.push((key.to_string(), v));
        self
    }

    fn new_text(&mut self, t: &str) {
        for (k, v) in &mut self.0 {
            if let (true, Json::Obj(edit)) = (k == "textEdit", v) {
                edit[1].1 = s(t);
            }
        }
    }
}

impl Items {
    fn new(snippets: bool, range: Json) -> Items {
        Items {
            snippets,
            range,
            items: Vec::new(),
            more: false,
        }
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn add(&mut self, name: &str, kind: i64, detail: &str) -> &mut Item {
        let edit = obj([("range", self.range.clone()), ("newText", s(name))]);
        let mut i = vec![
            ("label".to_string(), s(name)),
            (
                "kind".into(),
                Json::Int(if kind == 15 && !self.snippets {
                    3
                } else {
                    kind
                }),
            ),
            ("textEdit".into(), edit),
        ];
        if !detail.is_empty() {
            let detail: String = detail.chars().take(160).collect();
            i.push(("detail".into(), s(detail)));
        }
        self.items.push(Item(i));
        self.items.last_mut().expect("just put there")
    }

    fn done(self) -> Json {
        let items = self.items.into_iter().map(|i| Json::Obj(i.0)).collect();
        obj([
            ("isIncomplete", Json::Bool(self.more)),
            ("items", Json::Arr(items)),
        ])
    }
}
