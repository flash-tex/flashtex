//! ICU 78.2's x11-compound-text converter to Unicode, for `crate::ucnv`
//! (issue #2382): ucnv_ct.cpp's `_CompoundTextOpen`, `findStateFromEscSeq`,
//! `findNextEsc` and `UConverter_toUnicode_CompoundText_OFFSETS`, driven as
//! ucnv.cpp's `_toUnicodeWithCallback` drives it over one line with
//! `flush` set and the substitute callback, including its replay of bytes
//! that a table backs out of an earlier buffer. Between escape sequences
//! the converter runs ICU's data converter of the current state on its own
//! `UConverter` fields ([`crate::ucnv_mbcs::to_u_call`]).
//!
//! `_CompoundTextReset` does nothing, so the current state (which escape
//! sequence was seen last) outlives `ucnv_toAlgorithmic`'s reset: it
//! carries from line to line, in [`crate::ucnv::Converter`]. The static
//! data have no `subChar1`, so every error is one U+FFFD.

use crate::ucnv::Pivot;
use crate::ucnv_mbcs::{to_u_call, Resume, Table};

const ESC: u8 = 0x1b;
pub(crate) const STATES: usize = 20;
const SINGLE_0: usize = 0;

/// `escSeqCompoundText`, one per state.
const ESC_SEQ: [&[u8]; STATES] = [
    b"\x1b\x2d\x41",
    b"\x1b\x2d\x4d",
    b"\x1b\x2d\x46",
    b"\x1b\x2d\x47",
    b"\x1b\x24\x29\x41",
    b"\x1b\x24\x29\x42",
    b"\x1b\x24\x29\x43",
    b"\x1b\x24\x29\x44",
    b"\x1b\x24\x29\x47",
    b"\x1b\x24\x29\x48",
    b"\x1b\x24\x29\x49",
    b"\x1b\x25\x47",
    b"\x1b\x2d\x4c",
    b"\x1b\x2d\x48",
    b"\x1b\x2d\x44",
    b"\x1b\x2d\x54",
    b"\x1b\x2d\x42",
    b"\x1b\x2d\x43",
    b"\x1b\x2d\x5f",
    b"\x1b\x2d\x62",
];

/// The data converter `_CompoundTextOpen` loads for each state (none for
/// `COMPOUND_TEXT_SINGLE_0`, which is Latin-1 here).
pub(crate) const TABLES: [Option<&str>; STATES] = [
    None,
    Some("icu-internal-compound-s1"),
    Some("icu-internal-compound-s2"),
    Some("icu-internal-compound-s3"),
    Some("icu-internal-compound-d1"),
    Some("icu-internal-compound-d2"),
    Some("icu-internal-compound-d3"),
    Some("icu-internal-compound-d4"),
    Some("icu-internal-compound-d5"),
    Some("icu-internal-compound-d6"),
    Some("icu-internal-compound-d7"),
    Some("icu-internal-compound-t"),
    Some("ibm-915_P100-1995"),
    Some("ibm-916_P100-1995"),
    Some("ibm-914_P100-1995"),
    Some("ibm-874_P100-1995"),
    Some("ibm-912_P100-1995"),
    Some("ibm-913_P100-2000"),
    Some("iso-8859_14-1998"),
    Some("ibm-923_P100-1998"),
];

/// `_CompoundTextOpen`'s loading of every state's data converter.
pub(crate) fn open_check() -> Result<(), i32> {
    for name in TABLES.iter().flatten() {
        crate::ucnv::data_table(name.as_bytes())?;
    }
    Ok(())
}

/// What `findStateFromEscSeq` finds.
enum Found {
    State(usize),
    Invalid,
    Truncated,
}

/// `findStateFromEscSeq`: the state of the escape sequence that starts with
/// `pre` (`toUBytes`) and goes on at `src[s..]`.
fn find_state(src: &[u8], s: usize, pre: &[u8]) -> Found {
    let mut truncated = false;
    for (i, seq) in ESC_SEQ.iter().enumerate() {
        let mut matched = true;
        for (n, &want) in seq.iter().enumerate() {
            let got = if n < pre.len() {
                pre[n]
            } else if s + (n - pre.len()) >= src.len() {
                truncated = true;
                matched = false;
                break;
            } else {
                src[s + n - pre.len()]
            };
            if got != want {
                matched = false;
                break;
            }
        }
        if matched {
            return if truncated {
                Found::Truncated
            } else {
                Found::State(i)
            };
        }
    }
    if truncated {
        Found::Truncated
    } else {
        Found::Invalid
    }
}

/// `findNextEsc`: the length up to the next ESC after the first byte.
fn find_next_esc(src: &[u8], s: usize) -> usize {
    src[s + 1..]
        .iter()
        .position(|&b| b == ESC)
        .map_or(src.len() - s, |i| i + 1)
}

struct Ct {
    state: usize,
    tables: [Option<Option<Table>>; STATES],
    /// The converter's own `toUBytes`/`toULength`, `toUnicodeStatus`,
    /// `mode` and `preToU`, shared with the data converters.
    r: Resume,
}

impl Ct {
    fn table(&mut self, state: usize) -> Option<&Table> {
        self.tables[state]
            .get_or_insert_with(|| {
                TABLES[state].and_then(|name| crate::ucnv::data_table(name.as_bytes()).ok())
            })
            .as_ref()
    }

    /// `UConverter_toUnicode_CompoundText_OFFSETS` over `src[*s..]`:
    /// `false` for an error, with `toUBytes` set.
    fn call(&mut self, src: &[u8], s: &mut usize, p: &mut Pivot) -> bool {
        let mut current = self.state;
        let mut ok = true;
        while *s < src.len() {
            let c = match self.r.bytes.first() {
                Some(&b) => b,
                None => src[*s],
            };
            if c == ESC {
                match find_state(src, *s, &self.r.bytes) {
                    Found::Truncated => {
                        self.r.bytes.extend_from_slice(&src[*s..]);
                        *s = src.len();
                        break;
                    }
                    Found::Invalid => {
                        if self.r.bytes.is_empty() {
                            // skip over the ESC byte
                            *s += 1;
                        }
                        ok = false;
                        break;
                    }
                    Found::State(st) => {
                        current = st;
                        *s += ESC_SEQ[current].len() - self.r.bytes.len();
                        self.r.bytes.clear();
                    }
                }
            }
            if current == SINGLE_0 {
                while *s < src.len() && src[*s] != ESC {
                    p.units.push(src[*s] as u16);
                    *s += 1;
                }
            } else if *s < src.len() {
                let limit = *s + find_next_esc(src, *s);
                let mut r = std::mem::take(&mut self.r);
                let done = match self.table(current) {
                    Some(t) => to_u_call(t, &mut r, src, s, limit, p).is_ok(),
                    None => true,
                };
                self.r = r;
                if !done {
                    ok = false;
                    break;
                }
            }
        }
        self.state = current;
        ok
    }

    /// `_toUnicodeWithCallback` over a line with `flush`.
    fn convert(&mut self, line: &[u8], p: &mut Pivot) {
        let mut replay: Vec<u8> = Vec::new();
        // `realSource`: the position in the line while replaying
        let mut real: Option<usize> = None;
        let mut s = 0usize;
        loop {
            let ok = {
                let buf: &[u8] = if real.is_some() { &replay } else { line };
                self.call(buf, &mut s, p)
            };
            let flush = real.is_none();
            let len_now = if real.is_some() {
                replay.len()
            } else {
                line.len()
            };
            let saw_end = ok && flush && s == len_now && self.r.bytes.is_empty();
            let mut err = !ok;
            loop {
                if !self.r.replay.is_empty() {
                    // switch the source to the replayed bytes
                    if real.is_none() {
                        real = Some(s);
                        replay = std::mem::take(&mut self.r.replay);
                        s = 0;
                    } else {
                        self.r.replay.clear();
                    }
                }
                if !err {
                    let len = if real.is_some() {
                        replay.len()
                    } else {
                        line.len()
                    };
                    if s < len {
                        break;
                    } else if let Some(rs) = real.take() {
                        // back from replaying to the line
                        s = rs;
                        break;
                    } else if !self.r.bytes.is_empty() {
                        // U_TRUNCATED_CHAR_FOUND
                    } else {
                        if !saw_end {
                            break;
                        }
                        return;
                    }
                }
                // the callback
                let n = std::mem::take(&mut self.r.bytes).len();
                p.sub(n);
                err = false;
            }
        }
    }
}

/// A line through ICU's x11-compound-text converter, from `state` (which
/// it updates).
pub(crate) fn ct_to_u(state: &mut u8, src: &[u8], p: &mut Pivot) {
    let mut ct = Ct {
        state: *state as usize,
        tables: Default::default(),
        r: Resume::default(),
    };
    ct.convert(src, p);
    *state = ct.state as u8;
}
