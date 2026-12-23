//! PDF objects in a resources dictionary as pdfTeX writes it
//! (`\pdfxform resources {...}`, `\pdfpageresources`): what a stream's `sh`
//! paints, for the display list's SHADING (spec §4.8), and what its `gs`
//! selects, for FILL_ALPHA and STROKE_ALPHA (§11.3).
//!
//! The display list carries a shading dictionary as the PDF has it, and the
//! client draws it with the PDF renderer's own shading code, so only what
//! that needs is read here: the dictionary's bytes, and whether it is one
//! v3 carries (axial or radial, in a Device colour space, with exponential
//! or stitched exponential functions, and nothing indirect).

/// A PDF object, as far as a shading needs one.
#[derive(Debug, PartialEq)]
enum V {
    Num(f64),
    Name(Vec<u8>),
    Bool(bool),
    Arr(Vec<V>),
    /// Entries, and the bytes of the whole `<< … >>`.
    Dict(Vec<(Vec<u8>, V)>, std::ops::Range<usize>),
    /// An indirect reference `n g R`: the object number.
    Ref(u32),
    /// Anything else (a string, `null`, …).
    Other,
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

fn delim(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn ws(c: u8) -> bool {
    matches!(c, b' ' | b'\n' | b'\r' | b'\t' | b'\x0c' | 0)
}

impl P<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if ws(c) {
                self.i += 1;
            } else if c == b'%' {
                while self.i < self.s.len() && !matches!(self.s[self.i], b'\n' | b'\r') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
    }

    fn word(&mut self) -> &[u8] {
        let a = self.i;
        while self.i < self.s.len() && !ws(self.s[self.i]) && !delim(self.s[self.i]) {
            self.i += 1;
        }
        &self.s[a..self.i]
    }

    /// The next object; `None` at the end, at a closing delimiter, or on
    /// something malformed.
    fn value(&mut self, depth: u32) -> Option<V> {
        if depth > 32 {
            return None;
        }
        self.skip();
        let c = *self.s.get(self.i)?;
        match c {
            b'/' => {
                self.i += 1;
                Some(V::Name(self.word().to_vec()))
            }
            b'[' => {
                self.i += 1;
                let mut a = vec![];
                loop {
                    self.skip();
                    if self.s.get(self.i) == Some(&b']') {
                        self.i += 1;
                        return Some(V::Arr(a));
                    }
                    a.push(self.value(depth + 1)?);
                }
            }
            b'<' if self.s.get(self.i + 1) == Some(&b'<') => {
                let start = self.i;
                self.i += 2;
                let entries = self.entries(depth + 1)?;
                self.skip();
                if self.s.get(self.i..self.i + 2) != Some(b">>") {
                    return None;
                }
                self.i += 2;
                Some(V::Dict(entries, start..self.i))
            }
            b'(' => {
                // a string: balanced parentheses, backslash escapes
                let mut n = 0;
                while self.i < self.s.len() {
                    match self.s[self.i] {
                        b'\\' => self.i += 1,
                        b'(' => n += 1,
                        b')' => {
                            n -= 1;
                            if n == 0 {
                                self.i += 1;
                                return Some(V::Other);
                            }
                        }
                        _ => {}
                    }
                    self.i += 1;
                }
                None
            }
            b'<' => {
                let end = self.s[self.i..].iter().position(|&c| c == b'>')?;
                self.i += end + 1;
                Some(V::Other)
            }
            b']' | b'>' | b')' | b'{' | b'}' => None,
            _ => {
                let w = self.word().to_vec();
                if w.is_empty() {
                    return None;
                }
                // an indirect reference: `n g R`
                let int = |t: &[u8]| !t.is_empty() && t.iter().all(u8::is_ascii_digit);
                if int(&w) {
                    let back = self.i;
                    self.skip();
                    let g = self.word().to_vec();
                    self.skip();
                    if int(&g) && self.word() == b"R" {
                        return Some(
                            std::str::from_utf8(&w)
                                .ok()
                                .and_then(|t| t.parse().ok())
                                .map_or(V::Other, V::Ref),
                        );
                    }
                    self.i = back;
                }
                Some(match &w[..] {
                    b"true" => V::Bool(true),
                    b"false" => V::Bool(false),
                    // `R` of an indirect reference, `null`, an operator
                    _ => match std::str::from_utf8(&w)
                        .ok()
                        .and_then(|t| t.parse::<f64>().ok())
                    {
                        Some(v) if v.is_finite() => V::Num(v),
                        _ => V::Other,
                    },
                })
            }
        }
    }

    /// Key-value pairs up to `>>` or the end.
    fn entries(&mut self, depth: u32) -> Option<Vec<(Vec<u8>, V)>> {
        let mut out = vec![];
        loop {
            self.skip();
            if self.i >= self.s.len() || self.s[self.i] == b'>' {
                return Some(out);
            }
            let V::Name(k) = self.value(depth)? else {
                return None;
            };
            let v = self.value(depth)?;
            out.push((k, v));
        }
    }
}

fn get<'a>(d: &'a [(Vec<u8>, V)], key: &[u8]) -> Option<&'a V> {
    d.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn nums(v: Option<&V>, n: usize) -> bool {
    matches!(v, Some(V::Arr(a)) if a.len() == n && a.iter().all(|x| matches!(x, V::Num(_))))
}

fn only(d: &[(Vec<u8>, V)], keys: &[&[u8]]) -> bool {
    d.iter().all(|(k, _)| keys.contains(&k.as_slice()))
}

/// A Type 2 (exponential) function of one input and `n` outputs.
fn exponential(v: &V, n: usize) -> bool {
    let V::Dict(d, _) = v else { return false };
    let c = |key: &[u8]| match get(d, key) {
        None => n == 1,
        some => nums(some, n),
    };
    only(d, &[b"FunctionType", b"Domain", b"C0", b"C1", b"N"])
        && matches!(get(d, b"FunctionType"), Some(V::Num(t)) if *t == 2.0)
        && nums(get(d, b"Domain"), 2)
        && matches!(get(d, b"N"), Some(V::Num(_)))
        && c(b"C0")
        && c(b"C1")
}

/// A Type 2 function, or a Type 3 (stitching) one of Type 2 functions.
fn function(v: &V, n: usize) -> bool {
    if exponential(v, n) {
        return true;
    }
    let V::Dict(d, _) = v else { return false };
    let Some(V::Arr(fs)) = get(d, b"Functions") else {
        return false;
    };
    !fs.is_empty()
        && only(
            d,
            &[
                b"FunctionType",
                b"Domain",
                b"Functions",
                b"Bounds",
                b"Encode",
            ],
        )
        && matches!(get(d, b"FunctionType"), Some(V::Num(t)) if *t == 3.0)
        && nums(get(d, b"Domain"), 2)
        && nums(get(d, b"Bounds"), fs.len() - 1)
        && nums(get(d, b"Encode"), 2 * fs.len())
        && fs.iter().all(|f| exponential(f, n))
}

/// Whether `v` is a shading v3 carries: type 2 (axial) or 3 (radial), in
/// DeviceGray, DeviceRGB or DeviceCMYK, with a function [`function`]
/// accepts, and no other keys than those (no `Background`, `BBox`,
/// `AntiAlias`, nothing indirect).
fn carried(v: &V) -> bool {
    let V::Dict(d, _) = v else { return false };
    let n = match get(d, b"ColorSpace") {
        Some(V::Name(cs)) if cs == b"DeviceGray" => 1,
        Some(V::Name(cs)) if cs == b"DeviceRGB" => 3,
        Some(V::Name(cs)) if cs == b"DeviceCMYK" => 4,
        _ => return false,
    };
    let coords = match get(d, b"ShadingType") {
        Some(V::Num(t)) if *t == 2.0 => 4,
        Some(V::Num(t)) if *t == 3.0 => 6,
        _ => return false,
    };
    only(
        d,
        &[
            b"ShadingType",
            b"ColorSpace",
            b"Coords",
            b"Domain",
            b"Function",
            b"Extend",
        ],
    ) && nums(get(d, b"Coords"), coords)
        && (get(d, b"Domain").is_none() || nums(get(d, b"Domain"), 2))
        && match get(d, b"Extend") {
            None => true,
            Some(V::Arr(a)) => a.len() == 2 && a.iter().all(|x| matches!(x, V::Bool(_))),
            _ => false,
        }
        && get(d, b"Function").is_some_and(|f| function(f, n))
}

/// The bytes of shading `/<name>` of `resources` (the inside of a resources
/// dictionary, as pdfTeX writes `\pdfxform resources` or
/// `\pdfpageresources`), when it is written there (not by reference) and
/// is one v3 carries ([`carried`]).
pub fn shading(resources: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    let mut p = P { s: resources, i: 0 };
    let top = p.entries(0)?;
    p.skip();
    if p.i != resources.len() {
        return None;
    }
    let Some(V::Dict(shadings, _)) = get(&top, b"Shading") else {
        return None;
    };
    let sh = get(shadings, name)?;
    let V::Dict(_, range) = sh else { return None };
    carried(sh).then(|| resources[range.clone()].to_vec())
}

/// Whether `annot`, an annotation dictionary as `\pdfannot` writes it (the
/// inside of the dictionary, pdfTeX adding `/Type /Annot` and `/Rect`), is
/// a link annotation: its own `/Subtype` is `/Link` (ISO 32000-1 §12.5.6.5).
/// A `/Subtype` in a nested dictionary does not count; nor does a
/// dictionary this cannot read.
pub fn is_link_annot(annot: &[u8]) -> bool {
    let mut p = P { s: annot, i: 0 };
    let Some(top) = p.entries(0) else {
        return false;
    };
    p.skip();
    p.i == annot.len() && matches!(get(&top, b"Subtype"), Some(V::Name(n)) if n == b"Link")
}

/// Where a resources dictionary has its `/ExtGState` entries.
pub type ExtGStates = Entry;

/// Where `resources` (as [`shading`] reads them) has its ExtGState
/// dictionary, if it has one.
pub fn ext_gstates(resources: &[u8]) -> Option<ExtGStates> {
    entry(resources, b"ExtGState")
}

/// Where a resources dictionary has a category of resources
/// (`/ExtGState`, `/ColorSpace`, `/Pattern`).
#[derive(Debug, PartialEq)]
pub enum Entry {
    /// Written there: the bytes of the `<< … >>` in the resources.
    Direct(std::ops::Range<usize>),
    /// In object `n` (`/ExtGState n 0 R`): pgf's, a `\pdfobj` it writes
    /// at the end of the document.
    Ref(u32),
}

/// Where `resources` (as [`shading`] reads them) has its `/<key>`
/// dictionary, if it has one.
pub fn entry(resources: &[u8], key: &[u8]) -> Option<Entry> {
    let mut p = P { s: resources, i: 0 };
    let top = p.entries(0)?;
    p.skip();
    if p.i != resources.len() {
        return None;
    }
    match get(&top, key)? {
        V::Dict(_, range) => Some(Entry::Direct(range.clone())),
        V::Ref(n) => Some(Entry::Ref(*n)),
        _ => None,
    }
}

/// The top dictionary's entries of `dict` (`<< … >>`, as [`ext_gstate`]
/// reads it).
fn top(dict: &[u8]) -> Option<Vec<(Vec<u8>, V)>> {
    let mut p = P { s: dict, i: 0 };
    match p.value(0) {
        Some(V::Dict(d, _)) => Some(d),
        _ => None,
    }
}

/// The top-level entries of `attr`, the text of `\pdfpageattr` or
/// `\pdfpagesattr` (pdfTeX prints it as it is into the page object, or into
/// the root `/Pages` node), whose key is `/<key>` as a PDF reader reads the
/// name (`#xx` escapes decoded): the bytes of each value, in order. A key in
/// a nested dictionary, a string or a comment is not one. `None` when the
/// text is not a sequence of entries (what a reader makes of the dictionary
/// is then not known).
pub fn page_entries<'a>(attr: &'a [u8], key: &[u8]) -> Option<Vec<&'a [u8]>> {
    let mut p = P { s: attr, i: 0 };
    let mut out = vec![];
    loop {
        p.skip();
        if p.i >= attr.len() {
            return Some(out);
        }
        let V::Name(k) = p.value(0)? else {
            return None;
        };
        p.skip();
        let a = p.i;
        p.value(0)?;
        if name_bytes(&k) == key {
            out.push(&attr[a..p.i]);
        }
    }
}

/// A name's bytes, its `#xx` escapes decoded (PDF 32000-1 §7.3.5).
fn name_bytes(raw: &[u8]) -> Vec<u8> {
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'#' && i + 2 < raw.len() {
            if let (Some(h), Some(l)) = (hex(raw[i + 1]), hex(raw[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(raw[i]);
        i += 1;
    }
    out
}

/// A rectangle as a page box writes it: an array of four numbers, exactly
/// (`[-20 -10 80 80]`, `[0 0 595.276 841.89]`); `None` for anything else (an
/// indirect reference, another count).
pub fn rect(v: &[u8]) -> Option<[super::fixed::Fx; 4]> {
    let inner = v.strip_prefix(b"[")?.strip_suffix(b"]")?;
    let mut out = [super::fixed::Fx::ZERO; 4];
    let mut n = 0;
    for t in inner.split(|&c| ws(c)).filter(|t| !t.is_empty()) {
        *out.get_mut(n)? = super::fixed::Fx::parse(t)?;
        n += 1;
    }
    (n == 4).then_some(out)
}

/// An integer as a PDF writes one (`90`, `-90`, `+180`); `None` for
/// anything else (`90.0`, `5 0 R`).
pub fn integer(v: &[u8]) -> Option<i64> {
    let digits = v.strip_prefix(b"-").or(v.strip_prefix(b"+")).unwrap_or(v);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(v).ok()?.parse().ok()
}

/// Whether a form's `\pdfxform attr` (entries of the form's dictionary, as
/// pdfTeX prints them there) makes it a transparency group: `/Group` with
/// `/S /Transparency` (PDF 32000-1 §11.6.6), as pgf's `transparency group`.
pub fn transparency_group(attr: &[u8]) -> bool {
    let mut s = b"<<".to_vec();
    s.extend_from_slice(attr);
    s.extend_from_slice(b"\n>>");
    let Some(V::Dict(d, _)) = (P { s: &s, i: 0 }).value(0) else {
        return false;
    };
    matches!(get(&d, b"Group"), Some(V::Dict(g, _))
        if matches!(get(g, b"S"), Some(V::Name(n)) if n == b"Transparency"))
}

/// Colour space `/<name>` of `dict` (a `/ColorSpace` dictionary) as a
/// pattern space v3 carries (spec §4.11): `[/Pattern /DeviceGray]`,
/// `/DeviceRGB`, `/DeviceCMYK` (the base's components: pgf's `/pgfprgb`),
/// or `/Pattern` alone (0, a coloured pattern's).
pub fn pattern_space(dict: &[u8], name: &[u8]) -> Option<u8> {
    let d = top(dict)?;
    match get(&d, name)? {
        V::Name(n) if n == b"Pattern" => Some(0),
        V::Arr(a) => match &a[..] {
            [V::Name(p)] if p == b"Pattern" => Some(0),
            [V::Name(p), V::Name(b)] if p == b"Pattern" => match &b[..] {
                b"DeviceGray" => Some(1),
                b"DeviceRGB" => Some(3),
                b"DeviceCMYK" => Some(4),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// The object pattern `/<name>` of `dict` (a `/Pattern` dictionary) is,
/// when it names one by reference (pgf's `\pdfobj stream`s).
pub fn pattern_ref(dict: &[u8], name: &[u8]) -> Option<u32> {
    match get(&top(dict)?, name)? {
        V::Ref(n) => Some(*n),
        _ => None,
    }
}

/// Whether `attr` (the inside of a pattern stream's dictionary, as
/// `\pdfobj stream attr {…}` gives it) is a tiling pattern v3 carries:
/// `/PatternType 1` with its `/PaintType`, `/TilingType`, `/BBox`,
/// `/XStep`, `/YStep` and, optionally, `/Matrix`, and resources that name
/// nothing (pgf's `/Resources << /Pattern << >> >>`), so that the cell's
/// content stream draws the same wherever it is carried; no other key.
pub fn tiling_pattern(attr: &[u8]) -> bool {
    let mut p = P { s: attr, i: 0 };
    let Some(d) = p.entries(0) else { return false };
    p.skip();
    if p.i != attr.len() {
        return false;
    }
    let num = |k: &[u8], ok: &dyn Fn(f64) -> bool| matches!(get(&d, k), Some(V::Num(v)) if ok(*v));
    let empty_resources = match get(&d, b"Resources") {
        None => true,
        Some(V::Dict(r, _)) => r
            .iter()
            .all(|(_, v)| matches!(v, V::Dict(e, _) if e.is_empty())),
        _ => false,
    };
    only(
        &d,
        &[
            b"Type",
            b"PatternType",
            b"PaintType",
            b"TilingType",
            b"BBox",
            b"XStep",
            b"YStep",
            b"Matrix",
            b"Resources",
        ],
    ) && get(&d, b"Type").is_none_or(|t| *t == V::Name(b"Pattern".to_vec()))
        && num(b"PatternType", &|v| v == 1.0)
        && num(b"PaintType", &|v| v == 1.0 || v == 2.0)
        && num(b"TilingType", &|v| v == 1.0 || v == 2.0 || v == 3.0)
        && nums(get(&d, b"BBox"), 4)
        && num(b"XStep", &|v| v != 0.0)
        && num(b"YStep", &|v| v != 0.0)
        && get(&d, b"Matrix").is_none_or(|m| nums(Some(m), 6))
        && empty_resources
}

/// The matrix and shading object of a shading pattern v3 carries, from its
/// dictionary's bytes (`<< … >>`, a `\pdfobj` pgfplots writes for a `surf`
/// or `patch` plot with `shader=interp`): `/PatternType 2`, `/Shading n 0
/// R` and, optionally, `/Type /Pattern` and a `/Matrix` (else the
/// identity); no other key (no `/ExtGState`).
pub fn shading_pattern(dict: &[u8]) -> Option<([f64; 6], u32)> {
    let mut p = P { s: dict, i: 0 };
    let Some(V::Dict(d, _)) = p.value(0) else {
        return None;
    };
    p.skip();
    if p.i != dict.len() {
        return None;
    }
    let ok = only(&d, &[b"Type", b"PatternType", b"Matrix", b"Shading"])
        && get(&d, b"Type").is_none_or(|t| *t == V::Name(b"Pattern".to_vec()))
        && matches!(get(&d, b"PatternType"), Some(V::Num(t)) if *t == 2.0);
    let m = match get(&d, b"Matrix") {
        None => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        Some(V::Arr(a)) if a.len() == 6 => {
            let mut m = [0.0; 6];
            for (k, v) in a.iter().enumerate() {
                let V::Num(x) = v else { return None };
                m[k] = *x;
            }
            m
        }
        _ => return None,
    };
    match get(&d, b"Shading") {
        Some(V::Ref(n)) if ok => Some((m, *n)),
        _ => None,
    }
}

/// Whether `attr` (the inside of a shading stream's dictionary, as
/// `\pdfobj stream attr {…}` gives it) is a mesh shading v3 carries:
/// ShadingType 4 or 5 (pgfplots' free-form and lattice-form triangle
/// meshes), 6 or 7 (patch meshes), in DeviceGray, DeviceRGB or DeviceCMYK,
/// with its `/BitsPerCoordinate`, `/BitsPerComponent`, `/BitsPerFlag`
/// (not 5) or `/VerticesPerRow` (5), `/Decode`, optionally a `/Function`
/// [`function`] accepts and an `/ASCIIHexDecode` `/Filter`; no other key
/// (no `/Background`, `/BBox`, `/AntiAlias`), nothing indirect.
pub fn mesh_shading(attr: &[u8]) -> bool {
    let mut p = P { s: attr, i: 0 };
    let Some(d) = p.entries(0) else { return false };
    p.skip();
    if p.i != attr.len() {
        return false;
    }
    let n = match get(&d, b"ColorSpace") {
        Some(V::Name(cs)) if cs == b"DeviceGray" => 1,
        Some(V::Name(cs)) if cs == b"DeviceRGB" => 3,
        Some(V::Name(cs)) if cs == b"DeviceCMYK" => 4,
        _ => return false,
    };
    let t = match get(&d, b"ShadingType") {
        Some(V::Num(t)) if [4.0, 5.0, 6.0, 7.0].contains(t) => *t,
        _ => return false,
    };
    let bits = |k: &[u8], ok: &[f64]| matches!(get(&d, k), Some(V::Num(b)) if ok.contains(b));
    let f = get(&d, b"Function");
    let comps = if f.is_some() { 1 } else { n };
    only(
        &d,
        &[
            b"ShadingType",
            b"ColorSpace",
            b"BitsPerCoordinate",
            b"BitsPerComponent",
            b"BitsPerFlag",
            b"VerticesPerRow",
            b"Decode",
            b"Function",
            b"Filter",
        ],
    ) && bits(
        b"BitsPerCoordinate",
        &[1.0, 2.0, 4.0, 8.0, 12.0, 16.0, 24.0, 32.0],
    ) && bits(b"BitsPerComponent", &[1.0, 2.0, 4.0, 8.0, 12.0, 16.0])
        && if t == 5.0 {
            get(&d, b"BitsPerFlag").is_none()
                && matches!(get(&d, b"VerticesPerRow"), Some(V::Num(v)) if *v >= 2.0 && v.fract() == 0.0)
        } else {
            bits(b"BitsPerFlag", &[2.0, 4.0, 8.0]) && get(&d, b"VerticesPerRow").is_none()
        }
        && nums(get(&d, b"Decode"), 4 + 2 * comps)
        && f.is_none_or(|f| function(f, n))
        && get(&d, b"Filter").is_none_or(|f| *f == V::Name(b"ASCIIHexDecode".to_vec()))
}

/// The graphics state parameters `/<name>` of `dict` (an ExtGState
/// dictionary's bytes, `<< … >>`) sets, or why the display list cannot
/// carry them: of an ExtGState, v3 carries `ca`, `CA` and a luminosity
/// `SMask` (`/S /Luminosity` and `/G`, no `/BC` or `/TR`) or `/None`, and
/// the defaults of `Type`, `BM` (`/Normal`, `/Compatible`) and `AIS`
/// (`false`); any other key, or another value, is the reason (`gs /BM`,
/// `gs /SMask /Alpha`).
pub fn ext_gstate(dict: &[u8], name: &[u8]) -> Result<super::interp::ExtG, String> {
    let mut p = P { s: dict, i: 0 };
    let all = match p.value(0) {
        Some(V::Dict(d, _)) => d,
        _ => return Err("gs".into()),
    };
    let Some(V::Dict(d, _)) = get(&all, name) else {
        return Err("gs".into());
    };
    let mut g = super::interp::ExtG::default();
    for (k, v) in d {
        let ok = match (&k[..], v) {
            (b"Type", V::Name(t)) => t == b"ExtGState",
            (b"ca", V::Num(a)) => {
                g.fill_alpha = Some(*a);
                true
            }
            (b"CA", V::Num(a)) => {
                g.stroke_alpha = Some(*a);
                true
            }
            (b"SMask", V::Name(m)) => {
                g.soft_mask = Some(None);
                m == b"None"
            }
            (b"SMask", V::Dict(m, _)) => {
                let mut group = None;
                for (k, v) in m {
                    match (&k[..], v) {
                        (b"Type", V::Name(t)) if t == b"Mask" => {}
                        (b"S", V::Name(s)) if s == b"Luminosity" => {}
                        (b"G", V::Ref(n)) => group = Some(*n),
                        (b"S", V::Name(s)) => {
                            return Err(format!("gs /SMask /{}", String::from_utf8_lossy(s)))
                        }
                        _ => return Err(format!("gs /SMask /{}", String::from_utf8_lossy(k))),
                    }
                }
                g.soft_mask = Some(group);
                group.is_some()
            }
            (b"BM", V::Name(m)) => m == b"Normal" || m == b"Compatible",
            (b"AIS", V::Bool(b)) => !b,
            _ => false,
        };
        if !ok {
            return Err(format!("gs /{}", String::from_utf8_lossy(k)));
        }
    }
    Ok(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `\pdfpageattr`'s entries as a reader reads the page dictionary
    /// (#2473): top-level keys only, `#xx` decoded, every one in order.
    #[test]
    fn page_entries_are_the_top_level_keys() {
        fn e<'a>(a: &'a [u8], k: &[u8]) -> Option<Vec<&'a [u8]>> {
            page_entries(a, k)
        }
        assert_eq!(
            e(b"/MediaBox [-20 -10 80 80] /Rotate 90", b"MediaBox"),
            Some(vec![&b"[-20 -10 80 80]"[..]])
        );
        assert_eq!(
            e(b"/Rotate 90 /Rotate 0", b"Rotate"),
            Some(vec![&b"90"[..], b"0"])
        );
        // a string, a comment, a nested dictionary, another name: not it
        for a in [
            &b"/Foo (/MediaBox [1 2 3 4])"[..],
            b"% /MediaBox [1 2 3 4]\n/Foo 1",
            b"/Group << /MediaBox [1 2 3 4] >>",
            b"/MediaBoxX [1 2 3 4]",
        ] {
            assert_eq!(
                e(a, b"MediaBox"),
                Some(vec![]),
                "{}",
                String::from_utf8_lossy(a)
            );
        }
        assert_eq!(
            e(b"/Media#42ox [0 0 1 1]", b"MediaBox"),
            Some(vec![&b"[0 0 1 1]"[..]])
        );
        assert_eq!(
            e(b"/MediaBox 12 0 R", b"MediaBox"),
            Some(vec![&b"12 0 R"[..]])
        );
        assert_eq!(e(b"", b"MediaBox"), Some(vec![]));
        // not a sequence of entries
        for a in [
            &b"/Rotate"[..],
            b"\\the \\pdfpageattr /Rotate 90",
            b"90 /Rotate",
            b"/A 1 >>",
        ] {
            assert_eq!(e(a, b"Rotate"), None, "{}", String::from_utf8_lossy(a));
        }
    }

    #[test]
    fn a_page_box_is_four_numbers() {
        use crate::displaylist::fixed::Fx;
        let f = |s: &str| Fx::parse(s.as_bytes()).unwrap();
        assert_eq!(
            rect(b"[-20 -10 80 80]"),
            Some([f("-20"), f("-10"), f("80"), f("80")])
        );
        assert_eq!(
            rect(b"[ 0 0 595.276\n841.89 ]"),
            Some([f("0"), f("0"), f("595.276"), f("841.89")])
        );
        for v in [
            &b"[0 0 1]"[..],
            b"[0 0 1 2 3]",
            b"12 0 R",
            b"[0 0 1 2 0 R]",
            b"[0 0 a b]",
        ] {
            assert_eq!(rect(v), None, "{}", String::from_utf8_lossy(v));
        }
        assert_eq!(integer(b"90"), Some(90));
        assert_eq!(integer(b"-90"), Some(-90));
        assert_eq!(integer(b"+180"), Some(180));
        for v in [&b"90.0"[..], b"5 0 R", b"/Foo", b"", b"-"] {
            assert_eq!(integer(v), None, "{}", String::from_utf8_lossy(v));
        }
    }

    #[test]
    fn a_group_attr_is_a_transparency_group() {
        // pgf's `transparency group` and fadings' masks; graphicx's PDF attr
        assert!(transparency_group(
            b" /Group << /S /Transparency\n /I false /K false >> "
        ));
        assert!(transparency_group(
            b"/Decode[1 0]/Group<</S/Transparency/K false/I false>>/Interpolate true"
        ));
        assert!(!transparency_group(b""));
        assert!(!transparency_group(b"/Interpolate true"));
        assert!(!transparency_group(b"/Group 12 0 R"));
        assert!(!transparency_group(b"/Group << /S /Other >>"));
    }

    /// pgf's pattern resources: the `/ColorSpace` and `/Pattern` it writes
    /// at the end of the document, and a pattern's `\pdfobj stream` attrs.
    #[test]
    fn shading_patterns_and_mesh_shadings() {
        // pgfplots' surf shading: a `\pdfobj` pattern naming a stream.
        let pat = b"<<\n/Type /Pattern\n/PatternType 2\n/Matrix [1 0 0 1 0.0 22.27989] \n/Shading 4 0 R \n>>";
        assert_eq!(
            shading_pattern(pat),
            Some(([1.0, 0.0, 0.0, 1.0, 0.0, 22.27989], 4))
        );
        assert_eq!(
            shading_pattern(b"<< /PatternType 2 /Shading 9 0 R >>"),
            Some(([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 9))
        );
        for bad in [
            &b"<< /PatternType 1 /Shading 9 0 R >>"[..],
            b"<< /PatternType 2 /Shading << /ShadingType 2 >> >>",
            b"<< /PatternType 2 /Shading 9 0 R /ExtGState << /CA 0.5 >> >>",
            b"<< /PatternType 2 /Shading 9 0 R /Matrix [1 0 0 1] >>",
        ] {
            assert_eq!(
                shading_pattern(bad),
                None,
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        let surf = b"/ShadingType 4 /BitsPerCoordinate 24 /BitsPerComponent 16 /BitsPerFlag 8 /ColorSpace /DeviceRGB /Decode [-16383.999992 16384 -16383.999992 16384 0 1000] /Function << /FunctionType 3 /Domain [0 1000] /Functions [<< /FunctionType 2 /Domain [0 1000] /C0 [0 0 1] /C1 [1 1 0] /N 1 >> << /FunctionType 2 /Domain [0 1000] /C0 [1 1 0] /C1 [1 0 0] /N 1 >>] /Bounds [500] /Encode [0 1 0 1] >>";
        assert!(mesh_shading(surf));
        let surf = String::from_utf8_lossy(surf);
        for (from, to) in [
            ("/ShadingType 4", "/ShadingType 1"),
            ("/DeviceRGB", "/Indexed"),
            ("/BitsPerFlag 8", "/BitsPerFlag 3"),
            ("/BitsPerFlag 8", "/VerticesPerRow 4"),
            (" 0 1000]", "]"),
            ("/N 1 >>]", "/N 1 >> 7 0 R]"),
            ("/ColorSpace", "/AntiAlias true /ColorSpace"),
        ] {
            assert!(!mesh_shading(surf.replace(from, to).as_bytes()), "{to}");
        }
        assert!(mesh_shading(
            surf.replace("/ShadingType 4", "/ShadingType 5")
                .replace("/BitsPerFlag 8", "/VerticesPerRow 15")
                .as_bytes()
        ));
        let plain = "/ShadingType 4 /BitsPerCoordinate 16 /BitsPerComponent 8 /BitsPerFlag 8 /ColorSpace /DeviceGray /Decode [0 100 0 100 0 1] /Filter /ASCIIHexDecode";
        assert!(mesh_shading(plain.as_bytes()));
        assert!(!mesh_shading(plain.replace("ASCIIHex", "Flate").as_bytes()));
    }

    #[test]
    fn pattern_spaces_and_patterns() {
        let res = b"/ColorSpace 3 0 R /Pattern 2 0 R /ExtGState 1 0 R /Font << /F1 4 0 R >>";
        assert_eq!(entry(res, b"Pattern"), Some(Entry::Ref(2)));
        assert_eq!(entry(res, b"ColorSpace"), Some(Entry::Ref(3)));
        assert_eq!(entry(res, b"Shading"), None);
        let res = b"/ColorSpace << /pgfprgb [/Pattern /DeviceRGB] >>";
        assert_eq!(entry(res, b"ColorSpace"), Some(Entry::Direct(12..48)));
        let cs = b"<< /pgfprgb [/Pattern /DeviceRGB] /pgfpgray [/Pattern /DeviceGray] /pgfpcmyk [/Pattern /DeviceCMYK] /P /Pattern /Q [/Pattern] /i [/ICCBased 5 0 R] >>";
        assert_eq!(pattern_space(cs, b"pgfprgb"), Some(3));
        assert_eq!(pattern_space(cs, b"pgfpgray"), Some(1));
        assert_eq!(pattern_space(cs, b"pgfpcmyk"), Some(4));
        assert_eq!(pattern_space(cs, b"P"), Some(0));
        assert_eq!(pattern_space(cs, b"Q"), Some(0));
        assert_eq!(pattern_space(cs, b"i"), None);
        assert_eq!(pattern_space(cs, b"none"), None);
        let pats = b"<< /pgfpat3 297 0 R /d << /PatternType 1 >> >>";
        assert_eq!(pattern_ref(pats, b"pgfpat3"), Some(297));
        assert_eq!(pattern_ref(pats, b"d"), None);
        let pgf = b" /Type /Pattern /PatternType 1 /PaintType 2 /TilingType 1 /BBox [-0.99628 -0.99628 3.9851 3.9851] /XStep 2.98883 /YStep 2.98883 /Matrix [1.0 0.0 0.0 1.0 0.0 0.0] /Resources <</Pattern<<>>>> ";
        assert!(tiling_pattern(pgf));
        assert!(tiling_pattern(
            b"/PatternType 1 /PaintType 1 /TilingType 2 /BBox [0 0 1 1] /XStep 1 /YStep 1"
        ));
        for bad in [
            &b"/PatternType 2 /Shading 4 0 R"[..],
            b"/PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 1 1] /XStep 1 /YStep 1 /Resources << /Font << /F1 4 0 R >> >>",
            b"/PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 1 1] /XStep 0 /YStep 1",
            b"/PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 1] /XStep 1 /YStep 1",
            b"/PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 1 1] /XStep 1 /YStep 1 /Extra 1",
        ] {
            assert!(!tiling_pattern(bad), "{}", String::from_utf8_lossy(bad));
        }
    }

    // As pgfsys-pdftex.def's \pgfsys@horishading writes them (pgf 3.1.11).
    const AXIAL: &str = "/Shading << /Sh << /ShadingType 2 /ColorSpace /DeviceRGB /Domain [0.0 100.00128] /Coords [0 0 100.00128 0] /Function << /FunctionType 3 /Domain [0.0 100.00128] /Functions [ << /FunctionType 2 /Domain [0.0 100.00128] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> << /FunctionType 2 /Domain [0.0 100.00128] /C0 [0 0 1] /C1 [0 0 1] /N 1 >> ] /Bounds [ 50.00064] /Encode [0 1 0 1] >> /Extend [false false] >> >>";

    #[test]
    fn a_pgf_shading_is_read_as_written() {
        let d = shading(AXIAL.as_bytes(), b"Sh").unwrap();
        assert!(d.starts_with(b"<< /ShadingType 2"));
        assert!(d.ends_with(b"/Extend [false false] >>"));
        let at = AXIAL.find("<< /ShadingType").unwrap();
        assert_eq!(&AXIAL.as_bytes()[at..at + d.len()], &d[..]);
        assert_eq!(shading(AXIAL.as_bytes(), b"Other"), None);
        let radial = "/ColorSpace 7 0 R /Shading << /Sh << /ShadingType 3 /ColorSpace /DeviceCMYK /Domain [0 25] /Coords [25 25 0 25 25 25] /Function << /FunctionType 2 /Domain [0 25] /C0 [0 0 0 0] /C1 [1 0 1 0] /N 1 >> /Extend [true false] >> >> /ExtGState 9 0 R";
        assert!(shading(radial.as_bytes(), b"Sh").is_some());
    }

    #[test]
    fn pgf_ext_gstates_are_found_and_read() {
        use super::super::interp::ExtG;
        let res = b"/ColorSpace 7 0 R /Pattern 8 0 R /ExtGState 9 0 R";
        assert_eq!(ext_gstates(res), Some(ExtGStates::Ref(9)));
        let res = b"/ExtGState << /a << /ca 0.5 >> >>";
        assert_eq!(ext_gstates(res), Some(ExtGStates::Direct(11..33)));
        assert_eq!(ext_gstates(b"/Shading << >>"), None);
        // As pgfsys-pdftex.def writes object 9 at the end of the document.
        let obj = b"<</pgf@CA0.03<</CA 0.03>>/pgf@ca0<</ca 0>>/pgf@ca1.0<</ca 1.0>>/pgfsmask11<</SMask<</S/Luminosity/G 11 0 R>>>>/b<</Type/ExtGState/ca 0.5/CA 0.25/BM/Normal/AIS false/SMask/None>>>>";
        assert_eq!(
            ext_gstate(obj, b"pgf@CA0.03"),
            Ok(ExtG {
                stroke_alpha: Some(0.03),
                ..ExtG::default()
            })
        );
        assert_eq!(
            ext_gstate(obj, b"pgf@ca0"),
            Ok(ExtG {
                fill_alpha: Some(0.0),
                ..ExtG::default()
            })
        );
        assert_eq!(
            ext_gstate(obj, b"b"),
            Ok(ExtG {
                fill_alpha: Some(0.5),
                stroke_alpha: Some(0.25),
                soft_mask: Some(None)
            })
        );
        assert_eq!(
            ext_gstate(obj, b"pgfsmask11"),
            Ok(ExtG {
                soft_mask: Some(Some(11)),
                ..ExtG::default()
            })
        );
        assert_eq!(
            ext_gstate(b"<</a<</SMask<</S/Alpha/G 4 0 R>>>>>>", b"a"),
            Err("gs /SMask /Alpha".into())
        );
        assert_eq!(
            ext_gstate(b"<</a<</SMask<</S/Luminosity/G 4 0 R/BC[1]>>>>>>", b"a"),
            Err("gs /SMask /BC".into())
        );
        assert_eq!(ext_gstate(obj, b"missing"), Err("gs".into()));
        assert_eq!(
            ext_gstate(b"<</a<</BM/Multiply>>>>", b"a"),
            Err("gs /BM".into())
        );
        assert_eq!(ext_gstate(b"<</a<</LW 2>>>>", b"a"), Err("gs /LW".into()));
    }

    #[test]
    fn what_v3_does_not_carry_is_none() {
        for (from, to) in [
            ("/ShadingType 2", "/ShadingType 4"),
            ("/ColorSpace /DeviceRGB", "/ColorSpace [/ICCBased 5 0 R]"),
            ("/ColorSpace /DeviceRGB", "/ColorSpace /DeviceGray"),
            (
                "/Extend [false false]",
                "/Extend [false false] /Background [1 1 1]",
            ),
            (
                "/Extend [false false]",
                "/Extend [false false] /AntiAlias true",
            ),
            ("/Coords [0 0 100.00128 0]", "/Coords [0 0 100.00128]"),
            ("/N 1 >> <<", "/N 1 >> 12 0 R <<"),
            ("/FunctionType 3", "/FunctionType 0"),
            ("/Shading << /Sh <<", "/Shading << /Sh 14 0 R /X <<"),
            ("/Bounds [ 50.00064]", "/Bounds [ 50.00064 60]"),
        ] {
            let r = AXIAL.replacen(from, to, 1);
            assert_ne!(r, AXIAL, "{to}");
            assert_eq!(shading(r.as_bytes(), b"Sh"), None, "{to}");
        }
        // malformed
        for r in [
            "/Shading << /Sh << /ShadingType 2",
            "/Shading [",
            "Shading << >>",
            "",
        ] {
            assert_eq!(shading(r.as_bytes(), b"Sh"), None, "{r}");
        }
    }

    /// `\pdfannot`'s dictionaries: a link is one whose own `/Subtype` is
    /// `/Link`, however the tokens space it (#2589).
    #[test]
    fn a_link_annotation_is_one_whose_subtype_is_link() {
        for d in [
            // ocgx2's \toggleocgs, through l3pdf's \pbs_pdfannot:nnnn
            "/Subtype/Link /Border [0 0 0] /A <</S/SetOCGState /State [/Toggle 12 0 R]>>",
            "/Subtype /Link /A << /S /URI /URI (http://x.org/a\\)b) >>",
            "/A<</S/URI/URI(http://x.org)>>/Subtype/Link",
            "  /Subtype\n/Link /Contents <4C696E6B> % a comment\n",
        ] {
            assert!(is_link_annot(d.as_bytes()), "{d}");
        }
        for d in [
            "/Subtype/Text /Contents (a note)",
            "/Subtype/Widget /FT/Btn /A <</S/JavaScript /JS (x)>>",
            "/Subtype/LinkX",
            "/Subtype (Link)",
            // only a nested dictionary's subtype
            "/Subtype/Popup /Parent << /Subtype /Link >>",
            "/MK << /Subtype /Link >>",
            // what this cannot read
            "/Subtype/Link >> /Extra",
            "/Subtype/Link {",
            "",
        ] {
            assert!(!is_link_annot(d.as_bytes()), "{d}");
        }
    }
}
