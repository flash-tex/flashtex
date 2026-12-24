//! Glyph names to text, for `flashtex diff`.
//!
//! A display list's glyph is a font and a code; the font's `encoding`
//! (display-list-v3 §5.1) names the glyph. pdfTeX writes no ToUnicode map
//! by default, so the text of a glyph comes from its name, as a PDF
//! viewer's text extraction would read it: the Adobe Glyph List's names
//! that TeX's fonts use (Computer Modern, Latin Modern, the EC/T1 fonts,
//! the math fonts), `uniXXXX` and `uXXXX[XX]`, and the ligatures spelt out
//! (`ffi` is three letters, so re-ligaturing is no change). A name not
//! here stays itself (`⟨name⟩`): the same name in both versions is the same
//! text, which is all the comparison needs.

/// The text of the glyph `name`; `None` for a name this table does not know.
pub fn text_of(name: &str) -> Option<String> {
    if let Some(t) = simple(name) {
        return Some(t.to_string());
    }
    let one = |c: char| Some(c.to_string());
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphanumeric() {
            return one(c);
        }
    }
    if let Some(hex) = name.strip_prefix("uni") {
        // uniXXXX, or several: uniXXXXYYYY.
        if hex.len() >= 4 && hex.len() % 4 == 0 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let mut out = String::new();
            for i in (0..hex.len()).step_by(4) {
                let v = u32::from_str_radix(&hex[i..i + 4], 16).ok()?;
                out.push(char::from_u32(v)?);
            }
            return Some(out);
        }
    }
    if let Some(hex) = name.strip_prefix('u') {
        if (4..=6).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return char::from_u32(u32::from_str_radix(hex, 16).ok()?).map(String::from);
        }
    }
    // A math extension piece or size variant: the base symbol
    // (`parenleftbig`, `summationdisplay`, `integraltext`).
    for suffix in ["Bigg", "bigg", "Big", "big", "display", "text"] {
        if let Some(base) = name.strip_suffix(suffix) {
            if let Some(t) = text_of(base) {
                return Some(t);
            }
        }
    }
    // An accented letter: `eacute`, `Zcaron`, `scedilla`.
    for (accent, mark) in ACCENTS {
        if let Some(base) = name.strip_suffix(accent) {
            let mut c = base.chars();
            if let (Some(b), None) = (c.next(), c.next()) {
                if b.is_ascii_alphabetic() {
                    return Some(format!("{b}{mark}"));
                }
            }
            if base == "dotlessi" {
                return Some(format!("i{mark}"));
            }
        }
    }
    None
}

/// Spacing accents (OT1 places them over the letter with kerns) and their
/// combining marks.
pub const ACCENTS: [(&str, char); 13] = [
    ("grave", '\u{300}'),
    ("acute", '\u{301}'),
    ("circumflex", '\u{302}'),
    ("tilde", '\u{303}'),
    ("macron", '\u{304}'),
    ("breve", '\u{306}'),
    ("dotaccent", '\u{307}'),
    ("dieresis", '\u{308}'),
    ("ring", '\u{30A}'),
    ("hungarumlaut", '\u{30B}'),
    ("caron", '\u{30C}'),
    ("cedilla", '\u{327}'),
    ("ogonek", '\u{328}'),
];

/// The combining mark of an accent glyph's name.
pub fn combining(name: &str) -> Option<char> {
    ACCENTS.iter().find(|(n, _)| *n == name).map(|(_, m)| *m)
}

fn simple(name: &str) -> Option<&'static str> {
    Some(match name {
        // Ligatures and the OT1/T1 text specials.
        "ff" => "ff",
        "fi" => "fi",
        "fl" => "fl",
        "ffi" => "ffi",
        "ffl" => "ffl",
        "dotlessi" => "ı",
        "dotlessj" => "ȷ",
        "germandbls" => "ß",
        "ae" => "æ",
        "oe" => "œ",
        "oslash" => "ø",
        "AE" => "Æ",
        "OE" => "Œ",
        "Oslash" => "Ø",
        "aring" => "å",
        "Aring" => "Å",
        "eth" => "ð",
        "Eth" => "Ð",
        "thorn" => "þ",
        "Thorn" => "Þ",
        "lslash" => "ł",
        "Lslash" => "Ł",
        "dcroat" => "đ",
        "Dcroat" => "Đ",
        "eng" => "ŋ",
        "Eng" => "Ŋ",
        "SS" => "SS",
        "IJ" => "Ĳ",
        "ij" => "ĳ",
        "suppress" => "",
        "compwordmark" => "",
        "space" => " ",
        "visiblespace" => "␣",
        // Spacing accents on their own.
        "grave" => "`",
        "acute" => "´",
        "circumflex" => "ˆ",
        "tilde" => "˜",
        "macron" => "¯",
        "breve" => "˘",
        "dotaccent" => "˙",
        "dieresis" => "¨",
        "ring" => "˚",
        "hungarumlaut" => "˝",
        "caron" => "ˇ",
        "cedilla" => "¸",
        "ogonek" => "˛",
        // Punctuation and ASCII.
        "exclam" => "!",
        "quotedbl" => "\"",
        "numbersign" => "#",
        "dollar" => "$",
        "percent" => "%",
        "ampersand" => "&",
        "quoteright" => "’",
        "quoteleft" => "‘",
        "quotesingle" => "'",
        "quotedblright" => "”",
        "quotedblleft" => "“",
        "quotedblbase" => "„",
        "quotesinglbase" => "‚",
        "guillemotleft" | "guillemetleft" => "«",
        "guillemotright" | "guillemetright" => "»",
        "guilsinglleft" => "‹",
        "guilsinglright" => "›",
        "parenleft" => "(",
        "parenright" => ")",
        "asterisk" => "*",
        "plus" => "+",
        "comma" => ",",
        "hyphen" => "-",
        "hyphenchar" => "-",
        "sfthyphen" => "-",
        "period" => ".",
        "slash" => "/",
        "zero" => "0",
        "one" => "1",
        "two" => "2",
        "three" => "3",
        "four" => "4",
        "five" => "5",
        "six" => "6",
        "seven" => "7",
        "eight" => "8",
        "nine" => "9",
        "zerooldstyle" => "0",
        "oneoldstyle" => "1",
        "twooldstyle" => "2",
        "threeoldstyle" => "3",
        "fouroldstyle" => "4",
        "fiveoldstyle" => "5",
        "sixoldstyle" => "6",
        "sevenoldstyle" => "7",
        "eightoldstyle" => "8",
        "nineoldstyle" => "9",
        "colon" => ":",
        "semicolon" => ";",
        "less" => "<",
        "equal" => "=",
        "greater" => ">",
        "question" => "?",
        "at" => "@",
        "bracketleft" => "[",
        "backslash" => "\\",
        "bracketright" => "]",
        "asciicircum" => "^",
        "underscore" => "_",
        "braceleft" => "{",
        "bar" => "|",
        "braceright" => "}",
        "asciitilde" => "~",
        "exclamdown" => "¡",
        "questiondown" => "¿",
        "endash" => "–",
        "emdash" => "—",
        "ellipsis" => "…",
        "section" => "§",
        "paragraph" => "¶",
        "dagger" => "†",
        "daggerdbl" => "‡",
        "bullet" => "•",
        "copyright" => "©",
        "registered" => "®",
        "trademark" => "™",
        "degree" => "°",
        "sterling" => "£",
        "yen" => "¥",
        "Euro" | "euro" => "€",
        "cent" => "¢",
        "perthousand" => "‰",
        "ordfeminine" => "ª",
        "ordmasculine" => "º",
        "onesuperior" => "¹",
        "twosuperior" => "²",
        "threesuperior" => "³",
        "onehalf" => "½",
        "onequarter" => "¼",
        "threequarters" => "¾",
        "brokenbar" => "¦",
        "logicalnot" => "¬",
        "plusminus" => "±",
        "minusplus" => "∓",
        "multiply" => "×",
        "divide" => "÷",
        "mu" => "μ",
        "periodcentered" => "·",
        "fraction" => "⁄",
        // Greek (cmr's capitals, cmmi's letters).
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" | "Upsilon1" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "epsilon1" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" | "theta1" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" | "pi1" => "π",
        "rho" | "rho1" => "ρ",
        "sigma" | "sigma1" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" | "phi1" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        // Math symbols (cmmi, cmsy, cmex, AMS).
        "minus" => "−",
        "asteriskmath" => "∗",
        "star" => "⋆",
        "diamondmath" => "⋄",
        "circleplus" => "⊕",
        "circleminus" => "⊖",
        "circlemultiply" => "⊗",
        "circledivide" => "⊘",
        "circledot" => "⊙",
        "circlecopyrt" => "◯",
        "openbullet" => "∘",
        "equivasymptotic" => "≍",
        "equivalence" => "≡",
        "reflexsubset" => "⊆",
        "reflexsuperset" => "⊇",
        "lessequal" => "≤",
        "greaterequal" => "≥",
        "precedesequal" => "⪯",
        "followsequal" => "⪰",
        "similar" => "∼",
        "approxequal" => "≈",
        "propersubset" => "⊂",
        "propersuperset" => "⊃",
        "lessmuch" => "≪",
        "greatermuch" => "≫",
        "precedes" => "≺",
        "follows" => "≻",
        "arrowleft" => "←",
        "arrowright" => "→",
        "arrowup" => "↑",
        "arrowdown" => "↓",
        "arrowboth" => "↔",
        "arrownortheast" => "↗",
        "arrowsoutheast" => "↘",
        "arrownorthwest" => "↖",
        "arrowsouthwest" => "↙",
        "similarequal" => "≃",
        "arrowdblleft" => "⇐",
        "arrowdblright" => "⇒",
        "arrowdblup" => "⇑",
        "arrowdbldown" => "⇓",
        "arrowdblboth" => "⇔",
        "arrowbothv" => "↕",
        "arrowdblbothv" => "⇕",
        "proportional" => "∝",
        "prime" => "′",
        "infinity" => "∞",
        "element" => "∈",
        "owner" => "∋",
        "triangle" => "△",
        "triangleinv" => "▽",
        "negationslash" => "̸",
        "mapsto" => "↦",
        "universal" => "∀",
        "existential" => "∃",
        "emptyset" => "∅",
        "Rfractur" => "ℜ",
        "Ifractur" => "ℑ",
        "latticetop" => "⊤",
        "perpendicular" => "⊥",
        "aleph" => "ℵ",
        "union" => "∪",
        "intersection" => "∩",
        "unionmulti" => "⊎",
        "logicaland" => "∧",
        "logicalor" => "∨",
        "turnstileleft" => "⊢",
        "turnstileright" => "⊣",
        "floorleft" => "⌊",
        "floorright" => "⌋",
        "ceilingleft" => "⌈",
        "ceilingright" => "⌉",
        "angbracketleft" => "⟨",
        "angbracketright" => "⟩",
        "bardbl" => "‖",
        "wreathproduct" => "≀",
        "radical" => "√",
        "coproduct" => "∐",
        "nabla" => "∇",
        "integral" => "∫",
        "contintegral" => "∮",
        "summation" => "∑",
        "product" => "∏",
        "unionsq" => "⊔",
        "intersectionsq" => "⊓",
        "subsetsqequal" => "⊑",
        "supersetsqequal" => "⊒",
        "club" => "♣",
        "diamond" => "♢",
        "heart" => "♡",
        "spade" => "♠",
        "partialdiff" => "∂",
        "weierstrass" => "℘",
        "lscript" => "ℓ",
        "flat" => "♭",
        "natural" => "♮",
        "sharp" => "♯",
        "harpoonleftup" => "↼",
        "harpoonleftdown" => "↽",
        "harpoonrightup" => "⇀",
        "harpoonrightdown" => "⇁",
        "arrowhookleft" => "↩",
        "arrowhookright" => "↪",
        "triangleright" => "▷",
        "triangleleft" => "◁",
        "notequal" => "≠",
        "lessorequalslant" => "⩽",
        "greaterorequalslant" => "⩾",
        "checkmark" => "✓",
        "square" => "□",
        "squaresolid" => "■",
        "lozenge" => "◊",
        "dotlessimath" => "ı",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_to_text() {
        assert_eq!(text_of("a").as_deref(), Some("a"));
        assert_eq!(text_of("ffi").as_deref(), Some("ffi"));
        assert_eq!(text_of("eacute").as_deref(), Some("e\u{301}"));
        assert_eq!(text_of("uni00E9").as_deref(), Some("é"));
        assert_eq!(text_of("u1D400").as_deref(), Some("𝐀"));
        assert_eq!(text_of("parenleftbig").as_deref(), Some("("));
        assert_eq!(text_of("summationdisplay").as_deref(), Some("∑"));
        assert_eq!(text_of("alpha").as_deref(), Some("α"));
        assert_eq!(text_of("bracelefttp"), None);
        assert_eq!(combining("acute"), Some('\u{301}'));
    }
}
