//! Record and replay of `latexminted` runs under `\write18` (DESIGN.md
//! §4.5).
//!
//! minted 3 runs `latexminted config` at a document's first `minted` block
//! and `latexminted cleanconfig` right after it, each a Python process of
//! about 200 ms. An edit before that block restarts the run before both
//! commands, which then run again on exactly the same inputs. This module
//! keeps what such a run did, by the state of everything it reads
//! ([`State`]), and when a later run of the same command finds that state
//! again it puts back what the first one left instead of starting Python:
//! the files it wrote and removed, its terminal output and its exit status.
//! A run whose state was never seen runs live, and is recorded.
//!
//! Only the subcommands whose whole input is known are kept ([`KEPT`]).
//! latexminted 0.7.0 (TeX Live 2026, `scripts/minted/`), by its source:
//!
//! * `config` reads `_<md5>.data.minted` from the TeX output roots (the
//!   working directory or `TEXMF_OUTPUT_DIRECTORY`, then `TEXMFOUTPUT`),
//!   removes every `_<md5>.<role>.minted` and `_<md5>_<n>.data.minted` in
//!   the roots (`clean_initial_temp`), and writes `_<md5>.config.minted`
//!   (and `_<md5>.message.minted` or `_<md5>.errlog.minted` on an error)
//!   in the first root it may write. What it writes is its own version,
//!   the command line's timestamp and the data file's timestamp, minted
//!   version and cache directory.
//! * `cleanconfig` and `cleantemp` remove `_<md5>.<role>.minted` files in
//!   the roots.
//! * All of them read the environment, `kpsewhich`'s answers for
//!   `TEXMFOUTPUT`, `TEXMFHOME`, `openout_any` and the like (texmf.cnf,
//!   which the engine reads once per process too), and the
//!   `.latexminted_config` files: `$XDG_CONFIG_HOME/latexminted/` (or
//!   `~/.config/latexminted/`), `~`, `TEXMFHOME` and the working directory.
//!   No clock: the timestamp is the command line's.
//!
//! So the state is: the command line, the working directory, the whole
//! environment, the user ids, each root (resolved, with its owner and
//! mode) and every `*.minted` file directly in it with its bytes, each
//! `.latexminted_config` (its bytes, or none), and the program itself (the
//! `latexminted` the shell finds on `PATH`, the directory of its wheels,
//! and the interpreter its `#!` line names, by their stat signatures). A
//! live run that changes anything else directly in a root (a file, a
//! directory such as minted's cache, `_minted`) or that exits non-zero is
//! not recorded. `highlight`, `styledef`, `clean` and `batch`, which read
//! the cache directory, lexers and styles, always run live (in the host, in
//! a process kept ready: `crate::latexminted`), as does any command line
//! with `--debug`, shell syntax or a word that needs quoting.
//!
//! The command stays an external effect (`system::record_effect`): only the
//! process is saved. A restart after it is allowed only while what it read
//! is the same (`system::stale_command_before`). The files
//! a replay removes are noted as the command's doing by the caller as a
//! live run's are (`system::note_changed_by_command`), and its scratch
//! files are new to the directory listing taken before the run's first
//! command (`system::ReadLog::scratch`) as a live run's are.
//!
//! `FLASHTEX_SHELL_REPLAY=off` runs every command live.

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The `latexminted` subcommands kept: those that read no cache directory,
/// lexer or style.
pub const KEPT: &[&str] = &["config", "cleanconfig", "cleantemp"];

/// How many runs are kept (the least recently used goes first).
const RECORDS_MAX: usize = 64;

/// What a live run did.
#[derive(Debug)]
struct Record {
    status: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    /// Each `*.minted` file in a root it changed, and what it left there:
    /// `None` removed. Writes first, then removals.
    changes: Vec<(PathBuf, Option<Vec<u8>>)>,
}

static RECORDS: Mutex<Vec<([u64; 2], Arc<Record>)>> = Mutex::new(Vec::new());

/// Counts of the commands replayed and run live by this process, for
/// tests and measurements.
static REPLAYED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LIVE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// (replayed, run live and recorded) so far in this process.
pub fn counts() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (REPLAYED.load(Relaxed), LIVE.load(Relaxed))
}

/// The exit status of `cmd` run through the shell (`system::runsystem`'s
/// `system(3)`), or `-1` where it was killed, `127` where it could not be
/// started; a kept `latexminted` run is replayed from its record when its
/// state repeats.
pub fn shell_status(cmd: &[u8]) -> i32 {
    #[cfg(unix)]
    if enabled() {
        if let Some(md5) = parse(cmd) {
            if let Some(state) = State::now(cmd, &md5) {
                let status = replay_or_record(cmd, &md5, state);
                crate::latexminted::prepare();
                return status;
            }
        } else if let Some(status) = crate::latexminted::status(cmd) {
            return status;
        }
    }
    live_status(crate::os::shell_command(cmd))
}

/// The exit status, as [`shell_status`] gives it, of `cmd` run in `dir`.
pub(crate) fn status_in(cmd: &[u8], dir: &std::path::Path) -> i32 {
    let mut c = crate::os::shell_command(cmd);
    c.current_dir(dir);
    live_status(c)
}

fn live_status(mut c: std::process::Command) -> i32 {
    c.status().map(|s| s.code().unwrap_or(-1)).unwrap_or(127)
}

fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_SHELL_REPLAY").as_deref() != Ok("off"))
}

/// Whether what `cmd` reads is known ([`inputs_key`]): a kept `latexminted`
/// command line ([`KEPT`]) or a question to kpsewhich ([`asked_variable`]).
pub fn kept(cmd: &[u8]) -> bool {
    parse(cmd).is_some() || asked_variable(cmd).is_some()
}

/// The variable `kpsewhich -var-value=NAME` asks for (hardwrap.sty pipes
/// `max_print_line` in, so every tufte-latex document does). It reads the
/// environment and texmf.cnf, which the engine reads once per process, and
/// writes nothing.
pub fn asked_variable(cmd: &[u8]) -> Option<&str> {
    let arg = cmd.strip_prefix(b"kpsewhich ")?;
    let arg = match arg {
        [b'\'', inner @ .., b'\''] => inner,
        _ => arg,
    };
    let name = arg
        .strip_prefix(b"--var-value=")
        .or_else(|| arg.strip_prefix(b"-var-value="))?;
    let plain = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
    (!name.is_empty() && name.iter().all(plain))
        .then(|| std::str::from_utf8(name).ok())
        .flatten()
}

/// What a kept command line reads that the run does not write before it, as
/// it is now (`None`: not a kept command, or some of it cannot be known).
/// For kpsewhich's [`asked_variable`], where it finds texmf.cnf and the
/// variable's value. For `latexminted`: its state ([`State`]) without the `*.minted` files,
/// but for `config`'s data file where `own` (the run opened it for output
/// before the command) does not take it. The others are not read: `config`
/// removes them, and `cleanconfig` and `cleantemp` only remove. A restore
/// past such a command keeps what it did while this is the same
/// (`system::stale_command_before`).
pub fn inputs_key(cmd: &[u8], own: &dyn Fn(&Path) -> bool) -> Option<[u64; 2]> {
    if let Some(name) = asked_variable(cmd) {
        let env = |n: &str| std::env::var_os(n);
        let all = [
            env("PATH"),
            env("TEXMFCNF"),
            env(name),
            env(&format!("{name}_kpsewhich")),
            crate::system::texmf_var(name).map(Into::into),
        ];
        return Some(crate::persist::hash128(format!("{all:?}").as_bytes()));
    }
    #[cfg(unix)]
    {
        let (sub, md5) = parse_sub(cmd)?;
        let data = (sub == "config").then(|| format!("_{md5}.data.minted"));
        State::now_with(cmd, &md5, Some((data.as_deref(), own))).map(|s| s.key)
    }
    #[cfg(not(unix))]
    {
        let _ = (cmd, own);
        None
    }
}

/// The `md5` argument of a kept `latexminted` command line, as minted 3
/// writes it (`latexminted <sub> --timestamp <t> <md5>`), plain or with
/// each word quoted by the restricted shell (`'...'`); `None` for anything
/// else.
fn parse(cmd: &[u8]) -> Option<String> {
    parse_sub(cmd).map(|(_, md5)| md5)
}

/// [`parse`], with the subcommand.
fn parse_sub(cmd: &[u8]) -> Option<(String, String)> {
    match words(cmd)?.as_slice() {
        ["latexminted", sub, "--timestamp", _, md5]
            if KEPT.contains(sub) && !md5.starts_with('-') =>
        {
            Some((sub.to_string(), md5.to_string()))
        }
        _ => None,
    }
}

/// The words of a command line of plain words, each as it is or quoted by
/// the restricted shell (`'...'`); `None` where a word holds anything the
/// shell might read otherwise.
pub(crate) fn words(cmd: &[u8]) -> Option<Vec<&str>> {
    let safe = |w: &[u8]| {
        !w.is_empty()
            && w.iter()
                .all(|c| c.is_ascii_alphanumeric() || b"_.+-".contains(c))
    };
    let mut words = vec![];
    for w in cmd.split(|&c| c == b' ').filter(|w| !w.is_empty()) {
        let w = match w {
            [b'\'', inner @ .., b'\''] => inner,
            _ => w,
        };
        if !safe(w) {
            return None;
        }
        words.push(std::str::from_utf8(w).ok()?);
    }
    Some(words)
}

/// The `latexminted` the shell would run now.
#[cfg(unix)]
pub(crate) struct Program {
    /// Everything a run of it reads before its command's own files: a
    /// [`State::key`] of no command line and no `*.minted` file.
    pub key: [u64; 2],
    pub path: PathBuf,
    /// What its `#!` line names, as found on `PATH`.
    pub interpreter: Option<PathBuf>,
}

#[cfg(unix)]
pub(crate) fn program_now() -> Option<Program> {
    State::now_with(b"", "", Some((None, &|_| false))).map(|s| s.program)
}

/// Everything a kept run reads, as it is now: [`State::key`] names it.
#[cfg(unix)]
struct State {
    key: [u64; 2],
    /// The roots, resolved.
    roots: Vec<PathBuf>,
    /// Each `*.minted` file directly in a root, and its bytes.
    files: Vec<(PathBuf, Vec<u8>)>,
    program: Program,
}

#[cfg(unix)]
impl State {
    /// `None` where some part of it cannot be known (then the command runs
    /// live, unrecorded).
    fn now(cmd: &[u8], md5: &str) -> Option<State> {
        Self::now_with(cmd, md5, None)
    }

    /// [`State::now`]; with `inputs` (`inputs_key`), of the `*.minted`
    /// files only the data file it names, unless its predicate takes it.
    #[allow(clippy::type_complexity)]
    fn now_with(
        cmd: &[u8],
        md5: &str,
        inputs: Option<(Option<&str>, &dyn Fn(&Path) -> bool)>,
    ) -> Option<State> {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::MetadataExt;
        let mut k: Vec<u8> = b"latexminted 0\0".to_vec();
        let put = |k: &mut Vec<u8>, b: &[u8]| {
            k.extend_from_slice(&(b.len() as u64).to_le_bytes());
            k.extend_from_slice(b);
        };
        put(&mut k, cmd);
        put(&mut k, md5.as_bytes());
        let cwd = std::env::current_dir().ok()?.canonicalize().ok()?;
        put(&mut k, cwd.as_os_str().as_bytes());
        // the environment, whole (a shell startup file it names, or a
        // shell function it holds: not kept)
        let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = std::env::vars_os().collect();
        env.sort();
        for (n, v) in &env {
            if n == "BASH_ENV" || n == "ENV" || n.as_bytes().starts_with(b"BASH_FUNC_") {
                return None;
            }
            put(&mut k, n.as_bytes());
            put(&mut k, v.as_bytes());
        }
        // SAFETY: plain getters.
        let ids = unsafe {
            [
                libc::getuid(),
                libc::geteuid(),
                libc::getgid(),
                libc::getegid(),
            ]
        };
        for i in ids {
            k.extend_from_slice(&(i as u64).to_le_bytes());
        }
        let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
        // the roots: latexrestricted's `tex_roots` (the working directory,
        // `TEXMF_OUTPUT_DIRECTORY`, `TEXMFOUTPUT` from the environment or
        // texmf.cnf)
        let mut roots = vec![cwd.clone()];
        let texmfoutput = match var("TEXMFOUTPUT") {
            Some(v) => Some(v),
            None => crate::system::texmf_var("TEXMFOUTPUT").filter(|v| !v.is_empty()),
        };
        for r in [var("TEXMF_OUTPUT_DIRECTORY"), texmfoutput]
            .into_iter()
            .flatten()
        {
            let p = cwd.join(&r);
            match p.canonicalize() {
                Ok(c) => roots.push(c),
                // (a root that is not there: kept as named)
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => roots.push(p),
                Err(_) => return None,
            }
        }
        roots.sort();
        roots.dedup();
        let mut files = vec![];
        for r in &roots {
            put(&mut k, r.as_os_str().as_bytes());
            let m = match std::fs::metadata(r) {
                Ok(m) => Some(m),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => return None,
            };
            let Some(m) = m else {
                k.push(0);
                continue;
            };
            k.push(1);
            for x in [
                m.dev(),
                m.ino(),
                m.mode() as u64,
                m.uid() as u64,
                m.gid() as u64,
            ] {
                k.extend_from_slice(&x.to_le_bytes());
            }
            if let Some((data, own)) = inputs {
                if let Some(p) = data.map(|d| r.join(d)).filter(|p| !own(p)) {
                    put(&mut k, p.as_os_str().as_bytes());
                    match std::fs::read(&p) {
                        Ok(d) => {
                            k.push(1);
                            k.extend_from_slice(&u64_pair(crate::persist::hash128(&d)));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => k.push(0),
                        Err(_) => return None,
                    }
                }
                continue;
            }
            let mut here = minted_files(r)?;
            here.sort();
            for p in here {
                let d = std::fs::read(&p).ok()?;
                put(&mut k, p.as_os_str().as_bytes());
                k.extend_from_slice(&u64_pair(crate::persist::hash128(&d)));
                files.push((p, d));
            }
        }
        // the `.latexminted_config` files it may load
        let home = PathBuf::from(var("HOME")?);
        let xdg = match var("XDG_CONFIG_HOME") {
            Some(x) => PathBuf::from(x),
            None => home.join(".config"),
        };
        let texmfhome = crate::system::texmf_var("TEXMFHOME")?;
        if texmfhome.contains(['{', '}', ',', ';', ':', '!', '$']) {
            return None;
        }
        let texmfhome = match texmfhome.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                home.join(rest.trim_start_matches('/'))
            }
            Some(_) => return None,
            None => PathBuf::from(texmfhome),
        };
        for p in [
            xdg.join("latexminted"),
            home.clone(),
            cwd.join(&texmfhome),
            cwd.clone(),
        ] {
            let p = p.join(".latexminted_config");
            put(&mut k, p.as_os_str().as_bytes());
            match std::fs::read(&p) {
                Ok(d) => {
                    k.push(1);
                    // (where it really is decides whether it may be read)
                    put(&mut k, p.canonicalize().ok()?.as_os_str().as_bytes());
                    k.extend_from_slice(&u64_pair(crate::persist::hash128(&d)));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => k.push(0),
                Err(_) => return None,
            }
        }
        // the program: what the shell runs, its wheels, its interpreter
        let path = std::env::var_os("PATH")?;
        let prog = on_path(&path, "latexminted", &cwd)?;
        let real = prog.canonicalize().ok()?;
        put(&mut k, prog.as_os_str().as_bytes());
        put(&mut k, real.as_os_str().as_bytes());
        sig(&mut k, &real)?;
        let dir = real.parent()?;
        let mut sibs: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()?
            .map(|e| e.map(|e| e.path()))
            .collect::<Result<_, _>>()
            .ok()?;
        sibs.sort();
        for s in &sibs {
            put(&mut k, s.as_os_str().as_bytes());
            sig(&mut k, s)?;
        }
        let interp = interpreter(&real, &path, &cwd)?;
        if let Some(interp) = &interp {
            let ireal = interp.canonicalize().ok()?;
            put(&mut k, ireal.as_os_str().as_bytes());
            sig(&mut k, &ireal)?;
        }
        let key = crate::persist::hash128(&k);
        let program = Program {
            key,
            path: prog,
            interpreter: interp,
        };
        Some(State {
            key,
            roots,
            files,
            program,
        })
    }

    /// The `*.minted` files directly in the roots now, and their bytes.
    fn minted_now(&self) -> Option<Vec<(PathBuf, Vec<u8>)>> {
        let mut v = vec![];
        for r in &self.roots {
            if !r.exists() {
                continue;
            }
            for p in minted_files(r)? {
                v.push((p.clone(), std::fs::read(&p).ok()?));
            }
        }
        v.sort();
        Some(v)
    }

    /// Every other entry directly in a root (not a `*.minted` file, not a
    /// root itself), by its stat signature: what a kept run must leave as
    /// it was.
    fn others(&self) -> Option<Vec<(PathBuf, [u64; 6])>> {
        use std::os::unix::fs::MetadataExt;
        let mut v = vec![];
        for r in &self.roots {
            let Ok(rd) = std::fs::read_dir(r) else {
                if r.exists() {
                    return None;
                }
                continue;
            };
            for e in rd {
                let p = e.ok()?.path();
                if is_minted(&p) || self.roots.contains(&p) {
                    continue;
                }
                let m = std::fs::symlink_metadata(&p).ok()?;
                let s = [
                    m.dev(),
                    m.ino(),
                    m.mode() as u64,
                    m.size(),
                    m.mtime() as u64,
                    m.mtime_nsec() as u64,
                ];
                v.push((p, s));
            }
        }
        v.sort();
        Some(v)
    }
}

fn u64_pair(h: [u64; 2]) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&h[0].to_le_bytes());
    b[8..].copy_from_slice(&h[1].to_le_bytes());
    b
}

fn is_minted(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".minted"))
}

/// The `*.minted` entries directly in `dir`; `None` if one is not a
/// regular file (a link, a directory) or the directory cannot be listed.
#[cfg(unix)]
fn minted_files(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut v = vec![];
    for e in std::fs::read_dir(dir).ok()? {
        let e = e.ok()?;
        let p = e.path();
        if !is_minted(&p) {
            // (a name that is not UTF-8 might still end in `.minted`)
            e.file_name().to_str()?;
            continue;
        }
        if !std::fs::symlink_metadata(&p).ok()?.file_type().is_file() {
            return None;
        }
        v.push(p);
    }
    Some(v)
}

/// Add the stat signature of `p` (following links) to `k`.
#[cfg(unix)]
fn sig(k: &mut Vec<u8>, p: &Path) -> Option<()> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(p).ok()?;
    for x in [
        m.dev(),
        m.ino(),
        m.mode() as u64,
        m.size(),
        m.mtime() as u64,
        m.mtime_nsec() as u64,
        m.ctime() as u64,
        m.ctime_nsec() as u64,
    ] {
        k.extend_from_slice(&x.to_le_bytes());
    }
    Some(())
}

/// The executable file `name` the shell finds on `path` (an empty entry is
/// the working directory).
#[cfg(unix)]
fn on_path(path: &std::ffi::OsStr, name: &str, cwd: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    for d in std::env::split_paths(path) {
        let d = if d.as_os_str().is_empty() {
            cwd.to_path_buf()
        } else {
            cwd.join(d)
        };
        let p = d.join(name);
        if let Ok(m) = std::fs::metadata(&p) {
            if m.is_file() && m.permissions().mode() & 0o111 != 0 {
                return Some(p);
            }
        }
    }
    None
}

/// The interpreter the `#!` line of `prog` names (`/usr/bin/env NAME`: the
/// `NAME` on `path`): `Some(None)` for a program with no `#!` line, `None`
/// where it cannot be told.
#[cfg(unix)]
fn interpreter(prog: &Path, path: &std::ffi::OsStr, cwd: &Path) -> Option<Option<PathBuf>> {
    use std::io::Read;
    let mut head = [0u8; 256];
    let mut f = std::fs::File::open(prog).ok()?;
    let n = f.read(&mut head).ok()?;
    let head = &head[..n];
    let Some(line) = head.strip_prefix(b"#!") else {
        return Some(None);
    };
    let line = std::str::from_utf8(&line[..line.iter().position(|&c| c == b'\n')?]).ok()?;
    let mut words = line.split_ascii_whitespace();
    let first = words.next()?;
    if first == "/usr/bin/env" {
        let name = words.next()?;
        if name.starts_with('-') || words.next().is_some() {
            return None;
        }
        return Some(Some(on_path(path, name, cwd)?));
    }
    Some(Some(PathBuf::from(first)))
}

#[cfg(unix)]
fn find(key: [u64; 2]) -> Option<Arc<Record>> {
    let mut r = RECORDS.lock().unwrap();
    let i = r.iter().position(|(k, _)| *k == key)?;
    // (the newest last)
    let e = r.remove(i);
    let rec = e.1.clone();
    r.push(e);
    Some(rec)
}

#[cfg(unix)]
fn replay_or_record(cmd: &[u8], md5: &str, state: State) -> i32 {
    if let Some(rec) = find(state.key) {
        crate::system::file_trace(|| {
            format!(
                "replay {}: {} changes, status {}",
                String::from_utf8_lossy(cmd),
                rec.changes.len(),
                rec.status
            )
        });
        match replay(&rec) {
            Ok(()) => {
                REPLAYED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return rec.status;
            }
            Err(e) => {
                // (the writes come first: a failure leaves the files the
                // run removes, its inputs, in place; the live run below
                // makes what it makes of that)
                crate::system::file_trace(|| format!("replay failed: {e}"));
                return live_status(crate::os::shell_command(cmd));
            }
        }
    }
    record(cmd, md5, state)
}

/// Put back what a recorded run did: its files, its terminal output.
#[cfg(unix)]
fn replay(rec: &Record) -> Result<(), String> {
    use std::io::Write;
    for (p, d) in &rec.changes {
        if let Some(d) = d {
            std::fs::write(p, d).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    for (p, d) in &rec.changes {
        if d.is_none() {
            match std::fs::remove_file(p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", p.display())),
            }
        }
    }
    let _ = std::io::stdout().write_all(&rec.stdout);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(&rec.stderr);
    Ok(())
}

/// Whether `name` is one of the files a kept `latexminted` run on `md5`
/// may write or remove: `_<md5>.<role>.minted` (`command_clean`'s roles)
/// or `_<md5>_<n>.data.minted` (`--debug`'s data files, which `config`
/// removes).
fn own_file(name: &str, md5: &str) -> bool {
    const ROLES: &[&str] = &["config", "data", "errlog", "highlight", "message", "style"];
    let Some(rest) = name.strip_prefix('_').and_then(|r| r.strip_prefix(md5)) else {
        return false;
    };
    if let Some(role) = rest
        .strip_prefix('.')
        .and_then(|r| r.strip_suffix(".minted"))
    {
        return ROLES.contains(&role);
    }
    rest.strip_prefix('_')
        .and_then(|r| r.strip_suffix(".data.minted"))
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=100).contains(&n))
}

/// Run `cmd` live, its terminal output passed on, and keep what it did
/// when only its own `*.minted` files in the roots changed ([`own_file`])
/// and it exited 0. A change to another file (another document's
/// `_<md5>.*.minted` in a shared output directory, made by a job running
/// at the same time) is not this run's doing: such a run is not kept, or a
/// replay would write or remove the other job's file.
#[cfg(unix)]
fn record(cmd: &[u8], md5: &str, state: State) -> i32 {
    use std::io::Write;
    let others = state.others();
    let out = crate::os::shell_command(cmd)
        .stdin(std::process::Stdio::inherit())
        .output();
    let out = match out {
        Ok(o) => o,
        Err(_) => return 127,
    };
    let _ = std::io::stdout().write_all(&out.stdout);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(&out.stderr);
    let status = out.status.code().unwrap_or(-1);
    let after = state.minted_now();
    let kept = (|| {
        if status != 0 {
            return Err("it exited non-zero".to_string());
        }
        let others = others.ok_or("the roots could not be listed before")?;
        if state.others().as_ref() != Some(&others) {
            return Err("it changed something else in a root".into());
        }
        let after = after.ok_or("the roots could not be read after")?;
        let mut changes = vec![];
        for (p, d) in &after {
            if state.files.iter().all(|(q, e)| q != p || e != d) {
                changes.push((p.clone(), Some(d.clone())));
            }
        }
        for (p, _) in &state.files {
            if after.iter().all(|(q, _)| q != p) {
                changes.push((p.clone(), None));
            }
        }
        if let Some((p, _)) = changes.iter().find(|(p, _)| {
            !p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| own_file(n, md5))
        }) {
            return Err(format!("{} changed, not a file of its own", p.display()));
        }
        Ok(changes)
    })();
    match kept {
        Ok(changes) => {
            crate::system::file_trace(|| {
                format!(
                    "recorded {}: {} changes",
                    String::from_utf8_lossy(cmd),
                    changes.len()
                )
            });
            LIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut r = RECORDS.lock().unwrap();
            r.retain(|(k, _)| *k != state.key);
            if r.len() >= RECORDS_MAX {
                r.remove(0);
            }
            r.push((
                state.key,
                Arc::new(Record {
                    status,
                    stdout: out.stdout,
                    stderr: out.stderr,
                    changes,
                }),
            ));
        }
        Err(why) => {
            crate::system::file_trace(|| {
                format!("not recorded {}: {why}", String::from_utf8_lossy(cmd))
            });
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::{asked_variable, inputs_key, kept, own_file, parse};

    #[test]
    fn only_its_own_files_are_a_runs_doing() {
        for n in [
            "_abc.config.minted",
            "_abc.data.minted",
            "_abc.errlog.minted",
            "_abc.message.minted",
            "_abc_3.data.minted",
        ] {
            assert!(own_file(n, "abc"), "{n}");
        }
        for n in [
            "_abd.data.minted",
            "_abcd.data.minted",
            "_abc.index.minted",
            "abc.highlight.minted",
            "_abc_0.data.minted",
            "_abc_101.data.minted",
            "_abc_x.data.minted",
        ] {
            assert!(!own_file(n, "abc"), "{n}");
        }
    }

    /// hardwrap.sty's question, as written and as the restricted shell
    /// quotes it; no other kpsewhich line (a file lookup reads folders the
    /// run may change).
    #[test]
    fn a_question_for_a_texmf_variable_is_known() {
        for c in [
            &b"kpsewhich -var-value=max_print_line"[..],
            b"kpsewhich '-var-value=max_print_line'",
            b"kpsewhich --var-value=max_print_line",
        ] {
            assert_eq!(asked_variable(c), Some("max_print_line"));
            let key = inputs_key(c, &|_| false);
            assert!(kept(c) && key.is_some() && key == inputs_key(c, &|_| false));
        }
        for c in [
            &b"kpsewhich main.bib"[..],
            b"kpsewhich -var-value=",
            b"kpsewhich -var-value=A main.bib",
            b"kpsewhich -var-value=A;ls",
            b"kpsewhich -var-value=$(ls)",
        ] {
            assert!(!kept(c));
        }
    }

    #[test]
    fn only_the_kept_command_lines_are_taken() {
        let md5 = Some("0123abcd".to_string());
        assert_eq!(
            parse(b"latexminted config --timestamp 20261213 0123abcd"),
            md5
        );
        assert_eq!(
            parse(b"latexminted 'config' '--timestamp' '20261213' '0123abcd'"),
            md5
        );
        assert_eq!(
            parse(b"latexminted cleanconfig --timestamp 1 0123abcd"),
            md5
        );
        assert_eq!(parse(b"latexminted cleanconfig 0123abcd"), None);
        assert_eq!(parse(b"latexminted highlight --timestamp 1 0123abcd"), None);
        assert_eq!(
            parse(b"latexminted config --timestamp 1 --debug 0123abcd"),
            None
        );
        assert_eq!(
            parse(b"latexminted config --timestamp 1 0123abcd; rm x"),
            None
        );
        assert_eq!(parse(b"latexminted config --timestamp 1 $(x)"), None);
        assert_eq!(parse(b"latexminted\tconfig --timestamp 1 a"), None);
        assert_eq!(parse(b"/bin/latexminted config --timestamp 1 a"), None);
    }
}
