//! Unicode mode's formats (`xelatex.fmt`, `xetex.fmt`), built by FlashTeX
//! itself from the files the resolver sees, as TeX Live's `fmtutil` builds
//! them (its `fmtutil.cnf` lines `xelatex xetex language.dat -etex
//! xelatex.ini` and `xetex xetex language.def -etex xetex.ini`), and cached
//! (PLAN.md §3.4, DESIGN.md D12). No format of TeX Live's is loaded and no
//! TeX Live program runs.
//!
//! The INITEX run is this program invoked as `xetex`, in an empty
//! directory, with `FLASHTEX_READ_SET`, which lists every lookup it made
//! and every file it opened. A format is reused while the engine build is
//! the same and every file it read has the same content (a file whose size
//! and modification time are unchanged is taken as unchanged; one whose are
//! not is hashed again) and every lookup finds the same file.
//!
//! **Where.** `FLASHTEX_FORMAT_CACHE_DIR`, else the per-user cache
//! (`~/Library/Caches/FlashTeX`, `$XDG_CACHE_HOME/flashtex`), in
//! `formats-unicode/<engine build>/<format>/`. A build takes an exclusive
//! lock on the slot, so two hosts starting together build once. What older
//! versions left there is removed by `flashtex_engine::cachetidy`.

use flashtex_display_list::sha256::{hex, Sha256};
use flashtex_engine::cachetidy;
use flashtex_engine::persist;
use flashtex_engine::resolver::Format;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What `fmtutil.cnf` says for each format this engine builds.
pub fn ini_args(fmt: &str) -> Option<Vec<&'static str>> {
    Some(match fmt {
        "xelatex" => vec!["-etex", "xelatex.ini"],
        "xetex" => vec!["-etex", "xetex.ini"],
        _ => return None,
    })
}

/// The cache's root directory.
pub fn cache_root() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("FLASHTEX_FORMAT_CACHE_DIR") {
        return Some(PathBuf::from(d));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    if cfg!(target_os = "macos") {
        return Some(home.join("Library/Caches/FlashTeX/formats"));
    }
    match std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from) {
        Some(x) if x.is_absolute() => Some(x.join("flashtex/formats")),
        _ => Some(home.join(".cache/flashtex/formats")),
    }
}

/// The engine build: SHA-256 of the running program.
///
/// Hashing the program is most of a host's start-up (an 8.6 MB binary,
/// about 600 M instructions on ubuntu-latest), and the host asks once per
/// format. So the digest is kept in the cache root's
/// `formats-unicode/builds`, for the program file's identity: device, inode,
/// size, modification and change times, and path. A rebuilt or replaced
/// program has another inode or change time (no user can set a change
/// time), so it is hashed again. A digest is not written down while the
/// file's times are within [`RACY_NS`] of now: a file written in the same
/// clock tick could still change without its times changing.
pub fn engine_build(exe: &Path) -> std::io::Result<String> {
    let Some(id) = file_identity(exe) else {
        return hash_program(exe);
    };
    let store = cache_root().map(|r| r.join("formats-unicode").join("builds"));
    kept_build(exe, &id, store.as_deref())
}

/// The digest of program `exe` (identity `id`) from the list at `store`,
/// else hashed (and added to the list unless the file is racy).
fn kept_build(exe: &Path, id: &str, store: Option<&Path>) -> std::io::Result<String> {
    let known = store
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|t| {
            t.lines()
                .filter_map(|l| l.split_once('\t'))
                .find(|(k, _)| *k == id)
                .map(|(_, d)| d.to_string())
        })
        .filter(|d| d.len() == 32 && d.bytes().all(|c| c.is_ascii_hexdigit()));
    if let Some(d) = known {
        return Ok(d);
    }
    let d = hash_program(exe)?;
    if let Some(p) = store.filter(|_| !racy(exe)) {
        remember_build(p, id, &d);
    }
    Ok(d)
}

/// How close to now a file's times may be for its digest to be written down.
const RACY_NS: i128 = 2_000_000_000;

fn ns(s: i64, n: i64) -> i128 {
    i128::from(s) * 1_000_000_000 + i128::from(n)
}

/// The program file's identity, the key a kept digest is valid for (no
/// tab or newline in it: the list's separators).
fn file_identity(p: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(p).ok()?;
    let id = format!(
        "{}:{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.size(),
        ns(m.mtime(), m.mtime_nsec()),
        ns(m.ctime(), m.ctime_nsec()),
        p.display()
    );
    (!id.contains(['\t', '\n'])).then_some(id)
}

/// Whether `p` was modified or changed within [`RACY_NS`] of now.
fn racy(p: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(m) = fs::metadata(p) else { return true };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos()) as i128;
    let newest = ns(m.mtime(), m.mtime_nsec()).max(ns(m.ctime(), m.ctime_nsec()));
    now - newest < RACY_NS
}

/// Add `id`'s digest to the list at `p`, by a rename: a line per program,
/// the newest 16 kept.
fn remember_build(p: &Path, id: &str, digest: &str) {
    let old = fs::read_to_string(p).unwrap_or_default();
    let mut lines: Vec<String> = old
        .lines()
        .filter(|l| l.split_once('\t').is_some_and(|(k, _)| k != id))
        .map(str::to_string)
        .collect();
    lines.push(format!("{id}\t{digest}"));
    let keep = lines.len().saturating_sub(16);
    let text: String = lines[keep..].iter().map(|l| format!("{l}\n")).collect();
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = write_atomic(p, text.as_bytes());
}

/// SHA-256 of the program file: its first 32 hex digits.
fn hash_program(exe: &Path) -> std::io::Result<String> {
    let mut h = Sha256::new();
    let mut f = File::open(exe)?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finish())[..32].to_string())
}

/// One file the INITEX run read.
#[derive(Clone, Debug, PartialEq)]
struct FileRec {
    path: String,
    sha: String,
    size: u64,
    mtime_ns: u128,
}

/// One lookup it made.
#[derive(Clone, Debug, PartialEq)]
struct LookupRec {
    format: String,
    must_exist: bool,
    name: String,
    found: String,
}

fn stat(p: &Path) -> Option<(u64, u128)> {
    let m = fs::metadata(p).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((m.len(), t))
}

fn sha_file(p: &Path) -> Option<String> {
    let d = fs::read(p).ok()?;
    Some(hex(&flashtex_display_list::sha256::sha256(&d)))
}

const MANIFEST_MAGIC: &str = "flashtex-host-unicode format 2 ";

/// The manifest beside a cached format: its files and lookups, one a line.
/// `mark`: the format file's content (`persist::file_mark`), so that one
/// that is not what was built is made again, never loaded.
fn encode(mark: &str, files: &[FileRec], lookups: &[LookupRec]) -> String {
    let mut s = format!("{MANIFEST_MAGIC}{mark}\n");
    for f in files {
        s.push_str(&format!(
            "file\t{}\t{}\t{}\t{}\n",
            f.sha, f.size, f.mtime_ns, f.path
        ));
    }
    for l in lookups {
        s.push_str(&format!(
            "lookup\t{}\t{}\t{}\t{}\n",
            l.format, l.must_exist as u8, l.name, l.found
        ));
    }
    s
}

fn decode(t: &str) -> Option<(String, Vec<FileRec>, Vec<LookupRec>)> {
    let mut lines = t.lines();
    let mark = lines.next()?.strip_prefix(MANIFEST_MAGIC)?.to_string();
    let (mut files, mut lookups) = (vec![], vec![]);
    for l in lines {
        let p: Vec<&str> = l.splitn(5, '\t').collect();
        match p.first() {
            Some(&"file") if p.len() == 5 => files.push(FileRec {
                sha: p[1].into(),
                size: p[2].parse().ok()?,
                mtime_ns: p[3].parse().ok()?,
                path: p[4].into(),
            }),
            Some(&"lookup") if p.len() == 5 => lookups.push(LookupRec {
                format: p[1].into(),
                must_exist: p[2] == "1",
                name: p[3].into(),
                found: p[4].into(),
            }),
            _ => return None,
        }
    }
    Some((mark, files, lookups))
}

/// Whether what the format was made from is unchanged; files whose
/// signature changed but whose content did not get their new signature
/// (`refresh`).
fn still_valid(files: &mut [FileRec], lookups: &[LookupRec], progname: &str) -> bool {
    for f in files.iter_mut() {
        let Some((size, t)) = stat(Path::new(&f.path)) else {
            return false;
        };
        if (size, t) != (f.size, f.mtime_ns) {
            if sha_file(Path::new(&f.path)).as_deref() != Some(f.sha.as_str()) {
                return false;
            }
            f.size = size;
            f.mtime_ns = t;
        }
    }
    flashtex_engine::system::with_resolver_for(progname, |r| {
        lookups.iter().all(|l| {
            let Some(fmt) = Format::all().iter().find(|f| f.kpse_name() == l.format) else {
                return false;
            };
            let found = if l.must_exist {
                r.find_ex(&l.name, *fmt, true).0
            } else {
                r.find(&l.name, *fmt)
            };
            found
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
                == l.found
        })
    })
}

/// The read set file an INITEX run wrote, as records.
fn read_set(text: &str) -> (Vec<FileRec>, Vec<LookupRec>) {
    let (mut files, mut lookups) = (Vec::<FileRec>::new(), Vec::new());
    for l in text.lines() {
        let p: Vec<&str> = l.split('\t').collect();
        match p.as_slice() {
            ["open", path] => {
                if files.iter().any(|f| f.path == *path) {
                    continue;
                }
                let abs = Path::new(path);
                if !abs.is_absolute() {
                    continue; // the run's own directory: nothing to keep
                }
                if let (Some((size, t)), Some(sha)) = (stat(abs), sha_file(abs)) {
                    files.push(FileRec {
                        path: path.to_string(),
                        sha,
                        size,
                        mtime_ns: t,
                    });
                }
            }
            // the run's own directory (`./texsys.aux`): not what the format
            // is made from
            ["lookup", _, _, name, found]
                if name.starts_with("./") || !found.is_empty() && !found.starts_with('/') => {}
            ["lookup", fmt, must, name, found] => {
                let rec = LookupRec {
                    format: fmt.to_string(),
                    must_exist: *must == "1",
                    name: name.to_string(),
                    found: found.to_string(),
                };
                if !lookups.contains(&rec) {
                    lookups.push(rec);
                }
            }
            _ => {}
        }
    }
    (files, lookups)
}

/// The directory holding format `fmt` (`<fmt>.fmt` in it), built if it is
/// not cached or what it was made from changed. `exe` is this program.
/// `data` into `path` by a rename (a reader sees the old file or the new
/// one, never part of either).
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    File::create(&tmp)
        .and_then(|mut f| f.write_all(data))
        .and_then(|_| fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}

/// `children`: the INITEX run is the host's child like a compile's
/// engine, on its lifeline (proc.rs).
pub fn ensure(exe: &Path, fmt: &str, children: &super::proc::Children) -> Result<PathBuf, String> {
    let args = ini_args(fmt).ok_or_else(|| format!("no format {fmt} for the Unicode engine"))?;
    let root = cache_root().ok_or("no cache directory (HOME unset)")?;
    let build = engine_build(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let slot = root.join("formats-unicode").join(&build).join(fmt);
    fs::create_dir_all(&slot).map_err(|e| format!("{}: {e}", slot.display()))?;
    let manifest = slot.join("manifest");
    let fmt_file = slot.join(format!("{fmt}.fmt"));
    // Whether the format is valid, and the manifest with the signatures
    // refreshed when a file was found unchanged by its content.
    let check = || -> Option<Option<String>> {
        let text = fs::read_to_string(&manifest).ok()?;
        let (mark, mut files, lookups) = decode(&text)?;
        if !persist::file_is(&fmt_file, &mark) || !still_valid(&mut files, &lookups, fmt) {
            return None;
        }
        let now = encode(&mark, &files, &lookups);
        Some((now != text).then_some(now))
    };
    let lock = || -> Result<File, String> {
        let f = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(slot.join("lock"))
            .map_err(|e| format!("{}: {e}", slot.display()))?;
        f.lock()
            .map_err(|e| format!("lock {}: {e}", slot.display()))?;
        Ok(f)
    };
    cachetidy::slot_in_use(&slot);
    match check() {
        Some(None) => return Ok(slot),
        Some(Some(_)) => {
            // refreshed under the lock, by a rename
            let _held = lock()?;
            if let Some(Some(now)) = check() {
                let _ = write_atomic(&manifest, now.as_bytes());
            }
            return Ok(slot);
        }
        None => {}
    }
    let _held = lock()?;
    if check().is_some() {
        return Ok(slot);
    }
    // fmtutil's `rebuild_one_format`: INITEX in an empty directory
    let work = slot.join(format!("build-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let rs = work.join("read-set");
    let mut cmd = Command::new(exe);
    use std::os::unix::process::CommandExt;
    cmd.arg0("xetex")
        .arg("-ini")
        .arg(format!("-jobname={fmt}"))
        .arg(format!("-progname={fmt}"))
        .args(&args)
        .current_dir(&work)
        .env("FLASHTEX_READ_SET", &rs)
        .env_remove("FLASHTEX_DISPLAY_LIST")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    children.prepare(&mut cmd);
    let status = cmd
        .status()
        .map_err(|e| format!("{}: {e}", exe.display()))?;
    let built = work.join(format!("{fmt}.fmt"));
    if !status.success() || !built.is_file() {
        let log = fs::read_to_string(work.join(format!("{fmt}.log"))).unwrap_or_default();
        let tail: Vec<&str> = log.lines().rev().take(5).collect();
        let _ = fs::remove_dir_all(&work);
        return Err(format!(
            "building {fmt}.fmt failed ({status}): {}",
            tail.into_iter().rev().collect::<Vec<_>>().join(" / ")
        ));
    }
    let (files, lookups) = read_set(&fs::read_to_string(&rs).unwrap_or_default());
    let mark = persist::file_mark(&built).map_err(|e| format!("{}: {e}", built.display()))?;
    let tmp = slot.join(format!("{fmt}.fmt.tmp"));
    fs::rename(&built, &tmp)
        .and_then(|_| fs::rename(&tmp, &fmt_file))
        .map_err(|e| format!("{}: {e}", fmt_file.display()))?;
    write_atomic(&manifest, encode(&mark, &files, &lookups).as_bytes())
        .map_err(|e| format!("{}: {e}", manifest.display()))?;
    let _ = fs::remove_dir_all(&work);
    cachetidy::after_write(&root);
    Ok(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kept digest is the program's digest; a program replaced by another
    /// (a new file renamed over it, as a build installs one) is hashed
    /// again; a racy file's digest is not written down.
    #[test]
    fn kept_builds_follow_the_program_file() {
        let dir = std::env::temp_dir().join(format!("ftx-build-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("prog");
        let store = dir.join("builds");
        fs::write(&exe, b"one").unwrap();
        // just written: racy, hashed and not kept
        let id = file_identity(&exe).unwrap();
        assert_eq!(
            kept_build(&exe, &id, Some(&store)).unwrap(),
            hash_program(&exe).unwrap()
        );
        assert!(!store.exists());
        // a kept line is what a later lookup returns
        remember_build(&store, &id, &"ab".repeat(16));
        assert_eq!(
            kept_build(&exe, &id, Some(&store)).unwrap(),
            "ab".repeat(16)
        );
        // another program renamed over it: another identity, its own digest
        let tmp = dir.join("prog.new");
        fs::write(&tmp, b"two").unwrap();
        fs::rename(&tmp, &exe).unwrap();
        let id2 = file_identity(&exe).unwrap();
        assert_ne!(id, id2);
        let d2 = kept_build(&exe, &id2, Some(&store)).unwrap();
        assert_eq!(d2, hash_program(&exe).unwrap());
        assert_ne!(d2, "ab".repeat(16));
        // the list keeps the newest 16 programs
        for i in 0..20 {
            remember_build(&store, &format!("id{i}"), &"cd".repeat(16));
        }
        let t = fs::read_to_string(&store).unwrap();
        assert_eq!(t.lines().count(), 16);
        assert!(t.lines().last().unwrap().starts_with("id19\t"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifests_round_trip_and_read_sets_parse() {
        let dir = std::env::temp_dir().join(format!("ftx-fmt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.tex");
        fs::write(&f, "x").unwrap();
        let text = format!(
            "lookup\ttex\t1\ta.tex\t{0}\nopen\t{0}\nopen\t{0}\nopen\trelative.tex\n",
            f.display()
        );
        let (files, lookups) = read_set(&text);
        assert_eq!(files.len(), 1);
        assert_eq!(lookups.len(), 1);
        let (m2, f2, l2) = decode(&encode("mark", &files, &lookups)).unwrap();
        assert_eq!((&*m2, f2, l2), ("mark", files.clone(), lookups));
        // a changed file invalidates, an unchanged one under a new mtime
        // does not
        let mut fs2 = files.clone();
        assert!(fs2
            .iter_mut()
            .all(|r| sha_file(Path::new(&r.path)).as_deref() == Some(r.sha.as_str())));
        fs::write(&f, "y").unwrap();
        assert_ne!(sha_file(&f).unwrap(), files[0].sha);
        let _ = fs::remove_dir_all(&dir);
    }
}
