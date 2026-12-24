//! The PDF side of `flashtex diff`: the fonts' widths (to know where a
//! glyph ends, so where a word ends) and the marks, written as standard
//! annotations in an incremental update.
//!
//! The update appends to the PDF `build` writes and changes none of its
//! bytes: new annotation objects, each marked page's dictionary again with
//! its `/Annots` extended (the link annotations it had stay first), and a
//! cross-reference section of the same kind as the file's (a stream when
//! pdfTeX wrote one) whose `/Prev` is the original's. Every mark carries
//! its own appearance stream, so Preview, Acrobat, pdf.js and PDFium draw
//! the same thing, and a `/Contents` the viewer shows as its note.

use flashtex_pdf::reader::{Obj, PdfFile};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

/// A font's metrics, from its PDF dictionary.
#[derive(Clone, Debug)]
pub struct FontMetrics {
    pub first: i64,
    /// `/Widths`, in text space (em) units: the PDF's numbers times the
    /// font matrix (1/1000, or a Type 3 font's own).
    pub widths: Vec<f64>,
    /// `/FontDescriptor` `/Ascent`, `/Descent` (descent positive), in em.
    pub ascent: f64,
    pub descent: f64,
}

impl FontMetrics {
    pub fn width(&self, code: u16) -> Option<f64> {
        let i = code as i64 - self.first;
        if i < 0 {
            return None;
        }
        self.widths.get(i as usize).copied()
    }
}

fn num(o: &Obj) -> Option<f64> {
    o.as_number()?.parse().ok()
}

/// A parsed PDF: its fonts by resource name (pdfTeX's `/F<n>` names are
/// unique in a document), its pages' objects and boxes.
pub struct Pdf {
    file: PdfFile,
    pub fonts: HashMap<String, FontMetrics>,
    /// Each page's object number and generation, in order.
    pub pages: Vec<(u32, u16)>,
}

impl Pdf {
    /// The parsed file.
    pub fn file(&self) -> &PdfFile {
        &self.file
    }

    pub fn parse(bytes: &[u8]) -> Result<Pdf, String> {
        if !bytes.starts_with(b"%PDF-") {
            return Err("not a PDF".into());
        }
        let file = PdfFile::parse(bytes)?;
        let mut fonts = HashMap::new();
        // Every resource dictionary's /Font (pages, forms, patterns).
        for o in file.objects.values() {
            let Some(d) = o.as_dict() else { continue };
            for res in [d.get("Resources").map(|r| file.resolve(r)), Some(o)]
                .into_iter()
                .flatten()
            {
                let Some(fd) = res
                    .as_dict()
                    .and_then(|r| r.get("Font"))
                    .map(|f| file.resolve(f))
                    .and_then(Obj::as_dict)
                else {
                    continue;
                };
                for (name, f) in fd {
                    if fonts.contains_key(name) {
                        continue;
                    }
                    if let Some(m) = file.resolve(f).as_dict().and_then(|f| metrics(&file, f)) {
                        fonts.insert(name.clone(), m);
                    }
                }
            }
        }
        let mut pages = Vec::new();
        let cat = file.catalog()?;
        let root = cat.get("Pages").ok_or("no /Pages")?;
        walk(&file, root, &mut pages, 0)?;
        Ok(Pdf { file, fonts, pages })
    }
}

pub(crate) fn walk(
    f: &PdfFile,
    node: &Obj,
    out: &mut Vec<(u32, u16)>,
    depth: usize,
) -> Result<(), String> {
    if depth > 64 {
        return Err("page tree deeper than 64".into());
    }
    let Obj::Ref(n, g) = node else {
        return Err("a page tree node is not an indirect object".into());
    };
    let d = f
        .resolve(node)
        .as_dict()
        .ok_or_else(|| format!("page tree node {n} is not a dictionary"))?;
    if d.get("Type").and_then(Obj::as_name) == Some("Page") {
        out.push((*n, *g));
        return Ok(());
    }
    let kids = f
        .get(d, "Kids")
        .and_then(Obj::as_array)
        .ok_or_else(|| format!("page tree node {n} has no /Kids"))?;
    for k in kids {
        walk(f, k, out, depth + 1)?;
    }
    Ok(())
}

fn metrics(f: &PdfFile, d: &BTreeMap<String, Obj>) -> Option<FontMetrics> {
    let widths: Vec<f64> = f
        .get(d, "Widths")?
        .as_array()?
        .iter()
        .map(|w| num(f.resolve(w)).unwrap_or(0.0))
        .collect();
    let first = f.get(d, "FirstChar").and_then(num).unwrap_or(0.0) as i64;
    let scale = match f.get(d, "FontMatrix").and_then(Obj::as_array) {
        Some(m) => m.first().and_then(|a| num(f.resolve(a))).unwrap_or(0.001),
        None => 0.001,
    };
    let desc = f.get(d, "FontDescriptor").and_then(Obj::as_dict);
    let get = |k: &str| desc.and_then(|fd| f.get(fd, k)).and_then(num);
    let ascent = get("Ascent").filter(|a| *a > 0.0).unwrap_or(750.0) / 1000.0;
    let descent = get("Descent").map(f64::abs).unwrap_or(250.0) / 1000.0;
    Some(FontMetrics {
        first,
        widths: widths.into_iter().map(|w| w * scale).collect(),
        ascent: ascent.clamp(0.3, 1.5),
        descent: descent.clamp(0.0, 1.0),
    })
}

/// What a mark is, which decides its colour and its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// New or changed words: a highlight.
    New,
    /// A renumbered reference: a lighter highlight.
    Renumbered,
    /// Removed text: a small red caret with a note.
    Removed,
    /// A figure: a frame round it.
    Figure,
}

/// One mark on one page, in PDF user space (points, y up).
#[derive(Clone, Debug)]
pub struct Mark {
    pub page: usize,
    pub style: Style,
    /// Highlights and figure frames: one rectangle (x0, y0, x1, y1) per line.
    /// Removed: one small rectangle, the caret's place.
    pub rects: Vec<[f64; 4]>,
    /// The note: what the viewer shows when the mark is opened.
    pub note: String,
    /// `/Subj`: "Added", "Changed", "Removed", …
    pub subject: String,
}

/// A PDF text string: UTF-16BE with its byte-order mark, in hex.
fn text_string(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(out, "{u:04X}");
    }
    out.push('>');
    out
}

fn name(n: &str) -> String {
    let mut out = String::from("/");
    for &b in n.as_bytes() {
        let regular = (b'!'..=b'~').contains(&b) && !b"()<>[]{}/%#".contains(&b);
        if regular {
            out.push(b as char);
        } else {
            let _ = write!(out, "#{b:02X}");
        }
    }
    out
}

/// An object as PDF syntax (the reader's model back to bytes).
pub(crate) fn write_obj(o: &Obj, out: &mut String) {
    match o {
        Obj::Null => out.push_str("null"),
        Obj::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Obj::Number(n) => out.push_str(n),
        Obj::String(s) => {
            out.push('<');
            for b in s {
                let _ = write!(out, "{b:02X}");
            }
            out.push('>');
        }
        Obj::Name(n) => out.push_str(&name(n)),
        Obj::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                write_obj(x, out);
            }
            out.push(']');
        }
        Obj::Dict(d) | Obj::Stream { dict: d, .. } => {
            out.push_str("<<");
            for (k, v) in d {
                out.push_str(&name(k));
                out.push(' ');
                write_obj(v, out);
            }
            out.push_str(">>");
        }
        Obj::Ref(n, g) => {
            let _ = write!(out, "{n} {g} R");
        }
    }
}

fn f(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s.into()
    }
}

fn rect_str(r: [f64; 4]) -> String {
    format!("[{} {} {} {}]", f(r[0]), f(r[1]), f(r[2]), f(r[3]))
}

fn union(rs: &[[f64; 4]]) -> [f64; 4] {
    let mut u = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for r in rs {
        u[0] = u[0].min(r[0]);
        u[1] = u[1].min(r[1]);
        u[2] = u[2].max(r[2]);
        u[3] = u[3].max(r[3]);
    }
    u
}

/// The new objects of one mark: the annotation and its appearance stream,
/// as (dictionary text, stream content) pairs; the annotation is first and
/// refers to the stream as `{AP}`.
fn mark_objects(m: &Mark, serial: usize) -> (String, String, String) {
    let (rect, content, resources, extra) = match m.style {
        Style::New | Style::Renumbered => {
            let (r, g, b) = if m.style == Style::New {
                (1.0, 0.86, 0.2)
            } else {
                (0.62, 0.8, 1.0)
            };
            let mut c = format!("/G0 gs {r} {g} {b} rg\n");
            let mut quads = String::new();
            for q in &m.rects {
                let _ = writeln!(
                    c,
                    "{} {} {} {} re f",
                    f(q[0]),
                    f(q[1]),
                    f(q[2] - q[0]),
                    f(q[3] - q[1])
                );
                // Upper left, upper right, lower left, lower right: the
                // order Acrobat, Preview and pdf.js read.
                let _ = write!(
                    quads,
                    "{} {} {} {} {} {} {} {} ",
                    f(q[0]),
                    f(q[3]),
                    f(q[2]),
                    f(q[3]),
                    f(q[0]),
                    f(q[1]),
                    f(q[2]),
                    f(q[1])
                );
            }
            (
                union(&m.rects),
                c,
                "<</ExtGState<</G0<</Type/ExtGState/BM/Multiply/CA 1/ca 1>>>>>>",
                format!(
                    "/Subtype/Highlight/QuadPoints[{}]/C[{r} {g} {b}]",
                    quads.trim_end()
                ),
            )
        }
        Style::Figure => {
            let mut c = String::from("0.95 0.55 0.1 RG 2 w\n");
            for q in &m.rects {
                let _ = writeln!(
                    c,
                    "{} {} {} {} re S",
                    f(q[0] + 1.0),
                    f(q[1] + 1.0),
                    f(q[2] - q[0] - 2.0),
                    f(q[3] - q[1] - 2.0)
                );
            }
            (
                union(&m.rects),
                c,
                "<<>>",
                "/Subtype/Square/C[0.95 0.55 0.1]/BS<</W 2/S/S>>".to_string(),
            )
        }
        Style::Removed => {
            // A red caret under the baseline and a thin bar up to the
            // x-height, at the place the words were.
            let r = m.rects.first().copied().unwrap_or([0.0; 4]);
            let x = (r[0] + r[2]) / 2.0;
            let (y0, y1) = (r[1], r[3]);
            let base = y0 + (y1 - y0) * 0.3;
            let c = format!(
                "1 0 0 rg\n{} {} m {} {} l {} {} l f\n{} {} {} {} re f\n",
                f(x - 3.0),
                f(y0),
                f(x + 3.0),
                f(y0),
                f(x),
                f(base + 0.5),
                f(x - 0.5),
                f(base),
                f(1.0),
                f(y1 - base)
            );
            (
                r,
                c,
                "<<>>",
                "/Subtype/Text/Name/Comment/Open false/C[1 0 0]".to_string(),
            )
        }
    };
    let annot = format!(
        "<</Type/Annot{extra}/Rect{}/F 4/T{}/Subj{}/Contents{}/NM{}/AP<</N {{AP}}>>>>",
        rect_str(rect),
        text_string("FlashTeX diff"),
        text_string(&m.subject),
        text_string(&m.note),
        text_string(&format!("flashtex-diff-{serial}")),
    );
    let ap = format!(
        "<</Type/XObject/Subtype/Form/BBox{}/Resources{resources}/Length {}>>",
        rect_str(rect),
        content.len()
    );
    (annot, ap, content)
}

/// `pdf` with `marks` appended as an incremental update.
pub fn annotate(bytes: &[u8], doc: &Pdf, marks: &[Mark]) -> Result<Vec<u8>, String> {
    if marks.is_empty() {
        return Ok(bytes.to_vec());
    }
    let mut up = Update::new(bytes, &doc.file)?;
    let mut by_page: BTreeMap<usize, Vec<&Mark>> = BTreeMap::new();
    for m in marks {
        by_page.entry(m.page).or_default().push(m);
    }
    let mut serial = 0;
    for (page, ms) in by_page {
        let Some(&(pnum, pgen)) = doc.pages.get(page) else {
            return Err(format!("page {} is not in the PDF", page + 1));
        };
        let dict = doc
            .file
            .objects
            .get(&pnum)
            .and_then(Obj::as_dict)
            .ok_or_else(|| format!("page {} has no dictionary", page + 1))?;
        let mut annots: Vec<Obj> = match dict.get("Annots").map(|a| doc.file.resolve(a)) {
            Some(Obj::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        for m in ms {
            serial += 1;
            let (annot, ap, content) = mark_objects(m, serial);
            let (an, apn) = (up.fresh(), up.fresh());
            up.stream(apn, &ap, content.as_bytes());
            let annot = annot.replace("{AP}", &format!("{apn} 0 R"));
            let annot = annot.replacen("/Type/Annot", &format!("/Type/Annot/P {pnum} {pgen} R"), 1);
            up.object((an, 0), &annot);
            annots.push(Obj::Ref(an, 0));
        }
        let mut d = dict.clone();
        d.insert("Annots".into(), Obj::Array(annots));
        let mut text = String::new();
        write_obj(&Obj::Dict(d), &mut text);
        up.object((pnum, pgen), &text);
    }
    up.finish()
}

/// Objects appended to a PDF, none of whose own bytes change: new ones,
/// and new versions of those it has.
pub(crate) struct Update<'a> {
    file: &'a PdfFile,
    out: Vec<u8>,
    prev: usize,
    next: u32,
    entries: Vec<(u32, u16, usize)>,
}

impl<'a> Update<'a> {
    /// `file` is `bytes`, parsed.
    pub(crate) fn new(bytes: &[u8], file: &'a PdfFile) -> Result<Update<'a>, String> {
        if file.trailer.contains_key("Encrypt") {
            return Err("the PDF is encrypted".into());
        }
        let size = (file.trailer.get("Size"))
            .and_then(Obj::as_usize)
            .ok_or("no /Size in the trailer")?;
        let prev = last_startxref(bytes).ok_or("no startxref")?;
        let mut out = bytes.to_vec();
        if out.last() != Some(&b'\n') {
            out.push(b'\n');
        }
        Ok(Update {
            file,
            out,
            prev,
            next: size as u32,
            entries: Vec::new(),
        })
    }

    /// The number of an object to come.
    pub(crate) fn fresh(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    pub(crate) fn object(&mut self, (num, gen): (u32, u16), text: &str) {
        self.entries.push((num, gen, self.out.len()));
        let text = format!("{num} {gen} obj\n{text}\nendobj\n");
        self.out.extend_from_slice(text.as_bytes());
    }

    /// `dict` has the stream's `/Length`.
    pub(crate) fn stream(&mut self, num: u32, dict: &str, content: &[u8]) {
        self.entries.push((num, 0, self.out.len()));
        let head = format!("{num} 0 obj\n{dict}\nstream\n");
        self.out.extend_from_slice(head.as_bytes());
        self.out.extend_from_slice(content);
        self.out.extend_from_slice(b"\nendstream\nendobj\n");
    }

    /// The PDF: with the cross-reference section, of the kind the file has.
    pub(crate) fn finish(self) -> Result<Vec<u8>, String> {
        let Update {
            file,
            mut out,
            prev,
            mut next,
            mut entries,
        } = self;
        let trailer = &file.trailer;
        let root = trailer.get("Root").ok_or("no /Root in the trailer")?;
        let mut tail = String::new();
        let mut keys = String::new();
        write_obj(root, &mut keys);
        let mut more = format!("/Root {keys}");
        for k in ["Info", "ID"] {
            if let Some(v) = trailer.get(k) {
                let mut s = String::new();
                write_obj(v, &mut s);
                let _ = write!(more, "/{k} {s}");
            }
        }
        if file.features.xref_stream {
            let xn = next;
            next += 1;
            let at = out.len();
            entries.push((xn, 0, at));
            entries.sort_unstable();
            let mut index = String::new();
            let mut data: Vec<u8> = Vec::new();
            let mut i = 0;
            while i < entries.len() {
                let mut j = i;
                while j + 1 < entries.len() && entries[j + 1].0 == entries[j].0 + 1 {
                    j += 1;
                }
                let _ = write!(index, "{} {} ", entries[i].0, j - i + 1);
                for e in &entries[i..=j] {
                    data.push(1);
                    data.extend_from_slice(&(e.2 as u32).to_be_bytes());
                    data.extend_from_slice(&e.1.to_be_bytes());
                }
                i = j + 1;
            }
            let head = format!(
            "{xn} 0 obj\n<</Type/XRef/Size {next}/Index[{}]/W[1 4 2]/Prev {prev}{more}/Length {}>>\nstream\n",
            index.trim_end(),
            data.len()
        );
            out.extend_from_slice(head.as_bytes());
            out.extend_from_slice(&data);
            let _ = write!(tail, "\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n");
        } else {
            entries.sort_unstable();
            let at = out.len();
            tail.push_str("xref\n");
            let mut i = 0;
            while i < entries.len() {
                let mut j = i;
                while j + 1 < entries.len() && entries[j + 1].0 == entries[j].0 + 1 {
                    j += 1;
                }
                let _ = writeln!(tail, "{} {}", entries[i].0, j - i + 1);
                for e in &entries[i..=j] {
                    let _ = write!(tail, "{:010} {:05} n\r\n", e.2, e.1);
                }
                i = j + 1;
            }
            let _ = write!(
                tail,
                "trailer\n<</Size {next}/Prev {prev}{more}>>\nstartxref\n{at}\n%%EOF\n"
            );
        }
        out.extend_from_slice(tail.as_bytes());
        if (out.len() as u64) > u32::MAX as u64 {
            return Err("the PDF is larger than 4 GB".into());
        }
        Ok(out)
    }
}

/// The offset after the last `startxref`.
fn last_startxref(b: &[u8]) -> Option<usize> {
    let key = b"startxref";
    let at = b.windows(key.len()).rposition(|w| w == key)?;
    let rest = &b[at + key.len()..];
    let digits: String = rest
        .iter()
        .skip_while(|c| c.is_ascii_whitespace())
        .take_while(|c| c.is_ascii_digit())
        .map(|&c| c as char)
        .collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page classic-xref PDF with a link annotation.
    fn sample() -> Vec<u8> {
        let objs = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Resources<</Font<</F1 5 0 R>>>>/Annots[4 0 R]>>",
            "<</Type/Annot/Subtype/Link/Rect[10 10 50 20]/A<</S/URI/URI(https://example.org)>>>>",
            "<</Type/Font/Subtype/Type1/BaseFont/X/FirstChar 65/LastChar 66/Widths[500 600]>>",
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let x = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes(),
        );
        for o in offs {
            out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{x}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn widths_and_pages() {
        let b = sample();
        let p = Pdf::parse(&b).unwrap();
        assert_eq!(p.pages, vec![(3, 0)]);
        let m = &p.fonts["F1"];
        assert_eq!(m.width(65), Some(0.5));
        assert_eq!(m.width(66), Some(0.6));
        assert_eq!(m.width(64), None);
    }

    #[test]
    fn the_update_appends_and_keeps_the_link() {
        let b = sample();
        let p = Pdf::parse(&b).unwrap();
        let marks = vec![
            Mark {
                page: 0,
                style: Style::New,
                rects: vec![[20.0, 100.0, 80.0, 110.0]],
                note: "Was: ü (old)".into(),
                subject: "Changed".into(),
            },
            Mark {
                page: 0,
                style: Style::Removed,
                rects: vec![[90.0, 96.0, 96.0, 110.0]],
                note: "Removed: x".into(),
                subject: "Removed".into(),
            },
        ];
        let out = annotate(&b, &p, &marks).unwrap();
        assert_eq!(&out[..b.len()], &b[..], "the original bytes are untouched");
        let again = PdfFile::parse(&out).unwrap();
        let text = String::from_utf8_lossy(&out[b.len()..]).into_owned();
        assert!(text.contains("/Prev "), "{text}");
        assert!(text.contains("/Subtype/Highlight"), "{text}");
        assert!(text.contains("/Subtype/Text"), "{text}");
        // The page's last definition lists the link first, then the marks.
        let page_at = text.rfind("3 0 obj").unwrap();
        let page = &text[page_at..];
        assert!(page.contains("/Annots [4 0 R 6 0 R 8 0 R]"), "{page}");
        assert!(again.objects.len() >= 9);
        // The xref offsets point at the objects.
        let xref = text.rfind("xref\n").unwrap();
        for line in text[xref..].lines().filter(|l| l.ends_with(" n")) {
            let off: usize = line[..10].parse().unwrap();
            assert!(out[off..]
                .iter()
                .take(12)
                .all(|c| c.is_ascii_digit() || *c == b' ' || *c == b'o'));
        }
    }

    /// Cut short, or with a byte changed anywhere, a PDF is an error or an
    /// annotated PDF, never a panic; a mark on a page the PDF lacks is
    /// left out.
    #[test]
    fn odd_pdfs_do_not_panic() {
        let b = sample();
        let mark = |page| Mark {
            page,
            style: Style::Figure,
            rects: vec![[1.0, 2.0, 3.0, 4.0]],
            note: String::new(),
            subject: "Figure".into(),
        };
        let marks = [mark(0), mark(7)];
        let mut variants: Vec<Vec<u8>> = (0..b.len()).map(|n| b[..n].to_vec()).collect();
        for i in 0..b.len() {
            for c in [b'0', b' ', b'<', b']', b'R', 0xff] {
                let mut v = b.clone();
                v[i] = c;
                variants.push(v);
            }
        }
        for v in variants {
            if let Ok(p) = Pdf::parse(&v) {
                let _ = annotate(&v, &p, &marks);
            }
        }
    }

    #[test]
    fn names_and_strings_are_escaped() {
        assert_eq!(name("A B#"), "/A#20B#23");
        assert_eq!(text_string("é"), "<FEFF00E9>");
        assert_eq!(f(1.5), "1.5");
        assert_eq!(f(-0.0001), "0");
        assert_eq!(f(12.0), "12");
    }
}
