//! A LaTeX source without its comments, for a source that will be public.
//!
//! What TeX reads must not change: a comment after text keeps its `%` (it
//! also hides the end of the line), and a line that is only a comment goes
//! whole. A `%` that is not a comment stays: `\%`, and those in verbatim
//! text and URLs. The result is typeset and compared with the original
//! (`super`), so a document that gives `%` another meaning in a way not
//! known here is refused, not changed.

/// Environments whose text is taken as it stands.
const VERBATIM: &[&str] = &[
    "verbatim",
    "Verbatim",
    "BVerbatim",
    "LVerbatim",
    "SaveVerbatim",
    "VerbatimOut",
    "alltt",
    "lstlisting",
    "minted",
    "tcblisting",
    "filecontents",
    "luacode",
    "asy",
    "comment",
];

/// Commands that make another such environment, named by the first braces.
const MAKES_VERBATIM: &[&str] = &[
    "\\lstnewenvironment",
    "\\DefineVerbatimEnvironment",
    "\\newtcblisting",
    "\\DeclareTCBListing",
    "\\NewTCBListing",
    "\\newminted",
    "\\newverbatim",
];

/// What an environment's beginning has when it is made of such another.
const STARTS_VERBATIM: &[&str] = &[
    "\\verbatim",
    "\\Verbatim",
    "\\alltt",
    "\\lstlisting",
    "\\minted",
    "\\comment",
    "\\obeylines",
];

/// What the document's files say together about `%`.
#[derive(Default, Debug)]
pub struct Rules {
    verbatim: Vec<Vec<u8>>,
    /// `\begin{comment}` … `\end{comment}` is the comment (or verbatim)
    /// package's: its text is never typeset.
    pub comment_env: bool,
}

impl Rules {
    /// Notes what `src`, one of the document's files, defines.
    pub fn learn(&mut self, src: &[u8]) {
        // `\newenvironment{code}{\verbatim}{\endverbatim}`
        for at in find_all(src, b"newenvironment") {
            let Some((name, mut i)) = braced(src, at + "newenvironment".len()) else {
                continue;
            };
            while src.get(i) == Some(&b'[') {
                i = (src[i..].iter().position(|&b| b == b']')).map_or(src.len(), |n| i + n + 1);
            }
            let starts = braced(src, i).map_or(&b""[..], |(b, _)| b);
            if (STARTS_VERBATIM.iter()).any(|c| !find_all(starts, c.as_bytes()).is_empty()) {
                self.verbatim.push(name.to_vec());
            }
        }
        for c in MAKES_VERBATIM {
            for at in find_all(src, c.as_bytes()) {
                let mut i = at + c.len();
                if src.get(i) == Some(&b'[') {
                    i = src[i..]
                        .iter()
                        .position(|&b| b == b']')
                        .map_or(i, |n| i + n + 1);
                }
                if let Some((name, _)) = braced(src, i) {
                    self.verbatim.push(name.to_vec());
                    // `\newminted{python}{…}` makes `pythoncode`
                    if *c == "\\newminted" {
                        self.verbatim.push([name, b"code"].concat());
                    }
                }
            }
        }
    }

    /// Whether `src` gives `%` another meaning.
    pub(crate) fn changes_percent(src: &[u8]) -> bool {
        [
            "\\catcode`\\%",
            "\\catcode`%",
            "\\catcode37",
            "\\@makeother\\%",
            "\\MakePercentComment",
        ]
        .iter()
        .any(|c| !find_all(src, c.as_bytes()).is_empty())
    }

    pub(crate) fn is_verbatim(&self, name: &[u8]) -> bool {
        let plain = name.strip_suffix(b"*").unwrap_or(name);
        VERBATIM.iter().any(|v| v.as_bytes() == plain)
            || self.verbatim.iter().any(|v| v == name || v == plain)
    }
}

/// A file without its comments, and how many went; None: the file changes
/// what `%` means, and is left alone.
pub fn strip(src: &[u8], rules: &Rules) -> Option<(Vec<u8>, usize)> {
    if Rules::changes_percent(src) {
        return None;
    }
    let mut out = Vec::with_capacity(src.len());
    let (mut i, mut line, mut removed) = (0, 0, 0);
    while i < src.len() {
        match src[i] {
            b'\n' => {
                out.push(b'\n');
                line = out.len();
                i += 1;
            }
            b'%' => {
                let end = line_end(src, i);
                let text = &src[i + 1..end];
                if is_magic(text) {
                    out.extend(&src[i..end]);
                    i = end;
                    continue;
                }
                let said = text.iter().any(|b| !b.is_ascii_whitespace() && *b != b'%');
                removed += usize::from(said);
                if blank(&out[line..]) {
                    out.truncate(line);
                    i = after_line(src, end);
                } else {
                    out.push(b'%');
                    i = end;
                }
            }
            b'\\' => {
                let word = src[i + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_alphabetic() || **b == b'@')
                    .count();
                if word == 0 {
                    // `\%`, `\\`; a backslash that ends the line alone
                    let n = if src.get(i + 1).is_none_or(|&b| b == b'\n') {
                        1
                    } else {
                        2
                    };
                    out.extend(&src[i..i + n]);
                    i += n;
                    continue;
                }
                let after = i + 1 + word;
                let mut end = after;
                match &src[i + 1..after] {
                    b"verb" | b"Verb" | b"lstinline" | b"mintinline" | b"SaveVerb" | b"url"
                    | b"path" | b"nolinkurl" | b"href" => {
                        end = literal(src, i + 1, after).unwrap_or(after);
                    }
                    b"begin" => {
                        if let Some((name, body)) = braced(src, after) {
                            if name == b"comment" && rules.comment_env && blank(&out[line..]) {
                                if let Some(e) = end_of(src, body, name) {
                                    out.truncate(line);
                                    removed += 1;
                                    i = after_line(src, line_end(src, e));
                                    continue;
                                }
                            }
                            if rules.is_verbatim(name) {
                                end = end_of(src, body, name).unwrap_or(src.len());
                            }
                        }
                    }
                    b"end" => {
                        if let Some((b"document", e)) = braced(src, after) {
                            // TeX reads nothing after this line
                            out.extend(&src[i..e]);
                            out.push(b'\n');
                            removed += usize::from(!blank(&src[e..]));
                            return Some((out, removed));
                        }
                    }
                    _ => {}
                }
                let piece = &src[i..end];
                if let Some(n) = piece.iter().rposition(|&b| b == b'\n') {
                    line = out.len() + n + 1;
                }
                out.extend(piece);
                i = end;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Some((out, removed))
}

/// `%&format`, `% !TEX program = …`, `% !BIB …`: read by programs.
fn is_magic(text: &[u8]) -> bool {
    let t = text.trim_ascii_start();
    text.starts_with(b"&")
        || t.get(..4)
            .is_some_and(|w| w.eq_ignore_ascii_case(b"!TEX") || w.eq_ignore_ascii_case(b"!BIB"))
}

/// Past the text `\verb`, `\url` and their like take as it stands; `name`
/// is where the command's name starts, `at` its end.
pub(crate) fn literal(src: &[u8], name: usize, at: usize) -> Option<usize> {
    let mut i = at;
    let spaces = |i: usize| i + src[i..].iter().take_while(|b| **b == b' ').count();
    if src.get(i) == Some(&b'*') {
        i += 1;
    }
    let word = &src[name..at];
    if !matches!(word, b"verb") {
        i = spaces(i);
        if src.get(i) == Some(&b'[') {
            i = spaces(i + 1 + src[i..].iter().position(|&b| b == b']')?);
        }
    }
    // the language, or the name it is saved under
    if matches!(word, b"mintinline" | b"SaveVerb") {
        i = spaces(braced(src, i)?.1);
    }
    let open = *src.get(i)?;
    if open == b'{' && !matches!(word, b"verb") {
        return Some(braced(src, i)?.1);
    }
    if open.is_ascii_alphanumeric() || open.is_ascii_whitespace() {
        return None;
    }
    let line = &src[i + 1..line_end(src, i)];
    Some(i + 2 + line.iter().position(|&b| b == open)?)
}

/// The group at `i` (after spaces): what is in it, and where it ends.
pub(crate) fn braced(src: &[u8], i: usize) -> Option<(&[u8], usize)> {
    let i = i + src.get(i..)?.iter().take_while(|b| **b == b' ').count();
    if src.get(i) != Some(&b'{') {
        return None;
    }
    let mut depth = 0;
    let mut j = i;
    while j < src.len() {
        match src[j] {
            b'\\' => j += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&src[i + 1..j], j + 1));
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// Past `\end{name}`, from `at` on.
pub(crate) fn end_of(src: &[u8], at: usize, name: &[u8]) -> Option<usize> {
    let close = [b"\\end{", name, b"}"].concat();
    let n = src[at..].windows(close.len()).position(|w| w == close)?;
    Some(at + n + close.len())
}

/// Where the line at `i` ends, before its `\n` or `\r\n`.
pub(crate) fn line_end(src: &[u8], i: usize) -> usize {
    let n = src[i..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(src.len(), |n| i + n);
    if n > i && n < src.len() && src[n - 1] == b'\r' {
        n - 1
    } else {
        n
    }
}

/// Past the line end at `end`.
fn after_line(src: &[u8], end: usize) -> usize {
    match src.get(end) {
        Some(b'\r') => end + 2,
        Some(_) => end + 1,
        None => end,
    }
}

fn blank(b: &[u8]) -> bool {
    b.iter().all(u8::is_ascii_whitespace)
}

pub(crate) fn find_all(src: &[u8], what: &[u8]) -> Vec<usize> {
    if src.len() < what.len() {
        return vec![];
    }
    (0..=src.len() - what.len())
        .filter(|&i| src[i] == what[0] && src[i..].starts_with(what))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gives(src: &str, want: &str, removed: usize) {
        let mut rules = Rules {
            comment_env: true,
            ..Rules::default()
        };
        rules.learn(src.as_bytes());
        let (out, n) = strip(src.as_bytes(), &rules).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), want, "{src:?}");
        assert_eq!(n, removed, "{src:?}");
    }

    #[test]
    fn a_comments_text_goes_and_its_percent_stays_after_text() {
        gives("a% secret\nb\n", "a%\nb\n", 1);
        gives("a %\nb", "a %\nb", 0);
        gives("a\n  % secret\nb\n", "a\nb\n", 1);
        gives("a\r\n% x\r\nb% y\r\nc", "a\r\nb%\r\nc", 2);
        gives("% x\n%%%%%\n\nb % last", "\nb %", 2);
        gives("100\\% of \\\\% x\n", "100\\% of \\\\%\n", 1);
        gives("a\\\n% x\nb", "a\\\nb", 1);
    }

    #[test]
    fn a_percent_that_is_not_a_comment_stays() {
        for same in [
            "%&pdflatex\n% !TEX program = xelatex\n%!BIB program = biber\nx\n",
            "\\url{http://a.b/c%20d} \\href[pdfnewwindow]{x%y}{z}\n",
            "\\verb|a%b| \\verb*+%+ \\lstinline[language=C]{%d {%}} \\path|%|\n",
            "\\mintinline{c}{\"%d\"} \\Verb{%}\n",
            "\\begin{verbatim}\n% kept\n\\end{verbatim}\n",
            "\\begin{lstlisting}[language=C]\nprintf(\"%d\");\n% k\n\\end{lstlisting}\n",
            "\\begin{filecontents*}{a.bib}\n% k\n\\end{filecontents*}\n",
            "\\lstnewenvironment{code}{}{}\n\\begin{code}\n% k\n\\end{code}\n",
            "\\newminted{python}{}\n\\begin{pythoncode}\n% k\n\\end{pythoncode}\n",
        ] {
            gives(same, same, 0);
        }
        // the line a verbatim text ends on, and the next, are read again
        gives("\\verb|%|% x\n  % y\nz", "\\verb|%|%\nz", 2);
        gives(
            "\\begin{verbatim}\n%\n\\end{verbatim} % x\n",
            "\\begin{verbatim}\n%\n\\end{verbatim} %\n",
            1,
        );
        // no closing delimiter on the line: not verbatim
        gives("\\let\\verb\\x% y\n", "\\let\\verb\\x%\n", 1);
    }

    #[test]
    fn text_that_is_never_typeset_goes_too() {
        gives(
            "a\n\\begin{comment}\nsecret\n\\end{comment}\nb\n",
            "a\nb\n",
            1,
        );
        gives("a\\end{document} x\nnotes\n", "a\\end{document}\n", 1);
        gives("a\\end{document}\n\n", "a\\end{document}\n", 0);
        // someone else's `comment` environment is typeset
        let own = "\\begin{comment}\na % b\n\\end{comment}\n";
        let (out, _) = strip(own.as_bytes(), &Rules::default()).unwrap();
        assert_eq!(out, own.as_bytes());
    }

    #[test]
    fn a_file_that_changes_the_percent_is_left_alone() {
        assert!(strip(b"{\\catcode`\\%=12 \\gdef\\pc{%}}", &Rules::default()).is_none());
        let latin1 = b"caf\xe9 % \xe9t\xe9\n";
        assert_eq!(
            strip(latin1, &Rules::default()).unwrap(),
            (b"caf\xe9 %\n".to_vec(), 1)
        );
    }
}
