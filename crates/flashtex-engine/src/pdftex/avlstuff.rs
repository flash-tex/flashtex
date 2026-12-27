//! `avlstuff.c`, ported: PDF objects found by number or by name.
//!
//! The C code keeps one AVL tree per object type, keyed by `obj_tab[].int0`:
//! a nonnegative number, or minus a string number, compared by the string's
//! contents. Only lookups by key are ever made, and an insertion never
//! replaces an existing entry (`avl_probe`), so a map per type that keeps
//! the first object inserted under each key behaves identically.

use super::shared::ShardMap;
use super::with_state;
use crate::generated::consts as k;
use crate::generated::Globals;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Num(i32),
    Name(Vec<u8>),
}

impl crate::persist::Codec for Key {
    fn enc(&self, w: &mut Vec<u8>) {
        match self {
            Key::Num(n) => {
                w.push(0);
                n.enc(w);
            }
            Key::Name(b) => {
                w.push(1);
                b.enc(w);
            }
        }
    }
    fn dec(r: &mut crate::persist::Reader) -> Result<Self, String> {
        Ok(match r.take(1)?[0] {
            0 => Key::Num(i32::dec(r)?),
            _ => Key::Name(Vec::<u8>::dec(r)?),
        })
    }
}

/// One map per object type, each a [`ShardMap`]: named destinations grow by
/// a few per page (hyperref), and a checkpoint after every page must not
/// copy them all (`super::shared`).
#[derive(Default, Clone)]
pub struct State {
    trees: HashMap<i32, ShardMap<Key, i32>>,
}

// Checkpoint registration (crate::checkpoint): the state is cloned at a
// checkpoint and persisted with a snapshot.
crate::codec_struct!(State { trees });

impl Globals {
    fn avl_key(&self, int0: i32) -> Key {
        if int0 < 0 {
            Key::Name(self.str_bytes(-int0))
        } else {
            Key::Num(int0)
        }
    }

    /// `avlputobj`.
    pub fn avl_put_obj(&mut self, objptr: i32, t: i32) {
        let key = self.avl_key(self.obj_tab[objptr as usize].int0);
        crate::lineshift::note_avl_put(key_hash(t, &key));
        with_state(|s| {
            s.avl.trees.entry(t).or_default().get_or_insert(key, objptr);
        });
    }

    /// `avlfindobj`: the object of type `t` with number or name `i`, or 0.
    pub fn avl_find_obj(&mut self, t: i32, i: i32, byname: i32) -> i32 {
        let key = self.avl_key(if byname > 0 { -i } else { i });
        crate::lineshift::note_avl_key(key_hash(t, &key));
        // (BOX-MEMO: `\pdfdest` in a recording looks for a destination
        // of its name already placed)
        if self.bm_rec_on && (t == k::obj_type_dest || t == k::obj_type_struct_dest) {
            let key = key.clone();
            self.flashtex_bm_dest(DestKey { t, key });
        }
        with_state(|s| {
            s.avl
                .trees
                .get(&t)
                .and_then(|m| m.get(&key))
                .copied()
                .unwrap_or(0)
        })
    }
}

/// A destination by its type and its name or number, whether it exists or
/// not (BOX-MEMO.md §24).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestKey {
    t: i32,
    key: Key,
}

impl DestKey {
    /// Its size in the replay store.
    pub fn bytes(&self) -> usize {
        let name = match &self.key {
            Key::Num(_) => 0,
            Key::Name(b) => b.len(),
        };
        std::mem::size_of::<Self>() + name
    }
}

impl Globals {
    /// Whether a page shipped out has placed destination `d` (its row's
    /// `obj_dest_ptr`): another of that name is then ignored.
    pub fn dest_placed(&self, d: &DestKey) -> bool {
        let n = with_state(|s| {
            s.avl
                .trees
                .get(&d.t)
                .and_then(|m| m.get(&d.key))
                .copied()
                .unwrap_or(0)
        });
        n != 0 && self.obj_tab[n as usize].int4 != k::null
    }
}

/// OBJ-RENUMBER: the hash of an object's (type, key), as the line journal
/// notes a lookup or an insertion of it (`crate::lineshift::note_avl_key`).
/// A collision can only make a later lookup look like one of a differing
/// key: a barrier too many, never one too few.
fn key_hash(t: i32, k: &Key) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    k.hash(&mut h);
    h.finish() & !(3 << 62)
}

/// OBJ-RENUMBER: one `avl` entry that differs between two states: its type
/// and key, and the object each state maps it to (0: none).
#[derive(Clone, Debug)]
pub struct KeyDiff {
    pub t: i32,
    key: Key,
    pub this: i32,
    pub other: i32,
}

impl KeyDiff {
    /// Its note in the line journal (`crate::lineshift::avl_note`).
    pub fn note(&self) -> u64 {
        crate::lineshift::avl_note(key_hash(self.t, &self.key))
    }

    /// Its note for a lookup that only asks whether it exists
    /// (`crate::lineshift::avl_exist_note`).
    pub fn exist_note(&self) -> u64 {
        crate::lineshift::avl_exist_note(key_hash(self.t, &self.key))
    }

    /// Its note for a duplicate destination's lookup
    /// (`crate::lineshift::avl_dup_note`).
    pub fn dup_note(&self) -> u64 {
        crate::lineshift::avl_dup_note(key_hash(self.t, &self.key))
    }

    /// The key as text, for messages.
    pub fn show(&self) -> String {
        match &self.key {
            Key::Num(n) => format!("type {} key {n}", self.t),
            Key::Name(b) => format!("type {} key {:?}", self.t, String::from_utf8_lossy(b)),
        }
    }
}

impl State {
    /// Every entry that differs between this state and `o`.
    pub fn differences(&self, o: &State) -> Vec<KeyDiff> {
        let empty = ShardMap::default();
        let mut types: Vec<i32> = self.trees.keys().chain(o.trees.keys()).copied().collect();
        types.sort_unstable();
        types.dedup();
        let mut out = vec![];
        for t in types {
            let (a, b) = (
                self.trees.get(&t).unwrap_or(&empty),
                o.trees.get(&t).unwrap_or(&empty),
            );
            if a.same_as(b) {
                continue;
            }
            for (k, v) in a.iter() {
                let w = b.get(k).copied().unwrap_or(0);
                if w != *v {
                    out.push(KeyDiff {
                        t,
                        key: k.clone(),
                        this: *v,
                        other: w,
                    });
                }
            }
            for (k, w) in b.iter() {
                if a.get(k).is_none() {
                    out.push(KeyDiff {
                        t,
                        key: k.clone(),
                        this: 0,
                        other: *w,
                    });
                }
            }
        }
        out
    }

    /// Put `o`'s entries for the keys of `diffs` (taken as
    /// `o.differences(self)` would give them: `this` is `o`'s) into this
    /// state.
    pub fn put(&mut self, diffs: &[KeyDiff]) {
        for d in diffs {
            let m = self.trees.entry(d.t).or_default();
            if d.this == 0 {
                m.remove(&d.key);
            } else {
                m.insert(d.key.clone(), d.this);
            }
        }
    }

    /// The object of type `t` named `name`, if any (OBJ-RENUMBER: a name's
    /// string number in another state, `crate::objrows::translate`).
    pub fn find_name(&self, t: i32, name: &[u8]) -> Option<i32> {
        self.trees.get(&t)?.get(&Key::Name(name.to_vec())).copied()
    }

    /// The same objects under the same keys (`CState::same_as`).
    pub fn same_as(&self, o: &State) -> bool {
        self.trees.len() == o.trees.len()
            && self
                .trees
                .iter()
                .all(|(t, m)| o.trees.get(t).is_some_and(|n| m.same_as(n)))
    }

    /// The first entry that differs, for a debug message: (type, key, this
    /// state's object, the other's).
    pub fn first_difference(&self, o: &State) -> Option<String> {
        let show = |k: &Key| match k {
            Key::Num(n) => format!("{n}"),
            Key::Name(b) => format!("{:?}", String::from_utf8_lossy(b)),
        };
        let empty = ShardMap::default();
        let mut types: Vec<i32> = self.trees.keys().chain(o.trees.keys()).copied().collect();
        types.sort();
        types.dedup();
        for t in types {
            let (a, b) = (
                self.trees.get(&t).unwrap_or(&empty),
                o.trees.get(&t).unwrap_or(&empty),
            );
            for (k, v) in a.iter() {
                if b.get(k) != Some(v) {
                    return Some(format!("type {t} key {}: {v} vs {:?}", show(k), b.get(k)));
                }
            }
            for (k, v) in b.iter() {
                if a.get(k).is_none() {
                    return Some(format!("type {t} key {}: none vs {v}", show(k)));
                }
            }
        }
        None
    }
}
