//! `dvipdfmx.cfg` as xdvipdfmx finds and reads it (dvipdfmx.c's
//! `read_config_file`): the first one along kpathsea's `other text files`
//! path for the program `dvipdfmx` (xdvipdfmx names itself so), which is
//! `$TEXMF/dvipdfmx`, TEXMF's trees in order: the user's configuration
//! (TEXMFCONFIG, TEXMFVAR, TEXMFHOME), TEXMFLOCAL, `tlmgr`'s (TEXMFSYSCONFIG,
//! where `tlmgr paper letter` writes `p letter`), TEXMFSYSVAR and the
//! distribution's (TEXMFDIST, `p a4`).

use flashtex_engine::displaylist::fixed::Fx;

/// TEXMF's trees, as kpathsea has them: its value (`{a,b,!!c}`), else the
/// variables TeX Live's texmf.cnf makes it of.
fn trees() -> Vec<String> {
    let var = flashtex_engine::system::texmf_var;
    if let Some(v) = var("TEXMF") {
        let v: String = v.chars().filter(|&c| c != '{' && c != '}').collect();
        let t: Vec<String> = v
            .split(',')
            .map(|d| d.trim_start_matches('!').to_string())
            .filter(|d| !d.is_empty())
            .collect();
        if !t.is_empty() {
            return t;
        }
    }
    [
        "TEXMFCONFIG",
        "TEXMFVAR",
        "TEXMFHOME",
        "TEXMFLOCAL",
        "TEXMFSYSCONFIG",
        "TEXMFSYSVAR",
        "TEXMFDIST",
    ]
    .iter()
    .filter_map(|v| var(v))
    .map(|d| d.trim_start_matches('!').to_string())
    .collect()
}

/// The text of the `dvipdfmx.cfg` xdvipdfmx reads, if there is one.
pub fn text() -> Option<String> {
    trees()
        .iter()
        .find_map(|d| std::fs::read_to_string(format!("{d}/dvipdfmx/dvipdfmx.cfg")).ok())
}

/// The options of a configuration file, as `read_config_file` makes them
/// of each line: a name (`parse_ident`) and its argument, a C string or a
/// name, if any.
pub fn options(text: &str) -> impl Iterator<Item = (&str, Option<String>)> {
    text.lines().filter_map(|line| {
        let line = line.trim_start_matches([' ', '\t', '\r', '\x0c']);
        let ident = |s: &str| -> usize {
            s.char_indices()
                .find(|&(_, c)| c.is_whitespace() || "()<>[]{}/%".contains(c))
                .map_or(s.len(), |(i, _)| i)
        };
        let n = ident(line);
        if n == 0 {
            return None;
        }
        let (name, rest) = line.split_at(n);
        let rest = rest.trim_start();
        let arg = if let Some(r) = rest.strip_prefix('"') {
            Some(r.split('"').next().unwrap_or("").to_string())
        } else {
            let k = ident(rest);
            (k > 0).then(|| rest[..k].to_string())
        };
        Some((name, arg))
    })
}

/// dvipdfmx's paper names (dpxconf.c's table, `xdvipdfmx --showpaper`),
/// width and height in bp.
pub fn paper_named(name: &str) -> Option<(f64, f64)> {
    let mm = |w: f64, h: f64| Some((w * 72.0 / 25.4, h * 72.0 / 25.4));
    let inch = |w: f64, h: f64| Some((w * 72.0, h * 72.0));
    match name {
        "a4" => mm(210.0, 297.0),
        "letter" | "note" => inch(8.5, 11.0),
        "legal" => inch(8.5, 14.0),
        "executive" => inch(7.25, 10.5),
        "halfletter" | "statement" => inch(5.5, 8.5),
        "halfexecutive" => inch(5.25, 7.25),
        "11x17" | "tabloid" => inch(11.0, 17.0),
        "folio" | "flsa" | "flse" => inch(8.5, 13.0),
        "quarto" => Some((610.0, 780.0)),
        "10x14" => inch(10.0, 14.0),
        "ledger" => inch(17.0, 11.0),
        "a0" => mm(841.0, 1189.0),
        "a1" => mm(594.0, 841.0),
        "a2" => mm(420.0, 594.0),
        "a3" => mm(297.0, 420.0),
        "a5" => mm(148.0, 210.0),
        "a6" => mm(105.0, 148.0),
        "a7" => mm(74.0, 105.0),
        "a8" => mm(52.0, 74.0),
        "a9" => mm(37.0, 52.0),
        "a10" => mm(26.0, 37.0),
        "b0" => mm(1000.0, 1414.0),
        "b1" => mm(707.0, 1000.0),
        "b2" => mm(500.0, 707.0),
        "b3" => mm(353.0, 500.0),
        "b4" => mm(250.0, 353.0),
        "b5" => mm(176.0, 250.0),
        "b6" => mm(125.0, 176.0),
        "b7" => mm(88.0, 125.0),
        "b8" => mm(62.0, 88.0),
        "b9" => mm(44.0, 62.0),
        "b10" => mm(31.0, 44.0),
        "c2" => mm(458.0, 648.0),
        "c3" => mm(324.0, 458.0),
        "c4" => mm(229.0, 324.0),
        "c5" => mm(162.0, 229.0),
        "c6" => mm(114.0, 162.0),
        "c7" => mm(81.0, 114.0),
        "c8" => mm(57.0, 81.0),
        "jisb0" => mm(1030.0, 1456.0),
        "jisb1" => mm(728.0, 1030.0),
        "jisb2" => mm(515.0, 728.0),
        "jisb3" => mm(364.0, 515.0),
        "jisb4" => mm(257.0, 364.0),
        "jisb5" => mm(182.0, 257.0),
        "jisb6" => mm(128.0, 182.0),
        "jisb7" => mm(91.0, 128.0),
        "jisb8" => mm(64.0, 91.0),
        "jisb9" => mm(45.0, 64.0),
        "jisb10" => mm(32.0, 45.0),
        "b5var" => mm(182.0, 230.0),
        "DL" => mm(110.0, 220.0),
        "Comm10" => Some((297.0, 684.0)),
        "Monarch" => Some((279.0, 540.0)),
        "archE" => inch(36.0, 48.0),
        "archD" => inch(24.0, 36.0),
        "archC" => inch(18.0, 24.0),
        "archB" => inch(12.0, 18.0),
        "archA" => inch(9.0, 12.0),
        "csheet" => inch(17.0, 22.0),
        "dsheet" => inch(22.0, 34.0),
        "esheet" => inch(34.0, 44.0),
        _ => None,
    }
}

/// dvipdfmx.c's `select_paper`: a paper name, else `WIDTH,HEIGHT` lengths
/// (`dpx_util_read_length`); none for an unknown or empty paper (where
/// xdvipdfmx stops with an error).
pub fn select_paper(spec: &str) -> Option<(f64, f64)> {
    if let Some(p) = paper_named(spec) {
        return Some(p);
    }
    let (w, h) = spec.split_once(',')?;
    let (w, h) = (super::page::read_length(w)?, super::page::read_length(h)?);
    (w > 0.0 && h > 0.0).then_some((w, h))
}

/// The paper of `text`'s `p` options, each replacing the one before.
fn paper_of(text: &str) -> Option<(f64, f64)> {
    let mut paper = None;
    for (name, arg) in options(text) {
        if name == "p" {
            if let Some(p) = arg.as_deref().and_then(select_paper) {
                paper = Some(p);
            }
        }
    }
    paper
}

/// The paper of a page without `pdf:pagesize`: `dvipdfmx.cfg`'s, else
/// A4 (libpaper's default paper, `defaultpapername`, as TeX Live builds
/// it; TeX Live's `dvipdfmx.cfg` always has a `p`).
pub fn default_paper() -> (Fx, Fx) {
    let (w, h) = text()
        .as_deref()
        .and_then(paper_of)
        .unwrap_or((210.0 * 72.0 / 25.4, 297.0 * 72.0 / 25.4));
    (super::page::fx(w), super::page::fx(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_p_is_the_paper() {
        assert_eq!(paper_of("p a4\n"), paper_named("a4"));
        assert_eq!(
            paper_of("%p letter\np  a4\np letter\n"),
            Some((612.0, 792.0))
        );
        assert_eq!(paper_of("p legal\n"), Some((612.0, 1008.0)));
        let (w, h) = paper_of("p 100mm,20cm\n").unwrap();
        assert!((w - 283.464_566_9).abs() < 1e-6 && (h - 566.929_133_9).abs() < 1e-6);
        assert_eq!(paper_of("p \"b5\"\n"), paper_named("b5"));
        // an unknown paper (xdvipdfmx's error) changes nothing here
        assert_eq!(paper_of("p letter\np nosuch\n"), Some((612.0, 792.0)));
        assert_eq!(paper_of("V 7\n"), None);
    }

    #[test]
    fn the_a4_of_showpaper() {
        let (w, h) = paper_named("a4").unwrap();
        assert_eq!(format!("{w:.2} {h:.2}"), "595.28 841.89");
        let (w, h) = paper_named("b5var").unwrap();
        assert_eq!(format!("{w:.2} {h:.2}"), "515.91 651.97");
    }
}
