//! What a reference prints: TeX's own record of the numbers and pages of
//! labels, and of the marks of citations, from the document's `.aux` files.

use super::index::Index;
use crate::pack::strip::braced;
use flashtex_project_index::{Category, Symbol};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Numbers {
    /// A label's number and page, as they are printed; either can be empty.
    labels: BTreeMap<String, (String, String)>,
    cited: BTreeMap<String, Mark>,
}

/// What stands for a citation.
#[derive(Debug, Default, Clone, PartialEq)]
struct Mark {
    number: String,
    /// `Knuth 1984`, where natbib keeps it.
    who: String,
}

impl Numbers {
    /// Of the job whose files are in `out`.
    pub fn read(out: &Path, jobname: &str) -> Numbers {
        let mut n = Numbers::default();
        n.take(out, &format!("{jobname}.aux"), 0);
        n
    }

    fn take(&mut self, out: &Path, name: &str, deep: usize) {
        let Ok(t) = std::fs::read(out.join(name)) else {
            return;
        };
        for line in t.split(|b| *b == b'\n') {
            let two = |head: &[u8]| {
                let (key, at) = braced(line, line.strip_prefix(head).map(|_| head.len())?)?;
                Some((
                    String::from_utf8(key.to_vec()).ok()?,
                    braced(line, at)?.0.to_vec(),
                ))
            };
            if let Some((key, all)) = two(b"\\newlabel") {
                let mut g = groups(&all);
                let number = g.next().and_then(plain).unwrap_or_default();
                let page = g.next().and_then(plain).unwrap_or_default();
                self.labels.insert(key, (number, page));
            } else if let Some((key, all)) = two(b"\\bibcite") {
                let mark = if all.starts_with(b"{") {
                    let mut g = groups(&all);
                    let number = g.next().and_then(plain).unwrap_or_default();
                    let year = g.next().and_then(plain).unwrap_or_default();
                    let who = g.next().and_then(plain).unwrap_or_default();
                    let who = if who.is_empty() || year.is_empty() {
                        String::new()
                    } else {
                        format!("{who} {year}")
                    };
                    Mark { number, who }
                } else {
                    Mark {
                        number: plain(&all).unwrap_or_default(),
                        who: String::new(),
                    }
                };
                self.cited.insert(key, mark);
            } else if deep < 4 {
                // (`\include`d chapters have their own)
                if let Some(rest) = line.strip_prefix(b"\\@input") {
                    if let Some(f) = braced(rest, 0).and_then(|(f, _)| std::str::from_utf8(f).ok())
                    {
                        self.take(out, f, deep + 1);
                    }
                }
            }
        }
    }

    /// A label's number and page.
    pub fn label(&self, name: &str) -> Option<(&str, &str)> {
        self.labels.get(name).map(|(n, p)| (&**n, &**p))
    }

    /// What is printed for `key`; `years`: whether natbib prints names and
    /// years (`None`: who knows).
    pub fn cited(&self, key: &str, years: Option<bool>) -> Option<&str> {
        let m = self.cited.get(key)?;
        let shown = match years {
            _ if m.who.is_empty() => &m.number,
            Some(true) => &m.who,
            Some(false) => &m.number,
            None => return None,
        };
        (!shown.is_empty()).then_some(shown)
    }

    /// What the commands with a name in `file` print: the place after each,
    /// and what to show there.
    pub fn hints(&self, w: &Index, file: &str) -> Vec<(usize, String)> {
        let Some(t) = w.text(file) else {
            return Vec::new();
        };
        let years = years(w);
        let mut all: BTreeMap<usize, (String, Vec<&str>)> = BTreeMap::new();
        for sym in w.symbols(file) {
            let s: &Symbol = &sym;
            let (from, to) = (s.source.start_byte, s.source.end_byte);
            let Some((command, open)) = command(t, from) else {
                continue;
            };
            let Some(end) = t[to..]
                .find(['}', '{'])
                .filter(|n| t[to + n..].starts_with('}'))
            else {
                continue;
            };
            let shown = match s.kind.category() {
                Category::Label if command == "nameref" => None,
                Category::Label => (self.label(&s.name)).map(|(number, page)| {
                    if command == "pageref" || command == "cpageref" {
                        page
                    } else {
                        number
                    }
                }),
                Category::Citation if command != "nocite" => self.cited(&s.name, years),
                _ => None,
            };
            let Some(shown) = shown.filter(|n| !n.is_empty()) else {
                continue;
            };
            let kind = match s.kind.category() {
                Category::Citation if self.cited[&s.name].number == shown => "[",
                Category::Citation => "",
                _ if command == "eqref" => "(",
                _ => "",
            };
            let (_, list) = all
                .entry(to + end + 1)
                .or_insert_with(|| (kind.to_string(), Vec::new()));
            // (a name can be found by both its command and its use)
            if t[open..to + end].split(',').count() > list.len() {
                list.push(shown);
            }
        }
        let show = |(at, (open, list)): (usize, (String, Vec<&str>))| {
            let close = match open.as_str() {
                "[" => "]",
                "(" => ")",
                _ => "",
            };
            let between = if list.iter().any(|n| n.contains(' ')) {
                "; "
            } else {
                ", "
            };
            (at, format!("{open}{}{close}", list.join(between)))
        };
        all.into_iter().map(show).collect()
    }
}

/// Whether citations are printed as names and years, where the sources say.
pub fn years(w: &Index) -> Option<bool> {
    let mut loads = None;
    for (_, t) in w.sources() {
        for (i, _) in t.match_indices("{natbib}") {
            let line = t[..i].rfind('\n').map_or(0, |n| n + 1);
            if let Some(n) = t[line..i].find("\\usepackage") {
                let options = &t[line + n..i];
                let numbers = ["numbers", "super"].iter().any(|o| options.contains(o));
                loads = Some(!numbers);
            }
        }
        for (i, c) in t.match_indices("\\setcitestyle{") {
            let set = t[i + c.len()..].split('}').next().unwrap_or("");
            if ["numbers", "super"].iter().any(|o| set.contains(o)) {
                return Some(false);
            }
        }
    }
    loads
}

/// The command whose argument has a name at `at`, and where that argument
/// begins.
fn command(t: &str, at: usize) -> Option<(&str, usize)> {
    let open = t[..at].rfind(['{', '}'])?;
    let mut head = t[..open].trim_end();
    if !t[open..].starts_with('{') {
        return None;
    }
    while let Some(from) = match head.as_bytes().last() {
        Some(b']') => head.rfind('['),
        Some(b'}') => head.rfind('{'),
        _ => None,
    } {
        head = head[..from].trim_end();
    }
    let head = head.strip_suffix('*').unwrap_or(head);
    let n = (head.bytes().rev())
        .take_while(u8::is_ascii_alphabetic)
        .count();
    let (rest, name) = head.split_at(head.len() - n);
    (rest.ends_with('\\') && !name.is_empty()).then_some((name, open + 1))
}

/// The groups `{…}{…}` a text is made of.
fn groups(all: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let (g, next) = braced(all, at)?;
        at = next;
        Some(g)
    })
}

/// A number as it is read; `None` where a command makes it something else.
fn plain(v: &[u8]) -> Option<String> {
    let mut t = String::from_utf8(v.to_vec()).ok()?;
    for c in [
        "\\natexlab ",
        "\\natexlab",
        "\\textbf ",
        "\\textit ",
        "\\textup ",
        "\\textrm ",
        "\\mbox ",
        "\\relax ",
    ] {
        t = t.replace(c, "");
    }
    t.retain(|c| c != '{' && c != '}');
    let t = t.replace('~', " ").trim().to_string();
    (!t.contains(['\\', '$']) && t.chars().count() <= 40).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_aux_file_is_read() {
        let d = crate::WorkDir::new().unwrap();
        let write = |n: &str, t: &str| std::fs::write(d.0.join(n), t).unwrap();
        write(
            "a.aux",
            "\\relax \n\\newlabel{fig:a}{{3}{iv}{Growth {of} it}{figure.3}{}}\n\\@input{b.aux}\n\\newlabel{fig:a@cref}{{[figure][3][]3}{[1][4][]4}}\n\\newlabel{no}{{\\odd {3}}{}}\n",
        );
        write(
            "b.aux",
            "\\newlabel{eq}{{\\textup {2a}}{7}}\n\\bibcite{k}{4}\n\\bibcite{n}{{1}{1984{\\natexlab{b}}}{{Knuth}}{{Donald Knuth}}}\n\\bibcite{p}{{2}{}{{}}{{}}}\n",
        );
        let n = Numbers::read(&d.0, "a");
        assert_eq!(n.label("fig:a"), Some(("3", "iv")));
        assert_eq!(n.label("eq"), Some(("2a", "7")));
        assert_eq!(n.label("no"), Some(("", "")));
        assert_eq!(n.cited("k", None), Some("4"));
        assert_eq!(n.cited("n", Some(true)), Some("Knuth 1984b"));
        assert_eq!(n.cited("n", Some(false)), Some("1"));
        assert_eq!(n.cited("n", None), None);
        assert_eq!(n.cited("p", Some(true)), Some("2"));
        assert_eq!(Numbers::read(&d.0, "none"), Numbers::default());
    }

    #[test]
    fn the_command_around_a_name() {
        let c = |t: &str| command(t, t.find('@').unwrap()).map(|c| c.0.to_string());
        assert_eq!(c("\\cite [p. 3] {a, @").as_deref(), Some("cite"));
        assert_eq!(c("x \\crefrange*{a}{@").as_deref(), Some("crefrange"));
        assert_eq!(c("@article{@"), None);
        assert_eq!(c("a } @"), None);
    }
}
