//! `changes/throughput.ch` [9]: a direct-mapped index in front of
//! `id_lookup`'s chain walk, the pdfTeX engine's
//! (`flashtex_engine::csindex`) for XeTeX's Unicode buffer and UTF-16 pool.
//!
//! [`CsIndex`] (in `Host::csx`) is a table of [`SLOTS`] slots, each holding a
//! location the walk returned and a tag, both taken from a 64-bit
//! fingerprint of the name.
//! - [`Globals::flashtex_csx_find`] answers a location only for a plain name
//!   (every code point below U+D800 or in U+E000..U+FFFF) when its slot's
//!   tag matches and the location's text in the current state is the name,
//!   unit for unit.
//! - Otherwise it answers 0. The walk then runs as before, and
//!   [`Globals::flashtex_csx_note`] stores where it ended (plain names only).
//!
//! A name that is not plain (a character above U+FFFF, which the pool holds
//! as two surrogates, or a surrogate code point, whose UTF-16 can equal
//! another name's) never uses the index. The proof that an answer is the
//! walk's is in `changes/throughput.ch` [9].
//!
//! `FLASHTEX_CSX=off` turns the index off (the walk alone).
//! `FLASHTEX_CSX=verify` also runs the walk for every answer the index
//! gives, and panics if they differ.

use crate::generated::Globals;

/// log2 of the number of slots: 64 Ki slots of 8 bytes, 512 KiB.
const BITS: u32 = 16;
pub const SLOTS: usize = 1 << BITS;

/// XeTeX's first pool string (`too_big_char`): string numbers below it are
/// single characters, which no location of the hash proper holds.
const FIRST_POOL_STRING: i32 = 0x10000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    On,
    Off,
    Verify,
}

/// The index (`Host::csx`). It holds no state the run depends on: every
/// answer is checked against the current state, so a checkpoint does not
/// save it.
#[derive(Debug)]
pub struct CsIndex {
    /// slot -> (tag << 32) | location; 0 is empty (no location is 0)
    csx: Vec<u64>,
    /// the last miss (`flashtex_csx_find`): j, l, slot, tag
    miss: (i32, i32, usize, u32),
    mode: Option<Mode>,
    /// answers given by the index, misses
    pub hits: u64,
    pub misses: u64,
}

impl Default for CsIndex {
    fn default() -> Self {
        CsIndex {
            csx: Vec::new(),
            miss: (-1, 0, 0, 0),
            mode: None,
            hits: 0,
            misses: 0,
        }
    }
}

impl CsIndex {
    /// On or off for one engine, whatever `FLASHTEX_CSX` says (tests).
    pub fn set_enabled(&mut self, on: bool) {
        self.mode = Some(if on { Mode::On } else { Mode::Off });
    }

    /// Verify mode for one engine (tests).
    pub fn set_verify(&mut self) {
        self.mode = Some(Mode::Verify);
    }

    fn mode(&mut self) -> Mode {
        *self
            .mode
            .get_or_insert_with(|| match std::env::var("FLASHTEX_CSX").as_deref() {
                Ok("off") | Ok("0") => Mode::Off,
                Ok("verify") => Mode::Verify,
                _ => Mode::On,
            })
    }
}

/// Whether code point `c` keeps a name plain: below U+D800, or in
/// U+E000..U+FFFF.
#[inline]
fn plain(c: i32) -> bool {
    (c as u32) < 0xD800 || (0xE000..0x10000).contains(&(c as u32))
}

/// A 64-bit fingerprint of a plain name: four characters (each below
/// U+10000) packed into a word, then one multiply per word; `None` if the
/// name is not plain.
#[inline]
fn fingerprint(name: &[i32]) -> Option<u64> {
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut h = (name.len() as u64).wrapping_mul(K);
    let mut ok = true;
    let (words, rest) = name.as_chunks::<4>();
    for w in words {
        let mut x = 0u64;
        for (i, &c) in w.iter().enumerate() {
            ok &= plain(c);
            x |= (c as u16 as u64) << (16 * i);
        }
        h = (h.rotate_left(23) ^ x).wrapping_mul(K);
    }
    if !rest.is_empty() {
        let mut x = 0u64;
        for (i, &c) in rest.iter().enumerate() {
            ok &= plain(c);
            x |= (c as u16 as u64) << (16 * i);
        }
        h = (h.rotate_left(23) ^ x).wrapping_mul(K);
    }
    ok.then_some(h ^ (h >> 29))
}

impl Globals {
    /// `id_lookup`'s answer for the name `buffer[j..j+l-1]` if it is plain
    /// and the index holds it, else 0 (`changes/throughput.ch` [9]).
    #[inline]
    pub fn flashtex_csx_find(&mut self, j: i32, l: i32) -> i32 {
        let mode = self.host.csx.mode();
        if mode == Mode::Off || l <= 0 {
            return 0;
        }
        let (a, n) = (j as usize, l as usize);
        let Some(f) = fingerprint(&self.buffer[a..a + n]) else {
            return 0;
        };
        let slot = (f >> (64 - BITS)) as usize;
        let tag = (f >> 8) as u32;
        let ix = &mut self.host.csx;
        if ix.csx.is_empty() {
            ix.csx = vec![0; SLOTS];
        }
        let e = ix.csx[slot];
        if e != 0 && (e >> 32) as u32 == tag {
            let p = e as u32 as i32;
            if self.csx_holds(p, a, n) {
                self.host.csx.hits += 1;
                if mode == Mode::Verify {
                    let w = self.csx_walk(a, n);
                    assert_eq!(
                        w, p,
                        "FLASHTEX_CSX=verify: the index answered {p} for a name the walk finds at {w}"
                    );
                }
                return p;
            }
        }
        let ix = &mut self.host.csx;
        ix.misses += 1;
        ix.miss = (j, l, slot, tag);
        0
    }

    /// The walk of `id_lookup` for `buffer[j..j+l-1]` ended at `p`, which
    /// now holds that name (found, or entered).
    #[inline]
    pub fn flashtex_csx_note(&mut self, j: i32, l: i32, p: i32) {
        let (mj, ml, slot, tag) = self.host.csx.miss;
        if self.host.csx.csx.is_empty() || p <= 0 || l <= 0 {
            return;
        }
        let (slot, tag) = if (mj, ml) == (j, l) {
            (slot, tag)
        } else {
            // (not the last miss, or not a plain name: a stale slot must not
            // be used, and a name that is not plain is not stored)
            let Some(f) = fingerprint(&self.buffer[j as usize..(j + l) as usize]) else {
                return;
            };
            ((f >> (64 - BITS)) as usize, (f >> 8) as u32)
        };
        let ix = &mut self.host.csx;
        ix.csx[slot] = ((tag as u64) << 32) | p as u32 as u64;
        ix.miss = (-1, 0, 0, 0);
    }

    /// Whether location `p` of the hash holds the plain name `buffer[a..
    /// a+n]` in the current state: the walk's own test for a plain name.
    #[inline]
    fn csx_holds(&self, p: i32, a: usize, n: usize) -> bool {
        use crate::generated::consts::hash_base;
        let Some(w) = self.hash.get((p - hash_base) as usize) else {
            return false;
        };
        let t = w.rh();
        if t < FIRST_POOL_STRING || t >= self.str_ptr {
            return false;
        }
        let i = (t - FIRST_POOL_STRING) as usize;
        let (s0, s1) = (self.str_start[i] as usize, self.str_start[i + 1] as usize);
        // (a loop, not a slice comparison: names are short)
        s1 - s0 == n
            && self.str_pool[s0..s1]
                .iter()
                .zip(&self.buffer[a..a + n])
                .all(|(x, y)| x == y)
    }

    /// xetex.web's search alone, without its insertion, for a plain name:
    /// the location of `buffer[a..a+n]`, or 0 if no chain holds it (verify
    /// mode and tests).
    pub fn csx_walk(&self, a: usize, n: usize) -> i32 {
        use crate::generated::consts::{hash_base, hash_prime};
        let b = &self.buffer[a..a + n];
        let mut h = 0;
        for &c in b {
            h = h + h + c;
            while h >= hash_prime {
                h -= hash_prime;
            }
        }
        let mut p = h + hash_base;
        loop {
            if self.csx_holds(p, a, n) {
                return p;
            }
            let next = self.hash[(p - hash_base) as usize].lh();
            if next == 0 {
                return 0;
            }
            p = next;
        }
    }
}
