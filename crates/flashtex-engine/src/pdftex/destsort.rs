//! `changes/throughput.ch` [11]: the sort of `dest_names` (pdftex.web
//! section 794's `sort_dest_names`) by a routine written by hand.
//!
//! At the end of every run pdfTeX sorts the named destinations for the
//! `/Dests` name tree, with a quicksort that compares two names by
//! `str_less_str`, which reads each name's PDF escapes as it goes. A
//! resident host re-runs `\end{document}` at every keystroke, so it sorts
//! them again each time: infdesc-x2's 6,385 names cost 26 M instructions.
//!
//! Here each name is read once into the bytes `str_less_str` compares
//! ([`decode`]: its `get_next_char`, the same statements), and the names
//! are sorted by those bytes, `str_less_str`'s order: byte by byte, and a
//! name that is a beginning of another before it. When no two names read
//! as the same bytes the order is total, and every sort, pdftex.web's
//! quicksort as much as this one, leaves the one sorted sequence. When two
//! do, the quicksort's order of the two depends on how it partitions:
//! nothing is written and `sort_dest_names` sorts as before (pdfTeX
//! ignores a second destination of one name, so its names are distinct,
//! but one name can be spelt two ways, `\101` and `A`).

use crate::generated::Globals;

/// The bytes `str_less_str` compares for the name whose characters are `p`
/// (pdftex.web's `get_next_char`: a backslash before up to three octal
/// digits, the third only while the value is below 32, or before one of
/// `b f n r t`; any other backslash pair is its second character).
fn decode(p: &[i32]) -> Vec<u8> {
    let e = p.len();
    let mut out = Vec::with_capacity(e);
    let mut j = 0;
    let octal = |c: i32| (48..=55).contains(&c);
    while j < e {
        let mut c = p[j];
        j += 1;
        if c == 92 && j < e {
            c = p[j];
            j += 1;
            if octal(c) {
                c -= 48;
                if j < e && octal(p[j]) {
                    c = 8 * c + p[j] - 48;
                    j += 1;
                    if j < e && octal(p[j]) && c < 32 {
                        c = 8 * c + p[j] - 48;
                        j += 1;
                    }
                }
            } else {
                c = match c {
                    98 => 8,
                    102 => 12,
                    110 => 10,
                    114 => 13,
                    116 => 9,
                    _ => c,
                };
            }
        }
        // (a pool character is below 256, and an octal value read here is
        // at most 8*31+7)
        out.push(c as u8);
    }
    out
}

/// The order of `names` sorted as `str_less_str` sorts them (positions into
/// `names`), or `None` if two read as the same bytes.
pub(crate) fn sorted_order(names: &[&[i32]]) -> Option<Vec<usize>> {
    let keys: Vec<Vec<u8>> = names.iter().map(|n| decode(n)).collect();
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_unstable_by(|&a, &b| keys[a].cmp(&keys[b]));
    if order.windows(2).any(|w| keys[w[0]] == keys[w[1]]) {
        return None;
    }
    Some(order)
}

impl Globals {
    /// Sort `dest_names[l..=r]` by name, as `sort_dest_names` sorts it, and
    /// say so; false, having written nothing, when two names read the same.
    pub fn flashtex_sort_dest_names(&mut self, l: i32, r: i32) -> bool {
        if l >= r {
            // (one entry, or none: `sort_dest_names` leaves it as it is)
            return true;
        }
        let (l, r) = (l as usize, r as usize);
        let order = {
            let start: &[i32] = &self.str_start[..];
            let pool: &[i32] = &self.str_pool[..];
            let names: Vec<&[i32]> = (l..=r)
                .map(|k| {
                    let s = self.dest_names[k].objname as usize;
                    &pool[start[s] as usize..start[s + 1] as usize]
                })
                .collect();
            sorted_order(&names)
        };
        let Some(order) = order else {
            return false;
        };
        let sorted: Vec<_> = order.iter().map(|&k| self.dest_names[l + k]).collect();
        self.dest_names[l..r + 1].copy_from_slice(&sorted);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// pdftex.web's `str_less_str`, as written.
    fn str_less_str(s1: &[i32], s2: &[i32]) -> bool {
        let (mut j1, mut j2, e1, e2) = (0, 0, s1.len(), s2.len());
        let next = |p: &[i32], j: &mut usize, e: usize| -> i32 {
            let mut c = p[*j];
            *j += 1;
            if c == 92 && *j < e {
                c = p[*j];
                *j += 1;
                if (48..=55).contains(&c) {
                    c -= 48;
                    if *j < e && (48..=55).contains(&p[*j]) {
                        c = 8 * c + p[*j] - 48;
                        *j += 1;
                        if *j < e && (48..=55).contains(&p[*j]) && c < 32 {
                            c = 8 * c + p[*j] - 48;
                            *j += 1;
                        }
                    }
                } else {
                    c = match c {
                        98 => 8,
                        102 => 12,
                        110 => 10,
                        114 => 13,
                        116 => 9,
                        _ => c,
                    };
                }
            }
            c
        };
        while j1 < e1 && j2 < e2 {
            let c1 = next(s1, &mut j1, e1);
            let c2 = next(s2, &mut j2, e2);
            if c1 < c2 {
                return true;
            } else if c1 > c2 {
                return false;
            }
        }
        j1 >= e1 && j2 < e2
    }

    /// pdftex.web's `sort_dest_names`, as written, on positions.
    fn sort_dest_names(d: &mut [usize], names: &[Vec<i32>], l: i64, r: i64) {
        let (mut i, mut j) = (l, r);
        let s = names[d[((l + r) / 2) as usize]].clone();
        loop {
            while str_less_str(&names[d[i as usize]], &s) {
                i += 1;
            }
            while str_less_str(&s, &names[d[j as usize]]) {
                j -= 1;
            }
            if i <= j {
                d.swap(i as usize, j as usize);
                i += 1;
                j -= 1;
            }
            if i > j {
                break;
            }
        }
        if l < j {
            sort_dest_names(d, names, l, j);
        }
        if i < r {
            sort_dest_names(d, names, i, r);
        }
    }

    /// Names from a small alphabet with escapes in it, so that some read
    /// the same as others, some begin others, and some escapes are cut off
    /// by the end of the name.
    fn names(seed: u64, n: usize) -> Vec<Vec<i32>> {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut rnd = |m: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % m
        };
        let alphabet = b"\\01237ABabfnrtz.(";
        (0..n)
            .map(|_| {
                let len = rnd(7);
                (0..len)
                    .map(|_| alphabet[rnd(alphabet.len() as u64) as usize] as i32)
                    .collect()
            })
            .collect()
    }

    /// The sort is pdftex.web's on names that read differently, and refuses
    /// names that read the same, on many random tables.
    #[test]
    fn the_sort_is_pdftex_s() {
        let (mut sorted, mut refused) = (0, 0);
        for seed in 0..4000u64 {
            let n = 1 + (seed % 40) as usize;
            let mut t = names(seed, n);
            if seed % 2 == 0 {
                // (distinct readings, mostly)
                t.sort_by_key(|v| decode(v));
                t.dedup_by_key(|v| decode(v));
                let mut x = seed | 1;
                for i in (1..t.len()).rev() {
                    x = x
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    t.swap(i, (x >> 33) as usize % (i + 1));
                }
            }
            let refs: Vec<&[i32]> = t.iter().map(|v| v.as_slice()).collect();
            let distinct = {
                let mut k: Vec<Vec<u8>> = t.iter().map(|v| decode(v)).collect();
                k.sort();
                k.windows(2).all(|w| w[0] != w[1])
            };
            match sorted_order(&refs) {
                Some(order) => {
                    assert!(distinct);
                    let mut d: Vec<usize> = (0..t.len()).collect();
                    sort_dest_names(&mut d, &t, 0, t.len() as i64 - 1);
                    assert_eq!(order, d, "{t:?}");
                    sorted += 1;
                }
                None => {
                    assert!(!distinct);
                    refused += 1;
                }
            }
        }
        assert!(sorted > 1000 && refused > 1000, "{sorted} {refused}");
    }
}
