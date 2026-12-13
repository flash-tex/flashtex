//! ICU's ISO-2022 converters for `\XeTeXinputencoding` (ISO-2022-JP and
//! its versions 1 to 4, ISO-2022-KR, ISO-2022-CN and its versions 1 and 2):
//! the toUnicode functions of ICU's `ucnv2022.cpp` as TeX Live 2026's xetex
//! (ICU 78.2) runs them.
//!
//! These converters keep state (the designated character sets, the shift)
//! from one byte to the next, and XeTeX_ext.c's `input_line` converts each
//! line with `ucnv_toAlgorithmic`, which resets the converter first: so a
//! line is read on its own, from the initial state (ASCII, no designations).
//!
//! The double-byte sets are read through other ICU converters, as ICU does:
//! JIS X 0208 through Shift_JIS, the KS X 1001 of ISO-2022-JP-2 through
//! windows-949, ISO-2022-KR through cp949 (`ibm-949`), and JIS X 0212,
//! GB 2312, CNS 11643 planes 1 and 2 and ISO-IR-165 through the tables
//! `icu_mbcs/gen.py` read from ICU 78 itself (planes 3 to 7 of CNS 11643
//! have no mappings in ICU's `cns-11643-1992`). Every error reads as U+FFFD
//! (these converters have no `<subchar1>`).
//!
//! Measured 2026-12-12: 3,000 random lines (escape sequences, shifts,
//! printable and high bytes) read the same in TeX Live 2026's xetex as in
//! ICU 78.3 (Homebrew's, through `icu_mbcs/icuconv.c`) for ISO-2022-JP,
//! -JP-2, JIS8, -KR, -CN and -CN-EXT; this decoder reads 300,000 such lines
//! for each converter here, and every pair of bytes after each designation,
//! as that ICU does.

use crate::icu_mbcs::{self, Mbcs};

/// An ISO-2022 converter: `ISO_2022,locale=..,version=..`. Its tables are
/// decoded at compile time, so the converters are `const`s: the crate keeps
/// no process-wide state (tests/no_process_state.rs).
#[derive(Debug, PartialEq, Eq)]
pub struct Iso2022 {
    locale: Locale,
    version: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Locale {
    Ja,
    Ko,
    Zh,
}

pub const ISO_2022_JP: Iso2022 = Iso2022::new(Locale::Ja, 0);
pub const ISO_2022_JP_1: Iso2022 = Iso2022::new(Locale::Ja, 1);
pub const ISO_2022_JP_2: Iso2022 = Iso2022::new(Locale::Ja, 2);
/// JIS7.
pub const ISO_2022_JP_3: Iso2022 = Iso2022::new(Locale::Ja, 3);
/// JIS8.
pub const ISO_2022_JP_4: Iso2022 = Iso2022::new(Locale::Ja, 4);
pub const ISO_2022_KR: Iso2022 = Iso2022::new(Locale::Ko, 0);
pub const ISO_2022_CN: Iso2022 = Iso2022::new(Locale::Zh, 0);
/// ISO-2022-CN-EXT.
pub const ISO_2022_CN_1: Iso2022 = Iso2022::new(Locale::Zh, 1);
/// ISO-2022-CN-CNS (as version 1 when reading).
pub const ISO_2022_CN_2: Iso2022 = Iso2022::new(Locale::Zh, 2);

/// `_ISO2022Open`: the converter for a `locale=` and `version=` option
/// (the locale as ICU compares it: `ja`/`jp`, `ko`/`kr` or `zh`/`cn`, alone
/// or before a `_`). None where ICU fails to open one, and for
/// `ISO_2022,locale=ko,version=1` (`ibm-25546`), which is not here.
pub fn open(locale: &[u8], version: u32) -> Option<&'static Iso2022> {
    let l = |k: usize| locale.get(k).copied().unwrap_or(0);
    let tail = l(2) == b'_' || l(2) == 0;
    let all: &[&'static Iso2022] = match (l(0), l(1)) {
        (b'j', b'a' | b'p') if tail => &[
            &ISO_2022_JP,
            &ISO_2022_JP_1,
            &ISO_2022_JP_2,
            &ISO_2022_JP_3,
            &ISO_2022_JP_4,
        ],
        (b'k', b'o' | b'r') if tail => &[&ISO_2022_KR],
        (b'z', b'h') | (b'c', b'n') if tail => &[&ISO_2022_CN, &ISO_2022_CN_1, &ISO_2022_CN_2],
        _ => return None,
    };
    all.get(version as usize).copied()
}

// ucnv2022.cpp's StateEnum.
const ASCII: i8 = 0;
const ISO8859_1: i8 = 1;
const ISO8859_7: i8 = 2;
const JISX201: i8 = 3;
const JISX208: i8 = 4;
const JISX212: i8 = 5;
const GB2312: i8 = 6;
const KSC5601: i8 = 7;
const HWKANA_7BIT: i8 = 8;
const GB2312_1: i8 = 1;
const ISO_IR_165: i8 = 2;
const CNS_11643_0: i8 = 0x20;
const SS2: i8 = 0x10;
const SS3: i8 = 0x11;
const INVALID: i8 = -1;

/// `jpCharsetMasks`: the sets each ISO-2022-JP version designates.
const JP_CHARSETS: [u16; 5] = {
    const fn m(cs: &[i8]) -> u16 {
        let mut r = 0;
        let mut k = 0;
        while k < cs.len() {
            r |= 1 << cs[k];
            k += 1;
        }
        r
    }
    const ALL: &[i8] = &[
        ASCII,
        JISX201,
        JISX208,
        HWKANA_7BIT,
        JISX212,
        GB2312,
        KSC5601,
        ISO8859_1,
        ISO8859_7,
    ];
    [
        m(&[ASCII, JISX201, JISX208, HWKANA_7BIT]),
        m(&[ASCII, JISX201, JISX208, HWKANA_7BIT, JISX212]),
        m(ALL),
        m(ALL),
        m(ALL),
    ]
};

/// What an escape sequence designates in ISO-2022-JP and ISO-2022-CN.
type Designates = Option<(i8, i8)>;

/// The escape sequences ICU knows (`escSeqStateTable_Key_2022`, the bytes
/// after ESC), and what they designate in ISO-2022-JP and ISO-2022-CN
/// (`nextStateToUnicodeJP`, `nextStateToUnicodeCN`); `None` is a prefix of
/// longer ones. ISO-2022-KR takes only `$)C`. The table's sequences after
/// `(B` are never reached: `(B` ends a sequence here.
const ESCAPES: &[(&[u8], Designates)] = &[
    (b"(", None),
    (b"$", None),
    (b"%", None),
    (b".", None),
    (b"N", Some((SS2, SS2))),
    (b"O", Some((INVALID, SS3))),
    (b"&", None),
    (b"(@", Some((INVALID, INVALID))),
    (b"(A", Some((INVALID, INVALID))),
    (b"(B", Some((ASCII, INVALID))),
    (b"(C", Some((INVALID, INVALID))),
    (b"(D", Some((INVALID, INVALID))),
    (b"(E", Some((INVALID, INVALID))),
    (b"(F", Some((INVALID, INVALID))),
    (b"(G", Some((INVALID, INVALID))),
    (b"(H", Some((JISX201, INVALID))),
    (b"(I", Some((HWKANA_7BIT, INVALID))),
    (b"(J", Some((JISX201, INVALID))),
    (b"(K", Some((INVALID, INVALID))),
    (b"(R", Some((INVALID, INVALID))),
    (b"$(", None),
    (b"$@", Some((JISX208, INVALID))),
    (b"$A", Some((GB2312, INVALID))),
    (b"$B", Some((JISX208, INVALID))),
    (b"$)", None),
    (b"$*", None),
    (b"$+", None),
    (b"%/", None),
    (b"%B", Some((INVALID, INVALID))),
    (b".A", Some((ISO8859_1, INVALID))),
    (b".F", Some((ISO8859_7, INVALID))),
    (b"&@", Some((JISX208, INVALID))),
    (b"$(@", Some((INVALID, INVALID))),
    (b"$(A", Some((INVALID, INVALID))),
    (b"$(B", Some((INVALID, INVALID))),
    (b"$(C", Some((KSC5601, INVALID))),
    (b"$(D", Some((JISX212, INVALID))),
    (b"$(E", Some((INVALID, INVALID))),
    (b"$(G", Some((INVALID, INVALID))),
    (b"$(H", Some((INVALID, INVALID))),
    (b"$(I", Some((INVALID, INVALID))),
    (b"$(J", Some((INVALID, INVALID))),
    (b"$(K", Some((INVALID, INVALID))),
    (b"$(L", Some((INVALID, INVALID))),
    (b"$(M", Some((INVALID, INVALID))),
    (b"$)A", Some((INVALID, GB2312_1))),
    (b"$)C", Some((INVALID, INVALID))),
    (b"$)E", Some((INVALID, ISO_IR_165))),
    (b"$)G", Some((INVALID, CNS_11643_0 + 1))),
    (b"$*H", Some((INVALID, CNS_11643_0 + 2))),
    (b"$+I", Some((INVALID, CNS_11643_0 + 3))),
    (b"$+J", Some((INVALID, CNS_11643_0 + 4))),
    (b"$+K", Some((INVALID, CNS_11643_0 + 5))),
    (b"$+L", Some((INVALID, CNS_11643_0 + 6))),
    (b"$+M", Some((INVALID, CNS_11643_0 + 7))),
    (b"%/@", Some((INVALID, INVALID))),
    (b"%/A", Some((INVALID, INVALID))),
    (b"%/C", Some((INVALID, INVALID))),
    (b"%/D", Some((INVALID, INVALID))),
    (b"%/E", Some((INVALID, INVALID))),
    (b"%/F", Some((INVALID, INVALID))),
];

/// ICU's ISO-8859-7 (`ISO8859_7`), bytes 0x80..0xFF.
const ISO_8859_7: &[u16; 128] = &[
    0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x0085, 0x0086, 0x0087, 0x0088, 0x0089, 0x008A, 0x008B,
    0x008C, 0x008D, 0x008E, 0x008F, 0x0090, 0x0091, 0x0092, 0x0093, 0x0094, 0x0095, 0x0096, 0x0097,
    0x0098, 0x0099, 0x009A, 0x009B, 0x009C, 0x009D, 0x009E, 0x009F, 0x00A0, 0x2018, 0x2019, 0x00A3,
    0x20AC, 0x20AF, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x037A, 0x00AB, 0x00AC, 0x00AD, 0xFFFD, 0x2015,
    0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x0384, 0x0385, 0x0386, 0x00B7, 0x0388, 0x0389, 0x038A, 0x00BB,
    0x038C, 0x00BD, 0x038E, 0x038F, 0x0390, 0x0391, 0x0392, 0x0393, 0x0394, 0x0395, 0x0396, 0x0397,
    0x0398, 0x0399, 0x039A, 0x039B, 0x039C, 0x039D, 0x039E, 0x039F, 0x03A0, 0x03A1, 0xFFFD, 0x03A3,
    0x03A4, 0x03A5, 0x03A6, 0x03A7, 0x03A8, 0x03A9, 0x03AA, 0x03AB, 0x03AC, 0x03AD, 0x03AE, 0x03AF,
    0x03B0, 0x03B1, 0x03B2, 0x03B3, 0x03B4, 0x03B5, 0x03B6, 0x03B7, 0x03B8, 0x03B9, 0x03BA, 0x03BB,
    0x03BC, 0x03BD, 0x03BE, 0x03BF, 0x03C0, 0x03C1, 0x03C2, 0x03C3, 0x03C4, 0x03C5, 0x03C6, 0x03C7,
    0x03C8, 0x03C9, 0x03CA, 0x03CB, 0x03CC, 0x03CD, 0x03CE, 0xFFFD,
];

/// A 94-by-94 set read from ICU (`gen.py`'s format, first bytes as
/// prefixes): pairs of bytes 0x21..0x7E to code points, U+FFFD unmapped.
/// Decoded at compile time; each set is a `&Set94` const, so the table is
/// one copy in read-only data.
struct Set94 {
    table: [u16; 94 * 94],
}

impl Set94 {
    const fn new(d: &[u8]) -> Set94 {
        let mut t = [0xFFFDu16; 94 * 94];
        let n = u16::from_le_bytes([d[0], d[1]]) as usize;
        let mut k = 2;
        let mut j = 0;
        while j < n {
            assert!(d[k] == 1, "one lead byte as the prefix");
            let (lead, lo, hi) = (d[k + 1] as usize, d[k + 2] as usize, d[k + 3] as usize);
            k += 4;
            let mut b = lo;
            while b <= hi {
                t[(lead - 0x21) * 94 + b - 0x21] = u16::from_le_bytes([d[k], d[k + 1]]);
                k += 2;
                b += 1;
            }
            j += 1;
        }
        assert!(k == d.len(), "the blocks cover the data");
        Set94 { table: t }
    }

    fn get(&self, lead: u8, trail: u8) -> u32 {
        self.table[(lead as usize - 0x21) * 94 + trail as usize - 0x21] as u32
    }
}

const JIS_X_0212: &Set94 = &Set94::new(include_bytes!("icu_mbcs/jis0212.bin"));
const GB_2312: &Set94 = &Set94::new(include_bytes!("icu_mbcs/gb2312.bin"));
const CNS_1: &Set94 = &Set94::new(include_bytes!("icu_mbcs/cns1.bin"));
const CNS_2: &Set94 = &Set94::new(include_bytes!("icu_mbcs/cns2.bin"));
const ISO_IR_165_SET: &Set94 = &Set94::new(include_bytes!("icu_mbcs/isoir165.bin"));

const ESC: u8 = 0x1B;
const SO: u8 = 0x0E;
const SI: u8 = 0x0F;
const FFFD: u32 = 0xFFFD;

/// `IS_2022_CONTROL`: SO, SI or ESC.
fn control(b: u8) -> bool {
    matches!(b, SO | SI | ESC)
}

/// An escape sequence at the start of `s` (ESC first).
enum Escape {
    /// The line ends inside it.
    Cut,
    /// No sequence: ICU reports the ESC alone and reads on after it.
    Illegal,
    /// `len` bytes, designating (in ISO-2022-JP, ISO-2022-CN) as the entry
    /// says; `$)C` gives `kr`.
    Seq {
        len: usize,
        jp: i8,
        cn: i8,
        kr: bool,
    },
}

/// `changeState_2022`'s reading of the sequence (`getKey_2022`).
fn escape(s: &[u8]) -> Escape {
    for len in 2.. {
        let Some(after) = s.get(1..len) else {
            return Escape::Cut;
        };
        match ESCAPES.iter().find(|(k, _)| *k == after) {
            None => return Escape::Illegal,
            Some((_, None)) => {}
            Some((_, Some((jp, cn)))) => {
                return Escape::Seq {
                    len,
                    jp: *jp,
                    cn: *cn,
                    kr: after == b"$)C",
                };
            }
        }
    }
    unreachable!()
}

/// `ucnv_MBCSSimpleGetNextUChar` on a converter of [`icu_mbcs`]: the one
/// character ICU reads from `bytes`, U+FFFD otherwise.
fn mbcs(m: &Mbcs, bytes: &[u8]) -> u32 {
    match icu_mbcs::decode(m, bytes)[..] {
        [c] => c,
        _ => FFFD,
    }
}

/// `_2022ToSJIS`: a JIS X 0208 pair (bytes 0x21..0x7E) as Shift_JIS.
fn to_sjis(c1: u8, c2: u8) -> [u8; 2] {
    let (mut c1, mut c2) = (c1, c2);
    if c1 & 1 != 0 {
        c1 += 1;
        c2 = if c2 <= 0x5F { c2 + 0x1F } else { c2 + 0x20 };
    } else {
        c2 += 0x7E;
    }
    c1 >>= 1;
    c1 = if c1 <= 0x2F { c1 + 0x70 } else { c1 + 0xB0 };
    [c1, c2]
}

/// `jisx201ToU`.
fn jisx201(b: u8) -> u32 {
    match b {
        0x5C => 0xA5,
        0x7E => 0x203E,
        b => b as u32,
    }
}

/// The ISO-2022 state of `ISO2022State`, and `isEmptySegment`.
#[derive(Default)]
struct State {
    cs: [i8; 4],
    g: usize,
    prev_g: usize,
    empty: bool,
}

impl Iso2022 {
    const fn new(locale: Locale, version: u8) -> Iso2022 {
        Iso2022 { locale, version }
    }

    /// A line's bytes (without its LF or CR) as the converter reads them,
    /// from its initial state.
    pub fn decode(&self, line: &[u8]) -> Vec<u32> {
        match self.locale {
            Locale::Ja => self.jp(line),
            Locale::Ko => kr(line),
            Locale::Zh => self.cn(line),
        }
    }

    /// `changeState_2022` for ISO-2022-JP: the bytes it takes (`Err` when
    /// the line ends inside the sequence) and whether ICU accepts it.
    fn jp_escape(&self, st: &mut State, s: &[u8]) -> Result<(usize, bool), ()> {
        Ok(match escape(s) {
            Escape::Cut => return Err(()),
            Escape::Illegal => (1, false),
            Escape::Seq { len, jp, .. } => match jp {
                INVALID => (len, false),
                SS2 if st.cs[2] != 0 => {
                    if st.g < 2 {
                        st.prev_g = st.g;
                    }
                    st.g = 2;
                    (len, true)
                }
                SS2 => (1, false),
                cs if JP_CHARSETS[self.version as usize] & (1 << cs) == 0 => (len, false),
                ISO8859_1 | ISO8859_7 => {
                    st.cs[2] = jp;
                    (len, true)
                }
                _ => {
                    st.cs[0] = jp;
                    (len, true)
                }
            },
        })
    }

    /// `UConverter_toUnicode_ISO_2022_JP_OFFSETS_LOGIC`.
    fn jp(&self, s: &[u8]) -> Vec<u32> {
        let mut out = Vec::new();
        let mut st = State::default();
        let mut i = 0;
        while i < s.len() {
            let b = s[i];
            i += 1;
            match b {
                SI | SO if self.version == 3 => {
                    if b == SI {
                        st.g = 0;
                    } else {
                        st.cs[1] = HWKANA_7BIT;
                        st.g = 1;
                    }
                    continue;
                }
                SI | SO => {
                    st.empty = false;
                    out.push(FFFD);
                    continue;
                }
                ESC => {
                    let Ok((len, ok)) = self.jp_escape(&mut st, &s[i - 1..]) else {
                        out.push(FFFD);
                        break;
                    };
                    i += len - 1;
                    if !ok || (self.version == 0 && st.empty) {
                        out.push(FFFD);
                        st.empty = false;
                    } else {
                        st.empty = true;
                    }
                    continue;
                }
                b'\r' | b'\n' => {
                    if st.cs[0] != ASCII && st.cs[0] != JISX201 {
                        st.cs[0] = ASCII;
                    }
                    st.cs[2] = 0;
                    st.g = 0;
                }
                _ => {}
            }
            st.empty = false;
            let cs = st.cs[st.g];
            let dbcs = (JISX208..=KSC5601).contains(&cs);
            let c = if (0xA1..=0xDF).contains(&b) && self.version == 4 && !dbcs {
                // JIS8's 8-bit halfwidth katakana
                if st.g >= 2 {
                    st.g = st.prev_g;
                }
                b as u32 + (0xFF61 - 0xA1)
            } else {
                match cs {
                    ASCII if b <= 0x7F => b as u32,
                    ISO8859_1 | ISO8859_7 => {
                        st.g = st.prev_g;
                        match (b <= 0x7F, cs) {
                            (false, _) => FFFD,
                            (true, ISO8859_1) => b as u32 + 0x80,
                            (true, _) => ISO_8859_7[b as usize] as u32,
                        }
                    }
                    JISX201 if b <= 0x7F => jisx201(b),
                    HWKANA_7BIT if (0x21..=0x5F).contains(&b) => b as u32 + (0xFF61 - 0x21),
                    _ if dbcs => {
                        let Some(&t) = s.get(i) else {
                            out.push(FFFD);
                            break;
                        };
                        let (lead_ok, trail_ok) =
                            ((0x21..=0x7E).contains(&b), (0x21..=0x7E).contains(&t));
                        if lead_ok && trail_ok {
                            i += 1;
                            match cs {
                                JISX208 => mbcs(&icu_mbcs::SHIFT_JIS, &to_sjis(b, t)),
                                JISX212 => JIS_X_0212.get(b, t),
                                GB2312 => GB_2312.get(b, t),
                                _ => mbcs(&icu_mbcs::WINDOWS_949, &[b + 0x80, t + 0x80]),
                            }
                        } else {
                            if !(trail_ok || control(t)) {
                                i += 1;
                            }
                            FFFD
                        }
                    }
                    _ => FFFD,
                }
            };
            out.push(c);
        }
        out
    }

    /// `changeState_2022` for ISO-2022-CN, as [`Iso2022::jp_escape`].
    fn cn_escape(&self, st: &mut State, s: &[u8]) -> Result<(usize, bool), ()> {
        Ok(match escape(s) {
            Escape::Cut => return Err(()),
            Escape::Illegal => (1, false),
            Escape::Seq { len, cn, .. } => match cn {
                INVALID => (len, false),
                SS2 | SS3 => {
                    let g = if cn == SS2 { 2 } else { 3 };
                    if st.cs[g] == 0 {
                        return Ok((1, false));
                    }
                    if st.g < 2 {
                        st.prev_g = st.g;
                    }
                    st.g = g;
                    (len, true)
                }
                ISO_IR_165 if self.version == 0 => (len, false),
                GB2312_1 | ISO_IR_165 | 0x21 => {
                    st.cs[1] = cn;
                    (len, true)
                }
                0x22 => {
                    st.cs[2] = cn;
                    (len, true)
                }
                _ if self.version == 0 => (len, false),
                _ => {
                    st.cs[3] = cn;
                    (len, true)
                }
            },
        })
    }

    /// `UConverter_toUnicode_ISO_2022_CN_OFFSETS_LOGIC`.
    fn cn(&self, s: &[u8]) -> Vec<u32> {
        let mut out = Vec::new();
        let mut st = State::default();
        let mut i = 0;
        while i < s.len() {
            let b = s[i];
            i += 1;
            match b {
                SI => {
                    st.g = 0;
                    if st.empty {
                        st.empty = false;
                        out.push(FFFD);
                    }
                    continue;
                }
                SO if st.cs[1] != 0 => {
                    st.g = 1;
                    st.empty = true;
                    continue;
                }
                SO => {
                    st.empty = false;
                    out.push(FFFD);
                    continue;
                }
                ESC => {
                    let Ok((len, ok)) = self.cn_escape(&mut st, &s[i - 1..]) else {
                        out.push(FFFD);
                        break;
                    };
                    i += len - 1;
                    if !ok || st.empty {
                        out.push(FFFD);
                    }
                    st.empty = false;
                    continue;
                }
                b'\r' | b'\n' => {
                    st.cs = [0; 4];
                    st.g = 0;
                    st.prev_g = 0;
                }
                _ => {}
            }
            st.empty = false;
            let c = if st.g != 0 {
                let Some(&t) = s.get(i) else {
                    out.push(FFFD);
                    break;
                };
                let (lead_ok, trail_ok) = ((0x21..=0x7E).contains(&b), (0x21..=0x7E).contains(&t));
                let c = if lead_ok && trail_ok {
                    i += 1;
                    match st.cs[st.g] {
                        GB2312_1 => GB_2312.get(b, t),
                        ISO_IR_165 => ISO_IR_165_SET.get(b, t),
                        0x21 => CNS_1.get(b, t),
                        0x22 => CNS_2.get(b, t),
                        _ => FFFD,
                    }
                } else {
                    if !(trail_ok || control(t)) {
                        i += 1;
                    }
                    FFFD
                };
                if st.g >= 2 {
                    st.g = st.prev_g;
                }
                c
            } else if b <= 0x7F {
                b as u32
            } else {
                FFFD
            };
            out.push(c);
        }
        out
    }
}

/// `UConverter_toUnicode_ISO_2022_KR_OFFSETS_LOGIC` (version 0).
fn kr(s: &[u8]) -> Vec<u32> {
    let mut out = Vec::new();
    let (mut g, mut empty) = (0, false);
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        i += 1;
        match b {
            SI => {
                g = 0;
                if empty {
                    empty = false;
                    out.push(FFFD);
                }
                continue;
            }
            SO => {
                g = 1;
                empty = true;
                continue;
            }
            ESC => {
                empty = false;
                match escape(&s[i - 1..]) {
                    Escape::Cut => {
                        out.push(FFFD);
                        break;
                    }
                    Escape::Illegal => out.push(FFFD),
                    Escape::Seq { len, kr, .. } => {
                        i += len - 1;
                        if !kr {
                            out.push(FFFD);
                        }
                    }
                }
                continue;
            }
            _ => {}
        }
        empty = false;
        let c = if g == 1 {
            let Some(&t) = s.get(i) else {
                out.push(FFFD);
                break;
            };
            let (lead_ok, trail_ok) = ((0x21..=0x7E).contains(&b), (0x21..=0x7E).contains(&t));
            if lead_ok && trail_ok {
                i += 1;
                mbcs(&icu_mbcs::CP949, &[b + 0x80, t + 0x80])
            } else {
                if !(trail_ok || control(t)) {
                    i += 1;
                }
                FFFD
            }
        } else if b <= 0x7F {
            mbcs(&icu_mbcs::CP949, &[b])
        } else {
            FFFD
        };
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ICU 78's output (icu_mbcs/icuconv.c) for each input.
    #[test]
    fn reads_as_icu_reads() {
        let cases: &[(&Iso2022, &[u8], &[u32])] = &[
            (&ISO_2022_JP, b"\x1b$B$3$N\x1b(Ba", &[0x3053, 0x306E, 0x61]),
            (&ISO_2022_JP, b"\x1b$B\x1b(B", &[0xFFFD]),
            (&ISO_2022_JP, b"\x1b$", &[0xFFFD]),
            (&ISO_2022_JP, b"\x1b$Z1", &[0xFFFD, 0x24, 0x5A, 0x31]),
            (&ISO_2022_JP, b"\x1b(J\\~", &[0xA5, 0x203E]),
            (&ISO_2022_JP, b"\x1b$(D0!", &[0xFFFD, 0x30, 0x21]),
            (&ISO_2022_JP_1, b"\x1b$(D0!", &[0x4E02]),
            (&ISO_2022_JP_2, b"\x1b.F\x1bNa", &[0x3B1]),
            (&ISO_2022_JP_3, b"\x0e1\x0fa", &[0xFF71, 0x61]),
            (&ISO_2022_JP_4, b"\xb1", &[0xFF71]),
            (&ISO_2022_KR, b"\x1b$)C\x0e0!\x0fa", &[0xAC00, 0x61]),
            (&ISO_2022_KR, b"\x0e\x0f", &[0xFFFD]),
            (&ISO_2022_CN, b"\x1b$)A\x0e0!\x0f", &[0x554A]),
            (&ISO_2022_CN, b"\x0e", &[0xFFFD]),
            (&ISO_2022_CN, b"\x1b$*H\x1bN!!", &[0x4E42]),
        ];
        for (m, input, want) in cases {
            assert_eq!(&m.decode(input), want, "{input:02x?}");
        }
    }
}
