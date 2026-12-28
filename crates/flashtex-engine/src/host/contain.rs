//! biber, contained on macOS.
//!
//! biber takes instructions from the document: the `.bcf` is the document's
//! to write and the `.bib` files come with it. pdflatex's restricted shell
//! escape does not allow biber, and FlashTeX starts it without being asked,
//! so on macOS it runs under the system's `sandbox-exec`: it may read files
//! (as TeX may) and write its own outputs and scratch files, and nothing
//! else. No network, no other file, no link, no other program's services;
//! a program it starts is held to the same. Its output is the same bytes.
//!
//! biber is a packed program that unpacks itself into the temporary
//! directory the first time. That copy is what later runs execute, the
//! user's own included, so a contained run may not write it:
//! [`Contained::biber`] has it unpacked first by a run without a document.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

const SANDBOX: &str = "/usr/bin/sandbox-exec";

/// How long the unpacked copy is taken to be there (macOS clears old files
/// out of the temporary directory).
const UNPACKED_FOR: Duration = Duration::from_secs(3600);

/// A program line that runs biber: `program`, `args` (biber's own follow)
/// and the environment to add.
pub struct Contained {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(&'static str, OsString)>,
}

impl Contained {
    /// `prog` (biber) able to write only `writes` (files, or directories
    /// with what is in them) and `temp`, a directory for its temporary
    /// files. Elsewhere than on macOS, `prog` as it is.
    pub fn biber(prog: &Path, writes: &[PathBuf], temp: &Path) -> Contained {
        let mut c = Contained {
            program: prog.to_path_buf(),
            args: vec![],
            env: vec![],
        };
        if !cfg!(target_os = "macos") {
            return c;
        }
        let unpacked = real(&std::env::temp_dir());
        unpack(prog, &unpacked);
        let mut profile = String::from(
            "(version 1)(deny default)(allow file-read*)(allow sysctl-read)\
             (allow process-fork)(allow process-exec)(allow signal (target self))\
             (allow file-write* (literal \"/dev/null\"))\
             (allow file-write-data (literal (param \"UNPACKED\")))",
        );
        let mut param = |name: &str, path: &Path| {
            let mut p = OsString::from(format!("{name}="));
            p.push(real(path));
            c.args.extend(["-D".into(), p]);
        };
        // (biber's loader wants its directory writable, or looks for another)
        param("UNPACKED", &unpacked);
        for (i, w) in writes.iter().map(|w| &**w).chain([temp]).enumerate() {
            param(&format!("W{i}"), w);
            profile.push_str(&format!("(allow file-write* (subpath (param \"W{i}\")))"));
        }
        // (the run after this one writes these names: never through a link)
        profile.push_str("(deny file-write-create (vnode-type SYMLINK))");
        c.args
            .extend(["-p".into(), profile.into(), prog.as_os_str().to_owned()]);
        c.env = vec![
            ("PAR_GLOBAL_TMPDIR", unpacked.into()),
            ("TMPDIR", real(temp).into()),
        ];
        c.program = SANDBOX.into();
        c
    }
}

/// `p` with the links of its directory resolved, as the sandbox compares
/// names; its last component is kept, so a link there is not followed.
fn real(p: &Path) -> PathBuf {
    if p.is_dir() && !p.is_symlink() {
        return p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    }
    match (
        p.parent().and_then(|d| d.canonicalize().ok()),
        p.file_name(),
    ) {
        (Some(d), Some(n)) => d.join(n),
        _ => p.to_path_buf(),
    }
}

/// Have biber unpack itself below `dir`: `biber --version`, which reads no
/// document. A failure is the real run's to report.
fn unpack(prog: &Path, dir: &Path) {
    static DONE: Mutex<Option<(PathBuf, SystemTime)>> = Mutex::new(None);
    let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
    let fresh = |at: &SystemTime| at.elapsed().is_ok_and(|t| t < UNPACKED_FOR);
    if done.as_ref().is_some_and(|(p, at)| p == prog && fresh(at)) {
        return;
    }
    let mut c = Command::new(prog);
    c.arg("--version")
        .current_dir(dir)
        .env("PAR_GLOBAL_TMPDIR", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Ok(Some(0)) = super::external::run_with_timeout(&mut c, Duration::from_secs(120)) {
        *done = Some((prog.to_path_buf(), SystemTime::now()));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// A script in biber's place: it may write its scratch directory and
    /// the file named, and may not write beside them, make a link, or write
    /// the unpacked programs.
    #[test]
    fn a_contained_program_writes_only_what_it_is_given() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("ftx-contain-{}", std::process::id()));
        let (scratch, out) = (base.join("scratch"), base.join("out"));
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let prog = base.join("biber");
        std::fs::write(
            &prog,
            "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\ncd \"$1\"\n\
             echo ok > scratch/a; echo ok > out/job.bbl\n\
             echo no > out/other; echo no > beside; echo no > \"$PAR_GLOBAL_TMPDIR/$2\"\n\
             ln -s /etc/hosts scratch/link; ln biber scratch/hard\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&prog, PermissionsExt::from_mode(0o755)).unwrap();
        let c = Contained::biber(&prog, &[out.join("job.bbl")], &scratch);
        let name = format!("ftx-contain-{}-unpacked", std::process::id());
        let s = Command::new(&c.program)
            .args(&c.args)
            .arg(&base)
            .arg(&name)
            .envs(c.env.iter().map(|(k, v)| (k, v)))
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(s.success(), "{s}");
        let there = |p: &str| base.join(p).symlink_metadata().is_ok();
        assert!(there("scratch/a") && there("out/job.bbl"));
        for p in ["out/other", "beside", "scratch/link", "scratch/hard"] {
            assert!(!there(p), "{p} was made");
        }
        assert!(!std::env::temp_dir().join(&name).exists());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
