//! The clean-up of the format cache's directory (`formats::cache_dir`).
//! What is kept there is keyed by the engine build, so every version leaves
//! its own files behind: ls-R's indexes (`lsr/`), the font maps
//! (`fontmaps/`) and the formats (`<format>-<hash>/`,
//! `formats-unicode/<build>/<format>/`).
//!
//! * **When.** Once in a process, [`DELAY`] after it wrote something there
//!   ([`after_write`]), on a thread of its own at a low priority: never on a
//!   compile's path. A process that ends before leaves it to the next one.
//! * **What.** Of each kind, whatever was last used over [`UNUSED`] ago and
//!   whatever is not among the newest ([`KEEP`] versions). Only files and
//!   directories whose names are exactly the ones written there: another
//!   name is never touched, nor a slot with anything else in it, and no
//!   symbolic link is followed or removed.
//! * **What is in use stays.** A process holds a shared lock on each entry
//!   it uses for as long as it lives ([`in_use`], [`slot_in_use`]), and
//!   takes that moment as the time of its last use. An entry is removed
//!   only under an exclusive lock on it. Nothing used within [`SETTLE`] is
//!   removed either: it may be about to be locked.
//!
//! A slot's use is noted in a file of its own ([`MARK`]), not on the format:
//! S₀'s key signs the format's times. Everything here can be made again, so
//! errors are not reported.

use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// The engine versions kept of each kind, the last used first.
const KEEP: usize = 8;
/// The indexes a version writes: one for each ls-R (TeX Live has four).
const INDEXES: usize = 4;
const UNUSED: Duration = Duration::from_secs(30 * 24 * 3600);
const SETTLE: Duration = Duration::from_secs(3600);
const DELAY: Duration = Duration::from_secs(30);

/// The file in a format's slot that its users lock.
const MARK: &str = "in-use";

/// The entries this process uses, locked until it ends.
static HELD: Mutex<Option<HashMap<PathBuf, File>>> = Mutex::new(None);

/// This process uses the cache file `p` from now on.
pub fn in_use(p: &Path) {
    hold(p, false)
}

/// This process uses the format in `slot` from now on (nothing if there is
/// no such directory yet).
pub fn slot_in_use(slot: &Path) {
    hold(&slot.join(MARK), true)
}

fn hold(p: &Path, create: bool) {
    let f = File::options()
        .write(true)
        .create(create)
        .truncate(false)
        .open(p);
    let Ok(f) = f else { return };
    // (waits only while the clean-up looks at this very entry)
    if f.lock_shared().is_ok() {
        let _ = f.set_modified(SystemTime::now());
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        held.get_or_insert_default().insert(p.to_path_buf(), f);
    }
}

/// Something was written to the cache at `dir`: clean it up, later.
pub fn after_write(dir: &Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = dir.to_path_buf();
        // (no thread, no clean-up)
        let _ = std::thread::Builder::new()
            .name("cache-tidy".into())
            .spawn(move || {
                #[cfg(target_os = "macos")]
                // SAFETY: it sets this thread's own class.
                unsafe {
                    libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
                }
                std::thread::sleep(DELAY);
                tidy(&dir, SystemTime::now());
            });
    });
}

/// One thing that may go: a file, or a slot with the files in it.
struct Entry {
    path: PathBuf,
    /// A slot's files; `None` for a file.
    files: Option<Vec<PathBuf>>,
    used: SystemTime,
}

/// Remove from the cache at `dir` what is old at `now`.
pub fn tidy(dir: &Path, now: SystemTime) {
    if !is_dir(dir) {
        return;
    }
    let files = |sub: &str, known: fn(&str) -> bool| -> Vec<Entry> {
        let sub = dir.join(sub);
        let names = if is_dir(&sub) { list(&sub) } else { vec![] };
        let known = names.into_iter().filter(|(n, _)| known(n));
        known
            .filter_map(|(_, path)| {
                let used = file_time(&path)?;
                let files = None;
                Some(Entry { path, files, used })
            })
            .collect()
    };
    let index = |n: &str| {
        let n = n.strip_prefix("lsr-").and_then(|n| n.strip_suffix(".idx"));
        n.is_some_and(|n| is_hex(n, 16))
    };
    sweep(files("lsr", index), KEEP * INDEXES, now);
    let map = |n: &str| n.strip_suffix(".bin").is_some_and(|n| is_hex(n, 40));
    sweep(files("fontmaps", map), KEEP, now);

    // The slots, by format: `<format>-<hash>`, and Unicode mode's.
    let mut slots: HashMap<(bool, String), Vec<Entry>> = HashMap::new();
    let mut add = |unicode: bool, fmt: &str, path: PathBuf| {
        if let Some(e) = slot(path, fmt) {
            let kind = slots.entry((unicode, fmt.to_string())).or_default();
            kind.push(e);
        }
    };
    for (name, path) in list(dir) {
        match name.rsplit_once('-') {
            Some((fmt, h)) if is_format(fmt) && is_hex(h, 20) => add(false, fmt, path),
            _ => {}
        }
    }
    let unicode = dir.join("formats-unicode");
    let builds = if is_dir(&unicode) {
        list(&unicode)
    } else {
        vec![]
    };
    for (_, build) in builds.iter().filter(|(n, p)| is_hex(n, 32) && is_dir(p)) {
        for (fmt, path) in list(build) {
            if is_format(&fmt) {
                add(true, &fmt, path);
            }
        }
    }
    for ((unicode, _), kind) in slots {
        for gone in sweep(kind, KEEP, now) {
            if let Some(build) = gone.parent().filter(|_| unicode) {
                let _ = fs::remove_dir(build); // (only when it is empty)
            }
        }
    }
}

/// Remove the entries of one kind that are neither among the `keep` last
/// used nor used within [`UNUSED`], unless they are in use. What went.
fn sweep(mut kind: Vec<Entry>, keep: usize, now: SystemTime) -> Vec<PathBuf> {
    kind.sort_by_key(|e| std::cmp::Reverse(e.used));
    let mut gone = vec![];
    for (i, e) in kind.into_iter().enumerate() {
        // (a time to come is a clock set back: just used)
        let age = now.duration_since(e.used).unwrap_or_default();
        if age > UNUSED || (i >= keep && age > SETTLE) {
            let removed = match &e.files {
                None => remove_file(&e),
                Some(files) => remove_slot(&e, files),
            };
            if removed {
                gone.push(e.path);
            }
        }
    }
    gone
}

/// `p` under an exclusive lock; `None` if a process uses it.
fn exclusive(p: &Path, create: bool) -> Option<File> {
    let mut o = File::options();
    let f = o.write(true).create(create).truncate(false).open(p).ok()?;
    f.try_lock().is_ok().then_some(f)
}

fn remove_file(e: &Entry) -> bool {
    let Some(_lock) = exclusive(&e.path, false) else {
        return false;
    };
    // (used and let go of since it was listed)
    file_time(&e.path) == Some(e.used) && fs::remove_file(&e.path).is_ok()
}

fn remove_slot(e: &Entry, files: &[PathBuf]) -> bool {
    // A build holds `lock`, a user the mark (made here for a slot of an
    // older version, so that whoever comes for it now waits).
    let (lock, mark) = (e.path.join("lock"), e.path.join(MARK));
    let Some(_build) = exclusive(&lock, false) else {
        return false;
    };
    let before = file_time(&mark);
    let Some(_users) = exclusive(&mark, true) else {
        return false;
    };
    if before.is_some_and(|t| t > e.used) {
        return false;
    }
    // The manifest first: without it the slot holds no format.
    let _ = fs::remove_file(e.path.join("manifest"));
    for f in files.iter().filter(|f| **f != mark) {
        let _ = fs::remove_file(f);
    }
    let _ = fs::remove_file(&mark);
    fs::remove_dir(&e.path).is_ok()
}

/// The slot at `path` for the format `fmt`, if it is one with nothing but
/// the files a slot has.
fn slot(path: PathBuf, fmt: &str) -> Option<Entry> {
    if !is_dir(&path) {
        return None;
    }
    let ours = |n: &str| match n.rsplit_once('.') {
        None => ["lock", "manifest", MARK].contains(&n),
        Some((base, "fmt")) => base == fmt || is_hex(base, 64),
        Some((base, "log")) => base == fmt,
        // (left by a build that was cut short)
        Some(("", scratch)) => scratch.strip_prefix("readset-").is_some_and(is_number),
        Some(_) => false,
    };
    let (mut files, mut used) = (vec![], SystemTime::UNIX_EPOCH);
    for e in fs::read_dir(&path).ok()? {
        let e = e.ok()?;
        if !e.file_name().to_str().is_some_and(ours) {
            return None;
        }
        used = used.max(file_time(&e.path())?);
        files.push(e.path());
    }
    let files = Some(files);
    Some(Entry { path, files, used })
}

/// The entries of `dir` with a name in Unicode.
fn list(dir: &Path) -> Vec<(String, PathBuf)> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .collect()
}

/// A directory itself, not a link to one.
fn is_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// When a plain file (not a link to one) was last written or used.
fn file_time(p: &Path) -> Option<SystemTime> {
    let m = fs::symlink_metadata(p).ok().filter(|m| m.is_file())?;
    m.modified().ok()
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

fn is_format(s: &str) -> bool {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
    !s.is_empty() && s.bytes().all(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file last used `days` ago.
    fn put(p: &Path, days: u64) -> PathBuf {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
        age(p, days);
        p.to_path_buf()
    }

    fn age(p: &Path, days: u64) {
        let f = File::options().write(true).open(p).unwrap();
        let used = SystemTime::now() - Duration::from_secs(days * 24 * 3600);
        f.set_modified(used).unwrap();
    }

    fn put_slot(dir: &Path, format: &str, days: u64) -> PathBuf {
        for n in ["lock", "manifest", format] {
            put(&dir.join(n), days);
        }
        dir.to_path_buf()
    }

    /// Old entries go, and those past the newest few; the newest, the ones
    /// in use, unknown names and links stay.
    #[test]
    fn old_entries_go_and_the_rest_stays() {
        let name = format!("flashtex-cachetidy-{}", std::process::id());
        let base = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&base);
        let d = base.join("formats");
        let map = |i: u64| d.join(format!("fontmaps/{i:040x}.bin"));
        let index = |i: u64| d.join(format!("lsr/lsr-{i:016x}.idx"));
        let slot = |i: u64| d.join(format!("pdflatex-{i:020x}"));
        let unicode = |i: u64| d.join(format!("formats-unicode/{i:032x}/xelatex"));
        let (mut stay, mut go) = (vec![], vec![]);

        // Ten of a kind, one a day: the newest eight stay.
        for i in 1..=10 {
            let kept = if i <= 8 { &mut stay } else { &mut go };
            kept.push(put(&map(i), i));
            kept.push(put_slot(&slot(i), &format!("{:064x}.fmt", 1), i));
            kept.push(put_slot(&unicode(i), "xelatex.fmt", i));
            put(&slot(i).join(".readset-123"), i);
        }
        // Fewer than are kept, one of them too old.
        stay.push(put(&index(1), 29));
        go.push(put(&index(2), 31));
        // Old, but in use (the times put back: the lock alone keeps them).
        let held = put(&map(50), 90);
        in_use(&held);
        age(&held, 90);
        let held_slot = put_slot(&slot(50), "pdflatex.fmt", 90);
        slot_in_use(&held_slot);
        age(&held_slot.join(MARK), 90);
        stay.extend([held, held_slot.join("pdflatex.fmt")]);
        // Old, under names that are not the cache's.
        for n in [
            "fontmaps/notes.bin",
            "fontmaps/0123.bin",
            "lsr/lsr-0123456789abcdef.idx.bak",
            "lsr/other.idx",
            "pool/pdftex-0123456789abcdef.pool",
            "formats-unicode/builds",
            "pdflatex-mine/pdflatex.fmt",
            "readme",
        ] {
            stay.push(put(&d.join(n), 90));
        }
        // A slot with something else in it stays whole.
        put_slot(&slot(60), "pdflatex.fmt", 90);
        stay.push(put(&slot(60).join("mine.tex"), 90));
        stay.push(slot(60).join("pdflatex.fmt"));
        // Links stay, and so does what they lead to.
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let away = put_slot(&base.join("away"), "pdflatex.fmt", 90);
            symlink(&away, slot(70)).unwrap();
            symlink(away.join("lock"), map(70)).unwrap();
            stay.extend([slot(70), map(70), away.join("lock"), away.join("manifest")]);
        }

        tidy(&d, SystemTime::now());
        let there = |p: &PathBuf| fs::symlink_metadata(p).is_ok();
        let lost: Vec<_> = stay.iter().filter(|p| !there(p)).collect();
        let left: Vec<_> = go.iter().filter(|p| there(p)).collect();
        assert!(lost.is_empty(), "removed: {lost:?}");
        assert!(left.is_empty(), "still there: {left:?}");
        assert!(!there(&unicode(10).parent().unwrap().to_path_buf()));
        let _ = fs::remove_dir_all(&base);
    }
}
