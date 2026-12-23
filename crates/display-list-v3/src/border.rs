//! A link annotation's border as a PDF viewer draws it (spec §4.5,
//! `LINK_BORDERS`): read from the annotation's dictionary, by the rules of
//! ISO 32000-1 §12.5.2 (Table 164: `/Border`, `/C`, `/F`), §12.5.4 (Table
//! 166: `/BS`) and §12.5.6.5 (Table 173: `/BS` overrides `/Border`, `/AP`
//! overrides both).
//!
//! Both hosts hand the dictionary's bytes here (pdfTeX's `\pdfstartlink
//! attr{…}`, a `\pdfannot`'s own dictionary, the dictionary of xdvipdfmx's
//! `pdf:bann`), so the rules exist once.

/// The border styles of `/BS /S` (ISO 32000-1 Table 166).
pub mod style {
    /// `/S`: a solid rectangle round the annotation (the default).
    pub const SOLID: u8 = 0;
    /// `/D`: a dashed rectangle, in the border's dash array.
    pub const DASHED: u8 = 1;
    /// `/U`: a single line along the bottom of the rectangle.
    pub const UNDERLINE: u8 = 2;
    /// `/B`: an embossed rectangle (a client may draw it solid).
    pub const BEVELED: u8 = 3;
    /// `/I`: an engraved rectangle (a client may draw it solid).
    pub const INSET: u8 = 4;
}

/// One link's border: `LINK_BORDERS` holds one per `LINKS` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkBorder {
    /// The line width in default user space (bp); 0: no border.
    pub width: f64,
    /// [`style`]: solid, dashed, underline, beveled, inset.
    pub style: u8,
    /// The dash array (bp, phase 0) of a dashed border; empty otherwise.
    pub dash: Vec<f64>,
    /// `/C`: 1 component DeviceGray, 3 DeviceRGB, 4 DeviceCMYK; empty for
    /// a border that is not drawn.
    pub color: Vec<f64>,
}

impl LinkBorder {
    /// A border a viewer does not draw (no width, no colour, hidden, or an
    /// appearance stream drawn instead).
    pub fn none() -> LinkBorder {
        LinkBorder {
            width: 0.0,
            style: style::SOLID,
            dash: Vec::new(),
            color: Vec::new(),
        }
    }

    /// Whether a viewer draws anything for it.
    pub fn visible(&self) -> bool {
        self.width > 0.0 && !self.color.is_empty()
    }

    /// The border a viewer draws for a link annotation whose dictionary is
    /// `dict`: its entries (`/Border[0 0 1]/H/I/C[1 0 0]`, as pdfTeX gets
    /// them from `\pdfstartlink attr{…}`), or a whole `<< … >>`. A key given
    /// twice counts as its last value, as viewers read such dictionaries.
    /// A dictionary this cannot read has no border (the preview then shows
    /// the page as it did before borders were drawn).
    ///
    /// * `/F` with Hidden (2) or NoView (32): none;
    /// * `/AP`: none (the viewer draws the appearance stream instead);
    /// * `/BS`: its `/W` (1), `/S` (`/S`; an unknown style is solid) and,
    ///   for `/D`, its `/D` (`[3]`); `/Border` is then ignored;
    /// * else `/Border [hr vr w [dash]]` (`[0 0 1]`): width `w`, dashed
    ///   with a dash array that has a length above 0; the corner radii are
    ///   not carried;
    /// * `/C`: the colour (absent: black; `[]`: transparent, none).
    pub fn of_annot(dict: &[u8]) -> LinkBorder {
        Self::resolve(dict).unwrap_or_else(Self::none)
    }

    fn resolve(dict: &[u8]) -> Option<LinkBorder> {
        let mut p = P { s: dict, i: 0 };
        p.skip();
        let entries = if dict[p.i..].starts_with(b"<<") {
            match p.value(0)? {
                V::Dict(d) => d,
                _ => return None,
            }
        } else {
            p.entries(0)?
        };
        p.skip();
        if p.i != dict.len() {
            return None;
        }
        let get = |k: &[u8]| entries.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v);
        if let Some(f) = get(b"F") {
            let V::Num(f) = f else { return None };
            if *f < 0.0 || f.fract() != 0.0 {
                return None;
            }
            if (*f as u64) & (2 | 32) != 0 {
                return None;
            }
        }
        if get(b"AP").is_some() {
            return None;
        }
        let color = match get(b"C") {
            None => vec![0.0],
            Some(V::Arr(a)) => {
                let c = a.iter().map(V::num).collect::<Option<Vec<f64>>>()?;
                if !matches!(c.len(), 0 | 1 | 3 | 4) {
                    return None;
                }
                c
            }
            Some(_) => return None,
        };
        let (width, style, dash) = match get(b"BS") {
            Some(V::Dict(bs)) => {
                let bget = |k: &[u8]| bs.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v);
                let width = match bget(b"W") {
                    None => 1.0,
                    Some(v) => v.num()?,
                };
                let s = match bget(b"S") {
                    None => style::SOLID,
                    Some(V::Name(n)) => match &n[..] {
                        b"D" => style::DASHED,
                        b"U" => style::UNDERLINE,
                        b"B" => style::BEVELED,
                        b"I" => style::INSET,
                        _ => style::SOLID,
                    },
                    Some(_) => return None,
                };
                let dash = if s == style::DASHED {
                    match bget(b"D") {
                        None => vec![3.0],
                        Some(V::Arr(a)) => a.iter().map(V::num).collect::<Option<Vec<f64>>>()?,
                        Some(_) => return None,
                    }
                } else {
                    Vec::new()
                };
                (width, s, dash)
            }
            Some(_) => return None,
            None => match get(b"Border") {
                None => (1.0, style::SOLID, Vec::new()),
                Some(V::Arr(a)) if a.len() == 3 || a.len() == 4 => {
                    let width = a[2].num()?;
                    a[0].num()?;
                    a[1].num()?;
                    match a.get(3) {
                        None => (width, style::SOLID, Vec::new()),
                        Some(V::Arr(d)) => {
                            let dash = d.iter().map(V::num).collect::<Option<Vec<f64>>>()?;
                            (width, style::DASHED, dash)
                        }
                        Some(_) => return None,
                    }
                }
                Some(_) => return None,
            },
        };
        if !(width > 0.0 && width.is_finite()) || color.is_empty() {
            return None;
        }
        // A dash array of no length (empty, or all zeros) draws solid.
        let (style, dash) = if style == style::DASHED
            && (dash.iter().any(|d| *d < 0.0) || !dash.iter().any(|d| *d > 0.0))
        {
            (style::SOLID, Vec::new())
        } else {
            (style, dash)
        };
        Some(LinkBorder {
            width,
            style,
            dash,
            color,
        })
    }
}

/// A PDF object, as far as a border needs one.
enum V {
    Num(f64),
    Name(Vec<u8>),
    Arr(Vec<V>),
    Dict(Vec<(Vec<u8>, V)>),
    /// Anything else (a string, a reference, `true`, `null`, …).
    Other,
}

impl V {
    fn num(&self) -> Option<f64> {
        match self {
            V::Num(v) => Some(*v),
            _ => None,
        }
    }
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
                self.i += 2;
                let entries = self.entries(depth + 1)?;
                self.skip();
                if self.s.get(self.i..self.i + 2) != Some(b">>") {
                    return None;
                }
                self.i += 2;
                Some(V::Dict(entries))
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
                Some(
                    match std::str::from_utf8(&w)
                        .ok()
                        .filter(|t| {
                            t.bytes()
                                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+'))
                        })
                        .and_then(|t| t.parse::<f64>().ok())
                    {
                        Some(v) if v.is_finite() => V::Num(v),
                        _ => V::Other,
                    },
                )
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

#[cfg(test)]
mod tests {
    use super::*;

    fn b(d: &str) -> LinkBorder {
        LinkBorder::of_annot(d.as_bytes())
    }

    fn solid(width: f64, color: &[f64]) -> LinkBorder {
        LinkBorder {
            width,
            style: style::SOLID,
            dash: vec![],
            color: color.to_vec(),
        }
    }

    #[test]
    fn the_pdf_defaults_are_a_one_point_solid_black_border() {
        // `\pdfstartlink` without attr: no /Border, no /BS, no /C
        assert_eq!(b(""), solid(1.0, &[0.0]));
        assert_eq!(b("/H /I"), solid(1.0, &[0.0]));
        assert_eq!(
            b("<< /Subtype /Link /A << /S /URI /URI (x) >> >>"),
            solid(1.0, &[0.0])
        );
    }

    #[test]
    fn hyperref_borders_read_as_viewers_draw_them() {
        // hyperref's default (hpdftex.def: \Hy@setpdfborder, /C of \@linkbordercolor)
        assert_eq!(
            b("/Border[0 0 1]/H/I/C[1 0 0]"),
            solid(1.0, &[1.0, 0.0, 0.0])
        );
        assert_eq!(
            b("/Border[0 0 1]/H/I/C[0 1 1]"),
            solid(1.0, &[0.0, 1.0, 1.0])
        );
        // colorlinks, hidelinks, pdfborder={0 0 0}
        assert!(!b("/Border[0 0 0]/H/I/C[1 0 0]").visible());
        assert!(!b("/Border[0 0 0]/H/I").visible());
        // pdfborderstyle={/S/U/W 1}: /BS overrides /Border
        assert_eq!(
            b("/Border[0 0 1]/BS<</S/U/W 1>>/H/I/C[0 1 0]"),
            LinkBorder {
                width: 1.0,
                style: style::UNDERLINE,
                dash: vec![],
                color: vec![0.0, 1.0, 0.0]
            }
        );
        assert!(!b("/Border[0 0 1]/BS<</S/U/W 0>>/C[0 1 0]").visible());
        assert_eq!(b("/Border[0 0 0]/BS<</S/S>>").width, 1.0);
        // a dashed /BS, with and without its /D
        assert_eq!(b("/BS<</S/D/D[2 1]/W .5>>").dash, vec![2.0, 1.0]);
        assert_eq!(b("/BS<</S/D>>").dash, vec![3.0]);
        assert_eq!(b("/BS<</S/D>>").style, style::DASHED);
        assert_eq!(b("/BS<</S/B>>").style, style::BEVELED);
        assert_eq!(b("/BS<</S/I>>").style, style::INSET);
        assert_eq!(b("/BS<</S/Q>>").style, style::SOLID);
        // a /Border dash array
        let d = b("/Border[0 0 2 [3 2]]/C[0 0 1]");
        assert_eq!(
            (d.width, d.style, d.dash),
            (2.0, style::DASHED, vec![3.0, 2.0])
        );
        assert_eq!(b("/Border[0 0 2 []]").style, style::SOLID);
        assert_eq!(b("/Border[0 0 2 [0 0]]").style, style::SOLID);
    }

    #[test]
    fn colour_hidden_and_appearance_rules() {
        assert_eq!(b("/C[.5]").color, vec![0.5]);
        assert_eq!(b("/C[0 0 0 1]").color, vec![0.0, 0.0, 0.0, 1.0]);
        assert!(!b("/C[]").visible());
        assert!(!b("/C[1 0]").visible());
        assert!(!b("/F 2").visible());
        assert!(!b("/F 34").visible());
        assert!(b("/F 4").visible());
        assert!(!b("/AP << /N 5 0 R >>").visible());
        // the last of a key given twice
        assert_eq!(b("/C[1 0 0] /C[0 0 1]").color, vec![0.0, 0.0, 1.0]);
        assert!(!b("/Border[0 0 1] /Border[0 0 0]").visible());
        // what this cannot read: no border
        assert!(!b("/Border 5 0 R").visible());
        assert!(!b("/Border[0 0 1").visible());
        assert!(!b("/C (red)").visible());
        assert_eq!(b("/Contents (a [b) /C[0 1 0]").color, vec![0.0, 1.0, 0.0]);
    }
}
