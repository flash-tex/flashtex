//! ICU's multi-byte converters for `\XeTeXinputencoding` (GBK, GB 18030,
//! EUC-KR, windows-949, cp949, Big5, Shift_JIS, EUC-JP): the toUnicode loop
//! of ICU's `ucnvmbcs.cpp` (`ucnv_MBCSToUnicodeWithOffsets`) over each
//! converter's state table, as TeX Live 2026's xetex (ICU 78.2) runs it.
//!
//! The state tables are the `<icu:state>` lines of the converters' `.ucm`
//! files (ICU 78.2, `icu4c/source/data/mappings`; GBK, Big5 and windows-949
//! are extension tables on `ibm-1386`, `ibm-1373` and `ibm-1363`, whose
//! state lines these are). The code point of every complete sequence was
//! read from ICU 78 itself by `icu_mbcs/gen.py` (the files
//! `icu_mbcs/*.bin`), so mappings, fallbacks and extension mappings are
//! ICU's (ICU's data, under its licence, `third_party/icu/LICENSE`). Every
//! one- and two-byte line (lead bytes 0x80..0xFF, every second byte) reads
//! the same in TeX Live 2026's xetex as in that ICU (Homebrew's 78.3) for
//! the first six converters, and 3,000 random lines do for windows-949 and
//! cp949; this decoder reads 300,000 random lines, every one- and two-byte
//! line, every GB 18030 four-byte BMP sequence and every EUC-JP `8F xx yy`
//! as that ICU does (measured 2026-12-12).
//!
//! An illegal sequence is replaced as ICU replaces it (ticket 5691): with
//! at least its first byte, less any later bytes from the first that could
//! start a character, which are read again. The replacement is U+001A for
//! one byte of a converter with a `<subchar1>` (EUC-KR, cp949, Shift_JIS,
//! EUC-JP), U+FFFD otherwise; a sequence cut by the end of the line is one
//! replacement.
//!
//! The tables are decoded at compile time (`const fn`s below): the crate
//! keeps no process-wide state (tests/no_process_state.rs), and a
//! converter has nothing to build when it is first used.

/// A multi-byte converter: compile-time data only, so a `const`.
pub struct Mbcs {
    /// Its name, for `Debug` and `PartialEq`.
    name: &'static str,
    /// Its `<icu:state>` lines, parsed.
    states: &'static [[Entry; 256]],
    /// It has a `<subchar1>`: one bad byte is U+001A.
    subchar1: bool,
    /// GB 18030's four-byte sequences in ICU's ranges are computed.
    gb18030: bool,
    /// The code points of its complete sequences (`gen.py`'s format).
    data: &'static [u8],
    /// Each block of `data`: its prefix as a [`prefix_key`] and its offset,
    /// sorted by key (`gen.py` writes the blocks in that order).
    index: &'static [(u32, u32)],
}

impl std::fmt::Debug for Mbcs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mbcs({})", self.name)
    }
}

impl PartialEq for Mbcs {
    fn eq(&self, o: &Mbcs) -> bool {
        self.name == o.name
    }
}

impl Eq for Mbcs {}

/// A converter's `const`: its state lines parsed and its data indexed at
/// compile time.
macro_rules! mbcs {
    ($name:literal, $states:expr, $subchar1:expr, $gb18030:expr, $file:literal) => {{
        const DATA: &[u8] = include_bytes!($file);
        const BLOCKS: usize = u16::from_le_bytes([DATA[0], DATA[1]]) as usize;
        const STATES: &[[Entry; 256]] = &parse_states($states);
        const INDEX: &[(u32, u32)] = &index::<BLOCKS>(DATA);
        Mbcs {
            name: $name,
            states: STATES,
            subchar1: $subchar1,
            gb18030: $gb18030,
            data: DATA,
            index: INDEX,
        }
    }};
}

pub const GBK: Mbcs = mbcs!(
    "GBK",
    ["0-80, 81-fe:1, ff", "40-7e, 80-fe"],
    false,
    false,
    "icu_mbcs/gbk.bin"
);
/// `windows-949-2000` (an extension table on `ibm-1363`).
pub const WINDOWS_949: Mbcs = mbcs!(
    "WINDOWS_949",
    ["0-80, 81-fe:1, ff", "40-7e, 80-fe"],
    false,
    false,
    "icu_mbcs/win949.bin"
);
/// `ibm-949_P110-1999` (cp949).
pub const CP949: Mbcs = mbcs!(
    "CP949",
    ["0-84, 8f-fe:1", "40-7e, 80-fe"],
    true,
    false,
    "icu_mbcs/cp949.bin"
);
pub const BIG5: Mbcs = mbcs!(
    "BIG5",
    ["0-80, 81-fe:1, ff", "40-7e, 80-fe"],
    false,
    false,
    "icu_mbcs/big5.bin"
);
pub const EUC_KR: Mbcs = mbcs!(
    "EUC_KR",
    ["0-9f, a1-fe:1", "a1-fe"],
    true,
    false,
    "icu_mbcs/euckr.bin"
);
pub const SHIFT_JIS: Mbcs = mbcs!(
    "SHIFT_JIS",
    ["0-80, 81-9f:1, a0-df, e0-fc:1, fd-ff", "40-7e, 80-fc"],
    true,
    false,
    "icu_mbcs/sjis.bin"
);
pub const EUC_JP: Mbcs = mbcs!(
    "EUC_JP",
    [
        "0-8d, 8e:2, 8f:3, 90-9f, a1-fe:1",
        "a1-fe",
        "a1-e4",
        "a1-fe:1, a1:4, a3-a4:4, ef-f2:4, f4-fe:4",
        "a1-fe.u",
    ],
    true,
    false,
    "icu_mbcs/eucjp.bin"
);
pub const GB18030: Mbcs = mbcs!(
    "GB18030",
    [
        "0-80, 81:6, 82:7, 83:8, 84:9, 85-fe:3",
        "81-fe:2",
        "30-39",
        "30-39:4, 40-7e, 80-fe",
        "81-fe:5",
        "30-39.u",
        "30:1, 31-34:4, 35:a, 36-39:1, 40-7e, 80-fe",
        "30-35:1, 36-39:4, 40-7e, 80-fe",
        "30-35:4, 36:1, 37-39:4, 40-7e, 80-fe",
        "30-31:1, 32-39:4, 40-7e, 80-fe",
        "81-fe:5, f4:2",
    ],
    false,
    true,
    "icu_mbcs/gb18030.bin"
);

/// A state table entry.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Entry {
    Illegal,
    /// A final byte: the sequence's code point is in the table.
    Valid,
    /// A final byte of an unassigned sequence.
    Unassigned,
    /// Go on to this state.
    To(u8),
}

/// A block's prefix (at most three bytes) as a number: its length, then
/// its bytes, so that keys sort as `gen.py` sorts prefixes.
const fn prefix_key(p: &[u8]) -> Option<u32> {
    if p.len() > 3 {
        return None;
    }
    let mut key = (p.len() as u32) << 24;
    let mut i = 0;
    while i < p.len() {
        key |= (p[i] as u32) << (8 * (p.len() - 1 - i));
        i += 1;
    }
    Some(key)
}

/// The `N` blocks of `gen.py` data `d`: (prefix key, offset), checked to be
/// sorted and to cover `d`.
const fn index<const N: usize>(d: &[u8]) -> [(u32, u32); N] {
    let mut ix = [(0u32, 0u32); N];
    let mut k = 2;
    let mut j = 0;
    while j < N {
        let plen = d[k] as usize;
        let (prefix, _) = d.split_at(k + 1 + plen);
        let (_, prefix) = prefix.split_at(k + 1);
        let Some(key) = prefix_key(prefix) else {
            panic!("a prefix of at most three bytes");
        };
        assert!(j == 0 || ix[j - 1].0 < key, "blocks sorted by prefix");
        ix[j] = (key, k as u32);
        let (lo, hi) = (d[k + 1 + plen] as usize, d[k + 2 + plen] as usize);
        k += 3 + plen + 2 * (hi - lo + 1);
        j += 1;
    }
    assert!(k == d.len(), "the blocks cover the data");
    ix
}

const fn hex(b: u8) -> Option<usize> {
    match b {
        b'0'..=b'9' => Some((b - b'0') as usize),
        b'a'..=b'f' => Some((b - b'a' + 10) as usize),
        _ => None,
    }
}

/// A hex number at `s[i..]`, and the index after it.
const fn hex_at(s: &[u8], mut i: usize) -> (usize, usize) {
    let mut n = 0;
    let start = i;
    while i < s.len() {
        match hex(s[i]) {
            Some(d) => n = 16 * n + d,
            None => break,
        }
        i += 1;
    }
    assert!(i > start, "a hex number");
    (n, i)
}

/// An `<icu:state>` line: `lo-hi` final, `lo-hi:n` to state `n`,
/// `lo-hi.u` unassigned, items separated by commas; later items win,
/// bytes not named are illegal.
const fn parse_state(line: &str) -> [Entry; 256] {
    let s = line.as_bytes();
    let mut row = [Entry::Illegal; 256];
    let mut i = 0;
    while i < s.len() {
        while i < s.len() && s[i] == b' ' {
            i += 1;
        }
        let (lo, j) = hex_at(s, i);
        i = j;
        let mut hi = lo;
        if i < s.len() && s[i] == b'-' {
            (hi, i) = hex_at(s, i + 1);
        }
        let mut e = Entry::Valid;
        if i < s.len() && s[i] == b':' {
            let (n, j) = hex_at(s, i + 1);
            i = j;
            e = Entry::To(n as u8);
        } else if i + 1 < s.len() && s[i] == b'.' && s[i + 1] == b'u' {
            i += 2;
            e = Entry::Unassigned;
        }
        while i < s.len() && s[i] == b' ' {
            i += 1;
        }
        assert!(i == s.len() || s[i] == b',', "items separated by commas");
        i += 1;
        let mut b = lo;
        while b <= hi {
            row[b] = e;
            b += 1;
        }
    }
    row
}

const fn parse_states<const N: usize>(lines: [&str; N]) -> [[Entry; 256]; N] {
    let mut t = [[Entry::Illegal; 256]; N];
    let mut i = 0;
    while i < N {
        t[i] = parse_state(lines[i]);
        i += 1;
    }
    t
}

/// ucnvmbcs.cpp's `LINEAR_18030`.
fn linear(b: &[u8]) -> u32 {
    ((b[0] as u32 * 10 + b[1] as u32) * 126 + b[2] as u32) * 10 + b[3] as u32
}

fn lin(x: u32) -> u32 {
    linear(&x.to_be_bytes())
}

/// ucnvmbcs.cpp's `gb18030Ranges`: code points and the four-byte
/// sequences of the first and last of each range.
const GB18030_RANGES: [(u32, u32, u32, u32); 14] = [
    (0x10000, 0x10FFFF, 0x90308130, 0xE3329A35),
    (0x9FA6, 0xD7FF, 0x82358F33, 0x8336C738),
    (0x0452, 0x1E3E, 0x8130D330, 0x8135F436),
    (0x1E40, 0x200F, 0x8135F438, 0x8136A531),
    (0xE865, 0xF92B, 0x8336D030, 0x84308534),
    (0x2643, 0x2E80, 0x8137A839, 0x8138FD38),
    (0xFA2A, 0xFE2F, 0x84309C38, 0x84318537),
    (0x3CE1, 0x4055, 0x8231D438, 0x8232AF32),
    (0x361B, 0x3917, 0x8230A633, 0x8230F237),
    (0x49B8, 0x4C76, 0x8234A131, 0x8234E733),
    (0x4160, 0x4336, 0x8232C937, 0x8232F837),
    (0x478E, 0x4946, 0x8233E838, 0x82349638),
    (0x44D7, 0x464B, 0x8233A339, 0x8233C931),
    (0xFFE6, 0xFFFF, 0x8431A234, 0x8431A439),
];

impl Mbcs {
    /// The block of `prefix`: its first final byte and the code points
    /// from it.
    fn block(&self, prefix: &[u8]) -> Option<(u8, &'static [u8])> {
        let key = prefix_key(prefix)?;
        let j = self.index.binary_search_by_key(&key, |e| e.0).ok()?;
        let k = self.index[j].1 as usize;
        let d: &'static [u8] = self.data;
        let plen = d[k] as usize;
        let (lo, hi) = (d[k + 1 + plen], d[k + 2 + plen]);
        let start = k + 3 + plen;
        Some((lo, &d[start..start + 2 * (hi as usize - lo as usize + 1)]))
    }

    /// The replacement for an illegal or unassigned sequence of `len` bytes
    /// (ucnv_cb.cpp's `ucnv_cbToUWriteSub`).
    fn sub(&self, len: usize) -> i32 {
        if len == 1 && self.subchar1 {
            0x1A
        } else {
            0xFFFD
        }
    }

    /// The code point of the complete sequence `seq` ending in a
    /// [`Entry::Valid`] or [`Entry::Unassigned`] byte.
    fn value(&self, seq: &[u8], e: Entry) -> i32 {
        if e == Entry::Valid {
            let (last, prefix) = seq.split_last().expect("a sequence");
            if let Some((lo, cps)) = self.block(prefix) {
                let i = 2 * (*last as usize).wrapping_sub(lo as usize);
                if let Some(c) = cps.get(i..i + 2) {
                    return u16::from_le_bytes([c[0], c[1]]) as i32;
                }
            }
        } else if self.gb18030 && seq.len() == 4 {
            // ucnvmbcs.cpp's `_extToU`
            let l = linear(seq);
            for &(c0, _, s0, s1) in &GB18030_RANGES {
                if (lin(s0)..=lin(s1)).contains(&l) {
                    return (c0 + (l - lin(s0))) as i32;
                }
            }
        }
        self.sub(seq.len())
    }

    /// ucnvmbcs.cpp's `isSingleOrLead` in state 0.
    fn single_or_lead(&self, b: u8) -> bool {
        match self.states[0][b as usize] {
            Entry::To(s) => self.valid_trail(s),
            Entry::Illegal => false,
            _ => true,
        }
    }

    /// The next character of a line: `getc` gives its bytes, -1 at the end
    /// of the file; a LF or CR ends the line. Bytes read and not used (the
    /// end of the line, an illegal sequence's bytes to be read again) are
    /// put in `back`, to be read next, in order.
    pub fn read(&self, getc: &mut dyn FnMut() -> i32, back: &mut Vec<u8>) -> i32 {
        let b0 = getc();
        if b0 < 0 {
            return -1;
        }
        let mut seq = vec![b0 as u8];
        let mut state = 0usize;
        loop {
            let e = self.states[state][*seq.last().unwrap() as usize];
            match e {
                Entry::To(s) => {
                    state = s as usize;
                    let b = getc();
                    if b < 0 || b == b'\n' as i32 || b == b'\r' as i32 {
                        // a sequence cut by the end of the line
                        if b >= 0 {
                            back.push(b as u8);
                        }
                        return self.sub(seq.len());
                    }
                    seq.push(b as u8);
                }
                Entry::Valid | Entry::Unassigned => return self.value(&seq, e),
                Entry::Illegal => {
                    // ticket 5691: stop before the first later byte that
                    // could start a character
                    let i = (1..seq.len())
                        .find(|&i| self.single_or_lead(seq[i]))
                        .unwrap_or(seq.len());
                    back.extend_from_slice(&seq[i..]);
                    return self.sub(i);
                }
            }
        }
    }
}

impl Mbcs {
    /// ucnvmbcs.cpp's `hasValidTrailBytes`: some sequence from `state` is
    /// not illegal.
    fn valid_trail(&self, state: u8) -> bool {
        let row = &self.states[state as usize];
        row.iter()
            .any(|e| matches!(e, Entry::Valid | Entry::Unassigned))
            || row
                .iter()
                .any(|e| matches!(e, Entry::To(s) if self.valid_trail(*s)))
    }
}

/// A line's bytes as the converter reads them (for tests).
pub fn decode(m: &Mbcs, bytes: &[u8]) -> Vec<u32> {
    let mut pending: std::collections::VecDeque<u8> = bytes.iter().copied().collect();
    let mut out = Vec::new();
    loop {
        let mut back = Vec::new();
        let c = m.read(&mut || pending.pop_front().map_or(-1, i32::from), &mut back);
        for &b in back.iter().rev() {
            pending.push_front(b);
        }
        if c < 0 {
            return out;
        }
        out.push(c as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ICU 78's output (icu_mbcs/icuconv.c) for each input.
    #[test]
    fn reads_as_icu_reads() {
        let cases: &[(&Mbcs, &[u8], &[u32])] = &[
            (&GBK, b"\x81", &[0xFFFD]),
            (&GBK, b"\x81\x40", &[0x4E02]),
            (&GBK, b"\x81\xff", &[0xFFFD, 0xF8F5]),
            (&GBK, b"\x80\xff", &[0x20AC, 0xF8F5]),
            (&GB18030, b"\x81\x30\x81\x30", &[0x80]),
            (&GB18030, b"\x81\x30\x81\x41", &[0xFFFD, 0x30, 0x4E04]),
            (&GB18030, b"\x81\x30\xff\x30", &[0xFFFD, 0x30, 0xFFFD, 0x30]),
            (&GB18030, b"\x81\x35\xf4\x37", &[0xE7C7]),
            (&GB18030, b"\x81\x35\x81\x30", &[0x19BA]),
            (&GB18030, b"\x90\x30\x81\x30", &[0x10000]),
            (&GB18030, b"\xe3\x32\x9a\x35", &[0x10FFFF]),
            (&GB18030, b"\xe3\x32\x9a\x36", &[0xFFFD]),
            (&GB18030, b"\x84\x31\xa4\x39", &[0xFFFF]),
            (&GB18030, b"\x81\x30\x81", &[0xFFFD]),
            (&EUC_KR, b"\x81\x40\xff", &[0x81, 0x40, 0x1A]),
            (
                &SHIFT_JIS,
                b"\x81\x40\x81\xa1\xa1\x81",
                &[0x3000, 0x25A0, 0xFF61, 0x1A],
            ),
            (&EUC_JP, b"\x8f\xa1\x41", &[0x1A, 0x1A, 0x41]),
            (&EUC_JP, b"\x8f\xa1\xa1\x8f\xb0\xa1", &[0xFFFD, 0x4E02]),
            (&EUC_JP, b"\x8e\xe0\x8f\xa1", &[0xA2, 0xFFFD]),
            (&BIG5, b"\x81\x40\xa1\x40", &[0xEEB8, 0x3000]),
            (
                &WINDOWS_949,
                b"\x81\x30\xff\xc9\xa1",
                &[0xFFFD, 0x30, 0xF8F7, 0xE000],
            ),
            (
                &CP949,
                b"\x81\x30\x85\x30\x8f\xc9\xa1",
                &[0xAC, 0x30, 0x1A, 0x30, 0xE0E4, 0x1A],
            ),
        ];
        for (m, input, want) in cases {
            assert_eq!(&decode(m, input), want, "{input:02x?}");
        }
    }
}
