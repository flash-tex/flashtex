//! ICU 78.2's HZ converter to Unicode, for `crate::ucnv` (issue #2382):
//! ucnvhz.cpp's `_HZReset` and `UConverter_toUnicode_HZ_OFFSETS_LOGIC`,
//! with GB 2312 pairs read through the `GBK` data converter as `_HZOpen`
//! opens it, driven by [`crate::ucnv::to_unicode_with_callback`]. HZ's
//! static data have no `subChar1`, so every error is one U+FFFD; a lead
//! byte or a `~` left at the end of a line is dropped (HZ keeps it in
//! `toUnicodeStatus` or `mode`, not `toUBytes`).

use crate::ucnv::{to_unicode_with_callback, Pivot, Stateful, Step};
use crate::ucnv_mbcs::Table;

const TILDE: u8 = 0x7e;
const OPEN_BRACE: u8 = 0x7b;
const CLOSE_BRACE: u8 = 0x7d;

/// The converter's to-Unicode state as `_HZReset` leaves it.
struct Hz<'a> {
    gbk: &'a Table,
    /// `toUnicodeStatus`: a DBCS lead byte | 0x100, or 0.
    status: u32,
    /// `mode == UCNV_TILDE`.
    tilde: bool,
    is_state_dbcs: bool,
    is_empty_segment: bool,
    /// `toULength`.
    len: usize,
}

impl Stateful for Hz<'_> {
    fn to_u_length(&mut self) -> &mut usize {
        &mut self.len
    }

    fn step(&mut self, src: &[u8], s: &mut usize, p: &mut Pivot) -> Step {
        while *s < src.len() {
            let mut c = src[*s] as u32;
            *s += 1;
            let target: u32;
            if self.tilde {
                // the byte after `~`
                self.tilde = false;
                match c as u8 {
                    // `~` and LF: a line continuation
                    0x0a => continue,
                    TILDE => {
                        p.units.push(c as u16);
                        self.is_empty_segment = false;
                        continue;
                    }
                    OPEN_BRACE | CLOSE_BRACE => {
                        self.is_state_dbcs = c as u8 == OPEN_BRACE;
                        if self.is_empty_segment {
                            // U_ILLEGAL_ESCAPE_SEQUENCE, `toUBytes` `~` and
                            // the brace
                            self.is_empty_segment = false;
                            self.len = 2;
                            return Step::Error;
                        }
                        self.is_empty_segment = true;
                        continue;
                    }
                    _ => {
                        self.is_empty_segment = false;
                        let could_start = if self.is_state_dbcs {
                            (0x21..=0x7e).contains(&c)
                        } else {
                            c <= 0x7f
                        };
                        if could_start {
                            // the byte is read again
                            self.len = 1;
                            *s -= 1;
                        } else {
                            self.len = 2;
                        }
                        return Step::Error;
                    }
                }
            } else if self.is_state_dbcs {
                if self.status == 0 {
                    // lead byte
                    if c as u8 == TILDE {
                        self.tilde = true;
                    } else {
                        self.status = c | 0x100;
                        self.is_empty_segment = false;
                    }
                    continue;
                }
                // trail byte
                let lead = self.status & 0xff;
                let lead_ok = (lead as u8).wrapping_sub(0x21) <= 0x7d - 0x21;
                let trail_ok = (c as u8).wrapping_sub(0x21) <= 0x7e - 0x21;
                if lead_ok && trail_ok {
                    let pair = [(lead + 0x80) as u8, (c + 0x80) as u8];
                    target = crate::ucnv_mbcs::simple_get_next(self.gbk, &pair);
                    c |= lead << 8;
                } else if trail_ok {
                    // a single illegal byte; the trail byte is read again
                    *s -= 1;
                    c = lead;
                    target = 0xffff;
                } else {
                    // a pair of illegal bytes
                    c |= 0x10000 | (lead << 8);
                    target = 0xffff;
                }
                self.status = 0;
            } else if c as u8 == TILDE {
                self.tilde = true;
                continue;
            } else if c <= 0x7f {
                target = c;
                self.is_empty_segment = false;
            } else {
                target = 0xffff;
                self.is_empty_segment = false;
            }
            if target < 0xfffe {
                // `*(myTarget++)=(char16_t)targetUniChar`
                p.units.push(target as u16);
            } else {
                // U_INVALID_CHAR_FOUND or U_ILLEGAL_CHAR_FOUND
                self.len = if c > 0xff { 2 } else { 1 };
                return Step::Error;
            }
        }
        Step::Ok
    }
}

/// HZ to Unicode, GB 2312 through `gbk`.
pub(crate) fn hz_to_u(gbk: &Table, src: &[u8], p: &mut Pivot) {
    let mut cnv = Hz {
        gbk,
        status: 0,
        tilde: false,
        is_state_dbcs: false,
        is_empty_segment: false,
        len: 0,
    };
    to_unicode_with_callback(&mut cnv, src, p);
}
