//! What the speaker of a beamer talk reads from: the `\note{…}`s of each
//! slide, from the source, as beamer leaves them out of the PDF. The Mac
//! app's `SlideNotes.swift` has the same rules (and tests).

use super::files;
use crate::lsp::{index, words};
use flashtex_display_list::json::Json;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// A frame of the source.
#[derive(Debug, PartialEq)]
pub struct Frame {
    /// Its lines (from 1).
    first: u32,
    last: u32,
    notes: Vec<String>,
}

/// How many of a page's letters come from each line of a file.
pub type Marks = HashMap<(PathBuf, u32), usize>;

/// The commands of a source: name, and where each starts and its name ends.
/// Those in comments and verbatim text are none.
fn commands(t: &str) -> Vec<(&str, Range<usize>)> {
    let (b, mut i, mut out) = (t.as_bytes(), 0, Vec::new());
    while i < b.len() {
        match b[i] {
            b'%' => i += t[i..].find('\n').unwrap_or(b.len() - i),
            b'\\' => {
                let from = i;
                i += 1;
                let long = b[i..].iter().take_while(|c| c.is_ascii_alphabetic());
                let name = &t[i..i + long.count()];
                if name.is_empty() {
                    // (the byte may begin a longer letter: no `\` or `%` is in it)
                    i += 1;
                    continue;
                }
                i += name.len();
                out.push((name, from..i));
                let env = (name == "begin").then(|| braces(t, i)).flatten();
                if let Some(env) = env.map(|r| &t[r]).filter(|e| index::is_verbatim(e)) {
                    let end = format!("\\end{{{env}}}");
                    i = t[i..].find(&end).map_or(b.len(), |n| i + n);
                } else if name == "verb" || name == "lstinline" {
                    let rest = t[i..].strip_prefix('*').unwrap_or(&t[i..]);
                    let mut c = rest.char_indices();
                    if let Some((_, d)) = c.next().filter(|d| !"{[ \n".contains(d.1)) {
                        let end = c.take_while(|c| c.1 != '\n').find(|c| c.1 == d);
                        i = b.len() - rest.len() + end.map_or(0, |e| e.0 + d.len_utf8());
                    }
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// What is between the braces that begin at `at`.
fn braces(t: &str, at: usize) -> Option<Range<usize>> {
    let b = t.as_bytes();
    if b.get(at) != Some(&b'{') {
        return None;
    }
    let (mut i, mut deep) = (at, 0);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'%' => i += t[i..].find('\n')?,
            b'{' => deep += 1,
            b'}' => {
                deep -= 1;
                if deep == 0 {
                    return Some(at + 1..i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Past the `<…>` and `[…]` at `at`, and the space before and after them.
fn past(t: &str, mut at: usize) -> usize {
    loop {
        let rest = t[at..].trim_start();
        at = t.len() - rest.len();
        let end = match rest.chars().next() {
            Some('<') => '>',
            Some('[') => ']',
            _ => return at,
        };
        match rest.find(end) {
            Some(n) => at += n + 1,
            None => return at,
        }
    }
}

/// The frames of a source, with the notes in each and after it. Those before
/// `\begin{document}` (in `\AtBeginSection`, say) are no slides of their own.
fn frames(t: &str) -> Vec<Frame> {
    let all = commands(t);
    let env = |end: usize| braces(t, end).map_or("", |r| &t[r]);
    let body = (all
        .iter()
        .find(|(n, r)| *n == "begin" && env(r.end) == "document"))
    .map_or(0, |(_, r)| r.end);
    let line = |at: usize| t[..at].matches('\n').count() as u32 + 1;
    let note = |r: &Range<usize>| {
        let at = past(t, r.end);
        let said = readable(&t[braces(t, at)?]);
        let item = t[r.end..at].contains("[item]");
        (!said.is_empty()).then(|| if item { format!("• {said}") } else { said })
    };
    let mut out: Vec<Frame> = Vec::new();
    // Where the frame being read begins, and its notes.
    let mut open: Option<(usize, Vec<String>)> = None;
    let mut next = body;
    for (name, r) in &all {
        if r.start < next {
            continue;
        }
        match *name {
            "begin" if env(r.end) == "frame" => open = Some((r.start, Vec::new())),
            "end" if env(r.end) == "frame" => {
                if let Some((from, notes)) = open.take() {
                    out.push(Frame {
                        first: line(from),
                        last: line(r.start),
                        notes,
                    });
                }
            }
            "frame" if open.is_none() => {
                let star = t[r.end..].starts_with('*') as usize;
                let Some(inner) = braces(t, past(t, r.end + star)) else {
                    continue;
                };
                let within =
                    |n: &&(&str, Range<usize>)| n.0 == "note" && inner.contains(&n.1.start);
                out.push(Frame {
                    first: line(r.start),
                    last: line(inner.end),
                    notes: all
                        .iter()
                        .filter(within)
                        .filter_map(|(_, r)| note(r))
                        .collect(),
                });
                next = inner.end;
            }
            "note" => {
                let to = match &mut open {
                    Some((_, notes)) => Some(notes),
                    None => out.last_mut().map(|f| &mut f.notes),
                };
                if let Some((to, said)) = to.zip(note(r)) {
                    to.push(said);
                }
                next = braces(t, past(t, r.end)).map_or(next, |r| r.end);
            }
            _ => {}
        }
    }
    out
}

/// The pages of each frame, as the `.nav` file beamer wrote for `job` says.
pub fn frame_pages(out: &Path, job: &str) -> Vec<Range<usize>> {
    let job = job.rsplit('/').next().unwrap_or(job);
    let nav = std::fs::read(out.join(format!("{job}.nav"))).unwrap_or_default();
    pages_said(&String::from_utf8_lossy(&nav))
}

/// `\headcommand {\beamer@framepages {3}{4}}`: pages 3 and 4 are one frame.
fn pages_said(nav: &str) -> Vec<Range<usize>> {
    let of = |l: &str| {
        let said = l.split_once("\\beamer@framepages")?.1;
        let mut n = (said.split(|c: char| !c.is_ascii_digit())).filter_map(|n| n.parse().ok());
        let (a, b): (usize, usize) = (n.next()?, n.next()?);
        (1 <= a && a <= b).then(|| a - 1..b)
    };
    nav.lines().filter_map(of).collect()
}

/// The notes of each page, from the project's files as they are now.
pub fn of_pages(marks: &[Marks], groups: &[Range<usize>], root: &Path) -> Vec<Vec<String>> {
    let mut paths: Vec<_> = marks.iter().flat_map(|m| m.keys().map(|k| &k.0)).collect();
    paths.sort();
    paths.dedup();
    let sources: Vec<_> = (paths.into_iter())
        .filter(|p| files::typed_in(p))
        .filter_map(|p| Some((p.clone(), files::text(&root.join(p))?)))
        .collect();
    notes(marks, groups, &sources)
}

/// Each page's, as `show.js` wants them.
pub fn json(notes: &[Vec<String>]) -> Json {
    Json::Arr((notes.iter()).map(|n| Json::Str(n.join("\n\n"))).collect())
}

/// The notes of each page. A page shows the frame that most of its letters
/// come from. Those of a fragile frame come from a file beamer writes: pages
/// without a frame have the ones that must be there, when the pages around
/// them leave as many frames of a file as pages. Else they have none: a guess
/// would show the wrong notes.
fn notes(
    marks: &[Marks],
    groups: &[Range<usize>],
    sources: &[(PathBuf, String)],
) -> Vec<Vec<String>> {
    let of: HashMap<&PathBuf, Vec<Frame>> = (sources.iter())
        .map(|(p, t)| (p, frames(t)))
        .filter(|f| !f.1.is_empty())
        .collect();
    let units = units(marks.len(), groups);
    let mut known: Vec<Option<(&PathBuf, usize)>> = (units.iter())
        .map(|unit| {
            let mut votes: HashMap<(&PathBuf, usize), usize> = HashMap::new();
            for ((path, line), n) in marks[unit.clone()].iter().flatten() {
                let Some((path, frames)) = of.get_key_value(path) else {
                    continue;
                };
                if let Some(k) = frames
                    .iter()
                    .position(|f| (f.first..=f.last).contains(line))
                {
                    *votes.entry((path, k)).or_default() += n;
                }
            }
            let first = |a: (&PathBuf, usize), b: (&PathBuf, usize)| b.cmp(&a);
            let most = votes
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then(first(a.0, b.0)));
            most.map(|v| v.0)
        })
        .collect();
    let mut u = 0;
    while u < units.len() {
        let end = (u..units.len())
            .find(|&e| known[e].is_some())
            .unwrap_or(units.len());
        if end == u {
            u += 1;
            continue;
        }
        let before = u.checked_sub(1).and_then(|b| known[b]);
        let after = known.get(end).copied().flatten();
        // (at either end of the talk the file's first or last frame bounds them)
        let path = before.or(after).map(|k| k.0);
        let same = before.zip(after).is_none_or(|(b, a)| b.0 == a.0);
        if let Some(path) = path.filter(|_| same) {
            let first = before.map_or(0, |b| b.1 + 1);
            let last = after.map_or(of[path].len(), |a| a.1);
            if last.checked_sub(first) == Some(end - u) && (!groups.is_empty() || end - u == 1) {
                for (k, frame) in known[u..end].iter_mut().enumerate() {
                    *frame = Some((path, first + k));
                }
            }
        }
        u = end;
    }
    let mut out = vec![Vec::new(); marks.len()];
    for (unit, frame) in units.into_iter().zip(known) {
        if let Some((path, k)) = frame {
            out[unit].fill(of[path][k].notes.clone());
        }
    }
    out
}

/// `groups` when they are all the pages in order, else each page alone.
fn units(pages: usize, groups: &[Range<usize>]) -> Vec<Range<usize>> {
    let end = groups
        .iter()
        .try_fold(0, |at, g| (g.start == at).then_some(g.end));
    if end == Some(pages) {
        return groups.to_vec();
    }
    (0..pages).map(|p| p..p + 1).collect()
}

/// A note as text to speak from: no comments, lines joined to paragraphs,
/// `\item` a bullet, and what is emphasised without the command. The rest
/// (formulas, other commands) as it is written.
fn readable(latex: &str) -> String {
    let mut joined = String::new();
    for l in latex.lines() {
        let comment = words::comment(l);
        let kept = l[..comment.unwrap_or(l.len())].trim();
        if !kept.is_empty() {
            if !joined.is_empty() && !joined.ends_with('\n') {
                joined.push(' ');
            }
            joined.push_str(kept);
        } else if comment.is_none() {
            joined.push_str("\n\n");
        }
    }
    let mut said = String::new();
    plain(&joined, &mut said);
    let mut out = String::new();
    for c in said.trim().chars() {
        let c = if c == '\t' { ' ' } else { c };
        match c {
            ' ' if out.ends_with([' ', '\n']) => {}
            '\n' if out.ends_with("\n\n") => {}
            '\n' => {
                out.truncate(out.trim_end_matches(' ').len());
                out.push('\n');
            }
            c => out.push(c),
        }
    }
    out
}

fn plain(t: &str, out: &mut String) {
    const DROPPED: [&str; 9] = [
        "emph",
        "textbf",
        "textit",
        "texttt",
        "textsc",
        "alert",
        "structure",
        "underline",
        "enquote",
    ];
    let end = |out: &mut String, with: &str| {
        out.truncate(out.trim_end().len());
        out.push_str(with);
    };
    let mut rest = t;
    while let Some(c) = rest.chars().next() {
        let Some(command) = rest.strip_prefix('\\') else {
            out.push(if c == '~' { ' ' } else { c });
            rest = &rest[c.len_utf8()..];
            continue;
        };
        let long = command.bytes().take_while(u8::is_ascii_alphabetic).count();
        let (name, after) = command.split_at(long);
        let env = braces(after, 0);
        if DROPPED.contains(&name) {
            let at = if after.starts_with('<') {
                after.find('>').map_or(0, |n| n + 1)
            } else {
                0
            };
            if let Some(inner) = braces(after, at) {
                plain(&after[inner.clone()], out);
                rest = &after[inner.end + 1..];
                continue;
            }
        }
        match (name, command.chars().next()) {
            ("begin" | "end", _)
                if env.as_ref().is_some_and(|e| {
                    ["itemize", "enumerate", "description"].contains(&&after[e.clone()])
                }) =>
            {
                out.push('\n');
                rest = &after[env.map_or(0, |e| e.end + 1)..];
                if rest.starts_with('[') {
                    rest = &rest[rest.find(']').map_or(0, |n| n + 1)..];
                }
            }
            ("item", _) => {
                end(out, "\n• ");
                rest = &after[past(after, 0)..];
            }
            ("par" | "medskip" | "bigskip" | "smallskip", _) => {
                end(out, "\n\n");
                rest = after.trim_start();
            }
            ("", Some('\\')) => {
                end(out, "\n");
                rest = &command[1..];
                if rest.starts_with('[') {
                    rest = &rest[rest.find(']').map_or(0, |n| n + 1)..];
                }
                rest = rest.trim_start();
            }
            ("", Some(c)) => {
                if !"%&#_$".contains(c) {
                    out.push('\\');
                }
                out.push(c);
                rest = &command[c.len_utf8()..];
            }
            _ => {
                out.push('\\');
                out.push_str(name);
                rest = after;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECK: &str = r"\documentclass{beamer}
\AtBeginSection[]{\begin{frame}{Outline}\tableofcontents\end{frame}}
\begin{document}
\frame{\titlepage\note{Say hello.}}
\section{One}
\begin{frame}{A}
  \begin{itemize}
    \item<1-> x \note[item]{First}
    \item<2-> y \note<2>[item]{Second}
  \end{itemize}
\end{frame}
\note{After \emph{A}.}
\begin{frame}[fragile]{V}
  \verb|\note{no}| \pause b
  % \note{commented out}
  \note{Run the demo.}
\end{frame}
\begin{frame}{Last}
\end{frame}
\end{document}
";

    #[test]
    fn frames_have_their_notes() {
        let f = frames(DECK);
        let notes: Vec<_> = f.iter().map(|f| f.notes.join("|")).collect();
        assert_eq!(
            notes,
            [
                "Say hello.",
                "• First|• Second|After A.",
                "Run the demo.",
                ""
            ]
        );
        let lines: Vec<_> = f.iter().map(|f| (f.first, f.last)).collect();
        assert_eq!(lines, [(4, 4), (6, 11), (13, 17), (18, 19)]);
        let one = |t| frames(t).into_iter().map(|f| f.notes).collect::<Vec<_>>();
        assert_eq!(
            one(r"\begin{frame}\note{in a chapter}\end{frame}"),
            [["in a chapter"]]
        );
        assert_eq!(
            one(r"\begin{frame}\begin{verbatim}\note{x}\end{verbatim}\end{frame}"),
            [[""; 0]]
        );
        assert_eq!(one(r"\frame*<1>[t]{\note{é \\ b}}"), [["é\nb"]]);
        for none in [
            r"\note{no frame}",
            r"\begin{frame}\note{open",
            r"\frame{",
            r"\é\",
            r"\verb",
            r"\note<1",
        ] {
            assert!(one(none).is_empty(), "{none}");
        }
    }

    #[test]
    fn beamer_says_the_pages_of_a_frame() {
        let nav = "\\headcommand {\\slideentry {0}{0}{1}{1/1}{}{0}}\n\\headcommand {\\beamer@framepages {1}{1}}\r\n\\headcommand {\\beamer@framepages {2}{4}}\n\\headcommand {\\beamer@sectionpages {1}{4}}\n";
        assert_eq!(pages_said(nav), [0..1, 1..4]);
        assert!(pages_said("\\headcommand {\\beamer@framepages {4}{2}}").is_empty());
    }

    #[test]
    fn each_page_has_its_frames_notes() {
        let mark = |file: &str, line, n| ((PathBuf::from(file), line), n);
        let one = |line| Marks::from([mark("main.tex", line, 10)]);
        let deck = [(PathBuf::from("main.tex"), DECK.to_string())];
        let vrb = Marks::from([mark("main.vrb", 1, 30), mark("main.tex", 5, 3)]);
        let marks = [one(4), one(5), one(11), one(11), vrb.clone(), vrb, one(19)];
        let groups = [0..1, 1..2, 2..4, 4..6, 6..7];
        let of = |m: &[Marks], g: &[Range<usize>]| -> Vec<String> {
            notes(m, g, &deck).iter().map(|n| n.join("|")).collect()
        };
        let a = "• First|• Second|After A.";
        // The outline is no frame of the source; the fragile one is that
        // between its neighbours.
        assert_eq!(
            of(&marks, &groups),
            ["Say hello.", "", a, a, "Run the demo.", "Run the demo.", ""]
        );
        // Two pages may be a frame or two: none is guessed.
        assert_eq!(of(&marks, &[]), ["Say hello.", "", a, a, "", "", ""]);
        // Those of an older run are not of these pages.
        assert_eq!(units(7, &[0..1, 1..5]).len(), 7);
        // The title is on every slide, in its foot.
        let most = Marks::from([mark("main.tex", 11, 40), mark("main.tex", 4, 12)]);
        assert_eq!(of(&[most], &[]), [a]);
        assert_eq!(notes(&[Marks::new()], &[], &[]), [[""; 0]]);
    }

    #[test]
    fn a_note_is_read_as_text() {
        for (latex, said) in [
            (
                "One\n  two % aside\n three.\n\nNext.",
                "One two three.\n\nNext.",
            ),
            (
                "\\begin{itemize}\n\\item a\n\\item[b)] c\n\\end{itemize}",
                "• a\n• c",
            ),
            (
                r"50\% of~\textbf{all \emph{those}} $x^2$\\ then \cite{k}",
                "50% of all those $x^2$\nthen \\cite{k}",
            ),
            ("a\n%\nb", "a b"),
            (r"\itemize \alert<2>{now} \emph", r"\itemize now \emph"),
            (r"one\par two\\[1ex]three", "one\n\ntwo\nthree"),
            ("  % nothing", ""),
        ] {
            assert_eq!(readable(latex), said, "{latex}");
        }
    }
}
