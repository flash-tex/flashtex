//! `flashtex lsp` end to end: an editor's messages to it, through a built
//! `flashtex-host` and the user's TeX Live (skipped when either is missing,
//! as tests/cli.rs does).

use flashtex_display_list::json::{obj, s, Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_flashtex"))
}

fn host() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("FLASHTEX_HOST") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    let target = bin().parent()?.parent()?.to_path_buf();
    let name = format!("flashtex-host{}", std::env::consts::EXE_SUFFIX);
    Some(target.join("release").join(name)).filter(|p| p.is_file())
}

/// TeX Live's programs: where `pdflatex` is.
fn texbin() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.push("/Library/TeX/texbin".into());
    dirs.into_iter().find(|d| d.join("pdflatex").is_file())
}

fn pdflatex() -> bool {
    texbin().is_some()
}

/// Whether that TeX Live has `file`.
fn texlive_has(file: &str) -> bool {
    let Some(bin) = texbin() else { return false };
    let o = Command::new(bin.join("kpsewhich")).arg(file).output();
    o.is_ok_and(|o| o.status.success())
}

/// The host, when it and TeX Live are both there; else the test says it
/// skipped (or fails, under `FLASHTEX_REQUIRE_TEXLIVE=1`, as tests/cli.rs).
fn ready() -> Option<PathBuf> {
    match host().filter(|_| pdflatex()) {
        Some(h) => Some(h),
        None if std::env::var_os("FLASHTEX_REQUIRE_TEXLIVE").is_some_and(|v| v == "1") => {
            panic!("no flashtex-host or no TeX Live, and FLASHTEX_REQUIRE_TEXLIVE=1 says this run must have both")
        }
        None => {
            let _ = writeln!(
                std::io::stderr(),
                "SKIPPED {}: no flashtex-host or no TeX Live (build it: cargo build --release -p flashtex-engine --bin flashtex-host)",
                std::thread::current().name().unwrap_or("?")
            );
            None
        }
    }
}

/// An editor with a project open.
struct Editor {
    dir: PathBuf,
    child: Child,
    to: Option<ChildStdin>,
    from: Receiver<Json>,
    count: i64,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn read(from: &mut impl BufRead) -> Option<Json> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        match line.trim_end().split_once(": ") {
            Some(("Content-Length", n)) => length = n.parse().ok()?,
            None if line == "\r\n" => break,
            _ => {}
        }
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body).ok()?;
    Some(Json::parse(std::str::from_utf8(&body).ok()?).expect("a message is JSON"))
}

fn json(text: &str) -> Json {
    Json::parse(text).expect(text)
}

impl Editor {
    /// With `files` in `doc/` (and next to it, for a name with `../`).
    fn start(name: &str, host: Option<&Path>, files: &[(&str, &str)]) -> Editor {
        let dir =
            std::env::temp_dir().join(format!("flashtex-lsp-e2e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("doc")).unwrap();
        // (macOS: /var is a link)
        let dir = std::fs::canonicalize(dir).unwrap();
        for (f, t) in files {
            let f = dir.join("doc").join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        let formats = std::env::temp_dir().join("flashtex-build-e2e-formats");
        let mut run = Command::new(bin());
        run.env("FLASHTEX_FORMAT_CACHE_DIR", formats).arg("lsp");
        if let Some(h) = host {
            run.arg("--host").arg(h);
        }
        let run = run.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
        let mut child = run.unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let (told, from) = channel();
        std::thread::spawn(move || {
            while let Some(m) = read(&mut out) {
                if told.send(m).is_err() {
                    break;
                }
            }
        });
        let mut e = Editor {
            to: child.stdin.take(),
            dir,
            child,
            from,
            count: 0,
        };
        let root = e.uri("");
        let root = root.trim_end_matches('/');
        let can = e.ask(
            "initialize",
            json(&format!(
                r#"{{"processId":null,"rootUri":"{root}","capabilities":{{"textDocument":{{"completion":{{"completionItem":{{"snippetSupport":true}}}},"documentSymbol":{{"hierarchicalDocumentSymbolSupport":true}}}},"window":{{"showDocument":{{"support":true}}}}}}}}"#
            )),
        );
        assert!(can.get("capabilities").is_some());
        e
    }

    fn uri(&self, file: &str) -> String {
        let p = self.dir.join("doc").join(file);
        let p = p.to_string_lossy().replace('\\', "/");
        format!("file:///{}", p.trim_start_matches('/'))
    }

    fn send(&mut self, m: Json) {
        let m = m.to_string();
        let to = self.to.as_mut().unwrap();
        write!(to, "Content-Length: {}\r\n\r\n{m}", m.len()).unwrap();
        to.flush().unwrap();
    }

    fn tell(&mut self, method: &str, params: Json) {
        self.send(obj([
            ("jsonrpc", s("2.0")),
            ("method", s(method)),
            ("params", params),
        ]));
    }

    fn next(&self, what: &str) -> Json {
        self.from
            .recv_timeout(Duration::from_secs(120))
            .unwrap_or_else(|e| panic!("{what}: {e}"))
    }

    /// The whole answer to a request.
    fn asked(&mut self, method: &str, params: Json) -> Json {
        self.count += 1;
        let id = self.count;
        self.send(obj([
            ("jsonrpc", s("2.0")),
            ("id", Json::Int(id)),
            ("method", s(method)),
            ("params", params),
        ]));
        loop {
            let m = self.next(method);
            if m.get("method").is_none() && m.int_field("id") == Some(id) {
                return m;
            }
        }
    }

    fn ask(&mut self, method: &str, params: Json) -> Json {
        let m = self.asked(method, params);
        m.get("result")
            .cloned()
            .unwrap_or_else(|| panic!("{method}: {m}"))
    }

    fn open(&mut self, file: &str) {
        let text = std::fs::read_to_string(self.dir.join("doc").join(file)).unwrap();
        let document = obj([
            ("uri", s(self.uri(file))),
            ("languageId", s("latex")),
            ("version", Json::Int(1)),
            ("text", s(text)),
        ]);
        self.tell("textDocument/didOpen", obj([("textDocument", document)]));
    }

    /// Puts `text` over the letters `from..to` of a line.
    fn edit(&mut self, file: &str, line: usize, from: usize, to: usize, text: &str) {
        let document = obj([("uri", s(self.uri(file))), ("version", Json::Int(2))]);
        let change = json(&format!(
            r#"{{"range":{{"start":{{"line":{line},"character":{from}}},"end":{{"line":{line},"character":{to}}}}},"text":{}}}"#,
            s(text)
        ));
        self.tell(
            "textDocument/didChange",
            obj([
                ("textDocument", document),
                ("contentChanges", Json::Arr(vec![change])),
            ]),
        );
    }

    fn at(&self, file: &str, line: usize, letter: usize) -> Json {
        json(&format!(
            r#"{{"textDocument":{{"uri":"{}"}},"position":{{"line":{line},"character":{letter}}}}}"#,
            self.uri(file)
        ))
    }

    /// The names completed after `typed` in an empty line of `file`.
    fn completed(&mut self, file: &str, line: usize, typed: &str) -> Vec<String> {
        let n = typed.encode_utf16().count();
        self.edit(file, line, 0, 0, typed);
        let at = self.at(file, line, n);
        let list = self.ask("textDocument/completion", at);
        self.edit(file, line, 0, n, "");
        let items = list
            .get("items")
            .and_then(Json::as_array)
            .unwrap_or_default();
        items
            .iter()
            .map(|i| i.str_field("label").unwrap().into())
            .collect()
    }

    /// The next diagnostics of `file` that `is` what the test waits for:
    /// `line:from-to message` each.
    fn told(&self, file: &str, is: impl Fn(&[String]) -> bool) -> Vec<String> {
        loop {
            let m = self.next(file);
            let p = m.get("params");
            let Some(p) = p.filter(|p| p.str_field("uri") == Some(&self.uri(file))) else {
                continue;
            };
            let list = p.get("diagnostics").and_then(Json::as_array).unwrap();
            let list: Vec<String> = list
                .iter()
                .map(|d| {
                    format!(
                        "{} {}",
                        span(d.get("range").unwrap()),
                        d.str_field("message").unwrap()
                    )
                })
                .collect();
            if is(&list) {
                return list;
            }
        }
    }

    fn end(mut self) {
        self.asked("shutdown", Json::Null);
        self.tell("exit", Json::Null);
        assert!(self.child.wait().unwrap().success());
    }
}

/// `line:from-to` of a range on one line.
fn span(r: &Json) -> String {
    let n = |e: &str, k: &str| r.get(e).and_then(|p| p.int_field(k)).unwrap();
    format!(
        "{}:{}-{}",
        n("start", "line"),
        n("start", "character"),
        n("end", "character")
    )
}

/// `file:line:from-to` of locations.
fn places(e: &Editor, j: &Json) -> Vec<String> {
    let root = e.uri("");
    let place = |l: &Json| {
        let uri = l.str_field("uri").unwrap();
        let file = uri.strip_prefix(&root).unwrap_or(uri);
        format!("{file}:{}", span(l.get("range").unwrap()))
    };
    match j.as_array() {
        Some(l) => l.iter().map(place).collect(),
        None => vec![place(j)],
    }
}

const FILES: [(&str, &str); 4] = [
    (
        "main.tex",
        "\\documentclass{article}
\\input{../shared/macros}
\\newtheorem{claim}{Claim}
\\begin{document}
\\section{Start}\\label{sec:start}
Words \\cite{knuth} \\shared.
\\input{ch/two}
\\bibliographystyle{plain}
\\bibliography{refs}
\\end{document}
",
    ),
    (
        "ch/two.tex",
        "\\section{Two}\\label{sec:two}

ÉÉÉ \\ref{sec:start} fine words.
",
    ),
    (
        "refs.bib",
        "@book{knuth, author={Donald E. Knuth}, title={The {\\TeX}book}, publisher={A}, year=1984}\n",
    ),
    ("../shared/macros.tex", "\\newcommand{\\shared}{Shared text}\n"),
];

/// Names need no TeX: this runs everywhere.
#[test]
fn names_are_completed_found_and_renamed() {
    let mut e = Editor::start("names", None, &FILES);
    e.open("main.tex");
    e.open("ch/two.tex");
    assert_eq!(
        e.completed("ch/two.tex", 1, "É𝒳 \\cref{a, "),
        ["sec:start", "sec:two"]
    );
    assert_eq!(e.completed("ch/two.tex", 1, "\\cite{"), ["knuth"]);
    assert_eq!(e.completed("ch/two.tex", 1, "\\shar")[0], "shared");
    assert!(e
        .completed("ch/two.tex", 1, "\\begin{")
        .contains(&"claim".into()));
    assert!(e
        .completed("ch/two.tex", 1, "\\sect")
        .contains(&"section".into()));
    // (nothing loads booktabs)
    assert!(!e
        .completed("ch/two.tex", 1, "\\topr")
        .contains(&"toprule".into()));
    assert_eq!(e.completed("main.tex", 5, "\\input{"), ["ch/two"]);

    // The label, from its use after letters of two bytes.
    let at = e.at("ch/two.tex", 2, 12);
    let found = e.ask("textDocument/definition", at.clone());
    assert_eq!(places(&e, &found), ["main.tex:4:22-31"]);
    let hover = e.ask("textDocument/hover", at.clone()).to_string();
    assert!(hover.contains("Start (main.tex, line 5)"), "{hover}");
    let mut refs = at.clone();
    if let Json::Obj(o) = &mut refs {
        o.push(("context".into(), json(r#"{"includeDeclaration":true}"#)));
    }
    let refs = e.ask("textDocument/references", refs);
    assert_eq!(places(&e, &refs), ["ch/two.tex:2:9-18", "main.tex:4:22-31"]);
    let to = |at: &Json, name: &str| {
        let mut at = at.clone();
        if let Json::Obj(o) = &mut at {
            o.push(("newName".into(), s(name)));
        }
        at
    };
    let edits = e.ask("textDocument/rename", to(&at, "sec:begin"));
    let Some(Json::Obj(files)) = edits.get("changes") else {
        panic!("{edits}")
    };
    assert_eq!(files.len(), 2);
    let no = e.asked("textDocument/rename", to(&at, "sec:two"));
    let no = no.get("error").and_then(|e| e.str_field("message"));
    assert_eq!(no, Some("sec:two is there already"));

    let cite = e.at("main.tex", 5, 14);
    let hover = e.ask("textDocument/hover", cite).to_string();
    assert!(hover.contains("**The TeXbook**"), "{hover}");
    // A command from the file outside the folder, and a file's name.
    let at = e.at("main.tex", 5, 22);
    let found = e.ask("textDocument/definition", at);
    assert!(places(&e, &found)[0].ends_with("/shared/macros.tex:0:13-19"));
    let at = e.at("main.tex", 6, 10);
    let found = e.ask("textDocument/definition", at);
    assert_eq!(places(&e, &found), ["ch/two.tex:0:0-0"]);
    e.end();
}

#[test]
fn pictures_files_and_folds_are_shown() {
    let main = "\\documentclass{article}
\\graphicspath{{img/}}
\\begin{document}
\\begin{figure}
\\includegraphics[width=3cm]{photo}
\\caption{A photo}\\label{fig:photo}
\\end{figure}
See \\ref{fig:photo}, \\includegraphics{plot} \\includegraphics{clear.png}.
\\input{ch/two} \\input{nowhere}
\\includegraphics{broken}
\\end{document}
";
    let files = [("main.tex", main), ("ch/two.tex", "Two.\n")];
    let mut e = Editor::start("pictures", None, &files);
    let img = e.dir.join("doc/img");
    std::fs::create_dir_all(&img).unwrap();
    let grey = |x: u32, y: u32| ((x * 7 + y * 13) % 256) as u8;
    image::RgbImage::from_fn(1200, 800, |x, y| image::Rgb([grey(x, y), grey(y, x), 90]))
        .save(img.join("photo.jpg"))
        .unwrap();
    image::RgbaImage::from_pixel(20, 10, image::Rgba([200, 0, 0, 100]))
        .save(img.join("clear.png"))
        .unwrap();
    std::fs::write(img.join("broken.png"), "\u{1}no picture").unwrap();
    std::fs::write(
        img.join("plot.pdf"),
        "%PDF-1.4
1 0 obj <</Type/Catalog/Pages 2 0 R>> endobj
2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 144 72]/Contents 4 0 R>> endobj
4 0 obj <</Length 14>> stream
0 0 50 50 re f
endstream endobj
trailer <</Root 1 0 R>>
",
    )
    .unwrap();
    e.open("main.tex");
    let hover = |e: &mut Editor, line, letter| {
        let at = e.at("main.tex", line, letter);
        let hover = e.ask("textDocument/hover", at);
        let said = hover.get("contents").and_then(|c| c.str_field("value"));
        (said.unwrap_or("").to_string(), hover)
    };
    // (an editor that has not asked for pictures is told the size)
    assert_eq!(hover(&mut e, 4, 30).0, "1200 × 800 pixels");
    e.ask(
        "initialize",
        json(r#"{"capabilities":{},"initializationOptions":{"pictures":true}}"#),
    );
    let (said, all) = hover(&mut e, 4, 30);
    assert!(
        said.starts_with("1200 × 800 pixels\n\n![](data:image/jpeg;base64,/9j/"),
        "{said}"
    );
    assert_eq!(span(all.get("range").unwrap()), "4:28-33");
    // What a reference to the figure is to, and how that looks.
    let (said, _) = hover(&mut e, 7, 10);
    assert!(said.contains("A photo"), "{said}");
    assert!(said.contains("](data:image/jpeg;base64,/9j/"), "{said}");
    let (said, _) = hover(&mut e, 7, 40);
    assert!(
        said.starts_with("5.1 × 2.5 cm\n\n![](data:image/svg+xml;base64,"),
        "{said}"
    );
    let (said, _) = hover(&mut e, 7, 65);
    assert!(
        said.starts_with("20 × 10 pixels\n\n![](data:image/png;base64,iVBOR"),
        "{said}"
    );
    assert_eq!(hover(&mut e, 9, 20).0, "");

    let file = json(&format!(
        r#"{{"textDocument":{{"uri":"{}"}}}}"#,
        e.uri("main.tex")
    ));
    let links = e.ask("textDocument/documentLink", file.clone());
    let link = |l: &Json| {
        let to = l.str_field("target").unwrap();
        let to = to.strip_prefix(&e.uri("")).unwrap().to_string();
        format!("{} {to}", span(l.get("range").unwrap()))
    };
    let links: Vec<_> = links.as_array().unwrap().iter().map(link).collect();
    assert_eq!(
        links,
        [
            "4:28-33 img/photo.jpg",
            "7:38-42 img/plot.pdf",
            "7:61-70 img/clear.png",
            "8:7-13 ch/two.tex",
            "9:17-23 img/broken.png"
        ]
    );
    let folds = e.ask("textDocument/foldingRange", file);
    let line = |f: &Json, k| f.int_field(k).unwrap();
    let folds: Vec<_> = (folds.as_array().unwrap().iter())
        .map(|f| (line(f, "startLine"), line(f, "endLine")))
        .collect();
    assert_eq!(folds, [(0, 1), (2, 9), (3, 5)]);
    e.end();
}

#[test]
fn the_outline_has_each_sections_words() {
    let main = "\\documentclass{article}
\\begin{document}
\\section{Two words}\\label{sec:a}
Now $x$ three here.
\\subsection{B}
\\end{document}
";
    let mut e = Editor::start("words", None, &[("main.tex", main)]);
    e.open("main.tex");
    let file = json(&format!(
        r#"{{"textDocument":{{"uri":"{}"}}}}"#,
        e.uri("main.tex")
    ));
    let parts = e.ask("textDocument/documentSymbol", file);
    let a = &parts.as_array().unwrap()[0];
    assert_eq!(a.str_field("name"), Some("Two words"));
    assert_eq!(a.str_field("detail"), Some("6 words"));
    let inside = a.get("children").and_then(Json::as_array).unwrap();
    let said: Vec<_> = inside.iter().map(|p| p.str_field("detail")).collect();
    // (a label has none)
    assert_eq!(said, [Some(""), Some("1 word")]);
    e.end();
}

#[test]
fn what_is_typed_is_typeset_and_never_written() {
    let Some(host) = ready() else { return };
    let mut e = Editor::start("typed", Some(&host), &FILES);
    e.open("main.tex");
    e.open("ch/two.tex");
    // (what starts wrong is told, then taken back)
    e.edit("ch/two.tex", 2, 20, 24, "\\nosuch");
    let bad = e.told("ch/two.tex", |l| !l.is_empty());
    assert_eq!(bad, ["2:20-27 Undefined control sequence."]);
    e.edit("ch/two.tex", 2, 20, 27, "altered");
    e.told("ch/two.tex", <[_]>::is_empty);

    // The preview has it, and the two know each other's places.
    let args = format!(
        r#"{{"command":"flashtex.preview","arguments":["{}",{{"open":false}}]}}"#,
        e.uri("main.tex")
    );
    let url = e.ask("workspace/executeCommand", json(&args));
    let url = url
        .as_str()
        .unwrap()
        .strip_prefix("http://localhost:")
        .unwrap();
    let (port, key) = url.trim_end_matches('/').split_once('/').unwrap();
    let ask = |request: &str| {
        let mut s = TcpStream::connect(("127.0.0.1", port.parse().unwrap())).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
        let (method, path) = request.split_once(' ').unwrap();
        write!(
            s,
            "{method} /{key}/{path} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
        )
        .unwrap();
        s
    };
    let mut news = BufReader::new(ask("GET news"));
    let mut shown = |is: &dyn Fn(&Json) -> bool| loop {
        let mut line = String::new();
        assert!(news.read_line(&mut line).unwrap() > 0, "the news ended");
        let j = line
            .strip_prefix("data: ")
            .and_then(|d| Json::parse(d.trim_end()).ok());
        if let Some(j) = j.filter(|j| j.get("pages").is_some() && is(j)) {
            return j;
        }
    };
    shown(&|_| true);
    let mut at = e.at("ch/two.tex", 2, 24);
    if let Json::Obj(o) = &mut at {
        *o = vec![
            ("command".into(), s("flashtex.showInPreview")),
            ("arguments".into(), Json::Arr(vec![Json::Obj(o.clone())])),
        ];
    }
    assert_eq!(e.ask("workspace/executeCommand", at), Json::Bool(true));
    let place = shown(&|j| j.get("asked") == Some(&Json::Bool(true)));
    let place = place.get("edited").and_then(Json::as_array).unwrap();
    let number = |v: &Json| match v {
        Json::Num(n) => *n,
        v => v.as_i64().unwrap() as f64,
    };
    let (x, y) = (number(&place[1]), number(&place[2]));
    let mut answer = String::new();
    ask(&format!("POST source/0?x={x}&y={y}"))
        .read_to_string(&mut answer)
        .unwrap();
    assert!(answer.contains("altered words."), "{answer}");
    let show = loop {
        let m = e.next("showDocument");
        if m.str_field("method") == Some("window/showDocument") {
            break m;
        }
    };
    let p = show.get("params").unwrap();
    assert_eq!(p.str_field("uri"), Some(&*e.uri("ch/two.tex")));
    let start = p.get("selection").and_then(|s| s.get("start")).unwrap();
    assert_eq!(start.int_field("line"), Some(2));

    // The files are as they were, and there are no others.
    for (f, t) in FILES {
        assert_eq!(
            std::fs::read_to_string(e.dir.join("doc").join(f)).unwrap(),
            t
        );
    }
    let names = |d: &str| {
        let list = std::fs::read_dir(e.dir.join(d)).unwrap().flatten();
        let mut l: Vec<_> = list.map(|f| f.file_name().into_string().unwrap()).collect();
        l.sort();
        l
    };
    assert_eq!(names("doc"), ["ch", "main.tex", "refs.bib"]);
    assert_eq!(
        (names("doc/ch"), names("shared")),
        (vec!["two.tex".into()], vec!["macros.tex".into()])
    );
    e.end();
}

/// Only a chapter is open, and its folder is all the editor knows of.
#[test]
fn a_chapter_finds_its_document() {
    let Some(host) = ready() else { return };
    let mut e = Editor::start("chapter", Some(&host), &FILES);
    let folders = obj([(
        "workspaceFolders",
        Json::Arr(vec![obj([("uri", s(e.uri("ch")))])]),
    )]);
    e.ask("initialize", folders);
    e.open("ch/two.tex");
    e.edit("ch/two.tex", 2, 20, 24, "\\nosuch");
    let bad = e.told("ch/two.tex", |l| !l.is_empty());
    assert_eq!(bad, ["2:20-27 Undefined control sequence."]);
    e.edit("ch/two.tex", 2, 20, 27, "altered");
    e.told("ch/two.tex", <[_]>::is_empty);
    e.end();
}

#[test]
fn a_file_is_laid_out_by_whitespace_alone() {
    let main = "\\documentclass{article}
\\newenvironment{code}{\\verbatim}{\\endverbatim}
\\begin{document}
\\input{ch/two}
\\end{document}
";
    let two = "\\begin{quote}\r\n\u{1F600} a  \r\n\\begin{code}\r\n  x\r\n\\end{code}\r\n  \\end{quote}\r\n";
    let mut e = Editor::start("format", None, &[("main.tex", main), ("ch/two.tex", two)]);
    e.open("ch/two.tex");
    let mut format = |method: &str, more: &str| {
        let asked = format!(
            r#"{{"textDocument":{{"uri":"{}"}},"options":{{"tabSize":4,"insertSpaces":true}}{more}}}"#,
            e.uri("ch/two.tex")
        );
        let edits = e.ask(&format!("textDocument/{method}"), json(&asked));
        let one = |j: &Json| {
            let text = j.str_field("newText").unwrap();
            format!("{} {text:?}", span(j.get("range").unwrap()))
        };
        (edits.as_array().unwrap().iter().map(one)).collect::<Vec<_>>()
    };
    let all = [
        "1:0-0 \"    \"",
        "1:4-6 \"\"",
        "2:0-0 \"    \"",
        "5:0-2 \"\"",
    ];
    assert_eq!(format("formatting", ""), all);
    let range = r#","range":{"start":{"line":1,"character":3},"end":{"line":2,"character":0}}"#;
    assert_eq!(format("rangeFormatting", range), all[..2]);
    e.end();
}

#[test]
fn a_database_is_laid_out_in_the_editor() {
    let bib = "@book{a, title={T},\n  year=1984}\n";
    let mut e = Editor::start(
        "format-bib",
        None,
        &[("main.tex", "x\n"), ("refs.bib", bib)],
    );
    e.open("refs.bib");
    let asked = format!(
        r#"{{"textDocument":{{"uri":"{}"}},"options":{{"tabSize":2,"insertSpaces":true}}}}"#,
        e.uri("refs.bib")
    );
    let edits = e.ask("textDocument/formatting", json(&asked));
    let texts = edits.as_array().unwrap().iter();
    let texts: Vec<_> = texts.map(|j| j.str_field("newText").unwrap()).collect();
    assert_eq!(texts, ["\n  ", " ", " ", " ", " ", "\n"]);
    e.end();
}

/// A message that has a fix, and a formula as it is typeset.
#[test]
fn mistakes_are_put_right_and_formulas_shown() {
    let Some(host) = ready() else { return };
    let main = "\\documentclass{article}
\\begin{document}
\\begin{equation}\\label{eq:one} a = \\frac{b}{c} \\end{equation}
See \\ref{eq:one}.

\\end{document}
";
    let mut e = Editor::start("fixes", Some(&host), &[("main.tex", main)]);
    e.ask(
        "initialize",
        json(
            r#"{"capabilities":{"textDocument":{"codeAction":{"codeActionLiteralSupport":{}}}},"initializationOptions":{"pictures":true}}"#,
        ),
    );
    e.open("main.tex");
    e.edit("main.tex", 4, 0, 0, "É \\ahpla \\toprule");
    let bad = e.told("main.tex", |l| l.len() == 2);
    let undefined = "Undefined control sequence.";
    assert_eq!(
        bad,
        [format!("4:2-8 {undefined}"), format!("4:9-17 {undefined}")]
    );
    let mut fixes = |from: usize, to: usize| {
        let range = format!(
            r#"{{"start":{{"line":4,"character":{from}}},"end":{{"line":4,"character":{to}}}}}"#
        );
        let list = e.ask(
            "textDocument/codeAction",
            json(&format!(
                r#"{{"textDocument":{{"uri":"{}"}},"range":{range},"context":{{"diagnostics":[{{"range":{range},"code":"tex/undefined-control-sequence","message":""}}]}}}}"#,
                e.uri("main.tex")
            )),
        );
        let list = list.as_array().unwrap().to_vec();
        let edits = |f: &Json| match f.get("edit").and_then(|e| e.get("changes")) {
            Some(Json::Obj(files)) => files[0].1.as_array().unwrap().to_vec(),
            _ => panic!("{f}"),
        };
        let one = |f: &Json| {
            let made = edits(f);
            let to = made[0].str_field("newText").unwrap();
            let title = f.str_field("title").unwrap();
            format!("{title} | {} {to}", span(made[0].get("range").unwrap()))
        };
        list.iter().map(one).collect::<Vec<_>>()
    };
    assert!(fixes(2, 8).contains(&"Change to \\alpha | 4:3-8 alpha".to_string()));
    assert_eq!(
        fixes(9, 17),
        ["Add \\usepackage{booktabs} | 1:0-0 \\usepackage{booktabs}\n"]
    );

    e.edit("main.tex", 4, 0, 17, "");
    e.told("main.tex", <[_]>::is_empty);
    // (at the formula itself, and at what refers to it)
    for (line, letter) in [(2, 40), (3, 11)] {
        let at = e.at("main.tex", line, letter);
        let hover = e.ask("textDocument/hover", at);
        let said = hover.get("contents").unwrap().str_field("value").unwrap();
        assert!(
            said.contains("](data:image/svg+xml;base64,PHN2Zy"),
            "{said}"
        );
    }
    let at = e.at("main.tex", 3, 1);
    assert_eq!(e.ask("textDocument/hover", at), Json::Null);
    e.end();
}

#[test]
fn the_files_on_disk_are_followed() {
    let Some(host) = ready() else { return };
    let mut e = Editor::start("disk", Some(&host), &FILES);
    e.open("main.tex");
    let two = e.dir.join("doc/ch/two.tex");
    // One that is not open in the editor is saved by another program.
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(&two, "Broken \\nosuch\n").unwrap();
    e.told("ch/two.tex", |l| {
        l == ["0:7-14 Undefined control sequence."]
    });
    std::fs::write(&two, "Whole.\n").unwrap();
    e.told("ch/two.tex", <[_]>::is_empty);
    // A package that is not there is told where it is asked for.
    e.edit("main.tex", 1, 0, 0, "\\usepackage{no-such-package}");
    let l = e.told("main.tex", |l| !l.is_empty());
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(
        l[0].starts_with("1:12-27 ") && l[0].contains("no-such-package.sty"),
        "{l:?}"
    );
    e.end();
}

#[test]
fn what_a_proofreader_would_say_is_said_while_writing() {
    let Some(host) = ready() else { return };
    let main = "\\documentclass{article}
\\begin{document}
\\input{one}
\\begin{figure}
  \\label{fig:a}
  \\caption{Größe [0,1)}
\\end{figure}
See figure~\\ref{fig:a}, the
the \"best\" one. TODO
\\end{document}
";
    let one = "\\begin{table}x\\caption{y}\\label{tab:b}\\end{table}\n";
    let files = [("main.tex", main), ("one.tex", one), ("old.tex", "a a")];
    let mut e = Editor::start("notes", Some(&host), &files);
    let can = r#""capabilities":{"textDocument":{"codeAction":{"codeActionLiteralSupport":{}}}}"#;
    e.ask("initialize", json(&format!("{{{can}}}")));
    e.open("main.tex");
    // (of a file that is not open, too; not of one the paper does not read)
    let mut list = Vec::new();
    while list.is_empty() {
        let m = e.next("diagnostics");
        let p = m.get("params").unwrap();
        if p.str_field("uri") == Some(&e.uri("main.tex")) {
            list = p.get("diagnostics").unwrap().as_array().unwrap().to_vec();
        } else if let Some(u) = p.str_field("uri") {
            assert_eq!(u, e.uri("one.tex"));
        }
    }
    let said: Vec<String> = (list.iter())
        .map(|d| {
            let level = d.int_field("severity").unwrap();
            let code = d.str_field("code").unwrap();
            format!("{level} {} {code}", span(d.get("range").unwrap()))
        })
        .collect();
    let mut fixed = |n: usize| {
        let one = &list[n];
        let at = one.get("range").unwrap();
        let uri = e.uri("main.tex");
        let got = e.ask(
            "textDocument/codeAction",
            json(&format!(
                r#"{{"textDocument":{{"uri":"{uri}"}},"range":{at},"context":{{"diagnostics":[{one}]}}}}"#
            )),
        );
        let mut t = main.to_string();
        let [fix] = got.as_array().unwrap() else {
            panic!("{got}")
        };
        let Some(Json::Obj(files)) = fix.get("edit").and_then(|e| e.get("changes")) else {
            panic!("{fix}")
        };
        let place = |p: &Json| {
            let line = p.int_field("line").unwrap() as usize;
            let start: usize = main.split_inclusive('\n').take(line).map(str::len).sum();
            let units = p.int_field("character").unwrap() as usize;
            let mut n = 0;
            let on = main[start..].char_indices().find(|(_, c)| {
                n += c.len_utf16();
                n > units
            });
            start + on.unwrap().0
        };
        let edits = files[0].1.as_array().unwrap();
        for e in edits.iter().rev() {
            let r = e.get("range").unwrap();
            let (from, to) = (r.get("start").unwrap(), r.get("end").unwrap());
            t.replace_range(place(from)..place(to), e.str_field("newText").unwrap());
        }
        t
    };
    assert_eq!(
        said,
        [
            "3 4:2-15 proofread/label-before-caption",
            "3 7:24-3 proofread/repeated-word",
            "3 8:4-10 proofread/quotation-mark",
            "4 8:16-20 proofread/leftover",
        ]
    );
    assert!(
        fixed(0).contains("{figure}\n  \\caption{Größe [0,1)}\n  \\label{fig:a}\n\\end{figure}")
    );
    assert!(fixed(1).contains("{fig:a}, the \"best\" one"));
    assert!(fixed(2).contains("the ``best'' one"));
    e.end();
}

/// The error of a missing file names its package; an editor that can install
/// is offered to. (Checked with a file that a small TeX Live has not.)
#[test]
fn a_missing_package_can_be_installed() {
    let Some(host) = ready() else { return };
    // (with it there, the document has no error, and nothing is told to
    // wait for: a full TeX Live has it)
    if texlive_has("askmaps.sty") {
        eprintln!("SKIPPED a_missing_package_can_be_installed: this TeX Live has askmaps.sty");
        return;
    }
    let main =
        "\\documentclass{article}\n\\usepackage{askmaps}\n\\begin{document}\nA\n\\end{document}\n";
    let mut e = Editor::start("installs", Some(&host), &[("main.tex", main)]);
    let can = r#""capabilities":{"textDocument":{"codeAction":{"codeActionLiteralSupport":{}}}}"#;
    let options = r#""initializationOptions":{"installs":true}"#;
    e.ask("initialize", json(&format!("{{{can},{options}}}")));
    e.open("main.tex");
    let numbers = e.told("main.tex", |l| !l.is_empty());
    let said = &numbers[0];
    assert!(
        said.contains("askmaps.sty is in TeX Live's askmaps package"),
        "{said}"
    );
    let range = r#"{"start":{"line":1,"character":12},"end":{"line":1,"character":19}}"#;
    let message = Json::Str(said.clone());
    let uri = e.uri("main.tex");
    let list = e.ask(
        "textDocument/codeAction",
        json(&format!(
            r#"{{"textDocument":{{"uri":"{uri}"}},"range":{range},"context":{{"diagnostics":[{{"range":{range},"code":"latex/file-not-found","message":{message}}}]}}}}"#
        )),
    );
    let [fix] = list.as_array().unwrap() else {
        panic!("{list}")
    };
    let command = fix.get("command").unwrap();
    assert_eq!(
        command.str_field("command"),
        Some("flashtex.installMissing")
    );
    let arguments = command.get("arguments").and_then(Json::as_array).unwrap();
    assert_eq!(arguments, [Json::Str(uri)]);
    e.end();
}

/// `flashtex bib`'s checks, of the databases as they are typed.
#[test]
fn a_bibliography_is_checked_while_it_is_written() {
    let Some(host) = ready() else { return };
    let main = "\\documentclass{article}\n\\begin{document}\nA \\cite[p.~3]{one}.\n\
        \\bibliographystyle{plain}\\bibliography{refs}\n\\end{document}\n";
    let refs = "@book{one,\n  author = {Å. One et al.},\n  title = {R & D},\n  publisher = {P},\n  year = 2001\n}\n\
        @book{two, title={Nobody cites it}}\n@misc{One, title={x}}\n";
    let files = [("main.tex", main), ("refs.bib", refs)];
    let mut e = Editor::start("bib", Some(&host), &files);
    let can = r#""capabilities":{"textDocument":{"codeAction":{"codeActionLiteralSupport":{}}}}"#;
    e.ask("initialize", json(&format!("{{{can}}}")));
    // (that the main file is found by its database, too)
    e.open("refs.bib");
    let said = e.told("refs.bib", |l| !l.is_empty());
    assert_eq!(
        said,
        [
            "1:18-25 the author of one: “et al.” is no name: write “and others”",
            "2:13-14 the title of one has a bare &: write \\&",
            "7:6-9 One is there already (line 1): only that one counts",
        ]
    );
    // Typed, not saved.
    e.edit("refs.bib", 2, 10, 17, "{T}");
    let said = e.told("refs.bib", |l| l.len() == 2);
    assert!(said[1].starts_with("7:"), "{said:?}");
    e.edit("refs.bib", 2, 13, 14, "");
    let said = e.told("refs.bib", |l| l.iter().any(|m| m.contains("comma")));
    let at = "2:12-13 a comma is missing after the title of one";
    assert!(said.contains(&at.to_string()), "{said:?}");
    let uri = e.uri("refs.bib");
    let mut fix = |from: (i32, i32), to: (i32, i32), code: &str| {
        let place = |p: (i32, i32)| format!(r#"{{"line":{},"character":{}}}"#, p.0, p.1);
        let range = format!(r#"{{"start":{},"end":{}}}"#, place(from), place(to));
        let list = e.ask(
            "textDocument/codeAction",
            json(&format!(
                r#"{{"textDocument":{{"uri":"{uri}"}},"range":{range},"context":{{"diagnostics":[{{"range":{range},"code":"{code}","message":""}}]}}}}"#
            )),
        );
        let [f] = list.as_array().unwrap() else {
            panic!("{list}")
        };
        let Some(Json::Obj(files)) = f.get("edit").and_then(|e| e.get("changes")) else {
            panic!("{f}")
        };
        let made = &files[0].1.as_array().unwrap()[0];
        format!(
            "{} {}",
            span(made.get("range").unwrap()),
            made.str_field("newText").unwrap()
        )
    };
    assert_eq!(fix((2, 12), (2, 13), "bib/missing-comma"), "2:13-13 ,");
    assert_eq!(fix((1, 18), (1, 25), "bib/names"), "1:18-25  and others");
    let saved = std::fs::read_to_string(e.dir.join("doc/refs.bib")).unwrap();
    assert_eq!(saved, refs, "nothing is written");
    e.end();
}

#[test]
fn what_references_print_is_shown_after_them() {
    let Some(host) = ready() else { return };
    let main = "\\documentclass{article}
\\begin{document}
\\section{One}\\label{sec:one}
\\include{two}
See \\ref{sec:one}, \\eqref{eq:b} and \\pageref{eq:b}, \\cite{a, b}; \\ref{none}.
\\begin{thebibliography}{9}
\\bibitem{a} A. \\bibitem{b} B.
\\end{thebibliography}
\\end{document}
";
    // (`\\eqref` is of a package)
    let main = main.replacen("}\n", "}\n\\usepackage{amsmath}\n", 1);
    let two = "\\begin{equation}\\label{eq:b} x \\end{equation}\n";
    let mut e = Editor::start(
        "numbers",
        Some(&host),
        &[("main.tex", &main), ("two.tex", two)],
    );
    let can = r#"{"capabilities":{"workspace":{"inlayHint":{"refreshSupport":true}}}}"#;
    let got = e.ask("initialize", json(can));
    let can = got.get("capabilities").unwrap();
    assert_eq!(can.get("inlayHintProvider"), Some(&Json::Bool(true)));
    e.open("main.tex");
    let mut shown = |file: &str, want: &[&str]| loop {
        let whole = r#"{"start":{"line":0,"character":0},"end":{"line":99,"character":0}}"#;
        let uri = e.uri(file);
        let list = e.ask(
            "textDocument/inlayHint",
            json(&format!(
                r#"{{"textDocument":{{"uri":"{uri}"}},"range":{whole}}}"#
            )),
        );
        let list: Vec<String> = (list.as_array().unwrap().iter())
            .map(|h| {
                let at = h.get("position").unwrap();
                let n = |k| at.int_field(k).unwrap();
                format!(
                    "{}:{} {}",
                    n("line"),
                    n("character"),
                    h.str_field("label").unwrap()
                )
            })
            .collect();
        if list == want {
            return;
        }
        // (asked again when the editor is told to)
        while e.next(&format!("{list:?}")).str_field("method")
            != Some("workspace/inlayHint/refresh")
        {}
    };
    shown(
        "main.tex",
        &[
            "3:28 1",
            "5:17 1",
            "5:31 (1)",
            "5:50 2",
            "5:63 [1, 2]",
            "7:11 [1]",
            "7:26 [2]",
        ],
    );
    e.edit("main.tex", 3, 0, 0, "\\section{New}\n");
    let mut shown = |line: usize, letter: usize, want: &str| loop {
        let at = e.at("main.tex", line, letter);
        let hover = e.ask("textDocument/hover", at);
        let said = hover.get("contents").unwrap().str_field("value").unwrap();
        if said.starts_with(want) {
            return;
        }
        while e.next(said).str_field("method") != Some("workspace/inlayHint/refresh") {}
    };
    shown(6, 10, "One (2, page 1; main.tex, line 5)");
    e.end();
}

#[test]
fn a_paper_is_exported_as_it_is_typed() {
    let Some(host) = ready() else { return };
    let main = "\\documentclass{article}
\\usepackage{graphicx}
\\begin{document}
Saved words.
\\begin{tabular}{ll}Head&Two\\\\a&b\\end{tabular}
\\end{document}
";
    let talk = "\\documentclass{beamer}\\begin{document}\\frame{x}\\end{document}\n";
    let files = [("main.tex", main), ("talk.tex", talk)];
    let mut e = Editor::start("export", Some(&host), &files);
    e.open("main.tex");
    e.edit("main.tex", 3, 0, 5, "Typed");
    let asked = |e: &Editor, file: &str, to: &str| {
        json(&format!(
            r#"{{"command":"flashtex.export","arguments":["{}",{{"to":"{to}"}}]}}"#,
            e.uri(file)
        ))
    };
    let made = |e: &Editor, name: &str| std::fs::read(e.dir.join("doc").join(name)).unwrap();
    for to in ["web", "pages"] {
        let a = asked(&e, "main.tex", to);
        let a = e.ask("workspace/executeCommand", a);
        assert_eq!(a.str_field("uri"), Some(&*e.uri("main.html")));
        assert_eq!(a.get("said"), Some(&Json::Arr(vec![])), "{a}");
        let html = String::from_utf8(made(&e, "main.html")).unwrap();
        assert!(html.contains("Typed words."), "{to}");
    }
    let a = asked(&e, "main.tex", "epub");
    e.ask("workspace/executeCommand", a);
    assert!(made(&e, "main.epub").starts_with(b"PK"));

    // What is left to do, with its place.
    e.edit("main.tex", 3, 0, 0, "\\nosuch ");
    let a = asked(&e, "main.tex", "accessible");
    let a = e.ask("workspace/executeCommand", a);
    assert_eq!(a.str_field("uri"), Some(&*e.uri("main-accessible.pdf")));
    let left = a.get("left").and_then(Json::as_array).unwrap();
    let error = left.iter().find(|l| l.get("line").is_some()).unwrap();
    assert_eq!(error.int_field("line"), Some(3));
    assert_eq!(error.str_field("uri"), Some(&*e.uri("main.tex")));
    assert!(made(&e, "main-accessible.pdf").starts_with(b"%PDF"));
    let table = |left: &[Json]| {
        left.iter()
            .any(|l| l.str_field("kind") == Some("table-headings"))
    };
    assert!(table(left), "{a}");
    let mut a = asked(&e, "main.tex", "accessible");
    if let Some(Json::Arr(l)) = match &mut a {
        Json::Obj(o) => o.iter_mut().map(|(_, v)| v).nth(1),
        _ => None,
    } {
        l[1] = json(r#"{"to":"accessible","headerRows":1}"#);
    }
    let a = e.ask("workspace/executeCommand", a);
    assert!(
        !table(a.get("left").and_then(Json::as_array).unwrap()),
        "{a}"
    );
    assert_eq!(made(&e, "main.tex"), main.as_bytes());

    // What changed since the file as it is saved, and the source to submit.
    let ask = |e: &Editor, what: &str| {
        json(&format!(
            r#"{{"command":"flashtex.export","arguments":["{}",{what}]}}"#,
            e.uri("main.tex")
        ))
    };
    let a = ask(&e, r#"{"to":"compare","with":"main.tex"}"#);
    let a = e.ask("workspace/executeCommand", a);
    assert_eq!(a.str_field("uri"), Some(&*e.uri("main-diff.pdf")));
    let changes = a.get("changes").and_then(Json::as_array).unwrap();
    let one = &changes[0];
    assert_eq!(one.str_field("old"), Some("Saved"), "{a}");
    assert_eq!(one.str_field("new"), Some("Typed"));
    assert_eq!(one.str_field("uri"), Some(&*e.uri("main.tex")));
    assert_eq!(one.int_field("line"), Some(3));
    let a = ask(&e, r#"{"to":"compare","since":"HEAD"}"#);
    let no = e.asked("workspace/executeCommand", a);
    let no = no.get("error").unwrap().str_field("message").unwrap();
    assert!(no.contains("Git"), "{no}");
    e.edit("main.tex", 3, 0, 0, "% a remark\n");
    let a = ask(&e, r#"{"to":"pack"}"#);
    let a = e.ask("workspace/executeCommand", a);
    assert_eq!(a.str_field("uri"), Some(&*e.uri("main.zip")));
    let kinds = |a: &Json| -> Vec<String> {
        let left = a.get("left").and_then(Json::as_array).unwrap();
        (left.iter().filter_map(|l| l.str_field("kind")))
            .map(String::from)
            .collect()
    };
    assert_eq!(kinds(&a), ["warning", "comments", "unused"], "{a}");
    assert!(made(&e, "main.zip").starts_with(b"PK"));
    let a = ask(&e, r#"{"to":"pack","stripComments":true}"#);
    let a = e.ask("workspace/executeCommand", a);
    assert_eq!(kinds(&a), ["warning", "unused"], "{a}");

    // One that cannot be, one that is none, and one that is stopped.
    e.open("talk.tex");
    let why = |m: &Json| {
        let error = m.get("error").unwrap();
        (
            error.int_field("code").unwrap(),
            error.str_field("message").unwrap().to_string(),
        )
    };
    let a = asked(&e, "talk.tex", "web");
    let no = e.asked("workspace/executeCommand", a);
    assert!(why(&no).1.contains("Beamer"), "{no}");
    let a = asked(&e, "talk.tex", "docx");
    let no = e.asked("workspace/executeCommand", a);
    assert!(why(&no).1.contains("docx"), "{no}");
    e.count += 1;
    let id = Json::Int(e.count);
    let a = asked(&e, "talk.tex", "pages");
    e.send(obj([
        ("jsonrpc", s("2.0")),
        ("id", id.clone()),
        ("method", s("workspace/executeCommand")),
        ("params", a),
    ]));
    e.tell("$/cancelRequest", obj([("id", id.clone())]));
    let no = loop {
        let m = e.next("cancel");
        if m.get("method").is_none() && m.get("id") == Some(&id) {
            break m;
        }
    };
    assert_eq!(why(&no).0, -32800);
    assert!(!e.dir.join("doc/talk.html").exists());
    e.end();
}
