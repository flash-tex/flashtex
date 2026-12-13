//! The order `FcFontList` lists faces in (fontconfig's `fclist.c`), which
//! is the order `XeTeXFontMgr_FC::searchForHostPlatformFonts` walks
//! `allFonts` in: when two installed faces share a name, `addToMaps` keeps
//! the first, so TeX Live's XeTeX on Linux selects the face this order puts
//! first (#2545; `FreeSerif`: TeX Live's `truetype/.../FreeSerif.ttf`, not
//! the `opentype/.../FreeSerif.otf` a directory walk meets first).
//!
//! `FcFontSetList` puts each listed pattern in bucket
//! `FcListPatternHash(pattern) % FC_LIST_HASH_SIZE` (4099), appended within
//! the bucket, and returns the buckets in index order. `FcListPatternHash`
//! XORs, over the object set's elements, the XOR of `FcListValueHash` of
//! each value: a string `FcStrHashIgnoreCase`, an integer its value, a
//! double `(int)` its value. XeTeX's object set is `family, style, file,
//! index, fullname, weight, width, slant, fontformat`.
//!
//! The values are fontconfig's own (`FcFreeTypeQueryFaceInternal`); they
//! are modelled here from the face's `name` table ([`PatternNames`]),
//! `OS/2`, `head`, `fvar` and table directory, for each pattern
//! fontconfig lists: a face, a variable font's named instances and its own
//! variable pattern ([`super::CatalogFace::read_listed`]). Not modelled:
//! fontconfig's scan-time configuration rules. Only the Linux build applies this order
//! ([`fc_list_order`] from [`super::FontCatalog`]); TeX Live's macOS build
//! asks Core Text, where the question does not arise.

use super::catalog::PatternNames;
use super::sfnt::{Face, FileBytes};
use std::path::Path;

/// `FC_LIST_HASH_SIZE` (fclist.c).
pub const FC_LIST_HASH_SIZE: u32 = 4099;

/// The values of one face's pattern for XeTeX's `FcFontList` object set.
#[derive(Debug, Clone, PartialEq)]
pub struct FcListValues {
    pub families: Vec<String>,
    pub styles: Vec<String>,
    pub full_names: Vec<String>,
    pub file: String,
    pub index: u32,
    pub weight: FcNum,
    pub width: FcNum,
    pub slant: i32,
    pub fontformat: &'static str,
}

/// A weight or width: a double, or for a variable font's own pattern the
/// range its axis spans.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FcNum {
    Double(f64),
    Range(f64, f64),
}

impl FcNum {
    /// `FcListValueHash`: a double `(FcChar32) (int) v`, a range
    /// `FcRangeHash` (`b ^ (b << 1) ^ (e << 9)` of the ends times 100).
    fn hash(self) -> u32 {
        match self {
            FcNum::Double(v) => double_hash(v),
            FcNum::Range(b, e) => {
                let (b, e) = ((b * 100.0) as i32, (e * 100.0) as i32);
                (b ^ b.wrapping_shl(1) ^ e.wrapping_shl(9)) as u32
            }
        }
    }
}

/// `FcStrCaseWalkerNext`'s folding of one character: ASCII and Unicode
/// lower-casing, with the case folds that differ from it (fontconfig folds
/// U+00B5 MICRO SIGN to U+03BC, final sigma to sigma, long s to s).
fn fold(c: char, out: &mut String) {
    match c {
        '\u{b5}' => out.push('\u{3bc}'),
        '\u{3c2}' => out.push('\u{3c3}'),
        '\u{17f}' => out.push('s'),
        _ => out.extend(c.to_lowercase()),
    }
}

/// `FcStrHashIgnoreCase`: `h = ((h << 3) ^ (h >> 3)) ^ c` over the
/// case-folded UTF-8 bytes, 32-bit.
pub fn str_hash_ignore_case(s: &str) -> u32 {
    let mut folded = String::with_capacity(s.len());
    for c in s.chars() {
        fold(c, &mut folded);
    }
    folded
        .bytes()
        .fold(0u32, |h, c| ((h << 3) ^ (h >> 3)) ^ u32::from(c))
}

/// `FcListValueHash` of a double: `(FcChar32) (int) v`.
fn double_hash(v: f64) -> u32 {
    (v as i32) as u32
}

/// `FcListPatternHash` over XeTeX's object set.
pub fn list_hash(v: &FcListValues) -> u32 {
    let strings = |l: &[String]| l.iter().fold(0u32, |h, s| h ^ str_hash_ignore_case(s));
    strings(&v.families)
        ^ strings(&v.styles)
        ^ str_hash_ignore_case(&v.file)
        ^ v.index
        ^ strings(&v.full_names)
        ^ v.weight.hash()
        ^ v.width.hash()
        ^ (v.slant as u32)
        ^ str_hash_ignore_case(v.fontformat)
}

/// The bucket `FcFontSetList` files the face under.
pub fn bucket(v: &FcListValues) -> u32 {
    list_hash(v) % FC_LIST_HASH_SIZE
}

/// `FcWeightFromOpenTypeDouble` (fcweight.c).
pub fn weight_from_opentype(ot: f64) -> f64 {
    const MAP: [(f64, f64); 13] = [
        (0.0, 0.0),
        (100.0, 0.0),
        (200.0, 40.0),
        (300.0, 50.0),
        (350.0, 55.0),
        (380.0, 75.0),
        (400.0, 80.0),
        (500.0, 100.0),
        (600.0, 180.0),
        (700.0, 200.0),
        (800.0, 205.0),
        (900.0, 210.0),
        (1000.0, 215.0),
    ];
    if ot < 0.0 {
        return -1.0;
    }
    let ot = ot.min(MAP[MAP.len() - 1].0);
    let mut i = 1;
    while ot > MAP[i].0 {
        i += 1;
    }
    if ot == MAP[i].0 {
        return MAP[i].1;
    }
    // fcweight.c's `lerp`: y1 + (x - x1) * dy / dx
    let (o1, f1) = MAP[i - 1];
    let (o2, f2) = MAP[i];
    f1 + (ot - o1) * (f2 - f1) / (o2 - o1)
}

/// fcfreetype.c's `usWidthClass` switch (`None` for a class out of range).
fn width_from_class(class: u16) -> Option<f64> {
    Some(match class {
        1 => 50.0,
        2 => 63.0,
        3 => 75.0,
        4 => 87.0,
        5 => 100.0,
        6 => 113.0,
        7 => 125.0,
        8 => 150.0,
        9 => 200.0,
        _ => return None,
    })
}

/// fontconfig's names: surrounding spaces trimmed, an empty name left out
/// (measured: `LinLibertine_MBO.otf`'s family `Linux Libertine Mono O `
/// is `fc-query`'s `Linux Libertine Mono O`), and a name equal to an
/// earlier one ignoring case and blanks not added again
/// (`FcStringInPatternElement`).
fn dedup(names: &[String]) -> Vec<String> {
    let key = |s: &str| -> String {
        let mut k = String::new();
        for c in s.chars().filter(|c| *c != ' ') {
            fold(c, &mut k);
        }
        k
    };
    let mut seen = std::collections::HashSet::new();
    names
        .iter()
        .map(|s| s.trim_matches(' '))
        .filter(|s| !s.is_empty() && seen.insert(key(s)))
        .map(str::to_string)
        .collect()
}

/// fcfreetype.c's search of the style names for a slant (`FcContainsSlant`
/// over `FcSlantConsts`, ignoring case and blanks), which decides before
/// FreeType's italic flag: measured, `FiraMono-BoldOblique.otf` (italic
/// flag set) is `slant: 110`.
fn slant_of_styles(styles: &[String]) -> Option<i32> {
    styles.iter().find_map(|s| {
        let mut k = String::new();
        for c in s.chars().filter(|c| *c != ' ') {
            fold(c, &mut k);
        }
        [("italic", 100), ("kursiv", 100), ("oblique", 110)]
            .iter()
            .find(|(n, _)| k.contains(n))
            .map(|(_, v)| *v)
    })
}

/// The values fontconfig gives face `index` of `path`, from its pattern
/// names and the file's `OS/2`, `head`, `fvar` and table directory; `None`
/// when the face cannot be opened.
///
/// A named instance (`index >> 16`, from 1) scales the `OS/2` weight and
/// width by its `wght` and `wdth` coordinates over the axes' defaults; a
/// variable font's own pattern (`names.variable`) has, for a `wght` or
/// `wdth` axis that varies, the axis's range instead (the weight's ends
/// mapped by `FcWeightFromOpenTypeDouble`).
pub fn values_of(path: &Path, index: u32, names: &PatternNames) -> Option<FcListValues> {
    let src = FileBytes::open(path).ok()?;
    let face = Face::open(&src, index)?;
    let os2 = face.os2();
    let mac_style = face.mac_style().unwrap_or(0);
    let instance = index >> 16;
    let fvar = if instance != 0 || names.variable {
        face.fvar()
    } else {
        None
    };
    let axis = |t: &[u8; 4]| {
        fvar.as_ref()
            .and_then(|f| f.axes.iter().position(|a| a.tag.to_be_bytes() == *t))
    };
    // fcfreetype.c's `weight_mult`/`width_mult`: coordinate over default.
    let mult = |t: &[u8; 4]| -> f64 {
        let (Some(f), Some(k)) = (fvar.as_ref(), axis(t)) else {
            return 1.0;
        };
        let Some(ns) = f.instances.get((instance as usize).wrapping_sub(1)) else {
            return 1.0;
        };
        let value = f64::from(ns.coords[k]) / 65536.0;
        let def = f64::from(f.axes[k].def) / 65536.0;
        if def != 0.0 {
            value / def
        } else {
            1.0
        }
    };
    let (weight_mult, width_mult) = if instance != 0 {
        (mult(b"wght"), mult(b"wdth"))
    } else {
        (1.0, 1.0)
    };
    let (weight, width, italic) = match os2 {
        Some((w, wd, sel)) => {
            let w = if (1..10).contains(&w) {
                f64::from(w) * 100.0
            } else {
                f64::from(w)
            };
            (
                weight_from_opentype(w * weight_mult),
                width_from_class(wd).unwrap_or(100.0) * width_mult,
                sel & 0x201 != 0,
            )
        }
        None => (100.0, 100.0, mac_style & 2 != 0),
    };
    let range = |t: &[u8; 4]| -> Option<(f64, f64)> {
        let a = &fvar.as_ref()?.axes[axis(t)?];
        (a.min != a.max).then(|| (f64::from(a.min) / 65536.0, f64::from(a.max) / 65536.0))
    };
    let (weight, width) = if names.variable {
        (
            range(b"wght").map_or(FcNum::Double(weight), |(lo, hi)| {
                FcNum::Range(weight_from_opentype(lo), weight_from_opentype(hi))
            }),
            range(b"wdth").map_or(FcNum::Double(width), |(lo, hi)| FcNum::Range(lo, hi)),
        )
    } else {
        (FcNum::Double(weight), FcNum::Double(width))
    };
    let fontformat = if face.table(b"CFF ").is_some() || face.table(b"CFF2").is_some() {
        "CFF"
    } else {
        "TrueType"
    };
    Some(FcListValues {
        families: dedup(&names.families),
        styles: dedup(&names.styles),
        full_names: dedup(&names.full_names),
        file: path.to_string_lossy().into_owned(),
        index,
        weight,
        width,
        slant: slant_of_styles(&names.styles).unwrap_or(if italic { 100 } else { 0 }),
        fontformat,
    })
}

/// Reorders `items` (each with its file, face index and pattern names) as
/// `FcFontList` lists them: by bucket, the given order kept within a bucket
/// (fontconfig's font set order: directories in configuration order, files
/// sorted). An item whose face cannot be opened goes into bucket 0.
pub fn fc_list_order<T>(items: Vec<T>, key: impl Fn(&T) -> (&Path, u32, &PatternNames)) -> Vec<T> {
    let mut keyed: Vec<(u32, T)> = items
        .into_iter()
        .map(|t| {
            let (p, i, n) = key(&t);
            (values_of(p, i, n).map_or(0, |v| bucket(&v)), t)
        })
        .collect();
    keyed.sort_by_key(|(b, _)| *b);
    keyed.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// fontconfig 2.18.3's values for TeX Live 2026's `gnu-freefont`
    /// `FreeSerif` (`fc-query`), at the paths of the NixOS PC of #2545.
    fn free_serif(file: &str, fontformat: &'static str) -> FcListValues {
        let styles = [
            "Regular",
            "нормален",
            "normal",
            "obyčejné",
            "Mittel",
            "µεσαία",
            "Normaali",
            "Normál",
            "Normale",
            "Gemiddeld",
            "odmiana zwykła",
            "Обычный",
            "Normálne",
            "ปกติ",
            "menengah",
            "прямій",
            "Navadno",
            "vidējs",
            "normalusis",
            "عادی",
            "vừa",
            "Arrunta",
            "सामान्य",
        ];
        FcListValues {
            families: vec!["FreeSerif".into()],
            styles: styles.iter().map(|s| s.to_string()).collect(),
            full_names: vec!["FreeSerif".into()],
            file: file.into(),
            index: 0,
            weight: FcNum::Double(80.0),
            width: FcNum::Double(100.0),
            slant: 0,
            fontformat,
        }
    }

    #[test]
    fn the_hash_is_fontconfigs() {
        assert_eq!(str_hash_ignore_case(""), 0);
        // h = ((h << 3) ^ (h >> 3)) ^ c, case folded.
        assert_eq!(str_hash_ignore_case("a"), 0x61);
        assert_eq!(str_hash_ignore_case("A"), 0x61);
        assert_eq!(str_hash_ignore_case("ab"), (0x61 << 3 ^ 0x61 >> 3) ^ 0x62);
        // U+00B5 folds to U+03BC.
        assert_eq!(str_hash_ignore_case("µ"), str_hash_ignore_case("μ"));
        assert_eq!(weight_from_opentype(400.0), 80.0);
        assert_eq!(weight_from_opentype(700.0), 200.0);
        assert_eq!(weight_from_opentype(450.0), 90.0);
        assert_eq!(weight_from_opentype(2000.0), 215.0);
    }

    /// #2545 (b): fontconfig lists a variable font's named instances (but
    /// the one at the default coordinates) and the variable font itself
    /// as patterns of their own. Expected: `fc-query -f
    /// '%{index}\t%{postscriptname}\t%{family}\t%{style}\t%{fullname}\t%{weight}\t%{width}\t%{variable}\n'`
    /// (fontconfig 2.18.4, Homebrew, 2026-12-12) over TeX Live 2026's
    /// `JunicodeVF-Roman.ttf`; the PostScript names are FreeType's
    /// (`FT_Get_Postscript_Name` of each instance), which XeTeX's
    /// `readNames` keys the face under.
    #[test]
    fn variable_font_instances_are_fontconfigs() {
        let Some(path) = ["/usr/local/texlive/2026", "/opt/texlive/2026"]
            .iter()
            .map(|r| {
                std::path::PathBuf::from(format!(
                    "{r}/texmf-dist/fonts/truetype/public/junicodevf/JunicodeVF-Roman.ttf"
                ))
            })
            .find(|p| p.exists())
        else {
            eprintln!("skipped: no TeX Live 2026 JunicodeVF");
            return;
        };
        let want = "\
0	JunicodeVF-Regular	Junicode VF	Regular	Junicode VF Regular	80	100	False
65536	JunicodeVFRoman-Light	Junicode VF	Light	Junicode VF Light	50	100	False
196608	JunicodeVFRoman-Medium	Junicode VF	Medium	Junicode VF Medium	100	100	False
262144	JunicodeVFRoman-SmBold	Junicode VF	SmBold	Junicode VF SmBold	180	100	False
327680	JunicodeVFRoman-Bold	Junicode VF	Bold	Junicode VF Bold	200	100	False
393216	JunicodeVFRoman-CondMedium	Junicode VF	Cond Medium	Junicode VF Cond Medium	100	75	False
458752	JunicodeVFRoman-CondLight	Junicode VF	Cond Light	Junicode VF Cond Light	50	75	False
524288	JunicodeVFRoman-Cond	Junicode VF	Cond	Junicode VF Cond	80	75	False
589824	JunicodeVFRoman-SmCondMedium	Junicode VF	SmCond Medium	Junicode VF SmCond Medium	100	87.5	False
655360	JunicodeVFRoman-SmCondLight	Junicode VF	SmCond Light	Junicode VF SmCond Light	50	87.5	False
720896	JunicodeVFRoman-SmCond	Junicode VF	SmCond	Junicode VF SmCond	80	87.5	False
786432	JunicodeVFRoman-SmExp	Junicode VF	SmExp	Junicode VF SmExp	80	112.5	False
851968	JunicodeVFRoman-SmExpMedium	Junicode VF	SmExp Medium	Junicode VF SmExp Medium	100	112.5	False
917504	JunicodeVFRoman-SmExpSmBold	Junicode VF	SmExp SmBold	Junicode VF SmExp SmBold	180	112.5	False
983040	JunicodeVFRoman-SmExpBold	Junicode VF	SmExp Bold	Junicode VF SmExp Bold	200	112.5	False
1048576	JunicodeVFRoman-Exp	Junicode VF	Exp	Junicode VF Exp	80	125	False
1114112	JunicodeVFRoman-ExpMedium	Junicode VF	Exp Medium	Junicode VF Exp Medium	100	125	False
1179648	JunicodeVFRoman-ExpSmBold	Junicode VF	Exp SmBold	Junicode VF Exp SmBold	180	125	False
1245184	JunicodeVFRoman-ExpBold	Junicode VF	Exp Bold	Junicode VF Exp Bold	200	125	False
0		Junicode VF			[50 200]	[75 125]	True
";
        let num = |n: FcNum| match n {
            FcNum::Double(v) => format!("{v}"),
            FcNum::Range(a, b) => format!("[{a} {b}]"),
        };
        let mut got = String::new();
        for f in super::super::CatalogFace::read_listed(&path, 0, true) {
            let v = values_of(&f.path, f.index, &f.pattern).unwrap();
            let ps = if f.pattern.variable {
                ""
            } else {
                &f.names.ps_name
            };
            got.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                f.index,
                ps,
                v.families.join(","),
                v.styles.join(","),
                v.full_names.join(","),
                num(v.weight),
                num(v.width),
                if f.pattern.variable { "True" } else { "False" }
            ));
        }
        assert_eq!(got, want);
    }

    /// TeX Live's macOS XeTeX asks Core Text, which lists a variable
    /// font's named instances (but the default's) as faces of their own,
    /// all of face 0 of the file, and names each after its instance: the
    /// `name` table's full name, a space and the instance's subfamily
    /// (also for the default face, which `fixdif-zh-cn`'s log shows as
    /// `STIX Two Text Regular`). Expected: `NSFontManager`'s members of
    /// `Junicode VF` and `CTFontCopyName` of each, as `XeTeXFontMgr_Mac`
    /// reads them (macOS 26, TeX Live 2026's `JunicodeVF-Roman.ttf`
    /// registered for the process, 2026-12-13), in `fvar` order.
    #[test]
    fn core_text_names_a_variable_fonts_instances() {
        let Some(path) = ["/usr/local/texlive/2026", "/opt/texlive/2026"]
            .iter()
            .map(|r| {
                std::path::PathBuf::from(format!(
                    "{r}/texmf-dist/fonts/truetype/public/junicodevf/JunicodeVF-Roman.ttf"
                ))
            })
            .find(|p| p.exists())
        else {
            eprintln!("skipped: no TeX Live 2026 JunicodeVF");
            return;
        };
        let want = "\
0	JunicodeVF-Regular	Junicode VF	Regular	Junicode VF Regular Regular
0	JunicodeVFRoman-Light	Junicode VF	Light	Junicode VF Regular Light
0	JunicodeVFRoman-Medium	Junicode VF	Medium	Junicode VF Regular Medium
0	JunicodeVFRoman-SmBold	Junicode VF	SmBold	Junicode VF Regular SmBold
0	JunicodeVFRoman-Bold	Junicode VF	Bold	Junicode VF Regular Bold
0	JunicodeVFRoman-CondMedium	Junicode VF	Cond Medium	Junicode VF Regular Cond Medium
0	JunicodeVFRoman-CondLight	Junicode VF	Cond Light	Junicode VF Regular Cond Light
0	JunicodeVFRoman-Cond	Junicode VF	Cond	Junicode VF Regular Cond
0	JunicodeVFRoman-SmCondMedium	Junicode VF	SmCond Medium	Junicode VF Regular SmCond Medium
0	JunicodeVFRoman-SmCondLight	Junicode VF	SmCond Light	Junicode VF Regular SmCond Light
0	JunicodeVFRoman-SmCond	Junicode VF	SmCond	Junicode VF Regular SmCond
0	JunicodeVFRoman-SmExp	Junicode VF	SmExp	Junicode VF Regular SmExp
0	JunicodeVFRoman-SmExpMedium	Junicode VF	SmExp Medium	Junicode VF Regular SmExp Medium
0	JunicodeVFRoman-SmExpSmBold	Junicode VF	SmExp SmBold	Junicode VF Regular SmExp SmBold
0	JunicodeVFRoman-SmExpBold	Junicode VF	SmExp Bold	Junicode VF Regular SmExp Bold
0	JunicodeVFRoman-Exp	Junicode VF	Exp	Junicode VF Regular Exp
0	JunicodeVFRoman-ExpMedium	Junicode VF	Exp Medium	Junicode VF Regular Exp Medium
0	JunicodeVFRoman-ExpSmBold	Junicode VF	Exp SmBold	Junicode VF Regular Exp SmBold
0	JunicodeVFRoman-ExpBold	Junicode VF	Exp Bold	Junicode VF Regular Exp Bold
";
        let faces = super::super::CatalogFace::read_listed(&path, 0, false);
        let mut got = String::new();
        for f in &faces {
            let n = &f.names;
            got.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\n",
                f.index,
                n.ps_name,
                n.family_names.join(","),
                n.style_names.join(","),
                n.full_names.join(",")
            ));
            assert_eq!(f.pattern.full_names, n.full_names);
            assert_eq!(f.pattern.styles, n.style_names);
        }
        assert_eq!(got, want);
        // XeTeX's lookups over Core Text's faces (TeX Live 2026 `xetex`,
        // macOS, `STIXTwoText.ttf`: `\fontname` of "STIX Two Text" is
        // "STIX Two Text Regular", "STIX Two Text Bold" and
        // "STIXTwoText_Bold" are found, "STIX Two Text/B" is the regular
        // face): the family selects the default face by its full name, an
        // instance is found by full and PostScript name, at face 0.
        let cat = super::super::FontCatalog::from_files_as([(path.clone(), 0)], false);
        let mut m = super::super::FontMgr::new(std::sync::Arc::new(cat));
        let mut look = |name: &str| {
            m.locate_with(name, 10 << 16, &mut |_, _| None)
                .map(|l| (l.face_index, l.full_name.clone()))
        };
        let full = |s: &str| Some((0, Some(s.to_string())));
        assert_eq!(look("Junicode VF"), full("Junicode VF Regular Regular"));
        assert_eq!(look("Junicode VF/B"), full("Junicode VF Regular Regular"));
        assert_eq!(
            look("Junicode VF Regular Bold"),
            full("Junicode VF Regular Bold")
        );
        assert_eq!(
            look("JunicodeVFRoman-Cond"),
            full("Junicode VF Regular Cond")
        );
        assert_eq!(look("Junicode VF Regular"), None);
        // The default face's full name ends in the `name` table's
        // subfamily, not its instance's: `PennstanderVF.ttf` (id 4
        // `Pennstander Thin`, id 2 `Regular`, default instance `Thin`).
        let penn = path
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("pennstander-otf/PennstanderVF.ttf"))
            .filter(|p| p.exists());
        if let Some(penn) = penn {
            let faces = super::super::CatalogFace::read_listed(&penn, 0, false);
            let row = |k: usize| {
                let n = &faces[k].names;
                format!(
                    "{} {} {}",
                    n.ps_name,
                    n.style_names.join(","),
                    n.full_names.join(",")
                )
            };
            assert_eq!(faces.len(), 18);
            assert_eq!(row(0), "Pennstander-Thin Thin Pennstander Thin Regular");
            assert_eq!(
                row(3),
                "Pennstander-Regular Regular Pennstander Thin Regular"
            );
            assert_eq!(
                row(9),
                "Pennstander-ItalicThin ItalicThin Pennstander Thin ItalicThin"
            );
        }
    }

    /// Core Text lists `.woff` files too: TeX Live 2026's `xetex` on
    /// macOS, with TeX Live's `Gentium-Regular.woff` and `Gentium-Bold.woff`
    /// registered in Core Text for the process (2026-12-13), finds
    /// `Gentium` ("Gentium"), `Gentium-Regular` and `Gentium Bold` in the
    /// `.woff` files and loads them; `Gentium Regular` is not found.
    #[test]
    fn core_text_lists_woff_files() {
        let Some(dir) = ["/usr/local/texlive/2026", "/opt/texlive/2026"]
            .iter()
            .map(|r| {
                std::path::PathBuf::from(format!("{r}/texmf-dist/fonts/opentype/SIL/gentium-sil"))
            })
            .find(|p| p.join("Gentium-Regular.woff").exists())
        else {
            eprintln!("skipped: no TeX Live 2026 gentium-sil");
            return;
        };
        let cat = super::super::FontCatalog::scan_as(&[dir], false);
        let mut m = super::super::FontMgr::new(std::sync::Arc::new(cat));
        let mut look = |name: &str| {
            m.locate_with(name, 10 << 16, &mut |_, _| None).map(|l| {
                let file = l.path.rsplit('/').next().unwrap_or("").to_string();
                (file, l.full_name.clone().unwrap_or_default())
            })
        };
        let at = |f: &str, n: &str| Some((f.to_string(), n.to_string()));
        assert_eq!(look("Gentium"), at("Gentium-Regular.woff", "Gentium"));
        assert_eq!(
            look("Gentium-Regular"),
            at("Gentium-Regular.woff", "Gentium")
        );
        assert_eq!(
            look("Gentium Bold"),
            at("Gentium-Bold.woff", "Gentium Bold")
        );
        assert_eq!(look("Gentium Regular"), None);
    }

    /// #2545 (c): fontconfig lists a `.woff` file (FreeType opens it), as
    /// `fc-query -f '%{index}\t%{postscriptname}\t%{family}\t%{style}\t%{fullname}\t%{weight}\t%{width}\t%{fontformat}\n'`
    /// (fontconfig 2.18.4, Homebrew, 2026-12-12) gives it for TeX Live
    /// 2026's `Gentium-Regular.woff`.
    #[test]
    fn a_woff_file_is_read_as_fontconfig_reads_it() {
        let Some(path) = ["/usr/local/texlive/2026", "/opt/texlive/2026"]
            .iter()
            .map(|r| {
                std::path::PathBuf::from(format!(
                    "{r}/texmf-dist/fonts/opentype/SIL/gentium-sil/Gentium-Regular.woff"
                ))
            })
            .find(|p| p.exists())
        else {
            eprintln!("skipped: no TeX Live 2026 Gentium .woff");
            return;
        };
        let faces = super::super::CatalogFace::read_listed(&path, 0, true);
        assert_eq!(faces.len(), 1);
        let f = &faces[0];
        let v = values_of(&f.path, f.index, &f.pattern).unwrap();
        assert_eq!(
            (
                f.index,
                f.names.ps_name.as_str(),
                v.families,
                v.styles,
                v.full_names,
                v.weight,
                v.width,
                v.fontformat
            ),
            (
                0,
                "Gentium-Regular",
                vec!["Gentium".to_string()],
                vec!["Regular".to_string()],
                vec!["Gentium".to_string()],
                FcNum::Double(80.0),
                FcNum::Double(100.0),
                "TrueType"
            )
        );
    }

    /// #2545: on the NixOS PC, `FcFontList` lists TeX Live's
    /// `FreeSerif.ttf` (position 3208) before `FreeSerif.otf` (3811),
    /// though a directory walk meets `opentype` first.
    #[test]
    fn freeserif_ttf_comes_before_the_otf() {
        let root = "/home/kubar/texlive/2026/texmf-dist/fonts";
        let otf = free_serif(
            &format!("{root}/opentype/public/gnu-freefont/FreeSerif.otf"),
            "CFF",
        );
        let ttf = free_serif(
            &format!("{root}/truetype/public/gnu-freefont/FreeSerif.ttf"),
            "TrueType",
        );
        assert!(
            bucket(&ttf) < bucket(&otf),
            "{} {}",
            bucket(&ttf),
            bucket(&otf)
        );
        // Directory order in (opentype first), fontconfig's out.
        // (leaked: the key's names outlive every face it is asked about)
        let empty: &'static PatternNames = Box::leak(Box::new(PatternNames {
            full_names: Vec::new(),
            families: Vec::new(),
            styles: Vec::new(),
            variable: false,
        }));
        let order = fc_list_order(vec![otf.clone(), ttf], |_| {
            (Path::new("/nonexistent"), 0, empty)
        });
        // Faces that cannot be opened keep their order (bucket 0 each)...
        assert_eq!(order[0].file, otf.file);
        // ...and the bucket order is fontconfig's.
        let mut by_bucket = order;
        by_bucket.sort_by_key(bucket);
        assert!(by_bucket[0].file.ends_with("FreeSerif.ttf"));
    }

    /// #2545 end to end over TeX Live's own files, where installed (the PC's
    /// `~/texlive/2026`, MacTeX's `/usr/local/texlive/2026`): read from the
    /// files and given in directory order, `FreeSerif` resolves to the
    /// `.ttf`, as `fc-list` lists it first at both places.
    #[test]
    fn freeserif_resolves_to_the_ttf_over_texlives_files() {
        use super::super::{FontCatalog, FontMgr};
        let roots = [
            std::env::var("HOME").unwrap_or_default() + "/texlive/2026",
            "/usr/local/texlive/2026".to_string(),
        ];
        let Some(root) = roots.iter().find(|r| {
            Path::new(&format!(
                "{r}/texmf-dist/fonts/truetype/public/gnu-freefont/FreeSerif.ttf"
            ))
            .exists()
        }) else {
            eprintln!("skipped: no TeX Live 2026 gnu-freefont");
            return;
        };
        let file = |kind: &str, ext: &str| {
            std::path::PathBuf::from(format!(
                "{root}/texmf-dist/fonts/{kind}/public/gnu-freefont/FreeSerif.{ext}"
            ))
        };
        let catalog = FontCatalog::from_files_as(
            vec![(file("opentype", "otf"), 0), (file("truetype", "ttf"), 0)],
            true,
        );
        let mut m = FontMgr::new(std::sync::Arc::new(catalog));
        let l = m
            .locate_with("FreeSerif", 10 << 16, &mut |_, _| None)
            .unwrap();
        assert!(
            l.path
                .ends_with("truetype/public/gnu-freefont/FreeSerif.ttf"),
            "{}",
            l.path
        );
    }

    /// fontconfig keeps the first of two names equal but for case and
    /// blanks, in its own order (typographic family before family): TeX
    /// Live's `TeXGyreScholaX-Bold.otf` is family `TeX Gyre ScholaX`
    /// (`fc-query`), its name id 1 `TeXGyreScholaX` left out.
    #[test]
    fn names_are_kept_in_fontconfigs_order() {
        use super::super::sfnt::NameRecord;
        let rec = |name_id: u16, s: &str| NameRecord {
            platform: 3,
            encoding: 1,
            language: 0x409,
            name_id,
            bytes: s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        };
        let p = super::super::catalog::pattern_names(&[
            rec(1, "TeXGyreScholaX"),
            rec(16, "TeX Gyre ScholaX"),
        ]);
        assert_eq!(dedup(&p.families), vec!["TeX Gyre ScholaX".to_string()]);
    }

    /// The model against fontconfig (`cargo test --lib against_fc_list --
    /// --ignored --nocapture`): `FCLIST_ORACLE` is the output of
    /// `fc-list -f '%{file}\t%{index}\n' ':outline=true' family style file
    /// index fullname weight width slant fontformat` over the directories in
    /// `FCLIST_DIRS` (`:`-separated). Prints, over the faces both list, the
    /// pairs of faces sharing a full name that are listed in another order.
    /// A face fontconfig lists twice (a variable font's default instance and
    /// its variable pattern, both index 0) counts at its first position, the
    /// one `addToMaps` keeps.
    #[test]
    #[ignore]
    fn against_fc_list() {
        let (Ok(oracle), Ok(dirs)) = (std::env::var("FCLIST_ORACLE"), std::env::var("FCLIST_DIRS"))
        else {
            return;
        };
        let text = std::fs::read_to_string(oracle).unwrap();
        let mut pos: std::collections::HashMap<(String, u32), usize> = Default::default();
        for (n, l) in text.lines().enumerate() {
            let mut it = l.split('\t');
            if let (Some(f), Some(Ok(i))) = (it.next(), it.next().map(str::parse)) {
                pos.entry((f.to_string(), i)).or_insert(n);
            }
        }
        let dirs: Vec<std::path::PathBuf> = dirs.split(':').map(Into::into).collect();
        let cat = if std::env::var_os("FCLIST_UNORDERED").is_some() {
            super::super::FontCatalog::from_files(
                flashtex_font_discovery::FontIndex::scan(&dirs)
                    .files()
                    .iter()
                    .map(|f| (f.path.clone(), f.face_index)),
            )
        } else {
            super::super::FontCatalog::scan_as(&dirs, true)
        };
        let ours: Vec<_> = cat
            .faces()
            .iter()
            .filter_map(|f| {
                let p = pos.get(&(f.path.to_string_lossy().into_owned(), f.index))?;
                Some((
                    *p,
                    f.pattern.full_names.first().cloned().unwrap_or_default(),
                    f,
                ))
            })
            .collect();
        if let Ok(show) = std::env::var("FCLIST_SHOW") {
            for f in cat.faces().iter().filter(|f| f.path.ends_with(&show)) {
                println!("SHOW {:?}", values_of(&f.path, f.index, &f.pattern));
            }
        }
        let descents = ours.windows(2).filter(|w| w[1].0 < w[0].0).count();
        if std::env::var_os("FCLIST_VERBOSE").is_some() {
            for w in ours.windows(2).filter(|w| w[1].0 < w[0].0) {
                println!(
                    "DESCENT {} {} -> {} {}",
                    w[0].0,
                    w[0].2.path.display(),
                    w[1].0,
                    w[1].2.path.display()
                );
            }
        }
        let (mut pairs, mut wrong) = (0, 0);
        for (a, x) in ours.iter().enumerate() {
            for y in &ours[a + 1..] {
                if x.1.is_empty() || x.1 != y.1 {
                    continue;
                }
                pairs += 1;
                if y.0 < x.0 {
                    wrong += 1;
                    println!(
                        "WRONG {:?}: {} before {}",
                        x.1,
                        x.2.path.display(),
                        y.2.path.display()
                    );
                }
            }
        }
        println!(
            "faces {} (oracle {}), descents {}, same-full-name pairs {}, in another order {}",
            ours.len(),
            pos.len(),
            descents,
            pairs,
            wrong
        );
    }
}
