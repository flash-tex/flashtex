//! `flashtex preview` end to end: a browser's requests to it, through a
//! built `flashtex-host` and the user's TeX Live (skipped when either is
//! missing, as tests/cli.rs does).

use flashtex_display_list::json::Json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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

fn pdflatex() -> bool {
    let mut dirs: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.push("/Library/TeX/texbin".into());
    dirs.iter().any(|d| d.join("pdflatex").is_file())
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

/// A preview that runs, and its project.
struct Preview {
    dir: PathBuf,
    child: Child,
    port: u16,
    key: String,
}

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Preview {
    fn start(name: &str, host: &Path, main: &str) -> Preview {
        let dir = std::env::temp_dir().join(format!(
            "flashtex-preview-e2e-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // (macOS: /var is a link)
        let dir = std::fs::canonicalize(dir).unwrap();
        std::fs::write(dir.join("paper.tex"), main).unwrap();
        let formats = std::env::temp_dir().join("flashtex-build-e2e-formats");
        let mut child = Command::new(bin())
            .env("FLASHTEX_FORMAT_CACHE_DIR", formats)
            .arg("preview")
            .arg(&dir)
            .args(["--editor", "none", "--host"])
            .arg(host)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut url = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut url)
            .unwrap();
        let rest = url.trim().strip_prefix("http://localhost:").expect(&url);
        let (port, key) = rest.split_once('/').unwrap();
        Preview {
            dir,
            child,
            port: port.parse().unwrap(),
            key: key.trim_end_matches('/').into(),
        }
    }

    /// The status and the body of a request for `path` below the key.
    fn ask(&self, method: &str, path: &str) -> (String, Vec<u8>) {
        self.ask_as("localhost", &format!("{method} /{}/{path}", self.key))
    }

    fn ask_as(&self, host: &str, request: &str) -> (String, Vec<u8>) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
        write!(
            s,
            "{request} HTTP/1.1\r\nHost: {host}:{}\r\n\r\n",
            self.port
        )
        .unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8(all[..end].to_vec()).unwrap();
        (head, all[end + 4..].to_vec())
    }

    fn json(&self, method: &str, path: &str) -> Json {
        let (head, body) = self.ask(method, path);
        assert!(head.starts_with("HTTP/1.1 200"), "{path}: {head}");
        Json::parse(std::str::from_utf8(&body).unwrap()).unwrap()
    }

    fn news(&self) -> News {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
        write!(
            s,
            "GET /{}/news HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
            self.key, self.port
        )
        .unwrap();
        News(BufReader::new(s))
    }

    fn save(&self, text: &str) {
        std::fs::write(self.dir.join("paper.tex"), text).unwrap();
    }
}

struct News(BufReader<TcpStream>);

impl News {
    /// The next `shown` that `is` what the test waits for.
    fn until(&mut self, what: &str, is: impl Fn(&Json) -> bool) -> Json {
        let mut shown = false;
        for _ in 0..10_000 {
            let mut line = String::new();
            assert!(
                self.0.read_line(&mut line).unwrap() > 0,
                "the news ended before: {what}"
            );
            match line.trim_end().split_once(": ") {
                Some(("event", e)) => shown = e == "shown",
                Some(("data", d)) if shown => {
                    let j = Json::parse(d).unwrap();
                    if is(&j) {
                        return j;
                    }
                }
                _ => {}
            }
        }
        panic!("no news of: {what}");
    }
}

fn arr<'a>(j: &'a Json, key: &str) -> &'a [Json] {
    j.get(key).and_then(Json::as_array).unwrap()
}

fn looks(j: &Json, n: usize) -> String {
    arr(j, "pages")[n].as_array().unwrap()[2]
        .as_str()
        .unwrap()
        .into()
}

/// The words over page `n`, and where they start.
fn words(p: &Preview, j: &Json, n: usize) -> Vec<(String, f64, f64)> {
    let over = p.json("GET", &format!("over/{n}/{}", looks(j, n)));
    let number = |v: &Json| match v {
        Json::Num(n) => *n,
        v => v.as_i64().unwrap() as f64,
    };
    (arr(&over, "rows").iter())
        .map(|r| {
            let r = r.as_array().unwrap();
            (r[5].as_str().unwrap().into(), number(&r[0]), number(&r[1]))
        })
        .collect()
}

const PAPER: &str = "\\documentclass{article}
\\usepackage{hyperref}
\\begin{document}
See section \\ref{end} and \\url{https://a.example/b}.

The first page has words on it.
\\newpage
The second page is here.
\\newpage
\\section{Last}\\label{end}
The third page ends it.
\\end{document}
";

#[test]
fn an_edit_is_shown_where_it_was_made() {
    let Some(host) = ready() else { return };
    let p = Preview::start("edit", &host, PAPER);
    let mut news = p.news();
    let three = |j: &Json| arr(j, "pages").len() == 3 && arr(j, "messages").is_empty();
    let was = news.until("three pages, the reference known", three);
    let first = words(&p, &was, 0);
    assert!(
        first
            .iter()
            .any(|w| w.0 == "The first page has words on it."),
        "{first:?}"
    );
    let (head, svg) = p.ask("GET", &format!("page/1/{}", looks(&was, 1)));
    assert!(
        head.contains("image/svg+xml") && head.contains("sandbox"),
        "{head}"
    );
    assert!(String::from_utf8(svg).unwrap().starts_with("<svg "));

    p.save(&PAPER.replace("second page is", "second page, altered, is"));
    let now = news.until("the edit", |j| {
        arr(j, "pages").len() == 3 && looks(j, 1) != looks(&was, 1)
    });
    // Only that page changed, and the browser is told where.
    assert_eq!(
        (looks(&now, 0), looks(&now, 2)),
        (looks(&was, 0), looks(&was, 2))
    );
    let at = now.get("edited").and_then(Json::as_array).expect("a place");
    assert_eq!(at[0].as_i64(), Some(1));
    let second = words(&p, &now, 1);
    assert_eq!(second[0].0, "The second page, altered, is here.");
    // What a page looked like before is no longer to be had for the first time.
    let (head, _) = p.ask("GET", "page/1/0123456789abcdef01234567");
    assert!(head.starts_with("HTTP/1.1 410"), "{head}");

    // A place on the page is a line of the source, and a link a page.
    let (_, x, y) = second[0];
    let source = p.json("POST", &format!("source/1?x={}&y={}", x + 20.0, y - 3.0));
    assert_eq!(source.str_field("file"), Some("paper.tex"));
    assert_eq!(source.int_field("line"), Some(8));
    assert_eq!(
        source.str_field("text"),
        Some("The second page, altered, is here.")
    );
    assert_eq!(source.get("opened"), Some(&Json::Null));
    let over = p.json("GET", &format!("over/0/{}", looks(&now, 0)));
    let links: Vec<&Json> = (arr(&over, "links").iter())
        .map(|l| &l.as_array().unwrap()[4])
        .collect();
    assert!(
        links.contains(&&Json::Str("https://a.example/b".into())),
        "{links:?}"
    );
    let n = links
        .iter()
        .find_map(|l| l.as_i64())
        .expect("the reference");
    let to = p.json("GET", &format!("link/0/{n}"));
    assert_eq!(to.as_array().unwrap()[0].as_i64(), Some(2));

    // Nothing was written into the project.
    let left: Vec<_> = std::fs::read_dir(&p.dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left, ["paper.tex"]);
}

#[test]
fn an_error_is_told_and_the_last_pages_stay() {
    let Some(host) = ready() else { return };
    let p = Preview::start("error", &host, PAPER);
    let mut news = p.news();
    let was = news.until("three pages", |j| arr(j, "pages").len() == 3);
    p.save(&PAPER.replace("The second", "\\nosuch{} The second"));
    let bad = news.until("the error", |j| !arr(j, "messages").is_empty());
    let m = &arr(&bad, "messages")[0];
    assert_eq!(m.get("error"), Some(&Json::Bool(true)));
    assert_eq!(m.str_field("text"), Some("Undefined control sequence."));
    assert_eq!(m.str_field("at"), Some("paper.tex:8"));
    let source = p.json("POST", "message/0");
    assert_eq!(source.int_field("line"), Some(8));

    // TeX stops before any page: the ones there were are still shown.
    p.save(&PAPER.replace("{hyperref}", "{hyperref,no-such-package}"));
    let old = news.until("no pages", |j| j.get("old") == Some(&Json::Bool(true)));
    assert_eq!(arr(&old, "pages").len(), 3);
    assert!(arr(&old, "messages")
        .iter()
        .any(|m| m.str_field("text").unwrap().contains("no-such-package")));
    let words = words(&p, &old, 2);
    let (_, x, y) = words.iter().find(|w| w.0.contains("third")).unwrap();
    let source = p.json("POST", &format!("source/2?x={x}&y={y}"));
    assert_eq!(source.int_field("line"), Some(11));

    p.save(PAPER);
    let back = news.until("the pages again", |j| {
        j.get("old") == Some(&Json::Bool(false))
    });
    assert_eq!(looks(&back, 1), looks(&was, 1));
}

/// What bibtex found stays while the paper is edited, though it does not run
/// again, and goes when it finds nothing more.
#[test]
fn what_bibtex_found_is_told() {
    let Some(host) = ready() else { return };
    let paper = "\\documentclass{article}\n\\begin{document}\nOne \\cite{a}.\n\\bibliographystyle{plain}\n\\bibliography{refs}\n\\end{document}\n";
    let p = Preview::start("bib", &host, PAPER);
    let bib = |journal: &str| {
        let entry = format!("@article{{a, author={{A. A}}, title={{T}}, year=2020{journal}}}\n");
        std::fs::write(p.dir.join("refs.bib"), entry).unwrap();
    };
    let mut news = p.news();
    news.until("the pages", |j| arr(j, "pages").len() == 3);
    bib("");
    p.save(paper);
    let said = |j: &Json| {
        let told = arr(j, "messages").iter();
        told.filter(|m| m.str_field("text").unwrap().contains("empty journal"))
            .count()
    };
    let was = news.until("bibtex's warning", |j| said(j) > 0);
    assert_eq!(said(&was), 1);
    p.save(&paper.replace("One", "Two"));
    let version = was.int_field("version");
    let now = news.until("the edit", |j| {
        arr(j, "pages").len() == 1 && j.int_field("version") > version && !looks(j, 0).is_empty()
    });
    assert_eq!(said(&now), 1);
    bib(", journal={J}");
    news.until("no warning", |j| said(j) == 0);
}

#[test]
fn only_who_has_the_address_is_answered() {
    let Some(host) = ready() else { return };
    let p = Preview::start("key", &host, PAPER);
    let (head, body) = p.ask("GET", "");
    assert!(
        head.starts_with("HTTP/1.1 200") && head.contains("default-src 'none'"),
        "{head}"
    );
    assert!(head.contains("Referrer-Policy: no-referrer"), "{head}");
    assert!(String::from_utf8(body)
        .unwrap()
        .contains("<h1>paper.tex</h1>"));
    for path in [
        "/",
        "/news",
        "/0123456789abcdef0123456789abcdef/",
        "/0123456789abcdef0123456789abcdef/pdf",
    ] {
        let (head, body) = p.ask_as("localhost", &format!("GET {path}"));
        assert!(head.starts_with("HTTP/1.1 404"), "{path}: {head}");
        assert!(!String::from_utf8_lossy(&body).contains(&p.key));
    }
    // A name that was made to point here is another site's.
    let (head, _) = p.ask_as("evil.example", &format!("GET /{}/", p.key));
    assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    // What opens an editor is not a link's to do.
    let (head, _) = p.ask("GET", "source/0?x=1&y=1");
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
}

/// Slides without beamer, which not every TeX Live has.
const TALK: &str = "\\documentclass{article}
\\usepackage[paperwidth=16cm,paperheight=9cm,margin=1cm]{geometry}
\\let\\frame\\relax\\newenvironment{frame}{\\clearpage}{}\\newcommand\\note[1]{}
\\begin{document}
\\begin{frame} One \\note{Say \\emph{hello}.} \\end{frame}
\\begin{frame} Two \\end{frame}
\\note{After it.}
\\end{document}
";

#[test]
fn a_talks_notes_follow_the_edits() {
    let Some(host) = ready() else { return };
    let p = Preview::start("talk", &host, TALK);
    let mut news = p.news();
    let was = news.until("two slides", |j| arr(j, "pages").len() == 2);
    let notes = || p.json("GET", "notes").to_string();
    assert_eq!(notes(), r#"["Say hello.","After it."]"#);
    p.save(&TALK.replace(" Two ", " Two, longer, \\note{In it.}"));
    news.until("the edit", |j| looks(j, 1) != looks(&was, 1));
    assert_eq!(notes(), "[\"Say hello.\",\"In it.\\n\\nAfter it.\"]");
    // The page has all it takes to show them, under its own policy.
    let (head, page) = p.ask("GET", "");
    let page = String::from_utf8(page).unwrap();
    assert!(page.contains("function presenting(") && page.contains("id=\"bar\""));
    let nonce = head.split_once("script-src 'nonce-").unwrap().1;
    let nonce = nonce.split_once('\'').unwrap().0;
    assert_eq!(page.matches(&format!("nonce=\"{nonce}\"")).count(), 2);
}

#[test]
fn the_pdf_is_the_one_a_build_writes() {
    let Some(host) = ready() else { return };
    // (without the time in it)
    let paper = PAPER.replace(
        "\\begin{document}",
        "\\pdfinfoomitdate1 \\pdftrailerid{} \\pdfsuppressptexinfo-1\n\\begin{document}",
    );
    let p = Preview::start("pdf", &host, &paper);
    p.news()
        .until("three pages", |j| arr(j, "pages").len() == 3);
    let (head, pdf) = p.ask("GET", "pdf");
    assert!(head.contains("filename=\"paper.pdf\""), "{head}");
    let built = p.dir.with_extension("built.pdf");
    let made = Command::new(bin())
        .env(
            "FLASHTEX_FORMAT_CACHE_DIR",
            std::env::temp_dir().join("flashtex-build-e2e-formats"),
        )
        .arg("build")
        .arg(&p.dir)
        .arg("-o")
        .arg(&built)
        .arg("--host")
        .arg(&host)
        .output()
        .unwrap();
    let want = std::fs::read(&built);
    let _ = std::fs::remove_file(&built);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    assert!(pdf == want.unwrap(), "the two PDFs differ");
}
