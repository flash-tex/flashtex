//! ICU 78.2's BOCU-1 converter to Unicode, for `crate::ucnv` (issue
//! #2382): ucnvbocu.cpp's `_Bocu1ToUnicode` (the variant without offsets,
//! which `_toUnicodeWithCallback` calls) with `decodeBocu1LeadByte` and
//! `decodeBocu1TrailByte`, driven by
//! [`crate::ucnv::to_unicode_with_callback`]. Its fast path is folded into
//! the loop it shortcuts. BOCU-1's static data have no `subChar1`, so
//! every error is one U+FFFD.

use crate::ucnv::{to_unicode_with_callback, Pivot, Stateful, Step};

const ASCII_PREV: i32 = 0x40;
const MIN: i32 = 0x21;
const MIDDLE: i32 = 0x90;
const RESET: i32 = 0xff;
const TRAIL_CONTROLS_COUNT: i32 = 20;
const TRAIL_BYTE_OFFSET: i32 = MIN - TRAIL_CONTROLS_COUNT;
const TRAIL_COUNT: i32 = (0xff - MIN + 1) + TRAIL_CONTROLS_COUNT;
const SINGLE: i32 = 64;
const LEAD_2: i32 = 43;
const LEAD_3: i32 = 3;
const REACH_POS_1: i32 = SINGLE - 1;
const REACH_NEG_1: i32 = -SINGLE;
const REACH_POS_2: i32 = REACH_POS_1 + LEAD_2 * TRAIL_COUNT;
const REACH_NEG_2: i32 = REACH_NEG_1 - LEAD_2 * TRAIL_COUNT;
const REACH_POS_3: i32 = REACH_POS_2 + LEAD_3 * TRAIL_COUNT * TRAIL_COUNT;
const REACH_NEG_3: i32 = REACH_NEG_2 - LEAD_3 * TRAIL_COUNT * TRAIL_COUNT;
const START_POS_2: i32 = MIDDLE + REACH_POS_1 + 1;
const START_POS_3: i32 = START_POS_2 + LEAD_2;
const START_POS_4: i32 = START_POS_3 + LEAD_3;
const START_NEG_2: i32 = MIDDLE + REACH_NEG_1;
const START_NEG_3: i32 = START_NEG_2 - LEAD_2;

/// `bocu1ByteToTrail`: bytes 0x00..0x20 as trail values, -1 for those
/// that are not trail bytes.
const BYTE_TO_TRAIL: [i8; 0x21] = [
    -1, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, -1, //
    -1, -1, -1, -1, -1, -1, -1, -1, //
    0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, //
    0x0e, 0x0f, -1, -1, 0x10, 0x11, 0x12, 0x13, //
    -1,
];

/// `BOCU1_SIMPLE_PREV`.
fn simple_prev(c: i32) -> i32 {
    (c & !0x7f) + ASCII_PREV
}

/// `BOCU1_PREV` (`bocu1Prev` for 0x3040..0xd7a3).
fn prev_of(c: i32) -> i32 {
    if !(0x3040..=0xd7a3).contains(&c) {
        simple_prev(c)
    } else if c <= 0x309f {
        // Hiragana is not 128-aligned
        0x3070
    } else if (0x4e00..=0x9fa5).contains(&c) {
        // CJK Unihan
        0x4e00 - REACH_NEG_2
    } else if 0xac00 <= c {
        // Korean Hangul
        (0xd7a3 + 0xac00) / 2
    } else {
        simple_prev(c)
    }
}

/// `decodeBocu1LeadByte`: the partial difference and the number of trail
/// bytes.
fn decode_lead(b: i32) -> (i32, i32) {
    if b >= START_NEG_2 {
        // positive difference
        if b < START_POS_3 {
            ((b - START_POS_2) * TRAIL_COUNT + REACH_POS_1 + 1, 1)
        } else if b < START_POS_4 {
            (
                (b - START_POS_3) * TRAIL_COUNT * TRAIL_COUNT + REACH_POS_2 + 1,
                2,
            )
        } else {
            (REACH_POS_3 + 1, 3)
        }
    } else if b >= START_NEG_3 {
        // negative difference
        ((b - START_NEG_2) * TRAIL_COUNT + REACH_NEG_1, 1)
    } else if b > MIN {
        (
            (b - START_NEG_3) * TRAIL_COUNT * TRAIL_COUNT + REACH_NEG_2,
            2,
        )
    } else {
        (-TRAIL_COUNT * TRAIL_COUNT * TRAIL_COUNT + REACH_NEG_3, 3)
    }
}

/// `decodeBocu1TrailByte`: the trail byte's share of the difference, < 0
/// for an illegal trail byte.
fn decode_trail(count: i32, b: i32) -> i32 {
    let b = if b <= 0x20 {
        BYTE_TO_TRAIL[b as usize] as i32
    } else {
        b - TRAIL_BYTE_OFFSET
    };
    match count {
        1 => b,
        2 => b * TRAIL_COUNT,
        _ => b * (TRAIL_COUNT * TRAIL_COUNT),
    }
}

/// The converter's to-Unicode state: `toUnicodeStatus` (prev), `mode`
/// (diff and count), `toUBytes`/`toULength`.
struct Bocu {
    prev: i32,
    diff: i32,
    count: i32,
    len: usize,
}

impl Bocu {
    /// The trail bytes of a multi-byte sequence (`getTrail`): `Some` with
    /// the code point, or `None` with `step`'s result.
    fn trail(&mut self, src: &[u8], s: &mut usize) -> Result<i32, Option<Step>> {
        loop {
            if *s >= src.len() {
                return Err(Some(Step::Ok));
            }
            let b = src[*s] as i32;
            *s += 1;
            self.len += 1;
            let t = decode_trail(self.count, b);
            if t < 0 {
                return Err(Some(Step::Error));
            }
            self.diff += t;
            self.count -= 1;
            if self.count == 0 {
                // final trail byte, deliver a code point
                self.len = 0;
                let c = self.prev + self.diff;
                if c as u32 > 0x10ffff {
                    return Err(Some(Step::Error));
                }
                return Ok(c);
            }
        }
    }

    fn run(&mut self, src: &[u8], s: &mut usize, p: &mut Pivot) -> Step {
        if self.prev == 0 {
            self.prev = ASCII_PREV;
        }
        if self.count > 0 && self.len > 0 {
            match self.trail(src, s) {
                Ok(c) => self.output(c, p),
                Err(r) => return r.unwrap_or(Step::Ok),
            }
        }
        while *s < src.len() {
            let mut c = src[*s] as i32;
            *s += 1;
            if (START_NEG_2..START_POS_2).contains(&c) {
                // a code point directly from a single-byte difference
                c = self.prev + (c - MIDDLE);
                if c < 0x3000 {
                    p.units.push(c as u16);
                    self.prev = simple_prev(c);
                    continue;
                }
            } else if c <= 0x20 {
                // a direct-encoded C0 control code or space: prev is reset
                // for C0 control codes but not for space
                if c != 0x20 {
                    self.prev = ASCII_PREV;
                }
                p.units.push(c as u16);
                continue;
            } else if (START_NEG_3..START_POS_3).contains(&c) && *s < src.len() {
                // the two-byte case
                self.diff = if c >= MIDDLE {
                    (c - START_POS_2) * TRAIL_COUNT + REACH_POS_1 + 1
                } else {
                    (c - START_NEG_2) * TRAIL_COUNT + REACH_NEG_1
                };
                let t = decode_trail(1, src[*s] as i32);
                *s += 1;
                if t < 0 || (self.prev + self.diff + t) as u32 > 0x10ffff {
                    self.len = 2;
                    return Step::Error;
                }
                c = self.prev + self.diff + t;
            } else if c == RESET {
                // only reset the state, no code point
                self.prev = ASCII_PREV;
                continue;
            } else {
                // a multi-byte lead byte: the partial difference and the
                // number of trail bytes
                self.len = 1;
                (self.diff, self.count) = decode_lead(c);
                match self.trail(src, s) {
                    Ok(cp) => c = cp,
                    Err(r) => return r.unwrap_or(Step::Ok),
                }
            }
            self.output(c, p);
        }
        Step::Ok
    }

    /// The next prev, and `c` out.
    fn output(&mut self, c: i32, p: &mut Pivot) {
        self.prev = prev_of(c);
        p.push(c as u32);
    }
}

impl Stateful for Bocu {
    fn to_u_length(&mut self) -> &mut usize {
        &mut self.len
    }

    fn step(&mut self, src: &[u8], s: &mut usize, p: &mut Pivot) -> Step {
        let r = self.run(src, s, p);
        if r == Step::Error {
            // the state to deal with the next character
            self.prev = ASCII_PREV;
            self.diff = 0;
            self.count = 0;
        }
        r
    }
}

/// A line through ICU's BOCU-1 converter.
pub(crate) fn bocu1_to_u(src: &[u8], p: &mut Pivot) {
    to_unicode_with_callback(
        &mut Bocu {
            prev: 0,
            diff: 0,
            count: 0,
            len: 0,
        },
        src,
        p,
    );
}
