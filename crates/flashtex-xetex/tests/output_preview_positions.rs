//! The Unicode preview's display list draws each glyph and rule where a
//! PDF viewer draws it in FlashTeX's own PDF (spec §4.2, §4.4; the Mac
//! app's `UnicodePreviewParityTests` compare the two at 0 differing
//! pixels). The PDF places text as xdvipdfmx does (`src/out/pdfdev.rs`:
//! `Td` moves with three decimals, kerns in thousandths of an em, each
//! glyph advanced by its PDF font's width), which is not where the XDV
//! file puts it; the display list follows the PDF.
//!
//! Each test compiles a document, reads its PDF here (its own small
//! reader: the page's and form's content streams, `/W`, `/DW`, `/Widths`,
//! `/FontMatrix`, in binary64 as the viewer computes) and checks every
//! glyph of each display-list page and form against the glyph the PDF
//! shows in the same place in the same order: its scaled-point position
//! within 2 sp, its `ORIGINS` entry within 1e-6 bp, its glyph matrix; and
//! each rule's `RULE_GEOMETRY` against the stream's numbers, each image's
//! and form's matrix against the CTM of its `Do`. Native fonts
//! (Latin Modern, TeX Gyre), TFM fonts (math, `cmr`), colour, rotation,
//! fake bold, slant and extend, images, a `pdf:bxobj` form, vertical
//! native fonts (`/Identity-V`: `/W2`, `/DW2`) and an incremental
//! recompile in the Unicode host. Needs TeX Live (FlashTeX builds its
//! format from it); skipped without.

use flashtex_display_list::client::{Client, CompileRequest, Event};
use flashtex_display_list::frame::read_frame;
use flashtex_display_list::json::Json;
use flashtex_display_list::kind;
use flashtex_display_list::page::{Item, Page, Seg, StreamKind};
use flashtex_pdf::reader::{Obj, PdfFile};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// sp per bp.
const K: f64 = 65781.76;

fn texlive() -> bool {
    flashtex_engine::resolver::discover_texlive().is_some()
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("flashtex-xetex-pp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// FlashTeX's `xelatex.fmt`, built once for the tests of this file.
fn format() -> &'static Path {
    static FMT: OnceLock<PathBuf> = OnceLock::new();
    FMT.get_or_init(|| {
        let dir = scratch("fmt");
        let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
            .current_dir(&dir)
            .env("SOURCE_DATE_EPOCH", "0")
            .args([
                "-ini",
                "-interaction=nonstopmode",
                "-jobname=xelatex",
                "-progname=xelatex",
                "-etex",
                "xelatex.ini",
            ])
            .output()
            .expect("run flashtex-xetex");
        let fmt = dir.join("xelatex.fmt");
        assert!(
            fmt.exists(),
            "no format: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        fmt
    })
}

/// The display list's pages and forms, and the PDF, of `tex` compiled as
/// the Unicode preview compiles it.
fn compile(name: &str, tex: &str) -> (Vec<Page>, Vec<Page>, Vec<u8>) {
    let dir = scratch(name);
    std::fs::write(dir.join("main.tex"), tex).unwrap();
    std::fs::write(dir.join("dot.png"), png()).unwrap();
    let dl = dir.join("main.dl3");
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_UNICODE_PREVIEW", "1")
        .env("FLASHTEX_DISPLAY_LIST", &dl)
        .arg(format!("-fmt={}", format().display()))
        .args(["-interaction=nonstopmode", "main.tex"])
        .output()
        .expect("run flashtex-xetex");
    let pdf = std::fs::read(dir.join("main.pdf")).unwrap_or_else(|_| {
        panic!(
            "no PDF: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let mut r = std::io::BufReader::new(std::fs::File::open(&dl).unwrap());
    let (mut pages, mut forms) = (Vec::new(), Vec::new());
    while let Some((k, body)) = read_frame(&mut r).unwrap() {
        match k {
            kind::PAGE => pages.push(Page::decode(StreamKind::Page, &body).unwrap()),
            kind::FORM => forms.push(Page::decode(StreamKind::Form, &body).unwrap()),
            _ => {}
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    (pages, forms, pdf)
}

// ---------------------------------------------------------------------
// The PDF, read as a viewer reads it.

/// A glyph the PDF shows: its origin and the linear part of its text
/// rendering matrix (`[Tfs·Th 0 0 Tfs] × Tm × CTM`).
#[derive(Clone, Copy, Debug)]
struct Shown {
    origin: [f64; 2],
    matrix: [f64; 4],
}

/// A path the stream paints (or clips with): its CTM, its segments in
/// user space, and its geometry as a rule's (`x y w h re f`, or `x0 y0 m
/// x1 y1 l S` with its line width, under the CTM's translation), if it
/// is drawn like one.
#[derive(Clone, Debug)]
struct Painted {
    /// `p` a painted path, `c` a clip.
    kind: u8,
    ctm: M,
    segs: Vec<Seg>,
    geometry: Option<[f64; 7]>,
}

type M = [f64; 6];

fn then(a: &M, b: &M) -> M {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn translate(m: &M, tx: f64, ty: f64) -> M {
    then(&[1.0, 0.0, 0.0, 1.0, tx, ty], m)
}

const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// A font's widths: by code, in thousandths of the size (times the
/// `FontMatrix`'s a and 1000 for a Type 3 font); two-byte codes for a
/// composite font.
struct Widths {
    two_byte: bool,
    by_code: BTreeMap<u32, f64>,
    default: f64,
    /// An `/Identity-V` font's `/W2` (code to w1y, vx, vy) and `/DW2`.
    vertical: Option<VerticalMetrics>,
}

type VerticalMetrics = (BTreeMap<u32, [f64; 3]>, [f64; 2]);

fn num(o: &Obj) -> f64 {
    o.as_number().and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

fn widths(pdf: &PdfFile, font: &Obj) -> Widths {
    let d = pdf.resolve(font).as_dict().expect("a font dictionary");
    let sub = pdf.get(d, "Subtype").and_then(Obj::as_name).unwrap_or("");
    let mut w = Widths {
        two_byte: sub == "Type0",
        by_code: BTreeMap::new(),
        default: 0.0,
        vertical: None,
    };
    if sub == "Type0" {
        let desc = pdf
            .get(d, "DescendantFonts")
            .and_then(Obj::as_array)
            .unwrap();
        let cid = pdf.resolve(&desc[0]).as_dict().unwrap();
        w.default = pdf.get(cid, "DW").map_or(1000.0, num);
        if pdf.get(d, "Encoding").and_then(Obj::as_name) == Some("Identity-V") {
            let dw2 = match pdf.get(cid, "DW2").and_then(Obj::as_array) {
                Some(a) => [num(&a[0]), num(&a[1])],
                None => [880.0, -1000.0],
            };
            let mut w2 = BTreeMap::new();
            if let Some(a) = pdf.get(cid, "W2").and_then(Obj::as_array) {
                let mut i = 0;
                while i < a.len() {
                    let first = num(&a[i]) as u32;
                    match pdf.resolve(&a[i + 1]) {
                        Obj::Array(ws) => {
                            for (k, v) in ws.chunks(3).enumerate() {
                                w2.insert(first + k as u32, [num(&v[0]), num(&v[1]), num(&v[2])]);
                            }
                            i += 2;
                        }
                        _ => {
                            let last = num(&a[i + 1]) as u32;
                            let v = [num(&a[i + 2]), num(&a[i + 3]), num(&a[i + 4])];
                            for c in first..=last {
                                w2.insert(c, v);
                            }
                            i += 5;
                        }
                    }
                }
            }
            w.vertical = Some((w2, dw2));
        }
        if let Some(a) = pdf.get(cid, "W").and_then(Obj::as_array) {
            let mut i = 0;
            while i < a.len() {
                let first = num(&a[i]) as u32;
                match pdf.resolve(&a[i + 1]) {
                    Obj::Array(ws) => {
                        for (k, v) in ws.iter().enumerate() {
                            w.by_code.insert(first + k as u32, num(v));
                        }
                        i += 2;
                    }
                    _ => {
                        let last = num(&a[i + 1]) as u32;
                        let v = num(&a[i + 2]);
                        for c in first..=last {
                            w.by_code.insert(c, v);
                        }
                        i += 3;
                    }
                }
            }
        }
    } else {
        let first = pdf.get(d, "FirstChar").map_or(0.0, num) as u32;
        let scale = match pdf.get(d, "FontMatrix").and_then(Obj::as_array) {
            Some(m) if sub == "Type3" => num(&m[0]) * 1000.0,
            _ => 1.0,
        };
        if let Some(a) = pdf.get(d, "Widths").and_then(Obj::as_array) {
            for (k, v) in a.iter().enumerate() {
                w.by_code
                    .insert(first + k as u32, num(pdf.resolve(v)) * scale);
            }
        }
    }
    w
}

#[derive(Clone)]
struct Gs {
    ctm: M,
    lw: f64,
    tc: f64,
    tw: f64,
    tz: f64,
    tl: f64,
    ts: f64,
    font: Option<String>,
    fs: f64,
}

#[derive(Debug, Clone)]
enum Tok {
    Num(f64),
    Name(String),
    Str(Vec<u8>),
    /// `[`, `]`, `<<`, `>>` or an operator.
    Op(String),
}

fn hex_val(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    }
}

fn tokens(s: &[u8]) -> Vec<Tok> {
    let ws = |c: u8| matches!(c, b' ' | b'\n' | b'\r' | b'\t' | b'\x0c' | 0);
    let delim = |c: u8| b"()<>[]{}/%".contains(&c);
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if ws(c) {
            i += 1;
        } else if c == b'(' {
            let mut v = Vec::new();
            let mut depth = 1;
            i += 1;
            while i < s.len() {
                match s[i] {
                    b'\\' => {
                        i += 1;
                        match s[i] {
                            b'n' => v.push(b'\n'),
                            b'r' => v.push(b'\r'),
                            b't' => v.push(b'\t'),
                            b'b' => v.push(8),
                            b'f' => v.push(12),
                            b'0'..=b'7' => {
                                let mut n = 0u32;
                                let mut k = 0;
                                while k < 3 && i < s.len() && (b'0'..=b'7').contains(&s[i]) {
                                    n = n * 8 + (s[i] - b'0') as u32;
                                    i += 1;
                                    k += 1;
                                }
                                v.push(n as u8);
                                continue;
                            }
                            b'\n' => {}
                            x => v.push(x),
                        }
                    }
                    b'(' => {
                        depth += 1;
                        v.push(b'(');
                    }
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        v.push(b')');
                    }
                    x => v.push(x),
                }
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(v));
        } else if c == b'<' && s.get(i + 1) == Some(&b'<') {
            out.push(Tok::Op("<<".into()));
            i += 2;
        } else if c == b'>' && s.get(i + 1) == Some(&b'>') {
            out.push(Tok::Op(">>".into()));
            i += 2;
        } else if c == b'<' {
            let mut digits = Vec::new();
            i += 1;
            while s[i] != b'>' {
                if !ws(s[i]) {
                    digits.push(hex_val(s[i]));
                }
                i += 1;
            }
            i += 1;
            if digits.len() % 2 == 1 {
                digits.push(0);
            }
            out.push(Tok::Str(
                digits.chunks(2).map(|p| p[0] * 16 + p[1]).collect(),
            ));
        } else if c == b'[' || c == b']' {
            out.push(Tok::Op((c as char).to_string()));
            i += 1;
        } else if c == b'/' {
            let st = i + 1;
            i += 1;
            while i < s.len() && !ws(s[i]) && !delim(s[i]) {
                i += 1;
            }
            out.push(Tok::Name(String::from_utf8_lossy(&s[st..i]).into()));
        } else if c == b'%' {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
        } else {
            let st = i;
            while i < s.len() && !ws(s[i]) && !delim(s[i]) {
                i += 1;
            }
            if st == i {
                i += 1;
                continue;
            }
            let w = String::from_utf8_lossy(&s[st..i]).into_owned();
            let numeric = w.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c));
            match w.parse::<f64>() {
                Ok(v) if numeric => out.push(Tok::Num(v)),
                _ => {
                    if w == "ID" {
                        // past the inline image's data
                        while i + 2 < s.len() && !(ws(s[i]) && &s[i + 1..i + 3] == b"EI") {
                            i += 1;
                        }
                        i += 3;
                    }
                    out.push(Tok::Op(w));
                }
            }
        }
    }
    out
}

/// What content stream `s` draws ([`Drawn`]), its fonts in `fonts`,
/// starting from `ctm` (a form's `/Matrix`, the identity for a page).
fn read(pdf: &PdfFile, s: &[u8], fonts: &BTreeMap<String, Obj>, ctm: M) -> Drawn {
    let mut cache: BTreeMap<String, Widths> = BTreeMap::new();
    let mut gs = Gs {
        ctm,
        lw: 1.0,
        tc: 0.0,
        tw: 0.0,
        tz: 100.0,
        tl: 0.0,
        ts: 0.0,
        font: None,
        fs: 0.0,
    };
    let mut stack = Vec::new();
    let (mut tm, mut tlm) = (ID, ID);
    // the operands, the start of each array open
    let mut operands: Vec<Tok> = Vec::new();
    let mut arrays: Vec<usize> = Vec::new();
    let mut last_array: Vec<Tok> = Vec::new();
    let mut shown = Vec::new();
    let mut painted = Vec::new();
    let mut placed = Vec::new();
    let mut clip = false;
    let mut path: Vec<(String, Vec<f64>)> = Vec::new();
    // the font shown last is a vertical one: a `TJ` number moves down
    let vertical = std::cell::Cell::new(false);
    let nums = |o: &[Tok], n: usize| -> Vec<f64> {
        let mut v: Vec<f64> = o[o.len().saturating_sub(n)..]
            .iter()
            .map(|t| match t {
                Tok::Num(v) => *v,
                _ => f64::NAN,
            })
            .collect();
        v.resize(n, f64::NAN);
        v
    };
    for t in tokens(s) {
        let op = match t {
            Tok::Op(op) if op == "[" => {
                arrays.push(operands.len());
                continue;
            }
            Tok::Op(op) if op == "]" => {
                let st = arrays.pop().unwrap_or(0);
                last_array = operands.split_off(st);
                operands.push(Tok::Op("ARRAY".into()));
                continue;
            }
            Tok::Op(op) if op != "<<" && op != ">>" => op,
            other => {
                operands.push(other);
                continue;
            }
        };
        if !arrays.is_empty() {
            continue;
        }
        let mut show = |gs: &Gs, tm: &mut M, bytes: &[u8]| {
            let name = gs.font.clone().expect("a font");
            let w = cache
                .entry(name.clone())
                .or_insert_with(|| widths(pdf, &fonts[&name]));
            vertical.set(w.vertical.is_some());
            let codes: Vec<u32> = if w.two_byte {
                bytes
                    .chunks(2)
                    .map(|p| ((p[0] as u32) << 8) | p[1] as u32)
                    .collect()
            } else {
                bytes.iter().map(|&b| b as u32).collect()
            };
            for code in codes {
                let trm = then(tm, &gs.ctm);
                let th = gs.tz / 100.0;
                let w0 = w.by_code.get(&code).copied().unwrap_or(w.default);
                // a vertical font's glyph is drawn with its horizontal
                // origin at the text position less its position vector
                // (PDF 32000-1 §9.7.4.3), and moves down by w1y
                let (u, v, w1y) = match &w.vertical {
                    Some((w2, dw2)) => {
                        let [w1y, vx, vy] =
                            w2.get(&code).copied().unwrap_or([dw2[1], w0 / 2.0, dw2[0]]);
                        (-vx / 1000.0 * gs.fs * th, -vy / 1000.0 * gs.fs, Some(w1y))
                    }
                    None => (0.0, 0.0, None),
                };
                shown.push(Shown {
                    origin: [
                        u * trm[0] + (gs.ts + v) * trm[2] + trm[4],
                        u * trm[1] + (gs.ts + v) * trm[3] + trm[5],
                    ],
                    matrix: [
                        gs.fs * th * trm[0],
                        gs.fs * th * trm[1],
                        gs.fs * trm[2],
                        gs.fs * trm[3],
                    ],
                });
                if let Some(w1y) = w1y {
                    *tm = translate(tm, 0.0, w1y / 1000.0 * gs.fs + gs.tc);
                    continue;
                }
                let mut tx = w0 / 1000.0 * gs.fs + gs.tc;
                if code == 32 && !w.two_byte {
                    tx += gs.tw;
                }
                *tm = translate(tm, tx * gs.tz / 100.0, 0.0);
            }
        };
        match op.as_str() {
            "q" => stack.push(gs.clone()),
            "Q" => gs = stack.pop().unwrap_or(gs),
            "cm" => {
                let v = nums(&operands, 6);
                gs.ctm = then(&[v[0], v[1], v[2], v[3], v[4], v[5]], &gs.ctm);
            }
            "w" => gs.lw = nums(&operands, 1)[0],
            "Do" => placed.push(gs.ctm),
            "BT" => {
                tm = ID;
                tlm = ID;
            }
            "Tc" => gs.tc = nums(&operands, 1)[0],
            "Tw" => gs.tw = nums(&operands, 1)[0],
            "Tz" => gs.tz = nums(&operands, 1)[0],
            "TL" => gs.tl = nums(&operands, 1)[0],
            "Ts" => gs.ts = nums(&operands, 1)[0],
            "Tf" => {
                if let [Tok::Name(n), Tok::Num(v)] = &operands[operands.len().saturating_sub(2)..] {
                    gs.font = Some(n.clone());
                    gs.fs = *v;
                }
            }
            "Td" | "TD" => {
                let v = nums(&operands, 2);
                if op == "TD" {
                    gs.tl = -v[1];
                }
                tlm = translate(&tlm, v[0], v[1]);
                tm = tlm;
            }
            "Tm" => {
                let v = nums(&operands, 6);
                tlm = [v[0], v[1], v[2], v[3], v[4], v[5]];
                tm = tlm;
            }
            "T*" => {
                tlm = translate(&tlm, 0.0, -gs.tl);
                tm = tlm;
            }
            "Tj" => {
                if let Some(Tok::Str(b)) = operands.last() {
                    show(&gs, &mut tm, b);
                }
            }
            "TJ" => {
                for t in std::mem::take(&mut last_array) {
                    match t {
                        Tok::Str(b) => show(&gs, &mut tm, &b),
                        Tok::Num(n) if vertical.get() => {
                            tm = translate(&tm, 0.0, -n / 1000.0 * gs.fs);
                        }
                        Tok::Num(n) => {
                            tm = translate(&tm, -n / 1000.0 * gs.fs * gs.tz / 100.0, 0.0);
                        }
                        _ => {}
                    }
                }
            }
            "'" | "\"" => panic!("the writer writes no {op}"),
            "m" | "l" | "re" | "c" | "v" | "y" | "h" => {
                let n = match op.as_str() {
                    "m" | "l" => 2,
                    "re" | "v" | "y" => 4,
                    "c" => 6,
                    _ => 0,
                };
                path.push((op.clone(), nums(&operands, n)));
            }
            "W" | "W*" => clip = true,
            "f" | "F" | "f*" | "S" | "s" | "B" | "B*" | "b" | "b*" | "n" => {
                let p = std::mem::take(&mut path);
                let (e, f) = (gs.ctm[4], gs.ctm[5]);
                let straight =
                    gs.ctm[0] == 1.0 && gs.ctm[1] == 0.0 && gs.ctm[2] == 0.0 && gs.ctm[3] == 1.0;
                let geometry = match (op.as_str(), p.as_slice()) {
                    ("f", [(re, v)]) if re == "re" && straight => {
                        Some([e, f, v[0], v[1], v[2], v[3], 0.0])
                    }
                    ("S", [(m, a), (l, b)]) if m == "m" && l == "l" && straight => {
                        Some([e, f, a[0], a[1], b[0], b[1], gs.lw])
                    }
                    _ => None,
                };
                let segs = segments(&p, matches!(op.as_str(), "s" | "b" | "b*"));
                if op != "n" {
                    painted.push(Painted {
                        kind: b'p',
                        ctm: gs.ctm,
                        segs: segs.clone(),
                        geometry,
                    });
                }
                if std::mem::take(&mut clip) {
                    painted.push(Painted {
                        kind: b'c',
                        ctm: gs.ctm,
                        segs,
                        geometry: None,
                    });
                }
            }
            _ => {}
        }
        operands.clear();
    }
    (shown, painted, placed)
}

/// A path's segments as the display list has them (`re` four lines and a
/// close; `v` and `y` curves with the current point; `s`, `b`, `b*`
/// closed).
fn segments(p: &[(String, Vec<f64>)], close: bool) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut cur = (0.0, 0.0);
    for (op, v) in p {
        match op.as_str() {
            "m" => {
                out.push(Seg::Move(v[0], v[1]));
                cur = (v[0], v[1]);
            }
            "l" => {
                out.push(Seg::Line(v[0], v[1]));
                cur = (v[0], v[1]);
            }
            "c" => {
                out.push(Seg::Curve(v[0], v[1], v[2], v[3], v[4], v[5]));
                cur = (v[4], v[5]);
            }
            "v" => {
                out.push(Seg::Curve(cur.0, cur.1, v[0], v[1], v[2], v[3]));
                cur = (v[2], v[3]);
            }
            "y" => {
                out.push(Seg::Curve(v[0], v[1], v[2], v[3], v[2], v[3]));
                cur = (v[2], v[3]);
            }
            "re" => {
                let (x, y, w, h) = (v[0], v[1], v[2], v[3]);
                out.extend([
                    Seg::Move(x, y),
                    Seg::Line(x + w, y),
                    Seg::Line(x + w, y + h),
                    Seg::Line(x, y + h),
                    Seg::Close,
                ]);
                cur = (x, y);
            }
            _ => out.push(Seg::Close),
        }
    }
    if close {
        out.push(Seg::Close);
    }
    out
}

/// A page's or form's fonts.
fn fonts_of(pdf: &PdfFile, resources: Option<&Obj>) -> BTreeMap<String, Obj> {
    let Some(r) = resources.and_then(|r| pdf.resolve(r).as_dict()) else {
        return BTreeMap::new();
    };
    pdf.get(r, "Font")
        .and_then(|f| pdf.resolve(f).as_dict())
        .cloned()
        .unwrap_or_default()
}

/// The glyphs a stream shows, its rule-like shapes, and the CTM of each
/// `Do`.
type Drawn = (Vec<Shown>, Vec<Painted>, Vec<M>);

/// What each page of the PDF draws, and each form XObject.
fn pdf_drawn(bytes: &[u8]) -> (Vec<Drawn>, Vec<Drawn>) {
    let pdf = PdfFile::parse(bytes).unwrap();
    let mut pages = Vec::new();
    let mut forms = Vec::new();
    let mut seen_forms = std::collections::BTreeSet::new();
    let xobjects = |res: Option<&Obj>| -> Vec<Obj> {
        res.and_then(|r| pdf.resolve(r).as_dict())
            .and_then(|r| pdf.get(r, "XObject"))
            .and_then(|x| pdf.resolve(x).as_dict())
            .map(|x| x.values().cloned().collect())
            .unwrap_or_default()
    };
    for p in pdf.pages().unwrap() {
        let content = pdf.page_content(p).unwrap();
        let res = pdf.page_attr(p, "Resources");
        pages.push(read(&pdf, &content, &fonts_of(&pdf, res), ID));
        // its forms (and theirs)
        let mut todo: Vec<Obj> = xobjects(res);
        while let Some(x) = todo.pop() {
            let Obj::Ref(n, _) = x else { continue };
            if !seen_forms.insert(n) {
                continue;
            }
            let o = pdf.resolve(&x);
            let Obj::Stream { dict: d, .. } = o else {
                continue;
            };
            if pdf.get(d, "Subtype").and_then(Obj::as_name) != Some("Form") {
                continue;
            }
            let content = pdf.decode_stream(o).unwrap();
            let r = pdf.get(d, "Resources");
            // drawn about the form's origin, as the display list's form is:
            // through its `/Matrix` (xdvipdfmx's `pdf:bxobj` content is
            // about the reference point, moved back by it)
            let matrix = pdf
                .get(d, "Matrix")
                .and_then(|m| match pdf.resolve(m) {
                    Obj::Array(a) if a.len() == 6 => {
                        Some(std::array::from_fn(|i| num(pdf.resolve(&a[i]))))
                    }
                    _ => None,
                })
                .unwrap_or(ID);
            forms.push(read(&pdf, &content, &fonts_of(&pdf, r), matrix));
            todo.extend(xobjects(r));
        }
    }
    (pages, forms)
}

// ---------------------------------------------------------------------
// The display list, against it.

thread_local! {
    /// The largest difference of an ORIGINS entry from this reader's
    /// origin (bp), in this test's thread.
    static ORIGINS_WORST: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

type DlGlyph = ((i32, i32), Option<[f64; 2]>, [f64; 4]);

/// The glyphs of display-list page or form `p`: position (sp), ORIGINS
/// entry and glyph matrix.
fn dl_glyphs(p: &Page) -> Vec<DlGlyph> {
    let mut m = 0u32;
    let mut out = Vec::new();
    for it in &p.items {
        match it {
            Item::Matrix(k) => m = *k,
            Item::Glyph { x, y, .. } => {
                let o = p.origins.get(out.len()).copied();
                let [a, b, c, d, ..] = p.matrix(m);
                out.push(((*x, *y), o, [a, b, c, d]));
            }
            _ => {}
        }
    }
    out
}

/// The largest position error of `p`'s glyphs against the PDF's (sp), and
/// the first failure of a check.
fn compare(what: &str, p: &Page, drawn: &Drawn) -> (f64, Option<String>) {
    let (shown, painted, placed) = drawn;
    let g = dl_glyphs(p);
    if g.len() != shown.len() {
        return (
            f64::INFINITY,
            Some(format!(
                "{what}: {} glyphs, the PDF shows {}",
                g.len(),
                shown.len()
            )),
        );
    }
    let h = p.pdf_box[3];
    let mut worst = 0.0f64;
    let mut fail = None;
    for (k, (((x, y), o, m), s)) in g.iter().zip(shown).enumerate() {
        let ex = (*x as f64 - s.origin[0] * K).abs();
        let ey = (*y as f64 - (h - s.origin[1]) * K).abs();
        worst = worst.max(ex).max(ey);
        if fail.is_none() && (ex > 2.0 || ey > 2.0) {
            fail = Some(format!(
                "{what}: glyph {k} at ({x}, {y}) sp, the PDF's at ({:.3}, {:.3}) sp",
                s.origin[0] * K,
                (h - s.origin[1]) * K
            ));
        }
        match o {
            Some(o) => {
                let e = (o[0] - s.origin[0]).abs().max((o[1] - s.origin[1]).abs());
                ORIGINS_WORST.with(|w| w.set(w.get().max(e)));
                if fail.is_none() && e > 1e-6 {
                    fail = Some(format!(
                        "{what}: glyph {k}'s ORIGINS {o:?}, the PDF's {:?}",
                        s.origin
                    ));
                }
            }
            None => {
                if fail.is_none() {
                    fail = Some(format!("{what}: no ORIGINS"));
                }
            }
        }
        let em = m
            .iter()
            .zip(&s.matrix)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        if fail.is_none() && em > 1e-9 {
            fail = Some(format!(
                "{what}: glyph {k}'s matrix {m:?}, the PDF's {:?}",
                s.matrix
            ));
        }
    }
    // the images and forms: their matrices the CTMs of the `Do`s
    let dl_placed: Vec<[f64; 6]> = p
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Image { matrix, .. } | Item::Form { matrix, .. } => Some(p.matrix(*matrix)),
            _ => None,
        })
        .collect();
    if fail.is_none() {
        if dl_placed.len() != placed.len() {
            fail = Some(format!(
                "{what}: {} images and forms, the PDF draws {}",
                dl_placed.len(),
                placed.len()
            ));
        } else if let Some((k, (a, b))) = dl_placed
            .iter()
            .zip(placed)
            .enumerate()
            .find(|(_, (a, b))| a.iter().zip(b.iter()).any(|(x, y)| (x - y).abs() > 1e-9))
        {
            fail = Some(format!(
                "{what}: image or form {k}'s matrix {a:?}, the PDF's CTM {b:?}"
            ));
        }
    }
    // the rules, paths and clips: each what the PDF paints next
    let rules = p.rule_count();
    if rules > 0 && fail.is_none() && p.rule_geometry.len() != rules {
        fail = Some(format!("{what}: {rules} rules, no RULE_GEOMETRY"));
    }
    let dl_painted: Vec<&Item> = p
        .items
        .iter()
        .filter(|it| matches!(it, Item::Rule { .. } | Item::Path(_) | Item::Clip(_)))
        .collect();
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-9;
    if fail.is_none() && dl_painted.len() != painted.len() {
        fail = Some(format!(
            "{what}: {} rules, paths and clips, the PDF paints {}",
            dl_painted.len(),
            painted.len()
        ));
    }
    let mut rule_no = 0;
    for (k, (it, b)) in dl_painted.iter().zip(painted).enumerate() {
        if fail.is_some() {
            break;
        }
        match it {
            Item::Rule { .. } => {
                let a = p.rule_geometry.get(rule_no).copied();
                rule_no += 1;
                match (a, b.geometry) {
                    (Some(a), Some(g)) if a.iter().zip(&g).all(|(x, y)| near(*x, *y)) => {}
                    _ => {
                        fail = Some(format!(
                            "{what}: rule {k}'s geometry {a:?}, the PDF's {:?}",
                            b.geometry
                        ))
                    }
                }
            }
            Item::Path(n) | Item::Clip(n) => {
                let path = &p.paths[*n as usize];
                let m = p.matrix(path.matrix);
                let kind = if matches!(it, Item::Clip(_)) {
                    b'c'
                } else {
                    b'p'
                };
                let segs_same = path.segs.len() == b.segs.len()
                    && path.segs.iter().zip(&b.segs).all(|(x, y)| match (x, y) {
                        (Seg::Move(a, b), Seg::Move(c, d)) | (Seg::Line(a, b), Seg::Line(c, d)) => {
                            near(*a, *c) && near(*b, *d)
                        }
                        (Seg::Curve(a, b, c, d, e, f), Seg::Curve(g, h, i, j, k, l)) => {
                            [a, b, c, d, e, f]
                                .iter()
                                .zip([g, h, i, j, k, l])
                                .all(|(x, y)| near(**x, *y))
                        }
                        (Seg::Close, Seg::Close) => true,
                        _ => false,
                    });
                if kind != b.kind || !m.iter().zip(&b.ctm).all(|(x, y)| near(*x, *y)) || !segs_same
                {
                    fail = Some(format!(
                        "{what}: path {k} ({}) under {m:?}: {:?}; the PDF's ({}) under {:?}: {:?}",
                        kind as char, path.segs, b.kind as char, b.ctm, b.segs
                    ));
                }
            }
            _ => {}
        }
    }
    (worst, fail)
}

/// Every page and form of the display list against the PDF (a form
/// matched to the PDF's by its glyphs' count); the largest position error.
fn check(name: &str, pages: &[Page], forms: &[Page], pdf: &[u8]) -> f64 {
    let (pp, pf) = pdf_drawn(pdf);
    assert_eq!(pages.len(), pp.len(), "{name}: pages");
    let mut worst = 0.0f64;
    let mut fails = Vec::new();
    let glyphs: usize = pages.iter().map(Page::glyph_count).sum();
    let rules: usize = pages.iter().map(Page::rule_count).sum();
    let in_forms: usize = forms.iter().map(Page::glyph_count).sum();
    let images = pages
        .iter()
        .flat_map(|p| &p.items)
        .filter(|it| matches!(it, Item::Image { .. }))
        .count();
    assert!(glyphs > 0, "{name}: no glyphs");
    eprintln!(
        "{name}: {} pages, {glyphs} glyphs, {rules} rules, {images} images, {} forms with {in_forms} glyphs",
        pages.len(),
        forms.len()
    );
    for (i, (p, d)) in pages.iter().zip(&pp).enumerate() {
        let (w, f) = compare(&format!("{name} page {}", i + 1), p, d);
        worst = worst.max(w);
        fails.extend(f);
    }
    for f in forms.iter().filter(|f| f.glyph_count() > 0) {
        let cand: Vec<_> = pf.iter().filter(|d| d.0.len() == f.glyph_count()).collect();
        assert_eq!(cand.len(), 1, "{name}: form {} in the PDF", f.index);
        let (w, e) = compare(&format!("{name} form {}", f.index), f, cand[0]);
        worst = worst.max(w);
        fails.extend(e);
    }
    eprintln!(
        "{name}: the largest glyph position error is {worst:.3} sp, of ORIGINS {:e} bp",
        ORIGINS_WORST.with(|w| w.replace(0.0))
    );
    assert!(
        fails.is_empty(),
        "{} failures:\n{}",
        fails.len(),
        fails.join("\n")
    );
    worst
}

const NATIVE: &str = r#"\documentclass{article}
\usepackage{fontspec}
\usepackage{xcolor}
\usepackage{graphicx}
\begin{document}
Latin Modern: the quick brown fox jumps over the lazy dog, ``quotes'' --- and
fi ffl ligatures, kerning AVAT To Wa, 0123456789. A second line of text that
wraps around to the third, with \textit{italic}, \textbf{bold} and \texttt{mono}.

\textcolor{red}{Red text} then black, \textcolor{blue}{blue \textbf{bold blue}} again.

{\fontspec{texgyrepagella-regular.otf}[Color=AA0000]Pagella in fontspec's colour}
{\fontspec{texgyrepagella-regular.otf}[FakeBold=2]Fake bold Pagella}
{\fontspec{texgyrepagella-regular.otf}[FakeSlant=0.2]Fake slant Pagella}
{\fontspec{texgyrepagella-regular.otf}[FakeStretch=1.2]Fake stretch Pagella}
{\fontspec{texgyreheros-regular.otf}[LetterSpace=10]Letter spaced Heros}

Plain \rotatebox{30}{rotated by thirty} and \rotatebox{-90}{down}
then \scalebox{2}[0.5]{scaled} and \reflectbox{reflected}.

\rule{2cm}{0.4pt} \rule{1cm}{1cm} \rule[-2pt]{0.3pt}{12pt}
\rotatebox{30}{\rule{1cm}{2pt} and \rule{1cm}{8pt}}
\end{document}
"#;

/// Vertical native fonts (`/Identity-V`): a CFF font with no `VORG`
/// beside its own horizontal mode (one CIDFont, no `/W2`), a TrueType font
/// with no `vmtx` (`/DW2`), extended, slanted, emboldened and coloured,
/// kerned to the DVI's advances in `TJ`, rotated, in a form and between
/// horizontal text.
const VERTICAL: &str = r#"\documentclass{article}
\usepackage{fontspec}
\usepackage{xcolor}
\usepackage{graphicx}
\newfontface\lmv{lmroman10-regular.otf}[RawFeature=vertical]
\newfontface\djv{DejaVuSans.ttf}[RawFeature=vertical]
\newfontface\djvx{DejaVuSans.ttf}[RawFeature=vertical, FakeStretch=0.9, FakeSlant=0.2]
\newfontface\djvb{DejaVuSans.ttf}[RawFeature=vertical, FakeBold=1.5, Color=0000AA]
\begin{document}
Horizontal {\lmv vertical Latin Modern} horizontal {\djv vertical DejaVu} and
{\djvx extended slanted} {\djvb bold blue} then {\color{red}\lmv red} done.

\rotatebox{-90}{\lmv Rotated vertical, AVAT To Wa.} \rotatebox{90}{\djv The other way.}

\setbox0\hbox{\djv In a form \lmv too.}\special{pdf:bxobj @v width 120pt height 12pt depth 3pt}\box0\special{pdf:exobj}%
\special{pdf:uxobj @v} after the form.
\end{document}
"#;

const TFM: &str = r#"\documentclass{article}
\begin{document}
Text and math: $\sum_{i=1}^n x_i^2 = \frac{a+b}{c-d} \int_0^\infty e^{-x^2}\,dx$,
\[ \left( \sqrt{\alpha^2+\beta^2} \right) \leq \prod_{k} \Gamma_k . \]
{\usefont{OT1}{cmr}{m}{n}\selectfont Computer Modern from its TFM, kerned: AVAT To.}
{\usefont{OT1}{cmr}{bx}{n}\selectfont Bold extended.}
{\usefont{OT1}{cmtt}{m}{n}\selectfont Typewriter.}
\end{document}
"#;

const UNICODE_MATH: &str = r#"\documentclass{article}
\usepackage{unicode-math}
\setmathfont{latinmodern-math.otf}
\begin{document}
Unicode math: $\sum_{n=1}^{\infty}\frac{1}{n^2}=\frac{\pi^2}{6}$ and
\[ \left( \frac{a}{b} \right) \left\| \sum_{i=1}^{N} x_i \right\| \sqrt{\frac{x^2+y^2}{z}}
   \widehat{xyz}\ \overbrace{a+b+c}^{3}\ \mathbb{R}\ \mathcal{F}\ \symbf{\alpha} \]
\end{document}
"#;

const IMAGES: &str = r#"\documentclass{article}
\usepackage{graphicx}
\begin{document}
An image \includegraphics[width=3.3cm]{dot.png} scaled,
\includegraphics[width=2.71cm,angle=30]{dot.png} rotated and
\includegraphics[height=1.17cm,origin=c,angle=-73]{dot.png} turned.
\end{document}
"#;

/// A 3×2 RGB PNG (stored, not compressed).
fn png() -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let (w, h) = (3u32, 2u32);
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend([(x * 120) as u8, (y * 200) as u8, 90]);
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + v as u32) % 65521;
        b = (b + a) % 65521;
    }
    let mut z = vec![0x78, 0x01, 1];
    z.extend((raw.len() as u16).to_le_bytes());
    z.extend((!(raw.len() as u16)).to_le_bytes());
    z.extend_from_slice(&raw);
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A document at `\mag` 1200, whose pages the writer writes glyph by
/// glyph with `Tm`.
const MAG: &str = r#"\mag=1200
\documentclass{article}
\usepackage{fontspec}
\begin{document}
Magnified text, AVAT To Wa, $x^2$, \rule{1cm}{0.4pt}.
\end{document}
"#;

const FORM: &str = r#"\documentclass{article}
\usepackage{fontspec}
\begin{document}
Before the form.
\setbox0\hbox{A saved box, AVAT To.}\special{pdf:bxobj @f width 120pt height 12pt depth 3pt}\box0\special{pdf:exobj}%
\special{pdf:uxobj @f} and the rest.
\end{document}
"#;

#[test]
fn native_fonts_colour_rotation_fake_fonts_and_rules() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let (pages, forms, pdf) = compile("native", NATIVE);
    check("native", &pages, &forms, &pdf);
}

#[test]
fn vertical_native_fonts() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let (pages, forms, pdf) = compile("vertical", VERTICAL);
    assert!(
        String::from_utf8_lossy(&pdf).contains("/Identity-V"),
        "the fonts are written vertical"
    );
    check("vertical", &pages, &forms, &pdf);
}

#[test]
fn tfm_fonts_and_math() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let (pages, forms, pdf) = compile("tfm", TFM);
    check("tfm", &pages, &forms, &pdf);
}

#[test]
fn unicode_math() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let (pages, forms, pdf) = compile("umath", UNICODE_MATH);
    check("umath", &pages, &forms, &pdf);
}

#[test]
fn a_magnified_document() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let (pages, forms, pdf) = compile("mag", MAG);
    check("mag", &pages, &forms, &pdf);
}

#[test]
fn images() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let (pages, forms, pdf) = compile("images", IMAGES);
    check("images", &pages, &forms, &pdf);
}

#[test]
fn a_form() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let (pages, forms, pdf) = compile("form", FORM);
    assert!(
        forms.iter().any(|f| f.glyph_count() > 0),
        "no form with text"
    );
    check("form", &pages, &forms, &pdf);
}

/// The Mac app's Unicode parity cases (`tools/displaylist/unicode-cases`)
/// whose fonts TeX Live has.
#[test]
fn the_unicode_parity_cases() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/displaylist/unicode-cases");
    for name in [
        "u01-default-lm",
        "u02-texgyre-features",
        "u09-color-links",
        "u11-tikz",
        "u12-rotate",
    ] {
        let tex = std::fs::read_to_string(cases.join(format!("{name}.tex"))).unwrap();
        let (pages, forms, pdf) = compile(name, &tex);
        check(name, &pages, &forms, &pdf);
    }
}

// ---------------------------------------------------------------------
// An incremental recompile in the Unicode host.

struct Host {
    child: std::process::Child,
    sock: PathBuf,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.sock);
    }
}

fn start(dir: &Path) -> Host {
    let sock = dir.join("h.sock");
    let child = Command::new(env!("CARGO_BIN_EXE_flashtex-host-unicode"))
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--once",
            "--accept-timeout",
            "600",
        ])
        .env("SOURCE_DATE_EPOCH", "0")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let t = Instant::now();
    while !sock.exists() {
        assert!(
            t.elapsed() < Duration::from_secs(600),
            "the host did not listen"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    Host { child, sock }
}

/// The client's pages after compile `id` (`pages`, by index, updated by
/// the pages it sends), the forms it sends, its PDF and where its passes
/// started (`DONE`'s `starts`).
fn host_compile(
    c: &mut Client,
    id: i64,
    proj: &Path,
    out: &Path,
    text: &str,
    pages: &mut BTreeMap<u32, Page>,
) -> (Vec<Page>, Vec<u8>, String) {
    let mut r = CompileRequest::new(id, proj.to_str().unwrap(), "main.tex");
    r.output_dir = Some(out.to_string_lossy().into_owned());
    r.buffers = vec![("main.tex".into(), text.to_string())];
    c.compile(&r).unwrap();
    let mut forms = Vec::new();
    loop {
        match c.next_event().unwrap().expect("the host closed") {
            Event::Done(j) if j.int_field("id") == Some(id) => {
                assert_eq!(j.str_field("status"), Some("ok"), "{j:?}");
                let pdf = std::fs::read(j.str_field("pdf").unwrap()).unwrap();
                let n = PdfFile::parse(&pdf).unwrap().pages().unwrap().len() as u32;
                pages.retain(|&i, _| i < n);
                let starts = j
                    .get("starts")
                    .and_then(Json::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .unwrap_or_default();
                return (forms, pdf, starts);
            }
            Event::Page(p) => {
                pages.insert(p.index, p);
            }
            Event::Form(f) => forms.push(f),
            _ => {}
        }
    }
}

#[test]
fn an_incremental_recompile_places_its_pages_as_from_scratch() {
    if !texlive() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let para = "Words and more words that fill the page, again and again, until the \
                paragraph is long enough to break into several lines: AVAT To Wa. ";
    let mut body = String::new();
    for i in 1..=4 {
        body.push_str(&format!("\\section{{Part {i}}}\n"));
        for _ in 0..6 {
            body.push_str(&para.repeat(3));
            body.push_str("\n\n");
        }
    }
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\begin{{document}}\n{body}The end, $x^2$.\n\\end{{document}}\n"
    );
    let edited = doc.replace("The end", "The very end");
    let dir = scratch("host");
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("main.tex"), &doc).unwrap();
    let out = dir.join("out");
    let h = start(&dir);
    let mut c = Client::connect(&h.sock).unwrap();
    let mut pages = BTreeMap::new();
    let (f1, pdf1, _) = host_compile(&mut c, 1, &proj, &out, &doc, &mut pages);
    let p1: Vec<Page> = pages.values().cloned().collect();
    assert!(p1.len() > 2, "{} pages", p1.len());
    check("host compile 1", &p1, &f1, &pdf1);
    let (f2, pdf2, starts) = host_compile(&mut c, 2, &proj, &out, &edited, &mut pages);
    // (the recompile went on from a page of the first)
    assert!(starts.starts_with("page"), "{starts}");
    let p2: Vec<Page> = pages.values().cloned().collect();
    check("host compile 2", &p2, &f2, &pdf2);
    c.bye().unwrap();
    drop(h);
    // the same text from scratch: the same pages
    let dir2 = scratch("host-scratch");
    let proj2 = dir2.join("proj");
    std::fs::create_dir_all(&proj2).unwrap();
    std::fs::write(proj2.join("main.tex"), &edited).unwrap();
    let h = start(&dir2);
    let mut c = Client::connect(&h.sock).unwrap();
    let mut fresh = BTreeMap::new();
    let (_, pdf3, _) = host_compile(&mut c, 1, &proj2, &dir2.join("out"), &edited, &mut fresh);
    c.bye().unwrap();
    drop(h);
    assert!(pdf2 == pdf3, "the PDFs differ");
    let a: Vec<Vec<u8>> = p2.iter().map(Page::encode).collect();
    let b: Vec<Vec<u8>> = fresh.values().map(Page::encode).collect();
    assert!(a == b, "the recompile's pages differ from scratch's");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}
