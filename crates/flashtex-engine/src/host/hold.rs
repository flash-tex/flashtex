//! One preamble for the passes of a settled export (`super::passes`).
//!
//! LaTeX reads its own `.aux` first in `\begin{document}`; what a run did
//! before that, its packages loaded, the next pass does again to the same
//! end, and on a short paper it is most of a pass. So where a pass comes to
//! its job's `.aux`, before it looks for it, the process stays there (it
//! *holds*) and a fork of it runs on. For the next pass the host asks the
//! holder, which forks again: the new pass starts at the `.aux` with
//! everything before it as the first left it.
//!
//! That is a run from the format only where nothing before the point would be
//! otherwise now. The holder answers for that each time ([`still`]): every
//! file read by then and every name looked up is as it was, and the files
//! written and closed by then are as they were left. If not, or if the pass
//! cannot be held at all ([`Kept::of`]), the host starts the next pass from
//! the format, as it does where there is no `fork` (Windows).
//!
//! **What a fork shares** is each open file's position: the holder keeps
//! those of the files the run reads and writes, cuts what it writes to the
//! length it had, and puts both back before a later pass runs. The engine is
//! one thread, and its memory is its own, so the rest needs nothing.
//!
//! **Ending.** The host talks to the holder by its stdin: [`AGAIN`] asks for
//! a pass, and its end (the host is done, or gone) ends the holder and the
//! pass that runs. So does `SIGTERM`, with which the host cancels
//! ([`super::passes`]). A held pass's end is a line on stdout, [`END`] and
//! its exit code.

use super::passreport::{AGAIN, END, HEARTBEAT, HOLD_ENV, REFUSED};
use crate::generated::Globals;
use crate::system;
use std::os::fd::RawFd;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

static ASKED: AtomicBool = AtomicBool::new(false);
/// The host's end of the conversation (stdin, moved).
static CONTROL: AtomicI32 = AtomicI32::new(-1);
/// The pass that runs, for the signal handler.
static PASS: AtomicI32 = AtomicI32::new(0);

/// Before the run: whether the host asked for a holder. Its requests come on
/// stdin, which the engine then has empty, as in every pass.
pub fn start_from_env() {
    if std::env::var_os(HOLD_ENV).is_none() {
        return;
    }
    std::env::remove_var(HOLD_ENV);
    // SAFETY: descriptors of this process, made here.
    unsafe {
        let c = libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3);
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
        if c < 0 || null < 0 || libc::dup2(null, 0) < 0 {
            return;
        }
        libc::close(null);
        CONTROL.store(c, Ordering::Relaxed);
    }
    ASKED.store(true, Ordering::Relaxed);
}

/// Whether the run is still to hold.
pub fn asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

/// The run looks for the file `name` to read it, or for its size, as
/// `\IfFileExists` does: hold here if it is the job's `.aux` (once).
pub fn opening(g: &mut Globals, name: &str) {
    if g.job_name == 0 {
        return;
    }
    let bare = |s: &str| s.replace('"', "");
    let job = String::from_utf8_lossy(&g.str_bytes(g.job_name)).into_owned();
    if bare(name).strip_suffix(".aux") == Some(&bare(&job)) {
        ASKED.store(false, Ordering::Relaxed);
        hold(g);
    }
}

/// An open file, its position and (one written) its length.
struct Open {
    fd: RawFd,
    id: (u64, u64),
    at: libc::off_t,
    /// (path, length)
    written: Option<(String, libc::off_t)>,
}

/// What the holder keeps of the point.
struct Kept {
    open: Vec<Open>,
    /// The files written and closed by then.
    closed: Vec<(String, Option<[u64; 2]>)>,
}

fn stat(fd: RawFd) -> Option<libc::stat> {
    // SAFETY: `fstat` fills the structure when it returns 0.
    unsafe {
        let mut st = std::mem::zeroed();
        (libc::fstat(fd, &mut st) == 0).then_some(st)
    }
}

#[allow(clippy::unnecessary_cast)] // (`dev_t` is an `i32` on macOS)
fn id_of(st: &libc::stat) -> (u64, u64) {
    (st.st_dev as u64, st.st_ino as u64)
}

impl Kept {
    /// `None`: a run that cannot be held here. An external command ran, or
    /// something not a function of what the run reads (their effects are not
    /// ours to make again), or has a pipe open; or a file is written that is
    /// not known here.
    fn of(g: &mut Globals) -> Option<Kept> {
        let log = system::reads_so_far()?;
        if !log.barriers.is_empty() || log.shell_before.is_some() {
            return None;
        }
        let mut open = vec![];
        let at = |fd: RawFd| {
            // SAFETY: asks for a position.
            let at = unsafe { libc::lseek(fd, 0, libc::SEEK_CUR) };
            (at >= 0).then_some(at)
        };
        if g.input_file
            .iter()
            .chain(&g.read_file)
            .any(|f| f.is_command())
        {
            return None;
        }
        let texts = std::iter::once(&g.log_file).chain(&g.write_file);
        let bytes = [&g.dvi_file, &g.pdf_file];
        let outputs = (texts.map(|f| f.writes_to())).chain(bytes.map(|f| f.writes_to()));
        for f in outputs {
            if let Some((fd, path)) = f? {
                let st = stat(fd)?;
                open.push(Open {
                    fd,
                    id: id_of(&st),
                    at: at(fd)?,
                    written: Some((path.to_string(), st.st_size)),
                });
            }
        }
        for fd in 3..256 {
            let Some(st) = stat(fd) else { continue };
            let regular = st.st_mode & libc::S_IFMT == libc::S_IFREG;
            if !regular || open.iter().any(|o| o.fd == fd) {
                continue;
            }
            // (the source, a picture)
            // SAFETY: asks for its flags.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if flags & libc::O_ACCMODE != libc::O_RDONLY {
                return None;
            }
            open.push(Open {
                fd,
                id: id_of(&st),
                at: at(fd)?,
                written: None,
            });
        }
        let closed = (log.outputs.iter())
            .filter(|p| !(open.iter()).any(|o| o.written.as_ref().is_some_and(|(w, _)| w == *p)))
            .map(|p| (p.clone(), system::hash_logical(p).ok()))
            .collect();
        Some(Kept { open, closed })
    }

    /// Whether a run from the format would come to this point as this one is
    /// now.
    fn still(&self) -> bool {
        let same = |p: &str, id| {
            std::fs::metadata(p).is_ok_and(|m| {
                use std::os::unix::fs::MetadataExt;
                (m.dev(), m.ino()) == id
            })
        };
        (self.open.iter()).all(|o| o.written.as_ref().is_none_or(|(p, _)| same(p, o.id)))
            && (self.closed.iter()).all(|(p, h)| h.is_some() && system::hash_logical(p).ok() == *h)
            && system::reads_so_far().is_some_and(|log| super::passreport::as_read(&log))
    }

    /// The files as they were at the point, for the pass that runs from it.
    fn put_back(&self) -> bool {
        self.open.iter().all(|o| {
            if let Some((_, len)) = &o.written {
                // SAFETY: a file this process has open.
                if unsafe { libc::ftruncate(o.fd, *len) } != 0 {
                    return false;
                }
            }
            // SAFETY: the same.
            let ok = unsafe { libc::lseek(o.fd, o.at, libc::SEEK_SET) } == o.at;
            if let Some((p, _)) = &o.written {
                system::stamp_output(p);
            }
            ok
        })
    }
}

/// `SIGTERM` to the holder: the pass ends with it.
extern "C" fn terminated(_: libc::c_int) {
    // SAFETY: async-signal-safe calls, on a child not waited for yet.
    unsafe {
        let p = PASS.load(Ordering::Relaxed);
        if p > 0 {
            libc::kill(p, libc::SIGKILL);
            libc::waitpid(p, std::ptr::null_mut(), 0);
        }
        libc::_exit(1);
    }
}

fn on_term(handler: libc::sighandler_t) {
    // SAFETY: a handler of async-signal-safe calls, or the default.
    unsafe { libc::signal(libc::SIGTERM, handler) };
}

/// Hold here: returns in each pass that runs from this point, never in the
/// holder. Returns at once, with nothing held, where that cannot be.
fn hold(g: &mut Globals) {
    use std::io::Write;
    let control = CONTROL.load(Ordering::Relaxed);
    let Some(kept) = Kept::of(g) else {
        return;
    };
    let _ = std::io::stdout().flush();
    let handler = terminated as extern "C" fn(libc::c_int);
    on_term(handler as libc::sighandler_t);
    let mut first = true;
    loop {
        match fork() {
            Some((0, _)) => {
                on_term(libc::SIG_DFL);
                // SAFETY: this pass's copy.
                unsafe { libc::close(control) };
                if !first {
                    system::refresh_disk_dirs();
                    if !kept.put_back() {
                        // (the host starts over)
                        super::server::say(&format!("\n{HEARTBEAT}{REFUSED}"));
                        std::process::exit(1);
                    }
                }
                return;
            }
            Some((pid, alive)) => {
                let code = wait(pid, alive, control);
                let code = code.map_or("-".into(), |c| c.to_string());
                // (after whatever an external command wrote last)
                super::server::say(&format!("\n{HEARTBEAT}{END}{code}"));
            }
            None if first => {
                on_term(libc::SIG_DFL);
                return;
            }
            None => super::server::say(&format!("\n{HEARTBEAT}{REFUSED}")),
        }
        first = false;
        loop {
            let mut b = 0u8;
            // SAFETY: one byte into `b`.
            match unsafe { libc::read(control, (&raw mut b).cast(), 1) } {
                1 if b == AGAIN => {
                    if kept.still() {
                        break;
                    }
                    super::server::say(&format!("\n{HEARTBEAT}{REFUSED}"));
                }
                n if n < 0
                    && std::io::Error::last_os_error().kind()
                        == std::io::ErrorKind::Interrupted => {}
                // SAFETY: nothing of the run is the holder's to end.
                _ => unsafe { libc::_exit(0) },
            }
        }
    }
}

/// `fork`: in the holder the pass's process and a descriptor that ends when
/// it does, and in the pass 0. `SIGTERM` waits until [`PASS`] is known.
fn fork() -> Option<(libc::pid_t, RawFd)> {
    // SAFETY: the engine is one thread, so the child has all of the process.
    unsafe {
        let mut ends = [0; 2];
        if libc::pipe(ends.as_mut_ptr()) != 0 {
            return None;
        }
        for e in ends {
            libc::fcntl(e, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        let (mut term, mut old) = (std::mem::zeroed(), std::mem::zeroed());
        libc::sigemptyset(&mut term);
        libc::sigaddset(&mut term, libc::SIGTERM);
        libc::sigprocmask(libc::SIG_BLOCK, &term, &mut old);
        let pid = libc::fork();
        PASS.store(pid.max(0), Ordering::Relaxed);
        libc::close(ends[usize::from(pid != 0)]);
        if pid == 0 {
            on_term(libc::SIG_DFL);
        } else if pid < 0 {
            libc::close(ends[0]);
        }
        libc::sigprocmask(libc::SIG_SETMASK, &old, std::ptr::null_mut());
        // (the pass keeps its end open until it ends)
        (pid >= 0).then_some((pid, ends[0]))
    }
}

/// Wait for the pass `pid`; its exit code. The host's end meanwhile ends
/// both.
fn wait(pid: libc::pid_t, alive: RawFd, control: RawFd) -> Option<i32> {
    // SAFETY: this process's descriptors and its child, waited for once.
    unsafe {
        let mut of = [alive, control].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        loop {
            let n = libc::poll(of.as_mut_ptr(), 2, -1);
            if n > 0 && of[0].revents == 0 {
                terminated(0);
            }
            if n > 0 {
                break;
            }
        }
        libc::close(alive);
        let mut st = 0;
        while libc::waitpid(pid, &mut st, 0) < 0 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return None;
            }
        }
        PASS.store(0, Ordering::Relaxed);
        libc::WIFEXITED(st).then(|| libc::WEXITSTATUS(st))
    }
}
