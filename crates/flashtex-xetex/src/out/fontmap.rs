//! TFM fonts in Unicode mode's output: which font program draws a TFM
//! font's characters, from the font map (`pdftex.map`, which TeX Live's
//! `dvipdfmx.cfg` names), its encoding (`.enc`), slant and extension.
//!
//! The map's syntax is pdfTeX's (the pdfTeX manual, "Map files"): a line
//! is `tfmname [psname] ["ps code"] [<file.enc] [<file.pfb]`, with `<<`
//! (include whole) and `<[` (encoding) prefixes; `SlantFont` and
//! `ExtendFont` in the quoted code. Lines starting with `%`, `#`, `*`, `;`
//! or blank are comments. A document's own maps (`\pdfmapfile`,
//! `\pdfmapline`) may also have dvipdfm's lines, `tfmname enc font -s slant
//! -e extend ...` ([`is_pdfm_mapline`]).

use std::collections::HashMap;
use std::hash::BuildHasherDefault;

/// One map entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapEntry {
    pub tfm: Vec<u8>,
    pub ps_name: Option<Vec<u8>>,
    pub enc_file: Option<Vec<u8>>,
    pub font_file: Option<Vec<u8>>,
    /// SlantFont and ExtendFont, ×1000 (0: none).
    pub slant: i32,
    pub extend: i32,
}

/// What a map line does to the map (fontmap.c's `FONTMAP_RMODE_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapMode {
    /// No prefix: the entry replaces the TFM name's.
    Replace,
    /// `+`: the entry is added unless the TFM name has one.
    Append,
    /// `-`: the TFM name's entry goes.
    Remove,
}

impl MapMode {
    /// The mode of a `mapline` or `mapfile` argument, and what follows its
    /// prefix. (pdfTeX's `=` is none of xdvipdfmx's: it is the first
    /// character of the TFM or file name.)
    pub fn of(arg: &[u8]) -> (MapMode, &[u8]) {
        let (mode, rest) = match arg.trim_ascii_start() {
            [b'-', r @ ..] => (MapMode::Remove, r),
            [b'+', r @ ..] => (MapMode::Append, r),
            r => (MapMode::Replace, r),
        };
        (mode, rest.trim_ascii_start())
    }
}

/// A font map: the first entry for each TFM name of the map file wins (TeX
/// Live's `pdftex.map` has one for each).
///
/// TeX Live's `pdftex.map` has 46,000 lines (5.5 MB) and a document uses
/// a few of them, so the map is indexed by TFM name when read and a line
/// is parsed only when its font is asked for ([`FontMap::get`]); what
/// a document's map specials change is kept beside the file's lines.
#[derive(Clone, Debug, Default)]
pub struct FontMap {
    /// The map file's lines, indexed: shared by the runs of a resident
    /// engine while the file is unchanged (`crate::out::fonts::FontCache`).
    base: std::sync::Arc<MapIndex>,
    /// The entries the map specials added or replaced, or removed (`None`).
    changed: HashMap<Vec<u8>, Option<MapEntry>>,
}

/// A map file's bytes and the first line of each TFM name in them.
#[derive(Debug, Default)]
pub struct MapIndex {
    data: Vec<u8>,
    /// The first line of `data` for each TFM name, as a range.
    index: HashMap<Box<[u8]>, (u32, u32), BuildHasherDefault<FxHasher>>,
}

impl FontMap {
    /// The same map: the same file's lines and the same changes to them.
    pub fn alike(&self, old: &FontMap) -> bool {
        let FontMap { base, changed } = self;
        (std::sync::Arc::ptr_eq(base, &old.base) || base.data == old.base.data)
            && *changed == old.changed
    }

    pub fn parse(data: &[u8]) -> FontMap {
        FontMap::from_vec(data.to_vec())
    }

    /// [`FontMap::parse`] of a map file's bytes, kept.
    pub fn from_vec(data: Vec<u8>) -> FontMap {
        FontMap::over(std::sync::Arc::new(MapIndex::from_vec(data)))
    }

    /// The map of an index already made, with no line changed.
    pub fn over(base: std::sync::Arc<MapIndex>) -> FontMap {
        FontMap {
            base,
            changed: HashMap::new(),
        }
    }

    /// The index the map's file lines are in.
    pub fn base(&self) -> &std::sync::Arc<MapIndex> {
        &self.base
    }
}

impl MapIndex {
    /// The index of a map file's bytes.
    pub fn from_vec(data: Vec<u8>) -> MapIndex {
        let mut index: HashMap<Box<[u8]>, (u32, u32), BuildHasherDefault<FxHasher>> =
            HashMap::with_capacity_and_hasher(data.len() / 100, Default::default());
        let mut start = 0;
        let n = data.len();
        while start <= n {
            let end = line_end(&data, start);
            if let Some(t) = tfm_of(&data[start..end]) {
                if !index.contains_key(t) {
                    index.insert(t.into(), (start as u32, end as u32));
                }
            }
            start = end + 1;
        }
        MapIndex { data, index }
    }
}

impl FontMap {
    fn contains(&self, tfm: &[u8]) -> bool {
        match self.changed.get(tfm) {
            Some(e) => e.is_some(),
            None => self.base.index.contains_key(tfm),
        }
    }

    /// `pdf:mapline` and `x:fontmapline` (`spc_handler_pdfm_mapline`):
    /// `+line` adds unless present, `-tfm` removes, a bare line replaces.
    pub fn apply_line(&mut self, line: &[u8]) {
        let (mode, line) = MapMode::of(line);
        if mode == MapMode::Remove {
            let end = line.iter().position(u8::is_ascii_whitespace);
            self.changed
                .insert(line[..end.unwrap_or(line.len())].to_vec(), None);
        } else if let Some(e) = parse_any(line, is_pdfm_mapline(line)) {
            self.apply(mode, e);
        }
    }

    /// `pdf:mapfile` and `x:fontmapfile`: every line of the map file `data`
    /// (`pdf_load_fontmap_file`). A `%` starts a comment anywhere, and a
    /// line of the other format than the lines before it is ignored.
    pub fn apply_file(&mut self, mode: MapMode, data: &[u8]) {
        let mut format = 0;
        for line in data.split(|&c| c == b'\n' || c == b'\r') {
            let line = line.split(|&c| c == b'%').next().unwrap_or(line);
            if line.trim_ascii().is_empty() {
                continue;
            }
            let m = is_pdfm_mapline(line);
            if format * m < 0 {
                continue;
            }
            format += m;
            if let Some(e) = parse_any(line, format) {
                self.apply(mode, e);
            }
        }
    }

    fn apply(&mut self, mode: MapMode, e: MapEntry) {
        match mode {
            MapMode::Remove => {
                self.changed.insert(e.tfm, None);
            }
            MapMode::Append if self.contains(&e.tfm) => {}
            _ => {
                self.changed.insert(e.tfm.clone(), Some(e));
            }
        }
    }

    pub fn get(&self, tfm: &[u8]) -> Option<MapEntry> {
        match self.changed.get(tfm) {
            Some(e) => e.clone(),
            None => {
                let &(a, b) = self.base.index.get(tfm)?;
                parse_line(&self.base.data[a as usize..b as usize])
            }
        }
    }
}

/// rustc's FxHasher: the index's keys are TFM names from a file TeX Live
/// writes, so a fast hash without DoS resistance is enough.
#[derive(Default)]
struct FxHasher(u64);

impl std::hash::Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// The position of the first `\n` or `\r` of `data` at or after `start`,
/// else `data.len()`: eight bytes at a time (a 5.5 MB `pdftex.map` is read
/// at every run that uses a TFM font, and a byte-at-a-time search was most
/// of the cost of indexing it).
fn line_end(data: &[u8], start: usize) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGHS: u64 = 0x8080_8080_8080_8080;
    // a byte of `x` is zero: the classic "has a zero byte" test, exact for
    // the lowest such byte (the borrow only reaches bytes above it)
    let zero = |x: u64| x.wrapping_sub(ONES) & !x & HIGHS;
    let mut i = start;
    while i + 8 <= data.len() {
        let w = u64::from_le_bytes(data[i..i + 8].try_into().expect("8 bytes"));
        let m = zero(w ^ (ONES * u64::from(b'\n'))) | zero(w ^ (ONES * u64::from(b'\r')));
        if m != 0 {
            return i + (m.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    data[i.min(data.len())..]
        .iter()
        .position(|&c| c == b'\n' || c == b'\r')
        .map_or(data.len(), |p| i + p)
}

/// The TFM name [`parse_line`] gives `line` (its first word that is not
/// quoted PostScript code or a `<` file), without parsing the rest; `None`
/// where it gives no entry.
fn tfm_of(line: &[u8]) -> Option<&[u8]> {
    let first = *line.iter().find(|c| !c.is_ascii_whitespace())?;
    if matches!(first, b'%' | b'#' | b'*' | b';') {
        return None;
    }
    let mut i = 0;
    let n = line.len();
    while i < n {
        while i < n && line[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        match line[i] {
            b'"' => {
                let st = i + 1;
                let en = line[st..]
                    .iter()
                    .position(|&c| c == b'"')
                    .map_or(n, |p| st + p);
                i = (en + 1).min(n);
            }
            b'<' => {
                i += 1;
                while i < n && matches!(line[i], b'<' | b'[') {
                    i += 1;
                }
                while i < n && line[i].is_ascii_whitespace() {
                    i += 1;
                }
                while i < n && !line[i].is_ascii_whitespace() {
                    i += 1;
                }
            }
            _ => {
                let st = i;
                while i < n && !line[i].is_ascii_whitespace() {
                    i += 1;
                }
                return Some(&line[st..i]);
            }
        }
    }
    None
}

/// fontmap.c's `is_pdfm_mapline`: more than 0 for a line of dvipdfm's
/// format, less for one of dvips's and pdfTeX's (it has a `"` or `<`), 0
/// for two words, `tfmname psname`.
fn is_pdfm_mapline(line: &[u8]) -> i32 {
    if line.iter().any(|c| matches!(c, b'"' | b'<')) {
        return -1;
    }
    let mut words = 0;
    for w in line
        .split(|c| matches!(c, b' ' | b'\t'))
        .filter(|w| !w.is_empty())
    {
        if w[0] == b'-' {
            return 1;
        }
        words += 1;
    }
    i32::from(words != 2)
}

/// A map line of format `format` ([`is_pdfm_mapline`]).
fn parse_any(line: &[u8], format: i32) -> Option<MapEntry> {
    if format > 0 {
        parse_dvipdfm_line(line)
    } else {
        parse_line(line)
    }
}

/// `tfmname [enc] [font] [-s slant] [-e extend] ...`, as fontmap.c's
/// `fontmap_parse_mapdef_dpm` and `fill_in_defaults` read it: `none` or
/// `default` for no encoding and for the TFM name as the font's. An option
/// that does not read loses the line. `-b` (fake bold) and the options of
/// composite fonts are read and have no effect here.
fn parse_dvipdfm_line(line: &[u8]) -> Option<MapEntry> {
    let mut words = line
        .split(u8::is_ascii_whitespace)
        .filter(|w| !w.is_empty())
        .peekable();
    let mut e = MapEntry {
        tfm: words.next()?.to_vec(),
        ..MapEntry::default()
    };
    let mut field = || {
        let w = words.next_if(|w| w[0] != b'-')?;
        Some(w.to_vec()).filter(|w| !matches!(w.as_slice(), b"none" | b"default"))
    };
    e.enc_file = field();
    e.font_file = field();
    while let Some(w) = words.next() {
        let [b'-', opt, value @ ..] = w else {
            return None;
        };
        if *opt == b'r' {
            continue;
        }
        // (`-s .2` and `-s.2`)
        let value = match value {
            [] => words.next()?,
            v => v,
        };
        let number = || std::str::from_utf8(value).ok()?.parse::<f64>().ok();
        match opt {
            b's' => e.slant = (number()? * 1000.0).round() as i32,
            b'e' => e.extend = (number().filter(|v| *v > 0.0)? * 1000.0).round() as i32,
            b'b' | b'i' | b'p' | b'u' | b'v' | b'l' | b'm' | b'w' => {}
            _ => return None,
        }
    }
    Some(e)
}

fn parse_line(line: &[u8]) -> Option<MapEntry> {
    let first = *line.iter().find(|c| !c.is_ascii_whitespace())?;
    if matches!(first, b'%' | b'#' | b'*' | b';') {
        return None;
    }
    let mut e = MapEntry::default();
    let mut i = 0;
    let n = line.len();
    let mut words = 0;
    while i < n {
        while i < n && line[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        match line[i] {
            b'"' => {
                let st = i + 1;
                let en = line[st..]
                    .iter()
                    .position(|&c| c == b'"')
                    .map_or(n, |p| st + p);
                parse_ps_code(&line[st..en], &mut e);
                i = (en + 1).min(n);
            }
            b'<' => {
                i += 1;
                while i < n && matches!(line[i], b'<' | b'[') {
                    i += 1;
                }
                while i < n && line[i].is_ascii_whitespace() {
                    i += 1;
                }
                let st = i;
                while i < n && !line[i].is_ascii_whitespace() {
                    i += 1;
                }
                let f = line[st..i].to_vec();
                if f.len() >= 4 && f[f.len() - 4..].eq_ignore_ascii_case(b".enc") {
                    e.enc_file = Some(f);
                } else if !f.is_empty() {
                    e.font_file = Some(f);
                }
            }
            _ => {
                let st = i;
                while i < n && !line[i].is_ascii_whitespace() {
                    i += 1;
                }
                let w = line[st..i].to_vec();
                match words {
                    0 => e.tfm = w,
                    1 if w.iter().all(u8::is_ascii_digit) => {} // a dvips flag field
                    1 => e.ps_name = Some(w),
                    _ => {}
                }
                words += 1;
            }
        }
    }
    (!e.tfm.is_empty()).then_some(e)
}

fn parse_ps_code(code: &[u8], e: &mut MapEntry) {
    let toks: Vec<&[u8]> = code
        .split(|c| c.is_ascii_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    for (k, t) in toks.iter().enumerate() {
        let num = || {
            k.checked_sub(1)
                .and_then(|j| std::str::from_utf8(toks[j]).ok())
                .and_then(|s| s.parse::<f64>().ok())
        };
        match *t {
            b"SlantFont" => {
                if let Some(v) = num() {
                    e.slant = (v * 1000.0).round() as i32;
                }
            }
            b"ExtendFont" => {
                if let Some(v) = num() {
                    e.extend = (v * 1000.0).round() as i32;
                }
            }
            _ => {}
        }
    }
}

/// The 256 glyph names of an encoding file (`/Name [ /a /b ... ] def`).
pub fn parse_enc(data: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut out = vec![b".notdef".to_vec(); 256];
    let mut text = Vec::with_capacity(data.len());
    let mut in_comment = false;
    for &c in data {
        match c {
            b'%' => in_comment = true,
            b'\n' | b'\r' => {
                in_comment = false;
                text.push(b' ');
            }
            _ if !in_comment => text.push(c),
            _ => {}
        }
    }
    let open = text.iter().position(|&c| c == b'[')?;
    let close = open + text[open..].iter().position(|&c| c == b']')?;
    let mut i = 0;
    for tok in text[open + 1..close].split(|&c| c == b'/' || c.is_ascii_whitespace()) {
        if tok.is_empty() {
            continue;
        }
        if i < 256 {
            out[i] = tok.to_vec();
        }
        i += 1;
    }
    Some(out)
}

/// An encoding file's own name, the `/Name` before its array, as
/// `load_encoding_file` (`pdfencoding.c`) reads it: after white space and
/// `%` comment lines, a PDF name (`parse_pdf_name`, `#xx` escapes), or
/// none.
pub fn enc_name(data: &[u8]) -> Option<Vec<u8>> {
    let mut p = 0;
    loop {
        while p < data.len() && matches!(data[p], b' ' | b'\t' | b'\n' | b'\r' | 0x0C | 0) {
            p += 1;
        }
        if data.get(p) != Some(&b'%') {
            break;
        }
        while p < data.len() && data[p] != b'\n' && data[p] != b'\r' {
            p += 1;
        }
    }
    if data.get(p) != Some(&b'/') {
        return None;
    }
    p += 1;
    let delim =
        |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0C | 0) || b"()/<>[]{}%".contains(&c);
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut name = Vec::new();
    while p < data.len() && !delim(data[p]) {
        if data[p] == b'#' {
            if let (Some(h), Some(l)) = (
                data.get(p + 1).copied().and_then(hex),
                data.get(p + 2).copied().and_then(hex),
            ) {
                name.push(h << 4 | l);
                p += 3;
                continue;
            }
        }
        name.push(data[p]);
        p += 1;
    }
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_names() {
        assert_eq!(
            enc_name(b"% lm-ec.enc\n%  more\n\n/enclmec[ /grave ] def").as_deref(),
            Some(&b"enclmec"[..])
        );
        assert_eq!(
            enc_name(b"/TeX#42ase1Encoding [").as_deref(),
            Some(&b"TeXBase1Encoding"[..])
        );
        assert_eq!(enc_name(b"[ /a /b ] def"), None);
    }

    #[test]
    fn map_lines() {
        let m = FontMap::parse(
            b"% comment\n\
              cmr10 CMR10 <cmr10.pfb\n\
              ec-lmr10 LMRoman10-Regular \"enclmec ReEncodeFont\" <lm-ec.enc <lmr10.pfb\n\
              rptmo Times-Roman \".167 SlantFont\" <8r.enc <utmr8a.pfb\n\
              pcrr8rn Courier \" .82 ExtendFont TeXBase1Encoding ReEncodeFont \" <8r.enc <<ucrr8a.pfb\n\
              cmr10 OTHER <other.pfb\n",
        );
        let e = m.get(b"cmr10").unwrap();
        assert_eq!(e.tfm, b"cmr10");
        assert_eq!(e.ps_name.as_deref(), Some(&b"CMR10"[..]));
        assert_eq!(e.font_file.as_deref(), Some(&b"cmr10.pfb"[..]));
        let e = m.get(b"ec-lmr10").unwrap();
        assert_eq!(e.enc_file.as_deref(), Some(&b"lm-ec.enc"[..]));
        assert_eq!(m.get(b"rptmo").unwrap().slant, 167);
        let e = m.get(b"pcrr8rn").unwrap();
        assert_eq!(e.extend, 820);
        assert_eq!(e.font_file.as_deref(), Some(&b"ucrr8a.pfb"[..]));
        let file = |m: &FontMap| m.get(b"cmr10").and_then(|e| e.font_file);
        let mut m = m;
        m.apply_line(b"+cmr10 CMR10X <x.pfb");
        assert_eq!(file(&m).as_deref(), Some(&b"cmr10.pfb"[..]));
        m.apply_line(b"=cmr10 CMR10X <x.pfb");
        assert_eq!(file(&m).as_deref(), Some(&b"cmr10.pfb"[..]));
        m.apply_line(b"cmr10 CMR10X <x.pfb");
        assert_eq!(file(&m).as_deref(), Some(&b"x.pfb"[..]));
        m.apply_line(b"-cmr10");
        assert!(m.get(b"cmr10").is_none());
    }

    /// dvipdfm's lines, and a map file of a document's own.
    #[test]
    fn dvipdfm_lines_and_map_files() {
        let mut m = FontMap::parse(b"cmr10 CMR10 <cmr10.pfb\n");
        m.apply_line(b"foo 8r utmr8a -s .167 -e1.5 -r");
        assert_eq!(
            m.get(b"foo"),
            Some(MapEntry {
                tfm: b"foo".to_vec(),
                enc_file: Some(b"8r".to_vec()),
                font_file: Some(b"utmr8a".to_vec()),
                slant: 167,
                extend: 1500,
                ..MapEntry::default()
            })
        );
        m.apply_line(b"bar none cmti10 -q");
        assert_eq!(m.get(b"bar"), None);
        let file = b"% a map\ncmr10 CMR10 <mine.pfb % mine\n\nfoo none cmti10\nbaz BAZ <b.pfb\n";
        let font = |m: &FontMap, n: &[u8]| m.get(n).and_then(|e| e.font_file).unwrap_or_default();
        let mut added = m.clone();
        added.apply_file(MapMode::Append, file);
        assert_eq!(font(&added, b"cmr10"), b"cmr10.pfb");
        assert_eq!(font(&added, b"baz"), b"b.pfb");
        // (a dvipdfm line in a file of pdfTeX's)
        assert_eq!(font(&added, b"foo"), b"utmr8a");
        m.apply_file(MapMode::Replace, file);
        assert_eq!(font(&m, b"cmr10"), b"mine.pfb");
        m.apply_file(MapMode::Remove, file);
        assert_eq!(m.get(b"cmr10"), None);
        assert_eq!(font(&m, b"foo"), b"utmr8a");
    }

    /// The map as it was read before the index: every line parsed, the
    /// first entry for each name kept, the lines applied in order.
    fn eager(data: &[u8], lines: &[&[u8]]) -> HashMap<Vec<u8>, MapEntry> {
        let mut m: HashMap<Vec<u8>, MapEntry> = HashMap::new();
        for line in data.split(|&c| c == b'\n' || c == b'\r') {
            if let Some(e) = parse_line(line) {
                m.entry(e.tfm.clone()).or_insert(e);
            }
        }
        for l in lines {
            let (mode, rest) = MapMode::of(l);
            let Some(e) = parse_line(rest) else { continue };
            match mode {
                MapMode::Remove => {
                    m.remove(&e.tfm);
                }
                MapMode::Replace => {
                    m.insert(e.tfm.clone(), e);
                }
                MapMode::Append => {
                    m.entry(e.tfm.clone()).or_insert(e);
                }
            }
        }
        m
    }

    #[test]
    fn the_index_answers_as_every_line_parsed() {
        let data: &[u8] = b"% c\n  \n\"x\" cmr5 CMR5 <cmr5.pfb\n<a.enc cmr6 CMR6\r\
            cmr7 CMR7 \"unterminated\n<< only.pfb\ncmr7 SECOND\n\tcmr8\t7 CMR8\n;x\n";
        let lines: [&[u8]; 6] = [
            b"+cmr5 NEW",
            b"cmr6 REPL <r.pfb",
            b"-cmr7",
            b"+cmr7 BACK",
            b"cmr9 NINE",
            b"-nonesuch",
        ];
        let want = eager(data, &lines);
        let mut m = FontMap::parse(data);
        for l in lines {
            m.apply_line(l);
        }
        for name in [
            &b"cmr5"[..],
            b"cmr6",
            b"cmr7",
            b"cmr8",
            b"cmr9",
            b"nonesuch",
            b"only.pfb",
        ] {
            assert_eq!(
                m.get(name),
                want.get(name).cloned(),
                "{}",
                String::from_utf8_lossy(name)
            );
        }
        // TeX Live's own map, every name, where there is one
        let Some(p) = flashtex_engine::resolver::discover_texlive()
            .and_then(|t| {
                std::process::Command::new(t.bin.join("kpsewhich"))
                    .arg("pdftex.map")
                    .output()
                    .ok()
            })
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|p| !p.is_empty())
        else {
            return;
        };
        let data = std::fs::read(p).unwrap();
        let want = eager(&data, &[]);
        let m = FontMap::parse(&data);
        assert_eq!(m.base.index.len(), want.len());
        for (k, v) in &want {
            assert_eq!(m.get(k).as_ref(), Some(v));
        }
    }

    /// `line_end` is the byte-at-a-time search, from every start, over
    /// bytes that sit next to `\n` and `\r` in every lane of a word.
    #[test]
    fn line_ends_are_the_first_newline() {
        let mut data = Vec::new();
        let mut x: u32 = 1;
        for _ in 0..4000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            data.push(match (x >> 16) % 23 {
                0 => b'\n',
                1 => b'\r',
                2 => 0x0b,
                3 => 0x0c,
                4 => 0x8a,
                5 => 0x00,
                6 => 0xff,
                k => b'a' + k as u8,
            });
        }
        for n in [0, 1, 7, 8, 9, 63, 4000] {
            let d = &data[..n];
            for start in 0..=n {
                let want = d[start..]
                    .iter()
                    .position(|&c| c == b'\n' || c == b'\r')
                    .map_or(n, |p| start + p);
                assert_eq!(line_end(d, start), want, "n {n} start {start}");
            }
        }
    }

    #[test]
    fn enc_files() {
        let e = parse_enc(b"% x\n/Enc [ /a/b %c\n /c ] def").unwrap();
        assert_eq!(e[0], b"a");
        assert_eq!(e[2], b"c");
        assert_eq!(e[3], b".notdef");
    }
}
