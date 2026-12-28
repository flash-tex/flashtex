//! LOOKUP-SKIP: whether a lookup the run made still finds the same file,
//! checked against the directories it searched instead of made again.
//!
//! S₀'s key (`host::Key::check_files`) and the session's `changes`
//! (`crate::incr`) make a run's lookups again whenever a directory a lookup
//! depends on has a signature other than the one recorded
//! (`system::lookup_again_deps`, #1562). A compile writes its own output
//! directory, and a signature taken within the modification-time tick of
//! a write is racy and equals nothing (#1552), so while the user types
//! every check made all of the preamble's and the body's lookups again in
//! kpathsea: on a small article 88 M of the 134 M instructions before the
//! edited page.
//!
//! A lookup's answer can change only if an entry under a name kpathsea
//! tries for it appears, goes or changes in a directory it searches on
//! disk, or its answer stops being readable. So a lookup made again
//! (`system::lookup_again_deps`) keeps a [`Proof`], for the session: the
//! names kpathsea tries (`LookupDirs::tries`), the directories it searches
//! on disk in order (`LookupDirs::listed`, a `//` subtree as kpathsea
//! expanded it), and the answer. (Not the run's own lookups: making a proof
//! there cost the run more than it saved, and a lookup is made again once
//! before its proof answers.) The check
//! (the engine's `lookupproof::Verifier::lookup_again_deps`, through
//! [`Verifier::proven_again`]) lists each of those directories as it
//! is now (once per directory, and only when its signature differs from
//! the one its listing was last taken under) and holds when:
//! - no listed directory has an entry under a name tried, except the
//!   answer's own directory, which has exactly the answer, under its exact
//!   name, and the answer is still a readable file
//!   (`kpathsea_readable_file`);
//! - with `-output-directory`, the name is not a file there
//!   (`system::lookup_again` tries that first);
//! - the output directory and the resolver are the ones the proof was made
//!   under. (The working directory need not be: a relative directory is
//!   listed here as kpathsea searches it, in the working directory of
//!   now.)
//!
//! These say what kpathsea finds now, not what changed since the run: in
//! every directory it searches before the answer's there is nothing under
//! the names it tries (case-folded too, as `casefold_readable_file`
//! compares), and in the answer's directory only the answer, so it finds the
//! answer, whatever happened in between. The TeX distribution's `ls-R`
//! trees (`!!`) are taken as unchanged for the session, as kpathsea and the
//! check before this one take them. A lookup whose dependencies are not
//! known, or that searched a directory that does not exist
//! (`LookupDirs::above`), has no proof and is made again, as before. A
//! proof does not depend on when it was made: it states what kpathsea
//! finds in the directories as they are when it is checked.
//!
//! A listing is trusted only under the signature taken just before it was
//! listed, and a racy signature equals nothing (`StatSig`), so a change
//! after the listing is seen by the next check.
//!
//! Moved from flashtex-engine with the resolver and the format cache
//! (docs/design/xetex/PLAN.md §3.3). What needs the engine's run (its
//! output directory, making a lookup again as the run made it) stays there,
//! in its `lookupproof` module, which re-exports the rest.

use crate::resolver::{FileResolver, Format, LookupDirs};
use crate::statsig::StatSig;
use crate::trace::file_trace;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// What a lookup's answer depends on (see the module's documentation).
#[derive(Debug)]
struct Proof {
    /// The resolver it was made with ([`resolver_changed`]).
    generation: u64,
    output_directory: Option<String>,
    /// The names kpathsea tries, lower-cased (ASCII), each once.
    tries: Vec<String>,
    /// The directories kpathsea searches on disk, in order.
    listed: Vec<String>,
    /// Directories an ls-R lists under a name tried (`LookupDirs::db_dirs`),
    /// each to stay unreadable.
    db_dirs: Vec<String>,
    /// kpathsea's answer.
    found: Option<String>,
    /// The answer's directory among `listed` (none: found in an `ls-R`
    /// tree, or not found), and its last component, exactly.
    found_in: Option<(usize, String)>,
}

/// A lookup: name, format, `find_ex`'s flag, and whether it is asked of
/// the resolver directly (the format cache, [`Verifier::find_direct`]) rather
/// than as `system::lookup_again` asks it (the output directory first).
type Key = (String, Format, Option<bool>, bool);

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The process's resolver (`system::with_resolver`'s), by address, while it
/// lives: [`Verifier::find_direct`] keeps proofs only for it, since a proof
/// is about one kpathsea instance's search paths and `ls-R` databases.
static PROCESS_RESOLVER: AtomicUsize = AtomicUsize::new(0);

fn address(r: &dyn FileResolver) -> usize {
    r as *const dyn FileResolver as *const () as usize
}

/// `r` is the process's resolver (`system::with_resolver`), until
/// [`resolver_changed`].
pub fn process_resolver(r: &dyn FileResolver) {
    PROCESS_RESOLVER.store(address(r), Ordering::Relaxed);
}
static PROOFS: Mutex<Option<HashMap<Key, Arc<Proof>>>> = Mutex::new(None);

/// A directory's entries, `(folded, as named)` ([`fold`]), sorted.
type Listing = Arc<Vec<(String, String)>>;

/// Each directory's last listing, with the signature taken just before it.
static LISTINGS: Mutex<Option<HashMap<String, Listed>>> = Mutex::new(None);

/// A directory's signature, and its listing taken just after (`None`: not
/// listable).
type Listed = (StatSig, Option<Listing>);

/// What looking a name up finds, and what that depends on
/// (`system::lookup_again_deps`).
pub type Answer = (Option<String>, Vec<(String, StatSig)>);

/// The process's resolver was replaced or reset (`system::set_resolver`):
/// no proof made with the old one holds.
pub fn resolver_changed() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
    PROCESS_RESOLVER.store(0, Ordering::Relaxed);
}

/// Counts the resolver's changes ([`resolver_changed`]).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

fn off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var("FLASHTEX_LOOKUP_PROOF").is_ok_and(|v| v == "off"))
}

/// Record what the lookup of `name` that found `found` (kpathsea's own
/// answer, before any confinement) depends on, `deps`
/// (`FileResolver::lookup_dirs`, asked just after the lookup). Where that
/// is not known, any proof of the lookup goes.
pub fn note(
    name: &str,
    format: Format,
    must_exist: Option<bool>,
    found: Option<&str>,
    deps: &Result<LookupDirs, &'static str>,
    output_directory: Option<&str>,
) {
    note_in(
        name,
        format,
        must_exist,
        false,
        found,
        deps,
        output_directory,
    )
}

fn note_in(
    name: &str,
    format: Format,
    must_exist: Option<bool>,
    direct: bool,
    found: Option<&str>,
    deps: &Result<LookupDirs, &'static str>,
    output_directory: Option<&str>,
) {
    let key = (name.to_string(), format, must_exist, direct);
    let d = deps.as_ref().ok().filter(|d| {
        !off()
            // (an ASCII name is compared with each entry's case-folding
            // below; others are left to kpathsea)
            && d.tries.iter().all(|t| t.is_ascii())
            // (a directory searched that does not exist: which name would
            // make it is not kept)
            && d.above.is_empty()
            // (the output directory's file is not kpathsea's answer)
            && !matches!((output_directory, found), (Some(od), Some(f))
                if !name.starts_with('/') && f == format!("{od}/{name}"))
    });
    let mut g = PROOFS.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    let Some(d) = d else {
        m.remove(&key);
        return;
    };
    let found_in = found.and_then(|f| {
        let p = Path::new(f);
        let (dir, base) = (p.parent()?, p.file_name()?.to_str()?);
        d.listed
            .iter()
            .position(|l| {
                let l = Path::new(l);
                // (the last component first: a TFM lookup's 60 directories)
                l.file_name() == dir.file_name() && l.components().eq(dir.components())
            })
            .map(|i| (i, base.to_string()))
    });
    let mut tries: Vec<String> = d.tries.iter().map(|t| t.to_ascii_lowercase()).collect();
    tries.sort();
    tries.dedup();
    let generation = GENERATION.load(Ordering::Relaxed);
    // (the same lookup made again, with the same dependencies: kept)
    if m.get(&key).is_some_and(|p| {
        p.generation == generation
            && p.output_directory.as_deref() == output_directory
            && p.found.as_deref() == found
            && p.found_in == found_in
            && p.tries == tries
            && p.listed == d.listed
            && p.db_dirs == d.db_dirs
    }) {
        return;
    }
    m.insert(
        key,
        Arc::new(Proof {
            generation,
            output_directory: output_directory.map(str::to_string),
            tries,
            listed: d.listed.clone(),
            db_dirs: d.db_dirs.clone(),
            found: found.map(str::to_string),
            found_in,
        }),
    );
}

/// Checks lookups against their proofs, for one pass over a journal's or a
/// key's lookups: the working directory, the output directory and each
/// directory's listing are taken once.
pub struct Verifier {
    generation: u64,
    cwd: Option<PathBuf>,
    output_directory: Option<String>,
    dirs: HashMap<String, (Option<StatSig>, Option<Listing>)>,
    /// Lookups the proofs answered, and lookups made again.
    pub held: usize,
    pub made: usize,
}

impl Drop for Verifier {
    fn drop(&mut self) {
        if self.held + self.made > 0 {
            file_trace(|| {
                format!(
                    "lookups checked: {} held by their proofs, {} made again",
                    self.held, self.made
                )
            });
        }
    }
}

impl Verifier {
    /// A verifier for a run whose `-output-directory` is `output_directory`
    /// (`system::output_directory()`; the engine's `lookupproof::Verifier::new`
    /// passes it).
    pub fn new(output_directory: Option<String>) -> Verifier {
        Verifier {
            generation: GENERATION.load(Ordering::Relaxed),
            cwd: std::env::current_dir().ok(),
            output_directory,
            dirs: HashMap::new(),
            held: 0,
            made: 0,
        }
    }

    /// The first half of `system::lookup_again_deps` through the proofs
    /// (the engine's `lookupproof::Verifier::lookup_again_deps`): what
    /// looking `name` up finds now, and what that answer depends on now,
    /// each directory with a signature taken before the listing the answer
    /// was checked against, from the proof where it holds (counted in
    /// `held`); `None` where it does not (counted in `made`: the caller
    /// makes the lookup again).
    pub fn proven_again(
        &mut self,
        name: &str,
        format: Format,
        must_exist: Option<bool>,
    ) -> Option<Answer> {
        if let Some(r) = self.holds(name, format, must_exist, false) {
            self.held += 1;
            return Some(r);
        }
        self.made += 1;
        crate::fswatch::spoil();
        None
    }

    /// The format cache's check (`formats::FormatCache::validate`): what
    /// `r` finds for `name` now, `find_ex(name, format, true)` with
    /// `must_exist`, else `find`. From the proof where it holds and `r` is
    /// the process's resolver; else from `r`, keeping a proof (unless an
    /// mktex script made the file).
    pub fn find_direct(
        &mut self,
        r: &mut dyn FileResolver,
        name: &str,
        format: Format,
        must_exist: bool,
    ) -> Option<String> {
        let must = must_exist.then_some(true);
        let mine = address(r) == PROCESS_RESOLVER.load(Ordering::Relaxed);
        if mine {
            if let Some((found, _)) = self.holds(name, format, must, true) {
                self.held += 1;
                return found;
            }
        }
        self.made += 1;
        crate::fswatch::spoil();
        let (found, made) = if must_exist {
            r.find_ex(name, format, true)
        } else {
            (r.find(name, format), false)
        };
        // (as `system::resolve_ex` names it: `os::path_name`)
        let found = found.map(|p| crate::os::path_name(&p).into_owned());
        if mine && !made {
            let deps = r.lookup_dirs(name, format, must, found.as_deref().map(Path::new));
            note_in(name, format, must, true, found.as_deref(), &deps, None);
        }
        found
    }

    /// `dir` now: its signature, and its listing (`None`: not listable),
    /// taken after the signature or under the same one.
    fn dir(&mut self, dir: &str) -> (Option<StatSig>, Option<Listing>) {
        if let Some(x) = self.dirs.get(dir) {
            return x.clone();
        }
        // (kept by absolute name: `.` is another directory in another
        // working directory)
        let key = match &self.cwd {
            Some(c) if !Path::new(dir).is_absolute() => c.join(dir).to_string_lossy().into_owned(),
            _ => dir.to_string(),
        };
        let (sig, listing) = listed_now(&key, dir);
        self.dirs.insert(dir.to_string(), (sig, listing.clone()));
        (sig, listing)
    }

    fn holds(
        &mut self,
        name: &str,
        format: Format,
        must_exist: Option<bool>,
        direct: bool,
    ) -> Option<Answer> {
        let p = PROOFS
            .lock()
            .unwrap()
            .as_ref()?
            .get(&(name.to_string(), format, must_exist, direct))?
            .clone();
        // (a direct lookup has no output directory: `note_in` gets none)
        if p.generation != self.generation
            || (!direct && p.output_directory != self.output_directory)
        {
            return None;
        }
        // `lookup_again` tries the output directory first.
        if let Some(od) = &p.output_directory {
            if !name.starts_with('/') {
                // (and `name.tex` there, for TeX input in a host's own
                // output directory)
                let suffixed = (format == Format::Tex).then(|| format!("{od}/{name}.tex"));
                for cand in suffixed.into_iter().chain([format!("{od}/{name}")]) {
                    let c = Path::new(&cand);
                    let base = fold(&c.file_name()?.to_string_lossy());
                    let parent = c.parent()?.to_string_lossy().into_owned();
                    let (_, listing) = self.dir(&parent);
                    let named = listing.is_none_or(|e| count(&e, &base) > 0);
                    if named && c.is_file() {
                        return None;
                    }
                }
            }
        }
        let mut deps = Vec::with_capacity(p.listed.len() + 1);
        for (i, d) in p.listed.iter().enumerate() {
            let (sig, listing) = self.dir(d);
            let (sig, listing) = (sig?, listing?);
            let mine = p.found_in.as_ref().filter(|(k, _)| *k == i).map(|(_, b)| b);
            let mut n = 0;
            for t in &p.tries {
                let at = listing.partition_point(|(e, _)| e < t);
                for (_, named) in listing[at..].iter().take_while(|(e, _)| e == t) {
                    // (the answer, under its exact name, once)
                    if mine.is_some_and(|b| b == named) {
                        n += 1;
                    } else {
                        return None;
                    }
                }
            }
            if mine.is_some() && n != 1 {
                return None;
            }
            deps.push((d.clone(), sig));
        }
        for e in &p.db_dirs {
            let entry = readable_dep(e);
            let sig = dep_sig(&entry)?;
            if sig.len != 0 {
                return None;
            }
            deps.push((entry, sig));
        }
        if let (Some(f), Some(_)) = (&p.found, &p.found_in) {
            let entry = readable_dep(f);
            let sig = dep_sig(&entry)?;
            if sig.len == 0 {
                return None;
            }
            deps.push((entry, sig));
        }
        Some((p.found.clone(), deps))
    }
}

/// `dir` now: its signature, and its listing taken after the signature,
/// or (the cache, under `key`) before it under the same signature, which is
/// not racy (a racy signature equals nothing).
fn listed_now(key: &str, dir: &str) -> (Option<StatSig>, Option<Listing>) {
    // (inside a check, as the watches vouch for it: `fswatch`)
    let sig = crate::fswatch::sig(dir);
    let cached = sig.and_then(|s| {
        let g = LISTINGS.lock().unwrap();
        let (was, l) = g.as_ref()?.get(key)?;
        (*was == s).then(|| l.clone())
    });
    let listing = match cached {
        Some(l) => l,
        None => {
            let l = list(dir);
            if let Some(s) = sig {
                LISTINGS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(key.to_string(), (s, l.clone()));
            }
            l
        }
    };
    (sig, listing)
}

/// `system::ReadLog::listing`: `dir`'s entries as an ASCII name kpathsea
/// tries could match them ([`fold`]), sorted; an absolute directory's from
/// the cache while its signature is the one it was listed under
/// ([`listed_now`]: as a listing taken now). The caller signs `dir` before
/// it asks (a change after the listing is a change).
pub fn folded_listing(dir: &str) -> Option<Vec<String>> {
    let l = if Path::new(dir).is_absolute() {
        listed_now(dir, dir).1
    } else {
        list(dir)
    };
    l.map(|l| l.iter().map(|(f, _)| f.clone()).collect())
}

/// How many entries of `listing` fold to `lower`.
fn count(listing: &[(String, String)], lower: &str) -> usize {
    let at = listing.partition_point(|(e, _)| e.as_str() < lower);
    listing[at..].iter().take_while(|(e, _)| e == lower).count()
}

fn list(dir: &str) -> Option<Listing> {
    let mut v: Vec<(String, String)> = std::fs::read_dir(dir)
        .ok()?
        .map(|e| {
            e.map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                (fold(&n), n)
            })
        })
        .collect::<Result<_, _>>()
        .ok()?;
    v.sort();
    Some(Arc::new(v))
}

/// An entry's name as an ASCII name kpathsea tries could match it: ASCII
/// letters lower-cased (`casefold_readable_file`'s `strcasecmp`), and the
/// characters whose Unicode case folding gives ASCII letters folded too
/// (a case-insensitive file system, APFS's, finds `\u{212A}` for `k`).
/// Folding more than a file system does only makes a check fail.
pub fn fold(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            c if c.is_ascii() => out.push(c.to_ascii_lowercase()),
            '\u{212A}' => out.push('k'),
            '\u{17F}' => out.push('s'),
            '\u{DF}' | '\u{1E9E}' => out.push_str("ss"),
            '\u{130}' | '\u{131}' => out.push('i'),
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => out.push_str("st"),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// An entry of `system::ReadLog::dirs` (`host::Key::dirs`) for a lookup whose
/// dependencies are not known (`FileResolver::lookup_dirs`, #1562): it has
/// no signature, so it never equals the one recorded, and the lookups are
/// made again at every check.
pub const DEP_UNKNOWN: &str = "\0lookup dependencies not known";

/// The prefix of an entry of `system::ReadLog::dirs` for a lookup's answer found
/// on disk, which must stay a readable file (kpathsea's
/// `kpathsea_readable_file`): a file made unreadable keeps its directory's
/// listing (#1562). Its "signature" says whether it is readable.
pub const DEP_READABLE: &str = "\0readable\0";

/// The entry of `system::ReadLog::dirs` for an answer found on disk at `path`
/// ([`DEP_READABLE`]).
pub fn readable_dep(path: &str) -> String {
    format!("{DEP_READABLE}{path}")
}

/// The signature of an entry of `system::ReadLog::dirs`: a directory's
/// `StatSig` ([`DIR_ABSENT`] where there is none: a `TEXINPUTS` directory
/// under `-output-directory` that was never made is searched by every
/// `\graphicspath` lookup, and without a signature it had every compile
/// make every lookup again); for [`DEP_READABLE`], whether the file is
/// readable; for [`DEP_UNKNOWN`], none.
pub fn dep_sig(entry: &str) -> Option<StatSig> {
    if let Some(p) = entry.strip_prefix(DEP_READABLE) {
        // (kpathsea's READABLE: `access(R_OK)`, and not a directory; inside
        // a check, as the watches vouch for it, `fswatch`)
        let ok = crate::fswatch::readable(p);
        return Some(StatSig {
            len: ok as u64,
            ..StatSig::default()
        });
    }
    if entry.starts_with('\0') {
        return None;
    }
    crate::fswatch::sig(entry).or_else(|| {
        let gone = |e: std::io::Error| {
            matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            )
        };
        std::fs::symlink_metadata(entry)
            .is_err_and(gone)
            .then_some(DIR_ABSENT)
    })
}

/// [`dep_sig`] of a directory that is not there: a lookup finds nothing in
/// it for as long as that stays so. No directory's own signature (a length
/// no file has), nor the default one, which stands for "never looked at".
pub const DIR_ABSENT: StatSig = StatSig {
    len: u64::MAX,
    mtime_ns: 0,
    ctime_ns: 0,
    ino: 0,
    racy: false,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// A search-path directory that was never made has a signature of its
    /// own, the same each time, so the lookups that searched it are not made
    /// again at every compile; making it, and removing it, changes it.
    #[test]
    fn a_directory_that_is_not_there_has_a_signature() {
        let root = std::env::temp_dir().join(format!("ftx-dep-sig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let dir = root.join("media");
        let entry = dir.to_str().unwrap();
        assert_eq!(dep_sig(entry), Some(DIR_ABSENT));
        assert_eq!(dep_sig(entry), dep_sig(entry));
        // (nothing below a file, either)
        std::fs::write(root.join("f"), "x").unwrap();
        assert_eq!(
            dep_sig(root.join("f/media").to_str().unwrap()),
            Some(DIR_ABSENT)
        );
        std::fs::create_dir(&dir).unwrap();
        let made = dep_sig(entry);
        assert!(made.is_some() && made != Some(DIR_ABSENT), "{made:?}");
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(dep_sig(entry), Some(DIR_ABSENT));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
