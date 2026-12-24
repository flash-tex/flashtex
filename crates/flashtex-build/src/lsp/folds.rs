//! What an editor can fold: the preamble, sections, environments, and
//! comments of several lines.

use super::{index, text, words};

/// Lines (from 0), the last one folded too; whether they are a comment.
#[derive(Debug, PartialEq, Clone, Copy, PartialOrd, Eq, Ord)]
pub struct Fold {
    pub from: usize,
    pub to: usize,
    pub comment: bool,
}

pub fn folds(t: &str) -> Vec<Fold> {
    let mut out = Vec::new();
    let mut add = |from: usize, to: usize, comment| {
        if to > from {
            out.push(Fold { from, to, comment });
        }
    };
    let lines: Vec<&str> = t.lines().collect();
    // Environments (their `\end` stays to be seen) and comments.
    let mut open: Vec<(&str, usize)> = Vec::new();
    let mut closed: Vec<(usize, usize)> = Vec::new();
    let mut verbatim: Option<&str> = None;
    let mut said: Option<usize> = None;
    let mut class = None;
    for (n, line) in lines.iter().enumerate() {
        if verbatim.is_none() && line.trim_start().starts_with('%') {
            said.get_or_insert(n);
            continue;
        }
        if let Some(from) = said.take() {
            add(from, n - 1, true);
        }
        let line = match verbatim {
            Some(_) => line,
            None => &line[..words::comment(line).unwrap_or(line.len())],
        };
        for (i, _) in line.match_indices('\\') {
            let rest = &line[i + 1..];
            let (begins, rest) = match (rest.strip_prefix("begin{"), rest.strip_prefix("end{")) {
                (Some(r), _) => (true, r),
                (_, Some(r)) => (false, r),
                _ => {
                    if verbatim.is_none() && rest.starts_with("documentclass") {
                        class.get_or_insert(n);
                    }
                    continue;
                }
            };
            let Some((name, _)) = rest.split_once('}') else {
                continue;
            };
            match verbatim {
                Some(v) if begins || v != name => continue,
                Some(_) => verbatim = None,
                None if begins && index::is_verbatim(name) => verbatim = Some(name),
                None => {}
            }
            if begins {
                open.push((name, n));
                if let ("document", Some(c)) = (name, class.take()) {
                    add(c, n - 1, false);
                }
            } else if let Some(at) = open.iter().rposition(|(o, _)| *o == name) {
                add(open[at].1, n.saturating_sub(1), false);
                closed.push((open[at].1, n));
                open.truncate(at);
            }
        }
    }
    if let Some(from) = said {
        add(from, lines.len() - 1, true);
    }
    // Sections, without the empty lines before the next. One in an
    // environment (`appendices`) ends with it at the latest, and before one
    // that goes on after it.
    let mut parts = index::outline(t);
    while let Some(p) = parts.pop() {
        if matches!(p.kind, index::Kind::Section(_)) {
            let line = |at| text::place(t, at).0;
            let (from, mut to) = (line(p.line.0), line(p.end));
            if t[..p.end].ends_with('\n') {
                to -= 1;
            }
            for (b, e) in &closed {
                if *b < from && from < *e {
                    to = to.min(e - 1);
                }
            }
            while let Some((b, _)) = (closed.iter()).find(|(b, e)| from < *b && *b <= to && to < *e)
            {
                to = b - 1;
            }
            while to > from && lines.get(to).is_none_or(|l| l.trim().is_empty()) {
                to -= 1;
            }
            add(from, to, false);
        }
        parts.extend(p.inside);
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_environments_and_comments_fold() {
        let t = "% one
% two
\\documentclass{article}
\\usepackage{x}
\\begin{document}
\\section{A}
Text.
\\subsection{A1}
\\begin{itemize} \\item a
\\item b
\\end{itemize}

% \\begin{x}
\\section{B}
\\begin{verbatim}
% kept
\\begin{itemize}
\\end{verbatim}
\\begin{x} \\end{x}

\\end{document}
";
        let told: Vec<_> = (folds(t).iter())
            .map(|f| format!("{}-{}{}", f.from, f.to, if f.comment { "%" } else { "" }))
            .collect();
        assert_eq!(
            told,
            ["0-1%", "2-3", "4-19", "5-12", "7-12", "8-9", "13-18", "14-16"]
        );
        let t = "\\begin{document}
\\section{A}
a
\\begin{appendices}
\\section{B}
b
\\section{C}
c
\\end{appendices}
d
\\end{document}
";
        let told: Vec<_> = folds(t).iter().map(|f| (f.from, f.to)).collect();
        assert_eq!(told, [(0, 9), (1, 2), (3, 7), (4, 5), (6, 7)]);
        assert_eq!(folds(""), []);
        assert_eq!(folds("\\end{a}\n\\section{x}").len(), 0);
    }
}
