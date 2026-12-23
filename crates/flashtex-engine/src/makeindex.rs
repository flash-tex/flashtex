//! makeindex in-process (lane COLD-SPEED, Commander ruling 2026-10-04):
//! TeX Live 2026's makeindex ported to Rust (`crates/makeindex`, under the
//! MakeIndex Distribution Notice, linked here; DESIGN.md §3), run instead of
//! the user's TeX Live binary where the engine would start one:
//!
//! * restricted `\write18` (`system::runsystem`, DESIGN.md §4.5): a command
//!   texmfmp.c's `shell_cmd_is_allowed` passed whose program is `makeindex`
//!   (imakeidx, `\makeindex` with `[makeindex]`); the arguments are the
//!   words `/bin/sh -c` would make of the re-quoted command;
//! * the host's external tools (`host::external`, DESIGN.md §5.5): latexmk's
//!   makeindex rule.
//!
//! The port runs with the process's standard streams and working directory,
//! as the child would, and finds style files with the engine's own kpathsea
//! (`kpse_find_file(name, kpse_ist_format, 1)`), so neither needs a TeX Live
//! binary (DESIGN.md §4.4). `FLASHTEX_MAKEINDEX=external` restores the child
//! process (A/B measurement). The run stays an external effect and an L3
//! barrier exactly as before (`system::runsystem` records it first).

use crate::resolver::Format;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Whether makeindex runs in-process (the default) or as TeX Live's
/// program (`FLASHTEX_MAKEINDEX=external`).
pub fn in_process() -> bool {
    std::env::var("FLASHTEX_MAKEINDEX").map_or(true, |v| v != "external")
}

/// The arguments of `cmd` after the program name, if `cmd` runs makeindex
/// and nothing else: the words `/bin/sh -c cmd` would pass it
/// ([`crate::os::tool_command_args`]).
pub fn command_args(cmd: &[u8], restricted: bool) -> Option<Vec<Vec<u8>>> {
    crate::os::tool_command_args(cmd, restricted, b"makeindex")
}

/// The port's view of the engine: the process's streams, a directory for
/// relative names, and kpathsea through `find`.
pub struct EngineHost<'a> {
    pub cwd: Option<PathBuf>,
    /// The output directory a `\write18` run's files are kept in, over the
    /// working directory ([`crate::system::own_output_directory`]):
    /// relative names are read there first, then in the working directory,
    /// and written there. `None`: relative names are the working
    /// directory's only, as the C program has them.
    pub over: Option<PathBuf>,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
    pub stdin: Option<Vec<u8>>,
}

thread_local! {
    /// What a `\write18` run of makeindex reads and writes, while
    /// [`run_in_process_memo`] runs it (`system::ToolMemo`); `None` once
    /// something the result depends on cannot be kept (standard input, a
    /// refused read).
    static MEMO: std::cell::RefCell<Option<Option<crate::system::ToolMemo>>> =
        const { std::cell::RefCell::new(None) };
}

/// `f` on the memo being made, if one is.
fn memo(f: impl FnOnce(&mut crate::system::ToolMemo)) {
    MEMO.with(|m| {
        if let Some(Some(t)) = m.borrow_mut().as_mut() {
            f(t)
        }
    })
}

/// The memo being made cannot stand for the run.
fn memo_off() {
    MEMO.with(|m| {
        if let Some(t) = m.borrow_mut().as_mut() {
            *t = None;
        }
    })
}

thread_local! {
    /// The style file `find_ist` last answered with: the one name
    /// `in_name_ok` takes as a search result (allowed in a TeX tree) rather
    /// than as a name the document gave.
    static FOUND_STYLE: std::cell::RefCell<Option<Vec<u8>>> =
        const { std::cell::RefCell::new(None) };
}

impl flashtex_makeindex::Host for EngineHost<'_> {
    fn find_ist(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        // Confined reads: the style's name obeys the name rule (no absolute
        // name, `~`, `$` or `..`), as `\input`'s does.
        let found = if crate::system::input_name_confined_ok(&String::from_utf8_lossy(name)) {
            self.find_ist_inner(name)
        } else {
            None
        };
        FOUND_STYLE.with(|f| *f.borrow_mut() = found.clone());
        memo(|t| t.lookups.push((name.to_vec(), found.clone())));
        found
    }
    fn in_name_ok(&mut self, name: &[u8]) -> bool {
        let name = String::from_utf8_lossy(name).into_owned();
        // Confined reads (FLASHTEX_CONFINE_READS, Live Share): the file, a
        // relative name in the tool's directory or a style kpathsea found,
        // must pass the engine's own confinement (system::tool_read_ok).
        let path = self.read_path(name.as_bytes());
        let searched = FOUND_STYLE.with(|f| f.borrow().as_deref() == Some(name.as_bytes()));
        let ok = crate::system::tool_read_ok(&name, &path, searched, self.cwd.as_deref())
            && crate::system::with_resolver(|r| r.name_ok_silent(&name, false));
        if !ok {
            // (a refusal may turn on where the name leads: no memo)
            memo_off();
        }
        ok
    }
    fn out_name_ok(&mut self, name: &[u8]) -> bool {
        let n = String::from_utf8_lossy(name).into_owned();
        let (ok, choice) = crate::system::with_resolver(|r| {
            let ok = r.name_ok_silent(&n, true);
            (
                ok,
                if ok {
                    None
                } else {
                    r.config_var("openout_any")
                },
            )
        });
        if !ok {
            memo_off();
            let choice = choice.unwrap_or_else(|| "p".into());
            let m = flashtex_makeindex::not_writing_message(name, choice.as_bytes());
            let _ = self.stderr.write_all(&m);
        }
        ok
    }
    fn stdout(&mut self) -> &mut dyn Write {
        self.stdout
    }
    fn stderr(&mut self) -> &mut dyn Write {
        self.stderr
    }
    fn read_stdin(&mut self) -> Vec<u8> {
        memo_off();
        match self.stdin.take() {
            Some(d) => d,
            None => flashtex_makeindex::read_capped(std::io::stdin()).unwrap_or_default(),
        }
    }
    fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }
    fn read_path(&mut self, name: &[u8]) -> PathBuf {
        let here = flashtex_makeindex::host_path(self.cwd.as_deref(), name);
        if let Some(d) = self.over.as_deref().filter(|_| here.is_relative()) {
            let p = d.join(&here);
            if p.exists() {
                return p;
            }
            // (the answer rests on its absence there)
            memo(|t| t.access.push((crate::system::abs_key(&p), false)));
        }
        here
    }
    fn write_path(&mut self, name: &[u8]) -> PathBuf {
        let here = flashtex_makeindex::host_path(self.cwd.as_deref(), name);
        match self.over.as_deref() {
            Some(d) if here.is_relative() => d.join(here),
            _ => here,
        }
    }
    fn note_read(&mut self, path: &Path, read: Option<&Result<Vec<u8>, String>>) {
        // (`-p any` reads the transcript, which the engine is still
        // writing: what it holds then is no file the barrier test can
        // compare, so such a run keeps no memo)
        let transcript = path.extension().is_some_and(|e| e == "log");
        match read {
            _ if transcript => memo_off(),
            Some(Err(_)) => memo_off(),
            r => {
                let h = r.map(|d| crate::persist::hash128(d.as_ref().unwrap()));
                memo(|t| t.reads.push((crate::system::abs_key(path), h)));
            }
        }
    }
    fn note_access(&mut self, path: &Path, ok: bool) {
        memo(|t| t.access.push((crate::system::abs_key(path), ok)));
    }
    fn note_write(&mut self, path: &Path, _opened: bool) {
        // (what it holds is taken when the run ends: `run_in_process_memo`)
        memo(|t| t.writes.push((crate::system::abs_key(path), None)));
    }
}

impl EngineHost<'_> {
    /// `kpse_find_file(name, kpse_ist_format, 1)` as the child would see it.
    fn find_ist_inner(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        let name = String::from_utf8_lossy(name).into_owned();
        let found = match &self.cwd {
            // A directory of its own (the external-tools runner's scratch
            // directory): kpathsea's `.` is the process's, so look there
            // first, as kpathsea would in that directory.
            Some(d) => [name.clone(), format!("{name}.ist")]
                .into_iter()
                .find(|n| d.join(n).is_file())
                .map(|n| {
                    if Path::new(&n).is_absolute() {
                        PathBuf::from(n)
                    } else {
                        PathBuf::from(format!("./{n}"))
                    }
                })
                // (kpathsea's `.` is the process's directory, not `d`: an
                // answer relative to it is made absolute, or makeindex
                // would open it in `d`; a project's own `nomencl.ist`)
                .or_else(|| {
                    find_ist_kpathsea(&name).map(|p| match std::env::current_dir() {
                        Ok(c) if p.is_relative() => c.join(p),
                        _ => p,
                    })
                }),
            None => find_ist_over(self.over.as_deref(), &name),
        }?;
        Some(path_bytes(&found))
    }
}

/// What a `\write18` run's `find_ist` answers for `name` now (the
/// process's working directory, no directory of its own): the check of a
/// kept run's style lookups (`system::ToolMemo::lookups`).
pub fn find_ist_now(name: &[u8]) -> Option<Vec<u8>> {
    if !crate::system::input_name_confined_ok(&String::from_utf8_lossy(name)) {
        return None;
    }
    let over = crate::system::own_output_directory();
    find_ist_over(over.as_deref(), &String::from_utf8_lossy(name)).map(|p| path_bytes(&p))
}

/// [`find_ist_kpathsea`] with the output directory `over` the working
/// directory: a style the run wrote (`filecontents`) is there, where
/// kpathsea's `.` would have it had the run been made in the project's
/// directory, and has the name it would have there (`./x.ist`, which
/// `EngineHost::read_path` opens in `over`).
fn find_ist_over(over: Option<&Path>, name: &str) -> Option<PathBuf> {
    let over = over.filter(|_| Path::new(name).is_relative());
    over.and_then(|d| {
        // (kpathsea tries the format's suffix first)
        let suffixed = (!name.ends_with(".ist")).then(|| format!("{name}.ist"));
        suffixed
            .into_iter()
            .chain([name.to_string()])
            .find(|n| d.join(n).is_file())
            .map(|n| match n.starts_with("./") || n.starts_with("../") {
                true => PathBuf::from(n),
                false => PathBuf::from(format!("./{n}")),
            })
    })
    .or_else(|| find_ist_kpathsea(name))
}

/// `kpse_find_file(name, kpse_ist_format, 1)` with the engine's kpathsea.
fn find_ist_kpathsea(name: &str) -> Option<PathBuf> {
    crate::system::with_resolver(|r| r.find_ex(name, Format::Ist, true).0)
}

#[cfg(unix)]
fn path_bytes(p: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    p.as_os_str().as_bytes().to_vec()
}

#[cfg(not(unix))]
fn path_bytes(p: &Path) -> Vec<u8> {
    p.to_string_lossy().as_bytes().to_vec()
}

/// A `\write18` run of makeindex: [`run_in_process`], in a host with its
/// output directory over the working directory
/// ([`crate::system::own_output_directory`]), and what the run's result
/// depends on and leaves (`system::ToolMemo`): `None` where that cannot be
/// kept.
pub fn run_in_process_memo(args: &[Vec<u8>]) -> (i32, Option<crate::system::ToolMemo>) {
    MEMO.with(|m| *m.borrow_mut() = Some(Some(Default::default())));
    let status = run_streams(args, crate::system::own_output_directory());
    let mut t = MEMO.with(|m| m.borrow_mut().take()).flatten();
    // (a run the C program would not have ended: no memo)
    if status < 0 {
        t = None;
    }
    if let Some(t) = t.as_mut() {
        t.status = status;
        // each file written, as the run left it (a name written twice is
        // kept once, at its last)
        let mut seen = std::collections::HashSet::new();
        let mut writes = vec![];
        for (p, _) in t.writes.drain(..).rev() {
            if seen.insert(p.clone()) {
                let h = crate::system::disk_hash(&p);
                writes.push((p, h));
            }
        }
        writes.reverse();
        t.writes = writes;
    }
    (status, t)
}

/// Run makeindex with `cwd` as its directory (`None`: the process's), its
/// standard output and error both into `term`, as a child whose two streams
/// share one file (`2>&1`), and standard input empty: the port's status
/// ([`flashtex_makeindex::run`]). The host's external tools run it so
/// (`host::external`, `crate::makeglossaries`).
pub fn run_captured(cwd: Option<&Path>, args: &[Vec<u8>], term: &mut Vec<u8>) -> i32 {
    let shared = std::cell::RefCell::new(std::mem::take(term));
    struct Shared<'a>(&'a std::cell::RefCell<Vec<u8>>);
    impl Write for Shared<'_> {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (mut o, mut e) = (Shared(&shared), Shared(&shared));
    let mut host = EngineHost {
        cwd: cwd.map(Path::to_path_buf),
        over: None,
        stdout: &mut o,
        stderr: &mut e,
        stdin: Some(vec![]),
    };
    let status = flashtex_makeindex::run(args, &mut host);
    drop(host);
    *term = shared.into_inner();
    status
}

/// Run makeindex on the process's streams and working directory, as the
/// child of `\write18` would run: its exit status, or -1 where the C
/// program would have been killed or never ended (what the shell route
/// reports for a child killed by a signal).
pub fn run_in_process(args: &[Vec<u8>]) -> i32 {
    run_streams(args, None)
}

/// [`run_in_process`], with the output directory `over` the working
/// directory (`EngineHost::over`).
fn run_streams(args: &[Vec<u8>], over: Option<PathBuf>) -> i32 {
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    let mut host = EngineHost {
        cwd: None,
        over,
        stdout: &mut out,
        stderr: &mut err,
        stdin: None,
    };
    let status = flashtex_makeindex::run(args, &mut host);
    if status < 0 {
        -1
    } else {
        status
    }
}

#[cfg(test)]
mod tests {
    use super::command_args;

    fn w(v: &[&str]) -> Vec<Vec<u8>> {
        v.iter().map(|s| s.as_bytes().to_vec()).collect()
    }

    #[cfg(unix)]
    #[test]
    fn restricted_commands_split_as_sh_does() {
        // What texmfmp.c's shell_cmd_is_allowed makes of imakeidx's call.
        assert_eq!(
            command_args(
                b"makeindex '-s' 'x.ist' '-o' 'notation.ind' 'notation.idx'",
                true
            ),
            Some(w(&["-s", "x.ist", "-o", "notation.ind", "notation.idx"]))
        );
        // `--x="a b"` became `'--x=''a b'`: one word.
        assert_eq!(
            command_args(b"makeindex '--x=''a b' 'q'", true),
            Some(w(&["--x=a b", "q"]))
        );
        assert_eq!(command_args(b"makeindex", true), Some(vec![]));
        assert_eq!(command_args(b"bibtex 'x'", true), None);
        assert_eq!(command_args(b"makeindex2 'x'", true), None);
    }

    /// cmd.exe (texmfmp.c quotes with `"` on Windows): `%` expands even
    /// inside quotes, and `'` is no quote, so those go to the shell.
    #[cfg(windows)]
    #[test]
    fn windows_commands_split_as_cmd_does() {
        assert_eq!(
            command_args(b"makeindex \"-s\" \"x.ist\" \"main.idx\"", true),
            Some(w(&["-s", "x.ist", "main.idx"]))
        );
        assert_eq!(command_args(b"makeindex \"%TEMP%\\x.idx\"", true), None);
        assert_eq!(command_args(b"makeindex %TEMP%\\x.idx", false), None);
        assert_eq!(command_args(b"makeindex 'a b'", false), None);
        assert_eq!(command_args(b"makeindex \"a\\\" b\"", true), None);
    }

    #[test]
    fn unrestricted_commands_only_when_plain() {
        assert_eq!(
            command_args(b"makeindex -q main.idx", false),
            Some(w(&["-q", "main.idx"]))
        );
        #[cfg(unix)]
        assert_eq!(
            command_args(b"makeindex -s 'my style.ist' main", false),
            Some(w(&["-s", "my style.ist", "main"]))
        );
        for c in [
            &b"makeindex main.idx > log"[..],
            b"makeindex main.idx; rm x",
            b"makeindex $HOME/x.idx",
            b"makeindex *.idx",
            b"makeindex \"a b\"",
            b"makeindex ~/x.idx",
            b"/usr/bin/makeindex x.idx",
        ] {
            assert_eq!(
                command_args(c, false),
                None,
                "{}",
                String::from_utf8_lossy(c)
            );
        }
    }
}
