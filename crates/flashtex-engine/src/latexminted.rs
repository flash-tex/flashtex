//! A `latexminted` process kept ready while a document is edited.
//!
//! minted 3 runs `latexminted highlight` for a listing that changed and
//! `latexminted clean` at the end of that run, so every key typed in a
//! listing starts Python twice: about 300 ms each on a Mac, of which
//! starting it and its three questions to kpsewhich are all but 30 ms. The
//! host starts the same launcher once, lets it import what every command
//! imports and read its settings, and has a fork of it run each command
//! (`latexminted_ready.py`): the launcher's own code, from its first line,
//! with the same arguments, folder and environment.
//!
//! It gives a document nothing new to run. It is asked only from
//! `system::runsystem`, past the check that the user's shell setting lets
//! this command line run, and only for a line minted writes
//! ([`request`]); it is started only once such a line has run. What the
//! process read at its start (the environment, the folders, the
//! `.latexminted_config` files, the program and its interpreter:
//! [`crate::shellmemo::program_now`]) is compared before every request, and
//! another process takes its place when any of it changed. Only the
//! launcher TeX Live installs, with its wheels beside it, is kept ready;
//! any other `latexminted` runs as before.
//!
//! `FLASHTEX_SHELL_REPLAY=off` turns it off with the records.

use crate::shellmemo::Program;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

const READY: &str = include_str!("latexminted_ready.py");

/// The subcommands it runs. The others' runs are kept (`shellmemo::KEPT`).
const RUN: &[&str] = &["highlight", "styledef", "clean", "batch"];

static ON: AtomicBool = AtomicBool::new(false);
static PROCESS: Mutex<Option<Process>> = Mutex::new(None);

/// This process serves edits: keep a `latexminted` ready.
pub fn enable() {
    ON.store(true, Relaxed);
}

struct Process {
    /// `Program::key` when it was started.
    key: [u64; 2],
    child: Child,
    /// `None` once it failed: not started again for the same key.
    engine: Option<BufReader<UnixStream>>,
}

impl Drop for Process {
    fn drop(&mut self) {
        // (it only waits for requests, or is still starting)
        self.engine = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The words after `latexminted` of a line this module runs.
fn request(cmd: &[u8]) -> Option<String> {
    let words = crate::shellmemo::words(cmd)?;
    match words.as_slice() {
        ["latexminted", sub, "--timestamp", _, md5]
            if RUN.contains(sub) && !md5.starts_with('-') =>
        {
            Some(words[1..].join(" "))
        }
        _ => None,
    }
}

/// Run `cmd`, a command line the shell setting allows, in the ready
/// process: its exit status, or `None` to run it through the shell.
pub fn status(cmd: &[u8]) -> Option<i32> {
    if !ON.load(Relaxed) {
        return None;
    }
    let line = request(cmd)?;
    let mut process = PROCESS.lock().unwrap();
    start(&mut process)?;
    let p = process.as_mut()?;
    let answer = p.engine.as_mut().and_then(|engine| {
        engine.get_mut().write_all(line.as_bytes()).ok()?;
        engine.get_mut().write_all(b"\n").ok()?;
        let mut a = String::new();
        engine.read_line(&mut a).ok()?;
        a.trim().parse().ok()
    });
    if answer.is_none() {
        p.engine = None;
    }
    crate::system::file_trace(|| format!("ready latexminted: {line}: {answer:?}"));
    answer
}

/// A `latexminted` command has run: have the process ready for the next.
pub fn prepare() {
    if ON.load(Relaxed) {
        start(&mut PROCESS.lock().unwrap());
    }
}

/// `process` is one for the program as it is now (`None`: it cannot be).
fn start(process: &mut Option<Process>) -> Option<()> {
    let program = crate::shellmemo::program_now()?;
    if process.as_ref().is_some_and(|p| p.key == program.key) {
        return Some(());
    }
    *process = None;
    let interpreter = python(&program)?;
    let (ours, its) = UnixStream::pair().ok()?;
    let child = Command::new(interpreter)
        .arg("-c")
        .arg(READY)
        .arg(&program.path)
        .stdin(Stdio::from(std::os::fd::OwnedFd::from(its)))
        .spawn()
        .ok()?;
    *process = Some(Process {
        key: program.key,
        child,
        engine: Some(BufReader::new(ours)),
    });
    Some(())
}

/// The interpreter of TeX Live's own launcher (`latexminted.py` with its
/// wheels beside it); `None` for any other program.
fn python(program: &Program) -> Option<&std::path::Path> {
    let real = program.path.canonicalize().ok()?;
    let wheel = |e: std::fs::DirEntry| {
        let n = e.file_name();
        n.to_str()
            .is_some_and(|n| n.starts_with("latexminted-") && n.ends_with(".whl"))
    };
    let ours = real.file_name()? == "latexminted.py"
        && std::fs::read_dir(real.parent()?).ok()?.flatten().any(wheel);
    let interpreter = program.interpreter.as_deref()?;
    let named = interpreter.file_name()?.to_str()?.starts_with("python");
    (ours && named).then_some(interpreter)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_lines_minted_writes_are_run() {
        let r = |c: &str| super::request(c.as_bytes());
        assert_eq!(
            r("latexminted  highlight  --timestamp 1  AB ").as_deref(),
            Some("highlight --timestamp 1 AB")
        );
        assert!(r("latexminted 'clean' '--timestamp' '1' 'AB'").is_some());
        for other in [
            "latexminted highlight --timestamp 1 --debug AB",
            "latexminted highlight --timestamp 1 AB; id",
            "latexminted highlight --timestamp 1 $(id)",
            "latexminted highlight --timestamp 1 -h",
            "latexminted config --timestamp 1 AB",
            "./latexminted highlight --timestamp 1 AB",
            "python3 highlight --timestamp 1 AB",
        ] {
            assert_eq!(r(other), None, "{other}");
        }
    }
}
