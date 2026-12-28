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
//!
//! Where macOS will not contain it, biber does not run, and the tool's
//! message says so: it never runs uncontained instead.

use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

const SANDBOX: &str = "/usr/bin/sandbox-exec";

/// What a run says that macOS refused to contain.
const REFUSED: &str = "macOS did not let FlashTeX limit which files biber may write, \
     so biber was not run and the bibliography is not updated";

/// `sandbox-exec`'s exit code when the system refuses the limits (biber's
/// own are 0, 1 and 2).
const REFUSED_CODE: i32 = 71;

/// The result of a contained run that ended with `code`: why biber did not
/// start, when it did not.
pub fn refused(code: Option<i32>) -> Option<&'static str> {
    (cfg!(target_os = "macos") && code == Some(REFUSED_CODE)).then_some(REFUSED)
}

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
    /// files. Elsewhere than on macOS, `prog` as it is. The error is why it
    /// cannot run, for the user.
    pub fn biber(prog: &Path, writes: &[PathBuf], temp: &Path) -> Result<Contained, String> {
        Contained::biber_with(Path::new(SANDBOX), prog, writes, temp)
    }

    fn biber_with(
        sandbox: &Path,
        prog: &Path,
        writes: &[PathBuf],
        temp: &Path,
    ) -> Result<Contained, String> {
        let mut c = Contained {
            program: prog.to_path_buf(),
            args: vec![],
            env: vec![],
        };
        if !cfg!(target_os = "macos") {
            return Ok(c);
        }
        if !sandbox.is_file() {
            return Err(REFUSED.into());
        }
        let unpacked = real(&std::env::temp_dir());
        unpack(prog, &unpacked)?;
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
        c.program = sandbox.into();
        Ok(c)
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

/// Have biber unpack itself below `dir`, unless it has: `biber --version`,
/// which reads no document. (A `prog` that is not packed, a user's script in
/// front of biber, gets the same chance; whether it runs is the run's to say.)
fn unpack(prog: &Path, dir: &Path) -> Result<(), String> {
    // (one at a time; what `prog` names its copy is read once)
    static NAME: Mutex<Option<(PathBuf, Option<String>)>> = Mutex::new(None);
    let mut name = NAME.lock().unwrap_or_else(|e| e.into_inner());
    if name.as_ref().is_none_or(|(p, _)| p != prog) {
        *name = Some((prog.to_path_buf(), cache_name(prog)));
    }
    let packed = name.as_ref().and_then(|(_, n)| n.as_deref());
    if packed.is_some_and(|n| is_unpacked(dir, n)) {
        return Ok(());
    }
    let mut c = Command::new(prog);
    c.arg("--version")
        .current_dir("/")
        .env("PAR_GLOBAL_TMPDIR", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let why = match super::external::run_with_timeout(&mut c, Duration::from_secs(120)) {
        Ok(Some(0)) => return Ok(()),
        Ok(Some(c)) => format!("exit code {c}"),
        Ok(None) => "stopped after 120 s".into(),
        Err(e) => e,
    };
    if packed.is_none() {
        return Ok(());
    }
    Err(format!(
        "biber could not start: it unpacks itself into {} first, and that failed ({why})",
        dir.display()
    ))
}

/// The directory name of `prog`'s unpacked copy, `cache-HASH`: a packed
/// program ends with `HASH`, `\0CACHE`, an offset and `\nPAR.pm\n` (then its
/// code signature). `None` for another program.
fn cache_name(prog: &Path) -> Option<String> {
    let mut f = std::fs::File::open(prog).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(1 << 20))).ok()?;
    let mut tail = vec![];
    f.take(1 << 20).read_to_end(&mut tail).ok()?;
    let end = tail.windows(8).rposition(|w| w == b"\nPAR.pm\n")?;
    let hash = tail[..end.checked_sub(4)?].strip_suffix(b"\0CACHE")?;
    let hash = &hash[hash.len().checked_sub(40)?..];
    let hex = hash.iter().all(u8::is_ascii_hexdigit);
    hex.then(|| format!("cache-{}", String::from_utf8_lossy(hash)))
}

/// Whether the copy `name` is whole below `dir` (`par-USER/NAME`): PAR
/// writes its canary file last, and unpacks again when a cleanup of the
/// temporary directory has taken it.
fn is_unpacked(dir: &Path, name: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        e.file_name().to_string_lossy().starts_with("par-")
            && e.path().join(name).join("_CANARY_.txt").is_file()
    })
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
        let c = Contained::biber(&prog, &[out.join("job.bbl")], &scratch).unwrap();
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

    /// biber does not run where it cannot be contained: no `sandbox-exec`,
    /// one the system refuses, or no unpacked copy. The program would have
    /// left `ran`.
    #[test]
    fn a_program_that_cannot_be_contained_does_not_run() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("ftx-refuse-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let script = |name: &str, text: &str| {
            let p = base.join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{text}\n")).unwrap();
            std::fs::set_permissions(&p, PermissionsExt::from_mode(0o755)).unwrap();
            p
        };
        let run = "[ \"$1\" = --version ] || echo ran > \"$1\"";
        let prog = script("biber", run);
        let none = Contained::biber_with(&base.join("none"), &prog, &[], &base);
        assert_eq!(none.err().as_deref(), Some(REFUSED));

        // Inside a sandbox that allows no other, as in a sandboxed app.
        let ran = base.join("ran");
        let c = Contained::biber(&prog, &[], &base).unwrap();
        let s = Command::new(SANDBOX)
            .args([
                "-p",
                "(version 1)(deny default)(allow file*)(allow process*)",
            ])
            .arg(&c.program)
            .args(&c.args)
            .arg(&ran)
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(refused(s.code()), Some(REFUSED), "{s}");
        assert!(!ran.exists());
        assert_eq!(refused(Some(2)), None);

        // (the end of a packed program)
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let broken = script("broken", &format!("exit 3\n{hash}\0CACHE\0\0\0\0\nPAR.pm"));
        assert_eq!(cache_name(&broken), Some(format!("cache-{hash}")));
        let e = Contained::biber(&broken, &[], &base).err().unwrap();
        assert!(
            e.contains("could not start") && e.contains("exit code 3"),
            "{e}"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }
}
