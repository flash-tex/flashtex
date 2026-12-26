//! PSTricks, as xdvipdfmx draws it (spc_dvips.c): the PostScript of
//! `pst:` and `PST:` specials, with the `header=` files and the
//! definitions gathered so far, is run through Ghostscript: drawn
//! (`spc_handler_ps_tricks_render`, with `dvipdfmx.cfg`'s `D` command, the
//! page converted placed as an image) or computed (`calculate_PS`, a
//! position or angle printed by `gs -sDEVICE=nullpage`). This module keeps
//! that state and runs Ghostscript; the specials are carried out in
//! [`super::special`].

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// `spc_dvips_at_begin_document`'s global definitions file.
const GLOBAL_DEFS: &[u8] = b"tx@Dict begin /STV {} def end\n";

/// spc_dvips.c's state, which lasts across pages.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// `header=` files (`ps_headers`), their bytes.
    pub headers: Vec<Vec<u8>>,
    /// `page_defs`: emptied at each page's start.
    pub page_defs: Option<Vec<u8>>,
    /// `temporary_defs`: emptied at each page's end.
    pub temp_defs: Option<Vec<u8>>,
    /// `put_stack`: the translations of `PutBegin`s not yet ended.
    pub put_stack: Vec<(f64, f64)>,
    /// `RAngles`: the angles of `RotBegin`s not yet ended.
    pub rangles: Vec<f64>,
    /// `gs_in`: a drawing waiting for the `pst:` after it.
    pub gs_in: Option<Vec<u8>>,
    /// mpost.c's operand stack, which inline PostScript (`ps:`) leaves
    /// to the next `ps:` special until the page ends.
    pub ps_stack: Vec<super::mpost::Val>,
    /// The point `ps::[begin]` fixes.
    pub block: super::psinline::Block,
}

impl State {
    /// `spc_dvips_at_begin_page`.
    pub fn begin_page(&mut self) {
        self.page_defs = None;
        self.put_stack.clear();
    }

    /// `spc_dvips_at_end_page`.
    pub fn end_page(&mut self) {
        // mps_eop_cleanup
        self.ps_stack.clear();
        self.temp_defs = None;
    }

    /// The headers, each with a newline.
    fn put_headers(&self, out: &mut Vec<u8>) {
        for h in &self.headers {
            out.extend_from_slice(h);
            out.push(b'\n');
        }
    }

    /// The global and the page's definitions, each with a newline.
    fn put_defs(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(GLOBAL_DEFS);
        out.push(b'\n');
        if let Some(d) = &self.page_defs {
            out.extend_from_slice(d);
            out.push(b'\n');
        }
    }

    /// The start of a drawing (`spc_handler_ps_tricks_render` and
    /// `_parse_path`): headers, the CTM and point, the definitions.
    pub fn drawing_start(&self, m: &[f64; 6], x: f64, y: f64) -> Vec<u8> {
        let mut out = Vec::new();
        self.put_headers(&mut out);
        out.extend_from_slice(
            format!(
                "{} concat {} {} translate 0 0 moveto\n",
                matrix(m),
                f(x),
                f(y)
            )
            .as_bytes(),
        );
        self.put_defs(&mut out);
        out
    }

    /// `calculate_PS`: `formula` after the headers and definitions, run by
    /// `gs -sDEVICE=nullpage`; the numbers it prints (`n` of them, the
    /// six of a matrix in brackets).
    pub fn calculate(&self, formula: &[u8], n: usize) -> Result<Vec<f64>, String> {
        let mut input = Vec::new();
        self.put_headers(&mut input);
        input.extend_from_slice(b"0 0 moveto\n");
        self.put_defs(&mut input);
        if let Some(d) = &self.temp_defs {
            input.extend_from_slice(d);
            input.push(b'\n');
        }
        input.extend_from_slice(formula);
        let gs = super::eps::ghostscript()
            .ok_or("Ghostscript (gs) not found: cannot run PSTricks code")?;
        let file = temp_file("calc", &input)?;
        let out = Command::new(&gs)
            .args([
                "-q",
                "-dALLOWPSTRANSPARENCY",
                "-dNOPAUSE",
                "-dBATCH",
                "-sDEVICE=nullpage",
                "-f",
            ])
            .arg(&file)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let _ = std::fs::remove_file(&file);
        let out = out.map_err(|e| format!("{}: {e}", gs.display()))?;
        scan_numbers(&out.stdout, n)
            .ok_or_else(|| "PSTricks: Ghostscript did not print the numbers asked for".to_string())
    }
}

/// `fscanf(" %lf %lf ")` (or `" [%lf ... %lf] "` for six): the first `n`
/// numbers of `s`, or none if it does not start with them.
fn scan_numbers(s: &[u8], n: usize) -> Option<Vec<f64>> {
    let s = std::str::from_utf8(s).ok()?.trim_start();
    let s = if n == 6 { s.strip_prefix('[')? } else { s };
    let mut v = Vec::with_capacity(n);
    for w in s.split_whitespace().take(n) {
        let w = if n == 6 && v.len() == 5 {
            w.split(']').next()?
        } else {
            w
        };
        v.push(w.parse().ok()?);
    }
    (v.len() == n).then_some(v)
}

/// C's `%f`.
pub fn f(v: f64) -> String {
    format!("{v:.6}")
}

/// `[%f %f %f %f %f %f]`.
pub fn matrix(m: &[f64; 6]) -> String {
    format!(
        "[{} {} {} {} {} {}]",
        f(m[0]),
        f(m[1]),
        f(m[2]),
        f(m[3]),
        f(m[4]),
        f(m[5])
    )
}

/// A file of `data` under the temporary directory, named for `what`, its
/// bytes, this process and the time (`dpx_create_temp_file`).
fn temp_file(what: &str, data: &[u8]) -> Result<PathBuf, String> {
    let mut h = flashtex_display_list::sha256::Sha256::new();
    h.update(data);
    let key = flashtex_display_list::sha256::hex(&h.finish());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join("flashtex-pst");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let p = dir.join(format!(
        "{what}.{}.{}.{nanos}.ps",
        &key[..16],
        std::process::id()
    ));
    std::fs::write(&p, data).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(p)
}

/// The drawing `gs_in` (its ` showpage` added) converted to PDF with
/// `dvipdfmx.cfg`'s `D` command, as `dpx_file_apply_filter` converts it:
/// the PDF file's path, kept under the temporary directory by the
/// drawing's bytes and the command, so a later run reuses it.
pub fn distill(gs_in: &[u8], version: (u32, u32)) -> Result<String, String> {
    let Some(tmpl) = super::eps::distiller_template() else {
        return Err("No image converter available for PSTricks image conversion.".into());
    };
    let mut h = flashtex_display_list::sha256::Sha256::new();
    h.update(gs_in);
    h.update(&[0]);
    h.update(
        super::eps::command_args(&tmpl, "%i", "%o", version)
            .join("\0")
            .as_bytes(),
    );
    let key = flashtex_display_list::sha256::hex(&h.finish());
    let dir = std::env::temp_dir().join("flashtex-pst");
    let out = dir.join(format!("{key}.pdf"));
    if out.is_file() {
        return Ok(out.to_string_lossy().into_owned());
    }
    let input = temp_file("render", gs_in)?;
    let part = dir.join(format!("{key}.{}.part", std::process::id()));
    let r = super::eps::run_filter(
        &tmpl,
        &input.to_string_lossy(),
        &part.to_string_lossy(),
        version,
    );
    let _ = std::fs::remove_file(&input);
    if let Err(e) = r {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Image format conversion for PSTricks failed. {e}"));
    }
    std::fs::rename(&part, &out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out.to_string_lossy().into_owned())
}

/// epdf.c's `pdf_copy_clip(fp, 1, 0, 0)` on a page's `content`: its
/// path operators, the points through `m` (the inverse of dvipdfmx's CTM)
/// and the page's own `cm`s, written as a clip: ` `, then each operator as
/// ` x y ... op` (`re` as ` x y w h re` while `m` is upright, else as four
/// lines), and each painting operator as ` W n` (` W* n` for the even-odd
/// ones, ` h` before for those that close). Nothing inside a nested `q` is
/// read. The bytes, and whether an operator lacked its numbers (dvipdfmx
/// stops there: "Failed to parse the clipping path.", what it wrote kept).
pub fn copy_clip(content: &[u8], m: &[f64; 6]) -> (Vec<u8>, bool) {
    // pdfparse.c's `parse_ident` characters (and NUL, which C's `strchr`
    // finds too)
    const IDENT: &[u8] =
        b"!\"#$&'*+,-.0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ\\^_`abcdefghijklmnopqrstuvwxyz|~\0";
    #[derive(Clone, Copy, PartialEq)]
    enum Act {
        Discard,
        Path(usize),
        Rect,
        Trans,
        Clip,
        Save,
        Restore,
    }
    let action = |t: &[u8]| match t {
        b"b*" | b"B*" | b"f*" | b"b" | b"B" | b"f" | b"F" | b"s" | b"S" => Act::Clip,
        b"cm" => Act::Trans,
        b"re" => Act::Rect,
        b"W*" | b"h" | b"n" | b"W" => Act::Path(0),
        b"c" => Act::Path(6),
        b"l" | b"m" => Act::Path(2),
        b"v" | b"y" => Act::Path(4),
        b"q" => Act::Save,
        b"Q" => Act::Restore,
        _ => Act::Discard,
    };
    let white = |c: u8| matches!(c, b' ' | b'\t' | b'\x0c' | b'\r' | b'\n' | 0);
    let skip_white = |p: &mut usize| {
        while *p < content.len() && (white(content[*p]) || content[*p] == b'%') {
            if content[*p] == b'%' {
                while *p < content.len() && !matches!(content[*p], b'\r' | b'\n') {
                    *p += 1;
                }
            } else {
                *p += 1;
            }
        }
    };
    let ident = |p: &mut usize| -> Option<Vec<u8>> {
        let s = *p;
        while *p < content.len() && IDENT.contains(&content[*p]) {
            *p += 1;
        }
        (*p > s).then(|| content[s..*p].to_vec())
    };
    let mut m = *m;
    let tr =
        |m: &[f64; 6], x: f64, y: f64| (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5]);
    let coord = |b: &mut Vec<u8>, (x, y): (f64, f64)| {
        b.push(b' ');
        super::pdfdev::p_dtoa(x, 3, b);
        b.push(b' ');
        super::pdfdev::p_dtoa(y, 3, b);
    };
    // the operand stack: numbers, and `None` for any other object
    let mut stack: Vec<Option<f64>> = Vec::new();
    let pop = |stack: &mut Vec<Option<f64>>, n: usize| -> Option<Vec<f64>> {
        let mut v = vec![0.0; n];
        for i in (0..n).rev() {
            v[i] = stack.pop()??;
        }
        Some(v)
    };
    let mut out = b" ".to_vec();
    let mut depth = 0i32;
    let mut p = 0;
    skip_white(&mut p);
    while p < content.len() {
        if depth > 1 {
            match content[p] {
                b'q' => depth += 1,
                b'Q' => depth -= 1,
                _ => {}
            }
            // (dvipdfmx loops for ever on a byte no identifier starts with)
            if ident(&mut p).is_none() {
                p += 1;
            }
            skip_white(&mut p);
            continue;
        }
        let c = content[p];
        let obj = match c {
            b'-' | b'+' | b'.' | b'0'..=b'9' => parse_pdf_number(content, p).map(|(v, q)| {
                p = q;
                Some(v)
            }),
            b'[' | b'(' | b'<' | b'/' => {
                p = skip_object(content, p);
                Some(None)
            }
            _ => None,
        };
        if let Some(o) = obj {
            skip_white(&mut p);
            stack.push(o);
            continue;
        }
        let Some(token) = ident(&mut p) else { break };
        skip_white(&mut p);
        let mut b = Vec::new();
        match action(&token) {
            Act::Rect => {
                let Some(v) = pop(&mut stack, 4) else {
                    return (out, true);
                };
                if m[1] == 0.0 && m[2] == 0.0 {
                    coord(&mut b, tr(&m, v[0], v[1]));
                    b.push(b' ');
                    super::pdfdev::p_dtoa(m[0] * v[2], 3, &mut b);
                    b.push(b' ');
                    super::pdfdev::p_dtoa(m[3] * v[3], 3, &mut b);
                    b.extend_from_slice(b" re");
                } else {
                    let (x0, y0, x1, y1) = (v[0], v[1], v[0] + v[2], v[1] + v[3]);
                    coord(&mut b, tr(&m, x0, y0));
                    b.extend_from_slice(b" m");
                    coord(&mut b, tr(&m, x1, y0));
                    b.extend_from_slice(b" l");
                    coord(&mut b, tr(&m, x1, y1));
                    b.extend_from_slice(b" l");
                    coord(&mut b, tr(&m, x0, y1));
                    b.extend_from_slice(b" l h");
                }
            }
            Act::Path(n) => {
                let Some(v) = pop(&mut stack, n) else {
                    return (out, true);
                };
                for xy in v.chunks(2) {
                    coord(&mut b, tr(&m, xy[0], xy[1]));
                }
                b.push(b' ');
                b.extend_from_slice(&token);
            }
            Act::Trans => {
                let Some(v) = pop(&mut stack, 6) else {
                    return (out, true);
                };
                // pdf_concatmatrix(&M, &T)
                let [a, bb, c, d, _, _] = m;
                m = [
                    v[0] * a + v[1] * c,
                    v[0] * bb + v[1] * d,
                    v[2] * a + v[3] * c,
                    v[2] * bb + v[3] * d,
                    // (`e += n.e * a + n.f * c`: the sum, then added)
                    m[4] + (v[4] * a + v[5] * c),
                    m[5] + (v[4] * bb + v[5] * d),
                ];
            }
            Act::Clip => {
                if token[0].is_ascii_lowercase() {
                    b.extend_from_slice(b" h");
                }
                b.extend_from_slice(if token.get(1) == Some(&b'*') {
                    b" W* n"
                } else {
                    b" W n"
                });
            }
            Act::Save => depth += 1,
            Act::Restore => depth -= 1,
            Act::Discard => stack.clear(),
        }
        out.extend_from_slice(&b);
    }
    (out, false)
}

/// pdfparse.c's `parse_pdf_number` at `p`: a sign, then digits and at most
/// one point up to a token separator, the digits after the point added as
/// `d / 10^k` (not the nearest double to the text: `100.605` under
/// Ghostscript's `0.1 0 0 0.1 0 0 cm`, less 72, is `-61.94` in TeX Live,
/// `-61.939` read as Rust reads it). The value and the end; `None` for
/// anything else there, which the C then reads as an operator.
fn parse_pdf_number(s: &[u8], mut p: usize) -> Option<(f64, usize)> {
    // (pdfparse.c's `istokensep`: white space, NUL included, and delimiters)
    let sep = |c: u8| b" \t\x0c\r\n\0()/<>[]%".contains(&c);
    let mut sign = 1.0;
    if matches!(s[p], b'-' | b'+') {
        if p + 1 >= s.len() {
            return None;
        }
        if s[p] == b'-' {
            sign = -1.0;
        }
        p += 1;
    }
    let (mut v, mut nddigits, mut dot) = (0.0f64, 0i32, false);
    while p < s.len() && !sep(s[p]) {
        match s[p] {
            b'.' if dot => return None,
            b'.' => dot = true,
            d @ b'0'..=b'9' if dot => {
                v += f64::from(d - b'0') / 10f64.powf(f64::from(nddigits + 1));
                nddigits += 1;
            }
            d @ b'0'..=b'9' => v = v * 10.0 + f64::from(d - b'0'),
            _ => return None,
        }
        p += 1;
    }
    Some((sign * v, p))
}

/// The end of the object at `p` (an array, a string, a dictionary or a
/// name), which the clip copy keeps as no number.
fn skip_object(s: &[u8], mut p: usize) -> usize {
    let delim = |c: u8| b" \t\r\n\x0c\0()<>[]{}/%".contains(&c);
    match s[p] {
        b'/' => {
            p += 1;
            while p < s.len() && !delim(s[p]) {
                p += 1;
            }
            p
        }
        b'(' => {
            let mut depth = 0;
            while p < s.len() {
                match s[p] {
                    b'\\' => p += 1,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return p + 1;
                        }
                    }
                    _ => {}
                }
                p += 1;
            }
            p
        }
        b'<' if s.get(p + 1) != Some(&b'<') => {
            while p < s.len() && s[p] != b'>' {
                p += 1;
            }
            (p + 1).min(s.len())
        }
        _ => {
            // `[`, `<<`: to the bracket closing it, past strings (a hex
            // string's `>` is its own, as pdfparse.c's
            // `parse_pdf_hex_string` reads it: `<FEFF>>>` ends the
            // dictionary at its last two bytes)
            let mut depth = 0;
            while p < s.len() {
                match s[p] {
                    b'(' => {
                        p = skip_object(s, p);
                        continue;
                    }
                    b'<' if s.get(p + 1) != Some(&b'<') => {
                        p = skip_object(s, p);
                        continue;
                    }
                    b'[' => depth += 1,
                    b'<' if s.get(p + 1) == Some(&b'<') => {
                        depth += 1;
                        p += 1;
                    }
                    b']' => depth -= 1,
                    b'>' if s.get(p + 1) == Some(&b'>') => {
                        depth -= 1;
                        p += 1;
                    }
                    _ => {}
                }
                p += 1;
                if depth == 0 {
                    return p;
                }
            }
            p
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_fscanf_reads_them() {
        assert_eq!(
            scan_numbers(b"28.3464 \n28.3464\n", 2),
            Some(vec![28.3464, 28.3464])
        );
        assert_eq!(scan_numbers(b"45.0\n", 1), Some(vec![45.0]));
        assert_eq!(
            scan_numbers(b"[1.0 0.0 0.0 1.0 2.5 -3.0]\n", 6),
            Some(vec![1.0, 0.0, 0.0, 1.0, 2.5, -3.0])
        );
        assert_eq!(scan_numbers(b"Error: /undefined\n", 2), None);
    }

    /// Ghostscript's page for a stroked path (`0.1 0 0 0.1 0 0 cm`, its
    /// line width, the path, ` S`) as the clip dvipdfmx copies, under the
    /// inverse of the page origin's CTM; a nested `q` is skipped, `re` is
    /// kept upright, and `f*` closes and clips even-odd.
    #[test]
    fn a_stroked_page_is_copied_as_a_clip() {
        let m = [1.0, 0.0, 0.0, 1.0, -72.0, -720.0];
        let page = b"q 0.1 0 0 0.1 0 0 cm\n4.98 w\n820 7200 m 1120 7350 l\n1120 7200 l\nS\n\
                     q 1 0 0 1 5 5 cm 0 0 m 9 9 l S Q\n100 200 300 400 re f*\n[3] 0 d\nQ\n";
        let (b, err) = copy_clip(page, &m);
        assert!(!err);
        assert_eq!(
            String::from_utf8(b).unwrap(),
            "  10 0 m 40 15 l 40 0 l W n -62 -700 30 40 re h W* n"
        );
        assert!(copy_clip(b"1 m", &m).1);
    }

    /// A hex string that ends a dictionary (`<FEFF0041>>>`, as in a
    /// marked-content property list Ghostscript writes) is read to its own
    /// `>`, as pdfparse.c's `parse_pdf_dict` reads its values, so the
    /// dictionary ends at the last `>>` and the path after it is copied.
    /// The copy took the hex string's `>` and the next one as the
    /// dictionary's end, left a `>` that starts no operator, and stopped.
    #[test]
    fn a_hex_string_before_a_dictionarys_end_is_its_own() {
        let m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let page = b"/Span <</ActualText <FEFF0041>>> BDC 0 0 m 10 10 l S EMC\n";
        let (b, err) = copy_clip(page, &m);
        assert!(!err);
        assert_eq!(String::from_utf8(b).unwrap(), "  0 0 m 10 10 l W n");
        assert_eq!(skip_object(b"<</A <ab>>> x", 0), 11);
        assert_eq!(skip_object(b"[<ab> <cd>] x", 0), 11);
    }

    /// Ghostscript writes three decimals below 1000 (`100.605`, its
    /// 25755/256); the number is pdfparse.c's sum of digits, which under
    /// the page's `0.1 0 0 0.1 0 0 cm` and the CTM's inverse rounds to
    /// `-61.94` where the nearest double to the text gives `-61.939`. TeX
    /// Live 2026 (xetex -ini + xdvipdfmx -z 0, gs 10.08.1, MacTeX,
    /// 2026-12-25) writes ` -61.94 0 m` for `\special{PST: newpath
    /// -71.939453125 0 moveto ... clip}` after `\kern10bp`. A number glued
    /// to letters is no number (an operator, so the stack is cleared).
    #[test]
    fn the_clips_numbers_are_read_as_dvipdfmx_reads_them() {
        let m = [1.0, 0.0, 0.0, 1.0, -72.0, -720.0];
        let page = b"q 0.1 0 0 0.1 0 0 cm\n100.605 7200 m 1120 7350 l\nS\nQ\n";
        let (b, err) = copy_clip(page, &m);
        assert!(!err);
        assert_eq!(String::from_utf8(b).unwrap(), "  -61.94 0 m 40 15 l W n");
        assert!(copy_clip(b"q 1 2x m Q", &m).1);
        assert_eq!(parse_pdf_number(b"1.2.3 ", 0), None);
        assert_eq!(parse_pdf_number(b"-.5/x", 0), Some((-0.5, 3)));
    }

    #[test]
    fn c_percent_f() {
        assert_eq!(
            matrix(&[1.0, 0.0, 0.0, 1.0, 72.0, 720.0]),
            "[1.000000 0.000000 0.000000 1.000000 72.000000 720.000000]"
        );
    }
}
