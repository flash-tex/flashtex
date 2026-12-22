//! An OpenType (CFF) file as a simple font, the way xdvipdfmx writes a TFM
//! font whose map entry names an `.otf`: a `Type1C` program, its CFF cut
//! down to the glyphs the document uses (`type1c.c`, `cff.c`, `cff_dict.c`
//! and `cs_type2.c` of TeX Live 2026's `texk/dvipdfm-x`,
//! GPL-2.0-or-later).
//!
//! The subset keeps the font's Top and Private DICTs (without `UniqueID`,
//! `XUID` and `Subrs`), makes a new String INDEX of the strings they and the
//! kept glyph names use, no global subroutines, an `Encoding` (format 1,
//! with supplements for codes sharing a glyph) and a `charset` (format 0)
//! for the codes used in code order, and copies each glyph's charstring
//! with every subroutine call expanded in place (`cs_copy_charstring`).
//! Each routine names the C it ports.

use flashtex_pdf::cff::STANDARD_STRING_NAMES as STDSTR;

type R<T> = Result<T, String>;

/// `CFF_STDSTR_MAX`.
const STDSTR_MAX: usize = 391;

fn byte(d: &[u8], o: usize) -> R<u8> {
    d.get(o)
        .copied()
        .ok_or_else(|| format!("CFF data truncated at {o}"))
}

fn pair(d: &[u8], o: usize) -> R<u16> {
    Ok(u16::from_be_bytes([byte(d, o)?, byte(d, o + 1)?]))
}

/// `cff_index`: `offset` as the file has them (from 1), `data` the bytes.
#[derive(Clone, Default)]
struct Index {
    offset: Vec<u32>,
    data: Vec<u8>,
}

impl Index {
    fn count(&self) -> usize {
        self.offset.len().saturating_sub(1)
    }

    fn item(&self, i: usize) -> &[u8] {
        let (s, e) = (self.offset[i] as usize - 1, self.offset[i + 1] as usize - 1);
        &self.data[s..e]
    }

    /// `cff_get_index`: the INDEX at `at`, and where it ends.
    fn read(d: &[u8], at: usize) -> R<(Index, usize)> {
        let count = pair(d, at)? as usize;
        if count == 0 {
            return Ok((Index::default(), at + 2));
        }
        let size = byte(d, at + 2)? as usize;
        if !(1..=4).contains(&size) {
            return Err("invalid offsize data".into());
        }
        let mut offset = Vec::with_capacity(count + 1);
        let mut p = at + 3;
        for _ in 0..=count {
            let mut v = 0u32;
            for _ in 0..size {
                v = v.wrapping_mul(256).wrapping_add(byte(d, p)? as u32);
                p += 1;
            }
            offset.push(v);
        }
        if offset[0] != 1 {
            return Err("Invalid CFF Index offset data".into());
        }
        let len = (offset[count] as usize)
            .checked_sub(1)
            .ok_or("Invalid CFF Index offset data")?;
        if offset.windows(2).any(|w| w[1] < w[0]) {
            return Err("Invalid CFF Index offset data".into());
        }
        let data = d.get(p..p + len).ok_or("CFF INDEX truncated")?.to_vec();
        Ok((Index { offset, data }, p + len))
    }

    /// `cff_index_size`.
    fn size(&self) -> usize {
        if self.count() == 0 {
            return 2;
        }
        let datalen = self.offset[self.count()] as usize - 1;
        3 + offsize(datalen) * (self.count() + 1) + datalen
    }

    /// `cff_pack_index`.
    fn pack(&self, out: &mut Vec<u8>) {
        let n = self.count();
        if n == 0 {
            out.extend_from_slice(&[0, 0]);
            return;
        }
        let datalen = self.offset[n] as usize - 1;
        let size = offsize(datalen);
        out.extend_from_slice(&(n as u16).to_be_bytes());
        out.push(size as u8);
        for &o in &self.offset {
            out.extend_from_slice(&o.to_be_bytes()[4 - size..]);
        }
        out.extend_from_slice(&self.data[..datalen]);
    }

    fn push(&mut self, item: &[u8]) {
        if self.offset.is_empty() {
            self.offset.push(1);
        }
        self.data.extend_from_slice(item);
        self.offset.push(self.data.len() as u32 + 1);
    }
}

fn offsize(datalen: usize) -> usize {
    if datalen < 0xff {
        1
    } else if datalen < 0xffff {
        2
    } else if datalen < 0xff_ffff {
        3
    } else {
        4
    }
}

// ---- DICTs (cff_dict.c) ------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Arg {
    Number,
    Boolean,
    Sid,
    Array,
    Delta,
    Offset,
    SzOff,
    Ros,
}

/// `CFF_LAST_DICT_OP1`.
const LAST_OP1: usize = 22;

/// `dict_operator[]`: one-byte operators 0–21, then `12 x` at 22 + x.
const OPS: [Option<(&str, Arg)>; 61] = {
    use Arg::*;
    [
        Some(("version", Sid)),
        Some(("Notice", Sid)),
        Some(("FullName", Sid)),
        Some(("FamilyName", Sid)),
        Some(("Weight", Sid)),
        Some(("FontBBox", Array)),
        Some(("BlueValues", Delta)),
        Some(("OtherBlues", Delta)),
        Some(("FamilyBlues", Delta)),
        Some(("FamilyOtherBlues", Delta)),
        Some(("StdHW", Number)),
        Some(("StdVW", Number)),
        None,
        Some(("UniqueID", Number)),
        Some(("XUID", Array)),
        Some(("charset", Offset)),
        Some(("Encoding", Offset)),
        Some(("CharStrings", Offset)),
        Some(("Private", SzOff)),
        Some(("Subrs", Offset)),
        Some(("defaultWidthX", Number)),
        Some(("nominalWidthX", Number)),
        Some(("Copyright", Sid)),
        Some(("IsFixedPitch", Boolean)),
        Some(("ItalicAngle", Number)),
        Some(("UnderlinePosition", Number)),
        Some(("UnderlineThickness", Number)),
        Some(("PaintType", Number)),
        Some(("CharstringType", Number)),
        Some(("FontMatrix", Array)),
        Some(("StrokeWidth", Number)),
        Some(("BlueScale", Number)),
        Some(("BlueShift", Number)),
        Some(("BlueFuzz", Number)),
        Some(("StemSnapH", Delta)),
        Some(("StemSnapV", Delta)),
        Some(("ForceBold", Boolean)),
        None,
        None,
        Some(("LanguageGroup", Number)),
        Some(("ExpansionFactor", Number)),
        Some(("InitialRandomSeed", Number)),
        Some(("SyntheticBase", Number)),
        Some(("PostScript", Sid)),
        Some(("BaseFontName", Sid)),
        Some(("BaseFontBlend", Delta)),
        None,
        None,
        None,
        None,
        None,
        None,
        Some(("ROS", Ros)),
        Some(("CIDFontVersion", Number)),
        Some(("CIDFontRevision", Number)),
        Some(("CIDFontType", Number)),
        Some(("CIDCount", Number)),
        Some(("UIDBase", Number)),
        Some(("FDArray", Offset)),
        Some(("FDSelect", Offset)),
        Some(("FontName", Sid)),
    ]
};

fn op_id(key: &str) -> usize {
    OPS.iter()
        .position(|o| o.is_some_and(|(k, _)| k == key))
        .expect("a CFF DICT operator")
}

fn arg_type(id: usize) -> Arg {
    OPS[id].map_or(Arg::Number, |o| o.1)
}

/// `cff_dict_entry`: `values` empty is the C's `count` 0 (removed).
#[derive(Clone)]
struct Entry {
    id: usize,
    values: Vec<f64>,
}

#[derive(Clone, Default)]
struct Dict(Vec<Entry>);

impl Dict {
    /// `cff_dict_unpack`.
    fn unpack(d: &[u8]) -> R<Dict> {
        let mut dict = Vec::new();
        let mut stack: Vec<f64> = Vec::new();
        let mut p = 0;
        let end = d.len();
        while p < end {
            let b0 = d[p];
            if b0 < 22 {
                // add_dict
                let mut id = b0 as usize;
                if id == 0x0c {
                    p += 1;
                    if p >= end {
                        return Err("Parsing CFF DICT failed.".into());
                    }
                    id = d[p] as usize + LAST_OP1;
                    if id >= OPS.len() {
                        return Err("Parsing CFF DICT failed.".into());
                    }
                }
                if let Some((_, arg)) = OPS[id] {
                    match arg {
                        Arg::Number | Arg::Boolean | Arg::Sid | Arg::Offset => {
                            let v = stack.pop().ok_or("Parsing CFF DICT failed.")?;
                            dict.push(Entry {
                                id,
                                values: vec![v],
                            });
                        }
                        _ => {
                            if !stack.is_empty() {
                                dict.push(Entry {
                                    id,
                                    values: std::mem::take(&mut stack),
                                });
                            }
                        }
                    }
                    p += 1;
                }
                // an unknown two-byte operator is skipped without moving
                // past its second byte, which is then read as data
                // ("YuppySC-Regular.otf ... uses op id 37")
            } else if b0 == 30 {
                if stack.len() >= 64 {
                    return Err("Parsing CFF DICT failed.".into());
                }
                let (v, q) = get_real(d, p)?;
                stack.push(v);
                p = q;
            } else if b0 == 255 || (22..=27).contains(&b0) {
                p += 1;
            } else {
                if stack.len() >= 64 {
                    return Err("Parsing CFF DICT failed.".into());
                }
                let (v, q) = dict_integer(d, p)?;
                stack.push(v);
                p = q;
            }
        }
        Ok(Dict(dict))
    }

    fn find(&self, key: &str) -> Option<&Entry> {
        let id = op_id(key);
        self.0.iter().find(|e| e.id == id)
    }

    /// `cff_dict_known`.
    fn known(&self, key: &str) -> bool {
        let id = op_id(key);
        self.0.iter().any(|e| e.id == id && !e.values.is_empty())
    }

    /// `cff_dict_get`.
    fn get(&self, key: &str, idx: usize) -> R<f64> {
        let e = self
            .find(key)
            .ok_or_else(|| format!("DICT entry \"{key}\" not found."))?;
        e.values
            .get(idx)
            .copied()
            .ok_or_else(|| "Invalid index number.".into())
    }

    /// `cff_dict_set`.
    fn set(&mut self, key: &str, idx: usize, v: f64) -> R<()> {
        let id = op_id(key);
        let e = self
            .0
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| format!("DICT entry \"{key}\" not found."))?;
        *e.values.get_mut(idx).ok_or("Invalid index number.")? = v;
        Ok(())
    }

    /// `cff_dict_add` (values 0).
    fn add(&mut self, key: &str, count: usize) -> R<()> {
        let id = op_id(key);
        if let Some(e) = self.0.iter().find(|e| e.id == id) {
            if e.values.len() != count {
                return Err("Inconsistent DICT argument number.".into());
            }
            return Ok(());
        }
        self.0.push(Entry {
            id,
            values: vec![0.0; count],
        });
        Ok(())
    }

    /// `cff_dict_remove`.
    fn remove(&mut self, key: &str) {
        let id = op_id(key);
        for e in self.0.iter_mut().filter(|e| e.id == id) {
            e.values.clear();
        }
    }

    /// `cff_dict_pack`: `ROS` first, then the rest in order.
    fn pack(&self) -> R<Vec<u8>> {
        let mut out = Vec::new();
        let ros = op_id("ROS");
        if let Some(e) = self.0.iter().find(|e| e.id == ros) {
            put_entry(e, &mut out)?;
        }
        for e in self.0.iter().filter(|e| e.id != ros) {
            put_entry(e, &mut out)?;
        }
        Ok(out)
    }
}

/// `get_integer` (cff_dict.c).
fn dict_integer(d: &[u8], at: usize) -> R<(f64, usize)> {
    let end = d.len();
    let b0 = d[at];
    let p = at + 1;
    let err = || Err::<(f64, usize), String>("Parsing CFF DICT failed.".into());
    let r = if b0 == 28 && p + 2 < end {
        let v = (d[p] as i32) * 256 + d[p + 1] as i32;
        ((if v > 0x7fff { v - 0x10000 } else { v }), p + 2)
    } else if b0 == 29 && p + 4 < end {
        let mut v = d[p] as i32;
        if v > 0x7f {
            v -= 0x100;
        }
        for k in 1..4 {
            v = v.wrapping_mul(256).wrapping_add(d[p + k] as i32);
        }
        (v, p + 4)
    } else if (32..=246).contains(&b0) {
        (b0 as i32 - 139, p)
    } else if (247..=250).contains(&b0) {
        (
            (b0 as i32 - 247) * 256 + *d.get(p).unwrap_or(&0) as i32 + 108,
            p + 1,
        )
    } else if (251..=254).contains(&b0) {
        (
            -(b0 as i32 - 251) * 256 - *d.get(p).unwrap_or(&0) as i32 - 108,
            p + 1,
        )
    } else {
        return err();
    };
    Ok((r.0 as f64, r.1))
}

/// `get_real` (cff_dict.c): the nibbles as text, read by `strtod`.
fn get_real(d: &[u8], at: usize) -> R<(f64, usize)> {
    let end = d.len();
    if at + 1 >= end {
        return Err("Parsing CFF DICT failed.".into());
    }
    let mut p = at + 1;
    let mut s = String::new();
    let mut pos = 0;
    let mut nibble = 0;
    let mut fail = false;
    while !fail && p < end {
        nibble = if pos % 2 == 1 {
            let n = d[p] & 0x0f;
            p += 1;
            n
        } else {
            (d[p] >> 4) & 0x0f
        };
        match nibble {
            0..=9 => s.push((b'0' + nibble) as char),
            0x0a => s.push('.'),
            0x0b => s.push('e'),
            0x0c => s.push_str("e-"),
            0x0e => s.push('-'),
            0x0d => {}
            0x0f => {
                if pos % 2 == 0 && d[p] != 0xff {
                    fail = true;
                }
                break;
            }
            _ => fail = true,
        }
        pos += 1;
    }
    // (the end nibble in a byte's high half leaves that byte unread)
    if pos % 2 == 0 && nibble == 0x0f {
        p += 1;
    }
    if fail || nibble != 0x0f {
        return Err("Parsing CFF DICT failed.".into());
    }
    let v = if s.is_empty() {
        0.0
    } else {
        s.parse::<f64>()
            .map_err(|_| "Parsing CFF DICT failed.".to_string())?
    };
    if v.is_infinite() {
        return Err("Parsing CFF DICT failed.".into());
    }
    Ok((v, p))
}

/// `pack_integer`.
fn pack_integer(out: &mut Vec<u8>, v: i32) {
    if (-107..=107).contains(&v) {
        out.push((v + 139) as u8);
    } else if (108..=1131).contains(&v) {
        let v = 0xf700 + v - 108;
        out.extend_from_slice(&[(v >> 8) as u8, v as u8]);
    } else if (-1131..=-108).contains(&v) {
        let v = 0xfb00 - v - 108;
        out.extend_from_slice(&[(v >> 8) as u8, v as u8]);
    } else if (-32768..=32767).contains(&v) {
        out.extend_from_slice(&[28, (v >> 8) as u8, v as u8]);
    } else {
        out.push(29);
        out.extend_from_slice(&v.to_be_bytes());
    }
}

/// `sprintf("%.13g", v)` for `v` > 0.
fn fmt_g13(v: f64) -> String {
    let e = format!("{v:.12e}");
    let (mant, exp) = e.split_once('e').unwrap();
    let x: i32 = exp.parse().unwrap();
    if !(-4..13).contains(&x) {
        let mant = trim_zeros(mant);
        let sign = if x < 0 { '-' } else { '+' };
        format!("{mant}e{sign}{:02}", x.abs())
    } else {
        let decimals = (12 - x) as usize;
        trim_zeros(&format!("{v:.decimals$}")).to_string()
    }
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

/// `pack_real`.
fn pack_real(out: &mut Vec<u8>, mut v: f64) {
    let start = out.len();
    out.push(30);
    if v == 0.0 {
        out.push(0x0f);
        return;
    }
    let mut pos = 2;
    let put = |out: &mut Vec<u8>, pos: &mut usize, ch: u8| {
        let i = start + *pos / 2;
        if *pos % 2 == 1 {
            out[i] += ch;
        } else {
            if out.len() <= i {
                out.push(0);
            }
            out[i] = ch << 4;
        }
        *pos += 1;
    };
    if v < 0.0 {
        out.push(0xe0);
        v = -v;
        pos += 1;
    }
    let s = fmt_g13(v);
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let ch = match b[i] {
            b'.' => 0x0a,
            c @ b'0'..=b'9' => c - b'0',
            b'e' => {
                i += 1;
                if b[i] == b'-' {
                    0x0c
                } else {
                    0x0b
                }
            }
            _ => 0, // "Invalid character" (not reached)
        };
        put(out, &mut pos, ch);
        i += 1;
    }
    if pos % 2 == 1 {
        out[start + pos / 2] += 0x0f;
    } else {
        out.push(0xff);
    }
}

/// `put_dict_entry`.
fn put_entry(e: &Entry, out: &mut Vec<u8>) -> R<()> {
    if e.values.is_empty() {
        return Ok(());
    }
    let offset = matches!(arg_type(e.id), Arg::Offset | Arg::SzOff);
    for &v in &e.values {
        // cff_dict_put_number
        if offset {
            out.push(29);
            out.extend_from_slice(&(v as i32).to_be_bytes());
        } else {
            let near = (v + 0.5).floor();
            if v > i32::MAX as f64 || v < i32::MIN as f64 || (v - near).abs() > 1.0e-5 {
                pack_real(out, v);
            } else {
                pack_integer(out, near as i32);
            }
        }
    }
    if e.id < LAST_OP1 {
        out.push(e.id as u8);
    } else {
        out.extend_from_slice(&[12, (e.id - LAST_OP1) as u8]);
    }
    Ok(())
}

// ---- charstrings (cs_type2.c) ------------------------------------------------

/// The state of `cs_copy_charstring`'s parser (the C's statics).
struct Cs<'a> {
    gsubr: &'a Index,
    subr: Option<&'a Index>,
    out: Vec<u8>,
    stack: Vec<f64>,
    trn: [f64; 32],
    num_stems: usize,
    phase: u8,
    nest: u32,
    have_width: bool,
    width: f64,
    /// `status`: Ok(()) parsing, or end of char / subroutine return.
    end: bool,
    ret: bool,
}

/// `CS_ARG_STACK_MAX`.
const ARG_STACK_MAX: usize = 48;

impl Cs<'_> {
    /// `clear_stack`.
    fn clear_stack(&mut self) -> R<()> {
        for &value in &self.stack {
            let ivalue = (value + 0.5).floor() as i32;
            if value >= 32768.0 || value <= -32769.0 {
                return Err("Type2 Charstring Parser: Argument value too large.".into());
            } else if (value - ivalue as f64).abs() > 3.0e-5 {
                let m = value.floor() as i32;
                let f = ((value - m as f64) * 65536.0) as i32;
                self.out.extend_from_slice(&[
                    255,
                    (m >> 8) as u8,
                    m as u8,
                    (f >> 8) as u8,
                    f as u8,
                ]);
            } else if (-107..=107).contains(&ivalue) {
                self.out.push((ivalue + 139) as u8);
            } else if (108..=1131).contains(&ivalue) {
                let v = 0xf700 + ivalue - 108;
                self.out.extend_from_slice(&[(v >> 8) as u8, v as u8]);
            } else if (-1131..=-108).contains(&ivalue) {
                let v = 0xfb00 - ivalue - 108;
                self.out.extend_from_slice(&[(v >> 8) as u8, v as u8]);
            } else {
                self.out
                    .extend_from_slice(&[28, (ivalue >> 8) as u8, ivalue as u8]);
            }
        }
        self.stack.clear();
        Ok(())
    }

    fn take_width(&mut self, odd: bool) {
        if self.phase == 0 && (self.stack.len() % 2 == 1) == odd {
            self.have_width = true;
            self.width = self.stack[0];
        }
    }

    /// `do_operator1`.
    fn op1(&mut self, d: &[u8], p: &mut usize) -> R<()> {
        let op = d[*p];
        *p += 1;
        let broken = || Err("Type2 Charstring Parser: Broken Type 2 charstring.".into());
        match op {
            18 | 23 | 1 | 3 => {
                self.take_width(true);
                self.num_stems += self.stack.len() / 2;
                self.clear_stack()?;
                self.out.push(op);
                self.phase = 1;
            }
            19 | 20 => {
                if self.phase < 2 {
                    self.take_width(true);
                    self.num_stems += self.stack.len() / 2;
                }
                self.clear_stack()?;
                self.out.push(op);
                if self.num_stems > 0 {
                    let n = self.num_stems.div_ceil(8);
                    let mask = d
                        .get(*p..*p + n)
                        .ok_or("Type2 Charstring Parser: Parsing charstring failed.")?;
                    self.out.extend_from_slice(mask);
                    *p += n;
                }
                self.phase = 2;
            }
            21 => {
                self.take_width(true);
                self.clear_stack()?;
                self.out.push(op);
                self.phase = 2;
            }
            22 | 4 => {
                self.take_width(false);
                self.clear_stack()?;
                self.out.push(op);
                self.phase = 2;
            }
            14 => {
                match self.stack.len() {
                    1 => {
                        self.have_width = true;
                        self.width = self.stack[0];
                        self.clear_stack()?;
                    }
                    4 | 5 => {
                        return Err("Type2 Charstring Parser: \"seac\" character deprecated in Type 2 charstring.".into())
                    }
                    _ => {} // "Operand stack not empty." (kept on the stack)
                }
                self.out.push(op);
                self.end = true;
            }
            5 | 6 | 7 | 8 | 24 | 25 | 26 | 27 | 30 | 31 => {
                if self.phase < 2 {
                    return broken();
                }
                self.clear_stack()?;
                self.out.push(op);
            }
            _ => {
                return Err(format!(
                    "Type2 Charstring Parser: Unknown charstring operator: 0x{op:02x}"
                ))
            }
        }
        Ok(())
    }

    fn need(&self, n: usize) -> R<()> {
        if self.stack.len() < n {
            Err("Type2 Charstring Parser: Parsing charstring failed.".into())
        } else {
            Ok(())
        }
    }

    /// `do_operator2`.
    fn op2(&mut self, d: &[u8], p: &mut usize) -> R<()> {
        *p += 1;
        let op = byte(d, *p)?;
        *p += 1;
        let t = self.stack.len();
        let b = |x: bool| if x { 1.0 } else { 0.0 };
        match op {
            34..=37 => {
                if self.phase < 2 {
                    return Err("Type2 Charstring Parser: Broken Type 2 charstring.".into());
                }
                self.clear_stack()?;
                self.out.extend_from_slice(&[12, op]);
            }
            3 | 4 | 15 => {
                self.need(2)?;
                let (x, y) = (self.stack[t - 2], self.stack[t - 1]);
                self.stack.pop();
                self.stack[t - 2] = match op {
                    3 => b(y != 0.0 && x != 0.0),
                    4 => b(y != 0.0 || x != 0.0),
                    _ => b(y == x),
                };
            }
            5 => {
                self.need(1)?;
                self.stack[t - 1] = b(self.stack[t - 1] == 0.0);
            }
            9 => {
                self.need(1)?;
                self.stack[t - 1] = self.stack[t - 1].abs();
            }
            10 | 11 | 12 | 24 => {
                self.need(2)?;
                let y = self.stack.pop().unwrap();
                let x = &mut self.stack[t - 2];
                match op {
                    10 => *x += y,
                    11 => *x -= y,
                    12 => *x /= y,
                    _ => *x *= y,
                }
            }
            14 => {
                self.need(1)?;
                self.stack[t - 1] *= -1.0;
            }
            18 => {
                self.need(1)?;
                self.stack.pop();
            }
            20 => {
                self.need(2)?;
                let idx = self.stack.pop().unwrap() as i32;
                let v = self.stack.pop().unwrap();
                if !(0..=32).contains(&idx) {
                    return Err("Type2 Charstring Parser: Parsing charstring failed.".into());
                }
                // (index 32 is past the C's array; read as written nowhere)
                if (idx as usize) < 32 {
                    self.trn[idx as usize] = v;
                }
            }
            21 => {
                self.need(1)?;
                let idx = self.stack[t - 1] as i32;
                if !(0..=32).contains(&idx) {
                    return Err("Type2 Charstring Parser: Parsing charstring failed.".into());
                }
                self.stack[t - 1] = self.trn.get(idx as usize).copied().unwrap_or(0.0);
            }
            22 => {
                self.need(4)?;
                let top = t - 3;
                if self.stack[top + 1] > self.stack[top + 2] {
                    self.stack[top - 1] = self.stack[top];
                }
                self.stack.truncate(top);
            }
            26 => {
                self.need(1)?;
                self.stack[t - 1] = self.stack[t - 1].sqrt();
            }
            27 => {
                self.need(1)?;
                if t + 1 > ARG_STACK_MAX {
                    return Err("Type2 Charstring Parser: Parsing charstring failed.".into());
                }
                self.stack.push(self.stack[t - 1]);
            }
            28 => {
                self.need(2)?;
                self.stack.swap(t - 2, t - 1);
            }
            29 => {
                self.need(2)?;
                let idx = self.stack[t - 1] as i32;
                if idx < 0 {
                    self.stack[t - 1] = self.stack[t - 2];
                } else {
                    self.need(idx as usize + 2)?;
                    self.stack[t - 1] = self.stack[t - idx as usize - 2];
                }
            }
            30 => {
                self.need(2)?;
                let j = self.stack.pop().unwrap() as i32;
                let n = self.stack.pop().unwrap() as i32;
                let top = self.stack.len();
                if n <= 0 || (top as i32) < n {
                    return Err("Type2 Charstring Parser: Parsing charstring failed.".into());
                }
                let seg = &mut self.stack[top - n as usize..];
                if j > 0 {
                    seg.rotate_right((j % n) as usize);
                } else {
                    seg.rotate_left(((-j) % n) as usize);
                }
            }
            23 => {
                if t + 1 > ARG_STACK_MAX {
                    return Err("Type2 Charstring Parser: Parsing charstring failed.".into());
                }
                self.stack.push(1.0);
            }
            _ => {
                return Err(format!(
                    "Type2 Charstring Parser: Unknown charstring operator: 0x0c{op:02x}"
                ))
            }
        }
        Ok(())
    }

    /// `get_subr` and the call: `id` biased by the INDEX's size.
    fn call(&mut self, global: bool) -> R<()> {
        let id = self.stack.pop().unwrap() as i32;
        let idx = if global { Some(self.gsubr) } else { self.subr }
            .ok_or("Type2 Charstring Parser: Subroutine called but no subroutine found.")?;
        let count = idx.count();
        let id = id
            + if count < 1240 {
                107
            } else if count < 33900 {
                1131
            } else {
                32768
            };
        if id < 0 || id as usize >= count {
            return Err(format!(
                "Type2 Charstring Parser: Invalid Subr index: {id} (max={count})"
            ));
        }
        let subr = idx.item(id as usize).to_vec();
        self.run(&subr)
    }

    /// `do_charstring`.
    fn run(&mut self, d: &[u8]) -> R<()> {
        if self.nest > 10 {
            return Err("Type2 Charstring Parser: Subroutine nested too deeply.".into());
        }
        self.nest += 1;
        let mut p = 0;
        while p < d.len() && !self.end && !self.ret {
            let b0 = d[p];
            if b0 == 255 {
                // get_fixed
                let q = d
                    .get(p + 1..p + 5)
                    .ok_or("Type2 Charstring Parser: Parsing charstring failed.")?;
                let i = (q[0] as i32) * 256 + q[1] as i32;
                let mut v = if i > 0x7fff { i - 0x10000 } else { i } as f64;
                v += ((q[2] as i32) * 256 + q[3] as i32) as f64 / 65536.0;
                if self.stack.len() + 1 > ARG_STACK_MAX {
                    return Err("Type2 Charstring Parser: Parsing charstring failed.".into());
                }
                self.stack.push(v);
                p += 5;
            } else if b0 == 11 {
                self.ret = true;
            } else if b0 == 29 || b0 == 10 {
                if self.stack.is_empty() {
                    return Err("Type2 Charstring Parser: Parsing charstring failed.".into());
                }
                self.call(b0 == 29)?;
                p += 1;
            } else if b0 == 12 {
                self.op2(d, &mut p)?;
            } else if b0 < 32 && b0 != 28 {
                self.op1(d, &mut p)?;
            } else {
                // get_integer
                let (v, q) = match b0 {
                    28 => {
                        let s = d
                            .get(p + 1..p + 3)
                            .ok_or("Type2 Charstring Parser: Parsing charstring failed.")?;
                        let v = (s[0] as i32) * 256 + s[1] as i32;
                        (if v > 0x7fff { v - 0x10000 } else { v }, p + 3)
                    }
                    32..=246 => (b0 as i32 - 139, p + 1),
                    247..=250 => {
                        let b1 = byte(d, p + 1)? as i32;
                        ((b0 as i32 - 247) * 256 + b1 + 108, p + 2)
                    }
                    _ => {
                        let b1 = byte(d, p + 1)? as i32;
                        (-(b0 as i32 - 251) * 256 - b1 - 108, p + 2)
                    }
                };
                if self.stack.len() + 1 > ARG_STACK_MAX {
                    return Err("Type2 Charstring Parser: Parsing charstring failed.".into());
                }
                self.stack.push(v as f64);
                p = q;
            }
        }
        self.ret = false;
        self.nest -= 1;
        Ok(())
    }
}

/// `cs_copy_charstring`: the charstring with its subroutines expanded, and
/// its advance width (`nominal + width`, else `default`).
fn copy_charstring(
    src: &[u8],
    gsubr: &Index,
    subr: Option<&Index>,
    trn: &mut [f64; 32],
    default_width: f64,
    nominal_width: f64,
) -> R<(Vec<u8>, f64)> {
    let mut cs = Cs {
        gsubr,
        subr,
        out: Vec::new(),
        stack: Vec::new(),
        trn: *trn,
        num_stems: 0,
        phase: 0,
        nest: 0,
        have_width: false,
        width: 0.0,
        end: false,
        ret: false,
    };
    cs.run(src)?;
    *trn = cs.trn;
    let wx = if cs.have_width {
        nominal_width + cs.width
    } else {
        default_width
    };
    Ok((cs.out, wx))
}

// ---- the font (cff.c) ----------------------------------------------------------

/// `cff_charsets`.
enum Charset {
    Glyphs(Vec<u16>),
    Ranges(Vec<(u16, u16)>),
}

impl Charset {
    /// `cff_charsets_lookup_gid`.
    fn gid(&self, sid: u16) -> u16 {
        if sid == 0 {
            return 0;
        }
        match self {
            Charset::Glyphs(g) => g.iter().position(|&s| s == sid).map_or(0, |i| i as u16 + 1),
            Charset::Ranges(r) => {
                let mut gid: u32 = 0;
                for &(first, n_left) in r {
                    if sid >= first && sid as u32 <= first as u32 + n_left as u32 {
                        return (gid + (sid - first) as u32 + 1) as u16;
                    }
                    gid += n_left as u32 + 1;
                }
                0
            }
        }
    }

    /// `cff_charsets_lookup_cid`.
    fn sid(&self, gid: u16) -> R<u16> {
        if gid == 0 {
            return Ok(0);
        }
        match self {
            Charset::Glyphs(g) => g
                .get(gid as usize - 1)
                .copied()
                .ok_or("Invalid GID.".into()),
            Charset::Ranges(r) => {
                let mut gid = gid as u32;
                for &(first, n_left) in r {
                    if gid <= n_left as u32 + 1 {
                        return Ok((gid + first as u32 - 1) as u16);
                    }
                    gid -= n_left as u32 + 1;
                }
                Err("Invalid GID".into())
            }
        }
    }
}

/// `cff_read_charsets`.
fn read_charset(d: &[u8], at: usize, num_glyphs: usize) -> R<Charset> {
    let format = byte(d, at)?;
    let mut p = at + 1;
    let mut count = num_glyphs as i64 - 1;
    match format {
        0 => {
            let mut g = Vec::new();
            for _ in 0..num_glyphs.saturating_sub(1) {
                g.push(pair(d, p)?);
                p += 2;
            }
            Ok(Charset::Glyphs(g))
        }
        1 | 2 => {
            let mut r = Vec::new();
            while count > 0 && r.len() < num_glyphs {
                let first = pair(d, p)?;
                let n_left = if format == 1 {
                    byte(d, p + 2)? as u16
                } else {
                    pair(d, p + 2)?
                };
                p += if format == 1 { 3 } else { 4 };
                count -= n_left as i64 + 1;
                r.push((first, n_left));
            }
            if count > 0 {
                return Err("Charset data possibly broken".into());
            }
            Ok(Charset::Ranges(r))
        }
        _ => Err("Unknown Charset format".into()),
    }
}

/// `cff_encoding_lookup` on the font's own (non-predefined) `Encoding`.
fn encoding_lookup(d: &[u8], at: usize, charset: &Charset, code: u8) -> R<u16> {
    let format = byte(d, at)?;
    let n = byte(d, at + 1)? as usize;
    let mut gid: u32 = 0;
    let supp_at;
    match format & 0x7f {
        0 => {
            supp_at = at + 2 + n;
            for i in 0..n {
                if byte(d, at + 2 + i)? == code {
                    gid = i as u32 + 1;
                    break;
                }
            }
        }
        1 => {
            supp_at = at + 2 + 2 * n;
            let mut found = false;
            for i in 0..n {
                let (first, left) = (byte(d, at + 2 + 2 * i)?, byte(d, at + 3 + 2 * i)?);
                if code >= first && code as u32 <= first as u32 + left as u32 {
                    gid += (code - first) as u32 + 1;
                    found = true;
                    break;
                }
                gid += left as u32 + 1;
            }
            if !found {
                gid = 0;
            }
        }
        _ => return Err("Unknown Encoding format.".into()),
    }
    if gid == 0 && format & 0x80 != 0 {
        let ns = byte(d, supp_at)? as usize;
        for i in 0..ns {
            let q = supp_at + 1 + 3 * i;
            if byte(d, q)? == code {
                gid = charset.gid(pair(d, q + 1)?) as u32;
                break;
            }
        }
    }
    Ok(gid as u16)
}

/// A non-CID CFF font as `cff_open` and the readers leave it.
struct Font {
    major: u8,
    minor: u8,
    name: Vec<u8>,
    top: Dict,
    strings: Index,
    gsubr: Index,
    charset: Option<Charset>,
    private: Option<Dict>,
    subrs: Option<Index>,
}

impl Font {
    /// `cff_open(.., 0)`, `cff_read_charsets`, `cff_read_private`,
    /// `cff_read_subrs`; `Err` for what xdvipdfmx refuses (a CID-keyed
    /// font among them).
    fn open(cff: &[u8]) -> R<Font> {
        let (major, minor, hdr) = (byte(cff, 0)?, byte(cff, 1)?, byte(cff, 2)?);
        let offsize = byte(cff, 3)?;
        if !(1..=4).contains(&offsize) {
            return Err("invalid offsize data".into());
        }
        if major > 1 || minor > 0 {
            return Err(format!("CFF version {major}.{minor} not supported."));
        }
        let (names, p) = Index::read(cff, hdr as usize)?;
        if names.count() == 0 {
            return Err("Invalid CFF fontset index number.".into());
        }
        let name = names.item(0).to_vec();
        let (tops, p) = Index::read(cff, p)?;
        if tops.count() == 0 {
            return Err("CFF Top DICT not exist...".into());
        }
        let top = Dict::unpack(tops.item(0))?;
        if top.known("CharstringType") && top.get("CharstringType", 0)? != 2.0 {
            return Err("Only Type 2 Charstrings supported...".into());
        }
        if top.known("SyntheticBase") {
            return Err("CFF Synthetic font not supported.".into());
        }
        let (strings, gsubr_at) = Index::read(cff, p)?;
        let num_glyphs = pair(cff, top.get("CharStrings", 0)? as usize)? as usize;
        if top.known("ROS") {
            return Err("a CID-keyed CFF font".into());
        }
        let charset = match top.known("charset").then(|| top.get("charset", 0)) {
            Some(Ok(o)) if o > 2.0 => Some(read_charset(cff, o as usize, num_glyphs)?),
            _ => None,
        };
        let private = if top.known("Private") && top.get("Private", 0)? as i32 > 0 {
            let size = top.get("Private", 0)? as usize;
            let off = top.get("Private", 1)? as usize;
            let data = cff.get(off..off + size).ok_or("reading file failed")?;
            Some(Dict::unpack(data)?)
        } else {
            None
        };
        let (gsubr, _) = Index::read(cff, gsubr_at)?;
        let subrs = match &private {
            Some(pd) if pd.known("Subrs") => {
                let off = top.get("Private", 1)? as i64 + pd.get("Subrs", 0)? as i64;
                Some(Index::read(cff, off as usize)?.0)
            }
            _ => None,
        };
        Ok(Font {
            major,
            minor,
            name,
            top,
            strings,
            gsubr,
            charset,
            private,
            subrs,
        })
    }

    /// `cff_get_string`.
    fn string(&self, sid: u16) -> Option<Vec<u8>> {
        let sid = sid as usize;
        if sid < STDSTR_MAX {
            Some(STDSTR[sid].as_bytes().to_vec())
        } else if sid - STDSTR_MAX < self.strings.count() {
            Some(self.strings.item(sid - STDSTR_MAX).to_vec())
        } else {
            None
        }
    }

    /// `cff_get_sid`: the String INDEX first, then the standard strings;
    /// -1 (as `s_SID`, 65535) for none.
    fn sid(&self, s: &[u8]) -> u16 {
        for i in 0..self.strings.count() {
            if self.strings.item(i) == s {
                return (i + STDSTR_MAX) as u16;
            }
        }
        STDSTR
            .iter()
            .position(|n| n.as_bytes() == s)
            .map_or(u16::MAX, |i| i as u16)
    }

    fn charset(&self) -> R<&Charset> {
        self.charset
            .as_ref()
            .ok_or_else(|| "Predefined CFF charsets not supported yet".into())
    }
}

/// `cff_add_string` into the new String INDEX.
fn add_string(strings: &mut Index, s: &[u8], unique: bool) -> u16 {
    if unique {
        if let Some(i) = STDSTR.iter().position(|n| n.as_bytes() == s) {
            return i as u16;
        }
        for i in 0..strings.count() {
            if strings.item(i) == s {
                return (i + STDSTR_MAX) as u16;
            }
        }
    }
    strings.push(s);
    (strings.count() - 1 + STDSTR_MAX) as u16
}

/// The CFF table of face `index` of an OpenType file, when xdvipdfmx opens
/// it as `Type1C` (`pdf_font_open_type1c`: a PostScript-flavoured sfnt with
/// a non-CID `CFF ` table and a `post` table for `tt_get_fontdesc`), and
/// the font's name (its Name INDEX entry).
pub fn open(data: &[u8], index: u32) -> Option<(&[u8], Vec<u8>)> {
    use super::tounicode::table;
    // (pdf_font_load_type1c reads the table directory at 0 and wants a
    // PostScript-flavoured sfnt: not a collection)
    if data.get(0..4)? != b"OTTO" || index != 0 {
        return None;
    }
    table(data, index, b"post")?;
    let cff = table(data, index, b"CFF ")?;
    let f = Font::open(cff).ok()?;
    (!f.name.is_empty()).then_some((cff, f.name.clone()))
}

/// The font's built-in encoding as glyph names (`.notdef` where none):
/// what `pdf_font_load_type1c` reads for codes without an `.enc` file
/// (`cff_encoding_lookup`, then the glyph's name). `None` where xdvipdfmx
/// stops (a predefined encoding or charset).
pub fn builtin_encoding(cff: &[u8]) -> Option<Vec<Vec<u8>>> {
    let f = Font::open(cff).ok()?;
    let at = match f.top.known("Encoding").then(|| f.top.get("Encoding", 0)) {
        Some(Ok(o)) if o > 1.0 => o as usize,
        _ => return None,
    };
    let charset = f.charset().ok()?;
    let mut out = Vec::with_capacity(256);
    for code in 0..=255u8 {
        let gid = encoding_lookup(cff, at, charset, code).ok()?;
        let name = f.string(charset.sid(gid).ok()?);
        out.push(name.unwrap_or_else(|| b".notdef".to_vec()));
    }
    Some(out)
}

/// What xdvipdfmx writes for the font.
pub struct Subset {
    /// The `FontFile3` program; its Name INDEX holds `tag+name`.
    pub program: Vec<u8>,
    /// `Widths` of codes 0–255 (scaled by the `FontMatrix`, not rounded).
    pub widths: [f64; 256],
    /// The codes left used: a code whose glyph is missing, or that shares
    /// a glyph with an earlier code, is dropped (`usedchars[code] = 0`),
    /// for `FirstChar`/`LastChar`, `Widths` and the shared encoding.
    pub used: [bool; 256],
    /// `/CharSet`: `/name` for each glyph kept, in code order.
    pub charset: Vec<u8>,
    /// The Private DICT's `StdVW`, the descriptor's `/StemV`.
    pub std_vw: Option<f64>,
    /// The glyphs in the subset, `.notdef` included (`Widths` is `[0]`
    /// and `FirstChar`/`LastChar` 0 when only `.notdef`).
    pub glyphs: usize,
}

/// `pdf_font_load_type1c` for the `used` codes with the glyph names `enc`
/// (an `.enc` file's, or [`builtin_encoding`]'s), the subset named
/// `fullname` (`tag+name`).
pub fn subset(cff: &[u8], enc: &[Vec<u8>], used: &[bool; 256], fullname: &[u8]) -> R<Subset> {
    let mut font = Font::open(cff)?;
    let mut used = *used;
    let mut new_strings = Index::default();
    let mut charset: Vec<u16> = Vec::new();
    let mut supps: Vec<(u8, u16)> = Vec::new();
    let cs_at = font.top.get("CharStrings", 0)? as usize;
    let (cs_idx, _) = Index::read(cff, cs_at)?;
    if cs_idx.count() < 2 {
        return Err("No valid charstring data found.".into());
    }
    let std_vw = match &font.private {
        Some(p) if p.known("StdVW") => Some(p.get("StdVW", 0)?),
        _ => None,
    };
    let pw = |k: &str| match &font.private {
        Some(p) if p.known(k) => p.get(k, 0),
        _ => Ok(0.0),
    };
    let (default_width, nominal_width) = (pw("defaultWidthX")?, pw("nominalWidthX")?);
    let mut trn = [0.0; 32];
    let mut charstrings = Index::default();
    let (cs, notdef_width) = copy_charstring(
        cs_idx.item(0),
        &font.gsubr,
        font.subrs.as_ref(),
        &mut trn,
        default_width,
        nominal_width,
    )?;
    charstrings.push(&cs);
    let mut widths = [notdef_width; 256];
    let mut pdfcharset = Vec::new();
    let is_notdef = |n: &[u8]| n == b".notdef";
    for code in 0..256 {
        let Some(name) = enc.get(code) else { continue };
        if !used[code] || is_notdef(name) {
            continue;
        }
        let sid_orig = font.sid(name);
        let sid = if (sid_orig as usize) < STDSTR_MAX {
            sid_orig
        } else {
            add_string(&mut new_strings, name, false)
        };
        if charset.contains(&sid) {
            supps.push((code as u8, sid));
            used[code] = false;
            continue;
        }
        let gid = font.charset()?.gid(sid_orig);
        if gid == 0 {
            // "Glyph missing in font": set unused for the encoding
            used[code] = false;
            continue;
        }
        pdfcharset.push(b'/');
        pdfcharset.extend_from_slice(name);
        let src = cs_idx
            .offset
            .get(gid as usize + 1)
            .map(|_| cs_idx.item(gid as usize))
            .ok_or("Invalid glyph index")?;
        if src.len() > 65536 {
            return Err(format!("Charstring too long: gid={gid}"));
        }
        let (cs, wx) = copy_charstring(
            src,
            &font.gsubr,
            font.subrs.as_ref(),
            &mut trn,
            default_width,
            nominal_width,
        )?;
        widths[code] = wx;
        charstrings.push(&cs);
        charset.push(sid);
    }
    // the new Encoding: format 1 ranges of the codes kept
    let mut ranges: Vec<(u8, u8)> = Vec::new();
    let mut code = 0;
    while code < 256 {
        let keep = |c: usize| used[c] && enc.get(c).is_some_and(|n| !is_notdef(n));
        if !keep(code) {
            code += 1;
            continue;
        }
        let first = code;
        let mut n_left = 0u8;
        code += 1;
        while code < 256 && keep(code) {
            n_left = n_left.wrapping_add(1);
            code += 1;
        }
        ranges.push((first as u8, n_left));
        code += 1;
    }
    let num_glyphs = charstrings.count();
    // cff_dict_update: the DICTs' strings into the new String INDEX
    for e in font.top.0.iter_mut() {
        if e.values.is_empty() {
            continue;
        }
        match arg_type(e.id) {
            Arg::Sid => {
                let s = sid_string(&font.strings, e.values[0]);
                e.values[0] = add_string(&mut new_strings, &s, true) as f64;
            }
            Arg::Ros => {
                for v in e.values.iter_mut().take(2) {
                    let s = sid_string(&font.strings, *v);
                    *v = add_string(&mut new_strings, &s, true) as f64;
                }
            }
            _ => {}
        }
    }
    font.strings = new_strings;
    let mut top = font.top.clone();
    top.remove("UniqueID");
    top.remove("XUID");
    if !top.known("Encoding") {
        top.add("Encoding", 1)?;
    }
    let top_len = top.pack()?.len();
    let mut private = font.private.clone();
    let mut private_size = 0;
    if let Some(p) = private.as_mut() {
        p.remove("Subrs");
        private_size = p.pack()?.len();
    }
    // the name, header and the INDEXes before the encoding
    let mut names = Index::default();
    if fullname.len() > 127 {
        return Err("FontName string length too large...".into());
    }
    names.push(fullname);
    let mut topidx = Index::default();
    topidx.push(&vec![0; top_len]);
    let mut out = vec![font.major, font.minor, 4, 4];
    names.pack(&mut out);
    let top_at = out.len();
    out.resize(top_at + topidx.size(), 0);
    font.strings.pack(&mut out);
    Index::default().pack(&mut out); // no global subroutines
    top.set("Encoding", 0, out.len() as f64)?;
    out.push(if supps.is_empty() { 1 } else { 0x81 });
    out.push(ranges.len() as u8);
    for (first, n_left) in &ranges {
        out.extend_from_slice(&[*first, *n_left]);
    }
    if !supps.is_empty() {
        out.push(supps.len() as u8);
        for (c, g) in &supps {
            out.push(*c);
            out.extend_from_slice(&g.to_be_bytes());
        }
    }
    top.set("charset", 0, out.len() as f64)?;
    out.push(0);
    for s in &charset {
        out.extend_from_slice(&s.to_be_bytes());
    }
    top.set("CharStrings", 0, out.len() as f64)?;
    charstrings.pack(&mut out);
    top.set("Private", 1, out.len() as f64)?;
    if let Some(p) = &private {
        if private_size > 0 {
            out.extend_from_slice(&p.pack()?);
        }
    }
    top.set("Private", 0, private_size as f64)?;
    let mut topidx = Index::default();
    topidx.push(&top.pack()?);
    let mut packed = Vec::new();
    topidx.pack(&mut packed);
    out[top_at..top_at + packed.len()].copy_from_slice(&packed);
    // add_SimpleMetrics: the widths relative to 1000 units
    let scaling = if font.top.known("FontMatrix") {
        1000.0 * font.top.get("FontMatrix", 0)?
    } else {
        1.0
    };
    if num_glyphs > 1 {
        for c in 0..256 {
            if used[c] {
                widths[c] *= scaling;
            }
        }
    }
    Ok(Subset {
        program: out,
        widths,
        used,
        charset: pdfcharset,
        std_vw,
        glyphs: num_glyphs,
    })
}

/// `cff_get_string` of a DICT's SID value (empty where the C's would be
/// NULL).
fn sid_string(strings: &Index, v: f64) -> Vec<u8> {
    let sid = v as u16 as usize;
    if sid < STDSTR_MAX {
        STDSTR[sid].as_bytes().to_vec()
    } else if sid - STDSTR_MAX < strings.count() {
        strings.item(sid - STDSTR_MAX).to_vec()
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reals_as_printf_writes_them() {
        assert_eq!(fmt_g13(0.001), "0.001");
        assert_eq!(fmt_g13(0.000001), "1e-06");
        assert_eq!(fmt_g13(0.039625), "0.039625");
        assert_eq!(fmt_g13(1234567890123.0), "1234567890123");
        assert_eq!(fmt_g13(12345678901234.0), "1.234567890123e+13");
        let mut v = Vec::new();
        pack_real(&mut v, -0.001);
        assert_eq!(v, [30, 0xe0, 0xa0, 0x01, 0xff]);
        let mut v = Vec::new();
        pack_real(&mut v, 0.000001);
        assert_eq!(v, [30, 0x1c, 0x06, 0xff]);
    }

    #[test]
    fn dict_round_trip() {
        let d = Dict::unpack(&[0x8b, 0xf7, 0x00, 0x1e, 0x1a, 0x5f, 12, 7]).unwrap();
        assert_eq!(d.0.len(), 1);
        assert_eq!(d.0[0].values, [0.0, 108.0, 1.5]);
    }
}
