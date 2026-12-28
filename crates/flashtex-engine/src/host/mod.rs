//! L1: the resident engine and the begin-document snapshot S₀ (DESIGN.md
//! §5.1).
//!
//! A [`Session`] keeps one engine per document in the process. Its first
//! compile is a full run that takes S₀ on the way (`changes/checkpoint.ch`:
//! the first `big_switch` after the expansion of `\document` has been
//! consumed) and records the run's read-set up to that point. A later
//! compile checks S₀'s [`Key`]; if nothing S₀ depends on has changed it
//! restores S₀ and re-runs only the rest of the job, else it runs in full
//! and takes a new S₀.
//!
//! **Why S₀'s point is safe.** It is a checkpoint like any other (all engine
//! state, `big_switch`, nothing on the Rust stack but `main_control`), so
//! restoring it and running on is the uninterrupted run, provided every
//! input the run had consumed by then is unchanged. The key says what that
//! input was: every file opened (content hash at open, so the `.aux` is the
//! one `\document` read, before it rewrites it; the incremental session's S₀
//! is taken before the `.aux` is read, `Point::Aux`, and leaves it to the
//! run's journal), every lookup (a file that
//! appears later changes a run as surely as an edit), and, for each input
//! file still open, the bytes consumed so far -- whole lines, since TeX
//! holds the current line in its buffer. The pinned clock, the first line,
//! the job name and the engine build complete it. Anything no key can
//! describe (a shell command, a pipe, a font made by mktex; not a question
//! for a texmf.cnf variable, `system::barriers_before`) makes S₀ unusable. The point is also the earliest after `\document` that needs no
//! LaTeX-specific knowledge: `\document` ends with `\ignorespaces`, which
//! may already expand the first body material, so S₀ can sit a few tokens
//! into the body; the key then covers those lines too.
//!
//! S₀ persists to a file ([`Session::save_s0`]) and opens in a fresh
//! process ([`Session::open_s0`]): a header (the key, the host record, the
//! output files' prefixes, the list of the word space's nonzero chunks) and
//! those chunks, 16 KB-aligned, which are mapped copy-on-write (copied in
//! where they cannot be mapped).

pub mod contain;
pub mod crash;
pub mod damaged;
pub mod diag;
pub mod export_stage;
pub mod external;
mod leave;
pub mod macho;
pub mod pages;
mod passes;
pub mod passreport;
mod resident;
pub(crate) use resident::line_change;
pub mod s0cache;
pub mod s0write;
pub mod s1;
pub mod server;
pub mod outs;
pub mod settled;
pub mod tools;

/// COMPILE's `settle` with `export` (spec §6.3), a whole build in plain
/// runs of the engine: both hosts' capability, and its `mode`.
pub const SETTLED_EXPORT: &str = "settled-export";

use crate::arena::{CheckpointId, CHUNK_BYTES};
use crate::checkpoint::ExtRecord;
use crate::generated::Globals;
use crate::persist::{Codec, Reader};
use crate::resolver::Format;
use crate::system::{self, Lookup, RunOptions, StatSig, Stream};
use std::collections::HashMap;
use std::time::Instant;

/// A whole read at `\document`'s start (`Key::arm`): path, length, time,
/// content hash.
pub type ArmRead = (String, Option<u64>, Option<i64>, [u64; 2]);

/// What S₀ depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    /// The engine build: a hash of the running executable.
    pub build: [u64; 2],
    /// The pinned clock (seconds, microseconds).
    pub clock: (i64, i32),
    /// The calendar day `\year`, `\month` and `\day` took from `clock`
    /// when the key was made, in that process's time zone
    /// (`pdftex::utils::calendar_day`; `None` where the date does not come
    /// from the clock). A later process compares it with today in its own
    /// time zone (`same_day`): `clock` alone, converted with the time zone
    /// of now, lets another zone's date through (daniel-parent's review of
    /// #2038).
    pub day: Option<(i32, i32, i32)>,
    pub source_date_epoch: Option<String>,
    pub force_source_date: Option<String>,
    /// The first line (the command line's file name or TeX code).
    pub first_line: Vec<u8>,
    pub job_name: String,
    /// Files opened and read: path, content hash at open, file identity.
    pub files: Vec<(String, [u64; 2], StatSig)>,
    /// Input files open at S₀: path, bytes consumed, their hash, identity.
    pub prefixes: Vec<(String, u64, [u64; 2], StatSig)>,
    /// Every lookup: name, format, `find_ex`'s flag, what it found.
    pub lookups: Vec<(String, u8, Option<bool>, Option<String>)>,
    /// External effects before S₀ (none, or S₀ is not used), but for those
    /// `system::barriers_before` leaves out.
    pub barriers: Vec<String>,
    /// Files the run wrote and closed before S₀, with their contents then:
    /// a restore writes them again (a later part of the old run may have
    /// rewritten them, and a full run would write them first).
    pub written: Vec<(String, Vec<u8>)>,
    /// The directories whose listing a lookup depends on and that the
    /// TeX distribution does not own: the working directory and the
    /// directory of every user file found (`system::is_user_file`), with
    /// their stat signatures. While none has changed (a file added,
    /// removed or renamed changes its directory's), the lookups are not run
    /// again: the distribution's trees are taken as unchanged for the
    /// session, as kpathsea's own `ls-R` cache takes them.
    pub dirs: Vec<(String, StatSig)>,
    /// The whole reads between `\document`'s start and the anchor
    /// (`whole_after_arm`), which `files` leaves out: path, the length a
    /// `\pdffilesize` read, the time a `\pdffilemoddate` read, the content's
    /// hash. In a session `incr::Session::arm_window` checks them; a host
    /// opened from a persisted S₀ has no checkpoint before it, so
    /// `check_arm` refuses the S₀ when one changed (review of #1739).
    pub arm: Vec<ArmRead>,
    /// What the run was configured by besides its first line (#2058), as
    /// [`config_now`] lists it: the switches, the resolver, and every
    /// environment variable kpathsea or the engine read for its settings.
    /// A process that opens S₀ from disk configures its own run; `check_config`
    /// refuses S₀ where that differs. In a session the configuration is the
    /// session's (a host's job with other switches is another session).
    pub config: Vec<Setting>,
    /// The files kpathsea's configuration came from (texmf.cnf, the `ls-R`
    /// and alias databases, the fontmaps), signed when kpathsea read them
    /// (`kpseinputs::inputs`): a process that opens S₀ reads them anew, and
    /// a lookup the key's directories vouch for is not made again.
    pub config_files: Vec<(String, StatSig)>,
    /// What the last check that found every file and directory as recorded
    /// had asked.
    pub asked: AskedAll,
}

/// `Key::check_files`' last whole answer (`fswatch::Asked`), with how many
/// files and directories it was about. It is this process's: not stored, and
/// no part of what a key is.
#[derive(Clone, Debug, Default)]
pub struct AskedAll(Option<(crate::fswatch::Asked, [usize; 2])>);

impl PartialEq for AskedAll {
    fn eq(&self, _: &AskedAll) -> bool {
        true
    }
}

impl crate::persist::Codec for AskedAll {
    fn enc(&self, _: &mut Vec<u8>) {}
    fn dec(_: &mut crate::persist::Reader) -> Result<Self, String> {
        Ok(AskedAll::default())
    }
}

/// One entry of [`Key::config`]: what (`run`, `resolver`, or `$NAME` for an
/// environment variable) and its value (`None`: an unset variable).
pub type Setting = (String, Option<String>);

/// The environment variables the engine itself reads for what a run does
/// (kpathsea's own are noted as it reads them, `kpseinputs::env_reads`):
/// the time zone (`\time`, `\day`, the PDF dates), the programs found on
/// `PATH` (TeX Live, `\write18`'s commands), and the engine's switches
/// that choose files, formats or tools. (`SOURCE_DATE_EPOCH` and
/// `FORCE_SOURCE_DATE` have fields of their own.)
const ENGINE_ENV: &[&str] = &[
    "TZ",
    "PATH",
    "HOME",
    "TEXMF_OUTPUT_DIRECTORY",
    "FLASHTEX_RESOLVER",
    "FLASHTEX_BUNDLE",
    "FLASHTEX_TEXLIVE_BIN",
    "FLASHTEX_PROGNAME",
    "FLASHTEX_POOL",
    "FLASHTEX_FORMATS",
    "FLASHTEX_FORMAT_CACHE",
    "FLASHTEX_FORMAT_CACHE_DIR",
    "FLASHTEX_CONFINE_READS",
    "FLASHTEX_CONFINE_ROOTS",
    // (whether a search-path hit must lie in a root: an untrusted
    // project's host, #2026; not FLASHTEX_CONFINE_REFUSED, which names only
    // where refusals are listed and is each host's own)
    "FLASHTEX_CONFINE_SEARCH",
    "FLASHTEX_BIBTEX",
    "FLASHTEX_MAKEINDEX",
];

/// The process's configuration now, as [`Key::config`] and
/// [`Key::config_files`] hold it.
pub fn config_now() -> (Vec<Setting>, Vec<(String, StatSig)>) {
    let mut v: Vec<Setting> = vec![
        ("run".into(), Some(system::configuration())),
        ("resolver".into(), Some(system::resolver_description())),
    ];
    let mut names: std::collections::BTreeSet<String> =
        crate::kpseinputs::env_reads().into_iter().collect();
    names.extend(ENGINE_ENV.iter().map(|n| n.to_string()));
    for n in names {
        v.push((format!("${n}"), env_value(&n)));
    }
    (v, crate::kpseinputs::inputs())
}

/// Environment variable `name`'s value now, as the C library's `getenv`
/// sees it (`None` for a name no variable can have).
fn env_value(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['=', '\0']) {
        return None;
    }
    std::env::var_os(name).map(|v| v.to_string_lossy().into_owned())
}

crate::codec_struct!(Key {
    build,
    clock,
    day,
    source_date_epoch,
    force_source_date,
    first_line,
    job_name,
    files,
    prefixes,
    lookups,
    barriers,
    written,
    dirs,
    arm,
    config,
    config_files,
    asked
});

fn format_index(f: Format) -> u8 {
    Format::all().iter().position(|&x| x == f).unwrap_or(0) as u8
}

/// `FLASHTEX_PIN_CLOCK=SECONDS.MICROSECONDS`: pin the clock for this
/// process (both binaries), so that runs in different processes seed
/// `\pdfuniformdeviate` alike (the tests). Returns the pin.
pub fn pin_clock_from_env() -> Option<(i64, i32)> {
    let t = clock_from_env()?;
    crate::pdftex::utils::pin_clock(Some(t));
    crate::pdftex::utils::arm_pinned_seed();
    Some(t)
}

/// `FLASHTEX_PIN_CLOCK`'s clock, if set.
fn clock_from_env() -> Option<(i64, i32)> {
    let v = std::env::var("FLASHTEX_PIN_CLOCK").ok()?;
    let (s, m) = v.split_once('.').unwrap_or((&v, "0"));
    Some((s.parse().ok()?, format!("{m:0<6}")[..6].parse().ok()?))
}

/// The clock now: the system's, or `FLASHTEX_PIN_CLOCK`'s where the tests
/// inject one.
pub fn clock_now() -> (i64, i32) {
    clock_from_env().unwrap_or_else(|| {
        let d = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        (d.as_secs() as i64, d.subsec_micros() as i32)
    })
}

/// Whether a state whose run took the calendar day `then` (its `Key::day`,
/// or the session's) may stand for a run at `now` (DESIGN.md §13,
/// 2026-11-01): only on the same calendar day, `now` in the local time of
/// now (`pdftex::utils::calendar_day`; always where the date does not come
/// from the clock). The day is the one the state holds, not its clock
/// converted again, so a time zone changed in between cannot let another
/// date through. Every LaTeX run reads `\time`, `\day`, `\month`, `\year`
/// and the creation date before S₀ (expl3's date constants, at its
/// `\everyjob`), so a state of another day holds another `\today`; within
/// the day the preview keeps the state's `\time` and creation date, and an
/// export, a run of its own, is exact.
pub fn same_day(then: Option<(i32, i32, i32)>, now: (i64, i32)) -> Result<(), String> {
    if then != crate::pdftex::utils::calendar_day(now.0) {
        return Err("S0 was taken on another day".into());
    }
    Ok(())
}

/// The running executable's hash, once per process.
pub fn engine_build() -> [u64; 2] {
    static BUILD: std::sync::OnceLock<[u64; 2]> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        build_or_unique(
            std::env::current_exe()
                .ok()
                .and_then(|p| crate::persist::hash128_file(p.to_str()?, None).ok())
                .map(|(h, _)| h),
        )
    })
}

/// The executable's hash, or, where it could not be hashed, a value no
/// other process has (#2058 F9): a build that cannot be verified opens no
/// S₀ or S₁ another process stored, rather than passing for every other
/// unverified build (`[0, 0]` before).
fn build_or_unique(hash: Option<[u64; 2]>) -> [u64; 2] {
    hash.unwrap_or_else(|| {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        [
            u64::MAX,
            crate::persist::hash128(format!("{} {t} {n}", std::process::id()).as_bytes())[0],
        ]
    })
}

/// What a reader of a text file has seen past its offset (`peek`).
#[derive(Debug, PartialEq)]
enum Peek {
    Nothing,
    /// The byte at the offset: the line it read ended at a CR, and
    /// `read_tex_line` looked at the next byte for an LF.
    Byte,
    /// The end of the file: the reader is there, after a CR or a last byte
    /// that is not an LF (or in an empty file), so its last line ended at
    /// the end and text appended would have been part of it.
    End,
}

/// `incr::read_through`'s rule for a reader of `path` at `offset`, on the
/// file as it is.
fn peek(path: &str, offset: u64) -> Result<Peek, String> {
    use std::io::{Read, Seek};
    let mut f = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let len = f.metadata().map_err(|e| format!("{path}: {e}"))?.len();
    let before = match offset.checked_sub(1) {
        Some(i) if i < len => {
            let mut b = [0u8; 1];
            f.seek(std::io::SeekFrom::Start(i))
                .and_then(|_| f.read_exact(&mut b))
                .map_err(|e| format!("{path}: {e}"))?;
            Some(b[0])
        }
        _ => None,
    };
    Ok(match before {
        _ if offset >= len && before != Some(b'\n') => Peek::End,
        Some(b'\r') => Peek::Byte,
        _ => Peek::Nothing,
    })
}

/// [`peek`] on the bytes the run read (`FileRead::content`).
fn peek_in(c: &[u8], offset: u64) -> Peek {
    let len = c.len() as u64;
    let before = offset
        .checked_sub(1)
        .filter(|&i| i < len)
        .map(|i| c[i as usize]);
    match before {
        _ if offset >= len && before != Some(b'\n') => Peek::End,
        Some(b'\r') => Peek::Byte,
        _ => Peek::Nothing,
    }
}

/// Whether the file at `path` starts with `prefix`.
fn starts_with(path: &str, prefix: &[u8]) -> bool {
    use std::io::Read;
    let mut b = vec![0u8; prefix.len()];
    std::fs::File::open(path).is_ok_and(|mut f| f.read_exact(&mut b).is_ok()) && b == prefix
}

fn hash_prefix(path: &str, len: u64) -> Result<[u64; 2], String> {
    let (h, n) =
        crate::persist::hash128_file(path, Some(len)).map_err(|e| format!("{path}: {e}"))?;
    if n < len {
        return Err(format!("{path} is shorter than the {len} bytes read"));
    }
    Ok(h)
}

impl Key {
    /// Whether S₀ is still what a full run would reach: `Err` says why not.
    pub fn check(&self, session_clock: (i64, i32), first_line: &[u8]) -> Result<(), String> {
        self.check_fresh(session_clock, first_line).map(|_| ())
    }

    /// [`check`](Self::check), then keep the signatures it verified another
    /// way (by content, or by running the lookups again): taken before that
    /// test, they stand for the state it found unchanged. A signature taken
    /// within the modification-time tick of its file (`StatSig::racy`)
    /// proves nothing, so a key taken just after the run wrote its output
    /// directory would otherwise test by content, and run every lookup
    /// again, at every compile; with the fresh signatures, once the tick has
    /// passed, it does not.
    pub fn check_refresh(
        &mut self,
        session_clock: (i64, i32),
        first_line: &[u8],
    ) -> Result<(), String> {
        let fresh = self.check_fresh(session_clock, first_line)?;
        if let Some(a) = fresh.asked {
            self.asked = a;
        }
        for (i, s) in fresh.files {
            self.files[i].2 = s;
        }
        for (i, s) in fresh.prefixes {
            self.prefixes[i].3 = s;
        }
        if let Some(d) = fresh.dirs {
            for (i, s) in d.into_iter().enumerate() {
                self.dirs[i].1 = s;
            }
        }
        Ok(())
    }

    /// The test, and the signatures it verified by other means: (index,
    /// signature now) of files and prefixes compared by content, and every
    /// directory's signature when the lookups ran again and all held.
    // (merging #1551 into #1552's test: #1551's `check_run`, which a
    // preamble restart uses alone, and `check_files`; #1552's `Fresh`
    // signatures come out of `check_files`)
    fn check_fresh(&self, session_clock: (i64, i32), first_line: &[u8]) -> Result<Fresh, String> {
        self.check_run(session_clock, first_line)?;
        if let Some(b) = self.barriers.first() {
            return Err(format!("the preamble ran an external command ({b})"));
        }
        self.check_files()
    }

    /// The reads between `\document`'s start and the anchor (`arm`), for an
    /// S₀ with no checkpoint before it (one opened from disk, or the
    /// whole-run host's): each the same length, time or content.
    pub fn check_arm(&self) -> Result<(), String> {
        for (path, size, stamp, hash) in &self.arm {
            let same = match (size, stamp) {
                (Some(n), _) => std::fs::metadata(path).ok().map(|m| m.len()) == Some(*n),
                (_, Some(t)) => system::mtime_secs(path) == Some(*t),
                // (through a buffer: a hook may hash a large file)
                _ => {
                    crate::persist::hash128_file(path, None)
                        .ok()
                        .map(|(h, _)| h)
                        == Some(*hash)
                }
            };
            if !same {
                return Err(format!("{path}, read at the document's start, changed"));
            }
        }
        Ok(())
    }

    /// For an S₀ opened from disk: the configuration this process's run has
    /// (the switches `Session::new` configured, the resolver, the
    /// environment, kpathsea's configuration files) is the one S₀'s run had
    /// (`config`, #2058). Within a session it is the session's, and is not
    /// checked.
    pub fn check_config(&self) -> Result<(), String> {
        for (what, then) in &self.config {
            let now = match what.as_str() {
                "run" => Some(system::configuration()),
                "resolver" => Some(system::resolver_description()),
                w => match w.strip_prefix('$') {
                    Some(name) => env_value(name),
                    None => return Err(format!("S0's key has an unknown setting {w:?}")),
                },
            };
            if now != *then {
                return Err(match what.strip_prefix('$') {
                    Some(name) => format!("the environment variable {name} changed"),
                    None => format!("the run's configuration changed ({what})"),
                });
            }
        }
        for (path, sig) in &self.config_files {
            if StatSig::of(path).as_ref() != Some(sig) {
                return Err(format!("{path}, of kpathsea's configuration, changed"));
            }
        }
        Ok(())
    }

    /// For an S₀ opened from disk: the format a full run with this first
    /// line loads now is one S₀'s run read (`files`, which `check` compares
    /// by content). The word space S₀ holds starts from its run's format,
    /// and the format cache stores a rebuilt format (TeX Live updated) under
    /// a new name and keeps the old file a generation, so the old one,
    /// unchanged, passed `check` while a full run loaded the new one. In a
    /// session S₀ was made from the format this process loaded, which is
    /// taken as unchanged for the process (`system::format_file_now`).
    pub fn check_format(&self) -> Result<(), String> {
        let asked = system::format_asked(&self.first_line);
        let now = system::format_file_now(&asked)
            .ok_or_else(|| format!("the format {asked} is not found now"))?;
        if !self.files.iter().any(|(p, _, _)| *p == now) {
            return Err(format!("the format is another now ({now})"));
        }
        Ok(())
    }

    /// The part of `check` that is not about what the run read: the engine
    /// build, the clock, the date variables, the first line.
    pub fn check_run(&self, session_clock: (i64, i32), first_line: &[u8]) -> Result<(), String> {
        if self.build != engine_build() {
            return Err("the engine build changed".into());
        }
        if self.clock != session_clock {
            return Err("the pinned clock changed".into());
        }
        if self.source_date_epoch != std::env::var("SOURCE_DATE_EPOCH").ok()
            || self.force_source_date != std::env::var("FORCE_SOURCE_DATE").ok()
        {
            return Err("SOURCE_DATE_EPOCH or FORCE_SOURCE_DATE changed".into());
        }
        if self.first_line != first_line {
            return Err("the first line changed".into());
        }
        Ok(())
    }

    /// The part of `check` about the files and lookups the run read.
    fn check_files<'a>(&'a self) -> Result<Fresh, String> {
        let mut fresh = Fresh::default();
        // (TeX Live's files as the watches vouch for them: `fswatch`)
        let _check = crate::fswatch::check();
        // (the document's own files are open at S₀: their prefixes are looked
        // at every time)
        for (i, (path, len, hash, stat)) in self.prefixes.iter().enumerate() {
            let sig = crate::fswatch::sig(path);
            if sig.as_ref() == Some(stat) {
                continue;
            }
            if hash_prefix(path, *len).ok() != Some(*hash) {
                return Err(format!("{path} changed in the {len} bytes read before S0"));
            }
            if let Some(s) = sig {
                fresh.prefixes.push((i, s));
            }
        }
        // The files and directories below, asked of the watches only where
        // something changed since they were all as recorded
        // (`fswatch::Asked`).
        let counts = [self.files.len(), self.dirs.len()];
        if self
            .asked
            .0
            .as_ref()
            .is_some_and(|(a, n)| *n == counts && a.holds())
        {
            return Ok(fresh);
        }
        let recording = crate::fswatch::record();
        // One signature and one content hash per path: a preamble opens
        // many files more than once (beamer's: 432 reads of 189 files), and
        // the key lists every read. Each read is still compared with what
        // it recorded, against the file as this check found it.
        let mut sigs: HashMap<&str, Option<StatSig>> = HashMap::new();
        let mut sig_of = |path: &'a str| {
            *sigs
                .entry(path)
                .or_insert_with(|| crate::fswatch::sig(path))
        };
        let mut hashes: HashMap<&str, Option<[u64; 2]>> = HashMap::new();
        // A file both written before S₀ and read before it is keyed by
        // what was read; `rewrite_outputs` puts back what was written.
        for (i, (path, hash, stat)) in self.files.iter().enumerate() {
            let sig = sig_of(path);
            if sig.as_ref() == Some(stat) {
                continue;
            }
            let now = *hashes
                .entry(path)
                .or_insert_with(|| crate::hashcache::hash_file(path).ok());
            if now != Some(*hash) {
                return Err(format!("{path} changed"));
            }
            if let Some(s) = sig {
                fresh.files.push((i, s));
            }
        }
        // (taken before the lookups: a directory changed while they run
        // shows as changed next time)
        let now: Vec<Option<StatSig>> = self.dirs.iter().map(|(d, _)| system::dep_sig(d)).collect();
        let dirs_same = !self.dirs.is_empty()
            && self
                .dirs
                .iter()
                .zip(&now)
                .all(|((_, s), n)| n.as_ref() == Some(s));
        let asked = recording.finish();
        fresh.asked = Some(AskedAll(
            asked
                .filter(|a| dirs_same && !a.racy && fresh.files.is_empty())
                .map(|a| (a, counts)),
        ));
        if !dirs_same && std::env::var_os("FLASHTEX_FSWATCH_DEBUG").is_some() {
            for ((d, s), n) in self.dirs.iter().zip(&now) {
                if n.as_ref() != Some(s) {
                    eprintln!("[fswatch] key dir {d:?} differs: {s:?} now {n:?}");
                }
            }
        }
        // Whether the answers depend on nothing the key does not watch (a
        // lookup that finds the same may depend on more than when S₀ was
        // taken, #1562): if they do, the signatures stay as they were, and
        // every check makes the lookups again.
        let mut covered = true;
        // (LOOKUP-SKIP: each lookup checked against what it depends on,
        // and made again only where that does not show its answer)
        let mut verify = crate::lookupproof::Verifier::new();
        for (name, fmt, must, found) in self.lookups.iter().filter(|_| !dirs_same) {
            let l = Lookup {
                name: name.clone(),
                format: Format::all()[*fmt as usize],
                must_exist: *must,
                found: found.clone(),
            };
            let (again, deps) = verify.lookup_again_deps(&l);
            if again != *found {
                return Err(format!("looking up {name} finds another file now"));
            }
            let uncovered = deps
                .iter()
                .find(|(d, _)| !self.dirs.iter().any(|(x, _)| x == d));
            // (the first only: the signatures stay from then on)
            if let (true, Some((d, _))) = (covered, uncovered) {
                if std::env::var_os("FLASHTEX_FSWATCH_DEBUG").is_some() {
                    eprintln!(
                        "[fswatch] key lookup {name} depends on {d:?}, which the key does not watch"
                    );
                }
            }
            covered &= uncovered.is_none();
        }
        if !dirs_same && covered && now.iter().all(Option::is_some) {
            fresh.dirs = Some(now.into_iter().flatten().collect());
        }
        Ok(fresh)
    }
}

/// What [`Key::check_fresh`] verified other than by signature.
#[derive(Default)]
struct Fresh {
    files: Vec<(usize, StatSig)>,
    prefixes: Vec<(usize, StatSig)>,
    dirs: Option<Vec<StatSig>>,
    /// The key's next `asked` (`None`: the one it has holds).
    asked: Option<AskedAll>,
}

impl Key {
    /// Write back the files the run wrote and closed before S₀, where they
    /// differ (before resuming from S₀).
    pub fn rewrite_outputs(&self) -> Result<(), String> {
        for (p, d) in &self.written {
            if std::fs::read(p).ok().as_deref() != Some(&d[..]) {
                crate::system::write_whole(p, d)?;
            }
            // what S₀'s streams recorded: the engine's again
            crate::system::stamp_output(p);
        }
        Ok(())
    }
}

/// S₀ of a session: the checkpoint and its key.
pub struct S0 {
    pub id: CheckpointId,
    pub key: Key,
}

/// How one compile went.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// `cold` (full run), `s0` (restored S₀), `cold-after-invalid`, or
    /// `capacity::rerun_mode`'s.
    pub mode: String,
    pub status: i32,
    /// Why S₀ could not be used, if it could not.
    pub invalid: Option<String>,
    pub validate_s: f64,
    pub restore_s: f64,
    pub run_s: f64,
    pub total_s: f64,
    /// Time from the start of a cold run to S₀.
    pub s0_at_s: f64,
    /// Time the cold run spent taking checkpoints.
    pub checkpoint_s: f64,
    /// Time from the start of the compile to the end of the first shipout.
    pub first_page_s: f64,
    pub pages: usize,
    /// Bytes of undo log S₀ held when it was restored.
    pub log_bytes: usize,
    /// The checkpoints of a cold run (`Stats::json`).
    pub checkpoint_stats: Option<String>,
}

impl Report {
    pub fn json(&self) -> String {
        format!(
            "{{\"mode\":\"{}\",\"status\":{},\"invalid\":{},\"validate_s\":{:.6},\"restore_s\":{:.6},\"run_s\":{:.6},\"total_s\":{:.6},\"first_page_s\":{:.6},\"pages\":{},\"s0_at_s\":{:.6},\"checkpoint_s\":{:.6},\"log_bytes\":{}}}",
            self.mode,
            self.status,
            self.invalid
                .as_ref()
                .map(|s| format!("{s:?}"))
                .unwrap_or_else(|| "null".into()),
            self.validate_s,
            self.restore_s,
            self.run_s,
            self.total_s,
            self.first_page_s,
            self.pages,
            self.s0_at_s,
            self.checkpoint_s,
            self.log_bytes
        )
        .trim_end_matches('}')
        .to_string()
            + &format!(
                ",\"checkpoint_stats\":{}}}",
                self.checkpoint_stats.as_deref().unwrap_or("null")
            )
    }
}

/// One document's resident engine.
pub struct Session {
    pub g: Option<Box<Globals>>,
    first_line: Vec<u8>,
    clock: (i64, i32),
    pub s0: Option<S0>,
    /// Take a checkpoint after every shipout too (L2; off for L1).
    pub every_shipout: bool,
    /// Hash the state at every checkpoint (the bit-identity tests).
    pub hash_states: bool,
    /// S₀ was checked just now (by `open_s0`): the next compile need not.
    fresh: bool,
}

/// The first line `system::configure` makes of the arguments (texmfmp.c's
/// `topenin`), a plain file name in front quoted as it quotes it
/// (`get_input_file_name`): TeX reads `my paper.tex` as `my` without.
pub fn first_line_of(o: &RunOptions) -> Vec<u8> {
    let mut line: Vec<u8> = vec![];
    for (i, a) in o.args.iter().enumerate() {
        let name = (i == 0 && !a.starts_with(['&', '\\']))
            .then(|| system::normalize_quotes(a))
            .flatten();
        line.extend_from_slice(name.as_ref().unwrap_or(a).as_bytes());
        line.push(b' ');
    }
    while matches!(line.last(), Some(b' ' | b'\r' | b'\n')) {
        line.pop();
    }
    line
}

impl Session {
    /// Set the process up for the job `o` describes (pdfTeX's command line)
    /// and pin the clock for the session.
    pub fn new(o: RunOptions, clock: Option<(i64, i32)>) -> Session {
        let clock = clock.or_else(pin_clock_from_env).unwrap_or_else(|| {
            let d = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            (d.as_secs() as i64, d.subsec_micros() as i32)
        });
        crate::pdftex::utils::pin_clock(Some(clock));
        let first_line = first_line_of(&o);
        system::configure(o);
        system::capture_terminal(true);
        Session {
            g: None,
            first_line,
            clock,
            s0: None,
            every_shipout: false,
            hash_states: false,
            fresh: false,
        }
    }

    pub fn clock(&self) -> (i64, i32) {
        self.clock
    }

    /// The captured terminal of the last compile.
    pub fn terminal(&self) -> Vec<u8> {
        system::terminal_bytes()
    }

    /// Compile: from S₀ when its key still holds, else from the start.
    pub fn compile(&mut self) -> Result<Report, String> {
        let t0 = Instant::now();
        if let Some(s0) = &self.s0 {
            let v = if std::mem::take(&mut self.fresh) {
                Ok(())
            } else {
                s0.key
                    .check(self.clock, &self.first_line)
                    .and_then(|()| s0.key.check_arm())
            };
            let validate_s = t0.elapsed().as_secs_f64();
            match v {
                Ok(()) => {
                    let id = s0.id;
                    let t1 = Instant::now();
                    s0.key.rewrite_outputs()?;
                    let g = self.g.as_mut().unwrap();
                    let log_bytes = g.arena.log_bytes();
                    g.restore_discard(id)?;
                    g.note_shipouts(true);
                    let restore_s = t1.elapsed().as_secs_f64();
                    let t2 = Instant::now();
                    let status = g.resume_to_end()?;
                    // (#2309) a run that replayed calls and then ran out of
                    // main memory did not stop where pdfTeX does: again
                    // from the format, without replays (`crate::capacity`)
                    if crate::capacity::take_rerun(false) {
                        let mut r = self.cold()?;
                        r.mode = crate::capacity::rerun_mode().into();
                        r.total_s = t0.elapsed().as_secs_f64();
                        return Ok(r);
                    }
                    let run_s = t2.elapsed().as_secs_f64();
                    let times = g.layer().shipout_times.clone();
                    return Ok(Report {
                        first_page_s: times.first().map_or(0.0, |t| t + validate_s + restore_s),
                        pages: times.len(),
                        mode: "s0".into(),
                        status,
                        validate_s,
                        restore_s,
                        run_s,
                        total_s: t0.elapsed().as_secs_f64(),
                        log_bytes,
                        ..Report::default()
                    });
                }
                Err(why) => {
                    let mut r = self.cold()?;
                    r.mode = "cold-after-invalid".into();
                    r.invalid = Some(why);
                    r.validate_s = validate_s;
                    r.total_s = t0.elapsed().as_secs_f64();
                    return Ok(r);
                }
            }
        }
        self.cold()
    }

    /// A full run from the format, taking a new S₀.
    pub fn cold(&mut self) -> Result<Report, String> {
        let t0 = Instant::now();
        self.s0 = None;
        self.g = None;
        crate::pdftex::reset_state();
        crate::pdftex::utils::arm_pinned_seed();
        system::truncate_terminal(0);
        crate::diag::reset();
        system::truncate_external_effects(0);
        // (and its own missfont.log notes: none yet, not the last run's)
        system::set_missfont(&[]);
        system::record_reads(true);
        system::set_command_line(vec![self.first_line.clone()]);
        crate::capacity::new_run();
        let mut g = Globals::new();
        g.arm_begin_document();
        g.checkpoint_every_shipout(self.every_shipout);
        g.note_shipouts(true);
        g.layer().hash_states = self.hash_states;
        let status = g.run_to_end();
        system::record_reads(false);
        let status = status?;
        // (#2309, as in `compile`: replays are off for the second run, so it
        // is not made a third time)
        if crate::capacity::take_rerun(false) {
            drop(g);
            let mut r = self.cold()?;
            r.mode = crate::capacity::rerun_mode().into();
            r.total_s = t0.elapsed().as_secs_f64();
            return Ok(r);
        }
        let run_s = t0.elapsed().as_secs_f64();
        let (s0_id, reads, checkpoint_s, errors) = {
            let l = g.layer();
            (l.s0, l.s0_reads.take(), l.seconds, l.errors.clone())
        };
        let times = g.layer().shipout_times.clone();
        let stats = g.layer().stats.json();
        let mut s0_at_s = 0.0;
        if let (Some(id), Some(reads)) = (s0_id, reads) {
            s0_at_s = g.layer().s0_elapsed;
            let rec = g.record_of(id)?;
            match self.make_key(&mut g, id, &rec, reads) {
                Ok(key) => self.s0 = Some(S0 { id, key }),
                Err(e) => eprintln!("flashtex-host: no S0: {e}"),
            }
        } else if let Some(e) = errors.first() {
            eprintln!("flashtex-host: no S0: {e}");
        }
        self.g = Some(g);
        Ok(Report {
            mode: "cold".into(),
            status,
            first_page_s: times.first().copied().unwrap_or(0.0),
            pages: times.len(),
            checkpoint_stats: Some(stats),
            run_s,
            total_s: t0.elapsed().as_secs_f64(),
            s0_at_s,
            checkpoint_s,
            ..Report::default()
        })
    }

    fn make_key(
        &self,
        g: &mut Globals,
        id: CheckpointId,
        rec: &ExtRecord,
        reads: system::ReadLog,
    ) -> Result<Key, String> {
        make_key(g, id, rec, &reads, self.clock, &self.first_line)
    }
}

/// Files with their content (S₀'s key's `written`).
pub type Written = Vec<(String, Vec<u8>)>;

/// The files a run had written and closed at checkpoint `rec` (`reads`:
/// what it had read and written so far, or more), with their content on
/// disk now: S₀'s key's `written`, read when the checkpoint is taken
/// (`Layer::written_at`).
pub fn written_before(rec: &ExtRecord, reads: &system::ReadLog) -> Result<Written, String> {
    let no = if rec.reads == (0, 0, 0) {
        reads.outputs.len()
    } else {
        rec.reads.2
    };
    let mut written = vec![];
    for p in &reads.outputs[..no.min(reads.outputs.len())] {
        let open = rec
            .files
            .iter()
            .any(|f| matches!(&f.stream, Stream::Out { path, .. } if path == p));
        if !open {
            let d = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
            written.push((p.clone(), d));
        }
    }
    Ok(written)
}

/// A whole read (`system::note_whole_read`) the run made after
/// `\document`'s body was pushed (`Layer::arm_reads`), before S₀'s anchor:
/// `\document`'s `\IfFileExists{\jobname.aux}` (l3's lookup takes the
/// file's `\pdffilesize`). The anchor is the `.aux` point, and the `.aux`
/// is the journal's (L5, `crate::readset`), not S₀'s key's: such a read is
/// left out of the key, and the session checks it with the journal
/// (`incr::Session::take_s0`'s list of files not keyed whole).
pub fn whole_after_arm(arm: Option<usize>, i: usize, f: &system::FileRead) -> bool {
    f.closed_at == Some(u64::MAX) && arm.is_some_and(|a| i >= a)
}

/// `Key::arm` of the reads `files`, from the one at `from` on
/// ([`whole_after_arm`]).
pub fn arm_reads(
    files: &[std::sync::Arc<system::FileRead>],
    from: usize,
    arm: Option<usize>,
) -> Vec<ArmRead> {
    files
        .iter()
        .enumerate()
        .skip(from)
        .filter(|(i, f)| whole_after_arm(arm, *i, f))
        .map(|(_, f)| {
            let hash = match (&f.content, f.hash) {
                (Some(c), [0, 0]) => crate::persist::hash128(c),
                (_, h) => h,
            };
            (f.path.clone(), f.size, f.stamp, hash)
        })
        .collect()
}

/// S₀'s key: what the run read before S₀ (`reads`, whose files and lookups
/// may run past S₀: only the first `rec.reads` count), with S₀'s host
/// record `rec`.
pub fn make_key(
    g: &mut Globals,
    id: CheckpointId,
    rec: &ExtRecord,
    reads: &system::ReadLog,
    clock: (i64, i32),
    first_line: &[u8],
) -> Result<Key, String> {
    make_key_from(g, id, rec, reads, (0, 0), clock, first_line)
}

/// [`make_key`] over the reads from `from` (files, lookups of `reads`) up
/// to `rec`'s: S₁'s key (`s1`), which S₀'s key covers the reads before.
/// Its `written` is every file written and closed before `rec`.
pub fn make_key_from(
    g: &mut Globals,
    id: CheckpointId,
    rec: &ExtRecord,
    reads: &system::ReadLog,
    from: (usize, usize),
    clock: (i64, i32),
    first_line: &[u8],
) -> Result<Key, String> {
    {
        let mut prefixes = vec![];
        let mut open_paths = vec![];
        // (a stream that has looked at the end of its file: keyed whole)
        let mut at_end: Vec<(String, [u64; 2], StatSig)> = vec![];
        // The read of each file open at the checkpoint, as the journal has
        // it: its content and signature when the run opened it. The key
        // is taken after the run (`incr::Session::take_s0`), and the file
        // may have changed on disk since the run read it (saved while a
        // compile ran, lane edit-fuzz `atc4`): keyed by the disk then, S₀
        // held the old text's lookahead line under a key of the new text,
        // and the next pass restarted there and read the new text from the
        // old line's end (`\setlength{\parsk` lost).
        let n_reads = if rec.reads == (0, 0, 0) {
            reads.files.len()
        } else {
            rec.reads.0.min(reads.files.len())
        };
        let open_read = |path: &str| {
            reads.files[..n_reads]
                .iter()
                .rev()
                .find(|f| f.path == path && f.closed_at.is_none())
        };
        for f in &rec.files {
            if let Stream::In { path, offset } = &f.stream {
                // A reader at `offset` has seen one byte more where the line
                // it read ended at a CR (`read_tex_line` peeked for an LF) or
                // at the end of a file whose last byte is not an LF
                // (`incr::read_through`): text appended there extends that
                // line, or adds one, which the prefix alone does not show
                // (lane REVIEW-INCR, `tests/incremental.rs`). Keyed by one
                // byte more, or, at the end, by the whole file.
                let read = open_read(path);
                let content = read.and_then(|r| r.content.clone());
                let (peeked, stat) = match (&content, read) {
                    (Some(c), Some(r)) => (peek_in(c, *offset), r.stat),
                    _ => (peek(path, *offset)?, StatSig::of(path).unwrap_or_default()),
                };
                let len = match peeked {
                    Peek::Nothing => *offset,
                    Peek::Byte => *offset + 1,
                    Peek::End => {
                        let whole = match &content {
                            Some(c) => crate::persist::hash128(c),
                            None => {
                                crate::persist::hash128_file(path, None)
                                    .map_err(|e| format!("{path}: {e}"))?
                                    .0
                            }
                        };
                        at_end.push((path.clone(), whole, stat));
                        *offset
                    }
                };
                let hash = match &content {
                    Some(c) => {
                        let c = c.get(..len as usize).ok_or_else(|| {
                            format!("{path} is shorter than the {len} bytes read")
                        })?;
                        crate::persist::hash128(c)
                    }
                    None => hash_prefix(path, len)?,
                };
                prefixes.push((path.clone(), len, hash, stat));
                open_paths.push(path.clone());
            }
        }
        let (nf, nl, _) = if rec.reads == (0, 0, 0) {
            (reads.files.len(), reads.lookups.len(), reads.outputs.len())
        } else {
            rec.reads
        };
        // As they were at the checkpoint (`written_at`, taken there), not
        // as the end of the run left them.
        let wa = &mut g.layer().written_at;
        let written = match wa.iter().position(|(i, _)| *i == id) {
            Some(k) => wa.swap_remove(k).1,
            None => written_before(rec, reads)?,
        };
        // A file open at S₀ is keyed by the prefix consumed, unless the run
        // also read all of it at once (`\pdffilesize{\jobname.tex}`:
        // `system::note_whole_read`): then by all of it. A read of its
        // modification time (`\pdffilemoddate`, `FileRead::stamp`) is keyed
        // by the time too: mixed into the hash, so that a file whose time
        // changed fails the test by content (and the session finds the
        // read in `changes`).
        // (a whole read after `\document`'s body was pushed, before the
        // anchor -- its `\IfFileExists{\jobname.aux}` -- is the journal's:
        // `whole_after_arm`)
        // (S₁'s key, from S₀'s counts on: its whole reads are the body's,
        // keyed by content like any other)
        let arm = g.layer().arm_reads.filter(|_| from == (0, 0));
        // An earlier read of a file open here, closed again after its first
        // `n` bytes (a first `\input` of it; `\openin`, `\read`, `\closein`:
        // `system::note_close`), is keyed by what it saw, as the session's
        // restart test takes it (`incr::consumed_nothing_changed`): the
        // first `n + 1` bytes (a line ended at `n` may have looked at the
        // next byte, `incr::read_through`), or the whole file where that is
        // past its end. Left out (the filter below drops every other read
        // of a file open here), a preamble that read its own source to the
        // end kept what it found there after a change past S₀'s position in
        // it (lane REVIEW-INCR, `tests/incremental.rs`).
        let mut closed_prefixes: Vec<(String, u64, [u64; 2], StatSig)> = vec![];
        let mut closed_whole: Vec<(String, [u64; 2], StatSig)> = vec![];
        for f in reads.files[..nf.min(reads.files.len())].iter().skip(from.0) {
            let Some(n) = f.closed_at.filter(|&n| n != u64::MAX) else {
                continue;
            };
            if !open_paths.contains(&f.path) {
                continue;
            }
            let want = n.saturating_add(1);
            match &f.content {
                Some(c) if want <= c.len() as u64 => {
                    let k = (
                        f.path.clone(),
                        want,
                        crate::persist::hash128(&c[..want as usize]),
                        f.stat,
                    );
                    if !closed_prefixes.contains(&k) {
                        closed_prefixes.push(k);
                    }
                }
                c => {
                    let hash = match (c, f.hash) {
                        (Some(c), [0, 0]) => crate::persist::hash128(c),
                        (_, h) => h,
                    };
                    let k = (f.path.clone(), hash, f.stat);
                    if !closed_whole.contains(&k) {
                        closed_whole.push(k);
                    }
                }
            }
        }
        prefixes.extend(closed_prefixes);
        let mut files: Vec<(String, [u64; 2], StatSig)> = reads.files[..nf.min(reads.files.len())]
            .iter()
            .enumerate()
            .skip(from.0)
            .filter(|(i, f)| !whole_after_arm(arm, *i, f))
            .map(|(_, f)| f)
            .filter(|f| !open_paths.contains(&f.path) || f.closed_at == Some(u64::MAX))
            .map(|f| {
                let hash = match (&f.content, f.hash) {
                    (Some(c), [0, 0]) => crate::persist::hash128(c),
                    (_, h) => h,
                };
                let hash = match f.stamp {
                    Some(t) => [
                        hash[0] ^ (t as u64).rotate_left(17) ^ 0x5354_414d_5000_0000,
                        hash[1],
                    ],
                    None => hash,
                };
                (f.path.clone(), hash, f.stat)
            })
            .collect();
        files.extend(closed_whole);
        files.extend(at_end);
        // (the journal lists a repeated lookup each time; the key once)
        let mut lookup_seen = std::collections::HashSet::new();
        let hi = nl.min(reads.lookups.len());
        let lookups: Vec<(String, u8, Option<bool>, Option<String>)> = reads.lookups
            [from.1.min(hi)..hi]
            .iter()
            .filter(|l| {
                lookup_seen.insert((
                    l.name.clone(),
                    format_index(l.format),
                    l.must_exist,
                    l.found.clone(),
                ))
            })
            .map(|l| {
                (
                    l.name.clone(),
                    format_index(l.format),
                    l.must_exist,
                    l.found.clone(),
                )
            })
            .collect();
        let job_name = if g.job_name > 0 {
            String::from_utf8_lossy(&g.str_bytes(g.job_name)).into_owned()
        } else {
            String::new()
        };
        let dirs = reads.dirs.clone();
        let arm = arm_reads(&reads.files[..nf.min(reads.files.len())], from.0, arm);
        let (config, config_files) = config_now();
        Ok(Key {
            arm,
            config,
            config_files,
            asked: AskedAll::default(),
            build: engine_build(),
            clock,
            day: crate::pdftex::utils::calendar_day(clock.0),
            source_date_epoch: std::env::var("SOURCE_DATE_EPOCH").ok(),
            force_source_date: std::env::var("FORCE_SOURCE_DATE").ok(),
            first_line: first_line.to_vec(),
            job_name,
            files,
            prefixes,
            lookups,
            // Only the commands run before S₀, as files and lookups are cut
            // to `rec.reads`: a `\write18` in the body (imakeidx's makeindex
            // at `\printindex`) is the body's, which every run from S₀ runs
            // again, and leaves S₀ what a full run would reach. Counted by
            // S₀'s own record (`rec.effects_len`, the effects a cold run had
            // executed when it took S₀), not by the journal, which notes a
            // barrier only while a read log is active; named from the
            // effects list where it still holds them.
            barriers: system::barriers_before(rec.effects_len),
            written,
            dirs,
        })
    }
}

impl Session {
    // ---- persistence -----------------------------------------------------

    /// Write S₀ to `path`. Returns (bytes of the file, bytes allocated on
    /// disk).
    pub fn save_s0(&mut self, path: &str) -> Result<(u64, u64), String> {
        let s0 = self.s0.as_ref().ok_or("no S0 to save")?;
        let (id, key) = (s0.id, s0.key.clone());
        let g = self.g.as_mut().unwrap();
        write_s0(g, id, &key, path)
    }

    /// A session whose S₀ comes from `path` (written by `save_s0`, in this
    /// or another process). `Err` if the file does not fit this engine or
    /// S₀'s key no longer holds; the caller then starts with `cold`.
    pub fn open_s0(o: RunOptions, path: &str) -> Result<(Session, OpenReport), String> {
        // (`-recorder`: every run is cold, #2291; `incr::Session::open_s1`)
        if o.recorder {
            return Err("-recorder: S0 is not opened, every run is cold (#2291)".into());
        }
        // (whether the run that left S₀ replayed is not known)
        crate::capacity::unknown_history();
        let mut s: Option<Session> = None;
        let (g, s0, rep) = read_s0(path, &mut |key| {
            same_day(key.day, clock_now())?;
            // (the signatures a check took once the output directory
            // settled: `settled`)
            settled::apply(&settled::path_for(std::path::Path::new(path)), key);
            let t = Session::new(o.clone(), Some(key.clock));
            // (first: the cheapest, and it names what changed)
            key.check_config()?;
            outs::mend(std::path::Path::new(path), key);
            key.check(t.clock, &t.first_line)?;
            key.check_format()?;
            key.check_arm()?;
            s = Some(t);
            Ok(())
        })?;
        let mut s = s.ok_or("S0 was not opened")?;
        s.g = Some(g);
        s.s0 = Some(s0);
        s.fresh = true;
        Ok((s, rep))
    }
}

/// Write S₀ (checkpoint `id` of `g`, with its key) to `path`. Returns (bytes
/// of the file, bytes allocated on disk).
pub fn write_s0(
    g: &mut Globals,
    id: CheckpointId,
    key: &Key,
    path: &str,
) -> Result<(u64, u64), String> {
    prepare_s0(g, id, key)?.write(path, &|| false)
}

/// Appends to an S₀ header, on whichever thread writes the file.
type Encode = Box<dyn FnOnce(&mut Vec<u8>) + Send>;

/// S₀ taken out of the engine for writing ([`prepare_s0`]): everything the
/// file holds, so that [`S0Image::write`] needs nothing of the engine and may
/// run on another thread ([`s0write`]) while the engine goes on.
pub struct S0Image {
    /// The header up to the definition sites.
    head: Vec<u8>,
    /// Encodes the rest of the header up to the list of nonzero chunks
    /// (which the write works out): the definition sites, made from the
    /// table taken at S₀ (5.6 MB and 96 M instructions on a beamer deck's
    /// preamble), the output opens and the space's sizes.
    tail: Encode,
    /// Every chunk ever written, ascending, and its bytes at S₀ (the
    /// display list's side table blanked), `CHUNK_BYTES` each in `data`.
    chunks: Vec<u32>,
    data: Scratch,
    /// Keep the chunks that are all zero too (S₁'s, which are written over
    /// S₀'s: `s1`); S₀'s space starts zero, and leaves them out.
    all: bool,
    /// Lane REOPEN-2: the chunks back to back after the header (S₁'s and a
    /// ladder's rungs, whose chunks a reopen copies, never maps: `s1`),
    /// not in whole `S0_PAGE` pages (an S₁ of 2,375 scattered chunks took
    /// 5.1 MB of pages for 2.4 MB of chunks). The list of pages is empty.
    dense: bool,
}

/// A buffer of its own pages (`os::alloc_zeroed`), given back to the system
/// when dropped (`os::free`). S₀'s copy of the chunks (17–28 MB) lives in
/// one: in the C allocator, the freed copy stayed in the footprint (macOS
/// keeps freed blocks: a blank document's host went from 55–60 to 84–90 MB
/// after #1749; lane MEM-BASELINE, docs/evidence/mem-baseline-2026-10-09/).
pub(crate) struct Scratch {
    ptr: *mut u8,
    len: usize,
}

// SAFETY: the pages are owned by the value alone.
unsafe impl Send for Scratch {}

impl Scratch {
    /// `len` zero bytes.
    pub(crate) fn zeroed(len: usize) -> Scratch {
        let ptr = if len == 0 {
            std::ptr::NonNull::dangling().as_ptr()
        } else {
            crate::os::alloc_zeroed(len)
        };
        Scratch { ptr, len }
    }

    #[cfg(test)]
    pub(crate) fn from_slice(d: &[u8]) -> Scratch {
        let mut s = Scratch::zeroed(d.len());
        s.copy_from_slice(d);
        s
    }
}

impl std::ops::Deref for Scratch {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: `len` bytes from `alloc_zeroed` (or none), owned.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl std::ops::DerefMut for Scratch {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and `&mut self` is the only access.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.len > 0 {
            // SAFETY: from `alloc_zeroed` with this length, unused from now on.
            unsafe { crate::os::free(self.ptr, self.len) }
        }
    }
}

/// Take S₀ (checkpoint `id` of `g`, with its key) out of the engine for
/// writing: the header (but its definition sites, of which a table is
/// taken) and a copy of the chunks, on the engine's thread; the sites, the
/// scan for zero chunks, the file and its rename are the write's.
pub fn prepare_s0(g: &mut Globals, id: CheckpointId, key: &Key) -> Result<S0Image, String> {
    let mut rec = g.record_of(id)?;
    // The output files' contents up to their length at S₀, and the
    // terminal's.
    let mut outputs: Vec<(String, Vec<u8>)> = vec![];
    for f in &rec.files {
        if let Stream::Out { path, len, .. } = &f.stream {
            let d = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let p = d
                .get(..*len as usize)
                .ok_or_else(|| format!("{path} is shorter than at S0"))?;
            outputs.push((path.clone(), p.to_vec()));
        }
    }
    let terminal = system::terminal_bytes();
    let terminal = terminal
        .get(..rec.terminal_len)
        .ok_or("the terminal is shorter than at S0")?
        .to_vec();
    let view = g.arena.view_at(id)?;
    // The display list's side table (changes/displaylist.ch) is left out
    // of the space: its entries name source spans of this process
    // (`crate::displaylist`), which a new process numbers afresh. It goes
    // by place instead (v16, `displaylist::SidePlaces`), so that the nodes
    // made before S₀ keep their source spans.
    let side = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "dl_side")
        .map_or(0..0, |r| r.off..r.off + r.bytes);
    // Nor is the read-set (PREAMBLE-PATCH: a run restarted in the preamble
    // reads from its restart on, `incr::PrePatch`): a process that opens S₀
    // has no read-set, and its run begins to read at the `.aux` close, as
    // every run from S₀ did before, with nothing marked read.
    let seen = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "rs_seen")
        .map_or(0..0, |r| r.off..r.off + r.bytes);
    let rs_on = crate::readset::layout()
        .iter()
        .find(|s| s.name == "rs_on")
        .map_or(0..0, |s| s.off..s.off + s.size);
    rec.rs = 0;
    let chunks: Vec<u32> = (0..g.arena.chunks())
        .filter(|&c| g.arena.touched(c))
        .map(|c| c as u32)
        .collect();
    let mut data = Scratch::zeroed(chunks.len() * CHUNK_BYTES);
    // (the side table's nonzero entries, which the space leaves out: by
    // place, `displaylist::SidePlaces`)
    let mut side_words: Vec<(u32, u64)> = vec![];
    for (to, &c) in data
        .as_chunks_mut::<CHUNK_BYTES>()
        .0
        .iter_mut()
        .zip(&chunks)
    {
        let c = c as usize;
        to.copy_from_slice(view.chunk(c));
        let (lo, hi) = (c * CHUNK_BYTES, (c + 1) * CHUNK_BYTES);
        if hi > side.start && lo < side.end {
            let (a, b) = (side.start.max(lo), side.end.min(hi));
            for (k, w) in to[a - lo..b - lo].as_chunks::<8>().0.iter().enumerate() {
                let v = u64::from_ne_bytes(*w);
                if v != 0 {
                    side_words.push((((a - side.start) / 8 + k) as u32, v));
                }
            }
        }
        for z in [&side, &seen, &rs_on] {
            if hi > z.start && lo < z.end {
                to[z.start.max(lo) - lo..z.end.min(hi) - lo].fill(0);
            }
        }
    }
    let mut head = vec![];
    MAGIC.to_vec().enc(&mut head);
    key.enc(&mut head);
    rec.enc(&mut head);
    outputs.enc(&mut head);
    terminal.enc(&mut head);
    // The diagnostics side channel's notes up to S₀ and the definition
    // sites (`crate::diag`), so that a reopened document reports what
    // a full run reports.
    let notes = crate::diag::notes();
    notes
        .get(..rec.notes)
        .unwrap_or(&notes[..])
        .iter()
        .map(|n| (**n).clone())
        .collect::<Vec<crate::diag::Note>>()
        .enc(&mut head);
    let sites = crate::diag::sites_at(id);
    // The files opened for output before S₀, by name: a process that
    // opens S₀ must know them (`system::rewritten_at`: a file the
    // preamble wrote and the body writes again, #1348).
    let opens = system::opens_since(0)
        .get(..rec.opens)
        .ok_or("the output opens are fewer than at S0")?
        .to_vec();
    let sizes = (g.arena.len_bytes() as u64, g.arena.scalar_bytes() as u64);
    // The forms the preamble wrote (`\immediate\pdfxform`: pgf's
    // shadings), which a process that opens S₀ never writes and its pages
    // draw (`displaylist::KeptForm`).
    let forms =
        crate::displaylist::kept_forms_at(id).ok_or("the forms written by S0 are not known")?;
    let side_places = crate::displaylist::side_places(side_words.into_iter());
    let tail: Encode = Box::new(move |head: &mut Vec<u8>| {
        sites.enc(head);
        opens.enc(head);
        sizes.0.enc(head);
        sizes.1.enc(head);
        forms.enc(head);
        side_places.enc(head);
    });
    Ok(S0Image {
        head,
        tail,
        chunks,
        data,
        all: false,
        dense: false,
    })
}

impl S0Image {
    /// The bytes it holds in memory (the copy of the chunks).
    pub fn bytes(&self) -> usize {
        self.data.len() + self.head.len()
    }

    /// Write the file to `path`, through a temporary file of this writer's
    /// own and a rename, so that `path` is always a whole S₀ or what it was:
    /// the header, the lists of the nonzero chunks and of the pages
    /// (`S0_PAGE` bytes of the space) holding them, then those pages whole,
    /// `S0_PAGE`-aligned, in index order (v5: a reopen maps them).
    /// `cancelled` is asked as the pages go out: once it says
    /// yes, the write stops and the temporary file goes. Returns (bytes of
    /// the file, bytes allocated on disk).
    pub fn write(self, path: &str, cancelled: &dyn Fn() -> bool) -> Result<(u64, u64), String> {
        let S0Image {
            mut head,
            tail,
            chunks,
            data,
            all,
            dense,
        } = self;
        tail(&mut head);
        let nonzero = |d: &[u8]| {
            d.as_chunks::<8>()
                .0
                .iter()
                .any(|w| u64::from_ne_bytes(*w) != 0)
        };
        let (present, at): (Vec<u32>, Vec<usize>) = chunks
            .iter()
            .enumerate()
            .filter(|&(i, _)| all || nonzero(&data[i * CHUNK_BYTES..(i + 1) * CHUNK_BYTES]))
            .map(|(i, &c)| (c, i))
            .unzip();
        present.enc(&mut head);
        // The pages of the space that hold present chunks, each whole
        // (`S0_PAGE` bytes, its absent chunks zero) at an `S0_PAGE`-aligned
        // offset, so that a process opening S₀ maps them into its space
        // instead of copying them (`Arena::map_pages`; lane MEM-BASELINE).
        let per = (S0_PAGE / CHUNK_BYTES) as u32;
        let mut pages: Vec<u32> = match dense {
            true => vec![],
            false => present.iter().map(|&c| c / per).collect(),
        };
        pages.dedup();
        pages.enc(&mut head);
        // What the file holds, by hash (`data_hash`): an S1 written over
        // this file names it so (`s1::Head::s0_data`; lane REVIEW).
        data_hash(&present, &data).enc(&mut head);
        let data_off = (8 + head.len()).next_multiple_of(S0_PAGE) as u64;
        use std::io::Write;
        // (a name of this writer's own, the process's and the time's: a
        // file being written is never one another writer writes or another
        // process maps, `os::map_file_over`)
        // Created new, never opened as it is: no other writer can truncate
        // or write into it (a name already there gets another suffix).
        // (and the ones of writers that died writing this path, which
        // nothing else removes: `remove_dead_tmps`)
        remove_dead_tmps(path);
        let (tmp, f) = {
            let mut k = 0u32;
            loop {
                let tmp = format!(
                    "{path}.{}.{}.{k}.tmp",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_nanos())
                );
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)
                {
                    Ok(f) => break (tmp, f),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && k < 100 => k += 1,
                    Err(e) => return Err(format!("{tmp}: {e}")),
                }
            }
        };
        let gone = |e: String| {
            let _ = std::fs::remove_file(&tmp);
            e
        };
        let len = data_off as usize
            + match dense {
                true => at.len() * CHUNK_BYTES,
                false => pages.len() * S0_PAGE,
            };
        let f = std::io::BufWriter::with_capacity(1 << 20, f);
        let mut f = crate::persist::Sealed::new(f, len as u64);
        let pad = vec![0u8; data_off as usize - 8 - head.len()];
        f.write_all(&(head.len() as u64).to_le_bytes())
            .and_then(|_| f.write_all(&head))
            .and_then(|_| f.write_all(&pad))
            .map_err(|e| gone(format!("{tmp}: {e}")))?;
        // (dense: the present chunks, in index order, back to back)
        if dense {
            for (k, &i) in at.iter().enumerate() {
                if k % 1024 == 0 && cancelled() {
                    drop(f);
                    return Err(gone("superseded".into()));
                }
                f.write_all(&data[i * CHUNK_BYTES..(i + 1) * CHUNK_BYTES])
                    .map_err(|e| gone(format!("{tmp}: {e}")))?;
            }
        }
        // The pages, in index order: present chunks, zeros for the rest.
        let zero = [0u8; CHUNK_BYTES];
        let mut next = present.iter().zip(&at).peekable();
        for (k, &pg) in pages.iter().enumerate() {
            if k % 64 == 0 && cancelled() {
                drop(f);
                return Err(gone("superseded".into()));
            }
            for c in pg * per..(pg + 1) * per {
                let d = match next.peek() {
                    Some(&(&pc, &i)) if pc == c => {
                        next.next();
                        &data[i * CHUNK_BYTES..(i + 1) * CHUNK_BYTES]
                    }
                    _ => &zero[..],
                };
                f.write_all(d).map_err(|e| gone(format!("{tmp}: {e}")))?;
            }
        }
        drop(data);
        let f = f.finish().map_err(|e| gone(format!("{tmp}: {e}")))?;
        let f = f.into_inner().map_err(|e| gone(format!("{tmp}: {e}")))?;
        // (a file whose sync failed may not be on disk as written: never
        // renamed over the one that is)
        f.sync_all().map_err(|e| gone(format!("{tmp}: {e}")))?;
        drop(f);
        if cancelled() {
            return Err(gone("superseded".into()));
        }
        std::fs::rename(&tmp, path).map_err(|e| gone(format!("{path}: {e}")))?;
        let m = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
        #[cfg(unix)]
        let on_disk = std::os::unix::fs::MetadataExt::blocks(&m) * 512;
        #[cfg(not(unix))]
        let on_disk = m.len();
        Ok((m.len(), on_disk))
    }
}

/// The hash of an S₀ (or S₁) file's chunks: the list of those present and
/// every chunk's bytes as the image holds them. Two files with one key and
/// other bytes (a same-key S₀ written again: a preamble edit and its
/// revert, PREAMBLE-FAST's retake) have other hashes.
pub(crate) fn data_hash(present: &[u32], data: &[u8]) -> [u64; 2] {
    let mut b = vec![];
    present.to_vec().enc(&mut b);
    let h = crate::persist::hash128(data);
    b.extend_from_slice(&h[0].to_le_bytes());
    b.extend_from_slice(&h[1].to_le_bytes());
    crate::persist::hash128(&b)
}

/// Remove the temporary files of `path`'s writers that died before
/// renaming them (`S0Image::write`'s `PATH.PID.NANOS.K.tmp`): a host killed
/// or cut off at exit with a save pending, a crash, a reboot. Each is a
/// partial S₀ or S₁ (tens of megabytes) that nothing opens; left, they
/// piled up in the cache. Only names of exactly that form, of a process
/// that no longer runs (`kill(pid, 0)` finds none) other than this one: a
/// live writer's file is never touched. Elsewhere than Unix nothing is
/// removed.
pub fn remove_dead_tmps(path: &str) {
    #[cfg(unix)]
    {
        let p = std::path::Path::new(path);
        let (Some(dir), Some(name)) = (p.parent(), p.file_name().and_then(|n| n.to_str())) else {
            return;
        };
        let dir = if dir.as_os_str().is_empty() {
            std::path::Path::new(".")
        } else {
            dir
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let me = std::process::id();
        for e in entries.flatten() {
            let n = e.file_name();
            let Some(rest) = n
                .to_str()
                .and_then(|n| n.strip_prefix(name))
                .and_then(|r| r.strip_prefix('.'))
                .and_then(|r| r.strip_suffix(".tmp"))
            else {
                continue;
            };
            let parts: Vec<&str> = rest.split('.').collect();
            let [pid, nanos, k] = parts[..] else {
                continue;
            };
            let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            if !(numeric(pid) && numeric(nanos) && numeric(k)) {
                continue;
            }
            let Ok(pid) = pid.parse::<u32>() else {
                continue;
            };
            if pid == me || pid == 0 || pid > i32::MAX as u32 {
                continue;
            }
            // (ESRCH: no such process; EPERM says one runs)
            let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0
                || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH);
            if !alive {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Open the S₀ file at `path` into a new engine. `prepare` runs once the
/// header is read, with S₀'s key: it sets the process up for the job (the
/// first time, kpathsea's start-up) and checks the key; its time is the
/// report's `config_s`.
pub fn read_s0(
    path: &str,
    prepare: &mut dyn FnMut(&mut Key) -> Result<(), String>,
) -> Result<(Box<Globals>, S0, OpenReport), String> {
    read_s0_keeping(path, false, prepare)
}

/// [`read_s0`], and with `keep_pdf` (a stored S₁ is to be checked next) a
/// PDF S₀ has open stays as it is on disk when it starts with S₀'s bytes
/// of it: S₁ verifies the PDF the last run left by its prefix and cuts it
/// at its own length (`s1::File::check`, `load_into`), and S₀'s bytes
/// written over it left nothing to verify (lane REOPEN-3: every reopen of
/// a document whose preamble opens the PDF, a beamer one's, refused S₁).
/// The file is then longer than S₀'s length, as a restore in a session
/// leaves it (`system::reopen_out`).
pub fn read_s0_keeping(
    path: &str,
    keep_pdf: bool,
    prepare: &mut dyn FnMut(&mut Key) -> Result<(), String>,
) -> Result<(Box<Globals>, S0, OpenReport), String> {
    {
        let t0 = Instant::now();
        let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        let map = MappedFile::of(&file, path)?;
        let bytes = map.bytes();
        let hlen = u64::from_le_bytes(bytes.get(..8).ok_or("not an S0 file")?.try_into().unwrap())
            as usize;
        let mut r = Reader::new(bytes.get(8..8 + hlen).ok_or("S0 file truncated")?);
        if Vec::<u8>::dec(&mut r)? != MAGIC {
            return Err("not an S0 file".into());
        }
        // (every byte, before any more of it is believed)
        let bytes = crate::persist::unsealed(bytes).map_err(|e| format!("S0 file {e}"))?;
        let mut key = Key::dec(&mut r)?;
        if key.build != engine_build() {
            return Err("S0 was saved by another engine build".into());
        }
        let rec = ExtRecord::dec(&mut r)?;
        if rec.effects_len > 0 {
            // (what they were is this process's to know, not the file's)
            return Err("S0 was saved after an external command".into());
        }
        let outputs = Vec::<(String, Vec<u8>)>::dec(&mut r)?;
        let terminal = Vec::<u8>::dec(&mut r)?;
        let notes = Vec::<crate::diag::Note>::dec(&mut r)?;
        let sites = crate::diag::SitesSnapshot::dec(&mut r)?;
        let opens = Vec::<String>::dec(&mut r)?;
        if opens.len() != rec.opens {
            return Err("S0 file: its output opens do not match its record".into());
        }
        let arena_len = u64::dec(&mut r)? as usize;
        let scalar_bytes = u64::dec(&mut r)? as usize;
        let forms = Vec::<crate::displaylist::KeptForm>::dec(&mut r)?;
        let side_places = crate::displaylist::SidePlaces::dec(&mut r)?;
        let present = Vec::<u32>::dec(&mut r)?;
        let pages = Vec::<u32>::dec(&mut r)?;
        <[u64; 2]>::dec(&mut r)?;
        let data_off = (8 + hlen).next_multiple_of(S0_PAGE);
        let per = S0_PAGE / CHUNK_BYTES;
        if bytes.len() < data_off + pages.len() * S0_PAGE {
            return Err("S0 file truncated".into());
        }
        // Where each present chunk is in the file.
        let mut at = Vec::with_capacity(present.len());
        {
            let mut k = 0;
            for &c in &present {
                let pg = c / per as u32;
                while k < pages.len() && pages[k] < pg {
                    k += 1;
                }
                if pages.get(k) != Some(&pg) {
                    return Err("S0 file: a chunk outside its pages".into());
                }
                at.push(data_off + k * S0_PAGE + (c as usize % per) * CHUNK_BYTES);
            }
        }
        let t_header = t0.elapsed().as_secs_f64();

        let tc = Instant::now();
        prepare(&mut key)?;
        let config_s = tc.elapsed().as_secs_f64();
        let validate_s = 0.0;

        let t2 = Instant::now();
        crate::pdftex::reset_state();
        let mut g = Globals::new();
        if g.arena.len_bytes() != arena_len || g.arena.scalar_bytes() != scalar_bytes {
            return Err("S0 was saved with another word-space layout".into());
        }
        if present.iter().any(|&c| c as usize >= g.arena.chunks()) {
            return Err("S0 file: a chunk outside the space".into());
        }
        // Mapped (copy on write: the pages stay the file's, out of the
        // footprint, until the engine writes them), or else copied.
        let mut mapped_pages = 0;
        if g.arena.map_pages(&file, data_off as u64, &pages, S0_PAGE) {
            mapped_pages = pages.len();
            for &c in &present {
                g.arena.mark_loaded(c as usize);
            }
        } else {
            for (&c, &off) in present.iter().zip(&at) {
                g.arena
                    .load_chunk(c as usize, &bytes[off..off + CHUNK_BYTES]);
            }
        }
        g.fill_scalars(crate::boxmemo::Now::Other);
        // (its version words are its writer's: `boxmemo::opened`)
        crate::boxmemo::opened(&mut g);
        let load_s = t2.elapsed().as_secs_f64();

        let t3 = Instant::now();
        for (p, d) in &outputs {
            if !(keep_pdf && p.ends_with(".pdf") && starts_with(p, d)) {
                system::write_whole(p, d)?;
            }
            system::stamp_output(p);
        }
        system::truncate_terminal(0);
        system::append_terminal(&terminal);
        crate::diag::reset();
        let notes: Vec<std::sync::Arc<crate::diag::Note>> =
            notes.into_iter().map(std::sync::Arc::new).collect();
        crate::diag::append(&notes, 0);
        crate::diag::set_sites(sites);
        system::truncate_external_effects(0);
        g.restore_ext(&rec)?;
        // The images S₀ holds: read again and compared with what it stored
        // (`images::State`'s codec), or S₀ is not used.
        g.verify_persisted_images()?;
        // (`restore_ext` left placeholders for the opens)
        system::truncate_opens(0);
        system::append_opens(&opens);
        // (the side table, by place: this process's spans)
        g.dl_side_restore(&side_places);
        let id = g.checkpoint()?;
        // (the sites just put back are S₀'s, for a later save of it)
        crate::diag::keep_sites_at(id);
        // (the forms its preamble wrote: sent before the first page this
        // process ships, and S₀'s for a later save of it)
        crate::displaylist::keep_forms(id, forms);
        let ext_s = t3.elapsed().as_secs_f64();
        let rep = OpenReport {
            config_s,
            header_s: t_header,
            validate_s,
            load_s,
            ext_s,
            total_s: t0.elapsed().as_secs_f64(),
            chunks: present.len(),
            mapped_pages,
        };
        Ok((g, S0 { id, key }, rep))
    }
}

// (v4: the key's reads at the document's start, `Key::arm`; v5: the pages,
// page-aligned, `S0_PAGE`; v6: the key's stat signatures hold the change
// time, `StatSig::ctime_ns`; v7: the records hold READ-TRACK's counts,
// `crate::dormant::Dorm`; v8: the forms the preamble wrote,
// `displaylist::KeptForm`; v9: the configuration, `Key::config` (#2058);
// v10: the hash of the chunks, `data_hash`; v11: the definition sites as
// their table, file names once, `diag::SitesSnapshot`; v12: the records
// hold the error count, `ExtRecord::errors`; v13: the calendar day the run
// took, `Key::day`; v14: the records hold the warning count,
// `ExtRecord::warnings`; v15: the kept forms hold what they read,
// `KeptForm::reads`; v16: the side table by place,
// `displaylist::SidePlaces`; v17: the records hold the length of the
// used-character journal, `ExtRecord::marks`; v18: sealed,
// `persist::Sealed`; v19: a v18 one may lack the preamble's forms)
const MAGIC: &[u8] = b"flashtex S0 v19";

/// The granule of S₀'s pages in the file (v5): Apple silicon's page, which
/// every supported system's page size divides (4 KB elsewhere).
const S0_PAGE: usize = 16384;

/// How opening a persisted S₀ went.
#[derive(Clone, Debug, Default)]
pub struct OpenReport {
    /// `read_s0`'s `prepare`: the process set up (texmf.cnf, kpathsea; once
    /// a process) and the key checked.
    pub config_s: f64,
    pub header_s: f64,
    pub validate_s: f64,
    pub load_s: f64,
    pub ext_s: f64,
    pub total_s: f64,
    pub chunks: usize,
    /// S₀'s pages mapped from the file (0: its chunks were copied).
    pub mapped_pages: usize,
}

impl OpenReport {
    pub fn json(&self) -> String {
        format!(
            "{{\"config_s\":{:.6},\"header_s\":{:.6},\"validate_s\":{:.6},\"load_s\":{:.6},\"ext_s\":{:.6},\"total_s\":{:.6},\"chunks\":{},\"mapped_pages\":{}}}",
            self.config_s,
            self.header_s,
            self.validate_s,
            self.load_s,
            self.ext_s,
            self.total_s,
            self.chunks,
            self.mapped_pages
        )
    }
}

use crate::os::MappedFile;

#[cfg(test)]
mod key_tests {
    use super::*;

    /// A state stands for a run on its own calendar day only (DESIGN.md
    /// §13): a minute later yes, a day later no. (Noon UTC, so a minute
    /// does not cross midnight in any time zone.)
    #[test]
    fn a_state_stands_for_a_run_on_its_own_day_only() {
        if std::env::var("FORCE_SOURCE_DATE").as_deref() == Ok("1")
            && std::env::var_os("SOURCE_DATE_EPOCH").is_some()
        {
            return; // the date does not come from the clock
        }
        let t0 = (1_600_000_000, 0);
        let day = |t: (i64, i32)| crate::pdftex::utils::calendar_day(t.0);
        assert!(same_day(day(t0), (t0.0 + 60, 0)).is_ok());
        assert!(same_day(day(t0), (t0.0 + 86_400, 0)).is_err());
        assert!(same_day(day((t0.0 + 86_400, 0)), t0).is_err());
    }

    /// A directory opened so that its times can be set: a plain open does
    /// on Unix; Windows wants write access and FILE_FLAG_BACKUP_SEMANTICS
    /// (`CreateFileW` opens a directory only with it).
    fn open_dir_for_times(d: &std::path::Path) -> std::fs::File {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(d)
                .unwrap()
        }
        #[cfg(not(windows))]
        {
            std::fs::File::open(d).unwrap()
        }
    }

    /// After a check that verified racy signatures by content and by the
    /// lookups, the key keeps fresh ones: once the tick has passed, the
    /// steady state is not racy (else every compile compared the preamble's
    /// files and ran its lookups again; review of #1552).
    #[test]
    fn a_checked_key_keeps_fresh_signatures() {
        let d = std::env::temp_dir().join(format!("flashtex-key-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("pre.sty");
        std::fs::write(&f, "\\def\\x{1}").unwrap();
        let (fp, dp) = (
            f.to_str().unwrap().to_string(),
            d.to_str().unwrap().to_string(),
        );
        let (fs, ds) = (StatSig::of(&fp).unwrap(), StatSig::of(&dp).unwrap());
        assert!(fs.racy && ds.racy, "just written");
        let mut key = Key {
            build: engine_build(),
            clock: (0, 0),
            day: None,
            source_date_epoch: std::env::var("SOURCE_DATE_EPOCH").ok(),
            force_source_date: std::env::var("FORCE_SOURCE_DATE").ok(),
            first_line: b"main".to_vec(),
            job_name: "main".into(),
            files: vec![(
                fp.clone(),
                crate::persist::hash128(&std::fs::read(&f).unwrap()),
                fs,
            )],
            prefixes: vec![],
            lookups: vec![],
            barriers: vec![],
            written: vec![],
            dirs: vec![(dp.clone(), ds)],
            arm: vec![],
            config: vec![],
            config_files: vec![],
            asked: AskedAll::default(),
        };
        // the tick passes (the files' times put back a minute)
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(old)
            .unwrap();
        open_dir_for_times(&d).set_modified(old).unwrap();
        // (putting the times back moved the change times: their tick too)
        std::thread::sleep(std::time::Duration::from_millis(
            (crate::system::RACY_NS / 1_000_000) as u64 + 100,
        ));
        key.check_refresh((0, 0), b"main").unwrap();
        assert!(!key.files[0].2.racy, "the file's signature is still racy");
        assert!(
            !key.dirs[0].1.racy,
            "the directory's signature is still racy"
        );
        // and the next check is by signature alone: a changed file still fails
        key.check_refresh((0, 0), b"main").unwrap();
        std::fs::write(&f, "\\def\\x{2}").unwrap();
        assert!(key.check((0, 0), b"main").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
    /// #2058 F9: an executable that cannot be hashed gets a build of its
    /// own, which no other process's (stored S₀ or S₁) has; before, every
    /// such build was `[0, 0]` and passed for any other.
    #[test]
    fn an_unhashed_build_matches_no_other() {
        let h = [7, 9];
        assert_eq!(build_or_unique(Some(h)), h);
        let (a, b) = (build_or_unique(None), build_or_unique(None));
        assert_ne!(a, b);
        assert_ne!(a, [0, 0]);
    }

    /// A persisted S0 or S1 made under one read confinement is never opened
    /// under another (#2026): a trusted project's state, made with every
    /// file readable, would show a confined compile what it may not read,
    /// and a confined one would keep its refusals after the project is
    /// trusted. The key holds each variable that decides what a run may
    /// read; the refusals file is each host's own, and is not one.
    #[test]
    fn the_keys_configuration_holds_the_read_confinement() {
        let (config, _) = config_now();
        let names: Vec<&str> = config.iter().map(|(n, _)| n.as_str()).collect();
        for v in [
            "FLASHTEX_CONFINE_READS",
            "FLASHTEX_CONFINE_ROOTS",
            "FLASHTEX_CONFINE_SEARCH",
        ] {
            assert!(names.contains(&format!("${v}").as_str()), "{v}: {names:?}");
        }
        assert!(!names.contains(&"$FLASHTEX_CONFINE_REFUSED"));
    }

    /// #2058: a stored key's configuration is compared with this process's:
    /// an environment variable read for it, the run's switches, a file of
    /// kpathsea's configuration.
    #[test]
    fn a_key_holds_only_under_its_own_configuration() {
        let var = format!("FLASHTEX_KEY_CONFIG_TEST_{}", std::process::id());
        let d = std::env::temp_dir().join(format!("flashtex-key-config-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("ls-R");
        std::fs::write(&f, "% ls-R\n").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(old)
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(
            (crate::system::RACY_NS / 1_000_000) as u64 + 100,
        ));
        let fp = f.to_str().unwrap().to_string();
        let key = |value: Option<&str>, run: String| Key {
            build: engine_build(),
            clock: (0, 0),
            day: None,
            source_date_epoch: None,
            force_source_date: None,
            first_line: vec![],
            job_name: String::new(),
            files: vec![],
            prefixes: vec![],
            lookups: vec![],
            barriers: vec![],
            written: vec![],
            dirs: vec![],
            arm: vec![],
            config: vec![
                ("run".into(), Some(run)),
                (format!("${var}"), value.map(str::to_string)),
            ],
            config_files: vec![(fp.clone(), StatSig::of(&fp).unwrap())],
            asked: AskedAll::default(),
        };
        let run = system::configuration();
        key(None, run.clone()).check_config().unwrap();
        assert!(key(Some("1"), run.clone()).check_config().is_err());
        assert!(key(None, run.clone() + " -jobname").check_config().is_err());
        let k = key(None, run);
        std::fs::write(&f, "% ls-R\n./:\nzz.sty\n").unwrap();
        assert!(k.check_config().is_err(), "the database changed");
        let _ = std::fs::remove_dir_all(&d);
    }
}
