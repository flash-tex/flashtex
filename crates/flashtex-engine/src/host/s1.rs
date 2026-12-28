//! S₁: a persisted body checkpoint at the last viewed page (lane COLD-OPEN).
//!
//! Reopening a known document at page V ran the body from S₀ (§5.1) to V
//! first: about 25 s at page ~883 of *Infinite Descent ×2*. S₁ is the page
//! checkpoint just before the last viewport, persisted after a compile has
//! settled, so that a reopen opens S₀, puts S₁'s state on top of it and
//! ships page V at once.
//!
//! **What it holds.** A file like S₀'s ([`super::S0Image`]'s layout): a
//! header and the word space's chunks that differ from S₀'s file at S₁
//! (all of the scalar region always: opening S₀ sets scalars), written over
//! S₀'s through the write barrier, so that S₀ stays restorable and S₁'s undo
//! log is S₀'s pre-images. The header: the tag of the S₀ it extends
//! ([`key_tag`]), S₁'s [`Key`] over the reads between S₀ and S₁ (files with
//! their content hashes, the prefixes of the input files open at S₁, the
//! lookups and their directories), the host record, the output files open
//! there (their first bytes, the PDF's by length and hash: it is too large
//! to copy, and the reopen verifies the PDF on disk and truncates it), the
//! name of the font map's table (a file of its own, [`map_path`]), the
//! terminal, the diagnostics notes, the output opens, the journal's entries
//! between S₀ and S₁, the frames of the pages before it, and the display
//! list's side table by place (file, line, column), which a new process
//! names afresh.
//!
//! **Why it is what a full run reaches.** As for S₀: S₁ is a checkpoint like
//! any other, and the run from S₀ to it read only what its key and S₀'s
//! say, which a reopen checks; the engine is deterministic. It is taken only
//! after the `.aux` read, before any external effect, with no L5 patch, from
//! a complete run whose `.aux` is the one it read (`incr::Session::prepare_s1`
//! says why not otherwise). The reopened session's history before S₁ (the
//! read-set, the line journal, the page checkpoints between S₀ and S₁) is not
//! in the process: `incr::Session` runs a compile whose restart point is S₀
//! with nothing kept, and fills the pages before S₁ from S₀ in the
//! background, converging with S₁'s run like any other run.
//!
//! **The ladder.** An idle save also stores rungs: page checkpoints spread
//! over the document ([`ladder_spacing`]), each over the one before
//! ([`RUNG_MAGIC`]). A reopen loads them all, in page order, as the old run's
//! page checkpoints, and goes on from the last; an edit restarts at the rung
//! before it. Where the pages kept beside them (`super::pages`) are shown and
//! the document has [`LADDER_FILLS_BELOW`] pages or more, no fill runs for the
//! whole session.

use super::{hash_prefix, Key, S0Image, Scratch, MAGIC as S0_MAGIC, S0_PAGE};
use crate::arena::{CheckpointId, CHUNK_BYTES};
use crate::checkpoint::ExtRecord;
use crate::generated::Globals;
use crate::os::MappedFile;
use crate::pdftex::fmtable::FmTable;
use crate::persist::{Codec, Reader};
use crate::system::{self, FileRead, ReadLog, StatSig, Stream};
use std::collections::HashMap;
use std::sync::Mutex;

/// v1: the first; v2: the configuration (#2058); v3: the S₀ file's content
/// by hash (`Head::s0_data`); v4: the records hold the error count
/// (`ExtRecord::errors`); v5: and the warning count
/// (`ExtRecord::warnings`); v6 (lane REOPEN-2): the chunks back to back
/// (`S0Image::dense`), and the font map's parsed table out of the header,
/// in a file of its own named by its hash ([`map_path`]), which the magic
/// is followed by; v7: the side table's entries the same as at S₀ by place
/// too (S₀ v16 holds them, `displaylist::SidePlaces`); v8 (lane fuzz-4): the
/// forms its writer had emitted (`Head::forms`); v9: the records hold the
/// length of the used-character journal (`ExtRecord::marks`); v10: sealed
/// (`persist::Sealed`); v11: the fonts' numbers as in S₀ v19.
pub const MAGIC: &[u8] = b"flashtex S1 v11";

/// Lane REOPEN: a ladder's rung stored over the rung before it: the chunks
/// that differ from that rung's, and its header as a difference from that
/// rung's header ([`delta`]). After the magic: the rung before's page count
/// (`File::base`), the font map's hash (as [`MAGIC`]'s), the header's hash,
/// the difference; then the chunk lists, as an S₁ file's (v2: dense; v3:
/// the header as S₁ v8's; v4: as v9's; v5: as v10's; v6: as
/// v11's).
pub const RUNG_MAGIC: &[u8] = b"flashtex S1 rung v6";

/// One step of a header stored as a difference ([`delta`]): copy `len`
/// bytes from `off` in the header before (`lit` empty), or put `lit`.
pub type DeltaOp = (u64, u64, Vec<u8>);

/// `new` as copies from `base` and literal bytes: blocks of `base` found in
/// `new` by a rolling hash, each extended both ways as far as the bytes
/// agree.
pub fn delta(base: &[u8], new: &[u8]) -> Vec<DeltaOp> {
    delta_unless(base, new, &|| false).expect("nothing stops it")
}

/// [`delta`], or `None` once `stop` holds: headers of 8-12 MB take some
/// 20 ms, and a key must not wait for them.
fn delta_unless(base: &[u8], new: &[u8], stop: &dyn Fn() -> bool) -> Option<Vec<DeltaOp>> {
    // (between two looks at `stop`)
    const LOOK: usize = 1 << 16;
    const B: usize = 64;
    const K: u64 = 0x100000001b3;
    let mut ops: Vec<DeltaOp> = vec![];
    if base.len() < B || new.len() < B {
        return Some(vec![(0, 0, new.to_vec())]);
    }
    let hash = |w: &[u8]| {
        w.iter()
            .fold(0u64, |h, &b| h.wrapping_mul(K).wrapping_add(b as u64 + 1))
    };
    let pow = (1..B).fold(1u64, |p, _| p.wrapping_mul(K));
    let mut at: HashMap<u64, usize> = HashMap::new();
    for o in (0..=base.len() - B).step_by(B) {
        if o % LOOK == 0 && stop() {
            return None;
        }
        at.entry(hash(&base[o..o + B])).or_insert(o);
    }
    let (mut i, mut lit) = (0usize, 0usize);
    let mut h = hash(&new[..B]);
    let mut look = 0;
    while i + B <= new.len() {
        if i >= look {
            if stop() {
                return None;
            }
            look = i + LOOK;
        }
        if let Some(&o0) = at.get(&h).filter(|&&o| base[o..o + B] == new[i..i + B]) {
            let (mut o, mut j, mut m) = (o0, i, B);
            while o + m < base.len() && j + m < new.len() && base[o + m] == new[j + m] {
                m += 1;
            }
            while j > lit && o > 0 && base[o - 1] == new[j - 1] {
                o -= 1;
                j -= 1;
                m += 1;
            }
            if j > lit {
                ops.push((0, 0, new[lit..j].to_vec()));
            }
            ops.push((o as u64, m as u64, vec![]));
            i = j + m;
            lit = i;
            if i + B <= new.len() {
                h = hash(&new[i..i + B]);
            }
            continue;
        }
        if i + B < new.len() {
            h = h
                .wrapping_sub((new[i] as u64 + 1).wrapping_mul(pow))
                .wrapping_mul(K)
                .wrapping_add(new[i + B] as u64 + 1);
        }
        i += 1;
    }
    if lit < new.len() {
        ops.push((0, 0, new[lit..].to_vec()));
    }
    Some(ops)
}

/// The bytes [`delta`]'s steps make over `base`.
pub fn undelta(base: &[u8], ops: &[DeltaOp]) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    for (off, len, lit) in ops {
        if lit.is_empty() {
            let (a, n) = (*off as usize, *len as usize);
            out.extend_from_slice(
                base.get(a..a.checked_add(n).ok_or("a bad header difference")?)
                    .ok_or("a header difference outside the header before")?,
            );
        } else {
            out.extend_from_slice(lit);
        }
    }
    Ok(out)
}

/// A ladder's rung before the one being taken (`prepare_with_head`): its
/// checkpoint, its pages and its header as encoded.
pub struct RungBase<'a> {
    pub id: CheckpointId,
    pub pages: usize,
    pub head: &'a [u8],
    /// Lane REOPEN-2: the side table is stored as the entries that differ
    /// from that rung's (`Head::side_over`), which this process's arena
    /// gives as that rung's file holds them: not for a rung another
    /// process stored (a reopen's), whose table it took with its own S₀,
    /// where an entry the same as S₀'s there is blank (`prepare`).
    pub side_over: bool,
}

/// Lane REOPEN-2: the font map's parsed table (`mapfile::State::fms`) as
/// an S₁ or a rung leaves it out of its header: 8.3 MB of an arXiv paper's
/// 9 MB header, the same in every save. Its compact form
/// (`FmTable::encode_compact`) is stored once, in a file named by its hash
/// beside S₁'s ([`map_path`]); the header names the hash (`[0, 0]`: an
/// empty table, no file).
pub struct MapTable {
    pub hash: [u64; 2],
    table: FmTable,
}

impl MapTable {
    /// (its hash takes 8-11 ms, for the first save alone: every rung has the
    /// same table, and so do most saves. Another thread computes it, so that
    /// a save told to `stop` ends at once; what it found is there for the
    /// next)
    fn of(table: FmTable, stop: &dyn Fn() -> bool) -> Result<MapTable, String> {
        static LAST: Mutex<Option<(FmTable, [u64; 2])>> = Mutex::new(None);
        fn known(table: &FmTable) -> Option<[u64; 2]> {
            let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            let (t, hash) = last.as_ref()?;
            t.shares_all(table).then_some(*hash)
        }
        fn compute(table: FmTable) -> [u64; 2] {
            let mut bytes = vec![];
            table.encode_compact(&mut bytes);
            let hash = crate::persist::hash128(&bytes);
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((table, hash));
            hash
        }
        if table.is_empty() {
            return Ok(MapTable {
                hash: [0, 0],
                table,
            });
        }
        if let Some(hash) = known(&table) {
            return Ok(MapTable { hash, table });
        }
        let t = table.clone();
        let worker = std::thread::Builder::new()
            .name("map-hash".into())
            .spawn(move || {
                crate::sched::set(crate::sched::Work::Fill);
                compute(t)
            });
        let Ok(worker) = worker else {
            let hash = compute(table.clone());
            return Ok(MapTable { hash, table });
        };
        while !worker.is_finished() {
            if stop() {
                return Err(GAVE_WAY.into());
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        let hash = worker.join().map_err(|_| "hashing the font map failed")?;
        Ok(MapTable { hash, table })
    }

    /// The file's bytes after its header.
    fn encoded(&self) -> Vec<u8> {
        let mut bytes = vec![];
        self.table.encode_compact(&mut bytes);
        bytes
    }
}

const MAP_MAGIC: &[u8] = b"flashtex S1 map v1";

/// The file of the font map table `hash` beside S₁'s at `s1`
/// (`HASH.s1mXXXXXXXXXXXXXXXX`, the hash's first word: part of the
/// document's entry in the cache, `s0cache`).
pub fn map_path(s1: &std::path::Path, hash: [u64; 2]) -> std::path::PathBuf {
    s1.with_extension(format!("s1m{:016x}", hash[0]))
}

/// Whether the map file at `p` holds the table `hash` (its header says so;
/// a reopen checks the bytes).
pub fn map_stored(p: &std::path::Path, hash: [u64; 2]) -> bool {
    use std::io::Read as _;
    let mut want = vec![];
    MAP_MAGIC.to_vec().enc(&mut want);
    hash.enc(&mut want);
    let mut got = vec![0u8; want.len()];
    std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut got))
        .is_ok()
        && got == want
}

/// Store the map table `m` at `p` (a temporary file and a rename: `p` is
/// always a whole table or what it was).
pub fn write_map(p: &std::path::Path, m: &MapTable) -> Result<(), String> {
    use std::io::Write as _;
    let mut h = vec![];
    MAP_MAGIC.to_vec().enc(&mut h);
    m.hash.enc(&mut h);
    let tmp = p.with_extension(format!(
        "s1m.{}.{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let r = std::fs::File::create(&tmp)
        .and_then(|mut f| {
            f.write_all(&h)?;
            f.write_all(&m.encoded())?;
            f.sync_all()
        })
        .and_then(|_| std::fs::rename(&tmp, p));
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", p.display()));
    }
    Ok(())
}

/// The font map hash the S₁ or rung file at `p` names (`None`: no such
/// file, or another).
pub fn file_map_hash(p: &std::path::Path) -> Option<[u64; 2]> {
    use std::io::Read as _;
    let mut b = vec![0u8; 256];
    let n = std::fs::File::open(p)
        .and_then(|mut f| f.read(&mut b))
        .ok()?;
    let mut r = Reader::new(b.get(8..n)?);
    let magic = Vec::<u8>::dec(&mut r).ok()?;
    if magic == RUNG_MAGIC {
        u64::dec(&mut r).ok()?;
    } else if magic != MAGIC {
        return None;
    }
    <[u64; 2]>::dec(&mut r).ok()
}

/// A stored S₁ (not a rung) at `p`, by its header alone: its pages, its
/// run's page count, the S₀ file's content hash it was stored over and the
/// font map hash it names (lane REOPEN-2: a reopen from the ladder, which
/// does not load S₁, keeps it as stored, `resident::adopt_s1`).
pub fn stored_s1(p: &std::path::Path) -> Option<(usize, usize, [u64; 2], [u64; 2])> {
    let map = MappedFile::open(&p.to_string_lossy()).ok()?;
    let bytes = map.bytes();
    let hlen = u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?) as usize;
    let mut r = Reader::new(bytes.get(8..8usize.checked_add(hlen)?)?);
    if Vec::<u8>::dec(&mut r).ok()? != MAGIC {
        return None;
    }
    let map_hash = <[u64; 2]>::dec(&mut r).ok()?;
    let head = Head::dec(&mut r).ok()?;
    Some((
        head.pages as usize,
        head.total as usize,
        head.s0_data,
        map_hash,
    ))
}

/// Remove the font map files beside S₁'s at `s1` whose hash is not in
/// `keep` (the files of this document's S₁ and rungs name those).
pub fn remove_maps_except(s1: &std::path::Path, keep: &[[u64; 2]]) {
    let (Some(dir), Some(stem)) = (s1.parent(), s1.file_stem().and_then(|s| s.to_str())) else {
        return;
    };
    let pre = format!("{stem}.s1m");
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        let Some(h) = name.strip_prefix(&pre) else {
            continue;
        };
        if h.len() != 16 || !h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            continue;
        }
        if !keep.iter().any(|k| format!("{:016x}", k[0]) == h) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The map table `hash` stored beside S₁'s at `s1`, read and checked.
fn read_map(
    s1: &std::path::Path,
    hash: [u64; 2],
) -> Result<crate::pdftex::fmtable::FmTable, String> {
    if hash == [0, 0] {
        return Ok(Default::default());
    }
    let p = map_path(s1, hash);
    let b = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut r = Reader::new(&b);
    if Vec::<u8>::dec(&mut r)? != MAP_MAGIC || <[u64; 2]>::dec(&mut r)? != hash {
        return Err("the stored font map is another".into());
    }
    let rest = b[r.pos..].to_vec();
    if crate::persist::hash128(&rest) != hash {
        return Err("the stored font map does not make up".into());
    }
    crate::pdftex::fmtable::FmTable::from_compact(rest)
}

/// A read of the journal between S₀ and S₁: `system::FileRead` without its
/// content (path, hash, signature, (closed_at, written_before, stamp, size)).
pub type Read = (
    String,
    [u64; 2],
    StatSig,
    (Option<u64>, bool, Option<i64>, Option<u64>),
);

/// An output file open at S₁: path, length there, the bytes (`None`: the
/// PDF, by its hash), the hash.
pub type Output = (String, u64, Option<Vec<u8>>, [u64; 2]);

/// The position corrections S₁ owes: `incr::Reloc`'s pieces and overrides.
pub type RelocParts = (Vec<(i64, i64)>, Vec<(u64, u64, u64)>);

/// S₁'s header.
pub struct Head {
    /// The S₀ it extends ([`key_tag`]).
    pub s0_tag: [u64; 2],
    /// The content of the S₀ file it was written over (`super::data_hash`,
    /// from that file's header): its chunks are those that differ from that
    /// file's, so it holds over no other, even one with S₀'s key (review of
    /// #1899, lane REVIEW).
    pub s0_data: [u64; 2],
    pub key: Key,
    pub rec: ExtRecord,
    /// Pages shipped before S₁, and in the run it was taken from.
    pub pages: u64,
    pub total: u64,
    /// The frames (PDF bytes' hash and length) of the pages before S₁.
    pub frames: Vec<([u64; 2], u64)>,
    /// The output files open at S₁: path, length there, the bytes (`None`:
    /// the PDF, by its hash).
    pub outputs: Vec<Output>,
    pub terminal: Vec<u8>,
    pub notes: Vec<crate::diag::Note>,
    pub opens: Vec<String>,
    /// The journal from S₀'s counts to S₁'s: files, lookups, outputs.
    pub reads: Vec<Read>,
    pub lookups: Vec<(String, u8, Option<bool>, Option<String>)>,
    pub outs: Vec<String>,
    /// The side table's places, and its nonzero entries at S₁ (byte offset
    /// in the space, place). Lane REOPEN-2: a ladder's rung stored over the
    /// one before holds the entries that differ from that rung's (a removed
    /// one's place [`SIDE_REMOVED`]) and their places only; `side_hash`
    /// is its whole table's ([`side_hash`]), which a reopen checks.
    pub places: Vec<(Vec<u8>, u32, u32)>,
    pub side: Vec<(u64, u32)>,
    pub side_hash: [u64; 2],
    /// `side` holds the entries that differ from the rung before's (else
    /// the whole table).
    pub side_over: bool,
    /// The position corrections S₁ owes (`incr::Reloc`'s pieces and
    /// overrides), applied after it is loaded.
    pub reloc: RelocParts,
    pub sizes: (u64, u64),
    /// Lane fuzz-4: the forms its writer's display list had emitted when it
    /// stored it, as it last emitted them (`displaylist::emitted_forms`); a
    /// reopen keeps those written by S₁ (`Globals::dl_keep_s1_forms`), as
    /// S₀'s file keeps its preamble's.
    pub forms: Vec<crate::displaylist::KeptForm>,
}

crate::codec_struct!(Head {
    s0_tag,
    key,
    rec,
    pages,
    total,
    frames,
    outputs,
    terminal,
    notes,
    opens,
    reads,
    lookups,
    outs,
    places,
    side,
    reloc,
    sizes,
    s0_data,
    side_hash,
    side_over,
    forms
});

/// [`Head::side`]: an entry of the rung before that this rung has not.
pub const SIDE_REMOVED: u32 = u32::MAX;

/// A side-table entry's place: file name, line, column.
pub type Place = (Vec<u8>, u32, u32);

/// Each place's file name hashed ([`side_hash`]).
fn name_hashes(places: &[Place]) -> Vec<u64> {
    places
        .iter()
        .map(|p| crate::persist::hash128(&p.0)[0])
        .collect()
}

/// A side table's hash by place: each entry's offset, line, column and file
/// name (`names`: [`name_hashes`]), whatever the places' numbering.
fn side_hash(side: &[(u64, u32)], places: &[Place], names: &[u64]) -> [u64; 2] {
    let mut b = Vec::with_capacity(side.len() * 24);
    for &(off, p) in side {
        let (Some((_, line, col)), Some(n)) = (places.get(p as usize), names.get(p as usize))
        else {
            return [0, 0];
        };
        b.extend_from_slice(&off.to_le_bytes());
        b.extend_from_slice(&line.to_le_bytes());
        b.extend_from_slice(&col.to_le_bytes());
        b.extend_from_slice(&n.to_le_bytes());
    }
    crate::persist::hash128(&b)
}

/// The entries of `new` that differ from `old` (both by offset, ascending,
/// with one numbering of places), and `old`'s that `new` has not, as
/// [`SIDE_REMOVED`].
fn side_delta(old: &[(u64, u32)], new: &[(u64, u32)]) -> Vec<(u64, u32)> {
    let mut d = vec![];
    let (mut i, mut j) = (0, 0);
    while i < new.len() || j < old.len() {
        match (new.get(i), old.get(j)) {
            (Some(&(o, p)), Some(&(ob, pb))) if o == ob => {
                if p != pb {
                    d.push((o, p));
                }
                i += 1;
                j += 1;
            }
            (Some(&(o, p)), Some(&(ob, _))) if o < ob => {
                d.push((o, p));
                i += 1;
            }
            (Some(&(o, p)), None) => {
                d.push((o, p));
                i += 1;
            }
            (_, Some(&(ob, _))) => {
                d.push((ob, SIDE_REMOVED));
                j += 1;
            }
            (None, None) => unreachable!(),
        }
    }
    d
}

/// `old` with [`side_delta`]'s `d` applied.
fn side_apply(old: &[(u64, u32)], d: &[(u64, u32)]) -> Vec<(u64, u32)> {
    let mut out = Vec::with_capacity(old.len() + d.len());
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < d.len() {
        match (old.get(i), d.get(j)) {
            (Some(&(o, _)), Some(&(od, pd))) if o == od => {
                if pd != SIDE_REMOVED {
                    out.push((od, pd));
                }
                i += 1;
                j += 1;
            }
            (Some(&(o, p)), Some(&(od, _))) if o < od => {
                out.push((o, p));
                i += 1;
            }
            (Some(&(o, p)), None) => {
                out.push((o, p));
                i += 1;
            }
            (_, Some(&(od, pd))) => {
                if pd != SIDE_REMOVED {
                    out.push((od, pd));
                }
                j += 1;
            }
            (None, None) => unreachable!(),
        }
    }
    out
}

/// The images a checkpoint's record `rec` read since S₀ (whose record is
/// `s0_rec`) need no reader again (`pdftex::images::State::settled`), or
/// an S₁ there would hold handles a new process does not have
/// (`load_into`). The save skips such a checkpoint (lane REOPEN-3: a
/// figure read early and shipped pages later made every rung of a short
/// paper's ladder one its reopen refused), and the open refuses one.
pub fn images_held(rec: &ExtRecord, s0_rec: &ExtRecord) -> Result<(), String> {
    if img_enc(&rec.cstate) != img_enc(&s0_rec.cstate) {
        rec.cstate.img.settled()?;
    }
    Ok(())
}

/// The image table's encoding.
fn img_enc(c: &crate::pdftex::CState) -> Vec<u8> {
    let mut w = vec![];
    (*c.img).enc(&mut w);
    w
}

/// What names an S₀ for the S₁ that extends it: its key without the stat
/// signatures (a check refreshes them: `Key::check_refresh`). The key says
/// all S₀ depends on, so an S₀ file with this key holds this S₀.
pub fn key_tag(k: &Key) -> [u64; 2] {
    let mut k = k.clone();
    for f in k.files.iter_mut() {
        f.2 = StatSig::default();
    }
    for p in k.prefixes.iter_mut() {
        p.3 = StatSig::default();
    }
    for d in k.dirs.iter_mut() {
        d.1 = StatSig::default();
    }
    let mut b = vec![];
    k.enc(&mut b);
    crate::persist::hash128(&b)
}

/// Where each chunk `present` lists is in a file whose pages (`pages`)
/// start at `data_off` (S₀'s layout, v5).
pub(super) fn chunk_offsets(
    present: &[u32],
    pages: &[u32],
    data_off: usize,
) -> Result<Vec<usize>, String> {
    let per = S0_PAGE / CHUNK_BYTES;
    let mut at = Vec::with_capacity(present.len());
    let mut k = 0;
    for &c in present {
        let pg = c / per as u32;
        while k < pages.len() && pages[k] < pg {
            k += 1;
        }
        if pages.get(k) != Some(&pg) {
            return Err("a chunk outside its pages".into());
        }
        at.push(data_off + k * S0_PAGE + (c as usize % per) * CHUNK_BYTES);
    }
    Ok(at)
}

/// A persisted S₀'s key and chunks, as a reopen loads them.
struct S0Chunks {
    map: MappedFile,
    key: Key,
    at: HashMap<u32, usize>,
    /// Its header's `super::data_hash`.
    data: [u64; 2],
}

/// The content hash of the S₀ file at `path` (`super::data_hash`, from its
/// header): what an S₁ written over it must name (`File::check`).
pub fn s0_data_hash(path: &str) -> Result<[u64; 2], String> {
    s0_data_hash_unless(path, &|| false)
}

/// [`s0_data_hash`], an error once `stop` says so.
pub fn s0_data_hash_unless(path: &str, stop: &dyn Fn() -> bool) -> Result<[u64; 2], String> {
    let go_on = || match stop() {
        true => Err(GAVE_WAY.to_string()),
        false => Ok(()),
    };
    S0Chunks::open(path, &go_on).map(|c| c.data)
}

impl S0Chunks {
    /// (`go_on`: asked between its parts, whose error ends it)
    fn open(path: &str, go_on: &dyn Fn() -> Result<(), String>) -> Result<S0Chunks, String> {
        let map = MappedFile::open(path)?;
        let (key, present, pages, data, data_off) = {
            let bytes = map.bytes();
            let hlen =
                u64::from_le_bytes(bytes.get(..8).ok_or("not an S0 file")?.try_into().unwrap())
                    as usize;
            let mut r = Reader::new(bytes.get(8..8 + hlen).ok_or("S0 file truncated")?);
            if Vec::<u8>::dec(&mut r)? != S0_MAGIC {
                return Err("not an S0 file".into());
            }
            let key = Key::dec(&mut r)?;
            go_on()?;
            let rec = ExtRecord::dec(&mut r)?;
            go_on()?;
            drop(rec);
            go_on()?;
            Vec::<(String, Vec<u8>)>::dec(&mut r)?;
            Vec::<u8>::dec(&mut r)?;
            Vec::<crate::diag::Note>::dec(&mut r)?;
            crate::diag::SitesSnapshot::dec(&mut r)?;
            Vec::<String>::dec(&mut r)?;
            u64::dec(&mut r)?;
            u64::dec(&mut r)?;
            go_on()?;
            Vec::<crate::displaylist::KeptForm>::dec(&mut r)?;
            go_on()?;
            crate::displaylist::SidePlaces::dec(&mut r)?;
            go_on()?;
            let present = Vec::<u32>::dec(&mut r)?;
            let pages = Vec::<u32>::dec(&mut r)?;
            let data = <[u64; 2]>::dec(&mut r)?;
            let data_off = (8 + hlen).next_multiple_of(S0_PAGE);
            if bytes.len() < data_off + pages.len() * S0_PAGE {
                return Err("S0 file truncated".into());
            }
            (key, present, pages, data, data_off)
        };
        let offs = chunk_offsets(&present, &pages, data_off)?;
        Ok(S0Chunks {
            map,
            key,
            at: present.into_iter().zip(offs).collect(),
            data,
        })
    }

    /// Chunk `c` as a reopen loads it (zero where the file has none).
    fn same(&self, c: usize, d: &[u8]) -> bool {
        match self.at.get(&(c as u32)) {
            Some(&o) => &self.map.bytes()[o..o + CHUNK_BYTES] == d,
            None => d.iter().all(|&b| b == 0),
        }
    }
}

/// What [`prepare`] takes from the session.
pub struct Input<'a> {
    pub s0_id: CheckpointId,
    pub s0_key: &'a Key,
    /// S₀'s file, which the reopen will load S₁ over.
    pub s0_file: &'a str,
    /// S₁: a page checkpoint of the live chain, `pages` shipped before it.
    pub id: CheckpointId,
    pub pages: usize,
    pub total: usize,
    pub frames: Vec<([u64; 2], u64)>,
    pub journal: &'a ReadLog,
    pub reloc: RelocParts,
    pub clock: (i64, i32),
    pub first_line: &'a [u8],
    /// Lane REOPEN: a ladder's rung before this one, of the same run: the
    /// chunks are those that differ from its, the header a difference from
    /// its.
    pub base: Option<RungBase<'a>>,
    /// Lane REOPEN: a ladder's rung holds the line journals of its whole
    /// interval, from the rung before (S₀ for the first) to it
    /// (`Globals::lines_between`), not only its checkpoint's: a reopen
    /// loads the rungs as the old run's checkpoints with nothing run
    /// between them, and the convergence rules that ask what the old run
    /// read later (`crate::lineshift`'s moved lines, OBJ-RENUMBER's rows,
    /// `objrows::first_touch`) read them there (`incr::Session::load_s1`).
    pub lines: Option<crate::lineshift::Rec>,
}

/// The byte range of the space's region `name`.
fn region(g: &Globals, name: &str) -> std::ops::Range<usize> {
    g.arena
        .regions
        .iter()
        .find(|r| r.name == name)
        .map_or(0..0, |r| r.off..r.off + r.bytes)
}

/// Take S₁ out of the engine for writing (`super::s0write` writes it), on
/// the engine's thread. `Err` says why there is none.
pub fn prepare(g: &mut Globals, i: Input) -> Result<(S0Image, MapTable), String> {
    prepare_with_head(g, i, &|| false).map(|(img, _, map)| (img, map))
}

/// What [`prepare_with_head`] fails with when its `stop` held: a request
/// came, and the save gives way to it (`resident::Engine::save_s1`).
pub const GAVE_WAY: &str = "a request came";

/// A header as encoded, and its hash.
type HashedHead = (Vec<u8>, [u64; 2]);

/// How many chunks it goes through between two looks at `stop`.
const LOOK_EVERY: usize = 16;

/// [`prepare`], with the header as encoded (a ladder's next rung is stored
/// as a difference from it: `RungBase::head`), its hash and the font map table it
/// names ([`MapTable`]), which the caller stores unless it is there.
pub fn prepare_with_head(
    g: &mut Globals,
    i: Input,
    stop: &dyn Fn() -> bool,
) -> Result<(S0Image, HashedHead, MapTable), String> {
    // (nothing below changes the engine, so it can end at any of these)
    let go_on = || match stop() {
        true => Err(GAVE_WAY.to_string()),
        false => Ok(()),
    };
    let rec0 = g.record_of(i.s0_id)?;
    let mut rec = g.record_of(i.id)?;
    go_on()?;
    if let Some(l) = i.lines {
        rec.lines.here = l.here;
        rec.lines.objs = l.objs;
    }
    if rec.effects_len != 0 {
        return Err("an external command ran before it".into());
    }
    if rec0.reads.0 > rec.reads.0 || rec0.reads.1 > rec.reads.1 || rec0.reads.2 > rec.reads.2 {
        return Err("its journal counts are before S0's".into());
    }
    let j = i.journal;
    if j.files.len() < rec.reads.0 || j.lookups.len() < rec.reads.1 || j.outputs.len() < rec.reads.2
    {
        return Err("the journal is shorter than its counts".into());
    }
    // An input file open at S₁ is keyed by the bytes consumed (`make_key`).
    // A read of it after S₀ and before that open (a chapter `\input` twice,
    // *Infinite Descent ×2*'s) is keyed by the content it read, as a file
    // read and closed is.
    let delta = &j.files[rec0.reads.0..rec.reads.0];
    let mut earlier = vec![];
    for f in &rec.files {
        if let Stream::In { path, .. } = &f.stream {
            let open_at_s0 = rec0
                .files
                .iter()
                .any(|g| matches!(&g.stream, Stream::In { path: p, .. } if p == path));
            let opens: Vec<&FileRead> = delta
                .iter()
                .filter(|r| r.path == *path && r.closed_at.is_none())
                .map(|r| &**r)
                .collect();
            // (the last is the open at S₁, unless that was open at S₀)
            let n = opens.len() - usize::from(!open_at_s0).min(opens.len());
            for r in &opens[..n] {
                let hash = match (&r.content, r.hash) {
                    (Some(c), [0, 0]) => crate::persist::hash128(c),
                    (_, h) => h,
                };
                earlier.push((path.clone(), hash, r.stat));
            }
        }
    }
    let key = super::make_key_from(
        g,
        i.id,
        &rec,
        j,
        (rec0.reads.0, rec0.reads.1),
        i.clock,
        i.first_line,
    )?;
    go_on()?;
    let mut key = key;
    key.files.extend(earlier);
    // An input file open at S₀ and closed by S₁ (the `.aux`, which S₀'s key
    // takes unread: its prefix there is empty) was read after S₀: keyed by
    // what its read gave, as a file opened after S₀ is. (One still open at
    // S₁ is keyed by its prefix there.)
    for f in &rec0.files {
        let Stream::In { path, .. } = &f.stream else {
            continue;
        };
        let open_at_s1 = rec
            .files
            .iter()
            .any(|g| matches!(&g.stream, Stream::In { path: p, .. } if p == path));
        if open_at_s1 {
            continue;
        }
        let r = j.files[..rec0.reads.0]
            .iter()
            .rev()
            .find(|r| r.path == *path && r.closed_at.is_none())
            .ok_or_else(|| format!("{path}, open at S0, has no read in the journal"))?;
        let hash = match (&r.content, r.hash) {
            (Some(c), [0, 0]) => crate::persist::hash128(c),
            (_, h) => h,
        };
        key.files.push((path.clone(), hash, r.stat));
    }
    // A file the run opened for output before S₁ and again after it holds a
    // later instance on disk now (beamer's `.vrb`, one per fragile frame; a
    // file written early and rewritten late), and the key's `written` took
    // the disk's. The instance at S₁, which the run kept at its next
    // `\openout` (lane BEAMER, `system::instances_at`), is what the reopen
    // puts back; one not kept, or a file open for output at S₁ that was
    // opened again later (its first bytes on disk are a later run's), and
    // there is no S₁.
    let open_out: Vec<String> = rec
        .files
        .iter()
        .filter_map(|f| match &f.stream {
            Stream::Out { path, .. } => Some(system::out_key(path)),
            _ => None,
        })
        .collect();
    let put_back = system::instances_at(rec.opens, &open_out).map_err(|k| {
        format!("{k} was opened for output again after it, its instance there not kept")
    })?;
    for (k, held) in put_back {
        let system::Instance::Bytes(d) = held else {
            return Err(format!("{k} was removed before it by a shell command"));
        };
        match key
            .written
            .iter_mut()
            .find(|(p, _)| system::out_key(p) == k)
        {
            Some(w) => w.1 = d.to_vec(),
            None => {
                return Err(format!(
                    "{k} was rewritten after it, and S1 does not put it back"
                ))
            }
        }
    }
    if !key.barriers.is_empty() {
        return Err("an external command ran before it".into());
    }
    if !key.arm.is_empty() {
        return Err("a read at the document's start is after S0".into());
    }
    // The output files open at S₁, up to their length there.
    let mut outputs = vec![];
    for f in &rec.files {
        if let Stream::Out { path, len, .. } = &f.stream {
            if path.ends_with(".pdf") {
                outputs.push((path.clone(), *len, None, hash_prefix(path, *len)?));
            } else {
                let d = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                let p = d
                    .get(..*len as usize)
                    .ok_or_else(|| format!("{path} is shorter than at S1"))?;
                outputs.push((path.clone(), *len, Some(p.to_vec()), [0, 0]));
            }
        }
    }
    let terminal = system::terminal_bytes()
        .get(..rec.terminal_len)
        .ok_or("the terminal is shorter than at S1")?
        .to_vec();
    let notes: Vec<crate::diag::Note> = crate::diag::notes()
        .get(..rec.notes)
        .ok_or("the notes are fewer than at S1")?
        .iter()
        .map(|n| (**n).clone())
        .collect();
    let opens = system::opens_since(0)
        .get(..rec.opens)
        .ok_or("the output opens are fewer than at S1")?
        .to_vec();
    let reads: Vec<Read> = j.files[rec0.reads.0..rec.reads.0]
        .iter()
        .map(|f| {
            (
                f.path.clone(),
                match (&f.content, f.hash) {
                    (Some(c), [0, 0]) => crate::persist::hash128(c),
                    (_, h) => h,
                },
                f.stat,
                (f.closed_at, f.written_before, f.stamp, f.size),
            )
        })
        .collect();
    let lookups = j.lookups[rec0.reads.1..rec.reads.1]
        .iter()
        .map(|l| {
            (
                l.name.clone(),
                super::format_index(l.format),
                l.must_exist,
                l.found.clone(),
            )
        })
        .collect();
    let outs = j.outputs[rec0.reads.2..rec.reads.2].to_vec();
    go_on()?;
    let s0 = S0Chunks::open(i.s0_file, &go_on)?;
    go_on()?;
    if key_tag(&s0.key) != key_tag(i.s0_key) {
        return Err("the stored S0 is another".into());
    }
    // The chunks: those that differ from S₀'s file, and the scalars' (which
    // opening S₀ sets: `fill_scalars`, the checkpoint's spill). The side
    // table's entries go by place; its words in the chunks are zero, as in
    // S₀'s file.
    let side_r = region(g, "dl_side");
    let scalar_chunks = g.arena.scalar_bytes().div_ceil(CHUNK_BYTES);
    // (an entry the same as at S₀ goes by place too: S₀'s file holds its
    // side table by place (S₀ v16, `displaylist::SidePlaces`), but a chunk
    // of S₁ replaces S₀'s whole, its side-table words blank)
    let view_at = |id| {
        g.arena
            .view_at_unless(id, &mut || stop())
            .and_then(|v| v.ok_or_else(|| GAVE_WAY.to_string()))
    };
    let view = view_at(i.id)?;
    // (a rung over the one before: its chunks as that rung's file holds
    // them, the side table blanked)
    let base_view = match &i.base {
        Some(b) if b.pages < i.pages => Some(view_at(b.id)?),
        Some(_) => return Err("no page checkpoint after the rung before".into()),
        None => None,
    };
    let mut bbuf = [0u8; CHUNK_BYTES];
    let mut places: Vec<(Vec<u8>, u32, u32)> = vec![];
    let mut place_at: HashMap<(Vec<u8>, u32, u32), u32> = HashMap::new();
    // (a side-table word's place, by the word: most words share theirs)
    let mut by_word: HashMap<u64, u32> = HashMap::new();
    // The place of side-table word `v` (`None`: a blank entry, kept
    // blank).
    let mut place_of = |v: u64| -> Result<Option<u32>, String> {
        if v == 0 {
            return Ok(None);
        }
        if let Some(&p) = by_word.get(&v) {
            return Ok(Some(p));
        }
        // (a column without a span names no place: blank)
        let Some((name, line, col)) = crate::displaylist::entry_place(v) else {
            if v >> 16 != 0 {
                return Err("a source span this process does not know".into());
            }
            return Ok(None);
        };
        let k = (name, line, col as u32);
        let n = places.len() as u32;
        let p = *place_at.entry(k.clone()).or_insert_with(|| {
            places.push(k);
            n
        });
        by_word.insert(v, p);
        Ok(Some(p))
    };
    // Lane REOPEN-2: a rung over the one before stores the side table's
    // entries that differ from that rung's (`Head::side`), whose own come
    // from the arena as when it was taken.
    let mut base_side: Vec<(u64, u32)> = vec![];
    let side_over = i.base.as_ref().is_some_and(|b| b.side_over);
    if let Some(bv) = base_view.as_ref().filter(|_| side_over) {
        for c in side_r.start / CHUNK_BYTES..side_r.end.div_ceil(CHUNK_BYTES) {
            if c >= g.arena.chunks() || !g.arena.touched(c) {
                continue;
            }
            let (lo, hi) = (c * CHUNK_BYTES, (c + 1) * CHUNK_BYTES);
            if c % LOOK_EVERY == 0 {
                go_on()?;
            }
            let d = bv.chunk(c);
            for off in (side_r.start.max(lo)..side_r.end.min(hi)).step_by(8) {
                let v = u64::from_le_bytes(d[off - lo..off - lo + 8].try_into().unwrap());
                if let Some(p) = place_of(v)? {
                    base_side.push((off as u64, p));
                }
            }
        }
    }
    let mut side: Vec<(u64, u32)> = vec![];
    let mut chunks: Vec<u32> = vec![];
    let mut buf = [0u8; CHUNK_BYTES];
    for c in 0..g.arena.chunks() {
        if c % LOOK_EVERY == 0 {
            go_on()?;
        }
        if !g.arena.touched(c) {
            // Never written in this process: S₁ still holds it wherever the
            // S₀ file it extends holds other bytes, so that S₁ alone fixes
            // the state over that file. Another save of S₀ under the same
            // key, written after this process opened or saved its own, can
            // hold bytes here that this run's state does not
            // (daniel-parent's review of #2031). It reads as zero (the
            // space is mapped zeroed and a chunk loaded or written is
            // touched, as `Arena::hash_nonzero` holds), so it is compared
            // as zero without reading it: on macOS reading a page of the
            // space never written maps a fresh zeroed page into the
            // process's footprint (lane mem-1: +450 MB at the first idle
            // save of a 51-page paper, the whole 508 MB space read).
            if !s0.same(c, &[0u8; CHUNK_BYTES]) {
                chunks.push(c as u32);
            }
            continue;
        }
        buf.copy_from_slice(view.chunk(c));
        let (lo, hi) = (c * CHUNK_BYTES, (c + 1) * CHUNK_BYTES);
        if hi > side_r.start && lo < side_r.end {
            let (a, b) = (side_r.start.max(lo), side_r.end.min(hi));
            for off in (a..b).step_by(8) {
                let w = &mut buf[off - lo..off - lo + 8];
                let v = u64::from_le_bytes(w.try_into().unwrap());
                if let Some(p) = place_of(v)? {
                    side.push((off as u64, p));
                }
                w.fill(0);
            }
        }
        let differs = match &base_view {
            Some(bv) => {
                bbuf.copy_from_slice(bv.chunk(c));
                if hi > side_r.start && lo < side_r.end {
                    let (a, b) = (side_r.start.max(lo), side_r.end.min(hi));
                    bbuf[a - lo..b - lo].fill(0);
                }
                bbuf != buf
            }
            None => !s0.same(c, &buf),
        };
        if c < scalar_chunks || differs {
            chunks.push(c as u32);
        }
    }
    let mut data = Scratch::zeroed(chunks.len() * CHUNK_BYTES);
    for (n, (to, &c)) in data
        .as_chunks_mut::<CHUNK_BYTES>()
        .0
        .iter_mut()
        .zip(&chunks)
        .enumerate()
    {
        if n % LOOK_EVERY == 0 {
            go_on()?;
        }
        let c = c as usize;
        to.copy_from_slice(view.chunk(c));
        let (lo, hi) = (c * CHUNK_BYTES, (c + 1) * CHUNK_BYTES);
        if hi > side_r.start && lo < side_r.end {
            // (as above: every side-table word goes by place or is blank)
            let (a, b) = (side_r.start.max(lo), side_r.end.min(hi));
            to[a - lo..b - lo].fill(0);
        }
    }
    drop(view);
    go_on()?;
    drop(base_view);
    go_on()?;
    let side_hash = side_hash(&side, &places, &name_hashes(&places));
    go_on()?;
    // (a rung over the one before: the entries that differ from that
    // rung's, removed ones as `SIDE_REMOVED`, and only their places)
    let (side, places) = if side_over {
        let delta = side_delta(&base_side, &side);
        let mut own: Vec<(Vec<u8>, u32, u32)> = vec![];
        let mut remap: HashMap<u32, u32> = HashMap::new();
        let delta = delta
            .into_iter()
            .map(|(off, p)| {
                if p == SIDE_REMOVED {
                    return (off, p);
                }
                let n = *remap.entry(p).or_insert_with(|| {
                    own.push(places[p as usize].clone());
                    own.len() as u32 - 1
                });
                (off, n)
            })
            .collect();
        (delta, own)
    } else {
        (side, places)
    };
    go_on()?;
    // (the font map's table by hash, in a file of its own: `MapTable`)
    let map = MapTable::of(std::mem::take(&mut rec.cstate.fonts.map.fms), stop)?;
    go_on()?;
    // (as S₀'s: a process that opens S₁ has its own read-set, empty; the
    // run it took from S₀ is another, `Dorm::epoch` 0)
    rec.rs = 0;
    rec.dorm.epoch = 0;
    let head = Head {
        s0_tag: key_tag(i.s0_key),
        s0_data: s0.data,
        key,
        rec,
        pages: i.pages as u64,
        total: i.total as u64,
        frames: i.frames,
        outputs,
        terminal,
        notes,
        opens,
        reads,
        lookups,
        outs,
        places,
        side,
        side_hash,
        side_over,
        reloc: i.reloc,
        sizes: (g.arena.len_bytes() as u64, g.arena.scalar_bytes() as u64),
        forms: crate::displaylist::emitted_forms(),
    };
    let mut hb = vec![];
    head.enc(&mut hb);
    go_on()?;
    let hash = crate::persist::hash128(&hb);
    go_on()?;
    let mut h = vec![];
    match &i.base {
        Some(b) => {
            RUNG_MAGIC.to_vec().enc(&mut h);
            (b.pages as u64).enc(&mut h);
            map.hash.enc(&mut h);
            hash.enc(&mut h);
            let ops = delta_unless(b.head, &hb, stop).ok_or(GAVE_WAY)?;
            go_on()?;
            ops.enc(&mut h);
            go_on()?;
        }
        None => {
            MAGIC.to_vec().enc(&mut h);
            map.hash.enc(&mut h);
            h.extend_from_slice(&hb);
        }
    }
    if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
        let sz = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut v = vec![];
            f(&mut v);
            v.len()
        };
        let (hd, c) = (&head, &head.rec.cstate);
        eprintln!(
            "flashtex-host: S1 header parts: key {} rec {} (utils {} vf {} avl {} fonts {} out {} img {}) outputs {} reads {} places {} side {}",
            sz(&|v| hd.key.enc(v)),
            sz(&|v| hd.rec.enc(v)),
            sz(&|v| c.utils.enc(v)),
            sz(&|v| c.vf.enc(v)),
            sz(&|v| c.avl.enc(v)),
            sz(&|v| c.fonts.enc(v)),
            sz(&|v| c.out.enc(v)),
            sz(&|v| c.img.enc(v)),
            sz(&|v| hd.outputs.enc(v)),
            sz(&|v| hd.reads.enc(v)),
            sz(&|v| hd.places.enc(v)),
            sz(&|v| hd.side.enc(v)),
        );
        eprintln!(
            "flashtex-host: S1 at page {}: header {} bytes, {} chunks, over {:?}, map {} bytes",
            i.pages,
            h.len(),
            chunks.len(),
            i.base.as_ref().map(|b| b.pages),
            map.encoded().len()
        );
    }
    // (what is freed here takes a millisecond or two of its own)
    go_on()?;
    drop(head);
    go_on()?;
    drop(s0);
    go_on()?;
    drop((place_at, by_word));
    go_on()?;
    Ok((
        S0Image {
            head: h,
            tail: Box::new(|_| {}),
            chunks,
            data,
            all: true,
            dense: true,
        },
        (hb, hash),
        map,
    ))
}

/// Lane REOPEN: whether the S₁ ladder is stored and opened
/// (`FLASHTEX_S1_LADDER`: `off` or `0` no, `auto` or a page count yes;
/// unset: [`LADDER_DEFAULT`], `auto`, which stores none below
/// [`LADDER_MIN_PAGES`]).
pub fn ladder_on() -> bool {
    match std::env::var("FLASHTEX_S1_LADDER").as_deref() {
        Ok("off") | Ok("0") => false,
        Ok(_) => true,
        Err(_) => LADDER_DEFAULT,
    }
}

/// The ladder unless `FLASHTEX_S1_LADDER` says otherwise.
pub const LADDER_DEFAULT: bool = true;

/// `auto`: no ladder for a document shorter than this (none has a rung:
/// the first page checkpoint S₁ may take is after page 4). Since the
/// ladder keeps the host's pages (#3064), a reopen shows a short document
/// at once: on five arXiv papers of 8-54 pages (lane REOPEN-3, an M5 Pro
/// under load, two runs each), the first page 15-24 ms after the reopen's
/// request against 127-364 ms from S₁ or S₀, every page 135-252 ms against
/// 245-2,121 ms; a keystroke 6 s later as fast (13-26 ms), one 300 ms
/// later, while the fills run, 18-1,832 ms against 25-1,125 ms. The first
/// idle save writes 6-18 MB more (the rungs and the kept pages). Lane
/// REOPEN measured the ladder losing below 200 pages (an arXiv paper's 51
/// pages: 8.0 G instructions to open against 3.0 G) before the kept pages.
pub const LADDER_MIN_PAGES: usize = 5;

/// A reopen whose kept pages hold runs no fills for a document of this
/// many pages or more (#3064: *Infinite Descent ×2*'s fills typeset 1,140
/// pages, 472 G instructions). A shorter one's run in the background as a
/// single S₁'s fill does, its pages already shown: without them its page
/// checkpoints are the rungs alone, and the first keystroke after a reopen
/// restarted at the rung before it, or S₀ (a 10-page paper's 6 s after the
/// reopen showed its page in 1,036 ms against 20 ms after a fill).
pub const LADDER_FILLS_BELOW: usize = 200;

/// [`LADDER_FILLS_BELOW`], unless `FLASHTEX_S1_LADDER_FILLS_BELOW` gives
/// another page count (0: never a fill after kept pages, as for a long
/// document).
pub fn ladder_fills_below() -> usize {
    std::env::var("FLASHTEX_S1_LADDER_FILLS_BELOW")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(LADDER_FILLS_BELOW)
}

/// `auto`: about this many rungs, at least [`LADDER_MIN_SPACING`] pages
/// apart.
pub const LADDER_RUNGS: usize = 12;
pub const LADDER_MIN_SPACING: usize = 20;

/// The pages between the ladder's rungs for a document of `total` pages
/// (`None`: no ladder).
pub fn ladder_spacing(total: usize) -> Option<usize> {
    if !ladder_on() {
        return None;
    }
    if let Some(n) = std::env::var("FLASHTEX_S1_LADDER")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
    {
        return Some(n);
    }
    (total >= LADDER_MIN_PAGES).then(|| total.div_ceil(LADDER_RUNGS).max(LADDER_MIN_SPACING))
}

/// The file of the ladder's rung after `page` pages, beside S₁'s at `s1`.
pub fn rung_path(s1: &std::path::Path, page: usize) -> std::path::PathBuf {
    s1.with_extension(format!("s1r{page:06}"))
}

/// The ladder's files beside S₁'s at `s1`, in page order.
fn ladder_files(s1: &std::path::Path) -> Vec<(usize, std::path::PathBuf)> {
    let (Some(dir), Some(stem)) = (s1.parent(), s1.file_stem().and_then(|s| s.to_str())) else {
        return vec![];
    };
    let pre = format!("{stem}.s1r");
    let mut v: Vec<(usize, std::path::PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let k = name.strip_prefix(&pre)?.parse::<usize>().ok()?;
            Some((k, e.path()))
        })
        .collect();
    v.sort();
    v
}

/// Remove the ladder's rungs after `page` pages (those of a later save are
/// written over the last that stays), until `stop`.
pub fn remove_ladder_after(s1: &std::path::Path, page: usize, stop: &dyn Fn() -> bool) {
    for (k, p) in ladder_files(s1).into_iter().rev() {
        if k > page {
            if stop() {
                return;
            }
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The header as encoded (`RungBase::head`) of the stored ladder's rung
/// after `page` pages, beside S₁'s at `s1`, made up from the rung files'
/// headers alone: the first rung's whole, each later one's difference from
/// the rung before's, checked against its hash (lane mem-1: a host keeps
/// none of them, 8-12 MB each on a 1,152-page book, and reads the one a
/// save writes over).
pub fn ladder_head(
    s1: &std::path::Path,
    page: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let mut prev: Option<(usize, Vec<u8>)> = None;
    for (k, p) in ladder_files(s1) {
        if k > page {
            break;
        }
        if stop() {
            return Err(GAVE_WAY.into());
        }
        let mut f = std::fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut n = [0u8; 8];
        f.read_exact(&mut n)
            .map_err(|e| format!("{}: {e}", p.display()))?;
        let hlen = u64::from_le_bytes(n);
        // (a header longer than its file is no rung's: a damaged or foreign
        // file's first word must not size the buffer, `read_over` checks
        // the same against its mapping)
        let flen = f
            .metadata()
            .map_err(|e| format!("{}: {e}", p.display()))?
            .len();
        if hlen > flen.saturating_sub(8) {
            return Err(format!("{}: truncated", p.display()));
        }
        let mut buf = vec![0u8; hlen as usize];
        f.read_exact(&mut buf)
            .map_err(|e| format!("{}: {e}", p.display()))?;
        let mut r = Reader::new(&buf);
        let magic = Vec::<u8>::dec(&mut r)?;
        let hb = if magic == MAGIC {
            <[u64; 2]>::dec(&mut r)?;
            let start = r.pos;
            Head::dec(&mut r)?;
            r.buf[start..r.pos].to_vec()
        } else if magic == RUNG_MAGIC {
            let b = u64::dec(&mut r)? as usize;
            <[u64; 2]>::dec(&mut r)?;
            let hash = <[u64; 2]>::dec(&mut r)?;
            let ops = Vec::<DeltaOp>::dec(&mut r)?;
            let Some((_, bh)) = prev.as_ref().filter(|(bp, _)| *bp == b) else {
                return Err(format!("{}: not over the rung before", p.display()));
            };
            let hb = undelta(bh, &ops)?;
            if crate::persist::hash128(&hb) != hash {
                return Err(format!("{}: its header does not make up", p.display()));
            }
            hb
        } else {
            return Err(format!("{}: not an S1 rung", p.display()));
        };
        prev = Some((k, hb));
    }
    match prev {
        Some((k, hb)) if k == page => Ok(hb),
        _ => Err(format!("no stored rung after {page} pages")),
    }
}

/// The ladder stored beside S₁'s at `s1`, read (`None`: there is none).
/// A rung whose rung before is not read ends the ladder (it and those
/// after: each is stored over the one before).
pub fn read_ladder(s1: &std::path::Path) -> Option<Result<Vec<File>, String>> {
    let v = ladder_files(s1);
    if v.is_empty() {
        return None;
    }
    let mut out: Vec<File> = Vec::with_capacity(v.len());
    let mut prev: Option<Vec<u8>> = None;
    let mut maps = Maps::default();
    // (every rung's places, in one numbering: each rung's side table, its
    // own entries over the rung before's, names them there)
    let mut all: Vec<Place> = vec![];
    let mut names: Vec<u64> = vec![];
    for (_, p) in &v {
        let base = out.last().map(|b| b.head.pages).zip(prev.as_deref());
        let (mut f, hb) = match File::read_over(&p.to_string_lossy(), base, &mut maps) {
            Ok(x) => x,
            Err(e) if out.is_empty() => return Some(Err(e)),
            Err(e) => {
                if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
                    eprintln!("flashtex-host: the ladder ends before {}: {e}", p.display());
                }
                break;
            }
        };
        let at = all.len() as u32;
        let own = std::mem::take(&mut f.head.places);
        names.extend(name_hashes(&own));
        all.extend(own);
        let mine = std::mem::take(&mut f.head.side)
            .into_iter()
            .map(|(o, p)| (o, if p == SIDE_REMOVED { p } else { p + at }));
        f.side = match out.last().filter(|_| f.head.side_over) {
            Some(b) => side_apply(&b.side, &mine.collect::<Vec<_>>()),
            None => mine.collect(),
        };
        if side_hash(&f.side, &all, &names) != f.head.side_hash {
            if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
                eprintln!(
                    "flashtex-host: the ladder ends before {}: its side table",
                    p.display()
                );
            }
            if out.is_empty() {
                return Some(Err("an S1 rung's side table does not make up".into()));
            }
            break;
        }
        f.head_bytes = hb.clone();
        prev = Some(hb);
        out.push(f);
    }
    let all = std::sync::Arc::new(all);
    for f in &mut out {
        f.places = all.clone();
    }
    Some(Ok(out))
}

/// The font map tables read for one reopen, by hash (each read once, the
/// rungs' copies sharing it).
#[derive(Default)]
pub struct Maps(Vec<([u64; 2], crate::pdftex::fmtable::FmTable)>);

impl Maps {
    fn get(
        &mut self,
        s1: &std::path::Path,
        hash: [u64; 2],
    ) -> Result<crate::pdftex::fmtable::FmTable, String> {
        if let Some((_, t)) = self.0.iter().find(|(h, _)| *h == hash) {
            return Ok(t.clone());
        }
        let t = read_map(s1, hash)?;
        self.0.push((hash, t.clone()));
        Ok(t)
    }
}

/// An S₁ file, read and mapped.
pub struct File {
    map: MappedFile,
    pub head: Head,
    present: Vec<u32>,
    at: Vec<usize>,
    /// Lane REOPEN: 0, or a ladder's rung stored over the rung of `base`
    /// pages before it (`RUNG_MAGIC`).
    pub base: u64,
    /// Lane REOPEN-2: its font map table's hash ([`MapTable`]).
    pub map_hash: [u64; 2],
    /// Its whole side table (`Head::side`, a rung's over the rung before's
    /// as `read_ladder` makes it) and the places it names.
    side: Vec<(u64, u32)>,
    places: std::sync::Arc<Vec<Place>>,
    /// A ladder's rung: its header as encoded, which the next rung a save
    /// writes over it is a difference from (`RungBase::head`).
    pub head_bytes: Vec<u8>,
}

impl File {
    pub fn read(path: &str) -> Result<File, String> {
        let (mut f, _) = Self::read_over(path, None, &mut Maps::default())?;
        f.side = std::mem::take(&mut f.head.side);
        f.places = std::sync::Arc::new(std::mem::take(&mut f.head.places));
        Ok(f)
    }

    /// [`read`](Self::read), for a ladder (lane REOPEN): `base`, the rung
    /// before's pages and header as encoded, over which this rung's
    /// header is stored (`RUNG_MAGIC`; `None`: the first rung, stored
    /// whole). With this rung's header as encoded, for the next.
    pub fn read_over(
        path: &str,
        base: Option<(u64, &[u8])>,
        maps: &mut Maps,
    ) -> Result<(File, Vec<u8>), String> {
        let map = MappedFile::open(path)?;
        let (mut head, present, data_off, base, map_hash, hb) = {
            let bytes = map.bytes();
            let hlen =
                u64::from_le_bytes(bytes.get(..8).ok_or("not an S1 file")?.try_into().unwrap())
                    as usize;
            let mut r = Reader::new(bytes.get(8..8 + hlen).ok_or("S1 file truncated")?);
            let magic = Vec::<u8>::dec(&mut r)?;
            if magic == MAGIC || magic == RUNG_MAGIC {
                // (every byte, before any more of it is believed)
                crate::persist::unsealed(bytes).map_err(|e| format!("S1 file {e}"))?;
            }
            let (b, map_hash, head, hb) = if magic == MAGIC {
                let map_hash = <[u64; 2]>::dec(&mut r)?;
                let start = r.pos;
                let head = Head::dec(&mut r)?;
                let hb = match base {
                    Some(_) => return Err("a ladder's rung stored whole after the first".into()),
                    None => r.buf[start..r.pos].to_vec(),
                };
                (0, map_hash, head, hb)
            } else if magic == RUNG_MAGIC {
                let b = u64::dec(&mut r)?;
                let map_hash = <[u64; 2]>::dec(&mut r)?;
                let hash = <[u64; 2]>::dec(&mut r)?;
                let ops = Vec::<DeltaOp>::dec(&mut r)?;
                let (bp, bh) = base.ok_or("an S1 rung without the rung before")?;
                if b == 0 || b != bp {
                    return Err("an S1 rung over another than the rung before".into());
                }
                let hb = undelta(bh, &ops)?;
                if crate::persist::hash128(&hb) != hash {
                    return Err("an S1 rung's header does not make up".into());
                }
                let mut hr = Reader::new(&hb);
                let head = Head::dec(&mut hr)?;
                if hr.pos != hb.len() {
                    return Err("an S1 rung's header is longer than its record".into());
                }
                (b, map_hash, head, hb)
            } else {
                return Err("not an S1 file".into());
            };
            let base = b;
            let present = Vec::<u32>::dec(&mut r)?;
            // (dense: the chunks back to back, `S0Image::dense`)
            if !Vec::<u32>::dec(&mut r)?.is_empty() {
                return Err("an S1 file with pages".into());
            }
            let data_off = (8 + hlen).next_multiple_of(S0_PAGE);
            if bytes.len() < data_off + present.len() * CHUNK_BYTES + crate::persist::SEAL {
                return Err("S1 file truncated".into());
            }
            (head, present, data_off, base, map_hash, hb)
        };
        head.rec.cstate.fonts.map.fms = maps.get(std::path::Path::new(path), map_hash)?;
        let at = (0..present.len())
            .map(|i| data_off + i * CHUNK_BYTES)
            .collect();
        Ok((
            File {
                map,
                head,
                present,
                at,
                base,
                map_hash,
                side: vec![],
                places: Default::default(),
                head_bytes: vec![],
            },
            hb,
        ))
    }

    /// Whether S₁ is what a full run reaches from S₀ (`s0`, whose key the
    /// caller checked) in this process now, for a run that stops at page
    /// `stop_at` (pages shipped): `Err` says why not. Changes nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn check(
        &self,
        s0: &Key,
        s0_data: [u64; 2],
        s0_rec: &ExtRecord,
        clock: (i64, i32),
        first_line: &[u8],
        stop_at: Option<usize>,
    ) -> Result<(), String> {
        let h = &self.head;
        images_held(&h.rec, s0_rec)?;
        if h.key.build != super::engine_build() {
            return Err("S1 was saved by another engine build".into());
        }
        if h.s0_tag != key_tag(s0) {
            return Err("S1 extends another S0".into());
        }
        if h.s0_data != s0_data {
            return Err("S1 was written over another S0 file".into());
        }
        match stop_at {
            Some(s) if (h.pages as usize) < s => {}
            Some(_) => return Err("the viewport is before S1".into()),
            None => return Err("no viewport".into()),
        }
        if h.frames.len() != h.pages as usize || h.opens.len() != h.rec.opens {
            return Err("S1 file: its counts do not match its record".into());
        }
        h.key.check(clock, first_line)?;
        h.key.check_config()?;
        h.key.check_arm()?;
        for (p, len, bytes, hash) in &h.outputs {
            if bytes.is_none() && hash_prefix(p, *len).ok() != Some(*hash) {
                return Err(format!("{p} is not the one S1 was taken with"));
            }
        }
        Ok(())
    }

    /// Put S₁'s state into `g`, which holds S₀ just checkpointed: the word
    /// space through the write barrier, the side table by place, the
    /// output files (the PDF truncated), the files written and closed
    /// before it, the terminal, notes and output opens, and the host
    /// record. The caller applies `head.reloc`, extends the journal and
    /// takes the checkpoint.
    pub fn load_into(&self, g: &mut Globals, s0: CheckpointId) -> Result<(), String> {
        self.load_into_with(g, s0, true)
    }

    /// [`load_into`](Self::load_into), the PDF left as it is unless `pdf`
    /// (a rung of a ladder below its last: the PDF on disk holds the old
    /// run's bytes past this rung's length, which the last rung's load cuts
    /// at its own; `check` verified its prefix for every rung).
    pub fn load_into_with(
        &self,
        g: &mut Globals,
        s0: CheckpointId,
        pdf: bool,
    ) -> Result<(), String> {
        if self.base != 0 {
            return Err("an S1 rung stored over another, loaded alone".into());
        }
        let bytes = self.map.bytes();
        let chunks: Vec<(u32, &[u8])> = self
            .present
            .iter()
            .zip(&self.at)
            .map(|(&c, &o)| (c, &bytes[o..o + CHUNK_BYTES]))
            .collect();
        self.load_chunks(g, s0, pdf, &chunks)
    }

    /// [`load_into_with`](Self::load_into_with) with the space's chunks
    /// given (each `CHUNK_BYTES`, as over S₀'s file).
    fn load_chunks(
        &self,
        g: &mut Globals,
        s0: CheckpointId,
        pdf: bool,
        chunks: &[(u32, &[u8])],
    ) -> Result<(), String> {
        let h = &self.head;
        let mut rec = h.rec.clone();
        // The image table, when no image was read between S₀ and S₁: S₀'s
        // own copy (verified when S₀ was opened), so that the convergence
        // test of the fill, which compares tables only by copy
        // (`images::State::same_as`), finds S₁'s run's the same.
        let s0_images = {
            let rec0 = g.record_of(s0)?;
            let same = img_enc(&rec.cstate) == img_enc(&rec0.cstate);
            if same {
                rec.cstate.img = rec0.cstate.img.clone();
            }
            same
        };
        if (g.arena.len_bytes() as u64, g.arena.scalar_bytes() as u64) != h.sizes {
            return Err("S1 was saved with another word-space layout".into());
        }
        if chunks.iter().any(|&(c, _)| c as usize >= g.arena.chunks()) {
            return Err("S1 file: a chunk outside the space".into());
        }
        for &(c, d) in chunks {
            g.arena.write_through(c as usize * CHUNK_BYTES, d);
        }
        // (an entry that is blank here: no chunk holds it, and the space has
        // the one S₀, or the rung loaded before, has there. Left, a run from
        // S₀ never compared the same with this rung: a node the preamble
        // made, its location used again since)
        let side = region(g, "dl_side");
        let mut stale: Vec<usize> = vec![];
        let mut at = self.side.iter().map(|&(off, _)| off as usize).peekable();
        for c in side.start / CHUNK_BYTES..side.end.div_ceil(CHUNK_BYTES) {
            if !g.arena.touched(c) {
                continue;
            }
            for (k, &w) in g.arena.chunk(c).iter().enumerate() {
                let off = c * CHUNK_BYTES + k * 8;
                if w != 0 && side.contains(&off) {
                    while at.next_if(|&o| o < off).is_some() {}
                    if at.peek() != Some(&off) {
                        stale.push(off);
                    }
                }
            }
        }
        for off in stale {
            g.arena.write_through(off, &[0; 8]);
        }
        for &(off, p) in &self.side {
            let (name, line, col) = self
                .places
                .get(p as usize)
                .ok_or("S1 file: a side-table entry without its place")?;
            let v = crate::displaylist::entry_at(name, *line, *col as u16).unwrap_or(0);
            g.arena.write_through(off as usize, &v.to_le_bytes());
        }
        g.fill_scalars(crate::boxmemo::Now::Other);
        // (its version words are its writer's: `boxmemo::opened`)
        crate::boxmemo::opened(g);
        crate::displaylist::restored();
        for (p, len, d, _) in &h.outputs {
            match d {
                Some(d) => system::write_whole(p, d)?,
                None if !pdf => continue,
                None => {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .open(p)
                        .and_then(|f| f.set_len(*len))
                        .map_err(|e| format!("{p}: {e}"))?;
                    // (cut to S₁'s length: no tail past it, which S₀'s
                    // restore may have marked, `host::read_s0_keeping`)
                    system::logical_settled(p);
                }
            }
            system::stamp_output(p);
        }
        h.key.rewrite_outputs()?;
        system::truncate_terminal(0);
        system::append_terminal(&h.terminal);
        crate::diag::truncate(0);
        crate::marks::reset();
        let notes: Vec<std::sync::Arc<crate::diag::Note>> =
            h.notes.iter().cloned().map(std::sync::Arc::new).collect();
        crate::diag::append(&notes, 0);
        system::truncate_external_effects(0);
        g.restore_ext(&rec)?;
        // (S₀'s table is verified, and reading it again would copy it; a
        // later one holds only written images, `check`)
        if !s0_images {
            g.verify_persisted_images_settled()?;
        }
        // (`restore_ext` left placeholders for the opens)
        system::truncate_opens(0);
        system::append_opens(&h.opens);
        Ok(())
    }

    /// Lane REOPEN (S₁ ladder): put the state of `chain`'s last rung into
    /// `g`, which holds S₀ (`s0`) or a rung before it (loaded so and
    /// checkpointed). `chain` is the ladder up to it, the first stored over
    /// S₀ and each later one over the one before (`base`): a chunk is the
    /// newest rung's that holds it, else S₀ file's. Every chunk written
    /// since S₀ that none holds goes back to S₀'s value first, so that the
    /// space is what a load of that rung alone over S₀ gives, whatever an
    /// earlier rung's load and position corrections wrote.
    pub fn load_chain(
        chain: &[File],
        g: &mut Globals,
        s0: CheckpointId,
        pdf: bool,
    ) -> Result<(), String> {
        let last = chain.last().ok_or("no rung")?;
        if chain[0].base != 0 || chain.windows(2).any(|w| w[1].base != w[0].head.pages) {
            return Err("a ladder whose rungs are not stored each over the one before".into());
        }
        let mut eff: std::collections::BTreeMap<u32, &[u8]> = std::collections::BTreeMap::new();
        for f in chain {
            let bytes = f.map.bytes();
            for (&c, &o) in f.present.iter().zip(&f.at) {
                eff.insert(c, &bytes[o..o + CHUNK_BYTES]);
            }
        }
        let resets: Vec<(usize, Vec<u8>)> = {
            let v = g.arena.view_at(s0)?;
            v.written_since()
                .iter()
                .filter(|c| !eff.contains_key(c))
                .map(|&c| (c as usize, v.chunk(c as usize).to_vec()))
                .collect()
        };
        for (c, d) in resets {
            g.arena.write_through(c * CHUNK_BYTES, &d);
        }
        let chunks: Vec<(u32, &[u8])> = eff.into_iter().collect();
        last.load_chunks(g, s0, pdf, &chunks)
    }

    /// Lane REOPEN: whether this rung is a later checkpoint of the same run
    /// as `prev` (the same S₀ file, page count and history up to `prev`):
    /// `Err` says why not.
    pub fn extends(&self, prev: &File) -> Result<(), String> {
        let (h, p) = (&self.head, &prev.head);
        if self.base != p.pages {
            return Err("a rung not stored over the one before".into());
        }
        if h.s0_tag != p.s0_tag || h.s0_data != p.s0_data || h.key.build != p.key.build {
            return Err("a rung over another S0".into());
        }
        // (not the run's page count: a save keeps the rungs no edit since
        // the last reached, `resident::save_s1`, whatever the edits did to
        // the count after them; the frames and journals say the rest)
        if h.pages <= p.pages {
            return Err("a rung of another run".into());
        }
        if h.frames.get(..p.frames.len()) != Some(&p.frames[..]) {
            return Err("a rung whose pages differ from the one before".into());
        }
        let same_read = |a: &Read, b: &Read| a.0 == b.0 && a.1 == b.1 && a.3 == b.3;
        let reads_prefix = h.reads.len() >= p.reads.len()
            && h.reads.iter().zip(&p.reads).all(|(a, b)| same_read(a, b));
        if !reads_prefix
            || h.lookups.get(..p.lookups.len()) != Some(&p.lookups[..])
            || h.outs.get(..p.outs.len()) != Some(&p.outs[..])
            || h.opens.get(..p.opens.len()) != Some(&p.opens[..])
        {
            return Err("a rung whose journal differs from the one before".into());
        }
        Ok(())
    }

    /// The journal's files between S₀ and S₁, read before anything is
    /// written (`load_into` writes the output files, the `.aux` among them,
    /// which the run read before it wrote them). An input file open at S₁
    /// is taken as it is now (the key checked the bytes consumed), as S₀'s
    /// open files are; another user file's content is read again, and must
    /// be what the run read.
    pub fn journal_reads(&self) -> Result<Vec<FileRead>, String> {
        let h = &self.head;
        let open: Vec<&str> = h
            .rec
            .files
            .iter()
            .filter_map(|f| match &f.stream {
                Stream::In { path, .. } => Some(path.as_str()),
                _ => None,
            })
            .collect();
        let mut v = Vec::with_capacity(h.reads.len());
        let mut now_of: HashMap<&str, std::sync::Arc<Vec<u8>>> = HashMap::new();
        for (path, hash, stat, (closed_at, written_before, stamp, size)) in &h.reads {
            let mut f = FileRead {
                path: path.clone(),
                hash: *hash,
                stat: *stat,
                content: None,
                closed_at: *closed_at,
                written_before: *written_before,
                stamp: *stamp,
                size: *size,
                // (not kept: a read of a file a run wrote is then never
                // taken for the same bytes, `incr::reread_same`)
                seen: None,
                // (not kept either: 0 says the run had opened nothing for
                // output, so a read of a written file is never one the old
                // run reopened after a convergence point, `incr::
                // reopened_after`, and stays a barrier. These reads are
                // before S₁, and no convergence point is before S₁ until
                // the fill's own run has replaced them.)
                opens: 0,
            };
            // (a file in an output directory elsewhere that is not as the
            // run read it, or gone: its change has no known place)
            let user = system::is_user_file(path);
            if closed_at.is_none()
                && !*written_before
                && (user
                    || system::keeps_content(path)
                        && !open.contains(&path.as_str())
                        && system::hash_logical(path).is_ok_and(|h| h == *hash))
            {
                let d = match now_of.get(path.as_str()) {
                    Some(d) => d.clone(),
                    None => {
                        let d = std::sync::Arc::new(
                            system::read_logical(path).map_err(|e| format!("{path}: {e}"))?,
                        );
                        now_of.insert(path, d.clone());
                        d
                    }
                };
                let now = crate::persist::hash128(&d);
                if open.contains(&path.as_str()) {
                    f.hash = now;
                    f.stat = StatSig::of(path).unwrap_or_default();
                } else if now != *hash {
                    return Err(format!("{path} changed"));
                }
                f.content = Some(d);
            }
            v.push(f);
        }
        Ok(v)
    }

    /// The journal's entries between S₀ and S₁ (`reads`, from
    /// [`journal_reads`](Self::journal_reads)), appended to `j` (S₀'s, as
    /// `incr::Session::open_s0` rebuilds it).
    pub fn extend_journal(&self, j: &mut ReadLog, reads: Vec<FileRead>) {
        self.extend_journal_after(j, reads, None)
    }

    /// [`extend_journal`](Self::extend_journal) past `prev`'s entries (a
    /// ladder's rung before, whose entries `j` holds): `reads` are this
    /// rung's past `prev`'s.
    pub fn extend_journal_after(&self, j: &mut ReadLog, reads: Vec<FileRead>, prev: Option<&File>) {
        let h = &self.head;
        let (nl, no) = prev.map_or((0, 0), |p| (p.head.lookups.len(), p.head.outs.len()));
        for f in reads {
            j.mark_seen(&f.path);
            j.push_file(f);
        }
        for (name, fmt, must, found) in &h.lookups[nl..] {
            j.push_lookup(system::Lookup {
                name: name.clone(),
                format: crate::resolver::Format::all()[*fmt as usize],
                must_exist: *must,
                found: found.clone(),
            });
        }
        j.outputs.extend(h.outs[no..].iter().cloned());
        j.dirs = h.key.dirs.clone();
    }
}

#[cfg(test)]
mod delta_tests {
    use super::{delta, side_apply, side_delta, undelta, SIDE_REMOVED};

    /// A rung's side table stored as the entries that differ from the rung
    /// before's makes up its whole table again (lane REOPEN-2).
    #[test]
    fn a_side_table_difference_makes_up_the_table() {
        let mut x: u64 = 0x2545f4914f6cdd1d;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let table = |rnd: &mut dyn FnMut() -> u64, n: u64| -> Vec<(u64, u32)> {
            let mut v = vec![];
            for o in 0..n * 3 {
                if rnd().is_multiple_of(3) {
                    v.push((o * 8, (rnd() % 5) as u32));
                }
            }
            v
        };
        for case in 0..200 {
            let old = table(&mut rnd, case);
            let n = case + rnd() % 7;
            let new = table(&mut rnd, n);
            let d = side_delta(&old, &new);
            assert_eq!(side_apply(&old, &d), new, "case {case}");
            assert!(d
                .iter()
                .all(|&(o, p)| p == SIDE_REMOVED || !old.contains(&(o, p))));
        }
    }

    /// A header stored as a difference makes up the header again, whatever
    /// the edits between the two (insertions shift every later byte).
    #[test]
    fn a_difference_makes_up_the_header() {
        let mut x: u64 = 0x9e3779b97f4a7c15;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for case in 0..60 {
            let n = (rnd() % 20_000) as usize + case;
            let base: Vec<u8> = (0..n).map(|_| (rnd() % 7) as u8).collect();
            let mut new = base.clone();
            for _ in 0..(rnd() % 12) {
                let at = if new.is_empty() {
                    0
                } else {
                    (rnd() as usize) % new.len()
                };
                match rnd() % 3 {
                    0 => {
                        let k = (rnd() % 300) as usize;
                        let ins: Vec<u8> = (0..k).map(|_| rnd() as u8).collect();
                        new.splice(at..at, ins);
                    }
                    1 => {
                        let k = ((rnd() % 300) as usize).min(new.len() - at);
                        new.drain(at..at + k);
                    }
                    _ if !new.is_empty() => new[at] ^= 0x5a,
                    _ => {}
                }
            }
            let ops = delta(&base, &new);
            assert_eq!(undelta(&base, &ops).unwrap(), new, "case {case}");
            if new == base && n >= 64 {
                assert!(
                    ops.iter().all(|o| o.2.is_empty()),
                    "case {case}: all copies"
                );
            }
        }
        assert_eq!(undelta(b"", &delta(b"", b"abc")).unwrap(), b"abc");
        assert_eq!(undelta(b"abc", &delta(b"abc", b"")).unwrap(), b"");
        // (stopped at any look: nothing; there are looks in both passes)
        let (base, new) = (vec![7u8; 3 << 20], vec![8u8; 3 << 20]);
        let looks = std::cell::Cell::new(0);
        let mut n = 0;
        while super::delta_unless(&base, &new, &|| {
            looks.set(looks.get() + 1);
            looks.get() > n
        })
        .is_none()
        {
            assert_eq!(looks.replace(0), n + 1, "it ends at the look");
            n += 1;
        }
        assert_eq!(n, 96, "one look every 64 KB of each");
    }

    /// A rung file whose first word is not a header length its file can
    /// hold is refused, not used to size a buffer (lane pr-review-3: a
    /// damaged or foreign file at a rung's name made the host's idle save
    /// panic with a capacity overflow, `ladder_head`).
    #[test]
    fn a_rung_file_with_a_huge_header_length_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("flashtex-s1-ladder-head-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s1 = dir.join("doc.s1");
        let mut bytes = u64::MAX.to_le_bytes().to_vec();
        bytes.extend_from_slice(b"not a rung");
        std::fs::write(super::rung_path(&s1, 5), &bytes).unwrap();
        let r = super::ladder_head(&s1, 5, &|| false);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(r.is_err(), "{r:?}");
    }
}
