//! One flat word space for all of the engine's mutable state (DESIGN.md §4.2,
//! §5.2 mechanism (b3)).
//!
//! Every array global of the translated engine (`mem`, `eqtb`, `hash`,
//! `save_stack`, the input and nest stacks, `str_pool`/`str_start`,
//! `font_info` and the font arrays, the trie, pdfTeX's object and destination
//! tables, ...) is an [`Arr`], a view into one contiguous, zero-initialised
//! allocation. The scalar globals are spilled into a region at the start of
//! the same space at every checkpoint (see `checkpoint.rs`), so one
//! dirty map covers everything a checkpoint has to capture.
//!
//! * **Reads** are plain loads: `Index` and `Deref` go straight to the
//!   element, exactly like the `Vec` they replace.
//! * **Writes** go through `IndexMut` (or `slice_mut`), which is the write
//!   barrier: one byte test in the `saved` map (one flag per 1 KB chunk,
//!   addressed straight from the element's address) and, the first time a
//!   chunk is written after a checkpoint, a copy of its previous contents
//!   into the open undo log (a cold call).
//! * A **checkpoint** seals the open log and clears the `saved` map. Sealing
//!   keeps, of each whole pre-image, only the words that differ from the
//!   chunk now (DESIGN.md §5.2's per-page deltas: a tenth of the words of a
//!   written chunk, measured on the benchmark documents).
//! * A **restore** applies the logs from the target on, each word taking
//!   the value of its oldest entry, and captures the chunks it overwrites
//!   into a redo log, so that the old run's later state and checkpoints can be
//!   re-attached (`converge`, DESIGN.md §5.3).
//!
//! This is `tools/snapshot-bench/src/undo_cow.rs`'s `UndoChain`, measured in
//! `docs/evidence/snapshot-bench-2026-09-29/`, with the two changes that
//! report asks for: chunks come from a slab, not `malloc`, and the restore is
//! parallel above a threshold.
//!
//! The space is `mmap`ed anonymous memory (`crate::os::alloc_zeroed`), so the hundreds of megabytes of
//! capacity that web2c's `texmf.cnf` sizes reserve (most of it never touched)
//! cost address space, not memory.

use std::collections::HashMap;

/// A map by chunk number, with a cheap hash (the convergence test's
/// maps of the chunks it compares: SipHash was 3 M instructions a test on
/// the Unicode bench b4, READ-TRACK-3).
type ChunkMap<V> = HashMap<u32, V, std::hash::BuildHasherDefault<ChunkHasher>>;

/// [`ChunkMap`]'s hash of a chunk number: a multiply and a fold (the
/// numbers are dense and not chosen by an adversary).
#[derive(Default)]
struct ChunkHasher(u64);

impl std::hash::Hasher for ChunkHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u32(&mut self, x: u32) {
        self.write_u64(x as u64);
    }
    fn write_u64(&mut self, x: u64) {
        let h = (self.0.rotate_left(5) ^ x).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 32);
    }
}
use std::marker::PhantomData;
use std::ops::{Deref, Index, IndexMut};

pub const CHUNK_SHIFT: usize = 10;

/// Bytes `Arena::release_zero_pages` gave back in this process (`DONE.mem`).
static ZERO_RELEASED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub const CHUNK_BYTES: usize = 1 << CHUNK_SHIFT;
pub const CHUNK_WORDS: usize = CHUNK_BYTES / 8;

/// Bytes a scalar global of type `T` takes in the scalar region.
pub const fn slot<T>() -> usize {
    (std::mem::size_of::<T>() + 7) & !7
}

// ---------------------------------------------------------------------------
// Anonymous memory
// ---------------------------------------------------------------------------

// The mapping itself is `crate::os`'s (DESIGN.md §16 rule 2).
use crate::os;

// ---------------------------------------------------------------------------
// The plan: regions reserved in declaration order
// ---------------------------------------------------------------------------

/// A region of the word space holding up to `cap` elements of `T`.
pub struct Region<T> {
    off: usize,
    cap: usize,
    _t: PhantomData<T>,
}

impl<T> Clone for Region<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Region<T> {}

/// The layout of the space: the scalar region at offset 0, then each array
/// region in the order the generated `Globals::new` reserves them.
pub struct Plan {
    scalar_bytes: usize,
    bytes: usize,
    regions: Vec<RegionInfo>,
}

/// Where an array lives in the space (for diagnostics: which arrays a run
/// writes).
#[derive(Clone, Debug)]
pub struct RegionInfo {
    pub name: &'static str,
    pub off: usize,
    pub bytes: usize,
    /// Bytes per element (1 for the scalar region).
    pub elem: usize,
}

impl Plan {
    pub fn new(scalar_bytes: usize) -> Plan {
        Plan {
            scalar_bytes,
            bytes: scalar_bytes.next_multiple_of(64),
            regions: vec![RegionInfo {
                name: "(scalars)",
                off: 0,
                bytes: scalar_bytes,
                elem: 1,
            }],
        }
    }

    /// Room for `cap` elements of `T`. A region is aligned to its element
    /// size rounded up to a power of two (at least 64 bytes, at most one
    /// chunk), so an element whose size is a power of two never straddles
    /// two chunks.
    pub fn reserve<T>(&mut self, name: &'static str, cap: usize) -> Region<T> {
        let size = std::mem::size_of::<T>();
        assert!(size > 0 && size <= CHUNK_BYTES);
        let align = size.next_power_of_two().clamp(64, CHUNK_BYTES);
        let off = self.bytes.next_multiple_of(align);
        self.bytes = off + cap * size;
        self.regions.push(RegionInfo {
            name,
            off,
            bytes: cap * size,
            elem: size,
        });
        Region {
            off,
            cap,
            _t: PhantomData,
        }
    }

    pub fn build(self) -> Arena {
        let mut a = Arena::new(self.scalar_bytes, self.bytes);
        a.regions = self.regions;
        a
    }
}

// ---------------------------------------------------------------------------
// The core: live words, `saved` map, undo-log chain
// ---------------------------------------------------------------------------

pub type CheckpointId = u64;

/// A chunk's saved contents, a slot of the slab.
type ChunkPtr = *mut u64;

/// A word pointer the restore's worker threads share. Kept a pointer, not
/// cast to an address and back, so it keeps its provenance (Miri checks
/// every access through it under `-Zmiri-strict-provenance`).
#[derive(Clone, Copy)]
struct SharedPtr(*mut u64);
// SAFETY: each use states which thread alone writes through the pointer, and
// that nobody writes what the others read meanwhile.
unsafe impl Send for SharedPtr {}
unsafe impl Sync for SharedPtr {}
impl SharedPtr {
    /// Chunk `c` of the word space at `self`.
    fn chunk(self, c: u32) -> *mut u64 {
        self.0.wrapping_add((c as usize) * CHUNK_WORDS)
    }
}

/// Chunks are carved out of 1 MiB blocks and recycled through a free list:
/// the snapshot benchmark measured 1.24x overhead for 16 KB `malloc`s.
struct Slab {
    blocks: Vec<*mut u8>,
    free: Vec<ChunkPtr>,
    live: usize,
}

const SLAB_BLOCK_CHUNKS: usize = (1 << 20) / CHUNK_BYTES;

impl Slab {
    fn take(&mut self) -> ChunkPtr {
        if self.free.is_empty() {
            let block = os::alloc_zeroed(SLAB_BLOCK_CHUNKS * CHUNK_BYTES);
            self.blocks.push(block);
            for i in (0..SLAB_BLOCK_CHUNKS).rev() {
                // SAFETY: inside the block just mapped.
                self.free
                    .push(unsafe { block.add(i * CHUNK_BYTES) } as ChunkPtr);
            }
        }
        self.live += 1;
        self.free.pop().unwrap()
    }
    fn give(&mut self, p: ChunkPtr) {
        self.live -= 1;
        self.free.push(p);
    }

    /// Give the system back the resident pages of the blocks that hold
    /// only free chunks (an idle trim: BOX-MEMO.md §19.20; the slab keeps
    /// the most chunks a compile used, two to three times what the logs
    /// hold between compiles). A chunk taken there again reads zero, as a
    /// new block's do; its user writes all of it. The bytes given back.
    fn give_back(&mut self) -> usize {
        let page = os::page_size();
        let block = SLAB_BLOCK_CHUNKS * CHUNK_BYTES;
        if page < CHUNK_BYTES || !page.is_multiple_of(CHUNK_BYTES) || !block.is_multiple_of(page) {
            return 0;
        }
        let (per, pages) = (page / CHUNK_BYTES, block / page);
        let mut order: Vec<(usize, usize)> = self
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.addr(), i))
            .collect();
        order.sort_unstable();
        // the free chunks of each page of each block
        let mut free = vec![0u32; self.blocks.len() * pages];
        for &p in &self.free {
            let a = p as usize;
            let k = order.partition_point(|&(b, _)| b <= a) - 1;
            let (b, i) = order[k];
            free[i * pages + (a - b) / page] += 1;
        }
        let mut given = 0;
        for (i, &b) in self.blocks.iter().enumerate() {
            // (pages given back earlier, or never touched, are not again)
            let Some(res) = crate::memstat::resident_pages(b as *const u8, block) else {
                return given;
            };
            let gone = |pg: usize| res[pg] && free[i * pages + pg] as usize == per;
            let mut pg = 0;
            while pg < pages {
                if !gone(pg) {
                    pg += 1;
                    continue;
                }
                let start = pg;
                while pg < pages && gone(pg) {
                    pg += 1;
                }
                let len = (pg - start) * page;
                // SAFETY: whole pages of a block of the slab's own mapping
                // (`os::alloc_zeroed`) holding free chunks only, which
                // nothing reads before taking and writing them.
                if unsafe { os::zero_pages(b.add(start * page), len) } {
                    given += len;
                }
            }
        }
        given
    }
}

impl Drop for Slab {
    fn drop(&mut self) {
        for &b in &self.blocks {
            // SAFETY: each block came from os::alloc_zeroed with this length.
            unsafe { os::free(b, SLAB_BLOCK_CHUNKS * CHUNK_BYTES) };
        }
    }
}

const MASK_WORDS: usize = CHUNK_WORDS / 64;

// ---------------------------------------------------------------------------
// The words of a sealed log, packed
// ---------------------------------------------------------------------------
//
// A sealed log's words are the pre-images of TeX's memory words: two 32-bit
// halves each (`link`/`info`, a `scaled`, character and font codes), most of
// them small. Each half is stored in 0, 1, 2 or 4 bytes (zero, then the
// smallest sign-extended width that holds it), with a 2-bit tag; a word's two
// tags are one nibble. A delta's words are its nibbles (two to a byte), then
// the halves' bytes in the same order. On the documents measured this takes
// 0.50–0.58 of the 8 bytes a word took (docs/evidence/mem-footprint-2026-10-04/).
// Decoding a word needs the sizes of the words before it in its delta, which
// the nibbles give without touching their bytes.

/// Bytes a half takes, by its tag.
const HALF_LEN: [usize; 4] = [0, 1, 2, 4];

/// Bytes a word takes, by its nibble (the low half's tag, then the high half's).
const NIBBLE_LEN: [usize; 16] = {
    let mut t = [0usize; 16];
    let mut i = 0;
    while i < 16 {
        t[i] = HALF_LEN[i & 3] + HALF_LEN[i >> 2];
        i += 1;
    }
    t
};

/// A half's tag: 0 for zero, else 1, 2 or 3 as it takes 1, 2 or 4 bytes,
/// sign-extended. Without branches: the widths of TeX's halves vary from
/// word to word, and a branch on them mispredicts (lane COLD-FIRST: packing
/// was 2.6 % of a cold open's instructions on the PC).
#[inline]
fn half_tag(x: u32) -> usize {
    let v = x as i32;
    (v != 0) as usize + (v as i8 as i32 != v) as usize + (v as i16 as i32 != v) as usize
}

/// By tag: the shift that sign-extends a 4-byte load's low bytes, and the
/// mask that makes a zero half zero.
const HALF_SHIFT: [u32; 4] = [0, 24, 16, 0];
const HALF_MASK: [u32; 4] = [0, u32::MAX, u32::MAX, u32::MAX];

/// The half at `b[p..]` with tag `t`.
#[inline(always)]
fn get_half(b: &[u8], p: usize, t: usize) -> u32 {
    match b.get(p..p + 4) {
        // one load and two shifts, whatever the width
        Some(w) => {
            let raw = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            let s = HALF_SHIFT[t];
            (((raw << s) as i32 >> s) as u32) & HALF_MASK[t]
        }
        None => get_half_at_end(b, p, t),
    }
}

/// `get_half` in the last bytes of the log.
#[cold]
#[inline(never)]
fn get_half_at_end(b: &[u8], p: usize, t: usize) -> u32 {
    match t {
        0 => 0,
        1 => b[p] as i8 as i32 as u32,
        2 => i16::from_le_bytes([b[p], b[p + 1]]) as i32 as u32,
        _ => u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]),
    }
}

/// Append `vals`, packed, to `out`.
///
/// Each half is stored as all 4 of its bytes, of which its width keeps the
/// low ones; the next half's store, or the end of the packed bytes, covers
/// the rest. The stores go to the vector's spare capacity, without zeroing
/// it first, and each tag byte is written whole (two words' nibbles): every
/// byte up to the new length is written once, so the bytes are those of the
/// bounds-checked version (`packed_words_round_trip`), at a fraction of its
/// cost (lane BEAMER: the checkpoint at each page's shipout seals its log
/// with this, on an edit's path to the edited page).
fn pack_words(vals: &[u64], out: &mut Vec<u8>) {
    let t0 = out.len();
    let n = vals.len();
    let tags = n.div_ceil(2);
    // every half at its widest, plus the 4 bytes the last store may write
    // past the end
    out.reserve(tags + n * 8 + 4);
    // SAFETY: `out` has room for `tags + n * 8 + 4` more bytes. The tag
    // stores write `tags` bytes from `t0`; the half stores write 4 bytes at
    // `q`, which advances at most 8 bytes a word from `t0 + tags`, so the
    // last ends at most `t0 + tags + n * 8 + 4`. Every byte of
    // `t0..t0 + len` is written (a tag byte, or the low bytes of the half
    // store at or before it) before `set_len`.
    unsafe {
        let base = out.as_mut_ptr().add(t0);
        let mut q = base.add(tags);
        let half = |q: &mut *mut u8, h: u32| -> usize {
            let t = half_tag(h);
            std::ptr::write_unaligned(*q as *mut [u8; 4], h.to_le_bytes());
            *q = q.add(HALF_LEN[t]);
            t
        };
        let mut i = 0;
        while i < n {
            let x = *vals.get_unchecked(i);
            let tl = half(&mut q, x as u32);
            let th = half(&mut q, (x >> 32) as u32);
            let mut tag = (tl | th << 2) as u8;
            if let Some(&y) = vals.get(i + 1) {
                let tl = half(&mut q, y as u32);
                let th = half(&mut q, (y >> 32) as u32);
                tag |= ((tl | th << 2) as u8) << 4;
            }
            *base.add(i / 2) = tag;
            i += 2;
        }
        out.set_len(t0 + q.offset_from(base) as usize);
    }
}

/// The word at byte `p` of `b` with nibble `t`.
#[inline]
fn get_word(b: &[u8], p: usize, t: usize) -> u64 {
    let lo = get_half(b, p, t & 3);
    let hi = get_half(b, p + HALF_LEN[t & 3], t >> 2);
    lo as u64 | (hi as u64) << 32
}

/// One chunk of a sealed log: the words that differ between the state at
/// the log's checkpoint and the state at the next, as a bit mask; their
/// values at the log's checkpoint are packed at `Log::bytes[at..]`, in bit
/// order (`pack_words`).
#[derive(Clone, Copy)]
struct Delta {
    c: u32,
    at: u32,
    mask: [u64; MASK_WORDS],
}

impl Delta {
    fn len(&self) -> usize {
        self.mask.iter().map(|m| m.count_ones() as usize).sum()
    }

    /// The values of the words in `mask`, in bit order, into `out[..len]`.
    fn unpack(&self, bytes: &[u8], out: &mut [u64; CHUNK_WORDS]) {
        let n = self.len();
        let tags = self.at as usize;
        let mut p = tags + n.div_ceil(2);
        for (i, v) in out.iter_mut().enumerate().take(n) {
            let t = (bytes[tags + i / 2] >> ((i & 1) * 4)) as usize & 15;
            *v = get_word(bytes, p, t);
            p += NIBBLE_LEN[t];
        }
    }

    /// Bytes the packed words take.
    fn packed_len(&self, bytes: &[u8]) -> usize {
        let n = self.len();
        let tags = self.at as usize;
        let mut p = n.div_ceil(2);
        for i in 0..n {
            p += NIBBLE_LEN[(bytes[tags + i / 2] >> ((i & 1) * 4)) as usize & 15];
        }
        p
    }

    /// Rewind a chunk by this delta where an older entry has not already:
    /// write the words it holds that are not in `done` into `dst`, and add
    /// them to `done`. Applied from the oldest log on, this leaves each word
    /// at its value at the oldest log's checkpoint.
    ///
    /// Most deltas a rewind meets hold no word not done yet (a chunk
    /// written on every page: its oldest log gave every word the later ones
    /// hold), and `done` holds their mask already: that test is inlined into
    /// the callers' loops, the walk (`apply_needed`) is not.
    ///
    /// # Safety
    /// `dst` points at CHUNK_WORDS writable words.
    #[inline(always)]
    unsafe fn apply_under(&self, bytes: &[u8], dst: *mut u64, done: &mut [u64; MASK_WORDS]) {
        let need = [self.mask[0] & !done[0], self.mask[1] & !done[1]];
        if need[0] | need[1] != 0 {
            // SAFETY: the caller's.
            unsafe { self.apply_needed(bytes, dst, need) };
            done[0] |= self.mask[0];
            done[1] |= self.mask[1];
        }
    }

    /// `apply_under`'s writes: the words `need` (some of the mask's) into
    /// `dst`.
    ///
    /// # Safety
    /// `dst` points at CHUNK_WORDS writable words.
    #[inline(never)]
    unsafe fn apply_needed(&self, bytes: &[u8], dst: *mut u64, need: [u64; MASK_WORDS]) {
        // Walk the words in order up to the last one needed, decoding
        // only those (the others' sizes come from their nibbles).
        let n = self.len();
        let tags = self.at as usize;
        let mut p = tags + n.div_ceil(2);
        let mut i = 0usize;
        for mw in 0..MASK_WORDS {
            let mut m = self.mask[mw];
            let mut left = need[mw];
            while left != 0 {
                let b = m.trailing_zeros();
                let t = (bytes[tags + i / 2] >> ((i & 1) * 4)) as usize & 15;
                if left >> b & 1 == 1 {
                    *dst.add(mw * 64 + b as usize) = get_word(bytes, p, t);
                    left &= left - 1;
                }
                p += NIBBLE_LEN[t];
                i += 1;
                m &= m - 1;
            }
            i += m.count_ones() as usize;
            if mw + 1 < MASK_WORDS && need[mw + 1] != 0 {
                // the skipped rest of this mask word: their sizes
                let skip = m.count_ones() as usize;
                for k in i - skip..i {
                    p += NIBBLE_LEN[(bytes[tags + k / 2] >> ((k & 1) * 4)) as usize & 15];
                }
            }
        }
    }
}

/// A hint to bring the chunk at address `a` into the cache (a no-op where
/// there is no prefetch instruction to hand).
#[inline(always)]
fn prefetch_chunk(a: usize) {
    for line in (0..CHUNK_BYTES).step_by(64) {
        // (Miri cannot run inline assembly, and a hint changes nothing it checks.)
        #[cfg(all(target_arch = "aarch64", not(miri)))]
        // SAFETY: a prefetch never faults and has no other effect.
        unsafe {
            std::arch::asm!("prfm pldl1keep, [{0}]", in(reg) a + line, options(nostack, readonly, preserves_flags));
        }
        #[cfg(all(target_arch = "x86_64", not(miri)))]
        // SAFETY: as above.
        unsafe {
            std::arch::x86_64::_mm_prefetch::<{ std::arch::x86_64::_MM_HINT_T0 }>(
                (a + line) as *const i8,
            );
        }
        #[cfg(any(miri, not(any(target_arch = "aarch64", target_arch = "x86_64"))))]
        let _ = a + line;
    }
}

/// `Delta::apply_under` for a whole pre-image `src`.
///
/// # Safety
/// `dst` and `src` point at CHUNK_WORDS words each.
#[inline]
unsafe fn apply_whole_under(src: *const u64, dst: *mut u64, done: &mut [u64; MASK_WORDS]) {
    for (mw, d) in done.iter_mut().enumerate() {
        let mut need = !*d;
        while need != 0 {
            let b = mw * 64 + need.trailing_zeros() as usize;
            *dst.add(b) = *src.add(b);
            need &= need - 1;
        }
        *d = u64::MAX;
    }
}

/// The undo log of one checkpoint: how to get the state at the checkpoint
/// back from the state after it.
///
/// While the checkpoint is the newest the log is *open*: the barrier puts
/// each chunk's whole pre-image in `entries` the first time it is written.
/// The next checkpoint *seals* it: each pre-image becomes a [`Delta`]
/// against the chunk then (DESIGN.md §5.2's per-page deltas: most words of
/// a written chunk are unchanged at the next checkpoint, so a sealed log
/// holds a fraction of the bytes), sorted by chunk. A log is open (only
/// `entries`) or sealed (only `deltas`), never both.
#[derive(Default)]
struct Log {
    entries: Vec<(u32, ChunkPtr)>,
    deltas: Vec<Delta>,
    /// The deltas' words, packed (`pack_words`).
    bytes: Vec<u8>,
}

impl Log {
    /// The chunks the log holds.
    fn chunk_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries
            .iter()
            .map(|e| e.0)
            .chain(self.deltas.iter().map(|d| d.c))
    }

    /// Heap bytes of the sealed part.
    fn sealed_bytes(&self) -> usize {
        self.deltas.capacity() * std::mem::size_of::<Delta>() + self.bytes.capacity()
    }

    /// The words the deltas hold.
    fn words(&self) -> usize {
        self.deltas.iter().map(|d| d.len()).sum()
    }

    /// Edit the sealed log's delta of chunk `c` through `f`, which sees its
    /// mask and values (in bit order; both empty when the log holds no delta
    /// of `c`) and may change them, keeping one value per bit. Only that
    /// delta's bytes are packed again (the others' stay where they are), so
    /// an edit costs the delta, not the log. For the rare edits of a sealed
    /// log (`Arena::rewrite_span`), not for restores.
    fn edit_chunk(&mut self, c: u32, f: impl FnOnce(&mut [u64; MASK_WORDS], &mut Vec<u64>)) {
        let at = self.deltas.partition_point(|d| d.c < c);
        let found = self.deltas.get(at).is_some_and(|d| d.c == c);
        let (mut mask, mut vals, old) = if found {
            let d = self.deltas[at];
            let mut buf = [0u64; CHUNK_WORDS];
            d.unpack(&self.bytes, &mut buf);
            let n = d.len();
            let span = d.at as usize..d.at as usize + d.packed_len(&self.bytes);
            (d.mask, buf[..n].to_vec(), Some(span))
        } else {
            ([0u64; MASK_WORDS], Vec::new(), None)
        };
        f(&mut mask, &mut vals);
        debug_assert_eq!(
            vals.len(),
            mask.iter().map(|m| m.count_ones() as usize).sum::<usize>()
        );
        let mut packed = Vec::with_capacity(vals.len() * 9 / 2 + 1);
        pack_words(&vals, &mut packed);
        let empty = mask.iter().all(|&m| m == 0);
        match old {
            Some(span) => {
                let (from, old_len) = (span.start, span.len());
                // the bytes after it move by the change of its length
                let grow = packed.len() as i64 - old_len as i64;
                if empty {
                    self.bytes.drain(span);
                } else {
                    self.bytes.splice(span, packed);
                }
                let shift = if empty { -(old_len as i64) } else { grow };
                if shift != 0 {
                    for d in self.deltas.iter_mut() {
                        if d.at as usize > from {
                            d.at = (d.at as i64 + shift) as u32;
                        }
                    }
                }
                if empty {
                    self.deltas.remove(at);
                } else {
                    self.deltas[at].mask = mask;
                }
            }
            None if empty => {}
            None => {
                let pos = self.bytes.len() as u32;
                self.bytes.extend_from_slice(&packed);
                self.deltas.insert(at, Delta { c, at: pos, mask });
            }
        }
    }
}

/// Copies of chunks `cs` (sorted, distinct), each starting from `start(c)`
/// and rewound through `logs`: their values at the first log's checkpoint.
/// CHUNK_WORDS words per chunk, in `cs` order. (Oldest log first, each word
/// written once: see `Core::rewind`.)
fn rewound(
    nchunks: usize,
    cs: &[u32],
    start: &dyn Fn(u32) -> *const u64,
    logs: &[Log],
) -> Vec<u64> {
    rewound_until(nchunks, cs, start, logs, &mut || false).expect("never stopped")
}

/// [`rewound`], asking `stop` every [`STOP_LOGS`] logs (the convergence
/// test rewinds through the whole old future: 3,400 logs, 2.6 M entries,
/// ~17 ms on a 1,072-page document); `None` when it said to stop.
fn rewound_until(
    nchunks: usize,
    cs: &[u32],
    start: &dyn Fn(u32) -> *const u64,
    logs: &[Log],
    stop: &mut dyn FnMut() -> bool,
) -> Option<Vec<u64>> {
    let mut buf = vec![0u64; cs.len() * CHUNK_WORDS];
    for (i, &c) in cs.iter().enumerate() {
        // (the copy is tens of MB on a 1,000-page document: asked here too)
        if i % STOP_CHUNKS == STOP_CHUNKS - 1 && stop() {
            return None;
        }
        // SAFETY: `start` gives a whole chunk.
        let src = unsafe { std::slice::from_raw_parts(start(c), CHUNK_WORDS) };
        buf[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS].copy_from_slice(src);
    }
    // each wanted chunk's index in `cs` plus one, 0 for the others (a
    // lookup per entry, not a binary search)
    let mut slot = vec![0u32; nchunks];
    for (i, &c) in cs.iter().enumerate() {
        slot[c as usize] = i as u32 + 1;
    }
    let mut done = vec![[0u64; MASK_WORDS]; cs.len()];
    // a sealed log's deltas with a word not done yet: (delta, index in `cs`)
    let mut need: Vec<(u32, u32)> = Vec::new();
    for (k, log) in logs.iter().enumerate() {
        if k % STOP_LOGS == STOP_LOGS - 1 && stop() {
            return None;
        }
        for &(c, p) in &log.entries {
            let s = slot[c as usize] as usize;
            if s != 0 {
                let i = s - 1;
                // SAFETY: a slab chunk; a chunk of `buf`.
                unsafe {
                    apply_whole_under(p, buf.as_mut_ptr().add(i * CHUNK_WORDS), &mut done[i])
                };
            }
        }
        // Most deltas of wanted chunks hold no word not done yet
        // (`Delta::apply_under`): the scan only notes the others, and a
        // second loop applies them, so that the scan's loop makes no call.
        // A log holds each chunk once: no delta the scan meets changes what
        // another one of the log needs. (On Infinite Descent x2's late page
        // a convergence test meets 1.1 M deltas, 700,000 of wanted chunks,
        // 35,000 of them with a word to write.)
        need.clear();
        // (a few chunks are looked up in the log, whose deltas are sorted by
        // chunk, not found by going through it: `rewrite_span` rewinds one or
        // two chunks at a time, and a counter shifted by one is some 500 of
        // its calls, 2,800 M instructions on Infinite Descent's page 131)
        if cs.len() <= FEW_CHUNKS {
            for (i, &c) in cs.iter().enumerate() {
                let j = log.deltas.partition_point(|d| d.c < c);
                let wanted =
                    |d: &Delta| d.c == c && d.mask[0] & !done[i][0] | d.mask[1] & !done[i][1] != 0;
                if log.deltas.get(j).is_some_and(wanted) {
                    need.push((j as u32, i as u32));
                }
            }
        }
        let all = if cs.len() <= FEW_CHUNKS {
            &[][..]
        } else {
            &log.deltas[..]
        };
        for (j, d) in all.iter().enumerate() {
            let s = slot[d.c as usize] as usize;
            if s != 0 {
                let dn = &done[s - 1];
                if d.mask[0] & !dn[0] | d.mask[1] & !dn[1] != 0 {
                    need.push((j as u32, s as u32 - 1));
                }
            }
        }
        for &(j, i) in &need {
            let (d, i) = (&log.deltas[j as usize], i as usize);
            // SAFETY: a chunk of `buf`.
            unsafe {
                d.apply_under(
                    &log.bytes,
                    buf.as_mut_ptr().add(i * CHUNK_WORDS),
                    &mut done[i],
                )
            };
        }
    }
    Some(buf)
}

/// Up to so many chunks `rewound_until` looks each up in every log.
const FEW_CHUNKS: usize = 16;

/// Logs between two questions to `rewound_until`'s `stop` (under 0.1 ms; an
/// idle save's thread, in its slower class, takes about 0.5).
const STOP_LOGS: usize = 16;

/// Chunks copied between two questions to a `stop` (256 KB, tens of µs;
/// lane P4-TYPING-200WPM: `prepare_restore` held a keystroke 42 M cycles in
/// its copies, which asked nothing).
const STOP_CHUNKS: usize = if cfg!(miri) {
    // Miri runs the tests at a fiftieth of their size (tests::space), with
    // fewer chunks than 256: as with PARALLEL_MIN, a lower bar keeps the
    // questions inside the copies, and the stopped preparations they leave,
    // under its checks.
    2
} else {
    256
};

/// `older` then `newer`, two adjacent sealed logs, as one: the state at
/// `older`'s checkpoint from the state after `newer`'s. Where both hold a
/// word, `older`'s value wins.
fn merge_sealed(older: &Log, newer: &Log) -> Log {
    let mut deltas = Vec::with_capacity(older.deltas.len() + newer.deltas.len());
    let mut bytes = Vec::with_capacity(older.bytes.len() + newer.bytes.len());
    // a delta of one log alone keeps its packed bytes as they are
    let copy = |d: &Delta, from: &[u8], bytes: &mut Vec<u8>| -> Delta {
        let at = bytes.len();
        let n = d.packed_len(from);
        bytes.extend_from_slice(&from[d.at as usize..d.at as usize + n]);
        Delta {
            c: d.c,
            at: at as u32,
            mask: d.mask,
        }
    };
    let (mut xv, mut yv) = ([0u64; CHUNK_WORDS], [0u64; CHUNK_WORDS]);
    let mut vals: Vec<u64> = Vec::with_capacity(CHUNK_WORDS);
    let (mut i, mut j) = (0, 0);
    let (a, b) = (&older.deltas, &newer.deltas);
    while i < a.len() || j < b.len() {
        if j == b.len() || (i < a.len() && a[i].c < b[j].c) {
            deltas.push(copy(&a[i], &older.bytes, &mut bytes));
            i += 1;
        } else if i == a.len() || b[j].c < a[i].c {
            deltas.push(copy(&b[j], &newer.bytes, &mut bytes));
            j += 1;
        } else if b[j].mask[0] & !a[i].mask[0] == 0 && b[j].mask[1] & !a[i].mask[1] == 0 {
            // (every word of the newer delta is in the older one, whose
            // value wins: the older delta as it is. Most are: a chunk
            // written on every page is in every log, the older side of a
            // retention's merges grows to hold all of its words, and
            // unpacking and packing them again was 60 % of thinning the
            // old run behind a pass of Infinite Descent x2)
            deltas.push(copy(&a[i], &older.bytes, &mut bytes));
            i += 1;
            j += 1;
        } else {
            let (x, y) = (&a[i], &b[j]);
            x.unpack(&older.bytes, &mut xv);
            y.unpack(&newer.bytes, &mut yv);
            let at = bytes.len();
            let (mut kx, mut ky) = (0usize, 0usize);
            let mut mask = [0u64; MASK_WORDS];
            vals.clear();
            for (mw, m) in mask.iter_mut().enumerate() {
                let (mx, my) = (x.mask[mw], y.mask[mw]);
                *m = mx | my;
                let mut all = mx | my;
                while all != 0 {
                    let bitv = all.isolate_lowest_one();
                    let (in_x, in_y) = (mx & bitv != 0, my & bitv != 0);
                    if in_x {
                        vals.push(xv[kx]);
                        kx += 1;
                        if in_y {
                            ky += 1;
                        }
                    } else {
                        vals.push(yv[ky]);
                        ky += 1;
                    }
                    all &= all - 1;
                }
            }
            pack_words(&vals, &mut bytes);
            deltas.push(Delta {
                c: x.c,
                at: at as u32,
                mask,
            });
            i += 1;
            j += 1;
        }
    }
    deltas.shrink_to_fit();
    bytes.shrink_to_fit();
    Log {
        entries: Vec::new(),
        deltas,
        bytes,
    }
}

/// The old run's future, detached by a branching restore until the new run
/// converges (`converge`) or is abandoned (`drop_branch`).
pub struct Branch {
    /// Old checkpoints from the restore target (first) to the old newest.
    ids: Vec<CheckpointId>,
    logs: Vec<Log>,
    /// The live contents, at the moment of the restore, of every chunk the
    /// restore overwrote: the old run's latest state.
    redo: Vec<(u32, ChunkPtr)>,
}

// SAFETY: a branch owns its slab chunks; nothing else points at them.
unsafe impl Send for Branch {}

impl Branch {
    pub fn ids(&self) -> &[CheckpointId] {
        &self.ids
    }
    /// The bytes the branch holds: its logs (an open one's whole chunks,
    /// the sealed ones' deltas) and its redo copies.
    pub fn bytes(&self) -> usize {
        self.logs
            .iter()
            .map(|l| l.sealed_bytes() + l.entries.len() * CHUNK_BYTES)
            .sum::<usize>()
            + self.redo.len() * CHUNK_BYTES
    }
    pub fn redo_chunks(&self) -> usize {
        self.redo.len()
    }
}

pub(crate) struct Core {
    /// The mapping as `mmap` returned it, and its length.
    map: *mut u8,
    map_len: usize,
    /// The space: `map` rounded up to a chunk boundary.
    base: *mut u8,
    bytes: usize,
    nchunks: usize,
    /// One flag byte per chunk: nonzero means its pre-image is already in
    /// the open log (or there is no checkpoint yet), so writes may go
    /// straight through. A byte rather than a bit, so that the barrier is a
    /// single load: see `Arr::touch`.
    saved: *mut u8,
    /// One byte per chunk: ever written. A chunk never written is still
    /// all zero, so hashing and persisting the space skip it.
    touched: Vec<u8>,
    ids: Vec<CheckpointId>,
    logs: Vec<Log>,
    next_id: CheckpointId,
    mark: Vec<u64>,
    /// Scratch for `rewind`: a chunk's index among the chunks it restores.
    slot: Vec<u32>,
    slab: Slab,
    /// Chunks copied by the barrier since the space was made.
    pub slow_path: u64,
    /// Workers for deep restores (0 = one per available core, up to 8).
    pub threads: usize,
    /// Heap bytes of every sealed log, the core's and detached branches'.
    sealed_bytes: usize,
    /// A restore worked out ahead of time (`prepare_restore`, `reattach`).
    prepared: Option<Prepared>,
    /// One `prepare_restore` stopped before it was done (`PartPrep`).
    part: Option<PartPrep>,
    /// `reattach` leaves a prepared restore to its target (default on;
    /// `FLASHTEX_NO_PREPARE=1` turns it off, for A/B).
    prepare_on_reattach: bool,
    /// Bumped by every change to the logs' contents that keeps the
    /// checkpoint list (`Arena::rewrite_span`): a `Prepared` from before it
    /// is stale.
    history_gen: u64,
    /// The buffer of the last `Prepared` a restore used, kept for the next
    /// `reattach`'s: a fresh one of megabytes faults its pages in at every
    /// abandoned compile (1 ms of a typed key's 2 on a 1,000-page
    /// document, lane T7-LAST12). At most [`SPARE_MAX`] bytes.
    spare: Vec<u64>,
    /// A `reattach_lazy` whose redo is not copied in yet (`Lazy`).
    lazy: Option<Lazy>,
    /// A second prepared restore (`prepare_also`): a READ-REVALIDATE
    /// compile restores twice, to `P0` and, after the comparison held and
    /// the reattach, to `P2` (`incr::Session::prepare_next`). The first
    /// takes `prepared`, the second this. Its redo is not made ahead
    /// (`Prepared::pre` empty): the restore to `P0`, the run and the
    /// reattach between them clear the barrier's flags, which say whether a
    /// redo made ahead still holds.
    also: Option<Prepared>,
    /// `prepare_go_on` makes no redo ahead (`prepare_also`).
    no_pre: bool,
    /// The next `restore_branch`'s second target (`Arena::restore_via`):
    /// a READ-REVALIDATE compile restores to `P0`, then to `P2`.
    via: Option<CheckpointId>,
    /// The newest checkpoint, when `checkpoint_nested` took it: the log
    /// before it is still open.
    nested: Option<CheckpointId>,
    /// Logs `prepare_go_on` has rewound through, over the core's life (a
    /// count the tests read).
    prep_logs: u64,
}

/// A reattach whose last step waits (`Core::reattach_lazy`, lane T7-MARGIN):
/// the checkpoints and logs are the old run's again, but the live space is
/// still the restore target's, and the old run's latest value of each chunk
/// it differs in is `redo` (the branch's redo, as the restore that detached
/// it saved them). An abandoned compile is followed at once by a restore,
/// nearly always to that same target (typing: the same paragraph again),
/// which then takes `redo` back as its own (`restore_branch`): the copies
/// in and out, a prepared restore's and its redo's (4 x the redo's chunks,
/// 1.9 ms of a key on full-1000 typing on the M5 Pro), are not made. A
/// restore to a checkpoint before the target (`restore_before_lazy`), or to
/// a prepared one after it (`restore_after_lazy`), takes the redo as it is
/// too. Any other change of the space first makes the reattach whole
/// (`materialize`): every method of the arena that changes it, and the
/// barrier's first write to a chunk (`Core::save`: the barrier's flags are
/// all clear meanwhile). The methods that read it assert there is none
/// (`Arena::live`).
struct Lazy {
    target: CheckpointId,
    redo: Vec<(u32, ChunkPtr)>,
}

/// The largest buffer `Core::spare` keeps.
const SPARE_MAX: usize = 64 << 20;

/// The state at checkpoint `id` of the chunks the logs from `id` on hold,
/// worked out while the engine was idle: a later `restore_branch(id)` of
/// the same history copies these in instead of rewinding the logs (on a
/// 1,000-page document, thousands of logs and millions of entries after an
/// early page). Valid while the checkpoint list is `ids` and no log was
/// changed in place (`history_gen`); the open log may have grown since
/// (its new chunks had no history after `id`: their pre-images are their
/// values there).
struct Prepared {
    id: CheckpointId,
    ids: Vec<CheckpointId>,
    history_gen: u64,
    cs: Vec<u32>,
    buf: Vec<u64>,
    /// The redo made ahead too (lane P4-PAGE-COST): for each of `cs` not
    /// written since the last checkpoint when it was prepared, a slab chunk
    /// holding the live chunk then (else null). A chunk the barrier has not
    /// saved since is still that at the restore; one it has is copied again.
    /// Empty: none made.
    pre: Vec<ChunkPtr>,
}

/// A `prepare_restore` that newer work stopped (a keystroke): how far it
/// got, kept so that the next `prepare_restore` to the same target goes on
/// from there instead of starting again (lane P4-TYPING-200WPM (a): on
/// *Infinite Descent* a preparation takes 300 to 600 ms and the next
/// keystroke came first, every time). The restore itself goes on from there
/// only once the rewind is done, and else drops it: a plain restore costs
/// less (`restore_branch`). Valid while
/// `Prepared` would be: the same target, the checkpoint list `ids`, no log
/// changed in place (`history_gen`); the open log may grow meanwhile, as
/// it may after a whole preparation, and is rewound through last (its
/// entries hold the chunks' values at the newest checkpoint, which a chunk
/// copied before or after its first write since then both end with).
/// Anything else discards it.
struct PartPrep {
    id: CheckpointId,
    ids: Vec<CheckpointId>,
    history_gen: u64,
    /// Logs from the target's on looked through for their chunks.
    collected: usize,
    /// The chunks found (sorted once all are found), and their bits.
    cs: Vec<u32>,
    seen: Vec<u64>,
    sorted: bool,
    /// The copies: how many taken from the live space, then the logs
    /// rewound through (oldest first), with each word's done bits.
    copied: usize,
    buf: Vec<u64>,
    done: Vec<[u64; MASK_WORDS]>,
    rewound: usize,
    /// `Prepared::pre`, as far as it got.
    pre: Vec<ChunkPtr>,
    /// A second target later in the chain (`prepare_restores`), and how
    /// many logs from the first target lie before it (0: none). The logs
    /// are then looked through and rewound from the second target's on
    /// first, which gives the second restore's chunks (`also`), and then
    /// the logs before it, each word's done bits cleared, which gives the
    /// first's: one pass through the logs after the second target instead
    /// of two (lane speed-3: 2 x 28 ms after every key on *Infinite
    /// Descent* x2).
    second: Option<CheckpointId>,
    split: usize,
    /// The chunks the logs from the second target on hold: how many of
    /// `cs` were found in them (before `cs` is sorted), then those, sorted.
    n2: usize,
    cs2: Vec<u32>,
    /// The second restore's chunks, rewound (once the logs from the second
    /// target on are).
    buf2: Option<Vec<u64>>,
    /// Each chunk's index in `cs` (once sorted), for the rewind's entries.
    slot: Vec<u32>,
}

#[inline(always)]
fn bit(bits: &[u64], c: usize) -> bool {
    bits[c >> 6] & (1u64 << (c & 63)) != 0
}
#[inline(always)]
fn set_bit(bits: &mut [u64], c: usize) {
    bits[c >> 6] |= 1u64 << (c & 63);
}

impl Core {
    fn saved(&mut self) -> &mut [u8] {
        // SAFETY: `saved` is an allocation of `nchunks` bytes owned by the core.
        unsafe { std::slice::from_raw_parts_mut(self.saved, self.nchunks) }
    }

    fn saved_ref(&self) -> &[u8] {
        // SAFETY: as `saved`.
        unsafe { std::slice::from_raw_parts(self.saved, self.nchunks) }
    }

    fn chunk_ptr(&self, c: usize) -> *mut u64 {
        debug_assert!(c < self.nchunks);
        // SAFETY: c < nchunks, so the chunk lies inside the mapping.
        unsafe { self.base.add(c << CHUNK_SHIFT) as *mut u64 }
    }

    #[inline(never)]
    #[cold]
    fn save(&mut self, c: usize) {
        if self.lazy.is_some() {
            self.materialize();
            if self.saved()[c] != 0 {
                return;
            }
        }
        self.touched[c] = 1;
        self.saved()[c] = 1;
        if self.logs.is_empty() {
            // No checkpoint yet: the chunk is only noted as written.
            return;
        }
        let dst = self.slab.take();
        // SAFETY: both are CHUNK_WORDS-word ranges of distinct allocations.
        unsafe { std::ptr::copy_nonoverlapping(self.chunk_ptr(c), dst, CHUNK_WORDS) };
        self.logs.last_mut().unwrap().entries.push((c as u32, dst));
        self.slow_path += 1;
    }

    fn clear_saved(&mut self) {
        self.saved().fill(0);
    }

    fn checkpoint(&mut self) -> CheckpointId {
        self.unnest();
        if let Some(i) = self.logs.len().checked_sub(1) {
            self.seal(i);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.ids.push(id);
        self.logs.push(Log::default());
        self.clear_saved();
        id
    }

    /// A checkpoint its taker drops again soon (`drop_newest`), within one
    /// stretch of the run: the intrinsics verifier's, one per check. It
    /// leaves the open log open (`nested`), where `checkpoint` seals it:
    /// the drop then puts the new log's pre-images of chunks the old one
    /// lacks into it, instead of making the old one open again from its
    /// seal (#2141: on a resident run each check sealed, and rewound, every
    /// chunk written since the last page's checkpoint). Any other change to
    /// the checkpoints first seals it as `checkpoint` would have
    /// (`unnest`); in between, every rewind and view reads an open log as
    /// it reads a sealed one (both rewind a chunk to its value at the
    /// log's checkpoint).
    fn checkpoint_nested(&mut self) -> CheckpointId {
        self.unnest();
        if self.logs.is_empty() {
            return self.checkpoint();
        }
        let id = self.checkpoint_unsealed();
        self.nested = Some(id);
        id
    }

    /// `checkpoint` without sealing the open log.
    fn checkpoint_unsealed(&mut self) -> CheckpointId {
        let id = self.next_id;
        self.next_id += 1;
        self.ids.push(id);
        self.logs.push(Log::default());
        self.clear_saved();
        id
    }

    /// Seal the log a nested checkpoint left open (`checkpoint_nested`)
    /// against the state at that checkpoint, as `checkpoint` would have.
    fn unnest(&mut self) {
        let Some(id) = self.nested.take() else {
            return;
        };
        let k = self.index_of(id).expect("a nested checkpoint is retained");
        debug_assert!(k > 0 && k + 1 == self.ids.len(), "nested is the newest");
        let i = k - 1;
        if self.logs[i].entries.is_empty() {
            return;
        }
        self.logs[i].entries.sort_unstable_by_key(|e| e.0);
        let cs: Vec<u32> = self.logs[i].entries.iter().map(|e| e.0).collect();
        let live = |c: u32| self.chunk_ptr(c as usize) as *const u64;
        let at = rewound(self.nchunks, &cs, &live, &self.logs[k..]);
        self.seal_against(i, Some(&at));
    }

    /// Seal open log `i` against the live space, which is the state at the
    /// next checkpoint: each whole pre-image becomes the words that differ.
    fn seal(&mut self, i: usize) {
        self.seal_against(i, None)
    }

    /// [`seal`](Self::seal) against `at` (the state at the next checkpoint
    /// of each chunk of the log, in chunk order, CHUNK_WORDS words each)
    /// instead of the live space.
    fn seal_against(&mut self, i: usize, at: Option<&[u64]>) {
        let _m = crate::memstat::scope(crate::memstat::tag::LOG);
        let mut entries = std::mem::take(&mut self.logs[i].entries);
        if entries.is_empty() {
            return;
        }
        debug_assert!(self.logs[i].deltas.is_empty(), "sealing a sealed log");
        entries.sort_unstable_by_key(|e| e.0);
        let mut deltas = Vec::with_capacity(entries.len());
        let mut bytes = Vec::with_capacity(entries.len() * CHUNK_WORDS / 2);
        let mut vals: Vec<u64> = Vec::with_capacity(CHUNK_WORDS);
        // The two chunks of each entry are mostly not in the cache any more
        // (the page wrote them long ago): ask for the next ones early. On the
        // 953-page benchmark this cut the seal from 0.31 to 0.20 ms a page.
        let base = self.base as usize;
        let prefetch = |k: usize| {
            if let Some(&(c, p)) = entries.get(k) {
                prefetch_chunk(p as usize);
                if at.is_none() {
                    prefetch_chunk(base + ((c as usize) << CHUNK_SHIFT));
                }
            }
        };
        prefetch(0);
        prefetch(1);
        for (k, &(c, p)) in entries.iter().enumerate() {
            prefetch(k + 2);
            // SAFETY: a slab chunk and a live chunk, CHUNK_WORDS words each.
            let (old, now) = unsafe {
                (
                    std::slice::from_raw_parts(p as *const u64, CHUNK_WORDS),
                    match at {
                        Some(b) => &b[k * CHUNK_WORDS..(k + 1) * CHUNK_WORDS],
                        None => std::slice::from_raw_parts(
                            self.chunk_ptr(c as usize) as *const u64,
                            CHUNK_WORDS,
                        ),
                    },
                )
            };
            // Blocks of 8 words: most are unchanged, and the test for that
            // vectorises; only the others are compared word by word.
            let mut mask = [0u64; MASK_WORDS];
            for blk in 0..CHUNK_WORDS / 8 {
                let (o, n) = (&old[blk * 8..blk * 8 + 8], &now[blk * 8..blk * 8 + 8]);
                let mut acc = 0u64;
                for k in 0..8 {
                    acc |= o[k] ^ n[k];
                }
                if acc != 0 {
                    let mut bits = 0u64;
                    for k in 0..8 {
                        bits |= ((o[k] != n[k]) as u64) << k;
                    }
                    mask[blk / 8] |= bits << ((blk % 8) * 8);
                }
            }
            if mask.iter().any(|&m| m != 0) {
                let at = bytes.len();
                vals.clear();
                for (mw, &m0) in mask.iter().enumerate() {
                    let mut m = m0;
                    while m != 0 {
                        vals.push(old[mw * 64 + m.trailing_zeros() as usize]);
                        m &= m - 1;
                    }
                }
                pack_words(&vals, &mut bytes);
                deltas.push(Delta {
                    c,
                    at: at as u32,
                    mask,
                });
            }
            self.slab.give(p);
        }
        deltas.shrink_to_fit();
        bytes.shrink_to_fit();
        let log = &mut self.logs[i];
        log.deltas = deltas;
        log.bytes = bytes;
        self.sealed_bytes += log.sealed_bytes();
    }

    fn index_of(&self, id: CheckpointId) -> Option<usize> {
        self.ids.iter().rposition(|&x| x == id)
    }

    fn workers(&self) -> usize {
        if self.threads > 0 {
            self.threads
        } else {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .min(8)
        }
    }

    /// Put the state at the first of `logs`' checkpoints into the live
    /// space. With `capture`, first copy every chunk that changes into a
    /// fresh slab chunk (the redo log: the state being left).
    ///
    /// A word's value at the first checkpoint is the one its oldest entry
    /// in `logs` holds (a whole pre-image or a delta), else the live one.
    /// So the logs are applied from the oldest on, each word written once
    /// and every later entry for it skipped: a restore across hundreds of
    /// pages that keep rewriting the same two thousand chunks writes each
    /// word once instead of once per page.
    fn rewind(&mut self, logs: &[Log], capture: bool) -> Vec<(u32, ChunkPtr)> {
        let mut mark = std::mem::take(&mut self.mark);
        mark.fill(0);
        let mut cs: Vec<u32> = Vec::new();
        let mut entries = 0usize;
        for log in logs {
            entries += log.entries.len() + log.deltas.len();
            for c in log.chunk_ids() {
                if !bit(&mark, c as usize) {
                    set_bit(&mut mark, c as usize);
                    cs.push(c);
                }
            }
        }
        self.mark = mark;
        cs.sort_unstable();
        let mut slot = std::mem::take(&mut self.slot);
        for (i, &c) in cs.iter().enumerate() {
            slot[c as usize] = i as u32;
        }
        let redo: Vec<(u32, ChunkPtr)> = if capture {
            cs.iter().map(|&c| (c, self.slab.take())).collect()
        } else {
            Vec::new()
        };
        let base = SharedPtr(self.base as *mut u64);
        let redo_at: Vec<SharedPtr> = redo.iter().map(|&(_, p)| SharedPtr(p)).collect();
        let n = cs.len();
        // Contiguous chunk ranges, one per worker, each with its own words
        // done so far.
        let workers = if entries < PARALLEL_MIN && n < PARALLEL_MIN {
            1
        } else {
            self.workers().max(1)
        };
        let mut done = vec![[0u64; MASK_WORDS]; n];
        let mut parts: Vec<&mut [[u64; MASK_WORDS]]> = Vec::with_capacity(workers);
        {
            let mut rest: &mut [[u64; MASK_WORDS]] = &mut done;
            for w in 0..workers {
                let len = (w + 1) * n / workers - w * n / workers;
                let (a, b) = rest.split_at_mut(len);
                parts.push(a);
                rest = b;
            }
        }
        /// The logs, shared read-only by the workers.
        struct Shared<'a>(&'a [Log]);
        // SAFETY: nobody writes the logs (or the slab chunks their entries
        // point at) during a restore.
        unsafe impl Sync for Shared<'_> {}
        impl<'a> Shared<'a> {
            fn get(&self) -> &'a [Log] {
                self.0
            }
        }
        let shared = Shared(logs);
        let (cs, slot_r) = (&cs, &slot);
        let job = |w: usize, done: &mut [[u64; MASK_WORDS]]| {
            let logs = shared.get();
            let (i0, i1) = (w * n / workers, (w + 1) * n / workers);
            if i0 == i1 {
                return;
            }
            let lo = cs[i0];
            let hi = if i1 == n { u32::MAX } else { cs[i1] };
            if capture {
                for i in i0..i1 {
                    // SAFETY: a live chunk and its own redo chunk.
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            base.chunk(cs[i]) as *const u64,
                            redo_at[i].0,
                            CHUNK_WORDS,
                        )
                    };
                }
            }
            for log in logs {
                for &(c, p) in &log.entries {
                    if c < lo || c >= hi {
                        continue;
                    }
                    let dn = &mut done[slot_r[c as usize] as usize - i0];
                    let live = base.chunk(c);
                    // SAFETY: this worker alone writes chunks in [lo, hi);
                    // `p` is a whole slab chunk.
                    unsafe { apply_whole_under(p, live, dn) };
                }
                let from = log.deltas.partition_point(|d| d.c < lo);
                for d in &log.deltas[from..] {
                    if d.c >= hi {
                        break;
                    }
                    let dn = &mut done[slot_r[d.c as usize] as usize - i0];
                    let live = base.chunk(d.c);
                    // SAFETY: as above.
                    unsafe { d.apply_under(&log.bytes, live, dn) };
                }
            }
        };
        if workers == 1 {
            job(0, parts.pop().unwrap());
        } else {
            std::thread::scope(|s| {
                for (w, part) in parts.into_iter().enumerate() {
                    let job = &job;
                    s.spawn(move || {
                        // (short, and a keystroke may come to wait for it)
                        crate::sched::set(crate::sched::Work::Key);
                        job(w, part)
                    });
                }
            });
        }
        self.slot = slot;
        redo
    }

    /// Work out `restore_branch(id)`'s rewind ahead of time
    /// (`Prepared`), asking `stop` as it goes: false if it stopped or `id`
    /// is not in the live chain. Stopped, what it did is kept (`PartPrep`):
    /// the next call for the same target goes on from there, and so does
    /// the restore once the rewind is done.
    fn prepare_restore(&mut self, id: CheckpointId, stop: &mut dyn FnMut() -> bool) -> bool {
        self.prepare_restore_then(id, None, stop)
    }

    /// `prepare_restore(id)`, and with `second` (a checkpoint after `id` in
    /// the live chain) `prepare_also(second)` in the same pass
    /// (`PartPrep::second`): true when the first is prepared, the second
    /// then too.
    fn prepare_restore_then(
        &mut self,
        id: CheckpointId,
        second: Option<CheckpointId>,
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        self.unnest();
        let _m = crate::memstat::scope(crate::memstat::tag::PREPARE);
        self.set_prepared(None);
        let part = match self.take_part(id) {
            Some(p) if p.second != second => {
                self.give_pre(p.pre);
                None
            }
            p => p,
        };
        let Some(k) = self.index_of(id) else {
            if let Some(p) = part {
                self.give_pre(p.pre);
            }
            return false;
        };
        let split = match second.and_then(|s| self.index_of(s)) {
            Some(k2) if k2 > k => k2 - k,
            _ => 0,
        };
        let second = second.filter(|_| split > 0);
        if second.is_some() {
            self.set_also(None);
        }
        let mut p = part.unwrap_or_else(|| PartPrep {
            id,
            ids: self.ids.clone(),
            history_gen: self.history_gen,
            collected: 0,
            cs: Vec::new(),
            seen: vec![0u64; self.nchunks.div_ceil(64)],
            sorted: false,
            copied: 0,
            buf: Vec::new(),
            done: Vec::new(),
            rewound: 0,
            pre: Vec::new(),
            second,
            split,
            n2: 0,
            cs2: Vec::new(),
            buf2: None,
            slot: Vec::new(),
        });
        if self.prepare_go_on(&mut p, k, stop) {
            self.finish_part(p);
            true
        } else {
            self.part = Some(p);
            false
        }
    }

    /// A `PartPrep` whose `prepare_go_on` is done: the prepared restore,
    /// and the second one if it has one (`also`).
    fn finish_part(&mut self, p: PartPrep) {
        if let (Some(second), Some(buf2)) = (p.second, p.buf2) {
            self.set_also(Some(Prepared {
                id: second,
                ids: p.ids.clone(),
                history_gen: p.history_gen,
                cs: p.cs2,
                buf: buf2,
                pre: Vec::new(),
            }));
        }
        self.prepared = Some(Prepared {
            id: p.id,
            ids: p.ids,
            history_gen: p.history_gen,
            cs: p.cs,
            buf: p.buf,
            pre: p.pre,
        });
    }

    /// The logs in the order `prepare_go_on` goes through them: the `j`th
    /// of the `n` from index `k` on (`PartPrep::split`: the second target's
    /// on first, then those before it).
    fn prep_order(k: usize, n: usize, split: usize, j: usize) -> usize {
        if split == 0 {
            k + j
        } else if j < n - split {
            k + split + j
        } else {
            k + j - (n - split)
        }
    }

    /// Give back a kept `PartPrep`, if any: its copies were made from logs
    /// that are being replaced. (`take_part`'s check of the checkpoint list
    /// would not always catch it: a `reattach` of a branch holding only its
    /// target, with no checkpoint taken while it was detached, leaves the
    /// same list over other logs and another live state.)
    fn drop_part(&mut self) {
        if let Some(p) = self.part.take() {
            self.give_pre(p.pre);
        }
    }

    /// The kept `PartPrep` if it is for `id` and still valid; any other is
    /// given back.
    fn take_part(&mut self, id: CheckpointId) -> Option<PartPrep> {
        let p = self.part.take()?;
        if p.id == id && p.ids == self.ids && p.history_gen == self.history_gen {
            return Some(p);
        }
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            eprintln!(
                "[arena] stopped preparation for {} not used for {id} (same ids {}: {} vs {}, gen {} vs {})",
                p.id,
                p.ids == self.ids,
                p.ids.len(),
                self.ids.len(),
                p.history_gen,
                self.history_gen
            );
        }
        self.give_pre(p.pre);
        None
    }

    /// `prepare_restore`'s work on `p` (the logs from index `k` on), from
    /// where it stopped last: true when done, false when `stop` said to
    /// stop (`p` holds how far it got).
    fn prepare_go_on(
        &mut self,
        p: &mut PartPrep,
        k: usize,
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        // the chunks the logs from the target's on hold
        let n = self.logs.len() - k;
        let split = p.split;
        while p.collected < n {
            if p.collected % STOP_LOGS == STOP_LOGS - 1 && stop() {
                return false;
            }
            for c in self.logs[Self::prep_order(k, n, split, p.collected)].chunk_ids() {
                if !bit(&p.seen, c as usize) {
                    set_bit(&mut p.seen, c as usize);
                    p.cs.push(c);
                }
            }
            p.collected += 1;
            if split > 0 && p.collected == n - split {
                p.n2 = p.cs.len();
            }
        }
        if !p.sorted {
            if split > 0 {
                p.cs2 = p.cs[..p.n2].to_vec();
                p.cs2.sort_unstable();
            }
            p.cs.sort_unstable();
            p.buf = vec![0u64; p.cs.len() * CHUNK_WORDS];
            p.done = vec![[0u64; MASK_WORDS]; p.cs.len()];
            // (a lookup per entry below, not a binary search; zeroed pages
            // the kernel maps lazily: only those the chunks touch)
            p.slot = vec![0u32; self.nchunks];
            for (i, &c) in p.cs.iter().enumerate() {
                p.slot[c as usize] = i as u32;
            }
            p.sorted = true;
        }
        // their live copies
        while p.copied < p.cs.len() {
            if p.copied % STOP_CHUNKS == STOP_CHUNKS - 1 && stop() {
                return false;
            }
            let (i, c) = (p.copied, p.cs[p.copied]);
            // (from the mapping's own pointer, not an integer: strict
            // provenance, as the restores' workers since #1493)
            let live = self.chunk_ptr(c as usize) as *const u64;
            // SAFETY: a whole live chunk.
            let src = unsafe { std::slice::from_raw_parts(live, CHUNK_WORDS) };
            p.buf[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS].copy_from_slice(src);
            p.copied += 1;
        }
        // rewound through the logs, oldest first, each word once (as
        // `rewound_until`; the open log last, whole, as it is now)
        while p.rewound < n {
            if split > 0 && p.rewound == n - split && p.buf2.is_none() {
                // the logs from the second target on rewound: its chunks
                // as they were there; then the logs before it, from the
                // start (each word's oldest pre-image among them wins)
                let mut b2 = vec![0u64; p.cs2.len() * CHUNK_WORDS];
                for (j, &c) in p.cs2.iter().enumerate() {
                    let i = p.slot[c as usize] as usize;
                    b2[j * CHUNK_WORDS..(j + 1) * CHUNK_WORDS]
                        .copy_from_slice(&p.buf[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS]);
                }
                p.buf2 = Some(b2);
                p.done.fill([0u64; MASK_WORDS]);
            }
            if p.rewound % STOP_LOGS == STOP_LOGS - 1 && stop() {
                return false;
            }
            self.prep_logs += 1;
            let log = &self.logs[Self::prep_order(k, n, split, p.rewound)];
            for &(c, q) in &log.entries {
                if bit(&p.seen, c as usize) {
                    let i = p.slot[c as usize] as usize;
                    // SAFETY: a slab chunk; a chunk of `buf`.
                    unsafe {
                        apply_whole_under(
                            q,
                            p.buf.as_mut_ptr().add(i * CHUNK_WORDS),
                            &mut p.done[i],
                        )
                    };
                }
            }
            for d in &log.deltas {
                if bit(&p.seen, d.c as usize) {
                    let i = p.slot[d.c as usize] as usize;
                    // SAFETY: a chunk of `buf`.
                    unsafe {
                        d.apply_under(
                            &log.bytes,
                            p.buf.as_mut_ptr().add(i * CHUNK_WORDS),
                            &mut p.done[i],
                        )
                    };
                }
            }
            p.rewound += 1;
        }
        // the redo made ahead
        while !self.no_pre && p.pre.len() < p.cs.len() {
            if !p.pre.is_empty() && stop() {
                return false;
            }
            let from = p.pre.len();
            let to = (from + STOP_CHUNKS).min(p.cs.len());
            let more = self.pre_redo(&p.cs[from..to]);
            p.pre.extend(more);
        }
        p.done = Vec::new();
        p.seen = Vec::new();
        p.slot = Vec::new();
        true
    }

    /// `Prepared::pre` for chunks `cs`: a copy of each live chunk the
    /// barrier has not saved since the last checkpoint.
    fn pre_redo(&mut self, cs: &[u32]) -> Vec<ChunkPtr> {
        let mut pre = Vec::with_capacity(cs.len());
        for &c in cs {
            if self.saved()[c as usize] != 0 {
                pre.push(std::ptr::null_mut());
                continue;
            }
            let d = self.slab.take();
            // SAFETY: a live chunk and a slab chunk, CHUNK_WORDS words each.
            unsafe { std::ptr::copy_nonoverlapping(self.chunk_ptr(c as usize), d, CHUNK_WORDS) };
            pre.push(d);
        }
        pre
    }

    /// Replace the prepared restore, giving the old one's redo chunks back.
    fn set_prepared(&mut self, p: Option<Prepared>) {
        if let Some(old) = std::mem::replace(&mut self.prepared, p) {
            self.give_pre(old.pre);
        }
    }

    /// `prepare_restore` to `id` into the second slot (`also`), the first
    /// and a stopped preparation left as they are; no redo made ahead. A
    /// preparation `stop` ends is dropped (false).
    fn prepare_also(&mut self, id: CheckpointId, stop: &mut dyn FnMut() -> bool) -> bool {
        self.unnest();
        let keep = (self.prepared.take(), self.part.take());
        self.no_pre = true;
        let ok = self.prepare_restore(id, stop);
        self.no_pre = false;
        let got = self.prepared.take();
        self.drop_part();
        (self.prepared, self.part) = keep;
        self.set_also(got.filter(|_| ok));
        ok
    }

    fn set_also(&mut self, p: Option<Prepared>) {
        if let Some(old) = std::mem::replace(&mut self.also, p) {
            self.give_pre(old.pre);
        }
    }

    fn give_pre(&mut self, pre: Vec<ChunkPtr>) {
        for d in pre {
            if !d.is_null() {
                self.slab.give(d);
            }
        }
    }

    /// `rewind(logs from p.id on, true)` from a `Prepared`: save the live
    /// chunks it will change (the redo), copy in the prepared ones and, for
    /// chunks the open log `open` took since, their pre-images there.
    fn rewind_prepared(&mut self, p: &Prepared, open: Option<&Log>) -> Vec<(u32, ChunkPtr)> {
        let base = SharedPtr(self.base as *mut u64);
        let mut extra: Vec<(u32, ChunkPtr)> = vec![];
        if let Some(o) = open {
            for &(c, q) in &o.entries {
                if p.cs.binary_search(&c).is_err() {
                    extra.push((c, q));
                }
            }
        }
        let mut redo: Vec<(u32, ChunkPtr)> = Vec::with_capacity(p.cs.len() + extra.len());
        // whether each redo chunk still needs the live chunk copied in (not
        // when `Prepared::pre` made it and the chunk is unchanged since)
        let mut fresh: Vec<bool> = Vec::with_capacity(p.cs.len() + extra.len());
        for (i, &c) in p.cs.iter().enumerate() {
            match p.pre.get(i).copied().filter(|d| !d.is_null()) {
                Some(d) => {
                    redo.push((c, d));
                    fresh.push(self.saved()[c as usize] != 0);
                }
                None => {
                    redo.push((c, self.slab.take()));
                    fresh.push(true);
                }
            }
        }
        for &(c, _) in &extra {
            redo.push((c, self.slab.take()));
            fresh.push(true);
        }
        let work: Vec<(SharedPtr, SharedPtr, SharedPtr, bool)> = redo
            .iter()
            .enumerate()
            .map(|(i, &(c, r))| {
                let src = if i < p.cs.len() {
                    p.buf[i * CHUNK_WORDS..].as_ptr() as *mut u64
                } else {
                    extra[i - p.cs.len()].1
                };
                (
                    SharedPtr(base.chunk(c)),
                    SharedPtr(r),
                    SharedPtr(src),
                    fresh[i],
                )
            })
            .collect();
        let job = |k: usize| {
            let (live, r, src, fresh) = work[k];
            // SAFETY: distinct live chunks, their own redo chunks, and
            // sources nobody writes meanwhile (the prepared buffer, the open
            // log's slab chunks).
            unsafe {
                if fresh {
                    std::ptr::copy_nonoverlapping(live.0 as *const u64, r.0, CHUNK_WORDS);
                }
                std::ptr::copy_nonoverlapping(src.0 as *const u64, live.0, CHUNK_WORDS);
            }
        };
        run_jobs(work.len(), self.workers(), &job);
        redo
    }

    /// Copy whole chunks into the live space.
    fn copy_in(&mut self, chunks: &[(u32, ChunkPtr)]) {
        let base = SharedPtr(self.base as *mut u64);
        let work: Vec<(SharedPtr, SharedPtr)> = chunks
            .iter()
            .map(|&(c, p)| (SharedPtr(base.chunk(c)), SharedPtr(p)))
            .collect();
        let job = |k: usize| {
            let (live, src) = work[k];
            // SAFETY: distinct live chunks; sources are slab chunks nobody
            // writes meanwhile.
            unsafe { std::ptr::copy_nonoverlapping(src.0 as *const u64, live.0, CHUNK_WORDS) };
        };
        run_jobs(work.len(), self.workers(), &job);
    }

    fn free_log(&mut self, log: Log) {
        self.sealed_bytes -= log.sealed_bytes();
        for (_, p) in log.entries {
            self.slab.give(p);
        }
    }

    /// Restore to `id` and discard every later checkpoint (the plain restart).
    fn restore_discard(&mut self, id: CheckpointId) -> Result<(), String> {
        self.via = None;
        self.drop_part();
        self.set_also(None);
        let k = self
            .index_of(id)
            .ok_or_else(|| format!("checkpoint {id} is not retained"))?;
        if self.nested.is_some_and(|n| n != id) {
            // an older checkpoint: the log left open goes with the later ones
            self.nested = None;
        }
        let later = self.logs.split_off(k);
        self.ids.truncate(k + 1);
        self.rewind(&later, false);
        for log in later {
            self.free_log(log);
        }
        self.logs.push(Log::default());
        self.clear_saved();
        Ok(())
    }

    /// Restore to `id`, keeping the old run's later checkpoints and a redo
    /// log so that `converge` can jump back to the old run's latest state.
    fn restore_branch(&mut self, id: CheckpointId) -> Result<Branch, String> {
        let via = self.via.take();
        self.unnest();
        if self.lazy.as_ref().is_some_and(|l| l.target == id) {
            return self.restore_lazy();
        }
        if let Some(b) = self.restore_before_lazy(id) {
            return b;
        }
        if let Some(b) = self.restore_after_lazy(id) {
            return b;
        }
        self.materialize();
        if let Some(b) = self.restore_by_way_of(id, via) {
            return b;
        }
        let k = self
            .index_of(id)
            .ok_or_else(|| format!("checkpoint {id} is not retained"))?;
        let mut prepared = self.prepared.take();
        // a preparation newer work stopped: finished here, from where it got
        // (a whole one, when there is one, is newer: `prepare_restore` drops
        // the other kind) -- once its rewind is done. Before that, going on
        // costs more than the plain restore: the rest of a serial rewind
        // into a copy of every chunk, then the copies in, against `rewind`'s
        // one parallel pass over the live space (measured on Infinite
        // Descent x2 with 60 ms between keys: the restore's engine-thread
        // instructions 82 M plain, 358 M going on from early parts).
        match self.take_part(id) {
            Some(p) if prepared.is_some() => self.give_pre(p.pre),
            Some(p) if p.rewound < self.logs.len() - k => {
                if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
                    eprintln!(
                        "[arena] preparation for {id} dropped: {}/{} logs rewound",
                        p.rewound,
                        self.logs.len() - k
                    );
                }
                self.give_pre(p.pre);
            }
            Some(mut p) => {
                if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
                    eprintln!(
                        "[arena] preparation for {id} goes on (logs {}/{} looked through, \
                         {}/{} copied, {} rewound, {} redo)",
                        p.collected,
                        self.logs.len() - k,
                        p.copied,
                        p.cs.len(),
                        p.rewound,
                        p.pre.len()
                    );
                }
                if self.prepare_go_on(&mut p, k, &mut || false) {
                    // (and the second restore's, if it has one: `also`)
                    self.finish_part(p);
                    prepared = self.prepared.take();
                } else {
                    // (not reached: nothing asks it to stop)
                    self.give_pre(p.pre);
                }
            }
            None => {}
        }
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            match &prepared {
                Some(p) => eprintln!(
                    "[arena] prepared for {} (gen {} vs {}, same ids {}: {} vs {})",
                    p.id,
                    p.history_gen,
                    self.history_gen,
                    p.ids == self.ids,
                    p.ids.len(),
                    self.ids.len()
                ),
                None => eprintln!("[arena] nothing prepared"),
            }
        }
        // (a READ-REVALIDATE compile's second restore: `also`)
        let prepared = if prepared.as_ref().is_none_or(|p| p.id != id)
            && self.also.as_ref().is_some_and(|a| a.id == id)
        {
            if let Some(p) = prepared {
                self.give_pre(p.pre);
            }
            if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
                eprintln!("[arena] the second prepared restore is for {id}");
            }
            self.also.take()
        } else {
            prepared
        };
        let prepared = match prepared {
            Some(p) if p.id == id && p.history_gen == self.history_gen && p.ids == self.ids => {
                Some(p)
            }
            Some(p) => {
                self.give_pre(p.pre);
                None
            }
            None => None,
        };
        if let Some(p) = &prepared {
            if std::env::var_os("FLASHTEX_VERIFY_PREPARED").is_some() {
                if let Err(e) = self.verify_prepared_use(p, k) {
                    // (a verify mode: loud, so that a sweep fails)
                    eprintln!("{e}");
                    std::process::abort();
                }
            }
        }
        let old_logs = self.logs.split_off(k);
        let old_ids = self.ids.split_off(k);
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            eprintln!(
                "[arena] restore to {id}: {} ({} logs)",
                match &prepared {
                    Some(p) => format!("prepared, {} chunks", p.cs.len()),
                    None => "rewound".into(),
                },
                self.logs.len() - k
            );
        }
        let redo = match prepared {
            Some(p) => {
                let redo = self.rewind_prepared(&p, old_logs.last());
                if p.buf.capacity() * 8 <= SPARE_MAX && p.buf.capacity() > self.spare.capacity() {
                    self.spare = p.buf;
                }
                redo
            }
            None => self.rewind(&old_logs, true),
        };
        self.ids.push(old_ids[0]);
        self.logs.push(Log::default());
        self.clear_saved();
        Ok(Branch {
            ids: old_ids,
            logs: old_logs,
            redo,
        })
    }

    /// `restore_branch` to a lazy reattach's target (`Lazy`): the live
    /// space is that state already, untouched since (a write would have
    /// made the reattach whole), and the redo the old run's latest values
    /// of exactly the chunks the logs from the target on hold (the logs a
    /// branch's `retain_branch` merged hold the same chunks). So the
    /// branch is detached again as it was, with nothing copied: the same
    /// checkpoints, logs and redo values a whole reattach and a restore
    /// leave.
    fn restore_lazy(&mut self) -> Result<Branch, String> {
        let Lazy { target, redo } = self.lazy.take().ok_or("no lazy reattach")?;
        let k = self
            .index_of(target)
            .ok_or_else(|| format!("checkpoint {target} is not retained"))?;
        self.drop_part();
        self.set_prepared(None);
        let old_logs = self.logs.split_off(k);
        let old_ids = self.ids.split_off(k);
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            eprintln!(
                "[arena] restore to {target}: the lazy reattach's redo taken back ({} chunks, {} logs)",
                redo.len(),
                old_logs.len()
            );
        }
        self.ids.push(old_ids[0]);
        self.logs.push(Log::default());
        self.clear_saved();
        Ok(Branch {
            ids: old_ids,
            logs: old_logs,
            redo,
        })
    }

    /// `restore_branch` to `id`, a checkpoint before a lazy reattach's
    /// target (`Lazy`), without making the reattach whole: `None` when there
    /// is no lazy reattach or `id` is not before its target. The live space
    /// is the target's state, so the state at `id` is the logs from `id` to
    /// the target rewound (a few, against the hundreds to the document's end
    /// that `materialize` and a plain restore copy in and rewind again), and
    /// the branch's redo is the lazy redo (the old run's latest value of
    /// each chunk the logs from the target on hold) and, for the chunks only
    /// the logs before the target hold, their live values: the old run's
    /// latest too, since nothing after the target wrote them. Typing
    /// (lane SPEED, 2026-12-12): a key that came while the last compile
    /// still ran abandons it lazily at that compile's last restore, `P2` of
    /// a READ-REVALIDATE; this compile restores to `P0` first, before it
    /// (on Infinite Descent x2's late page 3 logs before it, 300 after).
    /// The target's state is a prepared restore there for free, kept for
    /// the compile's second restore (`also`), as `materialize` would have
    /// left it in `prepared` (where the restore to `P0` dropped it).
    fn restore_before_lazy(&mut self, id: CheckpointId) -> Option<Result<Branch, String>> {
        let target = self.lazy.as_ref()?.target;
        let k = self.index_of(id)?;
        let kt = self.index_of(target)?;
        if k >= kt {
            return None;
        }
        let Lazy { target, redo } = self.lazy.take()?;
        let t0 = std::time::Instant::now();
        self.drop_part();
        self.set_prepared(None);
        // (the second restore's: no redo made ahead, as `prepare_also`'s)
        let also = (self.prepare_on_reattach && self.also.as_ref().is_none_or(|a| a.id != target))
            .then(|| {
                let mut cs: Vec<u32> = redo.iter().map(|&(c, _)| c).collect();
                cs.sort_unstable();
                let mut buf = Vec::with_capacity(cs.len() * CHUNK_WORDS);
                for &c in &cs {
                    // SAFETY: a live chunk of CHUNK_WORDS words.
                    let src = unsafe {
                        std::slice::from_raw_parts(self.chunk_ptr(c as usize), CHUNK_WORDS)
                    };
                    buf.extend_from_slice(src);
                }
                Prepared {
                    id: target,
                    ids: self.ids.clone(),
                    history_gen: self.history_gen,
                    cs,
                    buf,
                    pre: Vec::new(),
                }
            });
        let old_logs = self.logs.split_off(k);
        let old_ids = self.ids.split_off(k);
        let before = self.rewind(&old_logs[..kt - k], true);
        let n_before = before.len();
        let mut mark = std::mem::take(&mut self.mark);
        mark.fill(0);
        for &(c, _) in &redo {
            set_bit(&mut mark, c as usize);
        }
        let mut all = redo;
        for (c, p) in before {
            if bit(&mark, c as usize) {
                self.slab.give(p);
            } else {
                all.push((c, p));
            }
        }
        self.mark = mark;
        all.sort_unstable_by_key(|&(c, _)| c);
        self.ids.push(old_ids[0]);
        self.logs.push(Log::default());
        self.clear_saved();
        if also.is_some() {
            self.set_also(also);
        }
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            eprintln!(
                "[arena] restore to {id} before the lazy reattach's target {target}: {} logs rewound \
                 ({n_before} chunks), redo {} chunks, {:.2} ms",
                kt - k,
                all.len(),
                t0.elapsed().as_secs_f64() * 1e3
            );
        }
        Some(Ok(Branch {
            ids: old_ids,
            logs: old_logs,
            redo: all,
        }))
    }

    /// `restore_branch` to `id` when a second restore, to the later `via`,
    /// will follow and neither is prepared: to `via` first, its branch
    /// reattached lazily, then to `id` before it (`restore_before_lazy`),
    /// which leaves the state at `via` as the second prepared restore
    /// (`also`). The logs are rewound once, as the plain restore to `id`
    /// does, and the second restore copies the state in
    /// (`restore_after_lazy`) instead of making the reattach between them
    /// whole and rewinding the logs from `via` to the document's end again.
    /// Typing 150 ms apart on Infinite Descent x2's late page (lane SPEED,
    /// 2026-12-12): each key comes before the last compile's background
    /// work ends, so nothing is prepared, and the second restore's undo was
    /// 2.8 ms.
    fn restore_by_way_of(
        &mut self,
        id: CheckpointId,
        via: Option<CheckpointId>,
    ) -> Option<Result<Branch, String>> {
        let h = via?;
        if !self.prepare_on_reattach
            || self.prepared.as_ref().is_some_and(|p| self.holds(p, id))
            || self
                .also
                .as_ref()
                .is_some_and(|p| self.holds(p, id) || self.holds(p, h))
        {
            return None;
        }
        if self.index_of(id)? >= self.index_of(h)? {
            return None;
        }
        let b = match self.restore_branch(h) {
            Ok(b) => b,
            Err(e) => return Some(Err(e)),
        };
        if let Err(e) = self.reattach_lazy(b) {
            return Some(Err(e));
        }
        Some(match self.restore_before_lazy(id) {
            Some(r) => r,
            // (not reached: `id` is before the lazy target `h`)
            None => {
                self.materialize();
                Err(format!("restore to {id} by way of {h}: no lazy reattach"))
            }
        })
    }

    /// Whether `p` is a valid prepared restore to `id` (`Prepared`).
    fn holds(&self, p: &Prepared, id: CheckpointId) -> bool {
        p.id == id && p.history_gen == self.history_gen && p.ids == self.ids
    }

    /// Whether `restore_branch(id)` keeps a lazy reattach lazy until it
    /// restores: to its target (`restore_lazy`), to a checkpoint before it
    /// (`restore_before_lazy`) or to one after it that a valid preparation
    /// covers (`restore_after_lazy`, which may still find it cannot and
    /// make the reattach whole itself).
    fn restores_lazily(&self, id: CheckpointId) -> bool {
        let Some(l) = &self.lazy else {
            return false;
        };
        if l.target == id {
            return true;
        }
        let (Some(k), Some(kt)) = (self.index_of(id), self.index_of(l.target)) else {
            return false;
        };
        k < kt
            || self.also.as_ref().is_some_and(|p| self.holds(p, id))
            || self.prepared.as_ref().is_some_and(|p| self.holds(p, id))
    }

    /// `restore_branch` to `id`, a checkpoint after a lazy reattach's target
    /// (`Lazy`), from a prepared restore to `id` (`also`, else `prepared`),
    /// without making the reattach whole: `None` when there is no lazy
    /// reattach, `id` is not after its target, or no valid preparation for
    /// `id` holds what it needs. The live space is the target's state and the
    /// lazy redo the old run's latest value of each chunk the logs from the
    /// target on hold, which include the logs from `id` on: the state at `id`
    /// is the preparation's chunks (with the open log's pre-images of chunks
    /// it took since, as `rewind_prepared`), the lazy redo's other chunks (no
    /// log from `id` on holds them: nothing wrote them after `id`) and the
    /// live space's elsewhere; the branch's redo is the lazy redo's part for
    /// the logs from `id` on. Typing (lane SPEED, 2026-12-12): a
    /// READ-REVALIDATE compile's second restore, to `P2`, comes after the
    /// comparison held and the old run was reattached lazily at `P0`; making
    /// that whole copied in the old run's latest state (9,400 chunks on
    /// Infinite Descent x2's late page), prepared a restore to `P0` from it
    /// and made the restore's redo again, all to be copied over at once.
    fn restore_after_lazy(&mut self, id: CheckpointId) -> Option<Result<Branch, String>> {
        let target = self.lazy.as_ref()?.target;
        let k = self.index_of(id)?;
        let kt = self.index_of(target)?;
        if k <= kt {
            return None;
        }
        let from_also = self.also.as_ref().is_some_and(|p| self.holds(p, id));
        if !from_also && !self.prepared.as_ref().is_some_and(|p| self.holds(p, id)) {
            return None;
        }
        let t0 = std::time::Instant::now();
        let p = if from_also {
            self.also.as_ref()?
        } else {
            self.prepared.as_ref()?
        };
        // the open log's chunks the preparation lacks (taken since)
        let open = self.logs.last()?;
        let extra: Vec<(u32, ChunkPtr)> = open
            .entries
            .iter()
            .filter(|&&(c, _)| p.cs.binary_search(&c).is_err())
            .copied()
            .collect();
        let mut lr: Vec<(u32, ChunkPtr)> = std::mem::take(&mut self.lazy.as_mut()?.redo);
        lr.sort_unstable_by_key(|&(c, _)| c);
        let at = |c: u32| lr.binary_search_by_key(&c, |&(x, _)| x).ok();
        // (every chunk of the logs from `id` on has its latest value in the
        // lazy redo; one that does not is left to the plain restore)
        if p.cs
            .iter()
            .chain(extra.iter().map(|(c, _)| c))
            .any(|&c| at(c).is_none())
        {
            self.lazy.as_mut()?.redo = lr;
            return None;
        }
        let mut p = if from_also {
            self.also.take()?
        } else {
            self.prepared.take()?
        };
        self.lazy = None;
        self.drop_part();
        if from_also {
            self.set_prepared(None);
        }
        // (its redo made ahead is the live chunks' at the preparation: the
        // lazy redo is the branch's)
        self.give_pre(std::mem::take(&mut p.pre));
        let at = |c: u32| at(c).expect("every chunk was looked up above");
        let mut in_branch = vec![false; lr.len()];
        let mut redo: Vec<(u32, ChunkPtr)> = Vec::with_capacity(p.cs.len() + extra.len());
        let mut copies: Vec<(u32, ChunkPtr)> = Vec::with_capacity(lr.len() + extra.len());
        for (i, &c) in p.cs.iter().enumerate() {
            let j = at(c);
            in_branch[j] = true;
            redo.push(lr[j]);
            copies.push((c, p.buf[i * CHUNK_WORDS..].as_ptr() as *mut u64));
        }
        for &(c, q) in &extra {
            let j = at(c);
            in_branch[j] = true;
            redo.push(lr[j]);
            copies.push((c, q));
        }
        let mut free = vec![];
        for (j, &(c, q)) in lr.iter().enumerate() {
            if !in_branch[j] {
                copies.push((c, q));
                free.push(q);
            }
        }
        self.copy_in(&copies);
        for q in free {
            self.slab.give(q);
        }
        let n_copies = copies.len();
        drop(copies);
        if p.buf.capacity() * 8 <= SPARE_MAX && p.buf.capacity() > self.spare.capacity() {
            self.spare = p.buf;
        }
        let old_logs = self.logs.split_off(k);
        let old_ids = self.ids.split_off(k);
        self.ids.push(old_ids[0]);
        self.logs.push(Log::default());
        self.clear_saved();
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            eprintln!(
                "[arena] restore to {id} after the lazy reattach's target {target}: prepared ({}), \
                 {n_copies} chunks in, redo {} chunks, {:.2} ms",
                if from_also { "also" } else { "first" },
                redo.len(),
                t0.elapsed().as_secs_f64() * 1e3
            );
        }
        Some(Ok(Branch {
            ids: old_ids,
            logs: old_logs,
            redo,
        }))
    }

    /// The convergence jump (DESIGN.md §5.3): the live state equals the old
    /// run's state at `old`, and the newest checkpoint was taken there with
    /// nothing written since. Jump to the old run's latest state and keep its
    /// checkpoints from `old` on.
    fn converge(&mut self, branch: Branch, old: CheckpointId) -> Result<(), String> {
        self.unnest();
        self.drop_part();
        self.set_also(None);
        let Some(j) = branch.ids.iter().position(|&x| x == old) else {
            let b = branch;
            self.drop_branch(b);
            return Err(format!("checkpoint {old} is not in the detached branch"));
        };
        if !self.logs.last().is_some_and(|l| l.entries.is_empty()) {
            self.drop_branch(branch);
            return Err(
                "take a checkpoint at the convergence point, and write nothing, before converging"
                    .into(),
            );
        }
        self.ids.pop();
        if let Some(l) = self.logs.pop() {
            self.free_log(l);
        }
        let Branch {
            mut ids,
            mut logs,
            redo,
        } = branch;
        let keep_ids = ids.split_off(j);
        let keep_logs = logs.split_off(j);
        for log in logs {
            self.free_log(log);
        }
        // The redo is the old run's latest state of every chunk it wrote
        // after the restore target. All of it goes in: where the old run
        // wrote nothing after `old`, that is its state at `old`, which the
        // live state equals (the precondition), so the copy changes
        // nothing. Telling those chunks apart went through every kept log's
        // chunks: 11 M instructions at each jump on Infinite Descent x2's
        // late pages (739,000 chunk ids in 187 logs), to leave out 1-7 of
        // 8,500. `FLASHTEX_VERIFY_JUMP` still tells them apart and checks
        // that each equals the live chunk.
        if verify_jump() {
            let mut mark = std::mem::take(&mut self.mark);
            mark.fill(0);
            for log in &keep_logs {
                for c in log.chunk_ids() {
                    set_bit(&mut mark, c as usize);
                }
            }
            for &(c, p) in &redo {
                // SAFETY: a live chunk and a slab chunk of CHUNK_WORDS words.
                let (live, kept) = unsafe {
                    (
                        std::slice::from_raw_parts(self.chunk_ptr(c as usize), CHUNK_WORDS),
                        std::slice::from_raw_parts(p as *const u64, CHUNK_WORDS),
                    )
                };
                if !bit(&mark, c as usize) && live != kept {
                    eprintln!(
                        "FLASHTEX_VERIFY_JUMP: chunk {c}, which the old run did not write after checkpoint {old}, differs from the live state's"
                    );
                    std::process::abort();
                }
            }
            self.mark = mark;
        }
        self.copy_in(&redo);
        for (_, p) in redo {
            self.slab.give(p);
        }
        self.ids.extend(keep_ids);
        self.logs.extend(keep_logs);
        self.clear_saved();
        let open: Vec<usize> = self
            .logs
            .last()
            .map(|l| l.entries.iter().map(|&(c, _)| c as usize).collect())
            .unwrap_or_default();
        let saved = self.saved();
        for c in open {
            saved[c] = 1;
        }
        Ok(())
    }

    /// Abandon the run since `restore_branch` detached `branch`: rewind
    /// the new run's writes back to the restore target, then take the old
    /// run's latest state (the redo log) and its checkpoints back -- as if
    /// the restore had not happened.
    fn reattach(&mut self, branch: Branch) -> Result<(), String> {
        self.unnest();
        self.reattach_lazy(branch)?;
        self.materialize();
        Ok(())
    }

    /// `reattach` but its last step, the old run's latest state copied in
    /// (`Lazy`): the restore target's state stays live until
    /// `materialize`, or until a `restore_branch` takes the redo back (to the
    /// target, a checkpoint before it, or a prepared one after it).
    fn reattach_lazy(&mut self, branch: Branch) -> Result<(), String> {
        self.unnest();
        self.materialize();
        self.drop_part();
        let t0 = std::time::Instant::now();
        let target = *branch.ids.first().ok_or("empty branch")?;
        let Some(k) = self.index_of(target) else {
            self.drop_branch(branch);
            return Err(format!("restore target {target} is not in the live chain"));
        };
        let later = self.logs.split_off(k);
        self.ids.truncate(k);
        self.rewind(&later, false);
        for log in later {
            self.free_log(log);
        }
        let t_rewind = t0.elapsed();
        let Branch { ids, logs, redo } = branch;
        self.set_prepared(None);
        self.ids.extend(ids);
        self.logs.extend(logs);
        // (every flag clear: the barrier's first write to any chunk
        // materializes, `save`)
        self.clear_saved();
        self.lazy = Some(Lazy { target, redo });
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            eprintln!(
                "[arena] reattach: rewind {:.2} ms, redo of {} chunks waits",
                t_rewind.as_secs_f64() * 1e3,
                self.lazy.as_ref().map_or(0, |l| l.redo.len())
            );
        }
        Ok(())
    }

    /// Make a lazy reattach whole (`Lazy`): the old run's latest state
    /// copied in, the open log's chunks flagged as saved, and the prepared
    /// restore to the target `reattach` leaves.
    fn materialize(&mut self) {
        let Some(Lazy { target, redo }) = self.lazy.take() else {
            return;
        };
        let t0 = std::time::Instant::now();
        // The live state is the target's now. The chunks the branch's logs
        // hold are the redo's (the restore that detached the branch saved
        // each chunk those logs hold, and nothing else): their values here
        // are a prepared restore to the target (`Prepared`, as
        // `prepare_restore` would work it out from the reattached logs), so
        // that the next restore there -- the next keystroke in the same
        // paragraph, after a preempted compile was abandoned -- copies them
        // in instead of rewinding the logs to the document's end.
        let prepared = if self.prepare_on_reattach {
            let mut cs: Vec<u32> = redo.iter().map(|&(c, _)| c).collect();
            cs.sort_unstable();
            let mut buf = std::mem::take(&mut self.spare);
            buf.clear();
            buf.reserve(cs.len() * CHUNK_WORDS);
            for &c in &cs {
                // SAFETY: a live chunk of CHUNK_WORDS words.
                let src =
                    unsafe { std::slice::from_raw_parts(self.chunk_ptr(c as usize), CHUNK_WORDS) };
                buf.extend_from_slice(src);
            }
            Some((cs, buf))
        } else {
            None
        };
        let t_pre = t0.elapsed();
        self.copy_in(&redo);
        let n_redo = redo.len();
        for (_, p) in redo {
            self.slab.give(p);
        }
        let t_copy = t0.elapsed();
        self.clear_saved();
        let open: Vec<usize> = self
            .logs
            .last()
            .map(|l| l.entries.iter().map(|&(c, _)| c as usize).collect())
            .unwrap_or_default();
        let saved = self.saved();
        for c in open {
            saved[c] = 1;
        }
        let prepared = prepared.map(|(cs, buf)| {
            let pre = self.pre_redo(&cs);
            Prepared {
                id: target,
                ids: self.ids.clone(),
                history_gen: self.history_gen,
                cs,
                buf,
                pre,
            }
        });
        self.set_prepared(prepared);
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
            eprintln!(
                "[arena] reattach made whole: prepare copy {:.2}, redo in {:.2} ({n_redo} chunks), rest {:.2} ms",
                ms(t_pre),
                ms(t_copy - t_pre),
                ms(t0.elapsed() - t_copy)
            );
        }
        if std::env::var_os("FLASHTEX_VERIFY_PREPARED").is_some() {
            if let Err(e) = self.verify_prepared() {
                // (a verify mode: loud, so that a sweep fails)
                eprintln!("{e}");
                std::process::abort();
            }
        }
    }

    /// `FLASHTEX_VERIFY_PREPARED`, where `restore_branch` uses `p` (the
    /// logs from index `k` on): it holds every chunk the sealed logs from
    /// its checkpoint on hold, and only chunks those logs or the open one
    /// hold (the open log may have taken new chunks since: their pre-images
    /// there are their values at the checkpoint, `rewind_prepared`); each
    /// chunk is what rewinding the logs as they are now gives; and each
    /// redo made ahead of a chunk the barrier has not saved since is the
    /// live chunk.
    fn verify_prepared_use(&self, p: &Prepared, k: usize) -> Result<(), String> {
        let logs = &self.logs[k..];
        let (sealed, open) = logs.split_at(logs.len().saturating_sub(1));
        let mut must: Vec<u32> = sealed.iter().flat_map(|l| l.chunk_ids()).collect();
        must.sort_unstable();
        must.dedup();
        if let Some(c) = must.iter().find(|c| p.cs.binary_search(c).is_err()) {
            return Err(format!(
                "FLASHTEX_VERIFY_PREPARED: chunk {c} of a sealed log is not prepared"
            ));
        }
        let mut open_ids: Vec<u32> = open.iter().flat_map(|l| l.chunk_ids()).collect();
        open_ids.sort_unstable();
        let held = |c: &u32| must.binary_search(c).is_ok() || open_ids.binary_search(c).is_ok();
        if let Some(c) = p.cs.iter().find(|c| !held(c)) {
            return Err(format!(
                "FLASHTEX_VERIFY_PREPARED: chunk {c} is prepared, no log holds it"
            ));
        }
        let live = |c: u32| self.chunk_ptr(c as usize) as *const u64;
        if rewound(self.nchunks, &p.cs, &live, logs) != p.buf {
            return Err(
                "FLASHTEX_VERIFY_PREPARED: a prepared chunk differs from the rewound one".into(),
            );
        }
        let saved = self.saved_ref();
        for (i, &d) in p.pre.iter().enumerate() {
            let c = p.cs[i] as usize;
            if d.is_null() || saved[c] != 0 {
                continue;
            }
            // SAFETY: a slab chunk and a live chunk, CHUNK_WORDS words each.
            let (a, b) = unsafe {
                (
                    std::slice::from_raw_parts(d as *const u64, CHUNK_WORDS),
                    std::slice::from_raw_parts(self.chunk_ptr(c), CHUNK_WORDS),
                )
            };
            if a != b {
                return Err(format!(
                    "FLASHTEX_VERIFY_PREPARED: the redo made ahead of chunk {c} is stale"
                ));
            }
        }
        Ok(())
    }

    /// `FLASHTEX_VERIFY_PREPARED`: the prepared restore holds exactly the
    /// chunks the logs from its checkpoint on hold, each as rewinding those
    /// logs gives it.
    fn verify_prepared(&self) -> Result<(), String> {
        let Some(p) = &self.prepared else {
            return Ok(());
        };
        let k = self
            .index_of(p.id)
            .ok_or("verify: the prepared checkpoint is gone")?;
        let mut cs: Vec<u32> = self.logs[k..].iter().flat_map(|l| l.chunk_ids()).collect();
        cs.sort_unstable();
        cs.dedup();
        if cs != p.cs {
            return Err(format!(
                "FLASHTEX_VERIFY_PREPARED: {} chunks prepared, the logs hold {}",
                p.cs.len(),
                cs.len()
            ));
        }
        let live = |c: u32| self.chunk_ptr(c as usize) as *const u64;
        if rewound(self.nchunks, &cs, &live, &self.logs[k..]) != p.buf {
            return Err(
                "FLASHTEX_VERIFY_PREPARED: a prepared chunk differs from the rewound one".into(),
            );
        }
        Ok(())
    }

    fn drop_branch(&mut self, b: Branch) {
        for log in b.logs {
            self.free_log(log);
        }
        for (_, p) in b.redo {
            self.slab.give(p);
        }
    }

    /// `retain` for a detached branch (the old run's future): drop every
    /// checkpoint of `b` that `keep` rejects, except its first (the restore
    /// target, in the live chain too) and its newest, merging each dropped
    /// log into its predecessor. What the branch is for stays exact: the
    /// old run's state at every checkpoint kept (rewound from its end
    /// through the logs after it, which are untouched or merged), the
    /// chunks it wrote after the target (a merged log holds the union of
    /// its parts'), and `reattach`, which puts back a chain with fewer
    /// checkpoints.
    fn retain_branch(&mut self, b: &mut Branch, keep: &dyn Fn(CheckpointId) -> bool) {
        self.unnest();
        let _m = crate::memstat::scope(crate::memstat::tag::LOG);
        let n = b.ids.len();
        let ids = std::mem::take(&mut b.ids);
        let logs = std::mem::take(&mut b.logs);
        let mut out_ids = Vec::with_capacity(n);
        let mut out_logs: Vec<Log> = Vec::with_capacity(n);
        for (i, (id, log)) in ids.into_iter().zip(logs).enumerate() {
            let sealed = |l: &Log| l.entries.is_empty();
            let dst = out_logs.last_mut();
            match dst {
                Some(dst) if i + 1 < n && !keep(id) && sealed(dst) && sealed(&log) => {
                    let merged = merge_sealed(dst, &log);
                    self.sealed_bytes += merged.sealed_bytes();
                    self.sealed_bytes -= dst.sealed_bytes() + log.sealed_bytes();
                    *dst = merged;
                }
                _ => {
                    out_ids.push(id);
                    out_logs.push(log);
                }
            }
        }
        b.ids = out_ids;
        b.logs = out_logs;
    }

    /// Drop the newest checkpoint as if it had never been taken: the open
    /// log becomes the previous checkpoint's, holding the pre-image at that
    /// checkpoint of every chunk written since (none left: plain memory).
    fn drop_newest(&mut self) {
        let _m = crate::memstat::scope(crate::memstat::tag::LOG);
        self.drop_part();
        self.set_also(None);
        if self.nested.is_some() && self.nested == self.ids.last().copied() {
            return self.drop_nested();
        }
        self.unnest();
        if self.ids.pop().is_none() {
            return;
        }
        let open = self.logs.pop().expect("a log per checkpoint");
        let Some(prev) = self.logs.pop() else {
            self.free_log(open);
            let t = self.touched.clone();
            self.saved().copy_from_slice(&t);
            return;
        };
        let logs = [prev, open];
        let mut cs: Vec<u32> = logs.iter().flat_map(|l| l.chunk_ids()).collect();
        cs.sort_unstable();
        cs.dedup();
        let live = |c: u32| self.chunk_ptr(c as usize) as *const u64;
        let bufs = rewound(self.nchunks, &cs, &live, &logs);
        for log in logs {
            self.free_log(log);
        }
        self.clear_saved();
        let mut log = Log::default();
        for (i, &c) in cs.iter().enumerate() {
            let dst = self.slab.take();
            let src = &bufs[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS];
            // SAFETY: a slab chunk of CHUNK_WORDS words.
            unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), dst, CHUNK_WORDS) };
            log.entries.push((c, dst));
            self.saved()[c as usize] = 1;
        }
        self.logs.push(log);
    }

    /// `drop_newest` of a nested checkpoint (`checkpoint_nested`): the log
    /// before it is still open, holding the pre-image at its checkpoint of
    /// every chunk written up to the nested one; the nested one's log holds
    /// the pre-images at the nested checkpoint of the chunks written since,
    /// which for a chunk the older log lacks are its pre-images at the older
    /// checkpoint too. Those join the older log; the others go. The
    /// barrier's flags become the older log's again.
    fn drop_nested(&mut self) {
        self.nested = None;
        self.ids.pop();
        let open = self.logs.pop().expect("a log per checkpoint");
        self.clear_saved();
        let mut prev = self
            .logs
            .pop()
            .expect("a nested checkpoint has one before it");
        debug_assert!(
            prev.deltas.is_empty(),
            "the log before a nested checkpoint is open"
        );
        for &(c, _) in &prev.entries {
            self.saved()[c as usize] = 1;
        }
        for (c, p) in open.entries {
            if self.saved()[c as usize] != 0 {
                self.slab.give(p);
            } else {
                self.saved()[c as usize] = 1;
                prev.entries.push((c, p));
            }
        }
        self.logs.push(prev);
    }

    /// Drop every checkpoint `keep` rejects, except the newest, merging each
    /// dropped log into its predecessor (the older value of a word wins).
    /// It stops early, between two merges, where `stop` says so (asked after
    /// each merge): every checkpoint not yet looked at stays, as if `keep`
    /// had kept it. Whether it went through.
    fn retain(
        &mut self,
        keep: &dyn Fn(CheckpointId) -> bool,
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        let _m = crate::memstat::scope(crate::memstat::tag::LOG);
        self.unnest();
        let n = self.ids.len();
        let ids = std::mem::take(&mut self.ids);
        let logs = std::mem::take(&mut self.logs);
        let mut out_ids = Vec::with_capacity(n);
        let mut out_logs: Vec<Log> = Vec::with_capacity(n);
        let mut stopped = false;
        for (i, (id, log)) in ids.into_iter().zip(logs).enumerate() {
            let sealed = |l: &Log| l.entries.is_empty();
            if stopped || i + 1 == n || keep(id) {
                out_ids.push(id);
                out_logs.push(log);
            } else if let Some(dst) = out_logs.last_mut() {
                if !sealed(dst) || !sealed(&log) {
                    // (not reached: only the newest log is open)
                    out_ids.push(id);
                    out_logs.push(log);
                    continue;
                }
                let merged = merge_sealed(dst, &log);
                self.sealed_bytes += merged.sealed_bytes();
                self.sealed_bytes -= dst.sealed_bytes() + log.sealed_bytes();
                *dst = merged;
                stopped = stop();
            } else {
                // the oldest checkpoint goes: its log with it
                self.free_log(log);
            }
        }
        self.ids = out_ids;
        self.logs = out_logs;
        !stopped
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: map/map_len and saved/nchunks were allocated in Arena::new.
        unsafe {
            os::free(self.map, self.map_len);
            drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                self.saved,
                self.nchunks,
            )));
        }
    }
}

/// Arrays that are not the engine's state, which `Arena::diff_branch`
/// leaves out: the display list's side table (changes/displaylist.ch),
/// source positions that nothing TeX computes reads. Only its chunks that
/// hold nothing else are left out. The convergence test compares it node
/// by node instead (`crate::iso`: a node still to be shipped keeps its
/// position from the jump), rewinding only the chunks of live nodes
/// ([`Arena::branch_old_chunks`]). The convergence
/// jump adopts them like every other array ([`Arena::diff_branch_all`]):
/// the side table must describe the nodes of the `mem` it adopts (left out,
/// nodes live at the jump kept the new run's positions for the old run's
/// addresses: 1,252 glyphs with wrong source lines on plain-10, review of
/// #1300).
const UNSTATED: &[&str] = &["dl_side"];

/// A restore runs on one thread below this many chunks, unless its logs hold
/// as many entries (`Core::rewind`).
const PARALLEL_MIN: usize = if cfg!(miri) {
    // Miri runs the tests at a fiftieth of their size (tests::space): a lower
    // bar keeps the parallel paths, and their `Sync` sharing, under its checks.
    16
} else {
    (4 << 20) / CHUNK_BYTES
};

/// Run `job(0..n)` on up to `workers` scoped threads. A restore is bound by
/// memory bandwidth and independent per chunk; below the threshold spawning
/// costs more than it saves.
fn run_jobs(n: usize, workers: usize, job: &(dyn Fn(usize) + Sync)) {
    if workers <= 1 || n < PARALLEL_MIN {
        (0..n).for_each(job);
        return;
    }
    let per = n.div_ceil(workers);
    std::thread::scope(|s| {
        for w in 0..workers {
            let lo = w * per;
            let hi = ((w + 1) * per).min(n);
            if lo < hi {
                s.spawn(move || {
                    // (short, and a keystroke may come to wait for it)
                    crate::sched::set(crate::sched::Work::Key);
                    (lo..hi).for_each(job)
                });
            }
        }
    });
}

// ---------------------------------------------------------------------------
// The arena: owner of the core, and what the generated code sees
// ---------------------------------------------------------------------------

/// Owns the word space. Lives in `Globals::arena`; every [`Arr`] points into
/// it, so it must outlive them (it does: they are fields of the same
/// struct, and the space never moves).
pub struct Arena {
    core: *mut Core,
    scalar_bytes: usize,
    /// Bookkeeping of the checkpoint layer (`checkpoint.rs`), which the
    /// trip-test build does not have. Owned by this engine alone, like the
    /// space (see the `Send` below).
    pub extra: Option<Box<dyn std::any::Any>>,
    /// The regions, in address order.
    pub regions: Vec<RegionInfo>,
    /// Old checkpoints' chunk values, as the convergence tests rewound
    /// them (`OldCache`).
    old_cache: std::cell::RefCell<OldCache>,
    /// `FLASHTEX_VERIFY_OLDCACHE` (read when the space is made): every kept
    /// chunk a convergence test uses is rewound again and compared.
    verify_old_cache: bool,
    /// How often a kept state's token memory, meanings or names were
    /// rewritten in place (`rewrite_span`): while it stands, a checkpoint
    /// holds the macros it held (`boxmemo::Seen`).
    pub macros_rewritten: u64,
}

/// The value of chunks at a few checkpoints, as `diff_branch_inner` rewound
/// them from the old run's end (lane LIVE-30MS). A retained checkpoint's
/// state never changes: a restore only moves it between the live chain and a
/// detached branch, the convergence jump adopts the old run's state at its
/// checkpoint whole (`Globals::redo_to_remapped`), a merge drops the
/// checkpoint itself, and the only changes in place
/// (`Arena::rewrite_span`) bump `history_gen`, which every entry carries. Ids are never reused. So a
/// value kept here is the one a rewind would give again, and typing in one
/// place, which tests against the same old checkpoints keystroke after
/// keystroke, rewinds the old future (O(pages after the edit)) only for
/// chunks it has not seen there. `FLASHTEX_VERIFY_OLDCACHE=1` rewinds
/// the kept chunks too and aborts the process on any difference; what it
/// keeps is what it keeps without the mode.
#[derive(Default)]
struct OldCache {
    /// (checkpoint, history_gen, chunk -> index into `words` / CHUNK_WORDS),
    /// most recently used last.
    at: Vec<OldAt>,
    /// Chunks `diff_branch_inner` took from here, and rewound, over this
    /// space's life (for DONE's stages: cumulative). Per space, not
    /// process-wide: tests running in parallel each read their own.
    hits: u64,
    misses: u64,
    /// Of the chunks rewound, those rewound from a later checkpoint's kept
    /// values (`rewound_from_next`).
    from_next: u64,
}

/// One checkpoint's kept chunks: (checkpoint, history_gen, chunk -> index
/// into the words / CHUNK_WORDS, the words in blocks of
/// [`OLD_CACHE_BLOCK`] chunks).
type OldAt = (CheckpointId, u64, ChunkMap<usize>, Vec<Vec<u64>>);

/// Chunks of one block of [`OldAt`]'s words, each block made with room for
/// them. The words grow by blocks, never by moving what is kept: one
/// vector of them, grown by doubling, held up to twice the cap (24 MB for
/// at most 16 MB kept, on a textbook) and moved it while the test that
/// grew it held its own buffers (BOX-MEMO.md §19.20).
const OLD_CACHE_BLOCK: usize = 64;

/// `FLASHTEX_VERIFY_JUMP` (read once): the jump checks the redo it copies
/// in (`Core::converge`).
fn verify_jump() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("FLASHTEX_VERIFY_JUMP").is_some())
}

/// Checkpoints `OldCache` keeps, and the chunks it keeps in all (1 KB each).
const OLD_CACHE_CHECKPOINTS: usize = 4;
const OLD_CACHE_CHUNKS: usize = 16 * 1024;
/// How far after a checkpoint `rewound_from_next` looks for one whose
/// chunks `OldCache` keeps.
const OLD_CACHE_NEXT: usize = 4;

impl OldCache {
    fn get(&self, id: CheckpointId, gen: u64, c: u32) -> Option<&[u64]> {
        let (_, _, ix, w) = self.at.iter().find(|e| e.0 == id && e.1 == gen)?;
        ix.get(&c).map(|&i| {
            let k = (i % OLD_CACHE_BLOCK) * CHUNK_WORDS;
            &w[i / OLD_CACHE_BLOCK][k..k + CHUNK_WORDS]
        })
    }

    /// Bytes the kept words hold.
    fn bytes(&self) -> usize {
        self.at
            .iter()
            .flat_map(|e| &e.3)
            .map(|b| b.capacity() * 8)
            .sum()
    }

    /// A comparison took chunks of `id`'s entry: it becomes the most
    /// recently used, so that `put` makes room with the others first. A
    /// READ-REVALIDATE comparison is made at the same old checkpoint
    /// keystroke after keystroke, the convergence tests after it at new
    /// ones: with recency counted from `put` only, the two tests of each
    /// compile pushed the comparison's entry out every other keystroke,
    /// and it rewound its 600 chunks through 300 logs again (1.7 ms on
    /// Infinite Descent x2's late page; lane EDITED-PAGE).
    fn touch(&mut self, id: CheckpointId, gen: u64) {
        if let Some(k) = self.at.iter().position(|e| e.0 == id && e.1 == gen) {
            if k + 1 < self.at.len() {
                let e = self.at.remove(k);
                self.at.push(e);
            }
        }
    }

    /// Keep chunks `cs` (their values in `buf`, CHUNK_WORDS each) at `id`.
    fn put(&mut self, id: CheckpointId, gen: u64, cs: &[u32], buf: &[u64]) {
        self.at.retain(|e| e.1 == gen);
        match self.at.iter().position(|e| e.0 == id) {
            Some(k) => {
                let e = self.at.remove(k);
                self.at.push(e);
            }
            None => self.at.push((id, gen, ChunkMap::default(), vec![])),
        }
        // Room first, least recently used checkpoints out (never the one
        // being filled, now the last): the cache never holds more than
        // OLD_CACHE_CHUNKS chunks, also while filling.
        let new = cs.len().min(OLD_CACHE_CHUNKS);
        while self.at.len() > 1
            && (self.at.len() > OLD_CACHE_CHECKPOINTS
                || self.at.iter().map(|e| e.2.len()).sum::<usize>() + new > OLD_CACHE_CHUNKS)
        {
            self.at.remove(0);
        }
        let room = OLD_CACHE_CHUNKS.saturating_sub(self.at.iter().map(|e| e.2.len()).sum());
        let e = self.at.last_mut().expect("the entry being filled");
        let mut added = 0;
        for (i, &c) in cs.iter().enumerate() {
            if added == room {
                break;
            }
            if e.2.contains_key(&c) {
                continue;
            }
            let k = e.2.len();
            if k.is_multiple_of(OLD_CACHE_BLOCK) {
                e.3.push(Vec::with_capacity(OLD_CACHE_BLOCK * CHUNK_WORDS));
            }
            e.3[k / OLD_CACHE_BLOCK]
                .extend_from_slice(&buf[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS]);
            e.2.insert(c, k);
            added += 1;
        }
    }
}

// SAFETY: the arena and its arrays are owned by one `Globals`, which is
// moved between threads as a whole; nothing is shared.
unsafe impl Send for Arena {}

impl Drop for Arena {
    fn drop(&mut self) {
        // SAFETY: `core` came from Box::into_raw in `new`.
        unsafe { drop(Box::from_raw(self.core)) };
    }
}

impl Arena {
    fn new(scalar_bytes: usize, bytes: usize) -> Arena {
        let bytes = bytes.max(CHUNK_BYTES).next_multiple_of(CHUNK_BYTES);
        let nchunks = bytes >> CHUNK_SHIFT;
        let nwords = nchunks.div_ceil(64);
        // Until a checkpoint exists the first write to a chunk only notes it
        // in `touched` (Core::save).
        let saved = Box::into_raw(vec![0u8; nchunks].into_boxed_slice()) as *mut u8;
        // The space starts on a chunk boundary, so that an element's chunk is
        // its address shifted (Arr::touch); the extra chunk leaves room to
        // move the start up to one.
        let map_len = bytes + CHUNK_BYTES;
        let map = os::alloc_zeroed(map_len);
        // Derived from `map` (not cast from an integer), so the pointer keeps
        // the mapping's provenance and Miri checks every access through it.
        // SAFETY: at most CHUNK_BYTES - 1 into a mapping of bytes + CHUNK_BYTES.
        let base = unsafe { map.add(map.addr().next_multiple_of(CHUNK_BYTES) - map.addr()) };
        let core = Box::new(Core {
            map,
            map_len,
            base,
            bytes,
            nchunks,
            saved,
            touched: vec![0; nchunks],
            ids: Vec::new(),
            logs: Vec::new(),
            next_id: 0,
            mark: vec![0; nwords],
            slot: vec![0; nchunks],
            slab: Slab {
                blocks: Vec::new(),
                free: Vec::new(),
                live: 0,
            },
            slow_path: 0,
            threads: 0,
            sealed_bytes: 0,
            prepared: None,
            part: None,
            history_gen: 0,
            prepare_on_reattach: std::env::var_os("FLASHTEX_NO_PREPARE").is_none(),
            spare: Vec::new(),
            lazy: None,
            also: None,
            no_pre: false,
            via: None,
            nested: None,
            prep_logs: 0,
        });
        Arena {
            core: Box::into_raw(core),
            scalar_bytes,
            extra: None,
            regions: vec![],
            old_cache: Default::default(),
            verify_old_cache: std::env::var_os("FLASHTEX_VERIFY_OLDCACHE").is_some(),
            macros_rewritten: 0,
        }
    }

    /// The array over `r`, `len` elements long (at most `r`'s capacity).
    pub fn arr<T>(&self, r: Region<T>, len: usize) -> Arr<T> {
        assert!(len <= r.cap);
        // SAFETY: `core` is valid for the arena's lifetime.
        let core = unsafe { &*self.core };
        Arr {
            // SAFETY: the region lies inside the mapping (Plan::reserve).
            ptr: unsafe { core.base.add(r.off) } as *mut T,
            len,
            cap: r.cap,
            flags: core.saved.wrapping_sub(core.base as usize >> CHUNK_SHIFT),
            core: self.core,
            #[cfg(feature = "bench-count-writes")]
            base_chunk: core.base as usize >> CHUNK_SHIFT,
            #[cfg(feature = "bench-count-writes")]
            last: std::cell::Cell::new(usize::MAX),
        }
    }

    fn core(&self) -> &Core {
        // SAFETY: valid for the arena's lifetime; no `&mut Core` is live
        // while `&self` is.
        unsafe { &*self.core }
    }

    /// The core, a lazy reattach made whole first (`Lazy`): every method
    /// that changes the space or its logs goes through here, but those that
    /// keep a lazy reattach lazy (`core_lazy`).
    fn core_mut(&mut self) -> &mut Core {
        let c = self.core_lazy();
        c.materialize();
        c
    }

    fn core_lazy(&mut self) -> &mut Core {
        // SAFETY: as above, and `&mut self` excludes other access.
        unsafe { &mut *self.core }
    }

    /// The core for reading the live space: never under a lazy reattach,
    /// whose live space is not the state (`Lazy`).
    fn live(&self) -> &Core {
        let c = self.core();
        assert!(c.lazy.is_none(), "the space read under a lazy reattach");
        c
    }

    /// Reattach `b` lazily (`Lazy`): `reattach` but for the old run's latest
    /// state, which a `restore_branch` to the branch's target, to a
    /// checkpoint before it or to a prepared one after it does not need, and
    /// anything else copies in first.
    pub fn reattach_lazy(&mut self, b: Branch) -> Result<(), String> {
        self.core_lazy().reattach_lazy(b)
    }

    /// Whether a lazy reattach waits, and its target.
    pub fn lazy_target(&self) -> Option<CheckpointId> {
        self.core().lazy.as_ref().map(|l| l.target)
    }

    /// Whether a lazy reattach waits and `restore_branch(id)` takes it as
    /// it is (`Core::restores_lazily`): the target or a checkpoint before
    /// it, or one after it that a prepared restore covers.
    pub fn restores_lazily(&self, id: CheckpointId) -> bool {
        self.core().restores_lazily(id)
    }

    /// Make a lazy reattach whole, if one waits.
    pub fn materialize(&mut self) {
        self.core_lazy().materialize();
    }

    /// Bytes `off..off+len` of the state: under a lazy reattach, the live
    /// space with the old run's latest chunks over it.
    pub fn read_state(&self, off: usize, len: usize) -> Vec<u8> {
        let c = self.core();
        // SAFETY: the mapping is `bytes` long and initialised.
        let all = unsafe { std::slice::from_raw_parts(c.base, c.bytes) };
        let mut v = all[off..off + len].to_vec();
        if let Some(l) = &c.lazy {
            for &(ch, p) in &l.redo {
                let (lo, hi) = (
                    (ch as usize) << CHUNK_SHIFT,
                    (ch as usize + 1) << CHUNK_SHIFT,
                );
                let (a, b) = (lo.max(off), hi.min(off + len));
                if a >= b {
                    continue;
                }
                // SAFETY: `p` is a whole slab chunk of CHUNK_BYTES bytes.
                let src = unsafe { std::slice::from_raw_parts(p as *const u8, CHUNK_BYTES) };
                v[a - off..b - off].copy_from_slice(&src[a - lo..b - lo]);
            }
        }
        v
    }

    /// The whole space, for hashing, persisting and comparing.
    pub fn bytes(&self) -> &[u8] {
        let c = self.live();
        // SAFETY: the mapping is `bytes` long and initialised (zero-filled).
        unsafe { std::slice::from_raw_parts(c.base, c.bytes) }
    }

    pub fn len_bytes(&self) -> usize {
        self.core().bytes
    }

    pub fn chunks(&self) -> usize {
        self.core().nchunks
    }

    pub fn scalar_bytes(&self) -> usize {
        self.scalar_bytes
    }

    /// Chunk `c` of the live space.
    pub fn chunk(&self, c: usize) -> &[u64] {
        assert!(c < self.chunks());
        // SAFETY: inside the mapping.
        unsafe { std::slice::from_raw_parts(self.live().chunk_ptr(c), CHUNK_WORDS) }
    }

    /// A hash of the whole space: every chunk that is not all zero, with its
    /// index. Equal spaces hash equal whatever their write histories.
    pub fn hash_nonzero(&self) -> [u64; 2] {
        let mut acc: Vec<u8> = Vec::with_capacity(4096);
        for c in 0..self.chunks() {
            if !self.touched(c) {
                continue;
            }
            let w = self.chunk(c);
            if w.iter().all(|&x| x == 0) {
                continue;
            }
            // SAFETY: a chunk viewed as bytes.
            let b = unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, CHUNK_BYTES) };
            let h = crate::persist::hash128(b);
            acc.extend_from_slice(&(c as u64).to_le_bytes());
            acc.extend_from_slice(&h[0].to_le_bytes());
            acc.extend_from_slice(&h[1].to_le_bytes());
        }
        crate::persist::hash128(&acc)
    }

    /// Whether chunk `c` was ever written (else it is all zero).
    pub fn touched(&self, c: usize) -> bool {
        self.core().touched[c] != 0
    }

    /// Give back the memory of the space's pages that were written but hold
    /// only zeros (`os::zero_pages`): they read as zero as before, and take
    /// no memory until written again. Nothing the engine or a checkpoint
    /// can see changes: the bytes are the same, and `touched`, the barrier's
    /// flags and the logs are left as they are (lane MEM-BASELINE). Most
    /// such pages are TeX's `initialize` clearing whole tables that the
    /// format leaves empty: `hash` (its `hash_extra` part, 4.8 MB), and
    /// `font_info` past the fonts (3.4 MB), on every format load. The host's
    /// idle trim calls it, on the engine thread. The bytes given back.
    pub fn release_zero_pages(&mut self) -> usize {
        self.release_zero_pages_unless(&|| false).unwrap_or(0)
    }

    /// [`Arena::release_zero_pages`], looking every 1 MB of the space
    /// whether to `stop`: `None` if it did (the pages given back so far are,
    /// and another call goes on to the rest).
    pub fn release_zero_pages_unless(&mut self, stop: &dyn Fn() -> bool) -> Option<usize> {
        let page = os::page_size();
        self.materialize();
        let c = self.core();
        if page < CHUNK_BYTES || !page.is_multiple_of(CHUNK_BYTES) {
            return Some(0);
        }
        let per = page / CHUNK_BYTES;
        // whole pages of the space only
        let base = c.base.addr();
        let lo = base.next_multiple_of(page);
        let hi = (base + c.bytes) / page * page;
        if hi <= lo {
            return Some(0);
        }
        // address `a` of the space as a pointer, from the mapping's own
        // pointer, not an integer (strict provenance, as `chunk_ptr`)
        let at = |a: usize| -> *mut u8 { c.base.wrapping_add(a - base) };
        let first_chunk = (lo - base) / CHUNK_BYTES;
        let npages = (hi - lo) / page;
        // Only resident pages are read: reading one given back earlier (or
        // never written) would bring a page in again.
        let Some(res) = crate::memstat::resident_pages(at(lo) as *const u8, hi - lo) else {
            return Some(0);
        };
        let zero = |pg: usize| -> bool {
            let c0 = first_chunk + pg * per;
            if !res[pg] || !(c0..c0 + per).any(|k| c.touched[k] != 0) {
                return false;
            }
            // SAFETY: a whole page inside the mapping.
            let w =
                unsafe { std::slice::from_raw_parts(at(lo + pg * page) as *const u64, page / 8) };
            w.iter().all(|&x| x == 0)
        };
        let mut given = 0;
        let every = ((1 << 20) / page).max(1);
        let mut look = 0;
        let mut pg = 0;
        while pg < npages {
            if pg >= look {
                if stop() {
                    ZERO_RELEASED.fetch_add(given as u64, std::sync::atomic::Ordering::Relaxed);
                    return None;
                }
                look = pg + every;
            }
            if !zero(pg) {
                pg += 1;
                continue;
            }
            let start = pg;
            while pg < npages && pg < look && zero(pg) {
                pg += 1;
            }
            let (p, len) = (at(lo + start * page), (pg - start) * page);
            // SAFETY: whole pages of the space's own mapping, all zero; the
            // caller holds `&mut self`, so nothing else reads or writes the
            // space meanwhile.
            if unsafe { os::zero_pages(p, len) } {
                given += len;
            }
        }
        ZERO_RELEASED.fetch_add(given as u64, std::sync::atomic::Ordering::Relaxed);
        Some(given)
    }

    /// Put a persisted space's pages into this fresh arena (no checkpoints)
    /// by mapping them from the file, copy on write (`os::map_file_over`):
    /// the `i`th of `pages` (each `granule` bytes of the space, ascending)
    /// is the file's `granule` bytes at `off + i * granule`. False, with
    /// nothing mapped (the caller copies the chunks then), where the system
    /// cannot map files (Windows, WASI), the page size does not divide
    /// `granule`, or a page lies outside the space; a mapping that fails
    /// aborts (`os::map_file_over`). The chunks it fills are still to be
    /// marked with [`Arena::mark_loaded`].
    pub fn map_pages(
        &mut self,
        f: &std::fs::File,
        off: u64,
        pages: &[u32],
        granule: usize,
    ) -> bool {
        assert!(self.core().ids.is_empty(), "map_pages under a checkpoint");
        let page = os::page_size();
        let c = self.core();
        let (base, end) = (c.base as usize, c.map as usize + c.map_len);
        if granule == 0
            || !granule.is_multiple_of(page)
            || !base.is_multiple_of(page)
            || !(off as usize).is_multiple_of(page)
            || pages.windows(2).any(|w| w[0] >= w[1])
            || pages
                .last()
                .is_some_and(|&p| base + (p as usize + 1) * granule > end)
        {
            return false;
        }
        let mut i = 0;
        while i < pages.len() {
            let mut j = i + 1;
            while j < pages.len() && pages[j] == pages[j - 1] + 1 {
                j += 1;
            }
            let p = (base + pages[i] as usize * granule) as *mut u8;
            // SAFETY: whole pages inside the space's mapping (checked
            // above); `&mut self` and no checkpoints: nothing else uses them.
            // (false only where nothing was mapped: the first call, on a
            // system that does not map files)
            if !unsafe { os::map_file_over(f, off + (i * granule) as u64, p, (j - i) * granule) } {
                return false;
            }
            i = j;
        }
        true
    }

    /// Mark chunk `c` as loaded (written, its pre-image needing no copy), as
    /// [`Arena::load_chunk`] does, for a chunk [`Arena::map_pages`] filled.
    pub fn mark_loaded(&mut self, c: usize) {
        assert!(c < self.chunks());
        assert!(self.core().ids.is_empty(), "mark_loaded under a checkpoint");
        let core = self.core_mut();
        core.touched[c] = 1;
        core.saved()[c] = 1;
    }

    /// Overwrite chunk `c` without the barrier: only for loading a persisted
    /// space into a fresh arena that has no checkpoints.
    pub fn load_chunk(&mut self, c: usize, data: &[u8]) {
        assert!(c < self.chunks() && data.len() == CHUNK_BYTES);
        assert!(self.core().ids.is_empty(), "load_chunk under a checkpoint");
        let core = self.core_mut();
        core.touched[c] = 1;
        core.saved()[c] = 1;
        // SAFETY: inside the mapping; data is CHUNK_BYTES long.
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                self.core().chunk_ptr(c) as *mut u8,
                CHUNK_BYTES,
            )
        };
    }

    /// Add `bits` to the 8-byte word at `off` in the state at checkpoint
    /// `from` and at every later checkpoint of the live chain, and in the
    /// live state: as if the word had always held them from `from` on. The
    /// logs from `from` on hold the word's earlier values (whole chunks or
    /// sealed deltas), so every later rewind or restore sees the bits; the
    /// live word is written without the barrier (the open log's copy is
    /// changed like the others). Returns how many copies were changed.
    pub fn or_from(&mut self, from: CheckpointId, off: usize, bits: u64) -> Result<usize, String> {
        self.rewrite_from(from, &[off], &|_, v| v | bits, "or_from")
    }

    /// Put each value of `words` (8-byte words at byte offsets, distinct)
    /// in the state at checkpoint `from`, at every later checkpoint of the
    /// live chain and in the live state, as `or_from` adds bits: as if the
    /// word had held it from `from` on (READ-TRACK, `crate::dormant`: words
    /// no state from `from` on read). The checkpoints before `from` keep
    /// their values. One pass over the logs for all the words.
    pub fn set_from(
        &mut self,
        from: CheckpointId,
        words: &[(usize, u64)],
    ) -> Result<usize, String> {
        let offs: Vec<usize> = words.iter().map(|w| w.0).collect();
        self.rewrite_from(from, &offs, &|i, _| words[i].1, "set_from")
    }

    /// `set_from` up to checkpoint `to` when not `None` (as `map_span`):
    /// the states after `to` keep their values (RECONVERGE: the old run's
    /// states after a barrier are its own, the comparisons' other side).
    pub fn set_upto(
        &mut self,
        from: CheckpointId,
        to: Option<CheckpointId>,
        words: &[(usize, u64)],
    ) -> Result<usize, String> {
        let offs: Vec<usize> = words.iter().map(|w| w.0).collect();
        self.rewrite_span(from, to, &offs, &|i, _| words[i].1, "set_upto")
    }

    /// `map_from` up to checkpoint `to` when not `None` (`set_upto`).
    pub fn map_upto(
        &mut self,
        from: CheckpointId,
        to: Option<CheckpointId>,
        off: usize,
        f: &dyn Fn(u64) -> u64,
    ) -> Result<usize, String> {
        self.rewrite_span(from, to, &[off], &|_, v| f(v), "map_upto")
    }

    /// Put `f` of each copy of the 8-byte word at `off` in its place, in
    /// the state at checkpoint `from`, at every later checkpoint of the live
    /// chain and in the live state, as `set_from` puts a value and `or_from`
    /// adds bits (a scalar of a convergence's, `history`: a level that only
    /// rises, raised from `from` on; `f` rewrites its slot and keeps its
    /// padding). Returns how many copies changed.
    pub fn map_from(
        &mut self,
        from: CheckpointId,
        off: usize,
        f: &dyn Fn(u64) -> u64,
    ) -> Result<usize, String> {
        self.rewrite_from(from, &[off], &|_, v| f(v), "map_from")
    }

    /// `map_from` for the states at checkpoints `from` to `to` (later in
    /// the live chain, or `from` itself) only: the checkpoints before
    /// `from` and after `to` keep their values (REG-SHIFT,
    /// `crate::regshift`: a token list's words, rewritten for as long as
    /// the list lives). When `to` is the newest checkpoint the live state
    /// counts as one of them. One pass for all the words.
    pub fn map_span(
        &mut self,
        from: CheckpointId,
        to: CheckpointId,
        offs: &[usize],
        f: &dyn Fn(usize, u64) -> u64,
    ) -> Result<usize, String> {
        self.rewrite_span(from, Some(to), offs, f, "map_span")
    }

    /// `or_from`, `set_from` and `map_from`: every copy of word `offs[i]` from `from`
    /// on, and the live word, becomes `f(i, itself)`.
    fn rewrite_from(
        &mut self,
        from: CheckpointId,
        offs: &[usize],
        f: &dyn Fn(usize, u64) -> u64,
        what: &str,
    ) -> Result<usize, String> {
        self.rewrite_span(from, None, offs, f, what)
    }

    /// `rewrite_from`, up to checkpoint `to` when not `None` (`map_span`).
    fn rewrite_span(
        &mut self,
        from: CheckpointId,
        to: Option<CheckpointId>,
        offs: &[usize],
        f: &dyn Fn(usize, u64) -> u64,
        what: &str,
    ) -> Result<usize, String> {
        let core = self.core_mut();
        // (a nested checkpoint's open log is sealed first: `Core::unnest`)
        core.unnest();
        for (i, &off) in offs.iter().enumerate() {
            if !off.is_multiple_of(8) || off + 8 > core.bytes {
                return Err(format!("{what}: word {off} outside the space"));
            }
            if offs[..i].contains(&off) {
                return Err(format!("{what}: word {off} named twice"));
            }
        }
        if offs.is_empty() {
            return Ok(0);
        }
        self.macros_rewritten += u64::from(self.regions.iter().any(|r| {
            matches!(r.name, "mem" | "eqtb" | "hash")
                && offs.iter().any(|&o| (r.off..r.off + r.bytes).contains(&o))
        }));
        let core = self.core_mut();
        let k = core
            .index_of(from)
            .ok_or_else(|| format!("{what}: checkpoint {from} is not in the live chain"))?;
        // the last log rewritten, when not the open one (and the live word)
        let upto = match to {
            None => None,
            Some(t) => {
                let k2 = core
                    .index_of(t)
                    .ok_or_else(|| format!("{what}: checkpoint {t} is not in the live chain"))?;
                if k2 < k {
                    return Err(format!("{what}: checkpoint {t} is before {from}"));
                }
                (k2 + 1 < core.logs.len()).then_some(k2)
            }
        };
        core.history_gen += 1;
        // each word's chunk and place in it
        let pos: Vec<(u32, usize)> = offs
            .iter()
            .map(|&off| ((off >> CHUNK_SHIFT) as u32, (off & (CHUNK_BYTES - 1)) / 8))
            .collect();
        let mut cs: Vec<u32> = pos.iter().map(|p| p.0).collect();
        cs.sort_unstable();
        cs.dedup();
        let held_in = |d: &Delta, c: u32, w: usize| d.c == c && d.mask[w / 64] >> (w % 64) & 1 == 1;
        // the word's place among a delta's words, in bit order
        let place = |mask: &[u64; MASK_WORDS], w: usize| {
            let (mw, b) = (w / 64, w % 64);
            mask[..mw]
                .iter()
                .map(|m| m.count_ones() as usize)
                .sum::<usize>()
                + (mask[mw] & ((1u64 << b) - 1)).count_ones() as usize
        };
        // The checkpoints before `from` keep the words as they were: the log
        // into `from` (sealed) must hold their values there, which are their
        // values at `from` unless that interval wrote them (then it holds
        // them already).
        if k > 0 {
            let live = |cc: u32| core.chunk_ptr(cc as usize) as *const u64;
            let at = rewound(core.nchunks, &cs, &live, &core.logs[k..]);
            let prev = &mut core.logs[k - 1];
            if !prev.entries.is_empty() {
                return Err(format!(
                    "{what}: the log before the checkpoint is not sealed"
                ));
            }
            let missing: Vec<(u32, usize, u64)> = pos
                .iter()
                .filter(|&&(c, w)| !prev.deltas.iter().any(|d| held_in(d, c, w)))
                .map(|&(c, w)| {
                    let ci = cs.binary_search(&c).expect("a chunk of the words");
                    (c, w, at[ci * CHUNK_WORDS + w])
                })
                .collect();
            if !missing.is_empty() {
                let before = prev.sealed_bytes();
                for &(c, w, v) in &missing {
                    prev.edit_chunk(c, |mask, vals| {
                        vals.insert(place(mask, w), v);
                        mask[w / 64] |= 1u64 << (w % 64);
                    });
                }
                core.sealed_bytes = core.sealed_bytes + prev.sealed_bytes() - before;
            }
        }
        // The checkpoints after `to` keep the words too: the log out of
        // `to` (sealed) must hold their values at `to`, which are their
        // values at the next checkpoint unless that interval wrote them.
        if let Some(k2) = upto {
            let live = |cc: u32| core.chunk_ptr(cc as usize) as *const u64;
            let at = rewound(core.nchunks, &cs, &live, &core.logs[k2 + 1..]);
            let last = &mut core.logs[k2];
            if !last.entries.is_empty() {
                return Err(format!(
                    "{what}: the log after the last checkpoint is not sealed"
                ));
            }
            let missing: Vec<(u32, usize, u64)> = pos
                .iter()
                .filter(|&&(c, w)| !last.deltas.iter().any(|d| held_in(d, c, w)))
                .map(|&(c, w)| {
                    let ci = cs.binary_search(&c).expect("a chunk of the words");
                    (c, w, at[ci * CHUNK_WORDS + w])
                })
                .collect();
            if !missing.is_empty() {
                let before = last.sealed_bytes();
                for &(c, w, v) in &missing {
                    last.edit_chunk(c, |mask, vals| {
                        vals.insert(place(mask, w), v);
                        mask[w / 64] |= 1u64 << (w % 64);
                    });
                }
                core.sealed_bytes = core.sealed_bytes + last.sealed_bytes() - before;
            }
        }
        let end = upto.map_or(core.logs.len(), |k2| k2 + 1);
        let mut n = 0;
        for log in &mut core.logs[k..end] {
            for &(cc, p) in &log.entries {
                if cs.binary_search(&cc).is_err() {
                    continue;
                }
                for (i, &(c, w)) in pos.iter().enumerate() {
                    if cc == c {
                        // SAFETY: a slab chunk of CHUNK_WORDS words.
                        unsafe { *p.add(w) = f(i, *p.add(w)) };
                        n += 1;
                    }
                }
            }
            // (only the deltas of the words' chunks are packed again)
            let before = log.sealed_bytes();
            let mut edited = false;
            for &c in &cs {
                let at = log.deltas.partition_point(|d| d.c < c);
                let Some(d) = log.deltas.get(at).filter(|d| d.c == c) else {
                    continue;
                };
                if !pos.iter().any(|&(pc, w)| held_in(d, pc, w)) {
                    continue;
                }
                log.edit_chunk(c, |mask, vals| {
                    for (i, &(pc, w)) in pos.iter().enumerate() {
                        if pc == c && mask[w / 64] >> (w % 64) & 1 == 1 {
                            let idx = place(mask, w);
                            vals[idx] = f(i, vals[idx]);
                            n += 1;
                        }
                    }
                });
                edited = true;
            }
            if edited {
                core.sealed_bytes = core.sealed_bytes + log.sealed_bytes() - before;
            }
        }
        if upto.is_some() {
            return Ok(n);
        }
        for (i, &off) in offs.iter().enumerate() {
            // SAFETY: inside the mapping, 8-byte aligned.
            unsafe {
                let p = core.base.add(off) as *mut u64;
                *p = f(i, *p);
            }
        }
        Ok(n + offs.len())
    }

    /// Write `src` at byte `off` of the space through the barrier, touching
    /// only the words that differ (the scalar spill).
    pub fn write_through(&mut self, off: usize, src: &[u8]) {
        // (the state's bytes already: nothing to write, even under a lazy
        // reattach, which a write would make whole)
        if self.core().lazy.is_some() && self.read_state(off, src.len()) == src {
            return;
        }
        let core = self.core_mut();
        assert!(off + src.len() <= core.bytes);
        // No reference into the space may be live across `save`, which reads
        // the chunk through the core's own pointer to keep its pre-image: a
        // `&mut` slice held over it (as this did until 2026-10-04) let the
        // compiler move the write before that read, which Miri's Stacked
        // Borrows check reported (scalar_spill_goes_through_the_barrier).
        // So each comparison borrows the space only for itself, and the
        // write goes through a raw pointer after the save.
        // SAFETY: inside the mapping.
        let dst = unsafe { core.base.add(off) };
        // SAFETY: `lo..hi` lies inside `dst..dst + src.len()`, in the
        // mapping; the shared borrow ends with the comparison.
        let same = |lo: usize, hi: usize| unsafe {
            std::slice::from_raw_parts(dst.add(lo), hi - lo) == &src[lo..hi]
        };
        if same(0, src.len()) {
            return;
        }
        let first = off >> CHUNK_SHIFT;
        let last = (off + src.len() - 1) >> CHUNK_SHIFT;
        for c in first..=last {
            let lo = (c << CHUNK_SHIFT).max(off) - off;
            let hi = ((c + 1) << CHUNK_SHIFT).min(off + src.len()) - off;
            if !same(lo, hi) {
                if core.saved()[c] == 0 {
                    core.save(c);
                }
                // SAFETY: as above; `src` is not in the space (the caller
                // passes the spilled scalars), and no reference into it is
                // live.
                unsafe { std::ptr::copy_nonoverlapping(src[lo..].as_ptr(), dst.add(lo), hi - lo) };
            }
        }
    }

    /// Bytes `off..off+len` of the space.
    pub fn read(&self, off: usize, len: usize) -> &[u8] {
        &self.bytes()[off..off + len]
    }

    pub fn checkpoint(&mut self) -> CheckpointId {
        self.core_mut().checkpoint()
    }

    /// A checkpoint to be dropped again soon (`drop_newest`): see
    /// `Core::checkpoint_nested`.
    pub fn checkpoint_nested(&mut self) -> CheckpointId {
        self.core_mut().checkpoint_nested()
    }

    pub fn checkpoint_ids(&self) -> &[CheckpointId] {
        &self.core().ids
    }

    pub fn restore_discard(&mut self, id: CheckpointId) -> Result<(), String> {
        self.core_mut().restore_discard(id)
    }

    /// The next `restore_branch` will be followed by one to `h` (a
    /// READ-REVALIDATE compile's `P2`): `Core::restore_by_way_of`.
    pub fn restore_via(&mut self, h: CheckpointId) {
        self.core_lazy().via = Some(h);
    }

    pub fn restore_branch(&mut self, id: CheckpointId) -> Result<Branch, String> {
        // (materializes a lazy reattach itself where it has to)
        self.core_lazy().restore_branch(id)
    }

    /// Work out a later `restore_branch(id)` now (`Prepared`), while the
    /// engine waits for the next edit; `stop` ends it early.
    pub fn prepare_restore(&mut self, id: CheckpointId, stop: &mut dyn FnMut() -> bool) -> bool {
        self.core_mut().prepare_restore(id, stop)
    }

    /// A second restore worked out ahead (`Core::also`): to `id`, for a
    /// restore after the one `prepare_restore` prepares.
    pub fn prepare_also(&mut self, id: CheckpointId, stop: &mut dyn FnMut() -> bool) -> bool {
        self.core_mut().prepare_also(id, stop)
    }

    /// `prepare_restore(id)` and `prepare_also(then)`, in one pass through
    /// the logs when `then` is after `id` in the chain (`PartPrep::second`);
    /// whether each was prepared.
    pub fn prepare_restores(
        &mut self,
        id: CheckpointId,
        then: CheckpointId,
        stop: &mut dyn FnMut() -> bool,
    ) -> (bool, bool) {
        let c = self.core_mut();
        match (c.index_of(id), c.index_of(then)) {
            (Some(k), Some(k2)) if k2 > k => {
                let ok = c.prepare_restore_then(id, Some(then), stop);
                (ok, ok && c.also.as_ref().is_some_and(|a| a.id == then))
            }
            _ => {
                let ok = c.prepare_restore(id, stop);
                let also = ok && c.prepare_also(then, stop);
                if !ok {
                    c.set_also(None);
                }
                (ok, also)
            }
        }
    }

    /// Drop the second prepared restore, if any.
    pub fn drop_also(&mut self) {
        self.core_mut().set_also(None);
    }

    pub fn converge(&mut self, b: Branch, old: CheckpointId) -> Result<(), String> {
        self.core_mut().converge(b, old)
    }

    pub fn drop_branch(&mut self, b: Branch) {
        self.core_mut().drop_branch(b)
    }

    pub fn retain_branch(&mut self, b: &mut Branch, keep: &dyn Fn(CheckpointId) -> bool) {
        self.core_mut().retain_branch(b, keep)
    }

    pub fn reattach(&mut self, b: Branch) -> Result<(), String> {
        self.core_mut().reattach(b)
    }

    pub fn retain(&mut self, keep: &dyn Fn(CheckpointId) -> bool) {
        self.core_mut().retain(keep, &mut || false);
    }

    /// [`Arena::retain`], stopped between two merges where `stop` says so
    /// (asked after each): the checkpoints not yet looked at all stay.
    /// Whether it went through.
    pub fn retain_until(
        &mut self,
        keep: &dyn Fn(CheckpointId) -> bool,
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        self.core_mut().retain(keep, stop)
    }

    /// Drop the newest checkpoint, which `retain` keeps, as if it had never
    /// been taken (the XeTeX intrinsics verifier's checkpoint).
    ///
    /// Precondition: the caller owns that checkpoint outright. Never drop
    /// a page checkpoint, a restart point, S₀, or the base of a detached
    /// branch (`restore_branch`) that other code still holds: its id would
    /// name a state that is gone. (`flashtex_xetex`'s `drop_checkpoint`
    /// asserts that the id is the verifier's own.)
    pub fn drop_newest(&mut self) {
        self.core_mut().drop_newest()
    }

    /// Drop the old checkpoints' kept chunks (`OldCache`): the host does
    /// when it has been idle a while (its memory goes back to the system).
    pub fn drop_old_cache(&self) {
        self.old_cache.borrow_mut().at = Vec::new();
    }

    /// The convergence tests' old chunks taken from `OldCache` and rewound,
    /// over this space's life: (kept, rewound).
    pub fn old_cache_counts(&self) -> (u64, u64) {
        let c = self.old_cache.borrow();
        (c.hits, c.misses)
    }

    /// Give back a stopped preparation's copies (`PartPrep`): an idle trim's
    /// memory. The next preparation or restore starts afresh.
    pub fn drop_stopped_preparation(&mut self) {
        let core = self.core_mut();
        core.drop_part();
        core.set_also(None);
    }

    /// Give back the undo-log slab's pages that hold no chunk in use
    /// ([`Slab::give_back`]): the host does when it has been idle a while.
    /// The bytes given back.
    pub fn release_free_slab(&mut self) -> usize {
        self.core_mut().slab.give_back()
    }

    /// Bytes the old checkpoints' kept chunks hold.
    pub fn old_cache_bytes(&self) -> usize {
        self.old_cache.borrow().bytes()
    }

    /// Drop every checkpoint and log: the space becomes plain memory again.
    pub fn forget_checkpoints(&mut self) {
        self.old_cache.borrow_mut().at.clear();
        let core = self.core_mut();
        core.nested = None;
        let logs = std::mem::take(&mut core.logs);
        for log in logs {
            core.free_log(log);
        }
        core.ids.clear();
        let Core { touched, .. } = core;
        let t = touched.clone();
        core.saved().copy_from_slice(&t);
    }

    /// The space as it was at checkpoint `id`, without restoring it: each
    /// chunk the logs since `id` hold, rewound through them, else the live
    /// chunk.
    pub fn view_at(&self, id: CheckpointId) -> Result<View<'_>, String> {
        let v = self.view_at_unless(id, &mut || false)?;
        Ok(v.expect("never stopped"))
    }

    /// [`view_at`](Self::view_at), `None` once `stop` says so.
    pub fn view_at_unless(
        &self,
        id: CheckpointId,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Option<View<'_>>, String> {
        let core = self.live();
        let k = core
            .index_of(id)
            .ok_or_else(|| format!("checkpoint {id} is not retained"))?;
        let mut seen = vec![0u64; core.nchunks.div_ceil(64)];
        let mut cs: Vec<u32> = Vec::new();
        for (i, log) in core.logs[k..].iter().enumerate() {
            if i % STOP_LOGS == STOP_LOGS - 1 && stop() {
                return Ok(None);
            }
            for c in log.chunk_ids() {
                if !bit(&seen, c as usize) {
                    set_bit(&mut seen, c as usize);
                    cs.push(c);
                }
            }
        }
        cs.sort_unstable();
        let live = |c: u32| core.chunk_ptr(c as usize) as *const u64;
        let bufs = rewound_until(core.nchunks, &cs, &live, &core.logs[k..], stop);
        Ok(bufs.map(|bufs| View {
            arena: self,
            cs,
            bufs,
        }))
    }

    /// The chunks the open log holds (written since the newest checkpoint),
    /// counted by the array each starts in, most first.
    pub fn open_log_by_region(&self) -> Vec<(&'static str, usize)> {
        let core = self.core();
        let mut counts = vec![0usize; self.regions.len()];
        if let Some(log) = core.logs.last() {
            for &(c, _) in &log.entries {
                let at = (c as usize) << CHUNK_SHIFT;
                let r = match self.regions.binary_search_by(|r| r.off.cmp(&at)) {
                    Ok(i) => i,
                    Err(i) => i.saturating_sub(1),
                };
                if let Some(n) = counts.get_mut(r) {
                    *n += 1;
                }
            }
        }
        let mut v: Vec<(&'static str, usize)> = counts
            .iter()
            .enumerate()
            .filter(|(_, &n)| n > 0)
            .map(|(r, &n)| (self.regions[r].name, n))
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v
    }

    /// Measurement only: element writes so far, by the array each chunk
    /// starts in, most first.
    #[cfg(feature = "bench-count-writes")]
    pub fn write_counts_by_region(&self) -> Vec<(&'static str, u64)> {
        let mut counts: std::collections::BTreeMap<&'static str, u64> = Default::default();
        for (c, n) in WRITE_COUNTS.iter().enumerate().take(self.chunks()) {
            let n = n.load(std::sync::atomic::Ordering::Relaxed);
            if n == 0 {
                continue;
            }
            let at = c << CHUNK_SHIFT;
            let r = match self.regions.binary_search_by(|r| r.off.cmp(&at)) {
                Ok(i) => i,
                Err(i) => i.saturating_sub(1),
            };
            *counts.entry(self.regions[r].name).or_default() += n;
        }
        let mut v: Vec<_> = counts.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v
    }

    /// Compare the live space with the old run's space at checkpoint `old`
    /// of the detached branch `b` (DESIGN.md §5.3, the convergence test).
    ///
    /// Both runs started from the branch's first checkpoint `r` (the restore
    /// target), which is also retained in the live chain. A chunk can differ
    /// only if one of the runs wrote it since `r`: the old run in the
    /// branch's logs up to `old`, the new run in the live chain's logs from
    /// `r` on. For each such chunk the old value at `old` is, if the old run
    /// wrote it at all, its redo copy (the old run's last value) rewound
    /// through the branch's logs from `old` on; else -- the old run never
    /// wrote it -- its value at `r`: the live chunk rewound through the live
    /// chain's logs since `r`. Returns the chunks that differ, with pointers
    /// to the two versions (valid while the arena, the branch and the
    /// `ChunkDiff` are unchanged).
    pub fn diff_branch(&self, b: &Branch, old: CheckpointId) -> Result<ChunkDiff, String> {
        self.diff_branch_until(b, old, &mut || false)?
            .ok_or_else(|| "stopped".to_string())
    }

    /// [`diff_branch`](Self::diff_branch), asking `stop` as it rewinds the
    /// old run's logs: `Ok(None)` when it said to stop.
    pub fn diff_branch_until(
        &self,
        b: &Branch,
        old: CheckpointId,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Option<ChunkDiff>, String> {
        self.diff_branch_inner(b, old, stop, true)
    }

    /// [`diff_branch`](Self::diff_branch) including the `UNSTATED` arrays
    /// (the convergence jump adopts them too).
    pub fn diff_branch_all(&self, b: &Branch, old: CheckpointId) -> Result<ChunkDiff, String> {
        self.diff_branch_inner(b, old, &mut || false, false)?
            .ok_or_else(|| "stopped".to_string())
    }

    /// [`diff_branch_all`](Self::diff_branch_all), asking `stop` as it
    /// rewinds: `Ok(None)` when it said to stop.
    pub fn diff_branch_all_until(
        &self,
        b: &Branch,
        old: CheckpointId,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Option<ChunkDiff>, String> {
        self.diff_branch_inner(b, old, stop, false)
    }

    /// The chunks of region `name` that either run wrote since the restore
    /// target of `b` (the old run up to its checkpoint `old`, the live run
    /// since the restore), as a bitmap by chunk: every other chunk of the
    /// region holds the same words in the old run's state at `old` as now.
    pub fn branch_written(
        &self,
        b: &Branch,
        old: CheckpointId,
        name: &str,
    ) -> Result<Vec<u64>, String> {
        let core = self.live();
        let r = *b.ids.first().ok_or("empty branch")?;
        let kr = core
            .index_of(r)
            .ok_or_else(|| format!("restore target {r} is not in the live chain"))?;
        let jj = b
            .ids
            .iter()
            .position(|&x| x == old)
            .ok_or_else(|| format!("checkpoint {old} is not in the detached run"))?;
        let Some(reg) = self.regions.iter().find(|r| r.name == name) else {
            return Ok(vec![]);
        };
        let (lo, hi) = (
            reg.off / CHUNK_BYTES,
            (reg.off + reg.bytes).div_ceil(CHUNK_BYTES),
        );
        let mut seen = vec![0u64; core.nchunks.div_ceil(64)];
        for log in b.logs[..jj].iter().chain(&core.logs[kr..]) {
            for c in log.chunk_ids() {
                if (lo..hi).contains(&(c as usize)) {
                    set_bit(&mut seen, c as usize);
                }
            }
        }
        Ok(seen)
    }

    /// The old run's value at its checkpoint `old` of each chunk of `cs`
    /// (sorted, each written since the restore target: `branch_written`),
    /// rewound only for those chunks: [`diff_branch`](Self::diff_branch)'s
    /// rule for one chunk. `Ok(None)` when `stop` said to stop.
    pub fn branch_old_chunks(
        &self,
        b: &Branch,
        old: CheckpointId,
        cs: &[u32],
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Option<HashMap<u32, Vec<u64>>>, String> {
        let core = self.live();
        let r = *b.ids.first().ok_or("empty branch")?;
        let kr = core
            .index_of(r)
            .ok_or_else(|| format!("restore target {r} is not in the live chain"))?;
        let jj = b
            .ids
            .iter()
            .position(|&x| x == old)
            .ok_or_else(|| format!("checkpoint {old} is not in the detached run"))?;
        let want: std::collections::HashSet<u32> = cs.iter().copied().collect();
        let mut redo_of: ChunkMap<*const u64> = ChunkMap::default();
        for &(c, p) in &b.redo {
            if want.contains(&c) {
                redo_of.insert(c, p as *const u64);
            }
        }
        let (in_old, at_r): (Vec<u32>, Vec<u32>) = cs.iter().partition(|c| redo_of.contains_key(c));
        let n = core.nchunks;
        // The old values `OldCache` keeps at `old` are taken from there, as
        // `diff_branch_inner` takes them: a convergence test or a
        // READ-REVALIDATE comparison there rewound the side table's chunks
        // with its own (`UNSTATED`), and this rewound them again, through
        // every log of the old run's future (on Infinite Descent x2's late
        // page: 25 chunks, 400 logs, 1.1 M entries, 18 M instructions a
        // keystroke; lane EDITED-PAGE). The ones rewound here are kept too.
        // With FLASHTEX_VERIFY_OLDCACHE the kept ones are rewound as well,
        // and compared.
        let gen = core.history_gen;
        let verify = self.verify_old_cache;
        let (cached, misses): (Vec<u32>, Vec<u32>) = {
            let cache = self.old_cache.borrow();
            in_old
                .iter()
                .partition(|&&c| cache.get(old, gen, c).is_some())
        };
        let rewind = if verify { &in_old } else { &misses };
        // (nothing to rewind: no pass over the logs)
        let o = if rewind.is_empty() {
            Vec::new()
        } else {
            let Some(o) = rewound_until(n, rewind, &|c| redo_of[&c], &b.logs[jj..], stop) else {
                return Ok(None);
            };
            o
        };
        let live = |c: u32| core.chunk_ptr(c as usize) as *const u64;
        let Some(a) = rewound_until(n, &at_r, &live, &core.logs[kr..], stop) else {
            return Ok(None);
        };
        let mut out = HashMap::with_capacity(cs.len());
        for (i, &c) in rewind.iter().enumerate() {
            out.insert(c, o[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS].to_vec());
        }
        {
            let cache = self.old_cache.borrow();
            for &c in &cached {
                let v = cache.get(old, gen, c).expect("a kept chunk");
                if out.get(&c).is_some_and(|r| r[..] != v[..]) {
                    // (a verify mode: loud, so that a sweep fails)
                    eprintln!(
                        "FLASHTEX_VERIFY_OLDCACHE: chunk {c} at checkpoint {old} differs from its rewind"
                    );
                    std::process::abort();
                }
                out.insert(c, v.to_vec());
            }
        }
        for (i, &c) in at_r.iter().enumerate() {
            out.insert(c, a[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS].to_vec());
        }
        let mut cache = self.old_cache.borrow_mut();
        cache.hits += cached.len() as u64;
        cache.misses += misses.len() as u64;
        if !cached.is_empty() {
            cache.touch(old, gen);
        }
        if !misses.is_empty() {
            if verify {
                let mut mb = Vec::with_capacity(misses.len() * CHUNK_WORDS);
                for c in &misses {
                    mb.extend_from_slice(&out[c]);
                }
                cache.put(old, gen, &misses, &mb);
            } else {
                // (rewound in their order: no copy of the copy)
                cache.put(old, gen, &misses, &o);
            }
        }
        Ok(Some(out))
    }

    /// The values at `b.ids[jj]` of those chunks of `cs` (ascending) that
    /// `OldCache` keeps at a later checkpoint of the branch, a few at most
    /// after it: rewound from there through the logs between, not from the
    /// old run's end (`rewound_until` over the logs `[jj, jj + m)` from the
    /// kept values, where a rewind from the end passes all the logs from
    /// `jj`). A kept value is the state at its checkpoint, which never
    /// changes (see `OldCache`), so the two rewinds agree.
    ///
    /// The convergence jump makes this the rule when typing in one place:
    /// a compile's test, at the old run's page checkpoint, keeps the old
    /// values there; the jump puts the new run's checkpoint of the same
    /// page in front of it, and the next compile tests against that one.
    /// Its old values were the old run's end rewound through every later
    /// log again (on Infinite Descent x2's late page, 2,900 chunks through
    /// 200 logs and 740,000 entries: 48 M instructions a keystroke).
    ///
    /// `None`: `stop` stopped it. Else (m, the chunks found, their values).
    fn rewound_from_next(
        &self,
        b: &Branch,
        jj: usize,
        gen: u64,
        cs: &[u32],
        stop: &mut dyn FnMut() -> bool,
    ) -> Option<(usize, Vec<u32>, Vec<u64>)> {
        let cache = self.old_cache.borrow();
        let Some(m) = (1..=OLD_CACHE_NEXT)
            .take_while(|&m| jj + m < b.ids.len())
            .find(|&m| cache.at.iter().any(|e| e.0 == b.ids[jj + m] && e.1 == gen))
        else {
            return Some((0, vec![], vec![]));
        };
        let at = b.ids[jj + m];
        let found: Vec<u32> = cs
            .iter()
            .copied()
            .filter(|&c| cache.get(at, gen, c).is_some())
            .collect();
        if found.is_empty() {
            return Some((m, found, vec![]));
        }
        let start = |c: u32| {
            cache
                .get(at, gen, c)
                .map_or(std::ptr::null(), |v| v.as_ptr())
        };
        let nb = rewound_until(
            self.live().nchunks,
            &found,
            &start,
            &b.logs[jj..jj + m],
            stop,
        )?;
        Some((m, found, nb))
    }

    fn diff_branch_inner(
        &self,
        b: &Branch,
        old: CheckpointId,
        stop: &mut dyn FnMut() -> bool,
        skip_unstated: bool,
    ) -> Result<Option<ChunkDiff>, String> {
        let core = self.live();
        let r = *b.ids.first().ok_or("empty branch")?;
        let kr = core
            .index_of(r)
            .ok_or_else(|| format!("restore target {r} is not in the live chain"))?;
        let jj = b
            .ids
            .iter()
            .position(|&x| x == old)
            .ok_or_else(|| format!("checkpoint {old} is not in the detached run"))?;
        let n = core.nchunks;
        let mut seen = vec![0u64; n.div_ceil(64)];
        let mut cand: Vec<u32> = Vec::new();
        // Chunks wholly inside an array the comparison leaves out
        // (`UNSTATED`) are not candidates. Their old values are rewound
        // anyway, in the same pass, and kept (`OldCache`): a test that
        // passes is followed by the jump's comparison at the same
        // checkpoint, which reads them (`diff_branch_all`), and it then
        // rewinds nothing (lane P4-TYPING-200WPM (b): on *Infinite Descent*
        // each rewind is a pass over 3,100 logs, 4.5 M entries, ~140 M
        // instructions).
        let mut unstated = vec![0u64; n.div_ceil(64)];
        for r in self
            .regions
            .iter()
            .filter(|r| skip_unstated && UNSTATED.contains(&r.name))
        {
            for c in r.off.div_ceil(CHUNK_BYTES)..(r.off + r.bytes) / CHUNK_BYTES {
                set_bit(&mut unstated, c);
            }
        }
        let mut extra: Vec<u32> = Vec::new();
        for log in b.logs[..jj].iter().chain(&core.logs[kr..]) {
            for c in log.chunk_ids() {
                if !bit(&seen, c as usize) {
                    set_bit(&mut seen, c as usize);
                    if bit(&unstated, c as usize) {
                        extra.push(c);
                    } else {
                        cand.push(c);
                    }
                }
            }
        }
        // The old run's last value of the candidates it wrote at all.
        let mut redo_of: ChunkMap<*const u64> = ChunkMap::default();
        for &(c, p) in &b.redo {
            if bit(&seen, c as usize) {
                redo_of.insert(c, p as *const u64);
            }
        }
        let (mut in_old, mut at_r): (Vec<u32>, Vec<u32>) =
            cand.iter().partition(|c| redo_of.contains_key(c));
        in_old.sort_unstable();
        at_r.sort_unstable();
        extra.retain(|c| redo_of.contains_key(c));
        let t = std::time::Instant::now();
        // The old run's values at `old`: those `OldCache` holds, the rest
        // rewound from a later checkpoint's kept values
        // (`rewound_from_next`) or from the old run's end (the kept ones too
        // with FLASHTEX_VERIFY_OLDCACHE, which compares them and keeps no
        // more).
        let gen = core.history_gen;
        let verify = self.verify_old_cache;
        let (cached, misses): (Vec<u32>, Vec<u32>) = {
            let cache = self.old_cache.borrow();
            in_old
                .iter()
                .partition(|&&c| cache.get(old, gen, c).is_some())
        };
        // (the unstated ones not kept yet, with them)
        let extra_misses: Vec<u32> = {
            let cache = self.old_cache.borrow();
            extra
                .iter()
                .copied()
                .filter(|&c| cache.get(old, gen, c).is_none())
                .collect()
        };
        // What is rewound and kept is the same with the verify mode as
        // without it (the sweeps keep chunks on production's schedule):
        // the misses and, with them, in the same pass, the unstated ones not
        // kept yet. The verify mode rewinds the kept ones too, only to
        // compare them.
        let mut keep: Vec<u32> = misses.clone();
        if !misses.is_empty() {
            keep.extend(&extra_misses);
        }
        keep.sort_unstable();
        let mut rewind = keep.clone();
        if verify {
            rewind.extend(&cached);
            rewind.sort_unstable();
        }
        // (nothing to rewind: no pass over the logs)
        let mut near = 0;
        let rew = if rewind.is_empty() {
            Some(Vec::new())
        } else {
            match self.rewound_from_next(b, jj, gen, &rewind, stop) {
                Some((m, cs, nb)) if !cs.is_empty() => {
                    near = cs.len();
                    // the others from the old run's end, as before
                    let far: Vec<u32> = rewind
                        .iter()
                        .copied()
                        .filter(|c| cs.binary_search(c).is_err())
                        .collect();
                    let fb = if far.is_empty() {
                        Some(Vec::new())
                    } else {
                        rewound_until(n, &far, &|c| redo_of[&c], &b.logs[jj..], stop)
                    };
                    fb.map(|fb| {
                        let mut buf = Vec::with_capacity(rewind.len() * CHUNK_WORDS);
                        let (mut i, mut k) = (0, 0);
                        for &c in &rewind {
                            if cs.get(i) == Some(&c) {
                                buf.extend_from_slice(&nb[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS]);
                                i += 1;
                            } else {
                                buf.extend_from_slice(&fb[k * CHUNK_WORDS..(k + 1) * CHUNK_WORDS]);
                                k += 1;
                            }
                        }
                        // (FLASHTEX_VERIFY_OLDCACHE: and each of those from
                        // the old run's end too, compared)
                        if verify {
                            let full = rewound_until(n, &cs, &|c| redo_of[&c], &b.logs[jj..], stop);
                            if full.is_some_and(|f| f != nb) {
                                eprintln!(
                                    "FLASHTEX_VERIFY_OLDCACHE: chunks at checkpoint {old} rewound from the kept ones at {} differ from their rewind",
                                    b.ids[jj + m]
                                );
                                std::process::abort();
                            }
                        }
                        buf
                    })
                }
                Some(_) => rewound_until(n, &rewind, &|c| redo_of[&c], &b.logs[jj..], stop),
                None => None,
            }
        };
        let Some(rew) = rew else {
            return Ok(None);
        };
        let mut old_buf = vec![0u64; in_old.len() * CHUNK_WORDS];
        {
            let cache = self.old_cache.borrow();
            for (i, &c) in in_old.iter().enumerate() {
                let dst = &mut old_buf[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS];
                let mine = rewind.binary_search(&c).ok();
                if let Some(r) = mine {
                    dst.copy_from_slice(&rew[r * CHUNK_WORDS..(r + 1) * CHUNK_WORDS]);
                }
                let mine = mine.is_some();
                if let Some(v) = cache.get(old, gen, c) {
                    if mine && v != &dst[..] {
                        // (a verify mode: loud, so that a sweep fails)
                        eprintln!(
                            "FLASHTEX_VERIFY_OLDCACHE: chunk {c} at checkpoint {old} differs from its rewind"
                        );
                        std::process::abort();
                    }
                    dst.copy_from_slice(v);
                }
            }
        }
        {
            let mut cache = self.old_cache.borrow_mut();
            cache.hits += cached.len() as u64;
            cache.misses += misses.len() as u64;
            cache.from_next += near as u64;
            if !cached.is_empty() {
                cache.touch(old, gen);
            }
        }
        // (kept: the misses and the unstated ones rewound with them, none
        // kept yet)
        if !keep.is_empty() {
            if verify {
                let mut mb = Vec::with_capacity(keep.len() * CHUNK_WORDS);
                for &c in &keep {
                    let i = rewind.binary_search(&c).expect("a rewound chunk");
                    mb.extend_from_slice(&rew[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS]);
                }
                self.old_cache.borrow_mut().put(old, gen, &keep, &mb);
            } else {
                // (the rewound ones are the kept ones, in their order: no
                // copy of the copy)
                debug_assert!(rewind == keep);
                self.old_cache.borrow_mut().put(old, gen, &keep, &rew);
            }
        }
        // (their values are in `old_buf` now: given back before the rewind
        // at the restart point makes its own)
        drop(rew);
        let t_old = t.elapsed();
        let live = |c: u32| core.chunk_ptr(c as usize) as *const u64;
        let r_buf = rewound(n, &at_r, &live, &core.logs[kr..]);
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            let entries: usize = b.logs[jj..]
                .iter()
                .map(|l| l.entries.len() + l.deltas.len())
                .sum();
            eprintln!(
                "[arena] diff: {} candidates ({} in the old run, {} of them kept, {} from a later checkpoint's, rewound through {} logs, {} entries: {:.2} ms; {} at the restart point through {} logs: {:.2} ms)",
                cand.len(),
                in_old.len(),
                cached.len(),
                near,
                b.logs.len() - jj,
                entries,
                t_old.as_secs_f64() * 1e3,
                at_r.len(),
                core.logs.len() - kr,
                (t.elapsed() - t_old).as_secs_f64() * 1e3
            );
        }
        let mut old_at: ChunkMap<*const u64> =
            ChunkMap::with_capacity_and_hasher(cand.len(), Default::default());
        for (i, &c) in in_old.iter().enumerate() {
            old_at.insert(c, old_buf[i * CHUNK_WORDS..].as_ptr());
        }
        for (i, &c) in at_r.iter().enumerate() {
            old_at.insert(c, r_buf[i * CHUNK_WORDS..].as_ptr());
        }
        cand.sort_unstable();
        let mut out = ChunkDiff {
            compared: cand.len(),
            differing: Vec::new(),
            old_at: ChunkMap::default(),
            _bufs: (old_buf, r_buf),
            table: Default::default(),
        };
        for c in cand {
            let live = core.chunk_ptr(c as usize) as *const u64;
            let old_p = old_at[&c];
            // SAFETY: both point at CHUNK_WORDS words owned by the arena or
            // `out`, neither written during this call.
            let (a, bb) = unsafe {
                (
                    std::slice::from_raw_parts(old_p, CHUNK_WORDS),
                    std::slice::from_raw_parts(live, CHUNK_WORDS),
                )
            };
            if a != bb {
                out.differing.push((c, old_p, live));
            }
        }
        out.old_at = old_at;
        Ok(Some(out))
    }

    /// The region (array) holding byte `off` of the space, and the offset
    /// into it.
    pub fn region_at(&self, off: usize) -> (&RegionInfo, usize) {
        let r = match self.regions.binary_search_by(|r| r.off.cmp(&off)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        (&self.regions[r], off - self.regions[r].off)
    }

    /// The chunks in the open log (written since the newest checkpoint):
    /// what the intrinsics' both-paths verifier compares
    /// (`crate::intrinsics_verify`).
    pub fn open_log_chunks(&self) -> Vec<u32> {
        self.core()
            .logs
            .last()
            .map_or(vec![], |l| l.chunk_ids().collect())
    }

    /// Entries in the open log (chunks written since the newest checkpoint).
    pub fn open_log_len(&self) -> usize {
        self.core().logs.last().map_or(0, |l| l.entries.len())
    }

    /// Chunks copied by the barrier so far.
    pub fn slow_path(&self) -> u64 {
        self.core().slow_path
    }

    /// Bytes held by undo and redo logs: whole chunks (the open log, redo
    /// copies: the slab's live slots) and sealed logs.
    pub fn log_bytes(&self) -> usize {
        let c = self.core();
        c.slab.live * CHUNK_BYTES + c.sealed_bytes
    }

    /// Memory accounting (`crate::memstat`, lane P4-MEMORY): the word
    /// space (reserved, ever written, resident), the slab (mapped, in use,
    /// resident), the sealed logs of the live chain and of `branch` (their
    /// heap bytes and entries), the open log, and the prepared restore.
    pub fn mem_stats(&self, branch: Option<&Branch>) -> Vec<(&'static str, i64)> {
        let c = self.core();
        let touched = c.touched.iter().filter(|&&t| t != 0).count();
        let space_res = crate::memstat::resident(c.base, c.bytes).unwrap_or(0);
        let slab_res: usize = c
            .slab
            .blocks
            .iter()
            .map(|&b| crate::memstat::resident(b, SLAB_BLOCK_CHUNKS * CHUNK_BYTES).unwrap_or(0))
            .sum();
        let sum = |logs: &[Log]| -> (usize, usize, usize) {
            logs.iter().fold((0, 0, 0), |(b, d, w), l| {
                (b + l.sealed_bytes(), d + l.deltas.len(), w + l.words())
            })
        };
        let (live_b, live_d, live_w) = sum(&c.logs);
        let (br_b, br_d, br_w) = branch.map_or((0, 0, 0), |b| sum(&b.logs));
        let open = c.logs.last().map_or(0, |l| l.entries.len());
        let one = |p: &Prepared| {
            p.buf.capacity() * 8
                + p.cs.capacity() * 4
                + p.ids.capacity() * 8
                + p.pre.iter().filter(|d| !d.is_null()).count() * CHUNK_BYTES
        };
        let prepared = c.prepared.as_ref().map_or(0, one)
            + c.also.as_ref().map_or(0, one)
            + c.part.as_ref().map_or(0, |p| {
                // (a stopped one, `PartPrep`, kept to go on)
                p.buf.capacity() * 8
                    + p.cs.capacity() * 4
                    + p.ids.capacity() * 8
                    + p.seen.capacity() * 8
                    + p.done.capacity() * MASK_WORDS * 8
                    + p.pre.iter().filter(|d| !d.is_null()).count() * CHUNK_BYTES
                    + p.cs2.capacity() * 4
                    + p.buf2.as_ref().map_or(0, |b| b.capacity() * 8)
            });
        vec![
            ("space_reserved", c.bytes as i64),
            ("space_touched", (touched * CHUNK_BYTES) as i64),
            ("space_resident", space_res as i64),
            (
                "slab_mapped",
                (c.slab.blocks.len() * SLAB_BLOCK_CHUNKS * CHUNK_BYTES) as i64,
            ),
            ("slab_live", (c.slab.live * CHUNK_BYTES) as i64),
            ("slab_resident", slab_res as i64),
            ("open_chunks", open as i64),
            (
                "branch_redo_chunks",
                branch.map_or(0, |b| b.redo.len()) as i64,
            ),
            ("checkpoints", c.ids.len() as i64),
            ("sealed_bytes", c.sealed_bytes as i64),
            ("chain_sealed", live_b as i64),
            ("chain_deltas", live_d as i64),
            ("chain_words", live_w as i64),
            (
                "branch_checkpoints",
                branch.map_or(0, |b| b.ids.len()) as i64,
            ),
            ("branch_sealed", br_b as i64),
            ("branch_deltas", br_d as i64),
            ("branch_words", br_w as i64),
            ("prepared", prepared as i64),
            (
                "zero_released",
                ZERO_RELEASED.load(std::sync::atomic::Ordering::Relaxed) as i64,
            ),
            (
                "bookkeeping",
                (c.touched.len() + c.nchunks + c.mark.len() * 8 + c.slot.len() * 4) as i64,
            ),
        ]
    }

    /// The resident bytes of each region of the word space (`mincore`),
    /// largest first, for the regions with any (lane MEM-FOOTPRINT: which of
    /// TeX's fixed-size arrays the run actually touched).
    pub fn region_residency(&self) -> Vec<(&'static str, usize)> {
        let c = self.core();
        let mut v: Vec<(&'static str, usize)> = self
            .regions
            .iter()
            .filter(|r| r.bytes > 0)
            .filter_map(|r| {
                // SAFETY: inside the mapping (regions lie within `c.bytes`).
                let p = unsafe { c.base.add(r.off) };
                let n = crate::memstat::resident(p, r.bytes)?;
                (n > 0).then_some((r.name, n))
            })
            .collect();
        v.sort_by_key(|r| std::cmp::Reverse(r.1));
        v
    }

    /// Workers for restores; 0 picks one per core, up to 8.
    pub fn set_threads(&mut self, n: usize) {
        self.core_mut().threads = n;
    }
}

/// The chunks where the live space and an old run's checkpoint differ
/// (`Arena::diff_branch`): (chunk, old words, live words). It also reads
/// any word of the old run's space there ([`ChunkDiff::old_word`]), while
/// the arena and the branch are unchanged.
pub struct ChunkDiff {
    pub compared: usize,
    pub differing: Vec<(u32, *const u64, *const u64)>,
    /// The old run's value of every chunk either run wrote since the
    /// restore target (every other chunk is the live one).
    old_at: ChunkMap<*const u64>,
    /// Where `old_at` points.
    _bufs: (Vec<u64>, Vec<u64>),
    /// [`table`](Self::table), made once: the convergence test reads the
    /// old state through it twice (the free lists, `incr::drop_free_mem`,
    /// and the structural comparison, `iso::Old`), and each making of it
    /// was 5 M instructions (a pointer per 1 KB chunk of the space, 4 MB,
    /// freshly allocated).
    table: std::cell::OnceCell<Vec<*const u64>>,
}

impl ChunkDiff {
    /// Where each chunk of the old run's space is (`old_word`'s answer for
    /// a whole chunk), indexed by chunk. `a` is the arena the diff was made
    /// in (its chunks do not move while it lives).
    pub fn table(&self, a: &Arena) -> &[*const u64] {
        self.table.get_or_init(|| {
            let core = a.core();
            let mut t: Vec<*const u64> = (0..core.nchunks)
                .map(|c| core.chunk_ptr(c) as *const u64)
                .collect();
            for (&c, &p) in &self.old_at {
                t[c as usize] = p;
            }
            t
        })
    }

    /// Every chunk either run wrote since the restore target (the chunks
    /// compared), in no order.
    pub fn written(&self) -> Vec<u32> {
        self.old_at.keys().copied().collect()
    }

    /// The old run's words through the chunk table ([`table`](Self::table)):
    /// [`old_word`](Self::old_word) without a map lookup per word, for a
    /// reader of many (the free lists of the convergence test).
    pub fn old_words<'a>(&'a self, a: &'a Arena) -> OldWords<'a> {
        OldWords {
            table: self.table(a),
            d: self,
            a,
        }
    }

    /// The old run's 8-byte word at byte `off` of the space.
    pub fn old_word(&self, a: &Arena, off: usize) -> u64 {
        let c = (off >> CHUNK_SHIFT) as u32;
        let w = (off & (CHUNK_BYTES - 1)) >> 3;
        let p = self
            .old_at
            .get(&c)
            .copied()
            .unwrap_or_else(|| a.core().chunk_ptr(c as usize) as *const u64);
        // SAFETY: a chunk of CHUNK_WORDS words; w < CHUNK_WORDS.
        unsafe { *p.add(w) }
    }
}

/// [`ChunkDiff::old_words`].
pub struct OldWords<'a> {
    table: &'a [*const u64],
    d: &'a ChunkDiff,
    a: &'a Arena,
}

impl OldWords<'_> {
    /// [`ChunkDiff::old_word`].
    #[inline]
    pub fn word(&self, off: usize) -> u64 {
        match self.table.get(off >> CHUNK_SHIFT) {
            // SAFETY: the table holds chunk pointers of CHUNK_BYTES each,
            // valid while the arena and the diff are unchanged (both
            // borrowed).
            Some(&p) if !p.is_null() => unsafe { *p.add((off & (CHUNK_BYTES - 1)) >> 3) },
            _ => self.d.old_word(self.a, off),
        }
    }
}

/// The space at a checkpoint (`Arena::view_at`).
pub struct View<'a> {
    arena: &'a Arena,
    /// The chunks written since the checkpoint, sorted; chunk `cs[i]`'s
    /// words are `bufs[i * CHUNK_WORDS..]`. (Not a pointer per chunk of
    /// the space: that was a 4 MB vector, freed after each S₀ save and
    /// then kept by the macOS allocator; lane MEM-MODES.)
    cs: Vec<u32>,
    bufs: Vec<u64>,
}

impl View<'_> {
    pub fn chunk(&self, c: usize) -> &[u8] {
        let w: &[u64] = match self.cs.binary_search(&(c as u32)) {
            Ok(i) => &self.bufs[i * CHUNK_WORDS..(i + 1) * CHUNK_WORDS],
            Err(_) => self.arena.chunk(c),
        };
        // SAFETY: a chunk of CHUNK_WORDS words viewed as bytes.
        unsafe { std::slice::from_raw_parts(w.as_ptr() as *const u8, CHUNK_BYTES) }
    }

    /// The chunks written since the checkpoint, sorted: every chunk whose
    /// value there may differ from the live space's (some may not).
    pub fn written_since(&self) -> &[u32] {
        &self.cs
    }
}

// ---------------------------------------------------------------------------
// Arr: an array global
// ---------------------------------------------------------------------------

/// An array global of the engine: `len` elements of `T` in the word space.
/// Reads are plain loads; every write passes the barrier.
pub struct Arr<T> {
    ptr: *mut T,
    len: usize,
    cap: usize,
    /// The core's `saved` flags, biased so that the flag of the chunk
    /// holding address `a` is at `flags + (a >> CHUNK_SHIFT)` (the space
    /// starts on a chunk boundary). Never dereferenced except so offset.
    flags: *const u8,
    core: *mut Core,
    /// Measurement only: the space's first chunk as an address >>
    /// `CHUNK_SHIFT`.
    #[cfg(feature = "bench-count-writes")]
    base_chunk: usize,
    /// Measurement only: the chunk of this array's previous write.
    #[cfg(feature = "bench-count-writes")]
    last: std::cell::Cell<usize>,
}

// SAFETY: see `Arena`.
unsafe impl<T: Send> Send for Arr<T> {}

/// Measurement only: writes to the same chunk as the array's previous one.
#[cfg(feature = "bench-count-writes")]
pub static SAME_CHUNK_AS_LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Measurement only (feature `bench-count-writes`): writes per chunk.
#[cfg(feature = "bench-count-writes")]
pub static WRITE_COUNTS: [std::sync::atomic::AtomicU64; 32768] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 32768];

#[cold]
#[inline(never)]
fn out_of_bounds(i: usize, len: usize) -> ! {
    panic!("index out of bounds: the len is {len} but the index is {i}")
}

#[cold]
#[inline(never)]
fn save_cold(core: *mut Core, c: usize) {
    // SAFETY: the core outlives every array; no other reference to it is
    // live while the generated code writes an element.
    unsafe { (*core).save(c) }
}

impl<T> Arr<T> {
    const SIZE: usize = std::mem::size_of::<T>();
    /// An element can straddle two chunks only if its size is not a power
    /// of two (Plan::reserve aligns the rest).
    const STRADDLES: bool = !Self::SIZE.is_power_of_two();

    /// The barrier for the chunk holding byte address `a` of the space.
    #[inline(always)]
    fn touch_addr(&self, a: usize) {
        let flag = self.flags.wrapping_add(a >> CHUNK_SHIFT);
        // Measurement only: the branchless barrier, an unconditional store
        // of the chunk's flag (what a dirty map without pre-images would
        // need). Checkpoints are wrong with it; never ship it.
        if cfg!(feature = "bench-store-barrier") {
            // SAFETY: as below; the map is owned by the core and writable.
            unsafe { *(flag as *mut u8) = 1 };
            return;
        }
        // SAFETY: `a` lies in this array's region, so `flag` is the saved
        // flag of its chunk, inside the core's map.
        if unsafe { *flag } == 0 {
            // SAFETY: the core outlives the array.
            let base = unsafe { (*self.core).base } as usize;
            save_cold(self.core, (a - base) >> CHUNK_SHIFT);
        }
    }

    /// The write barrier for element `i` (already bounds-checked).
    #[inline(always)]
    fn touch(&self, i: usize) {
        #[cfg(feature = "bench-count-writes")]
        {
            let c = ((self.ptr as usize + i * Self::SIZE) >> CHUNK_SHIFT) - self.base_chunk;
            WRITE_COUNTS[c.min(32767)].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.last.replace(c) == c {
                SAME_CHUNK_AS_LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        // Measurement only (docs/evidence/p4-l1-2026-09-29): the same
        // layout without the barrier, which makes checkpoints wrong.
        if cfg!(feature = "bench-no-barrier") {
            return;
        }
        let a = self.ptr as usize + i * Self::SIZE;
        self.touch_addr(a);
        if Self::STRADDLES {
            let a2 = a + Self::SIZE - 1;
            if (a2 ^ a) >> CHUNK_SHIFT != 0 {
                self.touch_addr(a2);
            }
        }
    }

    /// The barrier for elements `lo..hi`.
    fn touch_range(&self, lo: usize, hi: usize) {
        if lo >= hi {
            return;
        }
        let first = (self.ptr as usize + lo * Self::SIZE) >> CHUNK_SHIFT;
        let last = (self.ptr as usize + hi * Self::SIZE - 1) >> CHUNK_SHIFT;
        for c in first..=last {
            self.touch_addr(c << CHUNK_SHIFT);
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    /// Elements `lo..hi` for writing, through the barrier.
    pub fn slice_mut(&mut self, lo: usize, hi: usize) -> &mut [T] {
        if lo > hi || hi > self.len {
            out_of_bounds(hi, self.len);
        }
        self.touch_range(lo, hi);
        // SAFETY: in bounds; `&mut self` makes the slice unique.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.add(lo), hi - lo) }
    }

    /// web2c's `xmalloc_array(T, n-1)`: `n` fresh zero elements.
    pub fn alloc_len(&mut self, n: usize) {
        if n > self.cap {
            panic!(
                "flashtex: array of {n} elements exceeds its reserved {}",
                self.cap
            );
        }
        self.len = n;
        let s = self.slice_mut(0, n);
        // SAFETY: every element type of the space is plain old data whose
        // all-zero bit pattern is its default value.
        unsafe { std::ptr::write_bytes(s.as_mut_ptr(), 0, n) };
    }

    /// web2c's `xrealloc_array(p, T, n-1)`: keep the first elements, new
    /// ones are zero (as `Vec::resize` with the default value made them).
    pub fn resize_len(&mut self, n: usize) {
        if n > self.cap {
            panic!(
                "flashtex: array of {n} elements exceeds its reserved {}",
                self.cap
            );
        }
        let old = self.len;
        self.len = n;
        if n > old {
            let s = self.slice_mut(old, n);
            // SAFETY: as in alloc_len.
            unsafe { std::ptr::write_bytes(s.as_mut_ptr(), 0, n - old) };
        }
    }

    /// The logical length, spilled with the scalars at a checkpoint.
    pub fn len_mut(&mut self) -> &mut usize {
        &mut self.len
    }
}

impl<T> Deref for Arr<T> {
    type Target = [T];
    #[inline(always)]
    fn deref(&self) -> &[T] {
        // SAFETY: `len` initialised elements live at `ptr`.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl<T, I: std::slice::SliceIndex<[T]>> Index<I> for Arr<T> {
    type Output = I::Output;
    #[inline(always)]
    fn index(&self, i: I) -> &I::Output {
        &(**self)[i]
    }
}

impl<T> IndexMut<usize> for Arr<T> {
    #[inline(always)]
    fn index_mut(&mut self, i: usize) -> &mut T {
        if i >= self.len {
            out_of_bounds(i, self.len);
        }
        self.touch(i);
        // SAFETY: in bounds; `&mut self` makes the reference unique.
        unsafe { &mut *self.ptr.add(i) }
    }
}

macro_rules! range_mut {
    ($($r:ty => |$s:ident, $x:ident| $lo:expr, $hi:expr;)*) => {$(
        impl<T> IndexMut<$r> for Arr<T> {
            #[allow(unused_variables)]
            fn index_mut(&mut self, $x: $r) -> &mut [T] {
                let $s = &*self;
                let (lo, hi) = ($lo, $hi);
                self.slice_mut(lo, hi)
            }
        }
    )*};
}

range_mut! {
    std::ops::Range<usize> => |s, r| r.start, r.end;
    std::ops::RangeFrom<usize> => |s, r| r.start, s.len;
    std::ops::RangeTo<usize> => |s, r| 0, r.end;
    std::ops::RangeInclusive<usize> => |s, r| *r.start(), *r.end() + 1;
    std::ops::RangeFull => |s, r| { let _ = r; 0 }, s.len;
}

// ---------------------------------------------------------------------------
// ArrView: an array global's address, length and barrier in a local
// ---------------------------------------------------------------------------

/// A copy of a **fixed-length** array global's header (`Arr::view`), which
/// `tools/web2rust --array-view NAME` puts in a local at the start of each
/// routine that indexes the array. The generated code then indexes the view
/// instead of `self.NAME`. Only `mem` and `eqtb` are viewed
/// (`web2rust-default.args`): a view costs its loads at every call of the
/// routine, and for the other arrays that cost more than it saved (measured,
/// P6).
///
/// Why: every element write is a store through a raw pointer, which LLVM
/// must assume can change any field of `Globals` once `&mut self` has been
/// passed to a call. So after each write it reloads the array's address,
/// length and flag pointer from `Globals` before the next access. A local is
/// not reachable through any pointer, so it stays in a register. Nothing
/// else changes: reads and writes are bounds-checked against the same length
/// (views are made only of arrays created at their full length and never
/// resized: web2c's fixed arrays, never `xmalloc_array`'d), and writes pass
/// the same barrier as `Arr`'s.
///
/// The length is the const parameter `N`, the array's length as web2rust
/// knows it when it writes the routine, and [`Arr::view`] checks it against
/// the array's own. So every subscript is still checked against the array's
/// length, but against a constant: the check needs no register and no load,
/// and for a constant subscript (`eqtb`'s parameters, `mem`'s fixed heads)
/// the compiler drops it, as its outcome is known when the code is compiled
/// (lane PERF-COLD).
pub struct ArrView<T, const N: usize> {
    ptr: *mut T,
    flags: *const u8,
    core: *mut Core,
}

impl<T, const N: usize> Clone for ArrView<T, N> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, const N: usize> Copy for ArrView<T, N> {}

#[cold]
#[inline(never)]
fn view_len_mismatch(len: usize, n: usize) -> ! {
    panic!("array view of length {n} made of an array of length {len}")
}

impl<T> Arr<T> {
    /// This array's view (see [`ArrView`]), of length `N`, which is the
    /// array's length. Only for an array whose length never changes: a view
    /// keeps the length it was made with.
    ///
    /// `N` is the array's length by construction: web2rust writes the same
    /// expression as `N` and as the length `Globals::new` creates the array
    /// with (`__arena.arr(__r_NAME, LEN)`), and it makes views only of an
    /// array that is never (re)allocated (`--array-view`), whose length
    /// nothing changes after (`alloc_len`, `resize_len` and the checkpoint's
    /// `len_mut` serve only the growable arrays). So the check here is a
    /// debug assertion, which every debug-built test runs at every view: in
    /// a release build a check per routine call cost more than the constant
    /// bound saved (PERF-COLD, PR #2411).
    #[inline(always)]
    pub fn view<const N: usize>(&self) -> ArrView<T, N> {
        if cfg!(debug_assertions) && self.len != N {
            view_len_mismatch(self.len, N);
        }
        ArrView {
            ptr: self.ptr,
            flags: self.flags,
            core: self.core,
        }
    }
}

impl<T> Arr<T> {
    /// Element `i` of an array of fixed length `N` for reading (web2rust's
    /// reads of a fixed-length array that is not viewed, through
    /// `crate::ix`): checked against the constant `N` when `checked`. `N` is
    /// the array's length by construction, as for [`Arr::view`].
    #[inline(always)]
    pub fn at_n<const N: usize>(&self, i: usize, checked: bool) -> &T {
        if cfg!(debug_assertions) && self.len != N {
            view_len_mismatch(self.len, N);
        }
        if checked && i >= N {
            out_of_bounds(i, N);
        }
        // SAFETY: in bounds when checked; otherwise only the benchmarking
        // feature `unchecked-reads` gets here (`crate::ix`).
        unsafe { &*self.ptr.add(i) }
    }
}

impl<T, const N: usize> ArrView<T, N> {
    const SIZE: usize = std::mem::size_of::<T>();
    const STRADDLES: bool = !Self::SIZE.is_power_of_two();

    /// `Arr::touch_addr`.
    #[inline(always)]
    fn touch_addr(&self, a: usize) {
        let flag = self.flags.wrapping_add(a >> CHUNK_SHIFT);
        if cfg!(feature = "bench-store-barrier") {
            // SAFETY: as in `Arr::touch_addr`.
            unsafe { *(flag as *mut u8) = 1 };
            return;
        }
        // SAFETY: as in `Arr::touch_addr`: `a` lies in the array's region.
        if unsafe { *flag } == 0 {
            // SAFETY: the core outlives every array and view.
            let base = unsafe { (*self.core).base } as usize;
            save_cold(self.core, (a - base) >> CHUNK_SHIFT);
        }
    }

    /// The write barrier for element `i` (already bounds-checked): exactly
    /// `Arr::touch`'s.
    #[inline(always)]
    fn touch(&self, i: usize) {
        if cfg!(feature = "bench-no-barrier") {
            return;
        }
        let a = self.ptr as usize + i * Self::SIZE;
        self.touch_addr(a);
        if Self::STRADDLES {
            let a2 = a + Self::SIZE - 1;
            if (a2 ^ a) >> CHUNK_SHIFT != 0 {
                self.touch_addr(a2);
            }
        }
    }

    /// Element `i` for reading, bounds-checked.
    #[inline(always)]
    pub fn get(&self, i: usize) -> &T {
        if i >= N {
            out_of_bounds(i, N);
        }
        // SAFETY: in bounds; the elements live as long as the arena, which
        // outlives the routine holding the view.
        unsafe { &*self.ptr.add(i) }
    }

    /// Element `i` for reading without the check: only for the
    /// `unchecked-reads` measurement feature (`crate::ix`).
    ///
    /// # Safety
    /// `i` must be below the view's length.
    #[inline(always)]
    pub unsafe fn get_unchecked(&self, i: usize) -> &T {
        // SAFETY: the caller's.
        unsafe { &*self.ptr.add(i) }
    }

    /// Element `i` for writing, bounds-checked and through the barrier.
    #[inline(always)]
    pub fn get_mut(&mut self, i: usize) -> &mut T {
        if i >= N {
            out_of_bounds(i, N);
        }
        self.touch(i);
        // SAFETY: in bounds; the generated code holds no other reference to
        // the element while it writes (it reads elements by value).
        unsafe { &mut *self.ptr.add(i) }
    }
}

impl<T, const N: usize> Index<usize> for ArrView<T, N> {
    type Output = T;
    #[inline(always)]
    fn index(&self, i: usize) -> &T {
        self.get(i)
    }
}

impl<T, const N: usize> IndexMut<usize> for ArrView<T, N> {
    #[inline(always)]
    fn index_mut(&mut self, i: usize) -> &mut T {
        self.get_mut(i)
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Arr<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Arr[{} of {}]", self.len, self.cap)
    }
}

// ---------------------------------------------------------------------------
// The scalar globals
// ---------------------------------------------------------------------------

/// What the generated `Globals::visit_scalars` calls for each scalar global
/// (and each growable array's length), in declaration order.
pub trait Visit {
    fn pod<T: Copy>(&mut self, x: &mut T);
    fn arr_len<T>(&mut self, a: &mut Arr<T>) {
        self.pod(a.len_mut());
    }
}

/// Copies every scalar into a byte image (the spill).
pub struct Spill {
    pub buf: Vec<u8>,
}

impl Visit for Spill {
    fn pod<T: Copy>(&mut self, x: &mut T) {
        let n = std::mem::size_of::<T>();
        // SAFETY: T is one of the engine's plain-old-data types (integers,
        // reals, booleans, byte arrays and records of them, without padding).
        let b = unsafe { std::slice::from_raw_parts(x as *const T as *const u8, n) };
        self.buf.extend_from_slice(b);
        self.buf.resize(self.buf.len() + (slot::<T>() - n), 0);
    }
}

/// Reads every scalar back from a byte image (the fill).
pub struct Fill<'a> {
    pub src: &'a [u8],
    pub pos: usize,
}

impl Visit for Fill<'_> {
    fn pod<T: Copy>(&mut self, x: &mut T) {
        let n = std::mem::size_of::<T>();
        let b = &self.src[self.pos..self.pos + n];
        // SAFETY: the bytes were written by `Spill` from a value of the same
        // type in the same position, so they are a valid `T`.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), x as *mut T as *mut u8, n) };
        self.pos += slot::<T>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Miri interprets every access, so under it the tests run at a
    /// fiftieth of their size (PARALLEL_MIN is lowered to match).
    fn miri_scaled(n: usize) -> usize {
        if cfg!(miri) {
            (n / 50).max(1024)
        } else {
            n
        }
    }

    fn space(words: usize) -> (Arena, Arr<u64>) {
        let words = miri_scaled(words);
        let mut p = Plan::new(64);
        let r = p.reserve::<u64>("t", words);
        let a = p.build();
        let arr = a.arr(r, words);
        (a, arr)
    }

    fn scribble(arr: &mut Arr<u64>, seed: u64, n: usize) {
        let n = if cfg!(miri) { (n / 50).max(10) } else { n };
        let mut x = seed;
        for _ in 0..n {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let i = (x as usize) % arr.len();
            arr[i] = shaped(x);
        }
    }

    /// A word whose halves take every packed width (`pack_words`): zero,
    /// one, two or four bytes, positive and negative.
    fn shaped(x: u64) -> u64 {
        let half = |y: u64| -> u32 {
            match (y >> 61) & 7 {
                0 => 0,
                1 => (y as i8) as i32 as u32,
                2 => (y as i16) as i32 as u32,
                3 => y as u32,
                4 => 1,
                5 => u32::MAX,
                6 => (y >> 8) as u16 as u32,
                _ => 0x8000_0000 | y as u32,
            }
        };
        half(x) as u64 | (half(x.rotate_left(29)) as u64) << 32
    }

    #[test]
    fn packed_words_round_trip() {
        let mut x = 7u64;
        let mut vals = vec![];
        for _ in 0..10_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            vals.push(shaped(x));
        }
        vals.extend([
            0,
            1,
            u64::MAX,
            0x7f,
            0x80,
            0xff,
            0x7fff,
            0x8000,
            0xffff_8000,
            1 << 32,
            0x8000_0000_0000_0000,
        ]);
        // The packing as it was written before it lost its branches
        // (COLD-FIRST): the bytes must be the same.
        let reference = |vals: &[u64], out: &mut Vec<u8>| {
            let tag = |x: u32| match x as i32 {
                0 => 0usize,
                v if v as i8 as i32 == v => 1,
                v if v as i16 as i32 == v => 2,
                _ => 3,
            };
            let t0 = out.len();
            out.resize(t0 + vals.len().div_ceil(2), 0);
            for (i, &x) in vals.iter().enumerate() {
                let (lo, hi) = (x as u32, (x >> 32) as u32);
                let (tl, th) = (tag(lo), tag(hi));
                out[t0 + i / 2] |= ((tl | th << 2) as u8) << ((i & 1) * 4);
                out.extend_from_slice(&lo.to_le_bytes()[..HALF_LEN[tl]]);
                out.extend_from_slice(&hi.to_le_bytes()[..HALF_LEN[th]]);
            }
        };
        for n in [0usize, 1, 2, 3, 4, 5, 63, 64, 65, 127, 128] {
            for start in [0usize, 5, 333] {
                let chunk = &vals[start..start + n];
                let mut bytes = vec![9u8; 3];
                pack_words(chunk, &mut bytes);
                let mut want = vec![9u8; 3];
                reference(chunk, &mut want);
                assert_eq!(bytes, want, "n {n} start {start}");
                let mut mask = [0u64; MASK_WORDS];
                // the first n bits set, any n words do
                for k in 0..n {
                    mask[k / 64] |= 1 << (k % 64);
                }
                let d = Delta { c: 0, at: 3, mask };
                let mut out = [0u64; CHUNK_WORDS];
                d.unpack(&bytes, &mut out);
                assert_eq!(&out[..n], chunk);
                assert_eq!(d.packed_len(&bytes), bytes.len() - 3);
                // apply_under with every other word already done
                let mut dst = [0u64; CHUNK_WORDS];
                let mut done = [0xaaaa_aaaa_aaaa_aaaau64; MASK_WORDS];
                // SAFETY: `dst` is CHUNK_WORDS words.
                unsafe { d.apply_under(&bytes, dst.as_mut_ptr(), &mut done) };
                for k in 0..n {
                    let want = if (0xaaaa_aaaa_aaaa_aaaau64 >> (k % 64)) & 1 == 1 {
                        0
                    } else {
                        chunk[k]
                    };
                    assert_eq!(dst[k], want, "n {n} start {start} word {k}");
                }
            }
        }
        // every length up to 300, appended one after another to one vector
        // (spare capacity left by the one before: lane BEAMER's unzeroed stores)
        let (mut bytes, mut want) = (vec![], vec![]);
        for n in 0..300usize {
            let chunk = &vals[n * 7..n * 7 + n];
            pack_words(chunk, &mut bytes);
            reference(chunk, &mut want);
            assert_eq!(bytes, want, "appended n {n}");
        }
        // scattered masks, both mask words, only the second needed
        let mask = [0x8000_0000_0000_0011u64, 0x0100_0000_0000_8001];
        let chunk = &vals[40..46];
        let mut bytes = vec![];
        pack_words(chunk, &mut bytes);
        let d = Delta { c: 0, at: 0, mask };
        let mut dst = [0u64; CHUNK_WORDS];
        let mut done = [u64::MAX, 0];
        // SAFETY: as above.
        unsafe { d.apply_under(&bytes, dst.as_mut_ptr(), &mut done) };
        assert_eq!([dst[64], dst[79], dst[120]], [chunk[3], chunk[4], chunk[5]]);
        assert_eq!(dst[0] | dst[4] | dst[63], 0);
    }

    /// MEM-BASELINE: pages written with zeros are given back and read as
    /// zero; pages with a nonzero word are kept; checkpoints, restores and
    /// later writes see the same space as without it.
    #[test]
    fn zero_pages_are_given_back_and_read_the_same() {
        let (mut a, mut arr) = space(1 << 20); // 8 MB (Miri: a fiftieth)
        let words = arr.len();
        // TeX's `initialize`: every word cleared, so every page resident
        for i in 0..words {
            arr[i] = 0;
        }
        // a few nonzero words, one per 64 KB
        for i in (0..words).step_by(8192) {
            arr[i] = i as u64 + 1;
        }
        let id0 = a.checkpoint();
        let before = arr.to_vec();
        let page = os::page_size();
        let r0 = crate::memstat::resident(arr.as_ptr() as *const u8, words * 8);
        // (told to stop once a part is given back: the rest goes at the next
        // call)
        let held = || crate::memstat::resident(arr.as_ptr() as *const u8, words * 8);
        let stopped = a.release_zero_pages_unless(&|| held() < r0);
        let r01 = held();
        // (not read in between: a read brings a page back in)
        let rest = a.release_zero_pages();
        let given = match (r0, r01) {
            (Some(x), Some(y)) if cfg!(unix) && !cfg!(miri) => {
                assert_eq!(stopped, None, "it stopped");
                assert!(y < x && rest > 0, "a part first: {x} -> {y}, then {rest}");
                x - y + rest
            }
            _ => stopped.unwrap_or(0) + rest,
        };
        let r1 = crate::memstat::resident(arr.as_ptr() as *const u8, words * 8);
        // (Miri cannot say which pages are resident, `mincore`: nothing is
        // given back there, and the rest is checked all the same)
        if cfg!(unix) && !cfg!(miri) {
            // every page but the 128 with a nonzero word
            let kept = words.div_ceil(8192);
            assert!(given >= words * 8 - kept * page - 2 * page, "given {given}");
            if let (Some(r0), Some(r1)) = (r0, r1) {
                assert!(
                    r1 + given <= r0 + page,
                    "resident {r0} -> {r1}, given {given}"
                );
            }
        }
        assert!(arr[..] == before[..], "the same bytes");
        // written again after it: through the barrier, as any write
        scribble(&mut arr, 3, 4000);
        let after = arr.to_vec();
        let id1 = a.checkpoint();
        assert!(a.release_zero_pages() <= given);
        // a second trim reads no page it gave back (nothing comes back in)
        let r2 = crate::memstat::resident(arr.as_ptr() as *const u8, words * 8);
        assert_eq!(a.release_zero_pages(), 0);
        assert_eq!(
            crate::memstat::resident(arr.as_ptr() as *const u8, words * 8),
            r2
        );
        let br = a.restore_branch(id0).unwrap();
        assert!(arr[..] == before[..], "restore to before");
        a.converge(br, id0).unwrap();
        assert!(arr[..] == after[..], "jump back");
        a.restore_discard(id1).unwrap();
        assert!(arr[..] == after[..]);
    }

    #[test]
    fn restore_to_every_checkpoint_and_converge() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 1, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..20 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 100 + k, 3000);
        }
        let end = arr.to_vec();
        for i in [0usize, 7, 19, 3] {
            let br = a.restore_branch(ids[i]).unwrap();
            assert!(arr[..] == copies[i][..], "restore to {i}");
            a.converge(br, ids[i]).unwrap();
            assert!(arr[..] == end[..], "jump back from {i}");
        }
        a.restore_discard(ids[5]).unwrap();
        assert!(arr[..] == copies[5][..]);
        assert_eq!(a.checkpoint_ids(), &ids[..=5]);
    }

    /// A jump to a checkpoint after the restore target: the old run's
    /// redo holds chunks it wrote before that checkpoint and not after,
    /// which go in with the rest (their state there, which the live state
    /// equals) -- the old run's latest state, and its later checkpoints,
    /// come back whole.
    #[test]
    fn a_jump_past_the_restore_target_takes_the_old_runs_state() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 1, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        let n = arr.len();
        for k in 0..10 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            // (each stretch its own chunk, far from arr[7]'s)
            for j in 0..30 {
                arr[n / 2 + k * 30 + j] = shaped(k as u64 * 1000 + j as u64 + 1);
            }
            if k == 2 {
                // (its chunk: written only between checkpoints 2 and 3)
                arr[7] = 0x1234_5678_9abc;
            }
        }
        let end = arr.to_vec();
        let br = a.restore_branch(ids[1]).unwrap();
        assert!(arr[..] == copies[1][..]);
        // the new run reaches checkpoint 3's state
        for (i, &v) in copies[3].iter().enumerate() {
            if arr[i] != v {
                arr[i] = v;
            }
        }
        a.checkpoint();
        a.converge(br, ids[3]).unwrap();
        assert!(arr[..] == end[..], "the old run's latest state");
        for i in [8usize, 5, 3] {
            a.restore_discard(ids[i]).unwrap();
            assert!(arr[..] == copies[i][..], "its checkpoint {i}");
        }
    }

    /// P4-TYPING-200WPM (a): a preparation stopped part way (at every kind
    /// of step: looking through the logs, copying, rewinding, the redo) is
    /// kept and goes on from there, in the next `prepare_restore` to the
    /// same target or, once its rewind is done, in the restore itself, also
    /// when the live state was written in between; the restore equals a plain one and the jump back
    /// gives the old state. One for another target, or from before a new
    /// checkpoint, is not used.
    #[test]
    fn stopped_preparations_go_on_where_they_stopped() {
        // (more than STOP_LOGS logs and STOP_CHUNKS chunks: every step can
        // be stopped)
        let (mut a, mut arr) = space(400_000);
        scribble(&mut arr, 3, 20_000);
        let mut ids = vec![];
        let mut copies = std::collections::HashMap::new();
        for k in 0..150u64 {
            ids.push(a.checkpoint());
            if [0, 4, 5, 6, 9, 13, 70].contains(&k) {
                copies.insert(k as usize, arr.to_vec());
            }
            scribble(&mut arr, 300 + k, 400);
        }
        // a stop after `n` questions
        let after = |n: usize| {
            let mut k = 0usize;
            move || {
                k += 1;
                k > n
            }
        };
        let mut round = 0u64;
        for i in [0usize, 5, 13, 70] {
            for n in [0usize, 1, 2, 3, 5, 8, 40] {
                round += 1;
                let _ = a.prepare_restore(ids[i], &mut after(n));
                // written in between, then stopped again further on
                scribble(&mut arr, 900 + round, 150);
                let _ = a.prepare_restore(ids[i], &mut after(n + 1));
                scribble(&mut arr, 1900 + round, 150);
                let end = arr.to_vec();
                let br = a.restore_branch(ids[i]).unwrap();
                assert!(
                    arr[..] == copies[&i][..],
                    "restore to {i}, stopped after {n}"
                );
                a.converge(br, ids[i]).unwrap();
                assert!(arr[..] == end[..], "jump back from {i}, stopped after {n}");
            }
        }
        // stopped for one target, restored to another: not used
        let _ = a.prepare_restore(ids[4], &mut after(2));
        let end = arr.to_vec();
        let br = a.restore_branch(ids[9]).unwrap();
        assert!(arr[..] == copies[&9][..], "restore to another target");
        a.converge(br, ids[9]).unwrap();
        assert!(arr[..] == end[..]);
        // stopped, then a checkpoint: not used
        let _ = a.prepare_restore(ids[6], &mut after(2));
        scribble(&mut arr, 4000, 100);
        let last = a.checkpoint();
        let _ = last;
        let br = a.restore_branch(ids[6]).unwrap();
        assert!(arr[..] == copies[&6][..], "restore after a checkpoint");
        a.drop_branch(br);
    }

    /// A preparation stopped while a branch was detached, then the branch
    /// reattached: the part was copied from the abandoned run's state and
    /// rewound through its logs, so it is not used. (When the branch holds
    /// only its target and no checkpoint was taken while it was detached,
    /// the checkpoint list after the reattach is the one the part saw:
    /// `reattach` drops the part itself.)
    #[test]
    fn a_part_from_before_a_reattach_is_not_used() {
        let after = |n: usize| {
            let mut k = 0usize;
            move || {
                k += 1;
                k > n
            }
        };
        for n in [1usize, 2, 3, 5] {
            let (mut a, mut arr) = space(400_000);
            scribble(&mut arr, 3, 20_000);
            for k in 0..8u64 {
                a.checkpoint();
                scribble(&mut arr, 300 + k, 400);
            }
            let target = a.checkpoint();
            let at_target = arr.to_vec();
            // the old run writes after its newest checkpoint
            scribble(&mut arr, 77 + n as u64, 3000);
            let old_end = arr.to_vec();
            let br = a.restore_branch(target).unwrap();
            assert_eq!(br.ids, vec![target]);
            assert!(arr[..] == at_target[..]);
            // the new run writes elsewhere, takes no checkpoint, and a
            // preparation to the same target stops in its copies
            scribble(&mut arr, 880 + n as u64, 3000);
            assert!(!a.prepare_restore(target, &mut after(n)));
            assert!(a.core().part.is_some(), "stopped part way ({n})");
            let ids = a.checkpoint_ids().to_vec();
            a.reattach(br).unwrap();
            assert!(arr[..] == old_end[..]);
            assert_eq!(a.checkpoint_ids(), &ids[..], "the same checkpoint list");
            assert!(
                a.core().part.is_none(),
                "the reattach dropped the part ({n})"
            );
            // the next preparation (`prepare_next`) starts afresh
            assert!(a.prepare_restore(target, &mut || false));
            let br = a.restore_branch(target).unwrap();
            assert!(arr[..] == at_target[..], "restore after the reattach ({n})");
            a.converge(br, target).unwrap_or_else(|e| panic!("{e}"));
            assert!(arr[..] == old_end[..], "jump back ({n})");
        }
    }

    /// A prepared restore equals a plain one, also when the live state was
    /// written after the preparation, and a stale one is not used.
    #[test]
    fn prepared_restores_equal_plain_ones() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 1, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..20 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 100 + k, 3000);
        }
        for (n, i) in [0usize, 7, 19, 3, 12].into_iter().enumerate() {
            assert!(a.prepare_restore(ids[i], &mut || false));
            // written after the preparation (the open log grows)
            scribble(&mut arr, 500 + n as u64, 200);
            let end = arr.to_vec();
            let br = a.restore_branch(ids[i]).unwrap();
            assert!(arr[..] == copies[i][..], "prepared restore to {i}");
            a.converge(br, ids[i]).unwrap();
            assert!(arr[..] == end[..], "jump back from {i}");
        }
        // the redo made ahead (`Prepared::pre`): written after the
        // preparation heavily, so that most prepared chunks the barrier had
        // not saved are written again before the restore, and some are not
        for (n, i) in [2usize, 15, 9].into_iter().enumerate() {
            assert!(a.prepare_restore(ids[i], &mut || false));
            let p = a.core().prepared.as_ref().unwrap();
            // (Miri's 1/50 scale writes too few words for a prepared chunk to
            // be one the barrier has not saved: the restores below are still
            // checked there, only not this precondition)
            assert!(
                cfg!(miri) || p.pre.iter().any(|d| !d.is_null()),
                "a redo made ahead"
            );
            scribble(&mut arr, 1000 + n as u64, 2_000);
            let end = arr.to_vec();
            let br = a.restore_branch(ids[i]).unwrap();
            assert!(
                arr[..] == copies[i][..],
                "prepared restore to {i}, written since"
            );
            a.converge(br, ids[i]).unwrap();
            assert!(arr[..] == end[..], "jump back from {i}, written since");
        }
        // stale: a checkpoint since the preparation
        assert!(a.prepare_restore(ids[5], &mut || false));
        let extra = a.checkpoint();
        scribble(&mut arr, 777, 300);
        let br = a.restore_branch(ids[5]).unwrap();
        assert!(arr[..] == copies[5][..], "stale preparation not used");
        a.drop_branch(br);
        let _ = extra;
        // stopped
        assert!(!a.prepare_restore(ids[2], &mut || true) || ids.len() < 64);
        // stopped inside the copies (fewer logs than one `STOP_LOGS` but more
        // chunks than one `STOP_CHUNKS`: P4-TYPING-200WPM), at each question
        // in turn: nothing prepared, no slab chunk in use but the kept
        // part's redo made ahead (`PartPrep`), and the restore after the
        // stops, which takes the part, equals a plain one (at Miri's 1/50
        // scale too: its `STOP_CHUNKS` is lowered to match)
        let live0 = a.core().slab.live;
        for n in 1..6 {
            let mut asked = 0;
            assert!(!a.prepare_restore(ids[0], &mut || {
                asked += 1;
                asked >= n
            }));
            assert!(a.core().prepared.is_none());
            let held = a
                .core()
                .part
                .as_ref()
                .map_or(0, |p| p.pre.iter().filter(|d| !d.is_null()).count());
            assert_eq!(
                a.core().slab.live,
                live0 + held,
                "only the kept part holds slab chunks ({n})"
            );
        }
        let end = arr.to_vec();
        let br = a.restore_branch(ids[0]).unwrap();
        assert!(a.core().part.is_none(), "the restore took the kept part");
        assert!(arr[..] == copies[0][..], "a restore after the stops");
        a.converge(br, ids[0]).unwrap();
        assert!(arr[..] == end[..]);
    }

    /// A reattach leaves a prepared restore to its target (LIVE-30MS): the
    /// next restore there equals a plain one, the jump back from it too,
    /// and the preparation is exactly what the reattached logs rewind to.
    #[test]
    fn a_reattach_prepares_the_restore_to_its_target() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 1, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..20 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 100 + k, 3000);
        }
        let end = arr.to_vec();
        for (n, i) in [4usize, 4, 11, 0].into_iter().enumerate() {
            let br = a.restore_branch(ids[i]).unwrap();
            assert!(arr[..] == copies[i][..], "restore to {i}");
            // a paused run: a few pages of its own, then abandoned
            for m in 0..3 {
                scribble(&mut arr, 900 + 10 * n as u64 + m, 1500);
                a.checkpoint();
            }
            a.reattach(br).unwrap();
            assert!(arr[..] == end[..], "reattached at {i}");
            a.core().verify_prepared().unwrap();
            let p = a.core().prepared.as_ref().expect("prepared");
            assert_eq!(p.id, ids[i]);
            let br = a.restore_branch(ids[i]).unwrap();
            assert!(arr[..] == copies[i][..], "prepared restore to {i}");
            a.converge(br, ids[i]).unwrap();
            assert!(arr[..] == end[..], "jump back from {i}");
        }
    }

    /// EDITED-PAGE: a READ-REVALIDATE compile's two restores, both worked
    /// out ahead (`prepare_restore` to `P0`, `prepare_also` to `P2`): the
    /// restore to `P0` takes the first, the run is abandoned (reattach), and
    /// the restore to `P2` takes the second; each equals a plain restore, the
    /// second one's redo (made at the restore, none ahead) gives the jump
    /// back, and a stale or stopped second preparation is not used.
    #[test]
    fn a_revalidations_second_restore_is_prepared_too() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 3, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..20 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 300 + k, 3000);
        }
        let end = arr.to_vec();
        for (n, (p0, p2)) in [(4usize, 6usize), (4, 6), (10, 15), (0, 19)]
            .into_iter()
            .enumerate()
        {
            assert!(a.prepare_restore(ids[p0], &mut || false));
            assert!(a.prepare_also(ids[p2], &mut || false));
            assert!(a.core().also.as_ref().is_some_and(|p| p.pre.is_empty()));
            // (written after the preparations: the open log grows)
            scribble(&mut arr, 700 + n as u64, 200);
            let end_n = arr.to_vec();
            let br = a.restore_branch(ids[p0]).unwrap();
            assert!(arr[..] == copies[p0][..], "restore to {p0}");
            assert!(a.core().also.is_some(), "the first restore kept the second");
            // the window, then the comparison held: abandoned
            scribble(&mut arr, 800 + n as u64, 1000);
            a.checkpoint();
            a.reattach(br).unwrap();
            assert!(arr[..] == end_n[..], "reattached");
            let k = a.core().index_of(ids[p2]).unwrap();
            let also = a.core().also.as_ref().unwrap();
            a.core().verify_prepared_use(also, k).unwrap();
            let br = a.restore_branch(ids[p2]).unwrap();
            assert!(a.core().also.is_none(), "the second restore took it");
            assert!(arr[..] == copies[p2][..], "second restore to {p2}");
            a.converge(br, ids[p2]).unwrap();
            assert!(arr[..] == end_n[..], "jump back from {p2}");
            let _ = &end;
        }
        // stale: a checkpoint taken since; stopped: none kept
        assert!(a.prepare_also(ids[7], &mut || false));
        a.checkpoint();
        scribble(&mut arr, 990, 300);
        let br = a.restore_branch(ids[7]).unwrap();
        assert!(
            arr[..] == copies[7][..],
            "a stale second preparation not used"
        );
        a.drop_branch(br);
        let live0 = a.core().slab.live;
        let mut asked = 0;
        assert!(!a.prepare_also(ids[1], &mut || {
            asked += 1;
            asked > 1
        }));
        assert!(a.core().also.is_none() && a.core().part.is_none());
        assert_eq!(a.core().slab.live, live0, "a stopped one holds nothing");
    }

    /// `prepare_restores`: both restores of a revalidation worked out in
    /// one pass through the logs after the second target (lane speed-3),
    /// each exactly what rewinding gives, each restore equal to a plain one;
    /// stopped at each question in turn and gone on with, the same; a
    /// second target before the first is prepared on its own, as before.
    #[test]
    fn a_revalidations_two_restores_are_prepared_in_one_pass() {
        let (mut a, mut arr) = space(400_000);
        scribble(&mut arr, 3, 20_000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..150u64 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 300 + k, 400);
        }
        let n = ids.len();
        let after = |m: usize| {
            let mut k = 0usize;
            move || {
                k += 1;
                k > m
            }
        };
        for (round, (p0, p2, stops)) in [
            (4usize, 6usize, 0usize),
            (4, 140, 0),
            (10, 75, 0),
            (0, 149, 0),
            (20, 90, 1),
            (20, 90, 2),
            (20, 90, 3),
            (20, 90, 5),
            (20, 90, 9),
            (60, 61, 4),
            (90, 20, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let logs0 = a.core().prep_logs;
            // stopped `stops` times (at a later question each time), then
            // gone on with to the end
            let mut done = (false, false);
            for m in 0..=stops {
                let mut stop = after(if m == stops { usize::MAX } else { m });
                done = a.prepare_restores(ids[p0], ids[p2], &mut stop);
                if m < stops && done.0 {
                    break;
                }
            }
            assert_eq!(done, (true, true), "prepared ({p0}, {p2}, {stops})");
            if p2 > p0 && stops == 0 {
                assert_eq!(
                    a.core().prep_logs - logs0,
                    (n - p0) as u64,
                    "one pass through the logs from {p0} on"
                );
            }
            let k0 = a.core().index_of(ids[p0]).unwrap();
            a.core().verify_prepared().unwrap();
            let also = a.core().also.as_ref().unwrap();
            assert!(also.pre.is_empty());
            a.core()
                .verify_prepared_use(also, a.core().index_of(ids[p2]).unwrap())
                .unwrap();
            let p = a.core().prepared.as_ref().unwrap();
            a.core().verify_prepared_use(p, k0).unwrap();
            // (written after the preparations: the open log grows)
            scribble(&mut arr, 700 + round as u64, 200);
            let end = arr.to_vec();
            let br = a.restore_branch(ids[p0]).unwrap();
            assert!(arr[..] == copies[p0][..], "restore to {p0}");
            scribble(&mut arr, 800 + round as u64, 1000);
            a.reattach(br).unwrap();
            assert!(arr[..] == end[..], "reattached");
            let br = a.restore_branch(ids[p2]).unwrap();
            assert!(arr[..] == copies[p2][..], "second restore to {p2}");
            a.converge(br, ids[p2]).unwrap();
            assert!(arr[..] == end[..], "jump back from {p2}");
        }
    }

    /// `or_from`: the bits are in the word at the checkpoint named and at
    /// every later one, and in the live state, and nowhere before.
    #[test]
    fn or_from_rewrites_the_later_history() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 1, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..20 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 100 + k, 3000);
        }
        let end = arr.to_vec();
        // a word some logs hold (written after checkpoint 7) and one none do
        let w = (0..arr.len())
            .find(|&i| copies[8][i] != copies[7][i])
            .unwrap();
        let quiet = (0..arr.len())
            .find(|&i| copies.iter().all(|c| c[i] == end[i]) && i != w)
            .unwrap();
        let bits = 1u64 << 63 | 1;
        for &i in &[w, quiet] {
            let off = (&arr[i] as *const u64 as usize) - (a.bytes().as_ptr() as usize);
            a.or_from(ids[7], off, bits).unwrap();
        }
        let expect = |c: &Vec<u64>, k: usize| {
            let mut c = c.clone();
            if k >= 7 {
                c[w] |= bits;
                c[quiet] |= bits;
            }
            c
        };
        assert!(arr[w] == end[w] | bits && arr[quiet] == end[quiet] | bits);
        for i in [3usize, 7, 12, 19, 0] {
            let br = a.restore_branch(ids[i]).unwrap();
            assert!(arr[..] == expect(&copies[i], i)[..], "restore to {i}");
            a.converge(br, ids[i]).unwrap();
        }
        a.restore_discard(ids[10]).unwrap();
        assert!(arr[..] == expect(&copies[10], 10)[..]);
    }

    /// `set_from`: the value is the word's at the checkpoint named, at every
    /// later one and in the live state, and nowhere before.
    #[test]
    fn set_from_rewrites_the_later_history() {
        // a large value, zero and a small one: the packed delta grows,
        // shrinks or keeps its length (`Log::edit_chunk` moves the bytes
        // after it)
        for value in [0x005e_ed0f_da7a_u64, 0, 7] {
            let (mut a, mut arr) = space(200_000);
            scribble(&mut arr, 1, 5000);
            let mut ids = vec![];
            let mut copies = vec![];
            for k in 0..20 {
                ids.push(a.checkpoint());
                copies.push(arr.to_vec());
                scribble(&mut arr, 100 + k, 3000);
            }
            let end = arr.to_vec();
            // a word some logs hold (written after checkpoint 7, and later) and
            // one none do
            let w = (0..arr.len())
                .find(|&i| copies[8][i] != copies[7][i] && copies[12][i] != copies[8][i])
                .unwrap();
            let quiet = (0..arr.len())
                .find(|&i| copies.iter().all(|c| c[i] == end[i]) && i != w)
                .unwrap();
            let off = |i: usize| (&arr[i] as *const u64 as usize) - (a.bytes().as_ptr() as usize);
            let words = [(off(w), value), (off(quiet), value)];
            a.set_from(ids[7], &words).unwrap();
            let expect = |c: &Vec<u64>, k: usize| {
                let mut c = c.clone();
                if k >= 7 {
                    c[w] = value;
                    c[quiet] = value;
                }
                c
            };
            assert!(arr[w] == value && arr[quiet] == value);
            for i in [3usize, 6, 7, 12, 19, 0] {
                let br = a.restore_branch(ids[i]).unwrap();
                assert!(arr[..] == expect(&copies[i], i)[..], "restore to {i}");
                a.converge(br, ids[i]).unwrap();
            }
            a.restore_discard(ids[10]).unwrap();
            assert!(arr[..] == expect(&copies[10], 10)[..]);
        }
    }

    /// `map_span`: the states from the first checkpoint named to the second
    /// get the map, those before and after keep their values; to the newest,
    /// the live state too.
    #[test]
    fn map_span_rewrites_a_stretch_of_the_history() {
        for (from, to) in [(7usize, 12usize), (7, 7), (0, 3), (15, 19)] {
            let (mut a, mut arr) = space(200_000);
            scribble(&mut arr, 1, 5000);
            let mut ids = vec![];
            let mut copies = vec![];
            for k in 0..20 {
                ids.push(a.checkpoint());
                copies.push(arr.to_vec());
                scribble(&mut arr, 100 + k, 3000);
            }
            let end = arr.to_vec();
            // a word written inside the stretch and after it, and one none
            // write
            let w = (0..arr.len())
                .find(|&i| copies[9][i] != copies[8][i] && copies[16][i] != copies[13][i])
                .unwrap();
            let quiet = (0..arr.len())
                .find(|&i| copies.iter().all(|c| c[i] == end[i]) && i != w)
                .unwrap();
            let off = |i: usize| (&arr[i] as *const u64 as usize) - (a.bytes().as_ptr() as usize);
            let f = |_: usize, v: u64| v ^ 0x00ff_0000_0000_0001;
            a.map_span(ids[from], ids[to], &[off(w), off(quiet)], &f)
                .unwrap();
            let live = to == 19;
            let expect = |c: &Vec<u64>, k: usize| {
                let mut c = c.clone();
                if (from..=to).contains(&k) {
                    c[w] = f(0, c[w]);
                    c[quiet] = f(1, c[quiet]);
                }
                c
            };
            let mut end_now = end.clone();
            if live {
                end_now[w] = f(0, end[w]);
                end_now[quiet] = f(1, end[quiet]);
            }
            assert!(arr[..] == end_now[..], "{from}..={to}: the live state");
            for i in [0usize, 3, 6, 7, 8, 12, 13, 15, 19] {
                let br = a.restore_branch(ids[i]).unwrap();
                assert!(
                    arr[..] == expect(&copies[i], i)[..],
                    "{from}..={to}: restore to {i}"
                );
                a.converge(br, ids[i]).unwrap();
            }
            a.restore_discard(ids[10]).unwrap();
            assert!(arr[..] == expect(&copies[10], 10)[..]);
        }
    }

    #[test]
    fn reattach_abandons_the_new_run() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 1, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 100 + k, 3000);
        }
        let end = arr.to_vec();
        for i in [0usize, 5, 11] {
            let br = a.restore_branch(ids[i]).unwrap();
            // a new run that writes and takes checkpoints of its own
            scribble(&mut arr, 900 + i as u64, 4000);
            a.checkpoint();
            scribble(&mut arr, 950 + i as u64, 4000);
            a.checkpoint();
            scribble(&mut arr, 990 + i as u64, 100);
            a.reattach(br).unwrap();
            assert!(arr[..] == end[..], "back to the old run's end from {i}");
            assert_eq!(a.checkpoint_ids(), &ids[..], "the old checkpoints from {i}");
            // writes after the reattach are logged against the old newest
            scribble(&mut arr, 7, 10);
            a.restore_discard(*ids.last().unwrap()).unwrap();
            assert!(arr[..] == copies[11][..]);
            scribble(&mut arr, 111, 3000);
            assert!(arr[..] == end[..], "the old run's last interval replays");
        }
        for (i, &id) in ids.iter().enumerate().rev() {
            a.restore_discard(id).unwrap();
            assert!(arr[..] == copies[i][..], "restore {i} after reattaches");
        }
    }

    /// A lazy reattach (`Lazy`) and a restore to its target leave what a
    /// reattach and that restore leave (the target's state, its
    /// checkpoints, a branch that reattaches to the old run's end); so does
    /// a restore elsewhere, and a write or any other change of the space
    /// under it makes it whole first, so each sees the old run's end.
    #[test]
    fn a_lazy_reattach_is_a_reattach() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 1, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 100 + k, 3000);
            a.write_through(0, &[k as u8 + 1; 64]);
        }
        let end = arr.to_vec();
        let new_run = |a: &mut Arena, arr: &mut Arr<u64>, s: u64| {
            scribble(arr, 900 + s, 4000);
            a.checkpoint();
            scribble(arr, 950 + s, 4000);
            a.checkpoint();
            scribble(arr, 990 + s, 100);
        };
        for i in [0usize, 5, 11] {
            // a restore to the target takes the redo back
            let br = a.restore_branch(ids[i]).unwrap();
            new_run(&mut a, &mut arr, i as u64);
            a.reattach_lazy(br).unwrap();
            assert_eq!(a.lazy_target(), Some(ids[i]));
            assert_eq!(a.checkpoint_ids(), &ids[..], "the old checkpoints from {i}");
            assert!(arr[..] == copies[i][..], "the live space is the target's");
            let br = a.restore_branch(ids[i]).unwrap();
            assert_eq!(a.lazy_target(), None);
            assert!(arr[..] == copies[i][..], "restored to {i}");
            assert_eq!(a.checkpoint_ids(), &ids[..=i]);
            new_run(&mut a, &mut arr, 20 + i as u64);
            a.reattach(br).unwrap();
            assert!(
                arr[..] == end[..],
                "the branch reattaches to the end from {i}"
            );
            assert_eq!(a.checkpoint_ids(), &ids[..]);
            // a write makes it whole first
            let br = a.restore_branch(ids[i]).unwrap();
            new_run(&mut a, &mut arr, 40 + i as u64);
            a.reattach_lazy(br).unwrap();
            let j = arr.len() / 3;
            arr[j] ^= 0x5a5a;
            assert_eq!(a.lazy_target(), None);
            let mut want = end.clone();
            want[j] ^= 0x5a5a;
            assert!(arr[..] == want[..], "a write sees the end from {i}");
            a.restore_discard(*ids.last().unwrap()).unwrap();
            assert!(arr[..] == copies[11][..]);
            scribble(&mut arr, 111, 3000);
            a.write_through(0, &[12; 64]);
            assert!(arr[..] == end[..]);
            // a restore elsewhere: before the target it takes the redo as
            // it is (`restore_before_lazy`), after it makes the reattach
            // whole first
            let br = a.restore_branch(ids[i]).unwrap();
            new_run(&mut a, &mut arr, 60 + i as u64);
            a.reattach_lazy(br).unwrap();
            let other = if i == 0 { 3 } else { i - 1 };
            let br = a.restore_branch(ids[other]).unwrap();
            assert!(
                arr[..] == copies[other][..],
                "restore {other} after a lazy reattach"
            );
            a.reattach(br).unwrap();
            assert!(arr[..] == end[..]);
            // the scalars read from the state under it
            let br = a.restore_branch(ids[i]).unwrap();
            a.write_through(0, &[i as u8 + 1; 64]);
            a.reattach_lazy(br).unwrap();
            let lazy = a.read_state(0, 64);
            assert_eq!(
                lazy,
                vec![12u8; 64],
                "the old run's scalars under a lazy reattach"
            );
            a.materialize();
            assert_eq!(lazy, a.read(0, 64));
        }
        for (i, &id) in ids.iter().enumerate().rev() {
            a.restore_discard(id).unwrap();
            assert!(
                arr[..] == copies[i][..],
                "restore {i} after lazy reattaches"
            );
        }
    }

    /// A restore to a checkpoint before a lazy reattach's target
    /// (`restore_before_lazy`, typing's READ-REVALIDATE `P0` after a compile
    /// abandoned at `P2`) leaves what the plain restore leaves: that state,
    /// its checkpoints, a branch whose redo reattaches and converges to the
    /// old run's end; and the target's state kept as the second prepared
    /// restore, which the restore there after the reattach uses.
    #[test]
    fn a_restore_before_a_lazy_target_is_a_restore() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 1, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 100 + k, 3000);
            a.write_through(0, &[k as u8 + 1; 64]);
        }
        let end = arr.to_vec();
        let new_run = |a: &mut Arena, arr: &mut Arr<u64>, s: u64| {
            scribble(arr, 900 + s, 4000);
            a.checkpoint();
            scribble(arr, 950 + s, 4000);
            a.checkpoint();
            scribble(arr, 990 + s, 100);
        };
        for (p0, p2, whole) in [
            (0usize, 1usize, false),
            (4, 7, false),
            (8, 11, true),
            (0, 11, false),
            (4, 7, true),
        ] {
            // the compile that came first: restored to P2, abandoned lazily
            let br = a.restore_branch(ids[p2]).unwrap();
            new_run(&mut a, &mut arr, p2 as u64);
            a.reattach_lazy(br).unwrap();
            assert_eq!(a.lazy_target(), Some(ids[p2]));
            // this one: P0, without making the reattach whole
            let br = a.restore_branch(ids[p0]).unwrap();
            assert_eq!(a.lazy_target(), None);
            assert!(arr[..] == copies[p0][..], "restored to {p0} before {p2}");
            assert_eq!(a.checkpoint_ids(), &ids[..=p0]);
            assert!(a
                .core()
                .also
                .as_ref()
                .is_some_and(|p| p.id == ids[p2] && p.pre.is_empty()));
            new_run(&mut a, &mut arr, 20 + p0 as u64);
            // the comparison held: back to the old run, and on to P2, from
            // the lazy reattach (`restore_after_lazy`) or made whole first
            a.reattach_lazy(br).unwrap();
            assert_eq!(a.checkpoint_ids(), &ids[..]);
            if whole {
                a.materialize();
                assert!(
                    arr[..] == end[..],
                    "the branch reattaches to the end from {p0}"
                );
                let also = a.core().also.as_ref().unwrap();
                a.core().verify_prepared_use(also, p2).unwrap();
            }
            let br = a.restore_branch(ids[p2]).unwrap();
            assert_eq!(a.lazy_target(), None);
            assert_eq!(a.checkpoint_ids(), &ids[..=p2]);
            assert!(a.core().also.is_none(), "the second restore took it");
            assert!(arr[..] == copies[p2][..], "the second restore, to {p2}");
            new_run(&mut a, &mut arr, 40 + p2 as u64);
            a.reattach(br).unwrap();
            assert!(arr[..] == end[..]);
            // the second restore's branch converges to the old run's end
            let br = a.restore_branch(ids[p2]).unwrap();
            new_run(&mut a, &mut arr, 50 + p2 as u64);
            a.reattach_lazy(br).unwrap();
            let br = a.restore_branch(ids[p0]).unwrap();
            new_run(&mut a, &mut arr, 55 + p0 as u64);
            a.reattach_lazy(br).unwrap();
            let br = a.restore_branch(ids[p2]).unwrap();
            assert!(
                arr[..] == copies[p2][..],
                "the second restore, to {p2}, again"
            );
            a.converge(br, ids[p2]).unwrap();
            assert!(arr[..] == end[..], "converged at {p2} to the end");
            assert_eq!(a.checkpoint_ids(), &ids[..]);
            // a branch made so converges to the old run's end
            let br = a.restore_branch(ids[p2]).unwrap();
            new_run(&mut a, &mut arr, 60 + p2 as u64);
            a.reattach_lazy(br).unwrap();
            let br = a.restore_branch(ids[p0]).unwrap();
            assert!(arr[..] == copies[p0][..]);
            a.converge(br, ids[p0]).unwrap();
            assert!(arr[..] == end[..], "converged at {p0} to the end");
            assert_eq!(a.checkpoint_ids(), &ids[..]);
            assert_eq!(a.read(0, 64), vec![12u8; 64], "the old run's scalars");
            // nothing prepared, the second target named (`restore_via`):
            // by way of P2, which the second restore then copies in
            a.core_mut().set_prepared(None);
            a.restore_via(ids[p2]);
            let br = a.restore_branch(ids[p0]).unwrap();
            assert!(arr[..] == copies[p0][..], "restored to {p0} by way of {p2}");
            assert_eq!(a.checkpoint_ids(), &ids[..=p0]);
            assert!(a.core().also.as_ref().is_some_and(|p| p.id == ids[p2]));
            new_run(&mut a, &mut arr, 70 + p0 as u64);
            a.reattach_lazy(br).unwrap();
            let br = a.restore_branch(ids[p2]).unwrap();
            assert!(a.core().also.is_none(), "the second restore took it");
            assert!(
                arr[..] == copies[p2][..],
                "the second restore, to {p2}, by way of"
            );
            new_run(&mut a, &mut arr, 80 + p2 as u64);
            a.reattach(br).unwrap();
            assert!(arr[..] == end[..]);
        }
        for (i, &id) in ids.iter().enumerate().rev() {
            a.restore_discard(id).unwrap();
            assert!(arr[..] == copies[i][..], "restore {i} afterwards");
        }
    }

    #[test]
    fn straddling_elements_are_saved_whole() {
        #[derive(Clone, Copy, PartialEq, Debug)]
        struct R([u32; 6]);
        let mut p = Plan::new(8);
        let r = p.reserve::<R>("t", 10_000);
        let mut a = p.build();
        let mut arr = a.arr(r, 10_000);
        for i in 0..10_000 {
            arr[i] = R([i as u32; 6]);
        }
        let id = a.checkpoint();
        let before = arr.to_vec();
        for i in 0..10_000 {
            arr[i] = R([7; 6]);
        }
        a.restore_discard(id).unwrap();
        assert!(arr[..] == before[..]);
    }

    /// A range written through `slice_mut` (`input_ln`'s copy of a line into
    /// `buffer`, `alloc_len`, `arr[lo..hi]`) saves every chunk it spans, the
    /// last one too: here ranges of 1-3,000 bytes from every offset around
    /// a chunk's end.
    #[test]
    fn ranges_written_through_slice_mut_are_saved_whole() {
        let mut p = Plan::new(8);
        let r = p.reserve::<u8>("t", 8 * CHUNK_BYTES);
        let mut a = p.build();
        let mut arr = a.arr(r, 8 * CHUNK_BYTES);
        for (i, x) in arr.slice_mut(0, 8 * CHUNK_BYTES).iter_mut().enumerate() {
            *x = i as u8;
        }
        for lo in (CHUNK_BYTES - 8..CHUNK_BYTES + 8).chain([3 * CHUNK_BYTES - 1]) {
            for len in [1, 2, 9, CHUNK_BYTES, 3000] {
                let before = arr.to_vec();
                let id = a.checkpoint();
                arr.slice_mut(lo, lo + len).fill(0xEE);
                a.restore_discard(id).unwrap();
                assert!(arr[..] == before[..], "slice_mut({lo}, {})", lo + len);
            }
        }
    }

    #[test]
    fn scalar_spill_goes_through_the_barrier() {
        let (mut a, _arr) = space(10);
        a.write_through(0, &[1, 2, 3, 4]);
        let id = a.checkpoint();
        a.write_through(0, &[9, 9, 9, 9]);
        assert_eq!(a.read(0, 4), &[9, 9, 9, 9]);
        a.restore_discard(id).unwrap();
        assert_eq!(a.read(0, 4), &[1, 2, 3, 4]);
    }

    /// A sealed log of `(chunk, [(word, value)])`, chunks in order.
    fn sealed_log(chunks: &[(u32, &[(usize, u64)])]) -> Log {
        let mut log = Log::default();
        for &(c, words) in chunks {
            let mut mask = [0u64; MASK_WORDS];
            for &(w, _) in words {
                mask[w / 64] |= 1 << (w % 64);
            }
            let mut ws = words.to_vec();
            ws.sort();
            let vals: Vec<u64> = ws.iter().map(|&(_, v)| v).collect();
            let at = log.bytes.len() as u32;
            pack_words(&vals, &mut log.bytes);
            log.deltas.push(Delta { c, at, mask });
        }
        log
    }

    /// A log's words, by (chunk, word).
    fn log_words(log: &Log) -> Vec<((u32, usize), u64)> {
        let mut out = vec![];
        let mut v = [0u64; CHUNK_WORDS];
        for d in &log.deltas {
            d.unpack(&log.bytes, &mut v);
            let mut k = 0;
            for w in 0..CHUNK_WORDS {
                if d.mask[w / 64] >> (w % 64) & 1 == 1 {
                    out.push(((d.c, w), v[k]));
                    k += 1;
                }
            }
        }
        out
    }

    /// Merging two sealed logs keeps every word either holds, the older
    /// log's value where both do: where the newer delta's words are all in
    /// the older one (in either half of the mask), where it adds words in
    /// either half, and in chunks one log alone holds.
    #[test]
    fn a_merge_keeps_the_older_value_of_every_word() {
        let older = sealed_log(&[
            (1, &[(0, 10), (5, 11), (70, 12), (127, 13)]),
            (2, &[(3, 20), (64, 21)]),
            (3, &[(1, 30), (2, 1 << 40), (65, 32)]),
            (5, &[(9, 50)]),
        ]);
        let newer = sealed_log(&[
            // all in the older delta
            (1, &[(5, 99), (70, 98), (127, 97)]),
            // one more word in the low half
            (2, &[(3, 99), (4, 24)]),
            // one more word in the high half
            (3, &[(2, 99), (100, 33)]),
            (4, &[(0, 40), (127, u64::MAX)]),
        ]);
        let m = merge_sealed(&older, &newer);
        let want: Vec<((u32, usize), u64)> = vec![
            ((1, 0), 10),
            ((1, 5), 11),
            ((1, 70), 12),
            ((1, 127), 13),
            ((2, 3), 20),
            ((2, 4), 24),
            ((2, 64), 21),
            ((3, 1), 30),
            ((3, 2), 1 << 40),
            ((3, 65), 32),
            ((3, 100), 33),
            ((4, 0), 40),
            ((4, 127), u64::MAX),
            ((5, 9), 50),
        ];
        assert_eq!(log_words(&m), want);
        assert_eq!(
            m.deltas.iter().map(|d| d.c).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
    }

    #[test]
    fn retain_merges_logs() {
        let (mut a, mut arr) = space(100_000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 7 + k, 2000);
        }
        let before = a.log_bytes();
        a.retain(&|id| id % 3 == 0);
        assert!(a.log_bytes() < before);
        for (i, &id) in ids.iter().enumerate() {
            if id % 3 == 0 || i + 1 == ids.len() {
                let br = a.restore_branch(id).unwrap();
                assert!(arr[..] == copies[i][..], "kept {id}");
                a.converge(br, id).unwrap();
            }
        }
    }

    /// A retention stopped after a few merges keeps every checkpoint it had
    /// not looked at yet, each of which (and each kept) restores exactly;
    /// going on later finishes what one whole retention does.
    #[test]
    fn a_stopped_retain_keeps_the_rest_exact() {
        let (mut a, mut arr) = space(100_000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 7 + k, 2000);
        }
        let keep = |id: CheckpointId| id.is_multiple_of(3);
        let mut merges = 0;
        assert!(!a.retain_until(&keep, &mut || {
            merges += 1;
            merges == 2
        }));
        // the first two dropped ones merged, all after them still there
        let dropped: Vec<_> = ids.iter().copied().filter(|&id| !keep(id)).collect();
        let gone = &dropped[..2];
        let have = a.checkpoint_ids().to_vec();
        for &id in &ids {
            assert_eq!(have.contains(&id), !gone.contains(&id), "{id}");
        }
        for (i, &id) in ids.iter().enumerate() {
            if have.contains(&id) {
                let br = a.restore_branch(id).unwrap();
                assert!(arr[..] == copies[i][..], "kept {id}");
                a.converge(br, id).unwrap();
            }
        }
        assert!(a.retain_until(&keep, &mut || false));
        let last = *ids.last().unwrap();
        for &id in &ids {
            assert_eq!(
                a.checkpoint_ids().contains(&id),
                keep(id) || id == last,
                "{id}"
            );
        }
    }

    #[test]
    fn sealed_logs_hold_only_changed_words() {
        let (mut a, mut arr) = space(100_000);
        scribble(&mut arr, 3, 20_000);
        let id = a.checkpoint();
        let before = arr.to_vec();
        // one word in each of 500 chunks (fewer under Miri)
        let chunks = (arr.len() / CHUNK_WORDS).min(500);
        for k in 0..chunks {
            arr[k * CHUNK_WORDS + 5] = 42 + k as u64;
        }
        a.checkpoint();
        assert!(a.log_bytes() < chunks * 64, "{} bytes", a.log_bytes());
        // written back to the same value: nothing to keep
        for k in 0..chunks {
            arr[k * CHUNK_WORDS + 5] = 42 + k as u64;
        }
        a.checkpoint();
        a.restore_discard(id).unwrap();
        assert!(arr[..] == before[..]);
    }

    /// Dropping the newest checkpoint (which `retain` keeps) leaves the
    /// others restorable, the open log covering the writes on either side.
    #[test]
    fn drop_newest_leaves_the_previous_checkpoint_whole() {
        let (mut a, mut arr) = space(100_000);
        scribble(&mut arr, 3, 20_000);
        let p = a.checkpoint();
        let at_p = arr.to_vec();
        scribble(&mut arr, 4, 2000);
        let c = a.checkpoint();
        scribble(&mut arr, 5, 2000);
        a.drop_newest();
        assert_eq!(a.checkpoint_ids(), &[p]);
        assert!(!a.checkpoint_ids().contains(&c));
        scribble(&mut arr, 6, 2000);
        a.restore_discard(p).unwrap();
        assert!(arr[..] == at_p[..]);
        // the last one: plain memory again
        a.drop_newest();
        assert!(a.checkpoint_ids().is_empty());
    }

    /// The intrinsics verifier's checks (#2141): a nested checkpoint, the
    /// normal path, a restore to it, the replay, a view of it, its drop.
    /// The older checkpoint stays exact, its log open, and a nested drop
    /// leaves the state a plain checkpoint's drop leaves at every point.
    #[test]
    fn nested_checkpoints_drop_as_plain_ones() {
        let (mut a, mut arr) = space(100_000);
        let (mut b, mut brr) = space(100_000);
        scribble(&mut arr, 3, 20_000);
        scribble(&mut brr, 3, 20_000);
        let p = a.checkpoint();
        let q = b.checkpoint();
        let at_p = arr.to_vec();
        for k in 0..6 {
            scribble(&mut arr, 10 + k, 1500);
            scribble(&mut brr, 10 + k, 1500);
            let c = a.checkpoint_nested();
            let d = b.checkpoint();
            let at_c = arr.to_vec();
            scribble(&mut arr, 100 + k, 800);
            scribble(&mut brr, 100 + k, 800);
            a.restore_discard(c).unwrap();
            b.restore_discard(d).unwrap();
            assert!(arr[..] == at_c[..], "check {k}: restored to the nested one");
            scribble(&mut arr, 200 + k, 300);
            scribble(&mut brr, 200 + k, 300);
            // views of either checkpoint, the older one's log still open
            for (id, want) in [(c, &at_c), (p, &at_p)] {
                let v = a.view_at(id).unwrap();
                let start = arr.as_ptr() as usize - a.bytes().as_ptr() as usize;
                for e in (0..arr.len()).step_by(61) {
                    let off = start + e * 8;
                    let w = &v.chunk(off >> CHUNK_SHIFT)[off & (CHUNK_BYTES - 1)..][..8];
                    assert_eq!(u64::from_le_bytes(w.try_into().unwrap()), want[e]);
                }
            }
            a.drop_newest();
            b.drop_newest();
            assert_eq!(a.checkpoint_ids(), &[p]);
            assert_eq!(b.checkpoint_ids(), &[q]);
            // the plain drop's log leaves out the chunks the seal found
            // unchanged; the nested one keeps their (equal) pre-images
            let x: std::collections::BTreeSet<u32> = a.open_log_chunks().into_iter().collect();
            let y: std::collections::BTreeSet<u32> = b.open_log_chunks().into_iter().collect();
            assert!(
                x.is_superset(&y),
                "check {k}: the chunks the open log holds"
            );
            let (va, vb) = (a.view_at(p).unwrap(), b.view_at(q).unwrap());
            for c in 0..a.chunks() {
                assert!(
                    va.chunk(c) == vb.chunk(c),
                    "check {k}: chunk {c} at the older checkpoint"
                );
            }
        }
        assert!(arr[..] == brr[..]);
        a.restore_discard(p).unwrap();
        b.restore_discard(q).unwrap();
        assert!(arr[..] == at_p[..]);
        assert!(brr[..] == at_p[..]);
    }

    /// A nested checkpoint, then anything else that changes the
    /// checkpoints: the open log it left is sealed first, as a plain
    /// checkpoint would have, and every state stays restorable.
    #[test]
    fn a_nested_checkpoint_seals_when_others_follow() {
        let (mut a, mut arr) = space(100_000);
        scribble(&mut arr, 7, 20_000);
        let p = a.checkpoint();
        let at_p = arr.to_vec();
        scribble(&mut arr, 8, 2000);
        let c = a.checkpoint_nested();
        let at_c = arr.to_vec();
        scribble(&mut arr, 9, 2000);
        // a page checkpoint in the middle of a check
        let e = a.checkpoint();
        let at_e = arr.to_vec();
        scribble(&mut arr, 10, 2000);
        a.restore_discard(e).unwrap();
        assert!(arr[..] == at_e[..]);
        a.restore_discard(c).unwrap();
        assert!(arr[..] == at_c[..]);
        scribble(&mut arr, 11, 500);
        a.drop_newest();
        assert_eq!(a.checkpoint_ids(), &[p]);
        a.restore_discard(p).unwrap();
        assert!(arr[..] == at_p[..]);
        // retain, a restore to an older one, and a branch, while nested
        scribble(&mut arr, 12, 2000);
        let q = a.checkpoint();
        let at_q = arr.to_vec();
        scribble(&mut arr, 13, 2000);
        let c = a.checkpoint_nested();
        scribble(&mut arr, 14, 2000);
        a.retain(&|id| id != q);
        assert_eq!(a.checkpoint_ids(), &[p, c]);
        a.restore_discard(p).unwrap();
        assert!(arr[..] == at_p[..]);
        scribble(&mut arr, 15, 2000);
        let c = a.checkpoint_nested();
        let at_c = arr.to_vec();
        scribble(&mut arr, 16, 2000);
        let br = a.restore_branch(p).unwrap();
        assert!(arr[..] == at_p[..]);
        a.reattach(br).unwrap();
        a.restore_discard(c).unwrap();
        assert!(arr[..] == at_c[..]);
        let _ = at_q;
    }

    /// The flags a nested drop leaves (REVIEW-A on #2181): a restore
    /// prepared before a check and used after it, and a plain checkpoint
    /// (a seal) after it, each against a twin whose checks take plain
    /// checkpoints. Both spaces restore exactly, to every checkpoint.
    #[test]
    fn a_nested_drop_leaves_the_flags_a_plain_one_does() {
        let (mut a, mut arr) = space(100_000);
        let (mut b, mut brr) = space(100_000);
        let check = |a: &mut Arena, arr: &mut Arr<u64>, nested: bool, k: u64| {
            let c = if nested {
                a.checkpoint_nested()
            } else {
                a.checkpoint()
            };
            let at_c = arr.to_vec();
            scribble(arr, 300 + k, 700);
            a.restore_discard(c).unwrap();
            assert!(arr[..] == at_c[..], "check {k}");
            scribble(arr, 400 + k, 300);
            a.drop_newest();
        };
        for (s, v, nested) in [(&mut a, &mut arr, true), (&mut b, &mut brr, false)] {
            scribble(v, 3, 20_000);
            let p = s.checkpoint();
            let at_p = v.to_vec();
            scribble(v, 4, 2000);
            // a restore to p worked out ahead, then checks, then the restore
            assert!(s.prepare_restore(p, &mut || false));
            for k in 0..3 {
                check(s, v, nested, k);
                scribble(v, 20 + k, 500);
            }
            let br = s.restore_branch(p).unwrap();
            assert!(v[..] == at_p[..], "nested {nested}: the prepared restore");
            s.reattach(br).unwrap();
            // a seal right after a check
            check(s, v, nested, 10);
            let q = s.checkpoint();
            let at_q = v.to_vec();
            scribble(v, 30, 2000);
            check(s, v, nested, 11);
            scribble(v, 31, 2000);
            s.restore_discard(q).unwrap();
            assert!(v[..] == at_q[..], "nested {nested}: the seal after a check");
            s.restore_discard(p).unwrap();
            assert!(v[..] == at_p[..], "nested {nested}: back to p");
        }
        assert!(arr[..] == brr[..]);
    }

    #[test]
    fn views_and_branch_diffs_see_old_states() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 11, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..10 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 50 + k, 2000);
        }
        let word = |a: &Arena, bytes: &[u8], i: usize| -> u64 {
            let _ = a;
            u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap())
        };
        let start = arr.as_ptr() as usize - a.bytes().as_ptr() as usize;
        for i in [0usize, 4, 9] {
            let v = a.view_at(ids[i]).unwrap();
            for e in (0..arr.len()).step_by(97) {
                let off = start + e * 8;
                let c = off >> CHUNK_SHIFT;
                let got = word(&a, v.chunk(c), (off & (CHUNK_BYTES - 1)) / 8);
                assert_eq!(got, copies[i][e], "view at {i}, element {e}");
            }
        }
        // restore to 3, re-run differently for two checkpoints, compare with
        // the old run's checkpoints 4 and 5
        let br = a.restore_branch(ids[3]).unwrap();
        scribble(&mut arr, 900, 1500);
        let n1 = a.checkpoint();
        let now = arr.to_vec();
        for (j, old) in [(3usize, ids[3]), (4, ids[4]), (5, ids[5])] {
            let d = a.diff_branch(&br, old).unwrap();
            for e in (0..arr.len()).step_by(89) {
                let off = start + e * 8;
                assert_eq!(d.old_word(&a, off), copies[j][e], "old {j}, element {e}");
            }
            let differ = (0..arr.len()).any(|e| copies[j][e] != now[e]);
            assert_eq!(!d.differing.is_empty(), differ);
        }
        let _ = n1;
        a.drop_branch(br);
    }

    /// The verify mode (`FLASHTEX_VERIFY_OLDCACHE`) keeps exactly what a
    /// space without it keeps, test after test (the sweeps run on
    /// production's schedule), and its comparisons pass; and an idle trim
    /// gives a stopped preparation's copies back (`Session::trim_caches`).
    #[test]
    fn the_verify_mode_keeps_what_production_keeps() {
        let run = |verify: bool| -> (Vec<(CheckpointId, Vec<u32>)>, u64, u64) {
            let mut p = Plan::new(64);
            let rt = p.reserve::<u64>("t", 150_000);
            let ru = p.reserve::<u64>("dl_side", 50_000);
            let mut a = p.build();
            a.verify_old_cache = verify;
            let mut t = a.arr(rt, 150_000);
            let mut u = a.arr(ru, 50_000);
            scribble(&mut t, 71, 5000);
            scribble(&mut u, 72, 2000);
            let mut ids = vec![];
            for k in 0..12 {
                ids.push(a.checkpoint());
                scribble(&mut t, 800 + k, 2000);
                scribble(&mut u, 900 + k, 800);
            }
            let br = a.restore_branch(ids[3]).unwrap();
            for round in 0..4u64 {
                // (the last round writes the unstated array only: its tests
                // find every stated chunk kept, and new unstated ones)
                if round < 3 {
                    scribble(&mut t, 1990 + round, 700);
                }
                scribble(&mut u, 2990 + round, 300);
                a.checkpoint();
                for j in [4usize, 6, 5] {
                    drop(a.diff_branch(&br, ids[j]).unwrap());
                    if round == 1 {
                        drop(a.diff_branch_all(&br, ids[j]).unwrap());
                    }
                }
            }
            let mut kept: Vec<(CheckpointId, Vec<u32>)> = a
                .old_cache
                .borrow()
                .at
                .iter()
                .map(|e| {
                    let mut cs: Vec<u32> = e.2.keys().copied().collect();
                    cs.sort_unstable();
                    (e.0, cs)
                })
                .collect();
            kept.sort();
            let (hits, misses) = a.old_cache_counts();
            a.drop_branch(br);
            (kept, hits, misses)
        };
        let (plain, verified) = (run(false), run(true));
        assert!(!plain.0.is_empty());
        assert!(plain == verified, "the verify mode kept other chunks");
        // a stopped preparation, then the idle trim
        let (mut a, mut arr) = space(400_000);
        scribble(&mut arr, 3, 20_000);
        let mut ids = vec![];
        for k in 0..20u64 {
            ids.push(a.checkpoint());
            scribble(&mut arr, 300 + k, 400);
        }
        let live0 = a.core().slab.live;
        let mut asked = 0;
        assert!(!a.prepare_restore(ids[2], &mut || {
            asked += 1;
            asked > 2
        }));
        assert!(a.core().part.is_some());
        a.drop_stopped_preparation();
        assert!(a.core().part.is_none());
        assert_eq!(a.core().slab.live, live0, "the part's redo is given back");
        let end = arr.to_vec();
        let br = a.restore_branch(ids[2]).unwrap();
        a.converge(br, ids[2]).unwrap();
        assert!(arr[..] == end[..]);
    }

    #[test]
    fn kept_old_chunks_never_exceed_the_cap() {
        let mut c = OldCache::default();
        let n = OLD_CACHE_CHUNKS / 3 + 7;
        let buf = vec![7u64; n * CHUNK_WORDS];
        for id in 0..10u64 {
            let cs: Vec<u32> = (0..n as u32).map(|x| x + id as u32).collect();
            c.put(id, 0, &cs, &buf);
            let total: usize = c.at.iter().map(|e| e.2.len()).sum();
            assert!(total <= OLD_CACHE_CHUNKS, "{total} chunks after {id}");
            assert!(c.at.len() <= OLD_CACHE_CHECKPOINTS);
            assert!(c.get(id, 0, id as u32).is_some(), "the newest is kept");
        }
        // one bigger than the cap: as much as fits
        let big: Vec<u32> = (0..(OLD_CACHE_CHUNKS + 5) as u32).collect();
        c.put(99, 0, &big, &vec![1u64; big.len() * CHUNK_WORDS]);
        assert_eq!(
            c.at.iter().map(|e| e.2.len()).sum::<usize>(),
            OLD_CACHE_CHUNKS
        );
        // another history: everything older goes
        c.put(100, 1, &[3], &[2u64; CHUNK_WORDS]);
        assert_eq!(c.at.len(), 1);
        // (EDITED-PAGE) an entry used between the puts of others stays: the
        // least recently used go first
        let mut c = OldCache::default();
        let one = vec![5u64; CHUNK_WORDS];
        c.put(1, 0, &[7], &one);
        for id in 2..20u64 {
            c.put(id, 0, &[id as u32], &one);
            assert!(
                c.get(1, 0, 7).is_some(),
                "the entry used at each step went at {id}"
            );
            c.touch(1, 0);
        }
        assert!(c.get(2, 0, 2).is_none(), "an entry nobody used stayed");
    }

    #[test]
    fn the_slabs_free_pages_are_given_back() {
        // (§19.20) a compile's peak of undo-log chunks, then most given
        // back: the pages of free chunks only go back to the system, those
        // of a chunk in use stay, and a chunk taken again is whole
        let mut s = Slab {
            blocks: vec![],
            free: vec![],
            live: 0,
        };
        let n = 3 * SLAB_BLOCK_CHUNKS;
        let cs: Vec<ChunkPtr> = (0..n).map(|_| s.take()).collect();
        for (i, &c) in cs.iter().enumerate() {
            // SAFETY: a slab chunk of CHUNK_WORDS words.
            unsafe { std::slice::from_raw_parts_mut(c, CHUNK_WORDS).fill(i as u64 + 1) };
        }
        // (one chunk in 64 stays in use)
        for (i, &c) in cs.iter().enumerate() {
            if i % 64 != 0 {
                s.give(c);
            }
        }
        let resident = |s: &Slab| -> usize {
            s.blocks
                .iter()
                .map(|&b| {
                    crate::memstat::resident(b as *const u8, SLAB_BLOCK_CHUNKS * CHUNK_BYTES)
                        .unwrap_or(0)
                })
                .sum()
        };
        let r0 = resident(&s);
        let given = s.give_back();
        if cfg!(unix) && !cfg!(miri) {
            let page = os::page_size();
            // every page but those of the chunks in use
            let kept = (n / 64) * page;
            assert!(given + kept >= n * CHUNK_BYTES, "given {given}");
            assert!(
                resident(&s) + given <= r0,
                "{} + {given} > {r0}",
                resident(&s)
            );
            // and nothing twice
            assert_eq!(s.give_back(), 0);
        }
        for (i, &c) in cs.iter().enumerate().filter(|(i, _)| i % 64 == 0) {
            // SAFETY: as above.
            let w = unsafe { std::slice::from_raw_parts(c, CHUNK_WORDS) };
            assert!(
                w.iter().all(|&x| x == i as u64 + 1),
                "chunk {i} in use kept"
            );
        }
        let again: Vec<ChunkPtr> = (0..n - n / 64).map(|_| s.take()).collect();
        for &c in &again {
            // SAFETY: as above.
            let w = unsafe { std::slice::from_raw_parts_mut(c, CHUNK_WORDS) };
            w.fill(7);
            assert!(w.iter().all(|&x| x == 7));
        }
        assert_eq!(s.blocks.len(), 3, "no block more");
    }

    #[test]
    fn kept_old_chunks_hold_no_more_than_a_block_besides() {
        // (§19.20) the words grow by blocks: a vector grown by doubling
        // held up to twice the chunks kept
        let mut c = OldCache::default();
        let one: Vec<u64> = (0..CHUNK_WORDS as u64).collect();
        for k in 0..1_000u32 {
            c.put(1, 0, &[k], &one);
            let n = k as usize + 1;
            assert!(
                c.bytes() <= (n + OLD_CACHE_BLOCK) * CHUNK_BYTES,
                "{} bytes for {n} chunks",
                c.bytes()
            );
        }
        for k in [0, 63, 64, 500, 999] {
            assert_eq!(c.get(1, 0, k), Some(&one[..]), "chunk {k}");
        }
    }

    /// P4-TYPING-200WPM (b): a convergence test rewinds the `UNSTATED`
    /// arrays' chunks too, in its one pass, and keeps them: the jump's
    /// comparison at the same checkpoint (`diff_branch_all`) then rewinds
    /// nothing, and its old values equal a fresh rewind's (nothing kept)
    /// word for word, the unstated array's too.
    #[test]
    fn a_test_keeps_what_the_jump_compares() {
        let mut p = Plan::new(64);
        let rt = p.reserve::<u64>("t", 150_000);
        let ru = p.reserve::<u64>("dl_side", 50_000);
        let mut a = p.build();
        let mut t = a.arr(rt, 150_000);
        let mut u = a.arr(ru, 50_000);
        scribble(&mut t, 41, 5000);
        scribble(&mut u, 42, 2000);
        let mut ids = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            scribble(&mut t, 400 + k, 2000);
            scribble(&mut u, 500 + k, 800);
        }
        let br = a.restore_branch(ids[3]).unwrap();
        scribble(&mut t, 990, 1500);
        scribble(&mut u, 991, 600);
        a.checkpoint();
        let all_words = |a: &Arena, d: &ChunkDiff| -> Vec<u64> {
            (0..a.bytes().len() / 8)
                .filter(|w| d.old_at.contains_key(&(((w * 8) >> CHUNK_SHIFT) as u32)))
                .map(|w| d.old_word(a, w * 8))
                .collect()
        };
        for j in [4usize, 6] {
            a.drop_old_cache();
            drop(a.diff_branch(&br, ids[j]).unwrap());
            let misses0 = a.old_cache_counts().1;
            let kept = all_words(&a, &a.diff_branch_all(&br, ids[j]).unwrap());
            let misses = a.old_cache_counts().1 - misses0;
            assert_eq!(misses, 0, "the jump's comparison at {j} rewound again");
            a.drop_old_cache();
            let fresh = all_words(&a, &a.diff_branch_all(&br, ids[j]).unwrap());
            assert!(
                kept == fresh,
                "at {j}: the kept values differ from a fresh rewind"
            );
        }
        a.drop_branch(br);
    }

    /// A comparison at a checkpoint takes the chunks `OldCache` keeps at a
    /// later one, rewound through the logs between (`rewound_from_next`):
    /// its old values are a fresh rewind's from the old run's end, word for
    /// word, also after the new run wrote chunks the later comparison never
    /// saw (those come from the end).
    #[test]
    fn a_comparison_rewinds_from_a_later_checkpoints_kept_chunks() {
        let mut p = Plan::new(64);
        let rt = p.reserve::<u64>("t", 150_000);
        let ru = p.reserve::<u64>("dl_side", 50_000);
        let mut a = p.build();
        let mut t = a.arr(rt, 150_000);
        let mut u = a.arr(ru, 50_000);
        scribble(&mut t, 81, 5000);
        scribble(&mut u, 82, 2000);
        let mut ids = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            scribble(&mut t, 1800 + k, 2000);
            scribble(&mut u, 1900 + k, 800);
        }
        let br = a.restore_branch(ids[3]).unwrap();
        scribble(&mut t, 3990, 1500);
        scribble(&mut u, 3991, 600);
        a.checkpoint();
        let all_words = |a: &Arena, d: &ChunkDiff| -> Vec<(usize, u64)> {
            (0..a.bytes().len() / 8)
                .filter(|w| d.old_at.contains_key(&(((w * 8) >> CHUNK_SHIFT) as u32)))
                .map(|w| (w, d.old_word(a, w * 8)))
                .collect()
        };
        a.drop_old_cache();
        // the comparison at the later checkpoint keeps its chunks
        drop(a.diff_branch(&br, ids[7]).unwrap());
        // the new run writes on: where it wrote, and elsewhere
        scribble(&mut t, 4990, 3000);
        scribble(&mut u, 4991, 1200);
        a.checkpoint();
        let before = a.old_cache.borrow().from_next;
        let d = a.diff_branch_all(&br, ids[6]).unwrap();
        let from_next = a.old_cache.borrow().from_next - before;
        let via_next = all_words(&a, &d);
        let compared = d.compared;
        drop(d);
        assert!(from_next > 0, "no chunk came from the later checkpoint's");
        assert!(
            (from_next as usize) < compared,
            "every chunk came from the later checkpoint's"
        );
        a.drop_old_cache();
        let fresh = all_words(&a, &a.diff_branch_all(&br, ids[6]).unwrap());
        assert!(
            via_next == fresh,
            "values rewound from a later checkpoint's differ"
        );
        a.drop_branch(br);
    }

    /// P4-CONVERGE-REWIND: the `UNSTATED` chunks a convergence test kept
    /// (`OldCache`) are the old run's values at that checkpoint, whatever
    /// the new run writes after the test: written on (the chunks the test
    /// saw again, and chunks it never saw, in both arrays), the jump's
    /// comparison at the same checkpoint gives a fresh rewind's old values
    /// word for word, and adopting what differs, then converging, gives
    /// exactly the old run's latest state.
    #[test]
    fn values_a_test_kept_hold_for_chunks_written_after_it() {
        let mut p = Plan::new(64);
        let rt = p.reserve::<u64>("t", 150_000);
        let ru = p.reserve::<u64>("dl_side", 50_000);
        let mut a = p.build();
        let mut t = a.arr(rt, 150_000);
        let mut u = a.arr(ru, 50_000);
        scribble(&mut t, 61, 5000);
        scribble(&mut u, 62, 2000);
        let mut ids = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            scribble(&mut t, 600 + k, 2000);
            scribble(&mut u, 700 + k, 800);
        }
        let (t_end, u_end) = (t.to_vec(), u.to_vec());
        let j = 6;
        let br = a.restore_branch(ids[3]).unwrap();
        scribble(&mut t, 1990, 1500);
        scribble(&mut u, 1991, 600);
        a.checkpoint();
        let all_words = |a: &Arena, d: &ChunkDiff| -> Vec<(usize, u64)> {
            (0..a.bytes().len() / 8)
                .filter(|w| d.old_at.contains_key(&(((w * 8) >> CHUNK_SHIFT) as u32)))
                .map(|w| (w, d.old_word(a, w * 8)))
                .collect()
        };
        a.drop_old_cache();
        // the test, which keeps the unstated chunks it rewinds
        let seen_by_test = a.diff_branch(&br, ids[j]).unwrap().compared;
        // the new run writes on: again where it wrote, and elsewhere
        scribble(&mut t, 2990, 3000);
        scribble(&mut u, 2991, 3000);
        a.checkpoint();
        let kept = all_words(&a, &a.diff_branch_all(&br, ids[j]).unwrap());
        a.drop_old_cache();
        let fresh_d = a.diff_branch_all(&br, ids[j]).unwrap();
        assert!(
            fresh_d.compared > seen_by_test,
            "the new run wrote new chunks"
        );
        let fresh = all_words(&a, &fresh_d);
        assert!(kept == fresh, "kept values differ from a fresh rewind");
        drop(fresh_d);
        // the jump: the test kept them again, then the comparison adopts
        // what differs from the old run's state at `j`
        drop(a.diff_branch(&br, ids[j]).unwrap());
        let d = a.diff_branch_all(&br, ids[j]).unwrap();
        let adopt: Vec<(usize, Vec<u8>)> = d
            .differing
            .iter()
            .map(|&(c, old_p, _)| {
                // SAFETY: a chunk of the comparison's own buffers or the
                // arena, unchanged while `d` lives.
                let b = unsafe { std::slice::from_raw_parts(old_p as *const u8, CHUNK_BYTES) };
                ((c as usize) << CHUNK_SHIFT, b.to_vec())
            })
            .collect();
        drop(d);
        for (off, b) in &adopt {
            a.write_through(*off, b);
        }
        a.checkpoint();
        a.converge(br, ids[j]).unwrap();
        assert!(
            t[..] == t_end[..],
            "the jump gives the old run's latest state"
        );
        assert!(
            u[..] == u_end[..],
            "the jump gives the old run's latest side table"
        );
    }

    /// LIVE-30MS: an old checkpoint's chunks kept by one comparison
    /// (`OldCache`) serve the next, across a jump back and a new restore
    /// (typing in one place), and give exactly the old states; an `or_from`
    /// since makes them stale.
    #[test]
    fn kept_old_chunks_equal_rewound_ones() {
        let (mut a, mut arr) = space(200_000);
        scribble(&mut arr, 21, 5000);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            scribble(&mut arr, 70 + k, 2000);
        }
        let start = arr.as_ptr() as usize - a.bytes().as_ptr() as usize;
        let len = arr.len();
        let check = |a: &Arena, d: &ChunkDiff, j: usize, what: &str| {
            for e in (0..len).step_by(41) {
                assert_eq!(
                    d.old_word(a, start + e * 8),
                    copies[j][e],
                    "{what}: old {j}, element {e}"
                );
            }
        };
        let end = arr.to_vec();
        for round in 0..4u64 {
            let hits0 = a.old_cache_counts().0;
            let br = a.restore_branch(ids[3]).unwrap();
            scribble(&mut arr, 900 + round, 1500);
            a.checkpoint();
            for j in [4usize, 5] {
                let d = a.diff_branch(&br, ids[j]).unwrap();
                check(&a, &d, j, &format!("round {round}"));
            }
            if round > 0 {
                assert!(
                    a.old_cache_counts().0 > hits0,
                    "round {round}: nothing kept was used"
                );
            }
            // back to the old run's end, as an abandoned compile does
            a.reattach(br).unwrap();
            assert!(arr[..] == end[..]);
        }
        // a history rewrite since: the kept values are not used
        let off = start + 8 * 1000;
        a.or_from(ids[2], off, 1 << 40).unwrap();
        let mut c4 = copies[4].clone();
        c4[1000] |= 1 << 40;
        let br = a.restore_branch(ids[3]).unwrap();
        a.checkpoint();
        let d = a.diff_branch(&br, ids[4]).unwrap();
        assert_eq!(d.old_word(&a, off), c4[1000]);
        a.drop_branch(br);
    }

    /// EDITED-PAGE: the side table's old chunks a comparison rewound with
    /// its own (`UNSTATED`, kept in `OldCache`) serve `branch_old_chunks`
    /// at the same checkpoint, which rewinds nothing then, and they equal a
    /// fresh rewind's word for word; what `branch_old_chunks` rewinds itself
    /// is kept for the next call.
    #[test]
    fn the_side_tables_old_chunks_come_from_what_a_test_kept() {
        let mut p = Plan::new(64);
        let rt = p.reserve::<u64>("t", 150_000);
        let ru = p.reserve::<u64>("dl_side", 50_000);
        let mut a = p.build();
        let mut t = a.arr(rt, 150_000);
        let mut u = a.arr(ru, 50_000);
        scribble(&mut t, 81, 5000);
        scribble(&mut u, 82, 2000);
        let mut ids = vec![];
        for k in 0..12 {
            ids.push(a.checkpoint());
            scribble(&mut t, 830 + k, 2000);
            scribble(&mut u, 930 + k, 800);
        }
        let br = a.restore_branch(ids[3]).unwrap();
        scribble(&mut t, 1830, 1500);
        scribble(&mut u, 1831, 600);
        a.checkpoint();
        let j = 5;
        let bits = a.branch_written(&br, ids[j], "dl_side").unwrap();
        let cs: Vec<u32> = (0..bits.len() * 64)
            .filter(|&c| bit(&bits, c))
            .map(|c| c as u32)
            .collect();
        assert!(!cs.is_empty());
        let fresh = a
            .branch_old_chunks(&br, ids[j], &cs, &mut || false)
            .unwrap()
            .unwrap();
        a.drop_old_cache();
        drop(a.diff_branch(&br, ids[j]).unwrap());
        let (h0, m0) = a.old_cache_counts();
        let kept = a
            .branch_old_chunks(&br, ids[j], &cs, &mut || false)
            .unwrap()
            .unwrap();
        let (h1, m1) = a.old_cache_counts();
        assert!(h1 > h0, "nothing the test kept was used");
        assert_eq!(m1, m0, "a chunk the test kept was rewound again");
        assert!(kept == fresh, "the kept values differ from a fresh rewind");
        // its own rewinds are kept
        a.drop_old_cache();
        drop(
            a.branch_old_chunks(&br, ids[j], &cs, &mut || false)
                .unwrap()
                .unwrap(),
        );
        let m2 = a.old_cache_counts().1;
        let again = a
            .branch_old_chunks(&br, ids[j], &cs, &mut || false)
            .unwrap()
            .unwrap();
        assert_eq!(a.old_cache_counts().1, m2, "rewound twice");
        assert!(again == fresh);
        a.drop_branch(br);
    }

    #[test]
    fn deep_parallel_rewind_through_merged_logs() {
        let (mut a, mut arr) = space(2_000_000);
        a.set_threads(4);
        let mut ids = vec![];
        let mut copies = vec![];
        for k in 0..40 {
            ids.push(a.checkpoint());
            copies.push(arr.to_vec());
            // wide enough to take the parallel path
            for i in (0..arr.len()).step_by(61 + k as usize) {
                arr[i] = arr[i].wrapping_mul(31).wrapping_add(k + i as u64);
            }
            if k % 8 == 7 {
                a.retain(&|id| id % 3 != 1);
            }
        }
        let end = arr.to_vec();
        let kept: Vec<CheckpointId> = a.checkpoint_ids().to_vec();
        for &id in kept.iter().rev().step_by(3) {
            let i = ids.iter().position(|&x| x == id).unwrap();
            let br = a.restore_branch(id).unwrap();
            assert!(arr[..] == copies[i][..], "restore to {id}");
            a.converge(br, id).unwrap();
            assert!(arr[..] == end[..], "back from {id}");
        }
    }

    /// `cargo test --release -p flashtex-engine --lib seal_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn seal_cost() {
        let (mut a, mut arr) = space(8_000_000);
        scribble(&mut arr, 5, 1_000_000);
        a.checkpoint();
        let mut best = f64::MAX;
        for round in 0..30u64 {
            // 2000 chunks, 13 words each (a tenth), as a page of long8
            for k in 0..2000usize {
                for w in 0..13usize {
                    arr[k * 3 * CHUNK_WORDS + w * 9] = round * 1000 + (k * w) as u64;
                }
            }
            let t = std::time::Instant::now();
            a.checkpoint();
            best = best.min(t.elapsed().as_secs_f64());
        }
        eprintln!("seal of 2000 chunks: best {:.3} ms", best * 1000.0);
    }

    /// The cost of a restore through many sealed logs (the tail of a long
    /// document after an edit near its start), and of the logs' bytes:
    /// `cargo test --release -p flashtex-engine --lib restore_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn restore_cost() {
        let (mut a, mut arr) = space(8_000_000);
        scribble(&mut arr, 5, 1_000_000);
        let first = a.checkpoint();
        let mut x = 99u64;
        // 400 pages, each rewriting 13 words in 2000 of the same 6000 chunks
        for round in 0..400u64 {
            for k in 0..2000usize {
                let c = (k * 3 + round as usize % 3) % 6000;
                for w in 0..13usize {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    arr[c * CHUNK_WORDS + w * 9] = shaped(x);
                }
            }
            a.checkpoint();
        }
        let mut best = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            let br = a.restore_branch(first).unwrap();
            best = best.min(t.elapsed().as_secs_f64());
            a.converge(br, first).unwrap();
        }
        eprintln!(
            "restore through 400 logs: best {:.3} ms; logs {:.1} MB",
            best * 1000.0,
            a.log_bytes() as f64 / 1e6
        );
    }

    #[test]
    fn parallel_restore_is_exact() {
        let (mut a, mut arr) = space(4_000_000);
        a.set_threads(4);
        let id = a.checkpoint();
        let before = arr.to_vec();
        for i in (0..arr.len()).step_by(512) {
            arr[i] = i as u64 + 1;
        }
        let br = a.restore_branch(id).unwrap();
        assert!(arr[..] == before[..]);
        a.converge(br, id).unwrap();
        assert_eq!(arr[512], 513);
    }
}
