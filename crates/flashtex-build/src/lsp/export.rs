//! `flashtex.export`: the paper as it is in the editor as a file to give
//! away, by the commands that make one (`web`, `accessible`, `pack`, and
//! `diff` for one that shows what changed). Each is run by itself, as from a terminal, so that it can be stopped and the typing goes
//! on meanwhile.

use super::rpc::Out;
use super::{lock, text};
use crate::{Opts, WorkDir};
use flashtex_display_list::json::{obj, s, Json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

/// What can be asked for, by its name in the request.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Web,
    Pages,
    Epub,
    Accessible,
    /// What changed since another version, marked.
    Compare,
    /// The source, to submit.
    Pack,
}

impl Kind {
    pub fn named(name: &str) -> Option<Kind> {
        Some(match name {
            "web" => Kind::Web,
            "pages" => Kind::Pages,
            "epub" => Kind::Epub,
            "accessible" => Kind::Accessible,
            "compare" => Kind::Compare,
            "pack" => Kind::Pack,
            _ => return None,
        })
    }

    /// Next to the main file, as the command itself names it.
    fn target(self, main: &Path) -> PathBuf {
        let named = |what: &str| {
            let job = main.file_stem().unwrap_or_default().to_string_lossy();
            main.with_file_name(format!("{job}-{what}.pdf"))
        };
        match self {
            Kind::Web | Kind::Pages => main.with_extension("html"),
            Kind::Epub => main.with_extension("epub"),
            Kind::Accessible => named("accessible"),
            Kind::Compare => named("diff"),
            Kind::Pack => main.with_extension("zip"),
        }
    }

    fn arguments(self, main: &Path) -> Vec<PathBuf> {
        let said: &[&str] = match self {
            Kind::Web => &["web", "--reflow", "--progress"],
            Kind::Pages => &["web", "--progress"],
            // (only its name asks for one)
            Kind::Epub => &["web", "--progress", "-o"],
            Kind::Accessible => &["accessible", "--json", "--progress"],
            Kind::Compare => &["diff", "--json", "--progress"],
            Kind::Pack => &["pack", "--json", "--progress"],
        };
        let mut a: Vec<PathBuf> = said.iter().map(PathBuf::from).collect();
        if self == Kind::Epub {
            a.push(self.target(main));
        }
        a
    }
}

struct Run {
    child: Child,
    stopped: bool,
}

/// The exports that run, by the request each answers.
#[derive(Clone, Default)]
pub struct Exports(Arc<Mutex<BTreeMap<String, Run>>>);

/// Another version of the paper.
pub enum Since {
    /// One of Git's: a commit, a tag, a branch.
    Revision(String),
    /// A main file, or the folder of one.
    File(PathBuf),
}

/// One to be made.
pub struct Asked<'a> {
    pub id: Json,
    pub kind: Kind,
    pub main: &'a Path,
    /// The open files of the paper that are not saved, by their names from
    /// the main file's folder.
    pub unsaved: Vec<(String, String)>,
    /// So many first rows of each table are its headings (`accessible`).
    pub header_rows: u8,
    /// The version it is compared with (`compare`).
    pub since: Since,
    /// Without the comments in the source (`pack`).
    pub strip_comments: bool,
    /// Shows the person how it ended; else only the answer says so.
    pub tell: bool,
}

impl Exports {
    /// Begins one; the request is answered when it ends.
    pub fn begin(&self, a: Asked, o: &Opts, out: &Out) -> Result<(), String> {
        let folder = WorkDir::new()?;
        let mut run = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        run.args(a.kind.arguments(a.main));
        if a.kind == Kind::Accessible && a.header_rows > 0 {
            run.arg("--header-rows").arg(a.header_rows.to_string());
        }
        match &a.since {
            _ if a.kind != Kind::Compare => {}
            Since::Revision(r) => drop(run.arg("--git").arg(r)),
            Since::File(f) => drop(run.arg(f)),
        }
        if a.kind == Kind::Pack && a.strip_comments {
            run.arg("--strip-comments");
        }
        if !a.unsaved.is_empty() {
            run.arg("--overlay").arg(overlay(&folder.0, &a.unsaved)?);
        }
        if let Some(m) = &o.mode {
            run.arg("--mode").arg(m);
        }
        if let Some(h) = &o.host {
            run.arg("--host").arg(h);
        }
        if !o.tools {
            run.arg("--no-tools");
        }
        // (absolute: never read as an option)
        run.arg(a.main);
        let run = (run.stdin(Stdio::null()))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = run.spawn().map_err(|e| e.to_string())?;
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let key = a.id.to_string();
        let stopped = false;
        lock(&self.0).insert(key.clone(), Run { child, stopped });
        let (all, out) = (self.0.clone(), out.clone());
        let (id, tell, file, kind) = (a.id, a.tell, a.kind.target(a.main), a.kind);
        let root = file.parent().unwrap_or(&file).to_path_buf();
        std::thread::spawn(move || {
            let _folder = folder;
            let news = std::thread::spawn(move || whole(stderr));
            let list = whole(stdout);
            let news = news.join().unwrap_or_default();
            let Some(mut run) = lock(&all).remove(&key) else {
                return;
            };
            let status = run.child.wait().ok().and_then(|s| s.code());
            if run.stopped {
                return out.refuse(&id, -32800, "stopped");
            }
            let ended = match kind {
                Kind::Pack => packed(&list, &news).map(|left| (Vec::new(), left)),
                Kind::Compare => told(&news).map(|said| (said, changes(&list, &root))),
                _ => told(&news).map(|said| (said, left_to_do(&list, &root))),
            };
            match ended {
                Ok((said, left)) => {
                    if tell {
                        let (level, text) = shown(kind, &file, &said, &left);
                        out.say(level, &text);
                    }
                    let key = if kind == Kind::Compare {
                        "changes"
                    } else {
                        "left"
                    };
                    let list = |l: Vec<String>| Json::Arr(l.into_iter().map(s).collect());
                    let of = obj([
                        ("uri", s(text::uri(&file))),
                        ("said", list(said)),
                        (key, Json::Arr(left.into_iter().map(|l| l.1).collect())),
                    ]);
                    out.answer(&id, of);
                }
                Err(why) => {
                    let why = match why.is_empty() {
                        true => format!("flashtex ended with {}", status.unwrap_or(-1)),
                        false => why,
                    };
                    if tell {
                        out.say(1, &format!("FlashTeX: {why}"));
                    }
                    out.refuse(&id, -32803, &why);
                }
            }
        });
        Ok(())
    }

    /// Stops the one that answers `id`, if it runs.
    pub fn stop(&self, id: &Json) {
        if let Some(run) = lock(&self.0).get_mut(&id.to_string()) {
            end(run);
        }
    }

    pub fn stop_all(&self) {
        lock(&self.0).values_mut().for_each(end);
    }
}

/// Its hosts end and its folders go with it.
fn end(run: &mut Run) {
    run.stopped = true;
    #[cfg(unix)]
    // SAFETY: a plain system call; the child is not waited for yet, so the
    // number is still its own.
    unsafe {
        libc::kill(run.child.id() as libc::pid_t, libc::SIGTERM);
    }
    #[cfg(not(unix))]
    let _ = run.child.kill();
}

fn whole(from: Option<impl Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(mut f) = from {
        let _ = f.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The unsaved text in files of `folder`, and the list of them.
fn overlay(folder: &Path, unsaved: &[(String, String)]) -> Result<PathBuf, String> {
    let mut list = String::new();
    for (n, (name, text)) in unsaved.iter().enumerate() {
        let at = folder.join(format!("text-{n}"));
        std::fs::write(&at, text).map_err(|e| e.to_string())?;
        list.push_str(&format!("{name}\0{}\0", at.display()));
    }
    let at = folder.join("list");
    std::fs::write(&at, list).map_err(|e| e.to_string())?;
    Ok(at)
}

/// What the command says of the file it wrote (LaTeX's errors, and what is
/// not in it), or why there is none.
fn told(news: &str) -> Result<Vec<String>, String> {
    let (mut said, mut why, mut wrote) = (Vec::new(), Vec::new(), false);
    for l in news.lines() {
        let Some(l) = l.strip_prefix("flashtex: ") else {
            if !wrote && l.contains(": error: ") {
                said.push(l.to_string());
            }
            continue;
        };
        let stage = [
            "web: ",
            "accessible: ",
            "diff: ",
            "pack: ",
            "classic mode (",
            "unicode mode (",
        ];
        if l.starts_with("wrote ") {
            wrote = true;
        } else if wrote {
            // (an option of the command line, not of an editor)
            said.push(l.replace(" (--notes puts them there)", ""));
        } else if !stage.iter().any(|p| l.starts_with(p)) && !l.starts_with("warning: ") {
            why.push(l);
        }
    }
    match wrote {
        true => Ok(said),
        false => Err(why.join("\n")),
    }
}

/// What `accessible` leaves for the author: each as a line, and with its
/// place for a program.
fn left_to_do(json: &str, root: &Path) -> Vec<(String, Json)> {
    let of = |l: &str| {
        let j = Json::parse(l).ok()?;
        let message = in_an_editor(j.str_field("message")?);
        let message = message.as_str();
        let (file, line) = (j.str_field("file"), j.int_field("line"));
        let kind = j.str_field("kind").unwrap_or("");
        let mut to = vec![("kind", s(kind)), ("message", s(message))];
        let mut at = String::new();
        if let Some(f) = file {
            to.push(("uri", s(text::uri(&root.join(f)))));
            at = format!("{f}: ");
        }
        if let Some(l) = line {
            to.push(("line", Json::Int(l - 1)));
            at = format!("{}:{l}: ", file.unwrap_or(""));
        }
        if let Some(p) = j.int_field("page") {
            to.push(("page", Json::Int(p)));
            if file.is_none() {
                at = format!("page {p}: ");
            }
        }
        let to = to.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        Some((format!("{at}{message}"), Json::Obj(to)))
    };
    json.lines().filter_map(of).collect()
}

/// What `diff` found, but what only moved: each as a line, and with its
/// place for a program.
fn changes(json: &str, root: &Path) -> Vec<(String, Json)> {
    let of = |l: &str| {
        let j = Json::parse(l).ok()?;
        let kind = j.str_field("kind").filter(|k| *k != "moved")?;
        let (old, new) = (j.str_field("old")?, j.str_field("new")?);
        let quoted = |t: &str| match t.char_indices().nth(60) {
            Some((n, _)) => format!("“{}…”", t[..n].trim_end()),
            None => format!("“{t}”"),
        };
        let what = match (old, new) {
            ("", t) | (t, "") => quoted(t),
            (old, new) => format!("{} → {}", quoted(old), quoted(new)),
        };
        let page = j.int_field("page")?;
        let mut to = vec![("kind", s(kind)), ("old", s(old)), ("new", s(new))];
        to.push(("page", Json::Int(page)));
        let mut at = format!("page {page}");
        if let (Some(f), Some(l)) = (j.str_field("file"), j.int_field("line")) {
            to.push(("uri", s(text::uri(&root.join(f)))));
            to.push(("line", Json::Int(l - 1)));
            at = format!("{f}:{l}");
        }
        let to = to.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        Some((format!("{at}: {kind}: {what}"), Json::Obj(to)))
    };
    json.lines().filter_map(of).collect()
}

/// What `pack` says of the archive it wrote, and what to look at in it.
fn packed(json: &str, news: &str) -> Result<Vec<(String, Json)>, String> {
    let Ok(j) = Json::parse(json.trim()) else {
        return Err(told(news).err().unwrap_or_default());
    };
    let names = |key: &str| -> Vec<&str> {
        let list = j.get(key).and_then(Json::as_array).unwrap_or_default();
        list.iter().filter_map(Json::as_str).collect()
    };
    let mut left = Vec::new();
    let mut put = |kind: &str, message: String| {
        let of = obj([("kind", s(kind)), ("message", s(&message))]);
        left.push((message, of));
    };
    for w in names("warnings") {
        match w.split_once("; --strip-comments") {
            Some((w, _)) => put("comments", w.to_string()),
            None => put("warning", w.to_string()),
        }
    }
    let unused = names("left_out");
    if !unused.is_empty() {
        let some = unused[..unused.len().min(3)].join(", ");
        let more = match unused.len() {
            0..=3 => String::new(),
            n => format!(" and {} more", n - 3),
        };
        let what = "not in it, because the paper does not use";
        let what = format!(
            "{what} {}: {some}{more}",
            if unused.len() == 1 { "it" } else { "them" }
        );
        put("unused", what);
    }
    Ok(left)
}

/// A remark that names an option of the command line, for one who has none.
fn in_an_editor(message: &str) -> String {
    (message.replace(" give it one, or --title", " give it one")).replace(
        "--header-rows 1 when",
        "\"headerRows\": 1 in the export when",
    )
}

/// How it ended, for the person: news, or a warning with what is to be seen
/// to.
fn shown(kind: Kind, file: &Path, said: &[String], left: &[(String, Json)]) -> (i64, String) {
    let mut lines = vec![format!("FlashTeX wrote {}", file.display())];
    lines.extend(said.iter().cloned());
    let news = lines.len() == 1 && kind == Kind::Compare;
    match left.len() {
        0 if kind == Kind::Compare => lines.push("Nothing changed.".into()),
        0 => {}
        1 if kind == Kind::Compare => lines.push("1 change:".into()),
        n if kind == Kind::Compare => lines.push(format!("{n} changes:")),
        1 if kind == Kind::Pack => lines.push("1 thing to know:".into()),
        n if kind == Kind::Pack => lines.push(format!("{n} things to know:")),
        1 => lines.push("1 thing is left for you to do:".into()),
        n => lines.push(format!("{n} things are left for you to do:")),
    }
    lines.extend(left.iter().take(8).map(|l| l.0.clone()));
    if left.len() > 8 {
        lines.push("…".into());
    }
    let level = if lines.len() > 1 && !news { 2 } else { 3 };
    (level, lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_command_says() {
        let news = "flashtex: web: typesetting\nflashtex: classic mode (--mode)\n\
            a.tex:3:1: error: Undefined control sequence.\nflashtex: web: reading\n\
            flashtex: wrote /p/a.html (2 pages, 9 KB), 1 error(s)\n\
            flashtex: the notes for the speaker are not in it (--notes puts them there)\n";
        let said = told(news).unwrap();
        assert_eq!(
            said,
            [
                "a.tex:3:1: error: Undefined control sequence.",
                "the notes for the speaker are not in it"
            ]
        );
        let news = "flashtex: warning: x\nflashtex: accessible: typesetting\nflashtex: no\nflashtex: way\n";
        assert_eq!(told(news), Err("no\nway".into()));
        assert_eq!(told("killed\n"), Err(String::new()));
    }

    #[test]
    fn what_is_left_to_do() {
        let json = "{\"kind\":\"no-title\",\"message\":\"no title: \\\\maketitle give it one, or --title\"}\n\
            {\"kind\":\"error\",\"message\":\"bad\",\"file\":\"ch/a.tex\",\"line\":3}\n\
            {\"kind\":\"untagged\",\"message\":\"text\",\"page\":2}\n";
        let root = std::env::temp_dir();
        let left = left_to_do(json, &root);
        let lines: Vec<_> = left.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(
            lines,
            [
                "no title: \\maketitle give it one",
                "ch/a.tex:3: bad",
                "page 2: text"
            ]
        );
        assert_eq!(left[1].1.int_field("line"), Some(2));
        let uri = text::uri(&root.join("ch/a.tex"));
        assert_eq!(left[1].1.str_field("uri"), Some(&*uri));
        let file = Path::new("a.pdf");
        let (level, text) = shown(Kind::Accessible, file, &[], &left);
        assert_eq!(level, 2);
        assert!(text.contains("3 things are left"), "{text}");
        let none = shown(Kind::Web, file, &[], &[]);
        assert_eq!(none, (3, "FlashTeX wrote a.pdf".into()));
    }

    #[test]
    fn what_changed() {
        let json = "{\"kind\":\"changed\",\"page\":2,\"boxes\":[],\"old\":\"7\",\"new\":\"9\",\"file\":\"ch/a.tex\",\"line\":3}\n\
            {\"kind\":\"removed\",\"page\":1,\"boxes\":[],\"old\":\"gone\",\"new\":\"\"}\n\
            {\"kind\":\"moved\",\"page\":1,\"boxes\":[],\"old\":\"x\",\"new\":\"x\"}\n";
        let left = changes(json, &std::env::temp_dir());
        let lines: Vec<_> = left.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(
            lines,
            ["ch/a.tex:3: changed: “7” → “9”", "page 1: removed: “gone”"]
        );
        assert_eq!(left[0].1.int_field("line"), Some(2));
        let (level, text) = shown(Kind::Compare, Path::new("a.pdf"), &[], &left);
        assert_eq!(level, 3);
        assert!(text.contains("2 changes:"), "{text}");
        let same = shown(Kind::Compare, Path::new("a.pdf"), &[], &[]);
        assert!(same.1.contains("Nothing changed"), "{same:?}");
    }

    #[test]
    fn what_a_pack_says() {
        let json = "{\"archive\":\"/p/a.zip\",\"left_out\":[\"a\",\"b\",\"c\",\"d\"],\"warnings\":\
            [\"odd\",\"the source still has 2 comments anyone who gets it can read; --strip-comments takes them out\"]}\n";
        let left = packed(json, "").unwrap();
        let lines: Vec<_> = left.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(
            lines,
            [
                "odd",
                "the source still has 2 comments anyone who gets it can read",
                "not in it, because the paper does not use them: a, b, c and 1 more"
            ]
        );
        assert_eq!(left[1].1.str_field("kind"), Some("comments"));
        let no = packed("", "flashtex: pack: typesetting\nflashtex: no\n");
        assert_eq!(no, Err("no".into()));
    }
}
