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
}

impl State {
    /// `spc_dvips_at_begin_page`.
    pub fn begin_page(&mut self) {
        self.page_defs = None;
        self.put_stack.clear();
    }

    /// `spc_dvips_at_end_page`.
    pub fn end_page(&mut self) {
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

    #[test]
    fn c_percent_f() {
        assert_eq!(
            matrix(&[1.0, 0.0, 0.0, 1.0, 72.0, 720.0]),
            "[1.000000 0.000000 0.000000 1.000000 72.000000 720.000000]"
        );
    }
}
