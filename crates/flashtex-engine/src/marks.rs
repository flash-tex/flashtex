//! LAST-USE: which characters each stretch of a run used, by font.
//!
//! `pdf_char_used` is the set of characters each font has shipped so far.
//! pdfTeX reads it at the end of the run, to embed only those glyphs, and
//! the display list reads it on a page whose raw PDF shows text
//! (`displaylist`, `typeset`). A set does not say where else a character
//! was used, so a run that no longer used one before the convergence point
//! (the only accent of a font deleted, a page number whose 9 became a 6)
//! could not say whether the old run's later sets still held it, and never
//! converged. This journal says: the characters marked (`pdf_mark_char`,
//! changes/ext.ch) between one checkpoint and the next, each once, whether
//! the set held them already or not. The jump (`crate::incr`) then takes a
//! lost character out of the old run's states up to its next use.
//!
//! The journal is host state, as the diagnostics notes are
//! (`crate::diag`): every checkpoint records its length
//! (`ExtRecord::marks`), a restore cuts it back, and a jump puts the old
//! run's part after the new run's. It is not kept on disk: a checkpoint
//! restored from there finds a shorter one, which is filled up with
//! [`UNKNOWN`], and a character lost over such a stretch does not converge,
//! as before.

use crate::arena::CheckpointId;
use crate::generated::Globals;
use std::cell::RefCell;

/// The display list asked whether the character (the other bits) had been
/// used: what it drew depends on the answer.
const ASKED: u32 = 1 << 31;

/// A stretch whose characters are not known.
const UNKNOWN: u32 = u32::MAX;

#[derive(Default)]
struct Journal {
    /// Characters (`code`), with [`ASKED`] or not, and [`UNKNOWN`].
    log: Vec<u32>,
    /// Where the current stretch starts.
    from: usize,
    /// The characters marked in the current stretch, a bit each.
    seen: Vec<u64>,
}

impl Journal {
    fn is_seen(&self, c: u32) -> bool {
        self.seen
            .get(c as usize >> 6)
            .is_some_and(|w| w >> (c & 63) & 1 != 0)
    }

    fn mark(&mut self, c: u32) {
        if self.is_seen(c) {
            return;
        }
        let w = c as usize >> 6;
        if w >= self.seen.len() {
            self.seen.resize(w + 1, 0);
        }
        self.seen[w] |= 1 << (c & 63);
        self.log.push(c);
    }

    /// End the current stretch: a character marked from here on is noted
    /// again.
    fn cut(&mut self) -> usize {
        for &c in &self.log[self.from..] {
            if c & ASKED == 0 {
                self.seen[c as usize >> 6] = 0;
            }
        }
        self.from = self.log.len();
        self.from
    }

    fn truncate(&mut self, n: usize) {
        self.cut();
        self.log.resize(n, UNKNOWN);
        self.from = n;
    }
}

thread_local! {
    static JOURNAL: RefCell<Journal> = RefCell::new(Journal::default());
}

fn with<R>(f: impl FnOnce(&mut Journal) -> R) -> R {
    JOURNAL.with(|j| f(&mut j.borrow_mut()))
}

/// Character `c` of font `f`, as the journal holds it.
fn code(f: i32, c: i32) -> u32 {
    (f as u32) << 8 | (c as u32 & 255)
}

/// End the current stretch at a checkpoint; the journal's length.
pub fn cut() -> usize {
    with(|j| j.cut())
}

/// Restore a checkpoint's length ([`UNKNOWN`] where the journal is shorter).
pub fn truncate(n: usize) {
    with(|j| j.truncate(n))
}

/// The journal from `n` on.
pub fn since(n: usize) -> Vec<u32> {
    with(|j| j.log.get(n..).unwrap_or(&[]).to_vec())
}

/// Put `tail` (`since`) after the journal.
pub fn append(tail: &[u32]) {
    with(|j| {
        j.cut();
        j.log.extend_from_slice(tail);
        j.from = j.log.len();
    })
}

/// A new run from the format.
pub fn reset() {
    truncate(0)
}

/// Whether two stretches used the same characters. (Yes where one is not
/// known: the caller keeps that one.)
pub fn same_use(a: &[u32], b: &[u32]) -> bool {
    let set = |x: &[u32]| x.iter().copied().collect::<std::collections::BTreeSet<_>>();
    a == b || a.contains(&UNKNOWN) || b.contains(&UNKNOWN) || set(a) == set(b)
}

/// The words of `pdf_char_used` in which the new run's sets differ from the
/// old run's at a convergence point: byte offset in the space, and bits.
#[derive(Clone, Debug, Default)]
pub struct Changed {
    /// Characters the new run has used and the old one had not.
    pub more: Vec<(usize, u64)>,
    /// Characters the old run had used and the new one has not.
    pub fewer: Vec<(usize, u64)>,
}

impl Changed {
    pub fn is_empty(&self) -> bool {
        self.more.is_empty() && self.fewer.is_empty()
    }

    pub fn clear(&mut self) {
        self.more.clear();
        self.fewer.clear();
    }

    /// Whether the old run's future `later` (its journal from the
    /// convergence point on) can be the new run's with these characters
    /// changed: every stretch in which a lost one may be used again is
    /// known, and the display list asked after none before its next use.
    pub fn check(&self, g: &Globals, later: &[u32]) -> Result<(), String> {
        let first = later.iter().position(|&c| c == UNKNOWN);
        for (words, lost) in [(&self.fewer, true), (&self.more, false)] {
            for (c, _) in words.iter().flat_map(|&(off, bits)| codes(g, off, bits)) {
                let next = later.iter().position(|&x| x & !ASKED == c && x != UNKNOWN);
                let name = || format!("character {} of font {}", c & 255, c >> 8);
                if next.is_some_and(|n| later[n] & ASKED != 0) {
                    return Err(format!("a later page's raw PDF asks after {}", name()));
                }
                if lost && first.is_some_and(|u| next.is_none_or(|n| u < n)) {
                    return Err(format!("{} lost: its next use is not known", name()));
                }
            }
        }
        Ok(())
    }
}

/// The characters of the word of `pdf_char_used` at byte `off` that `bits`
/// holds, each with its bit.
fn codes(g: &Globals, off: usize, bits: u64) -> Vec<(u32, u64)> {
    let row = std::mem::size_of_val(&g.pdf_char_used[0]);
    let at = off - g.used_at();
    // (a row holds a word of 32 bits for each 8 characters)
    let first = (at % row / 4 * 8) as u32;
    (0..64u32)
        .filter(|b| bits >> b & 1 != 0)
        .map(|b| {
            let c = first + b / 32 * 8 + b % 32;
            ((at / row) as u32 * 256 + c, 1 << b)
        })
        .collect()
}

impl Globals {
    /// `pdf_mark_char`: character `c` of font `f` is used. (Out of line, as
    /// `diag::with` is: a thread-local's address is a call.)
    #[inline(never)]
    pub fn note_used_char(&mut self, f: i32, c: i32) {
        with(|j| j.mark(code(f, c)));
    }

    /// `pdf_char_marked` for the display list, which draws by the answer.
    pub fn ask_used_char(&mut self, f: i32, c: i32) -> bool {
        with(|j| {
            let c = code(f, c);
            if !j.is_seen(c) {
                j.log.push(c | ASKED);
            }
        });
        self.pdf_char_marked(f, c)
    }

    /// Where `pdf_char_used` is in the space.
    fn used_at(&self) -> usize {
        std::ptr::from_ref(&self.pdf_char_used[0]) as usize - self.arena.bytes().as_ptr() as usize
    }

    /// The jump, once the journals are joined: put `changed` into the old
    /// run's states from its checkpoint `old` on and into the live state. A
    /// character the new run used first is in all of them; a lost one is in
    /// those after its next use.
    pub fn carry_used_chars(&mut self, old: CheckpointId, changed: &Changed) -> Result<(), String> {
        for &(off, bits) in &changed.more {
            self.arena.or_from(old, off, bits)?;
        }
        if changed.fewer.is_empty() {
            return Ok(());
        }
        let from = self.record_of(old)?.marks;
        let later = since(from);
        let chain = self.checkpoints();
        let at = chain
            .iter()
            .position(|&i| i == old)
            .ok_or("no convergence point")?;
        let mut ends = vec![];
        for &id in &chain[at + 1..] {
            ends.push((id, self.record_of(id)?.marks));
        }
        for &(off, bits) in &changed.fewer {
            self.arena.map_from(old, off, &|v| v & !bits)?;
            for (c, bit) in codes(self, off, bits) {
                let Some(next) = later.iter().position(|&x| x == c) else {
                    continue;
                };
                if let Some(&(id, _)) = ends.iter().find(|e| e.1 > from + next) {
                    self.arena.or_from(id, off, bit)?;
                } else {
                    // (after the last checkpoint: the live state alone)
                    let (f, c) = ((c >> 8) as usize, (c & 255) as usize);
                    self.pdf_char_used[f][c / 8] |= 1 << (c % 8);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_is_noted_once_a_stretch() {
        reset();
        let mark = |c| with(|j| j.mark(c));
        mark(code(3, 65));
        mark(code(3, 65));
        mark(code(3, 66));
        assert_eq!(cut(), 2);
        mark(code(3, 65));
        assert_eq!(cut(), 3);
        // a restore to the first checkpoint, then the old run's rest
        let tail = since(2);
        truncate(2);
        mark(code(3, 66));
        append(&tail);
        assert_eq!(since(0), [833, 834, 834, 833]);
        // a checkpoint from the disk
        truncate(6);
        mark(code(3, 66));
        assert_eq!(since(3), [833, UNKNOWN, UNKNOWN, 834]);
        reset();
        assert!(since(0).is_empty());
    }

    #[test]
    fn the_use_of_two_stretches() {
        assert!(same_use(&[1, 2, 1], &[2, 1]));
        assert!(!same_use(&[1, 2], &[1]));
        assert!(!same_use(&[1], &[1 | ASKED]));
        assert!(same_use(&[1, 2], &[UNKNOWN]));
    }
}
