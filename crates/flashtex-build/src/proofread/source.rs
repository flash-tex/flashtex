//! What a paper's sources show without typesetting them: a word written
//! twice, notes left in, figures the text never mentions, a label in the
//! wrong place, quotation marks that print the wrong way round.
//!
//! Every rule stays silent where it cannot be sure: a list with a wrong
//! line in it is a list nobody reads.

use super::{Finding, Kind};
use crate::pack::strip::{braced, end_of, line_end, literal, Rules};
use std::collections::BTreeSet;

/// A file of the paper: its name from the project's folder, and its text.
pub struct Source {
    pub name: String,
    pub text: Vec<u8>,
}

/// Environments whose text is a formula, a drawing or a program.
const NOT_PROSE: &[&str] = &[
    "math",
    "displaymath",
    "equation",
    "align",
    "alignat",
    "flalign",
    "gather",
    "multline",
    "eqnarray",
    "dmath",
    "IEEEeqnarray",
    "tikzpicture",
    "tikzcd",
    "pgfpicture",
    "circuitikz",
    "axis",
    "picture",
    "algorithmic",
    "algorithm2e",
    "filecontents",
];

/// `src` with everything that is not text (and all after `\end{document}`)
/// made spaces, line ends kept, so that positions still hold.
/// `math`: formulas too.
pub(crate) fn mask(src: &[u8], rules: &Rules, math: bool) -> Vec<u8> {
    let mut out = src.to_vec();
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for b in &mut out[from..to] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };
    let mut i = 0;
    while i < src.len() {
        match src[i] {
            b'%' => {
                let end = line_end(src, i);
                blank(&mut out, i, end);
                i = end;
            }
            b'$' if math => {
                let two = src.get(i + 1) == Some(&b'$');
                let mut j = i + 1 + usize::from(two);
                while j < src.len() && src[j] != b'$' {
                    j += 1 + usize::from(src[j] == b'\\');
                }
                let end = (j + 1 + usize::from(two)).min(src.len());
                // (a `$` too few would hide the rest: a formula has no
                // empty line)
                if src[i..end].windows(2).any(|w| w == b"\n\n") {
                    i += 1;
                    continue;
                }
                hide(&mut out, i, end);
                i = end;
            }
            b'\\' => {
                let word = letters(src, i + 1);
                if word == 0 {
                    let close: Option<&[u8]> = match src.get(i + 1) {
                        Some(b'(') => Some(b"\\)"),
                        Some(b'[') => Some(b"\\]"),
                        _ => None,
                    };
                    let mut end = (i + 2).min(src.len());
                    if let Some(c) = close.filter(|_| math) {
                        if let Some(n) = src[end..].windows(2).position(|w| w == c) {
                            end += n + 2;
                            hide(&mut out, i, end);
                        }
                    }
                    i = end;
                    continue;
                }
                let after = i + 1 + word;
                match &src[i + 1..after] {
                    b"verb" | b"Verb" | b"lstinline" | b"mintinline" | b"SaveVerb" | b"url"
                    | b"path" | b"nolinkurl" => {
                        let end = literal(src, i + 1, after).unwrap_or(after);
                        hide(&mut out, i, end);
                        i = end;
                    }
                    b"begin" => {
                        i = after;
                        let Some((name, body)) = braced(src, after) else {
                            continue;
                        };
                        let plain = name.strip_suffix(b"*").unwrap_or(name);
                        if rules.is_verbatim(name)
                            || math && NOT_PROSE.iter().any(|n| n.as_bytes() == plain)
                        {
                            let end = end_of(src, body, name).unwrap_or(src.len());
                            hide(&mut out, after, end);
                            i = end;
                        } else {
                            i = body;
                        }
                    }
                    b"end" => {
                        i = after;
                        if let Some((b"document", e)) = braced(src, after) {
                            blank(&mut out, e, src.len());
                            return out;
                        }
                    }
                    _ => i = after,
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// Something that is not a word: spaces, but for a mark at each end, so
/// that the words around it are not neighbours.
fn hide(out: &mut [u8], from: usize, to: usize) {
    for b in &mut out[from..to] {
        if *b != b'\n' {
            *b = b' ';
        }
    }
    if from < to {
        out[from] = b'|';
        if out[to - 1] != b'\n' {
            out[to - 1] = b'|';
        }
    }
}

pub(crate) fn letters(src: &[u8], i: usize) -> usize {
    src.get(i..).map_or(0, |s| {
        s.iter()
            .take_while(|b| b.is_ascii_alphabetic() || **b == b'@')
            .count()
    })
}

/// Line numbers of positions, from 1.
struct Lines(Vec<usize>);

impl Lines {
    fn of(src: &[u8]) -> Lines {
        Lines(
            src.iter()
                .enumerate()
                .filter(|(_, b)| **b == b'\n')
                .map(|(i, _)| i)
                .collect(),
        )
    }

    fn at(&self, i: usize) -> usize {
        self.0.partition_point(|&n| n < i) + 1
    }
}

/// The start of the text in a file with a preamble.
fn body(text: &[u8]) -> usize {
    let begin = b"\\begin{document}";
    text.windows(begin.len())
        .position(|w| w == begin)
        .map_or(0, |n| n + begin.len())
}

/// Everything the sources show, by file and line.
pub fn check(files: &[Source], rules: &Rules) -> Vec<Finding> {
    let lines: Vec<Lines> = files.iter().map(|f| Lines::of(&f.text)).collect();
    let finding = |(n, spot): (usize, Spot)| Finding {
        kind: spot.kind,
        message: spot.message,
        file: Some(files[n].name.clone()),
        line: Some(lines[n].at(spot.at)),
        page: None,
    };
    spots(files, rules).into_iter().map(finding).collect()
}

/// One of them: where it is, the bytes it is about, and what it is.
pub struct Spot {
    at: usize,
    pub from: usize,
    pub to: usize,
    pub kind: Kind,
    pub message: String,
}

/// Everything the sources show, each with the number of its file.
pub fn spots(files: &[Source], rules: &Rules) -> Vec<(usize, Spot)> {
    let mut out = Vec::new();
    let masked: Vec<(Vec<u8>, Vec<u8>)> = files
        .iter()
        .map(|f| (mask(&f.text, rules, false), mask(&f.text, rules, true)))
        .collect();
    let mut used = BTreeSet::new();
    let mut quotes = true;
    // Slides are looked at, not referred to.
    let mut slides = false;
    for (text, _) in &masked {
        slides |= find(text, b"\\documentclass")
            .into_iter()
            .any(|at| braced(text, bracket(text, at + 14).1).is_some_and(|(n, _)| n == b"beamer"));
        mentions(text, &mut used);
        quotes &= !quotes_have_a_meaning(text);
    }
    for (n, (text, prose)) in masked.iter().enumerate() {
        let mut found = Vec::new();
        let start = body(text);
        floats(text, start, &used, &mut found);
        repeated(prose, start, &mut found);
        leftovers(text, prose, start, &mut found);
        if quotes {
            straight_quotes(prose, start, &mut found);
        }
        found.retain(|s| !(slides && s.kind == Kind::Unmentioned));
        found.sort_by_key(|s| s.at);
        out.extend(found.into_iter().map(|s| (n, s)));
    }
    out
}

type Found = Vec<Spot>;

/// What is about the bytes `at..to`.
fn spot(at: usize, to: usize, kind: Kind, message: String) -> Spot {
    Spot {
        at,
        from: at,
        to,
        kind,
        message,
    }
}

// ------------------------------------------------------------- words

/// Words that are right twice in a row in some language, or said twice.
const TWICE: &[&str] = &[
    "that", "had", "bla", "blah", "very", "ha", "die", "der", "das", "den", "dem", "sie", "nous",
    "vous", "que", "de",
];

/// `the the`, also over a line's end; not over a paragraph's.
fn repeated(prose: &[u8], start: usize, out: &mut Found) {
    let Ok(text) = std::str::from_utf8(prose) else {
        return;
    };
    // (where it starts, the word)
    let mut last: Option<(usize, &str)> = None;
    let mut chars = text[floor(text, start)..].char_indices().peekable();
    let base = floor(text, start);
    let mut before = ' ';
    let mut newlines = 0;
    // How many times running the last word stands there.
    let mut run = 1;
    while let Some((i, c)) = chars.next() {
        let i = i + base;
        if c == '\n' {
            newlines += 1;
            if newlines > 1 {
                last = None;
            }
        }
        if c.is_whitespace() || c == '~' {
            before = c;
            continue;
        }
        newlines = 0;
        if !c.is_alphabetic() {
            last = None;
            before = c;
            continue;
        }
        let mut end = i + c.len_utf8();
        while let Some(&(j, d)) = chars.peek() {
            if !d.is_alphanumeric() {
                break;
            }
            end = base + j + d.len_utf8();
            chars.next();
        }
        let word = &text[i..end];
        let next = text[end..].chars().next().unwrap_or(' ');
        let whole = before.is_whitespace()
            || before == '~'
            || matches!(before, '(' | '{' | '}' | '`' | '\u{201c}' | '\u{2018}');
        let whole_after = !matches!(next, '-' | '\'' | '\u{2019}' | '\\' | '_' | '^' | '=' | '@');
        let same = last.filter(|(_, w)| w.to_lowercase() == word.to_lowercase());
        run = if same.is_some() { run + 1 } else { 1 };
        // Three of them are there on purpose.
        if run == 3 && out.last().map(|f| f.at) == last.map(|l| l.0) {
            out.pop();
        }
        if let Some((from, w)) = same {
            // `Duran Duran`, `AA AA`: a name, or a pattern
            let name = w == word && word.starts_with(char::is_uppercase);
            // (`The the`, not an alphabet's `abc ABC`)
            let rest = |s: &str| s.chars().skip(1).collect::<String>();
            if run == 2
                && !name
                && rest(w) == rest(word)
                && whole_after
                && word.chars().count() > 1
                && !TWICE.contains(&word.to_lowercase().as_str())
                && !word.chars().all(|c| matches!(c, 'l' | 'r' | 'c'))
            {
                out.push(Spot {
                    at: i,
                    from,
                    to: end,
                    kind: Kind::Repeated,
                    message: format!("\u{201c}{w} {word}\u{201d}: the word is there twice"),
                });
            }
        }
        // (`\alpha alpha`: a command's name is not a word)
        last = (whole && before != '\\').then_some((i, word));
        before = 'x';
    }
}

fn floor(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Notes and filler that were to go before anyone else reads it.
fn leftovers(text: &[u8], prose: &[u8], start: usize, out: &mut Found) {
    let defines = |at: usize| {
        let from = text[..at]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |n| n + 1);
        let line = &text[from..at];
        [
            &b"\\newcommand"[..],
            b"\\renewcommand",
            b"\\providecommand",
            b"\\def",
            b"\\let",
            b"\\DeclareRobustCommand",
            b"\\NewDocumentCommand",
        ]
        .iter()
        .any(|d| line.windows(d.len()).any(|w| w == *d))
    };
    for c in [
        "todo",
        "missingfigure",
        "lipsum",
        "blindtext",
        "Blindtext",
        "kant",
        "fixme",
        "TODO",
    ] {
        let name = format!("\\{c}");
        for at in find(&text[start..], name.as_bytes()) {
            let at = at + start;
            if letters(text, at + 1) == c.len() && !defines(at) {
                let said = format!("{name} is still in the text");
                out.push(spot(at, at + name.len(), Kind::Leftover, said));
            }
        }
    }
    for w in ["TODO", "FIXME", "XXX", "TBD", "TBC"] {
        for at in find(&prose[start..], w.as_bytes()) {
            let at = at + start;
            let edge = |b: Option<&u8>| {
                b.is_none_or(|b| !b.is_ascii_alphanumeric() && *b < 128 && !b"\\@_".contains(b))
            };
            if edge(at.checked_sub(1).and_then(|n| prose.get(n)))
                && edge(prose.get(at + w.len()))
                && !defines(at)
            {
                out.push(spot(
                    at,
                    at + w.len(),
                    Kind::Leftover,
                    format!("\u{201c}{w}\u{201d} is still in the text"),
                ));
            }
        }
    }
    for w in ["???", "[citation needed]", "Lorem ipsum", "lorem ipsum"] {
        let mut end = 0;
        for at in find(&prose[start..], w.as_bytes()) {
            if at >= end && !defines(at + start) {
                out.push(spot(
                    at + start,
                    at + start + w.len(),
                    Kind::Leftover,
                    format!("\u{201c}{w}\u{201d} is still in the text"),
                ));
            }
            // (`?????` once)
            end = at
                + w.len()
                + prose[start + at + w.len()..]
                    .iter()
                    .take_while(|b| **b == b'?')
                    .count();
        }
    }
    if start > 0 {
        for at in find(&text[..start], b"\\documentclass") {
            if options(text, at + 14).iter().any(|o| o == "draft") {
                out.push(spot(
                    at,
                    bracket(text, at + 14).1,
                    Kind::Leftover,
                    "the class option draft is on: figures print as empty boxes".into(),
                ));
            }
        }
        for at in find(&text[..start], b"\\usepackage") {
            for p in ["showkeys", "showlabels"] {
                let (_, i) = bracket(text, at + 11);
                if let Some((_, end)) = braced(text, i).filter(|(n, _)| *n == p.as_bytes()) {
                    out.push(spot(
                        at,
                        end,
                        Kind::Leftover,
                        format!("the package {p} prints the labels' names in the paper"),
                    ));
                }
            }
        }
    }
}

/// `[…]` at `i` (after spaces), and where to go on.
pub(crate) fn bracket(src: &[u8], i: usize) -> (&[u8], usize) {
    let at = i + src[i..]
        .iter()
        .take_while(|b| b.is_ascii_whitespace())
        .count();
    if src.get(at) == Some(&b'[') {
        if let Some(n) = src[at..].iter().position(|&b| b == b']') {
            return (&src[at + 1..at + n], at + n + 1);
        }
    }
    (&[], i)
}

pub(crate) fn options(src: &[u8], i: usize) -> Vec<String> {
    String::from_utf8_lossy(bracket(src, i).0)
        .split(',')
        .map(|o| o.trim().to_string())
        .collect()
}

pub(crate) fn find(src: &[u8], what: &[u8]) -> Vec<usize> {
    crate::pack::strip::find_all(src, what)
}

// ------------------------------------------------------------- floats

const FLOATS: &[(&str, &str)] = &[
    ("figure", "figure"),
    ("wrapfigure", "figure"),
    ("sidewaysfigure", "figure"),
    ("SCfigure", "figure"),
    ("table", "table"),
    ("wraptable", "table"),
    ("sidewaystable", "table"),
];

/// Every name in braces or brackets that may refer to a label: what `\ref`
/// and its many relatives are given, and the user's own commands
/// (`\fig{plot}` for `fig:plot`).
fn mentions(text: &[u8], used: &mut BTreeSet<Vec<u8>>) {
    const NOT: &[&[u8]] = &[
        b"label",
        b"begin",
        b"end",
        b"input",
        b"include",
        b"subfile",
        b"includegraphics",
        b"usepackage",
        b"RequirePackage",
        b"documentclass",
        b"bibliography",
        b"addbibresource",
        b"cite",
        b"newcommand",
        b"renewcommand",
    ];
    let mut i = 0;
    while i < text.len() {
        if text[i] != b'\\' {
            i += 1;
            continue;
        }
        let n = letters(text, i + 1);
        if n == 0 {
            i += 2;
            continue;
        }
        let name = &text[i + 1..i + 1 + n];
        i += 1 + n;
        if NOT.contains(&name) {
            continue;
        }
        let mut j = i + usize::from(text.get(i) == Some(&b'*'));
        loop {
            let (o, k) = bracket(text, j);
            let inside = if k != j {
                j = k;
                o
            } else if let Some((g, k)) = braced(text, j) {
                j = k;
                g
            } else {
                break;
            };
            if inside.len() < 1000 {
                for key in inside.split(|&b| b == b',') {
                    used.insert(key.trim_ascii().to_vec());
                }
            }
        }
    }
}

fn floats(text: &[u8], start: usize, used: &BTreeSet<Vec<u8>>, out: &mut Found) {
    for at in find(&text[start..], b"\\begin{") {
        let at = at + start;
        let Some((name, body)) = braced(text, at + 6) else {
            continue;
        };
        let plain = name.strip_suffix(b"*").unwrap_or(name);
        let Some((_, what)) = FLOATS.iter().find(|(n, _)| n.as_bytes() == plain) else {
            continue;
        };
        let Some(end) = end_of(text, body, name) else {
            continue;
        };
        let inside = &text[body..end];
        let named = |c: &str| -> Vec<usize> {
            find(inside, format!("\\{c}").as_bytes())
                .into_iter()
                .filter(|&p| letters(inside, p + 1) == c.len())
                .collect()
        };
        let mut captions = named("caption");
        captions.extend(named("captionabove"));
        captions.extend(named("captionbelow"));
        captions.sort();
        let Some(&caption) = captions.first() else {
            continue; // nothing to number, nothing to mention
        };
        // (`\caption*` has no number)
        if inside.get(caption + 1 + letters(inside, caption + 1)) == Some(&b'*')
            || !named("ContinuedFloat").is_empty()
        {
            continue;
        }
        let labels: Vec<(usize, (&[u8], usize))> = named("label")
            .into_iter()
            .filter_map(|p| Some((p, braced(inside, p + 6)?)))
            .collect();
        let Some(&(first, (key, first_end))) = labels.first() else {
            out.push(spot(
                at,
                body,
                Kind::Unmentioned,
                format!("this {what} has a caption but no \\label, so the text cannot refer to it"),
            ));
            continue;
        };
        let mentioned = |key: &[u8]| {
            // (a name a macro makes: who knows)
            key.iter().any(|b| matches!(b, b'\\' | b'#'))
                || used.contains(key)
                || key
                    .iter()
                    .rposition(|&b| b == b':')
                    .is_some_and(|n| used.contains(&key[n + 1..]))
        };
        if !labels.iter().any(|(_, (k, _))| mentioned(k)) {
            out.push(spot(
                at,
                body,
                Kind::Unmentioned,
                format!(
                    "the text never refers to this {what} ({})",
                    String::from_utf8_lossy(key)
                ),
            ));
        }
        let parts = [
            "subfloat",
            "subfigure",
            "subcaption",
            "subcaptionbox",
            "captionof",
            "captionaboveof",
            "captionbelowof",
            "phantomcaption",
        ];
        let sub = find(inside, b"\\begin{sub").len()
            + parts.iter().map(|p| named(p).len()).sum::<usize>();
        if first < caption && sub == 0 {
            out.push(spot(
                body + first,
                body + first_end,
                Kind::LabelFirst,
                format!(
                    "\\label{{{}}} comes before \\caption, so \\ref gives the number of the section, not of the {what}",
                    String::from_utf8_lossy(key)
                ),
            ));
        }
    }
}

// ------------------------------------------------------------- quotes

/// `"` is a shorthand (German's `"a`), or set up as a quotation mark.
fn quotes_have_a_meaning(text: &[u8]) -> bool {
    const ENGLISH: &[&str] = &[
        "english",
        "american",
        "british",
        "UKenglish",
        "USenglish",
        "canadian",
        "australian",
        "newzealand",
    ];
    for p in ["\\usepackage", "\\documentclass", "\\PassOptionsToPackage"] {
        for at in find(text, p.as_bytes()) {
            let (_, i) = bracket(text, at + p.len());
            let babel = braced(text, i).is_some_and(|(n, _)| n == b"babel");
            let opts = options(text, at + p.len());
            let other = opts.iter().any(|o| {
                let o = o.strip_prefix("main=").unwrap_or(o);
                !o.is_empty() && !o.contains('=') && !ENGLISH.contains(&o)
            });
            if babel && other
                || opts
                    .iter()
                    .any(|o| o.contains("german") || o == "dutch" || o == "ngerman")
            {
                return true;
            }
        }
    }
    [
        "\\MakeOuterQuote",
        "\\MakeAutoQuote",
        "\\MakeInnerQuote",
        "\\setdefaultlanguage",
        "\\setmainlanguage",
        "\\babelprovide",
        "\\useshorthands",
        "\\catcode`\"",
        "\\catcode`\\\"",
        "\\usepackage{ngerman}",
        "\\usepackage{german}",
    ]
    .iter()
    .any(|c| !find(text, c.as_bytes()).is_empty())
}

/// `"word"`: TeX prints both as closing marks.
fn straight_quotes(prose: &[u8], start: usize, out: &mut Found) {
    let mut i = start;
    while i < prose.len() {
        let opens = prose[i] == b'"'
            && prose.get(i + 1).is_some_and(u8::is_ascii_alphabetic)
            && (i == 0
                || prose[i - 1].is_ascii_whitespace()
                || matches!(prose[i - 1], b'(' | b'~'));
        i += 1;
        if !opens {
            continue;
        }
        // To the closing one, in the same paragraph; not `"A9`, a number.
        let rest = &prose[i..];
        let end = rest
            .windows(2)
            .position(|w| w == b"\n\n")
            .unwrap_or(rest.len());
        let Some(n) = rest[..end].iter().position(|&b| b == b'"') else {
            continue;
        };
        if n > 1
            && rest[..n].iter().any(u8::is_ascii_lowercase)
            && !rest[n - 1].is_ascii_whitespace()
        {
            out.push(spot(
                i - 1,
                i + n + 1,
                Kind::Quote,
                "\" before a word prints as a closing quotation mark; write `` there and '' after it".into(),
            ));
            i += n + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(files: &[(&str, &str)]) -> Vec<String> {
        let files: Vec<Source> = files
            .iter()
            .map(|(n, t)| Source {
                name: n.to_string(),
                text: t.as_bytes().to_vec(),
            })
            .collect();
        let mut rules = Rules::default();
        for f in &files {
            rules.learn(&f.text);
        }
        check(&files, &rules)
            .iter()
            .map(|f| {
                format!(
                    "{}:{} {}",
                    f.file.as_deref().unwrap(),
                    f.line.unwrap(),
                    f.kind.name()
                )
            })
            .collect()
    }

    fn one(text: &str) -> Vec<String> {
        said(&[("a.tex", text)])
    }

    #[test]
    fn words_there_twice() {
        assert_eq!(
            one("See the the cat.\nOver\nthe end of\nof it"),
            ["a.tex:1 repeated-word", "a.tex:4 repeated-word"]
        );
        assert_eq!(
            one("The the cat. It is~is. Über über."),
            ["a.tex:1 repeated-word"; 3]
        );
        assert_eq!(
            one("a line with % a comment\nwith text"),
            ["a.tex:2 repeated-word"]
        );
        for fine in [
            "the end. The end, the\n\nthe",
            "New York, Duran Duran said that that had had it, the $x$ the, the \\emph{the}",
            "well-known known, known known-ness, the the's? no: they're're",
            "abc ABC \\sin sin \\verb|if if| \\begin{verbatim}\nfoo foo\n\\end{verbatim} \\(x if if y\\)",
            "\\begin{tabular}{ll ll} a a & b & b \\\\ no & no \\end{tabular}",
            "\\begin{equation*} max max \\end{equation*} \\begin{tikzpicture} draw draw \\end{tikzpicture}",
            "\\url{a a} the\\footnote{the} 10 10 %the the",
            "before\n\\end{document}\nafter after",
        ] {
            assert_eq!(one(fine), [""; 0], "{fine}");
        }
        // the preamble is not text
        assert_eq!(
            one("\\foo{bar bar}\n\\begin{document}\nno no more"),
            ["a.tex:3 repeated-word"]
        );
    }

    #[test]
    fn a_word_said_over_and_over_is_meant() {
        assert_eq!(
            one("ho ho ho, pop pop pop pop. no no"),
            ["a.tex:1 repeated-word"]
        );
        assert_eq!(one("so so. ho ho ho"), ["a.tex:1 repeated-word"]);
    }

    #[test]
    fn notes_left_in() {
        assert_eq!(
            one("\\todo{x} and TODO: y\nLorem ipsum dolor ???? \\lipsum[1]\nThe TODOs, \\todolist, a_XXX % FIXME"),
            ["a.tex:1 leftover", "a.tex:1 leftover", "a.tex:2 leftover", "a.tex:2 leftover", "a.tex:2 leftover"]
        );
        assert_eq!(one("\\newcommand{\\todo}[1]{TODO #1}\n"), [""; 0]);
        assert_eq!(
            one("\\documentclass[a4paper, draft]{article}\n\\usepackage{showkeys}\n\\begin{document}\n"),
            ["a.tex:1 leftover", "a.tex:2 leftover"]
        );
        assert_eq!(
            one("\\documentclass[final]{article}\n\\usepackage[x]{color}\n\\begin{document}\n"),
            [""; 0]
        );
    }

    #[test]
    fn floats_and_their_labels() {
        let fig = |l: &str| {
            format!("\\begin{{figure}}[t]\n\\includegraphics{{plot}}\n{l}\n\\end{{figure}}\n")
        };
        assert_eq!(
            one(&fig("\\caption{A}\\label{fig:plot}")),
            ["a.tex:1 unmentioned"]
        );
        assert_eq!(one(&fig("\\caption{A}")), ["a.tex:1 unmentioned"]);
        assert_eq!(one(&fig("nothing")), [""; 0]);
        assert_eq!(one(&fig("\\caption*{A}")), [""; 0]);
        for r in [
            "\\ref{fig:plot}",
            "\\cref{tab:x, fig:plot}",
            "\\autoref*{fig:plot}",
            "\\hyperref[fig:plot]{here}",
            "\\crefrange{fig:a}{fig:plot}",
            "\\fig{plot}",
        ] {
            assert_eq!(
                said(&[
                    ("a.tex", &fig("\\caption{A}\\label{fig:plot}")),
                    ("b.tex", r)
                ]),
                [""; 0],
                "{r}"
            );
        }
        // a comment's reference is none
        assert_eq!(
            one(&(fig("\\caption{A}\\label{fig:plot}") + "% \\ref{fig:plot}")),
            ["a.tex:1 unmentioned"]
        );
        assert_eq!(
            one(&(fig("\\label{fig:plot}\\caption{A}") + "\\ref{fig:plot}")),
            ["a.tex:3 label-before-caption"]
        );
        // inside the caption, and a part's own label
        assert_eq!(
            one(&(fig("\\caption{\\label{fig:plot} A}") + "\\ref{fig:plot}")),
            [""; 0]
        );
        assert_eq!(
            one(&(fig("\\begin{subfigure}{3cm}\\caption{A}\\label{fig:a}\\end{subfigure}\\caption{B}\\label{fig:b}") + "\\ref{fig:a}")),
            [""; 0]
        );
        let slides = "\\documentclass[t]{beamer}\\begin{document}".to_string();
        assert_eq!(one(&(slides + &fig("\\caption{A}"))), [""; 0]);
        let table = "\\begin{table*}\\caption{T}\\label{t}\\end{table*}";
        assert_eq!(one(table), ["a.tex:1 unmentioned"]);
    }

    #[test]
    fn quotation_marks() {
        assert_eq!(
            one("He said \"hello\" and (\"yes\")."),
            ["a.tex:1 quotation-mark"; 2]
        );
        for fine in [
            "``hello'' and 5\" pipes, \\\"a, \\verb|\"xy\"|, \\input{\"a b\"}, $\"xy\"$",
            "\\usepackage[ngerman]{babel} ein \"a",
            "\\usepackage[main=english,french]{babel} \"xy\"",
            "\\MakeOuterQuote{\"} \"xy\"",
            "\\foo \"A9 \"C9 \"unclosed\n\n\"",
        ] {
            assert_eq!(one(fine), [""; 0], "{fine}");
        }
        assert_eq!(
            one("\\usepackage[english]{babel} \"xy\""),
            ["a.tex:1 quotation-mark"]
        );
    }

    /// What is said of the `.tex` files under `$FLASHTEX_PROOF_CORPUS`, each
    /// by itself, for a person to judge (`--ignored --nocapture`).
    #[test]
    #[ignore]
    fn a_corpus() {
        let Some(root) = std::env::var_os("FLASHTEX_PROOF_CORPUS") else {
            return;
        };
        let mut dirs = vec![std::path::PathBuf::from(root)];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    dirs.push(p);
                } else if p.extension().is_some_and(|e| e == "tex") {
                    let text = std::fs::read(&p).unwrap_or_default();
                    let mut rules = Rules::default();
                    rules.learn(&text);
                    let name = p.display().to_string();
                    let lines: Vec<String> = String::from_utf8_lossy(&text)
                        .lines()
                        .map(String::from)
                        .collect();
                    for f in check(&[Source { name, text }], &rules) {
                        let n = f.line.unwrap();
                        println!(
                            "{} {} | {}",
                            f.kind.name(),
                            f.line(),
                            lines.get(n - 1).map_or("", |l| l.trim())
                        );
                    }
                }
            }
        }
    }

    /// Any bytes at all.
    #[test]
    fn odd_text_does_not_panic() {
        let mut seed = 7u64;
        let parts: &[&str] = &[
            "\\",
            "{",
            "}",
            "[",
            "]",
            "$",
            "%",
            "\n",
            "\"",
            "a a ",
            "\\begin{figure}",
            "\\end{figure}",
            "\\caption",
            "\\label{x}",
            "\\verb",
            "é",
            "\\[",
            "\\(",
            "\\begin{",
            "\\usepackage",
            "\\documentclass",
            "\\begin{document}",
            "\\end{document}",
            "TODO",
            "???",
            "\\ref{",
        ];
        for _ in 0..20_000 {
            let mut t = String::new();
            for _ in 0..(seed % 12) {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                t.push_str(parts[(seed >> 33) as usize % parts.len()]);
            }
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            one(&t);
        }
    }
}
