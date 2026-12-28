//! The system-dependent part: everything web2c supplies through `tex.ch`.
//!
//! Deliberately small (DESIGN.md §4.1: "the system-dependent behaviour web2c
//! adds ... is re-specified by us"). It holds
//!
//!   * Pascal's lazy text-file and binary-file model (`f^`, `get`, `put`,
//!     `eof`, `eoln`, `read`, `read_ln`, `write`, `break`),
//!   * the fourteen routines of `tex.web` §§27-28, 31 and 37 that open, close
//!     and read files by name, and
//!   * the two non-local `goto`s out of the main program.
//!
//! The date and time come from `date_and_time` (src/pdftex/utils.rs), which
//! follows web2c: `SOURCE_DATE_EPOCH` with `FORCE_SOURCE_DATE=1`, else the
//! clock. (The trip test's tex.web build keeps tex.web §241's own pinned
//! date.)

use crate::generated::types::memory_word;
use crate::generated::Globals;
use crate::resolver::{FileResolver, Format};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

// ---------------------------------------------------------------------------
// Pascal text files
// ---------------------------------------------------------------------------

enum TextIn {
    Stdin,
    File(BufReader<SourceFile>),
    /// `\input|command` (texmfmp.c's `open_in_or_pipe`).
    Pipe(BufReader<std::process::ChildStdout>),
    /// Lines handed to the engine before stdin is consulted, i.e. the command
    /// line, which is how INITEX is normally driven.
    Pre(Vec<Vec<u8>>, usize),
}

/// Where a text file's output goes: a file, whose position a checkpoint
/// records (`AlphaFile::snapshot`), or a pipe (`\openout|`), which cannot
/// be checkpointed.
pub trait OutSink: Write + Send {
    /// The position of the next byte written (`None`: a pipe).
    fn position(&mut self) -> Option<u64>;
    /// The metadata of `path`, the file this sink writes ([`out_metadata`]).
    fn metadata_of(&self, path: &str) -> std::io::Result<std::fs::Metadata> {
        std::fs::metadata(path)
    }
}

impl OutSink for File {
    fn position(&mut self) -> Option<u64> {
        use std::io::Seek;
        self.stream_position().ok()
    }
    fn metadata_of(&self, path: &str) -> std::io::Result<std::fs::Metadata> {
        out_metadata(self, path)
    }
}

impl OutSink for std::process::ChildStdin {
    fn position(&mut self) -> Option<u64> {
        None
    }
}

/// The metadata of output file `path` from `f`, the engine's descriptor of
/// it, while that file still has a name (`os::still_linked`); else, as
/// before, by path. A `stat` by path walks the path, and every write that
/// reaches an output file asked for one (`note_foreign`), as did each file
/// open for output at every checkpoint (`out_state`): 0.3 % of the engine
/// thread on the first open of a 1,152-page book (lane COLD-FIRST-2). The
/// two differ only when another program renamed the file away: the
/// restore's own check by path (`checkpoint::changed_outside`) still finds
/// that.
fn out_metadata(f: &File, path: &str) -> std::io::Result<std::fs::Metadata> {
    match f.metadata() {
        Ok(m) if crate::os::still_linked(&m) => Ok(m),
        _ => std::fs::metadata(path),
    }
}

/// An output file the engine writes: every write that reaches the file
/// first checks that nobody else changed it since the engine's last write
/// (`note_foreign`), then stamps what the file holds now as the engine's
/// (`stamp_output`, from the descriptor). A file another program rewrites
/// while the engine holds it open (an `export` of the same job, which the
/// host runs beside the resident engine) stays marked, so that no restore
/// keeps its bytes as the run's (#1294).
pub struct Tracked {
    f: File,
    path: String,
    /// The file has bytes past its logical end ([`LOGICAL`]): each write
    /// keeps the old bytes it covers first and moves the logical end.
    logical: bool,
}

impl Tracked {
    pub fn new(f: File, path: &str) -> Tracked {
        Tracked {
            f,
            path: path.to_string(),
            logical: false,
        }
    }

    /// The stream pdfTeX's stdio makes of this file, with its `FILE`'s
    /// buffer (`os::stdio_buffer_size`, #1557). A text file's one-byte
    /// writes then reach the disk where pdfTeX's `putc`s do; the PDF
    /// writer's `fwrite`s of whole chunks flush differently in each C
    /// library, which is not mirrored (the PDF's bytes differ anyway).
    fn stdio(self) -> BufWriter<Tracked> {
        let m = self.f.metadata().ok();
        BufWriter::with_capacity(crate::os::stdio_buffer_size(m.as_ref()), self)
    }

    /// `stdio`, as a text file's sink.
    fn stdio_text(self) -> BufWriter<Box<dyn OutSink>> {
        let m = self.f.metadata().ok();
        BufWriter::with_capacity(
            crate::os::stdio_buffer_size(m.as_ref()),
            Box::new(self) as Box<dyn OutSink>,
        )
    }
}

impl Write for Tracked {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        crate::os::io_time(crate::os::io::WRITE, || self.write_timed(b))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.f.flush()
    }
}

impl Tracked {
    fn write_timed(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let now = out_metadata(&self.f, &self.path).ok().map(|m| stamp_of(&m));
        note_foreign(&self.path, now);
        let at = if self.logical {
            use std::io::Seek;
            let at = self.f.stream_position()?;
            before_write(&self.path, at + b.len() as u64);
            Some(at)
        } else {
            None
        };
        let n = self
            .f
            .write(b)
            .inspect_err(|e| note_output_refused(&self.path, e))?;
        if let Some(at) = at {
            after_write(&self.path, at + n as u64);
        }
        if let Ok(m) = self.f.metadata() {
            set_stamp(&self.path, stamp_of(&m));
        }
        Ok(n)
    }
}

impl std::io::Seek for Tracked {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        self.f.seek(pos)
    }
}

impl OutSink for Tracked {
    fn position(&mut self) -> Option<u64> {
        use std::io::Seek;
        self.f.stream_position().ok()
    }
    fn metadata_of(&self, path: &str) -> std::io::Result<std::fs::Metadata> {
        out_metadata(&self.f, path)
    }
}

// ---- output files longer than their logical end ------------------------
//
// A restore used to read the old run's tail of each output file open at its
// target (a `checkpoint::Tail`, for a jump back or an abandon) and cut the
// file back to the target's length. On a 1,000-page document that is 12 MB
// of PDF read and freed at every keystroke, before the edited page: 1.2 and
// 1.6 ms on the NixOS PC (lane P4-PAGE-COST). Instead the file keeps its
// bytes: the restore records the file's logical end (the length the cut
// would have left), the new run writes on from there, and before a write
// covers old bytes of the kept tail it keeps them ([`Logical::keep`]). The
// file is cut to its logical end only where that is off the keystroke's
// path: when its stream is closed (the run's end), by a jump back (which
// writes the old run's later bytes after the new run's), or by an abandon
// (which puts the old bytes back).
//
// What another program reading the file meanwhile sees (a viewer that
// reloads the PDF): never a zero-filled hole, so no length is cut and then
// extended again -- bytes are written in place and the length is set once,
// at the end. And never a file that looks complete but is not: a file past
// its logical end has its last `BLANK_END` bytes blanked (the old run's
// `%%EOF` and cross-reference offset; [`Keep::end`] keeps them), so that it
// reads as the truncated file a cut would have left.

/// How many of the last bytes of a file longer than its logical end are
/// blanked (a PDF reader looks for `%%EOF` in the last 1,024).
const BLANK_END: u64 = 1024;

/// An output file whose bytes past `len` are stale, or whose old tail a
/// pending restore keeps.
struct Logical {
    /// The file's length as the engine's streams have it (`None`: the
    /// file's own length).
    len: Option<u64>,
    /// The old run's tail a pending restore keeps.
    keep: Option<Keep>,
}

/// The old run's bytes `base..old_len` of a file: the first `saved.len()`
/// in `saved` (the new run has written over them since, or the file was
/// cut), the rest still on disk, except the last `end.len()`, which are
/// blanked on disk (`BLANK_END`).
struct Keep {
    base: u64,
    old_len: u64,
    saved: Vec<u8>,
    end: Vec<u8>,
    /// The file, open for reading (`keep_tail`'s descriptor): each write
    /// over the kept tail reads the old bytes it covers first, which opened
    /// the file again every time (open, seek, read, close; lane
    /// T7-HEADROOM).
    file: Option<File>,
    /// The same descriptor again, for the stream the restore reopens on the
    /// file (`reopen_out`, which takes it: one stream's position is not
    /// another's; `file` is read at given offsets only).
    writer: Option<File>,
}

impl Keep {
    fn saved_to(&self) -> u64 {
        self.base + self.saved.len() as u64
    }

    /// Where the blanked bytes start.
    fn end_at(&self) -> u64 {
        self.old_len - self.end.len() as u64
    }

    /// `buf`, read from disk at `from`: the old bytes where it holds the
    /// blanked ones.
    fn unblank(&self, from: u64, buf: &mut [u8]) {
        let to = from + buf.len() as u64;
        let (lo, hi) = (from.max(self.end_at()), to.min(self.old_len));
        if lo < hi {
            let e = (lo - self.end_at()) as usize..(hi - self.end_at()) as usize;
            buf[(lo - from) as usize..(hi - from) as usize].copy_from_slice(&self.end[e]);
        }
    }

    /// Keep the old bytes from `saved_to` up to `to` (read from disk now).
    fn save_to(&mut self, path: &str, to: u64) -> std::io::Result<()> {
        let (from, to) = (self.saved_to(), to.min(self.old_len));
        if to <= from {
            return Ok(());
        }
        if self.file.is_none() {
            self.file = Some(File::open(path)?);
        }
        let n = self.saved.len();
        let mut saved = std::mem::take(&mut self.saved);
        saved.resize(n + (to - from) as usize, 0);
        let r = match &self.file {
            Some(f) => crate::os::read_exact_at(f, &mut saved[n..], from),
            None => Ok(()),
        };
        if r.is_ok() {
            self.unblank(from, &mut saved[n..]);
        } else {
            saved.truncate(n);
        }
        self.saved = saved;
        r
    }
}

/// Blank bytes `from..to` of `path` (spaces), written in place, and return
/// what they held.
fn blank(path: &str, from: u64, to: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Seek;
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    f.seek(std::io::SeekFrom::Start(from))?;
    let mut old = vec![0u8; to.saturating_sub(from) as usize];
    f.read_exact(&mut old)?;
    f.seek(std::io::SeekFrom::Start(from))?;
    f.write_all(&vec![b' '; old.len()])?;
    Ok(old)
}

thread_local! {
    /// By `out_key`.
    static LOGICAL: std::cell::RefCell<std::collections::HashMap<String, Logical>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The logical length of `path`, if its file is longer than that.
pub fn logical_len(path: &str) -> Option<u64> {
    LOGICAL.with(|m| m.borrow().get(&out_key(path)).and_then(|l| l.len))
}

/// A restore keeps the old run's tail of `path` from `base` on: the file's
/// logical end becomes `base`, and nothing is read or cut. The tail's old
/// bytes come from [`kept_tail`] while the restore is pending.
pub fn keep_tail(path: &str, base: u64) -> Result<(), String> {
    let e = |x: std::io::Error| format!("{path}: {x}");
    // One open, and the descriptor's `stat` before and after the blank: a
    // call by path for each step took ten a file, and on the M5 Pro the
    // restore's output files 0.4-0.8 ms of a beamer keystroke (lane
    // T7-HEADROOM).
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(e)?;
    let m = f.metadata().map_err(e)?;
    let old_len = logical_len(path).unwrap_or(m.len());
    if old_len < base {
        return Err(format!("{path} holds {old_len} bytes, fewer than {base}"));
    }
    // (blanked: the old run's end; the restore checked that the file is
    // the engine's, `checkpoint::changed_outside`)
    if let Some(why) = why_changed_as(path, true, Some(stamp_of(&m))) {
        return Err(why);
    }
    let end_at = old_len.saturating_sub(BLANK_END).max(base);
    let mut end = vec![0u8; (old_len - end_at) as usize];
    crate::os::read_exact_at(&f, &mut end, end_at).map_err(e)?;
    crate::os::write_all_at(&f, &vec![b' '; end.len()], end_at).map_err(e)?;
    // (`stamp_output`, from the descriptor)
    if let Ok(m) = f.metadata() {
        set_stamp(path, stamp_of(&m));
    }
    FOREIGN.with(|f| f.borrow_mut().remove(&out_key(path)));
    file_trace(|| format!("keep_tail {path} base {base} old_len {old_len} blank {end_at}"));
    LOGICAL.with(|m| {
        m.borrow_mut().insert(
            out_key(path),
            Logical {
                len: Some(base),
                keep: Some(Keep {
                    base,
                    old_len,
                    saved: Vec::new(),
                    end,
                    writer: if cfg!(unix) { f.try_clone().ok() } else { None },
                    file: Some(f),
                }),
            },
        )
    });
    Ok(())
}

/// The kept tail of `path` from `base + skip` on.
pub fn kept_tail(path: &str, base: u64, skip: u64) -> Result<Vec<u8>, String> {
    let e = |x: std::io::Error| format!("{path}: {x}");
    LOGICAL.with(|m| {
        let mut m = m.borrow_mut();
        let k = m
            .get_mut(&out_key(path))
            .and_then(|l| l.keep.as_mut())
            .filter(|k| k.base == base)
            .ok_or_else(|| format!("{path}: no tail kept from {base}"))?;
        let mut out = k
            .saved
            .get(skip as usize..)
            .map(|s| s.to_vec())
            .unwrap_or_default();
        let from = k.saved_to().max(base + skip);
        if from < k.old_len {
            if k.file.is_none() {
                k.file = Some(File::open(path).map_err(e)?);
            }
            let n = out.len();
            out.resize(n + (k.old_len - from) as usize, 0);
            if let Some(f) = &k.file {
                crate::os::read_exact_at(f, &mut out[n..], from).map_err(e)?;
            }
            k.unblank(from, &mut out[n..]);
        }
        Ok(out)
    })
}

/// The pending restore no longer keeps the tail of `path` (the file's
/// stale bytes stay until its stream is closed).
pub fn drop_kept_tail(path: &str) {
    LOGICAL.with(|m| {
        if let Some(l) = m.borrow_mut().get_mut(&out_key(path)) {
            l.keep = None;
        }
    });
}

/// Keep every old byte the kept tail of `path` still has on disk (before
/// the file is cut or truncated).
fn save_kept(path: &str) {
    LOGICAL.with(|m| {
        if let Some(k) = m
            .borrow_mut()
            .get_mut(&out_key(path))
            .and_then(|l| l.keep.as_mut())
        {
            let to = k.old_len;
            if let Err(e) = k.save_to(path, to) {
                file_trace(|| format!("save_kept {path}: {e}"));
            }
        }
    });
}

/// Before a write of `path` up to `end`: keep the old bytes it covers.
fn before_write(path: &str, end: u64) {
    LOGICAL.with(|m| {
        if let Some(k) = m
            .borrow_mut()
            .get_mut(&out_key(path))
            .and_then(|l| l.keep.as_mut())
        {
            if end > k.saved_to() {
                if let Err(e) = k.save_to(path, end) {
                    file_trace(|| format!("before_write {path}: {e}"));
                }
            }
        }
    });
}

fn after_write(path: &str, end: u64) {
    LOGICAL.with(|m| {
        if let Some(n) = m
            .borrow_mut()
            .get_mut(&out_key(path))
            .and_then(|l| l.len.as_mut())
        {
            *n = (*n).max(end);
        }
    });
}

/// Cut `path` to its logical end, keeping the old bytes a pending restore
/// needs first; the file's length is its logical one from then on (while
/// a restore is pending, its kept tail is all in memory). Only ever a cut:
/// a file shorter than that is not what the length was recorded of, and
/// lengthened it would end in NULs.
pub fn cut_to_logical(path: &str) {
    let k = out_key(path);
    let Some(len) = logical_len(path) else {
        return;
    };
    save_kept(path);
    let disk = disk_len(path);
    if disk.is_some_and(|d| d > len) {
        let cut = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|f| f.set_len(len));
        file_trace(|| format!("cut_to_logical {path} {len}: {cut:?}"));
        stamp_output(path);
    } else {
        file_trace(|| format!("cut_to_logical {path} {len}: not cut, disk {disk:?}"));
    }
    own_length(&k);
}

/// The file of `out_key` `k` ends where it is meant to: its own length is
/// its logical one.
fn own_length(k: &str) {
    LOGICAL.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(l) = m.get_mut(k) {
            l.len = None;
            if l.keep.is_none() {
                m.remove(k);
            }
        }
    });
}

/// Write output file `path` whole, as the engine's own: what an earlier run
/// read or left there, put back before a run that reads it. The logical end
/// a stopped run left for it is not this content's: cut to that at its next
/// read ([`record_file_as`]), a shorter file was filled up with NULs (a
/// `.out` that then stopped every later compile) and a longer one lost its
/// last lines.
pub fn write_whole(path: &str, data: &[u8]) -> Result<(), String> {
    save_kept(path);
    std::fs::write(path, data).map_err(|e| format!("{path}: {e}"))?;
    own_length(&out_key(path));
    stamp_output(path);
    Ok(())
}

/// Remove output file `path`, put back as an earlier run found it: missing.
/// The logical end recorded for it goes too: the next file of that name (a
/// tool's, a command's) is not the one it was recorded of.
pub fn remove_whole(path: &str) -> Result<(), String> {
    save_kept(path);
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("{path}: {e}"));
        }
        _ => {}
    }
    own_length(&out_key(path));
    Ok(())
}

/// `path`'s bytes up to its logical end (all of them for a file whose
/// logical end is not tracked).
pub fn read_logical(path: &str) -> std::io::Result<Vec<u8>> {
    let mut d = std::fs::read(crate::os::name_path(path))?;
    if let Some(n) = logical_len(path) {
        d.truncate(n as usize);
    }
    Ok(d)
}

/// `hash128(&read_logical(path)?)`, without reading the file into memory
/// (`persist::hash128_file`); a file this process does not write is hashed
/// once while it is unchanged (`crate::hashcache`).
pub fn hash_logical(path: &str) -> std::io::Result<[u64; 2]> {
    hash_logical_from(path, None)
}

/// [`hash_logical`], with `m` a `stat` of `path` just made, if there is one.
fn hash_logical_from(path: &str, m: Option<&std::fs::Metadata>) -> std::io::Result<[u64; 2]> {
    match (logical_len(path), m) {
        (None, Some(m)) => crate::hashcache::hash_file_from(path, m),
        (None, None) => crate::hashcache::hash_file(path),
        (len, _) => crate::persist::hash128_file(path, len).map(|(h, _)| h),
    }
}

thread_local! {
    /// The `stat` `note_file` made of the file it noted last, for the open
    /// that follows it (`take_last_stat`).
    static LAST_STAT: std::cell::RefCell<Option<(String, std::fs::Metadata)>> =
        const { std::cell::RefCell::new(None) };
}

/// The `stat` `note_file` just made of `path`, if it was the last file it
/// noted (once).
fn take_last_stat(path: &str) -> Option<std::fs::Metadata> {
    LAST_STAT.with(|l| {
        let mut l = l.borrow_mut();
        match l.take() {
            Some((p, m)) if p == path => Some(m),
            _ => None,
        }
    })
}

/// A binary input file's bytes: on disk, or the ones `hashcache` keeps of
/// a font metric file (`hashcache::kept_bytes`), which are what reading it
/// gives while its identity is unchanged.
enum InFile {
    Disk(File),
    Kept(std::io::Cursor<std::sync::Arc<[u8]>>),
}

impl Read for InFile {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            InFile::Disk(f) => f.read(b),
            InFile::Kept(c) => c.read(b),
        }
    }
}

impl std::io::Seek for InFile {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        match self {
            InFile::Disk(f) => f.seek(to),
            InFile::Kept(c) => c.seek(to),
        }
    }
}

/// Open `path` to read its bytes: from `hashcache`'s copy when it keeps
/// one under the file's identity now (taken from the `stat` `note_file`
/// just made, else here), else from disk.
fn open_bytes(path: &str) -> std::io::Result<InFile> {
    let m = take_last_stat(path);
    if let Some(b) = crate::hashcache::kept_bytes(path, m.as_ref()) {
        return Ok(InFile::Kept(std::io::Cursor::new(b)));
    }
    File::open(crate::os::name_path(path)).map(InFile::Disk)
}

/// A new engine: no file's logical end is known any more. Each file still
/// longer than its logical end is cut to it first, as the old engine's
/// runs left it (the new run may not open it for output again), unless
/// another program has written it since (an export: its bytes stay).
pub fn forget_logical() {
    let paths: Vec<String> = LOGICAL.with(|m| {
        m.borrow()
            .iter()
            .filter(|(_, l)| l.len.is_some())
            .map(|(k, _)| k.clone())
            .collect()
    });
    for p in paths {
        if outside_change(&p).is_none() && std::path::Path::new(&p).exists() {
            cut_to_logical(&p);
        }
    }
    LOGICAL.with(|m| m.borrow_mut().clear());
}

/// `path` was written whole to its logical end (a jump back, an abandon):
/// its length is its logical one.
pub fn logical_settled(path: &str) {
    LOGICAL.with(|m| m.borrow_mut().remove(&out_key(path)));
}

/// An abandon puts the old run's tail of `path` back where the new run has
/// not truncated the file: only the old bytes the new run wrote over and
/// the blanked end, in place, then the file's length set to the old run's
/// (the rest are still on disk). `false`: no tail kept from `base`.
pub fn put_back_kept(path: &str, base: u64) -> Result<bool, String> {
    let e = |x: std::io::Error| format!("{path}: {x}");
    let k = out_key(path);
    let Some(kp) = LOGICAL.with(|m| {
        m.borrow_mut()
            .get_mut(&k)
            .and_then(|l| l.keep.take())
            .filter(|kp| kp.base == base)
    }) else {
        return Ok(false);
    };
    let (end_at, old_len, saved) = (kp.end_at(), kp.old_len, &kp.saved);
    use std::io::Seek;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(e)?;
    // (the end last: until the old bytes before it are back, a reader sees
    // no `%%EOF` after the new run's bytes; where `saved` covers the end,
    // it holds the same)
    f.seek(std::io::SeekFrom::Start(base)).map_err(e)?;
    f.write_all(saved).map_err(e)?;
    f.seek(std::io::SeekFrom::Start(end_at)).map_err(e)?;
    f.write_all(&kp.end).map_err(e)?;
    if disk_len(path) != Some(old_len) {
        f.set_len(old_len).map_err(e)?;
    }
    drop(f);
    file_trace(|| {
        format!(
            "put_back_kept {path} base {base} saved {} old_len {old_len}",
            saved.len()
        )
    });
    logical_settled(path);
    stamp_output(path);
    Ok(true)
}

/// `packed file of char`.
#[derive(Default)]
pub struct AlphaFile {
    /// Pascal's buffer variable `f^`.
    pub buf: u8,
    input: Option<TextIn>,
    output: Option<BufWriter<Box<dyn OutSink>>>,
    /// The command of a pipe, waited for when the file is closed (`pclose`).
    child: Option<std::process::Child>,
    to_stdout: bool,
    line: Vec<u8>,
    pos: usize,
    have_line: bool,
    /// Pascal's `erstat`: 0 means the last open succeeded.
    err: i32,
    /// The file opened, for a checkpoint's host-state record.
    path: Option<String>,
}

impl AlphaFile {
    /// An output file open at the run's `exit` (`exit_process`), flushed:
    /// cut to its logical end, as its close would (`cut_to_logical`). C's
    /// file, truncated at its open, ends at the last byte written; a
    /// resident run restored from a checkpoint writes over the old run's
    /// bytes, which only the cut takes off.
    pub fn cut_at_exit(&mut self) {
        if self.output.is_some() {
            if let Some(p) = &self.path {
                if logical_len(p).is_some() {
                    cut_to_logical(p);
                }
            }
        }
    }

    /// The file opened, as the run opened it (`crate::lineshift`).
    pub fn opened_path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// The file this stream writes, while it is open for output.
    pub fn output_path(&self) -> Option<&str> {
        self.output.as_ref().and(self.path.as_deref())
    }

    /// How far an input file has been read (what a checkpoint records as
    /// its offset); `None` for anything else.
    pub fn read_offset(&mut self) -> Option<u64> {
        match self.input.as_mut() {
            Some(TextIn::File(r)) => {
                use std::io::Seek;
                r.stream_position().ok()
            }
            _ => None,
        }
    }

    /// The line of an input file `input_ln` copied last, when all of it
    /// is (`crate::midline`).
    pub fn read_line(&self) -> Option<&[u8]> {
        match self.input {
            Some(TextIn::File(_)) if self.have_line && self.pos == self.line.len() => {
                Some(&self.line)
            }
            _ => None,
        }
    }

    /// `crate::midline`'s refill: this input file reopened at `at`, the
    /// start of a line, with that line read and all of it consumed, as
    /// `input_ln` leaves it: the line and the offset after it.
    pub fn reread_line(&mut self, path: &str, at: u64) -> Result<(Vec<u8>, u64), String> {
        use std::io::Seek;
        let mut r = reopen_in(path, at)?;
        let mut line = vec![];
        if !read_tex_line(&mut r, &mut line) {
            return Err(format!("{path}: no line at {at}"));
        }
        let end = r.stream_position().map_err(|e| format!("{path}: {e}"))?;
        let err = self.err;
        PasFile::close(self);
        *self = AlphaFile {
            line: line.clone(),
            pos: line.len(),
            have_line: true,
            err,
            input: Some(TextIn::File(r)),
            path: Some(path.to_string()),
            ..AlphaFile::default()
        };
        self.refresh();
        Ok((line, end))
    }

    /// BOX-MEMO's spans (docs/design/engine-v2/BOX-MEMO.md §19): the next
    /// `n` lines of an input file as `input_ln` would read them, each raw
    /// (as `read_tex_line` cuts it) with the stream's offset after it,
    /// counted from the offset now; fewer at the end of the file. The file
    /// is left exactly where it was (its stream seeked back; the line it
    /// holds untouched). `None` for anything but an input file.
    pub fn peek_lines(&mut self, n: usize) -> Option<Vec<(Vec<u8>, u64)>> {
        use std::io::Seek;
        let Some(TextIn::File(r)) = self.input.as_mut() else {
            return None;
        };
        let at = r.stream_position().ok()?;
        let mut out = Vec::with_capacity(n);
        let mut ok = true;
        while out.len() < n {
            let mut line = vec![];
            if !read_tex_line(r, &mut line) {
                break;
            }
            match r.stream_position() {
                Ok(p) => out.push((line, p - at)),
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        r.seek(std::io::SeekFrom::Start(at)).ok()?;
        ok.then_some(out)
    }

    /// A span's replay: read the next `n` lines of this input file as
    /// `input_ln` reads them and leave the file as `input_ln` leaves it
    /// after the last (that line held, all of it consumed), which is what
    /// the normal path's reads of them leave. The caller has checked them
    /// (`peek_lines`); `false` if the file is not an input file or ends
    /// before.
    pub fn skip_lines(&mut self, n: usize) -> bool {
        if n == 0 {
            return true;
        }
        let Some(TextIn::File(r)) = self.input.as_mut() else {
            return false;
        };
        let mut line = vec![];
        for _ in 0..n {
            if !read_tex_line(r, &mut line) {
                return false;
            }
        }
        self.pos = line.len();
        self.line = line;
        self.have_line = true;
        self.refresh();
        true
    }

    fn refresh(&mut self) {
        self.buf = if !self.have_line {
            b' '
        } else if self.pos < self.line.len() {
            self.line[self.pos]
        } else {
            b' ' // reading the line separator yields a blank
        };
    }
    fn next_line(&mut self) -> bool {
        self.line.clear();
        self.pos = 0;
        match self.input.as_mut() {
            Some(TextIn::Pre(lines, i)) => {
                if *i < lines.len() {
                    self.line = lines[*i].clone();
                    *i += 1;
                    return true;
                }
                self.input = Some(TextIn::Stdin);
                self.next_line()
            }
            Some(TextIn::Stdin) => read_tex_line(&mut std::io::stdin().lock(), &mut self.line),
            Some(TextIn::File(r)) => read_tex_line(r, &mut self.line),
            Some(TextIn::Pipe(r)) => read_tex_line(r, &mut self.line),
            None => false,
        }
    }
    fn put_byte(&mut self, b: u8) {
        if self.to_stdout {
            if !terminal_capture_byte(b) {
                let _ = std::io::stdout().write_all(&[b]);
            }
        } else if let Some(w) = self.output.as_mut() {
            let _ = w.write_all(&[b]);
        }
    }
}

/// One line as texmfmp.c's `input_line` reads it: up to a LF, a CR or a CR
/// LF; false at the end of the file when nothing was read.
pub(crate) fn read_tex_line(r: &mut impl BufRead, line: &mut Vec<u8>) -> bool {
    line.clear();
    let mut got_any = false;
    loop {
        let buf = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return got_any,
        };
        if buf.is_empty() {
            return got_any;
        }
        got_any = true;
        match buf.iter().position(|&c| c == b'\n' || c == b'\r') {
            Some(i) => {
                let cr = buf[i] == b'\r';
                line.extend_from_slice(&buf[..i]);
                r.consume(i + 1);
                if cr {
                    // If the next character is the LF of a CR LF, read it.
                    if let Ok(b) = r.fill_buf() {
                        if b.first() == Some(&b'\n') {
                            r.consume(1);
                        }
                    }
                }
                return true;
            }
            None => {
                let n = buf.len();
                line.extend_from_slice(buf);
                r.consume(n);
            }
        }
    }
}

/// `packed file of eight_bits`.
#[derive(Default)]
pub struct ByteFile {
    pub buf: i32,
    input: Option<BufReader<InFile>>,
    output: Option<BufWriter<Tracked>>,
    at_eof: bool,
    err: i32,
    /// The file opened, for a checkpoint's host-state record.
    path: Option<String>,
}

/// `file of memory_word`.
#[derive(Default)]
pub struct WordFile {
    pub buf: memory_word,
    input: Option<BufReader<File>>,
    output: Option<BufWriter<File>>,
    at_eof: bool,
    err: i32,
    /// The file opened, for a checkpoint's host-state record.
    path: Option<String>,
}

impl WordFile {
    /// The file opened.
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }
}

impl ByteFile {
    /// The file this stream writes, while it is open for output.
    pub fn output_path(&self) -> Option<&str> {
        self.output.as_ref().and(self.path.as_deref())
    }
}

// ---------------------------------------------------------------------------
// The Pascal built-ins the generated code calls
// ---------------------------------------------------------------------------

pub trait PasFile {
    fn erstat(&self) -> i32;
    fn at_eof(&self) -> bool;
    fn flush(&mut self);
    fn close(&mut self);
}

impl PasFile for AlphaFile {
    fn erstat(&self) -> i32 {
        self.err
    }
    fn at_eof(&self) -> bool {
        !self.have_line
    }
    fn flush(&mut self) {
        if self.to_stdout {
            if !terminal_captured() {
                let _ = std::io::stdout().flush();
            }
        } else if let Some(w) = self.output.as_mut() {
            let _ = w.flush();
        }
    }
    fn close(&mut self) {
        self.flush();
        if self.output.take().is_some() {
            if let Some(p) = &self.path {
                unmark_ahead(p);
                cut_to_logical(p);
            }
        }
        self.input = None;
        self.have_line = false;
        self.path = None;
        // `pclose`: the command has its end of file, and is waited for.
        if let Some(mut c) = self.child.take() {
            let _ = c.wait();
            pipe_waited(&c);
        }
    }
}
impl PasFile for ByteFile {
    fn erstat(&self) -> i32 {
        self.err
    }
    fn at_eof(&self) -> bool {
        self.at_eof
    }
    fn flush(&mut self) {
        if let Some(w) = self.output.as_mut() {
            let _ = w.flush();
        }
    }
    fn close(&mut self) {
        self.flush();
        if self.output.take().is_some() {
            if let Some(p) = &self.path {
                unmark_ahead(p);
                cut_to_logical(p);
            }
        }
        self.input = None;
    }
}
impl PasFile for WordFile {
    fn erstat(&self) -> i32 {
        self.err
    }
    fn at_eof(&self) -> bool {
        self.at_eof
    }
    fn flush(&mut self) {
        if let Some(w) = self.output.as_mut() {
            let _ = w.flush();
        }
    }
    fn close(&mut self) {
        self.flush();
        self.output = None;
        self.input = None;
    }
}

pub fn erstat<F: PasFile>(f: &F) -> i32 {
    f.erstat()
}
pub fn eof<F: PasFile>(f: &F) -> bool {
    f.at_eof()
}
pub fn close<F: PasFile>(f: &mut F) {
    f.close();
}
pub fn break_out<F: PasFile>(f: &mut F) {
    f.flush();
}
pub fn break_in(_f: &mut AlphaFile, _discard: bool) {}

pub fn eoln(f: &AlphaFile) -> bool {
    f.have_line && f.pos >= f.line.len()
}

pub fn get_char(f: &mut AlphaFile) {
    if !f.have_line {
        return;
    }
    if f.pos < f.line.len() {
        f.pos += 1;
    } else {
        f.have_line = f.next_line();
    }
    f.refresh();
}

pub fn read_char(f: &mut AlphaFile) -> u8 {
    let c = f.buf;
    get_char(f);
    c
}

pub fn read_ln(f: &mut AlphaFile) {
    if f.have_line {
        f.have_line = f.next_line();
    }
    f.refresh();
}

pub fn get_byte(f: &mut ByteFile) {
    let mut b = [0u8; 1];
    match f.input.as_mut().map(|r| r.read_exact(&mut b)) {
        Some(Ok(())) => f.buf = b[0] as i32,
        _ => {
            f.at_eof = true;
            f.buf = 0;
        }
    }
}
pub fn put_byte(f: &mut ByteFile) {
    let v = f.buf as u8;
    write_byte(f, v as i32);
}
pub fn write_byte(f: &mut ByteFile, v: i32) {
    if let Some(w) = f.output.as_mut() {
        let _ = w.write_all(&[v as u8]);
    }
}
pub fn read_byte(f: &mut ByteFile) -> i32 {
    get_byte(f);
    f.buf
}

impl ByteFile {
    /// C's `fwrite` on a binary output file (the PDF writer, `writepdf` and
    /// `writezip`): whether all bytes were written.
    pub fn write_bytes(&mut self, bytes: &[u8]) -> bool {
        match self.output.as_mut() {
            Some(w) => w.write_all(bytes).is_ok(),
            None => false,
        }
    }

    /// C's `fseeko(f, offset, SEEK_SET)` on a binary output file
    /// (`writestreamlength` patches a stream's `/Length`).
    pub fn seek_to(&mut self, offset: u64) -> bool {
        use std::io::Seek;
        match self.output.as_mut() {
            Some(w) => w.seek(std::io::SeekFrom::Start(offset)).is_ok(),
            None => false,
        }
    }
}

// The word straight from the reader's buffer when it holds one, which is
// every word of a format but those at a buffer's end: the same bytes
// `read_exact` copies, without depending on how the compiler inlines it into
// the 3,000 calls of `load_fmt_file`, which a change elsewhere in the crate
// moved (READ-TRACK measured 16-52 M more instructions of a cold compile,
// up to 5.5 %, with the same code).
#[inline]
pub fn get_word(f: &mut WordFile) {
    if let Some(r) = f.input.as_mut() {
        if let Some(w) = r.buffer().get(..8) {
            let w = u64::from_le_bytes(w.try_into().expect("8 bytes"));
            r.consume(8);
            f.buf = memory_word::from_bits(w);
            return;
        }
    }
    get_word_slow(f);
}

#[inline(never)]
fn get_word_slow(f: &mut WordFile) {
    let mut b = [0u8; 8];
    let ok = match f.input.as_mut() {
        Some(r) => match r.read_exact(&mut b) {
            Ok(()) => true,
            Err(e) => {
                drop(e);
                false
            }
        },
        None => false,
    };
    if ok {
        f.buf = memory_word::from_bits(u64::from_le_bytes(b));
    } else {
        f.at_eof = true;
        f.buf = memory_word::default();
    }
}
pub fn put_word(f: &mut WordFile) {
    let v = f.buf;
    write_word(f, v);
}
pub fn write_word(f: &mut WordFile, v: memory_word) {
    if let Some(w) = f.output.as_mut() {
        let _ = w.write_all(&v.to_bits().to_le_bytes());
    }
}
pub fn read_word(f: &mut WordFile) -> memory_word {
    get_word(f);
    f.buf
}

pub fn wr_char(f: &mut AlphaFile, c: u8) {
    f.put_byte(c);
}
pub fn wr_str(f: &mut AlphaFile, s: &str) {
    for b in s.bytes() {
        f.put_byte(b);
    }
}
pub fn wr_ln(f: &mut AlphaFile) {
    f.put_byte(b'\n');
    if f.to_stdout {
        f.flush();
    }
}
pub fn wr_bool(f: &mut AlphaFile, v: bool) {
    wr_str(f, if v { "TRUE" } else { "FALSE" });
}
pub fn wr_int(f: &mut AlphaFile, v: i32, width: i32) {
    let s = v.to_string();
    for _ in s.len() as i32..width {
        f.put_byte(b' ');
    }
    wr_str(f, &s);
}
pub fn wr_real(f: &mut AlphaFile, v: f64, width: i32) {
    let s = format!("{v}");
    for _ in s.len() as i32..width {
        f.put_byte(b' ');
    }
    wr_str(f, &s);
}

/// Assign a Pascal string to a `packed array [1..n] of char`, blank-padded.
pub fn copy_str<const N: usize>(dst: &mut [u8; N], s: &str) {
    dst.fill(b' ');
    for (i, b) in s.bytes().take(N).enumerate() {
        dst[i] = b;
    }
}

/// Pascal's `round` as TeX Live compiles it: web2c's `cpascal.h` maps
/// `round(x)` to `zround((double)(x))` (texk/web2c/lib/zround.c), which
/// adds 0.5 and truncates. That is not `f64::round`: for
/// 0.49999999999999994 (the largest double below 0.5) `r + 0.5` rounds to
/// 1.0, so `zround` gives 1 where `f64::round` gives 0. pdfTeX's glue
/// rounding in `hlist_out` (`cur_g:=round(glue_temp)`) reaches exactly that
/// value with tiny glue settings, e.g. under font expansion. The clamps are
/// zround's too, including -2147483647 (not `i32::MIN`) at the low end.
pub fn pas_round(r: f64) -> i32 {
    if r > 2147483647.0 {
        2147483647
    } else if r < -2147483647.0 {
        -2147483647
    } else if r >= 0.0 {
        (r + 0.5) as i32
    } else {
        (r - 0.5) as i32
    }
}

/// `t_open_out` — `rewrite(term_out,'TTY:','/O')`.
pub fn rewrite_char(f: &mut AlphaFile, _name: &str, _mode: &str) {
    *f = AlphaFile::default();
    f.to_stdout = true;
    f.err = 0;
}

// ---------------------------------------------------------------------------
// Opening files by name
// ---------------------------------------------------------------------------

/// The extra lines INITEX should see before stdin, i.e. the command line.
static FIRST_LINES: Mutex<Option<Vec<Vec<u8>>>> = Mutex::new(None);
/// Guards `close_files_and_terminate` against being re-entered by a second
/// `goto end_of_TEX` raised from inside it.
static TERMINATING: AtomicBool = AtomicBool::new(false);

/// The command line as TeX's first line (texmfmp.c's `topenin`), for a
/// caller that drives the engine without `configure`.
pub fn set_command_line(lines: Vec<Vec<u8>>) {
    *FIRST_LINES.lock().unwrap() = Some(lines);
}

fn take_command_line() -> Option<Vec<Vec<u8>>> {
    FIRST_LINES.lock().unwrap().take()
}

// ---------------------------------------------------------------------------
// The run's options: texmfmp.c's `parse_options` and `maininit`
// ---------------------------------------------------------------------------

/// `-interaction`, numbered as tex.ch numbers the modes (`unspecified_mode`
/// is 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interaction {
    Batch = 0,
    Nonstop = 1,
    Scroll = 2,
    ErrorStop = 3,
    Unspecified = 4,
}

/// The shell-escape switches of the command line (texmfmp.c's
/// `shellenabledp` before `init_shell_escape`: 0, 1 or -1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// No option given: texmf.cnf's `shell_escape` decides.
    Unset,
    /// `-no-shell-escape`.
    Off,
    /// `-shell-escape`.
    On,
    /// `-shell-restricted`: only texmf.cnf's `shell_escape_commands`.
    Restricted,
}

/// What the command line says, before texmf.cnf is consulted.
#[derive(Clone, Debug)]
pub struct RunOptions {
    /// `kpse_invocation_name`: `argv[0]` as given, which the C parts print
    /// in their messages (`pdfTeX warning: /path/pdftex: ...`).
    pub invocation_name: String,
    /// The program name `argv[0]` implies (see `program_name_from_argv0`).
    pub argv0_program: String,
    pub ini: bool,
    pub etex: bool,
    /// `-fmt`.
    pub dump_name: Option<String>,
    /// `-progname`.
    pub user_progname: Option<String>,
    pub interaction: Interaction,
    pub halt_on_error: bool,
    /// 1 on, -1 off, 0 texmf.cnf's `file_line_error_style`.
    pub file_line_error: i32,
    /// 1 on, -1 off, 0 texmf.cnf's `parse_first_line`.
    pub parse_first_line: i32,
    pub job_name: Option<String>,
    pub output_directory: Option<String>,
    pub translate_filename: Option<String>,
    pub default_translate_filename: Option<String>,
    pub eight_bit: bool,
    /// `-mltex` (texmfmp.c's `mltexp`, also set by the program name
    /// `mltex`).
    pub mltex: bool,
    /// `-enc` (texmfmp.c's `enctexp`).
    pub enctex: bool,
    pub shell: Shell,
    pub recorder: bool,
    /// `-output-format`: `\pdfoutput` 0 (dvi) or 2 (pdf).
    pub output_format: Option<i32>,
    pub draftmode: bool,
    pub output_comment: Option<Vec<u8>>,
    /// `-synctex=N` (texmfmp.c's `synctexoption`; src/synctex.rs).
    pub synctex: Option<i32>,
    pub cnf_lines: Vec<String>,
    /// The arguments after the options (`argv[optind..]`).
    pub args: Vec<String>,
    /// `argv[1]`, which texmfmp.c checks for `&fmt`.
    pub first_arg: Option<String>,
}

impl RunOptions {
    pub fn new(argv0: &str) -> RunOptions {
        RunOptions {
            invocation_name: argv0.to_string(),
            argv0_program: program_name_from_argv0(argv0),
            ini: false,
            etex: false,
            dump_name: None,
            user_progname: None,
            interaction: Interaction::Unspecified,
            halt_on_error: false,
            file_line_error: 0,
            parse_first_line: 0,
            job_name: None,
            output_directory: None,
            translate_filename: None,
            default_translate_filename: None,
            eight_bit: false,
            mltex: false,
            enctex: false,
            shell: Shell::Unset,
            recorder: false,
            output_format: None,
            draftmode: false,
            output_comment: None,
            synctex: None,
            cnf_lines: vec![],
            args: vec![],
            first_arg: None,
        }
    }
}

/// The run as configured: the command line plus texmf.cnf, the state the
/// generated code reads through `changes/web2c-run.ch`.
#[derive(Clone, Debug)]
pub struct Run {
    pub invocation_name: String,
    /// `kpse_program_name`: selects the search paths.
    pub program_name: String,
    pub ini: bool,
    pub etex: bool,
    /// `dump_name`: the default format.
    pub dump_name: String,
    pub interaction_option: i32,
    pub halt_on_error: bool,
    pub file_line_error: bool,
    pub parse_first_line: bool,
    /// A `%&format` first line named the format.
    pub dump_line: bool,
    pub job_name: Option<String>,
    pub output_directory: Option<String>,
    pub translate_filename: Option<String>,
    pub eight_bit: bool,
    pub mltex: bool,
    pub enctex: bool,
    pub shell_enabled: bool,
    pub restricted_shell: bool,
    /// texmf.cnf's `shell_escape_commands`, for restricted shell escape.
    pub shell_commands: Vec<String>,
    pub recorder: bool,
    pub output_format: Option<i32>,
    pub draftmode: bool,
    pub output_comment: Option<Vec<u8>>,
    /// `-synctex=N`; `None`: no option (synctex.c's `SYNCTEX_NO_OPTION`).
    pub synctex: Option<i32>,
}

impl Default for Run {
    /// A process that drives the engine without `configure` (the tests of
    /// the library, the trip test): INITEX, program name `pdftex` (or
    /// `FLASHTEX_PROGNAME`), nothing from texmf.cnf.
    fn default() -> Run {
        let prog = std::env::var("FLASHTEX_PROGNAME").unwrap_or_else(|_| "pdftex".into());
        Run {
            invocation_name: "pdftex".into(),
            program_name: prog.clone(),
            ini: true,
            etex: false,
            dump_name: prog,
            interaction_option: Interaction::Unspecified as i32,
            halt_on_error: false,
            file_line_error: false,
            parse_first_line: false,
            dump_line: false,
            job_name: None,
            output_directory: None,
            translate_filename: None,
            eight_bit: false,
            mltex: false,
            enctex: false,
            shell_enabled: false,
            restricted_shell: false,
            shell_commands: vec![],
            recorder: false,
            output_format: None,
            draftmode: false,
            output_comment: None,
            synctex: None,
        }
    }
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// The run as the last [`configure`] left it, with its `-cnf-line`s
/// ([`configuration`]).
static CONFIGURED: Mutex<String> = Mutex::new(String::new());

/// The run's configuration as [`configure`] made it (the command line's
/// switches, as texmf.cnf and a `%&` line resolve them, and its
/// `-cnf-line`s), before the run changes any of it (the translation file's
/// full name, `read_tcx_file`): what a stored S₀ was taken under besides
/// its first line (`host::Key::config`, #2058).
pub fn configuration() -> String {
    CONFIGURED.lock().unwrap().clone()
}

/// The process's resolver, in one line (`FileResolver::describe`): which
/// TeX distribution or bundle the lookups search.
pub fn resolver_description() -> String {
    with_resolver(|r| r.describe())
}

/// The run's configuration (the default one until `configure` is called).
pub fn run() -> Run {
    RUN.lock().unwrap().get_or_insert_with(Run::default).clone()
}

/// `run().output_directory`, without copying the rest.
pub fn output_directory() -> Option<String> {
    with_run(|r| r.output_directory.clone())
}

fn with_run<T>(f: impl FnOnce(&mut Run) -> T) -> T {
    f(RUN.lock().unwrap().get_or_insert_with(Run::default))
}

/// The program name web2c derives from `argv[0]`. Invoked under one of
/// pdfTeX's names (`pdflatex`, `pdfinitex`, ... through a link), the engine
/// behaves as pdfTeX invoked under it; under its own name it is `pdftex`.
pub fn program_name_from_argv0(argv0: &str) -> String {
    // kpathsea's `xbasename`: `\\` and a drive's `:` separate too on Windows,
    // where `.exe` is matched in any case.
    let base = argv0
        .rsplit(|c| c == '/' || (cfg!(windows) && (c == '\\' || c == ':')))
        .next()
        .unwrap_or(argv0);
    let base = match base.len().checked_sub(4) {
        Some(k)
            if cfg!(windows)
                && base.is_char_boundary(k)
                && base[k..].eq_ignore_ascii_case(".exe") =>
        {
            &base[..k]
        }
        _ => base.strip_suffix(".exe").unwrap_or(base),
    };
    if base.is_empty() || base.starts_with("flashtex") {
        "pdftex".into()
    } else {
        base.to_string()
    }
}

/// texmfmp.c's `normalize_quotes`: quote a name only if it has a space, and
/// then as `"name"`; `None` for unbalanced quotes.
pub fn normalize_quotes(name: &str) -> Option<String> {
    let must_quote = name.contains(' ');
    let mut quoted = false;
    let mut out = String::with_capacity(name.len() + 2);
    if must_quote {
        out.push('"');
    }
    for c in name.chars() {
        if c == '"' {
            quoted = !quoted;
        } else {
            out.push(c);
        }
    }
    if must_quote {
        out.push('"');
    }
    (!quoted).then_some(out)
}

/// kpathsea's `kpathsea_cnf_line_env_progname` (cnf.c `do_line` with
/// `env_progname`): a `-cnf-line` sets `VAR` and `VAR_progname` (or the
/// `.prog` it names) in the environment, where kpathsea looks first.
fn cnf_line_env_progname(line: &str, program_name: &str, invocation: &str) {
    let line = line.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    if line.is_empty() || line.starts_with('%') || line.starts_with('#') {
        return;
    }
    // A trailing comment is a % or # preceded by whitespace.
    let bytes = line.as_bytes();
    let mut end = bytes.len();
    let mut i = bytes.len();
    while i > 1 {
        i -= 1;
        if (bytes[i] == b'%' || bytes[i] == b'#') && bytes[i - 1].is_ascii_whitespace() {
            end = i;
        }
    }
    let line = line[..end].trim_end();
    let is_space = |c: char| c.is_ascii_whitespace();
    let var_end = line
        .find(|c: char| is_space(c) || c == '=' || c == '.')
        .unwrap_or(line.len());
    let var = &line[..var_end];
    let warn = |msg: &str| {
        eprintln!("warning: {invocation}: command line (kpathsea): {msg} in argument: {line}");
    };
    if var.is_empty() {
        return warn("No cnf variable name");
    }
    let mut rest = line[var_end..].trim_start_matches(is_space);
    let mut prog: Option<&str> = None;
    if let Some(r) = rest.strip_prefix('.') {
        let r = r.trim_start_matches(is_space);
        let n = r.find(|c: char| is_space(c) || c == '=').unwrap_or(r.len());
        let p = &r[..n];
        if p.is_empty() {
            return warn("Empty program name qualifier");
        }
        if let Some(c) = p
            .chars()
            .find(|&c| matches!(c, '$' | '{' | '}' | ':' | ';'))
        {
            return warn(&format!("Unlikely character {c} in program name"));
        }
        prog = Some(p);
        rest = &r[n..];
    }
    let rest = rest.trim_start_matches(is_space);
    let rest = rest
        .strip_prefix('=')
        .unwrap_or(rest)
        .trim_start_matches(is_space);
    let value = rest.trim_end_matches(is_space);
    if value.is_empty() {
        return warn("No cnf value");
    }
    // Unix separators: `;` in a value means `:` (kpathsea's cnf.c, except
    // on WIN32, where `;` is the separator).
    let value = if cfg!(windows) {
        value.to_string()
    } else {
        value.replace(';', ":")
    };
    crate::os::set_env(var, &value);
    crate::os::set_env(&format!("{var}_{}", prog.unwrap_or(program_name)), &value);
}

/// texmfmp.c's `maininit` after `parse_options`: settle the program name,
/// the format, the first line and everything texmf.cnf decides, in its
/// order. Called by the binary before `tex_body`.
pub fn configure(mut o: RunOptions) {
    // parse_options: -output-directory is exported for \write18's children,
    // and TEXMF_OUTPUT_DIRECTORY stands in for it.
    if let Some(d) = &o.output_directory {
        crate::os::set_env("TEXMF_OUTPUT_DIRECTORY", d);
    } else if let Some(d) = std::env::var("TEXMF_OUTPUT_DIRECTORY")
        .ok()
        .filter(|d| !d.is_empty())
    {
        o.output_directory = Some(d);
    }
    // "If -progname was not specified, default to the dump name", else the
    // name we were invoked under.
    let mut program_name = o
        .user_progname
        .clone()
        .or_else(|| o.dump_name.clone())
        .unwrap_or_else(|| o.argv0_program.clone());
    for l in &o.cnf_lines {
        cnf_line_env_progname(l, &program_name, &o.invocation_name);
    }
    *RUN.lock().unwrap() = Some(Run {
        invocation_name: o.invocation_name.clone(),
        program_name: program_name.clone(),
        ..Run::default()
    });
    reset_resolver(&program_name, o.cnf_lines.is_empty());
    if let Some(r) = RESOLVER.lock().unwrap().as_mut() {
        r.run_starts();
    }
    // (a run from a checkpoint puts its notes back: `set_missfont`)
    set_missfont(&[]);

    // get_input_file_name: a plain file name as the first argument.
    let mut main_input_file = None;
    if let Some(a) = o.args.first().cloned() {
        if !a.starts_with('&') && !a.starts_with('\\') {
            let Some(name) = normalize_quotes(&a) else {
                eprintln!("! Unbalanced quotes in argument {a}");
                std::process::exit(1);
            };
            let bare = name
                .strip_prefix('"')
                .and_then(|n| n.strip_suffix('"'))
                .unwrap_or(&name);
            main_input_file = resolve(bare, Format::Tex);
            o.args[0] = name;
        }
    }

    // file:line:error and %&-line parsing: the command line, else texmf.cnf.
    let file_line_error = match o.file_line_error {
        n if n < 0 => false,
        0 => texmf_yesno("file_line_error_style"),
        _ => true,
    };
    let parse_first_line = match o.parse_first_line {
        n if n < 0 => false,
        0 => texmf_yesno("parse_first_line"),
        _ => true,
    };
    let mut dump_line = false;
    if parse_first_line && (o.dump_name.is_none() || o.translate_filename.is_none()) {
        if let Some(f) = &main_input_file {
            parse_first_line_of(
                f,
                &mut o.dump_name,
                &mut o.translate_filename,
                &mut program_name,
                &mut dump_line,
            );
        }
    }
    if o.translate_filename.is_none() {
        o.translate_filename = o.default_translate_filename.clone();
    }
    // The program name can make the run INITEX, or name the format.
    let mut ini = o.ini;
    let mut vir = false;
    if program_name.eq_ignore_ascii_case("pdfinitex") || program_name.eq_ignore_ascii_case("initex")
    {
        ini = true;
    } else if program_name.eq_ignore_ascii_case("pdfvirtex")
        || program_name.eq_ignore_ascii_case("virtex")
    {
        vir = true;
    }
    if main_input_file.is_none() {
        if let Some(f) = o.first_arg.as_deref().and_then(|a| a.strip_prefix('&')) {
            o.dump_name = Some(f.to_string());
        }
    }
    let dump_name = o.dump_name.clone().unwrap_or_else(|| {
        if vir {
            "plain".into()
        } else {
            program_name.clone()
        }
    });
    // texmfmp.c: kpathsea's program name `mltex` means `-mltex`; and its
    // sanity check (the flags stay set: only INITEX defines the primitives).
    let program_is_mltex = program_name.eq_ignore_ascii_case("mltex");
    if !ini {
        if o.mltex || program_is_mltex {
            eprintln!("-mltex only works with -ini");
        }
        if o.enctex {
            eprintln!("-enc only works with -ini");
        }
        if o.etex {
            eprintln!("-etex only works with -ini");
        }
    }
    // The trip test's tex.web build is always INITEX, as tex.web itself is.
    if cfg!(feature = "tex82") && o.dump_name.is_none() {
        ini = true;
    }

    // init_shell_escape. With no option texmf.cnf's `shell_escape` decides,
    // as in web2c: TeX Live ships `p`, restricted (DESIGN.md 4.5), and the
    // bundle resolver carries TeX Live's values (resolver.rs).
    let (shell_enabled, restricted_shell) = match o.shell {
        Shell::Off => (false, false),
        Shell::On => (true, false),
        Shell::Restricted => (true, true),
        Shell::Unset => match texmf_var("shell_escape").and_then(|v| v.bytes().next()) {
            Some(b't' | b'y' | b'1') => (true, false),
            Some(b'p') => (true, true),
            _ => (false, false),
        },
    };
    let mut shell_commands = vec![];
    if shell_enabled && restricted_shell {
        if let Some(v) = texmf_var("shell_escape_commands") {
            // mk_shellcmdlist: comma-separated, an empty last item dropped.
            let mut items: Vec<String> = v.split(',').map(str::to_string).collect();
            if items.last().is_some_and(|s| s.is_empty()) {
                items.pop();
            }
            shell_commands = items;
        }
    }
    let output_comment = o
        .output_comment
        .clone()
        .or_else(|| texmf_var("output_comment").map(String::into_bytes));

    // topenin: the arguments, each followed by a space, trailing spaces,
    // CRs and LFs removed.
    if !o.args.is_empty() {
        let mut line: Vec<u8> = vec![];
        for a in &o.args {
            line.extend_from_slice(a.as_bytes());
            line.push(b' ');
        }
        while matches!(line.last(), Some(b' ' | b'\r' | b'\n')) {
            line.pop();
        }
        set_command_line(vec![line]);
    }

    let program_changed = program_name != run().program_name;
    let prog = program_name.clone();
    *RUN.lock().unwrap() = Some(Run {
        invocation_name: o.invocation_name.clone(),
        program_name,
        ini,
        etex: o.etex,
        dump_name,
        interaction_option: o.interaction as i32,
        halt_on_error: o.halt_on_error,
        file_line_error,
        parse_first_line,
        dump_line,
        job_name: o.job_name.clone(),
        output_directory: o.output_directory.clone(),
        translate_filename: o.translate_filename.clone(),
        eight_bit: o.eight_bit,
        mltex: o.mltex || program_is_mltex,
        enctex: o.enctex,
        shell_enabled,
        restricted_shell,
        shell_commands,
        recorder: o.recorder,
        output_format: o.output_format,
        draftmode: o.draftmode,
        output_comment,
        synctex: o.synctex,
    });
    if program_changed {
        reset_resolver(&prog, false);
    }
    *CONFIGURED.lock().unwrap() = format!("{:?} cnf-lines {:?}", run(), o.cnf_lines);
    // kpathsea's `kpse_make_tex_discard_errors` starts false in every run;
    // a resolver kept from an earlier run forgets that run's `\batchmode`.
    set_mktex_discard(false);
}

/// Set kpathsea's `kpse_make_tex_discard_errors` (tex.ch [49.1265]): for
/// the resolver there is now, if any, and for any kpathsea started later
/// (a resolver made later, or one whose kpathsea starts at its first
/// lookup). Making no resolver, it costs nothing where none is needed yet.
pub fn set_mktex_discard(discard: bool) {
    crate::resolver::set_kpathsea_make_tex_discard_errors(discard);
    if let Some(r) = RESOLVER.lock().unwrap().as_mut() {
        r.set_make_tex_discard_errors(discard);
    }
}

/// texmfmp.c's `parse_first_line`: a first line `%&fmt --translate-file=tcx`
/// names the format (if it can be found, and none was given) and the TCX
/// file (if none was given).
fn parse_first_line_of(
    path: &str,
    dump_name: &mut Option<String>,
    translate_filename: &mut Option<String>,
    program_name: &mut String,
    dump_line: &mut bool,
) {
    let Ok(f) = File::open(path) else { return };
    let mut first = vec![];
    if BufReader::new(f).read_until(b'\n', &mut first).is_err() {
        return;
    }
    while matches!(first.last(), Some(b'\n' | b'\r')) {
        first.pop();
    }
    let Some(rest) = first.strip_prefix(b"%&") else {
        return;
    };
    let rest = String::from_utf8_lossy(rest).into_owned();
    let rest = rest.trim_start_matches([' ', '\t']);
    // At most three space-separated parts.
    let mut parts: Vec<&str> = vec![];
    let mut s = rest;
    while !s.is_empty() && parts.len() != 3 {
        let n = s.find(' ').unwrap_or(s.len());
        parts.push(&s[..n]);
        s = s[n..].trim_start_matches(' ');
    }
    let mut parse = parts.as_slice();
    if let Some(first) = parse.first() {
        if !first.starts_with('-') {
            if dump_name.is_none() {
                let f_name = format!("{first}.fmt");
                if find_format(&f_name).is_some() {
                    *dump_name = Some(first.to_string());
                    *program_name = first.to_string();
                    with_run(|r| r.program_name = program_name.clone());
                    reset_resolver(program_name, false);
                    *dump_line = true;
                }
            }
            parse = &parse[1..];
        }
    }
    if let Some(p) = parse.first() {
        if translate_filename.is_some() {
            return;
        }
        let s = if *p == "--translate-file" || *p == "-translate-file" {
            parse.get(1).copied()
        } else {
            p.strip_prefix("--translate-file=")
                .or_else(|| p.strip_prefix("-translate-file="))
        };
        if let Some(s) = s.filter(|s| !s.is_empty()) {
            *translate_filename = Some(s.to_string());
        }
    }
}

/// pdfTeX's `BANNER` (pdftexextra.h), the same text as pdftex.web's
/// `banner`.
pub const BANNER: &str = "This is pdfTeX, Version 3.141592653-2.6-1.40.29";

/// web2c's `versionstring` (`WEB2CVERSION`) for the TeX Live 2026 sources
/// this engine is translated from and links (third_party/pdftex,
/// third_party/kpathsea).
pub const WEB2C_VERSION: &str = " (TeX Live 2026)";

/// `-help` (texmfmp-help.h's PDFTEXHELP).
pub const HELP: &str = "\
Usage: pdftex [OPTION]... [TEXNAME[.tex]] [COMMANDS]
   or: pdftex [OPTION]... \\FIRST-LINE
   or: pdftex [OPTION]... &FMT ARGS
  Run pdfTeX on TEXNAME, usually creating TEXNAME.pdf.
  Any remaining COMMANDS are processed as pdfTeX input, after TEXNAME is read.
  If the first line of TEXNAME is %&FMT, and FMT is an existing .fmt file,
  use it.  Else use `NAME.fmt', where NAME is the program invocation name,
  most commonly `pdftex'.

  Alternatively, if the first non-option argument begins with a backslash,
  interpret all non-option arguments as a line of pdfTeX input.

  Alternatively, if the first non-option argument begins with a &, the
  next word is taken as the FMT to read, overriding all else.  Any
  remaining arguments are processed as above.

  If no arguments or options are specified, prompt for input.

-cnf-line=STRING        parse STRING as a configuration file line
-draftmode              switch on draft mode (generates no output PDF)
-enc                    enable encTeX extensions such as \\mubyte
-etex                   enable e-TeX extensions
[-no]-file-line-error   disable/enable file:line:error style messages
-fmt=FMTNAME            use FMTNAME instead of program name or a %& line
-halt-on-error          stop processing at the first error
-ini                    be pdfinitex, for dumping formats; this is implicitly
                          true if the program name is `pdfinitex'
-interaction=STRING     set interaction mode (STRING=batchmode/nonstopmode/
                          scrollmode/errorstopmode)
-jobname=STRING         set the job name to STRING
-mltex                  enable MLTeX extensions such as \\charsubdef
-output-comment=STRING  use STRING for DVI file comment instead of date
                          (no effect for PDF)
-output-directory=DIR   use existing DIR as the directory to write files in
-output-format=FORMAT   use FORMAT for job output; FORMAT is `dvi' or `pdf'
[-no]-parse-first-line  disable/enable parsing of first line of input file
-progname=STRING        set program (and fmt) name to STRING
-recorder               enable filename recorder
[-no]-shell-escape      disable/enable \\write18{SHELL COMMAND}
-shell-restricted       enable restricted \\write18
-synctex=NUMBER         generate SyncTeX data for previewers according to
                          bits of NUMBER (`man synctex' for details)
-translate-file=TCXNAME use the TCX file TCXNAME
-8bit                   make all characters printable by default
-help                   display this help and exit
-version                output version information and exit

Not implemented by this engine yet: -ipc, -ipc-start, -kpathsea-debug,
-mktex, -no-mktex, -src-specials.
";

/// `-version` (printversion.c's layout): pdfTeX's version, and what this
/// program is.
pub fn version_text() -> String {
    "pdfTeX 3.141592653-2.6-1.40.29 (FlashTeX engine)\n\
     FlashTeX's engine is a translation of pdfTeX 1.40.29's pdftex.web\n\
     (TeX Live 2026) by tools/web2rust, with kpathsea from TeX Live.\n\
     Copyright 2026 Han The Thanh (pdfTeX) et al.\n\
     There is NO warranty.  Redistribution of this software is\n\
     covered by the terms of the GNU General Public License,\n\
     version 2 or (at your option) any later version.\n"
        .to_string()
}

/// `TEX_format_default` (maininit's `DUMP_VAR`): `dump_name`, with `.fmt`
/// added unless it is already there.
fn default_format_file() -> String {
    let d = run().dump_name;
    if d.len() > 4 && d[d.len() - 4..].eq_ignore_ascii_case(".fmt") {
        d
    } else {
        format!("{d}.fmt")
    }
}

/// The format file each name a run asked for was found at in this process
/// (`w_open_in`): (name as asked, path found).
static LOADED_FORMATS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The format name a run with first line `first_line` asks for: the
/// `&name` that starts it (§524, `open_fmt_file`), else
/// `TEX_format_default`.
pub fn format_asked(first_line: &[u8]) -> String {
    let s = String::from_utf8_lossy(first_line);
    let s = s.trim_start();
    match s.strip_prefix('&') {
        Some(rest) => {
            let n = rest.split(' ').next().unwrap_or("");
            if n.len() > 4 && n[n.len() - 4..].eq_ignore_ascii_case(".fmt") {
                n.to_string()
            } else {
                format!("{n}.fmt")
            }
        }
        None => default_format_file(),
    }
}

/// The format file a run asking for `asked` ([`format_asked`]) opens now:
/// where a run of this process found it (the TeX distribution's trees are
/// taken as unchanged for the process, as for the lookups), else looked up
/// as `w_open_in` looks it up (`-output-directory` first, then
/// `find_format`). A persisted S₀ holds the state its run loaded from its
/// format; opened in another process, it stands for a full run only where
/// that run would load the same format (`host::Key::check_format`).
pub fn format_file_now(asked: &str) -> Option<String> {
    if let Some((_, p)) = LOADED_FORMATS
        .lock()
        .unwrap()
        .iter()
        .find(|(a, _)| a == asked)
    {
        return Some(p.clone());
    }
    let base = match asked.split_once(':') {
        Some((area, rest)) if area.len() > 1 && area.chars().all(|c| c.is_ascii_alphabetic()) => {
            if area != "TeXformats" {
                return None;
            }
            rest
        }
        _ => asked,
    };
    if let Some(dir) = run().output_directory {
        if !base.starts_with('/') {
            let p = format!("{dir}/{base}");
            if Path::new(&p).is_file() {
                return Some(p);
            }
        }
    }
    find_format(base)
}

/// The process's file resolver (see `resolver.rs`). kpathsea keeps its state
/// in the environment, so there is one per process; `set_resolver` replaces
/// the default chosen on first use.
static RESOLVER: Mutex<Option<Box<dyn FileResolver>>> = Mutex::new(None);

pub fn set_resolver(r: Box<dyn FileResolver>) {
    crate::lookupproof::resolver_changed();
    *RESOLVER.lock().unwrap() = Some(r);
}

/// The program name the current default resolver was made for.
static RESOLVER_PROG: Mutex<Option<String>> = Mutex::new(None);

/// kpathsea's `kpse_reset_program_name`: the next lookup starts a resolver
/// for the current program name. A resident host that configures the
/// process again for the same program name (and no `-cnf-line`) keeps the
/// resolver it has: kpathsea's start-up (texmf.cnf, the `ls-R` databases)
/// is most of a fresh process's time to a first page (DESIGN.md §1.2's
/// reopen target).
fn reset_resolver(prog: &str, keep_allowed: bool) {
    let mut p = RESOLVER_PROG.lock().unwrap();
    if keep_allowed && p.as_deref() == Some(prog) && RESOLVER.lock().unwrap().is_some() {
        return;
    }
    *p = Some(prog.to_string());
    crate::lookupproof::resolver_changed();
    *RESOLVER.lock().unwrap() = None;
}

/// The engine name kpathsea sees (`$engine` in texmf.cnf), which selects the
/// format directory `web2c/$engine`. Formats of this engine are not pdfTeX's,
/// so they live apart from pdfTeX's `web2c/pdftex`.
pub const ENGINE_NAME: &str = "flashtex";

/// A host's start-up (host/server.rs `prepare`): the process's resolver for
/// program name `prog`, started now if it is not running, and `f` run with
/// it. It is the resolver the first compile run as `prog` keeps
/// (`reset_resolver(prog, true)` in `configure`), so kpathsea's start-up
/// (texmf.cnf, the `ls-R` databases) happens once per process, not once
/// to describe it and again for the first compile.
pub fn with_resolver_for<T>(prog: &str, f: impl FnOnce(&mut dyn FileResolver) -> T) -> T {
    reset_resolver(prog, true);
    let mut g = RESOLVER.lock().unwrap();
    let r = g.get_or_insert_with(|| {
        crate::lookupproof::resolver_changed();
        new_resolver(prog)
    });
    crate::lookupproof::process_resolver(r.as_ref());
    f(r.as_mut())
}

pub(crate) fn with_resolver<T>(f: impl FnOnce(&mut dyn FileResolver) -> T) -> T {
    let prog = run().program_name;
    let mut g = RESOLVER.lock().unwrap();
    let r = g.get_or_insert_with(|| {
        crate::lookupproof::resolver_changed();
        new_resolver(&prog)
    });
    crate::lookupproof::process_resolver(r.as_ref());
    f(r.as_mut())
}

/// The disk as it is now for the lookups that follow: the resolver forgets
/// what it cached of directories that changed since the last time
/// (`FileResolver::refresh_disk_dirs`: kpathsea's `//` expansions of the
/// trees no ls-R covers). Every compile starts with it, so that a resident
/// host searches a directory made since its start (a TEXMFHOME
/// subdirectory, a TEXINPUTS `dir//` whose `dir` was missing) as a fresh
/// pdfTeX would (#1493).
pub fn refresh_disk_dirs() {
    if RESOLVER.lock().unwrap().is_some() {
        with_resolver(|r| r.refresh_disk_dirs());
    }
}

/// The lookup memo's deferred span (`FileResolver::defer_memo`): on for a
/// compile from the format, off (each new lookup remembered then) after it.
pub fn defer_lookup_memo(on: bool) {
    // (a resolver made inside the span starts it: `with_resolver`)
    DEFER_MEMO.store(on, std::sync::atomic::Ordering::Relaxed);
    if RESOLVER.lock().unwrap().is_some() {
        with_resolver(|r| r.defer_memo(on));
    }
}

/// Inside [`defer_lookup_memo`]'s span.
static DEFER_MEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A resolver for program name `prog`, its lookup memo as the process has
/// it now ([`defer_lookup_memo`], [`lookup_memo_off`]).
fn new_resolver(prog: &str) -> Box<dyn FileResolver> {
    let mut r = crate::resolver::default_resolver(prog, ENGINE_NAME);
    if NO_MEMO.load(std::sync::atomic::Ordering::Relaxed) {
        r.memo_off();
    } else if DEFER_MEMO.load(std::sync::atomic::Ordering::Relaxed) {
        r.defer_memo(true);
    }
    r
}

/// The lookup memo off for the rest of the process
/// (`FileResolver::memo_off`): the engine run once, as pdfTeX on the command
/// line and each pass of the host's export (`flashtex-initex`, and
/// `flashtex-host` invoked as `pdftex`). Its entries serve only the compiles
/// after the one that made them, and a process like that has none; making
/// them listed every directory each lookup searched, about a tenth of a
/// short paper's pass. Nothing else reads an entry, so what the run computes
/// is the same.
pub fn lookup_memo_off() {
    NO_MEMO.store(true, std::sync::atomic::Ordering::Relaxed);
    if RESOLVER.lock().unwrap().is_some() {
        with_resolver(|r| r.memo_off());
    }
}

/// [`lookup_memo_off`] was called.
static NO_MEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `kpse_invocation_name`: what pdfTeX's C parts name the program in their
/// warnings, `argv[0]` as the program was invoked (a path, if it was run by
/// its path).
pub fn invocation_name() -> String {
    run().invocation_name
}

/// `kpse_var_value`: a texmf.cnf variable, the environment first. Where
/// the resolver has no texmf.cnf (the trip tests), only the environment,
/// as kpathsea reads it (`VAR_progname`, then `VAR`).
pub fn texmf_var(var: &str) -> Option<String> {
    if let Some(v) = with_resolver(|r| r.config_var(var)) {
        return Some(v);
    }
    let prog = run().program_name;
    std::env::var(format!("{var}_{prog}"))
        .or_else(|_| std::env::var(var))
        .ok()
}

/// kpathsea's `kpse_out_name_ok_silent` on the run's own kpathsea
/// instance (texmf.cnf's `openout_any`), for the XeTeX engine, which
/// prints the refusal under its own `argv[0]` (#2453).
pub fn out_name_ok_silent(name: &str) -> bool {
    with_resolver(|r| r.name_ok_silent(name, true))
}

/// texmf.cnf's yes/no settings as web2c's `texmf_yesno` reads them: true
/// if the value starts with `1`, `y` or `t`.
pub fn texmf_yesno(var: &str) -> bool {
    matches!(
        texmf_var(var).and_then(|v| v.bytes().next()),
        Some(b'1' | b'y' | b't')
    )
}

/// tex.ch's `setup_bound_var` (lib/setupvar.c): texmf.cnf's value for
/// `name`, else `default`; a negative value, or 0 where the default is
/// positive, is refused with a warning.
pub fn setup_bound_var(name: &str, default: i32) -> i32 {
    let Some(v) = texmf_var(name) else {
        return default;
    };
    // atoi: leading blanks, a sign, digits.
    let t = v.trim_start();
    let (neg, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    let mut n: i64 = digits.parse().unwrap_or(0);
    if neg {
        n = -n;
    }
    let n = n.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    if n < 0 || (n == 0 && default > 0) {
        eprintln!(
            "{}: Bad value ({n}) in environment or texmf.cnf for {name}, keeping {default}.",
            invocation_name()
        );
        return default;
    }
    n
}

// ---------------------------------------------------------------------------
// Read confinement (FLASHTEX_CONFINE_READS)
// ---------------------------------------------------------------------------

/// With `FLASHTEX_CONFINE_READS=1` in the environment (the app sets it for a
/// host that compiles other people's text: a Live Share session, see
/// docs/design/live-collab/PROPOSAL.md §6.2, or a project not yet trusted,
/// DESIGN.md §13 2026-11-01; refusals go to `note_refused`), every file the engine looks up
/// or opens for the job is confined, at the two places all of them go
/// through: the resolver's lookups (`resolve`, `resolve_ex`: `\input`,
/// `\openin`, `\font` and its TFM/VF/map/encoding/font files, `\pdfmapfile`,
/// `\pdfmapline`, images, the file primitives) and `open_input`'s own
/// output-directory shortcut (`input_path`, `find_input`, which also serve
/// `\pdfobj file` and the other byte reads). The lookups made outside the
/// run go through them too (#2057): `lookup_again` (the display-list
/// writer's font programs and encodings, and the incremental system's
/// checks of the run's lookups, which so find what the run found) and the
/// PK lookups (`find_pk`, `find_pk_quietly`). Two rules (`confined_found_ok`):
///
/// - the name asked for may not be absolute, start with `~`, contain `$`
///   (kpathsea expands both) or have a `..` component;
/// - what was found, followed through every symbolic link, must lie in an
///   allowed root (the job's directory, the output directory, and the
///   colon-separated `FLASHTEX_CONFINE_ROOTS`: the real project folder), or
///   be a search-path hit with no link anywhere in its path (a TeX tree
///   file). So a project file that is a link to `~/.ssh/id_rsa` is refused.
///   With `FLASHTEX_CONFINE_SEARCH=roots` (the app's untrusted projects)
///   such a hit must lie in a root or in the distribution's own trees
///   (`search_trees`), so the directories of the user's `TEXINPUTS` and
///   `TEXMFHOME` (`~/Library/texmf`) are not readable by a bare name
///   (#2026 review, finding 2).
///
/// The format and the string pool are the host's own (its command line),
/// not the document's, and are not confined. kpathsea's `openin_any = p`
/// does none of this: its paranoid mode confines output names only (pdfTeX
/// in TeX Live 2026 reads `/etc/hosts`, `~/x` and `../x` through `\openin`
/// with it set). Without the variable nothing changes, so pdfTeX parity is
/// untouched.
pub fn input_name_confined_ok(name: &str) -> bool {
    if !reads_confined() || confined_name_ok(name) {
        return true;
    }
    note_refused(name, None);
    false
}

/// Names confinement refused this process, each once.
static REFUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A read confinement refused: `name` as the document asked for it, and,
/// when it was refused for resolving outside the allowed roots, where it
/// led. With `FLASHTEX_CONFINE_REFUSED=<file>` each new one is appended
/// there as one line, `name` or `name<TAB>resolved`, for the app, which
/// lists them in the Problems panel with a way to trust the project.
/// Nothing is printed: the run's output is the run's.
///
/// Bounded (#2026 review): a process notes at most [`MAX_REFUSED`] lines
/// of at most [`MAX_REFUSED_LINE`] bytes each, and nothing is appended to a
/// file that holds [`MAX_REFUSED_BYTES`] already (the engines of one host
/// share it: a Unicode host runs one per compile), so a document that asks
/// for a million names fills neither memory nor the disk. The app reads
/// at most that much of it.
fn note_refused(name: &str, resolved: Option<&Path>) {
    // (for a person: a name that is not UTF-8 shown, `os::name_shown`)
    let name = crate::os::name_shown(name.trim_matches('"'));
    let mut line = match resolved {
        Some(r) => format!("{name}\t{}", r.display()),
        None => name.to_string(),
    };
    if line.len() > MAX_REFUSED_LINE {
        let mut end = MAX_REFUSED_LINE;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
    }
    let mut seen = REFUSED.lock().unwrap();
    if seen.len() >= MAX_REFUSED || seen.contains(&line) {
        return;
    }
    seen.push(line.clone());
    drop(seen);
    if let Some(p) = std::env::var_os("FLASHTEX_CONFINE_REFUSED") {
        if std::fs::metadata(&p).is_ok_and(|m| m.len() >= MAX_REFUSED_BYTES) {
            return;
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
        {
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }
}

/// The most refusals one process notes (`note_refused`).
pub const MAX_REFUSED: usize = 200;
/// The longest refusal line noted, in bytes (longer ones are cut).
pub const MAX_REFUSED_LINE: usize = 4096;
/// A refusals file this long gets no more lines (the app reads 64 KiB).
pub const MAX_REFUSED_BYTES: u64 = 64 * 1024;

/// Whether this process's reads are confined (`FLASHTEX_CONFINE_READS=1`).
pub fn reads_are_confined() -> bool {
    reads_confined()
}

fn reads_confined() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FLASHTEX_CONFINE_READS").is_some_and(|v| v == "1"))
}

/// The roots a confined read may resolve into besides the job's directory
/// and the output directory (`FLASHTEX_CONFINE_ROOTS`), with links resolved.
/// The list is colon-separated, each root with `%` and `:` written `%25`
/// and `%3A` (`confine_root_list`), so a folder named `:paper` is one
/// root, never two (#2026 review: `~/Downloads/:paper` made all of
/// `~/Downloads` a root). A root that is not absolute is dropped.
fn confine_roots() -> &'static [std::path::PathBuf] {
    static ROOTS: std::sync::OnceLock<Vec<std::path::PathBuf>> = std::sync::OnceLock::new();
    ROOTS.get_or_init(|| {
        confine_root_list(&std::env::var("FLASHTEX_CONFINE_ROOTS").unwrap_or_default())
            .into_iter()
            .filter_map(|s| std::fs::canonicalize(s).ok())
            .collect()
    })
}

/// `FLASHTEX_CONFINE_ROOTS`' roots, unescaped (`%3A` is `:`, `%25` is `%`);
/// only absolute ones.
pub fn confine_root_list(v: &str) -> Vec<String> {
    v.split(':')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut out = String::with_capacity(s.len());
            let mut rest = s;
            while let Some(i) = rest.find('%') {
                out.push_str(&rest[..i]);
                let esc = rest.get(i + 1..i + 3);
                match esc {
                    Some("3A" | "3a") => out.push(':'),
                    Some("25") => out.push('%'),
                    _ => {
                        out.push('%');
                        rest = &rest[i + 1..];
                        continue;
                    }
                }
                rest = &rest[i + 3..];
            }
            out.push_str(rest);
            out
        })
        .filter(|s| s.starts_with('/'))
        .collect()
}

/// Both confinement rules for a lookup of `name` that found `found` (see
/// `input_name_confined_ok`); true when confinement is off. `searched`: the
/// resolver found it along its search paths (only such a hit may be a TeX
/// tree file; the output-directory shortcut never is).
pub fn confined_found_ok(name: &str, found: &str, format: Format, searched: bool) -> bool {
    if !reads_confined() || format == Format::Fmt {
        return true;
    }
    if !confined_name_ok(name) {
        note_refused(name, None);
        return false;
    }
    let mut roots: Vec<std::path::PathBuf> = confine_roots().to_vec();
    if let Ok(cwd) = std::env::current_dir().and_then(std::fs::canonicalize) {
        roots.push(cwd);
    }
    if let Some(dir) = run().output_directory {
        if let Ok(d) = std::fs::canonicalize(&dir) {
            roots.push(d);
        }
    }
    // (a name that is not UTF-8: its own bytes, `os::name_path`)
    let found = crate::os::name_path(found);
    let ok = confined_path_ok(&found, &roots, searched);
    if !ok {
        let real = std::fs::canonicalize(&found).unwrap_or_else(|_| found.to_path_buf());
        note_refused(name, Some(&real));
    }
    ok
}

/// The confinement rules for a file a tool the engine runs in-process
/// (makeindex, bibtex) is about to read: `name` as the tool has it, `path`
/// where it resolves. An absolute name is allowed only as the answer of a
/// search (`searched`, a style or database kpathsea found), which must then
/// be a TeX tree file or lie in a root; `tool_dir` (the scratch directory
/// the host copied the tool's inputs into) is a root too. True when
/// confinement is off.
pub(crate) fn tool_read_ok(
    name: &str,
    path: &Path,
    searched: bool,
    tool_dir: Option<&Path>,
) -> bool {
    if !reads_confined() {
        return true;
    }
    if !searched && !confined_name_ok(name) {
        note_refused(name, None);
        return false;
    }
    let mut roots: Vec<std::path::PathBuf> = confine_roots().to_vec();
    if let Ok(cwd) = std::env::current_dir().and_then(std::fs::canonicalize) {
        roots.push(cwd);
    }
    if let Some(dir) = run().output_directory {
        if let Ok(d) = std::fs::canonicalize(&dir) {
            roots.push(d);
        }
    }
    if let Some(d) = tool_dir.and_then(|d| std::fs::canonicalize(d).ok()) {
        roots.push(d);
    }
    path_ok_noted(name, path, &roots, searched)
}

/// [`confined_path_ok`], noting a refusal (`note_refused`: the name, and
/// where it led) for the app's Problems rows. A path that does not exist
/// is missing, not refused, and is not noted.
fn path_ok_noted(name: &str, path: &Path, roots: &[std::path::PathBuf], searched: bool) -> bool {
    let ok = confined_path_ok(path, roots, searched);
    if !ok {
        if let Ok(real) = std::fs::canonicalize(path) {
            note_refused(name, Some(&real));
        }
    }
    ok
}

/// Both confinement rules for a data file the host finds for an external
/// tool it runs (`host::external`: a `.bib` or `.bst` file, for the rule's
/// state and the tool's input, #2057): `name` as the document gave it,
/// `path` where it was found, `searched` if kpathsea found it; `dirs` (the
/// project and the output directory) are roots besides
/// `FLASHTEX_CONFINE_ROOTS`. A refusal is noted. True when confinement is
/// off.
pub(crate) fn tool_input_ok(name: &str, path: &Path, searched: bool, dirs: &[&Path]) -> bool {
    if !reads_confined() {
        return true;
    }
    if !confined_name_ok(name) {
        note_refused(name, None);
        return false;
    }
    let mut roots: Vec<std::path::PathBuf> = confine_roots().to_vec();
    roots.extend(dirs.iter().filter_map(|d| std::fs::canonicalize(d).ok()));
    path_ok_noted(name, path, &roots, searched)
}

/// [`tool_read_ok`]'s rules for a host outside this crate (the XeTeX host's
/// tool rules, `flashtex-xetex` `host::tools`), whose job directories need
/// not be this process's directory or output directory: `dirs` (the
/// project and the output directory) are the roots besides
/// `FLASHTEX_CONFINE_ROOTS`. A refusal is noted (`FLASHTEX_CONFINE_REFUSED`),
/// as the pdfTeX host's `tool_input_ok` notes its own. True when
/// confinement is off.
pub fn host_tool_read_ok(name: &str, path: &Path, searched: bool, dirs: &[&Path]) -> bool {
    if !reads_confined() {
        return true;
    }
    if !searched && !confined_name_ok(name) {
        note_refused(name, None);
        return false;
    }
    let mut roots: Vec<std::path::PathBuf> = confine_roots().to_vec();
    roots.extend(dirs.iter().filter_map(|d| std::fs::canonicalize(d).ok()));
    path_ok_noted(name, path, &roots, searched)
}

/// The second rule on its own (tests call it directly).
pub(crate) fn confined_path_ok(found: &Path, roots: &[std::path::PathBuf], searched: bool) -> bool {
    let Ok(real) = std::fs::canonicalize(found) else {
        return false;
    };
    if roots.iter().any(|r| real.starts_with(r)) {
        return true;
    }
    // A search-path hit (an absolute path kpathsea built from its trees)
    // with no link anywhere in it is a TeX tree file; with
    // `FLASHTEX_CONFINE_SEARCH=roots`, only in the distribution's own trees.
    if !(searched && found.is_absolute() && real == found) {
        return false;
    }
    !search_hits_in_roots_only() || search_trees().iter().any(|t| real.starts_with(t))
}

/// `FLASHTEX_CONFINE_SEARCH=roots`: a search-path hit is allowed only in a
/// root or in one of the distribution's own trees (`search_trees`), never
/// in a `TEXINPUTS` or `TEXMFHOME` directory (`confined_path_ok`).
fn search_hits_in_roots_only() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FLASHTEX_CONFINE_SEARCH").is_some_and(|v| v == "roots"))
}

/// The distribution's own trees, links resolved: texmf.cnf's `TEXMFDIST`,
/// `TEXMFMAIN`, `TEXMFLOCAL`, `TEXMFSYSVAR`, `TEXMFSYSCONFIG` and
/// `TEXMFVAR` (what the TeX tools generate: font maps, caches), and the
/// bundle's cache (the distribution fetched without a TeX Live). Not
/// `TEXMFHOME` or `TEXMFCONFIG`, which are the user's. Read once.
fn search_trees() -> &'static [std::path::PathBuf] {
    static TREES: std::sync::OnceLock<Vec<std::path::PathBuf>> = std::sync::OnceLock::new();
    TREES.get_or_init(|| {
        let mut out = vec![];
        for var in [
            "TEXMFDIST",
            "TEXMFMAIN",
            "TEXMFLOCAL",
            "TEXMFSYSVAR",
            "TEXMFSYSCONFIG",
            "TEXMFVAR",
        ] {
            let Some(v) = with_resolver(|r| r.config_var(var)) else {
                continue;
            };
            for p in v.split([',', '{', '}', ':', ';']) {
                let p = p.trim().trim_start_matches("!!");
                if p.starts_with('/') {
                    if let Ok(c) = std::fs::canonicalize(p) {
                        out.push(c);
                    }
                }
            }
        }
        #[cfg(all(feature = "distribution", not(feature = "tex82")))]
        if let Some(c) =
            crate::bundle::default_cache_dir().and_then(|d| std::fs::canonicalize(d).ok())
        {
            out.push(c);
        }
        out
    })
}

/// The rule itself (tests call it directly).
pub(crate) fn confined_name_ok(name: &str) -> bool {
    let name = name.trim_matches('"');
    !(name.starts_with('/')
        || name.starts_with('~')
        || name.contains('$')
        || name.split(['/', '\\']).any(|c| c == ".."))
}

/// `kpse_find_tex(name)`, for the C parts' `find_input_file`
/// (`kpse_find_file(name, kpse_tex_format, true)`).
pub fn find_input(name: &str) -> Option<String> {
    if !input_name_confined_ok(name) {
        return None;
    }
    // texmfmp.c's `find_input_file` looks in -output-directory first, for
    // a name that is not absolute (so `\pdffilesize{\jobname.aux}`, which
    // LaTeX's `\IfFileExists` asks, finds the `.aux` a previous run wrote
    // there).
    if let Some(p) = in_output_directory(name, Format::Tex) {
        note_file(&p);
        read_set_open(&p);
        return Some(p);
    }
    let p = resolve_ex(name, Format::Tex, true);
    if let Some(p) = &p {
        read_set_open(p);
    }
    p
}

/// `kpse_find_file(name, format)`, for the C parts (font map files, ...).
pub fn find_file(name: &str, format: Format) -> Option<String> {
    let p = resolve(name, format);
    if let Some(p) = &p {
        read_set_open(p);
    }
    p
}

/// `kpse_find_file(name, format, true)`, as web2c's `open_input` asks for
/// every file but a TeX input: when the file is not found, kpathsea runs
/// the format's mktex script (`mktextfm` for a font metric file), takes
/// what it made, and notes a failure in `missfont.log`. For the XeTeX
/// port's `open_input` (this engine's own is `Globals::input_path`).
pub fn find_file_must_exist(name: &str, format: Format) -> Option<String> {
    let p = resolve_ex(name, format, true);
    if let Some(p) = &p {
        read_set_open(p);
    }
    p
}

/// A format file: the resolver's search path first (`TEXFORMATS`, which
/// starts with the current directory, so a format a build made for itself
/// wins, as with pdfTeX), then `FLASHTEX_FORMATS` (a colon-separated list
/// of directories where a caller keeps this engine's formats, standing in
/// for `$TEXMF/web2c/flashtex`).
///
/// Where neither has it, the format cache (`crate::formats`, DESIGN.md
/// 4.4) builds it from the files the resolver sees, as TeX Live's mktexfmt
/// would build it with fmtutil, unless `FLASHTEX_FORMAT_CACHE=off`.
fn find_format(name: &str) -> Option<String> {
    if let Some(p) = resolve(name, Format::Fmt) {
        return Some(p);
    }
    if name.contains('/') {
        return None;
    }
    if let Ok(dirs) = std::env::var("FLASHTEX_FORMATS") {
        if let Some(p) = dirs
            .split(':')
            .filter(|d| !d.is_empty())
            .map(|d| Path::new(d).join(name))
            .find(|p| p.is_file())
        {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    #[cfg(feature = "distribution")]
    if !run().ini && crate::formats::cache_enabled() {
        let fmt = name.strip_suffix(".fmt")?;
        let prog = run().program_name;
        return match with_resolver(|r| crate::formats::ensure_format(fmt, &prog, r)) {
            Ok(p) => Some(p.to_string_lossy().into_owned()),
            Err(crate::formats::FormatError::NotInFmtutil(_)) => None,
            Err(e) => {
                eprintln!("{}: {e}", invocation_name());
                None
            }
        };
    }
    None
}

// ---------------------------------------------------------------------------
// The read set, for the format cache (`crate::formats`)
// ---------------------------------------------------------------------------

/// With `FLASHTEX_READ_SET=<file>`, every lookup the engine makes and every
/// file it opens for reading are appended to that file, one per line:
/// `lookup\t<format>\t<name>\t<path, or nothing>` and `open\t<path>`. The
/// format cache runs its INITEX builds with it to learn exactly what a
/// format was made from. Without the variable it costs one check per file.
static READ_SET: Mutex<Option<Option<File>>> = Mutex::new(None);

fn read_set_note(line: &str) {
    let mut g = READ_SET.lock().unwrap();
    let f = g.get_or_insert_with(|| {
        std::env::var_os("FLASHTEX_READ_SET").and_then(|p| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
        })
    });
    if let Some(f) = f.as_mut() {
        let _ = f.write_all(format!("{line}\n").as_bytes());
    }
}

fn read_set_lookup(name: &str, format: Format, must_exist: bool, found: Option<&str>) {
    read_set_note(&format!(
        "lookup\t{}\t{}\t{name}\t{}",
        format.kpse_name(),
        must_exist as u8,
        found.unwrap_or("")
    ));
}

fn read_set_open(path: &str) {
    read_set_note(&format!("open\t{path}"));
}

/// C's `getc` on a binary file opened by `tex_b_openin` or `vf_b_open_in`:
/// the next byte, or -1 at the end. As for every `ByteFile`, `f.buf` holds
/// the byte Pascal's `f^` would show and `eof(f)` is true after the last one.
pub fn getc(f: &mut ByteFile) -> i32 {
    if f.at_eof {
        return -1;
    }
    let c = f.buf;
    get_byte(f);
    c
}

/// `kpse_find_file(name, format, must_exist)` as web2c's `open_input` asks
/// it; a file an mktex script made is recorded as an external effect.
///
/// A script that ran and made nothing (a font that is really missing:
/// mktextfm finds no METAFONT source) is no external effect: TeX Live runs
/// it again in every compile, and it makes nothing again while the trees
/// it searched are as they were. The lookup is an input like any lookup
/// that finds nothing, depending on the directories its search and the
/// script's own lookups list (`FileResolver::lookup_dirs`): a font
/// installed later changes one of them, and the next compile looks again.
/// As an effect it was a barrier, and every compile of a document naming
/// such a font ran from the start, mktextfm included. What it leaves is
/// kpathsea's line in `missfont.log`, which the run keeps (`MISSFONT`,
/// with each checkpoint) and notes again as it ends where a restore
/// skipped the lookup (`settle_missfont`).
fn resolve_ex(name: &str, format: Format, must_exist: bool) -> Option<String> {
    // Confined: a refused name is not even looked up (no mktex script runs
    // for it), and is noted (`\pdfobj file`, `\font`, a map line's font
    // file and encoding come here without `input_name_confined_ok`); what
    // is found must pass too.
    if refused_name(name, format) {
        return None;
    }
    let (found, made, deps) = with_resolver(|r| {
        let (found, ran) = r.find_ex(name, format, must_exist);
        // (a file an mktex script made is a barrier: nothing to depend on;
        // so is a failure whose note in missfont.log could not be read)
        let notes = r.missfont_notes();
        let made = ran && (found.is_some() || notes.is_none());
        note_missfont(notes.as_deref());
        let deps = (recording_reads() && !made)
            .then(|| r.lookup_dirs(name, format, Some(must_exist), found.as_deref()));
        (found, made, deps)
    });
    let found = found
        .map(|p| crate::os::path_name(&p).into_owned())
        .filter(|p| confined_found_ok(name, p, format, true));
    read_set_lookup(name, format, must_exist, found.as_deref());
    if made {
        record_effect("mktex", name.as_bytes());
    }
    note_lookup(name, format, Some(must_exist), found.as_deref(), deps);
    found
}

/// pdftex.web's `kpse_init_prog('PDFTEX', dpi, mode, nil)` and
/// `kpse_set_program_enabled(kpse_pk_format, 1, kpse_src_compile)`.
pub fn pk_init(dpi: u32, mode: Option<&[u8]>) {
    with_resolver(|r| r.init_pk("PDFTEX", dpi, mode));
}

/// writet3.c's `kpse_find_pk(name, dpi, &font_ret)` (see
/// `FileResolver::find_pk`). The file found is recorded as read
/// (`recorder_record_input`); a file mktexpk made is an external effect.
pub fn find_pk(name: &str, dpi: u32) -> Option<crate::resolver::PkGlyph> {
    recorder_fontmaps();
    if refused_name(name, Format::Pk) {
        return None;
    }
    let (g, notes) = with_resolver(|r| (r.find_pk(name, dpi, true), r.missfont_notes()));
    let g = g.filter(|g| pk_confined_ok(name, g));
    note_missfont(notes.as_deref());
    if notes.is_none() {
        record_effect("mktex", format!("{name}.{dpi}pk").as_bytes());
    }
    let path = g.as_ref().map(|g| g.path.to_string_lossy().into_owned());
    read_set_lookup(
        &format!("{name}.{dpi}pk"),
        Format::Pk,
        true,
        path.as_deref(),
    );
    if let Some(g) = &g {
        if g.made {
            record_effect("mktex", format!("{name}.{dpi}pk").as_bytes());
        }
        let p = path.unwrap_or_default();
        read_set_open(&p);
        record_file("INPUT", &p);
    }
    g
}

/// `find_pk` without mktexpk and without recording anything: a look at
/// what is there (the display-list writer's).
pub fn find_pk_quietly(name: &str, dpi: u32) -> Option<crate::resolver::PkGlyph> {
    if refused_name(name, Format::Pk) {
        return None;
    }
    with_resolver(|r| r.find_pk(name, dpi, false)).filter(|g| pk_confined_ok(name, g))
}

/// Confined (`input_name_confined_ok`): a PK file kpathsea found for font
/// `name` (along `PKFONTS`, which starts with `.`) passes as any other
/// search hit must, so a project's `cmr10.600pk` that is a link out of the
/// allowed roots is missing, as pdfTeX takes a PK file it cannot find.
fn pk_confined_ok(name: &str, g: &crate::resolver::PkGlyph) -> bool {
    confined_found_ok(name, &g.path.to_string_lossy(), Format::Pk, true)
}

/// Confined: a name the first rule refuses is not looked up at all (no
/// mktex script runs for it), and is noted as refused.
fn refused_name(name: &str, format: Format) -> bool {
    if reads_confined() && format != Format::Fmt && !confined_name_ok(name) {
        note_refused(name, None);
        return true;
    }
    false
}

thread_local! {
    /// openclose.c's `fullnameoffile`: the path the last `open_input` (or
    /// `open_in_or_pipe`) opened, before `./` is taken off `nameoffile`.
    static FULL_NAME_OF_FILE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// `fullnameoffile`, as texmfmp.c's `generic_synctex_get_current_name`
/// reads it (src/synctex.rs).
pub fn full_name_of_file() -> Option<String> {
    FULL_NAME_OF_FILE.with(|f| f.borrow().clone())
}

/// tex.ch's `tex_input_type`: 1 while `\input` opens a file, 0 for
/// `\openin`; `open_input` asks kpathsea with `must_exist` for the first.
static TEX_INPUT_TYPE: AtomicBool = AtomicBool::new(false);

fn resolve(name: &str, format: Format) -> Option<String> {
    // Confined (`input_name_confined_ok`): refused names are not looked up,
    // and are noted.
    if refused_name(name, format) {
        return None;
    }
    // kpathsea's program name selects the search paths (`TEXINPUTS.pdflatex`
    // finds latex.ltx, `TEXINPUTS.pdftex` does not); the engine name selects
    // the format directory.
    let found = with_resolver(|r| {
        let found = r
            .find(name, format)
            .map(|p| p.to_string_lossy().into_owned());
        if std::env::var_os("FLASHTEX_DEBUG_FILES").is_some() {
            eprintln!(
                "[resolve] {} {:?} {:?} -> {:?}",
                r.describe(),
                format,
                name,
                found
            );
        }
        read_set_lookup(name, format, false, found.as_deref());
        let deps = recording_reads()
            .then(|| r.lookup_dirs(name, format, None, found.as_deref().map(Path::new)));
        (found, deps)
    });
    let (found, deps) = found;
    let found = found.filter(|p| confined_found_ok(name, p, format, true));
    note_lookup(name, format, None, found.as_deref(), deps);
    found
}

// ---------------------------------------------------------------------------
// The recorder (lib/openclose.c) and the shell (texmfmp.c)
// ---------------------------------------------------------------------------

struct Recorder {
    name: String,
    file: File,
}

static RECORDER: Mutex<Option<Recorder>> = Mutex::new(None);

/// `recorder_record_input`/`recorder_record_output`: with `-recorder`, each
/// file opened is listed in `<program><pid>.fls` (renamed to
/// `<jobname>.fls` when the log file opens), after a `PWD` line.
fn record_file(prefix: &str, name: &str) {
    record_file_as(prefix, name, name)
}

/// `path` is about to be read: a file the run wrote is as a cut would have
/// left it, without the old run's tail (one a tool or another program has
/// written since is read as it is).
pub fn cut_read_back(path: &str) {
    if logical_len(path).is_some() {
        if outside_change(path).is_some() {
            own_length(&out_key(path));
        } else {
            cut_to_logical(path);
        }
    }
}

/// [`record_file`] of the file at `path`, listed in the `.fls` as `listed`.
/// The incremental journal (and so S₀'s and S₁'s keys, `host::make_key_from`)
/// notes `path`, the path found; the `.fls` gets what pdfTeX records, which
/// for `open_input` is `nameoffile + 1` after the open: without the `./` a
/// lookup puts in front of a file in the current directory (`INPUT sub.tex`
/// for `\input sub`, `INPUT ./sub.tex` for `\input ./sub`).
fn record_file_as(prefix: &str, path: &str, listed: &str) {
    if prefix == "INPUT" {
        cut_read_back(path);
        note_file(path);
    } else {
        note_output(path);
    }
    recorder_line(prefix, listed);
}

/// lib/openclose.c's `recorder_record_input` alone, for the C parts that
/// call it after a lookup of their own (texmfmp.c's `getfilesize`,
/// `getfilemoddate`, `getfiledump`, `getmd5sum`, writeimg.c's `readimage`,
/// writet1.c's `t1_open_fontfile`): an `INPUT` line in the `.fls`, the path
/// spelled as the lookup returned it (`./sub.tex` for a file in the
/// current directory). The incremental journal is not touched: the caller
/// notes its read where it reads.
pub fn recorder_record_input(name: &str) {
    recorder_line("INPUT", name);
}

/// kpathsea's own reads, which it lists through `kpse_record_input`: the
/// first lookup of a TFM, PK, GF or OFM file reads every `texfonts.map` on
/// the font map path (fontmap.c's `read_all_maps`, from tex-file.c's
/// `target_fontmaps`), once per process.
pub fn recorder_fontmaps() {
    if !fontmaps_due(&FONTMAPS_LISTED, run().recorder) {
        return;
    }
    for p in with_resolver(|r| r.find_all("texfonts.map", Format::Map)) {
        recorder_line("INPUT", &p.to_string_lossy());
    }
}

/// Whether this `.fls` lists the `texfonts.map` files already
/// (`recorder_fontmaps`); a new `.fls` (`reset_recorder`) does not.
static FONTMAPS_LISTED: AtomicBool = AtomicBool::new(false);

/// Whether the `texfonts.map` lines are due now. They are latched only once
/// a `-recorder` run lists them: in a process whose sessions differ in
/// `-recorder` (the resident host's warm-up compile has none), a TFM that a
/// session without it loads first must not keep them out of a later
/// session's `.fls`; pdfTeX, one run per process, lists them before the
/// first TFM (`INPUT .../texfonts.map`, then `INPUT .../cmr10.tfm`).
fn fontmaps_due(listed: &AtomicBool, recorder: bool) -> bool {
    recorder && !listed.swap(true, Ordering::SeqCst)
}

/// One line of the `.fls`, which the first one starts (lib/openclose.c's
/// `recorder_start`): its `PWD` line, then the `texmf.cnf` files kpathsea
/// read when it started, which it lists through `kpse_record_input`
/// (cnf.c's `read_all_cnf`; texmfmp.c lists the same files itself where
/// kpathsea starts before the options are parsed).
fn recorder_line(prefix: &str, listed: &str) {
    let r = run();
    if !r.recorder {
        return;
    }
    let fresh = RECORDER.lock().unwrap().is_none();
    let cnf = if fresh {
        with_resolver(|res| res.find_all("texmf.cnf", Format::Cnf))
    } else {
        vec![]
    };
    let mut g = RECORDER.lock().unwrap();
    if g.is_none() {
        let mut fname = format!("{}{}.fls", r.program_name, std::process::id());
        if let Some(d) = &r.output_directory {
            fname = format!("{d}/{fname}");
        }
        let Ok(mut file) = File::create(&fname) else {
            eprintln!("{}: fopen({fname}) failed", r.invocation_name);
            std::process::exit(1);
        };
        let cwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = writeln!(file, "PWD {cwd}");
        for c in &cnf {
            let _ = writeln!(file, "INPUT {}", c.to_string_lossy());
        }
        *g = Some(Recorder { name: fname, file });
    }
    if let Some(rec) = g.as_mut() {
        // (a name that is not UTF-8 as its bytes, as pdfTeX lists it)
        let mut line = format!("{prefix} ").into_bytes();
        line.extend_from_slice(&crate::os::name_bytes(listed));
        line.push(b'\n');
        let _ = rec.file.write_all(&line);
        let _ = rec.file.flush();
    }
}

/// A resident host's next run starts a new `.fls`, as a from-scratch run
/// does (#2291): the recorder opens again at the run's first file open,
/// truncating `<program><pid>.fls`, and is renamed over `<jobname>.fls`.
/// Its `texfonts.map` lines are listed again, before its first TFM, as
/// that run's are.
pub fn reset_recorder() {
    *RECORDER.lock().unwrap() = None;
    FONTMAPS_LISTED.store(false, Ordering::SeqCst);
}

/// lib/openclose.c's `recorder_record_output` alone, for the XeTeX port's
/// `open_output` (which notes the write itself): an `OUTPUT` line.
pub fn recorder_record_output(name: &str) {
    recorder_line("OUTPUT", name);
}

/// `recorder_change_filename(new_name)` for the XeTeX port's `open_log_file`
/// (the `.fls` takes the job's name; with `-output-directory`, there).
pub fn recorder_rename(new_name: &str) {
    recorder_change_filename(new_name)
}

/// `recorder_change_filename`.
fn recorder_change_filename(new_name: &str) {
    let mut g = RECORDER.lock().unwrap();
    let Some(rec) = g.as_mut() else { return };
    let mut new_name = new_name.to_string();
    if let Some(d) = run().output_directory {
        new_name = format!("{d}/{new_name}");
    }
    if std::fs::rename(&rec.name, &new_name).is_ok() {
        rec.name = new_name;
    }
}

/// texmfmp.c's `shell_cmd_is_allowed` for restricted shell escape: -1 for
/// a quoting error, 0 if the command is not in `shell_escape_commands`, 2
/// with the command re-quoted (every argument in `'...'`, or `"..."` on
/// Windows, as texmfmp.c's `QUOTE` is) if it is.
fn shell_cmd_is_allowed(cmd: &[u8], commands: &[String]) -> (i32, Vec<u8>) {
    let is_space = |c: u8| c == b' ' || c == b'\t';
    let start = cmd.iter().position(|&c| !is_space(c)).unwrap_or(cmd.len());
    let end = cmd[start..]
        .iter()
        .position(|&c| is_space(c))
        .map_or(cmd.len(), |n| start + n);
    let cmdname = &cmd[start..end];
    if !commands.iter().any(|c| c.as_bytes() == cmdname) {
        return (0, vec![]);
    }
    const QUOTE: u8 = crate::os::SHELL_QUOTE;
    let mut d: Vec<u8> = cmdname.to_vec();
    let mut s = end;
    let mut pre = true;
    while s < cmd.len() {
        let c = cmd[s];
        if c == b'\'' {
            return (-1, vec![]);
        }
        if c == b'"' {
            // `--format="a b"` becomes `'--format=''a b'` on Unix and
            // `"--format"="a b"` on WIN32.
            if !pre {
                if cfg!(windows) && cmd[s - 1] == b'=' {
                    *d.last_mut().unwrap() = QUOTE;
                    d.push(b'=');
                } else {
                    d.push(QUOTE);
                }
            }
            pre = false;
            d.push(QUOTE);
            s += 1;
            while s < cmd.len() && cmd[s] != b'"' {
                if cmd[s] == b'\'' {
                    return (-1, vec![]);
                }
                d.push(cmd[s]);
                s += 1;
            }
            if s >= cmd.len() {
                return (-1, vec![]);
            }
            s += 1;
            if s < cmd.len() && !is_space(cmd[s]) {
                return (-1, vec![]);
            }
        } else if pre && !is_space(c) {
            pre = false;
            d.push(QUOTE);
            d.push(c);
            s += 1;
        } else if !pre && is_space(c) {
            pre = true;
            d.push(QUOTE);
            d.push(c);
            s += 1;
        } else {
            d.push(c);
            s += 1;
        }
    }
    if !pre {
        d.push(QUOTE);
    }
    (2, d)
}

fn shell_command(cmd: &[u8]) -> std::process::Command {
    crate::os::shell_command(cmd)
}

/// A command the run executed: `\write18` (`runsystem`), the command
/// behind `\input|cmd` or an `\openout` to `|cmd` (`runpopen`), or the
/// editor (`calledit`). Each is an
/// effect outside the engine's state, which an incremental rerun cannot
/// replay from a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalEffect {
    /// `write18`, `pipe-in`, `pipe-out`, `edit` (the editor command of `E`
    /// at an error prompt), or `mktex` (a file an mktex script such as
    /// `mktextfm` made; `command` is then the file's name).
    pub kind: &'static str,
    /// The command as executed (after restricted-mode quoting).
    pub command: Vec<u8>,
    /// For a deterministic tool the engine runs itself (makeindex), what
    /// its result depends on and what it left (`incr`'s barrier test keeps
    /// the old run's pages past it while all of that holds).
    pub memo: Option<std::sync::Arc<ToolMemo>>,
    /// This process's count of effects when it was made: one effect,
    /// whichever runs' lists hold it (`incr` tells the new run's own
    /// commands from those it shares with the old run by it).
    pub seq: u64,
    /// How many files the run had opened for output when it ran
    /// (`opens_len`).
    pub opens: usize,
    /// The files a `\write18` command changed (`command_scene`), each with
    /// what it was just before: what a restore to a checkpoint before the
    /// command must find there again (`changed_by_command_since`).
    pub changed: Vec<FsChange>,
    /// For a command whose reads are not known (not a memoised tool, not a
    /// kept `latexminted` run): the files the run first opened for output
    /// after it, each with the hash of what it held just before that open
    /// (`None`: no file), which the command may have read there
    /// ([`command_input_moved`]).
    pub held: Vec<(String, Option<[u64; 2]>)>,
    /// For a kept `latexminted` run: what it reads that the run does not
    /// write before it, as it was then (`shellmemo::inputs_key`; `None`:
    /// not known, so it is stale as an unknown command is).
    pub inputs: Option<[u64; 2]>,
}

/// What a run of a deterministic in-process tool (`\write18` to
/// makeindex: `crate::makeindex::run_in_process_memo`) depended on and
/// left, with every path absolute ([`abs_key`]). The same command on the
/// same inputs writes the same files: the port reads nothing else (no
/// clock, no environment it does not get from the process's fixed
/// configuration) and its standard input is not one of them (a run that
/// reads it has no memo).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolMemo {
    /// Each style file looked up (kpathsea), by name, and the answer.
    pub lookups: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    /// Each file opened for reading, and a hash of its bytes (`None`: it
    /// did not open).
    pub reads: Vec<(String, Option<[u64; 2]>)>,
    /// Each `access(R_OK)`, and its answer.
    pub access: Vec<(String, bool)>,
    /// Each file written, and a hash of what the run left in it (`None`:
    /// not there after the run).
    pub writes: Vec<(String, Option<[u64; 2]>)>,
    /// Its exit status.
    pub status: i32,
}

/// `p` as an absolute path (against the working directory), in
/// [`out_key`]'s form: the paths a [`ToolMemo`] keeps.
pub fn abs_key(p: &Path) -> String {
    let p = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    out_key(&p.to_string_lossy())
}

/// One key for each file, however it is named: `p` (absolute, or against
/// the working directory) with its links resolved where it exists
/// (`std::fs::canonicalize`), else [`abs_key`]'s.
pub fn file_key(p: &str) -> String {
    match std::fs::canonicalize(crate::os::name_path(p)) {
        Ok(c) => out_key(&crate::os::path_name(&c)),
        Err(_) => abs_key(Path::new(p)),
    }
}

/// Whether the file at `p` answers `access(p, R_OK)` (the in-process
/// makeindex's check of a name: `ToolMemo::access`).
pub fn readable(p: &str) -> bool {
    #[cfg(unix)]
    {
        let Ok(c) = std::ffi::CString::new(p) else {
            return false;
        };
        // SAFETY: a NUL-terminated path.
        unsafe { libc::access(c.as_ptr(), libc::R_OK) == 0 }
    }
    #[cfg(not(unix))]
    {
        std::fs::File::open(p).is_ok()
    }
}

/// A hash of the file at `p` as the in-process makeindex reads it
/// (`flashtex_makeindex::read_input`): `Ok(None)` where it does not open,
/// `Err` for what it refuses (not a regular file, too large), and why.
pub fn tool_read_hash(p: &str) -> Result<Option<[u64; 2]>, String> {
    #[cfg(feature = "makeindex")]
    {
        match flashtex_makeindex::read_input(Path::new(p)) {
            None => Ok(None),
            Some(Ok(d)) => Ok(Some(crate::persist::hash128(&d))),
            Some(Err(why)) => Err(why),
        }
    }
    #[cfg(not(feature = "makeindex"))]
    {
        Err(format!("{p}: no in-process makeindex"))
    }
}

/// A hash of what the file at `p` holds now (`None`: it cannot be read).
pub fn disk_hash(p: &str) -> Option<[u64; 2]> {
    std::fs::read(crate::os::name_path(p))
        .ok()
        .map(|d| crate::persist::hash128(&d))
}

/// `EFFECT_SEQ` when the current compile began (`commands_stale_now`): an
/// effect numbered below it is an earlier compile's.
static FRESH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A compile begins: every command recorded so far is an earlier
/// compile's, run on the files as they were then
/// ([`stale_command_before`]).
pub fn commands_stale_now() {
    use std::sync::atomic::Ordering::Relaxed;
    FRESH_SEQ.store(EFFECT_SEQ.load(Relaxed), Relaxed);
    INPUTS_NOW.with(|c| c.borrow_mut().clear());
}

/// A kept command line and the opens before it: its `shellmemo::inputs_key`.
type InputsNow = std::collections::HashMap<(Vec<u8>, usize), Option<[u64; 2]>>;

thread_local! {
    /// `shellmemo::inputs_key` of each kept command line (with the opens
    /// before it) as found since the last `commands_stale_now`: the same
    /// for every restore a compile tries.
    static INPUTS_NOW: std::cell::RefCell<InputsNow> = std::cell::RefCell::new(InputsNow::new());
}

/// Whether the run had opened the file at `path` for output
/// among its first `opens` opens: what it held when a command then read it
/// was the run's own, which a restore to a checkpoint after the command,
/// with nothing changed before it, gives as the run gave it.
fn file_opened_before(path: &str, opens: usize) -> bool {
    if opened_by_name(path, opens) {
        return true;
    }
    let key = place_key(path);
    OPENS.with(|o| {
        o.borrow()
            .iter()
            .take(opens)
            .any(|q| !q.is_empty() && place_key(q) == key)
    })
}

/// [`file_opened_before`] where the run opened the file under this very
/// name: no path to resolve.
fn opened_by_name(path: &str, opens: usize) -> bool {
    let key = out_key(path);
    OPENS.with(|o| {
        o.borrow()
            .iter()
            .take(opens)
            .any(|q| !q.is_empty() && *q == key)
    })
}

#[cfg(test)]
thread_local! {
    /// How many paths [`place_key`] resolved (`tool_inputs_tests`).
    static PLACE_KEYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// [`file_key`], for a file that may not be there now (a command removed
/// it): its folder's real path and its name. (`file_key` of a missing file
/// keeps the path as written: `/var/...` and `/private/var/...` differ.)
fn place_key(p: &str) -> String {
    #[cfg(test)]
    PLACE_KEYS.with(|n| n.set(n.get() + 1));
    let path = crate::os::name_path(p);
    if let Ok(c) = std::fs::canonicalize(&path) {
        return out_key(&crate::os::path_name(&c));
    }
    match (path.parent(), path.file_name()) {
        (Some(d), Some(n)) => {
            let d = if d.as_os_str().is_empty() {
                Path::new(".")
            } else {
                d
            };
            match std::fs::canonicalize(d) {
                Ok(c) => out_key(&crate::os::path_name(&c.join(n))),
                Err(_) => abs_key(Path::new(p)),
            }
        }
        _ => abs_key(Path::new(p)),
    }
}

/// The command `cmd`, effect `at`, is about to run: note what it reads, if
/// that is known (`ExternalEffect::inputs`).
fn note_inputs(at: usize, cmd: &[u8]) {
    if !crate::shellmemo::kept(cmd) {
        return;
    }
    let opens = opens_len();
    let key =
        crate::shellmemo::inputs_key(cmd, &|p| file_opened_before(&p.to_string_lossy(), opens));
    if let Some(e) = EXTERNAL_EFFECTS.lock().unwrap().get_mut(at) {
        e.inputs = key;
    }
}

/// The first command among the first `effects` external effects that an
/// earlier compile ran and that is not shown to give what it gave then
/// (`None`: there is none). A command reads what no journal lists (bibtex
/// a `.bib`, a pipe whatever its program reads): a restore to a checkpoint
/// taken after it keeps what it did then, where a run from scratch runs it
/// on the files as they are now (DESIGN.md §4.5: an executed command is an
/// L3 barrier; the preamble's make S₀ fail its key, `host::Key`). Shown to
/// give the same: the in-process makeindex whose style lookups and reads of
/// files the runs do not write are the same now (`ToolMemo`; the runs'
/// own files are the restore's), a `kpsewhich -var-value=NAME`, and minted's `latexminted config`,
/// `cleanconfig` and `cleantemp` (`shellmemo::kept`: what they read is
/// the environment, and the scratch files they make and remove within the
/// run, `ReadLog::scratch`). The clock reads and mktex's font files are
/// left alone: a run from scratch reads another clock, and a made font is
/// read through the journal.
pub fn stale_command_before(effects: usize) -> Option<String> {
    let fresh = FRESH_SEQ.load(std::sync::atomic::Ordering::Relaxed);
    let fx = EXTERNAL_EFFECTS.lock().unwrap();
    fx.iter()
        .take(effects)
        .filter(|e| e.seq < fresh && matches!(e.kind, "write18" | "pipe-in" | "pipe-out"))
        .find_map(|e| {
            let cmd = || String::from_utf8_lossy(&e.command).into_owned();
            if crate::shellmemo::kept(&e.command) {
                let opens = e.opens;
                let now = INPUTS_NOW.with(|c| {
                    *c.borrow_mut()
                        .entry((e.command.clone(), opens))
                        .or_insert_with(|| {
                            crate::shellmemo::inputs_key(&e.command, &|p| {
                                file_opened_before(&p.to_string_lossy(), opens)
                            })
                        })
                });
                return match (e.inputs, now) {
                    (Some(a), Some(b)) if a == b => None,
                    _ => Some(format!(
                        "{} `{}` of an earlier compile read what is not as it was",
                        e.kind,
                        cmd()
                    )),
                };
            }
            match &e.memo {
                Some(m) => tool_inputs_changed(m, e.opens).map(|why| format!("{}: {why}", cmd())),
                None => Some(format!(
                    "{} `{}` of an earlier compile read what no journal lists",
                    e.kind,
                    cmd()
                )),
            }
        })
}

/// Why a memoised tool run would not read what it read (`None`: it
/// would), but for the files the run had opened for output before it, among
/// its first `opens` ([`file_opened_before`]). A file the run writes only after
/// the command is compared: the command read what an earlier run left there
/// (lane incr-audit-2: makeindex on an `.idx` that a later page writes).
fn tool_inputs_changed(m: &ToolMemo, opens: usize) -> Option<String> {
    for (name, found) in &m.lookups {
        #[cfg(feature = "makeindex")]
        let now = crate::makeindex::find_ist_now(name);
        #[cfg(not(feature = "makeindex"))]
        let now: Option<Vec<u8>> = None;
        if now != *found {
            return Some(format!(
                "its style file {} is found elsewhere now",
                String::from_utf8_lossy(name)
            ));
        }
    }
    for (p, h) in &m.reads {
        // (the cheap answers first: `file_opened_before` resolves the real
        // path of every file the run opened, 1 ms of each keystroke's
        // restart point on a book with four indexes)
        if !opened_by_name(p, opens) && tool_read_hash(p) != Ok(*h) && !file_opened_before(p, opens)
        {
            return Some(format!("{p} changed"));
        }
    }
    for (p, ok) in &m.access {
        if !opened_by_name(p, opens) && readable(p) != *ok && !file_opened_before(p, opens) {
            return Some(format!("whether {p} is readable changed"));
        }
    }
    None
}

/// A command the run ran (or a restore kept) whose inputs the run changed
/// after it (`None`: there is none): a run from scratch run again on what
/// this one left runs it on those (latexmk's next run), so the compile is
/// not done (`incr`'s `dirty`). For a memoised tool, a file it read that
/// the run had not opened for output before it, and that holds other bytes
/// now ([`tool_inputs_changed`]); for a command whose reads are not known,
/// a file the run first opened for output after it that holds other bytes
/// than before that open (`ExternalEffect::held`: the fuzz lane's `cp` of a
/// file a later `\openout` truncated). A kept `latexminted` run reads
/// nothing the run writes after it. Files other commands change are not
/// looked at.
pub fn command_input_moved() -> Option<String> {
    let fx = EXTERNAL_EFFECTS.lock().unwrap();
    for e in fx.iter() {
        if !matches!(e.kind, "write18" | "pipe-in" | "pipe-out") {
            continue;
        }
        let cmd = || String::from_utf8_lossy(&e.command).into_owned();
        if let Some(m) = &e.memo {
            if let Some(why) = tool_inputs_changed(m, e.opens) {
                return Some(format!("{} `{}`: {why}", e.kind, cmd()));
            }
            continue;
        }
        if crate::shellmemo::kept(&e.command) {
            continue;
        }
        for (k, h) in &e.held {
            if content_hash(k) != *h {
                return Some(format!(
                    "{} `{}` may have read {k} as it was before the run wrote it",
                    e.kind,
                    cmd()
                ));
            }
        }
    }
    None
}

/// The run is about to open `fname` for output: if it has not before, each
/// command whose reads are not known that ran before keeps what the file
/// holds now (`ExternalEffect::held`), unless it has a note of it from
/// before a restore (what the command read then).
///
/// Not a `.log` (the job's log, opened after a command only where the
/// command ran from the first line before any `\input`: it holds other
/// bytes at every end, and no command reads the run's own log).
fn note_held(fname: &str) {
    let unknown = |e: &ExternalEffect| {
        matches!(e.kind, "write18" | "pipe-in" | "pipe-out")
            && e.memo.is_none()
            && !crate::shellmemo::kept(&e.command)
    };
    let mut fx = EXTERNAL_EFFECTS.lock().unwrap();
    if !fx.iter().any(unknown) {
        return;
    }
    let k = out_key(fname);
    if k.ends_with(".log") || OPENS.with(|o| o.borrow().contains(&k)) {
        return;
    }
    let mut held = None;
    for e in fx.iter_mut().filter(|e| unknown(e)) {
        if e.held.iter().any(|(p, _)| *p == k) {
            continue;
        }
        let h = *held.get_or_insert_with(|| content_hash(fname));
        e.held.push((k.clone(), h));
    }
}

/// Keep `memo` with the last external effect recorded (the command just run).
fn memo_last_effect(memo: ToolMemo) {
    if let Some(e) = EXTERNAL_EFFECTS.lock().unwrap().last_mut() {
        e.memo = Some(std::sync::Arc::new(memo));
    }
}

/// A file a command changed (made, rewrote or removed): its name, by
/// `out_key`, and its stamp just before the command (`None`: no file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsChange {
    pub path: String,
    before: Option<Stamp>,
}

impl FsChange {
    /// What a command changed is not known: the trees were too large to
    /// list (`SCENE_MAX`), or a pipe's command has not been waited for
    /// (`pipe_waited`). Its path is empty.
    fn unknown() -> FsChange {
        FsChange {
            path: String::new(),
            before: None,
        }
    }
}

static EXTERNAL_EFFECTS: Mutex<Vec<ExternalEffect>> = Mutex::new(Vec::new());
static EFFECT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Every command this run has executed, in order.
pub fn external_effects() -> Vec<ExternalEffect> {
    EXTERNAL_EFFECTS.lock().unwrap().clone()
}

/// Record an executed command; with `FLASHTEX_EXTERNAL_EFFECTS=<file>` also
/// append it there as one line, `<kind> <command>`, for a caller outside
/// the process.
/// A read of something no re-run reproduces (`\pdfelapsedtime`): an
/// external effect, which the incremental engine treats as a barrier
/// (DESIGN.md §5.3).
pub fn note_nondeterministic(kind: &'static str) {
    record_effect(kind, b"");
}

fn record_effect(kind: &'static str, command: &[u8]) {
    note_barrier(kind);
    EXTERNAL_EFFECTS.lock().unwrap().push(ExternalEffect {
        kind,
        command: command.to_vec(),
        memo: None,
        seq: EFFECT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        opens: opens_len(),
        changed: vec![],
        held: vec![],
        inputs: None,
    });
    if let Some(p) = std::env::var_os("FLASHTEX_EXTERNAL_EFFECTS") {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
        {
            let mut line = kind.as_bytes().to_vec();
            line.push(b' ');
            line.extend_from_slice(command);
            line.push(b'\n');
            let _ = f.write_all(&line);
        }
    }
}

/// texmfmp.c's `runsystem`, for `\write18`: 0 if not allowed, 1 if run
/// (any command allowed), 2 if run as an allowed restricted command, -1
/// for a quoting error. The command's exit status is only reported.
pub fn runsystem(cmd: &[u8]) -> i32 {
    let r = run();
    if !r.shell_enabled {
        return 0;
    }
    let (allow, safecmd) = if r.restricted_shell {
        shell_cmd_is_allowed(cmd, &r.shell_commands)
    } else {
        (1, cmd.to_vec())
    };
    if allow == 2 && safecmd.contains(&b'|') {
        return 0;
    }
    if allow == 1 || allow == 2 {
        let _ = std::io::stdout().flush();
        record_effect("write18", &safecmd);
        let at = external_effects_len() - 1;
        note_inputs(at, &safecmd);
        let before = recording_reads().then(|| command_scene(true));
        let status = match in_process_tool(&safecmd, allow == 2) {
            Some(status) => status,
            // (a kept `latexminted` run whose inputs repeat is replayed
            // from its record: `crate::shellmemo`)
            None => match written_eps_dir(&safecmd) {
                Some(dir) => crate::shellmemo::status_in(&safecmd, &dir),
                None => crate::shellmemo::shell_status(&safecmd),
            },
        };
        if let Some(before) = before {
            note_command_changes(at, before);
        }
        if status != 0 {
            // system(3)'s status is the wait status: the code times 256.
            eprintln!("system returned with code {}", status * 256);
        }
    }
    allow
}

/// A `\write18` command the engine runs itself instead of through the
/// shell: makeindex (`crate::makeindex`, unless
/// `FLASHTEX_MAKEINDEX=external`) and bibtex (`crate::bibtex`, unless
/// `FLASHTEX_BIBTEX=external`). Its exit status, as the shell's would be;
/// `None` to use the shell.
#[allow(unused_variables)]
fn in_process_tool(cmd: &[u8], restricted: bool) -> Option<i32> {
    #[cfg(feature = "makeindex")]
    if crate::makeindex::in_process() {
        if let Some(args) = crate::makeindex::command_args(cmd, restricted) {
            let (status, memo) = crate::makeindex::run_in_process_memo(&args);
            if let Some(m) = memo {
                memo_last_effect(m);
            }
            return Some(status);
        }
    }
    #[cfg(feature = "bibtex")]
    if crate::bibtex::in_process() {
        if let Some(args) = crate::bibtex::command_args(cmd, restricted) {
            return Some(crate::bibtex::run_in_process(&args));
        }
    }
    None
}

/// The command `runpopen` works on. On WIN32, texmfmp.c's `runpopen` first
/// turns every `'` of the command into `"`, in place, before the restricted
/// check or `popen` sees it (TeX Live 2026, `texk/web2c/lib/texmfmp.c`
/// lines 678-684 at commit 6a300188053b8f2ded89dbd52293732a706b9c0e):
///
/// ```c
/// #ifdef WIN32
///   char *pp;
///
///   for (pp = cmd; *pp; pp++) {
///     if (*pp == '\'') *pp = '"';
///   }
/// #endif
/// ```
///
/// So on Windows `\input|"kpsewhich 'a b'"` runs where elsewhere the `'`
/// is a quotation error. Elsewhere the command is unchanged.
fn popen_command(cmd: &str, win32: bool) -> std::borrow::Cow<'_, str> {
    if win32 && cmd.contains('\'') {
        cmd.replace('\'', "\"").into()
    } else {
        cmd.into()
    }
}

/// texmfmp.c's `runpopen`: the command behind `\input|cmd` (reading) or
/// `\openout` to `|cmd` (writing), subject to the same restrictions as
/// `\write18`.
/// `run_popen(cmd, true)`, for the XeTeX engine's `u_open_in`
/// (`\input|cmd` there is texmfmp.c's `open_in_or_pipe` too): the same
/// restricted-shell check against `shell_escape_commands`, the same
/// quoting, and the same external effect recorded.
pub fn run_popen_in(cmd: &str) -> Option<std::process::Child> {
    run_popen(cmd, true)
}

fn run_popen(cmd: &str, read: bool) -> Option<std::process::Child> {
    // Every message below shows the command as rewritten, as texmfmp.c's do.
    let cmd = &*popen_command(cmd, crate::os::POPEN_QUOTES_TO_DOUBLE);
    let r = run();
    let (allow, safecmd) = if r.restricted_shell {
        shell_cmd_is_allowed(cmd.as_bytes(), &r.shell_commands)
    } else {
        (1, cmd.as_bytes().to_vec())
    };
    match allow {
        1 | 2 => {
            record_effect(if read { "pipe-in" } else { "pipe-out" }, &safecmd);
            let at = external_effects_len() - 1;
            note_inputs(at, &safecmd);
            let before = recording_reads().then(|| command_scene(true));
            let mut c = shell_command(&safecmd);
            if read {
                c.stdout(std::process::Stdio::piped());
            } else {
                c.stdin(std::process::Stdio::piped());
            }
            let child = c.spawn().ok()?;
            // (what it changed is noted when it has ended: `pipe_waited`;
            // until then it is unknown, and so for good when the pipe is
            // never closed -- an `\openin|` with no `\closein` -- or its
            // file is dropped unclosed)
            if let Some(before) = before {
                if let Some(e) = EXTERNAL_EFFECTS.lock().unwrap().get_mut(at) {
                    e.changed = vec![FsChange::unknown()];
                }
                PIPE_SCENES.with(|p| p.borrow_mut().push((child.id(), at, before)));
            }
            Some(child)
        }
        -1 => {
            eprintln!("\nrunpopen quotation error in command line: {cmd}");
            None
        }
        _ => {
            let name = cmd.split([' ', '\t']).find(|w| !w.is_empty()).unwrap_or("");
            eprintln!("\nrunpopen command not allowed: {name}");
            None
        }
    }
}

/// `fopen(name, "w")` on a file name's own bytes (Unix); elsewhere, where a
/// path is not bytes, the name with replacement characters.
fn create_by_bytes(name: &[u8]) -> Option<File> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        File::create(std::ffi::OsStr::from_bytes(name)).ok()
    }
    #[cfg(not(unix))]
    {
        File::create(String::from_utf8_lossy(name).as_ref()).ok()
    }
}

impl Globals {
    /// `name_of_file`. `name_length` is authoritative when set, but §51
    /// opens the pool file without setting it: then the blank-padded buffer
    /// is trimmed. A name with its length set keeps its spaces, as the C
    /// string does: `\openin1={ b}` looks for ` b.tex`, not `b.tex`.
    /// Its bytes are the file system's (UTF-8 names come out as they went
    /// in); a name that is not UTF-8 keeps its bytes, escaped
    /// (`os::name_from_bytes`: `caf\0E9.tex`), which the calls that reach
    /// the OS give back (`os::name_path`, #2524).
    ///
    /// This is the name as web2c's C side sees it (`nameoffile + 1`, a C
    /// string), so it ends at a NUL (`^^@`) in the name: pdfTeX's
    /// `\input b^^@zz` reads `b.tex`, `\openout1=w^^@x.tex` writes `w`, and
    /// `\openin1=^^@x` opens what the empty name opens. The string TeX
    /// itself keeps (and prints, as in `\openout1 = `w^^@x.tex'`) is whole.
    fn raw_file_name(&self) -> String {
        let raw: &[u8] = if self.name_length > 0 {
            &self.name_of_file[..self.name_length as usize]
        } else {
            &self.name_of_file[..]
        };
        let raw = raw.split(|&b| b == 0).next().unwrap_or_default();
        let s = crate::os::name_from_bytes(raw);
        if self.name_length > 0 {
            s.into_owned()
        } else {
            s.trim().to_string()
        }
    }

    /// `name_of_file`'s bytes, trimmed as [`Self::raw_file_name`] trims
    /// them, when they are not UTF-8 (a Latin-1 `^^e9` in `\openout`); None
    /// for a UTF-8 name.
    fn non_utf8_file_name(&self) -> Option<Vec<u8>> {
        let raw: &[u8] = if self.name_length > 0 {
            &self.name_of_file[..self.name_length as usize]
        } else {
            &self.name_of_file[..]
        };
        let raw = raw.trim_ascii();
        std::str::from_utf8(raw).is_err().then(|| raw.to_vec())
    }

    /// Split off a `tex.web` device name (§§514, 520: `TeXinputs:`,
    /// `TeXfonts:`, `TeXformats:`); never a drive letter or a URL.
    fn split_area(s: &str) -> (&str, &str) {
        match s.find(':') {
            Some(i) if i > 1 && s[..i].chars().all(|c| c.is_ascii_alphabetic()) => {
                (&s[..i], &s[i + 1..])
            }
            _ => ("", s),
        }
    }

    /// Where to open an input file (lib/openclose.c's `open_input`): a
    /// relative name in `-output-directory` first, as it is, else looked up
    /// by the resolver in the format its device name implies. As web2c
    /// does, the path found is written back into `name_of_file`, so
    /// `a_make_name_string` -- and therefore the `(` line in the log --
    /// shows `./story.tex` exactly as pdfTeX's does.
    fn input_path(&mut self, default: Format, must_exist: bool) -> Option<String> {
        crate::os::io_time(crate::os::io::LOOKUP, || {
            self.input_path_timed(default, must_exist)
        })
    }

    fn input_path_timed(&mut self, default: Format, must_exist: bool) -> Option<String> {
        FULL_NAME_OF_FILE.with(|f| *f.borrow_mut() = None);
        // (only a `stat` made by this lookup may stand for the file when
        // it is opened next: `open_bytes`)
        LAST_STAT.with(|l| *l.borrow_mut() = None);
        let s = self.raw_file_name();
        // tex.web's device names (§§514, 520: `TeXinputs:`, `TeXfonts:`,
        // `TeXformats:`). Pure tex.web (`tex82`: Knuth's trip test) parses
        // `:` as an area delimiter and itself prepends `TEX_area` and
        // `TEX_font_area` (§§537, 563), so there a device name means its
        // device, as tripman.tex expects. Under web2c's change files (the
        // product, etrip) an area ends only at `/` and a device name
        // survives only as the spelling of web2c's own defaults: the format
        // `w_open_in` opens (`TEX_format_default`, §524) and INITEX's string
        // pool (§51, before `ready_already`). Any other name is the
        // document's and is literal, as in web2c: pdfTeX answers
        // `\input TeXformats:/etc/hosts` with "I can't find file
        // `TeXformats:/etc/hosts'", and the name must never select the
        // format search (whose files are not confined).
        let tex82 = cfg!(feature = "tex82");
        let (area, base) = if tex82 || default == Format::Fmt {
            Self::split_area(&s)
        } else {
            ("", s.as_str())
        };
        if (tex82 || self.ready_already != 314159)
            && Self::split_area(&s).1.eq_ignore_ascii_case("TEX.POOL")
        {
            let p = pool_path();
            read_set_open(&p);
            return Some(p);
        }
        let format = match area {
            "TeXfonts" if tex82 => Format::Tfm,
            "TeXformats" if tex82 => Format::Fmt,
            "TeXinputs" if tex82 => Format::Tex,
            "" | "TeXformats" => default,
            _ => return None, // web2c: no other device holds a format
        };
        let (found, searched) = match in_output_directory(base, format) {
            Some(p) => (p, false),
            None if format == Format::Fmt => (find_format(base)?, true),
            None => {
                if format == Format::Tfm {
                    recorder_fontmaps();
                }
                (resolve_ex(base, format, must_exist)?, true)
            }
        };
        // openclose.c: `fullnameoffile` is the path found; `nameoffile`
        // loses the `./` kpathsea puts in front of a file in the current
        // directory, unless the name asked for had it too.
        FULL_NAME_OF_FILE.with(|f| *f.borrow_mut() = Some(found.clone()));
        let shown = match found.strip_prefix("./") {
            Some(rest) if searched && !rest.is_empty() && !s.starts_with("./") => rest,
            _ => found.as_str(),
        };
        self.set_name_of_file(shown);
        // (openclose.c: `recorder_record_input (nameoffile + 1)`)
        record_file_as("INPUT", &found, shown);
        read_set_open(&found);
        Some(found)
    }

    /// lib/openclose.c's `open_input(&f, format, FOPEN_RBIN_MODE)` for
    /// the C parts (writet3.c's `.pgc` files, writettf.c's font files): the
    /// path of the file named in `name_of_file`, or None. The path is
    /// `nameoffile + 1` after the call: without the `./` kpathsea puts in
    /// front of a file in the current directory, unless the name asked
    /// for had it too (openclose.c: "it looks dumb").
    pub fn open_input_path(&mut self, format: Format) -> Option<String> {
        let asked = self.raw_file_name();
        let found = self.input_path(format, true)?;
        Some(match found.strip_prefix("./") {
            Some(rest) if !rest.is_empty() && !asked.starts_with("./") => rest.to_string(),
            _ => found,
        })
    }

    /// `open_input` of file `name` (a C string the C parts put in
    /// `name_of_file` with `set_cur_file_name`'s `packfilename`).
    pub fn open_input_named(&mut self, name: &[u8], format: Format) -> Option<String> {
        let n = name.len().min(self.name_of_file.len());
        self.name_of_file.fill(b' ');
        self.name_of_file[..n].copy_from_slice(&name[..n]);
        self.name_length = n as i32;
        self.open_input_path(format)
    }

    /// Replace `name_of_file` by `name`, as web2c does after opening a file.
    fn set_name_of_file(&mut self, name: &str) {
        // (a name that is not UTF-8 by its own bytes: `raw_file_name`)
        let name = crate::os::name_bytes(name);
        let n = name.len();
        if n <= self.name_of_file.len() {
            self.name_of_file.fill(b' ');
            self.name_of_file[..n].copy_from_slice(&name);
            self.name_length = n as i32;
        }
    }

    /// lib/openclose.c's `open_output`: a relative name goes into
    /// `-output-directory`; if it cannot be created there, into texmf.cnf's
    /// `TEXMFOUTPUT`. The name opened is written back into `name_of_file`.
    /// `text`: a text file (`a_open_out`: an `\openout`, the log), which a
    /// command run before may have read ([`note_held`]); not the PDF, DVI
    /// or format.
    fn open_output_file(&mut self, text: bool) -> Option<(File, String)> {
        // Under web2c a document's name is literal (`\openout1=TeXinputs:x`
        // writes a file of that name, as pdfTeX does); pure tex.web
        // (`tex82`, trip) parses the device off, as `input_path` does.
        let s = self.raw_file_name();
        let name = if cfg!(feature = "tex82") {
            Self::split_area(&s).1.to_string()
        } else {
            s.clone()
        };
        let absolute = name.starts_with('/');
        // A name that is not UTF-8 is opened by its bytes, as web2c's
        // fopen opens it (#2298): macOS's file systems refuse it (EILSEQ),
        // so pdfTeX says `I can't write on file', and Linux creates it. The
        // bookkeeping below names it with replacement characters.
        let raw = if cfg!(feature = "tex82") {
            None
        } else {
            self.non_utf8_file_name()
        };
        // (why the disk refused the file: `note_output_refused`)
        let mut refused = None;
        let mut create = |prefix: Option<&str>, fname: &str| match &raw {
            Some(r) => {
                let mut b = prefix
                    .map(|p| format!("{p}/").into_bytes())
                    .unwrap_or_default();
                b.extend_from_slice(r);
                create_by_bytes(&b)
            }
            None => File::create(fname).map_err(|e| refused = Some(e)).ok(),
        };
        let mut fname = name.clone();
        let out_dir = run().output_directory;
        let mut prefix = None;
        if let Some(dir) = &out_dir {
            if !absolute {
                fname = format!("{dir}/{name}");
                prefix = Some(dir.as_str());
            }
        }
        file_trace(|| format!("openout {fname} disk {:?}", disk_len(&fname)));
        if text {
            note_held(&fname);
        }
        keep_instance(&fname, &out_key(&fname));
        before_truncate(&fname);
        let mut f = create(prefix, &fname);
        if f.is_none() && !absolute {
            // (the hosts: `chapters/one.aux` under the output directory, #1654)
            if let Some(dir) = &out_dir {
                if make_output_subdir(dir, &name) {
                    f = create(prefix, &fname);
                }
            }
        }
        if f.is_none() && !absolute {
            if let Some(out) = texmf_var("TEXMFOUTPUT").filter(|v| !v.is_empty()) {
                fname = format!("{out}/{name}");
                if text {
                    note_held(&fname);
                }
                keep_instance(&fname, &out_key(&fname));
                before_truncate(&fname);
                f = create(Some(&out), &fname);
            }
        }
        if let (None, Some(e)) = (&f, &refused) {
            note_output_refused(&fname, e);
        }
        if f.is_some() {
            OPENS.with(|o| o.borrow_mut().push(out_key(&fname)));
            INSTANCES.with(|v| v.borrow_mut().push(None));
            opens_changed();
            stamp_output(&fname);
            if fname != s {
                self.set_name_of_file(&fname);
            }
            record_file("OUTPUT", &fname);
        }
        f.map(|f| (f, fname))
    }

    /// A pipe instead of a file (texmfmp.c's `open_in_or_pipe`): with shell
    /// escape enabled, a name `|command` reads the command's output.
    fn open_in_pipe(&mut self, f: &mut AlphaFile) -> Option<bool> {
        let s = self.raw_file_name();
        let cmd = s.strip_prefix('|')?;
        if !run().shell_enabled {
            return None;
        }
        FULL_NAME_OF_FILE.with(|f| *f.borrow_mut() = Some(s.clone()));
        if crate::shellmemo::asked_variable(cmd.as_bytes()).is_some() {
            // (its inputs are known: `ExternalEffect::inputs`; noted as a
            // file, which none of that name is, it changed at every check)
            recorder_line("INPUT", cmd);
        } else {
            record_file("INPUT", cmd);
        }
        let mut child = run_popen(cmd, true)?;
        f.input = Some(TextIn::Pipe(BufReader::new(child.stdout.take()?)));
        // (waited for when the file is closed, as texmfmp.c's `pclose`:
        // what the command changed is noted then, `pipe_waited`)
        f.child = Some(child);
        f.have_line = f.next_line();
        f.refresh();
        f.err = 0;
        Some(true)
    }

    pub fn a_open_in(&mut self, f: &mut AlphaFile) -> bool {
        crate::os::io_time(crate::os::io::TEXT, || self.a_open_in_timed(f))
    }

    fn a_open_in_timed(&mut self, f: &mut AlphaFile) -> bool {
        *f = AlphaFile::default();
        f.err = 1;
        if let Some(ok) = self.open_in_pipe(f) {
            return ok;
        }
        // open_input: must_exist unless this is \openin.
        let must_exist = TEX_INPUT_TYPE.load(Ordering::SeqCst);
        let Some(name) = self.input_path(Format::Tex, must_exist) else {
            return false;
        };
        match File::open(crate::os::name_path(&name)) {
            Ok(h) => {
                #[cfg(not(feature = "tex82"))]
                if self.arena.extra.is_some() && name.ends_with(".aux") {
                    self.note_aux_open(&name);
                }
                f.input = Some(TextIn::File(BufReader::new(SourceFile::whole(h))));
                f.path = Some(name);
                f.have_line = f.next_line();
                f.refresh();
                f.err = 0;
                true
            }
            Err(_) => false,
        }
    }

    pub fn a_open_out(&mut self, f: &mut AlphaFile) -> bool {
        *f = AlphaFile::default();
        f.err = 1;
        // texmfmp.c's `open_out_or_pipe`: `|command` writes to the command;
        // a `.tex` TeX added is dropped when the command is one word.
        let s = self.raw_file_name();
        if let Some(full) = s.strip_prefix('|').filter(|_| run().shell_enabled) {
            let cmd = if !full.contains(' ') && !full.contains('>') {
                full.strip_suffix(".tex").unwrap_or(full)
            } else {
                full
            };
            let child = run_popen(cmd, false);
            // texmfmp.c records `fname + 1` after `runpopen`: the whole
            // name, its `.tex` put back (`OUTPUT cat.tex` for `|cat`, as
            // pdfTeX's .fls shows), with `runpopen`'s WIN32 rewrite of `'`.
            record_file(
                "OUTPUT",
                &popen_command(full, crate::os::POPEN_QUOTES_TO_DOUBLE),
            );
            let Some(mut child) = child else {
                return false;
            };
            let Some(stdin) = child.stdin.take() else {
                return false;
            };
            let m = crate::os::pipe_metadata(&stdin);
            f.output = Some(BufWriter::with_capacity(
                crate::os::stdio_buffer_size(m.as_ref()),
                Box::new(stdin),
            ));
            f.child = Some(child);
            f.err = 0;
            return true;
        }
        match self.open_output_file(true) {
            Some((h, name)) => {
                f.output = Some(Tracked::new(h, &name).stdio_text());
                f.path = Some(name);
                f.err = 0;
                true
            }
            None => false,
        }
    }

    pub fn b_open_in(&mut self, f: &mut ByteFile) -> bool {
        crate::os::io_time(crate::os::io::TFM, || self.b_open_in_timed(f))
    }

    fn b_open_in_timed(&mut self, f: &mut ByteFile) -> bool {
        *f = ByteFile::default();
        f.err = 1;
        let Some(name) = self.input_path(Format::Tfm, true) else {
            return false;
        };
        match open_bytes(&name) {
            Ok(h) => {
                f.input = Some(BufReader::new(h));
                f.path = Some(name);
                f.err = 0;
                // Pascal's `reset` leaves `f^` holding the first component:
                // `read_sixteen` (§565) reads `fbyte` before its first `fget`.
                get_byte(f);
                true
            }
            Err(_) => false,
        }
    }

    /// Is this INITEX? (changes/virtex.ch)
    pub fn ini_version(&mut self) -> bool {
        run().ini
    }

    /// Was `-etex` given? (changes/virtex.ch)
    pub fn etex_p(&mut self) -> bool {
        run().etex
    }

    /// The default format's name, on the terminal (tex.ch's banner).
    pub fn wterm_dump_name(&mut self) {
        wr_str(&mut self.term_out, &run().dump_name);
    }

    /// The default format's file name into `name_of_file` (tex.ch's
    /// `TEX_format_default`).
    pub fn pack_default_format_name(&mut self) {
        let name = default_format_file();
        let n = name.len().min(self.name_of_file.len());
        self.name_of_file.fill(b' ');
        self.name_of_file[..n].copy_from_slice(&name.as_bytes()[..n]);
        self.name_length = n as i32;
    }

    /// `fputs(name_of_file + 1, stdout)` (tex.ch [29.524]).
    pub fn wterm_name_of_file(&mut self) {
        let n = self.raw_file_name();
        wr_str(&mut self.term_out, &n);
    }

    /// `fputs(TEX_format_default + 1, stdout)` (tex.ch [29.524]).
    pub fn wterm_format_default(&mut self) {
        wr_str(&mut self.term_out, &default_format_file());
    }

    /// tex.ch's `texmf_yesno('log_openout')`: is each `\openout` logged?
    pub fn texmf_yesno_log_openout(&mut self) -> bool {
        texmf_yesno("log_openout")
    }

    /// tex.ch [29.530]'s `print_c_string(prompt_file_name_help_msg)`:
    /// cpascal.h's C string, printed with `print_char` so that it reaches
    /// the log too, and not in the string pool.
    pub fn print_prompt_file_name_help_msg(&mut self) {
        let msg: &[u8] = if cfg!(windows) {
            b"(Press Enter to retry, or Control-Z to exit"
        } else {
            b"(Press Enter to retry, or Control-D to exit"
        };
        for &c in msg {
            self.print_char(c as _);
        }
    }

    /// `open_input(&f, kpse_tex_format, FOPEN_RBIN_MODE)` (pdftex.h's
    /// `texbopenin`): a TeX input file read as bytes (`\pdfobj file`).
    ///
    /// Its one caller, pdftex.web's "Write out a PDF object", copies every
    /// byte to the end, so for the incremental journal this is a read of
    /// the whole file (`note_whole_read`, as `\pdfmdfivesum file`), not only
    /// the lookup that found it. Without the close after all of it, a
    /// document embedding its own source (`\immediate\pdfobj stream file
    /// {\jobname.tex}`) had restart points after the embed, its stream still
    /// before a later edit, and kept the object with the old source (lane
    /// REVIEW-INCR, `tests/incremental.rs`).
    pub fn tex_b_openin(&mut self, f: &mut ByteFile) -> bool {
        let ok = self.byte_open_in(f, Format::Tex);
        if ok {
            if let Some(p) = f.path.as_deref() {
                note_whole_read(p);
            }
        }
        ok
    }

    /// `open_input(&f, kpse_vf_format, FOPEN_RBIN_MODE)` (pdftex.h's
    /// `vfbopenin`).
    pub fn vf_b_open_in(&mut self, f: &mut ByteFile) -> bool {
        self.byte_open_in(f, Format::Vf)
    }

    fn byte_open_in(&mut self, f: &mut ByteFile, format: Format) -> bool {
        *f = ByteFile::default();
        f.err = 1;
        // open_input: must_exist except for VF files and \openin.
        let must_exist = format != Format::Vf
            && (format != Format::Tex || TEX_INPUT_TYPE.load(Ordering::SeqCst));
        let Some(name) = self.input_path(format, must_exist) else {
            return false;
        };
        match File::open(crate::os::name_path(&name)) {
            Ok(h) => {
                f.input = Some(BufReader::new(InFile::Disk(h)));
                f.path = Some(name);
                f.err = 0;
                get_byte(f);
                true
            }
            Err(_) => false,
        }
    }

    pub fn b_open_out(&mut self, f: &mut ByteFile) -> bool {
        *f = ByteFile::default();
        match self.open_output_file(false) {
            Some((h, name)) => {
                f.output = Some(Tracked::new(h, &name).stdio());
                f.path = Some(name);
                f.err = 0;
                true
            }
            None => {
                f.err = 1;
                false
            }
        }
    }

    pub fn w_open_in(&mut self, f: &mut WordFile) -> bool {
        *f = WordFile::default();
        f.err = 1;
        let asked = self.raw_file_name();
        let Some(name) = self.input_path(Format::Fmt, true) else {
            return false;
        };
        match File::open(crate::os::name_path(&name)) {
            Ok(h) => {
                {
                    let mut l = LOADED_FORMATS.lock().unwrap();
                    match l.iter_mut().find(|(a, _)| *a == asked) {
                        Some(e) => e.1 = name.clone(),
                        None => l.push((asked, name.clone())),
                    }
                }
                f.input = Some(BufReader::new(h));
                f.path = Some(name);
                f.err = 0;
                // As for `b_open_in`: §1307 reads `fmt_file^.int` before the
                // first `undump_wd`, which itself starts with a `get`.
                get_word(f);
                true
            }
            Err(_) => false,
        }
    }

    pub fn w_open_out(&mut self, f: &mut WordFile) -> bool {
        *f = WordFile::default();
        match self.open_output_file(false) {
            Some((h, name)) => {
                f.output = Some(BufWriter::new(h));
                f.path = Some(name);
                f.err = 0;
                true
            }
            None => {
                f.err = 1;
                false
            }
        }
    }

    pub fn a_close(&mut self, f: &mut AlphaFile) {
        if let Some(TextIn::File(r)) = f.input.as_mut() {
            if let Ok((p, off)) = in_offset(r, &f.path) {
                note_close(&p, off);
            }
        }
        #[cfg(not(feature = "tex82"))]
        if self.arena.extra.is_some() {
            if let Some(p) = f.path.clone() {
                if p.ends_with(".aux") {
                    self.note_aux_close(&p);
                }
            }
            self.note_input_close();
        }
        f.close();
    }
    pub fn b_close(&mut self, f: &mut ByteFile) {
        f.close();
    }
    pub fn w_close(&mut self, f: &mut WordFile) {
        f.close();
    }

    pub fn a_make_name_string(&mut self, _f: &mut AlphaFile) -> i32 {
        self.make_name_string()
    }
    pub fn b_make_name_string(&mut self, _f: &mut ByteFile) -> i32 {
        self.make_name_string()
    }
    pub fn w_make_name_string(&mut self, _f: &mut WordFile) -> i32 {
        self.make_name_string()
    }

    /// `tex.web` §31, with the system-dependent lookahead done by `AlphaFile`.
    pub fn input_ln(&mut self, f: &mut AlphaFile, bypass_eoln: bool) -> bool {
        #[cfg(not(feature = "tex82"))]
        if self.arena.extra.is_some() {
            self.maybe_request_timed_checkpoint(Some(f));
        }
        if bypass_eoln && !eof(f) {
            get_char(f);
        }
        self.last = self.first;
        if eof(f) {
            return false;
        }
        let mut last_nonblank = self.first;
        // The rest of the line at once, when the loop below would copy all
        // of it without reaching its overflow test (`last >= buf_size-1`
        // holds for no `last` in `lo..hi`): the same bytes through `xord`,
        // `max_buf_stack` raised to `hi` as the loop's steps raise it, the
        // same last non-blank, and the line consumed as `get_char` leaves it.
        #[cfg(not(feature = "tex82"))]
        if f.have_line && f.pos < f.line.len() {
            let lo = self.last as usize;
            let hi = lo + (f.line.len() - f.pos);
            if hi <= (crate::generated::consts::buf_size - 1) as usize && hi <= self.buffer.len() {
                if hi as i32 > self.max_buf_stack {
                    self.max_buf_stack = hi as i32;
                }
                let xord: &[crate::generated::types::ASCII_code] = &self.xord[..256];
                let dst = self.buffer.slice_mut(lo, hi);
                let mut nb = 0;
                for (k, (d, &c)) in dst.iter_mut().zip(&f.line[f.pos..]).enumerate() {
                    *d = xord[c as usize];
                    if *d != b' ' as crate::generated::types::ASCII_code {
                        nb = k + 1;
                    }
                }
                if nb > 0 {
                    last_nonblank = (lo + nb) as i32;
                }
                f.pos = f.line.len();
                f.refresh();
                self.last = last_nonblank;
                return true;
            }
        }
        while !eoln(f) {
            // texmfmp.c's `input_line` reads while `last < bufsize`; a line
            // that reaches `buffer[bufsize-1]` stops it before it sees the
            // line's end, and it gives up: two lines on stderr and
            // `uexit(1)`, without TeX's error machinery.
            #[cfg(not(feature = "tex82"))]
            if self.last >= crate::generated::consts::buf_size - 1 {
                let text = format!(
                    "Unable to read an entire line---bufsize={}.",
                    crate::generated::consts::buf_size
                );
                let help = "Please increase buf_size in texmf.cnf.";
                eprintln!("! {text}");
                eprintln!("{help}");
                // A resident host's compile reports it too (diag-v1).
                self.dg_input_line_overflow(text.as_bytes(), help.as_bytes());
                exit_process(self, 1);
            }
            if self.last >= self.max_buf_stack {
                self.max_buf_stack = self.last + 1;
                #[cfg(feature = "tex82")]
                if self.max_buf_stack == crate::generated::consts::buf_size {
                    self.buffer_overflow();
                }
            }
            let c = f.buf;
            self.buffer[self.last as usize] = self.xord[c as usize];
            get_char(f);
            self.last += 1;
            if self.buffer[(self.last - 1) as usize] != b' ' as i32 {
                last_nonblank = self.last;
            }
        }
        self.last = last_nonblank;
        true
    }

    /// The number of the pool string TANGLE wrote for `text` (the system
    /// layer is not tangled, so it cannot write `"buffer size"` itself).
    #[cfg(feature = "tex82")]
    fn pool_string_number(&self, text: &[u8]) -> i32 {
        for s in 256..self.str_ptr {
            let (a, b) = (
                self.str_start[s as usize] as usize,
                self.str_start[s as usize + 1] as usize,
            );
            if self.str_pool[a..b]
                .iter()
                .map(|&c| c as u8)
                .eq(text.iter().copied())
            {
                return s;
            }
        }
        0
    }

    /// `tex.web` §35, "Report overflow of the input buffer, and abort".
    #[cfg(feature = "tex82")]
    fn buffer_overflow(&mut self) {
        if self.format_ident == 0 {
            eprintln!("Buffer size exceeded!");
            final_end(self);
        } else {
            self.cur_input.loc_field = self.first;
            self.cur_input.limit_field = self.last - 1;
            // `overflow("buffer size", buf_size)`.
            let s = self.pool_string_number(b"buffer size");
            self.overflow(s, crate::generated::consts::buf_size);
        }
    }

    /// `tex.web` §37 (`function init_terminal:boolean`). The command line, if
    /// any, stands in for the first `**` line, which is how INITEX is driven in
    /// practice.
    pub fn init_terminal(&mut self) -> bool {
        let mut term = ::core::mem::take(&mut self.term_in);
        let r = self.init_terminal_inner(&mut term);
        self.term_in = term;
        r
    }

    fn init_terminal_inner(&mut self, f: &mut AlphaFile) -> bool {
        *f = AlphaFile::default();
        f.input = Some(match take_command_line() {
            Some(lines) if !lines.is_empty() => TextIn::Pre(lines, 0),
            _ => TextIn::Stdin,
        });
        f.have_line = f.next_line();
        f.refresh();
        loop {
            if !matches!(f.input, Some(TextIn::Pre(..))) {
                print!("**");
                let _ = std::io::stdout().flush();
            }
            // `input_ln(term_in, true)` would skip the line we just loaded.
            self.last = self.first;
            if eof(f) {
                println!("\n! End of file on the terminal... why?");
                return false;
            }
            let mut last_nonblank = self.first;
            while !eoln(f) {
                let c = f.buf;
                self.buffer[self.last as usize] = self.xord[c as usize];
                get_char(f);
                self.last += 1;
                if self.buffer[(self.last - 1) as usize] != b' ' as i32 {
                    last_nonblank = self.last;
                }
            }
            self.last = last_nonblank;
            self.cur_input.loc_field = self.first;
            while self.cur_input.loc_field < self.last
                && self.buffer[self.cur_input.loc_field as usize] == b' ' as i32
            {
                self.cur_input.loc_field += 1;
            }
            if self.cur_input.loc_field < self.last {
                return true;
            }
            println!("Please type the name of your input file.");
            read_ln(f);
        }
    }
}

// ---------------------------------------------------------------------------
// The routines changes/web2c-run.ch declares
// ---------------------------------------------------------------------------

/// texmfmp.c's `find_suffix`: the extension of the last path component.
fn has_suffix(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.contains('.')
}

/// texmfmp.c's `tcx_get_num`: `strtol(start, post, 0)`, i.e. leading
/// blanks, a sign, then hexadecimal after `0x`, octal after `0`, else
/// decimal; -1 (with a warning unless the rest is blank) when there is no
/// number or it is out of `0..=upb`.
fn tcx_get_num(upb: i64, line_no: usize, s: &[u8], file: &str) -> (i64, usize) {
    let mut i = 0;
    while i < s.len() && s[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let (radix, mut j) = if s.len() > i + 1
        && s[i] == b'0'
        && (s[i + 1] == b'x' || s[i + 1] == b'X')
        && s.get(i + 2).is_some_and(|c| c.is_ascii_hexdigit())
    {
        (16, i + 2)
    } else if s.get(i) == Some(&b'0') {
        (8, i)
    } else {
        (10, i)
    };
    let digits_start = j;
    let mut v: i64 = 0;
    while j < s.len() && (s[j] as char).is_digit(radix) {
        v = v
            .saturating_mul(radix as i64)
            .saturating_add((s[j] as char).to_digit(radix).unwrap() as i64);
        j += 1;
    }
    if j == digits_start {
        // Could not get a number. If blank line, fine. Else complain.
        let rest = s;
        if rest.iter().any(|c| !c.is_ascii_whitespace()) {
            eprintln!(
                "{file}:{line_no}: Expected numeric constant, not `{}'.",
                String::from_utf8_lossy(rest)
            );
        }
        return (-1, 0);
    }
    if neg {
        v = -v;
    }
    if v < 0 || v > upb {
        eprintln!("{file}:{line_no}: Destination charcode {v} <0 or >{upb}.");
        return (-1, j);
    }
    (v, j)
}

#[cfg(not(feature = "tex82"))]
impl Globals {
    /// tex.ch's `setup_bound_var` calls for the values that are variables
    /// here (their defaults are tex.ch's).
    pub fn setup_bound_vars(&mut self) {
        self.error_line = setup_bound_var("error_line", 79);
        self.half_error_line = setup_bound_var("half_error_line", 50);
        self.max_print_line = setup_bound_var("max_print_line", 79);
        self.expand_depth = setup_bound_var("expand_depth", 10000);
    }
    pub fn web2c_interaction_option(&mut self) -> i32 {
        run().interaction_option
    }
    pub fn web2c_file_line_error_style_p(&mut self) -> bool {
        run().file_line_error
    }
    pub fn web2c_halt_on_error_p(&mut self) -> bool {
        run().halt_on_error
    }
    pub fn web2c_parse_first_line_p(&mut self) -> bool {
        run().parse_first_line
    }
    pub fn web2c_dump_line(&mut self) -> bool {
        run().dump_line
    }
    pub fn web2c_eight_bit_p(&mut self) -> bool {
        run().eight_bit
    }
    pub fn web2c_translate_filename_p(&mut self) -> bool {
        run().translate_filename.is_some()
    }
    /// texmfmp.c's `mltexp`: `-mltex`.
    pub fn web2c_mltex_p(&mut self) -> bool {
        run().mltex
    }
    /// texmfmp.c's `enctexp`: `-enc`.
    pub fn web2c_enctex_p(&mut self) -> bool {
        run().enctex
    }
    pub fn web2c_shellenabledp(&mut self) -> bool {
        run().shell_enabled
    }
    pub fn web2c_restrictedshell(&mut self) -> bool {
        run().restricted_shell
    }
    /// The length of texmfmp.c's `outputcomment` (`-output-comment`, else
    /// texmf.cnf's `output_comment`), which tex.ch [32.617] writes as the
    /// DVI comment; -1 if there is none.
    pub fn web2c_output_comment_length(&mut self) -> i32 {
        with_run(|r| r.output_comment.as_ref().map_or(-1, |c| c.len() as i32))
    }
    /// Its byte `i`, counting from 0.
    pub fn web2c_output_comment_char(&mut self, i: i32) -> i32 {
        with_run(|r| {
            r.output_comment
                .as_ref()
                .map_or(0, |c| c[i as usize] as i32)
        })
    }
    /// tex.ch [49.1265]'s `kpse_make_tex_discard_errors := ...`, which the
    /// engine also keeps in its own global of that name, so that a
    /// checkpoint carries it (`fill_scalars` sets it again).
    pub fn kpse_set_make_tex_discard_errors(&mut self, discard: bool) {
        set_mktex_discard(discard);
    }
    /// texmfmp.c's `pdfoutputoption`/`pdfoutputvalue` (`-output-format`)
    /// and `pdfdraftmodeoption`/`pdfdraftmodevalue` (`-draftmode`).
    pub fn web2c_pdf_options(
        &mut self,
        o_opt: &mut i32,
        o_val: &mut i32,
        d_opt: &mut i32,
        d_val: &mut i32,
    ) {
        let r = run();
        (*o_opt, *o_val) = match r.output_format {
            Some(v) => (1, v),
            None => (0, 0),
        };
        (*d_opt, *d_val) = if r.draftmode { (1, 1) } else { (0, 0) };
    }

    /// web2c's `versionstring` after the banner, on the terminal.
    pub fn wterm_version_string(&mut self) {
        wr_str(&mut self.term_out, WEB2C_VERSION);
    }

    /// The same in the log.
    pub fn wlog_version_string(&mut self) {
        wr_str(&mut self.log_file, WEB2C_VERSION);
    }

    /// utils.c's `makepdftexbanner`: `pdftex_banner` becomes the string
    /// `BANNER versionstring kpathsea_version_string`, once per run. (C's
    /// `static boolean pdftexbanner_init` lives as long as the process,
    /// which is one run; a resident host makes many runs in one process, so
    /// the flag is the engine's own `pdftex_banner`, nonzero once made.)
    pub fn make_pdftex_banner(&mut self) {
        if self.pdftex_banner != 0 {
            return;
        }
        let s = format!(
            "{BANNER}{WEB2C_VERSION} {}",
            crate::resolver::kpathsea_version()
        );
        // `pdftexbanner = maketexstring(s)`
        self.pdftex_banner = self.make_tex_string(s.as_bytes());
    }

    /// The TCX file's name, as found, into the log (`fputs` in tex.ch).
    pub fn wlog_translate_filename(&mut self) {
        if let Some(t) = run().translate_filename {
            for b in t.bytes() {
                wr_char(&mut self.log_file, b);
            }
        }
    }

    /// The same on the terminal (tex.ch [5.61]).
    pub fn wterm_translate_filename(&mut self) {
        if let Some(t) = run().translate_filename {
            wr_str(&mut self.term_out, &t);
        }
    }

    /// texmfmp.c's `readtcxfile`: the TCX file named by `-translate-file`
    /// (`.tcx` added if it has no extension), found along the web2c path,
    /// updates `xord`, `xchr` and `xprn`. Its full name replaces the one
    /// given, and is what the log shows.
    pub fn read_tcx_file(&mut self) {
        let Some(mut name) = run().translate_filename else {
            return;
        };
        if !has_suffix(&name) {
            name.push_str(".tcx");
        }
        let Some(found) = resolve(&name, Format::Web2c) else {
            // `translate_filename` is now kpse_find_file's NULL: no TCX file
            // after the banner or in the log, and the format's `xord`,
            // `xchr` and `xprn` stand (tex.ch [50.1308]). kpathsea's
            // WARNING1 names no program.
            with_run(|r| r.translate_filename = None);
            self.translate_filename_p = false;
            eprintln!("warning: Could not open char translation file `{name}'.");
            return;
        };
        with_run(|r| r.translate_filename = Some(found.clone()));
        read_set_open(&found);
        let Ok(f) = File::open(&found) else {
            eprintln!("{}: fopen({found}) failed", invocation_name());
            std::process::exit(1);
        };
        let mut r = BufReader::new(f);
        let mut line = vec![];
        let mut line_no = 0;
        while read_tex_line(&mut r, &mut line) {
            if let Some(i) = line.iter().position(|&c| c == b'%') {
                line.truncate(i);
            }
            line_no += 1;
            let (first, p1) = tcx_get_num(255, line_no, &line, &found);
            if first < 0 {
                continue;
            }
            let rest = &line[p1..];
            let (second, p2) = tcx_get_num(255, line_no, rest, &found);
            let (second, printable) = if second >= 0 {
                self.xord[first as usize] = second as _;
                self.xchr[second as usize] = first as _;
                let (mut printable, _) = tcx_get_num(1, line_no, &rest[p2..], &found);
                if printable == -1 {
                    printable = 1;
                }
                if (32..=126).contains(&second) {
                    printable = 1;
                }
                (second, printable)
            } else {
                (first, 1)
            };
            self.xprn[second as usize] = printable as u8 as i32; // C: an `unsigned char`
        }
    }

    /// tex.ch's `do_final_end`.
    pub fn do_final_end(&mut self) {
        final_end(self)
    }

    /// texmfmp.c's `makefullnamestring`: `maketexstring(fullnameoffile)`,
    /// or the empty string `""` (`getnullstr`) when there is none.
    pub fn make_full_name_string(&mut self) -> i32 {
        let full = FULL_NAME_OF_FILE
            .with(|f| f.borrow().clone())
            .unwrap_or_default();
        // (a name that is not UTF-8 by its bytes: `raw_file_name`)
        self.make_tex_string(&crate::os::name_bytes(&full))
    }

    /// texmfmp.c's `getjobname`: `-jobname`, else `s`.
    pub fn get_job_name(&mut self, s: i32) -> i32 {
        match run().job_name {
            Some(j) => self.make_tex_string(j.as_bytes()),
            None => s,
        }
    }

    /// `recorder_change_filename(name_of_file)`.
    pub fn recorder_change_filename(&mut self) {
        let n = self.raw_file_name();
        recorder_change_filename(&n);
    }

    /// tex.ch's `tex_input_type:=1` (`\input`) or `:=0` (`\openin`).
    pub fn set_tex_input_type(&mut self, input: bool) {
        TEX_INPUT_TYPE.store(input, Ordering::SeqCst);
    }

    /// kpathsea's `kpse_in_name_ok`; a refusal names `argv[0]` as given.
    pub fn kpse_in_name_ok(&mut self) -> bool {
        let n = self.raw_file_name();
        let inv = invocation_name();
        input_name_confined_ok(&n) && with_resolver(|r| r.name_ok_as(&n, false, &inv))
    }

    /// kpathsea's `kpse_out_name_ok`: `Not writing to NAME (openout_any =
    /// p; no extended check).` on stderr after `argv[0]` as given, as
    /// pdfTeX's own kpathsea says it (#2274).
    pub fn kpse_out_name_ok(&mut self) -> bool {
        let n = self.raw_file_name();
        let inv = invocation_name();
        with_resolver(|r| r.name_ok_as(&n, true, &inv))
    }

    /// texmfmp.c's `runsystem` on `str_pool[s..s+l-1]`. The output files
    /// the run closed that the command removes or changes are noted as its own
    /// doing (`note_changed_by_command`).
    pub fn runsystem(&mut self, s: i32, l: i32) -> i32 {
        let cmd: Vec<u8> = (s..s + l)
            .map(|k| self.str_pool[k as usize] as u8)
            .collect();
        let mut open = OpenOutputs(vec![]);
        self.visit_files(&mut open);
        let open: Vec<&str> = open.0.iter().map(String::as_str).collect();
        let before = closed_outputs_as_left(&open);
        let r = runsystem(&cmd);
        if r == 1 || r == 2 {
            note_changed_by_command(before);
        }
        r
    }

    /// texmfmp.c's `calledit` (tex.ch [51.1333]), after `E` at an error
    /// prompt: the editor command of `TEXEDIT` (the environment or
    /// texmf.cnf, else web2c's default `vi +%d '%s'`), its `%s` the file
    /// name `str_pool[s..s+l-1]` and its `%d` the line `n`, run by the
    /// shell; then the program ends with status 1, whatever the editor did.
    /// The input files need not be closed first, as `calledit` does: they
    /// are only read, and the process ends.
    pub fn call_edit(&mut self, s: i32, l: i32, n: i32) {
        let name: Vec<u8> = (s..s + l)
            .map(|k| self.xchr[self.str_pool[k as usize] as usize])
            .collect();
        run_editor(&name, n);
        exit_process(self, 1)
    }
}

/// `calledit`'s editor run, shared with the XeTeX port: the command of
/// `TEXEDIT` (the environment or texmf.cnf, else web2c's default `vi +%d
/// '%s'`) with `%s` the file name `name` (the bytes `Xchr` gave) and `%d`
/// the line `n`, run by the shell; `! Trouble executing` on stderr when it
/// fails. The caller ends the program with status 1 after it.
pub fn run_editor(name: &[u8], n: i32) {
    let edit = texmf_var("TEXEDIT").unwrap_or_else(|| "vi +%d '%s'".into());
    match edit_command(edit.as_bytes(), name, n) {
        Ok(cmd) => {
            let _ = std::io::stdout().flush();
            record_effect("edit", &cmd);
            if c_system(&cmd) != 0 {
                eprintln!("! Trouble executing `{}'.", String::from_utf8_lossy(&cmd));
            }
        }
        // kpathsea's FATAL: `%s: fatal: ` and `.\n` around the message.
        Err(twice) => eprintln!(
            "{}: fatal: call_edit: `%%{twice}' appears twice in editor command.",
            invocation_name()
        ),
    }
}

/// C's `system(3)`, as `calledit` calls it: `/bin/sh -c cmd` (the command
/// ends at a NUL, as a C string does), with SIGINT and SIGQUIT ignored and
/// SIGCHLD blocked in this process while it waits, and both signals back to
/// their defaults in the child, so that Ctrl-C in the editor does not end
/// the program before the editor does. Its result is the wait status (0
/// when the command exited with 0).
///
/// `system` passes an ignored signal on to the command, and Rust's runtime
/// ignores SIGPIPE in this program where pdfTeX leaves it at its default;
/// so SIGPIPE is set to its default around the call and put back after it.
/// (Only `SIG_IGN` or `SIG_DFL` is ever there, which `signal` restores
/// exactly.)
#[cfg(unix)]
fn c_system(cmd: &[u8]) -> i32 {
    use std::ffi::{c_char, c_int};
    extern "C" {
        fn system(command: *const c_char) -> c_int;
        fn signal(sig: c_int, handler: usize) -> usize;
    }
    const SIGPIPE: c_int = 13; // the same on Linux, macOS and the BSDs
    const SIG_DFL: usize = 0;
    const SIG_ERR: usize = usize::MAX; // `(void (*)(int))-1`
    let end = cmd.iter().position(|&b| b == 0).unwrap_or(cmd.len());
    let c = std::ffi::CString::new(&cmd[..end]).expect("no NUL before `end`");
    // SAFETY: `signal` with a valid signal number and `SIG_DFL`, then the
    // disposition it returned; `system` gets a NUL-terminated string that
    // outlives the call and keeps no pointer to it.
    unsafe {
        let old = signal(SIGPIPE, SIG_DFL);
        let status = system(c.as_ptr());
        if old != SIG_ERR {
            signal(SIGPIPE, old);
        }
        status
    }
}

/// Where there is no `/bin/sh` and no POSIX `system` (Windows, WASI): the
/// shell `\write18` uses; a command that cannot start is a failure.
#[cfg(not(unix))]
fn c_system(cmd: &[u8]) -> i32 {
    match shell_command(cmd).status() {
        Ok(s) if s.success() => 0,
        _ => 1,
    }
}

/// `calledit`'s editor command: `%s` becomes `name`, `%d` the line `n`,
/// each at most once (else `Err` names the letter), a `%` at the end stays,
/// and `%` before anything else stays with what follows it.
fn edit_command(edit: &[u8], name: &[u8], n: i32) -> Result<Vec<u8>, char> {
    let (mut sdone, mut ddone) = (false, false);
    let mut cmd = Vec::with_capacity(edit.len() + name.len() + 11);
    let mut it = edit.iter().copied();
    while let Some(c) = it.next() {
        if c != b'%' {
            cmd.push(c);
            continue;
        }
        match it.next() {
            Some(b'd') => {
                if ddone {
                    return Err('d');
                }
                cmd.extend_from_slice(n.to_string().as_bytes());
                ddone = true;
            }
            Some(b's') => {
                if sdone {
                    return Err('s');
                }
                cmd.extend_from_slice(name);
                sdone = true;
            }
            Some(c) => cmd.extend_from_slice(&[b'%', c]),
            None => cmd.push(b'%'),
        }
    }
    Ok(cmd)
}

// ---------------------------------------------------------------------------
// The non-local gotos of the main program
// ---------------------------------------------------------------------------

/// `goto final_end` (label 9999): `ready_already:=0; end.`
pub fn final_end(g: &mut Globals) -> ! {
    g.ready_already = 0;
    let code = if g.history > 1 { 1 } else { 0 };
    end_process(g, code)
}

/// C's `exit(code)` anywhere but at `final_end`: the run stops before its
/// end (`pdftex_fail`, as for a full disk's `fwrite() failed`; an editor
/// run from the error prompt; a line longer than the buffer). Such a run
/// is cut short as a fatal error cuts it short, so `history` says so
/// (`fatal_error_stop`). pdfTeX's process is gone at this point and
/// nothing reads `history` again; a resident host reads it: no further
/// pass after it (`incr`'s `more_passes`, as after a fatal error, #2815),
/// and the error stays the one this run gave (#1612: a second pass on the
/// full disk replaced `fwrite() failed` with `I can't write on file`).
pub fn exit_process(g: &mut Globals, code: i32) -> ! {
    g.history = crate::generated::consts::fatal_error_stop;
    end_process(g, code)
}

/// C's `exit(code)`, which every way out of web2c's pdfTeX ends in: all
/// stdio streams are flushed first -- the terminal (tex.ch's
/// `update_terminal`), the log, the `\write` files and the DVI or PDF file
/// -- so a run that stops early (`pdftex_fail`, `-halt-on-error`) leaves
/// complete files behind.
fn end_process(g: &mut Globals, code: i32) -> ! {
    // (#2309: a command-line run that replayed and ended near main
    // memory's end starts over without replays, `crate::capacity`; a
    // resident run's host does that, after `catch_exit`)
    #[cfg(not(feature = "tex82"))]
    if !RESIDENT.with(|r| r.get()) {
        g.flashtex_cap_run_end();
    }
    #[cfg(not(feature = "tex82"))]
    {
        g.flashtex_prof_finish();
        g.flashtex_intr_finish();
        g.flashtex_bm_finish();
    }
    // FLASHTEX_BOXMEMO_VERIFY_FAIL: a BOX-MEMO verification difference
    // makes the run fail (exit status 3), for the gates
    #[cfg(not(feature = "tex82"))]
    let code = if crate::boxmemo::fail_on_difference() {
        3
    } else {
        code
    };
    let _ = std::io::stdout().flush();
    g.log_file.flush();
    for f in g.write_file.iter_mut() {
        f.flush();
    }
    // (an exit closes no file: the log and the `\write` files a restored
    // run wrote over an old run's end keep that end unless cut here --
    // `pdftex_fail`'s log after its last line, lane edit-fuzz)
    g.log_file.cut_at_exit();
    for f in g.write_file.iter_mut() {
        f.cut_at_exit();
    }
    g.dvi_file.flush();
    #[cfg(not(feature = "tex82"))]
    {
        g.pdf_file.flush();
        crate::host::passreport::finish(g);
    }
    settle_missfont();
    #[cfg(feature = "bench-count-writes")]
    {
        let v = g.arena.write_counts_by_region();
        let total: u64 = v.iter().map(|x| x.1).sum();
        eprintln!(
            "writes: {total}; same chunk as the array's previous write: {}",
            crate::arena::SAME_CHUNK_AS_LAST.load(std::sync::atomic::Ordering::Relaxed)
        );
        for (k, n) in v.iter().take(25) {
            eprintln!("  {k:24} {n:12} {:5.1}%", *n as f64 * 100.0 / total as f64);
        }
    }
    if RESIDENT.with(|r| r.get()) {
        // A resident engine (src/host/) outlives the run: unwind to the
        // host instead of ending the process. `resume_unwind` does not call
        // the panic hook, so nothing is printed.
        TERMINATING.store(false, Ordering::SeqCst);
        std::panic::resume_unwind(Box::new(EngineExit(code)));
    }
    std::process::exit(code)
}

/// `goto end_of_TEX` (label 9998), reached from `jump_out` (§81): run
/// `close_files_and_terminate` and then fall into `final_end`.
#[allow(non_snake_case)] // WEB's label name, kept on purpose
pub fn end_of_TEX(g: &mut Globals) -> ! {
    if !TERMINATING.swap(true, Ordering::SeqCst) {
        g.close_files_and_terminate();
    }
    final_end(g)
}

/// The string pool web2rust wrote (crates/flashtex-engine/pdftex.pool):
/// `FLASHTEX_POOL`, else (feature `distribution`) the copy compiled into
/// this program, else `pdftex.pool` beside the executable, else in the
/// working directory. It is ours, not TeX Live's, so it never goes through the
/// resolver.
fn pool_path() -> String {
    if let Ok(p) = std::env::var("FLASHTEX_POOL") {
        return p;
    }
    #[cfg(all(feature = "distribution", not(feature = "tex82")))]
    if let Some(p) = embedded_pool::path() {
        return p;
    }
    if let Ok(exe) = std::env::current_exe() {
        let c = exe.with_file_name("pdftex.pool");
        if c.exists() {
            return c.to_string_lossy().into_owned();
        }
    }
    "pdftex.pool".into()
}

/// The pool compiled into the program, so that a standalone engine or host
/// (no TeX Live, no `pdftex.pool` beside it, nothing in the environment)
/// can still build its format. It is the pool of this very translation, so
/// it can never be another build's. INITEX reads it as a file (§§51-53), so
/// it is written into the per-user format cache (`formats::cache_dir`),
/// `<cache>/pool/pdftex-<sha256, 16 digits>.pool`, in a directory only the
/// user owns and may write (0700 on Unix, owned by the euid; one that is not is refused), written
/// atomically and read back before its path is given out. Never a shared
/// directory such as the temporary one: without a cache directory there is
/// no embedded pool (and `pdftex.pool` beside the program, or none).
#[cfg(all(feature = "distribution", not(feature = "tex82")))]
mod embedded_pool {
    use sha2::{Digest, Sha256};
    use std::path::Path;

    pub const POOL: &[u8] = include_bytes!("../pdftex.pool");

    /// `d` exists, is a directory (not a link to one), belongs to this
    /// process's effective user, and only its owner may write it.
    fn private_dir(d: &Path) -> bool {
        if std::fs::create_dir_all(d).is_err() {
            return false;
        }
        let Ok(m) = std::fs::symlink_metadata(d) else {
            return false;
        };
        if !m.is_dir() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            extern "C" {
                fn geteuid() -> u32;
            }
            // SAFETY: geteuid has no preconditions and cannot fail.
            if m.uid() != unsafe { geteuid() } {
                return false; // someone else's directory
            }
            if m.permissions().mode() & 0o777 != 0o700
                && std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).is_err()
            {
                return false;
            }
            std::fs::symlink_metadata(d).is_ok_and(|m| m.permissions().mode() & 0o077 == 0)
        }
        #[cfg(not(unix))]
        true
    }

    pub fn path() -> Option<String> {
        let d = crate::formats::cache_dir()?.join("pool");
        if !private_dir(&d) {
            return None;
        }
        let p = d.join(format!(
            "pdftex-{}.pool",
            &crate::formats::hex(&Sha256::digest(POOL))[..16]
        ));
        let good = |p: &Path| {
            std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
                && std::fs::read(p).is_ok_and(|b| b == POOL)
        };
        if !good(&p) && crate::formats::write_atomic(&p, POOL).is_err() {
            return None;
        }
        good(&p).then(|| p.to_string_lossy().into_owned())
    }

    #[cfg(all(test, unix))]
    mod tests {
        use super::private_dir;
        use std::os::unix::fs::PermissionsExt;

        /// A loose directory of ours is tightened to 0700; a link to a
        /// directory and a file are refused. (Another user's directory is
        /// refused by owner, which a test cannot set up without root.)
        #[test]
        fn private_dir_tightens_ours_and_refuses_links() {
            let base = std::env::temp_dir().join(format!(
                "flashtex-pooldir-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let d = base.join("pool");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
            assert!(private_dir(&d));
            let mode = std::fs::metadata(&d).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
            let link = base.join("link");
            std::os::unix::fs::symlink(&d, &link).unwrap();
            assert!(!private_dir(&link), "a symlink to a directory");
            let file = base.join("file");
            std::fs::write(&file, b"x").unwrap();
            assert!(!private_dir(&file), "a file");
            let _ = std::fs::remove_dir_all(&base);
        }
    }
}

// ---------------------------------------------------------------------------
// Resident runs and checkpoints (src/checkpoint.rs, src/host/)
// ---------------------------------------------------------------------------

thread_local! {
    /// The engine runs inside a host that outlives the run.
    static RESIDENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The terminal, captured instead of written to stdout.
    static TERMINAL: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
    /// The run's read-set, while one is being recorded.
    static READS: std::cell::RefCell<Option<ReadLog>> = const { std::cell::RefCell::new(None) };
    /// Every file opened for output (truncated), in order: which output
    /// files a run began again after a checkpoint (`crate::checkpoint`).
    /// Restored with the checkpoints, like the terminal.
    static OPENS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Bumped by every change to `OPENS`: `REWRITTEN` is for one value.
    static OPENS_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Beside each entry of `OPENS`: what that instance of the file held
    /// when it was done with, taken when the run opened the file for output
    /// again (`keep_instance`), for a file rewritten again and again (lane
    /// BEAMER: beamer's `.vrb`, one instance per fragile frame). A
    /// checkpoint between two instances is restorable with it put back
    /// (`rewritten_unkept`, `instances_at`); `None`: not kept.
    static INSTANCES: std::cell::RefCell<Vec<Option<Instance>>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// `rewritten_at`'s index of `OPENS` at generation `.0`: the open
    /// positions where some file has an output open before and after,
    /// as sorted disjoint ranges `lo..=hi`, each with an open of such a
    /// file.
    static REWRITTEN: std::cell::RefCell<(u64, Vec<RewrittenRange>)> =
        const { std::cell::RefCell::new((u64::MAX, Vec::new())) };
    /// `instances_at`'s index of `OPENS` at generation `.0` (`reopened_files`).
    static REOPENED: std::cell::RefCell<Reopened> =
        const { std::cell::RefCell::new((u64::MAX, Vec::new())) };
    /// Output files whose content, when an `\openout` is about to truncate
    /// one, is kept first (`guard_outputs`): the checkpoint layer holds
    /// only the part beyond a checkpoint's length of each.
    static GUARD: std::cell::RefCell<Vec<(String, Option<Vec<u8>>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What one instance of a rewritten output file held (`INSTANCES`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instance {
    Bytes(std::sync::Arc<Vec<u8>>),
    /// No file: one of the run's own commands had removed it
    /// ([`removed_by_command`]; minted's `.data.minted`, one instance for
    /// each listing highlighted).
    Gone,
}

impl Instance {
    fn len(&self) -> usize {
        match self {
            Instance::Bytes(d) => d.len(),
            Instance::Gone => 0,
        }
    }
}

/// The instances a restore puts back, by file (`instances_at`).
pub type PutBack = Vec<(String, Instance)>;
/// `instances_at`'s index: each file opened more than once, with its open
/// positions, at a generation of `OPENS`.
type Reopened = (u64, Vec<(String, Vec<usize>)>);

/// How many files have been opened for output so far (`OPENS`).
pub fn opens_len() -> usize {
    OPENS.with(|o| o.borrow().len())
}

/// Whether one of the first `n` output opens is of `k` (an `out_key`).
pub fn opened_before(n: usize, k: &str) -> bool {
    OPENS.with(|o| o.borrow().iter().take(n).any(|p| p == k))
}

/// The files opened for output after the first `n`.
pub fn opens_since(n: usize) -> Vec<String> {
    OPENS.with(|o| o.borrow().get(n..).unwrap_or(&[]).to_vec())
}

/// Open positions `lo..=hi` where a file has an output open before and
/// after, with the position of one of its opens (`rewritten_at`).
type RewrittenRange = (usize, usize, usize);

fn opens_changed() {
    OPENS_GEN.with(|g| g.set(g.get().wrapping_add(1)));
}

/// A file opened for output before the `n`-th output open and opened for
/// output again at or after it (`crate::checkpoint`'s `rewritten_since`
/// for a checkpoint taken after `n` opens), if any. Each file's first and
/// last opens give the range of `n` it covers, `first + 1 ..= last`; the
/// ranges are merged once per change to the opens, so that a question is
/// a binary search (the restart point asks it for one checkpoint after
/// another).
pub fn rewritten_at(n: usize) -> Option<String> {
    let gen = OPENS_GEN.with(|g| g.get());
    REWRITTEN.with(|r| {
        let mut r = r.borrow_mut();
        if r.0 != gen {
            *r = (gen, rewritten_ranges());
        }
        let ranges = &r.1;
        let i = ranges.partition_point(|&(_, hi, _)| hi < n);
        let &(lo, _, at) = ranges.get(i)?;
        (lo <= n).then(|| OPENS.with(|o| o.borrow()[at].clone()))
    })
}

/// An output file whose last open for output is among the first `n` and
/// that is not one of `open` (those open then, by `out_key`), which
/// another program changed or removed since the run wrote it
/// ([`left_otherwise`]); `None`: there is none. A restore to a checkpoint
/// taken after `n` opens, with the file closed there, writes nothing of it
/// again, nor does any later part of the run: the run would end with the
/// file as the other program left it, where a run from scratch writes it
/// (a file a page writes and closes, never read back, deleted between two
/// compiles).
pub fn closed_output_changed(n: usize, open: &[String]) -> Option<String> {
    let gen = OPENS_GEN.with(|g| g.get());
    LAST_OPENS.with(|l| {
        let mut l = l.borrow_mut();
        if l.0 != gen {
            let mut last: std::collections::HashMap<String, usize> = Default::default();
            OPENS.with(|o| {
                for (i, p) in o.borrow().iter().enumerate() {
                    // (a persisted checkpoint's placeholders: no file)
                    if !p.is_empty() {
                        last.insert(p.clone(), i);
                    }
                }
            });
            let mut v: Vec<(usize, String)> = last.into_iter().map(|(p, i)| (i, p)).collect();
            v.sort_unstable();
            *l = (gen, v);
        }
        l.1.iter()
            .take_while(|(i, _)| *i < n)
            .filter(|(_, p)| !open.contains(p))
            .find_map(|(_, p)| left_otherwise(p))
    })
}

thread_local! {
    /// `closed_output_changed`'s index of `OPENS` at generation `.0`: each
    /// file's last open position, in order.
    static LAST_OPENS: std::cell::RefCell<(u64, Vec<(usize, String)>)> =
        const { std::cell::RefCell::new((u64::MAX, Vec::new())) };
}

fn rewritten_ranges() -> Vec<RewrittenRange> {
    OPENS.with(|o| {
        let o = o.borrow();
        let mut span: std::collections::HashMap<&str, (usize, usize)> = Default::default();
        for (i, p) in o.iter().enumerate() {
            // (a persisted checkpoint's opens this process has not seen are
            // empty placeholders: no file)
            if p.is_empty() {
                continue;
            }
            span.entry(p.as_str())
                .and_modify(|s| s.1 = i)
                .or_insert((i, i));
        }
        let mut v: Vec<RewrittenRange> = span
            .into_values()
            .filter(|&(a, b)| b > a)
            .map(|(a, b)| (a + 1, b, a))
            .collect();
        v.sort_unstable();
        let mut out: Vec<RewrittenRange> = Vec::with_capacity(v.len());
        for (lo, hi, at) in v {
            match out.last_mut() {
                Some(last) if lo <= last.1 + 1 => last.1 = last.1.max(hi),
                _ => out.push((lo, hi, at)),
            }
        }
        out
    })
}

/// Put the output opens back to their first `n` (restoring a checkpoint;
/// a persisted one from another process may name more than this process
/// has seen: those are placeholders).
pub fn truncate_opens(n: usize) {
    OPENS.with(|o| {
        let mut o = o.borrow_mut();
        o.truncate(n);
        o.resize(n, String::new());
    });
    INSTANCES.with(|v| {
        let mut v = v.borrow_mut();
        v.truncate(n);
        v.resize(n, None);
    });
    opens_changed();
}

/// Append output opens (the old run's, after a convergence jump).
pub fn append_opens(v: &[String]) {
    append_opens_kept(v, &[]);
}

/// [`append_opens`] with the instances kept beside them
/// ([`instances_since`]; a shorter list: the rest are not kept).
pub fn append_opens_kept(v: &[String], kept: &[Option<Instance>]) {
    OPENS.with(|o| o.borrow_mut().extend_from_slice(v));
    INSTANCES.with(|i| {
        let mut i = i.borrow_mut();
        let n = OPENS.with(|o| o.borrow().len());
        let base = i.len();
        i.resize(n, None);
        for (k, x) in kept.iter().take(v.len()).enumerate() {
            if let Some(slot) = i.get_mut(base + k) {
                *slot = x.clone();
            }
        }
    });
    opens_changed();
}

/// The instances kept beside the output opens after the first `n`
/// ([`INSTANCES`]).
pub fn instances_since(n: usize) -> Vec<Option<Instance>> {
    INSTANCES.with(|i| i.borrow().get(n..).unwrap_or(&[]).to_vec())
}

/// Instances kept: at most this many bytes each and in all (a file
/// rewritten again and again is a small temporary file; past these the
/// checkpoints between its instances stay unrestorable, as before).
const INSTANCE_MAX: usize = 1 << 20;
const INSTANCES_MAX: usize = 64 << 20;

/// `\openout` is about to truncate `path` (key `k`), which the run opened
/// for output before: keep what that instance holds, the engine's own
/// bytes ([`INSTANCES`]).
fn keep_instance(path: &str, k: &str) {
    let Some(i) = OPENS.with(|o| o.borrow().iter().rposition(|p| p == k)) else {
        return;
    };
    keep_instance_at(i, path, k);
}

/// `keep_instance` for the instance of open `i` (of key `k`).
fn keep_instance_at(i: usize, path: &str, k: &str) {
    if OPENS.with(|o| o.borrow().get(i).is_none_or(|p| p != k)) {
        return;
    }
    if INSTANCES.with(|v| v.borrow().get(i).is_none_or(|x| x.is_some())) {
        return;
    }
    let held = if removed_by_command(path) {
        Instance::Gone
    } else {
        if why_changed(path, true).is_some() {
            return;
        }
        let Ok(data) = read_logical(path) else {
            return;
        };
        Instance::Bytes(std::sync::Arc::new(data))
    };
    let total: usize = INSTANCES.with(|v| v.borrow().iter().flatten().map(Instance::len).sum());
    if held.len() > INSTANCE_MAX || total + held.len() > INSTANCES_MAX {
        return;
    }
    INSTANCES.with(|v| {
        if let Some(slot) = v.borrow_mut().get_mut(i) {
            *slot = Some(held);
        }
    });
}

/// The XeTeX engine is about to open `path` for output, truncating it
/// (`flashtex_xetex::system`, whose streams are its own): what the run's
/// instance of it holds is kept, as this engine keeps it.
pub fn output_opening(path: &str) {
    keep_instance(path, &out_key(path));
}

/// It did ([`output_opening`]).
pub fn output_opened(path: &str) {
    append_opens(&[out_key(path)]);
}

/// A convergence jump is about to append `later`, the old run's output
/// opens after the convergence point, to the new run's first `n` (lane
/// BEAMER, #2006). A file the new run opened last before `n` and the old run
/// opens again in `later` would have that instance kept at the reopen
/// (`keep_instance`), which the jump appends as done: keep it now, from the
/// file as the new run left it, before the jump writes the old run's bytes
/// there. Without it every checkpoint between the new run's open and the
/// old run's next one was unrestorable. Not for a file open for output at
/// the jump (`open_out`, by `out_key`): its instance is not done with.
pub fn keep_instances_before_jump(n: usize, later: &[String], open_out: &[String]) {
    let todo: Vec<(usize, String)> = OPENS.with(|o| {
        let o = o.borrow();
        let n = n.min(o.len());
        let mut v: Vec<(usize, String)> = vec![];
        for k in later {
            if k.is_empty() || open_out.contains(k) || v.iter().any(|(_, p)| p == k) {
                continue;
            }
            if let Some(i) = o[..n].iter().rposition(|p| p == k) {
                v.push((i, k.clone()));
            }
        }
        v
    });
    for (i, k) in todo {
        keep_instance_at(i, &k, &k);
    }
}

/// A restore put back the files open for output at its target
/// (`open_out`, by `out_key`): the kept instance of each one's last open
/// is not done with there, so it is forgotten.
pub fn forget_open_instances(open_out: &[String]) {
    if open_out.is_empty() {
        return;
    }
    OPENS.with(|o| {
        let o = o.borrow();
        INSTANCES.with(|v| {
            let mut v = v.borrow_mut();
            for k in open_out {
                if let Some(i) = o.iter().rposition(|p| p == k) {
                    if let Some(slot) = v.get_mut(i) {
                        *slot = None;
                    }
                }
            }
        })
    });
}

/// The files opened for output before the `n`-th output open and again at
/// or after it (`rewritten_at`), each with the instance it held at `n`,
/// that a restore to a checkpoint taken after `n` opens puts back on disk
/// (lane BEAMER: beamer's `.vrb` between two fragile frames). `Err(name)`:
/// one such file cannot be put back: open for output there (`open_out`, by
/// `out_key`) or its instance not kept.
pub fn instances_at(n: usize, open_out: &[String]) -> Result<PutBack, String> {
    if rewritten_at(n).is_none() {
        return Ok(vec![]);
    }
    let gen = OPENS_GEN.with(|g| g.get());
    REOPENED.with(|r| {
        let mut r = r.borrow_mut();
        if r.0 != gen {
            *r = (gen, reopened_files());
        }
        INSTANCES.with(|v| {
            let v = v.borrow();
            let mut out: PutBack = vec![];
            for (k, at) in &r.1 {
                // (its last open before `n`, and one from `n` on)
                let j = at.partition_point(|&p| p < n);
                if j == 0 || j == at.len() {
                    continue;
                }
                if open_out.iter().any(|p| p == k) {
                    return Err(k.clone());
                }
                match v.get(at[j - 1]).and_then(|x| x.clone()) {
                    Some(d) => out.push((k.clone(), d)),
                    None => return Err(k.clone()),
                }
            }
            Ok(out)
        })
    })
}

/// Each file `OPENS` has more than once, with its open positions in order
/// (`instances_at`'s index, rebuilt once per change to the opens).
fn reopened_files() -> Vec<(String, Vec<usize>)> {
    OPENS.with(|o| {
        let o = o.borrow();
        let mut at: std::collections::HashMap<&str, Vec<usize>> = Default::default();
        for (i, k) in o.iter().enumerate() {
            if !k.is_empty() {
                at.entry(k.as_str()).or_default().push(i);
            }
        }
        let mut v: Vec<(String, Vec<usize>)> = at
            .into_iter()
            .filter(|(_, p)| p.len() > 1)
            .map(|(k, p)| (k.to_string(), p))
            .collect();
        v.sort();
        v
    })
}

/// Put back the instances `instances_at` gave (a restore): each file then
/// holds what it held at the restore target, the engine's own bytes, or is
/// gone as it was there.
pub fn put_back_instances(v: &[(String, Instance)]) -> Result<(), String> {
    for (path, held) in v {
        let Instance::Bytes(data) = held else {
            put_back_absent(path)?;
            continue;
        };
        file_trace(|| format!("put back instance {path} ({} bytes)", data.len()));
        std::fs::write(path, data.as_slice()).map_err(|e| format!("{path}: {e}"))?;
        logical_settled(path);
        stamp_output(path);
    }
    Ok(())
}

/// From now on, keep the content of each of `paths` that an output open
/// is about to truncate (replacing the previous set, and what it kept).
pub fn guard_outputs(paths: Vec<String>) {
    GUARD.with(|g| *g.borrow_mut() = paths.into_iter().map(|p| (p, None)).collect());
}

/// From now on (`on`), keep every output file's content as it was before
/// the first output open that truncates it -- a run from the format or a
/// stored S₀, which a newer compile may stop (`crate::incr`'s
/// `settle_paused` puts it back) -- or stop keeping it. Returns what was
/// kept, by `out_key` (`None`: nothing was being kept).
pub fn guard_every_output(on: bool) -> Option<GuardedAll> {
    GUARD_ALL.with(|g| std::mem::replace(&mut *g.borrow_mut(), on.then(Default::default)))
}

/// What `guard_every_output` kept: each output file's content before its
/// first truncation (`None`: the file did not exist).
pub type GuardedAll = std::collections::HashMap<String, Option<std::sync::Arc<Vec<u8>>>>;

thread_local! {
    static GUARD_ALL: std::cell::RefCell<Option<GuardedAll>> = const { std::cell::RefCell::new(None) };
}

/// The content `path` had when an output open first truncated it since
/// `guard_outputs` named it.
pub fn guarded(path: &str) -> Option<Vec<u8>> {
    let k = out_key(path);
    GUARD.with(|g| {
        g.borrow()
            .iter()
            .find(|(p, _)| out_key(p) == k)
            .and_then(|(_, b)| b.clone())
    })
}

thread_local! {
    /// Output files open for output whose bytes on disk may be ahead of a
    /// run from scratch's (by `out_key`): a checkpoint flushed the stream
    /// while its buffer held output that pdfTeX's `fprintf` keeps buffered
    /// (`AlphaFile::flush_output`), or restored the stream, whose record
    /// does not say what its buffer held then (`AlphaFile::restore`). A
    /// close writes everything out, as from scratch: it takes the file off.
    static AHEAD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The first such file the run read (or looked up: `\pdffilesize`) while
    /// it was open for output and ahead (issue #1550: a `\closeout` lost to a
    /// typo, the file `\input` four paragraphs later read the line a
    /// checkpoint had flushed, where pdfTeX reads an empty file).
    static AHEAD_READ: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// Files never flushed ahead of a run from scratch (`no_flush`).
    static NO_FLUSH: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A checkpoint flushed, or a restore reopened, an output stream on `path`
/// (`AHEAD`). A file that is `no_flush` is never ahead: every checkpoint
/// since it became so found its buffer empty.
pub fn mark_ahead(path: &str) {
    if no_flush(path) {
        return;
    }
    let k = out_key(path);
    AHEAD.with(|a| {
        let mut a = a.borrow_mut();
        if !a.contains(&k) {
            a.push(k);
        }
    });
}

/// An output stream on `path` was closed: a run from scratch has written
/// it all out too.
fn unmark_ahead(path: &str) {
    let k = out_key(path);
    AHEAD.with(|a| a.borrow_mut().retain(|p| *p != k));
}

/// No stream is open (a new engine, or a restore about to reopen them).
pub fn clear_ahead() {
    AHEAD.with(|a| a.borrow_mut().clear());
}

/// A read or lookup of `path`: noted if it is open for output and ahead.
fn note_ahead_read(path: &str) {
    if AHEAD.with(|a| a.borrow().is_empty()) {
        return;
    }
    let k = out_key(path);
    if AHEAD.with(|a| a.borrow().contains(&k)) {
        AHEAD_READ.with(|r| {
            r.borrow_mut().get_or_insert_with(|| {
                file_trace(|| format!("read while ahead: {k}"));
                k
            });
        });
    }
}

/// The file the run read while it was open for output and ahead (and
/// forget it): the run is not what a run from scratch does, and is redone
/// with that file `no_flush` (`crate::incr`).
pub fn take_ahead_read() -> Option<String> {
    AHEAD_READ.with(|r| r.borrow_mut().take())
}

/// From now on, a checkpoint is not taken while an output stream on `path`
/// holds buffered output (`crate::checkpoint`'s `capture_ext`), so that no
/// checkpoint writes out what a run from scratch has not, and a restore
/// gives the stream exactly as it was (its buffer empty).
pub fn set_no_flush(path: &str) {
    let k = out_key(path);
    NO_FLUSH.with(|n| {
        let mut n = n.borrow_mut();
        if !n.contains(&k) {
            n.push(k);
        }
    });
}

/// Whether `set_no_flush` named `path`.
pub fn no_flush(path: &str) -> bool {
    if NO_FLUSH.with(|n| n.borrow().is_empty()) {
        return false;
    }
    let k = out_key(path);
    NO_FLUSH.with(|n| n.borrow().contains(&k))
}

/// An output file as the engine last left it: length, modification time,
/// inode.
type Stamp = (u64, Option<std::time::SystemTime>, u64);

thread_local! {
    /// The resident session keeps what a fatal run removes (`set_keep_removed`).
    static KEEP_REMOVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Output files a fatal run removed, set aside (`remove_output`).
    static REMOVED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Where `remove_output` sets `path` aside.
fn aside_path(path: &str) -> String {
    format!("{path}.flashtex-removed")
}

/// The resident, incremental session (`crate::incr::Session`) turns this on:
/// an output file the run removes (pdfTeX deletes its unfinished PDF after a
/// fatal error, `removepdffile`) is set aside instead, so that a later
/// compile restoring a checkpoint taken while the file was open can put it
/// back (`revive_removed_outputs`) instead of compiling from scratch.
pub fn set_keep_removed(on: bool) {
    KEEP_REMOVED.with(|k| k.set(on));
}

/// Removes output file `path`, as pdfTeX does (it is gone from its name
/// either way). With `set_keep_removed`, a file all of whose bytes are the
/// engine's is renamed aside: renaming keeps its length, modification time
/// and inode, the stamp `outside_change` compares.
pub fn remove_output(path: &str) {
    let k = out_key(path);
    // (a stream reopened on it opens what has its name then)
    LOGICAL.with(|m| {
        if let Some(l) = m.borrow_mut().get_mut(&k).and_then(|l| l.keep.as_mut()) {
            l.writer = None;
        }
    });
    let ours = KEEP_REMOVED.with(|k| k.get())
        && STAMPS.with(|m| m.borrow().contains_key(&k))
        && !FOREIGN.with(|f| f.borrow().contains(&k));
    if ours && std::fs::rename(path, aside_path(path)).is_ok() {
        file_trace(|| format!("set aside {path}"));
        REMOVED.with(|r| r.borrow_mut().push(path.to_string()));
        return;
    }
    let _ = std::fs::remove_file(path);
}

/// Before a restore relies on output files (`checkpoint::changed_outside`):
/// puts back those of `need` a fatal run set aside (`remove_output`), unless
/// something else has taken the name since (then the aside copy goes).
/// Only a restore whose checkpoint had the file open puts it back for the
/// run: a compile that restores nothing leaves it gone, as pdfTeX left it,
/// and one that restores to before the file was opened takes the old run's
/// bytes for its tail and sets the file aside again (`checkpoint`'s
/// `restore`). What it holds is what the engine wrote and closed, so it is
/// stamped as the engine's; a later run that opened the file again is
/// caught by `rewritten_at`. Returns the paths put back.
pub fn revive_removed<'a>(need: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let need: Vec<String> = need.into_iter().map(|p| out_key(p)).collect();
    if need.is_empty() || REMOVED.with(|r| r.borrow().is_empty()) {
        return vec![];
    }
    let back: Vec<String> = REMOVED.with(|r| {
        let mut r = r.borrow_mut();
        let (back, keep): (Vec<String>, Vec<String>) =
            r.drain(..).partition(|p| need.contains(&out_key(p)));
        *r = keep;
        back
    });
    let mut put = vec![];
    for path in back {
        let aside = aside_path(&path);
        if std::fs::metadata(&path).is_err() && std::fs::rename(&aside, &path).is_ok() {
            file_trace(|| format!("put back {path}"));
            stamp_output(&path);
            put.push(path);
        } else {
            let _ = std::fs::remove_file(&aside);
        }
    }
    put
}

/// A run from the format writes its outputs afresh: what fatal runs set
/// aside is no longer needed.
pub fn forget_removed() {
    for path in REMOVED.with(|r| std::mem::take(&mut *r.borrow_mut())) {
        let _ = std::fs::remove_file(aside_path(&path));
    }
}

thread_local! {
    /// Every output file's stamp after the engine's last write to it: a
    /// write by another program since (an `export` run of the same job in
    /// the same directory, the user's pdflatex) changes it.
    static STAMPS: std::cell::RefCell<std::collections::HashMap<String, Stamp>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// Output files another program changed while the engine had them open
    /// and then wrote more (`note_foreign`): their bytes are not all the
    /// run's, until the engine writes one whole again.
    static FOREIGN: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

fn stamp_of(m: &std::fs::Metadata) -> Stamp {
    let ino = crate::os::file_id(m);
    (m.len(), m.modified().ok(), ino)
}

fn disk_stamp(path: &str) -> Option<Stamp> {
    std::fs::metadata(path).ok().map(|m| stamp_of(&m))
}

fn set_stamp(path: &str, st: Stamp) {
    let k = out_key(path);
    REMOVED_BY_COMMAND.with(|g| {
        if !g.borrow().is_empty() {
            g.borrow_mut().remove(&k);
        }
    });
    STAMPS.with(|m| m.borrow_mut().insert(k, st));
}

thread_local! {
    /// Output files the run wrote and closed, which one of its own
    /// `\write18` commands then removed (`note_changed_by_command`), by
    /// `out_key`, until the engine writes the file again: minted 3 writes
    /// `_<hash>.data.minted` for `latexminted`, which deletes it. Gone is
    /// how the run left such a file, not a change by another program.
    static REMOVED_BY_COMMAND: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// Output files the run wrote and closed, which one of its own commands
    /// then changed (`\write18{makeindex -o x.ind}` on an `x.ind` the run
    /// had opened), by `out_key`, with their stamp after it: as it left them
    /// they are the run's, not another program's (`written_by_other`).
    static CHANGED_BY_COMMAND: std::cell::RefCell<std::collections::HashMap<String, Stamp>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The output files the engine wrote, has closed (not in `open`, the paths
/// of the streams open for output) and that are on disk as it left them:
/// what a `\write18` command about to run may remove
/// (`note_changed_by_command`).
pub fn closed_outputs_as_left(open: &[&str]) -> Vec<String> {
    let open: Vec<String> = open.iter().map(|p| out_key(p)).collect();
    let keys: Vec<(String, Stamp)> = STAMPS.with(|m| {
        m.borrow()
            .iter()
            .filter(|(k, _)| !open.contains(k))
            .map(|(k, st)| (k.clone(), *st))
            .collect()
    });
    keys.into_iter()
        .filter(|(k, st)| !FOREIGN.with(|f| f.borrow().contains(k)) && disk_stamp(k) == Some(*st))
        .map(|(k, _)| k)
        .collect()
}

/// After a `\write18` command: those of `before`
/// (`closed_outputs_as_left`, just before it ran) that are gone now were
/// removed by it, and those that differ from what the engine left were
/// changed by it.
pub fn note_changed_by_command(before: Vec<String>) {
    for k in before {
        if std::fs::symlink_metadata(&k).is_err() {
            file_trace(|| format!("removed by a command: {k}"));
            REMOVED_BY_COMMAND.with(|g| g.borrow_mut().insert(k));
        } else if let Some(now) = disk_stamp(&k) {
            if STAMPS.with(|m| m.borrow().get(&k) != Some(&now)) {
                file_trace(|| format!("changed by a command: {k}"));
                CHANGED_BY_COMMAND.with(|g| g.borrow_mut().insert(k, now));
            }
        }
    }
}

/// Whether output file `path` is gone because one of the run's own
/// commands removed it after the run closed it (`note_changed_by_command`),
/// and nothing has put a file there since.
pub fn removed_by_command(path: &str) -> bool {
    let k = out_key(path);
    REMOVED_BY_COMMAND.with(|g| g.borrow().contains(&k)) && std::fs::symlink_metadata(&k).is_err()
}

/// A restore puts back the old run's state of output file `path`: gone, as
/// one of its commands left it (`checkpoint`'s absent tails,
/// [`Instance::Gone`]).
pub fn put_back_absent(path: &str) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{path}: {e}")),
    }
    file_trace(|| format!("absent {path}"));
    REMOVED_BY_COMMAND.with(|g| g.borrow_mut().insert(out_key(path)));
    Ok(())
}

/// The host's copy of a file it wrote in this compile (the editor's text:
/// the host writes each edit through, `host::resident::apply_changes`), by
/// canonical path, with the file's stat signature right after the write.
struct Known {
    path: std::path::PathBuf,
    sig: StatSig,
    data: std::sync::Arc<Vec<u8>>,
    /// The edit that made `data`: bytes `at..at + del` of the copy `pre`
    /// replaced by `ins` bytes ([`note_known_edit`]).
    edit: Option<(std::sync::Arc<Vec<u8>>, usize, usize, usize)>,
}

/// The copies [`known_content`] may stand for the files with. Only within
/// the compile whose `apply_changes` wrote them (the host clears them when
/// a compile starts and ends, [`clear_known_content`]): between the host's
/// write and the compile's change check, nothing but the host writes the
/// editor's file, as `apply_changes` itself assumes. Across compiles another
/// program may have rewritten it within the file system's mtime tick, with
/// the same length and time (review of #1606), so the file is read then
/// (lane P4-PAGE-COST: within the compile, the 4 MB of a 1,000-page source
/// are read once less).
static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());

/// Note the host's copy of `path`, which it has just written (see
/// [`KNOWN`]); `None` forgets it.
pub fn note_known_content(path: &Path, held: Option<(StatSig, std::sync::Arc<Vec<u8>>)>) {
    let Ok(path) = std::fs::canonicalize(path) else {
        return;
    };
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    k.retain(|e| e.path != path);
    if let Some((sig, data)) = held {
        k.push(Known {
            path,
            sig,
            data,
            edit: None,
        });
    }
}

/// The host's copy of `path` ([`note_known_content`], just noted) is the
/// copy `pre` with bytes `at..at + del` replaced by `ins` bytes.
pub fn note_known_edit(
    path: &Path,
    pre: std::sync::Arc<Vec<u8>>,
    at: usize,
    del: usize,
    ins: usize,
) {
    let Ok(path) = std::fs::canonicalize(path) else {
        return;
    };
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = k.iter_mut().find(|e| e.path == path) {
        e.edit = Some((pre, at, del, ins));
    }
}

/// The edit (`at`, `del`, `ins`) by which the host made its copy `new` of `path`
/// out of `old` itself (the same allocation: `Arc::ptr_eq`), if it did.
pub fn known_edit(
    path: &str,
    old: &std::sync::Arc<Vec<u8>>,
    new: &std::sync::Arc<Vec<u8>>,
) -> Option<(usize, usize, usize)> {
    let k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if !k.iter().any(|e| e.edit.is_some()) {
        return None;
    }
    let path = std::fs::canonicalize(path).ok()?;
    k.iter().find(|e| e.path == path).and_then(|e| {
        let (pre, at, del, ins) = e.edit.as_ref()?;
        (std::sync::Arc::ptr_eq(pre, old) && std::sync::Arc::ptr_eq(&e.data, new))
            .then_some((*at, *del, *ins))
    })
}

/// Forget every copy: a compile starts or has ended.
pub fn clear_known_content() {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The host's copy of `path`'s bytes, if this compile wrote the file and it
/// is as the host left it.
pub fn known_content(path: &str) -> Option<std::sync::Arc<Vec<u8>>> {
    let k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if k.is_empty() {
        return None;
    }
    let path = std::fs::canonicalize(path).ok()?;
    let now = StatSig::of(&path.to_string_lossy())?;
    k.iter()
        .find(|e| e.path == path && e.sig.same_fields(&now))
        .map(|e| e.data.clone())
}

/// The engine has written `path` whole (created it, put back its content,
/// or cut it back to a checkpoint's length after checking it was the
/// run's): what it holds now is the engine's.
pub fn stamp_output(path: &str) {
    if let Some(st) = disk_stamp(path) {
        set_stamp(path, st);
    }
    FOREIGN.with(|f| f.borrow_mut().remove(&out_key(path)));
}

/// Before the engine writes more to `path` (`Tracked`), whose stamp is
/// `now`: if another program changed it since the engine's last write, it
/// stays marked.
fn note_foreign(path: &str, now: Option<Stamp>) {
    if why_changed_as(path, false, now).is_some() {
        FOREIGN.with(|f| f.borrow_mut().insert(out_key(path)));
    }
}

/// One name per output file: the journal has `./main.aux` where the stream
/// that wrote it has `main.aux`, and `\openout ./x` names `x` too.
/// On Windows `\` separates as `/` does (kpathsea normalises it so there),
/// so `C:\d\.\x` is `C:/d/x`.
pub fn out_key(path: &str) -> String {
    out_key_of(path).into_owned()
}

/// [`out_key`], borrowed where it is (the end of) `path` itself.
pub fn out_key_of(path: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let path = if cfg!(windows) {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    };
    let bare = path.trim_start_matches("./").len();
    let mut p = match path {
        Cow::Borrowed(p) => Cow::Borrowed(&p[p.len() - bare..]),
        Cow::Owned(p) => Cow::Owned(p[p.len() - bare..].to_string()),
    };
    while p.contains("/./") {
        p = Cow::Owned(p.replace("/./", "/"));
    }
    p
}

/// Why the content of output file `path` is not all the engine's (`None`:
/// it is, or the engine has not written it in this process): another
/// program changed it since the engine's last write, or it is gone (a run
/// that fails removes its PDF).
pub fn outside_change(path: &str) -> Option<String> {
    why_changed(path, true)
}

/// [`outside_change`] of an output file the run is done with, where how
/// the run itself left the file is no change: set aside after a fatal
/// error ([`remove_output`]), or removed or rewritten by one of its own
/// commands ([`removed_by_command`], `CHANGED_BY_COMMAND`).
pub fn left_otherwise(path: &str) -> Option<String> {
    let k = out_key(path);
    // (set aside, and not written again since: the aside copy is the
    // engine's last write, `remove_output`'s rename keeps its stamp)
    let last = STAMPS.with(|m| m.borrow().get(&k).copied());
    let set_aside = REMOVED.with(|r| {
        r.borrow()
            .iter()
            .any(|p| out_key(p) == k && last.is_some() && disk_stamp(&aside_path(p)) == last)
    });
    if set_aside || removed_by_command(path) {
        return None;
    }
    let why = outside_change(path)?;
    let by_command = CHANGED_BY_COMMAND.with(|g| g.borrow().get(&k).copied());
    if by_command.is_some() && by_command == disk_stamp(path) {
        return None;
    }
    Some(why)
}

/// Why the engine may not write over output file `path` (`None`: it may):
/// another program wrote it since the engine last wrote it, so what it
/// holds is that program's (the user's `.toc`, written by hand while a
/// compile was stopped). Unlike [`outside_change`], a file that is gone
/// holds nothing to lose: a fatal run removes its PDF, one of the run's
/// commands removes a file it made; nor is one of the run's commands
/// another program (`note_changed_by_command`). Only the file's metadata is compared
/// (its stamp: length, modification time, file id), never its bytes. A
/// file the engine has not written in this process is not its to judge,
/// as for `outside_change`.
pub fn written_by_other(path: &str) -> Option<String> {
    let k = out_key(path);
    if FOREIGN.with(|f| f.borrow().contains(&k)) {
        return Some(format!("{path} was changed by another program"));
    }
    let st = STAMPS.with(|m| m.borrow().get(&k).copied())?;
    let now = disk_stamp(path)?;
    if now == st || CHANGED_BY_COMMAND.with(|g| g.borrow().get(&k) == Some(&now)) {
        return None;
    }
    file_trace(|| format!("written by another program {path}: {st:?}, now {now:?}"));
    Some(format!("{path} was written by another program"))
}

fn why_changed(path: &str, foreign_too: bool) -> Option<String> {
    why_changed_as(path, foreign_too, None)
}

/// [`why_changed`] with the file's stamp now, when the caller has it.
fn why_changed_as(path: &str, foreign_too: bool, now: Option<Stamp>) -> Option<String> {
    let k = out_key(path);
    if foreign_too && FOREIGN.with(|f| f.borrow().contains(&k)) {
        return Some(format!("{path} was changed by another program"));
    }
    let st = STAMPS.with(|m| m.borrow().get(&k).copied())?;
    let now = now.or_else(|| disk_stamp(path));
    if now == Some(st) {
        return None;
    }
    file_trace(|| format!("changed_outside {path}: {st:?}, now {now:?}"));
    Some(match now {
        None => format!("{path} is gone (a run that fails removes its PDF)"),
        Some(_) => format!("{path} was changed by another program"),
    })
}

#[cfg(not(feature = "tex82"))]
thread_local! {
    /// What each file a command-line run writes held before the run first
    /// opened it for output (`None`: there was none), for a run that starts
    /// over without replays (`crate::capacity`, #2309).
    static FIRST: std::cell::RefCell<GuardedAll> =
        std::cell::RefCell::new(GuardedAll::default());
}

/// Whether a document reads such a file of its own again (the `.aux`, the
/// `.toc`, any `\openout` file), not the log or the run's PDF or DVI.
#[cfg(not(feature = "tex82"))]
fn read_by_a_run(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str());
    !matches!(ext, Some("log" | "pdf" | "dvi"))
}

/// Before a command-line run starts over (`capacity::rerun_process`): the
/// files the run wrote and a run reads are again what they were before it,
/// and those it made are gone, so that the second run reads the `.aux` the
/// first one read. Called again (the second run could not start), it puts
/// the run's own back. A file another program has written since the run
/// last wrote it (`written_by_other`) is left as it is, for the second run
/// to read so, as a run from scratch would.
#[cfg(not(feature = "tex82"))]
pub fn put_back_first() {
    FIRST.with(|g| {
        for (path, was) in g.borrow_mut().iter_mut() {
            if let Some(why) = written_by_other(path) {
                eprintln!("flashtex: {why}: left as it is");
                continue;
            }
            let now = std::fs::read(path).ok().map(std::sync::Arc::new);
            let done = match was {
                Some(b) => std::fs::write(path, b.as_slice()).map(|()| stamp_output(path)),
                None => std::fs::remove_file(path),
            };
            if let Err(e) = done {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("flashtex: {path}: {e}");
                }
            }
            *was = now;
        }
    });
}

fn before_truncate(path: &str) {
    let k = out_key(path);
    // (what the file holds: its bytes up to its logical end)
    let content = || {
        std::fs::read(path).ok().map(|mut d| {
            if let Some(n) = logical_len(path) {
                d.truncate(n as usize);
            }
            d
        })
    };
    // (a command-line run that may start over without replays, #2309:
    // `put_back_first`)
    #[cfg(not(feature = "tex82"))]
    if !is_resident() && crate::capacity::may_start_over() && read_by_a_run(path) {
        FIRST.with(|g| {
            g.borrow_mut()
                .entry(k.clone())
                .or_insert_with(|| content().map(std::sync::Arc::new));
        });
    }
    GUARD_ALL.with(|g| {
        if let Some(m) = g.borrow_mut().as_mut() {
            m.entry(k.clone())
                .or_insert_with(|| content().map(std::sync::Arc::new));
        }
    });
    GUARD.with(|g| {
        for (p, b) in g.borrow_mut().iter_mut() {
            if out_key(p) == k && b.is_none() {
                *b = Some(content().unwrap_or_default());
            }
        }
    });
    // the truncation cuts the kept tail's old bytes off: keep them first
    save_kept(path);
    // (the file is the new stream's own from here on)
    own_length(&k);
}

/// How a resident run ends: the exit status `final_end` would have given
/// the process.
pub struct EngineExit(pub i32);

/// Make the ends of a run unwind to the caller (`EngineExit`) instead of
/// exiting the process.
pub fn set_resident(on: bool) {
    RESIDENT.with(|r| r.set(on));
}

/// Forget that a run was terminating (a new run in the same process).
pub fn reset_run_flags() {
    TERMINATING.store(false, Ordering::SeqCst);
    *OUTPUT_REFUSED.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// The first output file the run could not create or write, and why (a
/// full disk, its directory removed or made read-only meanwhile).
static OUTPUT_REFUSED: Mutex<Option<String>> = Mutex::new(None);

/// The disk refused output file `path` (`e`): what the run made of that
/// (`fwrite() failed`, `I can't write on file`, a `.aux` cut short) is not
/// a function of its inputs, so a resident session does not take the next
/// compile for an unchanged one, nor restore the run's state: it runs from
/// scratch (`take_output_refused`; #1612: once the disk had room again, the
/// same compile still answered the full disk's error).
fn note_output_refused(path: &str, e: &std::io::Error) {
    if e.kind() == std::io::ErrorKind::Interrupted {
        return;
    }
    let mut r = OUTPUT_REFUSED.lock().unwrap_or_else(|p| p.into_inner());
    if r.is_none() {
        *r = Some(format!("the last run could not write {path}: {e}"));
    }
}

/// [`note_output_refused`]'s note of the last run, taken.
pub fn take_output_refused() -> Option<String> {
    OUTPUT_REFUSED
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take()
}

/// Capture the terminal into memory from now on (`Some`) or write it to
/// stdout again (`None`); returns what was captured.
pub fn capture_terminal(on: bool) -> Option<Vec<u8>> {
    TERMINAL.with(|t| std::mem::replace(&mut *t.borrow_mut(), on.then(Vec::new)))
}

pub(crate) fn terminal_captured() -> bool {
    TERMINAL.with(|t| t.borrow().is_some())
}

/// The terminal's pending bytes out to stdout now (nothing when a host
/// captures the terminal): what C's `fflush(stdout)` does for pdfTeX before
/// a library writes to stderr (xpdf's `libxpdf:` messages, `pdftex/xpdf.rs`).
pub fn flush_terminal() {
    if !terminal_captured() {
        let _ = std::io::stdout().flush();
    }
}

fn terminal_capture_byte(b: u8) -> bool {
    TERMINAL.with(|t| match t.borrow_mut().as_mut() {
        Some(v) => {
            v.push(b);
            true
        }
        None => false,
    })
}

/// What C's `printf` writes to stdout beside TeX's own terminal output
/// (synctex.c's messages, src/synctex.rs): into the captured terminal when
/// a host captures it, else to stdout.
pub fn term_raw(bytes: &[u8]) {
    for &b in bytes {
        if !terminal_capture_byte(b) {
            let _ = std::io::stdout().write_all(&[b]);
        }
    }
}

/// The engine runs inside a host that outlives the run (`set_resident`).
pub fn is_resident() -> bool {
    RESIDENT.with(|r| r.get())
}

/// Bytes captured from the terminal so far.
pub fn terminal_len() -> usize {
    TERMINAL.with(|t| t.borrow().as_ref().map_or(0, |v| v.len()))
}

/// The captured terminal.
pub fn terminal_bytes() -> Vec<u8> {
    TERMINAL.with(|t| t.borrow().clone().unwrap_or_default())
}

/// The captured terminal's bytes `from..to` (clamped; empty when the
/// terminal is not captured).
pub fn terminal_slice(from: usize, to: usize) -> Vec<u8> {
    TERMINAL.with(|t| {
        t.borrow()
            .as_ref()
            .map(|v| {
                let to = to.min(v.len());
                v[from.min(to)..to].to_vec()
            })
            .unwrap_or_default()
    })
}

/// Cut the captured terminal back to `n` bytes (restoring a checkpoint).
pub fn truncate_terminal(n: usize) {
    TERMINAL.with(|t| {
        if let Some(v) = t.borrow_mut().as_mut() {
            v.truncate(n);
        }
    })
}

/// Append to the captured terminal (restoring a persisted snapshot).
pub fn append_terminal(b: &[u8]) {
    TERMINAL.with(|t| {
        if let Some(v) = t.borrow_mut().as_mut() {
            v.extend_from_slice(b);
        }
    })
}

/// What the run has noted in kpathsea's `missfont.log` so far (a line for
/// each mktex script that made nothing): run state, kept with each
/// checkpoint and put back with it, so that a run that goes on from one
/// still ends the log as a run from scratch does (`settle_missfont`).
static MISSFONT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Add the notes a lookup made to the run's (`None`: none could be read).
fn note_missfont(notes: Option<&[u8]>) {
    if let Some(n) = notes.filter(|n| !n.is_empty()) {
        MISSFONT.lock().unwrap().extend_from_slice(n);
    }
}

/// The run's `missfont.log` notes so far.
pub fn missfont_bytes() -> Vec<u8> {
    MISSFONT.lock().unwrap().clone()
}

/// Put the run's `missfont.log` notes back to `b` (a restore, a new run).
pub fn set_missfont(b: &[u8]) {
    let mut m = MISSFONT.lock().unwrap();
    m.clear();
    m.extend_from_slice(b);
}

/// Add notes an old run made after the point a restore went on from (a
/// convergence jump, `reattach_pending`).
pub fn append_missfont(b: &[u8]) {
    MISSFONT.lock().unwrap().extend_from_slice(b);
}

/// A run starts (each pass; not a stopped run that goes on): the notes the
/// last run that ended left in `missfont.log` are the file's, not this
/// run's to put right (`FileResolver::missfont_run`). The hosts' runs.
pub fn missfont_run_starts() {
    with_resolver(|r| r.missfont_run());
}

/// The run ends: `missfont.log` ends in the run's notes, those of the
/// lookups a restore skipped included, as kpathsea leaves it after a run
/// from scratch (`FileResolver::settle_missfont`). Both engines' exits.
pub fn settle_missfont() {
    let notes = missfont_bytes();
    let ok = with_resolver(|r| r.settle_missfont(&notes));
    if !ok {
        eprintln!("{}: missfont.log could not be written", invocation_name());
    }
}

/// Number of external effects (`\write18`, pipes, mktex) so far.
pub fn external_effects_len() -> usize {
    EXTERNAL_EFFECTS.lock().unwrap().len()
}

/// The commands and clock reads among the first `effects` external effects
/// that a state after them cannot be kept across: all but a question for a
/// texmf.cnf variable (`shellmemo::asked_variable`), which a restore checks
/// ([`stale_command_before`]). One the list no longer holds is `external`.
pub fn barriers_before(effects: usize) -> Vec<String> {
    let fx = EXTERNAL_EFFECTS.lock().unwrap();
    (0..effects)
        .map(|i| fx.get(i))
        .filter(|e| e.is_none_or(|e| crate::shellmemo::asked_variable(&e.command).is_none()))
        .map(|e| e.map_or("external", |e| e.kind).to_string())
        .collect()
}

/// Forget the external effects after the first `n` (restoring).
pub fn truncate_external_effects(n: usize) {
    EXTERNAL_EFFECTS.lock().unwrap().truncate(n);
}

/// The external effects after the first `n` (a restore keeps the old
/// run's, `checkpoint::Pending`).
pub fn external_effects_since(n: usize) -> Vec<ExternalEffect> {
    EXTERNAL_EFFECTS
        .lock()
        .unwrap()
        .get(n..)
        .unwrap_or(&[])
        .to_vec()
}

/// Put back external effects a restore cut (`Globals::reattach_pending`).
pub fn append_external_effects(e: &[ExternalEffect]) {
    EXTERNAL_EFFECTS.lock().unwrap().extend_from_slice(e);
}

/// [`append_external_effects`] for a convergence jump: the old run's
/// effects after the convergence point, where it had made `old_opens`
/// output opens and the new run has made `new_opens`.
pub fn append_external_effects_at(e: &[ExternalEffect], old_opens: usize, new_opens: usize) {
    let mut fx = EXTERNAL_EFFECTS.lock().unwrap();
    for x in e {
        let mut x = x.clone();
        x.opens = x.opens.saturating_sub(old_opens) + new_opens;
        fx.push(x);
    }
}

/// What `command_scene` holds: each file's stamp, by `out_key`; whether
/// the listing was complete (not cut short at `SCENE_MAX`); and a hash of
/// what each file whose stamp cannot show a rewrite holds (`ambiguous`).
struct Scene {
    files: std::collections::HashMap<String, Stamp>,
    full: bool,
    hashes: Vec<(String, [u64; 2])>,
}

/// Whether a file last modified at `mtime` may be rewritten, with the same
/// length, and keep its stamp: its modification time falls within the
/// file system's time granularity of `now`. A time with no fraction of a
/// second may come from a file system that keeps whole seconds or two
/// (HFS+, FAT, many network mounts); one with a fraction, from a kernel
/// that keeps the time at its clock tick (Linux's 1 to 10 ms).
fn ambiguous(mtime: std::time::SystemTime, now: std::time::SystemTime) -> bool {
    let grain = match mtime.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) if d.subsec_nanos() != 0 => std::time::Duration::from_millis(50),
        _ => std::time::Duration::from_secs(2),
    };
    now.duration_since(mtime).map_or(true, |d| d <= grain)
}

/// `command_scene` lists at most this many entries: past it the scene is
/// incomplete and a command's changes unknown (`FsChange::unknown`).
const SCENE_MAX: usize = 20_000;

/// The files a shell command may change that the run may have made: the
/// files in the working directory's tree and in the output directory's
/// (minted's `_minted-*` folders, an `\include`'s `.aux` in a subfolder),
/// and every output file the engine wrote, with their stamps now. Symbolic
/// links to directories and version-control folders are not followed.
/// Lane W18-RESTORE (#2867, #2875's follow-up). `before`: the scene
/// before a command, which hashes the files a rewrite could hide in
/// (`Scene::hashes`; the scene after it needs none).
fn command_scene(before: bool) -> Scene {
    let now = std::time::SystemTime::now();
    let mut m: std::collections::HashMap<String, Stamp> = Default::default();
    let od = output_directory().filter(|d| !d.is_empty() && out_key(d) != ".");
    // (the output directory inside the working directory is listed under
    // its own name, as the engine names its files there)
    let od_id = od
        .as_deref()
        .and_then(|d| std::fs::metadata(d).ok())
        .map(|m| crate::os::file_id(&m));
    let mut w = Walk {
        skip: od_id,
        m: &mut m,
        left: SCENE_MAX,
    };
    let mut full = w.dir(".", None);
    if let Some(od) = &od {
        w.skip = None;
        full &= w.dir(od, Some(od));
    }
    let engine: Vec<String> = STAMPS.with(|s| {
        s.borrow()
            .keys()
            .filter(|k| !m.contains_key(*k))
            .cloned()
            .collect()
    });
    for k in engine {
        if let Some(st) = disk_stamp(&k) {
            m.insert(k, st);
        }
    }
    let hashes = m
        .iter()
        .filter(|_| before)
        .filter(|(_, st)| st.1.is_some_and(|t| ambiguous(t, now)))
        .filter_map(|(k, _)| Some((k.clone(), disk_hash(k)?)))
        .collect();
    Scene {
        files: m,
        full,
        hashes,
    }
}

/// `command_scene`'s walk.
struct Walk<'a> {
    /// The folder not to enter (the output directory, listed on its own).
    skip: Option<u64>,
    m: &'a mut std::collections::HashMap<String, Stamp>,
    /// Entries still to list (`SCENE_MAX`).
    left: usize,
}

impl Walk<'_> {
    /// List `dir` (its entries named `prefix/...`; `None`: the working
    /// directory, named relatively) and its subfolders, stamping every
    /// file. False: more than `left` entries.
    fn dir(&mut self, dir: &str, prefix: Option<&str>) -> bool {
        let join = |name: &str| match prefix {
            Some(p) => format!("{p}/{name}"),
            None => name.to_string(),
        };
        let Some(entries) = list_stamped(dir, &join, self.left) else {
            return false;
        };
        for e in entries {
            if self.left == 0 {
                return false;
            }
            self.left -= 1;
            let path = join(&e.name);
            if e.is_dir {
                if matches!(e.name.as_str(), ".git" | ".hg" | ".svn") {
                    continue;
                }
                if self.skip.is_some() && Some(e.id) == self.skip {
                    continue;
                }
                if !self.dir(&path, Some(&path)) {
                    return false;
                }
                continue;
            }
            if let Some(st) = e.stamp {
                self.m.insert(out_key(&path), st);
            }
        }
        true
    }
}

/// One entry of a folder (`list_stamped`).
struct Entry {
    name: String,
    /// A folder itself (not a symbolic link to one).
    is_dir: bool,
    /// Its file id (`crate::os::file_id`).
    id: u64,
    /// A file's stamp, as `disk_stamp` gives it (`None` for a folder, or
    /// a file gone meanwhile).
    stamp: Option<Stamp>,
}

/// The entries of `dir` (`join` names them for `disk_stamp`), each file
/// stamped; `None`: more than `max`. A folder that cannot be read has none.
/// On macOS one `getattrlistbulk` call reads a batch of entries with their
/// stamps: stamping a project's 1,000 figures at each command cost a minted
/// key 7 to 11 ms as one `stat` each (lane W18-RESTORE, #2877).
fn list_stamped(dir: &str, join: &dyn Fn(&str) -> String, max: usize) -> Option<Vec<Entry>> {
    #[cfg(target_os = "macos")]
    if let Some(v) = os_bulk_impl::list(dir, join, max) {
        return v;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Some(vec![]);
    };
    let mut v = vec![];
    for e in rd.flatten() {
        if v.len() >= max {
            return None;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
        let path = join(&name);
        let (id, stamp) = if is_dir {
            let id = std::fs::metadata(&path)
                .ok()
                .map_or(0, |m| crate::os::file_id(&m));
            (id, None)
        } else {
            (0, disk_stamp(&path))
        };
        v.push(Entry {
            name,
            is_dir,
            id,
            stamp,
        });
    }
    Some(v)
}

/// macOS: a folder's entries with their stamps in batches
/// (`getattrlistbulk`), for `list_stamped`.
#[cfg(target_os = "macos")]
mod os_bulk_impl {
    use super::{disk_stamp, Entry};

    fn u32_at(b: &[u8], i: usize) -> Option<u32> {
        Some(u32::from_ne_bytes(b.get(i..i + 4)?.try_into().ok()?))
    }
    fn i64_at(b: &[u8], i: usize) -> Option<i64> {
        Some(i64::from_ne_bytes(b.get(i..i + 8)?.try_into().ok()?))
    }
    fn u64_at(b: &[u8], i: usize) -> Option<u64> {
        Some(u64::from_ne_bytes(b.get(i..i + 8)?.try_into().ok()?))
    }

    /// `Some(None)`: more than `max` entries; `None`: the bulk read failed
    /// (the caller lists the folder the portable way).
    pub fn list(
        dir: &str,
        join: &dyn Fn(&str) -> String,
        max: usize,
    ) -> Option<Option<Vec<Entry>>> {
        let c = std::ffi::CString::new(dir).ok()?;
        // SAFETY: a valid NUL-terminated path; the descriptor is closed below.
        let fd = unsafe {
            libc::open(
                c.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Some(Some(vec![]));
        }
        struct Fd(i32);
        impl Drop for Fd {
            fn drop(&mut self) {
                // SAFETY: the descriptor `open` returned, closed once.
                unsafe { libc::close(self.0) };
            }
        }
        let _fd = Fd(fd);
        // SAFETY: `attrlist` is plain integers; all zero is valid.
        let mut al: libc::attrlist = unsafe { std::mem::zeroed() };
        al.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        al.commonattr = libc::ATTR_CMN_RETURNED_ATTRS
            | libc::ATTR_CMN_NAME
            | libc::ATTR_CMN_OBJTYPE
            | libc::ATTR_CMN_MODTIME
            | libc::ATTR_CMN_FILEID;
        al.fileattr = libc::ATTR_FILE_DATALENGTH;
        let mut buf = vec![0u8; 128 * 1024];
        let mut out = vec![];
        loop {
            // SAFETY: `al` and `buf` outlive the call; the size is `buf`'s.
            let n = unsafe {
                libc::getattrlistbulk(
                    fd,
                    &mut al as *mut libc::attrlist as *mut libc::c_void,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                    libc::FSOPT_PACK_INVAL_ATTRS as u64,
                )
            };
            if n < 0 {
                return None;
            }
            if n == 0 {
                return Some(Some(out));
            }
            let mut p = 0usize;
            for _ in 0..n {
                if out.len() >= max {
                    return Some(None);
                }
                // length, the attributes returned (5 words), then the
                // attributes asked for, in bit order, packed
                let len = u32_at(&buf, p)? as usize;
                let mut q = p + 4 + 20;
                let off = u32_at(&buf, q)? as i32 as isize;
                let nlen = u32_at(&buf, q + 4)? as usize;
                let at = (q as isize + off) as usize;
                let name = buf.get(at..at + nlen.saturating_sub(1))?;
                let name = String::from_utf8_lossy(name).into_owned();
                q += 8;
                let obj = u32_at(&buf, q)?;
                q += 4;
                let (sec, nsec) = (i64_at(&buf, q)?, i64_at(&buf, q + 8)?);
                q += 16;
                let id = u64_at(&buf, q)?;
                q += 8;
                let size = u64_at(&buf, q)?;
                p += len;
                // (`VREG` 1, `VDIR` 2; a symbolic link or anything else is
                // stamped as `disk_stamp` does, following it)
                let (is_dir, stamp) = match obj {
                    2 => (true, None),
                    1 if sec >= 0 => {
                        let t = std::time::UNIX_EPOCH
                            + std::time::Duration::new(sec as u64, nsec as u32);
                        (false, Some((size, Some(t), id)))
                    }
                    _ => (false, disk_stamp(&join(&name))),
                };
                out.push(Entry {
                    name,
                    is_dir,
                    id,
                    stamp,
                });
            }
        }
    }
}

/// After a `\write18` command: the files of `before` (`command_scene`,
/// just before it ran) and of the scene now that differ, noted on the
/// command's effect, the `at`-th.
/// What changed between the `before` and `after` scenes of a command, by
/// path, for `ExternalEffect::changed`: a file whose stamp differs (not the
/// engine's own write), or that is new, gone, or holds other bytes under
/// the same stamp (`Scene::hashes`); an unknown change if either listing
/// was cut short.
fn scene_changes(before: Scene, after: Scene) -> Vec<FsChange> {
    let Scene {
        files: before,
        full: full_before,
        hashes,
    } = before;
    let Scene {
        files: after,
        full: full_after,
        ..
    } = after;
    // (a file whose stamp is the engine's own last write, which it may
    // make while a pipe's command runs, is not the command's doing)
    let engines = |k: &str, st: &Stamp| {
        STAMPS.with(|m| m.borrow().get(k) == Some(st)) && !FOREIGN.with(|f| f.borrow().contains(k))
    };
    let mut changed: Vec<FsChange> = before
        .iter()
        .filter(|(k, st)| after.get(*k) != Some(st))
        .filter(|(k, _)| !after.get(*k).is_some_and(|a| engines(k, a)))
        .map(|(k, st)| FsChange {
            path: k.clone(),
            before: Some(*st),
        })
        .chain(
            after
                .iter()
                .filter(|(k, a)| !before.contains_key(*k) && !engines(k, a))
                .map(|(k, _)| FsChange {
                    path: k.clone(),
                    before: None,
                }),
        )
        .collect();
    // (a file rewritten within its stamp's time granularity, with the same
    // length, keeps its stamp: what it holds tells)
    for (k, h) in hashes {
        if after.contains_key(&k) && after.get(&k) == before.get(&k) && disk_hash(&k) != Some(h) {
            changed.push(FsChange {
                path: k.clone(),
                before: before.get(&k).copied(),
            });
        }
    }
    if !(full_before && full_after) {
        changed.push(FsChange::unknown());
    }
    changed.sort_by(|a, b| a.path.cmp(&b.path));
    changed
}

fn note_command_changes(at: usize, before: Scene) {
    let changed = scene_changes(before, command_scene(false));
    file_trace(|| {
        let names: Vec<&str> = changed.iter().map(|c| c.path.as_str()).collect();
        format!("command changed {names:?}")
    });
    if let Some(e) = EXTERNAL_EFFECTS.lock().unwrap().get_mut(at) {
        e.changed = changed;
    }
}

thread_local! {
    /// The pipes' commands running (`run_popen`): each one's process id,
    /// its external effect's index and the scene before it started.
    static PIPE_SCENES: std::cell::RefCell<Vec<(u32, usize, Scene)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A pipe's command (`\input|cmd`, `\openout|cmd`) has ended (`pclose`):
/// what it changed is noted on its effect, as for a `\write18`. (No
/// checkpoint is taken while a pipe is open: `AlphaFile::snapshot`.)
pub fn pipe_waited(child: &std::process::Child) {
    let id = child.id();
    let Some((_, at, before)) = PIPE_SCENES.with(|p| {
        let mut p = p.borrow_mut();
        let i = p.iter().position(|x| x.0 == id)?;
        Some(p.swap_remove(i))
    }) else {
        return;
    };
    note_command_changes(at, before);
}

/// Why a restore to a checkpoint taken after `effects` external effects
/// and `opens` output opens would not find the files as the run had them
/// there (`None`: it would). Lane W18-RESTORE (#2867): a shell command the
/// run ran after the checkpoint changed or removed a file the run had made
/// before it -- an output the engine had written, or a file an earlier
/// command made or changed -- and the file is not as it was then. The
/// restore would run the commands after the checkpoint again on what that
/// command left, where a run from scratch makes the file again first (page
/// one writes `tool-data.txt`, a command on page two reads it and removes
/// it: restored after page one, the command found nothing). A file the
/// engine opened for output again between the checkpoint and the command
/// is the restore's tails' and instances' (`checkpoint::rewritten_since`,
/// `changed_outside`); one the run did not make (the project's own, or the
/// commands' made after the checkpoint) is what a run from scratch finds
/// too.
pub fn changed_by_command_since(effects: usize, opens: usize) -> Option<String> {
    let fx = EXTERNAL_EFFECTS.lock().unwrap();
    if fx.iter().all(|e| e.changed.is_empty()) {
        return None;
    }
    let later = fx.get(effects..)?;
    let earlier: std::collections::HashSet<&str> = fx[..effects]
        .iter()
        .flat_map(|e| e.changed.iter().map(|c| c.path.as_str()))
        .collect();
    let mut seen: std::collections::HashSet<&str> = Default::default();
    OPENS.with(|o| {
        let o = o.borrow();
        let n = opens.min(o.len());
        // A file a command made or changed before the checkpoint that the
        // engine opened for output (truncated) after it, and not before:
        // no instance of it is kept, and what it held there is gone.
        if let Some(p) = o[n..]
            .iter()
            .find(|p| earlier.contains(p.as_str()) && !o[..n].contains(p))
        {
            return Some(format!(
                "{p}, which a shell command made or changed before the checkpoint, was opened for output after it"
            ));
        }
        for e in later {
            for c in &e.changed {
                // (only its first change after the checkpoint: what it was
                // before that is what it was at the checkpoint)
                if c.path.is_empty() {
                    return Some(
                        "a shell command ran after the checkpoint whose changes are not known (a directory tree too large to list, or a pipe never closed)"
                            .into(),
                    );
                }
                if !seen.insert(c.path.as_str()) {
                    continue;
                }
                let reopened = o
                    .get(n..e.opens.clamp(n, o.len()))
                    .is_some_and(|v| v.contains(&c.path));
                if reopened {
                    continue;
                }
                let made = earlier.contains(c.path.as_str()) || o[..n].contains(&c.path);
                if !made || disk_stamp(&c.path) == c.before {
                    continue;
                }
                return Some(format!(
                    "{} was {} by a shell command after the checkpoint",
                    c.path,
                    if c.before.is_some() {
                        "changed or removed"
                    } else {
                        "made"
                    }
                ));
            }
        }
        None
    })
}

pub fn tex_input_type() -> bool {
    TEX_INPUT_TYPE.load(Ordering::SeqCst)
}

pub fn set_tex_input_type_flag(v: bool) {
    TEX_INPUT_TYPE.store(v, Ordering::SeqCst);
}

// ---- the read-set ----------------------------------------------------------

// `StatSig`, `RACY_NS` and `racy_ns` are the shared runtime's
// (crates/flashtex-runtime/src/statsig.rs), under their paths here.
pub(crate) use flashtex_runtime::statsig::racy_ns;
pub use flashtex_runtime::statsig::{StatSig, RACY_NS};

/// A file the run read, with its content hash when it was opened.
#[derive(Clone, Debug)]
pub struct FileRead {
    pub path: String,
    pub hash: [u64; 2],
    pub stat: StatSig,
    /// The content when it was opened, for the user's files (a relative
    /// path or one under the working directory): an edit is located by
    /// comparing it with the file now (`crate::incr`).
    pub content: Option<std::sync::Arc<Vec<u8>>>,
    /// `Some(n)`: not a read but the close of one (an incremental journal
    /// lists those for the user's files), after which the run had consumed
    /// the file's first `n` bytes (up to its lookahead). An earlier read
    /// of a file, now closed, may have seen an edit a restart point is
    /// before (`crate::incr`).
    pub closed_at: Option<u64>,
    /// The run had opened the file for output before this read: what it
    /// read, it wrote itself (beamer's `.vrb`), so it is not an input a
    /// further pass would see changed (`crate::incr`'s passes).
    pub written_before: bool,
    /// A read (the first or a later one) of a file the run had opened for
    /// output before it: the hash of what the file held when this read
    /// opened it (`content_hash`). The other fields of a later read are the
    /// first read's; this one is its own. The convergence test compares it
    /// with the file now: a file both runs wrote and closed, read again by
    /// the old run's future (*Infinite Descent* ×2 reads the hints the
    /// first copy wrote at the end of each copy), reads the same bytes when
    /// the hashes agree (`crate::incr`'s `reread_same`). `None` otherwise,
    /// and for a close.
    pub seen: Option<[u64; 2]>,
    /// A whole read whose result was the file's modification time
    /// (`\pdffilemoddate`: `note_stamp`), in seconds as the run read it: a
    /// file whose time changed, its content the same, has changed for
    /// that read (`crate::incr`'s `changes`, `host::make_key`).
    pub stamp: Option<i64>,
    /// A whole read whose result was the file's length (`\pdffilesize`:
    /// `note_size_read`), as the run read it: the same length, the read is
    /// the same (`crate::incr`'s check of the reads at `\document`'s start).
    pub size: Option<u64>,
    /// How many files the run had opened for output (`opens_len`) when
    /// this read opened the file: a later read of a file the old run opened
    /// for output again after a convergence point reads what the old run
    /// wrote from the state there (`crate::incr`'s `written_read`).
    pub opens: usize,
}

/// Whether `path` is one of the user's files rather than the TeX
/// distribution's.
pub fn is_user_file(path: &str) -> bool {
    if !path.starts_with('/') {
        return true;
    }
    crate::os::cwd()
        .ok()
        .is_some_and(|d| std::path::Path::new(path).starts_with(d))
}

/// Whether an incremental journal keeps what `path` held: the user's files,
/// and the files in the output directory wherever it is (the app's is an
/// absolute path outside the project). What a run reads there is what the
/// pass before wrote; without its old content a change to it is an edit at
/// no known place, and a run past a barrier never converges again
/// (`crate::incr`, RECONVERGE).
pub fn keeps_content(path: &str) -> bool {
    is_user_file(path)
        || with_run(|r| {
            r.output_directory
                .as_deref()
                .is_some_and(|d| std::path::Path::new(path).starts_with(d))
        })
}

/// A lookup the run made: the name, and the file it found or `None`. A
/// file that did not exist then and exists now changes the run as surely
/// as a changed file does.
#[derive(Clone, Debug, PartialEq)]
pub struct Lookup {
    pub name: String,
    pub format: Format,
    /// `find_ex`'s flag, or `None` for a plain `find`.
    pub must_exist: Option<bool>,
    pub found: Option<String>,
}

/// Everything a run read from outside the engine (DESIGN.md §5.1): the
/// files, the lookups, and whether it did anything whose result no key can
/// capture (a shell command, a pipe, a font made by mktex).
#[derive(Clone, Debug, Default)]
pub struct ReadLog {
    /// (The files and lookups are shared between a log and its clones
    /// until one changes them, as `seen` is below: a journal is cloned at
    /// every pass and restore, and a clone of thousands of entries was a
    /// quarter of the host's work before a beamer keystroke's restore, lane
    /// T7-MARGIN. `files_mut`, `lookups_mut` change them. Each entry is
    /// shared too: every keystroke cuts the journal back and changes an
    /// entry or two of it.)
    pub files: std::sync::Arc<Vec<std::sync::Arc<FileRead>>>,
    pub lookups: std::sync::Arc<Vec<std::sync::Arc<Lookup>>>,
    pub barriers: Vec<String>,
    /// Files opened for output, in order (a file the preamble writes and
    /// closes is part of what S₀ stands for).
    pub outputs: Vec<String>,
    /// The paths of `files`, made from it when first asked for (`None`: a
    /// journal just cut back, whose run may read nothing new).
    /// (This and the two maps below are shared between a log and its
    /// clones until one changes them: a journal is cloned several times a
    /// compile, and a beamer preamble's listings hold thousands of names.)
    seen: Option<std::sync::Arc<std::collections::HashSet<String>>>,
    /// Keep the content of the user's files read (`FileRead::content`).
    pub keep_content: bool,
    /// The directories lookups depended on, each with its stat signature
    /// the first time (`host::Key::dirs`), and what else they depended on
    /// ([`dep_sig`]: [`DEP_UNKNOWN`], [`DEP_READABLE`]).
    pub dirs: Vec<(String, StatSig)>,
    /// The directories `note_lookup_dirs` listed, each once a run: their
    /// entries' names, lower-cased (`lookupproof::folded_listing`) and
    /// sorted (`None`: not listable).
    listings: std::sync::Arc<std::collections::HashMap<String, Option<Vec<String>>>>,
    /// Where `note_dep` put each entry of `dirs` (a hint: `dirs` is public
    /// and may have been replaced since, so a position is used only where
    /// it still holds the entry; an entry it does not know is added again,
    /// which only makes the check stricter).
    dir_at: std::sync::Arc<std::collections::HashMap<String, usize>>,
    /// The names in the working directory just before the run's first
    /// external command (`\write18`, a pipe), and those in the output
    /// directory (`-output-directory`) as `<dir>/<name>`, with `<dir>/`
    /// itself when it was listed, all case-folded (`lookupproof::fold`);
    /// `None` before a command ran (or when the working directory could not
    /// be listed): what [`ReadLog::scratch`] tells a command's scratch file
    /// by.
    pub shell_before: Option<std::sync::Arc<std::collections::HashSet<String>>>,
    /// How many files and lookups the run had noted when it took
    /// `shell_before`: a file read or found before that is not a scratch
    /// file of the commands (none had run yet).
    pub shell_at: (usize, usize),
}

impl ReadLog {
    /// Whether `path`, which the run read, is a scratch file of the
    /// external commands it ran (minted's `_<hash>.config.minted`, which
    /// `latexminted config` writes, the run `\input`s and `latexminted
    /// cleanconfig` deletes): a file directly in the working directory (or
    /// in the output directory, where `latexminted` writes with
    /// `-output-directory`: `TEXMF_OUTPUT_DIRECTORY`) that was not there
    /// before the run's first external command, that the run never opened
    /// for output, and that is gone now. The run found nothing
    /// there before its commands ran and leaves nothing there: as latexmk
    /// sees it (a source's state before the run against after it), the file
    /// did not change, and a run of the same tracked inputs makes and reads
    /// it again the same way. What it held came from the commands, whose
    /// inputs are the run's own files (tracked) and what no journal tracks
    /// for any command (DESIGN.md §4.5: a command is an L3 barrier).
    pub fn scratch(&self, path: &str) -> bool {
        let Some(before) = self.shell_before.as_ref() else {
            return false;
        };
        let name = path.strip_prefix("./").unwrap_or(path);
        if name.is_empty() {
            return false;
        }
        let sep = |c: char| c == '/' || c == std::path::MAIN_SEPARATOR;
        if let Some((dir, _)) = name.rsplit_once(sep) {
            // (directly in the output directory, which was listed)
            let od = output_directory();
            let od = od.as_deref().map(|d| d.trim_end_matches(sep));
            if od.is_none_or(|d| d != dir)
                || !before.contains(&crate::lookupproof::fold(&format!("{dir}/")))
            {
                return false;
            }
        }
        // (folded: on a case-insensitive file system, APFS's, kpathsea
        // returns the name as the document asked for it, `./Chapter.tex`
        // for `chapter.tex`; folding more than the file system does only
        // keeps a file from counting as scratch)
        let (files, lookups) = self.shell_at;
        !before.contains(&crate::lookupproof::fold(name))
            && !self.files[..files.min(self.files.len())]
                .iter()
                .any(|f| f.path == path)
            && !self.lookups[..lookups.min(self.lookups.len())]
                .iter()
                .any(|l| l.found.as_deref() == Some(path))
            && std::fs::symlink_metadata(name).is_err()
            && !self
                .outputs
                .iter()
                .any(|o| o.strip_prefix("./").unwrap_or(o) == name)
            && known_content(path).is_none()
    }

    /// `dir`'s entries, lower-cased (case-folded: `lookupproof::fold`) and
    /// sorted, listed once (a directory listed under the same signature
    /// before, by this run or an earlier one, is not listed again:
    /// `lookupproof::folded_listing`).
    fn listing(&mut self, dir: &str) -> Option<&Vec<String>> {
        if !self.listings.contains_key(dir) {
            let l = crate::lookupproof::folded_listing(dir);
            std::sync::Arc::make_mut(&mut self.listings).insert(dir.to_string(), l);
        }
        self.listings.get(dir)?.as_ref()
    }

    /// Note a read (or a close) at the journal's end.
    pub fn push_file(&mut self, f: FileRead) {
        self.files_mut().push(std::sync::Arc::new(f));
    }

    /// Note a lookup at the journal's end.
    pub fn push_lookup(&mut self, l: Lookup) {
        self.lookups_mut().push(std::sync::Arc::new(l));
    }

    /// What `old` noted from entry `from` up to `to` (files, lookups,
    /// outputs), after this log's: a run that converged keeps the old
    /// run's rest.
    pub fn extend_from(
        &mut self,
        old: &ReadLog,
        from: (usize, usize, usize),
        to: (usize, usize, usize),
    ) {
        fn cut<T>(v: &[T], from: usize, to: usize) -> &[T] {
            let to = to.min(v.len());
            &v[from.min(to)..to]
        }
        self.files_mut()
            .extend_from_slice(cut(&old.files, from.0, to.0));
        self.seen = None;
        self.lookups_mut()
            .extend_from_slice(cut(&old.lookups, from.1, to.1));
        self.outputs
            .extend_from_slice(cut(&old.outputs, from.2, to.2));
    }

    /// Where the log ends (files, lookups, outputs).
    pub fn end(&self) -> (usize, usize, usize) {
        (self.files.len(), self.lookups.len(), self.outputs.len())
    }

    /// The files, to change (copied first if a clone shares them).
    pub fn files_mut(&mut self) -> &mut Vec<std::sync::Arc<FileRead>> {
        std::sync::Arc::make_mut(&mut self.files)
    }

    /// The lookups, to change (copied first if a clone shares them).
    pub fn lookups_mut(&mut self) -> &mut Vec<std::sync::Arc<Lookup>> {
        std::sync::Arc::make_mut(&mut self.lookups)
    }

    /// A log that keeps the content of the user's files it notes.
    pub fn keeping_content() -> ReadLog {
        let mut l = ReadLog {
            keep_content: true,
            ..ReadLog::default()
        };
        l.note_cwd();
        l
    }

    /// Note the working directory's signature now (before the run can add
    /// a file to it).
    pub fn note_cwd(&mut self) {
        if !self.dirs.iter().any(|(d, _)| d == ".") {
            self.dirs
                .push((".".into(), StatSig::of(".").unwrap_or_default()));
        }
    }

    /// Mark `path` as already noted (a journal carried over from an earlier
    /// run segment, `crate::incr`).
    pub fn mark_seen(&mut self, path: &str) {
        std::sync::Arc::make_mut(self.seen()).insert(path.to_string());
    }

    fn seen(&mut self) -> &mut std::sync::Arc<std::collections::HashSet<String>> {
        let files = &self.files;
        self.seen.get_or_insert_with(|| {
            files
                .iter()
                .map(|f| f.path.clone())
                .collect::<std::collections::HashSet<_>>()
                .into()
        })
    }
}

/// Start recording into `log` (a run that continues an earlier one's
/// journal), returning the log that was being recorded.
pub fn record_reads_into(log: Option<ReadLog>) -> Option<ReadLog> {
    READS.with(|r| std::mem::replace(&mut *r.borrow_mut(), log))
}

/// Make `dst` a copy of `src` sharing its blocks (APFS `clonefile`, O(1));
/// false where the file system cannot (the caller copies instead).
pub fn clone_file(src: &str, dst: &str) -> bool {
    crate::os::clone_file(src, dst)
}

/// The files opened for output after the first `n` the log lists.
pub fn outputs_since(n: usize) -> Vec<String> {
    READS.with(|r| {
        r.borrow()
            .as_ref()
            .map(|l| l.outputs.get(n..).unwrap_or(&[]).to_vec())
            .unwrap_or_default()
    })
}

/// How many files, lookups and outputs the log holds so far.
pub fn reads_len() -> (usize, usize, usize) {
    READS.with(|r| {
        r.borrow().as_ref().map_or((0, 0, 0), |l| {
            (l.files.len(), l.lookups.len(), l.outputs.len())
        })
    })
}

/// What the log lists after its first `n.0` files and `n.1` lookups
/// ([`reads_len`]): each file read's path and content hash (as the file is
/// now, for one the run wrote), and each lookup. What one part of a run
/// read (XeTeX's page builder, as it builds a page), to tell whether that
/// part of another run read the same.
pub fn reads_since(n: (usize, usize, usize)) -> (Vec<(String, [u64; 2])>, Vec<Lookup>) {
    READS.with(|r| {
        r.borrow().as_ref().map_or_else(Default::default, |l| {
            (
                l.files[n.0.min(l.files.len())..]
                    .iter()
                    .map(|f| (f.path.clone(), f.seen.unwrap_or(f.hash)))
                    .collect(),
                l.lookups[n.1.min(l.lookups.len())..]
                    .iter()
                    .map(|l| Lookup::clone(l))
                    .collect(),
            )
        })
    })
}

/// Start recording the read-set (or stop, returning it).
pub fn record_reads(on: bool) -> Option<ReadLog> {
    READS.with(|r| {
        std::mem::replace(
            &mut *r.borrow_mut(),
            on.then(|| {
                let mut l = ReadLog::default();
                l.note_cwd();
                l
            }),
        )
    })
}

/// A copy of the read-set recorded so far.
pub fn reads_so_far() -> Option<ReadLog> {
    READS.with(|r| r.borrow().clone())
}

/// The reads recorded so far from the `from`th on, each given to `f`.
pub fn with_reads(from: usize, mut f: impl FnMut(&FileRead)) {
    READS.with(|r| {
        if let Some(log) = r.borrow().as_ref() {
            log.files.iter().skip(from).for_each(|r| f(r));
        }
    });
}

/// Whether a read-set is being recorded (`record_reads`).
fn recording_reads() -> bool {
    READS.with(|r| r.borrow().is_some())
}

use flashtex_runtime::lookupproof::DEP_READABLE;
pub use flashtex_runtime::lookupproof::{dep_sig, DEP_UNKNOWN};

/// `entry` among `log.dirs`, signed now if it is new.
fn note_dep(log: &mut ReadLog, entry: &str) {
    // (a TFM lookup depends on every directory of a `//` subtree, 60 with
    // mktextfm's `TEXMFVAR`: a scan of `dirs` for each was quadratic)
    let known = log
        .dir_at
        .get(entry)
        .is_some_and(|&i| log.dirs.get(i).is_some_and(|(x, _)| x == entry));
    if !known && !log.dirs.iter().any(|(x, _)| x == entry) {
        let sig = dep_sig(entry).unwrap_or_default();
        let at = log.dirs.len();
        std::sync::Arc::make_mut(&mut log.dir_at).insert(entry.to_string(), at);
        log.dirs.push((entry.to_string(), sig));
    }
}

/// What a lookup's answer depends on (`FileResolver::lookup_dirs`), in
/// `log.dirs` (#1562): every directory it searched on disk, signed; the
/// answer, if found in one of them, which must stay readable; and
/// [`DEP_UNKNOWN`] where the dependencies are not known, or an entry
/// kpathsea tries in one of those directories is not the answer (a
/// dangling link or an unreadable file it passed over, which can become
/// readable with the listing unchanged).
fn note_lookup_dirs(
    log: &mut ReadLog,
    name: &str,
    deps: Result<crate::resolver::LookupDirs, &'static str>,
    found: Option<&str>,
) {
    let d = match deps {
        Ok(d) => d,
        Err(why) => {
            file_trace(|| format!("lookup {name}: dependencies not known ({why})"));
            note_dep(log, DEP_UNKNOWN);
            return;
        }
    };
    for a in &d.above {
        note_dep(log, a);
    }
    // (a directory an ls-R lists under a name tried: the answer stays
    // while it does not become a readable file)
    for e in &d.db_dirs {
        note_dep(log, &format!("{DEP_READABLE}{e}"));
    }
    let found = found.map(Path::new);
    let found_dir = found.and_then(Path::parent);
    let found_base = found
        .and_then(Path::file_name)
        .map(|b| b.to_string_lossy().to_ascii_lowercase());
    let tries: Vec<String> = d.tries.iter().map(|t| t.to_ascii_lowercase()).collect();
    let mut passed_over = false;
    let mut in_listed = false;
    for dir in &d.listed {
        // (signed before it is listed: a change after that is a change)
        note_dep(log, dir);
        // (the last component first: a TFM lookup lists 60 directories)
        let here = found_dir.is_some_and(|f| {
            Path::new(dir).file_name() == f.file_name()
                && Path::new(dir).components().eq(f.components())
        });
        in_listed |= here;
        if passed_over {
            continue;
        }
        let Some(entries) = log.listing(dir) else {
            passed_over = true;
            continue;
        };
        for t in &tries {
            // (kpathsea also matches case-insensitively: the entries are
            // kept lower-cased; the answer is one of them, once)
            let n = entries.partition_point(|e| e < t);
            let m = entries[n..].iter().take_while(|e| *e == t).count();
            let mine = (here && found_base.as_deref() == Some(t.as_str())) as usize;
            if m > mine {
                passed_over = true;
            }
        }
    }
    if passed_over {
        file_trace(|| format!("lookup {name}: an entry kpathsea tries is not the answer"));
        note_dep(log, DEP_UNKNOWN);
    }
    if let (Some(f), true) = (found, in_listed) {
        note_dep(log, &format!("{DEP_READABLE}{}", f.to_string_lossy()));
    }
}

fn note_lookup(
    name: &str,
    format: Format,
    must_exist: Option<bool>,
    found: Option<&str>,
    deps: Option<Result<crate::resolver::LookupDirs, &'static str>>,
) {
    READS.with(|r| {
        if let Some(log) = r.borrow_mut().as_mut() {
            if let Some(deps) = deps {
                note_lookup_dirs(log, name, deps, found);
            }
            let l = Lookup {
                name: name.to_string(),
                format,
                must_exist,
                found: found.map(str::to_string),
            };
            // An incremental journal lists every lookup, as it lists every
            // read: a run that converges keeps the old run's later pages,
            // and a lookup they make again must be seen there, not only at
            // its first occurrence (#1502: `\pdffilesize` early, the same
            // file tested pages later). Other read-sets keep the first.
            if log.keep_content || !log.lookups.iter().any(|x| **x == l) {
                log.push_lookup(l);
            }
            // The directory whose listing decides this lookup, as it was
            // the first time one depended on it (`host::Key::dirs`): the
            // found user file's, or the working directory's.
            let dir = match found {
                Some(p) if is_user_file(p) => Some(
                    std::path::Path::new(p)
                        .parent()
                        .map(|d| d.to_string_lossy().into_owned())
                        .filter(|d| !d.is_empty())
                        .unwrap_or_else(|| ".".into()),
                ),
                Some(_) => None,
                // (an absolute name not found: its own directory, where a
                // file appearing changes the answer -- not the working one)
                None => Some(
                    std::path::Path::new(name)
                        .parent()
                        .map(|d| d.to_string_lossy().into_owned())
                        .filter(|d| !d.is_empty())
                        .unwrap_or_else(|| ".".into()),
                ),
            };
            // An absolute name found outside the working directory: its
            // directory too (the file may go again).
            let dir = match (dir, found) {
                (None, Some(p)) if name.starts_with('/') => std::path::Path::new(p)
                    .parent()
                    .map(|d| d.to_string_lossy().into_owned())
                    .filter(|d| !d.is_empty()),
                (d, _) => d,
            };
            // A relative name not found is looked for in the output
            // directory too (`-output-directory`, as texmfmp.c's
            // `open_input` does): a file the run writes there (the `.aux`
            // on a first run) is found by the next, so its listing decides
            // the lookup as well.
            let out_dir = match (found, run().output_directory) {
                (None, Some(od)) if !name.starts_with('/') => Some(
                    std::path::Path::new(&od)
                        .join(name)
                        .parent()
                        .map(|d| d.to_string_lossy().into_owned())
                        .unwrap_or(od),
                ),
                _ => None,
            };
            for d in dir.into_iter().chain(out_dir) {
                if !log.dirs.iter().any(|(x, _)| *x == d) {
                    let sig = StatSig::of(&d).unwrap_or_default();
                    log.dirs.push((d, sig));
                }
            }
        }
    });
    if let Some(p) = found {
        note_file(p);
    }
}

/// The run opened `path` for reading: the read journal's entry (its
/// content's hash and stat signature when it was opened). The engines' own
/// file opens call it (the Unicode engine's, `crates/flashtex-xetex`, for
/// what it finds without the resolver); a lookup that finds a file notes it.
pub fn note_file(path: &str) {
    crate::os::io_time(crate::os::io::NOTE, || note_file_timed(path))
}

thread_local! {
    /// The path [`note_file`] was last told of and the bytes it kept of it,
    /// for the open that follows ([`noted_text`]).
    static NOTED: std::cell::RefCell<Option<(String, std::sync::Arc<Vec<u8>>)>> =
        const { std::cell::RefCell::new(None) };
    /// The user's files as a run's owner compared them ([`serve_texts`]).
    static SERVED: std::cell::RefCell<std::collections::HashMap<String, std::sync::Arc<Vec<u8>>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The bytes the read journal has just kept of `path`: what the open that
/// follows the lookup must read. A file read from the disk instead, line by
/// line, that another program rewrites in place meanwhile gives the run
/// the start of one text and the end of another, while the journal says it
/// read the first whole. `None`: read the disk (no journal, not the user's
/// file, read before in this run, or written by it). Given once.
pub fn noted_text(path: &str) -> Option<std::sync::Arc<Vec<u8>>> {
    NOTED
        .with(|n| n.borrow_mut().take())
        .filter(|(p, _)| p == path)
        .map(|(_, d)| d)
}

/// The user's files a run that goes on inside them is to read
/// ([`served_text`]): as its owner compared them with the last run's.
/// Empty for none (after the run).
pub fn serve_texts(texts: std::collections::HashMap<String, std::sync::Arc<Vec<u8>>>) {
    SERVED.with(|s| *s.borrow_mut() = texts);
}

/// `path` as [`serve_texts`] has it.
pub fn served_text(path: &str) -> Option<std::sync::Arc<Vec<u8>>> {
    SERVED.with(|s| s.borrow().get(path).cloned())
}

fn note_file_timed(path: &str) {
    NOTED.with(|n| *n.borrow_mut() = None);
    note_ahead_read(path);
    let read = READS.with(|r| {
        let mut b = r.borrow_mut();
        let log = b.as_mut()?;
        if log.seen().contains(path) {
            // Read again (a `.toc` at every \tableofcontents, a file \input
            // twice): an incremental journal lists every read, since a run
            // that converges keeps the old run's later reads (`crate::incr`
            // must know that the old future reads a file that changed).
            if log.keep_content {
                if let Some(first) = log.files.iter().find(|f| f.path == path) {
                    let mut again = FileRead::clone(first);
                    // (what it holds now, for a file the run wrote)
                    again.seen = written_by(log, path).then(|| content_hash(path)).flatten();
                    again.opens = opens_len();
                    log.push_file(again);
                }
            }
            return None;
        }
        log.mark_seen(path);
        // (one `stat` for the signature, the hash's identity and the open
        // that follows: `LAST_STAT`)
        let meta = crate::os::metadata_and_change_time(path);
        let stat = meta
            .as_ref()
            .map(|(m, c)| StatSig::of_metadata(m, *c, racy_ns()))
            .unwrap_or_default();
        // A file whose bytes are kept is read whole; any other (the format,
        // the font map, TeX Live's files) only hashed, through a buffer.
        let (hash, content) = if log.keep_content && keeps_content(path) {
            let data = read_logical(path).ok();
            let hash = data
                .as_deref()
                .map(crate::persist::hash128)
                .unwrap_or([0, 0]);
            (hash, data.map(std::sync::Arc::new))
        } else {
            let m = meta.as_ref().map(|(m, _)| m);
            (hash_logical_from(path, m).unwrap_or([0, 0]), None)
        };
        if let Some((m, _)) = meta {
            LAST_STAT.with(|l| *l.borrow_mut() = Some((path.to_string(), m)));
        }
        let written_before = written_by(log, path);
        let read = content.clone().filter(|_| !written_before);
        log.push_file(FileRead {
            path: path.to_string(),
            hash,
            stat,
            content,
            closed_at: None,
            written_before,
            seen: written_before.then(|| content_hash(path)).flatten(),
            stamp: None,
            size: None,
            opens: opens_len(),
        });
        read
    });
    if let Some(d) = &read {
        NOTED.with(|n| *n.borrow_mut() = Some((path.to_string(), d.clone())));
    }
    // A file saved after `Session::changes` compared it (at the run's
    // start) and before the run opened it here: the display list's spans
    // move to the text the run reads before the run makes any from it. In a
    // run stopped and then continued they were moved again by the next
    // compile's `move_spans` (a click-to-source line one too far).
    #[cfg(not(feature = "tex82"))]
    if let Some(read) = read {
        crate::displaylist::catch_up(path, &read);
    }
    #[cfg(feature = "tex82")]
    let _ = read;
}

/// The hash of `path`'s logical content now (`FileRead::seen`): read
/// whole, never from `crate::hashcache` (a file the run writes, rewritten
/// within one stat signature).
pub fn content_hash(path: &str) -> Option<[u64; 2]> {
    read_logical(path).ok().map(|d| crate::persist::hash128(&d))
}

/// Whether the run `log` records had opened `path` for output.
fn written_by(log: &ReadLog, path: &str) -> bool {
    let norm = |p: &str| p.strip_prefix("./").unwrap_or(p).to_string();
    log.outputs.iter().any(|o| norm(o) == norm(path))
}

/// A user's input file closed after its first `consumed` bytes were read
/// (see `FileRead::closed_at`).
fn note_close(path: &str, consumed: u64) {
    READS.with(|r| {
        let mut b = r.borrow_mut();
        let Some(log) = b.as_mut() else { return };
        if !log.keep_content || !keeps_content(path) {
            return;
        }
        let Some(first) = log.files.iter().find(|f| f.path == path) else {
            return;
        };
        let mut e = FileRead::clone(first);
        e.closed_at = Some(consumed);
        e.seen = None;
        log.push_file(e);
    })
}

/// A C part read the whole of `path` at once (`\pdfmdfivesum file`,
/// `\pdffiledump`: texmfmp.c's `getmd5sum`, `getfiledump`), not as an input
/// stream: for the incremental journal, a read of the file and a close after
/// all of it. Without the close, a restart point after this read and before
/// a later `\input` of the file that has consumed only the unchanged prefix
/// looked sound, and kept the old content's digest: biblatex takes the
/// `.bbl`'s MD5 (`\pdf@filemdfivesum`) just before it inputs the `.bbl`,
/// and wrote the old `.bbl`'s MD5 to the `.aux` after biber changed it
/// (`crate::incr`'s `restart_point`; lane P5-EXTERNAL-TOOLS).
pub fn note_whole_read(path: &str) {
    note_file(path);
    READS.with(|r| {
        let mut b = r.borrow_mut();
        let Some(log) = b.as_mut() else { return };
        let Some(first) = log.files.iter().find(|f| f.path == path) else {
            return;
        };
        let mut e = FileRead::clone(first);
        e.closed_at = Some(u64::MAX);
        e.seen = None;
        e.stamp = None;
        e.size = None;
        log.push_file(e);
    })
}

/// `\pdffilesize` of `path` (texmfmp.c's `getfilesize`): the result is a
/// function of the content, so for the incremental journal it is a read of
/// the whole file (`note_whole_read`), not only the lookup that found it
/// (a letter added to the main file changed `\pdffilesize{\jobname.tex}`,
/// and a restart after the read kept the old size).
pub fn note_size_read(path: &str) {
    note_whole_read(path);
    let len = std::fs::metadata(path).ok().map(|m| m.len());
    READS.with(|r| {
        let mut b = r.borrow_mut();
        let Some(log) = b.as_mut() else { return };
        if let Some(e) = log
            .files_mut()
            .iter_mut()
            .rev()
            .find(|f| f.path == path && f.closed_at == Some(u64::MAX))
        {
            std::sync::Arc::make_mut(e).size = len;
        }
    })
}

/// Whether `path` is one of the engine's own outputs: written by a compile
/// of this process (`STAMPS`), or opened for output by this run so far
/// (its `.aux`, `.toc`): what the run reads of one changes with every pass.
pub fn is_own_output(path: &str) -> bool {
    let k = out_key(path);
    STAMPS.with(|m| m.borrow().contains_key(&k))
        || READS.with(|r| {
            r.borrow()
                .as_ref()
                .is_some_and(|l| l.outputs.iter().any(|o| out_key(o) == k))
        })
}

/// Whole reads of `path` the run's journal holds (`note_whole_read`'s
/// entries; 0 when it keeps none). The journal is cut back with every
/// restore, so the count is the run's own at this point.
pub fn whole_reads_of(path: &str) -> usize {
    READS.with(|r| {
        r.borrow().as_ref().map_or(0, |log| {
            log.files
                .iter()
                .filter(|f| f.path == path && f.closed_at == Some(u64::MAX))
                .count()
        })
    })
}

/// `\pdffilemoddate` of `path` (texmfmp.c's `getfilemoddate`): a read of
/// the whole file (its content changing changes nothing, but a run from the
/// start reads the time again), and of its modification time in seconds,
/// `mtime` (`FileRead::stamp`): the time changing alone changes the read.
pub fn note_stamp(path: &str, mtime: i64) {
    note_whole_read(path);
    READS.with(|r| {
        let mut b = r.borrow_mut();
        let Some(log) = b.as_mut() else { return };
        if let Some(e) = log
            .files_mut()
            .iter_mut()
            .rev()
            .find(|f| f.path == path && f.closed_at == Some(u64::MAX))
        {
            std::sync::Arc::make_mut(e).stamp = Some(mtime);
        }
    })
}

/// A file's modification time in whole seconds, as `\pdffilemoddate` reads
/// it (`FileRead::stamp`).
pub fn mtime_secs(path: &str) -> Option<i64> {
    std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

/// The environment variable that turns [`make_output_subdir`] on in an
/// engine process the host starts (an export, a Unicode-mode run).
pub const OUTPUT_SUBDIRS_ENV: &str = "FLASHTEX_OUTPUT_SUBDIRS";

static OUTPUT_SUBDIRS: AtomicBool = AtomicBool::new(false);

/// Turn [`make_output_subdir`] on for this process (the engine hosts).
pub fn set_output_subdirs(on: bool) {
    OUTPUT_SUBDIRS.store(on, Ordering::Relaxed);
}

/// The run's output directory where it is the host's own
/// ([`set_output_subdirs`]) and not the working directory. The run there
/// stands for the one pdflatex makes in the project's directory, so what
/// `\write18{makeindex main.idx}` names is what the run wrote (#2796).
/// `None` for the engine run as `pdftex`: with `-output-directory` TeX
/// Live's makeindex says "Input index file main.idx not found", as only
/// TeX itself looks in `TEXMF_OUTPUT_DIRECTORY` for its input.
pub fn own_output_directory() -> Option<std::path::PathBuf> {
    if !output_subdirs() {
        return None;
    }
    output_directory()
        .filter(|d| !d.is_empty() && out_key(d) != ".")
        .map(Into::into)
}

/// Where the host runs `cmd`, if that is not the project's directory: an
/// epstopdf of a picture the run wrote (`\begin{filecontents*}{pic.eps}`, as
/// Springer's journal template has it) runs in the host's own output
/// directory, where the picture is ([`own_output_directory`]). epstopdf looks
/// for its input in the working directory only, and pdflatex in the project's
/// directory has written it there.
fn written_eps_dir(cmd: &[u8]) -> Option<std::path::PathBuf> {
    let name = epstopdf_input(std::str::from_utf8(cmd).ok()?)?;
    let dir = own_output_directory()?;
    (!name.starts_with('/') && dir.join(name).is_file()).then_some(dir)
}

/// The input file of an epstopdf command line: its last argument.
fn epstopdf_input(cmd: &str) -> Option<&str> {
    let cmd = cmd.trim();
    let (program, args) = cmd.split_once([' ', '\t'])?;
    if !matches!(program, "epstopdf" | "repstopdf") {
        return None;
    }
    let args = args.trim();
    let name = match args.chars().last()? {
        q @ ('\'' | '"') => args[..args.len() - 1].rsplit_once(q)?.1,
        _ => args.rsplit([' ', '\t']).next()?,
    };
    (!name.is_empty() && !name.starts_with('-')).then_some(name)
}

fn output_subdirs() -> bool {
    OUTPUT_SUBDIRS.load(Ordering::Relaxed)
        || std::env::var_os(OUTPUT_SUBDIRS_ENV).is_some_and(|v| v == "1")
}

/// A relative output name with a directory part (`chapters/one.aux`, which
/// `\include{chapters/one}` opens) could not be created under the output
/// directory `dir` because `dir/chapters` does not exist: make it, so the
/// caller can try once more. pdfTeX with `-output-directory` stops there
/// ("I can't write on file"), and a front end makes the directory and runs
/// again (latexmk's `$allow_subdir_creation`); the hosts' output directory
/// is their own, so they make it at once and the run is the one pdflatex
/// makes in the project directory, where `chapters/` exists (#1654).
///
/// Only in the hosts ([`set_output_subdirs`] or [`OUTPUT_SUBDIRS_ENV`]=1):
/// the engine run as `pdftex` keeps web2c's behaviour. Only below `dir`:
/// a name with `..`, a root or a prefix makes nothing. Returns whether a
/// directory was made.
pub fn make_output_subdir(dir: &str, name: &str) -> bool {
    if !output_subdirs() {
        return false;
    }
    output_subdir(dir, name)
        .is_some_and(|sub| !sub.is_dir() && std::fs::create_dir_all(&sub).is_ok())
}

/// The directory below `dir` that the relative output name `name` needs,
/// if it has one and stays below `dir`.
fn output_subdir(dir: &str, name: &str) -> Option<std::path::PathBuf> {
    use std::path::Component;
    let parent = Path::new(name).parent()?;
    let below = parent
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    (below
        && parent
            .components()
            .any(|c| matches!(c, Component::Normal(_))))
    .then(|| Path::new(dir).join(parent))
}

/// The run opened `path` for output (the read journal's `outputs`).
pub fn note_output(path: &str) {
    READS.with(|r| {
        if let Some(log) = r.borrow_mut().as_mut() {
            if !log.outputs.iter().any(|p| p == path) {
                log.outputs.push(path.to_string());
            }
        }
    })
}

fn note_barrier(kind: &str) {
    READS.with(|r| {
        if let Some(log) = r.borrow_mut().as_mut() {
            log.barriers.push(kind.to_string());
            if log.shell_before.is_none() {
                // (once a run, before its first command: `ReadLog::scratch`)
                let names = |dir: &str| {
                    std::fs::read_dir(dir).ok().map(|d| {
                        d.filter_map(|e| e.ok())
                            .map(|e| crate::lookupproof::fold(&e.file_name().to_string_lossy()))
                            .collect::<Vec<String>>()
                    })
                };
                log.shell_before = names(".").map(|here| {
                    let mut all: std::collections::HashSet<String> = here.into_iter().collect();
                    let od = output_directory();
                    let od = od
                        .as_deref()
                        .map(|d| d.trim_end_matches(['/', std::path::MAIN_SEPARATOR]))
                        .filter(|d| !d.is_empty() && *d != ".");
                    if let Some(v) = od.and_then(|d| Some((d, names(d)?))) {
                        all.insert(crate::lookupproof::fold(&format!("{}/", v.0)));
                        all.extend(
                            v.1.into_iter()
                                .map(|n| crate::lookupproof::fold(&format!("{}/{n}", v.0))),
                        );
                    }
                    std::sync::Arc::new(all)
                });
                log.shell_at = (log.files.len(), log.lookups.len());
            }
        }
    })
}

/// `lookup_again`, and what its answer depends on now, as `note_lookup`
/// records it (#1562). A lookup made again that finds the same may now
/// depend on more than when the run made it: a directory searched that
/// has appeared, an entry kpathsea now passes over (a dangling link put
/// next to where it looked). Its dependencies are watched from then on.
pub fn lookup_again_deps(l: &Lookup) -> (Option<String>, Vec<(String, StatSig)>) {
    let found = lookup_again(l);
    // A file in the output directory is found there before kpathsea is
    // asked (`lookup_again`): the answer stays while the directory holding
    // it lists the same entries and the file stays readable. (kpathsea,
    // asked to explain an answer none of its directories holds, says the
    // dependencies are not known, and every check after made all the
    // lookups again: lane speed-3, a first compile's `.aux`, `.toc`, `.out`
    // and `.nav`.)
    if let Some((f, dir)) = found
        .as_deref()
        .and_then(|f| Some((f, output_dir_answer(l, f)?)))
    {
        // (no proof: `lookupproof::note` keeps none for it)
        crate::lookupproof::note(
            &l.name,
            l.format,
            l.must_exist,
            Some(f),
            &Err("found in the output directory"),
            None,
        );
        let mut log = ReadLog::default();
        note_dep(&mut log, &dir);
        if !f.ends_with(&l.name) {
            // (`name.tex`, where the project has none)
            let there = Path::new(&l.name).parent().map(|d| d.to_string_lossy());
            note_dep(
                &mut log,
                there.as_deref().filter(|d| !d.is_empty()).unwrap_or("."),
            );
        }
        note_dep(&mut log, &format!("{DEP_READABLE}{f}"));
        // (taken after the lookup: the file must still be there, else
        // the signature stands for a state the lookup did not see)
        if log.dirs.last().is_none_or(|(_, s)| s.len != 1) {
            note_dep(&mut log, DEP_UNKNOWN);
        }
        return (found, log.dirs);
    }
    let deps = with_resolver(|r| {
        r.lookup_dirs(
            &l.name,
            l.format,
            l.must_exist,
            found.as_deref().map(Path::new),
        )
    });
    let od = output_directory();
    crate::lookupproof::note(
        &l.name,
        l.format,
        l.must_exist,
        found.as_deref(),
        &deps,
        od.as_deref(),
    );
    let mut log = ReadLog::default();
    note_lookup_dirs(&mut log, &l.name, deps, found.as_deref());
    (found, log.dirs)
}

/// Where an input `name` may be in the output directory `dir`, in the order
/// to try. pdfTeX with `-output-directory` tries the name as given only, so
/// `\input{fig}` misses the `fig.tex` the run wrote there. Where the
/// directory is the host's own ([`own_output_directory`]) the run stands for
/// the one pdflatex makes in the project's directory, where kpathsea's rule
/// for TeX input finds it: `fig.tex`, then `fig`. A `fig.tex` in the project
/// is the author's and comes first: the one in the output directory may be
/// left from a document that wrote it (`filecontents`) and no longer does.
fn output_dir_candidates(dir: &str, name: &str, format: Format) -> Vec<String> {
    let mut v = Vec::with_capacity(2);
    if format == Format::Tex && !name.ends_with(".tex") && own_output_directory().is_some() {
        let with = format!("{name}.tex");
        if !crate::os::name_path(&with).is_file() {
            v.push(format!("{dir}/{with}"));
        }
    }
    v.push(format!("{dir}/{name}"));
    v
}

/// openclose.c's `open_input` before it asks kpathsea: the file a relative
/// `name` has in `-output-directory`, if confinement lets the run read it.
pub fn in_output_directory(name: &str, format: Format) -> Option<String> {
    let dir = output_directory()?;
    if name.starts_with('/') {
        return None;
    }
    output_dir_candidates(&dir, name, format)
        .into_iter()
        .find(|p| crate::os::name_path(p).is_file() && confined_found_ok(name, p, format, false))
}

/// The directory holding `found`, where that is `lookup_again`'s answer for
/// `l` from `-output-directory` rather than the resolver's.
fn output_dir_answer(l: &Lookup, found: &str) -> Option<String> {
    let dir = output_directory()?;
    if l.name.starts_with('/')
        || !output_dir_candidates(&dir, &l.name, l.format)
            .iter()
            .any(|p| p == found)
    {
        return None;
    }
    let parent = Path::new(found)
        .parent()
        .map(|d| d.to_string_lossy().into_owned())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| ".".into());
    Some(parent)
}

/// Look `name` up again, exactly as the run did: `open_input` tries a
/// relative name in `-output-directory` before the resolver, and records a
/// lookup only when it is not there, so a lookup that now finds the file
/// there finds something else.
///
/// Confined, both answers pass `confined_found_ok` as the run's did
/// (`input_path`: a refused file in the output directory falls through to
/// the resolver), so the display-list writer never reads a font program or
/// an encoding a map line names outside the allowed roots (#2057), and a
/// check of the run's lookups finds what the run found.
pub fn lookup_again(l: &Lookup) -> Option<String> {
    if refused_name(&l.name, l.format) {
        return None;
    }
    if let Some(p) = in_output_directory(&l.name, l.format) {
        return Some(p);
    }
    let found = with_resolver(|r| match l.must_exist {
        // (a script that made nothing is not run again: `find_again`;
        // one that runs notes nothing the run noted)
        Some(m) => {
            let p = r.find_again(&l.name, l.format, m);
            let _ = r.missfont_notes();
            p
        }
        None => r.find(&l.name, l.format),
    });
    // (as `resolve_ex` names it: a name that is not UTF-8 keeps its bytes)
    found
        .map(|p| crate::os::path_name(&p).into_owned())
        .filter(|p| confined_found_ok(&l.name, p, l.format, true))
}

// ---- files in a checkpoint ---------------------------------------------------

/// The paths of the streams open for output.
struct OpenOutputs(Vec<String>);

impl FileVisit for OpenOutputs {
    fn alpha(&mut self, f: &mut AlphaFile) {
        self.0.extend(f.output_path().map(str::to_string));
    }
    fn byte(&mut self, f: &mut ByteFile) {
        self.0.extend(f.output_path().map(str::to_string));
    }
    fn word(&mut self, _f: &mut WordFile) {}
}

/// What the generated `Globals::visit_files` calls for each file global.
pub trait FileVisit {
    fn alpha(&mut self, f: &mut AlphaFile);
    fn byte(&mut self, f: &mut ByteFile);
    fn word(&mut self, f: &mut WordFile);
}

/// Where a file global's stream is, at a checkpoint.
#[derive(Clone, Debug, PartialEq)]
pub enum Stream {
    None,
    Stdin,
    /// The command line standing in for the terminal's first lines.
    Pre(Vec<Vec<u8>>, usize),
    /// Reading `path`; `offset` is the next byte the engine has not read.
    In {
        path: String,
        offset: u64,
    },
    /// Writing `path`, which holds `len` bytes; this stream's next byte
    /// goes at `at` (`len`, unless another stream truncated the file
    /// since, or the stream seeked). A checkpoint flushes every output
    /// stream before it records any (`Globals::capture_ext`), so that
    /// streams on the same file record the same `len`.
    Out {
        path: String,
        len: u64,
        at: u64,
    },
    /// The terminal (stdout, or the host's capture).
    Terminal,
}

/// A file global at a checkpoint: its Pascal state and its stream.
#[derive(Clone, Debug, PartialEq)]
pub struct FileSnap {
    pub buf: u64,
    pub line: Vec<u8>,
    pub pos: usize,
    pub have_line: bool,
    pub at_eof: bool,
    pub err: i32,
    pub stream: Stream,
}

/// An output stream's file length and position, after flushing it.
fn out_state<W: Write>(
    w: &mut BufWriter<W>,
    path: &str,
    position: impl FnOnce(&mut W) -> Option<u64>,
    metadata: impl FnOnce(&W) -> std::io::Result<std::fs::Metadata>,
) -> Result<(u64, u64), String> {
    w.flush().map_err(|e| format!("{path}: {e}"))?;
    let at = position(w.get_mut()).ok_or_else(|| format!("{path}: no position"))?;
    let len = match logical_len(path) {
        Some(n) => n,
        None => metadata(w.get_ref())
            .map(|m| m.len())
            .map_err(|e| format!("{path}: {e}"))?,
    };
    Ok((len, at))
}

fn in_offset<R: std::io::Seek>(r: &mut R, path: &Option<String>) -> Result<(String, u64), String> {
    let p = path
        .clone()
        .ok_or("an input file without a name cannot be checkpointed")?;
    let off = r.stream_position().map_err(|e| format!("{p}: {e}"))?;
    Ok((p, off))
}

pub use flashtex_runtime::trace::file_trace;

/// The length of `path` on disk now (`None`: no such file).
pub fn disk_len(path: &str) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

/// Open `path` for output again as a checkpoint recorded it: `len` bytes
/// long (what the file holds beyond is the abandoned run's), the next
/// byte at `at`. Idempotent for several streams on one file, which all
/// recorded the same `len`.
fn reopen_out(path: &str, len: u64, at: u64) -> Result<Tracked, String> {
    use std::io::Seek;
    file_trace(|| {
        format!(
            "reopen_out {path} len {len} at {at} disk {:?}",
            disk_len(path)
        )
    });
    // (the restore has just checked the file and kept its tail from `len`
    // on, `keep_tail`: its descriptor, with nothing asked or opened again)
    let kept = LOGICAL.with(|m| {
        let mut m = m.borrow_mut();
        let l = m.get_mut(&out_key(path))?;
        let k = l
            .keep
            .as_mut()
            .filter(|k| l.len == Some(len) && k.base == len)?;
        k.writer.take()
    });
    if let Some(mut f) = kept.filter(|_| at <= len) {
        f.seek(std::io::SeekFrom::Start(at))
            .map_err(|e| format!("{path}: {e}"))?;
        let mut t = Tracked::new(f, path);
        t.logical = true;
        return Ok(t);
    }
    // Never extend: the first `len` bytes must still be what the run
    // wrote (a file cut shorter since -- a failed run removes its PDF --
    // would come back zero-filled, issue #1294).
    let disk = disk_len(path).unwrap_or(0);
    if disk < len || at > len {
        return Err(format!(
            "{path} holds {disk} bytes, not the {len} of the checkpoint (at {at})"
        ));
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| format!("{path}: {e}"))?;
    // A file whose logical end is known keeps its bytes past it (see
    // `Logical`): its stream writes on from `at` and the cut comes later.
    // So does a longer one (its first `len` bytes are the checkpoint's),
    // its end blanked: cut now and written on, a reader could see the
    // length cut and then a hole.
    let mut logical = LOGICAL.with(|m| {
        m.borrow_mut()
            .get_mut(&out_key(path))
            .and_then(|l| l.len.as_mut())
            .map(|n| *n = len)
    });
    if logical.is_none() && disk > len {
        blank(path, disk.saturating_sub(BLANK_END).max(len), disk)
            .map_err(|e| format!("{path}: {e}"))?;
        // (a tail a pending restore keeps stays: closed since, the file was
        // cut, `cut_to_logical`, and its old bytes are all in memory;
        // `Globals::go_back`)
        LOGICAL.with(|m| {
            m.borrow_mut()
                .entry(out_key(path))
                .or_insert(Logical {
                    len: None,
                    keep: None,
                })
                .len = Some(len);
        });
        logical = Some(());
    }
    f.seek(std::io::SeekFrom::Start(at))
        .map_err(|e| format!("{path}: {e}"))?;
    stamp_output(path);
    let mut t = Tracked::new(f, path);
    t.logical = logical.is_some();
    Ok(t)
}

fn reopen_in(path: &str, offset: u64) -> Result<BufReader<SourceFile>, String> {
    use std::io::Seek;
    let f = File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let mut f = SourceFile::whole(f);
    if let Some((from, shift)) = read_as_of(path) {
        (f.from, f.shift) = (from, shift);
    }
    f.seek(std::io::SeekFrom::Start(offset))
        .map_err(|e| format!("{path}: {e}"))?;
    Ok(BufReader::new(f))
}

/// An input file, its offsets those of the text the run reads it as
/// ([`read_as`]).
struct SourceFile {
    f: File,
    from: u64,
    shift: i64,
}

impl SourceFile {
    fn whole(f: File) -> SourceFile {
        SourceFile {
            f,
            from: 0,
            shift: 0,
        }
    }
}

impl Read for SourceFile {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.f.read(b)
    }
}

impl std::io::Seek for SourceFile {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        use std::io::SeekFrom;
        let to = match to {
            SeekFrom::Start(n) => SeekFrom::Start(n.saturating_add_signed(self.shift)),
            other => other,
        };
        let at = self.f.seek(to)?.checked_add_signed(-self.shift);
        at.filter(|&n| n >= self.from).ok_or_else(|| {
            std::io::Error::other("the text here is not the one the run reads the file as")
        })
    }
}

thread_local! {
    /// [`read_as`]: the file (`out_key`), from which offset on, and how far
    /// on the disk's text is.
    static READ_AS: std::cell::RefCell<Option<(String, u64, i64)>> =
        const { std::cell::RefCell::new(None) };
}

/// Until told otherwise, a restored state reads `path` as a text of which
/// the file holds everything from `from` on, `shift` bytes further along: an
/// edit before `from` is left to a later pass (`Session::hold_back`). A
/// restore before `from` fails.
pub fn read_as(to: Option<(&str, u64, i64)>) {
    READ_AS.with(|r| *r.borrow_mut() = to.map(|(p, from, shift)| (out_key(p), from, shift)));
}

/// [`read_as`]'s `from` and `shift` for `path`.
pub fn read_as_of(path: &str) -> Option<(u64, i64)> {
    READ_AS.with(|r| {
        let r = r.borrow();
        let (_, from, shift) = r.as_ref().filter(|(p, ..)| *p == out_key(path))?;
        Some((*from, *shift))
    })
}

impl AlphaFile {
    /// This file at a checkpoint. Pipes cannot be checkpointed.
    pub fn snapshot(&mut self) -> Result<FileSnap, String> {
        if self.child.is_some() {
            return Err("a pipe is open (\\input|, \\openout|)".into());
        }
        let stream = if self.to_stdout {
            Stream::Terminal
        } else if let Some(w) = self.output.as_mut() {
            let path = self.path.clone().ok_or("an output file without a name")?;
            let (len, at) = out_state(w, &path, |s| s.position(), |s| s.metadata_of(&path))?;
            Stream::Out { path, len, at }
        } else {
            match self.input.as_mut() {
                None => Stream::None,
                Some(TextIn::Stdin) => Stream::Stdin,
                Some(TextIn::Pre(lines, i)) => Stream::Pre(lines.clone(), *i),
                Some(TextIn::File(r)) => {
                    let (path, offset) = in_offset(r, &self.path)?;
                    Stream::In { path, offset }
                }
                Some(TextIn::Pipe(_)) => return Err("a pipe is open (\\input|)".into()),
            }
        };
        Ok(FileSnap {
            buf: self.buf as u64,
            line: self.line.clone(),
            pos: self.pos,
            have_line: self.have_line,
            at_eof: false,
            err: self.err,
            stream,
        })
    }

    /// How long the file of this output stream is, its buffer written out
    /// (`flush_output`).
    pub(crate) fn output_len(&mut self) -> Option<u64> {
        self.flush_output();
        match self.snapshot().ok()?.stream {
            Stream::Out { len, .. } => Some(len),
            _ => None,
        }
    }

    /// The bytes `from..to` this output stream wrote, read back from its
    /// file (`None`: it has no file, or not those bytes).
    pub(crate) fn written(&mut self, from: u64, to: u64) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let Stream::Out { path, len, .. } = self.snapshot().ok()?.stream else {
            return None;
        };
        if to > len {
            return None;
        }
        let mut f = std::fs::File::open(path).ok()?;
        f.seek(SeekFrom::Start(from)).ok()?;
        let mut out = vec![0; to.checked_sub(from)? as usize];
        f.read_exact(&mut out).ok()?;
        Some(out)
    }

    /// Flush the output buffer (a checkpoint flushes every output stream
    /// before it records any, `Globals::capture_ext`). What it writes out
    /// a run from scratch still holds in its buffer: the file is ahead
    /// (`mark_ahead`).
    pub fn flush_output(&mut self) {
        if let Some(p) = self.pending_output() {
            mark_ahead(&p);
        }
        if let Some(w) = self.output.as_mut() {
            let _ = w.flush();
        }
    }

    /// The file of this output stream if its buffer holds output not
    /// written out yet.
    pub fn pending_output(&self) -> Option<String> {
        let w = self.output.as_ref()?;
        if w.buffer().is_empty() {
            return None;
        }
        self.path.clone()
    }

    /// Put this file back as `s` recorded it: an output file is cut back to
    /// its length then, an input file reopened at its offset. What the
    /// state left has not flushed yet is dropped: it is that state's
    /// output, and flushing it now would write it into the file restored
    /// by then (by another stream on it, or the old run's put back).
    pub fn restore(&mut self, s: &FileSnap) -> Result<(), String> {
        if let Some(w) = self.output.take() {
            let _ = w.into_parts();
            if let Some(p) = &self.path {
                unmark_ahead(p);
            }
        }
        PasFile::close(self);
        let mut f = AlphaFile {
            buf: s.buf as u8,
            line: s.line.clone(),
            pos: s.pos,
            have_line: s.have_line,
            err: s.err,
            ..AlphaFile::default()
        };
        match &s.stream {
            Stream::None => {}
            Stream::Terminal => f.to_stdout = true,
            Stream::Stdin => f.input = Some(TextIn::Stdin),
            Stream::Pre(lines, i) => f.input = Some(TextIn::Pre(lines.clone(), *i)),
            Stream::In { path, offset } => {
                f.input = Some(TextIn::File(reopen_in(path, *offset)?));
                f.path = Some(path.clone());
            }
            Stream::Out { path, len, at } => {
                f.output = Some(reopen_out(path, *len, *at)?.stdio_text());
                f.path = Some(path.clone());
                // (the record does not say whether its buffer held output)
                mark_ahead(path);
            }
        }
        *self = f;
        Ok(())
    }
}

impl ByteFile {
    pub fn snapshot(&mut self) -> Result<FileSnap, String> {
        let stream = if let Some(w) = self.output.as_mut() {
            let path = self.path.clone().ok_or("an output file without a name")?;
            let (len, at) = out_state(
                w,
                &path,
                |f| {
                    use std::io::Seek;
                    f.stream_position().ok()
                },
                |f| f.metadata_of(&path),
            )?;
            Stream::Out { path, len, at }
        } else if let Some(r) = self.input.as_mut() {
            let (path, offset) = in_offset(r, &self.path)?;
            Stream::In { path, offset }
        } else {
            Stream::None
        };
        Ok(FileSnap {
            buf: self.buf as u32 as u64,
            line: vec![],
            pos: 0,
            have_line: false,
            at_eof: self.at_eof,
            err: self.err,
            stream,
        })
    }

    /// Flush the output buffer (see `AlphaFile::flush_output`).
    pub fn flush_output(&mut self) {
        if let Some(p) = self.pending_output() {
            mark_ahead(&p);
        }
        if let Some(w) = self.output.as_mut() {
            let _ = w.flush();
        }
    }

    /// See `AlphaFile::pending_output`.
    pub fn pending_output(&self) -> Option<String> {
        let w = self.output.as_ref()?;
        if w.buffer().is_empty() {
            return None;
        }
        self.path.clone()
    }

    pub fn restore(&mut self, s: &FileSnap) -> Result<(), String> {
        if let Some(w) = self.output.take() {
            let _ = w.into_parts();
            if let Some(p) = &self.path {
                unmark_ahead(p);
            }
        }
        PasFile::close(self);
        let mut f = ByteFile {
            buf: s.buf as u32 as i32,
            at_eof: s.at_eof,
            err: s.err,
            ..ByteFile::default()
        };
        match &s.stream {
            Stream::None => {}
            Stream::In { path, offset } => {
                f.input = Some(BufReader::new(InFile::Disk(
                    reopen_in(path, *offset)?.into_inner().f,
                )));
                f.path = Some(path.clone());
            }
            Stream::Out { path, len, at } => {
                f.output = Some(reopen_out(path, *len, *at)?.stdio());
                f.path = Some(path.clone());
                mark_ahead(path);
            }
            other => return Err(format!("a binary file cannot be {other:?}")),
        }
        *self = f;
        Ok(())
    }
}

impl WordFile {
    pub fn snapshot(&mut self) -> Result<FileSnap, String> {
        if self.output.is_some() || self.input.is_some() {
            return Err("the format file is open".into());
        }
        Ok(FileSnap {
            buf: self.buf.to_bits(),
            line: vec![],
            pos: 0,
            have_line: false,
            at_eof: self.at_eof,
            err: self.err,
            stream: Stream::None,
        })
    }

    pub fn restore(&mut self, s: &FileSnap) -> Result<(), String> {
        PasFile::close(self);
        *self = WordFile {
            buf: memory_word::from_bits(s.buf),
            at_eof: s.at_eof,
            err: s.err,
            ..WordFile::default()
        };
        Ok(())
    }
}

impl crate::persist::Codec for Stream {
    fn enc(&self, w: &mut Vec<u8>) {
        match self {
            Stream::None => w.push(0),
            Stream::Stdin => w.push(1),
            Stream::Pre(l, i) => {
                w.push(2);
                l.enc(w);
                i.enc(w);
            }
            Stream::In { path, offset } => {
                w.push(3);
                path.enc(w);
                offset.enc(w);
            }
            Stream::Out { path, len, at } => {
                w.push(4);
                path.enc(w);
                len.enc(w);
                at.enc(w);
            }
            Stream::Terminal => w.push(5),
        }
    }
    fn dec(r: &mut crate::persist::Reader) -> Result<Self, String> {
        use crate::persist::Codec;
        Ok(match r.take(1)?[0] {
            0 => Stream::None,
            1 => Stream::Stdin,
            2 => Stream::Pre(Codec::dec(r)?, Codec::dec(r)?),
            3 => Stream::In {
                path: Codec::dec(r)?,
                offset: Codec::dec(r)?,
            },
            4 => Stream::Out {
                path: Codec::dec(r)?,
                len: Codec::dec(r)?,
                at: Codec::dec(r)?,
            },
            5 => Stream::Terminal,
            t => return Err(format!("bad stream tag {t}")),
        })
    }
}

crate::codec_struct!(FileSnap {
    buf,
    line,
    pos,
    have_line,
    at_eof,
    err,
    stream
});

#[cfg(test)]
#[path = "system_output_tests.rs"]
mod output_restore_tests;

#[cfg(test)]
#[path = "system_rewritten_tests.rs"]
mod rewritten_at_tests;

#[cfg(test)]
#[path = "system_scene_tests.rs"]
mod scene_tests;

/// The two places where web2c's behaviour depends on the OS (texmfmp.c's
/// `QUOTE`, kpathsea's `xbasename`), on each OS the test runs on.
#[cfg(test)]
mod os_dependent_tests {
    use super::*;

    #[test]
    fn program_name_from_argv0_per_os() {
        assert_eq!(program_name_from_argv0("/usr/bin/pdflatex"), "pdflatex");
        assert_eq!(program_name_from_argv0("pdftex.exe"), "pdftex");
        assert_eq!(program_name_from_argv0("/x/flashtex-initex"), "pdftex");
        if cfg!(windows) {
            assert_eq!(
                program_name_from_argv0(r"C:\tl\bin\pdflatex.exe"),
                "pdflatex"
            );
            assert_eq!(program_name_from_argv0(r"D:pdftex.EXE"), "pdftex");
            assert_eq!(program_name_from_argv0(r"C:\b\flashtex-host.exe"), "pdftex");
        }
    }

    #[test]
    fn restricted_shell_quoting_per_os() {
        let allowed = vec!["kpsewhich".to_string()];
        let cmd = br#"kpsewhich --format="other text files" config"#;
        let (r, q) = shell_cmd_is_allowed(cmd, &allowed);
        assert_eq!(r, 2);
        // texmfmp.c's own comment gives both forms.
        let want: &[u8] = if cfg!(windows) {
            br#"kpsewhich "--format"="other text files" "config""#
        } else {
            br#"kpsewhich '--format=''other text files' 'config'"#
        };
        assert_eq!(q, want, "{}", String::from_utf8_lossy(&q));
        assert_eq!(shell_cmd_is_allowed(b"kpsewhich 'x'", &allowed).0, -1);
        assert_eq!(shell_cmd_is_allowed(b"rm -rf x", &allowed).0, 0);
    }

    #[test]
    fn runpopen_turns_single_quotes_into_double_on_win32() {
        assert_eq!(crate::os::POPEN_QUOTES_TO_DOUBLE, cfg!(windows));
        let cmd = "kpsewhich 'a b' x";
        assert_eq!(popen_command(cmd, true), r#"kpsewhich "a b" x"#);
        assert_eq!(popen_command(cmd, false), cmd);
        // So `\input|"kpsewhich 'a b'"` passes the restricted check on
        // WIN32, where elsewhere its `'` is a quotation error.
        let allowed = vec!["kpsewhich".to_string()];
        let check = |win32| shell_cmd_is_allowed(popen_command(cmd, win32).as_bytes(), &allowed).0;
        assert_eq!(check(true), 2);
        assert_eq!(check(false), -1);
    }

    /// A pipe's command as cmd.exe runs it, after `runpopen`'s rewrite.
    #[cfg(windows)]
    #[test]
    fn runpopen_command_through_cmd_exe() {
        let cmd = popen_command("echo 'a b'", crate::os::POPEN_QUOTES_TO_DOUBLE);
        let out = shell_command(cmd.as_bytes()).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), r#""a b""#);
    }

    /// The restricted shell escape's quoting as cmd.exe passes it on: a
    /// program (here `where.exe`, as it would be `kpsewhich.exe`) gets each
    /// argument with the added quotes removed.
    #[cfg(windows)]
    #[test]
    fn restricted_quoting_through_cmd_exe() {
        let allowed = vec!["where".to_string()];
        let (r, q) = shell_cmd_is_allowed(b"where cmd.exe", &allowed);
        assert_eq!(r, 2);
        assert_eq!(q, br#"where "cmd.exe""#);
        let out = shell_command(&q).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let found = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        assert!(found.contains(r"\system32\cmd.exe"), "{found}");
    }

    /// docs/dev/engine-windows.md's caveat, as TeX Live has it: cmd.exe expands
    /// `%VAR%` even inside the `"..."` the restricted quoting adds.
    #[cfg(windows)]
    #[test]
    fn cmd_exe_expands_percent_variables_inside_quotes() {
        let allowed = vec!["echo".to_string()];
        let (r, q) = shell_cmd_is_allowed(br#"echo "%OS%""#, &allowed);
        assert_eq!(r, 2);
        assert_eq!(q, br#"echo "%OS%""#);
        let out = shell_command(&q).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim_end(),
            r#""Windows_NT""#
        );
    }
}

#[cfg(test)]
mod confined_read_tests {
    use super::confined_name_ok;

    /// `FLASHTEX_CONFINE_ROOTS` is unescaped root by root (#2026 review).
    #[test]
    fn confine_root_lists_are_unescaped() {
        use super::confine_root_list;
        // `~/Downloads/:paper` is one root (escaped), never `~/Downloads`
        assert_eq!(
            confine_root_list("/u/Downloads/%3Apaper:/tl"),
            vec!["/u/Downloads/:paper", "/tl"]
        );
        assert_eq!(confine_root_list("/a%253Ab:/c%25d"), vec!["/a%3Ab", "/c%d"]);
        assert_eq!(confine_root_list("/odd%:/odd%4"), vec!["/odd%", "/odd%4"]);
        // the negative control: joined unescaped, the name splits, and the
        // part that is not absolute is dropped (the folder above stays)
        assert_eq!(
            confine_root_list("/u/Downloads/:paper"),
            vec!["/u/Downloads/"]
        );
        assert_eq!(confine_root_list("rel:/abs"), vec!["/abs"]);
    }

    /// The names a Live Share guest could use to read the host's files are
    /// refused; ordinary project and TeX tree names are not.
    #[test]
    fn confined_names() {
        for bad in [
            "/etc/hosts",
            "/etc/hosts.tex",
            "~/.ssh/id_rsa",
            "~alice/notes.tex",
            "$HOME/secret.tex",
            "../secret.tex",
            "chapters/../../x.tex",
            "a\\..\\b.tex",
            "\"/etc/hosts\"",
        ] {
            assert!(!confined_name_ok(bad), "{bad}");
        }
        for ok in [
            "main.tex",
            "chapters/one.tex",
            "article.cls",
            "figures/a.pdf",
            "./local.sty",
            "a..b.tex",
        ] {
            assert!(confined_name_ok(ok), "{ok}");
        }
    }

    /// What was found must resolve, through every link, into an allowed
    /// root; a link-free absolute hit (a TeX tree file) is fine.
    #[cfg(unix)]
    #[test]
    fn confined_paths() {
        use super::confined_path_ok;
        let base = std::env::temp_dir().join(format!("flashtex-confine-{}", std::process::id()));
        let project = base.join("project");
        let outside = base.join("outside");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(project.join("main.tex"), "x").unwrap();
        std::fs::write(outside.join("secret.tex"), "s").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.tex"), project.join("evil.tex")).unwrap();
        std::os::unix::fs::symlink("../outside", project.join("linked")).unwrap();
        let roots = vec![std::fs::canonicalize(&project).unwrap()];
        assert!(confined_path_ok(&project.join("main.tex"), &roots, false));
        assert!(
            !confined_path_ok(&project.join("evil.tex"), &roots, true),
            "a link to a file outside"
        );
        assert!(
            !confined_path_ok(&project.join("linked/secret.tex"), &roots, true),
            "a relative link to a folder outside"
        );
        let real_outside = std::fs::canonicalize(outside.join("secret.tex")).unwrap();
        assert!(
            confined_path_ok(&real_outside, &roots, true),
            "a link-free search hit is a tree file"
        );
        assert!(
            !confined_path_ok(&real_outside, &roots, false),
            "but never one from the output-directory shortcut"
        );
        assert!(!confined_path_ok(
            &project.join("missing.tex"),
            &roots,
            true
        ));
        std::fs::remove_dir_all(&base).unwrap();
    }
}

#[cfg(all(test, feature = "makeindex", unix))]
mod tool_inputs_tests {
    use super::*;

    /// Whether a kept makeindex run's inputs changed is asked at every
    /// keystroke, more than once: with nothing changed it resolves no real
    /// path, however many files the run opened. A file that did change
    /// counts, unless the run had opened it for output before the command,
    /// under that name or another.
    #[test]
    fn unchanged_inputs_resolve_no_paths() {
        let d = std::env::temp_dir().join(format!("ftx-tool-in-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("real")).unwrap();
        std::os::unix::fs::symlink(d.join("real"), d.join("link")).unwrap();
        let name = |f: &str| d.join(f).to_str().unwrap().to_string();
        let idx = name("real/a.idx");
        std::fs::write(&idx, "\\indexentry{a}{1}\n").unwrap();
        let memo = ToolMemo {
            reads: vec![(idx.clone(), tool_read_hash(&idx).unwrap())],
            access: vec![(idx.clone(), true)],
            ..ToolMemo::default()
        };
        let opened = |names: &[String]| OPENS.with(|o| *o.borrow_mut() = names.to_vec());
        let ask = |opens: usize| {
            PLACE_KEYS.with(|n| n.set(0));
            let why = tool_inputs_changed(&memo, opens);
            (why.is_some(), PLACE_KEYS.with(|n| n.get()))
        };
        let others: Vec<String> = (0..50).map(|i| name(&format!("real/{i}.aux"))).collect();
        opened(&others);
        assert_eq!(ask(50), (false, 0), "nothing changed");
        std::fs::write(&idx, "\\indexentry{b}{1}\n").unwrap();
        assert!(ask(50).0, "changed by someone else");
        let mut own = others.clone();
        own.push(idx.clone());
        opened(&own);
        assert_eq!(ask(51), (false, 0), "the run's own file");
        assert!(ask(50).0, "opened only after the command");
        *own.last_mut().unwrap() = name("link/a.idx");
        opened(&own);
        assert!(!ask(51).0, "the run's own file, under another name");
        opened(&[]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod statsig_tests {
    use super::*;

    /// A signature taken within the time granularity of the file's
    /// modification or change time equals none, not even itself; an older
    /// one equals its twin. (Putting the modification time back moves the
    /// change time, so that signature is racy until the change time is old
    /// too; flashtex-runtime's `statsig` tests cover the window on each
    /// time, a time far ahead, and a rewrite with the time put back.)
    #[test]
    fn racy_signatures_equal_nothing() {
        let d = std::env::temp_dir().join(format!("flashtex-statsig-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("f.tex");
        std::fs::write(&f, "abc").unwrap();
        let p = f.to_str().unwrap();
        let fresh = StatSig::of(p).unwrap();
        assert!(fresh.racy);
        assert!(fresh != fresh, "a racy signature equals itself");
        assert!(fresh.same_fields(&fresh));
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let a = StatSig::of(p).unwrap();
        assert!(a.racy || a.ctime_ns == 0, "the change time has just moved");
        let a = StatSig::of_within(p, 0).unwrap();
        let b = StatSig::of_within(p, 0).unwrap();
        assert!(!a.racy && a == b);
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod output_subdir_tests {
    use super::output_subdir;
    use std::path::PathBuf;

    #[test]
    fn the_picture_an_epstopdf_command_reads() {
        for (cmd, want) in [
            // (restricted: re-quoted by `shell_cmd_is_allowed`)
            (
                "repstopdf '--outfile=a-eps-converted-to.pdf' 'my a.eps'",
                Some("my a.eps"),
            ),
            ("epstopdf --outfile=a.pdf a.eps", Some("a.eps")),
            ("epstopdf --outfile=\"a.pdf\" \"f/a.eps\" ", Some("f/a.eps")),
            ("epstopdf --version", None),
            ("makeindex a.idx", None),
        ] {
            assert_eq!(super::epstopdf_input(cmd), want, "{cmd}");
        }
    }

    /// Only a directory part that stays below the output directory.
    #[test]
    fn only_subdirectories_below_the_output_directory() {
        let d = |s: &str| Some(PathBuf::from(s));
        assert_eq!(output_subdir("/o", "chapters/one.aux"), d("/o/chapters"));
        assert_eq!(output_subdir("/o", "a/b/c.aux"), d("/o/a/b"));
        assert_eq!(output_subdir("/o", "./a/c.aux"), d("/o/./a"));
        for name in [
            "one.aux",
            "./one.aux",
            "../one.aux",
            "a/../../x.aux",
            "/abs/x.aux",
            "",
        ] {
            assert_eq!(output_subdir("/o", name), None, "{name}");
        }
    }
}

#[cfg(test)]
mod reopen_tests {
    use super::*;
    use std::io::Seek;

    /// Two streams a restore reopens on one file whose tail it kept: each
    /// writes from its own place (only one takes `keep_tail`'s descriptor),
    /// and an abandon has the old bytes back.
    #[test]
    fn streams_reopened_on_a_kept_file_keep_their_own_places() {
        let d = std::env::temp_dir().join(format!("flashtex-reopen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a.aux").to_string_lossy().into_owned();
        std::fs::write(&p, b"0123456789").unwrap();
        stamp_output(&p);
        keep_tail(&p, 4).unwrap();
        let mut a = reopen_out(&p, 4, 4).unwrap();
        let mut b = reopen_out(&p, 4, 1).unwrap();
        a.write_all(b"ab").unwrap();
        b.write_all(b"X").unwrap();
        a.write_all(b"c").unwrap();
        assert_eq!(a.stream_position().unwrap(), 7);
        assert_eq!(b.stream_position().unwrap(), 2);
        assert_eq!(&read_logical(&p).unwrap(), b"0X23abc");
        assert_eq!(kept_tail(&p, 4, 0).unwrap(), b"456789");
        assert!(put_back_kept(&p, 4).unwrap());
        assert_eq!(std::fs::read(&p).unwrap(), b"0X23456789");
        assert!(reopen_out(&p, 11, 11).is_err(), "a file is never extended");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A run that goes back to a checkpoint of its own reopens a file it has
    /// closed since (`Globals::go_back`): an abandon still has the old bytes.
    #[test]
    fn a_file_closed_and_reopened_keeps_the_old_tail() {
        let d = std::env::temp_dir().join(format!("flashtex-reopen-2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a.aux").to_string_lossy().into_owned();
        std::fs::write(&p, b"0123456789").unwrap();
        stamp_output(&p);
        keep_tail(&p, 4).unwrap();
        let mut a = reopen_out(&p, 4, 4).unwrap();
        a.write_all(b"abcd").unwrap();
        drop(a);
        cut_to_logical(&p);
        assert_eq!(std::fs::read(&p).unwrap(), b"0123abcd");
        let mut a = reopen_out(&p, 6, 6).unwrap();
        a.write_all(b"Z").unwrap();
        drop(a);
        assert_eq!(&read_logical(&p).unwrap(), b"0123abZ");
        assert_eq!(kept_tail(&p, 4, 0).unwrap(), b"456789");
        assert!(put_back_kept(&p, 4).unwrap());
        assert_eq!(std::fs::read(&p).unwrap(), b"0123456789");
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod known_content_tests {
    use super::*;

    /// The host's copy stands for the file while the file is the one it
    /// wrote, and not once anything else has written it.
    #[test]
    fn the_hosts_copy_stands_while_the_file_is_unchanged() {
        let d = std::env::temp_dir().join(format!("flashtex-known-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("known-main.tex");
        let path = p.to_string_lossy().into_owned();
        std::fs::write(&p, b"abc\n").unwrap();
        let data = std::sync::Arc::new(b"abc\n".to_vec());
        note_known_content(&p, Some((StatSig::of(&path).unwrap(), data.clone())));
        let got = known_content(&path).expect("the copy");
        assert!(std::sync::Arc::ptr_eq(&got, &data));
        // another program writes it (another length)
        std::fs::write(&p, b"abcd\n").unwrap();
        assert!(known_content(&path).is_none());
        note_known_content(&p, None);
        assert!(known_content(&path).is_none());
        // a file of the same name elsewhere is another file
        std::fs::create_dir_all(d.join("sub")).unwrap();
        let q = d.join("sub").join("known-main.tex");
        std::fs::write(&q, b"abc\n").unwrap();
        std::fs::write(&p, b"abc\n").unwrap();
        note_known_content(&p, Some((StatSig::of(&path).unwrap(), data.clone())));
        assert!(known_content(&q.to_string_lossy()).is_none());
        // the next compile does not trust it
        clear_known_content();
        assert!(known_content(&path).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod scratch_tests {
    use super::*;

    /// A user file the run read under another letter case than it has on
    /// disk (`\InputIfFileExists{Chapter}` for `chapter.tex`: kpathsea on
    /// APFS returns `./Chapter.tex`) is not a command's scratch file once
    /// it is deleted (#2654's review): its deletion is a change.
    #[test]
    fn a_file_listed_under_another_case_is_not_scratch() {
        let log = ReadLog {
            shell_before: Some(std::sync::Arc::new(
                ["chapter.tex".to_string()].into_iter().collect(),
            )),
            shell_at: (0, 0),
            ..Default::default()
        };
        // (no such file in the test's working directory, in any case)
        assert!(!log.scratch("./Chapter.tex"));
        // a name the listing did not have is scratch once gone
        assert!(log.scratch("./tool-scratch-x-review-3.tex"));
    }

    /// A file found before the run's first command is not that command's
    /// scratch file, whatever the listing says.
    #[test]
    fn a_file_found_before_the_first_command_is_not_scratch() {
        let mut log = ReadLog {
            shell_before: Some(std::sync::Arc::new(Default::default())),
            ..Default::default()
        };
        log.push_lookup(Lookup {
            name: "early-x-review-3".into(),
            format: Format::Tex,
            must_exist: None,
            found: Some("./early-x-review-3.tex".into()),
        });
        log.shell_at = (0, 1);
        assert!(!log.scratch("./early-x-review-3.tex"));
        log.shell_at = (0, 0);
        assert!(log.scratch("./early-x-review-3.tex"));
    }
}

#[cfg(test)]
mod recorder_tests {
    use super::*;

    /// A TFM loaded without `-recorder` does not use up the `texfonts.map`
    /// lines; the first `-recorder` run lists them once (#2083's review).
    #[test]
    fn fontmaps_wait_for_a_recorder_run() {
        let listed = AtomicBool::new(false);
        assert!(!fontmaps_due(&listed, false));
        assert!(!fontmaps_due(&listed, false));
        assert!(fontmaps_due(&listed, true));
        assert!(!fontmaps_due(&listed, true));
        assert!(!fontmaps_due(&listed, false));
    }
}
