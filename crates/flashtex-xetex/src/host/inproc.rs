//! The host's resident engine (`crate::resident`): runs of the engine on an
//! engine thread of this process, instead of a child process per run
//! (docs/design/xetex/INCREMENTAL.md §1).
//!
//! The engine's display list comes to the compile through a socket pair, so
//! a run's pages go through `compile::forward` as a child's do (the
//! client's fonts and accepted items), and are sent as they are shipped.
//! A cancel sets the run's flag, which the engine reads between commands,
//! at macro calls, lines and pages (`flashtex_poll`).
//!
//! The engine's runtime is per process (`flashtex_engine::system`), so
//! there is one engine thread in the process, and the connections' runs
//! take turns on it ([`Shared::run`]).
//!
//! `FLASHTEX_UNICODE_INPROCESS=0` runs every compile in a child process
//! instead, with hot spares (`spare.rs`). An export always runs in one
//! (`compile::run_once`).

use crate::fontmgr::FontCatalog;
use crate::resident::{Engine, Fonts, Report, Spec};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// Whether compiles run in this process (the default).
pub fn enabled() -> bool {
    std::env::var("FLASHTEX_UNICODE_INPROCESS").map_or(true, |v| v != "0")
}

/// Work for the engine thread: one run, and where its report goes; or a
/// save of S₀ to its file (`Engine::save_s0`).
enum Req {
    Run {
        spec: Spec,
        reply: mpsc::Sender<Report>,
    },
    SaveS0(PathBuf, PathBuf),
    /// Wait for the S₀ writers, then answer.
    Flush(mpsc::Sender<()>),
}

/// The engine thread, which every connection shares.
pub struct Shared {
    tx: Mutex<Option<mpsc::Sender<Req>>>,
    /// Held for a whole run: one run at a time.
    turn: Mutex<()>,
    /// Requests sent and not yet taken by the engine thread: a save of S₀
    /// in progress stops for them (`Engine::save_pending`).
    queued: Arc<AtomicUsize>,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            tx: Mutex::new(None),
            turn: Mutex::new(()),
            queued: Arc::new(AtomicUsize::new(0)),
        }
    }
}

/// How long the engine thread waits for another request before it makes
/// an asked-for save of S₀ (a keystroke typed right after a compile comes
/// first; the save itself stops for a request that comes while it runs).
/// `FLASHTEX_UNICODE_SAVE_IDLE_MS` sets it (tests).
fn save_when_idle() -> std::time::Duration {
    let ms = std::env::var("FLASHTEX_UNICODE_SAVE_IDLE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);
    std::time::Duration::from_millis(ms)
}

/// How long the engine thread waits for another request before it gives
/// back a fresh run's zero pages (`Engine::release_zero_pages`): long enough
/// for the S₀ save the host asks for after the run to come first.
const ZERO_PAGES_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

type Dirs = Vec<(PathBuf, Option<super::spare::Ident>)>;

/// The fonts' catalog, kept while the font directories are unchanged (the
/// rule `spare.rs` keeps a spare's catalog by, which is fontconfig's own):
/// the directories are read first, then the catalog made from them.
///
/// The directories are walked once, and after that each one's identity is
/// checked (`spare::font_dirs_unchanged`: a status call a directory, no
/// listing): the walk itself took 4-12 ms on macOS, at every keystroke of a
/// document that names a font.
///
/// A font file rewritten in place (copied over) changes no directory, so
/// the font files lookups by name were answered with are checked as well
/// (#2296, the Commander's ruling: those files only, not every font file;
/// about 0.5 us a file on macOS): one that changed (its size, times,
/// inode or device; the status-change time is set by every write) is a
/// new walk and a new catalog, and its identity is part of [`Fonts::dirs`],
/// so S0 and the page checkpoints whose lookups by name were made before
/// the change are not restored. A file stays watched after a lookup that
/// no longer finds it: written back, it is found again.
#[derive(Default)]
struct KeptFonts {
    /// The last walk of the directories.
    walked: Option<Dirs>,
    /// Which walk `walked` is (one more at each walk).
    walk: u64,
    /// `dirs()` of `walked`, made once a walk: hashing the walk's text took
    /// about 0.3 ms a keystroke on T7's `full-120` (lane UNICODE).
    hash: Option<[u64; 2]>,
    /// The last `dirs_of` of some of the watched files, kept as `hash`.
    hash_of: Option<(Vec<PathBuf>, [u64; 2])>,
    /// The catalog made from them, and the walk it was made after.
    kept: Option<(u64, Arc<FontCatalog>)>,
    /// The font files lookups by name were answered with ([`Fonts::watch`]),
    /// each with its identity at the last check.
    watched: std::collections::BTreeMap<PathBuf, Option<super::spare::Ident>>,
}

impl KeptFonts {
    /// The font directories as they are now.
    fn now(&mut self) -> &Dirs {
        let same = self
            .walked
            .as_ref()
            .is_some_and(|w| super::spare::font_dirs_unchanged(w))
            && self
                .watched
                .iter()
                .all(|(p, id)| super::spare::ident(p) == *id);
        if !same {
            self.walked = Some(super::spare::font_dirs());
            for (p, id) in self.watched.iter_mut() {
                *id = super::spare::ident(p);
            }
            self.walk += 1;
            self.hash = None;
            self.hash_of = None;
        }
        self.walked.as_ref().expect("walked above")
    }

    /// The hash of the walk's text and of `files`' identities (all the
    /// watched files' for `None`).
    fn state(&mut self, files: Option<&[PathBuf]>) -> [u64; 2] {
        let mut d = format!("{:?}", self.now());
        let of: std::collections::BTreeMap<&PathBuf, Option<super::spare::Ident>> = match files {
            None => self.watched.iter().map(|(p, id)| (p, *id)).collect(),
            Some(f) => f
                .iter()
                .map(|p| {
                    let id = match self.watched.get(p) {
                        Some(id) => *id,
                        None => super::spare::ident(p),
                    };
                    (p, id)
                })
                .collect(),
        };
        if !of.is_empty() {
            d.push_str(&format!("{of:?}"));
        }
        flashtex_engine::persist::hash128(d.as_bytes())
    }
}

impl Fonts for KeptFonts {
    fn catalog(&mut self) -> Arc<FontCatalog> {
        self.now();
        if let Some((w, c)) = &self.kept {
            if *w == self.walk {
                return c.clone();
            }
        }
        let c = Arc::new(FontCatalog::for_lookup());
        self.kept = Some((self.walk, c.clone()));
        c
    }

    fn dirs(&mut self) -> [u64; 2] {
        self.now();
        if let Some(h) = self.hash {
            return h;
        }
        let h = self.state(None);
        self.hash = Some(h);
        h
    }

    fn dirs_of(&mut self, files: &[PathBuf]) -> [u64; 2] {
        self.now();
        if let Some((f, h)) = &self.hash_of {
            if f[..] == *files {
                return *h;
            }
        }
        let h = self.state(Some(files));
        self.hash_of = Some((files.to_vec(), h));
        h
    }

    fn watch(&mut self, path: &std::path::Path) {
        if !self.watched.contains_key(path) {
            self.watched
                .insert(path.to_path_buf(), super::spare::ident(path));
            self.hash = None;
            self.hash_of = None;
        }
    }

    fn is_watched(&self, path: &std::path::Path) -> bool {
        self.watched.contains_key(path)
    }

    fn watched(&self) -> Vec<PathBuf> {
        self.watched.keys().cloned().collect()
    }

    fn catalog_state(&mut self) -> Option<[u64; 2]> {
        let mut c = self.catalog();
        if !c.all_still_read() {
            self.stale();
            c = self.catalog();
        }
        Some(c.stamps_hash())
    }

    fn stale(&mut self) {
        // (the next check walks again: a new walk, a new catalog)
        self.walked = None;
    }
}

/// The engine thread's scheduling: as the pdfTeX host's engine thread
/// (`FLASHTEX_HOST_QOS=default` leaves it), user-interactive on macOS, so
/// that a keystroke's run is not put on the efficiency cores.
fn interactive_qos() {
    #[cfg(target_os = "macos")]
    {
        if std::env::var("FLASHTEX_HOST_QOS").as_deref() == Ok("default") {
            return;
        }
        extern "C" {
            fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        }
        // <sys/qos.h>: QOS_CLASS_USER_INTERACTIVE
        const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
        // SAFETY: sets the calling thread's own scheduling class.
        unsafe {
            pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
        }
    }
}

impl Shared {
    /// The engine thread's queue, started on first use.
    fn sender(&self) -> Result<mpsc::Sender<Req>, String> {
        let mut tx = self.tx.lock().unwrap();
        if let Some(t) = tx.as_ref() {
            return Ok(t.clone());
        }
        let (t, rx) = mpsc::channel::<Req>();
        let queued = self.queued.clone();
        std::thread::Builder::new()
            .name("unicode-engine".into())
            // the recursion TeX may need (the pdfTeX host's engine thread's)
            .stack_size(512 << 20)
            .spawn(move || {
                interactive_qos();
                let clock = flashtex_engine::host::pin_clock_from_env();
                let mut engine = Engine::new(clock, Some(Box::new(KeptFonts::default())));
                let waiting = || queued.load(Ordering::Acquire) > 0;
                let idle = save_when_idle();
                // `test_panic`'s count, this engine thread's (no process state)
                let test_count = std::cell::Cell::new(0u64);
                // (a panic in a save, whose engine is then in no known
                // state, ends the engine thread: a waiting or next compile
                // takes the path where it has ended, a failed DONE, and the
                // host exits after it, `FATAL_EXIT`; `true` to leave the loop)
                let save = |engine: &mut Engine, stop: &dyn Fn() -> bool| -> bool {
                    match std::panic::catch_unwind(AssertUnwindSafe(|| {
                        test_panic("save", &test_count);
                        engine.save_pending(stop)
                    })) {
                        Ok(Ok(Some(n))) if debug() => {
                            eprintln!("flashtex-host-unicode: {n}");
                            false
                        }
                        Ok(Ok(_)) => false,
                        Ok(Err(e)) => {
                            eprintln!("flashtex-host-unicode: saving S0: {e}");
                            false
                        }
                        Err(p) => {
                            eprintln!(
                                "flashtex-host-unicode: the engine thread panicked: {}",
                                panic_message(&p)
                            );
                            true
                        }
                    }
                };
                loop {
                    // an asked-for save of S₀ is made when no request comes
                    // for a while, and stops for one that comes meanwhile
                    let req = if engine.has_pending_save() {
                        match rx.recv_timeout(idle) {
                            Ok(r) => r,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                if save(&mut engine, &waiting) {
                                    break;
                                }
                                continue;
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                save(&mut engine, &|| false);
                                break;
                            }
                        }
                    } else if engine.zero_pages_due() {
                        // (a fresh run's zero pages, given back when no
                        // request comes for a while, after the save above:
                        // the wait leaves time for the host to ask for it)
                        match rx.recv_timeout(ZERO_PAGES_AFTER) {
                            Ok(r) => r,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                engine.release_zero_pages();
                                continue;
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    } else {
                        match rx.recv() {
                            Ok(r) => r,
                            Err(_) => break,
                        }
                    };
                    queued.fetch_sub(1, Ordering::AcqRel);
                    match req {
                        Req::Run { spec, reply } => {
                            // (the engine's own panics end its run,
                            // `Engine::run`; one outside it leaves the engine
                            // in no known state: the run fails as fatal and
                            // the host exits, `FATAL_EXIT`)
                            let rep = std::panic::catch_unwind(AssertUnwindSafe(|| {
                                test_panic("run", &test_count);
                                engine.run(spec)
                            }));
                            match rep {
                                Ok(rep) => {
                                    let _ = reply.send(rep);
                                }
                                Err(p) => {
                                    let why = format!(
                                        "the engine thread panicked: {}",
                                        panic_message(&p)
                                    );
                                    eprintln!("flashtex-host-unicode: {why}");
                                    let _ = reply.send(Report {
                                        failure: Some(why),
                                        fatal: true,
                                        ..Report::default()
                                    });
                                    break;
                                }
                            }
                        }
                        Req::SaveS0(p, root) => {
                            let r = std::panic::catch_unwind(AssertUnwindSafe(|| {
                                engine.save_s0(&p, &root)
                            }));
                            match r {
                                Ok(Ok(Some(n))) if debug() => {
                                    eprintln!("flashtex-host-unicode: {n}")
                                }
                                Ok(Ok(_)) => {}
                                Ok(Err(e)) => eprintln!("flashtex-host-unicode: saving S0: {e}"),
                                Err(p) => {
                                    eprintln!(
                                        "flashtex-host-unicode: the engine thread panicked: {}",
                                        panic_message(&p)
                                    );
                                    break;
                                }
                            }
                        }
                        Req::Flush(done) => {
                            // (the host ends: the asked-for save is made
                            // now, whole)
                            if save(&mut engine, &|| false) {
                                break;
                            }
                            engine.flush_writes();
                            let _ = done.send(());
                        }
                    }
                }
            })
            .map_err(|e| format!("the engine thread: {e}"))?;
        *tx = Some(t.clone());
        Ok(t)
    }

    /// Run `spec` on the engine thread; `during` runs on this thread while
    /// the engine does (it reads the display list). Runs take turns.
    pub fn run<T>(&self, spec: Spec, during: impl FnOnce() -> T) -> Result<(Report, T), String> {
        let _turn = self.turn.lock().unwrap_or_else(|p| p.into_inner());
        let tx = self.sender()?;
        let (reply, rx) = mpsc::channel();
        self.send(&tx, Req::Run { spec, reply })
            .map_err(|_| "the engine thread has ended".to_string())?;
        let t = during();
        let rep = rx
            .recv()
            .map_err(|_| "the engine thread has ended".to_string())?;
        Ok((rep, t))
    }
}

impl Shared {
    /// Save the engine's S₀ to `path` if it is new (`Engine::save_s0`),
    /// after the runs queued before it.
    pub fn save_s0(&self, path: PathBuf, root: PathBuf) {
        if let Ok(tx) = self.sender() {
            let _ = self.send(&tx, Req::SaveS0(path, root));
        }
    }

    /// Wait until every S₀ asked to be saved is written (a host about to
    /// end: its process takes the writers with it).
    pub fn flush(&self) {
        let Some(tx) = self.tx.lock().unwrap().clone() else {
            return;
        };
        let (done, rx) = mpsc::channel();
        if self.send(&tx, Req::Flush(done)).is_ok() {
            let _ = rx.recv();
        }
    }

    /// Send `req` to the engine thread, counted as waiting until it takes it.
    fn send(&self, tx: &mpsc::Sender<Req>, req: Req) -> Result<(), ()> {
        self.queued.fetch_add(1, Ordering::AcqRel);
        tx.send(req).map_err(|_| {
            self.queued.fetch_sub(1, Ordering::AcqRel);
        })
    }
}

fn debug() -> bool {
    std::env::var_os("FLASHTEX_UNICODE_DEBUG").is_some()
}

/// The host's exit status when its engine thread died (`EX_SOFTWARE`): the
/// app restarts a host on any exit, and a new one starts with a new
/// engine.
pub const FATAL_EXIT: i32 = 70;

/// A panic's message.
fn panic_message(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<String>()
        .cloned()
        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "a panic".into())
}

/// Debug builds only (the tests' builds): `FLASHTEX_UNICODE_TEST_PANIC=WHAT:N`
/// panics at the `N`th (from 1) point `what` of the engine thread (`run`:
/// before a run, outside the engine's own catch; `save`: an idle save of
/// S₀), so that the recovery from an engine thread that died is tested.
/// `count` is the engine thread's own count of matching points.
fn test_panic(what: &str, count: &std::cell::Cell<u64>) {
    #[cfg(debug_assertions)]
    {
        let Ok(v) = std::env::var("FLASHTEX_UNICODE_TEST_PANIC") else {
            return;
        };
        let Some((w, n)) = v.split_once(':') else {
            return;
        };
        if w != what {
            return;
        }
        let k = count.get() + 1;
        count.set(k);
        if n.parse::<u64>().ok() == Some(k) {
            panic!("FLASHTEX_UNICODE_TEST_PANIC={v}");
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (what, count);
}

/// A new run's cancel flag (`resident::SUPERSEDED`, `resident::STOPPED`).
pub fn cancel_flag() -> Arc<AtomicU8> {
    Arc::new(AtomicU8::new(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `KeptFonts::dirs` is the hash of the walk's text, made once a walk:
    /// the same while the directories are unchanged, made again (of the
    /// new walk) after one changes.
    #[test]
    fn the_font_directories_hash_is_made_once_a_walk() {
        let dir = std::env::temp_dir().join(format!("flashtex-keptfonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let walked: Dirs = vec![(dir.clone(), super::super::spare::ident(&dir))];
        let of = |w: &Dirs| flashtex_engine::persist::hash128(format!("{w:?}").as_bytes());
        let mut k = KeptFonts {
            walked: Some(walked.clone()),
            ..KeptFonts::default()
        };
        let h = k.dirs();
        assert_eq!(h, of(&walked));
        assert_eq!(k.dirs(), h);
        assert_eq!(k.walk, 0, "no walk while the directory is unchanged");
        // a font installed: the directory changes, the next check walks the
        // directories again (the system's now) and hashes that walk
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("new.otf"), b"x").unwrap();
        let h2 = k.dirs();
        assert_eq!(k.walk, 1);
        assert_eq!(h2, of(k.walked.as_ref().unwrap()));
        assert_ne!(h2, h);
        assert_eq!(k.dirs(), h2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
