//! PostScript pictures: xdvipdfmx converts a picture it cannot read itself
//! (an EPS file named by dvips's `PSfile=` special, which graphicx's
//! `xetex.def` writes for `.eps`, or by `pdf:image`) to PDF with
//! `dvipdfmx.cfg`'s `D` command and includes the result's first page
//! (pdfximage.c's `ps_include_page`, dpxfile.c's `dpx_file_apply_filter`).
//! TeX Live's command runs Ghostscript through `rungs`, which on Unix runs
//! `gs` with the same arguments; FlashTeX runs `gs` itself, as a separate
//! process (DESIGN.md §15: Ghostscript is AGPL), and never a TeX Live
//! program. Without a `D` line, or without Ghostscript, the picture is not
//! drawn and the page is marked incomplete, as xdvipdfmx warns and draws
//! nothing.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A picture xdvipdfmx would convert: PostScript (`%!`) or a DOS EPS binary
/// header (pdfximage.c's `check_for_ps`, `IMAGE_TYPE_EPS`).
pub fn is_postscript(data: &[u8]) -> bool {
    data.starts_with(b"%!") || data.starts_with(&[0xC5, 0xD0, 0xD3, 0xC6])
}

/// A MetaPost picture (pdfximage.c's `check_for_mp`: a first line starting
/// `%!PS` and, within the next ten lines, a `%%Creator:` line naming
/// MetaPost). xdvipdfmx draws one itself (`mps_include_page`), in the
/// picture's own coordinates; it is not converted by the `D` command.
pub fn is_metapost(data: &[u8]) -> bool {
    // (mfgets: a line ends at CR, LF or CR LF)
    let mut rest = data;
    let mut lines = std::iter::from_fn(|| {
        if rest.is_empty() {
            return None;
        }
        let end = rest.iter().position(|&c| c == b'\n' || c == b'\r');
        let line = &rest[..end.unwrap_or(rest.len())];
        let mut next = end.map_or(rest.len(), |k| k + 1);
        if end.is_some_and(|k| rest[k] == b'\r') && rest.get(next) == Some(&b'\n') {
            next += 1;
        }
        rest = &rest[next..];
        Some(line)
    });
    if !lines.next().is_some_and(|l| l.starts_with(b"%!PS")) {
        return false;
    }
    lines.take(10).any(|l| {
        l.strip_prefix(b"%%Creator:")
            .is_some_and(|r| r.len() >= 8 && r.windows(8).any(|w| w == b"MetaPost"))
    })
}

/// The last `D` line of the first `dvipdfmx.cfg` found (TEXMFCONFIG,
/// TEXMFSYSCONFIG, TEXMFDIST, as kpathsea searches them), its quotes
/// taken off.
pub fn distiller_template() -> Option<String> {
    for var in ["TEXMFCONFIG", "TEXMFSYSCONFIG", "TEXMFDIST"] {
        let Some(dir) = flashtex_engine::system::texmf_var(var) else {
            continue;
        };
        let dir = dir.trim_start_matches('!');
        let Ok(text) = std::fs::read_to_string(format!("{dir}/dvipdfmx/dvipdfmx.cfg")) else {
            continue;
        };
        return template_of(&text);
    }
    None
}

fn template_of(cfg: &str) -> Option<String> {
    let mut t = None;
    for line in cfg.lines() {
        let line = line.trim_start();
        let Some(rest) = line.strip_prefix('D') else {
            continue;
        };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let rest = rest.trim();
        let v = match rest.strip_prefix('"') {
            Some(r) => r.split('"').next().unwrap_or(""),
            None => rest.split_whitespace().next().unwrap_or(""),
        };
        t = Some(v.to_string());
    }
    t
}

/// The command's arguments as `exec_spawn` splits them (blanks separate,
/// `'` and `"` quote), each `%i`, `%o`, `%b`, `%v`, `%%` filled in as
/// `dpx_file_apply_filter` fills them.
pub fn command_args(tmpl: &str, input: &str, output: &str, version: (u32, u32)) -> Vec<String> {
    let mut filled = String::new();
    let mut it = tmpl.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            filled.push(c);
            continue;
        }
        match it.next() {
            Some('o') => filled.push_str(output),
            Some('i') => filled.push_str(input),
            Some('b') => filled.push_str(input.rfind('.').map_or(input, |k| &input[..k])),
            Some('v') => filled.push_str(&format!("{}.{}", version.0, version.1)),
            Some('%') => filled.push('%'),
            _ => {}
        }
    }
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut quote = None;
    for c in filled.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                have = true;
            }
            None if c == ' ' || c == '\t' => {
                if have {
                    args.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            None => {
                cur.push(c);
                have = true;
            }
        }
    }
    if have {
        args.push(cur);
    }
    args
}

/// Ghostscript: `gs` on the search path, else where MacTeX's and Homebrew's
/// installers put it (an app's search path often has neither).
pub(super) fn ghostscript() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join("gs"))
        .chain(["/usr/local/bin/gs", "/opt/homebrew/bin/gs"].map(PathBuf::from))
        .find(|p| p.is_file())
}

/// `dpx_file_apply_filter`: the `D` command `tmpl` run on `input`, writing
/// `output` (`rungs` and `gs` are Ghostscript, [`ghostscript`]).
pub(super) fn run_filter(
    tmpl: &str,
    input: &str,
    output: &str,
    version: (u32, u32),
) -> Result<(), String> {
    let args = command_args(tmpl, input, output, version);
    let Some((prog, rest)) = args.split_first() else {
        return Err(format!("empty image converter command for \"{input}\""));
    };
    let prog = if Path::new(prog)
        .file_name()
        .is_some_and(|n| n == "rungs" || n == "gs")
    {
        ghostscript().ok_or_else(|| {
            format!("Ghostscript (gs) not found: cannot convert \"{input}\" to PDF")
        })?
    } else {
        PathBuf::from(prog)
    };
    let status = Command::new(&prog)
        .args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("{}: {e}", prog.display()))?;
    if !status.success() || !Path::new(output).is_file() {
        return Err(format!(
            "Filtering file via command -->{}<-- failed.",
            args.join(" ")
        ));
    }
    Ok(())
}

/// `input` (an EPS file) converted to PDF: the converted file's path. The
/// result is kept under the temporary directory by the picture's bytes and
/// the command, so a later run (or page) reuses it.
pub fn convert(input: &str, version: (u32, u32)) -> Result<String, String> {
    if input.contains(['\'', '"']) {
        return Err(format!(
            "Input filename contains unsafe characters for command execution: {input}"
        ));
    }
    let Some(tmpl) = distiller_template() else {
        return Err(format!(
            "No image converter available for converting file \"{input}\" to PDF format."
        ));
    };
    let data = std::fs::read(input).map_err(|e| format!("cannot read {input}: {e}"))?;
    let mut h = flashtex_display_list::sha256::Sha256::new();
    h.update(&data);
    h.update(&[0]);
    h.update(
        command_args(&tmpl, "%i", "%o", version)
            .join("\0")
            .as_bytes(),
    );
    let key = flashtex_display_list::sha256::hex(&h.finish());
    let dir = std::env::temp_dir().join("flashtex-eps");
    let out = dir.join(format!("{key}.pdf"));
    if out.is_file() {
        return Ok(out.to_string_lossy().into_owned());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let part = dir.join(format!("{key}.{}.part", std::process::id()));
    if let Err(e) = run_filter(&tmpl, input, &part.to_string_lossy(), version) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texlive_d_line() {
        let cfg = "%D \"ps2pdf '%i' '%o'\"\n\
                   D  \"rungs -q -dSAFER -dCompatibilityLevel=%v -sOutputFile='%o' -- '%i'\"\n";
        let t = template_of(cfg).unwrap();
        assert_eq!(
            command_args(&t, "/a b/x.eps", "/t/o.pdf", (1, 7)),
            [
                "rungs",
                "-q",
                "-dSAFER",
                "-dCompatibilityLevel=1.7",
                "-sOutputFile=/t/o.pdf",
                "--",
                "/a b/x.eps"
            ]
        );
    }

    #[test]
    fn postscript_signatures() {
        assert!(is_postscript(b"%!PS-Adobe-3.0 EPSF-3.0\n"));
        assert!(is_postscript(&[0xC5, 0xD0, 0xD3, 0xC6, 0, 0]));
        assert!(!is_postscript(b"%PDF-1.5"));
        assert!(is_metapost(
            b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 1 1\n%%Creator: MetaPost 2.02\n"
        ));
        assert!(!is_metapost(b"%!PS-Adobe-3.0 EPSF-3.0\n%%Creator: dvips\n"));
    }
}
