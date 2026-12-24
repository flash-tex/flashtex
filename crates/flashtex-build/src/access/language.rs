//! The language a paper says it is in, as a PDF names it (`en-GB`).

use crate::pack::strip::braced;
use crate::proofread::source::{bracket, find, options};

/// Babel's and polyglossia's names.
const NAMES: &[(&str, &str)] = &[
    ("english", "en"),
    ("american", "en-US"),
    ("USenglish", "en-US"),
    ("usenglish", "en-US"),
    ("us", "en-US"),
    ("british", "en-GB"),
    ("UKenglish", "en-GB"),
    ("ukenglish", "en-GB"),
    ("uk", "en-GB"),
    ("canadian", "en-CA"),
    ("australian", "en-AU"),
    ("newzealand", "en-NZ"),
    ("german", "de"),
    ("ngerman", "de"),
    ("austrian", "de-AT"),
    ("naustrian", "de-AT"),
    ("swissgerman", "de-CH"),
    ("nswissgerman", "de-CH"),
    ("french", "fr"),
    ("francais", "fr"),
    ("canadien", "fr-CA"),
    ("acadian", "fr-CA"),
    ("spanish", "es"),
    ("mexican", "es-MX"),
    ("catalan", "ca"),
    ("galician", "gl"),
    ("basque", "eu"),
    ("portuguese", "pt"),
    ("portuges", "pt"),
    ("brazilian", "pt-BR"),
    ("brazil", "pt-BR"),
    ("italian", "it"),
    ("romanian", "ro"),
    ("latin", "la"),
    ("dutch", "nl"),
    ("afrikaans", "af"),
    ("danish", "da"),
    ("swedish", "sv"),
    ("norwegian", "no"),
    ("norsk", "nb"),
    ("nynorsk", "nn"),
    ("icelandic", "is"),
    ("finnish", "fi"),
    ("estonian", "et"),
    ("latvian", "lv"),
    ("lithuanian", "lt"),
    ("polish", "pl"),
    ("czech", "cs"),
    ("slovak", "sk"),
    ("slovene", "sl"),
    ("slovenian", "sl"),
    ("croatian", "hr"),
    ("serbian", "sr"),
    ("bulgarian", "bg"),
    ("macedonian", "mk"),
    ("russian", "ru"),
    ("ukrainian", "uk"),
    ("belarusian", "be"),
    ("hungarian", "hu"),
    ("magyar", "hu"),
    ("greek", "el"),
    ("turkish", "tr"),
    ("hebrew", "he"),
    ("arabic", "ar"),
    ("persian", "fa"),
    ("farsi", "fa"),
    ("hindi", "hi"),
    ("bengali", "bn"),
    ("tamil", "ta"),
    ("thai", "th"),
    ("vietnamese", "vi"),
    ("indonesian", "id"),
    ("malay", "ms"),
    ("japanese", "ja"),
    ("korean", "ko"),
    ("chinese", "zh"),
    ("irish", "ga"),
    ("scottish", "gd"),
    ("welsh", "cy"),
    ("breton", "br"),
    ("esperanto", "eo"),
];

fn tag(name: &str) -> Option<&'static str> {
    NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
}

/// The main language among babel's options: `main=x`, else the last one.
fn main_of(options: &[String]) -> Option<&'static str> {
    options
        .iter()
        .find_map(|o| {
            tag(o
                .strip_prefix("main")?
                .trim_start()
                .strip_prefix('=')?
                .trim())
        })
        .or_else(|| options.iter().rev().find_map(|o| tag(o)))
}

/// `text`: the main file, its comments made spaces.
pub fn of(text: &[u8]) -> Option<&'static str> {
    // polyglossia
    for c in ["\\setdefaultlanguage", "\\setmainlanguage"] {
        for at in find(text, c.as_bytes()) {
            let (_, i) = bracket(text, at + c.len());
            let variant = options(text, at + c.len())
                .iter()
                .find_map(|o| tag(o.split_once('=')?.1.trim()));
            let name = braced(text, i).and_then(|(n, _)| std::str::from_utf8(n).ok());
            if let Some(t) = variant.or_else(|| tag(name?.trim())) {
                return Some(t);
            }
        }
    }
    let babel = |p: &str| {
        find(text, p.as_bytes()).into_iter().find_map(|at| {
            let (_, i) = bracket(text, at + p.len());
            let (names, _) = braced(text, i)?;
            names
                .split(|c| *c == b',')
                .any(|n| n.trim_ascii() == b"babel")
                .then(|| options(text, at + p.len()))
        })
    };
    let own = ["\\usepackage", "\\RequirePackage"]
        .into_iter()
        .find_map(babel)?;
    // (babel takes the class's options too, its own first)
    main_of(&own).or_else(|| {
        let c = "\\documentclass";
        let at = *find(text, c.as_bytes()).first()?;
        main_of(&options(text, at + c.len()))
    })
}

#[cfg(test)]
mod tests {
    use super::of;

    #[test]
    fn what_the_paper_says() {
        for (s, t) in [
            ("\\usepackage[ngerman]{babel}", Some("de")),
            ("\\usepackage[french, british]{babel}", Some("en-GB")),
            ("\\usepackage[main=french,british]{babel}", Some("fr")),
            ("\\usepackage[main = french, british]{babel}", Some("fr")),
            ("\\usepackage[french,shorthands=off]{babel}", Some("fr")),
            (
                "\\documentclass[a4paper,spanish]{article}\\usepackage{babel}",
                Some("es"),
            ),
            ("\\documentclass[spanish]{article}", None),
            ("\\setmainlanguage[variant=british]{english}", Some("en-GB")),
            (
                "\\setdefaultlanguage{welsh}\\setotherlanguage{english}",
                Some("cy"),
            ),
            ("\\usepackage[klingon]{babel}", None),
            ("\\usepackage[german]{isodate}", None),
            ("\\usepackage[", None),
            ("", None),
        ] {
            assert_eq!(of(s.as_bytes()), t, "{s}");
        }
    }
}
