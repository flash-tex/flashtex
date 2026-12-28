//! The engine thread of `flashtex-host --socket` (`super::server`): one
//! resident, incremental engine per document (DESIGN.md §5.1–§5.4) serving
//! `display-list-v3` to the connected clients.
//!
//! * **One document at a time.** The engine's state is per thread and the
//!   engine keeps one job's state resident ([`crate::incr::Session`]): a
//!   `COMPILE` for another job (root, main file, format, output directory,
//!   job name, `\write18`) replaces it. The app runs one host per open
//!   document.
//! * **Edits.** A `COMPILE` may carry the editor's `buffers` (whole files)
//!   and `edits` (byte splices); the host writes them to their files under
//!   `root`, as saving would, and the engine finds what changed
//!   (`Session::compile`: restart before the change, converge after it).
//! * **Pages in order, edited page first.** The display-list writer
//!   ([`crate::displaylist`]) hands every page the engine ships out to the
//!   sink here ([`HostSink`]), which caches it by page index and sends it to
//!   the client at once. Pages the compile did not re-typeset (before the
//!   restart point, after convergence) are sent from the cache in page
//!   order, unless the client already holds them (`"incremental": true`:
//!   its pages persist across compiles). A client's resources are
//!   [`crate::displaylist::Peer`]'s: each font, image and span is sent
//!   before the first page that needs it, once per connection.
//! * **Stale pages** (`PAGES`, protocol 3.1, incremental clients): after
//!   the first re-typeset page, pages up to it are current and the client's
//!   later pages stale; after a `viewport` stop (L4) likewise; at the end,
//!   all `count` pages are current, but those a deferred pass is still to
//!   replace.
//! * **Superseded and cancelled compiles (preemption).** The engine runs one
//!   compile at a time. When a newer `COMPILE` from the same connection is
//!   waiting (typing), or the client cancelled, the running compile stops at
//!   a checkpoint it takes at its next command (`checkpoint::PREEMPT_HINT`,
//!   `incr::Session::set_preempt`), in its first pass or in the `.aux`
//!   passes behind it, and ends with `DONE` `cancelled`. A first pass on its
//!   way to the page typed on goes on to it first, unless it is cancelled
//!   (`incr::Session::set_protect_edit`). The next
//!   compile keeps what the stopped run typeset when the new edit is behind
//!   it, and otherwise goes back to the complete run it was replacing
//!   (`incr::Session::compile`); either way its edited page comes first. A
//!   compile already superseded when it is taken only applies its edits.
//! * **External tools** (protocol 3.2, [`super::external`]): after a
//!   compile's `DONE`, bibtex, biber and makeindex run on a worker thread
//!   when latexmk would run them (and the project allows it); when they
//!   change a `.bbl` or `.ind`, the host compiles again (a follow-up with
//!   `"cause": "tools"` and the id of the client's newest compile that has
//!   ended), until nothing changes or for `external::MAX_ROUNDS` rounds.

use super::external::{self, Policy};
use super::server::{self, Config, Conn, Job, Out, Req};
use crate::displaylist::{self, Emitted, Peer, Sink};
use crate::incr;
use flashtex_display_list::json::{obj, s as js, Json};
use flashtex_display_list::kind;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// A page (or form) the writer produced, as the cache keeps it.
struct Cached {
    e: Emitted,
    /// Bumped every time the index is produced again.
    version: u64,
}

impl Cached {
    fn new(e: Emitted, version: u64) -> Cached {
        Cached { e, version }
    }

    /// Whether its body is `e`'s, byte for byte (the same body, as a memo
    /// hit re-emits it, or equal bytes: `displaylist::Body::same`).
    fn same_body(&self, e: &Emitted) -> bool {
        Arc::ptr_eq(&self.e.body, &e.body) || self.e.body.same(&e.body)
    }

    /// Bytes the cache holds for it.
    fn bytes(&self) -> usize {
        self.e.body.heap_bytes()
    }
}

/// The page-cache packer (`Profile::pack_pages`): a worker thread gzips
/// cached pages' bodies in place (`displaylist::Body::set_packed`), so the
/// engine thread never waits for it. The display-list writer's memo holds
/// the same body, so packing it frees the bytes for both (lane MEMORY: the
/// cache used to pack a body of its own and drop its reference, which freed
/// nothing while the memo kept the bytes). A delivery of a packed page
/// unpacks it, so a client receives exactly the bytes emitted.
struct Packer {
    jobs: mpsc::Sender<Arc<displaylist::Body>>,
}

impl Packer {
    fn start() -> Option<Packer> {
        #[cfg(feature = "distribution")]
        {
            let (jobs, rx) = mpsc::channel::<Arc<displaylist::Body>>();
            std::thread::Builder::new()
                .name("page-packer".into())
                .spawn(move || {
                    crate::sched::set(crate::sched::Work::Fill);
                    for body in rx {
                        // (a body nobody else holds any more is gone with this job)
                        if Arc::strong_count(&body) == 1 {
                            continue;
                        }
                        let Some(b) = body.plain() else { continue };
                        let z = crate::bundle::gz::gzip(&b, 1);
                        let sha = displaylist::body_digest(&b);
                        drop(b);
                        body.set_packed(z, sha);
                    }
                })
                .ok()?;
            Some(Packer { jobs })
        }
        #[cfg(not(feature = "distribution"))]
        {
            None
        }
    }

    /// Pack `body` soon, unless it is packed.
    fn pack(&self, body: &Arc<displaylist::Body>) {
        if !body.is_packed() {
            let _ = self.jobs.send(body.clone());
        }
    }
}

/// What one client holds.
struct PeerState {
    peer: Peer,
    /// Page index -> the cached version the client has.
    held: HashMap<u32, u64>,
    /// Form id -> the content hash of the form the client has.
    forms: HashMap<u32, [u8; 32]>,
    /// The document generation `held` refers to.
    doc_gen: u64,
}

impl PeerState {
    fn new() -> PeerState {
        PeerState {
            peer: Peer::default(),
            held: HashMap::new(),
            forms: HashMap::new(),
            doc_gen: 0,
        }
    }

    fn reset(&mut self) {
        self.peer.reset();
        self.held.clear();
        self.forms.clear();
    }
}

/// The compile in progress: whom its pages go to.
struct Target {
    ps: PeerState,
    conn: Arc<Conn>,
    id: i64,
    t0: Instant,
    incremental: bool,
    /// Pages the document had before this compile.
    old_count: usize,
    /// Pages below this index have been delivered, in order, this compile.
    next: u32,
    first_index: Option<u32>,
    first_page_ms: Option<f64>,
    emitted: usize,
    bytes: u64,
    /// The client is gone.
    broken: bool,
    /// Output stopped (superseded or cancelled) at some point.
    went_quiet: bool,
    /// A changed page was delivered (LIVE-30MS: a superseded compile still
    /// sends its first changed page, the keystroke's edit, then the forms
    /// that page draws; `forms_after`).
    changed_sent: bool,
    /// How many times it did so (`incr::Session::set_painted`).
    changed_pages: usize,
    /// The run is still on its way to the page typed on, which newer work
    /// waits for (`incr::Session::awaiting`).
    awaiting: Rc<std::cell::Cell<bool>>,
    forms_after: bool,
    /// The page the client shows (0: it did not say).
    view: u32,
    /// Stage timings (DONE's `stages`): the engine thread's CPU time and
    /// display-list time at the start of the compile, the time spent
    /// writing frames to the socket, and the first page's figures.
    cpu0: f64,
    emit0: u64,
    send_ns: u64,
    first_cpu_ms: Option<f64>,
    first_emit_ms: Option<f64>,
    first_send_ms: Option<f64>,
    /// The engine thread's instructions and cycles at the start of the
    /// compile and at the first page (`os::thread_counts`; macOS, Linux).
    pmu0: Option<(u64, u64)>,
    first_pmu: Option<(u64, u64)>,
    /// Page faults and system calls at the start and at the first page
    /// (`os::events`).
    flt0: Option<(u64, u64)>,
    first_flt: Option<(u64, u64)>,
    /// The phases to the first page (`os::phase_marks`) and the restore's
    /// steps (`checkpoint::take_restore_steps`), taken then.
    first_marks: Vec<crate::os::PhaseMark>,
    first_restore_us: [u64; 5],
    first_io: [(u32, u64); 8],
    /// Pages below `next` the cache did not hold when they were due, so
    /// that the client was not sent them (a reopen from S₁, `incr::Session::
    /// open_s1`, ships from S₁'s page on; the pages before it come with the
    /// fill): stale until sent.
    missing: std::collections::BTreeSet<u32>,
    /// Forms the pages shipped this compile draw (`Live::deliver` without
    /// their forms): the engine writes a form after the first page that
    /// uses it, and sends it then, unless that compile's output was not
    /// wanted (superseded: a run from the format stopped in its preamble
    /// still writes the preamble's `\immediate\pdfxform`s, pgf's shadings,
    /// unsent). Those the client still lacks go from the cache before the
    /// next page and before DONE (`Live::pay_forms`; spec §5).
    owed: Vec<u32>,
    /// The compile's first pass is provisional (`incr::Session::
    /// set_on_provisional`, DESIGN.md §5.4): the pages it re-typesets are
    /// sent stale, from its first one on, until a later pass sends them
    /// again (and at the end, if one is due and did not run).
    provisional: bool,
    /// The first page an edit left to a later pass is on (`incr::
    /// OnProvisional`): the pages from there on lack it, and are stale.
    waits_from: Option<usize>,
}

impl Target {
    /// Whether this compile's output is still wanted.
    fn quiet(&mut self) -> bool {
        let q = self.broken
            || self.conn.queued.load(Ordering::SeqCst) > 0
            || self.conn.is_cancelled(self.id);
        self.went_quiet |= q;
        q
    }

    /// Only superseded by a newer compile: not cancelled, the client there.
    fn superseded_only(&self) -> bool {
        !self.broken
            && !self.conn.is_cancelled(self.id)
            && self.conn.queued.load(Ordering::SeqCst) > 0
    }

    fn out(&self) -> &Out {
        &self.conn.out
    }

    /// A page went out that the client did not hold (`changed`).
    fn sent_changed(&mut self, changed: bool) {
        self.changed_sent |= changed;
        self.changed_pages += usize::from(changed);
    }

    /// Send `e` (with what the client lacks before it).
    fn send(&mut self, e: &Emitted) -> bool {
        let t_send = Instant::now();
        let out = self.conn.out.clone();
        let mut bytes = 0u64;
        let ok = self.ps.peer.send(e, &mut |k, b| {
            bytes += b.len() as u64 + 5;
            server::send(&out, k, b)
        });
        self.bytes += bytes;
        self.send_ns += t_send.elapsed().as_nanos() as u64;
        if !ok {
            self.broken = true;
        }
        ok
    }

    fn pages_status(&mut self, count: usize, complete: bool) {
        if !self.incremental || self.quiet() {
            return;
        }
        let range = |a: usize, b: usize| Json::Arr(vec![Json::Int(a as i64), Json::Int(b as i64)]);
        let mut cur = if complete { count } else { self.next as usize };
        // (a provisional pass's pages, from its first: stale; all, when the
        // compile took over a stopped provisional run's pages, `on_continue`)
        if self.provisional {
            cur = cur.min(self.first_index.map_or(0, |i| i as usize));
            cur = cur.min(self.waits_from.unwrap_or(cur));
        }
        let complete = complete && !self.provisional;
        let mut current = vec![];
        let mut stale = vec![];
        // (pages below `cur` the client was not sent are stale: `missing`)
        let mut from = 0;
        for &m in self.missing.range(..cur.min(count) as u32) {
            let m = m as usize;
            if m > from {
                current.push(range(from, m - 1));
            }
            stale.push(range(m, m));
            from = m + 1;
        }
        if cur.min(count) > from {
            current.push(range(from, cur.min(count) - 1));
        }
        if count > cur {
            stale.push(range(cur, count - 1));
        }
        let complete = complete && self.missing.range(..count as u32).next().is_none();
        let j = obj([
            ("id", Json::Int(self.id)),
            ("count", Json::Int(count as i64)),
            ("complete", Json::Bool(complete)),
            ("current", Json::Arr(current)),
            ("stale", Json::Arr(stale)),
        ]);
        if !server::send_json(self.out(), kind::PAGES, &j) {
            self.broken = true;
        }
    }
}

/// The page cache and the compile in progress, shared by the engine thread
/// and the display-list sink (both on the engine thread).
struct Live {
    pages: Vec<Option<Cached>>,
    /// After a compile TeX gave up on: the last good run's pages after the
    /// last one it shipped (the first one's index, and they), which the next
    /// compile goes on from (`incr::Paused::dead`).
    behind: Option<(usize, Vec<Option<Cached>>)>,
    forms: HashMap<u32, Cached>,
    next_version: u64,
    target: Option<Target>,
    /// Pack the cached pages (`Profile::pack_pages`); `None`: kept as
    /// emitted.
    packer: Option<Packer>,
}

impl Live {
    fn new() -> Live {
        Live {
            pages: Vec::new(),
            behind: None,
            forms: HashMap::new(),
            next_version: 1,
            target: None,
            packer: None,
        }
    }

    fn clear(&mut self) {
        self.pages.clear();
        self.behind = None;
        self.forms.clear();
    }

    /// The document has `count` pages; `dead`: as far as TeX got before it
    /// gave up, and the pages after them are kept aside.
    fn end_at(&mut self, count: usize, dead: bool) {
        if dead && self.pages.len() > count {
            self.behind = Some((count, self.pages.split_off(count)));
        }
        self.pages.truncate(count);
    }

    /// A compile starts: the pages set aside (`end_at`) are the document's
    /// again.
    fn take_behind(&mut self) {
        if let Some((from, pages)) = self.behind.take() {
            if from == self.pages.len() {
                self.pages.extend(pages);
            }
        }
    }

    /// Pack the cached pages from now on (`on`), queueing those already
    /// cached, or stop packing (pages packed so far stay packed: they
    /// deliver the same bytes).
    fn set_packing(&mut self, on: bool) {
        if !on {
            self.packer = None;
            return;
        }
        if self.packer.is_none() {
            self.packer = Packer::start();
        }
        if let Some(p) = &self.packer {
            for c in self.pages.iter().flatten() {
                p.pack(&c.e.body);
            }
        }
    }

    /// Deliver page `j` from the cache to `t` if the client lacks it, with
    /// the forms it draws (`forms`: false for a page just shipped, whose
    /// forms the engine writes next).
    fn deliver(&self, t: &mut Target, j: u32, forms: bool) {
        let Some(Some(c)) = self.pages.get(j as usize) else {
            t.missing.insert(j);
            return;
        };
        if t.ps.held.get(&j) != Some(&c.version) {
            if !t.send(&c.e) {
                return;
            }
            t.ps.held.insert(j, c.version);
        }
        t.missing.remove(&j);
        if forms {
            self.send_forms(t, &c.e.forms);
        } else {
            t.owed.extend(&c.e.forms);
        }
    }

    /// Send the cached forms of `ids` that the client lacks.
    fn send_forms(&self, t: &mut Target, ids: &[u32]) {
        for n in ids {
            if let Some(f) = self.forms.get(n) {
                if t.ps.forms.get(n) != Some(&f.e.hash) {
                    if !t.send(&f.e) {
                        return;
                    }
                    t.ps.forms.insert(*n, f.e.hash);
                }
            }
        }
    }

    /// The forms owed to pages shipped this compile (`Target::owed`) that
    /// the engine has not sent since: from the cache, which holds what the
    /// engine wrote last under each id. Called before the next page and
    /// before DONE, when the engine has written the forms of the pages
    /// before (a page's new forms are written within its ship-out); also
    /// when the compile's output is no longer wanted, since the client holds
    /// the pages that draw them.
    fn pay_forms(&self, t: &mut Target) {
        if t.owed.is_empty() || t.broken {
            return;
        }
        let owed = std::mem::take(&mut t.owed);
        self.send_forms(t, &owed);
    }

    /// Deliver the cached pages from `t.next` up to (not including) `end`.
    fn catch_up(&self, t: &mut Target, end: u32) {
        while t.next < end && !t.quiet() {
            self.deliver(t, t.next, true);
            t.next += 1;
        }
    }

    fn emit(&mut self, e: Emitted) {
        let version = self.next_version;
        self.next_version += 1;
        if e.form {
            let mut t = self.target.take();
            if let Some(t) = t.as_mut() {
                let wanted = !t.quiet() || (t.forms_after && t.superseded_only());
                if wanted && t.send(&e) {
                    t.ps.forms.insert(e.index, e.hash);
                }
            }
            self.forms.insert(e.index, Cached::new(e, version));
            self.target = t;
            return;
        }
        let i = e.index as usize;
        if self.pages.len() <= i {
            self.pages.resize_with(i + 1, || None);
        }
        // A page a *later pass of this compile* typesets again exactly as
        // the cache holds it (an `.aux` pass whose changes this page does
        // not show) keeps its version: a client that holds it is not sent
        // it again. A compile's first delivery of a page is always sent,
        // even when unchanged (the client learns the page is current, and
        // the edited page comes first).
        let delivered = self.target.as_ref().is_some_and(|t| (i as u32) < t.next);
        let changed = self
            .pages
            .get(i)
            .and_then(|c| c.as_ref())
            .is_none_or(|c| c.e.hash != e.hash);
        // (nor is one typeset again with no compile going on,
        // `Engine::attend`: the client holds it as it is)
        let version = match &self.pages[i] {
            Some(c)
                if (delivered || self.target.is_none())
                    && c.e.hash == e.hash
                    && c.same_body(&e)
                    && c.e.fonts == e.fonts
                    && c.e.images == e.images
                    && c.e.forms == e.forms
                    && c.e.spans == e.spans =>
            {
                c.version
            }
            _ => version,
        };
        if let Some(p) = &self.packer {
            p.pack(&e.body);
        }
        self.pages[i] = Some(Cached::new(e, version));
        let Some(mut t) = self.target.take() else {
            return;
        };
        // (the forms of the pages shipped before this one are written by now)
        self.pay_forms(&mut t);
        t.emitted += 1;
        t.forms_after = false;
        // The first page an incremental compile typesets goes before the
        // cached pages below it that the client lacks: they are not what
        // was typed (a page another client's compile changed, or one that a
        // pass stopped by this keystroke shipped after the keystroke had
        // arrived, which it did not send; spec §6.4). A client that holds
        // them all, the usual case, is sent the same either way.
        let first = t.incremental && t.first_index.is_none() && (i as u32) > t.next && !t.quiet();
        if first {
            self.deliver(&mut t, i as u32, false);
            t.sent_changed(changed);
        }
        self.catch_up(&mut t, i as u32);
        let quiet = t.quiet();
        // Superseded before the page typed on, which it still goes on to
        // (`incr::Obs::protect_edit`): send the changed pages up to it
        // anyway (the edit it shows is nearer the editor than what the
        // client shows), not the unchanged ones, which the client holds.
        // Any other superseded run: its first changed page.
        let edited_anyway = quiet
            && changed
            && t.incremental
            && (!t.changed_sent || t.awaiting.get())
            && t.superseded_only()
            && (i as u32) >= t.next;
        if edited_anyway {
            self.deliver(&mut t, i as u32, false);
            t.sent_changed(true);
            t.forms_after = true;
        }
        if (!quiet && t.next == i as u32) || edited_anyway {
            if !edited_anyway {
                self.deliver(&mut t, i as u32, false);
                t.next = i as u32 + 1;
                t.sent_changed(changed);
            }
            if t.first_index.is_none() {
                t.first_index = Some(i as u32);
                t.first_page_ms = Some(t.t0.elapsed().as_secs_f64() * 1e3);
                t.first_cpu_ms = Some((incr::thread_cpu_s() - t.cpu0) * 1e3);
                t.first_emit_ms = Some((displaylist::emit_ns() - t.emit0) as f64 * 1e-6);
                t.first_send_ms = Some(t.send_ns as f64 * 1e-6);
                t.first_pmu = crate::os::thread_counts();
                t.first_flt = crate::os::events();
                crate::os::phase_mark('d');
                t.first_marks = crate::os::phase_marks();
                t.first_restore_us = crate::checkpoint::take_restore_steps();
                t.first_io = crate::os::io_times();
                // (`FLASHTEX_PERF_MARKS`: `d`, the first page delivered)
                crate::os::perf_mark_as('d');
                let count = t.old_count.max(i + 1);
                t.pages_status(count, false);
            }
        } else if !t.quiet() && (i as u32) < t.next {
            // A later pass of the same compile (DESIGN.md §5.5: the `.aux`
            // it wrote changed, or a `.bbl` the tools made) typeset a page
            // this compile already delivered: the client gets the new one
            // (a later pass goes forward, so these are in page order too).
            self.deliver(&mut t, i as u32, false);
        }
        // What the user waits for is out (`sched`): the edited page, the one
        // the window shows and the one below it, which it may show too, with
        // the forms they draw.
        if i as u32 > t.view && t.owed.is_empty() && (t.changed_sent || !t.incremental) {
            crate::sched::set(if t.incremental {
                crate::sched::Work::Rest
            } else {
                crate::sched::Work::Fill
            });
        }
        self.target = Some(t);
    }
}

/// The display-list writer's sink in the host.
struct HostSink(Rc<RefCell<Live>>);

impl Sink for HostSink {
    fn emit(&mut self, e: Emitted) {
        self.0.borrow_mut().emit(e);
    }
}

/// The resident document.
struct Doc {
    job: Job,
    session: incr::Session,
    /// Generation: peers holding pages of an older one start afresh.
    gen: u64,
    compiles: u64,
    /// The user's files as the last compile read them (to move source
    /// spans with their lines when they are edited), each with its stat
    /// signature then (`None`: unknown, so it is compared again).
    texts: HashMap<String, Text>,
    tools: DocTools,
    /// The document was typeset once more for pages nothing held, since the
    /// client's last edit (`lacks` in `Engine::compile`).
    gap_filled: bool,
    /// A run from the format was stopped by newer work (past S₀, which it
    /// keeps): S₀ is persisted after the next compile that completes, not
    /// while that work waits.
    s0_unsaved: bool,
    /// A restart in the preamble took S₀ again (PREAMBLE-FAST): S₀ is
    /// persisted once the host is idle (`save_idle`), not after every
    /// keystroke in the preamble (20 MB each).
    s0_when_idle: bool,
    /// Lane REOPEN-3: `incr::Session::s0_taken` when S₀ was last saved (or
    /// opened from disk): one taken since (the `.aux` point the anchor
    /// after a tool's follow-up compile) is persisted once the host is
    /// idle, before S₁, which is taken over the stored S₀.
    s0_taken_saved: u64,
    /// The last `COMPILE`'s `viewport`, and S₁ (`incr::Session::prepare_s1`)
    /// is to be persisted for it once the host is idle.
    viewport: Option<usize>,
    s1_when_idle: bool,
    /// The user edited the document (what the app sends as it opens it is
    /// no edit): a host that ends saves it first (`super::leave`).
    edited: bool,
    /// How the last save of S₁ went (`save_s1`: the page it was taken at,
    /// or why there is none), which every later DONE says (`s1_save`): a
    /// refusal is otherwise only in the host's stderr. Shared with the
    /// writer thread, whose write may fail.
    s1_saved: S1Saved,
    /// S₀'s key signatures are to be stored for a reopen once a check finds
    /// them settled (`save_sigs`, `super::settled`), and how many idle
    /// checks are left for that.
    sigs_when_idle: bool,
    sigs_tries: u8,
    /// Lane REOPEN: the S₁ ladder this process stored last, each rung's
    /// page, checkpoint and header as encoded (`s1::RungBase`): a later
    /// save keeps the rungs whose checkpoints are still in the run's
    /// history and writes only those after. With each rung's font map hash.
    /// The headers are dropped once a save is over (`save_s1`).
    ladder: Vec<Rung>,
    /// Lane REOPEN-2: the S₁ this process stored last, which a later idle
    /// save keeps when it is still the one to store (`save_s1`).
    s1_last: Option<S1Last>,
    /// The S₀ file's content hash the ladder (`ladder`) was stored over.
    s1_last_s0: Option<[u64; 2]>,
}

/// Lane REOPEN-2: after a reopen loaded stored files (`stored`: each
/// one's pages, font map hash, header as encoded and its run's page count;
/// `ladder`: rungs, else a single S₁), take them as what this process
/// stored last, so that an idle save keeps those no run has reached since
/// instead of writing them all again (`save_s1`).
fn adopt_s1(
    doc: &mut Doc,
    s0: Option<&std::path::Path>,
    stored: Vec<(usize, [u64; 2], Vec<u8>, usize)>,
    ladder: Option<&std::path::Path>,
) {
    let loaded = doc.session.loaded_s1();
    if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
        eprintln!(
            "flashtex-host: the open loaded {:?} of the stored {:?}",
            loaded.iter().map(|l| l.0).collect::<Vec<_>>(),
            stored.iter().map(|s| s.0).collect::<Vec<_>>()
        );
    }
    let Some(s0_data) = s0.and_then(|p| super::s1::s0_data_hash(&p.to_string_lossy()).ok()) else {
        return;
    };
    if loaded.is_empty() {
        return;
    }
    if let Some(p1) = ladder {
        // (S₁ beside the ladder, which the open did not load: the same
        // save stored it with the rungs, or kept it with them; a stale one
        // is only checked and passed over by the open that falls back to
        // it, `s1::File::check`)
        if let Some((page, total, s1_s0, map)) = super::s1::stored_s1(p1) {
            if s1_s0 == s0_data {
                doc.s1_last = Some(S1Last {
                    page,
                    total,
                    s0_data,
                    map,
                });
            }
        }
        let mut stored = stored;
        doc.ladder = loaded
            .iter()
            .map_while(|&(k, id)| {
                let i = stored.iter().position(|s| s.0 == k)?;
                let (_, map, hb, _) = stored.swap_remove(i);
                // (its header as encoded is read again when a save writes
                // over it, `save_s1`, and must hash as this one)
                let h = crate::persist::hash128(&hb);
                Some((k, id, Vec::new(), map, false, h))
            })
            .collect();
        doc.s1_last_s0 = Some(s0_data);
    } else if let ([(k, _)], [(page, map, _, total)]) = (&loaded[..], &stored[..]) {
        if k == page {
            doc.s1_last = Some(S1Last {
                page: *page,
                total: *total,
                s0_data,
                map: *map,
            });
        }
    }
}

/// The fonts a page or form uses, each `/F<f>` with its key, and the forms
/// it draws.
type Uses = (Vec<(u32, [u8; 32])>, Vec<u32>);

/// What the kept pages, in order, and their forms use.
struct KeptFonts {
    pages: Vec<Uses>,
    forms: std::collections::HashMap<u32, Uses>,
}

impl KeptFonts {
    /// The fonts of the first `n` pages and of the forms those draw, which
    /// the open checks the writer still makes (`Globals::dl_fonts_hold`):
    /// one only a later page uses may not be loaded at the last rung (lane
    /// reopen-fix).
    fn before(&self, n: usize) -> Vec<(u32, [u8; 32])> {
        let mut fonts = vec![];
        let mut seen = std::collections::HashSet::new();
        let mut todo: Vec<&Uses> = self.pages.iter().take(n).collect();
        while let Some((f, forms)) = todo.pop() {
            fonts.extend(f);
            todo.extend(
                forms
                    .iter()
                    .filter(|&&i| seen.insert(i))
                    .filter_map(|i| self.forms.get(i)),
            );
        }
        fonts.sort_unstable();
        fonts.dedup();
        fonts
    }
}

/// Lane REOPEN-2: put the pages kept with the ladder (`k`) in the host's
/// cache, with the forms, fonts and images they use, and send them to the
/// compile's client, the viewport's (`v`) first, stale until the open
/// confirms them (`confirm_kept_pages`); a run that ships a page again
/// replaces it as usual. `None`: a font or image the writer cannot take
/// (nothing is sent). Else the fonts the pages and forms use, those of the
/// pages before the last rung for the open to check (`KeptFonts::before`).
fn show_kept_pages(
    live: &Rc<RefCell<Live>>,
    k: super::pages::Kept,
    v: Option<usize>,
) -> Option<KeptFonts> {
    let uses = |e: &Emitted| (e.fonts.clone(), e.forms.clone());
    let used = KeptFonts {
        pages: k.pages.iter().map(uses).collect(),
        forms: k.forms.iter().map(|e| (e.index, uses(e))).collect(),
    };
    for (key, f) in &k.fonts {
        if !displaylist::restore_font_res(key, f) {
            eprintln!("flashtex-host: no kept pages: a font the writer cannot take");
            return None;
        }
    }
    for (key, i) in &k.images {
        if !displaylist::restore_image_res(key, i) {
            eprintln!("flashtex-host: no kept pages: an image the writer cannot take");
            return None;
        }
    }
    let n = k.pages.len();
    let mut l = live.borrow_mut();
    for f in k.forms {
        let ver = l.next_version;
        l.next_version += 1;
        l.forms.insert(f.index, Cached::new(f, ver));
    }
    if l.pages.len() < n {
        l.pages.resize_with(n, || None);
    }
    for e in k.pages {
        let ver = l.next_version;
        l.next_version += 1;
        let i = e.index as usize;
        if let Some(p) = &l.packer {
            p.pack(&e.body);
        }
        l.pages[i] = Some(Cached::new(e, ver));
    }
    if let Some(mut t) = l.target.take() {
        let order = v.filter(|&v| v < n).into_iter().chain(0..n);
        for j in order {
            let Some(Some(c)) = l.pages.get(j) else {
                continue;
            };
            if t.ps.held.get(&(j as u32)) != Some(&c.version) {
                if !t.send(&c.e) {
                    break;
                }
                t.ps.held.insert(j as u32, c.version);
            }
            l.send_forms(&mut t, &c.e.forms);
        }
        // (none current yet: `t.next` is 0)
        t.pages_status(t.old_count.max(n), false);
        l.target = Some(t);
    }
    Some(used)
}

/// Lane REOPEN-2 (`incr::Session::set_kept_pages`): the open loaded the
/// ladder up to page `at.0` (pages shipped before its last rung), whose
/// frames hash to `at.1`: when the kept pages' (`kept`) begin with those,
/// the pages before it that `show_kept_pages` sent are current.
/// `false`: not those; they stay stale, and the fills ship the pages.
fn confirm_kept_pages(
    live: &Rc<RefCell<Live>>,
    kept: &[super::pages::Frame],
    at: (usize, [u64; 2]),
) -> bool {
    if !super::pages::frames_hold(kept, at) {
        if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
            eprintln!(
                "flashtex-host: kept pages stale: {} kept, the ladder loaded {} of another run",
                kept.len(),
                at.0,
            );
        }
        return false;
    }
    let mut l = live.borrow_mut();
    if let Some(mut t) = l.target.take() {
        l.catch_up(&mut t, at.0 as u32);
        t.pages_status(t.old_count.max(at.0), false);
        l.target = Some(t);
    }
    true
}

/// Lane REOPEN-2: keep the host's pages, with the forms, fonts and images
/// they use and the writer's names (`super::pages`), beside S₁'s `p1`; or
/// say why not and remove those kept before.
fn save_pages(
    live: &RefCell<Live>,
    session: &incr::Session,
    p1: &std::path::Path,
    s0_data: Option<[u64; 2]>,
    lean: bool,
    waiting: &dyn Fn() -> bool,
) -> bool {
    let refuse = |why: &str| {
        eprintln!("flashtex-host: no kept pages: {why}");
        super::pages::remove(p1);
        true
    };
    let Some(s0_data) = s0_data else {
        return refuse("no S0 file");
    };
    if session.is_paused() {
        return refuse("the run is not complete");
    }
    let l = session.pages.len();
    // (kept pages a reopen showed and did not confirm are still the host's
    // until the fills ship the pages again: never kept under this run's
    // frames, which a later reopen would confirm them by -- an idle save
    // while the fills wait, the tools' deferral, after a save that wrote
    // its rungs and not its pages)
    if session.s1_fills_pending() {
        return refuse("the fills from the stored rungs have not run");
    }
    let live = live.borrow();
    let Some(page_list) = live.pages.get(..l).and_then(|v| {
        v.iter()
            .map(|c| c.as_ref().map(|c| c.e.clone()))
            .collect::<Option<Vec<_>>>()
    }) else {
        return refuse("a page the host does not have");
    };
    if waiting() {
        return false;
    }
    // (the forms they draw, and those those draw)
    let mut forms: Vec<Emitted> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut todo: Vec<u32> = page_list
        .iter()
        .flat_map(|e| e.forms.iter().copied())
        .collect();
    while let Some(f) = todo.pop() {
        if !seen.insert(f) {
            continue;
        }
        match live.forms.get(&f) {
            Some(c) => {
                todo.extend(&c.e.forms);
                forms.push(c.e.clone());
            }
            None => return refuse("a form the host does not have"),
        }
    }
    forms.sort_by_key(|e| e.index);
    if waiting() {
        return false;
    }
    let (mut fonts, mut images) = (vec![], vec![]);
    let (mut seen_f, mut seen_i) = (
        std::collections::HashSet::new(),
        std::collections::HashSet::new(),
    );
    for e in page_list.iter().chain(&forms) {
        for (_, k) in &e.fonts {
            if seen_f.insert(*k) {
                match displaylist::font_res(k) {
                    Some(d) => fonts.push((*k, d)),
                    None => return refuse("a font the writer does not have"),
                }
            }
        }
        for (_, k) in &e.images {
            if seen_i.insert(*k) {
                match displaylist::image_res(k) {
                    Some(d) => images.push((*k, d)),
                    None => return refuse("an image the writer does not have"),
                }
            }
        }
    }
    let Some(names) = displaylist::names() else {
        return refuse("no writer");
    };
    drop(live);
    if waiting() {
        return false;
    }
    let frames = session
        .pages
        .iter()
        .map(|p| (p.frame, p.frame_len))
        .collect();
    let save = super::pages::Save {
        s0_data,
        pages: l,
        frames,
        names,
        page_list,
        forms,
        fonts,
        images,
    };
    let at = p1.to_path_buf();
    let work: super::s0write::Work =
        Box::new(move |cancel| save.write(&at, cancel).map(|w| (w.pack, w.manifest)));
    let done: super::s0write::Done = Box::new(move |r, write_s| match r {
        Ok((pack, manifest)) => server::say(&format!(
            "flashtex-host: {}",
            obj([
                ("saved_pages", Json::Int(l as i64)),
                ("bytes", Json::Int((pack + manifest) as i64)),
                ("pack", Json::Int(pack as i64)),
                ("manifest", Json::Int(manifest as i64)),
                ("write_ms", Json::Num((write_s * 1e4).round() / 10.0)),
            ])
        )),
        Err(e) => eprintln!("flashtex-host: keeping the pages: {e}"),
    });
    let key = super::pages::manifest_path(p1)
        .to_string_lossy()
        .into_owned();
    if lean {
        let t = Instant::now();
        let r = work(waiting);
        done(r, t.elapsed().as_secs_f64());
    } else {
        super::s0write::submit_work(&key, work, done);
    }
    true
}

/// [`Doc::ladder`]'s rung: page, checkpoint, header as encoded (empty
/// between saves: `save_s1` reads it from the files), font map
/// hash, whether this process stored it (a rung stored over it holds
/// its side table's differences: `s1::RungBase::side_over`), and the hash
/// of its header as encoded (the one read back must be it: lane
/// INCR-AUDIT-3).
type Rung = (
    usize,
    crate::arena::CheckpointId,
    Vec<u8>,
    [u64; 2],
    bool,
    [u64; 2],
);

/// [`Doc::s1_last`]: its page, the run's page count then, the S₀ file's
/// content hash it was stored over and its font map hash.
#[derive(Clone, Copy, PartialEq)]
struct S1Last {
    page: usize,
    total: usize,
    s0_data: [u64; 2],
    map: [u64; 2],
}

/// [`Doc::s1_saved`].
type S1Saved = std::sync::Arc<std::sync::Mutex<Option<Result<usize, String>>>>;

/// The external tools of the resident document (`super::external`).
#[derive(Default)]
struct DocTools {
    memory: Arc<Mutex<external::Memory>>,
    /// A worker is running for this document.
    running: bool,
    /// A compile that ended while the worker ran: the tools look at what
    /// it left when the worker is done.
    pending: Option<(Arc<Conn>, Json, i64)>,
    /// Follow-up compiles since the client's last compile.
    rounds: usize,
    /// Tools ran in this cycle: `settled` is still to be said.
    active: bool,
    /// The last compile's passes stopped for the tools
    /// (`incr::Report::deferred`), and that compile (connection, request,
    /// id): a follow-up compile is owed even if the tools change nothing.
    deferred: Option<(Arc<Conn>, Json, i64)>,
    /// The follow-up compile about to run is of the document without a
    /// tool's file TeX stopped in (`drop_a_bad_tool_file`): no tool runs
    /// after it, which would make the same file again.
    without: bool,
}

/// For the tests of an idle save cut off (`Engine::save_idle`):
/// `FLASHTEX_SAVE_CUT=N:LOOK`, the process's `N`th idle save finds a request
/// waiting from its `LOOK`th look on; `FLASHTEX_SAVE_SLOW=MS`, every
/// 100th look takes `MS`.
fn save_test() -> (Option<(usize, usize)>, std::time::Duration) {
    let var = |n: &str| std::env::var(n).ok();
    let cut = var("FLASHTEX_SAVE_CUT").and_then(|v| {
        let (s, l) = v.split_once(':')?;
        Some((s.parse().ok()?, l.parse().ok()?))
    });
    let slow = var("FLASHTEX_SAVE_SLOW").and_then(|v| v.parse().ok());
    (cut, std::time::Duration::from_millis(slow.unwrap_or(0)))
}

/// The engine thread's requests, with a slot for one taken early: the idle
/// save looks whether one waits (`waiting`), and `mpsc` has no peek.
struct Inbox {
    rx: mpsc::Receiver<Req>,
    held: RefCell<Option<Req>>,
}

impl Inbox {
    /// Whether a request waits; the next `recv` of any kind returns it.
    fn waiting(&self) -> bool {
        let mut held = self.held.borrow_mut();
        if held.is_none() {
            *held = self.rx.try_recv().ok();
        }
        held.is_some()
    }

    fn try_recv(&self) -> Result<Req, mpsc::TryRecvError> {
        match self.held.take() {
            Some(r) => Ok(r),
            None => self.rx.try_recv(),
        }
    }

    fn recv_timeout(&self, d: std::time::Duration) -> Result<Req, mpsc::RecvTimeoutError> {
        match self.held.take() {
            Some(r) => Ok(r),
            None => self.rx.recv_timeout(d),
        }
    }

    fn recv(&self) -> Result<Req, mpsc::RecvError> {
        match self.held.take() {
            Some(r) => Ok(r),
            None => self.rx.recv(),
        }
    }
}

pub(crate) struct Engine {
    cfg: Arc<Config>,
    /// The performance mode in effect (`crate::profile`): the host's
    /// `--profile`, then each client's choice (`Req::Profile`).
    profile: crate::profile::Profile,
    /// The engine thread's own queue: the tools' worker reports there.
    tx: mpsc::Sender<Req>,
    doc: Option<Doc>,
    peers: HashMap<u64, PeerState>,
    live: Rc<RefCell<Live>>,
    gens: u64,
    /// Idle saves begun (`save_idle`).
    saves: usize,
    /// The files the host last wrote (`apply_changes`), with their stat
    /// signature then: the next edit splices into these bytes instead of
    /// reading the file again (a 1,000-page source is 4 MB) while the file
    /// is as the host left it.
    written: Written,
    /// The last `ATTEND` still to act on (`Engine::attend`).
    attention: Option<(Arc<Conn>, incr::Place, u64)>,
    /// When the last keys' `COMPILE`s arrived, the newest last
    /// (`GAPS` and one).
    keys: Vec<Instant>,
}

type Written = HashMap<PathBuf, (crate::system::StatSig, Arc<Vec<u8>>)>;

/// A user's file as the host last saw it (`Doc::texts`): its bytes, their
/// stat signature, and their line ends when counted (`Ends`).
type Text = (Arc<Vec<u8>>, Option<crate::system::StatSig>, Option<Ends>);

impl Engine {
    pub fn new(cfg: Arc<Config>, tx: mpsc::Sender<Req>) -> Engine {
        let live = Rc::new(RefCell::new(Live::new()));
        live.borrow_mut().set_packing(cfg.profile.pack_pages);
        Engine {
            profile: cfg.profile.clone(),
            cfg,
            tx,
            doc: None,
            peers: HashMap::new(),
            live,
            gens: 0,
            saves: 0,
            written: HashMap::new(),
            attention: None,
            keys: vec![],
        }
    }

    pub fn run(mut self, rx: mpsc::Receiver<Req>) {
        let rx = Inbox {
            rx,
            held: RefCell::new(None),
        };
        // `--keep-warm`: after a compile, poll (a busy core) until then.
        let mut hot_until: Option<Instant> = None;
        // The heap's free pages go back to the system once the host has been
        // idle for the profile's `trim_after_ms` after keep-warm (`trim`,
        // `give_back_free_memory`): giving them back takes up to ~0.1 s on
        // 1,000 pages and cannot be interrupted, so it never runs while
        // keystrokes are coming (review of #1300).
        let mut trim_due = false;
        // (S₀'s key signatures, checked again at each idle moment until they
        // are settled: `save_sigs`)
        let mut sigs_due = false;
        // (the idle save, S₀ then S₁: due after the trim, and again at the
        // next idle moment when a request cut it off)
        let mut save_due = false;
        loop {
            let pause = self.cfg.keep_warm_pause;
            let trim_after = self
                .profile
                .trim_after_ms
                .map(std::time::Duration::from_millis);
            let idle_wait = trim_after.or_else(|| {
                self.doc
                    .as_ref()
                    .is_some_and(|d| d.s0_when_idle || d.s1_when_idle || d.sigs_when_idle)
                    .then_some(std::time::Duration::from_secs(2))
            });
            let req = match hot_until {
                Some(t) if Instant::now() < t && pause.is_zero() => match rx.try_recv() {
                    Ok(r) => r,
                    Err(mpsc::TryRecvError::Empty) => {
                        std::hint::spin_loop();
                        continue;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => break,
                },
                // (`--keep-warm-pause`: short sleeps instead of a spin)
                Some(t) if Instant::now() < t => match rx.recv_timeout(pause) {
                    Ok(r) => r,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        // a little work between the sleeps
                        let w = Instant::now();
                        while w.elapsed() < pause {
                            std::hint::spin_loop();
                        }
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                },
                // (merged: the profile's idle trim, and #1551's save of an
                // S₀ a preamble restart took; a profile without the trim
                // still saves that S₀ after the old 2 s idle wait)
                _ if (trim_due || save_due || sigs_due) && idle_wait.is_some() => {
                    // (woken at once on a busy Mac, for a click too)
                    crate::sched::set(crate::sched::Work::Key);
                    match rx.recv_timeout(idle_wait.unwrap_or_default()) {
                        Ok(r) => r,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            crate::sched::set(crate::sched::Work::Fill);
                            if trim_due {
                                save_due = true;
                                trim_due = trim_after.is_some() && !self.trim(&|| rx.waiting());
                                if trim_due {
                                    continue;
                                }
                            }
                            save_due = save_due && !self.save_idle(&|| rx.waiting());
                            if !save_due {
                                sigs_due = !self.save_sigs();
                            }
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                _ => {
                    crate::sched::set(crate::sched::Work::Key);
                    match rx.recv() {
                        Ok(r) => r,
                        Err(_) => break,
                    }
                }
            };
            let compiled = matches!(req, Req::Compile { .. });
            // (these are not what the user waits for: `sched::Work`)
            if matches!(req, Req::ToolsDone { .. } | Req::Profile { .. }) {
                crate::sched::set(crate::sched::Work::Fill);
            }
            match req {
                Req::Warm(done) => {
                    let _ = done.send(self.warm());
                }
                Req::Closed(id) => {
                    self.peers.remove(&id);
                }
                Req::Leave(said) => {
                    let done = self.leave(&said);
                    let _ = said.send(done);
                    break;
                }
                Req::Profile {
                    conn,
                    profile,
                    reply,
                } => {
                    self.set_profile(profile);
                    if reply {
                        let j = obj([("profile", self.profile.json())]);
                        server::send_json(&conn.out, kind::PROFILE, &j);
                    }
                }
                Req::Attend { conn, place, n } => self.attention = Some((conn, place, n)),
                Req::Compile { conn, req, t0 } => {
                    crate::sched::key_begun();
                    conn.queued.fetch_sub(1, Ordering::SeqCst);
                    // (its offset was in the text before this compile's
                    // edits, which say where the user is now; one with none
                    // moves nobody)
                    if has_edits(&req) {
                        self.attention = None;
                    }
                    let c = conn.clone();
                    self.compile(conn, req, t0, None);
                    crate::sched::set(crate::sched::Work::Fill);
                    // DONE is out: prepare the next keystroke's restore
                    // while nothing waits (`incr::Session::prepare_next`)
                    // (the profile's `prepare`; FLASHTEX_NO_PREPARE pins it off)
                    let prepare = self.profile.prepare;
                    if let Some(d) = self.doc.as_mut().filter(|_| prepare) {
                        let _busy = crate::busy::enter(crate::busy::Part::Prepare);
                        d.session
                            .prepare_next(&mut || c.queued.load(Ordering::SeqCst) > 0);
                    }
                    trim_due = true;
                    sigs_due = true;
                }
                Req::ToolsDone {
                    gen,
                    conn,
                    req,
                    id,
                    report,
                } => self.tools_done(gen, conn, req, id, report),
            }
            trim_due |= self.attend();
            if compiled && self.profile.keep_warm_ms > 0 {
                hot_until = Some(
                    Instant::now() + std::time::Duration::from_millis(self.profile.keep_warm_ms),
                );
            }
        }
    }

    /// Prepare the restart points where the client's user is
    /// (`incr::Session::attend`), unless a compile waits or the document's
    /// is not over: then after it. Whether it ran the engine.
    fn attend(&mut self) -> bool {
        let settled =
            |d: &Doc| !d.tools.running && d.tools.deferred.is_none() && !d.session.is_paused();
        let Some(doc) = self.doc.as_mut().filter(|d| settled(d)) else {
            return false;
        };
        // (a waiting compile without edits keeps the place)
        let free =
            |(c, ..): &mut (Arc<Conn>, incr::Place, u64)| c.queued.load(Ordering::SeqCst) == 0;
        let Some((conn, place, n)) = self.attention.take_if(free) else {
            return false;
        };
        // (a client whose last compile was another document's)
        let its = self
            .peers
            .get(&conn.id)
            .is_some_and(|p| p.doc_gen == doc.gen);
        if !its || !self.profile.prepare {
            return false;
        }
        let _busy = crate::busy::enter(crate::busy::Part::Prepare);
        let c = conn.clone();
        let newer =
            move || c.queued.load(Ordering::SeqCst) > 0 || c.attends.load(Ordering::SeqCst) != n;
        // (a key typed there takes up what this finishes: it waits for the
        // rest where that is quicker than its own run over the same pages)
        let (c, at) = (conn.clone(), place.clone());
        let its_key = move || {
            c.attends.load(Ordering::SeqCst) == n
                && (c.typed.lock().unwrap_or_else(|p| p.into_inner()).as_ref())
                    .is_some_and(|typed| at.near(typed))
        };
        // The user is about to type there, and the first key waits for these
        // pages if they are not done: not the background work of
        // `sched::Work::Fill`, which a busy Mac leaves waiting (inf-speed's
        // six places: not over 0.7 s after the click).
        crate::sched::set(crate::sched::Work::Key);
        let done = doc
            .session
            .attend_for(&place, Rc::new(newer.clone()), Rc::new(its_key));
        crate::sched::set(crate::sched::Work::Fill);
        match done {
            Ok(a) => {
                if self.cfg.opts.debug {
                    eprintln!("[incr] attend {place:?}: {a:?}");
                }
                if !matches!(a, incr::Attended::Stopped) {
                    doc.session.prepare_next(&mut || newer());
                } else if conn.queued.load(Ordering::SeqCst) > 0 {
                    // (again after the compile, if that has no edits)
                    self.attention = Some((conn, place, n));
                }
                matches!(a, incr::Attended::Prepared { .. })
            }
            Err(e) => {
                // The engine's state is unknown: the next compile opens the
                // document afresh.
                eprintln!("flashtex-host: attend: {e}");
                self.doc = None;
                self.live.borrow_mut().clear();
                false
            }
        }
    }

    /// Warm the process up: a one-page job in a scratch directory starts
    /// kpathsea, reads the font map and loads the format, so that a
    /// document's first compile (or its reopening from S₀) does not pay
    /// for them. The page is one character of cmr10 shipped with the
    /// primitive `\shipout`, which is all it takes to read the font map
    /// (pdfTeX reads it at the first font it sets): no class, no
    /// `\begin{document}`. A one-page article typeset its class and LaTeX's
    /// start of a document first, which the first compile (it follows at
    /// once when a project opens) waited for and gained little from.
    fn warm(&mut self) -> Result<f64, String> {
        let t = Instant::now();
        let dir = std::env::temp_dir().join(format!("flashtex-host-warm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(
            dir.join("flashtex-warm.tex"),
            "\\font\\warmfont=cmr10 \\pdfprimitive\\shipout\\hbox{\\warmfont W}\\csname @@end\\endcsname\\end\n",
        )
        .map_err(|e| e.to_string())?;
        let here = std::env::current_dir().ok();
        std::env::set_current_dir(&dir).map_err(|e| e.to_string())?;
        let argv: Vec<String> = [
            "pdftex",
            "-fmt=pdflatex",
            "-interaction=batchmode",
            "flashtex-warm.tex",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let o = crate::cli::parse(&argv);
        let r = {
            let mut s = incr::Session::new(o, None, self.opts());
            s.compile(None).map(|_| ())
        };
        if let Some(h) = here {
            let _ = std::env::set_current_dir(h);
        }
        let _ = std::fs::remove_dir_all(&dir);
        r?;
        Ok(t.elapsed().as_secs_f64())
    }

    /// The resident engine's options under the current performance mode.
    fn opts(&self) -> incr::Options {
        let mut o = self.cfg.opts.clone();
        o.apply_profile(&self.profile);
        o
    }

    /// Change the performance mode between compiles (`Req::Profile`). Only
    /// what is kept changes: a smaller budget or dense window thins the
    /// resident document's checkpoints now, and a mode that trims gives the
    /// freed memory back at once rather than after its idle wait.
    fn set_profile(&mut self, p: crate::profile::Profile) {
        if p == self.profile {
            return;
        }
        let shrinks = p.budget < self.profile.budget
            || p.dense < self.profile.dense
            || (p.lean && !self.profile.lean)
            || (p.pack_pages && !self.profile.pack_pages);
        self.profile = p;
        self.live.borrow_mut().set_packing(self.profile.pack_pages);
        if let Some(d) = self.doc.as_mut() {
            d.session.apply_profile(&self.profile);
        }
        if shrinks && self.profile.trim_after_ms.is_some() {
            self.trim(&|| false);
        }
    }

    /// The idle trim (`Profile::trim_after_ms`): the old run's cached
    /// chunks go (and, when lean, the restores' spare tail buffers), and
    /// the heap's free pages go back to the system. It took 11-22 ms on
    /// *Infinite Descent*: like the save it ends early, with `false`, once
    /// a request is `waiting`, to be done again at the next idle moment.
    fn trim(&mut self, waiting: &dyn Fn() -> bool) -> bool {
        if let Some(d) = self.doc.as_mut() {
            let done = if self.profile.lean {
                d.session.trim_caches_deep(waiting)
            } else {
                d.session.trim_caches(waiting)
            };
            if !done {
                return false;
            }
        }
        give_back_free_memory();
        true
    }

    fn s0_path(&self, job: &Job) -> Option<PathBuf> {
        let dir = self.cfg.s0_cache.as_ref()?;
        let key = format!(
            "{}\0{}\0{}\0{:?}\0{}\0{}{}",
            job.root.display(),
            job.main,
            job.format,
            job.shell,
            job.out_dir.display(),
            job.jobname,
            // (only when set: a normal job's stored S0 keeps its key)
            if job.halt { "\0halt" } else { "" }
        );
        // A focused job (`includeonly`, lane FOCUS-CHAPTER) has its own
        // stored S0 (its first line differs), so switching the focus back
        // and forth keeps both.
        let key = match &job.includeonly {
            Some(list) => format!("{key}\0includeonly\0{list}"),
            None => key,
        };
        let h = crate::persist::hash128(key.as_bytes());
        Some(dir.join(format!("{:016x}{:016x}.s0", h[0], h[1])))
    }

    /// Make `job` the resident document.
    fn open(&mut self, job: Job) -> Result<(), String> {
        self.doc = None;
        std::env::set_current_dir(&job.root).map_err(|e| format!("{}: {e}", job.root.display()))?;
        // (the document's own files are watched like TeX Live's; the output
        // directory, which the run writes at every compile, is stat'ed at
        // every check, unless it is the document's directory: `fswatch`)
        let out = job.root.join(&job.out_dir);
        super::damaged::remove_damaged(&job.root, &job.out_dir, &job.jobname);
        let out_c = std::fs::canonicalize(&out).ok();
        if out_c.is_none() || out_c != std::fs::canonicalize(&job.root).ok() {
            crate::fswatch::exclude(&out.to_string_lossy());
            if let Some(c) = out_c {
                crate::fswatch::exclude(&c.to_string_lossy());
            }
        }
        let mut argv = vec!["pdftex".to_string()];
        argv.extend(job.argv());
        let o = crate::cli::parse(&argv);
        let session = incr::Session::new(o, None, self.opts());
        displaylist::init_with_sink(Box::new(HostSink(self.live.clone())));
        self.live.borrow_mut().clear();
        self.gens += 1;
        self.doc = Some(Doc {
            job,
            session,
            gen: self.gens,
            compiles: 0,
            texts: HashMap::new(),
            tools: DocTools::default(),
            gap_filled: false,
            s0_unsaved: false,
            s0_taken_saved: 0,
            s0_when_idle: false,
            viewport: None,
            s1_when_idle: false,
            edited: false,
            s1_saved: Default::default(),
            sigs_when_idle: false,
            sigs_tries: 0,
            ladder: Vec::new(),
            s1_last: None,
            s1_last_s0: None,
        });
        Ok(())
    }

    /// Compile for `conn`: the client's `COMPILE`, or (`cause`) a follow-up
    /// the host starts itself after external tools changed an input.
    fn compile(&mut self, conn: Arc<Conn>, req: Json, t0: Instant, cause: Option<&'static str>) {
        let queue_ms = t0.elapsed().as_secs_f64() * 1e3;
        crate::os::perf_mark_as('a');
        // what the engine thread did while this request waited (LIVE-30MS)
        let queue_by = crate::busy::since(t0);
        let queue_counts = crate::busy::counts_since(t0);
        let arrival_mark = crate::busy::cycles_at(t0);
        let _busy = crate::busy::enter(crate::busy::Part::Request);
        super::crash::serving(&format!(
            "COMPILE id {} main {} ({} edits, {} buffers) from connection {}",
            req.int_field("id").unwrap_or(-1),
            req.str_field("main").unwrap_or("?"),
            req.get("edits")
                .and_then(Json::as_array)
                .map_or(0, |a| a.len()),
            req.get("buffers")
                .and_then(Json::as_array)
                .map_or(0, |a| a.len()),
            conn.id
        ));
        let cpu0 = incr::thread_cpu_s();
        let pmu0 = crate::os::thread_counts();
        let flt0 = crate::os::events();
        let out = conn.out.clone();
        let Some(id) = req.int_field("id") else {
            server::error(&out, None, "request", "COMPILE needs an integer id");
            return self.resume_deferred(&conn);
        };
        let job = match Job::parse(&req, conn.id) {
            Ok(j) => j,
            Err(e) => {
                server::error(&out, Some(id), "request", &e);
                return self.resume_deferred(&conn);
            }
        };
        let t_apply = Instant::now();
        let ev_apply = crate::os::events();
        APPLY_STEPS.with(|a| a.set([0; 5]));
        EDITED.with(|e| e.borrow_mut().clear());
        // (the host's copies stand for files only within the compile that
        // wrote them: `system::KNOWN`)
        crate::system::clear_known_content();
        if let Err(e) = apply_changes(&job.root, &req, &mut self.written) {
            server::error(&out, Some(id), "request", &e);
            return self.resume_deferred(&conn);
        }
        let apply_ms = t_apply.elapsed().as_secs_f64() * 1e3;
        crate::os::phase_mark('p');
        // (its page faults and, on macOS, system calls: `os::events`)
        let apply_ev = ev_apply
            .zip(crate::os::events())
            .map(|(a, b)| (b.0 - a.0, b.1 - a.1));
        let apply_steps = APPLY_STEPS.with(|a| a.get());
        let started = |mode: &str, keep: bool, extra: Vec<(String, Json)>| {
            let mut kv = vec![
                ("id".to_string(), Json::Int(id)),
                ("pid".to_string(), Json::Int(std::process::id() as i64)),
                (
                    "argv".to_string(),
                    Json::Arr(job.argv().iter().map(|a| js(a.as_str())).collect()),
                ),
                (
                    "output_dir".to_string(),
                    js(job.out_dir.display().to_string()),
                ),
                ("mode".to_string(), js(mode)),
                ("keep".to_string(), Json::Bool(keep)),
            ];
            kv.extend(extra);
            if let Some(c) = cause {
                kv.push(("cause".to_string(), js(c)));
            }
            server::send_json(&out, kind::STARTED, &Json::Obj(kv));
        };
        // Superseded (a newer COMPILE is waiting) or cancelled before it
        // started: its edits are on disk; the next compile compiles them.
        if conn.queued.load(Ordering::SeqCst) > 0 || conn.is_cancelled(id) {
            started("resident", true, vec![]);
            server::send_json(
                &out,
                kind::DONE,
                &obj([
                    ("id", Json::Int(id)),
                    ("status", js("cancelled")),
                    ("pages", Json::Int(self.live.borrow().pages.len() as i64)),
                    (
                        "arrival_mark_kc",
                        arrival_mark.map_or(Json::Null, |c| Json::Int((c / 1000) as i64)),
                    ),
                ]),
            );
            return self.resume_deferred(&conn);
        }
        // Pages persist across compiles only for a 3.1 client that asks.
        let incremental =
            conn.minor >= 1 && req.get("incremental").and_then(Json::as_bool) == Some(true);
        let s0_path = self.s0_path(&job);
        // (a folder removed and made again under the same name is another
        // one: the engine reads by relative names, and would go on looking
        // in the one that is gone)
        if self.doc.as_ref().map(|d| &d.job) != Some(&job) || !working_in(&job.root) {
            // (the project's stored files: never pruned while it is open,
            // and used now, `super::s0cache`)
            if let Some(p) = &s0_path {
                super::leave::opened(p);
                super::crash::drop_suspects(p);
                super::s0cache::hold(&[p, &p.with_extension("s1")]);
            }
            if let Err(e) = self.open(job.clone()) {
                return server::error(&out, Some(id), "request", &e);
            }
        }
        let doc = self.doc.as_mut().unwrap();
        doc.edited |= has_edits(&req) && doc.compiles > 0;
        // Source spans follow their lines through the edits.
        let t_moved = Instant::now();
        move_spans(doc, &self.written);
        let move_ms = t_moved.elapsed().as_secs_f64() * 1e3;
        crate::os::phase_mark('m');
        let mut ps = self.peers.remove(&conn.id).unwrap_or_else(PeerState::new);
        let keep = incremental && ps.doc_gen == doc.gen;
        if !keep {
            ps.reset();
            ps.doc_gen = doc.gen;
        }
        ps.peer.have_fonts = displaylist::parse_font_keys(&server::have_fonts(&req).join(","));
        ps.peer.font_formats = Some(displaylist::parse_font_formats(
            &server::font_formats(&req).join(","),
        ));
        ps.peer.form_state = conn.form_state;
        ps.peer.image_state = conn.image_state;
        ps.peer.span_shift = conn.span_shift;
        ps.peer.shading = conn.shading;
        ps.peer.alpha = conn.alpha;
        ps.peer.soft_mask = conn.soft_mask;
        ps.peer.pattern = conn.pattern;
        ps.peer.line_state = conn.line_state;
        ps.peer.shading_pattern = conn.shading_pattern;
        // (`FLASHTEX_S1=off`: a reopen never uses a stored S₁, which is
        // still saved)
        let s1_path = s0_path
            .as_ref()
            .map(|p| p.with_extension("s1"))
            .filter(|_| std::env::var("FLASHTEX_S1").as_deref() != Ok("off"));
        // (a save of these still being written by this process: wait for it)
        if doc.compiles == 0 {
            for p in s0_path.iter().chain(&s1_path) {
                super::s0write::flush(
                    Some(&p.to_string_lossy()),
                    std::time::Duration::from_secs(30),
                );
            }
            if s1_path.is_some() && super::s1::ladder_on() {
                super::s0write::flush(None, std::time::Duration::from_secs(30));
            }
        }
        let reopen = doc.compiles == 0 && s0_path.as_ref().is_some_and(|p| p.is_file());
        super::crash::opening(s0_path.as_deref().filter(|_| reopen));
        // A stored S₁ (lane COLD-OPEN): the pages a reopen from it ships
        // first are from S₁'s on, and the document had its run's count.
        // (read once: the open checks and loads this one)
        // (lane REOPEN: a stored ladder, `FLASHTEX_S1_LADDER`, else S₁)
        let ladder = s1_path
            .as_ref()
            .filter(|_| reopen && super::s1::ladder_on())
            .and_then(|p| super::s1::read_ladder(p));
        // (with a ladder, S₁ beside it is the reopen's fallback when no rung
        // holds: `incr::Session::open_s1_or`)
        let s1_fallback = s1_path.clone().filter(|_| ladder.is_some());
        let mut s1_file: Option<Result<Vec<super::s1::File>, String>> = match ladder {
            Some(l) => Some(l),
            None => s1_path
                .as_ref()
                .filter(|p| reopen && p.is_file())
                .map(|p| super::s1::File::read(&p.to_string_lossy()).map(|f| vec![f])),
        };
        let s1_head = s1_file
            .as_ref()
            .and_then(|f| f.as_ref().ok())
            .and_then(|f| f.last())
            .map(|f| f.head.total as usize);
        started(
            "resident",
            keep,
            vec![("incremental".to_string(), Json::Bool(incremental))],
        );
        if keep {
            // Where the spans the client holds went (SPAN_SHIFT and/or SOURCES).
            for (k, body) in ps.peer.moved() {
                server::send(&out, k, &body);
            }
        }
        let old_count = self.live.borrow().pages.len().max(s1_head.unwrap_or(0));
        // (the client was told of `old_count` pages, `end_at`)
        self.live.borrow_mut().take_behind();
        let viewport = req
            .int_field("viewport")
            .and_then(|v| u32::try_from(v).ok());
        self.live.borrow_mut().target = Some(Target {
            ps,
            conn: conn.clone(),
            id,
            t0,
            incremental,
            old_count,
            next: 0,
            first_index: None,
            first_page_ms: None,
            emitted: 0,
            bytes: 0,
            broken: false,
            went_quiet: false,
            changed_sent: false,
            changed_pages: 0,
            awaiting: doc.session.awaiting(),
            forms_after: false,
            view: viewport.unwrap_or(0),
            cpu0,
            emit0: displaylist::emit_ns(),
            send_ns: 0,
            first_cpu_ms: None,
            first_emit_ms: None,
            first_send_ms: None,
            pmu0,
            first_pmu: None,
            flt0,
            first_flt: None,
            first_marks: vec![],
            first_restore_us: [0; 5],
            first_io: [(0, 0); 8],
            missing: Default::default(),
            owed: Vec::new(),
            provisional: false,
            waits_from: None,
        });
        let mut gap = None;
        if cause.is_none() && has_edits(&req) {
            doc.gap_filled = false;
            self.keys.push(t0);
            self.keys.drain(..self.keys.len().saturating_sub(GAPS + 1));
            let gaps = self.keys.windows(2).map(|k| k[1] - k[0]);
            gap = gaps
                .clone()
                .next_back()
                .filter(|last| *last < TYPING_GAP)
                .and(gaps.min());
        }
        let stop_at = req
            .int_field("viewport")
            .filter(|v| *v >= 0)
            .map(|v| v as usize + 1);
        let doc = self.doc.as_mut().unwrap();
        doc.viewport = stop_at.map(|s| s - 1);
        doc.session.set_next_key(gap.map(|gap| {
            // (a click elsewhere, `ATTEND`: the host is to prepare there)
            let (c, n) = (conn.clone(), conn.attends.load(Ordering::SeqCst));
            incr::NextKey {
                soonest: t0 + gap,
                latest: t0 + NEXT_KEY,
                gone: Box::new(move || c.attends.load(Ordering::SeqCst) != n),
            }
        }));
        // (the last save of S₁, for this DONE: `Doc::s1_saved`)
        let s1_saved = doc.s1_saved.lock().unwrap().clone();
        // Preemption: a newer COMPILE from this client (typing) or its
        // CANCEL stops the run at its next page or segment checkpoint; the
        // next compile keeps what it typeset, or goes back to the run it was
        // replacing (`incr::Session::compile`).
        {
            let c = conn.clone();
            doc.session
                .set_preempt(Some(std::rc::Rc::new(move |_pass, _pages| {
                    c.queued.load(Ordering::SeqCst) > 0 || c.is_cancelled(id)
                })));
            // (a CANCEL stops even a run protected to its edited page)
            let c = conn.clone();
            doc.session
                .set_cancel(Some(std::rc::Rc::new(move |_pass, _pages| {
                    c.is_cancelled(id)
                })));
            // The protection ends once the client has a changed page of this
            // compile (lane TYPING-50MS): the page the engine sees changed is
            // the one that differs from the last complete run, which the
            // client may not hold.
            let live = self.live.clone();
            doc.session.set_painted(Some(std::rc::Rc::new(move || {
                live.try_borrow()
                    .ok()
                    .and_then(|l| l.target.as_ref().map(|t| t.changed_pages))
                    .unwrap_or(0)
            })));
            // Edits before the document has converged (DESIGN.md §5.4): a
            // user's compile may run a provisional first pass, whose pages
            // go out at once, marked stale.
            doc.session
                .set_user_edit(cause.is_none() && has_edits(&req));
            // (the last edit is where the user types)
            let last = req.get("edits").and_then(Json::as_array);
            doc.session
                .set_focus(last.and_then(|a| a.last()).and_then(|e| {
                    let at = u64::try_from(e.int_field("offset")?).ok()?;
                    Some((e.str_field("path")?, at))
                }));
            let live = self.live.clone();
            doc.session
                .set_on_provisional(Some(std::rc::Rc::new(move |waits: Option<usize>| {
                    if let Some(t) = live.borrow_mut().target.as_mut() {
                        t.provisional = true;
                        t.waits_from = waits.or(t.waits_from);
                    }
                })));
            // Nothing new against the run a newer keystroke stopped (a letter
            // typed and deleted again): the pages that run shipped are this
            // compile's. Deliver them now and say they are current, instead
            // of when the run ships its next page: the edited page among
            // them is the keystroke's (lane P4-TYPING-200WPM).
            let live = self.live.clone();
            doc.session
                .set_on_continue(Some(std::rc::Rc::new(move |pages: usize| {
                    let mut l = live.borrow_mut();
                    if let Some(mut t) = l.target.take() {
                        l.catch_up(&mut t, pages as u32);
                        let count = t.old_count.max(pages);
                        t.pages_status(count, false);
                        l.target = Some(t);
                    }
                })));
        }
        // The `progress-v1` heartbeat (spec §6.8): at a pass's first
        // checkpoint, then at most every 250 ms, in every run (a later
        // `.aux` pass whose unchanged pages are not sent included).
        doc.session.set_progress(conn.progress.then(|| {
            let c = conn.clone();
            let last = std::cell::Cell::new((0usize, None::<Instant>));
            std::rc::Rc::new(
                move |pass: usize, pages: usize, g: &mut crate::generated::Globals| {
                    let (last_pass, at) = last.get();
                    if pass != last_pass || at.is_none_or(|t| t.elapsed().as_millis() >= 250) {
                        last.set((pass, Some(Instant::now())));
                        let mut j = obj([
                            ("id", Json::Int(id)),
                            ("pass", Json::Int(pass as i64)),
                            ("page", Json::Int(pages as i64)),
                        ]);
                        // `file`: the innermost file TeX reads (only read
                        // here, at most every 250 ms; never per token).
                        if let (Some(f), Json::Obj(kv)) = (reading(g), &mut j) {
                            kv.push(("file".into(), js(f)));
                        }
                        server::send_json(&c.out, kind::PROGRESS, &j);
                    }
                },
            ) as incr::Progress
        }));
        // Lane P4-MULTIPASS: when a pass leaves work for the external tools
        // (latexmk's rules: a new `.bcf`, `\citation`s, an `.idx`), the
        // further `.aux` passes wait for them: the tools run after `DONE`
        // and the follow-up compile takes up the `.aux` and what the tools
        // made in one pass (`incr::Session::set_defer`), as latexmk orders
        // it, instead of re-typesetting before and again after them.
        {
            let policy = req
                .str_field("external_tools")
                .and_then(Policy::parse)
                .unwrap_or(self.cfg.tools.default);
            if cause.is_none() {
                doc.tools.without = false;
            }
            let rounds_left =
                !doc.tools.without && (cause.is_none() || doc.tools.rounds < external::MAX_ROUNDS);
            doc.tools.deferred = None;
            if policy == Policy::Auto && rounds_left {
                let (root, out_dir, jobname) = (
                    doc.job.root.clone(),
                    doc.job.out_dir.clone(),
                    doc.job.jobname.clone(),
                );
                let (cfg, memory, c) = (
                    self.cfg.tools.clone(),
                    doc.tools.memory.clone(),
                    conn.clone(),
                );
                doc.session.set_defer(Some(std::rc::Rc::new(move |journal| {
                    let snap = external::snapshot(&root, &out_dir, &jobname, journal);
                    !snap.is_empty()
                        && external::Job {
                            snap,
                            policy,
                            cfg: cfg.clone(),
                            memory: memory.clone(),
                            conn: c.clone(),
                            id,
                        }
                        .due()
                })));
            } else {
                doc.session.set_defer(None);
            }
        }
        super::crash::panic_test();
        let t_run = Instant::now();
        let busy_run = crate::busy::enter(crate::busy::Part::Typeset);
        let mut open_error = None;
        // Lane REOPEN-2: what a later idle save keeps of the stored files
        // the open loads (`adopt_s1`): each one's pages, font map hash,
        // header as encoded and its run's page count.
        let stored: Vec<(usize, [u64; 2], Vec<u8>, usize)> = match s1_file.as_mut() {
            Some(Ok(fs)) => fs
                .iter_mut()
                .map(|f| {
                    let hb = std::mem::take(&mut f.head_bytes);
                    (f.head.pages as usize, f.map_hash, hb, f.head.total as usize)
                })
                .collect(),
            _ => vec![],
        };
        // Lane REOPEN-2: the pages kept with the ladder (`super::pages`),
        // shown at once, stale: the writer's names go back first, before the
        // open loads anything; the pages are current once it has loaded the
        // rungs, if those are the run's they were kept with
        // (`confirm_kept_pages`), and no fill ships them again.
        if reopen && s1_fallback.is_some() {
            let p1 = s1_path.as_ref().unwrap();
            let s0_data = s0_path
                .as_ref()
                .and_then(|p| super::s1::s0_data_hash(&p.to_string_lossy()).ok());
            let t_kept = Instant::now();
            let kept = super::pages::read_head(p1).and_then(|h| {
                if Some(h.s0_data) != s0_data {
                    return Err("kept pages: over another S0 file".into());
                }
                let k = h.pages()?;
                displaylist::restore_names(h.names)?;
                Ok((h.frames, k))
            });
            let trace = std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some();
            match kept {
                Ok((frames, k)) => {
                    if let Some(fonts) = show_kept_pages(&self.live, k, stop_at.map(|s| s - 1)) {
                        if trace {
                            eprintln!(
                                "flashtex-host: kept pages: {} shown in {:.1} ms",
                                frames.len(),
                                t_kept.elapsed().as_secs_f64() * 1e3
                            );
                        }
                        let live = self.live.clone();
                        // (lane INCR-AUDIT-3: and their fonts' keys are
                        // the ones the writer makes from the font files now)
                        doc.session.set_kept_pages(Some(Box::new(move |at, now, g| {
                            g.dl_fonts_hold(&fonts.before(at))
                                && confirm_kept_pages(&live, &frames, (at, now))
                        })));
                    }
                }
                Err(e) => {
                    if trace {
                        eprintln!("flashtex-host: no kept pages: {e}");
                    }
                }
            }
        }
        let first = if reopen {
            match doc.session.open_s1_or(
                &s0_path.as_ref().unwrap().to_string_lossy(),
                s1_file.take(),
                s1_fallback.as_deref(),
                stop_at,
            ) {
                Ok(r) => {
                    doc.session.set_kept_pages(None);
                    adopt_s1(doc, s0_path.as_deref(), stored, s1_fallback.as_deref());
                    Ok(r)
                }
                Err(e) => {
                    doc.session.set_kept_pages(None);
                    open_error = Some(e);
                    doc.session.compile(stop_at)
                }
            }
        } else {
            doc.session.compile(stop_at)
        };
        let mut viewport_ms = None;
        let result = match first {
            Ok(mut rep) if rep.paused && !rep.preempted => {
                // L4: the requested page is there. Say which pages are
                // current, then typeset the rest.
                viewport_ms = Some(t0.elapsed().as_secs_f64() * 1e3);
                {
                    let mut live = self.live.borrow_mut();
                    let mut t = live.target.take().unwrap();
                    t.pages_status(old_count.max(t.next as usize), false);
                    live.target = Some(t);
                }
                match doc.session.finish() {
                    Ok(r2) => {
                        rep.status = r2.status;
                        rep.pages = r2.pages;
                        rep.converged_at = r2.converged_at;
                        rep.dead_cells = r2.dead_cells;
                        // (the comparison left for after the page: made now)
                        if rep.revalidated_after {
                            rep.revalidated = r2.revalidated;
                        }
                        rep.rerun_pages = r2.rerun_pages;
                        // (TeX gave up after the page: `Live::end_at`)
                        rep.fatal = r2.fatal;
                        rep.paused = r2.paused;
                        rep.preempted = r2.preempted;
                        // the rest's passes may have stopped for the tools
                        rep.passes = r2.passes;
                        rep.deferred = r2.deferred;
                        // (and the first one's pages may stand after all)
                        rep.provisional = r2.provisional;
                        rep.s1_fill_converged = r2.s1_fill_converged;
                        let n = rep.s1_ms.len();
                        rep.s1_ms.extend(r2.s1_ms.iter().skip(n).copied());
                        Ok(rep)
                    }
                    Err(e) => Err(e),
                }
            }
            other => other,
        };
        super::crash::opening(None);
        let run_ms = t_run.elapsed().as_secs_f64() * 1e3;
        drop(busy_run);
        let _busy = crate::busy::enter(crate::busy::Part::Done);
        doc.session.set_preempt(None);
        doc.session.set_cancel(None);
        doc.session.set_painted(None);
        doc.session.set_next_key(None);
        doc.session.set_on_continue(None);
        doc.session.set_on_provisional(None);
        doc.session.set_progress(None);
        doc.session.set_defer(None);
        let deferred = matches!(&result, Ok(r) if r.deferred);
        let stopped = matches!(&result, Ok(r) if r.paused);
        let mut live = self.live.borrow_mut();
        let mut t = live.target.take().unwrap();
        // (the forms the shipped pages draw, before DONE: spec §5)
        live.pay_forms(&mut t);
        let (status, exit_code, count, mode, mut extra) = match &result {
            Ok(rep) => {
                // A run that ended without its PDF (pdfTeX's fatal "no
                // output PDF file produced", `pdftex_fail`: a full disk's
                // `fwrite() failed`, #2218) keeps the pages the client
                // shows, as a compile that `failed` does, or more if it
                // sent more: `pages: 0` would blank the preview.
                let count = if rep.status != 0 && no_output_pdf(&doc.session.terminal()) {
                    live.pages.len().max(old_count)
                } else {
                    rep.pages
                };
                live.end_at(count, rep.fatal);
                live.catch_up(&mut t, count as u32);
                if rep.fatal {
                    // (it was told there are no more: sent again, should the
                    // next compile keep them)
                    t.ps.held.retain(|&j, _| (j as usize) < count);
                }
                // A provisional first pass's pages are replaced by the
                // passes after it. With none after it they are current if
                // none was due, and else stay stale (the tools are due
                // first) for the tools' follow-up compile.
                if rep.passes > 1 || !rep.provisional {
                    t.provisional = false;
                }
                let mut extra = vec![
                    // DESIGN.md §5.4: the first pass was provisional
                    ("provisional".to_string(), Json::Bool(rep.provisional)),
                    (
                        "restart_page".to_string(),
                        Json::Int(rep.restart_pages as i64),
                    ),
                    // a checkpoint between pages (a segment's), and how
                    // many bytes before the edit its input position is
                    (
                        "restart_mid_page".to_string(),
                        Json::Bool(rep.restart_mid_page),
                    ),
                    // before S₀: a preamble edit (the run took S₀ again)
                    (
                        "restart_preamble".to_string(),
                        Json::Bool(rep.restart_preamble),
                    ),
                    // READ-REVALIDATE: a later restart point tried (`crate::revalidate`)
                    (
                        "revalidated".to_string(),
                        rep.revalidated.map(Json::Bool).unwrap_or(Json::Null),
                    ),
                    // ... compared after the run, the edited page sent before
                    (
                        "revalidated_after".to_string(),
                        Json::Bool(rep.revalidated_after),
                    ),
                    // a preamble restart in the middle of the main file's
                    // line (`crate::midline`)
                    (
                        "restart_midline".to_string(),
                        Json::Bool(rep.restart_midline),
                    ),
                    (
                        "arm_revalidated".to_string(),
                        rep.arm_revalidated.map(Json::Bool).unwrap_or(Json::Null),
                    ),
                    // PREAMBLE-PATCH (`incr::PrePatch`)
                    (
                        "preamble_patched".to_string(),
                        rep.preamble_patched.map(Json::Bool).unwrap_or(Json::Null),
                    ),
                    (
                        "restart_next_gap".to_string(),
                        rep.restart_next_gap.map(Json::Int).unwrap_or(Json::Null),
                    ),
                    (
                        "restart_gap".to_string(),
                        if rep.restart_gap == u64::MAX {
                            Json::Null
                        } else {
                            Json::Int(rep.restart_gap as i64)
                        },
                    ),
                    (
                        "converged_at".to_string(),
                        rep.converged_at
                            .map(|c| Json::Int(c as i64))
                            .unwrap_or(Json::Null),
                    ),
                    // the differing words the convergence found only in
                    // cells TeX leaked (`crate::iso::garbage`)
                    ("dead_cells".to_string(), Json::Int(rep.dead_cells as i64)),
                    ("rerun_pages".to_string(), Json::Int(rep.rerun_pages as i64)),
                    // DESIGN.md §5.5: the passes this compile ran, and
                    // whether they stopped for the external tools
                    ("passes".to_string(), Json::Int(rep.passes as i64)),
                    ("deferred".to_string(), Json::Bool(rep.deferred)),
                    // how each pass ran ("cold": from the format;
                    // "incremental": from a checkpoint) and its seconds
                    // (lane COLD-OPEN: a first open's later passes)
                    (
                        "pass_modes".to_string(),
                        Json::Arr(rep.pass_modes.iter().map(|m| js(m.as_str())).collect()),
                    ),
                    (
                        "pass_s".to_string(),
                        Json::Arr(
                            rep.pass_s
                                .iter()
                                .map(|s| Json::Num((s * 1e3).round() / 1e3))
                                .collect(),
                        ),
                    ),
                ];
                if let Some(r) = &rep.cold_reason {
                    extra.push(("cold_reason".to_string(), js(r.as_str())));
                }
                if let Some(e) = &open_error {
                    extra.push(("s0_error".to_string(), js(e.as_str())));
                }
                // lane COLD-OPEN: a reopen from S₁ (the pages before it), or
                // why the stored one was not used; the fill's convergence
                if let Some(n) = rep.s1_pages {
                    extra.push(("s1_pages".to_string(), Json::Int(n as i64)));
                }
                if let Some(e) = &rep.s1_error {
                    extra.push(("s1_error".to_string(), js(e.as_str())));
                }
                if let Some(n) = rep.s1_fill_converged {
                    extra.push(("s1_fill_converged".to_string(), Json::Int(n as i64)));
                }
                // lane REOPEN-2: the pages before the ladder's last rung,
                // sent as they were kept (`keep_pages`), no fill run
                if let Some(n) = rep.s1_kept_pages {
                    extra.push(("s1_kept_pages".to_string(), Json::Int(n as i64)));
                }
                // how the document's last save of S₁ went, before this
                // compile: the page it was taken at, or why there is none
                // (`save_s1`; a refusal is otherwise only in stderr)
                if let Some(s) = &s1_saved {
                    extra.push((
                        "s1_save".to_string(),
                        match s {
                            Ok(p) => obj([("page", Json::Int(*p as i64))]),
                            Err(e) => obj([("error", js(e.as_str()))]),
                        },
                    ));
                }
                if !rep.s1_ms.is_empty() {
                    extra.push((
                        "s1_ms".to_string(),
                        Json::Obj(
                            rep.s1_ms
                                .iter()
                                .map(|(k, v)| (k.to_string(), Json::Num(*v)))
                                .collect(),
                        ),
                    ));
                }
                let st = if rep.status == 0 { "ok" } else { "error" };
                (st, Some(rep.status), count, rep.mode.clone(), extra)
            }
            Err(e) => (
                "failed",
                None,
                live.pages.len(),
                "failed".to_string(),
                vec![("message".to_string(), js(e.as_str()))],
            ),
        };
        // Where the time to the first page went (ms): waiting for the
        // engine thread, applying the edits, moving spans, finding the
        // restart point (of which the S0 key check and finding what
        // changed), restoring it, then the engine to the first page's
        // shipout (of which building display lists), and writing frames.
        {
            let m = |v: f64| Json::Num((v * 1e3).round() / 1e3);
            let o = |v: Option<f64>| v.map(m).unwrap_or(Json::Null);
            let mut st = vec![
                ("queue".to_string(), m(queue_ms)),
                (
                    "queue_by".to_string(),
                    Json::Obj(
                        queue_by
                            .iter()
                            .map(|(k, v)| (k.to_string(), m(*v)))
                            .collect(),
                    ),
                ),
                // the same wait in the engine thread's instructions and cycles
                // (thousands), by part: load-independent (P4-TYPING-200WPM)
                (
                    "queue_by_instr_k".to_string(),
                    Json::Obj(
                        queue_counts
                            .iter()
                            .map(|(k, i, _)| (k.to_string(), Json::Int((*i / 1000) as i64)))
                            .collect(),
                    ),
                ),
                (
                    "queue_by_kc".to_string(),
                    Json::Obj(
                        queue_counts
                            .iter()
                            .map(|(k, _, c)| (k.to_string(), Json::Int((*c / 1000) as i64)))
                            .collect(),
                    ),
                ),
                ("apply".to_string(), m(apply_ms)),
                (
                    "apply_sys".to_string(),
                    apply_ev.map_or(Json::Null, |e| Json::Int(e.1 as i64)),
                ),
                (
                    "apply_us".to_string(),
                    Json::Arr(apply_steps.iter().map(|&u| Json::Int(u as i64)).collect()),
                ),
                ("move_spans".to_string(), m(move_ms)),
                ("first_page".to_string(), o(t.first_page_ms)),
                ("first_page_cpu".to_string(), o(t.first_cpu_ms)),
                ("first_page_dl".to_string(), o(t.first_emit_ms)),
                ("first_page_send".to_string(), o(t.first_send_ms)),
            ];
            if let Ok(rep) = &result {
                st.push(("find".to_string(), m(rep.find_s * 1e3)));
                st.push(("key".to_string(), m(rep.key_s * 1e3)));
                st.push(("changes".to_string(), m(rep.changes_s * 1e3)));
                st.push(("restore".to_string(), m(rep.restore_s * 1e3)));
                st.push(("tests".to_string(), Json::Int(rep.tests as i64)));
                st.push(("test".to_string(), m(rep.test_s * 1e3)));
                // (a run newer work stopped: what this compile did with it
                // first, inside `key` and `find`)
                if !rep.paused_how.is_empty() {
                    st.push(("paused_how".to_string(), js(rep.paused_how)));
                    st.push(("paused".to_string(), m(rep.paused_s * 1e3)));
                    if let Some(i) = rep.paused_instr {
                        st.push(("paused_instr_k".to_string(), Json::Int((i / 1000) as i64)));
                    }
                }
                if let Some((p, w, c)) = rep.edited {
                    st.push(("edited_page".to_string(), Json::Int(p as i64)));
                    st.push(("edited_wall".to_string(), m(w * 1e3)));
                    st.push(("edited_cpu".to_string(), m(c * 1e3)));
                }
            }
            st.push((
                "dl".to_string(),
                m((displaylist::emit_ns() - t.emit0) as f64 * 1e-6),
            ));
            st.push(("send".to_string(), m(t.send_ns as f64 * 1e-6)));
            // BOX-MEMO's counts over the session: offers, hits, recordings
            // committed, control sequences a replay entered (`boxmemo`)
            st.push((
                "boxmemo".to_string(),
                Json::Arr(
                    crate::boxmemo::counts()
                        .iter()
                        .map(|&c| Json::Int(c as i64))
                        .collect(),
                ),
            ));
            // the file watcher's counts over the session: signatures served,
            // stats made in checks, drains with events, overflows (`fswatch`)
            st.push((
                "fswatch".to_string(),
                Json::Arr(
                    crate::fswatch::counts()
                        .iter()
                        .map(|&c| Json::Int(c as i64))
                        .collect(),
                ),
            ));
            st.push(("cpu".to_string(), m((incr::thread_cpu_s() - t.cpu0) * 1e3)));
            // the convergence tests' old chunks kept and rewound
            // (`arena::OldCache`), over this document's engine space
            {
                let (kept, rewound) = doc.session.old_cache_counts();
                st.push(("old_kept".to_string(), Json::Int(kept as i64)));
                st.push(("old_rewound".to_string(), Json::Int(rewound as i64)));
            }
            // The phases to the first page: wall, user and (macOS) system
            // time in µs from the mark before (`os::phase_marks`; `a` the
            // compile's start, `p` the edits applied, `m` the spans moved,
            // `f` the restart point found, `r` the checkpoint restored, `k`
            // the restore done, `b` the engine resumed, `q` a revalidation's
            // comparison begun, `v` made, `j` its reattach done, `e` the edited page's
            // shipout, `d` the first page delivered), with the engine
            // thread's instructions (thousands) where counted, and the
            // restore's steps (`checkpoint::take_restore_steps`)
            if !t.first_marks.is_empty() {
                let m = &t.first_marks;
                let v = m
                    .windows(2)
                    .map(|w| {
                        let (a, b) = (w[0], w[1]);
                        Json::Arr(vec![
                            js(b.mark.to_string()),
                            Json::Int(((b.ns.saturating_sub(a.ns)) / 1000) as i64),
                            Json::Int(b.user_us.saturating_sub(a.user_us) as i64),
                            match (a.sys_us, b.sys_us) {
                                (Some(x), Some(y)) => Json::Int(y.saturating_sub(x) as i64),
                                _ => Json::Null,
                            },
                            match (a.instr, b.instr) {
                                (Some(x), Some(y)) => {
                                    Json::Int((y.saturating_sub(x) / 1000) as i64)
                                }
                                _ => Json::Null,
                            },
                        ])
                    })
                    .collect();
                st.push(("marks".to_string(), Json::Arr(v)));
                // (`os::io_time`: calls and µs by kind, to the first page)
                st.push((
                    "io_us".to_string(),
                    Json::Arr(
                        t.first_io
                            .iter()
                            .map(|&(n, ns)| {
                                Json::Arr(vec![Json::Int(n as i64), Json::Int((ns / 1000) as i64)])
                            })
                            .collect(),
                    ),
                ));
                st.push((
                    "restore_us".to_string(),
                    Json::Arr(
                        t.first_restore_us
                            .iter()
                            .map(|&u| Json::Int(u as i64))
                            .collect(),
                    ),
                ));
            }
            // Page faults and system calls (macOS; `_sys`): the whole
            // compile, to the first page, the restore and what an abandoned
            // run's handling took (`os::events`)
            if let (Some(a), Some(b)) = (t.flt0, crate::os::events()) {
                let mut both = |k: &str, v: (u64, u64)| {
                    st.push((format!("{k}flt"), Json::Int(v.0 as i64)));
                    st.push((format!("{k}sys"), Json::Int(v.1 as i64)));
                };
                both("", (b.0 - a.0, b.1 - a.1));
                if let Some(f) = t.first_flt {
                    both("first_page_", (f.0 - a.0, f.1 - a.1));
                }
                if let Ok(rep) = &result {
                    for (k, v) in [("restore_", rep.restore_flt), ("paused_", rep.paused_flt)] {
                        if let Some(v) = v {
                            both(k, v);
                        }
                    }
                }
            }
            // Instructions and cycles of the engine thread, in thousands:
            // the whole compile, to the first page, and (from the session)
            // the restore and to the edited page. Load does not move them.
            if let (Some(a), Some(b)) = (t.pmu0, crate::os::thread_counts()) {
                let k = |x: u64| Json::Int((x / 1000) as i64);
                st.push(("instr_k".to_string(), k(b.0 - a.0)));
                st.push(("cycles_k".to_string(), k(b.1 - a.1)));
                if let Some(f) = t.first_pmu {
                    st.push(("first_page_instr_k".to_string(), k(f.0 - a.0)));
                    // absolute engine-thread cycle marks (thousands): the
                    // first page's, and this request's arrival
                    st.push(("first_page_mark_kc".to_string(), k(f.1)));
                }
                if let Some(c) = arrival_mark {
                    st.push(("arrival_mark_kc".to_string(), k(c)));
                }
                if let Ok(rep) = &result {
                    if let Some(r) = rep.restore_instr {
                        st.push(("restore_instr_k".to_string(), k(r)));
                    }
                    if let Some(e) = rep.edited_instr {
                        st.push(("edited_instr_k".to_string(), k(e)));
                    }
                    // (from the compile's start: the find, a revalidation's
                    // window and the restore included)
                    if let Some(e) = rep.edited_mark.filter(|&e| e >= a.0) {
                        st.push(("to_edited_instr_k".to_string(), k(e - a.0)));
                    }
                    if let Some(e) = rep.typeset_instr {
                        st.push(("typeset_instr_k".to_string(), k(e)));
                    }
                    if let Some(e) = rep.typeset_cycles {
                        st.push(("typeset_cycles_k".to_string(), k(e)));
                    }
                    if let Some(e) = rep.test_instr {
                        st.push(("test_instr_k".to_string(), k(e)));
                    }
                }
            }
            extra.push(("stages".to_string(), Json::Obj(st)));
        }
        let cancelled = t.quiet() || t.went_quiet;
        if !cancelled {
            t.pages_status(count, true);
        }
        drop(live);
        let mut ndiag = 0;
        if !cancelled {
            let term = doc.session.terminal();
            if conn.diag {
                // diag-v1 (spec §6.7): the side channel's notes, every one
                // of the document (kept pages' too), the spans they name
                // declared first.
                let (diags, spans) = super::diag::build(&job.root, id, &doc.session.notes(), &term);
                if let Some(src) = t.ps.peer.sources_for(&spans) {
                    server::send(&out, kind::SOURCES, &src);
                }
                for d in &diags {
                    server::send(&out, kind::DIAG, &d.encode());
                }
                ndiag = diags.len() as u64;
            } else {
                ndiag =
                    server::diagnostics(std::io::BufReader::new(&term[..]), &out, id, &job.root);
            }
        }
        let pdf = job.out_dir.join(format!("{}.pdf", job.jobname));
        let log = job.out_dir.join(format!("{}.log", job.jobname));
        let path_or_null = |p: &Path| {
            if p.is_file() {
                js(p.display().to_string())
            } else {
                Json::Null
            }
        };
        let ms = |v: f64| Json::Num((v * 1e3).round() / 1e3);
        let mut kv = vec![
            ("id".to_string(), Json::Int(id)),
            (
                "status".to_string(),
                js(if cancelled && status != "failed" {
                    "cancelled"
                } else {
                    status
                }),
            ),
            (
                "exit_code".to_string(),
                exit_code.map(|c| Json::Int(c as i64)).unwrap_or(Json::Null),
            ),
            ("pages".to_string(), Json::Int(count as i64)),
            ("bytes".to_string(), Json::Int(t.bytes as i64)),
            ("diagnostics".to_string(), Json::Int(ndiag as i64)),
            (
                "elapsed_ms".to_string(),
                ms(t0.elapsed().as_secs_f64() * 1e3),
            ),
            (
                "first_page_ms".to_string(),
                t.first_page_ms.map(ms).unwrap_or(Json::Null),
            ),
            (
                "viewport_ms".to_string(),
                viewport_ms.map(ms).unwrap_or(Json::Null),
            ),
            ("run_ms".to_string(), ms(run_ms)),
            ("move_spans_ms".to_string(), ms(move_ms)),
            ("mode".to_string(), js(mode.as_str())),
            ("keep".to_string(), Json::Bool(keep)),
            ("typeset_pages".to_string(), Json::Int(t.emitted as i64)),
            ("pdf".to_string(), path_or_null(&pdf)),
            ("log".to_string(), path_or_null(&log)),
        ];
        kv.extend(extra);
        // Memory accounting (FLASHTEX_MEMSTAT=1; lane P4-MEMORY): the
        // session's parts (`incr::Session::mem_stats`) and the page cache.
        if std::env::var_os("FLASHTEX_MEMSTAT").is_some() {
            let live = self.live.borrow();
            let pages: i64 = live.pages.iter().flatten().map(|c| c.bytes() as i64).sum();
            let forms: i64 = live.forms.values().map(|c| c.bytes() as i64).sum();
            let mut m: Vec<(String, Json)> = doc
                .session
                .mem_stats()
                .into_iter()
                .map(|(k, v)| (k, Json::Int(v)))
                .collect();
            m.push(("page_cache".into(), Json::Int(pages)));
            m.push(("form_cache".into(), Json::Int(forms)));
            m.push((
                "texts".into(),
                Json::Int(doc.texts.values().map(|(t, _, _)| t.len() as i64).sum()),
            ));
            m.push((
                "written".into(),
                Json::Int(self.written.values().map(|(_, t)| t.len() as i64).sum()),
            ));
            // (the S₁ ladder's rung headers held between saves)
            m.push((
                "ladder_heads".into(),
                Json::Int(doc.ladder.iter().map(|r| r.2.len() as i64).sum()),
            ));
            kv.push(("mem".into(), Json::Obj(m)));
        }
        if let Some(c) = cause {
            kv.push(("cause".to_string(), js(c)));
        }
        server::send_json(&out, kind::DONE, &Json::Obj(kv));
        let failed = result.is_err();
        // (pages of the finished document that nothing holds to send)
        let lacks = matches!(&result, Ok(r) if !r.paused && !r.fatal && !r.deferred)
            && !t.broken
            && t.missing.range(..count as u32).next().is_some();
        let cold = matches!(mode.as_str(), "cold");
        let preamble = matches!(&result, Ok(r) if r.restart_preamble);
        let fatal = matches!(&result, Ok(r) if r.fatal);
        self.peers.insert(conn.id, t.ps);
        if failed {
            // The engine's state is unknown: start the document afresh.
            self.doc = None;
            self.live.borrow_mut().clear();
            return;
        }
        let doc = self.doc.as_mut().unwrap();
        doc.compiles += 1;
        doc.tools.deferred = deferred.then(|| (conn.clone(), req.clone(), id));
        crate::system::clear_known_content();
        if !stopped {
            displaylist::compile_ended();
        }
        remember_texts(doc);
        // Persist S₀ after a full run (off the keystroke path: DONE is out),
        // or after the first complete compile behind a stopped one.
        let _busy = crate::busy::enter(crate::busy::Part::Other);
        let save = (cold || doc.s0_unsaved) && !stopped;
        doc.s0_unsaved = (cold || doc.s0_unsaved) && stopped;
        let retaken = doc.session.s0_taken() != doc.s0_taken_saved;
        doc.s0_when_idle = !save && (preamble || retaken || doc.s0_when_idle);
        // S₁ at the viewport once the host is idle (a stopped run is not
        // saved: `prepare_s1` says so, and the next compile asks again)
        // (without a viewport too: the app sends none while its view is at
        // the first page, and the ladder and the kept pages are for a
        // reopen anywhere)
        doc.s1_when_idle = self.cfg.s0_cache.is_some();
        doc.sigs_when_idle = self.cfg.s0_cache.is_some() && !stopped;
        doc.sigs_tries = 8;
        if save {
            self.save_s0(&|| false);
        }
        if cancelled {
            return;
        }
        // A document is not settled with a page the host cannot send: it is
        // typeset once more, from the format, with the text it has (once a
        // text: `Doc::gap_filled`). No known way leads here; one did, and the
        // pages stayed away until something changed on them.
        if lacks && conn.queued.load(Ordering::SeqCst) == 0 {
            let doc = self.doc.as_mut().unwrap();
            if !std::mem::replace(&mut doc.gap_filled, true) {
                eprintln!("flashtex-host: pages are missing: the document is typeset again");
                doc.session.typeset_whole("a page the host does not have");
                return self.compile(conn, follow_up(req), Instant::now(), Some("tools"));
            }
        }
        // A compile that stopped on a fatal error runs no tool, as latexmk
        // runs none after a run with errors: makeindex would index the
        // `.idx` the stopped run cut short, and the compile after it would
        // read that index (#2815). The cycle is settled.
        let doc = self.doc.as_mut().unwrap();
        if fatal && !doc.tools.running && conn.queued.load(Ordering::SeqCst) == 0 {
            if cause.is_none() {
                doc.tools.rounds = 0;
            }
            if drop_a_bad_tool_file(doc, &self.cfg.tools, &conn, &req, id, cause.is_some()) {
                doc.tools.rounds += 1;
                return self.compile(conn, follow_up(req), Instant::now(), Some("tools"));
            }
            settle(doc, &conn, id, false);
            return;
        }
        self.after_compile(conn, req, id, cause);
    }

    /// Store S₀'s key signatures beside S₀ for a reopen (`super::settled`)
    /// once a check, the host idle, finds every one settled: true when
    /// that is done or there is nothing to store, false to check again at
    /// the next idle moment (the output directory changed within the racy
    /// window; at most `sigs_tries` times).
    fn save_sigs(&mut self) -> bool {
        let path = self.doc.as_ref().and_then(|d| self.s0_path(&d.job));
        let Some(doc) = self.doc.as_mut() else {
            return true;
        };
        if !doc.sigs_when_idle || doc.session.is_paused() {
            return true;
        }
        let Some(p0) = path else {
            doc.sigs_when_idle = false;
            return true;
        };
        match doc.session.refresh_s0_key() {
            Ok(None) if doc.sigs_tries > 1 => {
                doc.sigs_tries -= 1;
                false
            }
            Ok(Some(key)) => {
                doc.sigs_when_idle = false;
                if let Err(e) = super::settled::write(&super::settled::path_for(&p0), &key) {
                    eprintln!("flashtex-host: saving S0's signatures: {e}");
                }
                true
            }
            Ok(None) | Err(_) => {
                doc.sigs_when_idle = false;
                true
            }
        }
    }

    /// The idle save: S₀ a restart in the preamble took, now that the
    /// keystrokes have stopped, then S₁ at the last viewport (lane
    /// COLD-OPEN). It took 3-9 s on *Infinite Descent* on a busy Mac, and a
    /// key typed after a pause waited for all of it: it ends within a few
    /// milliseconds of `waiting` (a request came), with `false`, to go on
    /// from what it wrote at the next idle moment.
    fn save_idle(&mut self, waiting: &dyn Fn() -> bool) -> bool {
        let due = |f: fn(&Doc) -> bool, d: &Option<Doc>| {
            d.as_ref().is_some_and(|d| f(d) && !d.session.is_paused())
        };
        let (s0, s1) = (
            due(|d| d.s0_when_idle, &self.doc),
            due(|d| d.s1_when_idle, &self.doc),
        );
        if !s0 && !s1 {
            return true;
        }
        self.saves += 1;
        let (t, nth, (cut, slow)) = (Instant::now(), self.saves, save_test());
        // (the looks, the last one's time, and the longest time between two)
        let looks = Cell::new((0usize, t, std::time::Duration::ZERO));
        let waiting = || {
            let (n, last, longest) = looks.get();
            if n % 100 == 0 {
                std::thread::sleep(slow);
            }
            looks.set((n + 1, Instant::now(), longest.max(last.elapsed())));
            waiting() || cut.is_some_and(|(s, l)| s == nth && n + 1 >= l)
        };
        let done = (!s0 || self.save_s0(&waiting)) && (!s1 || self.save_s1(&waiting));
        let kept = self.doc.as_ref().filter(|_| done).and_then(|d| {
            let (key, files) = d.session.rewritten()?;
            Some(super::outs::keep(&self.s0_path(&d.job)?, key, &files))
        });
        if let Some(Err(e)) = kept {
            eprintln!("flashtex-host: keeping the files a run rewrites: {e}");
        }
        let (n, last, longest) = looks.get();
        server::say(&format!(
            "flashtex-host: {}",
            obj([
                ("idle_save", js(if done { "done" } else { "gave way" })),
                (
                    "ms",
                    Json::Num((t.elapsed().as_secs_f64() * 1e4).round() / 10.0)
                ),
                ("looks", Json::Int(n as i64)),
                (
                    "longest_ms",
                    Json::Num((longest.max(last.elapsed()).as_secs_f64() * 1e4).round() / 10.0)
                ),
            ])
        ));
        done
    }

    /// The app has quit (`super::leave`): the files a stopped compile had
    /// begun to rewrite are put back, or the idle save due for an edited
    /// document is made, within `leave::SAVE`.
    fn leave(&mut self, said: &mpsc::Sender<&'static str>) -> &'static str {
        let Some(doc) = self.doc.as_mut() else {
            return "no document";
        };
        if doc.session.is_paused() {
            return match doc.session.give_back() {
                Ok(true) => "a stopped run's files put back",
                Ok(false) => "a stopped run left as it was",
                Err(_) => "a stopped run's files not put back",
            };
        }
        if !doc.edited {
            return "not edited";
        }
        if !(doc.s0_when_idle || doc.s1_when_idle || doc.sigs_when_idle) {
            return "saved before";
        }
        let _ = said.send(super::leave::SAVING);
        let end = Instant::now() + super::leave::SAVE;
        let late = || Instant::now() >= end;
        self.save_idle(&late);
        super::s0write::flush_unless(None, super::leave::SAVE, &late);
        while !self.save_sigs() && !late() {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        "saved for the next open"
    }

    /// Persist the resident document's S₀ (`--s0-cache`), with one line
    /// for a supervisor (and the measurements). `false`: it gave way to a
    /// request, and is still due (`Doc::s0_when_idle`).
    fn save_s0(&mut self, waiting: &dyn Fn() -> bool) -> bool {
        let path = self.doc.as_ref().and_then(|d| self.s0_path(&d.job));
        let Some(doc) = self.doc.as_mut() else {
            return true;
        };
        doc.s0_when_idle = false;
        let Some(p) = path else {
            return true;
        };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // The engine thread only takes S₀ out of the engine; the writer
        // thread writes it (`super::s0write`), so a keystroke that comes now
        // does not wait for the file.
        let t = Instant::now();
        let i0 = crate::os::thread_counts();
        // (tried once per S₀ taken: one refused is not tried at every idle)
        doc.s0_taken_saved = doc.session.s0_taken();
        let image = doc.session.prepare_s0();
        let engine_ms = (t.elapsed().as_secs_f64() * 1e4).round() / 10.0;
        let engine_instr_k = match (i0, crate::os::thread_counts()) {
            (Some(a), Some(b)) => Json::Int(((b.0 - a.0) / 1000) as i64),
            _ => Json::Null,
        };
        let image = match image {
            Ok(i) => i,
            Err(e) => {
                eprintln!("flashtex-host: saving S0: {e}");
                return true;
            }
        };
        let shown = p.display().to_string();
        let done: super::s0write::Done = Box::new(move |r, write_s| match r {
            Ok((bytes, _)) => server::say(&format!(
                "flashtex-host: {}",
                obj([
                    ("saved_s0", js(shown)),
                    ("bytes", Json::Int(bytes as i64)),
                    (
                        "ms",
                        Json::Num((t.elapsed().as_secs_f64() * 1e4).round() / 10.0)
                    ),
                    ("engine_ms", Json::Num(engine_ms)),
                    ("engine_instr_k", engine_instr_k),
                    ("write_ms", Json::Num((write_s * 1e4).round() / 10.0)),
                ])
            )),
            Err(e) => eprintln!("flashtex-host: saving S0: {e}"),
        });
        if self.profile.lean {
            // (Low Memory: no second copy alive; written here, as before)
            let t = Instant::now();
            let r = image.write(&p.to_string_lossy(), waiting);
            if r.is_err() && waiting() {
                doc.s0_when_idle = true;
                return false;
            }
            done(r, t.elapsed().as_secs_f64());
        } else {
            super::s0write::submit(&p.to_string_lossy(), image, done);
        }
        true
    }

    /// Persist S₁ at the resident document's last viewport (`--s0-cache`,
    /// lane COLD-OPEN; `incr::Session::prepare_s1`), after its S₀: on the
    /// writer thread, as S₀ is.
    ///
    /// `false`: it gave way to a request, and is still due
    /// (`Doc::s1_when_idle`). The files are then what a host killed at that
    /// moment leaves, each whole or absent (`s0write`): a ladder of fewer
    /// rungs, the S₁ of the save before, and the kept pages of this save or
    /// of the one before. A reopen checks
    /// each against the disk and S₀'s file, and the kept pages against the
    /// ladder it loaded, as it does after such a kill.
    fn save_s1(&mut self, waiting: &dyn Fn() -> bool) -> bool {
        let path = self.doc.as_ref().and_then(|d| self.s0_path(&d.job));
        let lean = self.profile.lean;
        let Some(doc) = self.doc.as_mut() else {
            return true;
        };
        let Some(p0) = path else {
            doc.s1_when_idle = false;
            return true;
        };
        // (none: the view is at the first page, near which no S₁ is stored)
        let v = doc.viewport.unwrap_or(0);
        let p1 = p0.with_extension("s1");
        // (S₁ is taken over the stored S₀: the one this process writes, first)
        // (the writer needs seconds on a busy Mac; nothing is changed yet)
        let limit = std::time::Duration::from_secs(30);
        super::s0write::flush_unless(Some(&p0.to_string_lossy()), limit, waiting);
        if waiting() {
            return false;
        }
        // Lane REOPEN: the ladder, rungs every `n` pages and at the last
        // page checkpoint that can be one, each stored over the one before
        // (`s1::RUNG_MAGIC`), written before S₁ (whose message says both
        // are). The old run's go first: a ladder is one run's.
        // (a rung of the last save whose checkpoint is still in the run's
        // history holds as it was written: the run's state, pages and
        // journal up to it are those it was taken from. Those up to the
        // first that is not stay; the rest go, and are written again over
        // the last that stays. The reopen checks every rung anyway.)
        let total = doc.session.pages.len();
        let spacing = super::s1::ladder_spacing(total);
        if spacing.is_some() || !doc.ladder.is_empty() {
            // (the last save's rungs on disk before they are kept or removed)
            super::s0write::flush_unless(None, limit, waiting);
            if waiting() {
                return false;
            }
        }
        // Lane REOPEN-2: what this save keeps of the last (the S₀ file it
        // was stored over is this one, the font map file it names is
        // there, and no run since reached its checkpoint).
        let s0_data = super::s1::s0_data_hash_unless(&p0.to_string_lossy(), waiting).ok();
        if waiting() {
            return false;
        }
        doc.s1_when_idle = false;
        let map_there =
            |h: [u64; 2]| h == [0, 0] || super::s1::map_stored(&super::s1::map_path(&p1, h), h);
        let mut maps_used: Vec<[u64; 2]> = vec![];
        // (a font map table this save names, stored unless it is there)
        let store_map = |m: super::s1::MapTable, used: &mut Vec<[u64; 2]>| {
            if !used.contains(&m.hash) {
                used.push(m.hash);
                if !map_there(m.hash) {
                    let at = super::s1::map_path(&p1, m.hash);
                    let key = at.to_string_lossy().into_owned();
                    let done: super::s0write::Done = Box::new(|r, _| {
                        if let Err(e) = r {
                            eprintln!("flashtex-host: saving the font map: {e}");
                        }
                    });
                    let work: super::s0write::Work =
                        Box::new(move |_| super::s1::write_map(&at, &m).map(|()| (0, 0)));
                    // (before the files that name it, which the writer
                    // writes after it)
                    if lean {
                        done(work(waiting), 0.0);
                    } else {
                        super::s0write::submit_work(&key, work, done);
                    }
                }
            }
        };
        let mut kept = std::mem::take(&mut doc.ladder);
        let touched = doc.session.take_touched_from();
        // (nor does a rung, or S₁, stored before an edit in a file it had
        // read: `incr::Session::read_since_s0`)
        let files = doc.session.take_touched_files();
        if let Some(l) = &doc.s1_last {
            let id = doc.session.page_checkpoint(l.page);
            if id.is_none_or(|id| doc.session.read_since_s0(id, &files)) {
                doc.s1_last = None;
            }
        }
        let same_s0 = s0_data.is_some() && doc.s1_last_s0 == s0_data;
        // (a rung's state is the run's page checkpoint at its page now,
        // whatever its id: a reopen's fills take those afresh, `incr::
        // Session::s1_fill_one`)
        let mut stay = 0;
        for (k, id, _, m, _, _) in kept.iter_mut() {
            let now = doc.session.page_checkpoint(*k);
            let holds = spacing.is_some()
                && same_s0
                && *k <= total
                && *k <= touched
                && now.is_some_and(|id| !doc.session.read_since_s0(id, &files))
                && map_there(*m)
                && super::s1::rung_path(&p1, *k).is_file();
            if !holds {
                if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
                    eprintln!(
                        "flashtex-host: rung at page {k} not kept: same S0 {same_s0}, touched {touched}, checkpoint {:?}, map {}",
                        now.is_some(),
                        map_there(*m)
                    );
                }
                break;
            }
            *id = now.unwrap();
            stay += 1;
        }
        kept.truncate(stay);
        // (lane mem-1: the rungs are kept without their headers, 8-12 MB
        // each on a 1,152-page book; the one this save writes over comes
        // back from the files, `s1::ladder_head`. If it does not, a file
        // changed under the host: the ladder is written whole again.)
        // (Lane INCR-AUDIT-3: and only the header this process stored or
        // loaded: the rung written over it stores the chunks that differ
        // from this run's state there, so a file another host saved, or one
        // a failed write left, would put that one's chunks under ours. The
        // header in memory, which the rung over it was a delta of, made a
        // reopen refuse such a chain before; its hash does now.)
        // What a save that gives way leaves for the next: the rungs so far
        // hold (`touched` is this one's), S₁'s own mark only if no run
        // reached it.
        let give_way = |doc: &mut Doc, mut kept: Vec<Rung>| {
            for r in &mut kept {
                r.2 = Vec::new();
            }
            doc.ladder = kept;
            doc.s1_last_s0 = s0_data;
            doc.s1_last = doc.s1_last.take().filter(|l| l.page <= touched);
            doc.s1_when_idle = true;
            false
        };
        let t_head = Instant::now();
        match kept.last().filter(|r| r.2.is_empty()).map(|r| {
            super::s1::ladder_head(&p1, r.0, waiting).and_then(|h| {
                if crate::persist::hash128(&h) == r.5 {
                    Ok(h)
                } else {
                    Err(format!(
                        "the rung at page {} on disk is not the one this process holds",
                        r.0
                    ))
                }
            })
        }) {
            Some(Ok(h)) => {
                if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
                    eprintln!(
                        "flashtex-host: the header of the rung at page {} read in {:.1} ms",
                        kept.last().unwrap().0,
                        t_head.elapsed().as_secs_f64() * 1e3
                    );
                }
                kept.last_mut().unwrap().2 = h;
            }
            Some(Err(e)) if e == super::s1::GAVE_WAY => return give_way(doc, kept),
            Some(Err(e)) => {
                if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
                    eprintln!("flashtex-host: the ladder is not kept: {e}");
                }
                kept.clear();
            }
            None => {}
        }
        for r in &kept {
            maps_used.push(r.3);
        }
        super::s1::remove_ladder_after(&p1, kept.last().map_or(0, |r| r.0), waiting);
        if waiting() {
            return give_way(doc, kept);
        }
        if let Some(n) = spacing {
            // Lane REOPEN-2: the pages as the host has them, for a reopen to
            // send at once those before the last rung it loads. Before the
            // rungs, which take seconds on a book (lane reopen-fix): a host
            // ended while it wrote them left the pages of the save before,
            // and the reopen typeset every page again.
            if !save_pages(&self.live, &doc.session, &p1, s0_data, lean, waiting) || waiting() {
                return give_way(doc, kept);
            }
            let from = kept.last().map_or(0, |r| r.0);
            let mut targets: Vec<usize> = (1..)
                .map(|i| i * n)
                .take_while(|&t| t < total)
                .filter(|&t| t > from)
                .collect();
            // (lane REOPEN-2: and one at S₁'s page, a page or two before
            // the viewport: a reopen that sends the kept pages runs no fills,
            // and an edit where the user was restarts there, not up to a
            // spacing before)
            // (and one before the file read there was opened, for a key in it
            // restarts before that: LaTeX asks a file's length first; and one
            // just after the view, where the preparation of the place ends,
            // `incr::Session::attend`)
            if let Ok((k, _)) = doc.session.s1_target(v) {
                let near = [doc.session.page_before_file(k), Some(k), Some(v + 3)];
                for k in near.into_iter().flatten() {
                    if k > from && k < total && !targets.contains(&k) {
                        targets.push(k);
                    }
                }
                targets.sort_unstable();
            }
            if total > from {
                targets.push(total);
            }
            let mut base: Option<Rung> = kept.pop();
            let (mut written, mut bytes) = (0usize, 0usize);
            for t in targets {
                if waiting() {
                    kept.extend(base);
                    return give_way(doc, kept);
                }
                // (the last one tried nearer the end, back from it by 2, 4,
                // 8, ... pages: an external command late in the document
                // refuses the checkpoints after it, and the reopen runs on
                // from the last rung)
                let mut tries = vec![t];
                if t == total {
                    let floor = base.as_ref().map_or(0, |b| b.0);
                    let mut d = 2;
                    while t > floor + d {
                        tries.push(t - d);
                        d *= 2;
                    }
                }
                let mut why = None;
                for p in tries {
                    let over = base
                        .as_ref()
                        .map(|(k, id, h, _, mine, _)| (*id, *k, h.as_slice(), *mine));
                    match doc
                        .session
                        .prepare_rung(p, &p0.to_string_lossy(), over, waiting)
                    {
                        Ok((k, id, image, (head, hh), map)) => {
                            let map_hash = map.hash;
                            store_map(map, &mut maps_used);
                            let at = super::s1::rung_path(&p1, k);
                            written += 1;
                            bytes += image.bytes();
                            let done: super::s0write::Done = Box::new(move |r, write_s| match r {
                                Err(e) => eprintln!("flashtex-host: saving a rung: {e}"),
                                Ok(b) if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() => {
                                    eprintln!(
                                        "flashtex-host: rung at page {k}: {b:?} in {:.1} ms",
                                        write_s * 1e3
                                    )
                                }
                                Ok(_) => {}
                            });
                            if lean {
                                // (Low Memory: written here, as S₁ is, so
                                // that no rung's copy waits in the writer's
                                // queue: about 12 of 9-26 MB each on a
                                // 1,140-page book)
                                let t = Instant::now();
                                let r = image.write(&at.to_string_lossy(), waiting);
                                if r.is_err() && waiting() {
                                    kept.extend(base);
                                    return give_way(doc, kept);
                                }
                                done(r, t.elapsed().as_secs_f64());
                            } else {
                                super::s0write::submit(&at.to_string_lossy(), image, done);
                            }
                            if let Some(mut b) = base.take() {
                                // (no rung is written over it now: its
                                // header goes at once, not after the save)
                                b.2 = Vec::new();
                                kept.push(b);
                            }
                            base = Some((k, id, head, map_hash, true, hh));
                            why = None;
                            break;
                        }
                        Err(e) if e == super::s1::GAVE_WAY => {
                            kept.extend(base);
                            return give_way(doc, kept);
                        }
                        Err(e) => {
                            why.get_or_insert(e);
                        }
                    }
                }
                if let Some(e) = why {
                    eprintln!("flashtex-host: no rung at page {t}: {e}");
                }
            }
            if let Some(b) = base {
                kept.push(b);
            }
            server::say(&format!(
                "flashtex-host: {{\"saved_ladder\":{},\"kept\":{stay},\"written\":{written},\"bytes\":{bytes}}}",
                kept.len()
            ));
            if waiting() {
                return give_way(doc, kept);
            }
            for r in &mut kept {
                r.2 = Vec::new();
            }
            doc.ladder = kept;
            if doc.ladder.is_empty() {
                // (after the write asked for above, or instead of it)
                let (at, key) = (p1.clone(), super::pages::manifest_path(&p1));
                super::s0write::submit_work(
                    &key.to_string_lossy(),
                    Box::new(move |_| {
                        super::pages::remove(&at);
                        Ok((0, 0))
                    }),
                    Box::new(|_, _| {}),
                );
            }
        } else {
            super::pages::remove(&p1);
        }
        doc.s1_last_s0 = s0_data;
        // Lane REOPEN-2: the S₁ stored last is kept when it is still the
        // one: the same page checkpoint, which no run since reached (an
        // edit after it, the usual case: S₁ is a few pages before the
        // viewport), over the same S₀ file, its font map file there.
        let target = doc.session.s1_target(v);
        let last = doc.s1_last.take();
        if let (Some(l), Ok((k, _))) = (last, &target) {
            if l.page == *k
                && l.page <= touched
                && l.total == total
                && Some(l.s0_data) == s0_data
                && map_there(l.map)
                && p1.is_file()
            {
                doc.s1_last = last;
                maps_used.push(l.map);
                *doc.s1_saved.lock().unwrap() = Some(Ok(l.page));
                super::s1::remove_maps_except(&p1, &maps_used);
                let said = format!(
                    "flashtex-host: {}",
                    obj([
                        ("saved_s1", js(p1.display().to_string())),
                        ("page", Json::Int(l.page as i64)),
                        ("bytes", Json::Int(0)),
                        ("kept", Json::Bool(true)),
                    ])
                );
                // (said once the rungs this save wrote are, as S₁'s own
                // write says it)
                if lean {
                    server::say(&said);
                } else {
                    super::s0write::then(Box::new(move |_, _| server::say(&said)));
                }
                return true;
            }
        }
        let t = Instant::now();
        let r = match target {
            Ok(_) => doc.session.prepare_s1(v, &p0.to_string_lossy(), waiting),
            Err(e) => Err(e),
        };
        if r.as_ref().is_err_and(|e| e == super::s1::GAVE_WAY) {
            // (the rungs and the kept pages are saved: only S₁ is left)
            doc.s1_when_idle = true;
            return false;
        }
        let engine_ms = (t.elapsed().as_secs_f64() * 1e4).round() / 10.0;
        let saved = doc.s1_saved.clone();
        *saved.lock().unwrap() = Some(r.as_ref().map(|x| x.0).map_err(|e| e.clone()));
        let (page, _, image, map) = match r {
            Ok(x) => x,
            Err(e) => {
                // (a stored S₁ for another state is refused when opened;
                // its font map file stays with it)
                if let Some(h) = super::s1::file_map_hash(&p1) {
                    maps_used.push(h);
                }
                super::s1::remove_maps_except(&p1, &maps_used);
                eprintln!("flashtex-host: no S1: {e}");
                server::say(&format!(
                    "flashtex-host: {}",
                    obj([("no_s1", js(e.as_str())), ("viewport", Json::Int(v as i64))])
                ));
                return true;
            }
        };
        let map_hash = map.hash;
        store_map(map, &mut maps_used);
        // (and the one the S₁ there names, until the write below replaces
        // it: a crash before then leaves that S₁ whole)
        if let Some(h) = super::s1::file_map_hash(&p1) {
            maps_used.push(h);
        }
        super::s1::remove_maps_except(&p1, &maps_used);
        doc.s1_last = s0_data.map(|s0_data| S1Last {
            page,
            total,
            s0_data,
            map: map_hash,
        });
        let shown = p1.display().to_string();
        let done: super::s0write::Done = Box::new(move |r, write_s| match r {
            Ok((bytes, _)) => server::say(&format!(
                "flashtex-host: {}",
                obj([
                    ("saved_s1", js(shown)),
                    ("page", Json::Int(page as i64)),
                    ("bytes", Json::Int(bytes as i64)),
                    ("engine_ms", Json::Num(engine_ms)),
                    ("write_ms", Json::Num((write_s * 1e4).round() / 10.0)),
                ])
            )),
            Err(e) => {
                eprintln!("flashtex-host: saving S1: {e}");
                *saved.lock().unwrap() = Some(Err(format!("writing it: {e}")));
            }
        });
        if self.profile.lean {
            let t = Instant::now();
            let r = image.write(&p1.to_string_lossy(), waiting);
            if r.is_err() && waiting() {
                doc.s1_last = None;
                doc.s1_when_idle = true;
                return false;
            }
            done(r, t.elapsed().as_secs_f64());
        } else {
            super::s0write::submit(&p1.to_string_lossy(), image, done);
        }
        true
    }

    /// After a compile's `DONE`: let the tools look at what it left
    /// (latexmk's rules, `super::external`), on a worker thread.
    fn after_compile(&mut self, conn: Arc<Conn>, req: Json, id: i64, cause: Option<&str>) {
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        if cause.is_none() {
            // the client's compile: a new cycle
            doc.tools.rounds = 0;
        }
        if std::mem::take(&mut doc.tools.without) {
            settle(doc, &conn, id, false);
            return;
        }
        if doc.tools.running {
            doc.tools.pending = Some((conn, req, id));
            return;
        }
        if conn.queued.load(Ordering::SeqCst) > 0 {
            return; // the newer compile asks when it is done
        }
        self.start_tools(conn, req, id);
    }

    fn start_tools(&mut self, conn: Arc<Conn>, req: Json, id: i64) {
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        let policy = req
            .str_field("external_tools")
            .and_then(Policy::parse)
            .unwrap_or(self.cfg.tools.default);
        let snap = external::snapshot(
            &doc.job.root,
            &doc.job.out_dir,
            &doc.job.jobname,
            doc.session.journal(),
        );
        if snap.is_empty() {
            if doc.tools.deferred.is_some() {
                // (no rule after all: the passes that waited run now; a
                // round, so that this cannot repeat without end)
                doc.tools.rounds += 1;
                return self.compile(conn, follow_up(req), Instant::now(), Some("tools"));
            }
            let mut m = doc.tools.memory.lock().unwrap_or_else(|e| e.into_inner());
            m.forget_skips();
            drop(m);
            settle(doc, &conn, id, false);
            return;
        }
        let job = external::Job {
            snap,
            policy,
            cfg: self.cfg.tools.clone(),
            memory: doc.tools.memory.clone(),
            conn: conn.clone(),
            id,
        };
        doc.tools.running = true;
        let (tx, gen) = (self.tx.clone(), doc.gen);
        let owed = doc
            .tools
            .deferred
            .is_some()
            .then(|| (conn.clone(), req.clone()));
        let spawned = std::thread::Builder::new()
            .name("tools".into())
            .spawn(move || {
                crate::sched::set(crate::sched::Work::Fill);
                // A panic in a tool (an in-process port's bug) must not
                // leave `doc.tools.running` set: the engine thread is told
                // the tools are done either way.
                let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run()))
                    .unwrap_or_else(|_| {
                        eprintln!("flashtex-host: the external tools' run panicked");
                        external::Report { outcomes: vec![] }
                    });
                let _ = tx.send(Req::ToolsDone {
                    gen,
                    conn,
                    req,
                    id,
                    report,
                });
            });
        if let Err(e) = spawned {
            eprintln!("flashtex-host: cannot start the tools' thread: {e}");
            doc.tools.running = false;
            // the passes that waited for the tools run without them (a
            // round: at `MAX_ROUNDS` the follow-up does not defer again)
            if let Some((c, r)) = owed {
                doc.tools.rounds += 1;
                self.compile(c, follow_up(r), Instant::now(), Some("tools"));
            }
        }
    }

    /// A compile that ended before it ran (superseded, cancelled, a bad
    /// request) leaves the session as it was, so a deferral it was to take
    /// up (`DocTools::deferred`) is still owed: when nothing newer waits,
    /// start the tools that deferral waited for (their follow-up compile
    /// runs the passes).
    fn resume_deferred(&mut self, conn: &Conn) {
        if conn.queued.load(Ordering::SeqCst) > 0 {
            return;
        }
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        if doc.tools.running {
            return; // its `tools_done` sees the deferral
        }
        let Some((c, r, i)) = doc.tools.deferred.clone() else {
            return;
        };
        if c.is_cancelled(i) || !self.peers.contains_key(&c.id) {
            // the client cancelled that compile (its follow-ups would be
            // cancelled too, round after round), or is gone
            doc.tools.deferred = None;
            return;
        }
        self.start_tools(c, r, i);
    }

    /// The worker is done: compile again if it changed an input (and the
    /// client has not sent a newer compile, which will read it), else look
    /// at a compile that ended meanwhile, else say the tools are settled.
    fn tools_done(
        &mut self,
        gen: u64,
        conn: Arc<Conn>,
        req: Json,
        id: i64,
        report: external::Report,
    ) {
        let alive = self.peers.contains_key(&conn.id);
        let Some(doc) = self.doc.as_mut() else {
            return;
        };
        if doc.gen != gen {
            return;
        }
        doc.tools.running = false;
        if !report.outcomes.is_empty() {
            doc.tools.active = true;
        }
        // (a compile whose passes waited for these tools owes the passes; a
        // pending compile's own tools come next and settle its deferral)
        let changed = report.outcomes.iter().any(|o| o.changed)
            || (doc.tools.deferred.is_some() && doc.tools.pending.is_none());
        if changed && alive {
            // (for the client's newest compile that ended: the follow-up and
            // its `settled` answer that one. A client waits for its newest
            // compile's `settled`, which nothing else would say.)
            let newest = doc.tools.pending.take();
            let (conn, req, id) = newest
                .filter(|(c, _, i)| self.peers.contains_key(&c.id) && !c.is_cancelled(*i))
                .unwrap_or((conn, req, id));
            if conn.queued.load(Ordering::SeqCst) > 0 {
                // (the newer compile takes up the deferral, or, if it never
                // runs, gives it back: `resume_deferred`)
                return;
            }
            if doc.tools.rounds >= external::MAX_ROUNDS {
                settle(doc, &conn, id, true);
                return;
            }
            doc.tools.rounds += 1;
            self.compile(conn, follow_up(req), Instant::now(), Some("tools"));
            return;
        }
        if let Some((c, r, i)) = doc.tools.pending.take() {
            if self.peers.contains_key(&c.id) {
                self.start_tools(c, r, i);
                return;
            }
        }
        if alive {
            settle(doc, &conn, id, false);
        }
    }
}

/// A follow-up compile's request: the compile's own, without the client's
/// changes (they are on disk).
fn follow_up(req: Json) -> Json {
    match req {
        Json::Obj(kv) => Json::Obj(
            kv.into_iter()
                .filter(|(k, _)| k != "buffers" && k != "edits")
                .collect(),
        ),
        other => other,
    }
}

/// [`external::Snapshot::drop_a_bad_file`] for the compile that just ended,
/// the tools' follow-up (`made_now`) or the client's own: whether to compile
/// the document again.
fn drop_a_bad_tool_file(
    doc: &mut Doc,
    cfg: &external::Config,
    conn: &Conn,
    req: &Json,
    id: i64,
    made_now: bool,
) -> bool {
    let policy = req
        .str_field("external_tools")
        .and_then(Policy::parse)
        .unwrap_or(cfg.default);
    if policy != Policy::Auto || std::mem::take(&mut doc.tools.without) {
        return false;
    }
    let (diags, _) = super::diag::build(
        &doc.job.root,
        id,
        &doc.session.notes(),
        &doc.session.terminal(),
    );
    let snap = external::snapshot(
        &doc.job.root,
        &doc.job.out_dir,
        &doc.job.jobname,
        doc.session.journal(),
    );
    let dropped = snap.drop_a_bad_file(diags, made_now, conn, id);
    doc.tools.without = dropped && made_now;
    dropped
}

/// The client's compile and its follow-ups are over, as far as external
/// tools go: say so (`TOOL` `settled`, once per cycle, to 3.2 clients):
/// whether tools ran, how many follow-up compiles there were, and how many
/// programs are still skipped.
fn settle(doc: &mut Doc, conn: &Conn, id: i64, limit: bool) {
    let ran = std::mem::take(&mut doc.tools.active);
    if conn.minor < 2 {
        return;
    }
    let mut kv = vec![
        ("id".to_string(), Json::Int(id)),
        ("event".to_string(), js("settled")),
        ("ran".to_string(), Json::Bool(ran)),
        ("rounds".to_string(), Json::Int(doc.tools.rounds as i64)),
    ];
    let m = doc.tools.memory.lock().unwrap_or_else(|e| e.into_inner());
    kv.push(("skipped".to_string(), Json::Int(m.skipped() as i64)));
    drop(m);
    if limit {
        kv.push(("limit".to_string(), Json::Bool(true)));
    }
    server::send_json(&conn.out, kind::TOOL, &Json::Obj(kv));
}

/// Whether the run ended in pdfTeX's own fatal error, which removes the
/// PDF (`pdftex_fail`, utils.c): its terminal has the line " ==> Fatal
/// error occurred, no output PDF file produced!" by itself.
///
/// TeX's fatal errors (an emergency stop, "File ended while scanning use
/// of \textbf", `history = fatal_error_stop`) end with the same words as
/// an error message, "!  ==> Fatal error occurred, ...": not this line.
/// Those runs report the pages TeX shipped before the stop, and the
/// client keeps the later ones stale (#2233 matched both, so a fatal TeX
/// error reported every page as current).
fn no_output_pdf(term: &[u8]) -> bool {
    const LINE: &[u8] = b" ==> Fatal error occurred, no output PDF file produced!";
    term.split(|&b| b == b'\n')
        .any(|l| l.strip_suffix(b"\r").unwrap_or(l) == LINE)
}

/// Once the engine has been idle for keep-warm + the profile's
/// `trim_after_ms` (Balanced: 2 s, so the trim runs 4 s after the last
/// compile, and a request that arrives meanwhile starts the wait again;
/// High Performance: never): hand the heap's free pages
/// back to the system. glibc keeps what a compile freed (the logs a
/// retention pass merged, a detached branch, the convergence test's
/// buffers) mapped, so the host's resident memory stayed at its peak: on
/// full-1000, 1.5 GB resident for a 0.47 GB heap
/// (docs/evidence/p4-memory-2026-09-30/). With jemalloc as the host's heap
/// (`crate::logalloc`, feature `jemalloc`) the Rust side's free pages go
/// back by a purge of its arenas (`logalloc::give_back`), and glibc's trim
/// is left with the C parts' blocks. On macOS the large blocks' spares are
/// unmapped (`logalloc::give_back`); xzone keeps the small blocks' pages,
/// and `malloc_zone_pressure_relief` returns none of them (0 bytes,
/// MEM-FOOTPRINT and MEM-BASELINE). FLASHTEX_NO_TRIM=1 leaves it out (for
/// A/B).
fn give_back_free_memory() {
    #[cfg(target_os = "linux")]
    if std::env::var_os("FLASHTEX_NO_TRIM").is_none() {
        let t = Instant::now();
        let purged = crate::logalloc::give_back();
        let tp = t.elapsed();
        #[cfg(target_env = "gnu")]
        {
            extern "C" {
                fn malloc_trim(pad: usize) -> i32;
            }
            // SAFETY: no preconditions; it only releases free memory.
            unsafe { malloc_trim(0) };
        }
        if std::env::var_os("FLASHTEX_MEMSTAT").is_some() {
            eprintln!(
                "flashtex-host: give back {:.2} ms (jemalloc purge {}: {:.2} ms)",
                t.elapsed().as_secs_f64() * 1e3,
                purged,
                tp.as_secs_f64() * 1e3
            );
        }
    }
    // macOS's allocator returns most free pages itself, but its magazines
    // keep some per thread: hand those back too (all zones; no goal).
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        if std::env::var_os("FLASHTEX_NO_TRIM").is_none() {
            // (the large blocks' spares unmapped: `logalloc`)
            crate::logalloc::give_back();
            // SAFETY: a null zone means every zone; it only releases free memory.
            unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
        }
    }
}

/// Two keys less than this apart: the user is typing, and the next key is
/// likely between the shortest of the last [`GAPS`] gaps and [`NEXT_KEY`]
/// after the second (`Session::set_next_key`). Keys farther apart find the
/// compile over.
const TYPING_GAP: Duration = Duration::from_millis(200);
const GAPS: usize = 4;
const NEXT_KEY: Duration = Duration::from_millis(250);

/// Whether a `COMPILE` changes the text.
fn has_edits(req: &Json) -> bool {
    ["edits", "buffers"].iter().any(|k| {
        req.get(k)
            .and_then(Json::as_array)
            .is_some_and(|a| !a.is_empty())
    })
}

/// The host writes only through a pinned root directory, which needs Unix:
/// elsewhere a `COMPILE` with buffers or edits is refused.
#[cfg(not(unix))]
fn apply_changes(_: &Path, req: &Json, _: &mut Written) -> Result<(), String> {
    if ["buffers", "edits"].iter().any(|k| {
        req.get(k)
            .and_then(Json::as_array)
            .is_some_and(|a| !a.is_empty())
    }) {
        Err("rooted file operations are unavailable on this platform".into())
    } else {
        Ok(())
    }
}

/// Write the `buffers` (whole files) and `edits` (byte splices) of a
/// `COMPILE` to their files under `root`, as saving them would: the files
/// end up holding exactly these bytes, which the engine then reads like
/// any file. `written` keeps what the host wrote last: while a file's stat
/// signature is still the one the host left, its bytes come from there
/// instead of a read, and an edit rewrites the file from the edit on
/// (truncated or extended to the new length) rather than all of it.
#[cfg(unix)]
fn apply_changes(root: &Path, req: &Json, written: &mut Written) -> Result<(), String> {
    use crate::system::StatSig;
    use server::rooted as sys;
    use std::io::Read;
    let any = |k: &str| {
        req.get(k)
            .and_then(Json::as_array)
            .is_some_and(|a| !a.is_empty())
    };
    if !any("buffers") && !any("edits") {
        return Ok(());
    }
    // (the root itself may be a link, `~/thesis -> Dropbox`: followed once
    // and pinned; every component below it is walked from there, a link
    // only where its target stays below the root: `server::open_confined`)
    let root_fd = sys::open_root(root).map_err(|e| format!("root {}: {e}", root.display()))?;
    let target = |p: &str| -> Result<PathBuf, String> {
        let rel = Path::new(p);
        if !server::inside(rel) {
            return Err(format!("{p}: a path inside root"));
        }
        Ok(root.join(rel))
    };
    let sig = |f: &std::fs::File| -> Option<StatSig> {
        use std::os::unix::fs::MetadataExt;
        let m = f.metadata().ok()?;
        let ctime_ns = m.ctime() as i128 * 1_000_000_000 + m.ctime_nsec() as i128;
        Some(StatSig::of_metadata(
            &m,
            ctime_ns,
            flashtex_runtime::statsig::racy_ns(),
        ))
    };
    // The file `rel`, opened once for its read and its write (one
    // descriptor: the bytes an edit is made from are the file's it is
    // written to, whatever is renamed over the name meanwhile); `create`,
    // for a buffer. Where it may not be read and written (`EACCES`):
    // write-only if it may be written (`0o222`: its bytes then unknown, a
    // buffer writes the whole file, as on main), else read-only (a buffer
    // that changes nothing is still taken, a write fails).
    let open = |rel: &Path, create: bool| -> std::io::Result<std::fs::File> {
        #[cfg(test)]
        BEFORE_WRITE_OPEN.with(|hook| {
            let call = hook.borrow_mut().take();
            if let Some(call) = call {
                call();
            }
        });
        let creat = if create { sys::O_CREAT } else { 0 };
        let f = match server::open_confined(&root_fd, rel, sys::O_RDWR | creat) {
            Err(e) if e.raw_os_error() == Some(libc::EACCES) => {
                server::open_confined(&root_fd, rel, sys::O_WRONLY | creat)
                    .or_else(|_| server::open_confined(&root_fd, rel, sys::O_RDONLY))
                    .map_err(|_| e)?
            }
            r => r?,
        };
        if !f.metadata()?.is_file() {
            return Err(std::io::Error::other("not a regular file"));
        }
        Ok(f)
    };
    // The bytes of `f` (the file at `path`) now, with its signature taken
    // before they were read or compared: the host's copy while the file is
    // as it left it, else read. (The copy may be shared with `Doc::texts`.)
    let current = |f: &mut std::fs::File,
                   path: &Path,
                   written: &mut Written|
     -> std::io::Result<(Arc<Vec<u8>>, Option<StatSig>)> {
        let now = sig(f);
        if let Some((s, d)) = written.remove(path) {
            // The host's own last write, still in place: the same fields.
            // A signature taken within its file's time tick (`racy`: the
            // host's own always is, taken just after its write) does not
            // show a write in that tick to the same length, by another
            // program or between the host's write and its signature
            // (#1559), so then the bytes are compared too; a signature
            // taken after the tick (the one returned, once the typing
            // pauses) is enough from then on. (A file opened write-only
            // cannot be compared: its fields are all there is, as before.)
            if let Some(n) = now.filter(|n| n.same_fields(&s)) {
                if !s.racy || same_content(f, &d).unwrap_or(true) {
                    return Ok((d, Some(n)));
                }
            }
        }
        let mut data = Vec::new();
        f.read_to_end(&mut data)?;
        Ok((Arc::new(data), now))
    };
    // Write `data` to `f` (the file at `path`), whose bytes before `from`
    // are already these and whose length is `old` (when known). The length
    // is set only where the write leaves it wrong: a file that grows grows
    // by the write (lane T7-MARGIN). A file that gets shorter is cut at the
    // 16 KB boundary at or before its new end, and written from there (or
    // from `from`, if that comes first): on the M5 Pro's APFS, cutting a
    // file to a length inside a block blocked for 0.33-0.83 ms
    // (`ftruncate`, every deleted letter's keystroke), and the restore after
    // it was 0.2 ms slower; to a 16 KB boundary it took 0.04 ms (lane
    // T7-HEADROOM, Mac run 2).
    let write_from = |f: std::fs::File,
                      path: &Path,
                      data: Vec<u8>,
                      from: usize,
                      old: Option<usize>,
                      written: &mut Written| {
        // (each step's time, for the latency accounting: `APPLY_STEPS`)
        let mut steps = [0u64; 5];
        let mut t = Instant::now();
        let mut lap = |i: usize, t: &mut Instant| {
            steps[i] += t.elapsed().as_micros() as u64;
            *t = Instant::now();
        };
        lap(0, &mut t);
        let r = (|| {
            let n = data.len() as u64;
            let r = match old {
                Some(o) if o <= data.len() => {
                    crate::os::write_all_at(&f, &data[from..], from as u64)
                }
                Some(_) => {
                    let to = data.len() & !(CUT_ALIGN - 1);
                    f.set_len(to as u64)?;
                    lap(2, &mut t);
                    let at = from.min(to);
                    crate::os::write_all_at(&f, &data[at..], at as u64)
                }
                None => {
                    f.set_len(n)?;
                    lap(2, &mut t);
                    crate::os::write_all_at(&f, &data[from..], from as u64)
                }
            };
            lap(1, &mut t);
            r?;
            let s = sig(&f);
            drop(f);
            lap(3, &mut t);
            Ok::<_, std::io::Error>(s)
        })();
        let s = r.map_err(|e| format!("{}: {e}", path.display()))?;
        let held = s.map(|s| (s, Arc::new(data)));
        lap(4, &mut t);
        APPLY_STEPS.with(|a| {
            let mut v = a.get();
            for (x, y) in v.iter_mut().zip(steps) {
                *x += y;
            }
            a.set(v);
        });
        crate::system::note_known_content(path, held.clone());
        if let Some(h) = held {
            written.insert(path.to_path_buf(), h);
        }
        Ok::<(), String>(())
    };
    for b in req.get("buffers").and_then(Json::as_array).unwrap_or(&[]) {
        let p = b.str_field("path").ok_or("a buffer needs path")?;
        let text = b.str_field("text").ok_or("a buffer needs text")?;
        let path = target(p)?;
        let mut f = open(Path::new(p), true).map_err(|e| format!("{}: {e}", path.display()))?;
        match current(&mut f, &path, written) {
            Ok((d, Some(s))) if d.as_slice() == text.as_bytes() => {
                written.insert(path, (s, d));
            }
            Ok((d, None)) if d.as_slice() == text.as_bytes() => {}
            _ => write_from(f, &path, text.as_bytes().to_vec(), 0, None, written)?,
        }
    }
    for e in req.get("edits").and_then(Json::as_array).unwrap_or(&[]) {
        let p = e.str_field("path").ok_or("an edit needs path")?;
        let path = target(p)?;
        let mut f = open(Path::new(p), false).map_err(|x| format!("{p}: {x}"))?;
        let (d, now) = current(&mut f, &path, written).map_err(|x| format!("{p}: {x}"))?;
        let at = e.int_field("offset").ok_or("an edit needs offset")?;
        let del = e.int_field("delete").unwrap_or(0);
        let ins = e.str_field("insert").unwrap_or("");
        if at < 0 || del < 0 || (at + del) as usize > d.len() {
            return Err(format!("{p}: edit outside the file"));
        }
        let (at, del) = (at as usize, del as usize);
        let old = d.len();
        if d[at..at + del] == *ins.as_bytes() {
            // nothing changes (the file is left alone, as before)
            if let Some(s) = now {
                written.insert(path, (s, d));
            }
            continue;
        }
        // In place when the copy is the host's alone; else (`Doc::texts`
        // holds it too) the new text in one copy rather than a copy and a
        // splice.
        // (the edit, for `move_spans`: one edit of the text `Doc::texts`
        // holds, whose lines it then counts only near the edit; a second
        // edit of the file in this compile, or a whole write, and it counts
        // them all)
        let edited = EDITED.with(|e| {
            let mut e = e.borrow_mut();
            let twice = e.iter().any(|x| x.path == path);
            e.retain(|x| x.path != path);
            !twice
        });
        let (d, pre) = match Arc::try_unwrap(d) {
            Ok(mut d) => {
                d.splice(at..at + del, ins.bytes());
                (d, None)
            }
            Err(d) => {
                let mut n = Vec::with_capacity(d.len() - del + ins.len());
                n.extend_from_slice(&d[..at]);
                n.extend_from_slice(ins.as_bytes());
                n.extend_from_slice(&d[at + del..]);
                (n, Some(d))
            }
        };
        write_from(f, &path, d, at, Some(old), written)?;
        if let (true, Some(p)) = (edited, &pre) {
            crate::system::note_known_edit(&path, p.clone(), at, del, ins.len());
        }
        EDITED.with(|e| {
            e.borrow_mut().push(Edited {
                path: path.clone(),
                pre: if edited { pre } else { None },
                at,
                del,
                ins: ins.as_bytes().to_vec(),
            })
        });
    }
    Ok(())
}

/// Whether the file `f` holds exactly `d` (`apply_changes`' check of its
/// copy under a racy signature, #1559): read in pieces from its start
/// (`pread`: the descriptor's position stays where it is) and compared,
/// with nothing kept. `None` where it cannot be read (opened write-only).
#[cfg(unix)]
fn same_content(f: &std::fs::File, d: &[u8]) -> Option<bool> {
    use std::os::unix::fs::FileExt;
    let mut buf = vec![0u8; 64 << 10];
    let mut at = 0;
    loop {
        let n = match f.read_at(&mut buf, at as u64) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        if n == 0 {
            return Some(at == d.len());
        }
        if d.get(at..at + n) != Some(&buf[..n]) {
            return Some(false);
        }
        at += n;
    }
}

#[cfg(all(test, unix))]
thread_local! {
    static BEFORE_WRITE_OPEN: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
}

/// Where `apply_changes` cuts a file that gets shorter: a multiple of
/// this (arm64 macOS's page; APFS's blocks are 4 KB).
const CUT_ALIGN: usize = 16 << 10;

/// An edit `apply_changes` made in this compile: bytes `at..at + del` of
/// `pre` (the text before it, `Doc::texts`' copy) replaced by `ins`. `pre`
/// is `None` where `move_spans` cannot use it (the file's second edit in
/// the compile, or a copy only the host held).
struct Edited {
    path: PathBuf,
    pre: Option<Arc<Vec<u8>>>,
    at: usize,
    del: usize,
    ins: Vec<u8>,
}

thread_local! {
    /// `apply_changes`' edits in this compile, by file (at most one each).
    static EDITED: RefCell<Vec<Edited>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// `apply_changes`' file writes, in µs: nothing (the file is opened
    /// before), write, set the length, the signature and the close, and the
    /// host's own copy (lane T7-FULL10, measurement only: on
    /// the M5 Pro's APFS the `ftruncate` of a letter deleted took 0.36-0.78
    /// ms, every other step 0.01-0.07).
    static APPLY_STEPS: std::cell::Cell<[u64; 5]> = const { std::cell::Cell::new([0; 5]) };
}

/// The user's files the display list names, as they are now, compared
/// with what the last compile read: spans after a change move with their
/// lines ([`displaylist::move_lines`]). A file whose stat signature is the
/// one it had then is unchanged; one the host wrote last (`written`, the
/// same file with the same fields, as `apply_changes` takes it) is the
/// host's copy, not read again (lane P4-PAGE-COST).
fn move_spans(doc: &mut Doc, written: &Written) {
    let edited = EDITED.with(|e| std::mem::take(&mut *e.borrow_mut()));
    // (a `stat` for each of a book's chapters only where the watches do not
    // vouch for it: `fswatch`)
    let _check = crate::fswatch::check();
    for (path, (old, sig, ends)) in doc.texts.iter_mut() {
        // (the engine moved the spans past this copy during the last
        // compile, to a text it read: `displaylist::catch_up`)
        if let Some(t) = displaylist::span_text(path).filter(|t| !Arc::ptr_eq(t, old)) {
            *old = t;
            *sig = None;
            *ends = None;
        }
        let now = crate::fswatch::sig(path);
        if sig.is_some() && now == *sig {
            continue;
        }
        // (by name and signature: the host names the file under the root
        // it was given, the display list under the working directory)
        let name = Path::new(path).file_name();
        let ours = now.as_ref().and_then(|n| {
            written
                .iter()
                .find(|(p, (s, _))| p.file_name() == name && n.same_fields(s))
                .map(|(p, (_, d))| (p, d.clone()))
        });
        // The edit that made the host's copy out of this text, if it was
        // the file's one edit.
        let edit = ours.as_ref().and_then(|(p, d)| {
            edited.iter().find(|e| {
                e.path == **p
                    && e.pre.as_ref().is_some_and(|x| Arc::ptr_eq(x, old))
                    && d.len() + e.del == old.len() + e.ins.len()
            })
        });
        let (new, new_sig) = match ours {
            Some((_, d)) => (d, now),
            None => match read_signed(path) {
                Some((d, s)) => (Arc::new(d), s),
                None => continue,
            },
        };
        *sig = new_sig;
        if !Arc::ptr_eq(&new, old) && new.as_slice() != old.as_slice() {
            let change = edit.map(|e| {
                let had = ends.unwrap_or_else(|| Ends::of(old));
                line_change_edit(old, &new, e.at, e.del, &e.ins, had)
            });
            *ends = change.map(|(_, n)| n);
            displaylist::follow_text(path, old, &new, change.map(|(c, _)| c));
        } else {
            displaylist::set_span_text(path, new.clone());
        }
        *old = new;
    }
}

/// `path`'s bytes and its stat signature from before the read (`None`
/// when the file changed while it was read, so the signature does not
/// describe these bytes).
fn read_signed(path: &str) -> Option<(Vec<u8>, Option<crate::system::StatSig>)> {
    use crate::system::StatSig;
    let before = StatSig::of(path);
    let d = std::fs::read(crate::os::name_path(path)).ok()?;
    let after = StatSig::of(path);
    let same = matches!((&before, &after), (Some(b), Some(a)) if b.same_fields(a));
    Some((d, if same { before } else { None }))
}

/// Whether the display list's file `p` lies under the project root. The
/// display list names files under the engine's working directory, which
/// the system resolved; the root is as the client gave it, and may have
/// `..` in it or pass through a link (`real_root`: its canonical form).
/// Compared as given only, such a root matched no file: no text was kept,
/// so no span moved with its lines (`move_spans`), and after a converging
/// newline or split edit every kept page pointed lines away from its
/// source (the hosted `span` sweep under `$GITHUB_WORKSPACE/../ib`,
/// 2026-10-06: about 2 M wrong lines on plain-120).
fn under_root(p: &Path, root: &Path, real_root: Option<&Path>) -> bool {
    p.starts_with(root) || real_root.is_some_and(|r| p.starts_with(r))
}

/// Whether the working directory is still the folder that `root` names.
/// (Elsewhere than on Unix a process's working directory cannot be removed.)
fn working_in(root: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        id(Path::new(".")).is_some_and(|here| id(root) == Some(here))
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        true
    }
}

/// Record the user's files the display list names that the host has not
/// seen yet (as the compile just read them).
fn remember_texts(doc: &mut Doc) {
    let root = doc.job.root.clone();
    let real_root = std::fs::canonicalize(&root).ok();
    // (the run's outputs, as it opened them: relative to the working
    // directory, which the display list's names are under)
    let cwd = std::env::current_dir().ok();
    let outputs: Vec<std::path::PathBuf> = doc
        .session
        .journal()
        .map(|j| {
            j.outputs
                .iter()
                .filter_map(|o| {
                    let o = Path::new(o.strip_prefix("./").unwrap_or(o));
                    if o.is_absolute() {
                        Some(o.to_path_buf())
                    } else {
                        cwd.as_ref().map(|c| c.join(o))
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    // (and what the tools it ran wrote, where it knows: makeindex's `.ind`
    // and `.ilg`, `system::ToolMemo::writes`, absolute)
    let mut outputs = outputs;
    for e in crate::system::external_effects() {
        if let Some(m) = &e.memo {
            outputs.extend(m.writes.iter().map(|(w, _)| std::path::PathBuf::from(w)));
        }
    }
    for (_, p) in displaylist::files() {
        // A file the engine or its tools write (an `.aux`, `.toc` or `.ind`
        // in the project's directory, the output directory there) is no
        // user's text: the run reads it as an earlier pass, compile or tool
        // left it, and makes its spans from that. Kept, its rewrite by the
        // compile itself moved the spans the run had just made from the new
        // text (`move_spans`, lane fuzz-2: a `.toc` line on the contents
        // page off by six, an `.ind` line off by four).
        if outputs.iter().any(|o| o.as_path() == Path::new(&p)) {
            if doc.texts.remove(&p).is_some() {
                displaylist::forget_span_text(&p);
            }
            continue;
        }
        if doc.texts.contains_key(&p) || !under_root(Path::new(&p), &root, real_root.as_deref()) {
            continue;
        }
        if let Some((d, s)) = read_signed(&p) {
            let d = Arc::new(d);
            // (the engine's, if it caught the spans up to a text: they are
            // numbered in that one, `displaylist::catch_up`)
            let d = displaylist::span_text(&p).unwrap_or(d);
            displaylist::set_span_text(&p, d.clone());
            doc.texts.insert(p, (d, s, None));
        }
    }
}

/// The lines that differ between `old` and `new`: (first changed line,
/// end of the change in `old`, end in `new`), 1-based, ends exclusive; lines
/// as TeX reads them (`crate::texlines`: a LF, a CR not followed by a LF, a
/// CR LF), which is how spans number them (`line`). A text without a
/// CR has only LF ends; its common prefix and suffix are compared as bytes
/// (memcmp) and only their line ends counted: splitting a 1,000-page source
/// into lines twice took 2-2.5 ms of every keystroke (lane
/// P4-SPLIT-LATENCY); `tests::line_change_is_the_line_split` holds it to the
/// line-by-line definition.
pub(crate) fn line_change(old: &[u8], new: &[u8]) -> (u32, u32, u32) {
    if old.contains(&b'\r') || new.contains(&b'\r') {
        return line_change_tex(old, new);
    }
    let pre = crate::incr::common_prefix(old, new);
    let suf = crate::incr::common_suffix(old, new, old.len().min(new.len()));
    line_change_lf(old, new, pre, suf, None)
}

/// A text's line ends as `line_change` counts them: its LFs, and whether it
/// has a CR (`Doc::texts`, kept with the text it describes).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ends {
    lf: usize,
    cr: bool,
}

impl Ends {
    fn of(t: &[u8]) -> Ends {
        Ends {
            lf: lf_count(t),
            cr: t.contains(&b'\r'),
        }
    }
}

/// [`line_change`] of `old` and `new`, where `new` is `old` with bytes
/// `at..at + del` replaced by `ins` and `had` are `old`'s line ends; and
/// `new`'s line ends. Only the bytes near the edit and before it are read,
/// not the 4 MB of a 1,000-page source four times over (0.5-0.6 ms of a
/// keystroke on the M5 Pro, lane T7-HEADROOM); `tests::line_change_of_an_edit`
/// holds it to `line_change`.
fn line_change_edit(
    old: &[u8],
    new: &[u8],
    at: usize,
    del: usize,
    ins: &[u8],
    had: Ends,
) -> ((u32, u32, u32), Ends) {
    let gone = &old[at..at + del];
    let cr = had.cr && (new.contains(&b'\r')) || ins.contains(&b'\r');
    let now = Ends {
        lf: had.lf - lf_count(gone) + lf_count(ins),
        cr,
    };
    if had.cr || now.cr {
        return (line_change_tex(old, new), now);
    }
    // (equal before `at`, and in the `tail` after the edit)
    let pre = at + crate::incr::common_prefix(&old[at..], &new[at..]);
    let tail = old.len() - at - del;
    let suf = tail
        + crate::incr::common_suffix(
            &old[..old.len() - tail],
            &new[..new.len() - tail],
            old.len().min(new.len()) - tail,
        );
    (
        line_change_lf(old, new, pre, suf, Some((had.lf, now.lf))),
        now,
    )
}

/// [`line_change`] of texts with LF line ends only, whose common prefix is
/// `pre` bytes long and whose common suffix (no longer than the shorter
/// text) is `suf`; `lfs`, the texts' LF counts when known.
fn line_change_lf(
    old: &[u8],
    new: &[u8],
    pre: usize,
    suf: usize,
    lfs: Option<(usize, usize)>,
) -> (u32, u32, u32) {
    // equal leading lines
    let ls = old[..pre]
        .iter()
        .rposition(|&c| c == b'\n')
        .map_or(0, |i| i + 1);
    let mut p = lf_count(&old[..ls]);
    // the common suffix, and every text's LFs counted once
    let (so, sn) = (old.len() - suf, new.len() - suf);
    let (mo, mn) = (so.max(ls), sn.max(ls));
    let (mid_o, mid_n) = (lf_count(&old[ls..mo]), lf_count(&new[ls..mn]));
    let (tail_o, tail_n) = match lfs {
        // (the texts are equal before `ls`, which holds `p` of each's LFs)
        Some((a, b)) => (a - p - mid_o, b - p - mid_n),
        None => {
            let tail_o = lf_count(&old[mo..]);
            let tail_n = if so >= ls && sn >= ls {
                tail_o // the same bytes
            } else {
                lf_count(&new[mn..])
            };
            (tail_o, tail_n)
        }
    };
    let na = p + mid_o + tail_o + 1;
    let nb = p + mid_n + tail_n + 1;
    // the line holding the first difference is equal only when it ends
    // there in one text and at a LF in the other (or at the end of both)
    let line_end = |b: &[u8]| {
        b[ls..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(b.len(), |i| ls + i)
    };
    if p < na.min(nb) && old[ls..line_end(old)] == new[ls..line_end(new)] {
        p += 1;
    }
    // equal trailing lines, no further back than the leading ones: each LF
    // in the common suffix starts one ...
    let max_s = na.min(nb) - p;
    let mut s = if so >= ls {
        tail_o
    } else {
        // (`mo` is `ls`: `old[so..]`'s LFs are those before `ls` and
        // `tail_o`)
        lf_count(&old[so..ls]) + tail_o
    };
    // ... and so does the suffix itself where a line starts there in both
    // texts (at a text's start, or after a LF)
    let starts = |b: &[u8], at: usize| at == 0 || b[at - 1] == b'\n';
    if starts(old, so) && starts(new, sn) {
        s += 1;
    }
    let s = s.min(max_s);
    (p as u32 + 1, (na - s) as u32 + 1, (nb - s) as u32 + 1)
}

/// The LFs in `b`. Sixteen bytes at a time where the target always has
/// 128-bit vectors (x86_64's SSE2, aarch64's NEON): each byte lane counts
/// the LFs it saw, at most 255 rounds, and the lanes are then summed. Three
/// times the eight-byte word count below on a 4 MB source (0.27 -> 0.085 ms
/// on the NixOS PC), which `line_change` runs over the whole file (lane
/// P4-PAGE-COST; a compile's single edit does not: `line_change_edit`).
fn lf_count(b: &[u8]) -> usize {
    #[cfg(target_arch = "x86_64")]
    {
        lf_count_x86(b)
    }
    #[cfg(target_arch = "aarch64")]
    {
        lf_count_neon(b)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        lf_count_words(b)
    }
}

/// [`lf_count`] with SSE2, part of the x86_64 baseline.
#[cfg(target_arch = "x86_64")]
fn lf_count_x86(b: &[u8]) -> usize {
    use std::arch::x86_64::*;
    let (blocks, rest) = b.as_chunks::<16>();
    let mut n = 0usize;
    for round in blocks.chunks(255) {
        // SAFETY: SSE2 is always present on x86_64; the loads are unaligned
        // loads of whole 16-byte blocks of `b`.
        unsafe {
            let lf = _mm_set1_epi8(b'\n' as i8);
            let mut acc = _mm_setzero_si128();
            for v in round {
                let v = _mm_loadu_si128(v.as_ptr() as *const __m128i);
                // a match is -1: subtracting it counts it
                acc = _mm_sub_epi8(acc, _mm_cmpeq_epi8(v, lf));
            }
            let s = _mm_sad_epu8(acc, _mm_setzero_si128());
            n += _mm_cvtsi128_si64(s) as usize
                + _mm_cvtsi128_si64(_mm_unpackhi_epi64(s, s)) as usize;
        }
    }
    n + lf_count_words(rest)
}

/// [`lf_count`] with NEON, part of the aarch64 baseline.
#[cfg(target_arch = "aarch64")]
fn lf_count_neon(b: &[u8]) -> usize {
    use std::arch::aarch64::*;
    let (blocks, rest) = b.as_chunks::<16>();
    let mut n = 0usize;
    for round in blocks.chunks(255) {
        // SAFETY: NEON is always present on aarch64; the loads are loads of
        // whole 16-byte blocks of `b`.
        unsafe {
            let lf = vdupq_n_u8(b'\n');
            let mut acc = vdupq_n_u8(0);
            for v in round {
                // a match is 0xff: subtracting it counts it
                acc = vsubq_u8(acc, vceqq_u8(vld1q_u8(v.as_ptr()), lf));
            }
            n += vaddlvq_u8(acc) as usize;
        }
    }
    n + lf_count_words(rest)
}

/// `line_change` of texts with CR line ends: line by line
/// (`crate::texlines`; rare: such a file pays the split).
fn line_change_tex(old: &[u8], new: &[u8]) -> (u32, u32, u32) {
    let split = |t: &[u8]| -> Vec<Vec<u8>> {
        crate::texlines::lines(t)
            .into_iter()
            .map(|(s, e)| t[s..e].to_vec())
            .collect()
    };
    let (a, b) = (split(old), split(new));
    let p = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let max_s = a.len().min(b.len()) - p;
    let s = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_s)
        .take_while(|(x, y)| x == y)
        .count();
    (
        p as u32 + 1,
        (a.len() - s) as u32 + 1,
        (b.len() - s) as u32 + 1,
    )
}

/// The LFs in `b`, eight bytes at a time: a byte of `w ^ LF` is zero
/// exactly where `w` holds a LF, and the zero-byte test below sets the top
/// bit of exactly those bytes (no carries cross bytes).
fn lf_count_words(b: &[u8]) -> usize {
    const LO7: u64 = 0x7f7f_7f7f_7f7f_7f7f;
    const LF: u64 = 0x0a0a_0a0a_0a0a_0a0a;
    let (chunks, rest) = b.as_chunks::<8>();
    let mut n = 0usize;
    for c in chunks {
        let x = u64::from_le_bytes(*c) ^ LF;
        let z = !(((x & LO7) + LO7) | x | LO7);
        n += z.count_ones() as usize;
    }
    n + rest.iter().filter(|&&c| c == b'\n').count()
}

/// The innermost file the engine reads (`\input`, `\include`, a package),
/// as TeX opened it: `full_source_filename_stack[in_open]`, which
/// `-file-line-error` names too. `None` at the terminal level.
pub(super) fn reading(g: &crate::generated::Globals) -> Option<String> {
    let level = g.in_open;
    if level <= 0 {
        return None;
    }
    let name = g.full_source_filename_stack[level as usize];
    (name > 0).then(|| String::from_utf8_lossy(&g.str_bytes(name)).into_owned())
}

#[cfg(test)]
mod tests {
    use super::line_change;

    /// pdfTeX's fatal error (`pdftex_fail`) is the line by itself; TeX's
    /// fatal error prints the same words after "! " and is not it.
    #[test]
    fn only_pdftex_fail_is_a_run_without_its_pdf() {
        use super::no_output_pdf;
        let fail = b"[1]\n!pdfTeX error: pdftex (file main.pdf): fwrite() failed\n \
                     ==> Fatal error occurred, no output PDF file produced!\n";
        assert!(no_output_pdf(fail));
        let tex = b"! Emergency stop.\n<*> main.tex\n           \n\
                    !  ==> Fatal error occurred, no output PDF file produced!\n\
                    Transcript written on main.log.\n";
        assert!(!no_output_pdf(tex));
    }

    /// A root given with `..` in it (or through a link) still holds the
    /// files the display list names under the resolved directory.
    #[test]
    fn a_root_with_dotdot_holds_its_resolved_files() {
        use super::under_root;
        use std::path::Path;
        let dir = std::env::temp_dir().join(format!("under-root-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("ib/doc")).unwrap();
        let root = dir.join("x/../ib/doc");
        std::fs::create_dir_all(dir.join("x")).unwrap();
        let real = std::fs::canonicalize(&root).unwrap();
        let file = real.join("main.tex");
        assert!(
            !file.starts_with(&root),
            "as given, the root matches nothing"
        );
        assert!(under_root(&file, &root, Some(&real)));
        assert!(under_root(&root.join("main.tex"), &root, Some(&real)));
        assert!(!under_root(
            Path::new("/elsewhere/main.tex"),
            &root,
            Some(&real)
        ));
        assert!(
            !under_root(&file, &root, None),
            "without the canonical root, as before"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #1559: another program's write within the file's time tick, to the
    /// same length, after the host's (or between the host's write and its
    /// signature) leaves the stat fields the host's copy was signed with.
    /// The next edit applies to the file as it is, not to the stale copy;
    /// and once the tick has passed, the copy is signed again without the
    /// bytes being compared at every edit.
    // Unix only, like the other tests of `apply_changes`: elsewhere it
    // refuses every buffer and edit (it writes only through a pinned root
    // directory, which needs openat; see the test below).
    #[cfg(unix)]
    #[test]
    #[cfg(unix)]
    fn an_edit_applies_to_another_program_s_write_within_the_tick() {
        use flashtex_display_list::json::{obj, s as js, Json};
        let dir = std::env::temp_dir().join(format!("ftx-apply-racy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.tex");
        let edit = |at: i64, ins: &str| {
            obj([(
                "edits",
                Json::Arr(vec![obj([
                    ("path", js("m.tex")),
                    ("offset", Json::Int(at)),
                    ("delete", Json::Int(0)),
                    ("insert", js(ins)),
                ])]),
            )])
        };
        std::fs::write(&path, "one two three\n").unwrap();
        let mut written = super::Written::new();
        super::apply_changes(&dir, &edit(3, "!"), &mut written).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"one! two three\n");
        // Another program writes the same length; the signature the host
        // took is put back over the file's (what a write within the tick
        // leaves: the same fields, and racy).
        std::fs::write(&path, "ONE! TWO THREE\n").unwrap();
        let s = crate::system::StatSig::of(&path.to_string_lossy()).unwrap();
        assert!(s.racy, "just written");
        let (_, copy) = written.remove(&path).unwrap();
        written.insert(path.clone(), (s, copy));
        super::apply_changes(&dir, &edit(0, "<"), &mut written).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"<ONE! TWO THREE\n",
            "the edit applied to the host's stale copy"
        );
        let (_, held) = written.get(&path).unwrap();
        assert_eq!(held.as_slice(), b"<ONE! TWO THREE\n");
        // Under a signature taken after the tick the bytes are not compared
        // (the cost of an edit): a copy put in its place is used as it is,
        // and only the edit's bytes are written.
        let (mut s, copy) = written.remove(&path).unwrap();
        s.racy = false;
        let stale = b"<one! two three\n".to_vec();
        assert_eq!(stale.len(), copy.len());
        written.insert(path.clone(), (s, std::sync::Arc::new(stale)));
        super::apply_changes(&dir, &edit(16, ">"), &mut written).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"<ONE! TWO THREE\n>");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Off Unix there are no rooted file operations, so `apply_changes`
    /// fails closed: an edit or a buffer is an error and the file is left
    /// alone; a request with neither is fine.
    #[cfg(not(unix))]
    #[test]
    fn without_rooted_file_operations_edits_are_refused() {
        use flashtex_display_list::json::{obj, s as js, Json};
        let dir = std::env::temp_dir().join(format!("ftx-apply-refused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.tex");
        std::fs::write(&path, "one two three\n").unwrap();
        let edit = obj([(
            "edits",
            Json::Arr(vec![obj([
                ("path", js("m.tex")),
                ("offset", Json::Int(3)),
                ("delete", Json::Int(0)),
                ("insert", js("!")),
            ])]),
        )]);
        let mut written = super::Written::new();
        assert!(super::apply_changes(&dir, &edit, &mut written).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"one two three\n");
        let none = obj([("edits", Json::Arr(vec![]))]);
        assert!(super::apply_changes(&dir, &none, &mut written).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Edits that shrink, grow and keep a file, near and across the cut's
    /// 16 KB boundaries (`CUT_ALIGN`), leave it holding exactly the edited
    /// text, and the host's copy (`written`) the same bytes.
    #[cfg(unix)]
    #[test]
    fn edits_leave_the_file_as_the_text() {
        use flashtex_display_list::json::{obj, s as js, Json};
        let dir = std::env::temp_dir().join(format!("ftx-apply-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut seed = 0x0dd5_eed5_1234_5678u64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let a = super::CUT_ALIGN;
        let mut text: Vec<u8> = (0..2 * a + 5).map(|i| b"ab \n"[i % 4]).collect();
        std::fs::write(dir.join("m.tex"), &text).unwrap();
        let mut written = super::Written::new();
        for k in 0..400 {
            // around a boundary, or anywhere
            let len = text.len();
            let at = match k % 3 {
                0 => (len & !(a - 1)).saturating_sub(rnd(3)).min(len),
                1 => len.saturating_sub(rnd(4)),
                _ => rnd(len + 1),
            };
            let del = rnd(len - at + 1).min([0, 1, 2, 9, a + 3][rnd(5)]);
            let ins: String = (0..[0, 1, 2, 7][rnd(4)])
                .map(|_| ['x', '\n', 'y'][rnd(3)])
                .collect();
            let req = obj([(
                "edits",
                Json::Arr(vec![obj([
                    ("path", js("m.tex")),
                    ("offset", Json::Int(at as i64)),
                    ("delete", Json::Int(del as i64)),
                    ("insert", js(ins.as_str())),
                ])]),
            )]);
            super::apply_changes(&dir, &req, &mut written).unwrap();
            text.splice(at..at + del, ins.bytes());
            assert_eq!(
                std::fs::read(dir.join("m.tex")).unwrap(),
                text,
                "edit {k}: at {at} del {del}"
            );
            let (_, held) = written.get(&dir.join("m.tex")).expect("the host's copy");
            assert_eq!(held.as_slice(), text.as_slice(), "edit {k}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Lane TEST-GAPS: the directory-to-link swap raced for real (no seam):
    /// a thread swaps a project directory for a link out of the project and
    /// back as fast as it can, while buffers are written into it, new files
    /// whose names exist outside. The files outside are never written or
    /// removed, and none is created there.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_directory_swapped_for_a_link_while_buffers_are_written_leaves_the_outside_alone() {
        use flashtex_display_list::json::{obj, s as js, Json};
        use std::sync::atomic::{AtomicBool, Ordering};
        let base = std::env::temp_dir().join(format!("ftx-swap-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, away) = (base.join("root"), base.join("away"));
        std::fs::create_dir_all(root.join("dir")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        const N: usize = 3000;
        for i in 0..N {
            std::fs::write(away.join(format!("f{i}.tex")), "outside").unwrap();
        }
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let swapper = std::thread::spawn({
            let (root, away, stop) = (root.clone(), away.clone(), stop.clone());
            move || {
                let (dir, real) = (root.join("dir"), root.join("real"));
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::fs::rename(&dir, &real);
                    let _ = std::os::unix::fs::symlink(&away, &dir);
                    std::thread::yield_now();
                    let _ = std::fs::remove_file(&dir);
                    let _ = std::fs::rename(&real, &dir);
                    std::thread::yield_now();
                }
            }
        });
        let mut written = super::Written::new();
        let t = std::time::Instant::now();
        let mut ok = 0;
        for i in 0..N {
            if t.elapsed() > std::time::Duration::from_secs(20) {
                break;
            }
            let req = obj([(
                "buffers",
                Json::Arr(vec![obj([
                    ("path", js(format!("dir/f{i}.tex").as_str())),
                    ("text", js("buffer")),
                ])]),
            )]);
            if super::apply_changes(&root, &req, &mut written).is_ok() {
                ok += 1;
            }
        }
        stop.store(true, Ordering::Relaxed);
        swapper.join().unwrap();
        let mut bad = vec![];
        for i in 0..N {
            let f = away.join(format!("f{i}.tex"));
            match std::fs::read(&f) {
                Ok(b) if b == b"outside" => {}
                Ok(_) => bad.push(format!("f{i}.tex written")),
                Err(_) => bad.push(format!("f{i}.tex removed")),
            }
        }
        let outside = std::fs::read_dir(&away).unwrap().count();
        let _ = std::fs::remove_dir_all(&base);
        eprintln!(
            "swap race: {ok} buffers written inside, {} outside files harmed",
            bad.len()
        );
        assert!(
            bad.is_empty() && outside == N,
            "{outside} files outside: {bad:?}"
        );
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn swapped_directory_leaves_outside_file_intact() {
        use flashtex_display_list::json::{obj, s as js, Json};
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("ftx-buffer-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, away) = (base.join("root"), base.join("away"));
        std::fs::create_dir_all(root.join("dir")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(away.join("file.tex"), "outside").unwrap();
        super::BEFORE_WRITE_OPEN.with(|hook| {
            *hook.borrow_mut() = Some(Box::new({
                let (root, away) = (root.clone(), away.clone());
                move || {
                    std::fs::rename(root.join("dir"), root.join("old-dir")).unwrap();
                    symlink(&away, root.join("dir")).unwrap();
                }
            }));
        });
        let req = obj([(
            "buffers",
            Json::Arr(vec![obj([
                ("path", js("dir/file.tex")),
                ("text", js("buffer")),
            ])]),
        )]);
        assert!(super::apply_changes(&root, &req, &mut super::Written::new()).is_err());
        assert_eq!(std::fs::read(away.join("file.tex")).unwrap(), b"outside");
        assert!(!root.join("old-dir/file.tex").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A project opened through a link (`~/thesis -> Dropbox/thesis`) takes
    /// buffers and edits; a link *below* the root that leads out of it is
    /// still refused.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn root_reached_through_symlink_accepts_edits() {
        use flashtex_display_list::json::{obj, s as js, Json};
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("ftx-root-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (real, link, away) = (base.join("real"), base.join("thesis"), base.join("away"));
        std::fs::create_dir_all(real.join("sub")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(real.join("main.tex"), "hello").unwrap();
        std::fs::write(away.join("x.tex"), "outside").unwrap();
        symlink(&real, &link).unwrap();
        symlink(&away, real.join("out")).unwrap();
        let mut written = super::Written::new();
        let req = obj([
            (
                "buffers",
                Json::Arr(vec![obj([
                    ("path", js("sub/a.tex")),
                    ("text", js("new file")),
                ])]),
            ),
            (
                "edits",
                Json::Arr(vec![obj([
                    ("path", js("main.tex")),
                    ("offset", Json::Int(5)),
                    ("delete", Json::Int(0)),
                    ("insert", js(" world")),
                ])]),
            ),
        ]);
        super::apply_changes(&link, &req, &mut written).unwrap();
        assert_eq!(
            std::fs::read(real.join("main.tex")).unwrap(),
            b"hello world"
        );
        assert_eq!(std::fs::read(real.join("sub/a.tex")).unwrap(), b"new file");
        let below = obj([(
            "buffers",
            Json::Arr(vec![obj([("path", js("out/x.tex")), ("text", js("in"))])]),
        )]);
        assert!(super::apply_changes(&link, &below, &mut written).is_err());
        assert_eq!(std::fs::read(away.join("x.tex")).unwrap(), b"outside");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The race the link-following walk adds: a link within the project
    /// retargeted (renamed over, atomically) from a directory inside to one
    /// outside, by `..` and absolute by turns, while buffers are written
    /// through it, new files whose names exist outside. Nothing outside is
    /// written, removed or made; the writes that go through land inside.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_link_retargeted_out_of_the_project_while_buffers_are_written_leaves_the_outside_alone() {
        use flashtex_display_list::json::{obj, s as js, Json};
        use std::sync::atomic::{AtomicBool, Ordering};
        let base = std::env::temp_dir().join(format!("ftx-retarget-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, away) = (base.join("root"), base.join("away"));
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        const N: usize = 2000;
        for i in 0..N {
            std::fs::write(away.join(format!("f{i}.tex")), "outside").unwrap();
        }
        std::os::unix::fs::symlink("shared", root.join("refs")).unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let swapper = std::thread::spawn({
            let (root, away, stop) = (root.clone(), away.clone(), stop.clone());
            move || {
                let targets = [
                    std::path::PathBuf::from("../away"),
                    std::path::PathBuf::from("shared"),
                    away.clone(),
                    std::path::PathBuf::from("shared"),
                ];
                let (tmp, at) = (root.join("refs.tmp"), root.join("refs"));
                let mut k = 0;
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::fs::remove_file(&tmp);
                    let _ = std::os::unix::fs::symlink(&targets[k % 4], &tmp);
                    let _ = std::fs::rename(&tmp, &at);
                    k += 1;
                    std::thread::yield_now();
                }
            }
        });
        let mut written = super::Written::new();
        let mut ok = 0;
        for i in 0..N {
            let req = obj([(
                "buffers",
                Json::Arr(vec![obj([
                    ("path", js(format!("refs/f{i}.tex").as_str())),
                    ("text", js("buffer")),
                ])]),
            )]);
            if super::apply_changes(&root, &req, &mut written).is_ok() {
                ok += 1;
                assert!(root.join(format!("shared/f{i}.tex")).is_file(), "f{i}");
            }
        }
        stop.store(true, Ordering::Relaxed);
        swapper.join().unwrap();
        let harmed = (0..N)
            .filter(|i| {
                std::fs::read(away.join(format!("f{i}.tex"))).map_or(true, |b| b != b"outside")
            })
            .count();
        let outside = std::fs::read_dir(&away).unwrap().count();
        let _ = std::fs::remove_dir_all(&base);
        eprintln!("retarget race: {ok} buffers written inside, {harmed} outside files harmed");
        assert!(
            harmed == 0 && outside == N,
            "{harmed} harmed, {outside} files outside"
        );
        assert!(ok > 0, "no buffer went through");
    }

    /// A shared `.bib` linked within the project (`refs.bib ->
    /// shared/refs.bib`) takes buffers and edits through the link; a file
    /// the user may not write takes a buffer that changes nothing and
    /// refuses one that does, the file left as it was.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_link_within_the_project_and_a_read_only_file() {
        use flashtex_display_list::json::{obj, s as js, Json};
        use std::os::unix::fs::{symlink, PermissionsExt};
        let root = std::env::temp_dir().join(format!("ftx-inlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::write(root.join("shared/refs.bib"), "@misc{a}\n").unwrap();
        symlink("shared/refs.bib", root.join("refs.bib")).unwrap();
        let buf = |p: &str, t: &str| {
            obj([(
                "buffers",
                Json::Arr(vec![obj([("path", js(p)), ("text", js(t))])]),
            )])
        };
        let mut written = super::Written::new();
        super::apply_changes(&root, &buf("refs.bib", "@misc{b}\n"), &mut written).unwrap();
        let edit = obj([(
            "edits",
            Json::Arr(vec![obj([
                ("path", js("refs.bib")),
                ("offset", Json::Int(7)),
                ("delete", Json::Int(0)),
                ("insert", js("c")),
            ])]),
        )]);
        super::apply_changes(&root, &edit, &mut written).unwrap();
        assert_eq!(
            std::fs::read(root.join("shared/refs.bib")).unwrap(),
            b"@misc{bc}\n"
        );
        assert!(std::fs::symlink_metadata(root.join("refs.bib"))
            .unwrap()
            .file_type()
            .is_symlink());
        let ro = root.join("ro.tex");
        std::fs::write(&ro, "fixed\n").unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o444)).unwrap();
        super::apply_changes(&root, &buf("ro.tex", "fixed\n"), &mut written).unwrap();
        // (root may write anything: the refusal only for others)
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } != 0 {
            assert!(
                super::apply_changes(&root, &buf("ro.tex", "changed\n"), &mut written).is_err()
            );
        }
        assert_eq!(std::fs::read(&ro).unwrap(), b"fixed\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A file the user may write but not read (`0o222`) still takes a
    /// buffer (#2104 review): opened write-only, its bytes unknown, the
    /// whole file written, as main did. (As root the read-write open
    /// succeeds and this is not exercised: skipped.)
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_write_only_file_takes_a_buffer() {
        use flashtex_display_list::json::{obj, s as js, Json};
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let root = std::env::temp_dir().join(format!("ftx-wronly-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let wo = root.join("wo.tex");
        std::fs::write(&wo, "old text, longer than the new\n").unwrap();
        std::fs::set_permissions(&wo, std::fs::Permissions::from_mode(0o222)).unwrap();
        let req = obj([(
            "buffers",
            Json::Arr(vec![obj([("path", js("wo.tex")), ("text", js("new\n"))])]),
        )]);
        let mut written = super::Written::new();
        let r = super::apply_changes(&root, &req, &mut written);
        // (and again: the host's copy, or the whole file written once more)
        let r2 = super::apply_changes(&root, &req, &mut written);
        std::fs::set_permissions(&wo, std::fs::Permissions::from_mode(0o644)).unwrap();
        let got = std::fs::read(&wo).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        r.unwrap();
        r2.unwrap();
        assert_eq!(got, b"new\n");
    }

    /// Hosts without a rooted walk must refuse edits instead of relying on
    /// an unavailable post-open path lookup.
    #[cfg(not(unix))]
    #[test]
    fn edits_fail_closed_without_rooted_operations() {
        use flashtex_display_list::json::{obj, s as js, Json};
        let dir = std::env::temp_dir().join(format!("ftx-no-rooted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.tex");
        std::fs::write(&path, "before").unwrap();
        let req = obj([(
            "buffers",
            Json::Arr(vec![obj([("path", js("main.tex")), ("text", js("after"))])]),
        )]);
        assert!(super::apply_changes(&dir, &req, &mut super::Written::new()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"before");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The line-by-line definition `line_change` computes.
    fn line_change_by_lines(old: &[u8], new: &[u8]) -> (u32, u32, u32) {
        let a: Vec<&[u8]> = old.split(|&c| c == b'\n').collect();
        let b: Vec<&[u8]> = new.split(|&c| c == b'\n').collect();
        let p = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let max_s = a.len().min(b.len()) - p;
        let s = a
            .iter()
            .rev()
            .zip(b.iter().rev())
            .take(max_s)
            .take_while(|(x, y)| x == y)
            .count();
        (
            p as u32 + 1,
            (a.len() - s) as u32 + 1,
            (b.len() - s) as u32 + 1,
        )
    }

    /// TeX's lines (`crate::texlines`, which `texlines::tests` holds to the
    /// engine's own reader).
    fn tex_lines(b: &[u8]) -> Vec<&[u8]> {
        crate::texlines::lines(b)
            .into_iter()
            .map(|(s, e)| &b[s..e])
            .collect()
    }

    /// Spans number lines as TeX does (`line`), CR and CR LF ends
    /// included: `line_change` must count them the same way, or spans move
    /// to the wrong lines in a file with CR line ends.
    #[test]
    fn line_change_counts_tex_lines() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let alpha = b"ab\n\r";
        for _ in 0..20_000 {
            let n = rnd(14);
            let old: Vec<u8> = (0..n).map(|_| alpha[rnd(4)]).collect();
            let (a, b) = {
                let x = rnd(n + 1);
                (x, x + rnd(n + 1 - x))
            };
            let mut new = old[..a].to_vec();
            new.extend((0..rnd(4)).map(|_| alpha[rnd(4)]));
            new.extend_from_slice(&old[b..]);
            let (x, y) = (tex_lines(&old), tex_lines(&new));
            let p = x.iter().zip(&y).take_while(|(u, v)| u == v).count();
            let max_s = x.len().min(y.len()) - p;
            let s = x
                .iter()
                .rev()
                .zip(y.iter().rev())
                .take(max_s)
                .take_while(|(u, v)| u == v)
                .count();
            let want = (
                p as u32 + 1,
                (x.len() - s) as u32 + 1,
                (y.len() - s) as u32 + 1,
            );
            assert_eq!(
                line_change(&old, &new),
                want,
                "{:?} -> {:?}",
                String::from_utf8_lossy(&old),
                String::from_utf8_lossy(&new)
            );
        }
    }

    #[test]
    fn lf_count_counts_every_lf() {
        let mut seed = 0x1234_5678_9abc_def1u64;
        for n in 0..300 {
            let v: Vec<u8> = (0..n)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    [b'\n', 0x0b, 0x8a, 0, 0xff, b'a', 0x09][(seed % 7) as usize]
                })
                .collect();
            let want = v.iter().filter(|&&c| c == b'\n').count();
            assert_eq!(super::lf_count(&v), want);
            assert_eq!(super::lf_count_words(&v), want);
        }
        // past a vector round's 255 blocks, every byte a LF (each lane's
        // count at its most) and none, at every offset of the slice
        for fill in *b"\nx" {
            let v = vec![fill; 16 * 255 * 3 + 37];
            for off in 0..17 {
                let want = if fill == b'\n' { v.len() - off } else { 0 };
                assert_eq!(super::lf_count(&v[off..]), want);
            }
        }
    }

    /// `line_change_edit` is `line_change`, and its line ends the new
    /// text's, for edits of texts with and without CRs.
    #[test]
    fn line_change_of_an_edit() {
        let mut seed = 0x51f1_5eed_0bad_cafeu64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for round in 0..40_000 {
            let alpha: &[u8] = if round % 4 == 0 { b"ab\n\r" } else { b"ab\n" };
            let n = rnd(18);
            let old: Vec<u8> = (0..n).map(|_| alpha[rnd(alpha.len())]).collect();
            let at = rnd(n + 1);
            let del = rnd(n + 1 - at);
            let ins: Vec<u8> = (0..rnd(4)).map(|_| alpha[rnd(alpha.len())]).collect();
            let mut new = old[..at].to_vec();
            new.extend_from_slice(&ins);
            new.extend_from_slice(&old[at + del..]);
            let (c, e) = super::line_change_edit(&old, &new, at, del, &ins, super::Ends::of(&old));
            let show = (String::from_utf8_lossy(&old), String::from_utf8_lossy(&new));
            assert_eq!(c, line_change(&old, &new), "{show:?}");
            assert_eq!(e, super::Ends::of(&new), "{show:?}");
        }
    }

    #[test]
    fn line_change_is_the_line_split() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let alpha = b"ab\n";
        for _ in 0..20_000 {
            let n = rnd(14);
            let old: Vec<u8> = (0..n).map(|_| alpha[rnd(3)]).collect();
            // an edit: replace a range with random bytes
            let (a, b) = {
                let x = rnd(n + 1);
                (x, x + rnd(n + 1 - x))
            };
            let mut new = old[..a].to_vec();
            new.extend((0..rnd(4)).map(|_| alpha[rnd(3)]));
            new.extend_from_slice(&old[b..]);
            assert_eq!(
                line_change(&old, &new),
                line_change_by_lines(&old, &new),
                "{:?} -> {:?}",
                String::from_utf8_lossy(&old),
                String::from_utf8_lossy(&new)
            );
        }
    }

    #[test]
    fn line_changes() {
        // One line edited in place.
        assert_eq!(line_change(b"a\nb\nc\n", b"a\nB\nc\n"), (2, 3, 3));
        // A line inserted.
        assert_eq!(line_change(b"a\nb\nc\n", b"a\nb\nx\nc\n"), (3, 3, 4));
        // A line removed.
        assert_eq!(line_change(b"a\nb\nc\n", b"a\nc\n"), (2, 3, 2));
        // A character inside a line.
        assert_eq!(line_change(b"hello\nworld", b"hello\nworlds"), (2, 3, 3));
    }
}
