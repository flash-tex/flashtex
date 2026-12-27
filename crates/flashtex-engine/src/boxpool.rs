//! What the BOX-MEMO store's entries share (BOX-MEMO.md §28): equal values
//! are held once, and the store's budget counts them once.
//!
//! A table's plots are nearly the same picture (12 of 8,051 operations
//! differ between two passes over one plot), so an entry's operations and
//! meanings are held in pieces, each shared with the entries that have an
//! equal one.

use std::borrow::Borrow;
use std::collections::HashSet;
use std::hash::Hash;
use std::rc::Rc;

/// The bytes a value takes, roughly, without what it shares itself.
pub trait Size {
    fn size(&self) -> usize;
}

/// The values the entries hold, each once.
pub struct Pool<T: ?Sized> {
    held: HashSet<Rc<T>>,
    bytes: usize,
    /// How many there were when last pruned.
    pruned: usize,
}

impl<T: ?Sized> Default for Pool<T> {
    fn default() -> Self {
        Pool {
            held: HashSet::new(),
            bytes: 0,
            pruned: 0,
        }
    }
}

impl<T: ?Sized + Eq + Hash + Size> Pool<T> {
    /// `v`, as the pool's equal value if it has one.
    pub fn share<V: Borrow<T> + Into<Rc<T>>>(&mut self, v: V) -> Rc<T> {
        if let Some(r) = self.held.get(v.borrow()) {
            return r.clone();
        }
        let r: Rc<T> = v.into();
        self.bytes += r.size();
        self.held.insert(r.clone());
        r
    }

    /// Let go of the values no entry holds.
    pub fn prune(&mut self) {
        let bytes = &mut self.bytes;
        self.held.retain(|r| {
            let keep = Rc::strong_count(r) > 1;
            if !keep {
                *bytes -= r.size();
            }
            keep
        });
        self.pruned = self.held.len();
    }

    /// [`Pool::prune`] now and then, so that the pool never holds more than
    /// twice what the entries hold and a little.
    pub fn prune_if_grown(&mut self) {
        if self.held.len() > 2 * self.pruned + 4096 {
            self.prune();
        }
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    #[cfg(test)]
    pub fn holds(&self, v: &T) -> bool {
        self.held.contains(v)
    }
}

/// How many values a piece has (the last one: up to).
const PIECE: usize = 64;

/// A list in shared pieces.
#[derive(Clone, Debug)]
pub struct Pieces<T>(Vec<Rc<[T]>>);

impl<T> Default for Pieces<T> {
    fn default() -> Self {
        Pieces(vec![])
    }
}

impl<T> Pieces<T> {
    pub fn new(v: Vec<T>, pool: &mut Pool<[T]>) -> Self
    where
        [T]: Eq + Hash + Size,
    {
        let mut of = Vec::with_capacity(v.len().div_ceil(PIECE));
        let mut v = v.into_iter();
        loop {
            let piece: Vec<T> = v.by_ref().take(PIECE).collect();
            if piece.is_empty() {
                return Pieces(of);
            }
            of.push(pool.share(piece));
        }
    }

    pub fn len(&self) -> usize {
        match self.0.split_last() {
            Some((last, rest)) => rest.len() * PIECE + last.len(),
            None => 0,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> + Clone {
        self.0.iter().flat_map(|p| p.iter())
    }

    /// The `i`-th value becomes `v` here (the other holders of its piece
    /// keep theirs).
    pub fn set(&mut self, i: usize, v: T)
    where
        T: Clone,
    {
        let piece = &mut self.0[i / PIECE];
        match Rc::get_mut(piece) {
            Some(p) => p[i % PIECE] = v,
            None => {
                let mut p = piece.to_vec();
                p[i % PIECE] = v;
                *piece = p.into();
            }
        }
    }

    /// The bytes the list takes besides its pieces.
    pub fn bytes(&self) -> usize {
        16 * self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Size for [u8] {
        fn size(&self) -> usize {
            self.len()
        }
    }

    #[test]
    fn equal_pieces_are_held_and_counted_once() {
        let mut pool = Pool::default();
        let v: Vec<u8> = (0..200).collect();
        let mut w = v.clone();
        w[70] = 0;
        let (a, b) = (
            Pieces::new(v.clone(), &mut pool),
            Pieces::new(w.clone(), &mut pool),
        );
        // (200 values are four pieces; one of them differs)
        assert_eq!((a.len(), pool.bytes()), (200, 200 + PIECE));
        assert!(a.iter().eq(&v) && b.iter().eq(&w));
        // a value set in one list is not set in another
        let mut c = a.clone();
        c.set(70, 0);
        assert!(c.iter().eq(&w) && a.iter().eq(&v));
        drop((a, c));
        pool.prune();
        assert_eq!(pool.bytes(), 200);
        drop(b);
        pool.prune();
        assert_eq!(pool.bytes(), 0);
    }
}
