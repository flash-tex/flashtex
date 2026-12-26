//! ICU 78.2's SCSU converter to Unicode, for `crate::ucnv` (issue #2382):
//! ucnvscsu.cpp's `_SCSUReset` and `_SCSUToUnicode` (the variant without
//! offsets, which `_toUnicodeWithCallback` calls), driven by
//! [`crate::ucnv::to_unicode_with_callback`]. Its fast paths are folded
//! into the state machine they shortcut. SCSU's static data have no
//! `subChar1`, so every error is one U+FFFD.
//!
//! As in ICU, a reserved window offset after `SDn`/`UDn` (0 or
//! 0xa8..0xf8) ends the call without an error: the bytes stay in
//! `toUBytes`, the state stays `defineOne`, and the next byte defines the
//! window, or the line's end makes it a truncated sequence.

use crate::ucnv::{to_unicode_with_callback, Pivot, Stateful, Step};

// SCSU command bytes
const SQ0: u8 = 0x01;
const SQ7: u8 = 0x08;
const SDX: u8 = 0x0b;
const SQU: u8 = 0x0e;
const SCU: u8 = 0x0f;
const SC0: u8 = 0x10;
const SC7: u8 = 0x17;
const SD0: u8 = 0x18;
const UC0: u8 = 0xe0;
const UC7: u8 = 0xe7;
const UD0: u8 = 0xe8;
const UD7: u8 = 0xef;
const UQU: u8 = 0xf0;
const UDX: u8 = 0xf1;
const URS: u8 = 0xf2;

const GAP_THRESHOLD: u8 = 0x68;
const GAP_OFFSET: u32 = 0xac00;
const RESERVED_START: u8 = 0xa8;
const FIXED_THRESHOLD: u8 = 0xf9;

/// `staticOffsets`.
const STATIC_OFFSETS: [u32; 8] = [
    0x0000, 0x0080, 0x0100, 0x0300, 0x2000, 0x2080, 0x2100, 0x3000,
];

/// `initialDynamicOffsets`.
const INITIAL_DYNAMIC_OFFSETS: [u32; 8] = [
    0x0080, 0x00c0, 0x0400, 0x0600, 0x0900, 0x3040, 0x30a0, 0xff00,
];

/// `fixedOffsets`, for window offset bytes 0xf9..0xff.
const FIXED_OFFSETS: [u32; 7] = [0x00c0, 0x0250, 0x0370, 0x0530, 0x3040, 0x30a0, 0xff60];

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    ReadCommand,
    QuotePairOne,
    QuotePairTwo,
    QuoteOne,
    DefinePairOne,
    DefinePairTwo,
    DefineOne,
}

/// `SCSUData`'s to-Unicode half as `_SCSUReset` leaves it.
struct Scsu {
    dynamic_offsets: [u32; 8],
    single_byte_mode: bool,
    state: State,
    quote_window: usize,
    dynamic_window: usize,
    byte_one: u8,
    /// `toULength`.
    len: usize,
}

impl Scsu {
    fn new() -> Scsu {
        Scsu {
            dynamic_offsets: INITIAL_DYNAMIC_OFFSETS,
            single_byte_mode: true,
            state: State::ReadCommand,
            quote_window: 0,
            dynamic_window: 0,
            byte_one: 0,
            len: 0,
        }
    }

    /// The byte `b` (0x80..0xff) from dynamic window `w`.
    fn push_window_char(&self, w: usize, b: u8, p: &mut Pivot) {
        p.push(self.dynamic_offsets[w] + (b & 0x7f) as u32);
    }

    /// One byte in single-byte mode; `Some` ends the call.
    fn single(&mut self, b: u8, p: &mut Pivot) -> Option<Step> {
        match self.state {
            State::ReadCommand => {
                if b >= 0x20 {
                    if b <= 0x7f {
                        // US-ASCII graphic character or DEL
                        p.units.push(b as u16);
                    } else {
                        self.push_window_char(self.dynamic_window, b, p);
                    }
                    return None;
                }
                if matches!(b, 0x00 | 0x09 | 0x0a | 0x0d) {
                    p.units.push(b as u16);
                    return None;
                } else if SC0 <= b {
                    if b <= SC7 {
                        self.dynamic_window = (b - SC0) as usize;
                        return None;
                    }
                    self.dynamic_window = (b - SD0) as usize;
                    self.state = State::DefineOne;
                } else if (SQ0..=SQ7).contains(&b) {
                    self.quote_window = (b - SQ0) as usize;
                    self.state = State::QuoteOne;
                } else if b == SDX {
                    self.state = State::DefinePairOne;
                } else if b == SQU {
                    self.state = State::QuotePairOne;
                } else if b == SCU {
                    self.single_byte_mode = false;
                    return None;
                } else {
                    // Srs: callback(illegal)
                    self.len = 1;
                    return Some(Step::Error);
                }
                // the first byte of a multi-byte sequence in toUBytes[]
                self.len = 1;
            }
            State::QuotePairOne => {
                self.byte_one = b;
                self.len = 2;
                self.state = State::QuotePairTwo;
            }
            State::QuotePairTwo => {
                p.units.push(((self.byte_one as u16) << 8) | b as u16);
                self.state = State::ReadCommand;
            }
            State::QuoteOne => {
                if b < 0x80 {
                    // all static offsets are in the BMP
                    p.units
                        .push((STATIC_OFFSETS[self.quote_window] + b as u32) as u16);
                } else {
                    self.push_window_char(self.quote_window, b, p);
                }
                self.state = State::ReadCommand;
            }
            State::DefinePairOne => {
                self.dynamic_window = ((b >> 5) & 7) as usize;
                self.byte_one = b & 0x1f;
                self.len = 2;
                self.state = State::DefinePairTwo;
            }
            State::DefinePairTwo => {
                self.dynamic_offsets[self.dynamic_window] =
                    0x10000 + ((self.byte_one as u32) << 15 | (b as u32) << 7);
                self.state = State::ReadCommand;
            }
            State::DefineOne => {
                let w = self.dynamic_window;
                if b == 0 {
                    // reserved window offset value 0: ICU ends the call
                    // here without setting an error
                    self.len = 2;
                    return Some(Step::Ok);
                } else if b < GAP_THRESHOLD {
                    self.dynamic_offsets[w] = (b as u32) << 7;
                } else if b.wrapping_sub(GAP_THRESHOLD) < RESERVED_START - GAP_THRESHOLD {
                    self.dynamic_offsets[w] = ((b as u32) << 7) + GAP_OFFSET;
                } else if b >= FIXED_THRESHOLD {
                    self.dynamic_offsets[w] = FIXED_OFFSETS[(b - FIXED_THRESHOLD) as usize];
                } else {
                    // reserved window offset values 0xa8..0xf8, likewise
                    self.len = 2;
                    return Some(Step::Ok);
                }
                self.state = State::ReadCommand;
            }
        }
        None
    }

    /// One byte in Unicode mode; `Some` ends the call.
    fn unicode(&mut self, b: u8, p: &mut Pivot) -> Option<Step> {
        match self.state {
            State::ReadCommand => {
                if b.wrapping_sub(UC0) > URS - UC0 {
                    self.byte_one = b;
                    self.len = 1;
                    self.state = State::QuotePairTwo;
                } else if b <= UC7 {
                    self.dynamic_window = (b - UC0) as usize;
                    self.single_byte_mode = true;
                } else if b <= UD7 {
                    self.dynamic_window = (b - UD0) as usize;
                    self.single_byte_mode = true;
                    self.len = 1;
                    self.state = State::DefineOne;
                } else if b == UDX {
                    self.single_byte_mode = true;
                    self.len = 1;
                    self.state = State::DefinePairOne;
                } else if b == UQU {
                    self.len = 1;
                    self.state = State::QuotePairOne;
                } else {
                    // Urs: callback(illegal)
                    self.len = 1;
                    return Some(Step::Error);
                }
            }
            State::QuotePairOne => {
                self.byte_one = b;
                self.len = 2;
                self.state = State::QuotePairTwo;
            }
            State::QuotePairTwo => {
                p.units.push(((self.byte_one as u16) << 8) | b as u16);
                self.state = State::ReadCommand;
            }
            // only single-byte mode enters the other states
            _ => {}
        }
        None
    }
}

impl Stateful for Scsu {
    fn to_u_length(&mut self) -> &mut usize {
        &mut self.len
    }

    fn step(&mut self, src: &[u8], s: &mut usize, p: &mut Pivot) -> Step {
        let mut result = Step::Ok;
        while *s < src.len() {
            let b = src[*s];
            *s += 1;
            let end = if self.single_byte_mode {
                self.single(b, p)
            } else {
                self.unicode(b, p)
            };
            if let Some(r) = end {
                result = r;
                break;
            }
        }
        // endloop
        if result == Step::Error {
            // reset to deal with the next character
            self.state = State::ReadCommand;
        } else if self.state == State::ReadCommand {
            // not in a multi-byte sequence
            self.len = 0;
        }
        result
    }
}

/// A line through ICU's SCSU converter.
pub(crate) fn scsu_to_u(src: &[u8], p: &mut Pivot) {
    to_unicode_with_callback(&mut Scsu::new(), src, p);
}
