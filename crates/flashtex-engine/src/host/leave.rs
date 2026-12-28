//! What a host does after its app has quit (`--once`, lane reopen-fix).
//!
//! A host ended at once lost work the next open then did again. Ended while
//! it typeset, it left the half-written `.aux` of the stopped run, and the
//! reopen typeset *Infinite Descent* three times from nothing (714 G
//! instructions). Ended before the idle save (about 4 s after the last
//! compile) had stored the positions of a text whose `.aux` had changed, the
//! reopen could use none of the older ones (235 G). So once the connection
//! has closed, the host
//!
//! 1. stops a compile that runs and puts back the files that run had begun
//!    to rewrite in the output directory (`incr::Session::give_back`), or
//! 2. makes the idle save that is due, if the document was edited,
//!
//! and exits, at the latest after [`STOP`] and [`SAVE`]. It writes nothing
//! else: no source file, and only the outputs of step 1.
//!
//! **One host at a time.** Each host holds a shared lock on the document it
//! has open, a byte of `open.lock` in the cache directory chosen by the
//! document's hash. A host that leaves needs that byte exclusively and does
//! nothing without it, so never while another host has the document open. A
//! host that opens the document and finds one leaving ends it (`SIGTERM`)
//! and waits until it is gone, 3 s at most. What that one leaves is what a host killed
//! at that moment always left: each file whole or absent (`s0write`).

use super::server::Req;
use std::sync::mpsc;
use std::time::Duration;

/// For the compile to stop and its files to be put back.
const STOP: Duration = Duration::from_secs(2);
/// For the save.
pub const SAVE: Duration = Duration::from_secs(10);

/// What the engine thread sends first when it makes the save (`Req::Leave`).
pub const SAVING: &str = "saving";

/// The connection has closed: the engine thread's last work, within the
/// limits. What was done, for the host's log.
pub fn finish(tx: &mpsc::Sender<Req>) -> &'static str {
    if !lock::claim() {
        return "no document of its own";
    }
    lock::quiet();
    let (said, heard) = mpsc::channel();
    if tx.send(Req::Leave(said)).is_err() {
        return "no engine";
    }
    match heard.recv_timeout(STOP) {
        Ok(SAVING) => {
            lock::end_on_sigterm();
            heard.recv_timeout(SAVE).unwrap_or("the save was cut off")
        }
        Ok(done) => done,
        Err(_) => "the engine was busy",
    }
}

pub use lock::{alone, opened};

#[cfg(unix)]
mod lock {
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// `open.lock`, and the byte of the document this process has open.
    static OPEN: Mutex<Option<(File, libc::off_t)>> = Mutex::new(None);

    /// `fcntl` on the byte at `at`: whether it held, and the lock that is in
    /// the way for `F_GETLK`.
    fn byte(f: &File, cmd: libc::c_int, kind: libc::c_int, at: libc::off_t) -> (bool, libc::flock) {
        // SAFETY: a plain structure of integers, all of which may be zero.
        let mut l: libc::flock = unsafe { std::mem::zeroed() };
        l.l_type = kind as _;
        l.l_whence = libc::SEEK_SET as _;
        l.l_start = at;
        l.l_len = 1;
        // SAFETY: `f` is open and `l` outlives the call.
        let ok = unsafe { libc::fcntl(f.as_raw_fd(), cmd, &mut l) } != -1;
        (ok, l)
    }

    /// This process has the document stored at `p0` (its S₀) open, and no
    /// other: a host that is leaving it is ended first.
    pub fn opened(p0: &Path) {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((f, at)) = open.as_ref() {
            byte(f, libc::F_SETLK, libc::F_UNLCK as _, *at);
        }
        let hash = p0.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let at = hash.get(..15).and_then(|h| i64::from_str_radix(h, 16).ok());
        let (Some(dir), Some(at)) = (p0.parent(), at) else {
            *open = None;
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        // (kept while the document is open: closing any descriptor of the
        // file would let every lock on it go)
        let f = match open.take() {
            Some((f, _)) => f,
            None => match File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(dir.join("open.lock"))
            {
                Ok(f) => f,
                Err(_) => return,
            },
        };
        let (t, mut asked) = (Instant::now(), 0);
        while !byte(&f, libc::F_SETLK, libc::F_RDLCK as _, at).0
            && t.elapsed() < Duration::from_secs(3)
        {
            // (only a host that is leaving holds the byte exclusively)
            let (ok, l) = byte(&f, libc::F_GETLK, libc::F_RDLCK as _, at);
            if ok && l.l_type == libc::F_WRLCK as libc::c_short && l.l_pid > 1 && l.l_pid != asked {
                asked = l.l_pid;
                // SAFETY: a signal to the process that holds the lock now.
                unsafe { libc::kill(asked, libc::SIGTERM) };
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        *open = Some((f, at));
    }

    /// The document for this process alone: `false` if it has none or
    /// another host has it open too.
    pub fn claim() -> bool {
        let open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        open.as_ref()
            .is_some_and(|(f, at)| byte(f, libc::F_SETLK, libc::F_WRLCK as _, *at).0)
    }

    /// Whether no other host has the document open (nothing is locked).
    pub fn alone() -> bool {
        let open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        open.as_ref().is_none_or(|(f, at)| {
            let (ok, l) = byte(f, libc::F_GETLK, libc::F_WRLCK as _, *at);
            ok && l.l_type == libc::F_UNLCK as libc::c_short
        })
    }

    /// Nobody reads this process's output any more, and a write to a closed
    /// pipe panics (`eprintln!`): both go to `/dev/null`. `SIGTERM` waits
    /// while files are put back (`STOP` at most).
    pub fn quiet() {
        if let Ok(null) = File::options().write(true).open("/dev/null") {
            for fd in [1, 2] {
                // SAFETY: both are open descriptors of this process.
                unsafe { libc::dup2(null.as_raw_fd(), fd) };
            }
        }
        // SAFETY: no handler, only a disposition.
        unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    }

    /// From here on `SIGTERM` ends the process at once.
    pub fn end_on_sigterm() {
        // SAFETY: as in `quiet`.
        unsafe { libc::signal(libc::SIGTERM, libc::SIG_DFL) };
    }
}

/// (no such locks: a host ends with its connection, as before)
#[cfg(not(unix))]
mod lock {
    pub fn opened(_: &std::path::Path) {}
    pub fn claim() -> bool {
        false
    }
    pub fn alone() -> bool {
        true
    }
    pub fn quiet() {}
    pub fn end_on_sigterm() {}
}
