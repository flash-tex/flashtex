//! Shared by the hosts' integration tests: what a display-list client holds
//! of a compile (`View`, `receive`, `resolve`), and random edit sequences
//! against scratch compiles (`run`; lane TEST-GAPS), for the pdfTeX host
//! (tests/host_incremental.rs) and the Unicode host
//! (crates/flashtex-xetex/tests/edit_fuzz.rs, which takes this file by
//! `#[path]`: that crate is a workspace of its own).
#![allow(dead_code)]

use flashtex_display_list::client::{Client, CompileRequest, Edit, Event};
use flashtex_display_list::json::Json;
use flashtex_display_list::page::{Item, Page};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// What a client holds: its pages, and what their ids mean.
#[derive(Default)]
pub struct View {
    pub pages: BTreeMap<u32, Page>,
    /// Font id -> key as bound when each page arrived.
    pub page_fonts: BTreeMap<u32, HashMap<u16, [u8; 32]>>,
    pub fonts: HashMap<u16, [u8; 32]>,
    pub spans: HashMap<u32, (u32, u32)>,
    pub files: HashMap<u32, String>,
    /// `IMAGE` messages, in order.
    pub images: Vec<Json>,
    /// `FORM` messages, by form id: the latest one of each.
    pub forms: HashMap<u32, Page>,
    pub count: usize,
}

pub struct Outcome {
    pub started: Json,
    pub done: Json,
    /// Indices of the PAGE messages, in order.
    pub order: Vec<u32>,
    pub pages_msgs: Vec<Json>,
    pub first_page: Option<Duration>,
    /// `PROGRESS` heartbeats received (`progress-v1`, spec §6.8).
    pub progress: usize,
    /// The `file`s the `PROGRESS` heartbeats named, in order.
    pub progress_files: Vec<String>,
    /// `SPAN_SHIFT` messages (`span-shift-v1`, spec §5.3.1), and the spans
    /// `SOURCES` declared (new or moved).
    pub span_shifts: usize,
    pub declared: usize,
    /// The 3.1 `DIAGNOSTIC`s (a client without diag-v1).
    pub diagnostics: Vec<Json>,
    /// `DIAG`s (`diag-v1`, spec §6.7), for a client that accepted it.
    pub diags: Vec<flashtex_display_list::diag::Diag>,
}

pub fn compile(c: &mut Client, view: &mut View, req: &CompileRequest) -> Outcome {
    c.compile(req).unwrap();
    receive(c, view, None)
}

/// The messages of one compile, to its DONE (`first`: its first message,
/// already read: a follow-up compile's STARTED).
pub fn receive(c: &mut Client, view: &mut View, first: Option<Event>) -> Outcome {
    receive_until(c, view, first, None).expect("no page limit")
}

/// [`receive`], stopped after `pages` PAGE messages (`None`: the limit came
/// first, the compile still running; its next messages are the next call's).
pub fn receive_until(
    c: &mut Client,
    view: &mut View,
    mut first: Option<Event>,
    pages: Option<usize>,
) -> Option<Outcome> {
    let t0 = Instant::now();
    let mut started = Json::Null;
    let mut order = vec![];
    let mut pages_msgs = vec![];
    let mut first_page = None;
    let mut progress = 0;
    let mut progress_files = vec![];
    let (mut span_shifts, mut declared) = (0, 0);
    let (mut diagnostics, mut diags) = (vec![], vec![]);
    let done = loop {
        let ev = match first.take() {
            Some(e) => e,
            None => c.next_event().unwrap().expect("host closed the connection"),
        };
        match ev {
            Event::Started(j) => {
                if j.get("keep").and_then(Json::as_bool) != Some(true) {
                    *view = View::default();
                }
                started = j;
            }
            Event::Font(f) => {
                assert!(
                    !f.program.is_empty() || f.info.str_field("format") != Some("type1"),
                    "font {} without its program",
                    f.id
                );
                view.fonts.insert(f.id, f.key);
            }
            Event::Sources(s) => {
                declared += s.spans.len();
                for (i, p) in s.files {
                    view.files.insert(i, p);
                }
                for (i, f, l) in s.spans {
                    assert!(
                        view.files.contains_key(&f),
                        "span {i} names unknown file {f}"
                    );
                    view.spans.insert(i, (f, l));
                }
            }
            Event::Page(p) => {
                first_page.get_or_insert(t0.elapsed());
                for it in &p.items {
                    match it {
                        Item::Glyph { font, .. } => {
                            assert!(view.fonts.contains_key(font), "font {font} not sent")
                        }
                        Item::Span(s) if *s != 0 => {
                            assert!(view.spans.contains_key(s), "span {s} not sent")
                        }
                        _ => {}
                    }
                }
                order.push(p.index);
                view.page_fonts.insert(p.index, view.fonts.clone());
                view.pages.insert(p.index, p);
                if pages.is_some_and(|n| order.len() >= n) {
                    return None;
                }
            }
            // (a form by its id, as the client keys it: `resolve` compares
            // the forms a page draws, whose content its hash leaves out;
            // its fonts sent before it, as a page's, spec §5)
            Event::Form(f) => {
                for it in &f.items {
                    if let Item::Glyph { font, .. } = it {
                        assert!(
                            view.fonts.contains_key(font),
                            "form {}: font {font} not sent",
                            f.index
                        )
                    }
                }
                view.forms.insert(f.index, f);
            }
            Event::Pages(j) => pages_msgs.push(j),
            Event::Image(j) => view.images.push(j),
            Event::Diagnostic(j) => diagnostics.push(j),
            Event::Diag(d) => diags.push(d),
            Event::Done(d) => break d,
            Event::Error(e) => panic!("host error: {e}"),
            Event::Other(k, body) if k == flashtex_display_list::kind::SPAN_SHIFT => {
                span_shifts += 1;
                let j = Json::parse(std::str::from_utf8(&body).unwrap()).unwrap();
                let sh = flashtex_display_list::resource::SpanShifts::from_json(&j).unwrap();
                for at in view.spans.values_mut() {
                    *at = sh.apply(*at);
                }
            }
            Event::Other(k, body) if k == flashtex_display_list::kind::PROGRESS => {
                progress += 1;
                let j = Json::parse(std::str::from_utf8(&body).unwrap()).unwrap();
                if let Some(f) = j.str_field("file") {
                    progress_files.push(f.to_string());
                }
            }
            _ => {}
        }
    };
    let count = done.int_field("pages").unwrap_or(0) as usize;
    view.count = count;
    view.pages.retain(|&i, _| (i as usize) < count);
    Some(Outcome {
        started,
        done,
        order,
        pages_msgs,
        first_page,
        progress,
        progress_files,
        span_shifts,
        declared,
        diagnostics,
        diags,
    })
}

/// A page with its spans resolved to (file relative to `root`, line) and
/// its glyphs' fonts to keys, for comparing across hosts.
#[derive(Debug, PartialEq)]
pub struct Resolved {
    pub hash: [u8; 32],
    pub page: Page,
    pub spans: Vec<(String, u32)>,
    pub fonts: Vec<(u16, [u8; 32])>,
    /// The forms the page draws, directly or through other forms, in order
    /// of first use: id and content hash (lane TEST-GAPS: a page's hash
    /// names its forms by id only, so a stale form went unnoticed).
    pub forms: Vec<(u32, [u8; 32])>,
}

/// Whether a log says the run stopped on a fatal error. TeX wraps the
/// log's lines at 79 columns, and the line before the message names the
/// file it stopped in: with a long path, the message itself is wrapped
/// (lane fuzz-3, a fatal error in a tcblisting's `main.listing`).
fn log_says_fatal(log: &[u8]) -> bool {
    const LINE: &[u8] = b"==> Fatal error occurred, no output PDF file produced!";
    let joined: Vec<u8> = log
        .iter()
        .copied()
        .filter(|&c| c != b'\n' && c != b'\r')
        .collect();
    joined.windows(LINE.len()).any(|w| w == LINE)
}

/// After a fatal stop: whether a scratch run's page `b`, which says an
/// ExtGState it never got is unsupported (`gs`, `gs /SMask`, INCOMPLETE),
/// is the host's kept page `a` but for what an ExtGState sets: the
/// UNSUPPORTED items and reasons, alphas and soft masks, and the matrix
/// table (a soft mask's matrix stays in it; items and paths are compared
/// by the matrices' values). Everything else -- glyphs, rules, paths, colours,
/// links, spans, fonts, forms -- must be equal.
fn same_but_ext_gstate(a: &Resolved, b: &Resolved) -> Result<(), String> {
    use flashtex_display_list::page::flags::INCOMPLETE;
    if b.page.flags & INCOMPLETE == 0 {
        return Err("the scratch page is not INCOMPLETE".into());
    }
    if let Some(u) = b
        .page
        .unsupported
        .iter()
        .find(|u| !a.page.unsupported.contains(u) && !u.starts_with("gs"))
    {
        return Err(format!("the scratch page has {u:?} unsupported"));
    }
    let key = |r: &Resolved| -> Vec<String> {
        let m = |i: u32| r.page.matrix(i);
        r.page
            .items
            .iter()
            .filter_map(|it| match it {
                Item::Unsupported(_)
                | Item::SoftMask { .. }
                | Item::FillAlpha(_)
                | Item::StrokeAlpha(_) => None,
                Item::Matrix(i) => Some(format!("Matrix {:?}", m(*i))),
                Item::Image { id, matrix } => Some(format!("Image {id} {:?}", m(*matrix))),
                Item::Form { id, matrix } => Some(format!("Form {id} {:?}", m(*matrix))),
                Item::Shading { matrix, dict } => {
                    Some(format!("Shading {dict:?} {:?}", m(*matrix)))
                }
                it => Some(format!("{it:?}")),
            })
            .chain(r.page.paths.iter().map(|p| {
                format!(
                    "Path {} {:?} {:?} {:?}",
                    p.paint,
                    m(p.matrix),
                    p.stroke,
                    p.segs
                )
            }))
            .collect()
    };
    let (ka, kb) = (key(a), key(b));
    if ka != kb {
        let k = ka
            .iter()
            .zip(&kb)
            .position(|(x, y)| x != y)
            .unwrap_or(ka.len().min(kb.len()));
        return Err(format!(
            "beside what an ExtGState sets, item {k}: {:?} vs {:?}",
            ka.get(k),
            kb.get(k)
        ));
    }
    let rest = |r: &Resolved| {
        let mut p = r.page.clone();
        p.flags &= !INCOMPLETE;
        p.hash = [0; 32];
        p.items.clear();
        p.paths.clear();
        p.matrices.clear();
        p.unsupported.clear();
        p
    };
    let (ra, rb) = (rest(a), rest(b));
    if ra != rb {
        let mut f = Vec::new();
        macro_rules! field {
            ($($n:ident),*) => {$(if ra.$n != rb.$n { f.push(format!("{}: {:?} vs {:?}", stringify!($n), ra.$n, rb.$n)); })*};
        }
        field!(
            flags,
            width,
            height,
            counts,
            pdf_box,
            links,
            dests,
            origins,
            rule_geometry,
            meta,
            colorspaces,
            link_borders
        );
        return Err(format!(
            "beside its items, the page differs: {}",
            f.join("; ")
        ));
    }
    if (&a.spans, &a.fonts, &a.forms) != (&b.spans, &b.fonts, &b.forms) {
        return Err("its spans, fonts or forms differ".into());
    }
    Ok(())
}

/// The forms `items` draw, and the forms those draw, in order of first
/// use, as `view` holds them; a form drawn but never sent fails.
pub fn forms_drawn(view: &View, items: &[Item], what: &str, into: &mut Vec<(u32, [u8; 32])>) {
    for it in items {
        if let Item::Form { id, .. } = it {
            if into.iter().any(|(k, _)| k == id) {
                continue;
            }
            let f = view
                .forms
                .get(id)
                .unwrap_or_else(|| panic!("{what} draws form {id}, which was never sent"));
            into.push((*id, f.hash));
            forms_drawn(view, &f.items, what, into);
        }
    }
}

pub fn resolve(view: &View, i: u32, root: &Path, out: &Path) -> Resolved {
    let mut page = view
        .pages
        .get(&i)
        .unwrap_or_else(|| panic!("page {i} missing"))
        .clone();
    // Files under the project or the output directory, by their place
    // there (the scratch compile's copies are elsewhere).
    let prefixes: Vec<(String, &str)> = [(root, ""), (out, "<out>/")]
        .iter()
        .flat_map(|(d, tag)| {
            let canon = std::fs::canonicalize(d).unwrap_or_else(|_| d.to_path_buf());
            [
                (format!("{}/", d.display()), *tag),
                (format!("{}/", canon.display()), *tag),
            ]
        })
        .collect();
    let loc = |s: u32| -> (String, u32) {
        if s == 0 {
            return (String::new(), 0);
        }
        let (f, l) = view.spans[&s];
        let p = view.files[&f].clone();
        for (pre, tag) in &prefixes {
            if let Some(rest) = p.strip_prefix(pre.as_str()) {
                return (format!("{tag}{rest}"), l);
            }
        }
        (p, l)
    };
    let mut spans = vec![];
    for it in page.items.iter_mut() {
        if let Item::Span(s) = it {
            spans.push(loc(*s));
            *s = 0;
        }
    }
    for l in page.links.iter_mut() {
        spans.push(loc(l.span));
        l.span = 0;
    }
    let bound = &view.page_fonts[&i];
    let mut fonts: Vec<(u16, [u8; 32])> = page
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Glyph { font, .. } => Some((*font, bound[font])),
            _ => None,
        })
        .collect();
    let mut forms = vec![];
    forms_drawn(view, &page.items, &format!("page {i}"), &mut forms);
    // (and the fonts of the forms it draws: a form's font may be used
    // nowhere else, review of #2019)
    for (id, _) in &forms {
        for it in &view.forms[id].items {
            if let Item::Glyph { font, .. } = it {
                let key = bound.get(font).or_else(|| view.fonts.get(font));
                let key = *key.unwrap_or_else(|| panic!("form {id}: font {font} not sent"));
                fonts.push((*font, key));
            }
        }
    }
    fonts.sort();
    fonts.dedup();
    // An image's key holds its file's identity (inode, device, ctime:
    // 97d5c47273), which differs between the host's directory and the
    // scratch copy, so the page's own hash does too: hash the page again
    // with each image keyed by its IMAGE message without the key, its file
    // by its place, and the file's bytes.
    let image_key = |id: u32| -> [u8; 32] {
        let mut h = flashtex_display_list::sha256::Sha256::new();
        let msg = view
            .images
            .iter()
            .rev()
            .find(|j| j.int_field("id") == Some(id as i64));
        if let Some(Json::Obj(kv)) = msg {
            for (k, v) in kv.iter().filter(|(k, _)| k != "key") {
                h.update(k.as_bytes());
                match (k.as_str(), v.as_str()) {
                    ("file", Some(f)) => {
                        let place = prefixes
                            .iter()
                            .find_map(|(pre, tag)| {
                                f.strip_prefix(pre.as_str()).map(|r| format!("{tag}{r}"))
                            })
                            .unwrap_or_else(|| f.to_string());
                        h.update(place.as_bytes());
                        h.update(&std::fs::read(f).unwrap_or_default());
                    }
                    _ => h.update(v.to_string().as_bytes()),
                }
            }
        }
        h.finish()
    };
    let font_key = |f: u16| -> [u8; 32] {
        bound
            .get(&f)
            .or_else(|| view.fonts.get(&f))
            .copied()
            .unwrap_or([0; 32])
    };
    if page.items.iter().any(|it| matches!(it, Item::Image { .. })) {
        page.hash = page.content_hash(&font_key, &image_key);
    }
    // (a form that draws an image: the same, lane fuzz-3 -- JACoW's
    // template draws its logo in one)
    for (id, h) in forms.iter_mut() {
        let f = &view.forms[id];
        if f.items.iter().any(|it| matches!(it, Item::Image { .. })) {
            *h = f.content_hash(&font_key, &image_key);
        }
    }
    Resolved {
        hash: page.hash,
        page,
        spans,
        fonts,
        forms,
    }
}

/// What differs between two resolved pages (the first difference).
pub fn describe_difference(a: &Resolved, b: &Resolved) -> String {
    // FLASHTEX_FUZZ_DUMP=<file>: both pages written out, for a look
    if let Some(f) = std::env::var_os("FLASHTEX_FUZZ_DUMP") {
        let _ = std::fs::write(f, format!("{:#?}\n=====\n{:#?}\n", a.page, b.page));
    }
    if a.hash != b.hash {
        // (the first item that differs, when one does)
        let at = a
            .page
            .items
            .iter()
            .zip(&b.page.items)
            .position(|(x, y)| x != y);
        let item = match at {
            Some(k) => format!(": item {k} {:?} vs {:?}", a.page.items[k], b.page.items[k]),
            None if a.page.items.len() != b.page.items.len() => {
                format!(": {} items vs {}", a.page.items.len(), b.page.items.len())
            }
            None => String::new(),
        };
        return format!(
            "content hash {:02x?}.. vs {:02x?}..{item}",
            &a.hash[..4],
            &b.hash[..4]
        );
    }
    if a.fonts != b.fonts {
        return format!("fonts {:?} vs {:?}", a.fonts, b.fonts);
    }
    if a.forms != b.forms {
        let short = |v: &[(u32, [u8; 32])]| -> Vec<String> {
            v.iter()
                .map(|(k, h)| format!("{k}:{:02x?}", &h[..4]))
                .collect()
        };
        return format!("forms {:?} vs {:?}", short(&a.forms), short(&b.forms));
    }
    if let Some(k) =
        (0..a.spans.len().max(b.spans.len())).find(|&k| a.spans.get(k) != b.spans.get(k))
    {
        return format!(
            "span #{k}: {:?} vs {:?} (of {} and {})",
            a.spans.get(k),
            b.spans.get(k),
            a.spans.len(),
            b.spans.len()
        );
    }
    let (p, q) = (&a.page, &b.page);
    if let Some(k) =
        (0..p.items.len().max(q.items.len())).find(|&k| p.items.get(k) != q.items.get(k))
    {
        return format!("item #{k}: {:?} vs {:?}", p.items.get(k), q.items.get(k));
    }
    if p.links != q.links {
        return format!("links {:?} vs {:?}", p.links, q.links);
    }
    if p.dests != q.dests {
        return format!("dests {:?} vs {:?}", p.dests, q.dests);
    }
    format!(
        "header/other: {:?} vs {:?}",
        (p.index, p.flags, p.counts),
        (q.index, q.flags, q.counts)
    )
}

// ---------------------------------------------------------------------------
// Lane TEST-GAPS: random edit sequences against scratch compiles.
//
// From a seed, each document gets a sequence of edits as an author makes
// them: letters typed into and deleted from words, a control sequence's
// name broken and mended, preamble lines, labels, references, citations
// and sections (the `.aux` and the passes), edits in the files the main
// file `\input`s, `.bib` entries and index terms (the external tools),
// reverts to an earlier text (undo), and jumps far from the last edit; in
// a fontspec or unicode-math document also non-ASCII text, font options
// and font changes mid-document. Half arrive as COMPILE edits (byte
// splices), half as files written on disk. After every step the host's
// pages -- with every form they draw -- and its log equal a scratch
// compile's on a copy of the directory. A mismatch is shrunk to a shortest
// failing sequence found (steps removed while it still fails), and the
// panic names the seed, the document and that sequence.
//
// Short by default (each host's `random_edit_sequences_equal_scratch_compiles`:
// a few documents, 8 steps each). The long mode is the same test with
// FLASHTEX_FUZZ_SEED (first seed, default 1), FLASHTEX_FUZZ_SEEDS (how
// many), FLASHTEX_FUZZ_STEPS (per document) and FLASHTEX_FUZZ_DOCS (fixture
// names, comma-separated, or `all`): .github/workflows/edit-fuzz.yml.
// FLASHTEX_FUZZ_TRACE prints each step with its compile's mode.
// FLASHTEX_FUZZ_FILES compares every file the compiles leave in the output
// directory byte for byte as well (the PDF, the `.aux`, the `.toc`; with
// FLASHTEX_PIN_CLOCK set for both hosts, so that a document's random
// numbers -- tagpdf's namespace UUID -- are the same); FLASHTEX_FUZZ_DUMP=<file>
// writes both pages of the first page that differs there.
// ---------------------------------------------------------------------------

/// The output directory of side `side` (`a`, `b`, `c`): `<side>/out`, or
/// with FLASHTEX_FUZZ_INPLACE the project directory itself (a `\write18`
/// tool, imakeidx's makeindex, finds the `.idx` there).
fn outdir(side: &str) -> String {
    if std::env::var_os("FLASHTEX_FUZZ_INPLACE").is_some() || IN_PLACE.with(|c| c.get()) {
        format!("{side}/proj")
    } else {
        format!("{side}/out")
    }
}

/// A host under the fuzz.
pub trait FuzzHost {
    /// A host running (it stops when the box is dropped) and its socket;
    /// `scratch`: the one for the scratch compiles.
    fn start(&self, tag: &str, scratch: bool) -> (Box<dyn std::any::Any>, PathBuf);
    /// The fuzz's compile of `main` in `proj`, written to `out`.
    fn request(&self, id: i64, proj: &Path, out: &Path, main: &str) -> CompileRequest;
    /// The scratch compile of the copy (`tools`: it runs the external
    /// tools; its first compile must say `cold`).
    fn scratch(&self, proj: &Path, out: &Path, main: &str, tools: bool) -> CompileRequest;
    /// Lane REOPEN: a host that stores its S₀/S₁ (and ladder) in `cache`,
    /// for a fuzz that reopens the document in a new one after the
    /// baseline compiles (`None`: no reopen).
    fn start_cached(&self, _tag: &str, _cache: &Path) -> Option<(Box<dyn std::any::Any>, PathBuf)> {
        None
    }
    /// Lane REOPEN-3: whether each seed's reopens must go on from a stored
    /// S₁ or rung at least once (a reopen fuzz that only ever reopened from
    /// S₀ passed for weeks without testing S₁).
    fn wants_s1(&self) -> bool {
        false
    }
}

/// Lane REOPEN: the step before which a reopen fuzz reopens the document
/// again.
const REOPEN_AGAIN_AT: usize = 4;

/// The most passes a compile runs (`flashtex_engine::incr::MAX_PASSES`).
const MAX_PASSES: i64 = 5;

/// Lane REOPEN: wait (at most 60 s) until the host idle after its compiles
/// has stored what it stores in `cache`: S₁'s ladder (or S₁) whole, no
/// writer's file left; or nothing more comes.
fn wait_stored(cache: &Path) {
    let t0 = Instant::now();
    let names = || -> Vec<String> {
        std::fs::read_dir(cache)
            .map(|d| {
                d.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    // (S₁ is saved once the host has been idle for 2 s)
    std::thread::sleep(Duration::from_millis(2500));
    let mut last = names();
    while t0.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(500));
        let now = names();
        let writing = now.iter().any(|n| n.ends_with(".tmp"));
        let stored = now.iter().any(|n| n.contains(".s1"));
        if !writing && now == last && (stored || t0.elapsed() > Duration::from_secs(10)) {
            return;
        }
        last = now;
    }
}

/// A directory of this process's own, `$TMPDIR/<prefix>-<pid>-<nanos>-<n>`.
/// (`n` counts the calls: two replay tests on parallel threads asked in
/// the same microsecond, macOS's clock resolution, got the same directory,
/// and the second one's `remove_dir_all` took the first's files: "step 1:
/// 7 pages, a scratch compile 0")
fn fresh_dir(prefix: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{n}", std::process::id()))
}

/// xorshift64*: the sequences are the seed's, on every machine.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

/// One step of a sequence: a splice of one file (offsets are clamped when a
/// shrunk sequence replays it on another text), or a revert of every file
/// to the text before step `to` of the sequence.
#[derive(Clone, Debug)]
enum FuzzStep {
    Splice {
        file: String,
        at: usize,
        delete: usize,
        insert: String,
        /// as a COMPILE edit (else written on disk)
        wire: bool,
    },
    Revert {
        to: usize,
    },
    /// Files written (`Some`) or removed (`None`), then splices made, on
    /// disk, in one step (FLASHTEX_FUZZ_REAL: a file added with the
    /// `\input` of it, or taken out with it).
    Files {
        write: Vec<(String, Option<String>)>,
        splices: Vec<(String, usize, usize, String)>,
    },
}

/// `texts` after `s` (a `Splice` or `Files`; offsets clamped to char
/// boundaries as a replay clamps them).
fn fuzz_apply(texts: &[(String, String)], s: &FuzzStep) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = texts.to_vec();
    let splice = |v: &mut Vec<(String, String)>, file: &str, at: usize, del: usize, ins: &str| {
        let i = match v.iter().position(|(f, _)| f == file) {
            Some(i) => i,
            None => {
                v.push((file.to_string(), String::new()));
                v.len() - 1
            }
        };
        let t = &mut v[i].1;
        let mut a = at.min(t.len());
        while !t.is_char_boundary(a) {
            a -= 1;
        }
        let mut e = (a + del).min(t.len());
        while !t.is_char_boundary(e) {
            e += 1;
        }
        t.replace_range(a..e, ins);
    };
    match s {
        FuzzStep::Splice {
            file,
            at,
            delete,
            insert,
            ..
        } => splice(&mut v, file, *at, *delete, insert),
        FuzzStep::Files { write, splices } => {
            for (f, t) in write {
                v.retain(|(g, _)| g != f);
                if let Some(t) = t {
                    v.push((f.clone(), t.clone()));
                }
            }
            for (f, at, del, ins) in splices {
                splice(&mut v, f, *at, *del, ins);
            }
        }
        FuzzStep::Revert { .. } => unreachable!(),
    }
    let main = v[0].0.clone();
    v[1..].sort();
    debug_assert_eq!(v[0].0, main);
    v
}

/// Whether `t` opens as many groups and environments as it closes.
fn balanced(t: &str) -> bool {
    t.matches('{').count() == t.matches('}').count()
        && t.matches("\\begin{").count() == t.matches("\\end{").count()
}

/// FLASHTEX_FUZZ_REAL: an editor's edits rather than a keystroke's -- a
/// burst of words typed, a block of lines pasted or cut, a selection
/// deleted across an environment's `\begin` or `\end`, a preamble line
/// (a package, a length, a class option), a file added with its `\input`
/// or taken out with it, a file an `\InputIfFileExists` looks for made or
/// removed (its name's case changed, for a case-insensitive volume).
/// `None`: nowhere to make one.
fn fuzz_real_step(
    rng: &mut Rng,
    texts: &[(String, String)],
    main: &str,
    fi: usize,
    labels: &mut usize,
    wire: bool,
) -> Option<FuzzStep> {
    let (file, text) = &texts[fi];
    if file.ends_with(".bib") {
        return None;
    }
    let body = if file == main {
        text.find("\\begin{document}").map_or(0, |i| i + 16)
    } else {
        0
    };
    let end = text.find("\\end{document}").unwrap_or(text.len());
    let step = |at: usize, delete: usize, insert: String| FuzzStep::Splice {
        file: file.clone(),
        at,
        delete,
        insert,
        wire,
    };
    let lines: Vec<usize> = std::iter::once(body)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .filter(|&i| i >= body && i < end)
        .collect();
    let pick = |rng: &mut Rng, v: &[usize]| -> Option<usize> {
        (!v.is_empty()).then(|| v[rng.below(v.len())])
    };
    const WORDS: [&str; 12] = [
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
    ];
    match rng.below(100) {
        // a burst of words typed after a word
        k if k < 22 => {
            let ends: Vec<usize> = (body.max(1)..end)
                .filter(|&i| {
                    let b = text.as_bytes();
                    b[i - 1].is_ascii_alphabetic() && b[i] == b' '
                })
                .collect();
            let at = pick(rng, &ends)?;
            let n = 1 + rng.below(8);
            let ins: String = (0..n)
                .map(|_| format!(" {}", WORDS[rng.below(WORDS.len())]))
                .collect();
            Some(step(at, 0, ins))
        }
        // a block of lines pasted (from this file or another source)
        k if k < 40 => {
            let (sf, st) = &texts[rng.below(texts.len())];
            if sf.ends_with(".bib") {
                return None;
            }
            let sb = if sf == main {
                st.find("\\begin{document}").map_or(0, |i| i + 16)
            } else {
                0
            };
            let se = st.find("\\end{document}").unwrap_or(st.len());
            let sl: Vec<usize> = std::iter::once(sb)
                .chain(st.match_indices('\n').map(|(i, _)| i + 1))
                .filter(|&i| i >= sb && i < se)
                .collect();
            if sl.len() < 2 {
                return None;
            }
            // (a balanced block, of a few tries: a selection across an
            // environment's end is a kind of its own)
            let block = (0..6).find_map(|_| {
                let a = rng.below(sl.len() - 1);
                let b = (a + 1 + rng.below(8)).min(sl.len() - 1);
                Some(st[sl[a]..sl[b]].to_string()).filter(|t| balanced(t))
            })?;
            let at = pick(rng, &lines)?;
            Some(step(at, 0, block))
        }
        // a block of lines cut
        k if k < 52 => {
            if lines.len() < 2 {
                return None;
            }
            let (a, b) = (0..6).find_map(|_| {
                let a = rng.below(lines.len() - 1);
                let b = (a + 1 + rng.below(6)).min(lines.len() - 1);
                balanced(&text[lines[a]..lines[b]]).then_some((a, b))
            })?;
            Some(step(lines[a], lines[b] - lines[a], String::new()))
        }
        // a selection deleted across an environment's begin or end
        k if k < 62 => {
            let marks: Vec<usize> = text
                .match_indices("\\begin{")
                .chain(text.match_indices("\\end{"))
                .map(|(i, _)| i)
                .filter(|&i| i >= body && i < end)
                .collect();
            let m = pick(rng, &marks)?;
            let close = m + text[m..].find('}')? + 1;
            let mut a = m.saturating_sub(1 + rng.below(120)).max(body);
            while !text.is_char_boundary(a) {
                a -= 1;
            }
            let mut b = (close + rng.below(80)).min(end);
            while !text.is_char_boundary(b) {
                b += 1;
            }
            Some(step(a, b - a, String::new()))
        }
        // a preamble line
        k if k < 74 && file == main && body > 0 => {
            const PRE: [&str; 9] = [
                "\\usepackage{xcolor}\n",
                "\\usepackage{microtype}\n",
                "\\setlength{\\parskip}{4pt plus 1pt}\n",
                "\\renewcommand{\\baselinestretch}{1.15}\n",
                "\\usepackage{lipsum}\n",
                "\\usepackage[T1]{fontenc}\n",
                "\\setlength{\\parindent}{0pt}\n",
                "\\usepackage{booktabs}\n",
                "\\AtBeginDocument{\\small}\n",
            ];
            let dc = text.find("\\documentclass");
            // (a class option, sometimes: 11pt put in or taken out)
            if let Some(dc) = dc.filter(|_| rng.chance(25)) {
                let line_end = dc + text[dc..].find('\n')?;
                let l = &text[dc..line_end];
                return Some(if let Some(o) = l.find("11pt,") {
                    step(dc + o, 5, String::new())
                } else if let Some(o) = l.find('[') {
                    step(dc + o + 1, 0, "11pt,".into())
                } else {
                    step(dc + 14, 0, "[11pt]".into())
                });
            }
            let at = text[..body - 16].rfind('\n').map_or(0, |i| i + 1);
            Some(step(at, 0, PRE[rng.below(PRE.len())].into()))
        }
        // a file added with its \input, or an added one taken out with it
        k if k < 88 => {
            let added: Vec<&String> = texts
                .iter()
                .map(|(f, _)| f)
                .filter(|f| f.starts_with("fzfile"))
                .collect();
            if !added.is_empty() && rng.chance(40) {
                let f = added[rng.below(added.len())].clone();
                let stem = f.trim_end_matches(".tex");
                let mut splices = vec![];
                for (g, t) in texts {
                    for cmd in ["input", "include"] {
                        let pat = format!("\\{cmd}{{{stem}}}\n");
                        if let Some(i) = t.find(&pat) {
                            splices.push((g.clone(), i, pat.len(), String::new()));
                        }
                    }
                }
                return Some(FuzzStep::Files {
                    write: vec![(f, None)],
                    splices,
                });
            }
            // (an included file taken away, its `\input` or `\include` left:
            // TeX stops at it, until an undo puts the file back)
            let others: Vec<&String> = texts
                .iter()
                .map(|(f, _)| f)
                .filter(|f| *f != main && f.ends_with(".tex") && !f.starts_with("fzfile"))
                .collect();
            if !others.is_empty() && rng.chance(15) {
                return Some(FuzzStep::Files {
                    write: vec![(others[rng.below(others.len())].clone(), None)],
                    splices: vec![],
                });
            }
            *labels += 1;
            let n = *labels;
            let name = format!("fzfile{n}");
            let at = pick(rng, &lines)?;
            // (an `\include` where the document has them: its own `.aux`)
            let include = texts.iter().any(|(_, t)| t.contains("\\include{")) && rng.chance(50);
            if include && file == main {
                let content = format!(
                    "\\section{{Included {n}}}\\label{{fzadd{n}}}\nAn included file's text, see \
                     page~\\pageref{{fzadd{n}}}.\n"
                );
                return Some(FuzzStep::Files {
                    write: vec![(format!("{name}.tex"), Some(content))],
                    splices: vec![(file.clone(), at, 0, format!("\\include{{{name}}}\n"))],
                });
            }
            let content = format!(
                "\\section{{Added {n}}}\\label{{fzadd{n}}}\nA paragraph of an added file, \
                 with a reference to Section~\\ref{{fzadd{}}} and some words to wrap.\n",
                1 + rng.below(n)
            );
            Some(FuzzStep::Files {
                write: vec![(format!("{name}.tex"), Some(content))],
                splices: vec![(file.clone(), at, 0, format!("\\input{{{name}}}\n"))],
            })
        }
        // a file an \InputIfFileExists looks for: the test put in, or the
        // file made (its name's case varied) or removed
        _ => {
            let has = texts
                .iter()
                .any(|(_, t)| t.contains("\\InputIfFileExists{fzopt}"));
            if !has {
                let at = pick(rng, &lines)?;
                return Some(step(
                    at,
                    0,
                    "\\InputIfFileExists{fzopt}{}{\\textit{(no option file)}}\n".into(),
                ));
            }
            let present: Vec<String> = texts
                .iter()
                .map(|(f, _)| f.clone())
                .filter(|f| f.eq_ignore_ascii_case("fzopt.tex"))
                .collect();
            if let Some(f) = present.first().filter(|_| rng.chance(50)) {
                return Some(FuzzStep::Files {
                    write: vec![(f.clone(), None)],
                    splices: vec![],
                });
            }
            const NAMES: [&str; 3] = ["fzopt.tex", "FzOpt.tex", "FZOPT.tex"];
            let mut write: Vec<(String, Option<String>)> =
                present.into_iter().map(|f| (f, None)).collect();
            *labels += 1;
            write.push((
                NAMES[rng.below(NAMES.len())].to_string(),
                Some(format!("Option file version {}.\n", *labels)),
            ));
            Some(FuzzStep::Files {
                write,
                splices: vec![],
            })
        }
    }
}

/// The document's editable sources: the main file and the `.tex` files
/// under its directory (what it `\input`s or `\include`s).
fn fuzz_sources(proj: &Path, main: &str) -> Vec<String> {
    let mut v = vec![main.to_string()];
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        for e in std::fs::read_dir(proj.join(&rel)).unwrap().flatten() {
            let r = rel.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                stack.push(r);
            } else if r.extension().is_some_and(|x| x == "tex" || x == "bib") {
                let s = r.to_string_lossy().into_owned();
                if s != main {
                    v.push(s);
                }
            }
        }
    }
    v[1..].sort();
    v
}

/// Byte offsets inside words (between two ASCII letters) of `text`, from
/// `lo` on; not in a control word's name or an environment's (`\begin{..}`,
/// `\end{..}`): a name broken is an edit kind of its own, and the error
/// it gives stays until a revert mends it.
fn inside_words(text: &str, lo: usize) -> Vec<usize> {
    let b = text.as_bytes();
    let mut v = vec![];
    let mut run = 0;
    for i in 1..b.len() {
        if !b[i - 1].is_ascii_alphabetic() {
            run = i;
        }
        if i < lo || !b[i - 1].is_ascii_alphabetic() || !b[i].is_ascii_alphabetic() {
            continue;
        }
        // (`run`, the word's first letter, is ASCII: a char boundary)
        let name = run > 0
            && (b[run - 1] == b'\\'
                || text[..run].ends_with("\\begin{")
                || text[..run].ends_with("\\end{"));
        if !name && !names_a_file(text, i) {
            v.push(i);
        }
    }
    v
}

/// Whether offset `i` is in the name of a file that `text` loads there: a
/// class, a package, a theme, an `\input` or `\include`. A letter typed or
/// deleted there names a file that does not exist, and TeX stops before
/// the first page -- on both sides alike, so that the steps until a revert
/// would compare no page.
fn names_a_file(text: &str, i: usize) -> bool {
    let ls = text[..i].rfind('\n').map_or(0, |k| k + 1);
    let Some(bs) = text[ls..i].rfind('\\').map(|k| ls + k) else {
        return false;
    };
    let name: String = text[bs + 1..i]
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    let loads = matches!(
        name.as_str(),
        "documentclass"
            | "usepackage"
            | "RequirePackage"
            | "input"
            | "include"
            | "includegraphics"
            | "bibliography"
            | "bibliographystyle"
            | "addbibresource"
    ) || (name.starts_with("use") && name.ends_with("theme"));
    // (in its arguments, up to the closing brace)
    loads && !text[bs + 1 + name.len()..i].contains('}')
}

/// FNV-1a, 64 bits: a document's name as a number for its sequences' seed.
fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The keys of a `.bib` text's entries (`@type{key,`).
fn bib_keys(t: &str) -> Vec<String> {
    t.match_indices('@')
        .filter_map(|(i, _)| {
            let r = &t[i..];
            let open = r.find('{')?;
            let key = r[open + 1..].split(',').next()?.trim();
            (!key.is_empty() && !key.contains(['\n', '}', ' '])).then(|| key.to_string())
        })
        .collect()
}

/// A `.bib` edit: letters typed into an author, a year changed, an entry
/// added (keyed as the citations of `fuzz_step` that the `.bib` lacks) or
/// one taken out.
fn fuzz_bib_step(
    rng: &mut Rng,
    file: &str,
    text: &str,
    keys: &[String],
    labels: &mut usize,
    wire: bool,
) -> FuzzStep {
    let step = |at: usize, delete: usize, insert: String| FuzzStep::Splice {
        file: file.to_string(),
        at,
        delete,
        insert,
        wire,
    };
    let field = |name: &str| -> Vec<(usize, usize)> {
        text.match_indices(name)
            .filter_map(|(i, _)| {
                let open = i + text[i..].find('{')? + 1;
                Some((open, open + text[open..].find('}')?))
            })
            .collect()
    };
    let entries: Vec<usize> = text
        .match_indices('@')
        .map(|(i, _)| i)
        .filter(|&i| i == 0 || text.as_bytes()[i - 1] == b'\n')
        .collect();
    match rng.below(100) {
        k if k < 40 => {
            let authors = field("author");
            if !authors.is_empty() {
                let (a, b) = authors[rng.below(authors.len())];
                let inside: Vec<usize> = inside_words(&text[..b], a);
                if !inside.is_empty() {
                    let at = inside[rng.below(inside.len())];
                    let ins: String = (0..1 + rng.below(2))
                        .map(|_| (b'a' + rng.below(26) as u8) as char)
                        .collect();
                    return step(at, 0, ins);
                }
            }
        }
        k if k < 60 => {
            let years = field("year");
            if !years.is_empty() {
                let (a, b) = years[rng.below(years.len())];
                return step(a, b - a, format!("{}", 1950 + rng.below(76)));
            }
        }
        k if k < 80 && entries.len() > 1 => {
            let i = rng.below(entries.len());
            let a = entries[i];
            let b = entries.get(i + 1).copied().unwrap_or(text.len());
            return step(a, b - a, String::new());
        }
        _ => {}
    }
    // an entry added: one cited and missing, or a new one
    let n = 1 + rng.below((*labels).max(1));
    let key = format!("fz{n}");
    let key = if keys.contains(&key) {
        *labels += 1;
        format!("fz{}", *labels)
    } else {
        key
    };
    step(
        text.len(),
        0,
        format!(
            "\n@article{{{key},\n  author = {{Fuzz Author}},\n  title = {{A Fuzzed Title}},\n  \
             journal = {{Journal of Edits}},\n  year = {{{}}}\n}}\n",
            1990 + rng.below(30)
        ),
    )
}

/// The next step for `texts` (the sources' current text), near `last` (the
/// last edit's file and offset) unless the step jumps.
fn fuzz_step(
    rng: &mut Rng,
    texts: &[(String, String)],
    main: &str,
    last: &mut Option<(usize, usize)>,
    done: usize,
    labels: &mut usize,
) -> FuzzStep {
    // (a file taken out moves the others' places)
    if last.is_some_and(|(f, _)| f >= texts.len()) {
        *last = None;
    }
    // FLASHTEX_FUZZ_REAL: an undo of the last step, often (an edit that
    // broke the document is mended soon, as an author would)
    let real = std::env::var_os("FLASHTEX_FUZZ_REAL").is_some();
    if real && done > 1 && rng.chance(15) {
        return FuzzStep::Revert { to: done - 2 };
    }
    if std::env::var_os("FLASHTEX_FUZZ_INTERLEAVE").is_some() {
        if CUT.with(|c| c.replace(false)) && done > 1 {
            return FuzzStep::Revert { to: done - 2 };
        }
        if rng.chance(15) {
            if let Some(s) = fuzz_cut_step(rng, texts, main) {
                CUT.with(|c| c.set(true));
                return s;
            }
        }
    }
    if done > 1 && rng.chance(12) {
        return FuzzStep::Revert {
            to: rng.below(done),
        };
    }
    let wire = rng.chance(50);
    // which file: the last one mostly, another sometimes (a `.bib` file
    // less often, so that its edits mix with the text's)
    let leave = |f: usize| if texts[f].0.ends_with(".bib") { 50 } else { 25 };
    let fi = match *last {
        Some((f, _)) if texts.len() < 2 || !rng.chance(leave(f)) => f,
        // (another file than the last)
        Some((f, _)) => (f + 1 + rng.below(texts.len() - 1)) % texts.len(),
        None => rng.below(texts.len()),
    };
    // FLASHTEX_FUZZ_REAL: an editor's edits, two steps in five (the draw
    // only then, so that the default sequences stay as they were)
    if real && rng.chance(40) {
        if let Some(s) = fuzz_real_step(rng, texts, main, fi, labels, wire) {
            if let FuzzStep::Splice { at, .. } = &s {
                *last = Some((fi, *at));
            }
            return s;
        }
    }
    // FLASHTEX_FUZZ_BIAS: a third of the steps from the kinds that broke
    // things lately (recoverable errors, files gone and back, tikz, beamer
    // overlays, index terms; lane fuzz-2)
    if std::env::var_os("FLASHTEX_FUZZ_BIAS").is_some() {
        if let Some(s) = fuzz_bias_step(rng, texts, main, fi, done, labels, wire) {
            if let FuzzStep::Splice { at, .. } = &s {
                *last = Some((fi, *at));
            }
            return s;
        }
    }
    let (file, text) = &texts[fi];
    // the `.bib` keys, for citations
    let keys: Vec<String> = texts
        .iter()
        .filter(|(f, _)| f.ends_with(".bib"))
        .flat_map(|(_, t)| bib_keys(t))
        .collect();
    if file.ends_with(".bib") {
        let s = fuzz_bib_step(rng, file, text, &keys, labels, wire);
        if let FuzzStep::Splice { at, .. } = &s {
            *last = Some((fi, *at));
        }
        return s;
    }
    let body = if file == main {
        text.find("\\begin{document}").map_or(0, |i| i + 16)
    } else {
        0
    };
    // FLASHTEX_FUZZ_PAGES=<percent> (lane incr-8, AUX-SHIFT): a blank page
    // added at the start of a line, which changes the page count the `.aux`
    // stores (and the pages of the labels after it), or one taken out again
    if let Some(pct) = std::env::var("FLASHTEX_FUZZ_PAGES")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        if rng.chance(pct) {
            const PAGE: &str = "\\clearpage\\null\\clearpage\n";
            let end = text.find("\\end{document}").unwrap_or(text.len());
            let have: Vec<usize> = text
                .match_indices(PAGE)
                .map(|(i, _)| i)
                .filter(|&i| i >= body && i < end)
                .collect();
            let lines: Vec<usize> = text
                .match_indices('\n')
                .map(|(i, _)| i + 1)
                .filter(|&i| i >= body && i < end)
                .collect();
            let s = if !have.is_empty() && rng.chance(40) {
                Some((have[rng.below(have.len())], PAGE.len(), String::new()))
            } else if !lines.is_empty() {
                Some((lines[rng.below(lines.len())], 0, PAGE.to_string()))
            } else {
                None
            };
            if let Some((at, delete, insert)) = s {
                *last = Some((fi, at));
                return FuzzStep::Splice {
                    file: file.clone(),
                    at,
                    delete,
                    insert,
                    wire,
                };
            }
        }
    }
    // `\includeonly`: a chapter put in or taken out of its list
    if let Some(io) = text.find("\\includeonly{").filter(|_| rng.chance(10)) {
        let open = io + "\\includeonly{".len();
        let close = open + text[open..].find('}').unwrap_or(0);
        let names: Vec<&str> = texts
            .iter()
            .flat_map(|(_, t)| t.match_indices("\\include{").map(move |(i, _)| &t[i + 9..]))
            .filter_map(|r| r.split('}').next())
            .collect();
        if !names.is_empty() {
            let n = names[rng.below(names.len())];
            let mut list: Vec<&str> = text[open..close]
                .split(',')
                .filter(|s| !s.is_empty())
                .collect();
            if let Some(k) = list.iter().position(|x| *x == n) {
                list.remove(k);
            } else {
                list.push(n);
            }
            *last = Some((fi, open));
            return FuzzStep::Splice {
                file: file.clone(),
                at: open,
                delete: close - open,
                insert: list.join(","),
                wire,
            };
        }
    }
    let end = text.find("\\end{document}").unwrap_or(text.len());
    // where: near the last edit, or anywhere (a jump)
    let near = |rng: &mut Rng, cands: &[usize]| -> Option<usize> {
        if cands.is_empty() {
            return None;
        }
        if let Some((f, o)) = *last {
            if f == fi && !rng.chance(30) {
                let close: Vec<usize> = cands
                    .iter()
                    .copied()
                    .filter(|&c| c.abs_diff(o) < 400)
                    .collect();
                if !close.is_empty() {
                    return Some(close[rng.below(close.len())]);
                }
            }
        }
        Some(cands[rng.below(cands.len())])
    };
    let words: Vec<usize> = inside_words(text, body)
        .into_iter()
        .filter(|&i| i < end)
        .collect();
    let kind = rng.below(100);
    let step = |at: usize, delete: usize, insert: String| FuzzStep::Splice {
        file: file.clone(),
        at,
        delete,
        insert,
        wire,
    };
    // a fontspec or unicode-math document (the Unicode host): its own
    // edits, a third of the time (the draw only there, so that the other
    // documents' sequences stay as they were)
    let unicode = texts.iter().any(|(_, t)| {
        t.contains("\\usepackage{fontspec}") || t.contains("\\usepackage{unicode-math}")
    });
    let s = if unicode && rng.chance(35) {
        fuzz_unicode_step(rng, text, body, end, labels, &near, &step, &words)
    } else if kind < 35 {
        // letters typed into a word
        near(rng, &words).map(|at| {
            let n = 1 + rng.below(3);
            let ins: String = (0..n)
                .map(|_| (b'a' + rng.below(26) as u8) as char)
                .collect();
            step(at, 0, ins)
        })
    } else if kind < 55 {
        // letters deleted from a word (both sides stay letters)
        near(rng, &words).map(|at| {
            let b = text.as_bytes();
            let mut n = 1 + rng.below(2);
            while n > 0 && !(at + n < b.len() && b[at + n].is_ascii_alphabetic()) {
                n -= 1;
            }
            step(at, n.max(1).min(b.len() - at), String::new())
        })
    } else if kind < 65 {
        // a control sequence's name broken (a letter in it), or mended by
        // a later revert
        let cs: Vec<usize> = text
            .match_indices('\\')
            .map(|(i, _)| i + 2)
            .filter(|&i| {
                i < end
                    && i >= body
                    && text
                        .as_bytes()
                        .get(i - 1)
                        .is_some_and(|c| c.is_ascii_alphabetic())
                    && text
                        .as_bytes()
                        .get(i)
                        .is_some_and(|c| c.is_ascii_alphabetic())
            })
            .collect();
        near(rng, &cs).map(|at| step(at, 0, "x".into()))
    } else if kind < 73 && file == main && body > 0 {
        // the preamble: a definition, a comment, or a letter of a word
        let at = text[..body - 16].rfind('\n').map_or(0, |i| i + 1);
        let pre: Vec<usize> = inside_words(text, 0)
            .into_iter()
            .filter(|&i| i < body - 16)
            .collect();
        Some(match rng.below(3) {
            // (a new name each time: `\newcommand` of a defined one is an
            // error that would stay)
            0 => {
                *labels += 1;
                step(
                    at,
                    0,
                    format!("\\newcommand\\fuzz{}{{x}}\n", roman_fuzz(*labels)),
                )
            }
            1 => step(at, 0, "% a preamble comment\n".into()),
            _ => match near(rng, &pre) {
                Some(p) => step(p, 0, "q".into()),
                None => step(at, 0, "% a preamble comment\n".into()),
            },
        })
    } else if kind < 90 {
        // the .aux: a label, a reference to one, a citation, a section
        let lines: Vec<usize> = std::iter::once(body)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .filter(|&i| i >= body && i < end)
            .collect();
        near(rng, &lines).map(|at| {
            *labels += 1;
            let n = *labels;
            let ins = match rng.below(4) {
                0 => format!("\\label{{fz{n}}}"),
                1 => format!(
                    "See~\\ref{{fz{}}} on page~\\pageref{{fz{}}}.\n",
                    n / 2,
                    n / 2
                ),
                // (a key of the `.bib` half the time, else one it lacks)
                2 if !keys.is_empty() && rng.chance(50) => {
                    format!("\\cite{{{}}}\n", keys[rng.below(keys.len())])
                }
                2 => format!("\\cite{{fz{}}}\n", 1 + rng.below(n)),
                _ => format!("\\section{{Fuzz {n}}}\\label{{fz{n}}}\n"),
            };
            step(at, 0, ins)
        })
    } else if kind < 95 && text.contains("\\index{") {
        // an index term: one added after a word, or one taken out
        let terms: Vec<(usize, usize)> = text
            .match_indices("\\index{")
            .filter_map(|(i, _)| Some((i, i + text[i..].find('}')? + 1)))
            .filter(|&(i, _)| i >= body && i < end)
            .collect();
        if rng.chance(60) || terms.is_empty() {
            let ends: Vec<usize> = (body.max(1)..end)
                .filter(|&i| {
                    let b = text.as_bytes();
                    b[i - 1].is_ascii_alphabetic() && !b[i].is_ascii_alphabetic()
                })
                .collect();
            const TERMS: [&str; 6] = [
                "glue",
                "badness",
                "fuzz term",
                "page",
                "penalty!widow",
                "zeta function",
            ];
            near(rng, &ends).map(|at| {
                step(
                    at,
                    0,
                    format!("\\index{{{}}}", TERMS[rng.below(TERMS.len())]),
                )
            })
        } else {
            let (a, b) = terms[rng.below(terms.len())];
            Some(step(a, b - a, String::new()))
        }
    } else {
        // a paragraph break, or two lines joined
        let nl: Vec<usize> = text
            .match_indices('\n')
            .map(|(i, _)| i)
            .filter(|&i| i >= body && i < end)
            .collect();
        near(rng, &nl).map(|at| {
            if rng.chance(50) {
                step(at, 0, "\n".into())
            } else {
                step(at, 1, " ".into())
            }
        })
    };
    let s = s.unwrap_or_else(|| step(body.min(end), 0, "\n% nothing to edit here\n".into()));
    if let FuzzStep::Splice { at, .. } = &s {
        *last = Some((fi, *at));
    }
    s
}

thread_local! {
    /// FLASHTEX_FUZZ_BIAS: the last step took a source file away; the next
    /// puts it back, often (a `git checkout` of another branch and back).
    static GONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// The last step was [`fuzz_cut_step`]'s: the next takes it back.
    static CUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// FLASHTEX_FUZZ_INTERLEAVE: some paragraphs cut, for the next step to put
/// back while the compile without them runs. The pages are then the ones
/// before the cut, and so must be the lines they name (#3407, #3416). `None`: no
/// run of paragraphs that opens what it closes.
fn fuzz_cut_step(rng: &mut Rng, texts: &[(String, String)], main: &str) -> Option<FuzzStep> {
    let (file, text) = &texts[rng.below(texts.len())];
    if file.ends_with(".bib") {
        return None;
    }
    let body = match text.find("\\begin{document}") {
        Some(i) => i,
        None if file == main => return None,
        None => 0,
    };
    let ends: Vec<usize> = text[body..]
        .match_indices("\n\n")
        .map(|(i, _)| body + i)
        .collect();
    (0..20).find_map(|_| {
        let first = rng.below(ends.len().max(1));
        let last = first + 1 + rng.below(8);
        let (at, end) = (*ends.get(first)?, *ends.get(last)?);
        let cut = &text[at..end];
        (balanced(cut) && !cut.contains("\\end{document}")).then(|| FuzzStep::Splice {
            file: file.clone(),
            at,
            delete: end - at,
            insert: String::new(),
            wire: true,
        })
    })
}

/// FLASHTEX_FUZZ_BIAS's steps, a third of the time (`None`: not this time,
/// or nowhere to make one): a file taken away put back; a recoverable error
/// typed (an undefined control sequence, a `^` outside math, a stray `}`)
/// or taken out; a source file taken away; a tikz coordinate changed; a
/// beamer `\pause`, overlay or frame; an index term changed.
fn fuzz_bias_step(
    rng: &mut Rng,
    texts: &[(String, String)],
    main: &str,
    fi: usize,
    done: usize,
    labels: &mut usize,
    wire: bool,
) -> Option<FuzzStep> {
    if GONE.with(|g| g.replace(false)) && done >= 2 && rng.chance(70) {
        return Some(FuzzStep::Revert { to: done - 2 });
    }
    // (FLASHTEX_FUZZ_BIAS=<percent>: how often; 35 by default)
    let pct = std::env::var("FLASHTEX_FUZZ_BIAS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(35);
    if !rng.chance(pct) {
        return None;
    }
    let (file, text) = &texts[fi];
    if file.ends_with(".bib") {
        return None;
    }
    let body = if file == main {
        text.find("\\begin{document}").map_or(0, |i| i + 16)
    } else {
        0
    };
    let end = text.find("\\end{document}").unwrap_or(text.len());
    let step = |at: usize, delete: usize, insert: String| FuzzStep::Splice {
        file: file.clone(),
        at,
        delete,
        insert,
        wire,
    };
    let pick = |rng: &mut Rng, v: &[usize]| -> Option<usize> {
        (!v.is_empty()).then(|| v[rng.below(v.len())])
    };
    let b = text.as_bytes();
    let word_starts: Vec<usize> = (body.max(1)..end)
        .filter(|&i| b[i].is_ascii_alphabetic() && b[i - 1] == b' ')
        .collect();
    match rng.below(100) {
        // a recoverable error typed
        k if k < 25 => {
            let errs = ["\\fuzzundef ", "^2 ", "}"];
            let e = errs[rng.below(errs.len())];
            let at = pick(rng, &word_starts)?;
            Some(step(at, 0, e.into()))
        }
        // one taken out
        k if k < 38 => {
            let found: Vec<(usize, usize)> = ["\\fuzzundef ", "^2 "]
                .iter()
                .flat_map(|e| text.match_indices(e).map(|(i, m)| (i, m.len())))
                .collect();
            let (a, n) = *found.get(rng.below(found.len().max(1)))?;
            Some(step(a, n, String::new()))
        }
        // a source file taken away (the next step puts it back, often)
        k if k < 52 => {
            let others: Vec<&String> = texts
                .iter()
                .map(|(f, _)| f)
                .filter(|f| *f != main && f.ends_with(".tex"))
                .collect();
            let f = others.get(rng.below(others.len().max(1)))?;
            GONE.with(|g| g.set(true));
            Some(FuzzStep::Files {
                write: vec![((*f).clone(), None)],
                splices: vec![],
            })
        }
        // a tikz coordinate or number changed
        k if k < 68 => {
            let digits: Vec<usize> = text
                .match_indices("\\begin{tikzpicture}")
                .flat_map(|(a, _)| {
                    let e = a + text[a..].find("\\end{tikzpicture}").unwrap_or(0);
                    (a..e).filter(|&i| b[i].is_ascii_digit())
                })
                .collect();
            let at = pick(rng, &digits)?;
            Some(step(at, 1, format!("{}", 1 + rng.below(9))))
        }
        // beamer: a \pause, an overlay changed, a frame added
        k if k < 84 => {
            let frames: Vec<usize> = text
                .match_indices("\\begin{frame}")
                .map(|(i, _)| i)
                .filter(|&i| i >= body && i < end)
                .collect();
            if frames.is_empty() {
                return None;
            }
            match rng.below(3) {
                0 => {
                    let overlays: Vec<usize> = text
                        .match_indices("<")
                        .map(|(i, _)| i + 1)
                        .filter(|&i| i < end && b.get(i).is_some_and(u8::is_ascii_digit))
                        .collect();
                    let at = pick(rng, &overlays)?;
                    Some(step(at, 1, format!("{}", 1 + rng.below(4))))
                }
                1 => {
                    let at = pick(rng, &word_starts)?;
                    Some(step(at, 0, "\\pause ".into()))
                }
                _ => {
                    *labels += 1;
                    let at = pick(rng, &frames)?;
                    Some(step(
                        at,
                        0,
                        format!(
                            "\\begin{{frame}}{{Fuzz {n}}}\\label{{fzf{n}}}\nA new frame \\pause with \
                             two steps.\n\\end{{frame}}\n",
                            n = *labels
                        ),
                    ))
                }
            }
        }
        // an index term changed, or one added
        _ => {
            let terms: Vec<usize> = text
                .match_indices("\\index{")
                .map(|(i, _)| i + 7)
                .filter(|&i| i < end)
                .collect();
            let t = pick(rng, &terms)?;
            if rng.chance(50) {
                Some(step(
                    t,
                    0,
                    format!("{}", (b'a' + rng.below(26) as u8) as char),
                ))
            } else {
                let at = pick(rng, &word_starts)?;
                Some(step(at, 0, "\\index{fuzz term}".into()))
            }
        }
    }
}

/// A fontspec or unicode-math document's own edits: non-ASCII text typed
/// into a word or after one, a non-ASCII character taken out, a font's
/// options changed (`\setmainfont{..}[..]` and its kin, in the preamble or
/// the body), a font changed mid-document, or math, in another math
/// version where the document declares them. `None`: nowhere to edit.
#[allow(clippy::too_many_arguments)]
fn fuzz_unicode_step(
    rng: &mut Rng,
    text: &str,
    body: usize,
    end: usize,
    labels: &mut usize,
    near: &dyn Fn(&mut Rng, &[usize]) -> Option<usize>,
    step: &dyn Fn(usize, usize, String) -> FuzzStep,
    words: &[usize],
) -> Option<FuzzStep> {
    // (Latin with accents and ligatures, Greek, Cyrillic, Devanagari,
    // Chinese: a font without them says so in the log, as XeTeX does)
    const TEXT: [&str; 12] = [
        "é",
        "ß",
        "ø",
        "ﬁ",
        "—",
        "€",
        " naïve café ",
        " Ἑλληνικά ",
        " Привет мир ",
        " नमस्ते दुनिया ",
        " 中文排版测试 ",
        " “quoted” ",
    ];
    const OPTS: [&str; 10] = [
        "Numbers=OldStyle",
        "Numbers=Lining",
        "LetterSpace=6",
        "Scale=1.1",
        "WordSpace=1.4",
        "Ligatures=Common",
        "Ligatures=NoCommon",
        "Color=336699",
        "FakeBold=2",
        "Letters=SmallCaps",
    ];
    let lines: Vec<usize> = std::iter::once(body)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .filter(|&i| i >= body && i < end)
        .collect();
    let k = rng.below(100);
    if k < 30 {
        return near(rng, words).map(|at| step(at, 0, TEXT[rng.below(TEXT.len())].into()));
    }
    if k < 45 {
        let cands: Vec<usize> = text[body..end]
            .char_indices()
            .filter(|(_, c)| !c.is_ascii())
            .map(|(i, _)| body + i)
            .collect();
        if let Some(at) = near(rng, &cands) {
            let n = text[at..].chars().next().map_or(1, char::len_utf8);
            return Some(step(at, n, String::new()));
        }
    }
    if k < 70 {
        // a declaration's options: `{name}` then `[options]`, or none
        let decls: Vec<(usize, Option<usize>)> = [
            "\\setmainfont",
            "\\setsansfont",
            "\\setmonofont",
            "\\newfontfamily",
            "\\setmathfont",
            "\\fontspec",
        ]
        .iter()
        .flat_map(|d| text.match_indices(*d).map(|(i, _)| i))
        .filter_map(|i| {
            let name = i + text[i..].find('{')?;
            let close = name + text[name..].find('}')? + 1;
            let opts = text[close..]
                .starts_with('[')
                .then(|| text[close..].find(']').map(|e| close + e))
                .flatten();
            Some((close, opts))
        })
        .collect();
        if !decls.is_empty() {
            let (close, opts) = decls[rng.below(decls.len())];
            let o = OPTS[rng.below(OPTS.len())];
            return Some(match opts {
                None => step(close, 0, format!("[{o}]")),
                Some(e) => {
                    let mut parts: Vec<String> = text[close + 1..e]
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let key = |p: &str| p.split('=').next().unwrap_or("").trim().to_string();
                    if let Some(i) = parts.iter().position(|p| p == o) {
                        parts.remove(i);
                    } else if let Some(i) = parts.iter().position(|p| key(p) == key(o)) {
                        parts[i] = o.into();
                    } else {
                        parts.push(o.into());
                    }
                    step(close + 1, e - close - 1, parts.join(", "))
                }
            });
        }
    }
    let at = near(rng, &lines)?;
    if k < 90 || !text.contains("unicode-math") {
        // a font changed mid-document: for a group, or to the end
        *labels += 1;
        let fam = format!("fuzzfam{}", roman_fuzz(*labels));
        let ins = match rng.below(7) {
            0 => "{\\sffamily Sans words, ﬁne and ﬂat.}\n".to_string(),
            1 => "\\fontspec{texgyretermes-regular.otf}\n".to_string(),
            2 => "{\\fontspec{texgyreschola-regular.otf}[Numbers=OldStyle]Schola 1234567890.}\n"
                .to_string(),
            3 => "\\setmainfont{texgyreadventor-regular.otf}\\rmfamily\n".to_string(),
            4 => "{\\addfontfeatures{LetterSpace=8}spaced words}\n".to_string(),
            5 => format!("\\newfontfamily\\{fam}{{texgyreheros-regular.otf}}{{\\{fam} Heros}}\n"),
            _ => "\\normalfont\n".to_string(),
        };
        return Some(step(at, 0, ins));
    }
    // math, in a declared version (`version=`) or the document's
    let versions: Vec<&str> = text
        .match_indices("version=")
        .filter_map(|(i, _)| text[i + 8..].split([']', ',']).next())
        .collect();
    let ins = match rng.below(3) {
        0 if !versions.is_empty() => format!(
            "{{\\mathversion{{{}}}$\\int_0^1 x^2\\,dx = \\frac13$}}\n",
            versions[rng.below(versions.len())]
        ),
        1 => "\\[ \\sum_{k=1}^{n} k^2 = \\frac{n(n+1)(2n+1)}{6} \\]\n".to_string(),
        _ => "$\\symbf{\\alpha} + \\mathbb{R} \\subseteq \\mathcal{F}$\n".to_string(),
    };
    Some(step(at, 0, ins))
}

fn roman_fuzz(mut k: usize) -> String {
    // (a control sequence name of letters only)
    let mut s = String::new();
    loop {
        s.push((b'a' + (k % 26) as u8) as char);
        k /= 26;
        if k == 0 {
            return s;
        }
    }
}

/// The log with TeX's line wrapping undone (a line of `max_print_line`, 79
/// bytes, goes on in the next), `from` replaced by `to` (the copy's
/// directory, the same length, by the host's), and without DESIGN.md
/// §1.1's capacity accounting.
fn fuzz_log(log: &[u8], from: &Path, to: &Path) -> String {
    let raw = String::from_utf8_lossy(log);
    let mut t = String::new();
    for ln in raw.split('\n') {
        t.push_str(ln);
        if ln.len() != 79 {
            t.push('\n');
        }
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    for (a, b) in [
        (from.to_path_buf(), to.to_path_buf()),
        (canon(from), canon(to)),
    ] {
        t = t.replace(&*a.to_string_lossy(), &b.to_string_lossy());
    }
    let mut out = vec![];
    let mut in_block = false;
    for ln in t.split('\n') {
        if ln == "Here is how much of TeX's memory you used:" || ln == "PDF statistics:" {
            in_block = true;
            continue;
        }
        if in_block && ln.starts_with(' ') {
            continue;
        }
        in_block = false;
        match ln.rfind(" bytes).") {
            Some(_) if ln.starts_with("Output written on ") => {
                out.push(ln[..ln.rfind(", ").unwrap_or(ln.len())].to_string())
            }
            _ => out.push(ln.to_string()),
        }
    }
    out.join("\n")
}

/// The document runs external tools (a `.bib`, `\makeindex`): its compiles
/// ask for them (`external_tools: auto`), as the app does.
fn fuzz_tools(proj: &Path, main: &str) -> bool {
    // (FLASHTEX_FUZZ_TOOLS=0: none, as for imakeidx, which runs makeindex
    // itself, so that the steps may interleave)
    if let Ok(v) = std::env::var("FLASHTEX_FUZZ_TOOLS") {
        return v != "0";
    }
    fuzz_sources(proj, main).iter().any(|f| {
        f.ends_with(".bib")
            || std::fs::read_to_string(proj.join(f)).is_ok_and(|t| {
                // (imakeidx runs makeindex itself, through `\write18`, as
                // the makeindex-write18-tikz fixture does)
                t.contains("\\makeindex")
                    && !t.contains("{imakeidx}")
                    && !t.contains("\\write18{makeindex")
            })
    })
}

/// A compile and, with `tools`, the follow-up compiles the host runs after
/// bibtex and makeindex, until it says the cycle is `settled`: the first
/// compile's mode (with `+tools` when a tool ran, whatever its status),
/// the last compile's outcome, and how many tool runs succeeded (status
/// `ok` or `warnings`: a fuzzed `.bib` may make bibtex fail, on both
/// sides alike, but a failed run proves nothing about the reruns).
fn fuzz_cycle(
    c: &mut Client,
    view: &mut View,
    r: &CompileRequest,
    tools: bool,
) -> (String, Outcome, usize) {
    let first = compile(c, view, r);
    let mut mode = first.done.str_field("mode").unwrap_or("?").to_string();
    if !tools {
        return (mode, first, 0);
    }
    let mut last = first;
    let mut ok = 0;
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Tool(t)
                if t.str_field("event") == Some("settled") && t.int_field("id") == Some(r.id) =>
            {
                return (mode, last, ok);
            }
            Event::Tool(t) if t.str_field("event") == Some("done") => {
                if !mode.ends_with("+tools") {
                    mode.push_str("+tools");
                }
                ok += matches!(t.str_field("status"), Some("ok" | "warnings")) as usize;
            }
            ev @ Event::Started(_) => last = receive(c, view, Some(ev)),
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
}

/// `view` (the host's pages, compiled in `base/a/proj` and `base/a/out`)
/// against a scratch compile of a copy in `base/b`: pages, the forms they
/// draw, the log (whose paths, the same length, are put back). With
/// `tools`, the scratch compile starts without the tools' outputs and runs
/// the tools and the compiles after them, latexmk's way. `Err`: the first
/// difference.
fn fuzz_compare(
    host: &dyn FuzzHost,
    sock: &Path,
    view: &View,
    base: &Path,
    main: &str,
    tools: bool,
) -> Result<(), String> {
    // (a document whose `.aux` never settles -- tikzmark's positions that
    // move the picture they mark -- stops its passes where they repeat, so
    // what it ends with depends on the `.aux` it started from: a scratch
    // compile from the output directory as the compile found it, `pre`, is
    // the one to match when the one from its end differs)
    // (and a compile that stops on a fatal error after one in flight that
    // read the same text -- the step's file saved while it ran -- and
    // stopped there too: the second finds the `.aux` the first cut short,
    // as a scratch run after the first would, not `pre`)
    let r = fuzz_compare_from(host, sock, view, base, main, tools, StartFrom::Auto);
    if r.is_err() && base.join("pre").is_dir() {
        for from in [StartFrom::Pre, StartFrom::End, StartFrom::Mid] {
            match fuzz_compare_from(host, sock, view, base, main, tools, from) {
                Ok(()) => return Ok(()),
                Err(e) if std::env::var_os("FLASHTEX_FUZZ_TRACE").is_some() => {
                    let e = &e[..e.len().min(300)];
                    let name = match from {
                        StartFrom::Pre => "pre",
                        StartFrom::Mid => "mid",
                        _ => "the end",
                    };
                    eprintln!("edit fuzz:   from {name}: {e}");
                }
                Err(_) => {}
            }
        }
    }
    r
}

/// FLASHTEX_FUZZ_FILES: the first file of `mine` (the host's output
/// directory) or `theirs` (the scratch compile's) that differs from the
/// other's, `from` read as `to` in `theirs` (paths of the same length);
/// the log is [`fuzz_log`]'s, and `no_pdf` (a fatal error) leaves the PDF out.
fn fuzz_files_differ(
    mine: &Path,
    theirs: &Path,
    from: &Path,
    to: &Path,
    stem: &str,
    no_pdf: bool,
    tools: bool,
) -> Option<String> {
    fn walk(d: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let r = rel.join(e.file_name());
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&e.path(), &r, out);
            } else {
                out.push(r);
            }
        }
    }
    let (mut a, mut b) = (vec![], vec![]);
    walk(mine, Path::new(""), &mut a);
    walk(theirs, Path::new(""), &mut b);
    a.extend(b);
    a.sort();
    a.dedup();
    let swap = |t: Vec<u8>, x: &[u8], y: &[u8]| -> Vec<u8> {
        if x.is_empty() || x == y {
            return t;
        }
        let mut o = Vec::with_capacity(t.len());
        let mut i = 0;
        while i < t.len() {
            if t[i..].starts_with(x) {
                o.extend_from_slice(y);
                i += x.len();
            } else {
                o.push(t[i]);
                i += 1;
            }
        }
        o
    };
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    for r in a {
        let name = r.to_string_lossy().into_owned();
        // (and the PDF a fatal run set aside, the host's own)
        if name == format!("{stem}.log")
            || (no_pdf && name == format!("{stem}.pdf"))
            || name.ends_with(".flashtex-removed")
        {
            continue;
        }
        let x = std::fs::read(mine.join(&r)).ok();
        let y = std::fs::read(theirs.join(&r)).ok().map(|t| {
            let t = swap(
                t,
                from.to_string_lossy().as_bytes(),
                to.to_string_lossy().as_bytes(),
            );
            swap(
                t,
                canon(from).to_string_lossy().as_bytes(),
                canon(to).to_string_lossy().as_bytes(),
            )
        });
        // (a PDF's `/ID` hashes its output file's path, which differs;
        // a tool's log names the folder the host ran it in,
        // `flashtex-tools-<pid>-<n>`)
        let unid = |t: Vec<u8>| -> Vec<u8> {
            if [".blg", ".ilg", ".glg", ".nlg"]
                .iter()
                .any(|x| name.ends_with(x))
            {
                let k = b"flashtex-tools-";
                let mut out = Vec::with_capacity(t.len());
                let mut i = 0;
                while i < t.len() {
                    if t[i..].starts_with(k) {
                        out.extend_from_slice(k);
                        i += k.len();
                        while i < t.len() && (t[i].is_ascii_digit() || t[i] == b'-') {
                            i += 1;
                        }
                    } else {
                        out.push(t[i]);
                        i += 1;
                    }
                }
                return out;
            }
            if !name.ends_with(".pdf") {
                return t;
            }
            let mut t = t;
            let k = b"/ID [<";
            if let Some(i) = t.windows(k.len()).rposition(|w| w == k) {
                for c in &mut t[i + k.len()..] {
                    if *c == b']' {
                        break;
                    }
                    if c.is_ascii_hexdigit() {
                        *c = b'0';
                    }
                }
            }
            t
        };
        // (biber's log stamps each line with the time it took and its
        // header with the date: not compared)
        if name.ends_with(".blg")
            && [&x, &y].iter().any(|t| {
                t.as_ref()
                    .is_some_and(|t| t.windows(9).any(|w| w == b"> INFO - "))
            })
        {
            continue;
        }
        match (x.map(unid), y.map(unid)) {
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) => {
                let k = x
                    .iter()
                    .zip(&y)
                    .position(|(p, q)| p != q)
                    .unwrap_or(x.len().min(y.len()));
                let s = k.saturating_sub(40);
                return Some(format!(
                    "{name} differs at byte {k} ({} vs {} bytes): {:?} vs a scratch compile's {:?}",
                    x.len(),
                    y.len(),
                    String::from_utf8_lossy(&x[s..(k + 40).min(x.len())]),
                    String::from_utf8_lossy(&y[s..(k + 40).min(y.len())])
                ));
            }
            // (the tools' outputs, which the scratch compile starts
            // without: a run that stops before its tools leaves none)
            (Some(_), None)
                if tools
                    && ["bbl", "blg", "ind", "ilg", "gls", "glg", "nls", "nlg"]
                        .iter()
                        .any(|x| name.ends_with(&format!(".{x}"))) => {}
            (Some(_), None) => return Some(format!("{name}: only the host's compile left it")),
            (None, Some(_)) => return Some(format!("{name}: only a scratch compile left it")),
            (None, None) => {}
        }
    }
    None
}

/// The log in `out` is one of a run TeX gave up on.
fn left_by_a_fatal_run(out: &Path, main: &str) -> bool {
    std::fs::read(out.join(format!(
        "{}.log",
        Path::new(main).file_stem().unwrap().to_string_lossy()
    )))
    .is_ok_and(|l| log_says_fatal(&l))
}

/// `pre`: the output directory as the compile about to start finds it. One
/// that TeX gave up on counts as none (`incr::Paused::dead`): the compile
/// after it finds what the one before it found.
fn as_found(out: &Path, base: &Path, main: &str) {
    let pre = base.join("pre");
    if left_by_a_fatal_run(out, main) && pre.is_dir() {
        return;
    }
    let _ = std::fs::remove_dir_all(&pre);
    copy_dir(out, &pre);
}

/// The output directory a scratch compile in [`fuzz_compare`] starts from.
#[derive(Clone, Copy, PartialEq)]
enum StartFrom {
    /// `pre` after a fatal error, else as the compile left it.
    Auto,
    /// `pre`, the output directory as the compile found it.
    Pre,
    /// As the compile left it.
    End,
    /// `mid`, as a stopped compile before it left it.
    Mid,
}

#[allow(clippy::too_many_arguments)]
fn fuzz_compare_from(
    host: &dyn FuzzHost,
    sock: &Path,
    view: &View,
    base: &Path,
    main: &str,
    tools: bool,
    from: StartFrom,
) -> Result<(), String> {
    let (proj, out) = (base.join("a/proj"), base.join(outdir("a")));
    let (proj, out) = (proj.as_path(), out.as_path());
    // (`b` and `c` by turns: the scratch host holds one document, so a
    // directory other than the last one's compiles cold)
    // (by thread: replays on parallel threads each have their own scratch
    // host)
    thread_local! {
        static TURN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    let copy = if TURN.with(|t| t.replace(!t.get())) {
        "c"
    } else {
        "b"
    };
    let (p2, o2) = (base.join(copy).join("proj"), base.join(outdir(copy)));
    let _ = std::fs::remove_dir_all(base.join(copy));
    copy_dir(proj, &p2);
    copy_dir(out, &o2);
    // (a compile that stopped on a fatal error runs no further pass, as
    // latexmk stops after a run with errors (#2815): the files it cut short
    // are not read again, so the scratch compile starts from the output
    // directory as the compile found it, `pre`)
    let fatal = left_by_a_fatal_run(out, main);
    let snap = if from == StartFrom::Mid { "mid" } else { "pre" };
    if ((fatal && from == StartFrom::Auto) || from == StartFrom::Pre || from == StartFrom::Mid)
        && base.join(snap).is_dir()
    {
        let _ = std::fs::remove_dir_all(&o2);
        copy_dir(&base.join(snap), &o2);
        // (FLASHTEX_FUZZ_INPLACE: the sources as they are now, and none
        // that is gone since)
        if o2 == p2 {
            for f in fuzz_sources(&p2, main) {
                if !proj.join(&f).is_file() {
                    let _ = std::fs::remove_file(p2.join(&f));
                }
            }
            for f in fuzz_sources(proj, main) {
                let _ = std::fs::copy(proj.join(&f), p2.join(&f));
            }
        }
    }
    let stem = Path::new(main)
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    // (the scratch compile writes its own log: a copy of the host's would
    // compare equal however the scratch compile went)
    let _ = std::fs::remove_file(o2.join(format!("{stem}.log")));
    // (not after a fatal stop: neither run gets to its tools, and both
    // read the `.bbl` the last run left -- biblatex at `\begin{document}`)
    if tools && !fatal {
        // (the tools' outputs made again: the scratch compile runs bibtex
        // and makeindex itself; the `.aux` files stay, which LaTeX reads
        // as the last run left them -- an `\includeonly` keeps the parts it
        // leaves out by theirs)
        for e in std::fs::read_dir(&o2).unwrap().flatten() {
            let p = e.path();
            if p.extension()
                .is_some_and(|x| ["bbl", "blg", "ind", "ilg"].iter().any(|t| x == *t))
            {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    let r = (|| {
        let mut s = Client::connect(sock).map_err(|e| e.to_string())?;
        let mut sv = View::default();
        let rs = host.scratch(&p2, &o2, main, tools);
        let (mode, so, _) = fuzz_cycle(&mut s, &mut sv, &rs, tools);
        let _ = s.bye();
        // (a document that does not settle -- each pass moves what the next
        // reads, as a `remember picture` that is not an overlay does --
        // stops after the last pass allowed, as a run from scratch does,
        // and what it shows depends on how many passes it ran from where:
        // not compared; lane fuzz-3, the same in pdflatex)
        if so.done.int_field("passes") >= Some(MAX_PASSES) {
            if std::env::var_os("FLASHTEX_FUZZ_TRACE").is_some() {
                eprintln!("edit fuzz:   (unsettled: the scratch compile ran {MAX_PASSES} passes)");
            }
            return Ok(());
        }
        // (a harness fault, not the host's: say so)
        // (with `tools`, "cold+tools": the scratch compile ran them)
        // (a document that stops before its `\bibliography` -- a file it
        // inputs taken away -- runs no tool: "cold" then, and no page of it
        // reads a `.bbl`)
        let want = if tools { "cold+tools" } else { "cold" };
        assert!(
            mode == want
                || (tools && mode == "cold" && so.done.str_field("status") == Some("error")),
            "the scratch compile was not {want} ({mode}): {}",
            so.done
        );
        // (a run that stopped on a fatal error has no PDF, and its DONE
        // keeps the pages the client showed, or the ones it sent if more,
        // #2218: the pages it sent must be the scratch compile's, and the
        // old ones after them stay -- a scratch compile has none)
        let no_pdf = so.done.str_field("status") == Some("error")
            && std::fs::read(o2.join(format!("{stem}.log"))).is_ok_and(|l| log_says_fatal(&l));
        if sv.count != view.count && !(no_pdf && view.count > sv.count) {
            return Err(format!(
                "{} pages, a scratch compile {}",
                view.count, sv.count
            ));
        }
        for i in 0..sv.count as u32 {
            if !view.pages.contains_key(&i) {
                return Err(format!("page {i} missing"));
            }
            let a = resolve(view, i, proj, out);
            let b = resolve(&sv, i, &p2, &o2);
            // (a run that stopped on a fatal error never wrote what its
            // pages name at the end of the document -- pgf's and the
            // tagging code's ExtGState resources: a scratch run's page
            // says `gs` is unsupported, INCOMPLETE, where the page the host
            // kept from its last complete run drew it; lane fuzz-3,
            // beamer-multi and a tagged paper. Only what an ExtGState sets
            // is left out of the comparison: `same_but_ext_gstate`)
            if a != b && no_pdf {
                if let Err(e) = same_but_ext_gstate(&a, &b) {
                    return Err(format!("page {i}: {e} ({})", describe_difference(&a, &b)));
                }
                if std::env::var_os("FLASHTEX_FUZZ_TRACE").is_some() {
                    eprintln!("edit fuzz:   (fatal: page {i} equal but for its ExtGStates)");
                }
                continue;
            }
            if a != b {
                return Err(format!("page {i}: {}", describe_difference(&a, &b)));
            }
        }
        // (a log missing on both sides is not a match)
        let log = |d: &Path, whose: &str| {
            std::fs::read(d.join(format!("{stem}.log")))
                .map_err(|e| format!("{whose} {stem}.log: {e}"))
        };
        let (mine, theirs) = (
            fuzz_log(&log(out, "the host's")?, &base.join("a"), &base.join("a")),
            fuzz_log(
                &log(&o2, "a scratch compile's")?,
                &base.join(copy),
                &base.join("a"),
            ),
        );
        // (main memory exhausted on both sides: where it runs out depends on
        // where the run's nodes lie, which a convergence need not keep --
        // free memory is not compared and the node graphs only up to
        // isomorphism, DESIGN.md §5.3)
        const FULL: &str = "TeX capacity exceeded, sorry [main memory size=";
        if mine != theirs && !(mine.contains(FULL) && theirs.contains(FULL)) {
            let k = mine
                .lines()
                .zip(theirs.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(mine.lines().count().min(theirs.lines().count()));
            return Err(format!(
                "the log differs at line {}: {:?} vs a scratch compile's {:?} (status {:?})",
                k + 1,
                mine.lines().nth(k),
                theirs.lines().nth(k),
                so.done.str_field("status")
            ));
        }
        // FLASHTEX_FUZZ_FILES: every other file the compiles leave in the
        // output directory byte for byte too (the PDF, whose object numbers
        // and sizes the pages and the log do not show, the `.aux`, `.toc`,
        // the tools' outputs), the scratch side's paths put back
        if std::env::var_os("FLASHTEX_FUZZ_FILES").is_some() && o2 != p2 {
            if let Some(e) = fuzz_files_differ(
                out,
                &o2,
                &base.join(copy),
                &base.join("a"),
                &stem,
                no_pdf,
                tools,
            ) {
                return Err(e);
            }
        }
        Ok(())
    })();
    // FLASHTEX_FUZZ_KEEP: a failing step's directories stay, for a look
    if r.is_ok() || std::env::var_os("FLASHTEX_FUZZ_KEEP").is_none() {
        let _ = std::fs::remove_dir_all(base.join(copy));
    }
    r
}

/// What a replay compiled: the compiles by mode; `paged`, the steps whose
/// compile was incremental (neither cold nor unchanged) and had pages, in
/// any status; `live`, those of them that were `ok` -- the steps that test
/// the incremental host (a name broken stays in error until a revert mends
/// it, so a sequence may have no `live` step; a seed may not); and the
/// tool runs that succeeded before the first edit (`baseline_tools`) and
/// after it (`tools`; a seed's tool fixtures need one).
#[derive(Default, Debug)]
struct FuzzStats {
    modes: BTreeMap<String, usize>,
    paged: usize,
    live: usize,
    tools_wanted: bool,
    baseline_tools: usize,
    tools: usize,
    /// Lane REOPEN-3: the reopens, and those that went on from a stored S₁
    /// or rung (DONE's `s1_pages`).
    reopens: usize,
    from_s1: usize,
}

/// Replay `steps` on a fresh copy of `src` in a fresh host: `Err` names the
/// first step whose compile differs from a scratch compile (and how), or
/// step 0 when the document itself does not compile `ok` with pages (and,
/// with tools, a tool run that succeeded).
fn fuzz_replay(
    fh: &dyn FuzzHost,
    src: &Path,
    main: &str,
    steps: &[FuzzStep],
    tag: &str,
) -> Result<FuzzStats, (usize, String)> {
    let base = fresh_dir(&format!("flashtex-fuzz-{tag}"));
    let _ = std::fs::remove_dir_all(&base);
    // (the host's directories under `a`, the scratch compile's copies under
    // `b`: the same length, so that the logs wrap alike, `fuzz_log`)
    let (proj, out) = (base.join("a/proj"), base.join(outdir("a")));
    copy_dir(src, &proj);
    std::fs::create_dir_all(&out).unwrap();
    let cache = base.join("s0cache");
    let _ = std::fs::create_dir_all(&cache);
    let cached = fh.start_cached(&format!("fz{tag}"), &cache);
    let reopen = cached.is_some();
    let mut host = match cached {
        Some(h) => h,
        None => fh.start(&format!("fz{tag}"), false),
    };
    let scratch = fh.start(&format!("fzs{tag}"), true);
    let selftest: Option<usize> = std::env::var("FLASHTEX_FUZZ_SELFTEST")
        .ok()
        .and_then(|v| v.parse().ok());
    let mut stats = FuzzStats::default();
    let tools = fuzz_tools(&proj, main);
    let request = |id: i64| {
        let mut r = fh.request(id, &proj, &out, main);
        if tools {
            r.external_tools = Some("auto".into());
        }
        r
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut c = Client::connect(&host.1).unwrap();
        let mut view = View::default();
        let mut id = 0;
        let mut status = None;
        for _ in 0..4 {
            id += 1;
            let (mode, o, ran) = fuzz_cycle(&mut c, &mut view, &request(id), tools);
            status = o.done.str_field("status").map(String::from);
            stats.baseline_tools += ran;
            if std::env::var_os("FLASHTEX_FUZZ_TRACE").is_some() {
                eprintln!(
                    "edit fuzz:   {tag} baseline {id}: {mode} {:?}, {} pages (tools ok {ran})",
                    status, view.count
                );
            }
            if mode == "unchanged" {
                break;
            }
        }
        // (a document that does not compile would compare only its error
        // log, the same on both sides, at every step; one with tools must
        // have run them)
        if status.as_deref() != Some("ok")
            || view.count == 0
            || (tools && stats.baseline_tools == 0)
        {
            return Err((
                0,
                format!(
                    "the document itself does not compile: status {status:?}, {} pages, {} tool runs ok",
                    view.count, stats.baseline_tools
                ),
            ));
        }
        fuzz_compare(fh, &scratch.1, &view, &base, main, tools).map_err(|e| (0, e))?;
        // Lane REOPEN: the document reopened in a new host from what the
        // first stored, as by the app after a restart, before the steps.
        if reopen {
            let _ = c.bye();
            wait_stored(&cache);
            host = fh.start_cached(&format!("fz{tag}r"), &cache).unwrap();
            c = Client::connect(&host.1).unwrap();
            view = View::default();
            id += 1;
            let (mode, o, _) = fuzz_cycle(&mut c, &mut view, &request(id), tools);
            stats.reopens += 1;
            stats.from_s1 += o.done.int_field("s1_pages").is_some() as usize;
            if std::env::var_os("FLASHTEX_FUZZ_TRACE").is_some() {
                eprintln!(
                    "edit fuzz:   {tag} reopen: {mode} {} s1 {:?} {:?}",
                    o.done.str_field("status").unwrap_or("?"),
                    o.done.int_field("s1_pages"),
                    o.done.get("s1_error").map(|e| e.to_string())
                );
            }
            fuzz_compare(fh, &scratch.1, &view, &base, main, tools)
                .map_err(|e| (0, format!("the reopen: {e}")))?;
        }
        // (rescanned each step: FLASHTEX_FUZZ_REAL adds and removes files)
        let read_all = || -> Vec<(String, String)> {
            fuzz_sources(&proj, main)
                .iter()
                .map(|f| (f.clone(), std::fs::read_to_string(proj.join(f)).unwrap()))
                .collect()
        };
        let mut history = vec![read_all()];
        // FLASHTEX_FUZZ_INTERLEAVE: most COMPILE edits followed by
        // another are sent with it before the first's DONE (after 0-2 of its
        // pages), as fast typing sends them (or an undo): the first is
        // stopped or runs out, and only the second is compared (not with
        // tools: a cycle's follow-up compiles would interleave too)
        let interleave = (std::env::var_os("FLASHTEX_FUZZ_INTERLEAVE").is_some()
            || INTERLEAVE.with(|c| c.get()))
            && !tools;
        let wire_at = |k: usize| matches!(steps.get(k), Some(FuzzStep::Splice { wire: true, .. }));
        let mut in_flight = false;
        // (the first message of a compile in flight, already read)
        let mut started = None;
        for (k, s) in steps.iter().enumerate() {
            // Lane REOPEN: reopened again before the fifth step, from what
            // the reopened host stored after its edits (an idle save keeps
            // the ladder's rungs before the edited pages and writes the
            // rest over them)
            if reopen && k == REOPEN_AGAIN_AT && steps.len() > k {
                let _ = c.bye();
                wait_stored(&cache);
                host = fh.start_cached(&format!("fz{tag}m"), &cache).unwrap();
                c = Client::connect(&host.1).unwrap();
                view = View::default();
                id += 1;
                // (a new process knows of no compile before a fatal one)
                let _ = std::fs::remove_dir_all(base.join("pre"));
                as_found(&out, &base, main);
                let (mode, o, _) = fuzz_cycle(&mut c, &mut view, &request(id), tools);
                stats.reopens += 1;
                stats.from_s1 += o.done.int_field("s1_pages").is_some() as usize;
                if std::env::var_os("FLASHTEX_FUZZ_TRACE").is_some() {
                    eprintln!(
                        "edit fuzz:   {tag} reopen again: {mode} {} s1 {:?} {:?}",
                        o.done.str_field("status").unwrap_or("?"),
                        o.done.int_field("s1_pages"),
                        o.done.get("s1_error").map(|e| e.to_string())
                    );
                }
                fuzz_compare(fh, &scratch.1, &view, &base, main, tools)
                    // (k + 1: a shrunk sequence keeps the step after the
                    // reopen, or it never reopens)
                    .map_err(|e| (k + 1, format!("the reopen before step {}: {e}", k + 1)))?;
            }
            id += 1;
            // (kept for the compile after one in flight: `fuzz_compare`;
            // `pre` is `as_found`'s)
            if !in_flight {
                let _ = std::fs::remove_dir_all(base.join("mid"));
            }
            let mut r = request(id);
            // (FLASHTEX_FUZZ_TRACE=send: each step as it is sent too, for a
            // compile that never ends)
            if std::env::var("FLASHTEX_FUZZ_TRACE").is_ok_and(|t| t == "send") {
                eprintln!("edit fuzz: send {tag} {:>3}: {s:?}", k + 1);
            }
            match s {
                FuzzStep::Splice {
                    file,
                    at,
                    delete,
                    insert,
                    wire,
                } => {
                    let text = std::fs::read_to_string(proj.join(file)).unwrap_or_default();
                    // (a shrunk sequence's offsets on another text)
                    let mut at = (*at).min(text.len());
                    while !text.is_char_boundary(at) {
                        at -= 1;
                    }
                    let mut end = (at + delete).min(text.len());
                    while !text.is_char_boundary(end) {
                        end += 1;
                    }
                    // (on disk where the file is not there: a shrunk
                    // sequence may have lost the step that made it)
                    if *wire && proj.join(file).is_file() {
                        r.edits = vec![Edit {
                            path: file.clone(),
                            offset: at as u64,
                            delete: (end - at) as u64,
                            insert: insert.clone(),
                        }];
                    } else {
                        let mut t = text.clone();
                        t.replace_range(at..end, insert);
                        save(&proj.join(file), &t);
                    }
                }
                FuzzStep::Revert { to } => {
                    let snap = &history[(*to).min(history.len() - 1)];
                    for f in fuzz_sources(&proj, main) {
                        if !snap.iter().any(|(g, _)| *g == f) {
                            let _ = std::fs::remove_file(proj.join(f));
                        }
                    }
                    for (f, t) in snap {
                        save(&proj.join(f), t);
                    }
                }
                FuzzStep::Files { write, splices } => {
                    for (f, t) in write {
                        match t {
                            Some(t) => save(&proj.join(f), t),
                            None => {
                                let _ = std::fs::remove_file(proj.join(f));
                            }
                        }
                    }
                    for (f, at, del, ins) in splices {
                        let text = std::fs::read_to_string(proj.join(f)).unwrap_or_default();
                        let mut at = (*at).min(text.len());
                        while !text.is_char_boundary(at) {
                            at -= 1;
                        }
                        let mut end = (at + del).min(text.len());
                        while !text.is_char_boundary(end) {
                            end += 1;
                        }
                        let mut t = text.clone();
                        t.replace_range(at..end, ins);
                        save(&proj.join(f), &t);
                    }
                }
            }
            // (the next may be a change on disk, as a file saved while a
            // compile runs: the stopped run's inputs, #2611)
            let next_ok = match steps.get(k + 1) {
                Some(FuzzStep::Splice { wire: true, .. } | FuzzStep::Revert { .. }) => true,
                Some(FuzzStep::Splice { .. } | FuzzStep::Files { .. }) => k % 2 == 0,
                _ => false,
            };
            // (nor the step before a reopen, which leaves the host the
            // compile in flight runs on: its DONE never comes on the new
            // connection; lane fuzz-3)
            let reopen_next = reopen && k + 1 == REOPEN_AGAIN_AT;
            if interleave && !in_flight && wire_at(k) && next_ok && k % 5 != 4 && !reopen_next {
                // (the output directory as the first finds it: the one the
                // second starts from too, whatever the stopped first wrote,
                // for a second that stops on a fatal error)
                as_found(&out, &base, main);
                c.compile(&r).unwrap();
                // (0-2 of its pages, or its DONE, before the next is sent)
                let n = k % 3;
                // (with none, its first message, STARTED, which the host
                // sends once it has made the edits: the next step's file
                // saved before that raced with them, "edit outside the
                // file")
                // (a TOOL message the compile before sent after its DONE,
                // `settled`, may come first: not this one's STARTED)
                if n == 0 {
                    started = loop {
                        match c.next_event().unwrap().expect("host closed the connection") {
                            Event::Tool(_) => continue,
                            ev => break Some(ev),
                        }
                    };
                }
                let done = (n > 0)
                    .then(|| receive_until(&mut c, &mut view, None, Some(n)))
                    .flatten();
                in_flight = done.is_none();
                if in_flight {
                    history.push(read_all());
                    if std::env::var_os("FLASHTEX_FUZZ_TRACE").is_some() {
                        eprintln!("edit fuzz:   {tag} {:>3}: (in flight) {s:?}", k + 1);
                    }
                    continue;
                }
                // (it finished first: compared as a step of its own)
                history.push(read_all());
                fuzz_compare(fh, &scratch.1, &view, &base, main, tools).map_err(|e| (k + 1, e))?;
                continue;
            }
            let (mode, o, ran) = if std::mem::take(&mut in_flight) {
                c.compile(&r).unwrap();
                // the first's messages to its DONE (stopped or not), then this one's
                let first = receive(&mut c, &mut view, started.take());
                // (the output directory as the stopped first left it, for a
                // second that stops on a fatal error: it reads the `.aux`
                // and `.nav` the first cut short, as a scratch run after an
                // interrupted one would; taken as the second starts, so
                // only near that)
                let _ = std::fs::remove_dir_all(base.join("mid"));
                copy_dir(&out, &base.join("mid"));
                let st = first.done.str_field("status").unwrap_or("?").to_string();
                let o = receive(&mut c, &mut view, None);
                let mode = format!("{}+after-{st}", o.done.str_field("mode").unwrap_or("?"));
                (mode, o, 0)
            } else {
                // (the output directory as this compile finds it, for a
                // compile that stops on a fatal error: `fuzz_compare`)
                as_found(&out, &base, main);
                fuzz_cycle(&mut c, &mut view, &r, tools)
            };
            // FLASHTEX_FUZZ_TRACE: each step, its compile's mode and status
            if std::env::var_os("FLASHTEX_FUZZ_TRACE").is_some() {
                let st = o.done.str_field("status").unwrap_or("?");
                eprintln!(
                    "edit fuzz:   {tag} {:>3}: {mode} {st} (tools ok {ran}) {s:?} (restart page {:?}, sent {:?})",
                    k + 1,
                    o.done.int_field("restart_page"),
                    o.order
                );
            }
            let paged =
                !mode.starts_with("cold") && !mode.starts_with("unchanged") && view.count > 0;
            let live = paged && o.done.str_field("status") == Some("ok");
            *stats.modes.entry(mode).or_insert(0) += 1;
            history.push(read_all());
            // FLASHTEX_FUZZ_SELFTEST=N: the harness's own check, a page
            // dropped from the client's view from step N on, which must
            // fail and shrink to N steps
            if selftest.is_some_and(|n| k + 1 >= n) {
                let last = view.count.saturating_sub(1) as u32;
                view.pages.remove(&last);
            }
            fuzz_compare(fh, &scratch.1, &view, &base, main, tools).map_err(|e| (k + 1, e))?;
            stats.paged += paged as usize;
            stats.live += live as usize;
            stats.tools += ran;
        }
        let _ = c.bye();
        stats.tools_wanted = tools;
        eprintln!(
            "edit fuzz:   {tag}: compiles {:?}, {} incremental with pages, {} of them ok, {} tool runs ok",
            stats.modes, stats.paged, stats.live, stats.tools
        );
        Ok(())
    }));
    drop(host);
    drop(scratch);
    if std::env::var_os("FLASHTEX_FUZZ_KEEP").is_some() && !matches!(r, Ok(Ok(()))) {
        eprintln!("edit fuzz: kept {}", base.display());
    } else {
        let _ = std::fs::remove_dir_all(&base);
    }
    match r {
        Ok(r) => r.map(|()| stats),
        Err(p) => {
            let msg = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "a panic".into());
            Err((usize::MAX, format!("panicked: {msg}")))
        }
    }
}

/// A shortest failing sequence found from `steps` (which fail): the prefix
/// to the first failing step, then steps removed one at a time while the
/// replay still fails (at most `budget` replays).
fn fuzz_shrink(
    fh: &dyn FuzzHost,
    src: &Path,
    main: &str,
    steps: Vec<FuzzStep>,
    failed_at: usize,
    mut budget: usize,
) -> (Vec<FuzzStep>, String) {
    let mut cur: Vec<FuzzStep> = steps[..failed_at.min(steps.len())].to_vec();
    let mut why = String::new();
    let mut i = 0;
    while i < cur.len() && budget > 0 {
        let mut trial = cur.clone();
        trial.remove(i);
        // (a revert names a step of the sequence: those after `i` move)
        for s in trial.iter_mut().skip(i) {
            if let FuzzStep::Revert { to } = s {
                if *to > i {
                    *to -= 1;
                }
            }
        }
        budget -= 1;
        match fuzz_replay(fh, src, main, &trial, "shrink") {
            Err((at, e)) => {
                trial.truncate(at.min(trial.len()));
                cur = trial;
                why = e;
            }
            Ok(_) => i += 1,
        }
    }
    if why.is_empty() {
        why = match fuzz_replay(fh, src, main, &cur, "shrink") {
            Err((_, e)) => e,
            Ok(_) => "(the shrunk sequence passed on its last replay: timing-dependent)".into(),
        };
    }
    (cur, why)
}

/// Steps of a JSON line each: `{"file":..,"at":..,"delete":..,"insert":..,
/// "wire":..}` (a splice) or `{"revert":N}`.
fn parse_steps(text: &str) -> Vec<FuzzStep> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let j = Json::parse(l).unwrap();
            let arr = |k: &str| match j.get(k) {
                Some(Json::Arr(v)) => v.clone(),
                _ => vec![],
            };
            match j.int_field("revert") {
                Some(to) => FuzzStep::Revert { to: to as usize },
                // {"write":[[name, text or null]..],"splices":[[file,at,delete,insert]..]}
                None if j.get("write").is_some() || j.get("splices").is_some() => {
                    let item = |v: &Json, i: usize| match v {
                        Json::Arr(a) => a.get(i).cloned(),
                        _ => None,
                    };
                    FuzzStep::Files {
                        write: arr("write")
                            .iter()
                            .map(|w| {
                                (
                                    item(w, 0).unwrap().as_str().unwrap().to_string(),
                                    item(w, 1).and_then(|t| t.as_str().map(str::to_string)),
                                )
                            })
                            .collect(),
                        splices: arr("splices")
                            .iter()
                            .map(|w| {
                                (
                                    item(w, 0).unwrap().as_str().unwrap().to_string(),
                                    item(w, 1).unwrap().as_i64().unwrap() as usize,
                                    item(w, 2).unwrap().as_i64().unwrap() as usize,
                                    item(w, 3).unwrap().as_str().unwrap().to_string(),
                                )
                            })
                            .collect(),
                    }
                }
                None => FuzzStep::Splice {
                    file: j.str_field("file").unwrap().to_string(),
                    at: j.int_field("at").unwrap() as usize,
                    delete: j.int_field("delete").unwrap_or(0) as usize,
                    insert: j.str_field("insert").unwrap_or("").to_string(),
                    wire: j.get("wire").and_then(Json::as_bool).unwrap_or(false),
                },
            }
        })
        .collect()
}

/// A fuzz's shortest failing sequence as a regression test: `steps`
/// ([`parse_steps`]) replayed on a copy of `src`, each step compared with a
/// scratch compile. `Err`: the first step that differs, and how.
pub fn replay(fh: &dyn FuzzHost, src: &Path, main: &str, steps: &str) -> Result<(), String> {
    fuzz_replay(fh, src, main, &parse_steps(steps), "replay")
        .map(|_| ())
        .map_err(|(at, why)| format!("step {at}: {why}"))
}

/// Saves `text` as editors do, a new file renamed over the old: an
/// interleaved step saves a file while the host may be applying the edit
/// before it to that file, and `fs::write` empties the file first (the host,
/// reading it then, refused the edit as outside the file).
fn save(path: &Path, text: &str) {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".saving");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

thread_local! {
    /// FLASHTEX_FUZZ_INTERLEAVE for this thread's replays ([`replay_interleaved`]).
    static INTERLEAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// FLASHTEX_FUZZ_INPLACE for this thread's replays ([`replay_interleaved_in_place`]).
    static IN_PLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`replay_interleaved`] with the output directory the project's own
/// (FLASHTEX_FUZZ_INPLACE): the `.aux` and `.toc` beside the sources.
pub fn replay_interleaved_in_place(
    fh: &dyn FuzzHost,
    src: &Path,
    main: &str,
    steps: &str,
) -> Result<(), String> {
    IN_PLACE.with(|c| c.set(true));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        replay_interleaved(fh, src, main, steps)
    }));
    IN_PLACE.with(|c| c.set(false));
    r.unwrap_or_else(|e| std::panic::resume_unwind(e))
}

/// [`replay`] as FLASHTEX_FUZZ_INTERLEAVE replays: most COMPILEs followed
/// by another sent before their DONE.
pub fn replay_interleaved(
    fh: &dyn FuzzHost,
    src: &Path,
    main: &str,
    steps: &str,
) -> Result<(), String> {
    INTERLEAVE.with(|c| c.set(true));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        replay(fh, src, main, steps)
    }));
    INTERLEAVE.with(|c| c.set(false));
    r.unwrap_or_else(|e| std::panic::resume_unwind(e))
}

/// The fuzz on `fh`: the documents of FLASHTEX_FUZZ_DOCS (or `defaults`),
/// found in `roots` (directories of fixture directories with a
/// `main.tex`), for each seed; panics with every seed's and document's
/// shortest failing sequence.
pub fn run(fh: &dyn FuzzHost, roots: &[PathBuf], defaults: &[&str]) {
    let env_n = |k: &str, d: u64| -> u64 {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let first = env_n("FLASHTEX_FUZZ_SEED", 1);
    let seeds = env_n("FLASHTEX_FUZZ_SEEDS", 1);
    let steps_n = env_n("FLASHTEX_FUZZ_STEPS", 8) as usize;
    // FLASHTEX_FUZZ_ROOTS: more directories of fixture directories, before
    // the host's own (colon-separated; documents outside the repository)
    let extra: Vec<PathBuf> = std::env::var_os("FLASHTEX_FUZZ_ROOTS")
        .map(|v| std::env::split_paths(&v).collect())
        .unwrap_or_default();
    let roots: Vec<PathBuf> = extra.into_iter().chain(roots.iter().cloned()).collect();
    let roots = roots.as_slice();
    let find = |doc: &str| -> PathBuf {
        roots
            .iter()
            .map(|r| r.join(doc))
            .find(|p| p.join("main.tex").is_file())
            .unwrap_or_else(|| panic!("no fixture {doc}"))
    };
    let docs: Vec<String> = match std::env::var("FLASHTEX_FUZZ_DOCS").ok().as_deref() {
        Some("all") => {
            let mut v: Vec<String> = roots
                .iter()
                .flat_map(|r| std::fs::read_dir(r).unwrap().flatten())
                .filter(|e| e.path().join("main.tex").is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        }
        Some(list) => list.split(',').map(|s| s.trim().to_string()).collect(),
        None => defaults.iter().map(|s| s.to_string()).collect(),
    };
    // (a dispatch that runs nothing must not pass)
    assert!(
        seeds >= 1 && steps_n >= 1 && !docs.is_empty() && docs.iter().all(|d| !d.is_empty()),
        "edit fuzz: nothing to run (FLASHTEX_FUZZ_SEEDS={seeds}, FLASHTEX_FUZZ_STEPS={steps_n}, FLASHTEX_FUZZ_DOCS={docs:?})"
    );
    for doc in &docs {
        find(doc);
    }
    // FLASHTEX_FUZZ_REPLAY=<file>: the steps of a JSON line each, replayed
    // on each document of FLASHTEX_FUZZ_DOCS instead of the seeds' --
    // `{"file":..,"at":..,"delete":..,"insert":..,"wire":..}` or `{"revert":N}`
    if let Some(f) = std::env::var_os("FLASHTEX_FUZZ_REPLAY") {
        let steps = parse_steps(&std::fs::read_to_string(&f).unwrap());
        let mut bad = vec![];
        for doc in &docs {
            if let Err((at, why)) = fuzz_replay(fh, &find(doc), "main.tex", &steps, "replay") {
                bad.push(format!("{doc}: step {at}: {why}"));
            }
        }
        assert!(bad.is_empty(), "replay: {}", bad.join("\n"));
        return;
    }
    let mut failures = vec![];
    for seed in first..first + seeds {
        let (failed, mut live) = (failures.len(), 0);
        let (mut reopens, mut from_s1) = (0, 0);
        // (the seed's documents with tools, and their tool runs that
        // succeeded after an edit)
        let (mut tool_docs, mut tools_ok) = (0, 0);
        for (d, doc) in docs.iter().enumerate() {
            let src = find(doc);
            let main = "main.tex";
            // the sequence: generated against the texts as they evolve, from
            // the seed and the document's name (not its place in the list:
            // the rerun line names the document alone)
            let mut rng = Rng::new(seed.wrapping_mul(1_000_003).wrapping_add(fnv1a(doc)));
            let tmp = fresh_dir(&format!("flashtex-fuzz-gen-{d}"));
            let _ = std::fs::remove_dir_all(&tmp);
            copy_dir(&src, &tmp);
            let files = fuzz_sources(&tmp, main);
            let read = |p: &Path| -> Vec<(String, String)> {
                files
                    .iter()
                    .map(|f| (f.clone(), std::fs::read_to_string(p.join(f)).unwrap()))
                    .collect()
            };
            let mut history = vec![read(&tmp)];
            let (mut last, mut labels) = (None, 0);
            let mut steps = vec![];
            for k in 0..steps_n {
                let texts = history.last().unwrap().clone();
                let s = fuzz_step(&mut rng, &texts, main, &mut last, k + 1, &mut labels);
                let next = match &s {
                    FuzzStep::Revert { to } => history[*to].clone(),
                    s => fuzz_apply(&texts, s),
                };
                history.push(next);
                steps.push(s);
            }
            let _ = std::fs::remove_dir_all(&tmp);
            eprintln!("edit fuzz: seed {seed}, {doc}: {} steps", steps.len());
            match fuzz_replay(fh, &src, main, &steps, &format!("{seed}-{d}")) {
                Ok(st) if st.paged == 0 => failures.push(format!(
                    "seed {seed}, {doc} ({}): no step compiled incrementally with pages (compiles {:?}): the sequence tested nothing",
                    src.display(),
                    st.modes
                )),
                Ok(st) => {
                    live += st.live;
                    reopens += st.reopens;
                    from_s1 += st.from_s1;
                    tool_docs += st.tools_wanted as usize;
                    tools_ok += st.tools;
                }
                Err((0, why)) => failures.push(format!(
                    "seed {seed}, {doc} ({}): before any edit: {why}",
                    src.display()
                )),
                Err((at, why)) => {
                    eprintln!(
                        "edit fuzz: seed {seed}, {doc}: step {at} differs: {why}; shrinking"
                    );
                    let (min, why) = fuzz_shrink(fh, &src, main, steps, at, 40);
                    failures.push(format!(
                        "seed {seed}, {doc} ({}): {why}\n  shortest failing sequence ({} steps):\n{}",
                        src.display(),
                        min.len(),
                        min.iter()
                            .enumerate()
                            .map(|(k, s)| format!("    {}: {s:?}", k + 1))
                            .collect::<Vec<_>>()
                            .join("\n")
                    ));
                }
            }
        }
        if failures.len() == failed && live == 0 {
            failures.push(format!(
                "seed {seed}: no step of {docs:?} compiled incrementally and ok with pages: the seed tested only error states"
            ));
        }
        if failures.len() == failed && fh.wants_s1() && reopens > 0 && from_s1 == 0 {
            failures.push(format!(
                "seed {seed}: none of the {reopens} reopens of {docs:?} went on from a stored S1 or rung: the seed tested only reopens from S0"
            ));
        }
        // (a fuzzed .bib may make bibtex fail, on both sides alike; but a
        // seed whose tool runs all failed did not test the reruns)
        if failures.len() == failed && tool_docs > 0 && tools_ok == 0 {
            failures.push(format!(
                "seed {seed}: no tool run after an edit succeeded in {docs:?}: the reruns after bibtex and makeindex were not tested"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "random edit sequences: a step differs from a scratch compile, or a sequence tested nothing (rerun one: FLASHTEX_FUZZ_SEED=<seed> FLASHTEX_FUZZ_SEEDS=1 FLASHTEX_FUZZ_DOCS=<doc> FLASHTEX_FUZZ_STEPS={steps_n}):\n{}",
        failures.join("\n")
    );
}
