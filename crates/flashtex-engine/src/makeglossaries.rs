//! makeglossaries in-process (#2704): what TeX Live 2026's `makeglossaries`
//! (the glossaries package's Perl script, version 4.7 of 2025-05-14,
//! `texmf-dist/scripts/glossaries/makeglossaries`) does in its makeindex
//! mode, with the engine's own makeindex (`crate::makeindex`), so a
//! document using `\makeglossaries` needs neither Perl nor a TeX Live
//! program.
//!
//! The script's steps are kept, in its order and with its messages, files
//! and exit statuses (the subroutines keep their names: [`Mg::scan_aux`],
//! [`Mg::run_app`], [`Mg::makeindex`], [`encap_overrides`]):
//!
//! * `scan_aux` reads `NAME.aux` (and the `.aux` files it `\@input`s) for
//!   `\@newglossary{type}{log}{out}{in}`, `\@istfilename`, `\@glsorder`,
//!   `\@gls@extramakeindexopts`, `\glsxtr@makeglossaries` (a subset of the
//!   types), `\@gls@reference` (`\makenoidxglossaries`: an error) and
//!   `\glsxtr@resource` (bib2gls); its Perl patterns are matched here by
//!   hand, with the same leftmost, greedy answers.
//! * For each type (or only the one whose input extension was given): an
//!   input that does not exist is skipped, an empty one gets an output of
//!   `\null` and a transcript saying so, any other is
//!   `makeindex [-l] [extra] -s IST -t LOG -o OUT IN`.
//! * `run_app`'s reading of makeindex's output and transcript, the
//!   transcript it appends to after a failure, and the diagnosis
//!   (`Index style file ... not found`, `Unknown specifier ;`).
//! * The repair of clashing formats ("multiple encaps"), of illegal page
//!   numbers and of commands in a location (4.50): the input is read,
//!   entries merged or mended and written back, and makeindex runs again.
//!   As in the script (`my $multiencaps = $repairencaps and (...)`, where
//!   `and` binds after `=`), the first run's repair starts whenever
//!   makeindex warned at all.
//!
//! Not built: xindy (its style is a program, and the hosts refuse it before
//! this runs), and the options latexmk never passes (`-o`, `-t`, `-s`,
//! `-p`, `-d`, `-x`, `-m`, `-L`, `-C`, `-i`, `-r`, `-c`, `-g`, `-k`):
//! asked for, they are refused with status 255.
//!
//! **Names.** The script pastes names from the `.aux` into a shell command
//! between double quotes. Here there is no shell, so a name the shell would
//! have read differently (`"`, `$`, `` ` ``, `\`) is refused, and so is
//! one with a directory: every file the run reads or writes is in its
//! directory ([`Host::dir`]).

use std::path::{Path, PathBuf};

/// The version this follows, as the script prints it.
pub const VERSION: &[u8] = b"4.7 (2025-05-14)";

/// The result of [`run`] when the script would never end: a repair that
/// keeps finding what to mend.
pub const LOOPS_FOREVER: i32 = flashtex_makeindex::LOOPS_FOREVER;

/// What the script asks of its surroundings.
pub trait Host {
    /// The directory relative names are opened in (the script's working
    /// directory); `None` is the process's.
    fn dir(&self) -> Option<&Path>;
    /// makeindex with these arguments, its standard output and error into
    /// `term` (the script's `2>&1 |`): its exit status, or a negative one
    /// where the C program would have died of a signal
    /// ([`flashtex_makeindex::run`]).
    fn makeindex(&mut self, args: &[Vec<u8>], term: &mut Vec<u8>) -> i32;
}

/// The engine's makeindex in a directory (`None`: the process's).
pub struct DirHost {
    pub dir: Option<PathBuf>,
}

impl Host for DirHost {
    fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }
    fn makeindex(&mut self, args: &[Vec<u8>], term: &mut Vec<u8>) -> i32 {
        crate::makeindex::run_captured(self.dir.as_deref(), args, term)
    }
}

/// `makeglossaries ARGS` in the process's working directory, its output
/// on standard output: its exit status (a child's, as the Unicode host runs
/// tools: `--run-tool flashtex:makeglossaries`).
pub fn run_in_process(args: &[String]) -> i32 {
    let (status, term) = run(args, &mut DirHost { dir: None });
    use std::io::Write;
    let _ = std::io::stdout().write_all(&term);
    if status < 0 {
        -1
    } else {
        status
    }
}

/// `makeglossaries ARGS`: its exit status (or [`LOOPS_FOREVER`]) and what
/// it printed (standard output and error together).
pub fn run(args: &[String], host: &mut dyn Host) -> (i32, Vec<u8>) {
    let mut mg = Mg {
        host,
        term: vec![],
        quiet: false,
        dont_exec: false,
        letter: false,
        opt_l: false,
        fix_encap_clash: true,
        exttype: vec![],
        istfile: None,
        glslist: vec![],
        extra: vec![],
        bib2gls: false,
        depth: 0,
    };
    let status = match mg.main(args) {
        Ok(()) => 0,
        Err(Die(code)) => code,
    };
    (status, mg.term)
}

/// The script ends (`die`, or a status of ours); what it said is printed.
struct Die(i32);

type R<T> = Result<T, Die>;

/// One glossary type: its transcript's, output's and input's extensions.
#[derive(Clone)]
struct Exts {
    log: Vec<u8>,
    out: Vec<u8>,
    inp: Vec<u8>,
}

struct Mg<'a> {
    host: &'a mut dyn Host,
    term: Vec<u8>,
    quiet: bool,
    dont_exec: bool,
    letter: bool,
    opt_l: bool,
    fix_encap_clash: bool,
    /// `%exttype`, in the order the types were declared (a Perl hash has
    /// none of its own; any order is one the script could take).
    exttype: Vec<(Vec<u8>, Exts)>,
    istfile: Option<Vec<u8>>,
    glslist: Vec<u8>,
    extra: Vec<u8>,
    bib2gls: bool,
    /// Nesting: `\@input` in `scan_aux`, and repairs in `makeindex`.
    depth: usize,
}

/// Perl's truth of a string: neither empty nor `"0"`.
fn truthy(s: &[u8]) -> bool {
    !s.is_empty() && s != b"0"
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// `\s` (Perl, bytes).
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn find(h: &[u8], n: &[u8], from: usize) -> Option<usize> {
    if from > h.len() || n.len() > h.len() - from {
        return None;
    }
    (from..=h.len() - n.len()).find(|&i| &h[i..i + n.len()] == n)
}

fn contains(h: &[u8], n: &[u8]) -> bool {
    find(h, n, 0).is_some()
}

/// The lines of `d`, each with its `\n` (Perl's `<FH>`).
fn lines(d: &[u8]) -> Vec<&[u8]> {
    d.split_inclusive(|&c| c == b'\n').collect()
}

/// A line without its final `\n`: where a pattern's `$` (and `.`) stop.
fn chomp(l: &[u8]) -> &[u8] {
    l.strip_suffix(b"\n").unwrap_or(l)
}

/// `/HEAD\s*\{([^}]*)\}/` (`+` with `nonempty`): the leftmost answer.
fn braced_after(l: &[u8], head: &[u8], nonempty: bool) -> Option<Vec<u8>> {
    let mut from = 0;
    while let Some(p) = find(l, head, from) {
        from = p + 1;
        let mut i = p + head.len();
        while i < l.len() && is_space(l[i]) {
            i += 1;
        }
        if l.get(i) != Some(&b'{') {
            continue;
        }
        let Some(e) = l[i + 1..].iter().position(|&c| c == b'}') else {
            continue;
        };
        if nonempty && e == 0 {
            continue;
        }
        return Some(l[i + 1..i + 1 + e].to_vec());
    }
    None
}

/// `/HEAD\s*\{([^}]+)\}\{([^}]*)\}/`.
fn two_braced(l: &[u8], head: &[u8]) -> bool {
    let mut from = 0;
    while let Some(p) = find(l, head, from) {
        from = p + 1;
        let mut i = p + head.len();
        while i < l.len() && is_space(l[i]) {
            i += 1;
        }
        if l.get(i) != Some(&b'{') {
            continue;
        }
        let Some(e) = l[i + 1..].iter().position(|&c| c == b'}') else {
            continue;
        };
        let j = i + 1 + e + 1;
        if e > 0 && l.get(j) == Some(&b'{') && l[j + 1..].contains(&b'}') {
            return true;
        }
    }
    false
}

/// `/HEAD\{(.*)\}/`: from the leftmost HEAD to the line's last `}`.
fn greedy_after(l: &[u8], head: &[u8]) -> Option<Vec<u8>> {
    let l = chomp(l);
    let p = find(l, head, 0)?;
    let a = p + head.len();
    let e = l.iter().rposition(|&c| c == b'}')?;
    (e >= a).then(|| l[a..e].to_vec())
}

/// `/\\\@newglossary\s*\{(.*)\}\{(.*)\}\{(.*)\}\{(.*)\}/`: the groups end
/// at the last three `}{` before the line's last `}`, greedily.
fn newglossary(l: &[u8]) -> Option<[Vec<u8>; 4]> {
    let l = chomp(l);
    let p = find(l, b"\\@newglossary", 0)?;
    let mut i = p + 13;
    while i < l.len() && is_space(l[i]) {
        i += 1;
    }
    if l.get(i) != Some(&b'{') {
        return None;
    }
    let a = i + 1;
    let last = l.iter().rposition(|&c| c == b'}')?;
    let seps: Vec<usize> = (a..l.len().saturating_sub(1))
        .filter(|&j| l[j] == b'}' && l[j + 1] == b'{' && j + 2 <= last)
        .collect();
    if seps.len() < 3 {
        return None;
    }
    let [e1, e2, e3] = [
        seps[seps.len() - 3],
        seps[seps.len() - 2],
        seps[seps.len() - 1],
    ];
    Some([
        l[a..e1].to_vec(),
        l[e1 + 2..e2].to_vec(),
        l[e2 + 2..e3].to_vec(),
        l[e3 + 2..last].to_vec(),
    ])
}

/// A name the script would have given makeindex, or opened, as it is: no
/// directory, and nothing a shell reads inside double quotes.
fn plain(name: &[u8]) -> bool {
    !name.is_empty()
        && name != b"."
        && name != b".."
        && !name
            .iter()
            .any(|c| matches!(c, b'/' | b'\\' | b'"' | b'$' | b'`' | 0 | b'\n'))
}

impl Mg<'_> {
    fn print(&mut self, b: &[u8]) {
        self.term.extend_from_slice(b);
    }

    /// `die MESSAGE` with the status Perl's `die` would leave.
    fn die<T>(&mut self, code: i32, msg: &[u8]) -> R<T> {
        self.print(msg);
        Err(Die(code))
    }

    fn path(&self, name: &[u8]) -> PathBuf {
        #[cfg(unix)]
        let p = {
            use std::os::unix::ffi::OsStrExt;
            PathBuf::from(std::ffi::OsStr::from_bytes(name))
        };
        #[cfg(not(unix))]
        let p = PathBuf::from(String::from_utf8_lossy(name).into_owned());
        match self.host.dir() {
            Some(d) if p.is_relative() => d.join(p),
            _ => p,
        }
    }

    /// Perl's `open FH, NAME` and `<FH>`: the bytes, or `$!`.
    fn read(&self, name: &[u8]) -> Result<Vec<u8>, String> {
        match flashtex_makeindex::read_input(&self.path(name)) {
            Some(Ok(d)) => Ok(d),
            Some(Err(e)) => Err(e),
            None => Err("No such file or directory".into()),
        }
    }

    fn write(&self, name: &[u8], d: &[u8], append: bool) -> Result<(), String> {
        let mut o = std::fs::OpenOptions::new();
        o.create(true);
        if append {
            o.append(true);
        } else {
            o.write(true).truncate(true);
        }
        use std::io::Write;
        o.open(self.path(name))
            .and_then(|mut f| f.write_all(d))
            .map_err(|e| e.to_string())
    }

    /// Perl's `-e`.
    fn exists(&self, name: &[u8]) -> bool {
        std::fs::metadata(self.path(name)).is_ok()
    }

    fn refuse<T>(&mut self, name: &[u8]) -> R<T> {
        let m = cat(&[
            b"makeglossaries (FlashTeX): refusing the file name `",
            name,
            b"' (a directory, or what a shell would read as more than a name)\n",
        ]);
        self.die(255, &m)
    }

    fn main(&mut self, args: &[String]) -> R<()> {
        // getopts('s:o:t:p:L:C:ilqQkrcgnd:x:m:e'), the switches latexmk and
        // the hosts use
        let mut files = vec![];
        let mut opts = true;
        for a in args {
            let b = a.as_bytes();
            if opts && b == b"--" {
                opts = false;
                continue;
            }
            if opts && b.len() > 1 && b[0] == b'-' {
                for &c in &b[1..] {
                    match c {
                        b'q' => self.quiet = true,
                        b'Q' => {}
                        b'n' => self.dont_exec = true,
                        b'l' => self.opt_l = true,
                        b'e' => self.fix_encap_clash = false,
                        _ => {
                            let m = cat(&[
                                b"makeglossaries (FlashTeX): option -",
                                &[c],
                                b" is not built in\n",
                            ]);
                            return self.die(255, &m);
                        }
                    }
                }
                continue;
            }
            opts = false;
            files.push(b.to_vec());
        }
        if files.len() != 1 {
            return self.die(
                255,
                b"makeglossaries: Need exactly one file argument.\n\
                  Use `makeglossaries --help' for help.\n",
            );
        }
        if !self.quiet {
            let m = cat(&[b"makeglossaries version ", VERSION, b"\n"]);
            self.print(&m);
        }
        let arg = files.pop().unwrap_or_default();
        // m/^(.*?)(?:\.([^\.]*))?$/: the extension is what follows the
        // last `.`, `aux` when there is none (4.7)
        let (mut name, ext) = match arg.iter().rposition(|&c| c == b'.') {
            Some(i) => (arg[..i].to_vec(), arg[i + 1..].to_vec()),
            None => (arg.clone(), vec![]),
        };
        let mut ext = if truthy(&ext) { ext } else { b"aux".to_vec() };
        // 4.7: dots in the base name, and `.aux` given. `$name=~m/\.aux$/i`
        // names the .aux itself; otherwise a `NAME.aux` that is missing
        // where `ARG.aux` is there takes ARG whole as the base name
        // (`thesis.v2`)
        let auxname = if arg.len() >= 4 && arg[arg.len() - 4..].eq_ignore_ascii_case(b".aux") {
            arg.clone()
        } else {
            let aux = cat(&[&name, b".aux"]);
            let whole = cat(&[&arg, b".aux"]);
            if plain(&name) && !self.exists(&aux) && plain(&arg) && self.exists(&whole) {
                name = arg.clone();
                ext = b"aux".to_vec();
                whole
            } else {
                aux
            }
        };
        if ext.eq_ignore_ascii_case(b"tex") {
            let m = cat(&[
                b"Don't pass the tex file to makeglossaries:\n\
                  either omit the extension or use aux to make all the glossaries, \
                  or specify one of the glossary files, e.g. ",
                &arg,
                b".glo, to make just that glossary.\n",
            ]);
            return self.die(255, &m);
        }
        // (`$ext`: none for `aux`, compared as written)
        let ext = if ext == b"aux" { vec![] } else { ext };
        if !plain(&name) {
            return self.refuse(&name);
        }
        let aux = cat(&[&name, b".aux"]);
        if !self.exists(&auxname) {
            let m = cat(&[
                b"Auxiliary file '",
                &auxname,
                b"' doesn't exist. Have you run LaTeX?\n",
            ]);
            return self.die(2, &m);
        }
        self.letter = self.opt_l;
        self.scan_aux(&name)?;
        let Some(ist) = self.istfile.clone() else {
            let m = if self.bib2gls {
                cat(&[
                    b"Found \\glsxtr@resource in '",
                    &aux,
                    b"',\nbut not found \\@istfilename.\n\
                      You need to run bib2gls not makeglossaries.\n\
                      If you have used record=alsoindex or record=hybrid\n\
                      then add \\makeglossaries to your preamble.\n",
                ])
            } else {
                cat(&[
                    b"No \\@istfilename found in '",
                    &aux,
                    b"'.\nDid your LaTeX run fail?\n\
                      Did your LaTeX run produce any output?\n\
                      Did you remember to use \\makeglossaries?\n",
                ])
            };
            return self.die(255, &m);
        };
        let mut mkidxopts = vec![];
        if self.letter {
            mkidxopts.extend_from_slice(b" -l");
        }
        if truthy(&self.extra) {
            mkidxopts.push(b' ');
            let extra = self.extra.clone();
            mkidxopts.extend_from_slice(&extra);
        }
        // (unquoted in the script's command: words, and nothing else)
        if !mkidxopts
            .iter()
            .all(|&c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'\t' | b'-'))
        {
            return self.refuse(&mkidxopts);
        }
        // /\.xdy\Z/
        if chomp(&ist).ends_with(b".xdy") {
            return self.die(
                255,
                b"makeglossaries (FlashTeX): xindy is not built in \
                  (its style file is a program)\n",
            );
        }
        if !plain(&ist) {
            return self.refuse(&ist);
        }
        let types: Vec<Vec<u8>> = if truthy(&self.glslist) {
            let mut v: Vec<Vec<u8>> = self
                .glslist
                .split(|&c| c == b',')
                .map(<[u8]>::to_vec)
                .collect();
            // (split drops trailing empty fields)
            while v.last().is_some_and(|t| t.is_empty()) {
                v.pop();
            }
            v
        } else {
            self.exttype.iter().map(|(t, _)| t.clone()).collect()
        };
        let get = |mg: &Self, t: &[u8]| {
            mg.exttype
                .iter()
                .find(|(k, _)| k == t)
                .map(|(_, e)| e.clone())
        };
        if !ext.is_empty() {
            // only the glossary whose input is NAME.EXT
            let Some(this) = types
                .iter()
                .filter_map(|t| get(self, t))
                .find(|e| e.inp == ext)
            else {
                let m = cat(&[
                    b"The file extension '",
                    &ext,
                    b"' doesn't correspond to any\n\
                      known glossary extension. Try running makeglossaries\n\
                      without an extension, e.g. makeglossaries \"",
                    &name,
                    b"\".\n",
                ]);
                return self.die(255, &m);
            };
            for e in [&this.log, &this.out] {
                if !plain(&cat(&[&name, b".", e])) {
                    return self.refuse(e);
                }
            }
            let outfile = cat(&[&name, b".", &this.out]);
            let transcript = cat(&[&name, b".", &this.log]);
            if !self.dont_exec {
                let _ = std::fs::remove_file(self.path(&transcript));
            }
            let input = cat(&[&name, b".", &ext]);
            let fix = self.fix_encap_clash;
            self.makeindex(&input, &outfile, &transcript, &ist, &mkidxopts, fix)?;
            let omitted = types.len() as i64 - 1;
            if !self.quiet {
                if omitted == 1 {
                    self.print(b"1 glossary ignored.\n");
                } else if omitted > 1 {
                    let m = format!("{omitted} glossaries ignored.\n");
                    self.print(m.as_bytes());
                }
            }
            return Ok(());
        }
        for t in types {
            let Some(this) = get(self, &t) else {
                // `%{$exttype{$type}}` of a type the .aux did not declare
                return self.die(
                    255,
                    b"Can't use an undefined value as a HASH reference at \
                      makeglossaries line 597.\n",
                );
            };
            for e in [&this.log, &this.out, &this.inp] {
                if !plain(&cat(&[&name, b".", e])) {
                    return self.refuse(e);
                }
            }
            let input = cat(&[&name, b".", &this.inp]);
            let outfile = cat(&[&name, b".", &this.out]);
            if !self.exists(&input) {
                if !self.quiet {
                    let m = cat(&[
                        b"Warning: File '",
                        &input,
                        b"' doesn't exist.\n*** Skipping glossary '",
                        &t,
                        b"'. ***\n",
                    ]);
                    self.print(&m);
                }
                continue;
            }
            let data = match self.read(&input) {
                Ok(d) => d,
                Err(e) => {
                    if !self.quiet {
                        let m = cat(&[
                            b"Warning: No read access for '",
                            &input,
                            b"' ",
                            e.as_bytes(),
                            b"\n*** Skipping glossary '",
                            &t,
                            b"'. ***\n",
                        ]);
                        self.print(&m);
                    }
                    continue;
                }
            };
            let transcript = cat(&[&name, b".", &this.log]);
            if data.is_empty() {
                let mut m = cat(&[
                    b"Warning: File '",
                    &input,
                    b"' is empty.\nHave you used any entries defined in glossary '",
                    &t,
                    b"'?\n",
                ]);
                if t == b"main" {
                    m.extend_from_slice(
                        b"Remember to use package option 'nomain' if you\n\
                          don't want to use the main glossary.\n",
                    );
                }
                if !self.quiet {
                    self.print(&m);
                }
                let _ = self.write(&transcript, &m, false);
                if let Err(e) = self.write(&outfile, b"\\null\n", false) {
                    let w = cat(&[b"Unable to create '", &outfile, b"' ", e.as_bytes(), b"\n"]);
                    self.print(&w);
                }
                continue;
            }
            if !self.dont_exec {
                let _ = std::fs::remove_file(self.path(&transcript));
            }
            let fix = self.fix_encap_clash;
            self.makeindex(&input, &outfile, &transcript, &ist, &mkidxopts, fix)?;
        }
        Ok(())
    }

    /// `scan_aux`: what `NAME.aux` (and the `.aux` files it inputs) says.
    fn scan_aux(&mut self, name: &[u8]) -> R<()> {
        let aux = cat(&[name, b".aux"]);
        let d = match self.read(&aux) {
            Ok(d) => d,
            Err(e) => {
                let m = cat(&[b"Unable to open ", &aux, b": ", e.as_bytes(), b"\n"]);
                self.print(&m);
                return Ok(());
            }
        };
        for l in lines(&d) {
            if contains(l, b"\\@gls@reference") && !truthy(&self.glslist) {
                return self.die(
                    255,
                    b"Your document has used \\makenoidxglossaries\n\
                      You don't need makeindex or xindy.\n",
                );
            }
            if let Some(list) = greedy_after(l, b"\\glsxtr@makeglossaries{") {
                if !self.quiet {
                    let m = cat(&[b"only processing subset '", &list, b"'\n"]);
                    self.print(&m);
                }
                self.glslist = list;
            } else if let Some(inc) = input_aux(l) {
                // (the script follows every `\@input`; a name with `..` or
                // from the root, or past 64 levels, is not followed)
                let ok = !inc.starts_with(b"/")
                    && !inc.split(|&c| c == b'/').any(|c| c == b"..")
                    && self.depth < 64;
                if ok {
                    self.depth += 1;
                    let r = self.scan_aux(&inc);
                    self.depth -= 1;
                    r?;
                }
                continue;
            } else if let Some([t, log, out, inp]) = newglossary(l) {
                if !self.quiet {
                    let m = cat(&[
                        b"added glossary type '",
                        &t,
                        b"' (",
                        &log,
                        b",",
                        &out,
                        b",",
                        &inp,
                        b")\n",
                    ]);
                    self.print(&m);
                }
                let e = Exts { log, out, inp };
                match self.exttype.iter_mut().find(|(k, _)| *k == t) {
                    Some((_, x)) => *x = e,
                    None => self.exttype.push((t, e)),
                }
            } else if let Some(mut ist) = braced_after(l, b"\\@istfilename", false) {
                // s/^"(.*)"\.(ist|xdy)$/$1.$2/ (pdfTeX's quotes around a
                // jobname with a space)
                let s = chomp(&ist);
                if s.len() >= 6
                    && s[0] == b'"'
                    && (s.ends_with(b"\".ist") || s.ends_with(b"\".xdy"))
                {
                    let n = s.len();
                    ist = cat(&[&s[1..n - 5], &s[n - 4..]]);
                }
                self.istfile = Some(ist);
            } else if two_braced(l, b"\\@xdylanguage") || two_braced(l, b"\\@gls@codepage") {
                // xindy's: nothing for makeindex
            } else if let Some(o) = greedy_after(l, b"\\@gls@extramakeindexopts{") {
                self.extra.extend_from_slice(&o);
            } else if contains(l, b"\\glsxtr@resource") {
                self.bib2gls = true;
            }
            if !self.opt_l {
                if let Some(o) = braced_after(l, b"\\@glsorder", true) {
                    self.letter = match &o[..] {
                        b"word" => false,
                        b"letter" => true,
                        _ => {
                            if !self.quiet {
                                let m = cat(&[
                                    b"Unknown ordering '",
                                    &o,
                                    b"'\nAssuming word ordering\n",
                                ]);
                                self.print(&m);
                            }
                            false
                        }
                    };
                }
            }
        }
        Ok(())
    }

    /// `run_app`: makeindex, what it printed, and what its transcript says:
    /// (warnings, errno).
    fn run_app(&mut self, appargs: &[u8], argv: &[Vec<u8>], trans: &[u8]) -> R<(Vec<u8>, i32)> {
        let quiet = self.quiet;
        if self.dont_exec || !quiet {
            let m = cat(&[b"makeindex ", appargs, b"\n"]);
            self.print(&m);
        }
        let (mut warnings, mut errno, mut log) = (vec![], 0, vec![]);
        let mut out = vec![];
        let status = self.host.makeindex(argv, &mut out);
        if status == flashtex_makeindex::LOOPS_FOREVER {
            // (the C program would never have ended, nor the script)
            return Err(Die(LOOPS_FOREVER));
        }
        for l in lines(&out) {
            if !quiet {
                self.print(l);
            }
            if contains(l, b"WARNING:") {
                warnings.extend_from_slice(l);
            }
            log.extend_from_slice(l);
        }
        if status != 0 {
            // `$? >> 8`: the exit code (0 for a child killed by a signal)
            errno = status.max(0);
            if !self.exists(trans) {
                log.extend_from_slice(b"\nmakeindex didn't create a transcript.\n");
                log.extend_from_slice(
                    b"Check that makeindex has been installed and\nis on your system's PATH.\n",
                );
                match std::env::var_os("PATH") {
                    Some(p) => {
                        log.extend_from_slice(b"Your PATH environment variable is set to: \n");
                        log.extend_from_slice(p.to_string_lossy().as_bytes());
                        log.push(b'\n');
                    }
                    None => log.extend_from_slice(
                        b"I'm sorry, I can't detect your PATH environment variable\n",
                    ),
                }
                log.extend_from_slice(b"Try manually running:\n\"makeindex\" ");
                log.extend_from_slice(appargs);
                log.push(b'\n');
            }
            let mut t = cat(&[
                b"\n\n*** Unable to execute: '\"makeindex\" ",
                appargs,
                b"' ***\n\n",
                format!("Failed with error code {errno}.\n\n").as_bytes(),
            ]);
            if truthy(&log) {
                t.extend_from_slice(b"Status report:\n\n");
                t.extend_from_slice(&log);
                t.push(b'\n');
            }
            if truthy(&warnings) {
                t.extend_from_slice(b"Warnings:\n\n");
                t.extend_from_slice(&warnings);
                t.push(b'\n');
            }
            if let Err(e) = self.write(trans, &t, true) {
                let m = cat(&[b"Unable to open '", trans, b"' ", e.as_bytes(), b"\n"]);
                self.print(&m);
            }
        }
        let (accepted, rejected) = accepted_rejected(&log).unwrap_or((1, 0));
        if accepted == 0
            || rejected > 0
            || first_warnings_count(&log).is_some_and(|n| n != b"0")
            || contains(&log, b"not found")
        {
            if let Ok(d) = self.read(trans) {
                let ls = lines(&d);
                let mut i = 0;
                while i < ls.len() {
                    let l = ls[i];
                    if style_not_found(l) {
                        errno = 3;
                        break;
                    } else if contains(l, b"Unknown specifier ;") {
                        errno = 2;
                        break;
                    } else if warning_line(l) || l.starts_with(b"!! Input index error") {
                        warnings.extend_from_slice(l);
                        if let Some(n) = ls.get(i + 1) {
                            warnings.extend_from_slice(n);
                            i += 1;
                        }
                    }
                    i += 1;
                }
            }
        }
        Ok((warnings, errno))
    }

    /// The script's `makeindex` subroutine: run it, die on failure, and
    /// mend the input and run it again after the warnings it can mend.
    fn makeindex(
        &mut self,
        input: &[u8],
        out: &[u8],
        trans: &[u8],
        ist: &[u8],
        rest: &[u8],
        repair_encaps: bool,
    ) -> R<()> {
        let appargs = cat(&[
            rest,
            b" -s \"",
            ist,
            b"\" -t \"",
            trans,
            b"\" -o \"",
            out,
            b"\" \"",
            input,
            b"\"",
        ]);
        let mut argv: Vec<Vec<u8>> = rest
            .split(|c| is_space(*c))
            .filter(|w| !w.is_empty())
            .map(<[u8]>::to_vec)
            .collect();
        for (o, v) in [(&b"-s"[..], ist), (b"-t", trans), (b"-o", out)] {
            argv.push(o.to_vec());
            argv.push(v.to_vec());
        }
        argv.push(input.to_vec());
        if self.dont_exec {
            let m = cat(&[b"makeindex ", &appargs, b"\n"]);
            self.print(&m);
            return Ok(());
        }
        let (warnings, errno) = self.run_app(&appargs, &argv, trans)?;
        if errno != 0 {
            let diagnostic: Vec<u8> = match errno {
                2 => b"Style name indicates makeindex, but may be in xindy format.\n\
                       Remember to use \\setStyleFile to specify the name\n\
                       of the style file rather than redefining \\istfilename\n\
                       explicitly."
                    .to_vec(),
                3 => b"Style file not found. (Have you used \\noist by mistake?)".to_vec(),
                e => format!("Can't find diagnostic message for error code {e}").into_bytes(),
            };
            let t = cat(&[
                b"\nmakeglossaries diagnostic messages:\n",
                &diagnostic,
                b"\n",
            ]);
            if let Err(e) = self.write(trans, &t, true) {
                let m = cat(&[b"Unable to open '", trans, b"' ", e.as_bytes(), b"\n"]);
                self.print(&m);
            }
            let m = cat(&[
                b"\n***Call to makeindex failed***\n\nPossible cause of problem:\n\n",
                &diagnostic,
                b"\n\n",
                format!("Exit status: {errno}. Check '").as_bytes(),
                trans,
                b"' for details\n",
            ]);
            // (Perl's `die` exits with `$!`, here ENOTTY from the start)
            return self.die(25, &m);
        }
        if warnings.is_empty() {
            return Ok(());
        }
        if !self.quiet {
            self.print(&warnings);
        }
        let multiencaps = repair_encaps;
        let illegalpage = illegal_page(&warnings);
        let csinlocation = cs_in_location(&warnings);
        if !(multiencaps || illegalpage || csinlocation) {
            return Ok(());
        }
        if self.depth >= 16 {
            // (the script would mend and run again for ever)
            return Err(Die(LOOPS_FOREVER));
        }
        if !self.quiet {
            let mut msg: Vec<&[u8]> = vec![];
            if multiencaps {
                msg.push(b"multiple encaps");
            }
            if illegalpage {
                msg.push(b"illegal page number");
            }
            if csinlocation {
                msg.push(b"potential LaTeX commands in location");
            }
            let m = cat(&[
                b"Encap/location issue: ",
                &msg.join(&b", "[..]),
                b" detected. Attempting to remedy.\nReading ",
                input,
                b"...\n",
            ]);
            self.print(&m);
        }
        let mut pagecomp = b'.';
        if illegalpage {
            // (opened by its name, in the directory, not searched for)
            match self.read(ist) {
                Ok(d) => {
                    if let Some(c) = lines(&d).into_iter().find_map(page_compositor) {
                        pagecomp = c;
                    }
                }
                Err(e) => {
                    let m = cat(&[b"Can't open '", ist, b"' ", e.as_bytes(), b"\n"]);
                    self.print(&m);
                }
            }
        }
        let valid = |c: u8| c.is_ascii_alphanumeric() || c == pagecomp;
        let d = match self.read(input) {
            Ok(d) => d,
            Err(e) => {
                let m = cat(&[b"Can't open '", input, b"' ", e.as_bytes(), b"\n"]);
                return self.die(2, &m);
            }
        };
        let quiet = self.quiet;
        let mut entries: Vec<Entry> = vec![];
        for l in lines(&d) {
            let Some(mut e) = glossaryentry(l) else {
                if !quiet {
                    let m = cat(&[b"Abandoning attempt. Can't parse: ", l]);
                    self.print(&m);
                }
                return Ok(());
            };
            if let Some((prefix, counter)) = entry_counter(&e.encap) {
                e.prefix = prefix;
                e.counter = counter;
            }
            if csinlocation {
                if let Some((cs, loc)) = cs_location(&e.location) {
                    if let Some((head, tail)) = counter_encap(&e.encap) {
                        let encap =
                            cat(&[&head, b"glslocationcstoencap{", &tail, b"}{", &cs, b"}"]);
                        e.encap = encap;
                        if !quiet {
                            let m = cat(&[
                                b"Invalid location '",
                                &e.location,
                                b"' detected for entry '",
                                &e.label,
                                b"'. Replaced with '",
                                &loc,
                                b"'\n",
                            ]);
                            self.print(&m);
                        }
                    } else if !quiet {
                        let m = cat(&[
                            b"Invalid location '",
                            &e.location,
                            b"' detected for entry '",
                            &e.label,
                            b"' has unexpected encap '",
                            &e.encap,
                            b"'. Location replaced with '",
                            &loc,
                            b"'\n",
                        ]);
                        self.print(&m);
                    }
                    e.location = loc;
                }
            }
            if illegalpage {
                let mut loc = e.location.clone();
                // s/($page_invalid_regex)+/$pagecomp/g
                if loc.iter().any(|&c| !valid(c)) {
                    let mut v = vec![];
                    let mut run = false;
                    for &c in &loc {
                        if valid(c) {
                            v.push(c);
                            run = false;
                        } else if !run {
                            v.push(pagecomp);
                            run = true;
                        }
                    }
                    loc = v;
                    if !quiet {
                        let m = cat(&[
                            b"Invalid location '",
                            &e.location,
                            b"' detected for entry '",
                            &e.label,
                            b"'. Replaced with '",
                            &loc,
                            b"'\n",
                        ]);
                        self.print(&m);
                    }
                }
                // s/^($regexpagecomp)+//
                if loc.first() == Some(&pagecomp) {
                    let n = loc.iter().take_while(|&&c| c == pagecomp).count();
                    loc.drain(..n);
                    if !quiet {
                        let m = cat(&[
                            b"Invalid location '",
                            &e.location,
                            b"' (starts with page compositor) detected for entry '",
                            &e.label,
                            b"'. Replaced with '",
                            &loc,
                            b"'\n",
                        ]);
                        self.print(&m);
                    }
                }
                // s/($regexpagecomp)+$//
                if loc.last() == Some(&pagecomp) {
                    let n = loc.iter().rev().take_while(|&&c| c == pagecomp).count();
                    loc.truncate(loc.len() - n);
                    if !quiet {
                        let m = cat(&[
                            b"Invalid location '",
                            &e.location,
                            b"' (ends with page compositor) detected for entry '",
                            &e.label,
                            b"'. Replaced with '",
                            &loc,
                            b"'\n",
                        ]);
                        self.print(&m);
                    }
                }
                if loc.is_empty() {
                    if !quiet {
                        let m = cat(&[
                            b"Invalid empty location detected for entry '",
                            &e.label,
                            b"'. Replaced with 0 (encap: glsignore).\n",
                        ]);
                        self.print(&m);
                    }
                    loc = b"0".to_vec();
                    e.encap = b"glsignore".to_vec();
                }
                e.location = loc;
            }
            let mut add = 1;
            if multiencaps {
                let mut idx = 0;
                while idx < entries.len() {
                    let x = &entries[idx];
                    if e.entry == x.entry
                        && e.location == x.location
                        && e.prefix == x.prefix
                        && e.counter == x.counter
                        && e.encap != x.encap
                    {
                        if !quiet {
                            let m = if e.counter.is_empty() && e.location == b"Z" {
                                cat(&[
                                    b"Encap clash for entry '",
                                    &e.label,
                                    b"' possibly caused by multiple cross-reference instances\n",
                                ])
                            } else {
                                cat(&[
                                    b"Encap clash detected for entry '",
                                    &e.label,
                                    b"', counter: '",
                                    &e.counter,
                                    b"', location: '",
                                    &e.location,
                                    b"'. Encap '",
                                    &e.encap,
                                    b"' clashes with '",
                                    &x.encap,
                                    b"'\n",
                                ])
                            };
                            self.print(&m);
                        }
                        if add == 1 {
                            add = 0;
                        }
                        let range = |s: &[u8]| matches!(s.first(), Some(b'(' | b')'));
                        if range(&e.encap) {
                            add = 2;
                            if range(&x.encap) {
                                break; // too complicated: both kept
                            }
                            entries.remove(idx);
                            continue;
                        } else if range(&x.encap) {
                            // (the new one is dropped)
                        } else if encap_overrides(&e.encap, &x.encap) {
                            entries[idx] = e.clone();
                        }
                    }
                    idx += 1;
                }
            }
            if add > 0 {
                entries.push(e);
            }
        }
        let mut w = vec![];
        for e in &entries {
            w.extend_from_slice(b"\\glossaryentry{");
            w.extend_from_slice(&e.entry);
            w.push(b'|');
            w.extend_from_slice(&e.encap);
            w.extend_from_slice(b"}{");
            w.extend_from_slice(&e.location);
            w.extend_from_slice(b"}\n");
        }
        match self.write(input, &w, false) {
            Ok(()) => {
                if !quiet {
                    let m = cat(&[b"Writing ", input, b"...\nRetrying\n"]);
                    self.print(&m);
                }
                self.depth += 1;
                let r = self.makeindex(input, out, trans, ist, rest, false);
                self.depth -= 1;
                r
            }
            Err(e) => {
                if !quiet {
                    let m = cat(&[b"Can't open '", input, b"' ", e.as_bytes(), b"\n"]);
                    self.print(&m);
                }
                Ok(())
            }
        }
    }
}

/// A `\glossaryentry` line, as the script's repair reads it.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    entry: Vec<u8>,
    label: Vec<u8>,
    encap: Vec<u8>,
    location: Vec<u8>,
    counter: Vec<u8>,
    prefix: Vec<u8>,
}

/// `/\\\@input\{(.+)\.aux\}/`: from the leftmost `\@input{` to the line's
/// last `.aux}`, at least one byte.
fn input_aux(l: &[u8]) -> Option<Vec<u8>> {
    let l = chomp(l);
    let p = find(l, b"\\@input{", 0)?;
    let a = p + 8;
    let e = (a + 1..=l.len().saturating_sub(5))
        .rev()
        .find(|&i| &l[i..i + 5] == b".aux}")?;
    Some(l[a..e].to_vec())
}

/// `/\((\d+) entries accepted, (\d+) rejected\)/`.
fn accepted_rejected(log: &[u8]) -> Option<(u64, u64)> {
    let mut from = 0;
    while let Some(p) = find(log, b" entries accepted, ", from) {
        from = p + 1;
        let s = log[..p]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if s == 0 || p < s + 1 || log[p - s - 1] != b'(' {
            continue;
        }
        let a = &log[p - s..p];
        let r0 = p + 19;
        let r = log[r0..].iter().take_while(|c| c.is_ascii_digit()).count();
        if r == 0 || !log[r0 + r..].starts_with(b" rejected)") {
            continue;
        }
        let num = |d: &[u8]| {
            String::from_utf8_lossy(d)
                .parse::<u64>()
                .unwrap_or(u64::MAX)
        };
        return Some((num(a), num(&log[r0..r0 + r])));
    }
    None
}

/// `/(\d+) warnings?/`: the digits of the leftmost match.
fn first_warnings_count(log: &[u8]) -> Option<&[u8]> {
    let mut from = 0;
    while let Some(p) = find(log, b" warning", from) {
        from = p + 1;
        let s = log[..p]
            .iter()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if s > 0 {
            return Some(&log[p - s..p]);
        }
    }
    None
}

/// `/Index style file .* not found/`.
fn style_not_found(l: &[u8]) -> bool {
    let l = chomp(l);
    find(l, b"Index style file ", 0).is_some_and(|p| find(l, b" not found", p + 16).is_some())
}

/// `/## Warning \(.*\):\s*$/`.
fn warning_line(l: &[u8]) -> bool {
    let Some(p) = find(l, b"## Warning (", 0) else {
        return false;
    };
    let t = l.len() - l.iter().rev().take_while(|c| is_space(**c)).count();
    let body = &l[..t];
    // `.*` stops at a newline: only the final one may follow
    body.ends_with(b"):") && t >= p + 14 && !body.contains(&b'\n')
}

/// `/Illegal [A-Za-z]+ (number|digit)/`.
fn illegal_page(w: &[u8]) -> bool {
    let mut from = 0;
    while let Some(p) = find(w, b"Illegal ", from) {
        from = p + 1;
        let a = p + 8;
        let n = w[a..]
            .iter()
            .take_while(|c| c.is_ascii_alphabetic())
            .count();
        if n > 0 && (w[a + n..].starts_with(b" number") || w[a + n..].starts_with(b" digit")) {
            return true;
        }
    }
    false
}

/// `/(Illegal space|No closing delimiter).* second argument/`, within a line.
fn cs_in_location(w: &[u8]) -> bool {
    lines(w).into_iter().any(|l| {
        let l = chomp(l);
        let a = find(l, b"Illegal space", 0).map(|p| p + 13);
        let b = find(l, b"No closing delimiter", 0).map(|p| p + 20);
        let start = match (a, b) {
            (Some(x), Some(y)) => x.min(y),
            (x, y) => match x.or(y) {
                Some(s) => s,
                None => return false,
            },
        };
        find(l, b" second argument", start).is_some()
    })
}

/// `/page_compositor "(.)"/`.
fn page_compositor(l: &[u8]) -> Option<u8> {
    let mut from = 0;
    while let Some(p) = find(l, b"page_compositor \"", from) {
        from = p + 1;
        let c = *l.get(p + 17)?;
        if c != b'\n' && l.get(p + 18) == Some(&b'"') {
            return Some(c);
        }
    }
    None
}

/// The script's pattern for a glossary line,
/// `/\\glossaryentry\{(.*(?:\\glossentry|\\subglossentry\{\d+\}))\{([^\|]*)\}\|([^\|]*)\}\{(.*)\}$/`,
/// with its leftmost, greedy answer.
fn glossaryentry(line: &[u8]) -> Option<Entry> {
    let l = chomp(line);
    let s0 = find(l, b"\\glossaryentry{", 0)?;
    let a = s0 + 15;
    let n = l.len();
    if n == 0 || l[n - 1] != b'}' {
        return None; // `(.*)\}$`
    }
    // the first `|` at or after each position
    let mut next_bar = vec![n; n + 1];
    for i in (0..n).rev() {
        next_bar[i] = if l[i] == b'|' { i } else { next_bar[i + 1] };
    }
    // the rest of the pattern after group 1's end `e1`
    let rest = |e1: usize| -> Option<(usize, usize, usize, usize)> {
        if l.get(e1) != Some(&b'{') {
            return None;
        }
        let p = e1 + 1;
        let q = *next_bar.get(p)?;
        if q >= n || q < p + 1 || l[q - 1] != b'}' {
            return None;
        }
        let g2 = (p, q - 1);
        let r = next_bar[q + 1];
        // the last `}{` in group 3's reach, leaving `.*\}` its room
        let t = (q + 1..r.min(n))
            .rev()
            .find(|&t| t + 2 < n && l[t] == b'}' && l[t + 1] == b'{')?;
        Some((g2.0, g2.1, t, t + 2))
    };
    for x in (a..=n).rev() {
        let mut ends = vec![];
        if l[x..].starts_with(b"\\glossentry") {
            ends.push(x + 11);
        }
        if l[x..].starts_with(b"\\subglossentry{") {
            let d = l[x + 15..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if d > 0 && l.get(x + 15 + d) == Some(&b'}') {
                ends.push(x + 16 + d);
            }
        }
        for e1 in ends {
            if let Some((g2a, g2b, t, g4a)) = rest(e1) {
                let g1 = &l[a..e1];
                let g2 = &l[g2a..g2b];
                return Some(Entry {
                    entry: cat(&[g1, b"{", g2, b"}"]),
                    label: g2.to_vec(),
                    encap: l[g2b + 2..t].to_vec(),
                    location: l[g4a..n - 1].to_vec(),
                    counter: vec![],
                    prefix: vec![],
                });
            }
        }
    }
    None
}

/// `/setentrycounter\[(.*)\]\{([a-zA-Z0-9]+)\}"\\/`: (prefix, counter).
fn entry_counter(encap: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let l = chomp(encap);
    let a = find(l, b"setentrycounter[", 0)? + 16;
    for y in (a..l.len()).rev() {
        if !l[y..].starts_with(b"]{") {
            continue;
        }
        let k = l[y + 2..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric())
            .count();
        if k > 0 && l[y + 2 + k..].starts_with(b"}\"\\") {
            return Some((l[a..y].to_vec(), l[y + 2..y + 2 + k].to_vec()));
        }
    }
    None
}

/// `/^(?:\\protect *)?\\([A-Za-z\@]+) *\{(.*)\}$/`: (command, argument).
fn cs_location(loc: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let l = chomp(loc);
    let after = |mut i: usize| -> Option<(Vec<u8>, Vec<u8>)> {
        if l.get(i) != Some(&b'\\') {
            return None;
        }
        i += 1;
        let k = l[i..]
            .iter()
            .take_while(|c| c.is_ascii_alphabetic() || **c == b'@')
            .count();
        if k == 0 {
            return None;
        }
        let cs = l[i..i + k].to_vec();
        i += k;
        while l.get(i) == Some(&b' ') {
            i += 1;
        }
        if l.get(i) != Some(&b'{') || l.len() < i + 2 || l[l.len() - 1] != b'}' {
            return None;
        }
        Some((cs, l[i + 1..l.len() - 1].to_vec()))
    };
    if let Some(r) = l.strip_prefix(b"\\protect").and_then(|_| {
        let mut i = 8;
        while l.get(i) == Some(&b' ') {
            i += 1;
        }
        after(i)
    }) {
        return Some(r);
    }
    after(0)
}

/// `/^(setentrycounter\[.*\]\{.*\}"\\)(.*)$/`: the two groups.
fn counter_encap(encap: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let l = chomp(encap);
    if !l.starts_with(b"setentrycounter[") {
        return None;
    }
    let v = (16..l.len().saturating_sub(2))
        .rev()
        .find(|&v| &l[v..v + 3] == b"}\"\\")?;
    (16..v.saturating_sub(1))
        .rev()
        .find(|&u| &l[u..u + 2] == b"]{" && u + 2 <= v)?;
    Some((l[..v + 3].to_vec(), l[v + 3..].to_vec()))
}

/// `encap_overrides`: whether a clashing format replaces the one before.
fn encap_overrides(new: &[u8], existing: &[u8]) -> bool {
    let ends = |s: &[u8], w: &[u8]| {
        let t = s.len() - s.iter().rev().take_while(|c| is_space(**c)).count();
        s[..t].ends_with(w)
    };
    if ends(new, b"\\glsignore") {
        return false;
    }
    if ends(existing, b"\\glsignore") {
        return true;
    }
    ends(existing, b"\\glsnumberformat") || !ends(new, b"\\glsnumberformat")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aux_patterns_answer_as_perl_does() {
        assert_eq!(
            newglossary(b"\\@newglossary{main}{glg}{gls}{glo}\n"),
            Some([
                b"main".to_vec(),
                b"glg".to_vec(),
                b"gls".to_vec(),
                b"glo".to_vec()
            ])
        );
        // greedy: the first group takes what it can
        assert_eq!(
            newglossary(b"\\@newglossary {a}{b}{c}{d}{e}x}"),
            Some([
                b"a}{b".to_vec(),
                b"c".to_vec(),
                b"d".to_vec(),
                b"e}x".to_vec()
            ])
        );
        assert_eq!(newglossary(b"\\@newglossary{a}{b}{c}"), None);
        assert_eq!(
            braced_after(
                b"x\\@istfilename {\"my doc\".ist}\n",
                b"\\@istfilename",
                false
            ),
            Some(b"\"my doc\".ist".to_vec())
        );
        assert_eq!(
            greedy_after(
                b"\\@gls@extramakeindexopts{-g}}\n",
                b"\\@gls@extramakeindexopts{"
            ),
            Some(b"-g}".to_vec())
        );
        assert_eq!(input_aux(b"\\@input{ch1.aux}\n"), Some(b"ch1".to_vec()));
        assert_eq!(input_aux(b"\\@input{.aux}\n"), None);
    }

    #[test]
    fn glossary_lines_split_as_the_repair_reads_them() {
        let e = glossaryentry(
            b"\\glossaryentry{TeX?\\glossentry{tex}|setentrycounter[]{page}\"\\textbf}{1}\n",
        )
        .unwrap();
        assert_eq!(e.entry, b"TeX?\\glossentry{tex}");
        assert_eq!(e.label, b"tex");
        assert_eq!(e.encap, b"setentrycounter[]{page}\"\\textbf");
        assert_eq!(e.location, b"1");
        assert_eq!(entry_counter(&e.encap), Some((vec![], b"page".to_vec())));
        let s = glossaryentry(
            b"\\glossaryentry{b?\\subglossentry{1}{child}|setentrycounter[]{page}\"\\glsnumberformat}{\\textbf{2}}",
        )
        .unwrap();
        assert_eq!(s.label, b"child");
        assert_eq!(s.location, b"\\textbf{2}");
        assert_eq!(
            cs_location(&s.location),
            Some((b"textbf".to_vec(), b"2".to_vec()))
        );
        assert_eq!(
            cs_location(b"\\protect \\emph {iv}"),
            Some((b"emph".to_vec(), b"iv".to_vec()))
        );
        assert_eq!(
            counter_encap(&s.encap),
            Some((
                b"setentrycounter[]{page}\"\\".to_vec(),
                b"glsnumberformat".to_vec()
            ))
        );
        assert!(glossaryentry(b"\\indexentry{x}{1}\n").is_none());
    }

    #[test]
    fn formats_override_as_the_script_says() {
        assert!(encap_overrides(b"a\\textbf", b"a\\glsnumberformat"));
        assert!(encap_overrides(b"a\\emph", b"a\\textbf"));
        assert!(!encap_overrides(b"a\\glsnumberformat", b"a\\textbf"));
        assert!(!encap_overrides(b"a\\glsignore", b"a\\textbf"));
        assert!(encap_overrides(b"a\\textbf", b"a\\glsignore "));
    }

    #[test]
    fn makeindex_output_is_read_as_run_app_reads_it() {
        let log = b"Scanning input file main.glo....done (3 entries accepted, 0 rejected).\n\
                    Generating output file main.gls....done (8 lines written, 2 warnings).\n";
        assert_eq!(accepted_rejected(log), Some((3, 0)));
        assert_eq!(first_warnings_count(log), Some(&b"2"[..]));
        assert!(warning_line(
            b"## Warning (input = main.glo, line = 1; output = main.gls, line = 5):\n"
        ));
        assert!(!warning_line(b"## Warning (x) y\n"));
        assert!(style_not_found(b"Index style file main.ist not found.\n"));
        assert!(illegal_page(b"   -- Illegal Arabic digit: position 2.\n"));
        assert!(cs_in_location(
            b"-- No closing delimiter in second argument (x).\n"
        ));
        assert_eq!(page_compositor(b"page_compositor \"-\"\n"), Some(b'-'));
    }

    /// A makeindex that writes what it is told, for the script's own steps.
    struct Fake {
        dir: PathBuf,
        calls: Vec<Vec<Vec<u8>>>,
        /// Each call's terminal output and transcript.
        answers: Vec<(Vec<u8>, Vec<u8>, i32)>,
    }

    impl Host for Fake {
        fn dir(&self) -> Option<&Path> {
            Some(&self.dir)
        }
        fn makeindex(&mut self, args: &[Vec<u8>], term: &mut Vec<u8>) -> i32 {
            self.calls.push(args.to_vec());
            let (t, log, st) = self.answers.remove(0);
            term.extend_from_slice(&t);
            let i = args.iter().position(|a| a == b"-t").unwrap();
            let name = String::from_utf8(args[i + 1].clone()).unwrap();
            std::fs::write(self.dir.join(name), log).unwrap();
            st
        }
    }

    fn fake(name: &str, files: &[(&str, &[u8])], answers: Vec<(Vec<u8>, Vec<u8>, i32)>) -> Fake {
        let dir = std::env::temp_dir().join(format!("ft-mg-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, d) in files {
            std::fs::write(dir.join(n), d).unwrap();
        }
        Fake {
            dir,
            calls: vec![],
            answers,
        }
    }

    const AUX: &[u8] = b"\\relax \n\\@newglossary{main}{glg}{gls}{glo}\n\
        \\@newglossary{acronym}{alg}{acr}{acn}\n\\@istfilename{main.ist}\n\
        \\@glsorder{letter}\n";

    /// The commands, the empty glossary's `\null`, and the repair of a
    /// clash: the input written again with one entry, makeindex once more.
    #[test]
    fn clashing_formats_are_merged_and_makeindex_runs_again() {
        let glo = b"\\glossaryentry{TeX?\\glossentry{tex}|setentrycounter[]{page}\"\\glsnumberformat}{1}\n\
                    \\glossaryentry{TeX?\\glossentry{tex}|setentrycounter[]{page}\"\\textbf}{1}\n";
        let warned =
            b"Generating output file main.gls....done (8 lines written, 1 warning).\n".to_vec();
        let log = b"## Warning (input = main.glo, line = 1; output = main.gls, line = 5):\n   \
                    -- Conflicting entries: multiple encaps for the same page under same key.\n"
            .to_vec();
        let mut h = fake(
            "clash",
            &[("main.aux", AUX), ("main.glo", glo), ("main.acn", b"")],
            vec![(warned, log, 0), (b"ok\n".to_vec(), b"clean\n".to_vec(), 0)],
        );
        let (st, term) = run(&["main".into()], &mut h);
        let term = String::from_utf8_lossy(&term).into_owned();
        assert_eq!(st, 0, "{term}");
        let w = |v: &[&str]| v.iter().map(|s| s.as_bytes().to_vec()).collect::<Vec<_>>();
        let cmd = w(&[
            "-l", "-s", "main.ist", "-t", "main.glg", "-o", "main.gls", "main.glo",
        ]);
        assert_eq!(h.calls, vec![cmd.clone(), cmd]);
        assert!(
            term.contains("makeindex  -l -s \"main.ist\" -t \"main.glg\""),
            "{term}"
        );
        assert_eq!(
            std::fs::read(h.dir.join("main.glo")).unwrap(),
            b"\\glossaryentry{TeX?\\glossentry{tex}|setentrycounter[]{page}\"\\textbf}{1}\n"
        );
        assert_eq!(std::fs::read(h.dir.join("main.glg")).unwrap(), b"clean\n");
        assert_eq!(std::fs::read(h.dir.join("main.acr")).unwrap(), b"\\null\n");
        assert_eq!(
            std::fs::read(h.dir.join("main.alg")).unwrap(),
            b"Warning: File 'main.acn' is empty.\nHave you used any entries defined in glossary 'acronym'?\n"
        );
        let _ = std::fs::remove_dir_all(&h.dir);
    }

    /// makeindex fails without a transcript (its style is missing): the
    /// script writes one, diagnoses it and stops with status 25.
    #[test]
    fn a_failed_makeindex_is_diagnosed() {
        let mut h = fake(
            "fail",
            &[
                ("main.aux", AUX),
                ("main.glo", b"\\glossaryentry{x?\\glossentry{x}|a}{1}\n"),
            ],
            vec![],
        );
        struct NoStyle(Fake);
        impl Host for NoStyle {
            fn dir(&self) -> Option<&Path> {
                Some(&self.0.dir)
            }
            fn makeindex(&mut self, _: &[Vec<u8>], term: &mut Vec<u8>) -> i32 {
                term.extend_from_slice(b"Index style file main.ist not found.\n");
                1
            }
        }
        let dir = h.dir.clone();
        let mut n = NoStyle(std::mem::replace(
            &mut h,
            Fake {
                dir: dir.clone(),
                calls: vec![],
                answers: vec![],
            },
        ));
        let (st, term) = run(&["-q".into(), "main".into()], &mut n);
        assert_eq!(st, 25);
        assert!(String::from_utf8_lossy(&term).contains("***Call to makeindex failed***"));
        let glg = String::from_utf8(std::fs::read(dir.join("main.glg")).unwrap()).unwrap();
        assert!(
            glg.starts_with("\n\n*** Unable to execute: '\"makeindex\"  -l -s \"main.ist\""),
            "{glg}"
        );
        assert!(glg.ends_with(
            "\nmakeglossaries diagnostic messages:\nStyle file not found. (Have you used \\noist by mistake?)\n"
        ), "{glg}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 4.7, TeX Live 2026's script: a base name with a dot (`my.paper`,
    /// whose `.aux` is `my.paper.aux`, not `my.aux`), and the `.aux` named
    /// itself, make every glossary.
    #[test]
    fn a_base_name_with_a_dot_or_the_aux_named_makes_the_glossaries() {
        let ok = || {
            (
                b"Generating output file x....done (1 lines written, 0 warnings).\n".to_vec(),
                b"clean\n".to_vec(),
                0,
            )
        };
        let mut h = fake(
            "dotted",
            &[
                ("my.paper.aux", AUX),
                ("my.paper.glo", b"\\glossaryentry{x?\\glossentry{x}|a}{1}\n"),
                ("my.paper.acn", b""),
            ],
            vec![ok(), ok()],
        );
        let (st, term) = run(&["my.paper".into()], &mut h);
        let term = String::from_utf8_lossy(&term).into_owned();
        assert_eq!(st, 0, "{term}");
        assert!(
            term.starts_with("makeglossaries version 4.7 (2025-05-14)\n"),
            "{term}"
        );
        let w = |v: &[&str]| v.iter().map(|s| s.as_bytes().to_vec()).collect::<Vec<_>>();
        let cmd = w(&[
            "-l",
            "-s",
            "main.ist",
            "-t",
            "my.paper.glg",
            "-o",
            "my.paper.gls",
            "my.paper.glo",
        ]);
        assert_eq!(h.calls, vec![cmd.clone()]);
        assert_eq!(
            std::fs::read(h.dir.join("my.paper.acr")).unwrap(),
            b"\\null\n"
        );
        let (st, term) = run(&["my.paper.aux".into()], &mut h);
        assert_eq!(st, 0, "{}", String::from_utf8_lossy(&term));
        assert_eq!(h.calls, vec![cmd.clone(), cmd]);
        let _ = std::fs::remove_dir_all(&h.dir);
    }

    #[test]
    fn names_with_a_directory_or_shell_syntax_are_refused() {
        let aux = b"\\@newglossary{main}{glg}{../x}{glo}\n\\@istfilename{main.ist}\n";
        let mut h = fake("names", &[("main.aux", aux), ("main.glo", b"x")], vec![]);
        let (st, term) = run(&["main".into()], &mut h);
        assert_eq!(st, 255, "{}", String::from_utf8_lossy(&term));
        assert!(h.calls.is_empty());
        let aux = b"\\@newglossary{main}{glg}{gls}{glo}\n\\@istfilename{$(x).ist}\n";
        std::fs::write(h.dir.join("main.aux"), aux).unwrap();
        let (st, _) = run(&["main".into()], &mut h);
        assert_eq!(st, 255);
        assert!(h.calls.is_empty());
        let _ = std::fs::remove_dir_all(&h.dir);
    }
}
