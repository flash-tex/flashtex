//! The word alignment of `flashtex diff`: which words of the old version
//! are the same words in the new one.
//!
//! A patience diff (the tokens that occur exactly once in both versions
//! are the anchors, their longest increasing subsequence fixes the order;
//! where none do, the rarest tokens that occur equally often in both),
//! applied again between each pair of anchors, with Myers' O(ND) algorithm
//! for a stretch without anchors. Only the sequence counts, never a
//! position: a paragraph that re-wraps or moves to another page is the
//! same words in the same order. Linear in practice: an edit touches the
//! stretch between two anchors, and a document's words are mostly anchors.

use std::collections::HashMap;

/// The largest edit distance Myers' algorithm searches in a stretch
/// without anchors; past it the stretch is one replacement (its trace is
/// O(D²) memory).
const MYERS_MAX_D: usize = 1000;

/// The most occurrences a token may have and still anchor a stretch with
/// no unique tokens.
const MAX_REPEATS: usize = 8;

/// The pairs (i, j) with `a[i] == b[j]` that the alignment keeps, in
/// increasing order of both. Only tokens `anchor` accepts anchor a
/// stretch: numbers, which renumbering moves ("(3)" may be the old third
/// equation and the new second), and punctuation are matched only within
/// the stretches between words.
pub fn matches(a: &[u32], b: &[u32], anchor: &dyn Fn(u32) -> bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    // Ranges still to align: (a_lo, a_hi, b_lo, b_hi).
    let mut todo = vec![(0usize, a.len(), 0usize, b.len())];
    while let Some((mut alo, mut ahi, mut blo, mut bhi)) = todo.pop() {
        while alo < ahi && blo < bhi && a[alo] == b[blo] {
            out.push((alo, blo));
            alo += 1;
            blo += 1;
        }
        while alo < ahi && blo < bhi && a[ahi - 1] == b[bhi - 1] {
            ahi -= 1;
            bhi -= 1;
            out.push((ahi, bhi));
        }
        if alo == ahi || blo == bhi {
            continue;
        }
        let anchors = unique_anchors(&a[alo..ahi], &b[blo..bhi], anchor);
        if anchors.is_empty() {
            for (i, j) in myers(&a[alo..ahi], &b[blo..bhi]) {
                out.push((alo + i, blo + j));
            }
            continue;
        }
        let (mut pa, mut pb) = (alo, blo);
        for (i, j) in anchors {
            let (i, j) = (alo + i, blo + j);
            todo.push((pa, i, pb, j));
            out.push((i, j));
            pa = i + 1;
            pb = j + 1;
        }
        todo.push((pa, ahi, pb, bhi));
    }
    out.sort_unstable();
    out
}

/// The tokens that occur once in `a` and once in `b`, as (i, j), reduced
/// to their longest chain increasing in both. When there are none (a
/// stretch that repeats itself), the tokens that occur the same small
/// number of times in both, their occurrences paired in order: the rarest
/// such count that gives any.
fn unique_anchors(a: &[u32], b: &[u32], anchor: &dyn Fn(u32) -> bool) -> Vec<(usize, usize)> {
    // token -> (positions in a, positions in b)
    let mut seen: HashMap<u32, (Vec<usize>, Vec<usize>)> = HashMap::with_capacity(a.len());
    for (i, &t) in a.iter().enumerate() {
        if anchor(t) {
            seen.entry(t).or_default().0.push(i);
        }
    }
    for (j, &t) in b.iter().enumerate() {
        if let Some(e) = seen.get_mut(&t) {
            e.1.push(j);
        }
    }
    let mut best: Option<usize> = None;
    for e in seen.values() {
        let k = e.0.len();
        if k == e.1.len() && k <= MAX_REPEATS && best.is_none_or(|b| k < b) {
            best = Some(k);
        }
    }
    let Some(k) = best else { return Vec::new() };
    let mut pairs: Vec<(usize, usize)> = seen
        .values()
        .filter(|e| e.0.len() == k && e.1.len() == k)
        .flat_map(|e| e.0.iter().copied().zip(e.1.iter().copied()))
        .collect();
    pairs.sort_unstable();
    longest_increasing(&pairs)
}

/// The longest subsequence of `pairs` (sorted by .0) increasing in .1
/// (patience sorting, O(n log n)).
fn longest_increasing(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut tails: Vec<usize> = Vec::new(); // index into pairs of each pile's top
    let mut prev: Vec<Option<usize>> = vec![None; pairs.len()];
    for (k, &(_, j)) in pairs.iter().enumerate() {
        let pile = tails.partition_point(|&t| pairs[t].1 < j);
        if pile > 0 {
            prev[k] = Some(tails[pile - 1]);
        }
        if pile == tails.len() {
            tails.push(k);
        } else {
            tails[pile] = k;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut k = tails.last().copied();
    while let Some(i) = k {
        out.push(pairs[i]);
        k = prev[i];
    }
    out.reverse();
    out
}

/// Myers' greedy O(ND) shortest edit script, as the matched pairs; a
/// stretch further apart than [`MYERS_MAX_D`] matches nothing.
fn myers(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = ((n + m) as usize).min(MYERS_MAX_D) as isize;
    let off = max + 1;
    let mut v = vec![0isize; 2 * off as usize + 1];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'outer: for d in 0..=max {
        // v for diagonals -d..=d (what step d reads), indexed k + d.
        trace.push(v[(off - d) as usize..=(off + d) as usize].to_vec());
        let mut k = -d;
        while k <= d {
            let idx = (k + off) as usize;
            let mut x = if k == -d || (k != d && v[idx - 1] < v[idx + 1]) {
                v[idx + 1]
            } else {
                v[idx - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x >= n && y >= m {
                found = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }
    let Some(dmax) = found else {
        return Vec::new();
    };
    // Walk back through the trace.
    let mut out = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..=dmax).rev() {
        let v = &trace[d as usize];
        let at = |k: isize| v[(k + d) as usize];
        let k = x - y;
        let prev_k = if k == -d || (k != d && at(k - 1) < at(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = at(prev_k);
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            out.push((x as usize, y as usize));
        }
        x = prev_x;
        y = prev_y;
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        out.push((x as usize, y as usize));
    }
    out.reverse();
    out
}

/// A stretch that differs: `a[a0..a1]` became `b[b0..b1]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub a0: usize,
    pub a1: usize,
    pub b0: usize,
    pub b1: usize,
}

/// The stretches between the matches, two replacements joined when a
/// single matched token separates them ("the quick brown" → "a quick red"
/// is one change).
pub fn hunks(m: &[(usize, usize)], na: usize, nb: usize) -> Vec<Hunk> {
    let mut out: Vec<Hunk> = Vec::new();
    let (mut pa, mut pb) = (0, 0);
    let push = |h: Hunk, out: &mut Vec<Hunk>| {
        if h.a0 == h.a1 && h.b0 == h.b1 {
            return;
        }
        if let Some(last) = out.last_mut() {
            // Two replacements one word apart; not an insertion beside a
            // replacement ("office" → "the office again" is two additions).
            let replaces = |h: &Hunk| h.a0 < h.a1 && h.b0 < h.b1;
            if h.a0 - last.a1 <= 1 && h.b0 - last.b1 <= 1 && replaces(last) && replaces(&h) {
                last.a1 = h.a1;
                last.b1 = h.b1;
                return;
            }
        }
        out.push(h);
    };
    for &(i, j) in m {
        push(
            Hunk {
                a0: pa,
                a1: i,
                b0: pb,
                b1: j,
            },
            &mut out,
        );
        pa = i + 1;
        pb = j + 1;
    }
    push(
        Hunk {
            a0: pa,
            a1: na,
            b0: pb,
            b1: nb,
        },
        &mut out,
    );
    out
}

/// Slides each insertion and deletion along the equal words around it
/// (an insertion of "x ." after "." can as well be ". x" before it) to
/// where it starts a word and ends before one: `starts(side, i)` says
/// whether word i of the old (side 0) or new (1) version starts with a
/// space (is not glued to the word before it).
pub fn slide(hs: &mut [Hunk], a: &[u32], b: &[u32], starts: impl Fn(usize, usize) -> bool) {
    for k in 0..hs.len() {
        let h = hs[k];
        let (ins, del) = (h.a0 == h.a1 && h.b0 < h.b1, h.b0 == h.b1 && h.a0 < h.a1);
        if !ins && !del {
            continue;
        }
        let (side, seq, lo, hi) = if ins {
            (1, b, h.b0, h.b1)
        } else {
            (0, a, h.a0, h.a1)
        };
        // How far the equal stretches on either side allow it to move.
        let left_limit = if k == 0 {
            0
        } else if ins {
            hs[k - 1].b1
        } else {
            hs[k - 1].a1
        };
        let right_limit = match hs.get(k + 1) {
            Some(n) if ins => n.b0,
            Some(n) => n.a0,
            None => seq.len(),
        };
        let other_left = if k == 0 {
            0
        } else if ins {
            hs[k - 1].a1
        } else {
            hs[k - 1].b1
        };
        let other_right = match hs.get(k + 1) {
            Some(n) if ins => n.a0,
            Some(n) => n.b0,
            None => {
                if ins {
                    a.len()
                } else {
                    b.len()
                }
            }
        };
        let other_at = if ins { h.a0 } else { h.b0 };
        let score = |lo: usize, hi: usize| -> i32 {
            let mut s = 0;
            if starts(side, lo) {
                s += 2;
            }
            if hi >= seq.len() || starts(side, hi) {
                s += 1;
            }
            s
        };
        let (mut best, mut best_score) = (0isize, score(lo, hi));
        // Left: seq[lo - 1 - j] == seq[hi - 1 - j].
        let mut j = 0;
        while lo > j + left_limit && other_at > j + other_left && seq[lo - 1 - j] == seq[hi - 1 - j]
        {
            j += 1;
            let sc = score(lo - j, hi - j);
            if sc > best_score {
                (best, best_score) = (-(j as isize), sc);
            }
        }
        // Right: seq[lo + j] == seq[hi + j].
        let mut j = 0;
        while hi + j < right_limit && other_at + j < other_right && seq[lo + j] == seq[hi + j] {
            j += 1;
            let sc = score(lo + j, hi + j);
            if sc > best_score {
                (best, best_score) = (j as isize, sc);
            }
        }
        if best != 0 {
            let m = |x: usize| (x as isize + best) as usize;
            hs[k] = Hunk {
                a0: m(h.a0),
                a1: m(h.a1),
                b0: m(h.b0),
                b1: m(h.b1),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<u32> {
        s.split_whitespace()
            .map(|w| {
                w.bytes()
                    .fold(7u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32))
            })
            .collect()
    }

    fn check(a: &str, b: &str) -> Vec<Hunk> {
        let (a, b) = (toks(a), toks(b));
        let m = matches(&a, &b, &|_| true);
        for w in m.windows(2) {
            assert!(w[0].0 < w[1].0 && w[0].1 < w[1].1, "{m:?}");
        }
        for &(i, j) in &m {
            assert_eq!(a[i], b[j]);
        }
        hunks(&m, a.len(), b.len())
    }

    #[test]
    fn same_is_no_hunk() {
        assert!(check("a b c a b c", "a b c a b c").is_empty());
    }

    #[test]
    fn one_word_changed() {
        assert_eq!(
            check("the quick brown fox", "the quick red fox"),
            vec![Hunk {
                a0: 2,
                a1: 3,
                b0: 2,
                b1: 3
            }]
        );
    }

    #[test]
    fn insertion_and_deletion() {
        assert_eq!(
            check("a b c d e f", "a b X Y c d f"),
            vec![
                Hunk {
                    a0: 2,
                    a1: 2,
                    b0: 2,
                    b1: 4
                },
                Hunk {
                    a0: 4,
                    a1: 5,
                    b0: 6,
                    b1: 6
                }
            ]
        );
    }

    #[test]
    fn neighbouring_changes_join() {
        assert_eq!(
            check("the quick brown fox", "a quick red fox"),
            vec![Hunk {
                a0: 0,
                a1: 3,
                b0: 0,
                b1: 3
            }]
        );
    }

    #[test]
    fn repeated_tokens_without_anchors() {
        let h = check("a a b a b a", "a b a a b b a");
        assert!(!h.is_empty());
    }

    #[test]
    fn a_text_that_repeats_itself() {
        // A passage four times over, so every token in the changed stretch
        // occurs more than once, and edits too far apart for Myers (600
        // words cut from the first copy, 600 new ones in the last): the
        // tokens that occur equally often in both anchor, and only the
        // edits are hunks.
        let mut words: Vec<String> = (0..6000).map(|i| format!("w{}", i % 1500)).collect();
        let a = words.join(" ");
        words.drain(200..800);
        for i in 0..600 {
            words.insert(4400 + i, format!("n{i}"));
        }
        let b = words.join(" ");
        let h = check(&a, &b);
        assert_eq!(h.len(), 2, "{h:?}");
        assert_eq!((h[0].a0, h[0].a1, h[0].b0, h[0].b1), (200, 800, 200, 200));
        assert_eq!(
            (h[1].a0, h[1].a1, h[1].b0, h[1].b1),
            (5000, 5000, 4400, 5000)
        );
    }

    #[test]
    fn an_insertion_slides_to_start_a_word() {
        // old: a . F   new: a . X . F; "." is glued, so ". X" becomes "X .".
        let (a, b) = (toks("a . F"), toks("a . X . F"));
        let m = matches(&a, &b, &|_| true);
        let mut h = hunks(&m, a.len(), b.len());
        let glued = |side: usize, i: usize| {
            let t = if side == 0 { "a . F" } else { "a . X . F" };
            t.split_whitespace().nth(i) == Some(".")
        };
        slide(&mut h, &a, &b, |s, i| !glued(s, i));
        assert_eq!(
            h,
            vec![Hunk {
                a0: 2,
                a1: 2,
                b0: 2,
                b1: 4
            }]
        );
    }

    #[test]
    fn a_long_document_with_one_insertion() {
        let words: Vec<String> = (0..50_000).map(|i| format!("w{}", i % 9000)).collect();
        let a = words.join(" ");
        let mut bw = words.clone();
        bw.insert(30_000, "NEW".into());
        bw.insert(30_001, "WORDS".into());
        let h = check(&a, &bw.join(" "));
        assert_eq!(
            h,
            vec![Hunk {
                a0: 30_000,
                a1: 30_000,
                b0: 30_000,
                b1: 30_002
            }]
        );
    }
}
