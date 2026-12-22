//! PDF objects in a resources dictionary as pdfTeX writes it
//! (`\pdfxform resources {...}`, `\pdfpageresources`): what a stream's `sh`
//! paints, for the display list's SHADING (spec §4.8).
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
    /// Anything else (a string, an indirect reference, `null`, …).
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
                        return Some(V::Other);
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

#[cfg(test)]
mod tests {
    use super::*;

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
