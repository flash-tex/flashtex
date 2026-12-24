//! What a paper's PDF shows that a publisher or a printer minds: fonts not
//! embedded, bitmap and Type 3 fonts, pictures too coarse for their size.

use super::{Finding, Kind};
use crate::diff::pdftext::{mul, Lexer, Tok};
use flashtex_pdf::reader::{Obj, PdfFile};
use std::collections::{BTreeMap, BTreeSet};

type Dict = BTreeMap<String, Obj>;
type M = [f64; 6];

/// The deepest nesting of forms followed.
const DEPTH: usize = 8;

/// A picture file of the project: its name and size in pixels.
pub struct Picture {
    pub name: String,
    pub size: (usize, usize),
}

/// A PNG's or JPEG's size in pixels, from its header.
pub fn pixels(b: &[u8]) -> Option<(usize, usize)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        let n = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize);
        return Some((n(16)?, n(20)?));
    }
    if !b.starts_with(b"\xff\xd8") {
        return None;
    }
    let mut i = 2;
    loop {
        let m = b.get(i..i + 4)?;
        if m[0] != 0xff {
            return None;
        }
        if m[1] == 0xff {
            i += 1; // a fill byte
            continue;
        }
        // (all "start of frame" markers but DHT, JPG and DAC)
        if (0xc0..=0xcf).contains(&m[1]) && ![0xc4, 0xc8, 0xcc].contains(&m[1]) {
            let s = b.get(i + 5..i + 9)?;
            let two = |j: usize| usize::from(s[j]) << 8 | usize::from(s[j + 1]);
            return Some((two(2), two(0)));
        }
        i += 2 + (usize::from(m[2]) << 8 | usize::from(m[3]));
    }
}

struct Walk<'a> {
    file: &'a PdfFile,
    pictures: &'a [Picture],
    dpi: f64,
    page: usize,
    /// Said already: a font of a figure, or a picture, on many pages.
    said: BTreeSet<String>,
    out: Vec<Finding>,
}

/// Everything `file` shows, by page. `dpi`: the least a picture may have.
pub fn check(file: &PdfFile, pictures: &[Picture], dpi: f64) -> Result<Vec<Finding>, String> {
    let mut w = Walk {
        file,
        pictures,
        dpi,
        page: 0,
        said: BTreeSet::new(),
        out: Vec::new(),
    };
    for (n, page) in file.pages()?.into_iter().enumerate() {
        w.page = n + 1;
        let content = file.page_content(page)?;
        let res = file.page_attr(page, "Resources").and_then(Obj::as_dict);
        if let Some(res) = res {
            w.run(&content, res, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], None, 0);
        }
    }
    Ok(w.out)
}

fn number(o: &Obj) -> Option<f64> {
    o.as_number()?.parse().ok()
}

impl Walk<'_> {
    fn say(&mut self, key: String, kind: Kind, message: String) {
        if self.said.insert(key) {
            self.out.push(Finding {
                kind,
                message,
                file: None,
                line: None,
                page: Some(self.page),
            });
        }
    }

    /// `figure`: the file the content came from, for an included PDF.
    fn run(&mut self, content: &[u8], res: &Dict, at: M, figure: Option<&str>, depth: usize) {
        let file = self.file;
        let mut m = at;
        let mut stack = Vec::new();
        let mut args: Vec<Tok> = Vec::new();
        let mut lx = Lexer::new(content);
        let named = |kind: &str, n: &str| -> Option<&Obj> {
            let d = file.get(res, kind).and_then(Obj::as_dict)?;
            Some(file.resolve(d.get(n)?))
        };
        while let Some(t) = lx.next() {
            let op = match t {
                Tok::Op(op) => op,
                t => {
                    if args.len() < 64 {
                        args.push(t);
                    }
                    continue;
                }
            };
            let name = args.iter().find_map(|a| match a {
                Tok::Name(n) => Some(n.as_str()),
                _ => None,
            });
            match (op.as_str(), name) {
                ("q", _) if stack.len() < 256 => stack.push(m),
                ("Q", _) => m = stack.pop().unwrap_or(m),
                ("cm", _) => {
                    let n: Vec<f64> = args
                        .iter()
                        .filter_map(|a| match a {
                            Tok::Num(n) => Some(*n),
                            _ => None,
                        })
                        .collect();
                    if let [a, b, c, d, e, f] = n[..] {
                        m = mul(&[a, b, c, d, e, f], &m);
                    }
                }
                ("BI", _) => lx.skip_inline_image(),
                ("Tf", Some(n)) => {
                    if let Some(d) = named("Font", n).and_then(Obj::as_dict) {
                        self.font(d, figure);
                    }
                }
                ("Do", Some(n)) => {
                    if let Some(x) = named("XObject", n) {
                        self.xobject(x, res, &m, figure, depth);
                    }
                }
                _ => {}
            }
            args.clear();
        }
    }

    fn xobject(&mut self, x: &Obj, res: &Dict, m: &M, figure: Option<&str>, depth: usize) {
        let file = self.file;
        let Obj::Stream { dict, .. } = x else { return };
        match file.get(dict, "Subtype").and_then(Obj::as_name) {
            Some("Image") => {
                let side = |k| file.get(dict, k).and_then(Obj::as_usize).unwrap_or(0);
                self.picture((side("Width"), side("Height")), m, figure);
            }
            Some("Form") if depth < DEPTH => {
                let name = file
                    .get(dict, "PTEX.FileName")
                    .and_then(|o| match o {
                        Obj::String(s) => Some(String::from_utf8_lossy(s).into_owned()),
                        _ => None,
                    })
                    .map(|n| n.trim_start_matches("./").to_string());
                let own = file.get(dict, "Resources").and_then(Obj::as_dict);
                let form: Option<Vec<f64>> = file
                    .get(dict, "Matrix")
                    .and_then(Obj::as_array)
                    .map(|a| a.iter().filter_map(|o| number(file.resolve(o))).collect());
                let m = match form.as_deref() {
                    Some(&[a, b, c, d, e, f]) => mul(&[a, b, c, d, e, f], m),
                    _ => *m,
                };
                if let Ok(content) = file.decode_stream(x) {
                    self.run(
                        &content,
                        own.unwrap_or(res),
                        m,
                        name.as_deref().or(figure),
                        depth + 1,
                    );
                }
            }
            _ => {}
        }
    }

    fn picture(&mut self, (w, h): (usize, usize), m: &M, figure: Option<&str>) {
        let (inch_w, inch_h) = (m[0].hypot(m[1]) / 72.0, m[2].hypot(m[3]) / 72.0);
        // An icon, a shade or a coloured strip is no picture.
        if w.min(h) <= 16 || inch_w < 0.5 || inch_h < 0.5 {
            return;
        }
        let dpi = (w as f64 / inch_w).min(h as f64 / inch_h);
        if dpi >= self.dpi {
            return;
        }
        let mut same = self.pictures.iter().filter(|p| p.size == (w, h));
        let name = match (same.next(), same.next()) {
            (Some(p), None) => p.name.clone(),
            _ => match figure {
                Some(f) => format!("a picture in {f}"),
                None => "a picture".into(),
            },
        };
        self.say(
            format!("{name} {w}x{h}"),
            Kind::Coarse,
            format!(
                "{name} has {w} \u{d7} {h} pixels for {inch_w:.1} \u{d7} {inch_h:.1} inches: {dpi:.0} dots per inch"
            ),
        );
    }

    fn font(&mut self, font: &Dict, figure: Option<&str>) {
        let file = self.file;
        // (a Type 0 font's file is its descendant's)
        let own = file
            .get(font, "DescendantFonts")
            .and_then(Obj::as_array)
            .and_then(|a| file.resolve(a.first()?).as_dict())
            .unwrap_or(font);
        let desc = file.get(own, "FontDescriptor").and_then(Obj::as_dict);
        let name = |d: Option<&Obj>| d.and_then(Obj::as_name).map(plain);
        let type3 = file.get(own, "Subtype").and_then(Obj::as_name) == Some("Type3");
        let of = match figure {
            Some(f) => format!("{f}: "),
            None => String::new(),
        };
        if type3 {
            let n = name(file.get(own, "Name"))
                .or_else(|| name(desc.and_then(|d| file.get(d, "FontName"))))
                .filter(|n| n.len() > 3)
                .map(|n| format!(" ({n})"))
                .unwrap_or_default();
            let advice = if figure.is_some() {
                "some publishers refuse them; in Matplotlib set pdf.fonttype to 42"
            } else {
                "a bitmap that prints and searches badly; load lmodern, or install the cm-super fonts"
            };
            // (one line a figure: its fonts are all of a kind)
            let key = format!("3 {}", figure.map(str::to_string).unwrap_or(n.clone()));
            self.say(key, Kind::Type3, format!("{of}a Type 3 font{n}: {advice}"));
        } else if !desc.is_some_and(|d| {
            ["FontFile", "FontFile2", "FontFile3"]
                .iter()
                .any(|k| d.contains_key(*k))
        }) {
            let n = name(file.get(own, "BaseFont")).unwrap_or_else(|| "a font".into());
            self.say(
                format!("e {of}{n}"),
                Kind::NotEmbedded,
                format!("{of}the font {n} is not embedded: it prints as another one where it is missing"),
            );
        }
    }
}

/// `ABCDEF+Helvetica` → `Helvetica`.
fn plain(n: &str) -> String {
    match n.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 => rest.to_string(),
        _ => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 2, 0, 0, 0, 1, 0]);
        assert_eq!(pixels(&png), Some((512, 256)));
        assert_eq!(pixels(&png[..20]), None);
        // APP0, a fill byte, then a progressive frame
        let jpeg = b"\xff\xd8\xff\xe0\0\x04ab\xff\xff\xc2\0\x0b\x08\x01\0\x02\0\x03";
        assert_eq!(pixels(jpeg), Some((512, 256)));
        assert_eq!(pixels(&jpeg[..14]), None);
        assert_eq!(pixels(b"GIF89a"), None);
    }

    fn pdf(content: &str, resources: &str, more: &str) -> PdfFile {
        let t = format!(
            "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
             3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents 4 0 R/Resources<<{resources}>>>>endobj\n\
             4 0 obj<</Length {}>>stream\n{content}\nendstream endobj\n{more}\ntrailer<</Root 1 0 R/Size 20>>\n%%EOF\n",
            content.len()
        );
        PdfFile::parse(t.as_bytes()).unwrap()
    }

    fn said(f: &PdfFile, pictures: &[Picture]) -> Vec<String> {
        check(f, pictures, 150.0)
            .unwrap()
            .into_iter()
            .map(|f| format!("{} {} {}", f.page.unwrap(), f.kind.name(), f.message))
            .collect()
    }

    #[test]
    fn pictures_by_their_size_on_the_page() {
        let image = "5 0 obj<</Type/XObject/Subtype/Image/Width 200/Height 200/Length 0>>stream\n\nendstream endobj";
        let draw = |s: &str| pdf(s, "/XObject<</I 5 0 R>>", image);
        // 2 inches: 100 dpi; 1 inch: 200
        let f = draw("q 72 0 0 72 0 0 cm q 2 0 0 2 0 0 cm /I Do Q q 0 1 -1 0 0 0 cm /I Do Q Q");
        assert_eq!(
            said(&f, &[]),
            ["1 low-resolution a picture has 200 \u{d7} 200 pixels for 2.0 \u{d7} 2.0 inches: 100 dots per inch"]
        );
        let p = |n: &str| Picture {
            name: n.into(),
            size: (200, 200),
        };
        assert!(said(&f, &[p("a.png")])[0].contains(" a.png has"));
        assert!(said(&f, &[p("a.png"), p("b.png")])[0].contains(" a picture has"));
        assert_eq!(said(&draw("q 72 0 0 72 0 0 cm /I Do Q"), &[]), [""; 0]);
    }

    #[test]
    fn fonts_that_publishers_refuse() {
        let f = pdf(
            "/A 9 Tf /B 9 Tf /C 9 Tf /D 9 Tf /X Do /A 9 Tf",
            "/Font<</A 5 0 R/B 6 0 R/C 7 0 R/D 11 0 R>>/XObject<</X 9 0 R>>",
            "5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n\
             6 0 obj<</Type/Font/Subtype/Type1/BaseFont/ABCDEF+CMR10/FontDescriptor 8 0 R>>endobj\n\
             7 0 obj<</Type/Font/Subtype/Type3>>endobj\n\
             8 0 obj<</FontFile 4 0 R>>endobj\n\
             9 0 obj<</Subtype/Form/PTEX.FileName(./plot.pdf)/Resources<</Font<</F 10 0 R>>>>/Length 7>>stream\n/F 9 Tf\nendstream endobj\n\
             10 0 obj<</Type/Font/Subtype/Type3/Name/DejaVuSans>>endobj\n\
             11 0 obj<</Type/Font/Subtype/Type0/DescendantFonts[<</Subtype/CIDFontType0/FontDescriptor 8 0 R>>]>>endobj",
        );
        let s = said(&f, &[]);
        assert_eq!(s.len(), 3, "{s:?}");
        assert!(
            s[0].starts_with("1 font-not-embedded the font Helvetica"),
            "{s:?}"
        );
        assert!(
            s[1].starts_with("1 type-3-font a Type 3 font: a bitmap"),
            "{s:?}"
        );
        assert!(
            s[2].starts_with("1 type-3-font plot.pdf: a Type 3 font (DejaVuSans)"),
            "{s:?}"
        );
    }
}
