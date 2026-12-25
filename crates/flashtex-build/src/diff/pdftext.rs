//! The glyphs of a PDF itself, read from its pages' content streams: what
//! `flashtex diff` compares in Unicode mode, where the engine's export is
//! a run of its own that sends no display list (XeTeX writes the PDF), and
//! the fonts are OpenType ones drawn by glyph id.
//!
//! - Text: the text operators (`Tf`, `Tm`, `Td`, `TJ`, ...) under the
//!   graphics state's matrix, each glyph placed as PDF 1.7 §9.4.4 places
//!   it, its advance from the font's `/W` (CID fonts, `/DW` by default) or
//!   `/Widths`, its text from the font's `/ToUnicode` CMap (`bfchar`,
//!   `bfrange`, a ligature's several characters), else from its encoding's
//!   glyph names (`/Differences`, the legacy TFM fonts of math), else
//!   `⟨BaseFont:code⟩`, so that an unmapped glyph still compares equal to
//!   itself.
//! - Images: an image XObject is one word, keyed by its stream's SHA-256
//!   and drawn size; a form XObject is read for its text, and one with no
//!   text (a vector figure, an included PDF page of drawing only) is one
//!   word keyed the same way.
//! - Vertical writing (`Identity-V`): each glyph placed by its `/W2` entry
//!   or `/DW2` (PDF 1.7 §9.7.4.3), its line running down its text space.
//! - Refused, with a message: a font with another encoding, and content
//!   that cannot be decoded.
//!
//! Malformed input is an error or is skipped, never a panic: a stream is
//! read by bounded loops over its bytes, every number is checked.

use super::words::{place, GlyphPage, Turn, G};
use flashtex_pdf::reader::{Obj, PdfFile};
use std::collections::{BTreeMap, HashMap};

type Dict = BTreeMap<String, Obj>;
type M = [f64; 6];

const IDENTITY: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
/// The deepest nesting of form XObjects followed.
const MAX_DEPTH: usize = 8;
/// The most code → text entries one CMap may give (a full two-byte map is
/// 65 536; the cap keeps a hostile `bfrange` from exhausting memory).
const MAX_CMAP: usize = 1 << 18;
/// The most glyphs read from one page (far beyond any real page).
const MAX_GLYPHS: usize = 1 << 20;

pub(crate) fn mul(m: &M, n: &M) -> M {
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

fn apply(m: &M, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

// ---------------------------------------------------------------- tokens

/// A content stream's (or a CMap's) tokens.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    Num(f64),
    Str(Vec<u8>),
    Name(String),
    Arr(Vec<Tok>),
    /// A dictionary's tokens (only skipped over).
    Dict,
    Op(String),
}

pub(crate) struct Lexer<'a> {
    b: &'a [u8],
    pub(crate) pos: usize,
}

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0')
}

fn is_delim(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(b: &'a [u8]) -> Lexer<'a> {
        Lexer { b, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while let Some(&c) = self.b.get(self.pos) {
            if is_ws(c) {
                self.pos += 1;
            } else if c == b'%' {
                while self
                    .b
                    .get(self.pos)
                    .is_some_and(|&c| c != b'\n' && c != b'\r')
                {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    /// The next token, `None` at the end. Arrays nest (to a bounded
    /// depth); a dictionary is skipped and returned as [`Tok::Dict`].
    pub(crate) fn next(&mut self) -> Option<Tok> {
        self.token(0)
    }

    fn token(&mut self, depth: usize) -> Option<Tok> {
        self.skip_ws();
        let c = *self.b.get(self.pos)?;
        match c {
            b'(' => Some(Tok::Str(self.literal())),
            b'<' if self.b.get(self.pos + 1) == Some(&b'<') => {
                self.pos += 2;
                // Skip to the matching `>>`, nested dictionaries and
                // strings included.
                let mut level = 1usize;
                while level > 0 {
                    self.skip_ws();
                    match (self.b.get(self.pos), self.b.get(self.pos + 1)) {
                        (None, _) => break,
                        (Some(b'>'), Some(b'>')) => {
                            self.pos += 2;
                            level -= 1;
                        }
                        (Some(b'<'), Some(b'<')) => {
                            self.pos += 2;
                            level += 1;
                        }
                        _ => {
                            if depth < 32 {
                                self.token(depth + 1)?;
                            } else {
                                self.pos += 1;
                            }
                        }
                    }
                }
                Some(Tok::Dict)
            }
            b'<' => Some(Tok::Str(self.hex())),
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    match self.b.get(self.pos) {
                        None => break,
                        Some(b']') => {
                            self.pos += 1;
                            break;
                        }
                        _ => {}
                    }
                    if depth >= 32 {
                        self.pos += 1;
                        continue;
                    }
                    match self.token(depth + 1) {
                        Some(t) => items.push(t),
                        None => break,
                    }
                }
                Some(Tok::Arr(items))
            }
            b'/' => {
                self.pos += 1;
                let start = self.pos;
                while self
                    .b
                    .get(self.pos)
                    .is_some_and(|&c| !is_ws(c) && !is_delim(c))
                {
                    self.pos += 1;
                }
                Some(Tok::Name(name_of(&self.b[start..self.pos])))
            }
            b')' | b'>' | b']' | b'{' | b'}' => {
                // Stray delimiters: an operator of their own, ignored.
                self.pos += 1;
                Some(Tok::Op((c as char).to_string()))
            }
            _ => {
                let start = self.pos;
                while self
                    .b
                    .get(self.pos)
                    .is_some_and(|&c| !is_ws(c) && !is_delim(c))
                {
                    self.pos += 1;
                }
                let word = &self.b[start..self.pos];
                if let Some(n) = std::str::from_utf8(word)
                    .ok()
                    .filter(|w| {
                        w.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c))
                            && w.chars().all(|c| c.is_ascii_digit() || "+-.".contains(c))
                    })
                    .and_then(|w| w.parse::<f64>().ok())
                    .filter(|n| n.is_finite())
                {
                    return Some(Tok::Num(n));
                }
                Some(Tok::Op(String::from_utf8_lossy(word).into_owned()))
            }
        }
    }

    fn literal(&mut self) -> Vec<u8> {
        self.pos += 1;
        let mut out = Vec::new();
        let mut level = 1usize;
        while let Some(&c) = self.b.get(self.pos) {
            self.pos += 1;
            match c {
                b'(' => {
                    level += 1;
                    out.push(c);
                }
                b')' => {
                    level -= 1;
                    if level == 0 {
                        break;
                    }
                    out.push(c);
                }
                b'\\' => {
                    let Some(&e) = self.b.get(self.pos) else {
                        break;
                    };
                    self.pos += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'\r' => {
                            if self.b.get(self.pos) == Some(&b'\n') {
                                self.pos += 1;
                            }
                        }
                        b'\n' => {}
                        b'0'..=b'7' => {
                            let mut v = (e - b'0') as u32;
                            for _ in 0..2 {
                                match self.b.get(self.pos) {
                                    Some(&d @ b'0'..=b'7') => {
                                        v = v * 8 + (d - b'0') as u32;
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(v as u8);
                        }
                        other => out.push(other),
                    }
                }
                _ => out.push(c),
            }
        }
        out
    }

    fn hex(&mut self) -> Vec<u8> {
        self.pos += 1;
        let mut out = Vec::new();
        let mut half: Option<u8> = None;
        while let Some(&c) = self.b.get(self.pos) {
            self.pos += 1;
            let v = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                b'>' => break,
                _ => continue,
            };
            match half.take() {
                Some(h) => out.push(h << 4 | v),
                None => half = Some(v),
            }
        }
        if let Some(h) = half {
            out.push(h << 4);
        }
        out
    }

    /// After `ID`: past the inline image's data and its `EI`.
    pub(crate) fn skip_inline_image(&mut self) {
        // One white-space byte follows ID; the data ends at "EI" between
        // white space (or the stream's end).
        self.pos += 1;
        while self.pos + 1 < self.b.len() {
            if self.b[self.pos] == b'E'
                && self.b[self.pos + 1] == b'I'
                && self.pos > 0
                && is_ws(self.b[self.pos - 1])
                && self
                    .b
                    .get(self.pos + 2)
                    .is_none_or(|&c| is_ws(c) || is_delim(c))
            {
                self.pos += 2;
                return;
            }
            self.pos += 1;
        }
        self.pos = self.b.len();
    }
}

/// A name's `#xx` escapes decoded.
fn name_of(raw: &[u8]) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'#' && i + 2 < raw.len() {
            if let Ok(v) = u8::from_str_radix(&String::from_utf8_lossy(&raw[i + 1..i + 3]), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ----------------------------------------------------------------- CMaps

/// UTF-16BE to a string (unpaired surrogates as U+FFFD).
fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .chunks(2)
        .map(|c| {
            if c.len() == 2 {
                u16::from_be_bytes([c[0], c[1]])
            } else {
                c[0] as u16
            }
        })
        .collect();
    char::decode_utf16(units)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

fn code_of(b: &[u8]) -> Option<u32> {
    if b.is_empty() || b.len() > 4 {
        return None;
    }
    Some(b.iter().fold(0u32, |v, &c| v << 8 | c as u32))
}

/// A `/ToUnicode` CMap's map from codes to text: `bfchar` entries and
/// `bfrange` ones (a start text whose last UTF-16 unit counts up, or an
/// array of texts). Unreadable entries are skipped; at most [`MAX_CMAP`].
pub(super) fn parse_to_unicode(data: &[u8]) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let mut lx = Lexer::new(data);
    let mut toks: Vec<Tok> = Vec::new();
    while let Some(t) = lx.next() {
        match t {
            Tok::Op(op) if op == "endbfchar" => {
                for pair in toks.chunks(2) {
                    if let [Tok::Str(src), Tok::Str(dst)] = pair {
                        if let Some(c) = code_of(src) {
                            if map.len() < MAX_CMAP {
                                map.insert(c, utf16(dst));
                            }
                        }
                    }
                }
                toks.clear();
            }
            Tok::Op(op) if op == "endbfrange" => {
                for triple in toks.chunks(3) {
                    let [Tok::Str(lo), Tok::Str(hi), dst] = triple else {
                        continue;
                    };
                    let (Some(lo), Some(hi)) = (code_of(lo), code_of(hi)) else {
                        continue;
                    };
                    if hi < lo || hi - lo > 0xFFFF {
                        continue;
                    }
                    match dst {
                        Tok::Str(d) if d.len() >= 2 => {
                            let n = d.len();
                            let last = u16::from_be_bytes([d[n - 2], d[n - 1]]);
                            for (k, code) in (lo..=hi).enumerate() {
                                if map.len() >= MAX_CMAP {
                                    break;
                                }
                                let Some(v) = last.checked_add(k as u16) else {
                                    break;
                                };
                                let mut b = d[..n - 2].to_vec();
                                b.extend_from_slice(&v.to_be_bytes());
                                map.insert(code, utf16(&b));
                            }
                        }
                        Tok::Arr(items) => {
                            for (code, t) in (lo..=hi).zip(items) {
                                if let Tok::Str(d) = t {
                                    if map.len() < MAX_CMAP {
                                        map.insert(code, utf16(d));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                toks.clear();
            }
            Tok::Op(op) if op.starts_with("begin") || op.starts_with("end") => toks.clear(),
            Tok::Op(_) | Tok::Dict | Tok::Name(_) => toks.clear(),
            t => {
                if toks.len() < 3 * 100_000 {
                    toks.push(t);
                }
            }
        }
    }
    map
}

/// A CID font's `/W`: `c [w1 w2 ...]` (widths from c on) and
/// `c_first c_last w`, in thousandths of an em.
pub(super) fn parse_cid_widths(w: &[Obj], file: &PdfFile) -> HashMap<u32, f64> {
    let num = |o: &Obj| -> Option<f64> {
        file.resolve(o)
            .as_number()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite())
    };
    let mut out = HashMap::new();
    let mut i = 0;
    while i < w.len() {
        let Some(first) = num(&w[i]).filter(|v| *v >= 0.0 && *v < 1e7) else {
            i += 1;
            continue;
        };
        let first = first as u32;
        match w.get(i + 1).map(|o| file.resolve(o)) {
            Some(Obj::Array(ws)) => {
                for (k, x) in ws.iter().enumerate() {
                    if let Some(v) = num(x) {
                        if out.len() < MAX_CMAP {
                            out.insert(first.saturating_add(k as u32), v);
                        }
                    }
                }
                i += 2;
            }
            Some(o) => {
                let (Some(last), Some(v)) = (num(o), w.get(i + 2).and_then(num)) else {
                    i += 2;
                    continue;
                };
                let last = last.clamp(0.0, 1e7) as u32;
                if last >= first && last - first <= 0xFFFF {
                    for c in first..=last {
                        if out.len() < MAX_CMAP {
                            out.insert(c, v);
                        }
                    }
                }
                i += 3;
            }
            None => break,
        }
    }
    out
}

/// A CID font's `/W2`: `c [w1y vx vy ...]` and `c_first c_last w1y vx vy`,
/// as each code's vertical advance `w1y` (its position vector places the
/// glyph across its line, which is not compared).
pub(super) fn parse_cid_vertical(w: &[Obj], file: &PdfFile) -> HashMap<u32, f64> {
    let num = |o: Option<&Obj>| number(file, o);
    let code = |o: Option<&Obj>| {
        num(o)
            .filter(|v| (0.0..=65535.0).contains(v))
            .map(|v| v as u32)
    };
    let mut out = HashMap::new();
    let mut i = 0;
    while i < w.len() {
        let Some(first) = code(w.get(i)) else {
            i += 1;
            continue;
        };
        if let Some(Obj::Array(ws)) = w.get(i + 1).map(|o| file.resolve(o)) {
            for (k, x) in ws.chunks(3).take(MAX_CMAP).enumerate() {
                if let Some(v) = num(x.first()) {
                    out.insert(first + k as u32, v);
                }
            }
            i += 2;
        } else {
            if let (Some(last), Some(v)) = (code(w.get(i + 1)), num(w.get(i + 2))) {
                out.extend((first..=last).map(|c| (c, v)));
            }
            i += 5;
        }
    }
    out
}

// ----------------------------------------------------------------- fonts

/// What text extraction needs of a font.
pub(super) struct Font {
    /// The base font's name without a subset's tag (`ABCDEF+`).
    name: String,
    /// Two-byte codes (a Type 0 font with an `Identity` encoding).
    two_bytes: bool,
    /// Code → advance, in text space units per unit of font size.
    widths: HashMap<u32, f64>,
    default_width: Option<f64>,
    /// A vertical font (`Identity-V`): its codes' advances down the line
    /// (negative), in the same units, and the default one.
    vertical: Option<(HashMap<u32, f64>, f64)>,
    to_unicode: HashMap<u32, String>,
    /// Code → glyph name, from the encoding's `/Differences` (simple fonts).
    names: HashMap<u32, String>,
    standard: bool,
    ascent: f64,
    descent: f64,
    /// Type 3: the glyph space's x scale (FontMatrix a), else 0.001.
    scale: f64,
}

/// The `/MCID` in a marked content's dictionary.
fn mcid(dict: &[u8]) -> Option<i32> {
    let key = b"/MCID";
    let at = dict.windows(key.len()).position(|w| w == key)? + key.len();
    match Lexer::new(&dict[at..]).next()? {
        Tok::Num(n) => Some(n as i32),
        _ => None,
    }
}

/// The colour `g`, `rg` or `k` sets.
fn rgb(ops: &[Tok]) -> [u8; 3] {
    let n: Vec<f64> = (ops.iter())
        .filter_map(|t| match t {
            Tok::Num(n) => Some(n.clamp(0.0, 1.0)),
            _ => None,
        })
        .collect();
    let c = match n[..] {
        [g] => [g; 3],
        [r, g, b] => [r, g, b],
        [c, m, y, k] => [c, m, y].map(|v| (1.0 - v) * (1.0 - k)),
        _ => [0.0; 3],
    };
    c.map(|v| (v * 255.0).round() as u8)
}

fn number(file: &PdfFile, o: Option<&Obj>) -> Option<f64> {
    o.map(|o| file.resolve(o))
        .and_then(Obj::as_number)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

impl Font {
    pub(super) fn read(file: &PdfFile, d: &Dict) -> Result<Font, String> {
        let subtype = file.get(d, "Subtype").and_then(Obj::as_name).unwrap_or("");
        let base = file
            .get(d, "BaseFont")
            .and_then(Obj::as_name)
            .unwrap_or("font");
        let name = match base.split_once('+') {
            Some((tag, rest)) if tag.len() == 6 && tag.bytes().all(|c| c.is_ascii_uppercase()) => {
                rest.to_string()
            }
            _ => base.to_string(),
        };
        let to_unicode = file
            .get(d, "ToUnicode")
            .and_then(|o| file.decode_stream(o).ok())
            .map(|b| parse_to_unicode(&b))
            .unwrap_or_default();
        let mut f = Font {
            name,
            two_bytes: false,
            widths: HashMap::new(),
            default_width: None,
            vertical: None,
            to_unicode,
            names: HashMap::new(),
            standard: false,
            ascent: 0.75,
            descent: 0.25,
            scale: 0.001,
        };
        let descriptor = |fd: Option<&Obj>, f: &mut Font| {
            if let Some(fd) = fd.map(|o| file.resolve(o)).and_then(Obj::as_dict) {
                if let Some(a) = number(file, fd.get("Ascent")).filter(|a| *a > 0.0) {
                    f.ascent = (a / 1000.0).clamp(0.3, 1.5);
                }
                if let Some(dsc) = number(file, fd.get("Descent")) {
                    f.descent = (dsc.abs() / 1000.0).clamp(0.0, 1.0);
                }
            }
        };
        if subtype == "Type0" {
            let enc = file.get(d, "Encoding");
            let mut vertical = false;
            match enc.and_then(Obj::as_name) {
                Some("Identity-H") => f.two_bytes = true,
                Some("Identity-V") => {
                    f.two_bytes = true;
                    vertical = true;
                    f.vertical = Some((HashMap::new(), -1.0));
                }
                other => {
                    return Err(format!(
                        "font {}: encoding {} is not read (only Identity-H and Identity-V)",
                        f.name,
                        other.unwrap_or("(an embedded CMap)")
                    ))
                }
            }
            let cid = file
                .get(d, "DescendantFonts")
                .and_then(Obj::as_array)
                .and_then(|a| a.first())
                .and_then(|o| file.resolve(o).as_dict());
            if let Some(cid) = cid {
                f.default_width = Some(number(file, cid.get("DW")).unwrap_or(1000.0) / 1000.0);
                if let Some(w) = file.get(cid, "W").and_then(Obj::as_array) {
                    f.widths = parse_cid_widths(w, file)
                        .into_iter()
                        .map(|(c, v)| (c, v / 1000.0))
                        .collect();
                }
                if vertical {
                    let default = file
                        .get(cid, "DW2")
                        .and_then(Obj::as_array)
                        .and_then(|a| number(file, a.get(1)))
                        .unwrap_or(-1000.0);
                    let own = file
                        .get(cid, "W2")
                        .and_then(Obj::as_array)
                        .map(|w| parse_cid_vertical(w, file))
                        .unwrap_or_default();
                    let own = own.into_iter().map(|(c, v)| (c, v / 1000.0)).collect();
                    f.vertical = Some((own, default / 1000.0));
                }
                descriptor(cid.get("FontDescriptor"), &mut f);
            }
            return Ok(f);
        }
        if subtype == "Type3" {
            if let Some(m) = file.get(d, "FontMatrix").and_then(Obj::as_array) {
                if let Some(a) = m.first().and_then(|o| number(file, Some(o))) {
                    f.scale = a;
                }
            }
        }
        let first = number(file, d.get("FirstChar"))
            .unwrap_or(0.0)
            .clamp(0.0, 255.0) as u32;
        if let Some(ws) = file.get(d, "Widths").and_then(Obj::as_array) {
            for (k, w) in ws.iter().take(256).enumerate() {
                if let Some(v) = number(file, Some(w)) {
                    f.widths.insert(first + k as u32, v * f.scale);
                }
            }
        }
        descriptor(d.get("FontDescriptor"), &mut f);
        match file.get(d, "Encoding") {
            Some(Obj::Name(n)) => f.standard = n != "Symbol",
            Some(Obj::Dict(enc)) => {
                f.standard = true;
                if let Some(diffs) = file.get(enc, "Differences").and_then(Obj::as_array) {
                    let mut code = 0u32;
                    for o in diffs {
                        match file.resolve(o) {
                            Obj::Number(n) => {
                                code = n.parse::<f64>().unwrap_or(0.0).clamp(0.0, 255.0) as u32
                            }
                            Obj::Name(g) => {
                                if code < 256 {
                                    f.names.insert(code, g.clone());
                                }
                                code += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
            // No encoding: the font's own (a TeX font's, whose names the
            // PDF does not give): codes are read as ASCII where they are
            // letters and digits.
            _ => f.standard = subtype != "Type3",
        }
        Ok(f)
    }

    /// The codes of a string shown in this font.
    fn codes(&self, s: &[u8]) -> Vec<u32> {
        if self.two_bytes {
            s.chunks(2)
                .map(|c| {
                    if c.len() == 2 {
                        u16::from_be_bytes([c[0], c[1]]) as u32
                    } else {
                        c[0] as u32
                    }
                })
                .collect()
        } else {
            s.iter().map(|&c| c as u32).collect()
        }
    }

    /// A code's advance in text space per unit of font size, and whether
    /// the font gave it.
    fn width(&self, code: u32) -> (f64, bool) {
        match self.widths.get(&code).copied().or(self.default_width) {
            Some(w) => (w, true),
            None => (0.5, false),
        }
    }

    /// A code's advance down the line, for a vertical font (`w1y`,
    /// negative as a rule).
    fn drop(&self, code: u32) -> Option<f64> {
        let (own, default) = self.vertical.as_ref()?;
        Some(own.get(&code).copied().unwrap_or(*default))
    }

    /// A code's text, and whether the PDF says what it is.
    fn text(&self, code: u32) -> (String, bool) {
        if let Some(t) = self
            .to_unicode
            .get(&code)
            .filter(|t| !t.is_empty() && !t.chars().any(unusable))
        {
            return (spelled(t), true);
        }
        if let Some(n) = self.names.get(&code) {
            if let Some(t) = super::glyphs::text_of(n) {
                return (t, true);
            }
        }
        if self.standard && !self.two_bytes {
            if let Some(c) = char::from_u32(code).filter(|c| c.is_ascii_alphanumeric()) {
                return (c.to_string(), true);
            }
        }
        (format!("⟨{}:{code}⟩", self.name), false)
    }
}

/// Text a CMap gives for a glyph it has no character for: U+FFFD, the
/// noncharacters (a `.notdef` is often mapped to U+FFFF), and controls.
fn unusable(c: char) -> bool {
    let u = c as u32;
    c == '\u{FFFD}'
        || (0xFDD0..=0xFDEF).contains(&u)
        || u & 0xFFFE == 0xFFFE
        || (c.is_control() && c != '\t')
}

/// Arabic presentation forms B (U+FE70–U+FEFC) as the letters they are
/// forms of: (first code, number of forms, the letters). A font's
/// ToUnicode may name a contextual form rather than the letter.
const ARABIC_FORMS: &[(u32, u32, &str)] = &[
    (0xFE70, 2, "\u{064B}"),
    (0xFE72, 1, "\u{064C}"),
    (0xFE74, 1, "\u{064D}"),
    (0xFE76, 2, "\u{064E}"),
    (0xFE78, 2, "\u{064F}"),
    (0xFE7A, 2, "\u{0650}"),
    (0xFE7C, 2, "\u{0651}"),
    (0xFE7E, 2, "\u{0652}"),
    (0xFE80, 1, "\u{0621}"),
    (0xFE81, 2, "\u{0622}"),
    (0xFE83, 2, "\u{0623}"),
    (0xFE85, 2, "\u{0624}"),
    (0xFE87, 2, "\u{0625}"),
    (0xFE89, 4, "\u{0626}"),
    (0xFE8D, 2, "\u{0627}"),
    (0xFE8F, 4, "\u{0628}"),
    (0xFE93, 2, "\u{0629}"),
    (0xFE95, 4, "\u{062A}"),
    (0xFE99, 4, "\u{062B}"),
    (0xFE9D, 4, "\u{062C}"),
    (0xFEA1, 4, "\u{062D}"),
    (0xFEA5, 4, "\u{062E}"),
    (0xFEA9, 2, "\u{062F}"),
    (0xFEAB, 2, "\u{0630}"),
    (0xFEAD, 2, "\u{0631}"),
    (0xFEAF, 2, "\u{0632}"),
    (0xFEB1, 4, "\u{0633}"),
    (0xFEB5, 4, "\u{0634}"),
    (0xFEB9, 4, "\u{0635}"),
    (0xFEBD, 4, "\u{0636}"),
    (0xFEC1, 4, "\u{0637}"),
    (0xFEC5, 4, "\u{0638}"),
    (0xFEC9, 4, "\u{0639}"),
    (0xFECD, 4, "\u{063A}"),
    (0xFED1, 4, "\u{0641}"),
    (0xFED5, 4, "\u{0642}"),
    (0xFED9, 4, "\u{0643}"),
    (0xFEDD, 4, "\u{0644}"),
    (0xFEE1, 4, "\u{0645}"),
    (0xFEE5, 4, "\u{0646}"),
    (0xFEE9, 4, "\u{0647}"),
    (0xFEED, 2, "\u{0648}"),
    (0xFEEF, 2, "\u{0649}"),
    (0xFEF1, 4, "\u{064A}"),
    (0xFEF5, 2, "\u{0644}\u{0622}"),
    (0xFEF7, 2, "\u{0644}\u{0623}"),
    (0xFEF9, 2, "\u{0644}\u{0625}"),
    (0xFEFB, 2, "\u{0644}\u{0627}"),
];

fn arabic_letter(c: char) -> Option<&'static str> {
    let u = c as u32;
    ARABIC_FORMS
        .iter()
        .find(|&&(first, n, _)| (first..first + n).contains(&u))
        .map(|&(_, _, s)| s)
}

/// A ligature's code point spelt out (U+FB01 is "fi"), as Classic mode's
/// glyph names are; an Arabic contextual form as its letter.
fn spelled(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if let Some(letters) = arabic_letter(c) {
            out.push_str(letters);
            continue;
        }
        match c {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => out.push_str("st"),
            c => out.push(c),
        }
    }
    out
}

/// Whether `c` is a combining mark (the common blocks).
fn combining(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2
        | 0x05C4..=0x05C5 | 0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670
        | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8 | 0x06EA..=0x06ED
        | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF
        | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

// ------------------------------------------------------------ the pages

#[derive(Clone)]
struct State {
    ctm: M,
    font: Option<usize>,
    size: f64,
    char_space: f64,
    word_space: f64,
    scale: f64,
    leading: f64,
    rise: f64,
    render: u8,
    color: [u8; 3],
}

/// What reading a document's pages noticed.
#[derive(Default)]
pub(super) struct Read {
    pub pages: Vec<GlyphPage>,
    /// Glyphs whose font gave no width (an estimate was used).
    pub unmeasured: usize,
    /// Glyphs with no Unicode text (compared by font and code).
    pub unmapped: usize,
}

/// Where a glyph is in the page's marked content, its font and colour.
#[derive(Clone, Copy)]
struct Said {
    mark: Option<i32>,
    font: usize,
    color: [u8; 3],
}

struct Reader<'a> {
    file: &'a PdfFile,
    /// The open marked contents: the id each gives what is in it.
    marks: Vec<Option<i32>>,
    /// One for each of `out`.
    said: Vec<Said>,
    /// The marked contents that have another in them, with it.
    nested: Vec<(i32, i32)>,
    fonts: Vec<Font>,
    /// A font's object number (or, for a direct dictionary, its resource
    /// dictionary's address and name) → index in `fonts`.
    font_ids: HashMap<(u32, String), usize>,
    hashes: HashMap<u32, String>,
    unmeasured: usize,
    unmapped: usize,
    page_h: f64,
    out: Vec<G>,
}

/// The glyphs of each of `pages` (references to page objects), in
/// painting order, with each page's number from `/PageLabels` (else its
/// position).
pub(super) fn read(file: &PdfFile, pages: &[(u32, u16)]) -> Result<Read, String> {
    let mut read = Read::default();
    let mut r = reader(file);
    r.pages(pages, |r, page| {
        let glyphs = std::mem::take(&mut r.out);
        read.pages.push(GlyphPage { glyphs, ..page });
    })?;
    read.unmeasured = r.unmeasured;
    read.unmapped = r.unmapped;
    Ok(read)
}

/// A letter of a tagged PDF.
#[derive(Clone, Debug)]
pub(crate) struct Letter {
    /// The marked content it is in (`/MCID`); none: it is decoration.
    pub mark: Option<i32>,
    pub text: String,
    /// It is an accent for the next letter: its combining mark.
    pub accent: Option<char>,
    pub x0: f64,
    pub x1: f64,
    /// The baseline, from the page's top.
    pub base: f64,
    pub em: f64,
    /// In `Letters::fonts`.
    pub font: usize,
    pub color: [u8; 3],
}

#[derive(Default)]
pub(crate) struct Letters {
    pub pages: Vec<Vec<Letter>>,
    /// By page: each marked content that has another in it, and that one.
    pub nested: Vec<Vec<(i32, i32)>>,
    /// Their names, without a subset's tag.
    pub fonts: Vec<String>,
}

/// The letters of each of `pages`, in painting order.
pub(crate) fn letters(file: &PdfFile, pages: &[(u32, u16)]) -> Result<Letters, String> {
    let mut out = Letters::default();
    let mut r = reader(file);
    r.pages(pages, |r, _| {
        out.nested.push(std::mem::take(&mut r.nested));
        let page = r.out.drain(..).zip(r.said.drain(..));
        let page = page.filter(|(g, _)| g.image.is_none());
        out.pages.push(
            page.map(|(g, s)| Letter {
                mark: s.mark,
                // (what the PDF does not say is no name of a glyph here)
                text: match g.text.starts_with('⟨') && g.text.chars().count() > 1 {
                    true => "\u{fffd}".to_string(),
                    false => g.text,
                },
                accent: g.mark,
                x0: g.x0,
                x1: g.x1,
                base: g.base,
                em: g.em,
                font: s.font,
                color: s.color,
            })
            .collect(),
        );
    })?;
    out.fonts = r.fonts.into_iter().map(|f| f.name).collect();
    Ok(out)
}

fn reader(file: &PdfFile) -> Reader<'_> {
    Reader {
        file,
        marks: Vec::new(),
        said: Vec::new(),
        nested: Vec::new(),
        fonts: Vec::new(),
        font_ids: HashMap::new(),
        hashes: HashMap::new(),
        unmeasured: 0,
        unmapped: 0,
        page_h: 0.0,
        out: Vec::new(),
    }
}

impl Reader<'_> {
    /// Reads each page, and gives what it is to `each` with its glyphs in
    /// `out`.
    fn pages(
        &mut self,
        pages: &[(u32, u16)],
        mut each: impl FnMut(&mut Self, GlyphPage),
    ) -> Result<(), String> {
        let r = self;
        let file = r.file;
        let labels = page_labels(file);
        for (pi, &(num, _)) in pages.iter().enumerate() {
            let page = file
                .objects
                .get(&num)
                .map(|o| file.resolve(o))
                .and_then(Obj::as_dict)
                .ok_or_else(|| format!("page {}: not a dictionary", pi + 1))?;
            let media = file
                .page_attr(page, "MediaBox")
                .map(|o| file.resolve(o))
                .and_then(Obj::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|o| number(file, Some(o)))
                        .collect::<Vec<f64>>()
                })
                .filter(|a| a.len() == 4)
                .unwrap_or_else(|| vec![0.0, 0.0, 612.0, 792.0]);
            r.page_h = media[3];
            let resources = file
                .page_attr(page, "Resources")
                .map(|o| file.resolve(o))
                .and_then(Obj::as_dict)
                .cloned()
                .unwrap_or_default();
            let content = file
                .page_content(page)
                .map_err(|e| format!("page {}: its content: {e}", pi + 1))?;
            r.out.clear();
            r.said.clear();
            r.marks.clear();
            r.nested.clear();
            r.run(&content, &resources, IDENTITY, 0)?;
            each(
                r,
                GlyphPage {
                    height: media[3],
                    number: labels(pi),
                    glyphs: Vec::new(),
                },
            );
        }
        Ok(())
    }
}

/// A page's number from the catalog's `/PageLabels` (a flat `/Nums`
/// array: the start of each range and its `/St`), else its position.
fn page_labels(file: &PdfFile) -> impl Fn(usize) -> i32 + '_ {
    let mut ranges: Vec<(usize, i32)> = Vec::new();
    if let Some(nums) = file
        .catalog()
        .ok()
        .and_then(|c| file.get(c, "PageLabels"))
        .and_then(|l| l.as_dict())
        .and_then(|l| file.get(l, "Nums"))
        .and_then(Obj::as_array)
    {
        for pair in nums.chunks(2) {
            let [k, v] = pair else { continue };
            let Some(k) = number(file, Some(k)).filter(|k| *k >= 0.0) else {
                continue;
            };
            let st = file
                .resolve(v)
                .as_dict()
                .and_then(|d| number(file, d.get("St")))
                .unwrap_or(1.0);
            ranges.push((k as usize, st.clamp(-1e6, 1e6) as i32));
        }
    }
    move |pi: usize| match ranges.iter().rev().find(|(k, _)| *k <= pi) {
        Some(&(k, st)) => st.saturating_add((pi - k) as i32),
        None => pi as i32 + 1,
    }
}

impl Reader<'_> {
    fn font(&mut self, res: &Dict, name: &str) -> Result<Option<usize>, String> {
        let file = self.file;
        let Some(fonts) = file.get(res, "Font").and_then(Obj::as_dict) else {
            return Ok(None);
        };
        let Some(o) = fonts.get(name) else {
            return Ok(None);
        };
        let id = match o {
            Obj::Ref(n, _) => (*n, String::new()),
            _ => (u32::MAX, format!("{:p}/{name}", fonts as *const Dict)),
        };
        if let Some(&i) = self.font_ids.get(&id) {
            return Ok(Some(i));
        }
        let Some(d) = file.resolve(o).as_dict() else {
            return Ok(None);
        };
        let f = Font::read(file, d)?;
        self.fonts.push(f);
        self.font_ids.insert(id, self.fonts.len() - 1);
        Ok(Some(self.fonts.len() - 1))
    }

    fn run(&mut self, content: &[u8], res: &Dict, ctm: M, depth: usize) -> Result<(), String> {
        let mut gs = State {
            ctm,
            font: None,
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            render: 0,
            color: [0; 3],
        };
        let mut stack: Vec<State> = Vec::new();
        let mut tm = IDENTITY;
        let mut tlm = IDENTITY;
        let mut ops: Vec<Tok> = Vec::new();
        let mut lx = Lexer::new(content);
        let mut properties: &[u8] = &[];
        loop {
            let at = lx.pos;
            let Some(t) = lx.next() else { break };
            let op = match t {
                Tok::Op(op) => op,
                t => {
                    if t == Tok::Dict {
                        properties = &content[at..lx.pos];
                    }
                    if ops.len() < 64 {
                        ops.push(t);
                    }
                    continue;
                }
            };
            let n = |i: usize| -> f64 {
                match ops.get(i) {
                    Some(Tok::Num(v)) => *v,
                    _ => 0.0,
                }
            };
            let six = || -> M { [n(0), n(1), n(2), n(3), n(4), n(5)] };
            match op.as_str() {
                "q" => {
                    if stack.len() < 256 {
                        stack.push(gs.clone());
                    }
                }
                "Q" => {
                    if let Some(s) = stack.pop() {
                        gs = s;
                    }
                }
                "cm" if ops.len() >= 6 => gs.ctm = mul(&six(), &gs.ctm),
                "BT" => {
                    tm = IDENTITY;
                    tlm = IDENTITY;
                }
                "Tf" if ops.len() >= 2 => {
                    if let Some(Tok::Name(name)) = ops.first() {
                        gs.font = self.font(res, name)?;
                    }
                    gs.size = n(1);
                }
                "Tc" => gs.char_space = n(0),
                "Tw" => gs.word_space = n(0),
                "Tz" => gs.scale = n(0) / 100.0,
                "TL" => gs.leading = n(0),
                "Ts" => gs.rise = n(0),
                "Tr" => gs.render = n(0).clamp(0.0, 7.0) as u8,
                "Td" | "TD" => {
                    if op == "TD" {
                        gs.leading = -n(1);
                    }
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, n(0), n(1)], &tlm);
                    tm = tlm;
                }
                "Tm" if ops.len() >= 6 => {
                    tlm = six();
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -gs.leading], &tlm);
                    tm = tlm;
                }
                "Tj" | "'" | "\"" | "TJ" => {
                    if op == "'" || op == "\"" {
                        if op == "\"" {
                            gs.word_space = n(0);
                            gs.char_space = n(1);
                        }
                        tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -gs.leading], &tlm);
                        tm = tlm;
                    }
                    let parts: Vec<Tok> = match ops.last() {
                        Some(Tok::Arr(a)) if op == "TJ" => a.clone(),
                        Some(t @ Tok::Str(_)) if op != "TJ" => vec![t.clone()],
                        _ => Vec::new(),
                    };
                    for p in parts {
                        match p {
                            Tok::Num(k) => {
                                let t = -k / 1000.0 * gs.size;
                                let down =
                                    gs.font.is_some_and(|f| self.fonts[f].vertical.is_some());
                                let (tx, ty) = if down { (0.0, t) } else { (t * gs.scale, 0.0) };
                                tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, ty], &tm);
                            }
                            Tok::Str(s) => self.show(&s, &gs, &mut tm),
                            _ => {}
                        }
                    }
                }
                "Do" => {
                    if let Some(Tok::Name(name)) = ops.first() {
                        self.xobject(res, name, &gs.ctm, depth)?;
                    }
                }
                "ID" => lx.skip_inline_image(),
                "BMC" | "BDC" => {
                    let own = match ops.get(1) {
                        Some(Tok::Dict) => mcid(properties),
                        Some(Tok::Name(n)) => (self.file.get(res, "Properties"))
                            .and_then(Obj::as_dict)
                            .and_then(|p| self.file.get(p, n).and_then(Obj::as_dict))
                            .and_then(|p| number(self.file, p.get("MCID")))
                            .map(|n| n as i32),
                        _ => None,
                    };
                    let artifact = ops.first() == Some(&Tok::Name("Artifact".into()));
                    let outer = self.marks.last().copied().flatten();
                    // (a form's ids are its own)
                    let mark = match depth {
                        0 => own.or(outer.filter(|_| !artifact)),
                        _ => outer,
                    };
                    if let (Some(o), Some(m)) = (outer, mark.filter(|_| mark != outer)) {
                        self.nested.push((o, m));
                    }
                    self.marks.push(mark);
                }
                "EMC" => {
                    self.marks.pop();
                }
                "g" | "rg" | "k" => gs.color = rgb(&ops),
                _ => {}
            }
            ops.clear();
        }
        Ok(())
    }

    /// The glyphs of a shown string.
    fn show(&mut self, s: &[u8], gs: &State, tm: &mut M) {
        let Some(fi) = gs.font else { return };
        let codes = self.fonts[fi].codes(s);
        for code in codes {
            let f = &self.fonts[fi];
            let (w, measured) = f.width(code);
            let drop = f.drop(code);
            let visible = !matches!(gs.render, 3 | 7);
            if visible && self.out.len() < MAX_GLYPHS {
                let (text, mapped) = f.text(code);
                if !measured {
                    self.unmeasured += 1;
                }
                if !mapped {
                    self.unmapped += 1;
                }
                let trm = mul(
                    &mul(&[gs.size * gs.scale, 0.0, 0.0, gs.size, 0.0, gs.rise], tm),
                    &gs.ctm,
                );
                let p = match drop {
                    Some(d) => place(&trm, self.page_h, -d, (w / 2.0, w / 2.0), true),
                    None => place(&trm, self.page_h, w, (f.ascent, f.descent), false),
                };
                let [x0, top, x1, bot] = p.rect;
                let mut chars = text.chars();
                let mark = match (chars.next(), chars.next()) {
                    (Some(c), None) if combining(c) => Some(c),
                    _ => None,
                };
                self.out.push(G {
                    text,
                    mark,
                    x0,
                    x1,
                    top,
                    bot,
                    base: p.base,
                    em: p.em,
                    turn: p.turn,
                    image: None,
                });
                self.said.push(Said {
                    mark: self.marks.last().copied().flatten(),
                    font: fi,
                    color: gs.color,
                });
            }
            let space = if !f.two_bytes && code == 32 {
                gs.word_space
            } else {
                0.0
            };
            let (tx, ty) = match drop {
                Some(d) => (0.0, d * gs.size + gs.char_space + space),
                None => ((w * gs.size + gs.char_space + space) * gs.scale, 0.0),
            };
            *tm = mul(&[1.0, 0.0, 0.0, 1.0, tx, ty], tm);
        }
    }

    fn xobject(&mut self, res: &Dict, name: &str, ctm: &M, depth: usize) -> Result<(), String> {
        let file = self.file;
        let Some(x) = file
            .get(res, "XObject")
            .and_then(Obj::as_dict)
            .and_then(|d| d.get(name))
        else {
            return Ok(());
        };
        let num = match x {
            Obj::Ref(n, _) => Some(*n),
            _ => None,
        };
        let Obj::Stream { dict, raw } = file.resolve(x) else {
            return Ok(());
        };
        let digest = |r: &mut Self| -> String {
            let hash =
                || flashtex_display_list::sha256::hex(&flashtex_display_list::sha256::sha256(raw));
            match num {
                Some(n) => r.hashes.entry(n).or_insert_with(hash).clone(),
                None => hash(),
            }
        };
        match file.get(dict, "Subtype").and_then(Obj::as_name) {
            Some("Image") => {
                let d = digest(self);
                self.image(d, ctm, [0.0, 0.0, 1.0, 1.0]);
            }
            Some("Form") if depth < MAX_DEPTH => {
                let m = file
                    .get(dict, "Matrix")
                    .and_then(Obj::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|o| number(file, Some(o)))
                            .collect::<Vec<f64>>()
                    })
                    .filter(|a| a.len() == 6)
                    .map(|a| [a[0], a[1], a[2], a[3], a[4], a[5]])
                    .unwrap_or(IDENTITY);
                let full = mul(&m, ctm);
                let own = file.get(dict, "Resources").and_then(Obj::as_dict).cloned();
                let content = file
                    .decode_stream(x)
                    .map_err(|e| format!("a form's content: {e}"))?;
                let before = self.out.len();
                self.run(&content, own.as_ref().unwrap_or(res), full, depth + 1)?;
                if self.out.len() == before {
                    // No text: a drawing, one word of its own.
                    let bbox = file
                        .get(dict, "BBox")
                        .and_then(Obj::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|o| number(file, Some(o)))
                                .collect::<Vec<f64>>()
                        })
                        .filter(|a| a.len() == 4)
                        .map(|a| [a[0], a[1], a[2], a[3]]);
                    if let Some(b) = bbox {
                        let d = digest(self);
                        self.image(d, &full, b);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// An image (or a drawing) filling `bbox` under `m`, as one word.
    fn image(&mut self, digest: String, m: &M, bbox: [f64; 4]) {
        self.said.push(Said {
            mark: None,
            font: 0,
            color: [0; 3],
        });
        let [bx0, by0, bx1, by1] = bbox;
        let mut xs = [0.0f64; 4];
        let mut ys = [0.0f64; 4];
        for (i, (x, y)) in [(bx0, by0), (bx1, by0), (bx0, by1), (bx1, by1)]
            .into_iter()
            .enumerate()
        {
            let (px, py) = apply(m, x, y);
            xs[i] = px;
            ys[i] = self.page_h - py;
        }
        let x0 = xs.iter().cloned().fold(f64::MAX, f64::min);
        let x1 = xs.iter().cloned().fold(f64::MIN, f64::max);
        let top = ys.iter().cloned().fold(f64::MAX, f64::min);
        let bot = ys.iter().cloned().fold(f64::MIN, f64::max);
        let (w, h) = ((x1 - x0).round(), (bot - top).round());
        // A rule or a hairline drawn as a form is no figure.
        if w < 2.0 && h < 2.0 || self.out.len() >= MAX_GLYPHS {
            return;
        }
        let key = format!("\u{1}image {digest} {w} {h}");
        let label = format!("an image {w}×{h} pt");
        self.out.push(G {
            text: format!("[{label}]"),
            mark: None,
            x0,
            x1,
            top,
            bot,
            base: bot,
            em: 10.0,
            turn: Turn::Right,
            image: Some((key, label)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_unicode_chars_and_ranges() {
        let cmap = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap
            1 begincodespacerange <0000> <FFFF> endcodespacerange
            3 beginbfchar <0003> <0020> <0012> <00660069> <0100> <D835DC00> endbfchar
            2 beginbfrange <0041> <0043> <0061> <0050> <0052> [<0058> <0059005A> <005A>] endbfrange
            endcmap CMapName currentdict /CMap defineresource pop end end";
        let m = parse_to_unicode(cmap);
        assert_eq!(m[&3], " ");
        assert_eq!(m[&0x12], "fi");
        assert_eq!(m[&0x100], "\u{1D400}");
        assert_eq!(m[&0x41], "a");
        assert_eq!(m[&0x43], "c");
        assert_eq!(m[&0x50], "X");
        assert_eq!(m[&0x51], "YZ");
        assert_eq!(m[&0x52], "Z");
        assert_eq!(m.len(), 9);
    }

    #[test]
    fn malformed_cmaps_are_skipped_not_fatal() {
        for bad in [
            &b"beginbfchar <00> endbfchar"[..],
            b"beginbfrange <0010> <0001> <0041> endbfrange",
            b"beginbfrange <0000> <FFFFFFFF> <0041> endbfrange",
            b"beginbfrange <00000000> <0000FFFF> <FFFF> endbfrange",
            b"beginbfchar <0102030405> <0041> endbfchar",
            b"beginbfchar (unterminated",
            b"beginbfchar <0041> <D800> endbfchar [[[[[[",
            b"<<<<<<<<",
            b"",
        ] {
            let m = parse_to_unicode(bad);
            assert!(m.len() <= 0x10000, "{}", String::from_utf8_lossy(bad));
        }
        // A lone surrogate is U+FFFD (and the font falls back to its code).
        assert_eq!(
            parse_to_unicode(b"beginbfchar <0041> <D800> endbfchar")[&0x41],
            "\u{FFFD}"
        );
    }

    fn arr(s: &str) -> Vec<Obj> {
        // A /W array built from numbers and nested arrays.
        fn parse(toks: &mut std::iter::Peekable<std::str::SplitWhitespace>) -> Vec<Obj> {
            let mut out = Vec::new();
            while let Some(t) = toks.next() {
                match t {
                    "[" => out.push(Obj::Array(parse(toks))),
                    "]" => break,
                    n => out.push(Obj::Number(n.to_string())),
                }
            }
            out
        }
        parse(&mut s.split_whitespace().peekable())
    }

    fn empty_pdf() -> PdfFile {
        PdfFile::parse(
            b"%PDF-1.4\n1 0 obj\n<</Type/Catalog>>\nendobj\ntrailer\n<</Root 1 0 R>>\n%%EOF\n",
        )
        .unwrap()
    }

    #[test]
    fn forms_are_spelt_as_letters() {
        assert_eq!(spelled("\u{FB01}x\u{FB03}"), "fixffi");
        // ﻟﺴﺎﻣﻴﺔ: lam, seen, alef, meem, yeh, teh marbuta, in their forms.
        assert_eq!(
            spelled("\u{FEDF}\u{FEB4}\u{FE8E}\u{FEE3}\u{FEF4}\u{FE94}"),
            "لسامية"
        );
        assert_eq!(spelled("\u{FEFB}"), "لا");
        assert_eq!(spelled("\u{FE80}\u{FEFC}\u{FEFD}"), "ءلا\u{FEFD}");
    }

    #[test]
    fn cid_widths_both_forms() {
        let f = empty_pdf();
        let w = parse_cid_widths(&arr("1 [ 500 600 ] 10 12 250 20 [ ]"), &f);
        assert_eq!(w[&1], 500.0);
        assert_eq!(w[&2], 600.0);
        assert_eq!(w[&10], 250.0);
        assert_eq!(w[&12], 250.0);
        assert_eq!(w.len(), 5);
        // Malformed: a backwards or huge range, a dangling start, junk.
        for bad in [
            "12 10 250",
            "0 4294967295 1",
            "5",
            "[ 1 ] 3",
            "-4 [ 9 ]",
            "1 2",
        ] {
            let w = parse_cid_widths(&arr(bad), &f);
            assert!(w.len() <= 1, "{bad}: {w:?}");
        }
    }

    #[test]
    fn tokens() {
        let mut lx = Lexer::new(b"/F1 9.96 Tf [<0012> -250 (a\\)b\\101)] TJ % note\n<< /A [1] >> BDC 1 0 0 1 72 7.5e1 cm");
        let mut toks = Vec::new();
        while let Some(t) = lx.next() {
            toks.push(t);
        }
        assert_eq!(toks[0], Tok::Name("F1".into()));
        assert_eq!(toks[1], Tok::Num(9.96));
        assert_eq!(
            toks[3],
            Tok::Arr(vec![
                Tok::Str(vec![0, 0x12]),
                Tok::Num(-250.0),
                Tok::Str(b"a)bA".to_vec())
            ])
        );
        assert_eq!(toks[4], Tok::Op("TJ".into()));
        assert_eq!(toks[5], Tok::Dict);
        assert_eq!(toks[6], Tok::Op("BDC".into()));
        // "7.5e1" is no PDF number: an operator, ignored.
        assert_eq!(toks.last(), Some(&Tok::Op("cm".into())));
    }

    /// A small Unicode-mode-like PDF: a Type 0 font with /W and a
    /// ToUnicode CMap, text placed with Td and TJ, an inline image.
    fn sample(content: &str) -> Vec<u8> {
        sample_font("Identity-H", "/DW 500/W[1[600]3 3 400]", content)
    }

    fn sample_font(encoding: &str, widths: &str, content: &str) -> Vec<u8> {
        let cmap = "begincmap 1 beginbfchar <0001> <0063> endbfchar 1 beginbfrange <0002> <0003> <0061> endbfrange endcmap";
        let objs = [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Resources<</Font<</F1 5 0 R>>>>/Contents 4 0 R>>".to_string(),
            format!("<</Length {}>>\nstream\n{content}\nendstream", content.len() + 1),
            format!("<</Type/Font/Subtype/Type0/BaseFont/ABCDEF+Test/Encoding/{encoding}/DescendantFonts[6 0 R]/ToUnicode 7 0 R>>"),
            format!("<</Type/Font/Subtype/CIDFontType0{widths}>>"),
            format!("<</Length {}>>\nstream\n{cmap}\nendstream", cmap.len() + 1),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        for (i, o) in objs.iter().enumerate() {
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        out.extend_from_slice(b"trailer\n<</Root 1 0 R>>\n%%EOF\n");
        out
    }

    #[test]
    fn a_page_s_glyphs() {
        let pdf = sample("BT /F1 10 Tf 20 50 Td [<00010002>-1000<0003>]TJ ET BI /W 1 /H 1 ID \x00EI\x00 EI Q BT /F1 10 Tf 0 0 Td <0009> Tj ET");
        let f = PdfFile::parse(&pdf).unwrap();
        let r = read(&f, &[(3, 0)]).unwrap();
        let gs = &r.pages[0].glyphs;
        let texts: Vec<&str> = gs.iter().map(|g| g.text.as_str()).collect();
        assert_eq!(texts, ["c", "a", "b", "⟨Test:9⟩"]);
        assert_eq!(r.pages[0].number, 1);
        assert_eq!(r.unmapped, 1);
        // c: 6 bp wide at x 20; a: DW 5; then 10 bp of TJ kern; b: 4.
        assert!((gs[0].x0 - 20.0).abs() < 1e-9 && (gs[0].x1 - 26.0).abs() < 1e-9);
        assert!((gs[1].x0 - 26.0).abs() < 1e-9 && (gs[1].x1 - 31.0).abs() < 1e-9);
        assert!((gs[2].x0 - 41.0).abs() < 1e-9 && (gs[2].x1 - 45.0).abs() < 1e-9);
        // y: the baseline at 50 bp from the bottom of a 100 bp page.
        assert!((gs[0].base - 50.0).abs() < 1e-9);
    }

    /// A vertical font as xdvipdfmx writes it: turned to run along a line
    /// (`0 1 -1 0`), and the page turned to run it down.
    #[test]
    fn vertical_writing() {
        let widths = "/DW 1000/DW2[880 -900]/W2[1 1 -800 500 880 2[-700 500 880]]";
        let content =
            "BT /F1 10 Tf 0 1 -1 0 20 50 Tm [<00010002>-1000<0003>]TJ ET 0 -1 1 0 100 90 cm BT /F1 10 Tf 0 1 -1 0 0 0 Tm <00010002> Tj ET";
        let f = PdfFile::parse(&sample_font("Identity-V", widths, content)).unwrap();
        let r = read(&f, &[(3, 0)]).unwrap();
        let gs = &r.pages[0].glyphs;
        let want = [
            ("c", Turn::Right, [20.0, 45.0, 28.0, 55.0]),
            ("a", Turn::Right, [28.0, 45.0, 35.0, 55.0]),
            // -1000 in the array moves the pen back up the line
            ("b", Turn::Right, [25.0, 45.0, 34.0, 55.0]),
            ("c", Turn::Down, [95.0, 10.0, 105.0, 18.0]),
            ("a", Turn::Down, [95.0, 18.0, 105.0, 25.0]),
        ];
        assert_eq!(gs.len(), want.len());
        for (g, (text, turn, rect)) in gs.iter().zip(want) {
            assert_eq!((g.text.as_str(), g.turn), (text, turn));
            for (a, b) in [g.x0, g.top, g.x1, g.bot].iter().zip(rect) {
                assert!((a - b).abs() < 1e-9, "{g:?}");
            }
        }
    }

    /// A legacy TFM font with no ToUnicode: its `/Differences` names, else
    /// ASCII letters and digits; an encoding not read is refused.
    #[test]
    fn simple_fonts_and_refusals() {
        let f = empty_pdf();
        let dict = |s: &str| -> Dict {
            let pdf = format!("%PDF-1.4\n1 0 obj\n{s}\nendobj\ntrailer\n<</Root 1 0 R>>\n%%EOF\n");
            PdfFile::parse(pdf.as_bytes()).unwrap().objects[&1]
                .as_dict()
                .unwrap()
                .clone()
        };
        let font = Font::read(
            &f,
            &dict("<</Type/Font/Subtype/Type1/BaseFont/QWERTY+CMMI10/FirstChar 11/LastChar 12/Widths[640 566]/Encoding<</Differences[11/alpha/ffi 65/A]>>>>"),
        )
        .unwrap();
        assert_eq!(font.text(11).0, "α");
        assert_eq!(font.text(12).0, "ffi");
        assert_eq!(font.text(65).0, "A");
        assert_eq!(font.text(66).0, "B");
        assert_eq!(font.text(200), ("⟨CMMI10:200⟩".to_string(), false));
        assert_eq!(font.width(11), (0.64, true));
        assert_eq!(font.width(13), (0.5, false));
        assert_eq!(font.codes(b"ab"), [97, 98]);
        let e = Font::read(
            &f,
            &dict("<</Subtype/Type0/BaseFont/X/Encoding/UniJIS-UCS2-V>>"),
        )
        .err()
        .unwrap();
        assert!(e.contains("only Identity-H"), "{e}");
    }

    #[test]
    fn odd_content_does_not_panic() {
        let base = "BT /F1 10 Tf 20 50 Td [<00010002>-1000<0003>]TJ (x) ' 1 2 (y) \" ET q 2 0 0 2 0 0 cm /Nope Do Q /F9 3 Tf T* BI ID";
        for n in 0..base.len() {
            let pdf = sample(&base[..n]);
            if let Ok(f) = PdfFile::parse(&pdf) {
                let _ = read(&f, &[(3, 0)]);
            }
        }
        for junk in [
            "[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[",
            "<<<<<<<<<<",
            ")))))",
            "1e999 Tz Tj",
            "/F1 1e308 Tf <0001> Tj",
        ] {
            let pdf = sample(junk);
            let f = PdfFile::parse(&pdf).unwrap();
            let _ = read(&f, &[(3, 0)]);
        }
    }
}
