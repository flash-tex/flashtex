//! Which TeX Live package has a file (`packages.txt`, which
//! `scripts/tex-packages.py` writes and describes).

const TABLE: &str = include_str!("packages.txt");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Package {
    pub name: &'static str,
    /// The collection it is in, without `collection-`: `latexextra`.
    pub collection: &'static str,
    /// Debian's and Ubuntu's package that has it.
    pub debian: Option<&'static str>,
}

/// The package that has the file of this name, without its folder. Of a
/// font's metrics, which are too many to be all listed: the one whose fonts'
/// names are around it.
pub fn owner(file: &str) -> Option<Package> {
    let file = file.rsplit('/').next()?;
    if let Some(font) = file.strip_suffix(".tfm") {
        let mut last = None;
        for l in TABLE.lines().filter_map(|l| l.strip_prefix('~')) {
            let (from, package) = l.split_once(' ')?;
            if from > font {
                break;
            }
            last = Some((from, package));
        }
        let (from, package) = last?;
        // (a font of nobody's is between two others, too)
        let same = from.bytes().zip(font.bytes()).take_while(|(a, b)| a == b);
        return named(package).filter(|_| same.count() >= 3);
    }
    // (the picture that stands for one, asked for without its extension)
    if file == "example-image" || file.starts_with("example-image-") {
        return named("mwe");
    }
    let (stem, kind) = file.split_once('.').filter(|(s, _)| !s.is_empty())?;
    let of = |name: &str| {
        let line = format!("\n{name} ");
        let l = &TABLE[TABLE.find(&line)? + 1..];
        l.lines().next()
    };
    // `.sty` in the line of its own package, else its name in another's.
    let own = of(stem).filter(|l| {
        l.split(' ')
            .skip(2)
            .any(|f| f.strip_prefix('.') == Some(kind))
    });
    let line = own.or_else(|| {
        let after = |b: Option<u8>| matches!(b, Some(b' ' | b'\n'));
        let at = (TABLE.match_indices(file)).map(|(at, _)| at).find(|&at| {
            TABLE.as_bytes()[..at].last() == Some(&b' ')
                && after(TABLE.as_bytes().get(at + file.len()).copied())
        })?;
        let from = TABLE[..at].rfind('\n')? + 1;
        TABLE[from..].lines().next()
    })?;
    named(line.split(' ').next()?)
}

fn named(name: &str) -> Option<Package> {
    let line = format!("\n{name} ");
    let l = TABLE[TABLE.find(&line)? + 1..].lines().next()?;
    let mut words = l.split(' ');
    let name = words.next()?;
    let (at, elsewhere) = match words.next()?.split_once('=') {
        Some((at, d)) => (at, Some(d)),
        None => (l.split(' ').nth(1)?, None),
    };
    let collection = TABLE.lines().nth(at.parse().ok()?)?.strip_prefix('@')?;
    let (collection, debian) = collection.split_once(' ')?;
    Some(Package {
        name,
        collection,
        debian: elsewhere.or(Some(debian)).filter(|d| *d != "-"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_has_a_file() {
        for (file, package, collection, debian) in [
            ("siunitx.sty", "siunitx", "mathscience", "texlive-science"),
            ("tikz.sty", "pgf", "pictures", "texlive-pictures"),
            (
                "tikzlibrarycd.code.tex",
                "tikz-cd",
                "pictures",
                "texlive-pictures",
            ),
            (
                "beamer.cls",
                "beamer",
                "latexrecommended",
                "texlive-latex-recommended",
            ),
            (
                "beamerthememetropolis.sty",
                "beamertheme-metropolis",
                "latexextra",
                "texlive-latex-extra",
            ),
            (
                "IEEEtran.bst",
                "ieeetran",
                "publishers",
                "texlive-publishers",
            ),
            ("lmodern.sty", "lm", "fontsrecommended", "lmodern"),
            (
                "apa.bbx",
                "biblatex-apa",
                "bibtexextra",
                "texlive-bibtex-extra",
            ),
            (
                "french.ldf",
                "babel-french",
                "langfrench",
                "texlive-lang-french",
            ),
            (
                "example-image-a",
                "mwe",
                "latexextra",
                "texlive-latex-extra",
            ),
            ("cmr10.tfm", "cm", "basic", "texlive-base"),
            (
                "ptmr8t.tfm",
                "times",
                "fontsrecommended",
                "texlive-fonts-recommended",
            ),
        ] {
            let p = owner(file).unwrap_or_else(|| panic!("{file}"));
            assert_eq!(p.name, package, "{file}");
            assert_eq!(p.collection, collection, "{file}");
            assert_eq!(p.debian, Some(debian), "{file}");
        }
        for none in [
            "my-own-macros.sty",
            "sty",
            ".sty",
            "",
            "zzzz.tfm",
            "31.sty",
            "nosuch",
        ] {
            assert_eq!(owner(none), None, "{none}");
        }
    }

    /// Every line can be read, and its files lead back to it.
    #[test]
    fn the_table_is_whole() {
        let mut files = 0;
        for l in TABLE.lines().filter(|l| !l.starts_with(['@', '~'])) {
            let mut words = l.split(' ');
            let name = words.next().unwrap();
            assert_eq!(named(name).map(|p| p.name), Some(name));
            for f in words.skip(1) {
                files += 1;
                if files % 50 == 0 {
                    let f = match f.strip_prefix('.') {
                        Some(kind) => format!("{name}.{kind}"),
                        None => f.to_string(),
                    };
                    assert_eq!(owner(&f).map(|p| p.name), Some(name), "{f}");
                }
            }
        }
        assert!(files > 15_000, "{files}");
        for l in TABLE.lines().filter_map(|l| l.strip_prefix('~')) {
            assert!(named(l.split_once(' ').unwrap().1).is_some(), "{l}");
        }
    }
}
