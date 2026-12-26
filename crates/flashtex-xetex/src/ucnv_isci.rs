//! ICU 78.2's ISCII converters to Unicode, for `crate::ucnv` (issue
//! #2382): ucnvisci.cpp's `_ISCIIOpen`, `_ISCIIReset` and
//! `UConverter_toUnicode_ISCII_OFFSETS_LOGIC`, driven by
//! [`crate::ucnv::to_unicode_with_callback`]. ISCII's static data have no
//! `subChar1`, so every error is one U+FFFD.
//!
//! The converter's `resetToDefaultToUnicode` survives `_ISCIIReset`'s
//! to-Unicode reset, but only a LF or CR byte sets it, and XeTeX's
//! `input_line` never passes those to the converter, so each line starts
//! from the reset state here.

use crate::ucnv::{to_unicode_with_callback, Pivot, Stateful, Step};

/// `nuktaSpecialCases`.
const NUKTA_SPECIAL: [(u8, u16); 15] = [
    (0xa6, 0x090c),
    (0xea, 0x093d),
    (0xdf, 0x0944),
    (0xa1, 0x0950),
    (0xb3, 0x0958),
    (0xb4, 0x0959),
    (0xb5, 0x095a),
    (0xba, 0x095b),
    (0xbf, 0x095c),
    (0xc0, 0x095d),
    (0xc9, 0x095e),
    (0xaa, 0x0960),
    (0xa7, 0x0961),
    (0xdb, 0x0962),
    (0xdc, 0x0963),
];

/// `vowelSignESpecialCases`.
const VOWEL_SIGN_E_SPECIAL: [(u8, u16); 1] = [(0xa4, 0x0904)];

const ZWNJ: u32 = 0x200c;
const ZWJ: u32 = 0x200d;
const MISSING: u32 = 0xffff; // missingCharMarker
const ATR: u16 = 0xef;
const EXT: u16 = 0xf0;
const DANDA: u32 = 0x0964;
const DOUBLE_DANDA: u32 = 0x0965;
const ISCII_NUKTA: u8 = 0xe9;
const ISCII_HALANT: u8 = 0xe8;
const ISCII_DANDA: u8 = 0xea;
const ISCII_INV: u8 = 0xd9;
const ISCII_VOWEL_SIGN_E: u8 = 0xe0;
const VOCALLIC_RR: u32 = 0x0931;
const ASCII_END: u32 = 0xa0;
const NO_CHAR_MARKER: u16 = 0xfffe;
const DELTA: u16 = 0x80;
const TELUGU_DELTA: u16 = DELTA * 6;
const DEV_ABBR_SIGN: u32 = 0x0970;
const DEV_ANUDATTA: u32 = 0x0952;
const EXT_RANGE_BEGIN: u8 = 0xa1;
const EXT_RANGE_END: u8 = 0xee;
const PNJ_DELTA: u16 = 0x0100;
const PNJ_BINDI: u32 = 0x0a02;
const PNJ_TIPPI: u32 = 0x0a70;
const PNJ_SIGN_VIRAMA: u32 = 0x0a4d;
const PNJ_ADHAK: u32 = 0x0a71;
const PNJ_HA: u32 = 0x0a39;
const PNJ_RRA: u32 = 0x0a5c;
/// `ISCIILang`'s DEF, DEV and PNJ.
const DEF: u8 = 0x40;
const DEV: u8 = 0x42;
const PNJ: u8 = 0x4b;

/// `lookupInitialData`: (uniLang, maskEnum) for versions 0..8.
const INITIAL: [(u16, u8); 9] = [
    (0, 0x80),
    (1, 0x08),
    (2, 0x40),
    (3, 0x20),
    (4, 0x10),
    (5, 0x01),
    (6, 0x04),
    (7, 0x04),
    (8, 0x02),
];

/// `lookupTable`: (uniLang, mask) for the ATR script codes 0x40..0x4b by
/// their low nibble.
const LOOKUP: [(u16, u8); 12] = [
    (0, 0),
    (0, 0),
    (0, 0x80),
    (1, 0x08),
    (5, 0x01),
    (6, 0x04),
    (1, 0x08),
    (4, 0x10),
    (7, 0x04),
    (8, 0x02),
    (3, 0x20),
    (2, 0x40),
];

/// `pnjMap` for U+0A00..U+0A4F: bit 0 a Gurmukhi consonant, bit 1 bindi
/// or tippi.
const PNJ_MAP: [u8; 80] = [
    0, 0, 0, 0, 0, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, //
    0, 0, 0, 0, 0, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, //
    3, 3, 3, 3, 3, 3, 3, 3, 3, 0, 3, 3, 3, 3, 3, 3, //
    3, 0, 0, 0, 0, 3, 3, 0, 3, 3, 0, 0, 0, 0, 0, 2, //
    0, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

fn is_pnj_consonant(c: u32) -> bool {
    (0xa00..0xa50).contains(&c) && PNJ_MAP[(c - 0xa00) as usize] & 1 != 0
}

fn is_pnj_bindi_tippi(c: u32) -> bool {
    (0xa00..0xa50).contains(&c) && PNJ_MAP[(c - 0xa00) as usize] >> 1 != 0
}

/// `validityTable` (ucnvisci.cpp).
const VALIDITY: [u8; 128] = [
    0x00, 0xf8, 0xff, 0xff, 0x80, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xbe, 0x9e, 0xa0, 0x87, 0xff,
    0xff, 0xa0, 0x87, 0xff, 0xff, 0xff, 0xfe, 0xfe, 0xfe, 0xff, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xff,
    0xfe, 0xfe, 0xfe, 0xff, 0xff, 0xfe, 0xfe, 0xfe, 0xff, 0x81, 0xff, 0xfe, 0xfe, 0xfe, 0xff, 0xff,
    0xff, 0x83, 0xff, 0xf7, 0x83, 0xf7, 0xfe, 0xbf, 0xff, 0xff, 0x00, 0x00, 0xd8, 0x80, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xbe, 0xac, 0xa0, 0x87, 0xff, 0xff, 0xa0, 0x87, 0xff, 0xff, 0xff, 0x00, 0x00,
    0xa0, 0x80, 0x80, 0x80, 0x80, 0x04, 0x14, 0x1a, 0x80, 0xc0, 0xc0, 0xc0, 0xc8, 0x98, 0xc0, 0x98,
    0xbe, 0x9e, 0x88, 0x88, 0x80, 0x80, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// `toUnicodeTable` (ucnvisci.cpp).
const TO_UNICODE: [u16; 256] = [
    0x0000, 0x0001, 0x0002, 0x0003, 0x0004, 0x0005, 0x0006, 0x0007, 0x0008, 0x0009, 0x000a, 0x000b,
    0x000c, 0x000d, 0x000e, 0x000f, 0x0010, 0x0011, 0x0012, 0x0013, 0x0014, 0x0015, 0x0016, 0x0017,
    0x0018, 0x0019, 0x001a, 0x001b, 0x001c, 0x001d, 0x001e, 0x001f, 0x0020, 0x0021, 0x0022, 0x0023,
    0x0024, 0x0025, 0x0026, 0x0027, 0x0028, 0x0029, 0x002a, 0x002b, 0x002c, 0x002d, 0x002e, 0x002f,
    0x0030, 0x0031, 0x0032, 0x0033, 0x0034, 0x0035, 0x0036, 0x0037, 0x0038, 0x0039, 0x003a, 0x003b,
    0x003c, 0x003d, 0x003e, 0x003f, 0x0040, 0x0041, 0x0042, 0x0043, 0x0044, 0x0045, 0x0046, 0x0047,
    0x0048, 0x0049, 0x004a, 0x004b, 0x004c, 0x004d, 0x004e, 0x004f, 0x0050, 0x0051, 0x0052, 0x0053,
    0x0054, 0x0055, 0x0056, 0x0057, 0x0058, 0x0059, 0x005a, 0x005b, 0x005c, 0x005d, 0x005e, 0x005f,
    0x0060, 0x0061, 0x0062, 0x0063, 0x0064, 0x0065, 0x0066, 0x0067, 0x0068, 0x0069, 0x006a, 0x006b,
    0x006c, 0x006d, 0x006e, 0x006f, 0x0070, 0x0071, 0x0072, 0x0073, 0x0074, 0x0075, 0x0076, 0x0077,
    0x0078, 0x0079, 0x007a, 0x007b, 0x007c, 0x007d, 0x007e, 0x007f, 0x0080, 0x0081, 0x0082, 0x0083,
    0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008a, 0x008b, 0x008c, 0x008d, 0x008e, 0x008f,
    0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097, 0x0098, 0x0099, 0x009a, 0x009b,
    0x009c, 0x009d, 0x009e, 0x009f, 0x00a0, 0x0901, 0x0902, 0x0903, 0x0905, 0x0906, 0x0907, 0x0908,
    0x0909, 0x090a, 0x090b, 0x090e, 0x090f, 0x0910, 0x090d, 0x0912, 0x0913, 0x0914, 0x0911, 0x0915,
    0x0916, 0x0917, 0x0918, 0x0919, 0x091a, 0x091b, 0x091c, 0x091d, 0x091e, 0x091f, 0x0920, 0x0921,
    0x0922, 0x0923, 0x0924, 0x0925, 0x0926, 0x0927, 0x0928, 0x0929, 0x092a, 0x092b, 0x092c, 0x092d,
    0x092e, 0x092f, 0x095f, 0x0930, 0x0931, 0x0932, 0x0933, 0x0934, 0x0935, 0x0936, 0x0937, 0x0938,
    0x0939, 0x200d, 0x093e, 0x093f, 0x0940, 0x0941, 0x0942, 0x0943, 0x0946, 0x0947, 0x0948, 0x0945,
    0x094a, 0x094b, 0x094c, 0x0949, 0x094d, 0x093c, 0x0964, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
    0xffff, 0x0966, 0x0967, 0x0968, 0x0969, 0x096a, 0x096b, 0x096c, 0x096d, 0x096e, 0x096f, 0xffff,
    0xffff, 0xffff, 0xffff, 0xffff,
];

/// `_ISCIIOpen`'s check: versions 0..8 open, others fail
/// (`U_ILLEGAL_ARGUMENT_ERROR`).
pub(crate) fn version_opens(version: u32) -> bool {
    version < 9
}

/// `UConverterDataISCII`'s to-Unicode half and the converter's
/// `toUnicodeStatus` and `toULength`, as `_ISCIIReset` leaves them.
struct Iscii {
    context_char: u16,
    to_unicode_status: u32,
    def_delta: u16,
    current_delta: u16,
    current_mask: u8,
    def_mask: u8,
    reset_to_default: bool,
    prev_to_unicode_status: u32,
    len: usize,
}

impl Iscii {
    fn new(version: u32) -> Iscii {
        let (lang, mask) = INITIAL[version as usize];
        Iscii {
            context_char: NO_CHAR_MARKER,
            to_unicode_status: MISSING,
            def_delta: lang * DELTA,
            current_delta: lang * DELTA,
            current_mask: mask,
            def_mask: mask,
            reset_to_default: false,
            prev_to_unicode_status: 0,
            len: 0,
        }
    }

    /// `GET_MAPPING`.
    fn mapping(&self, c: u8) -> u32 {
        let t = TO_UNICODE[c as usize] as u32;
        if c as u32 > ASCII_END && VALIDITY[(t & 0x7f) as usize] & self.current_mask == 0 {
            // Vocallic RR is assigned in ISCII Telugu and Unicode
            if self.current_delta != TELUGU_DELTA || t != VOCALLIC_RR {
                return MISSING;
            }
        }
        t
    }

    /// Writes `prevToUnicodeStatus`, if any, as the routine does before
    /// most writes (delayed for Gurmukhi consonant clusters).
    fn flush_prev(&mut self, p: &mut Pivot) {
        if self.prev_to_unicode_status != 0 {
            write(p, self.prev_to_unicode_status, 0);
            self.prev_to_unicode_status = 0;
        }
    }

    /// The loop of `UConverter_toUnicode_ISCII_OFFSETS_LOGIC`: `Err` for
    /// an error, with `toUBytes` set.
    fn run(&mut self, src: &[u8], s: &mut usize, p: &mut Pivot) -> Result<(), ()> {
        while *s < src.len() {
            let c = src[*s];
            *s += 1;
            let mut t: u32;

            // the post-context
            if self.context_char == ATR {
                // the script named by c
                if PNJ.wrapping_sub(c) <= PNJ - DEV {
                    let (lang, mask) = LOOKUP[(c & 0x0f) as usize];
                    self.current_delta = lang * DELTA;
                    self.current_mask = mask;
                } else if c == DEF {
                    self.current_delta = self.def_delta;
                    self.current_mask = self.def_mask;
                } else if !(0x21..=0x3f).contains(&c) {
                    // not a display code: U_ILLEGAL_CHAR_FOUND
                    self.context_char = NO_CHAR_MARKER;
                    self.len = 1;
                    return Err(());
                }
                self.context_char = NO_CHAR_MARKER;
                continue;
            } else if self.context_char == EXT {
                if EXT_RANGE_END.wrapping_sub(c) <= EXT_RANGE_END - EXT_RANGE_BEGIN {
                    // only Anudatta and the Devanagari abbreviation sign
                    if c == 0xbf || c == 0xb8 {
                        t = if c == 0xbf {
                            DEV_ABBR_SIGN
                        } else {
                            DEV_ANUDATTA
                        };
                        if VALIDITY[(t as u8) as usize] & self.current_mask != 0 {
                            self.context_char = NO_CHAR_MARKER;
                            self.flush_prev(p);
                            write(p, t, self.current_delta);
                            continue;
                        }
                    }
                    // unassigned (U_INVALID_CHAR_FOUND); the context stays
                } else {
                    // only 0xA1..0xEE are legal after EXT
                    self.context_char = NO_CHAR_MARKER;
                }
                self.len = 1;
                return Err(());
            } else if self.context_char == ISCII_INV as u16 {
                t = if c == ISCII_HALANT { 0x20 } else { ZWJ };
                self.flush_prev(p);
                write(p, t, self.current_delta);
                self.context_char = NO_CHAR_MARKER;
            }

            // the pre-context
            match c {
                ISCII_INV | 0xf0 | 0xef => {
                    self.context_char = c as u16;
                    if self.to_unicode_status != MISSING {
                        self.flush_prev(p);
                        write(p, self.to_unicode_status, self.current_delta);
                        self.to_unicode_status = MISSING;
                    }
                    continue;
                }
                ISCII_DANDA => {
                    if self.context_char == ISCII_DANDA as u16 {
                        t = DOUBLE_DANDA;
                        self.context_char = NO_CHAR_MARKER;
                        self.to_unicode_status = MISSING;
                    } else {
                        t = self.mapping(c);
                        self.context_char = c as u16;
                    }
                }
                ISCII_HALANT => {
                    if self.context_char == ISCII_HALANT as u16 {
                        // an explicit halant
                        t = ZWNJ;
                        self.context_char = NO_CHAR_MARKER;
                    } else {
                        t = self.mapping(c);
                        self.context_char = c as u16;
                    }
                }
                0x0a | 0x0d => {
                    self.reset_to_default = true;
                    t = self.mapping(c);
                    self.context_char = c as u16;
                }
                ISCII_VOWEL_SIGN_E => {
                    let special = VOWEL_SIGN_E_SPECIAL
                        .iter()
                        .find(|&&(b, _)| b == self.context_char as u8)
                        .map(|&(_, u)| u as u32);
                    match special {
                        Some(u) if VALIDITY[(u as u8) as usize] & self.current_mask != 0 => {
                            t = u;
                            self.context_char = NO_CHAR_MARKER;
                            self.to_unicode_status = MISSING;
                        }
                        _ => {
                            t = self.mapping(c);
                            self.context_char = c as u16;
                        }
                    }
                }
                ISCII_NUKTA => {
                    if self.context_char == ISCII_HALANT as u16 {
                        // a soft halant
                        t = ZWJ;
                        self.context_char = NO_CHAR_MARKER;
                    } else if self.current_delta == PNJ_DELTA && self.context_char == 0xc0 {
                        // Gurmukhi 0xc0 0xe9 is U+0A5C U+0A4D U+0A39
                        self.flush_prev(p);
                        write(p, PNJ_RRA, 0);
                        write(p, PNJ_SIGN_VIRAMA, 0);
                        write(p, PNJ_HA, 0);
                        self.to_unicode_status = MISSING;
                        self.context_char = NO_CHAR_MARKER;
                        continue;
                    } else {
                        let special = NUKTA_SPECIAL
                            .iter()
                            .find(|&&(b, _)| b == self.context_char as u8)
                            .map(|&(_, u)| u as u32);
                        match special {
                            Some(u) if VALIDITY[(u as u8) as usize] & self.current_mask != 0 => {
                                t = u;
                                self.context_char = NO_CHAR_MARKER;
                                self.to_unicode_status = MISSING;
                                if self.current_delta == PNJ_DELTA {
                                    self.flush_prev(p);
                                    write(p, t, self.current_delta);
                                    continue;
                                }
                            }
                            _ => {
                                t = self.mapping(c);
                                self.context_char = c as u16;
                            }
                        }
                    }
                }
                _ => {
                    t = self.mapping(c);
                    self.context_char = c as u16;
                }
            }

            if self.to_unicode_status != MISSING {
                let status = self.to_unicode_status;
                let prev = self.prev_to_unicode_status;
                let pnj = self.current_delta == PNJ_DELTA;
                if pnj
                    && prev != 0
                    && is_pnj_consonant(prev)
                    && status + PNJ_DELTA as u32 == PNJ_SIGN_VIRAMA
                    && t + PNJ_DELTA as u32 == prev
                {
                    // the cluster C + HALANT + C is ADHAK + C
                    write(p, PNJ_ADHAK, 0);
                    write(p, prev, 0);
                    self.prev_to_unicode_status = 0;
                    self.to_unicode_status = MISSING;
                    continue;
                }
                self.flush_prev(p);
                if pnj
                    && t + PNJ_DELTA as u32 == PNJ_BINDI
                    && is_pnj_bindi_tippi(status + PNJ_DELTA as u32)
                {
                    // bindi after a vowel sign that takes tippi
                    t = PNJ_TIPPI - PNJ_DELTA as u32;
                    write(p, status, PNJ_DELTA);
                } else if pnj
                    && t + PNJ_DELTA as u32 == PNJ_SIGN_VIRAMA
                    && is_pnj_consonant(status + PNJ_DELTA as u32)
                {
                    // kept for a consonant cluster
                    self.prev_to_unicode_status = status + PNJ_DELTA as u32;
                } else {
                    write(p, status, self.current_delta);
                }
                self.to_unicode_status = MISSING;
            }

            if t != MISSING {
                // kept for a delayed write
                self.to_unicode_status = t & 0xffff;
                if self.reset_to_default {
                    self.current_delta = self.def_delta;
                    self.current_mask = self.def_mask;
                    self.reset_to_default = false;
                }
            } else {
                // U_INVALID_CHAR_FOUND
                self.len = 1;
                return Err(());
            }
        }
        Ok(())
    }
}

/// `WRITE_TO_TARGET_TO_U`: `c`, moved into the current Indic block.
fn write(p: &mut Pivot, mut c: u32, delta: u16) {
    if c > ASCII_END && c != ZWJ && c != ZWNJ && c != DANDA && c != DOUBLE_DANDA {
        c += delta as u32;
    }
    p.units.push(c as u16);
}

impl Stateful for Iscii {
    fn to_u_length(&mut self) -> &mut usize {
        &mut self.len
    }

    fn step(&mut self, src: &[u8], s: &mut usize, p: &mut Pivot) -> Step {
        if self.run(src, s, p).is_err() {
            return Step::Error;
        }
        // the end of the input, with `flush`
        if self.context_char == ATR
            || self.context_char == EXT
            || self.context_char == ISCII_INV as u16
        {
            // a truncated sequence; the context is cleared against looping
            self.len = 1;
            self.context_char = NO_CHAR_MARKER;
        } else {
            self.len = 0;
        }
        if self.to_unicode_status != MISSING {
            // a remaining target character
            write(p, self.to_unicode_status, self.current_delta);
            self.to_unicode_status = MISSING;
        }
        Step::Ok
    }
}

/// A line through ICU's ISCII converter of `version` (0..8).
pub(crate) fn iscii_to_u(version: u32, src: &[u8], p: &mut Pivot) {
    to_unicode_with_callback(&mut Iscii::new(version), src, p);
}
